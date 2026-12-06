//! `ntfy-deploy status`: the active profile, its current address or forwarder,
//! the listener, and the application health.
//!
//! Exit 0 when the active profile is healthy, 3 when it is not. A native root
//! runs no podman and no netsh; the framework reads the interface table and
//! opens a TCP connection, nothing else.

use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use ntfy_relay_native::network::{Profile, ProxyUrl};

use crate::backend::Backend;
use crate::config::DeployConfig;
use crate::deploy::{parse_inspect, DeployError, HealthProbe, Plan, PlanSummary};
use crate::platform::Platform;
use crate::runner::CommandRunner;

const FORWARDER_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainerState {
    Running(String),
    Stopped(String),
    Absent,
}

impl ContainerState {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Running(_) => "running",
            Self::Stopped(_) => "stopped",
            Self::Absent => "absent",
        }
    }

    pub fn image(&self) -> Option<&str> {
        match self {
            Self::Running(image) | Self::Stopped(image) => Some(image),
            Self::Absent => None,
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running(_))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForwarderState {
    /// The public URL accepts a TCP connection.
    Reachable(String),
    Unreachable(String),
    /// A direct profile has no forwarder; the edge listener is the route.
    NotChecked,
}

impl ForwarderState {
    pub fn line(&self) -> Option<String> {
        match self {
            Self::Reachable(authority) => Some(format!("forwarder: {authority} reachable")),
            Self::Unreachable(authority) => Some(format!("forwarder: {authority} unreachable")),
            Self::NotChecked => None,
        }
    }

    pub fn ok(&self) -> bool {
        matches!(self, Self::Reachable(_) | Self::NotChecked)
    }
}

#[derive(Debug, Clone)]
pub struct StatusReport {
    pub summary: PlanSummary,
    pub container: Option<ContainerState>,
    pub health: Option<u16>,
    pub asleep: bool,
    /// One line per direct address, or the loopback target for a proxy.
    pub listeners: Vec<String>,
    pub forwarder: ForwarderState,
    pub notes: Vec<String>,
    pub ok: bool,
}

pub fn gather(
    runner: &dyn CommandRunner,
    probe: &dyn HealthProbe,
    platform: Platform,
    config: &DeployConfig,
    backend: Backend,
) -> Result<StatusReport, DeployError> {
    let plan = Plan::new(config, platform, backend)?;
    let mut container = None;
    match plan.backend {
        Backend::Native { .. } => gather_native(&plan, probe),
        Backend::Container => {
            let args = vec!["inspect".to_string(), plan.summary.container.clone()];
            let output = runner.run("podman", &args)?;
            let inspected = if output.status == 0 {
                parse_inspect(&output.stdout)
            } else {
                None
            };
            container = Some(match &inspected {
                Some(inspected) if inspected.running => {
                    ContainerState::Running(inspected.image.clone())
                }
                Some(inspected) => ContainerState::Stopped(inspected.image.clone()),
                None => ContainerState::Absent,
            });
            gather_container(&plan, probe, container.as_ref().unwrap())
        }
    }
    .map(|mut report| {
        if report.container.is_none() {
            report.container = container;
        }
        report
    })
}

fn gather_native(plan: &Plan<'_>, probe: &dyn HealthProbe) -> Result<StatusReport, DeployError> {
    let mut listeners = Vec::new();
    let mut notes = Vec::new();
    let mut health = None;
    let mut asleep = false;
    let mut health_ok = false;
    let mut listener_ok = false;
    let mut forwarder = ForwarderState::NotChecked;

    match plan.config.network.active_profile() {
        Some(Profile::Direct {
            interface, port, ..
        }) => {
            if plan.summary.addresses.is_empty() {
                notes.push(format!("interface {interface} has no current address"));
            }
            for ip in &plan.summary.addresses {
                let address = SocketAddr::new(*ip, *port);
                match probe.get(address) {
                    Ok(reply) if reply.is_healthy() || reply.is_asleep() => {
                        listeners.push(format!("{address} listening"));
                        listener_ok = true;
                        if health.is_none() {
                            health = Some(reply.code);
                            asleep = reply.is_asleep();
                            health_ok = reply.is_healthy() || reply.is_asleep();
                        }
                    }
                    Ok(reply) => {
                        listeners.push(format!("{address} answered HTTP {}", reply.code));
                        if health.is_none() {
                            health = Some(reply.code);
                        }
                    }
                    Err(error) => listeners.push(format!("{address} not listening: {error}")),
                }
            }
        }
        Some(Profile::Proxy { url, target, .. }) => {
            match probe.get(*target) {
                Ok(reply) if reply.is_healthy() || reply.is_asleep() => {
                    listeners.push(format!("{target} listening"));
                    health = Some(reply.code);
                    asleep = reply.is_asleep();
                    health_ok = true;
                    listener_ok = true;
                }
                Ok(reply) => {
                    listeners.push(format!("{target} answered HTTP {}", reply.code));
                    health = Some(reply.code);
                }
                Err(error) => listeners.push(format!("{target} not listening: {error}")),
            }
            forwarder = check_forwarder(url);
            if let ForwarderState::Unreachable(authority) = &forwarder {
                notes.push(format!(
                    "forwarder {authority} does not accept a connection"
                ));
            }
        }
        None => {
            return Err(DeployError::Config(crate::config::ConfigError::new(
                "config: the record has no active profile",
            )))
        }
    }

    let ok = health_ok && listener_ok && forwarder.ok();
    Ok(StatusReport {
        summary: plan.summary.clone(),
        container: None,
        health,
        asleep,
        listeners,
        forwarder,
        notes,
        ok,
    })
}

fn gather_container(
    plan: &Plan<'_>,
    probe: &dyn HealthProbe,
    container: &ContainerState,
) -> Result<StatusReport, DeployError> {
    let mut listeners = Vec::new();
    let mut notes = Vec::new();
    let Some(target) = plan.probe else {
        return Err(DeployError::Unhealthy {
            target: None,
            detail: "the container has no loopback target".to_string(),
        });
    };
    let (health, health_ok) = match probe.get(target) {
        Ok(reply) => {
            listeners.push(format!("{target} listening"));
            (Some(reply.code), reply.is_healthy())
        }
        Err(error) => {
            listeners.push(format!("{target} not listening: {error}"));
            (None, false)
        }
    };
    let forwarder = match plan.config.network.proxy_url() {
        Some(url) => check_forwarder(url),
        None => ForwarderState::NotChecked,
    };
    if let ForwarderState::Unreachable(authority) = &forwarder {
        notes.push(format!(
            "forwarder {authority} does not accept a connection"
        ));
    }
    let ok = container.is_running() && health_ok && forwarder.ok();
    Ok(StatusReport {
        summary: plan.summary.clone(),
        container: Some(container.clone()),
        health,
        asleep: false,
        listeners,
        forwarder,
        notes,
        ok,
    })
}

/// A generic forwarder check: resolve the public name and accept one TCP
/// connection. The client's forwarder, not the framework, owns the listener
/// and the certificate; a connect proves the public path exists.
fn check_forwarder(url: &str) -> ForwarderState {
    let Ok(parsed) = ProxyUrl::parse(url) else {
        return ForwarderState::Unreachable(url.to_string());
    };
    let authority = parsed.authority();
    let port = parsed.port();
    let addresses = match (parsed.host(), port).to_socket_addrs() {
        Ok(addresses) => addresses.collect::<Vec<_>>(),
        Err(error) => return ForwarderState::Unreachable(format!("{authority}: {error}")),
    };
    for address in addresses {
        if TcpStream::connect_timeout(&address, FORWARDER_TIMEOUT).is_ok() {
            return ForwarderState::Reachable(authority);
        }
    }
    ForwarderState::Unreachable(authority)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DeployConfig;
    use crate::deploy::{Plan, TcpHealth};
    use crate::test_support::{FakeProbe, FakeRunner};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn native_config(active: &str) -> DeployConfig {
        let text = format!(
            r#"{{
  "version": 1,
  "active": "{active}",
  "profiles": [
    {{ "id": "tailscale", "kind": "proxy", "url": "http://127.0.0.1:9", "target": "127.0.0.1:8810" }},
    {{ "id": "vpn", "kind": "direct", "interface": "NordLynx", "port": 8810 }}
  ],
  "container": {{ "name": "ntfy", "image": "localhost/ntfy:server", "cacheVolume": "ntfy-cache" }}
}}"#
        );
        DeployConfig::parse_text(&text).unwrap()
    }

    fn native() -> Backend {
        Backend::Native {
            front: "127.0.0.1:8810".parse().unwrap(),
        }
    }

    fn forwarder_listener() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(1) {
                let mut stream = stream.unwrap();
                let mut buffer = [0u8; 64];
                let _ = stream.read(&mut buffer);
                let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
            }
        });
        port
    }

    #[test]
    fn a_native_proxy_status_counts_the_target_and_the_forwarder() {
        let port = forwarder_listener();
        let config = DeployConfig::parse_text(&format!(
            r#"{{"version":1,"active":"p","profiles":[{{"id":"p","kind":"proxy","url":"http://127.0.0.1:{port}","target":"127.0.0.1:8810"}}]}}"#
        ))
        .unwrap();
        let report = gather(
            &FakeRunner::new(),
            &FakeProbe::always(200),
            Platform::Linux,
            &config,
            native(),
        )
        .unwrap();
        assert!(report.ok, "{report:?}");
        assert_eq!(
            report.forwarder,
            ForwarderState::Reachable(format!("127.0.0.1:{port}"))
        );
        assert_eq!(report.listeners, vec!["127.0.0.1:8810 listening"]);
    }

    #[test]
    fn a_closed_forwarder_is_unhealthy() {
        let port = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let config = DeployConfig::parse_text(&format!(
            r#"{{"version":1,"active":"p","profiles":[{{"id":"p","kind":"proxy","url":"http://127.0.0.1:{port}","target":"127.0.0.1:8810"}}]}}"#
        ))
        .unwrap();
        let report = gather(
            &FakeRunner::new(),
            &FakeProbe::always(200),
            Platform::Linux,
            &config,
            native(),
        )
        .unwrap();
        assert!(!report.forwarder.ok());
        assert!(!report.notes.is_empty());
    }

    #[test]
    fn an_absent_direct_interface_is_unhealthy_without_a_probe() {
        let config = native_config("vpn");
        let report = gather(
            &FakeRunner::new(),
            &FakeProbe::always(200),
            Platform::Linux,
            &config,
            native(),
        )
        .unwrap();
        if Plan::new(&config, Platform::Linux, native())
            .unwrap()
            .summary
            .addresses
            .is_empty()
        {
            assert!(!report.ok);
            assert!(report
                .notes
                .iter()
                .any(|note| note.contains("no current address")));
        }
    }

    #[test]
    fn a_native_container_status_runs_no_podman() {
        let runner = FakeRunner::new();
        let config = DeployConfig::parse_text(
            r#"{"version":1,"active":"p","profiles":[{"id":"p","kind":"proxy","url":"http://127.0.0.1:1","target":"127.0.0.1:8810"}]}"#,
        )
        .unwrap();
        let _ = gather(
            &runner,
            &TcpHealth::new(),
            Platform::Linux,
            &config,
            native(),
        );
        assert!(runner
            .calls()
            .iter()
            .all(|(program, _)| program != "podman"));
    }
}
