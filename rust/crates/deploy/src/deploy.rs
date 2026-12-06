//! Apply, container reconcile and health probing.
//!
//! A native root has no command to run: the relay edge binds the active direct
//! profile's interface addresses, or the VPN client forwards to the loopback
//! front for a proxy profile. Apply only waits for the phone-facing health
//! answer. A container root is proxy-only and publishes on loopback.

use std::fmt;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use ntfy_relay_native::network::{self, Profile};

use crate::backend::Backend;
use crate::config::{ConfigError, DeployConfig};
use crate::platform::Platform;

const PODMAN: &str = "podman";
const CONTAINER_PORT: u16 = 8080;
const INSPECT_PORT_KEY: &str = "8080/tcp";
const LOOPBACK_ADDRESS: &str = "127.0.0.1";

#[derive(Debug)]
pub enum DeployError {
    Config(ConfigError),
    /// The active profile is not healthy. The target is `None` when there is no
    /// address to probe, such as an absent interface.
    Unhealthy {
        target: Option<SocketAddr>,
        detail: String,
    },
    Platform {
        program: String,
        detail: String,
    },
    Io {
        detail: String,
    },
}

impl DeployError {
    pub fn platform(program: &str, detail: impl Into<String>) -> Self {
        Self::Platform {
            program: program.to_string(),
            detail: detail.into(),
        }
    }

    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Config(_) | Self::Io { .. } => 2,
            Self::Unhealthy { .. } => 3,
            Self::Platform { .. } => 4,
        }
    }
}

impl fmt::Display for DeployError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(error) => f.write_str(&error.to_string()),
            Self::Unhealthy { target, detail } => match target {
                Some(target) => write!(f, "health: no route to {target}/v1/health: {detail}"),
                None => write!(f, "profile: {detail}"),
            },
            Self::Platform { program, detail } => write!(f, "{program}: {detail}"),
            Self::Io { detail } => f.write_str(detail),
        }
    }
}

impl std::error::Error for DeployError {}

impl From<ConfigError> for DeployError {
    fn from(error: ConfigError) -> Self {
        Self::Config(error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HealthRetry {
    pub attempts: u32,
    pub interval: Duration,
}

impl Default for HealthRetry {
    fn default() -> Self {
        Self {
            attempts: 30,
            interval: Duration::from_secs(1),
        }
    }
}

/// The health answer: status code and response body. ntfy counts a 200 with
/// `"healthy":false` as unhealthy, so a health gate reads both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthReply {
    pub code: u16,
    pub body: String,
}

impl HealthReply {
    pub fn is_healthy(&self) -> bool {
        self.code == 200
            && serde_json::from_str::<Value>(&self.body)
                .ok()
                .and_then(|value| value.get("healthy").and_then(Value::as_bool))
                == Some(true)
    }

    /// The native front answers 503 with `"healthy":false` while the relay
    /// holds ntfy asleep. That is the front working, not a broken route.
    pub fn is_asleep(&self) -> bool {
        self.code == 503
            && serde_json::from_str::<Value>(&self.body)
                .ok()
                .and_then(|value| value.get("healthy").and_then(Value::as_bool))
                == Some(false)
    }
}

pub trait HealthProbe {
    fn get(&self, address: SocketAddr) -> Result<HealthReply, String>;
}

/// One plain HTTP/1.1 GET to the health endpoint. No TLS and no redirects;
/// `/v1/health` is anonymous.
pub struct TcpHealth {
    pub timeout: Duration,
}

impl TcpHealth {
    pub fn new() -> Self {
        Self {
            timeout: Duration::from_secs(2),
        }
    }
}

impl Default for TcpHealth {
    fn default() -> Self {
        Self::new()
    }
}

impl HealthProbe for TcpHealth {
    fn get(&self, address: SocketAddr) -> Result<HealthReply, String> {
        let mut stream = TcpStream::connect_timeout(&address, self.timeout)
            .map_err(|error| format!("connect: {error}"))?;
        let _ = stream.set_read_timeout(Some(self.timeout));
        let _ = stream.set_write_timeout(Some(self.timeout));
        let request =
            format!("GET /v1/health HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
        stream
            .write_all(request.as_bytes())
            .map_err(|error| format!("write: {error}"))?;
        let mut data = Vec::with_capacity(512);
        let mut chunk = [0u8; 512];
        loop {
            let read = stream
                .read(&mut chunk)
                .map_err(|error| format!("read: {error}"))?;
            if read == 0 {
                break;
            }
            data.extend_from_slice(&chunk[..read]);
            if reply_complete(&data) || data.len() >= REPLY_LIMIT {
                break;
            }
        }
        let text = String::from_utf8_lossy(&data);
        parse_reply(&text).ok_or_else(|| "no HTTP status line".to_string())
    }
}

const REPLY_LIMIT: usize = 8192;

fn reply_complete(data: &[u8]) -> bool {
    let Some(head_end) = data.windows(4).position(|window| window == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&data[..head_end]);
    match content_length(&head) {
        Some(length) => data.len() >= head_end + 4 + length,
        None => true,
    }
}

fn content_length(head: &str) -> Option<usize> {
    for line in head.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("content-length") {
            return value.trim().parse().ok();
        }
    }
    None
}

fn parse_reply(text: &str) -> Option<HealthReply> {
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text, ""));
    let code = parse_status_line(head)?;
    Some(HealthReply {
        code,
        body: body.to_string(),
    })
}

fn parse_status_line(head: &str) -> Option<u16> {
    let line = head.lines().next()?;
    let mut parts = line.split_whitespace();
    let version = parts.next()?;
    if !version.starts_with("HTTP/") {
        return None;
    }
    parts.next()?.parse::<u16>().ok()
}

#[derive(Debug, Clone)]
pub struct PlanSummary {
    pub platform: Platform,
    pub backend: Backend,
    pub profile: String,
    pub kind: &'static str,
    /// The phone-facing URL; none while a direct interface has no address.
    pub url: Option<String>,
    pub interface: Option<String>,
    pub addresses: Vec<IpAddr>,
    pub port: u16,
    pub target: Option<SocketAddr>,
    pub container: String,
    pub image: String,
    pub publish: String,
    pub env: [String; 2],
}

/// Validated values for one apply or status run.
#[derive(Debug)]
pub struct Plan<'a> {
    pub config: &'a DeployConfig,
    pub platform: Platform,
    pub backend: Backend,
    pub summary: PlanSummary,
    /// Where the health probe connects. None while the direct interface has no
    /// current address.
    pub probe: Option<SocketAddr>,
}

impl<'a> Plan<'a> {
    pub fn new(
        config: &'a DeployConfig,
        platform: Platform,
        backend: Backend,
    ) -> Result<Self, ConfigError> {
        config.validate()?;
        let profile = config
            .network
            .active_profile()
            .ok_or_else(|| ConfigError::new("config: the record has no active profile"))?;
        let (url, interface, addresses, port, target) = match profile {
            Profile::Direct {
                interface, port, ..
            } => {
                let addresses = network::interface_addresses(interface)
                    .map_err(|error| ConfigError::new(error.message()))?;
                let url = addresses
                    .first()
                    .map(|ip| format!("http://{}", SocketAddr::new(*ip, *port)));
                (url, Some(interface.clone()), addresses, *port, None)
            }
            Profile::Proxy { url, target, .. } => (
                Some(url.clone()),
                None,
                Vec::new(),
                target.port(),
                Some(*target),
            ),
        };
        match (backend, target) {
            (Backend::Native { front }, Some(target)) if target != front => {
                return Err(ConfigError::new(format!(
                    "config: proxy target {target} must match the front listener {front}"
                )));
            }
            (Backend::Container, Some(target)) => {
                let expected = if platform == Platform::Windows {
                    SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, target.port()))
                } else {
                    SocketAddr::from(([127, 0, 0, 1], target.port()))
                };
                if target != expected {
                    return Err(ConfigError::new(format!(
                        "config: container proxy target {target} must be {expected}"
                    )));
                }
            }
            _ => {}
        }
        let (container, image, publish, env, probe) = match backend {
            Backend::Native { .. } => {
                let probe =
                    target.or_else(|| addresses.first().map(|ip| SocketAddr::new(*ip, port)));
                (
                    String::new(),
                    String::new(),
                    String::new(),
                    [
                        format!("NTFY_BASE_URL={}", url.clone().unwrap_or_default()),
                        "NTFY_BEHIND_PROXY=false".to_string(),
                    ],
                    probe,
                )
            }
            Backend::Container => {
                let Profile::Proxy { url, .. } = profile else {
                    return Err(ConfigError::new(
                        "config: a direct profile needs the native relay edge; a container root uses a proxy profile",
                    ));
                };
                let container = config.container.as_ref().ok_or_else(|| {
                    ConfigError::new(
                        "config: a container root needs a container block; run ntfy-deploy init",
                    )
                })?;
                let publish = container_publish(platform, port);
                // Windows publishes inside the Podman VM; wslrelay exposes
                // IPv6 loopback only, matching the old container route.
                let probe = if platform == Platform::Windows {
                    SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, port))
                } else {
                    SocketAddr::from(([127, 0, 0, 1], port))
                };
                (
                    container.name.clone(),
                    container.image.clone(),
                    publish,
                    [
                        format!("NTFY_BASE_URL={url}"),
                        "NTFY_BEHIND_PROXY=true".to_string(),
                    ],
                    Some(probe),
                )
            }
        };
        Ok(Self {
            config,
            platform,
            backend,
            summary: PlanSummary {
                platform,
                backend,
                profile: config.network.active.clone(),
                kind: profile.kind(),
                url,
                interface,
                addresses,
                port,
                target,
                container,
                image,
                publish,
                env,
            },
            probe,
        })
    }

    pub fn health_url(&self) -> Option<String> {
        self.probe
            .map(|address| format!("http://{address}/v1/health"))
    }

    pub fn planned_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        match self.backend {
            Backend::Native { .. } => {
                if let Some(interface) = &self.summary.interface {
                    for address in &self.summary.addresses {
                        lines.push(format!(
                            "edge: bind {} -> loopback",
                            SocketAddr::new(*address, self.summary.port)
                        ));
                    }
                    if self.summary.addresses.is_empty() {
                        lines.push(format!("edge: {interface} has no current address"));
                    }
                } else if let Some(target) = self.summary.target {
                    lines.push(format!("forwarder: {target}"));
                }
                match self.health_url() {
                    Some(url) => lines.push(format!("health: {url}")),
                    None => lines.push("health: no phone-facing address".to_string()),
                }
            }
            Backend::Container => {
                lines.push(format!("reuse check: {}", self.inspect_command()));
                lines.push(format!("image check: {}", self.image_inspect_command()));
                lines.push(format!("+ {}", self.stop_command()));
                lines.push(format!("+ {}", self.remove_command()));
                lines.push(format!("+ {}", self.run_command()));
                match self.health_url() {
                    Some(url) => lines.push(format!("health: {url}")),
                    None => lines.push("health: no loopback target".to_string()),
                }
            }
        }
        lines
    }

    pub fn inspect_command(&self) -> PlatformCommand {
        PlatformCommand {
            program: PODMAN,
            args: vec!["inspect".to_string(), self.summary.container.clone()],
        }
    }

    pub fn image_inspect_command(&self) -> PlatformCommand {
        PlatformCommand {
            program: PODMAN,
            args: vec![
                "image".to_string(),
                "inspect".to_string(),
                "--format".to_string(),
                "{{.Id}}".to_string(),
                self.summary.image.clone(),
            ],
        }
    }

    pub fn stop_command(&self) -> PlatformCommand {
        PlatformCommand {
            program: PODMAN,
            args: vec!["stop".to_string(), self.summary.container.clone()],
        }
    }

    pub fn remove_command(&self) -> PlatformCommand {
        PlatformCommand {
            program: PODMAN,
            args: vec!["rm".to_string(), self.summary.container.clone()],
        }
    }

    pub fn run_command(&self) -> PlatformCommand {
        let container = self.config.container.as_ref().expect("container plan");
        PlatformCommand {
            program: PODMAN,
            args: vec![
                "run".to_string(),
                "-d".to_string(),
                "--name".to_string(),
                container.name.clone(),
                "--restart".to_string(),
                "unless-stopped".to_string(),
                "--read-only".to_string(),
                "--tmpfs".to_string(),
                "/tmp".to_string(),
                "--cap-drop=ALL".to_string(),
                "--security-opt".to_string(),
                "no-new-privileges".to_string(),
                "--log-driver=k8s-file".to_string(),
                "--log-opt".to_string(),
                "max-size=10m".to_string(),
                "-p".to_string(),
                container_publish(self.platform, self.summary.port),
                "-v".to_string(),
                format!("{}:/var/cache/ntfy", container.cache_volume),
                "-e".to_string(),
                self.summary.env[0].clone(),
                "-e".to_string(),
                self.summary.env[1].clone(),
                container.image.clone(),
            ],
        }
    }

    pub(crate) fn host_allowed(&self, host: &str) -> bool {
        let host = host.trim();
        let wildcard = host.is_empty() || host == "0.0.0.0" || host == "::";
        match self.platform {
            // The Windows container publishes inside the Podman VM and the
            // host reaches it only through loopback; Linux binds loopback.
            Platform::Windows => wildcard || host == LOOPBACK_ADDRESS || host == "::1",
            Platform::Linux => host == LOOPBACK_ADDRESS || host == "::1",
        }
    }
}

/// The container's host publish. The application stays on loopback; the TLS
/// terminator or VPN forwarder is the only public path.
fn container_publish(platform: Platform, port: u16) -> String {
    match platform {
        Platform::Windows => format!("{port}:{CONTAINER_PORT}"),
        Platform::Linux => format!("{LOOPBACK_ADDRESS}:{port}:{CONTAINER_PORT}"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformCommand {
    pub program: &'static str,
    pub args: Vec<String>,
}

impl fmt::Display for PlatformCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.program)?;
        for arg in &self.args {
            write!(f, " {arg}")?;
        }
        Ok(())
    }
}

pub struct Deployer {
    runner: Arc<dyn crate::runner::CommandRunner>,
    probe: Arc<dyn HealthProbe>,
    platform: Platform,
    backend: Backend,
    retry: HealthRetry,
}

impl Deployer {
    pub fn new(
        runner: Arc<dyn crate::runner::CommandRunner>,
        probe: Arc<dyn HealthProbe>,
        platform: Platform,
        backend: Backend,
        retry: HealthRetry,
    ) -> Self {
        Self {
            runner,
            probe,
            platform,
            backend,
            retry,
        }
    }

    pub fn apply(&self, config: &DeployConfig, dry_run: bool) -> Result<Report, DeployError> {
        let plan = Plan::new(config, self.platform, self.backend)?;
        if dry_run {
            let commands = plan.planned_lines();
            return Ok(Report {
                summary: plan.summary,
                health: None,
                asleep: false,
                state: ApplyState::Planned,
                commands,
                notes: Vec::new(),
                warning: Vec::new(),
                dry_run: true,
            });
        }
        if plan.backend.is_native() {
            return self.apply_native(&plan);
        }
        self.apply_container(&plan)
    }

    /// Native: the relay owns ntfy and the front, so there is nothing to
    /// create. Apply waits for the edge or the loopback forwarder.
    fn apply_native(&self, plan: &Plan<'_>) -> Result<Report, DeployError> {
        let Some(target) = plan.probe else {
            let interface = plan
                .summary
                .interface
                .clone()
                .unwrap_or_else(|| "the direct profile".to_string());
            return Err(DeployError::Unhealthy {
                target: None,
                detail: format!("{interface} has no current address"),
            });
        };
        let health = self.wait_front(target)?;
        Ok(Report {
            summary: plan.summary.clone(),
            health: Some(health.code),
            asleep: health.is_asleep(),
            state: ApplyState::Routed,
            commands: Vec::new(),
            notes: Vec::new(),
            warning: Vec::new(),
            dry_run: false,
        })
    }

    fn apply_container(&self, plan: &Plan<'_>) -> Result<Report, DeployError> {
        let info = self.inspect(plan)?;
        let local_image = match &info {
            Some(_) => self.local_image_id(plan)?,
            None => None,
        };
        let mut warning = Vec::new();
        if let Some(info) = &info {
            if info.image_id.is_empty() || local_image.is_none() {
                warning.push(
                    "image-id unknown: the container and tag image ids cannot be compared; recreating"
                        .to_string(),
                );
            }
        }
        let reusable = info
            .as_ref()
            .is_some_and(|info| info.matches(plan, local_image.as_deref()));
        let healthy = reusable
            && plan
                .probe
                .is_some_and(|probe| self.probe.get(probe).is_ok_and(|reply| reply.is_healthy()));
        let mut commands = Vec::new();
        let state = if healthy {
            ApplyState::Reused
        } else {
            let stop = plan.stop_command();
            let _ = self.runner.run(stop.program, &stop.args)?;
            commands.push(stop.to_string());
            let remove = plan.remove_command();
            let _ = self.runner.run(remove.program, &remove.args)?;
            commands.push(remove.to_string());
            let run = plan.run_command();
            self.execute(&run)?;
            commands.push(run.to_string());
            ApplyState::Recreated
        };
        let target = plan.probe.expect("container plan has a loopback probe");
        let health = self.wait_healthy(target)?;
        Ok(Report {
            summary: plan.summary.clone(),
            health: Some(health),
            asleep: false,
            state,
            commands,
            notes: Vec::new(),
            warning,
            dry_run: false,
        })
    }

    fn inspect(&self, plan: &Plan<'_>) -> Result<Option<InspectInfo>, DeployError> {
        let command = plan.inspect_command();
        let output = self.runner.run(command.program, &command.args)?;
        if output.status != 0 {
            return Ok(None);
        }
        Ok(parse_inspect(&output.stdout))
    }

    fn local_image_id(&self, plan: &Plan<'_>) -> Result<Option<String>, DeployError> {
        let command = plan.image_inspect_command();
        let output = self.runner.run(command.program, &command.args)?;
        if output.status != 0 {
            return Ok(None);
        }
        let id = output.stdout.trim();
        Ok((!id.is_empty()).then(|| id.to_string()))
    }

    fn execute(&self, command: &PlatformCommand) -> Result<(), DeployError> {
        let output = self.runner.run(command.program, &command.args)?;
        if output.status != 0 {
            return Err(DeployError::platform(
                command.program,
                format!(
                    "`{command}` failed with exit {}: {}",
                    output.status,
                    clip(&output.stderr, 200)
                ),
            ));
        }
        Ok(())
    }

    fn wait_healthy(&self, target: SocketAddr) -> Result<u16, DeployError> {
        let attempts = self.retry.attempts.max(1);
        let mut detail = String::from("no attempt");
        for attempt in 0..attempts {
            match self.probe.get(target) {
                Ok(reply) if reply.is_healthy() => return Ok(reply.code),
                Ok(reply) => detail = format!("HTTP {}", reply.code),
                Err(error) => detail = error,
            }
            if attempt + 1 < attempts && !self.retry.interval.is_zero() {
                std::thread::sleep(self.retry.interval);
            }
        }
        Err(DeployError::Unhealthy {
            target: Some(target),
            detail,
        })
    }

    /// The front is the route while ntfy sleeps: a valid health body at any
    /// status settles it. A foreign listener with a plain 503 does not.
    fn wait_front(&self, target: SocketAddr) -> Result<HealthReply, DeployError> {
        let attempts = self.retry.attempts.max(1);
        let mut detail = String::from("no attempt");
        for attempt in 0..attempts {
            match self.probe.get(target) {
                Ok(reply) if reply.is_healthy() || reply.is_asleep() => return Ok(reply),
                Ok(reply) => detail = format!("HTTP {}", reply.code),
                Err(error) => detail = error,
            }
            if attempt + 1 < attempts && !self.retry.interval.is_zero() {
                std::thread::sleep(self.retry.interval);
            }
        }
        Err(DeployError::Unhealthy {
            target: Some(target),
            detail,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyState {
    Planned,
    Reused,
    Recreated,
    /// A native root: the route is the edge listener, no container exists.
    Routed,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub summary: PlanSummary,
    pub health: Option<u16>,
    pub asleep: bool,
    pub state: ApplyState,
    pub commands: Vec<String>,
    pub notes: Vec<String>,
    /// Conditions that changed the decision without failing the run.
    pub warning: Vec<String>,
    pub dry_run: bool,
}

pub(crate) struct InspectInfo {
    pub running: bool,
    pub image: String,
    pub image_id: String,
    pub env: Vec<String>,
    pub port_bindings: Vec<(String, String)>,
    pub restart: String,
    pub readonly: bool,
    pub cap_drop: Vec<String>,
    pub security_opt: Vec<String>,
    pub tmpfs: Vec<String>,
    pub log_driver: String,
}

impl InspectInfo {
    fn matches(&self, plan: &Plan<'_>, local_image: Option<&str>) -> bool {
        self.running
            && image_matches(&self.image, &plan.summary.image)
            && image_content_matches(&self.image_id, local_image)
            && self.env.iter().any(|value| value == &plan.summary.env[0])
            && self.env.iter().any(|value| value == &plan.summary.env[1])
            && self.port_bindings.iter().any(|(host, port)| {
                plan.host_allowed(host) && port == &plan.summary.port.to_string()
            })
            && self.restart == "unless-stopped"
            && self.readonly
            && self
                .cap_drop
                .iter()
                .any(|value| value.eq_ignore_ascii_case("ALL"))
            && self
                .security_opt
                .iter()
                .any(|value| value.starts_with("no-new-privileges"))
            && self.tmpfs.iter().any(|value| value == "/tmp")
            && (self.log_driver == "k8s-file" || self.log_driver == "json-file")
    }
}

fn image_matches(actual: &str, wanted: &str) -> bool {
    if actual == wanted {
        return true;
    }
    let last = wanted.rsplit('/').next().unwrap_or(wanted);
    !last.contains(':') && actual == format!("{wanted}:latest")
}

fn image_content_matches(container_id: &str, local_id: Option<&str>) -> bool {
    match local_id {
        Some(local) => same_image_id(container_id, local),
        None => false,
    }
}

fn same_image_id(actual: &str, wanted: &str) -> bool {
    let a = normalize_id(actual);
    let b = normalize_id(wanted);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let short = a.len().min(b.len());
    short >= 12 && (a.starts_with(&b) || b.starts_with(&a))
}

fn normalize_id(id: &str) -> String {
    id.trim().trim_start_matches("sha256:").to_ascii_lowercase()
}

pub(crate) fn parse_inspect(text: &str) -> Option<InspectInfo> {
    let value: Value = serde_json::from_str(text).ok()?;
    let object = if let Some(array) = value.as_array() {
        array.first()?.as_object()?
    } else {
        value.as_object()?
    };
    let state = object.get("State")?;
    let config = object.get("Config");
    let host = object.get("HostConfig");
    let image = object
        .get("ImageName")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .or_else(|| config.and_then(|c| c.get("Image")).and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    let image_id = object
        .get("Image")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let env = config
        .and_then(|c| c.get("Env"))
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let port_bindings = host
        .and_then(|h| h.get("PortBindings"))
        .and_then(|p| p.get(INSPECT_PORT_KEY))
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .map(|entry| {
                    (
                        entry
                            .get("HostIp")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        entry
                            .get("HostPort")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let restart = host
        .and_then(|h| h.get("RestartPolicy"))
        .and_then(|r| r.get("Name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let readonly = host
        .and_then(|h| h.get("ReadonlyRootfs"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let cap_drop = host
        .and_then(|h| h.get("CapDrop"))
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let security_opt = host
        .and_then(|h| h.get("SecurityOpt"))
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let tmpfs = host
        .and_then(|h| h.get("Tmpfs"))
        .and_then(Value::as_object)
        .map(|values| values.keys().cloned().collect())
        .unwrap_or_default();
    let log_driver = host
        .and_then(|h| h.get("LogConfig"))
        .and_then(|config| config.get("Type"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Some(InspectInfo {
        running: state
            .get("Running")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        image,
        image_id,
        env,
        port_bindings,
        restart,
        readonly,
        cap_drop,
        security_opt,
        tmpfs,
        log_driver,
    })
}

fn clip(text: &str, limit: usize) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= limit {
        return trimmed.to_string();
    }
    let mut cut = limit;
    while cut > 0 && !trimmed.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}...", &trimmed[..cut])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DeployConfig;
    use crate::test_support::{FakeProbe, FakeRunner};
    use std::net::Ipv4Addr;

    fn serve_health(body: &'static str) -> u16 {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 1024];
            let _ = stream.read(&mut buffer);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        });
        port
    }

    fn native_config(active: &str) -> DeployConfig {
        let text = format!(
            r#"{{
  "version": 1,
  "active": "{active}",
  "profiles": [
    {{ "id": "tailscale", "kind": "proxy", "url": "https://ntfy.example.ts.net", "target": "127.0.0.1:8810" }},
    {{ "id": "vpn", "kind": "direct", "interface": "NordLynx", "port": 8810 }}
  ],
  "container": {{ "name": "ntfy", "image": "localhost/ntfy:server", "cacheVolume": "ntfy-cache" }}
}}"#
        );
        DeployConfig::parse_text(&text).unwrap()
    }

    fn container_config() -> DeployConfig {
        DeployConfig::parse_text(
            r#"{
  "version": 1,
  "active": "tailscale",
  "profiles": [
    { "id": "tailscale", "kind": "proxy", "url": "https://ntfy.example.ts.net", "target": "127.0.0.1:8810" },
    { "id": "vpn", "kind": "direct", "interface": "NordLynx", "port": 8810 }
  ],
  "container": { "name": "ntfy", "image": "localhost/ntfy:server", "cacheVolume": "ntfy-cache" }
}"#,
        )
        .unwrap()
    }

    fn inspect(config: &DeployConfig, running: bool, extra_env: bool, image_id: &str) -> String {
        inspect_at(config, running, extra_env, image_id, "127.0.0.1", true)
    }

    fn inspect_at(
        config: &DeployConfig,
        running: bool,
        extra_env: bool,
        image_id: &str,
        host: &str,
        hardening: bool,
    ) -> String {
        let mut env = vec!["container=podman".to_string()];
        if extra_env {
            env.push("NTFY_BASE_URL=https://ntfy.example.ts.net".to_string());
            env.push("NTFY_BEHIND_PROXY=true".to_string());
        }
        let mut host_config = serde_json::json!({
            "PortBindings": {
                "8080/tcp": [{ "HostIp": host, "HostPort": "8810" }]
            },
            "RestartPolicy": { "Name": "unless-stopped" },
            "ReadonlyRootfs": true
        });
        if hardening {
            host_config["CapDrop"] = serde_json::json!(["ALL"]);
            host_config["SecurityOpt"] = serde_json::json!(["no-new-privileges"]);
            host_config["Tmpfs"] = serde_json::json!({ "/tmp": "" });
            host_config["LogConfig"] = serde_json::json!({ "Type": "k8s-file", "Config": {} });
        }
        let mut entry = serde_json::json!({
            "ImageName": config.container.as_ref().unwrap().image,
            "State": { "Running": running },
            "Config": { "Env": env, "Image": config.container.as_ref().unwrap().image },
            "HostConfig": host_config
        });
        if !image_id.is_empty() {
            entry["Image"] = serde_json::Value::String(image_id.to_string());
        }
        serde_json::json!([entry]).to_string()
    }

    fn deployer(
        runner: Arc<FakeRunner>,
        probe: Arc<FakeProbe>,
        platform: Platform,
        backend: Backend,
    ) -> Deployer {
        Deployer::new(
            runner,
            probe,
            platform,
            backend,
            HealthRetry {
                attempts: 3,
                interval: Duration::ZERO,
            },
        )
    }

    fn native() -> Backend {
        Backend::Native {
            front: "127.0.0.1:8810".parse().unwrap(),
        }
    }

    #[test]
    fn the_probe_reads_the_health_body() {
        let port = serve_health("{\"healthy\":true,\"role\":\"active\"}");
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let reply = TcpHealth::new().get(address).unwrap();
        assert_eq!(reply.code, 200);
        assert!(reply.is_healthy());
    }

    #[test]
    fn a_503_with_healthy_false_is_the_asleep_front() {
        let asleep = HealthReply {
            code: 503,
            body: "{\"healthy\":false}".to_string(),
        };
        assert!(asleep.is_asleep());
        let unavailable = HealthReply {
            code: 503,
            body: "ntfy is asleep; retry later".to_string(),
        };
        assert!(!unavailable.is_asleep());
    }

    #[test]
    fn a_native_direct_plan_names_the_interface_addresses() {
        let config = native_config("vpn");
        let plan = Plan::new(&config, Platform::Windows, native()).unwrap();
        assert_eq!(plan.summary.interface.as_deref(), Some("NordLynx"));
        assert_eq!(plan.summary.kind, "direct");
        // The test host does not have NordLynx; the plan reports no address
        // rather than inventing one.
        if plan.summary.addresses.is_empty() {
            assert!(plan.probe.is_none());
            assert!(plan.summary.url.is_none());
        }
    }

    #[test]
    fn a_native_direct_apply_without_an_address_exits_3() {
        let config = native_config("vpn");
        let deployer = deployer(
            Arc::new(FakeRunner::new()),
            Arc::new(FakeProbe::always(200)),
            Platform::Windows,
            native(),
        );
        if Plan::new(&config, Platform::Windows, native())
            .unwrap()
            .probe
            .is_none()
        {
            let error = deployer.apply(&config, false).unwrap_err();
            assert_eq!(error.exit_code(), 3);
        }
    }

    #[test]
    fn a_native_proxy_apply_accepts_the_asleep_front() {
        let config = native_config("tailscale");
        let deployer = deployer(
            Arc::new(FakeRunner::new()),
            Arc::new(FakeProbe::always_body(503, "{\"healthy\":false}")),
            Platform::Windows,
            native(),
        );
        let report = deployer.apply(&config, false).unwrap();
        assert_eq!(report.state, ApplyState::Routed);
        assert!(report.asleep);
        assert_eq!(report.health, Some(503));
        assert!(report.commands.is_empty());
    }

    #[test]
    fn a_native_dry_run_prints_the_edge_and_runs_nothing() {
        let config = native_config("tailscale");
        let runner = Arc::new(FakeRunner::new());
        let deployer = deployer(
            runner.clone(),
            Arc::new(FakeProbe::always(200)),
            Platform::Windows,
            native(),
        );
        let report = deployer.apply(&config, true).unwrap();
        assert!(report.dry_run);
        assert!(report
            .commands
            .iter()
            .any(|line| line.contains("forwarder: 127.0.0.1:8810")));
        assert_eq!(runner.count(), 0);
    }

    #[test]
    fn a_direct_profile_is_refused_on_a_container_root() {
        let config = container_config();
        let mut config = config;
        config.network.active = "vpn".to_string();
        let error = Plan::new(&config, Platform::Linux, Backend::Container).unwrap_err();
        assert!(error.message().contains("native relay edge"), "{error}");
    }

    #[test]
    fn a_linux_container_publishes_loopback() {
        let config = container_config();
        let plan = Plan::new(&config, Platform::Linux, Backend::Container).unwrap();
        assert_eq!(plan.summary.publish, "127.0.0.1:8810:8080");
        assert!(plan
            .run_command()
            .args
            .contains(&"127.0.0.1:8810:8080".to_string()));
    }

    #[test]
    fn a_matching_healthy_container_is_reused() {
        let config = container_config();
        let id = "6c7427154d80501f7d6e4a467ed1ca369af28e4a1c2c2603640e0a71f83fea33";
        let runner = Arc::new(FakeRunner::with_inspect(&inspect(&config, true, true, id)));
        runner.set_image_id(id);
        let probe = Arc::new(FakeProbe::always(200));
        let deployer = deployer(runner.clone(), probe, Platform::Linux, Backend::Container);
        let report = deployer.apply(&config, false).unwrap();
        assert_eq!(report.state, ApplyState::Reused);
        assert!(report.commands.is_empty());
    }

    #[test]
    fn a_mismatched_container_is_recreated_with_the_proxy_env() {
        let config = container_config();
        let runner = Arc::new(FakeRunner::with_inspect(&inspect(&config, true, false, "")));
        let probe = Arc::new(FakeProbe::always(200));
        let deployer = deployer(runner.clone(), probe, Platform::Linux, Backend::Container);
        let report = deployer.apply(&config, false).unwrap();
        assert_eq!(report.state, ApplyState::Recreated);
        let calls = runner.calls();
        let run = calls
            .iter()
            .find(|(_, args)| args.first().map(String::as_str) == Some("run"))
            .expect("run call");
        assert!(run
            .1
            .contains(&"NTFY_BASE_URL=https://ntfy.example.ts.net".to_string()));
        assert!(run.1.contains(&"NTFY_BEHIND_PROXY=true".to_string()));
        assert!(run.1.contains(&"127.0.0.1:8810:8080".to_string()));
        assert!(run.1.contains(&"--log-driver=k8s-file".to_string()));
    }

    #[test]
    fn an_unhealthy_apply_maps_to_exit_3() {
        let config = container_config();
        let deployer = deployer(
            Arc::new(FakeRunner::with_inspect(&inspect(&config, true, true, ""))),
            Arc::new(FakeProbe::always(503)),
            Platform::Linux,
            Backend::Container,
        );
        let error = deployer.apply(&config, false).unwrap_err();
        assert_eq!(error.exit_code(), 3);
    }

    #[test]
    fn invalid_config_maps_to_exit_2() {
        let error = DeployError::from(DeployConfig::parse_text("{}").unwrap_err());
        assert_eq!(error.exit_code(), 2);
    }
}
