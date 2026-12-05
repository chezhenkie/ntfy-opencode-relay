//! `ntfy-deploy status`: config, the backend, health, and the active listener.
//!
//! Exit 0 when the container runs, loopback health is 200, and the rules the
//! mode requires are present; exit 3 otherwise. A native root has no container
//! and reports the front: a 200 with `"healthy":true` is awake, a 503 with
//! `"healthy":false` is asleep, and both are healthy routes for the mode. A
//! platform command that cannot run is exit 4.

use crate::backend::Backend;
use crate::config::DeployConfig;
use crate::deploy::{parse_inspect, DeployError, HealthProbe, HealthReply, Plan, PlanSummary};
use crate::platform::{
    host_address_probe, listener_probe, netsh_show, parse_addresses, parse_portproxy_show,
    route_faults, Platform, PlatformCommand, PortproxyEntry, RouteFault,
};
use crate::runner::CommandRunner;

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

#[derive(Debug, Clone)]
pub struct StatusReport {
    pub summary: PlanSummary,
    /// None on a native root: the relay owns the child and the front.
    pub container: Option<ContainerState>,
    pub health: Option<u16>,
    /// The native front answered 503 with `"healthy":false`.
    pub asleep: bool,
    pub listeners: Vec<String>,
    pub active_portproxy: Vec<PortproxyEntry>,
    /// Rows that the table names but the host does not back with a socket.
    pub portproxy_notes: Vec<String>,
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
    let mut info = None;
    let health_reply = if plan.backend.is_native() {
        probe.get(plan.probe).ok()
    } else {
        let args = vec!["inspect".to_string(), config.container.name.clone()];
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
        info = inspected;
        probe.get(plan.probe).ok()
    };
    let health = health_reply.as_ref().map(|reply| reply.code);
    let asleep = health_reply.as_ref().is_some_and(HealthReply::is_asleep);
    let health_ok = match plan.backend {
        Backend::Container => health_reply.as_ref().is_some_and(HealthReply::is_healthy),
        Backend::Native { .. } => health_reply
            .as_ref()
            .is_some_and(|reply| reply.is_healthy() || reply.is_asleep()),
    };

    let mut listeners = Vec::new();
    let mut active_portproxy = Vec::new();
    let mut portproxy_notes = Vec::new();
    let mut rules_ok = true;
    match platform {
        Platform::Windows => {
            let command = netsh_show();
            let output = runner.run(command.program, &command.args)?;
            if output.status != 0 {
                return Err(DeployError::platform(
                    "netsh",
                    format!(
                        "portproxy show failed with exit {}: {}",
                        output.status,
                        output.stderr.trim()
                    ),
                ));
            }
            active_portproxy = parse_portproxy_show(&output.stdout)
                .into_iter()
                .filter(|entry| entry.listen_port == config.port)
                .collect();
            listeners = active_portproxy.iter().map(ToString::to_string).collect();
            rules_ok = plan
                .portproxy
                .iter()
                .all(|expected| active_portproxy.contains(expected));
            if plan.backend.is_native() {
                let socket_addresses = probe_addresses(runner, listener_probe(config.port))?;
                let host_addresses = probe_addresses(runner, host_address_probe())?;
                let faults = route_faults(
                    &plan.portproxy,
                    &active_portproxy,
                    &socket_addresses,
                    &host_addresses,
                );
                if !faults.is_empty() {
                    rules_ok = false;
                    portproxy_notes = faults.iter().map(RouteFault::line).collect();
                }
            }
        }
        Platform::Linux => match &info {
            Some(info) => {
                for (host, port) in &info.port_bindings {
                    let address = if host.is_empty() {
                        "all"
                    } else {
                        host.as_str()
                    };
                    listeners.push(format!("{address}:{port}"));
                }
                rules_ok = info.port_bindings.iter().any(|(host, port)| {
                    plan.host_allowed(host) && port == &config.port.to_string()
                });
            }
            None => {
                if let Some(front) = plan.backend.front() {
                    listeners.push(front.to_string());
                }
            }
        },
    }

    let ok = match plan.backend {
        Backend::Container => {
            container.as_ref().is_some_and(ContainerState::is_running) && health_ok && rules_ok
        }
        Backend::Native { .. } => health_ok && rules_ok,
    };
    Ok(StatusReport {
        summary: plan.summary(),
        container,
        health,
        asleep,
        listeners,
        active_portproxy,
        portproxy_notes,
        ok,
    })
}

/// Runs one address-listing probe. A probe that cannot run is a platform
/// failure, not an absent address.
fn probe_addresses(
    runner: &dyn CommandRunner,
    command: PlatformCommand,
) -> Result<Vec<String>, DeployError> {
    let output = runner.run(command.program, &command.args)?;
    if output.status != 0 {
        return Err(DeployError::platform(
            command.program,
            format!(
                "`{command}` failed with exit {}: {}",
                output.status,
                output.stderr.trim()
            ),
        ));
    }
    Ok(parse_addresses(&output.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DeployConfig;
    use crate::test_support::{FakeProbe, FakeRunner};

    const SHOW_LOOPBACK: &str = "
Listen on ipv4:             Connect to ipv6:

Address         Port        Address         Port
--------------- ----------  --------------- ----------
127.0.0.1       8810        ::1             8810
";

    const SHOW_BOTH: &str = "
Listen on ipv4:             Connect to ipv6:

Address         Port        Address         Port
--------------- ----------  --------------- ----------
127.0.0.1       8810        ::1             8810
100.64.0.10     8810        ::1             8810
";

    fn config(mode: &str, base_url: &str) -> DeployConfig {
        let data = format!(
            r#"{{
  "version": 1,
  "mode": "{mode}",
  "baseUrl": "{base_url}",
  "behindProxy": {},
  "port": 8810,
  "container": {{
    "name": "ntfy",
    "image": "localhost/ntfy:server",
    "cacheVolume": "ntfy-cache"
  }},
  "vpn": {{ "ip": "100.64.0.10" }}
}}"#,
            mode == "proxy"
        );
        DeployConfig::parse_text(&data).unwrap()
    }

    fn native(front: &str) -> Backend {
        Backend::Native {
            front: front.parse().unwrap(),
        }
    }

    fn set_route(runner: &FakeRunner, listeners: &str, addresses: &str) {
        runner.set_stdout("listeners", listeners);
        runner.set_stdout("addresses", addresses);
    }

    fn inspect(running: bool) -> String {
        serde_json::json!([{
            "ImageName": "localhost/ntfy:server",
            "State": { "Running": running },
            "Config": { "Env": [], "Image": "localhost/ntfy:server" },
            "HostConfig": {
                "PortBindings": {
                    "8080/tcp": [{ "HostIp": "0.0.0.0", "HostPort": "8810" }]
                },
                "RestartPolicy": { "Name": "unless-stopped" },
                "ReadonlyRootfs": true
            }
        }])
        .to_string()
    }

    #[test]
    fn proxy_status_is_ok_when_health_and_loopback_rule_match() {
        let runner = FakeRunner::with_inspect(&inspect(true));
        runner.set_show(SHOW_LOOPBACK);
        let report = gather(
            &runner,
            &FakeProbe::always(200),
            Platform::Windows,
            &config("proxy", "https://ntfy.example.ts.net"),
            Backend::Container,
        )
        .unwrap();
        assert!(report.ok);
        assert_eq!(report.container.as_ref().unwrap().label(), "running");
        assert_eq!(report.health, Some(200));
        assert_eq!(report.listeners.len(), 1);
    }

    #[test]
    fn a_200_with_healthy_false_is_unhealthy() {
        let runner = FakeRunner::with_inspect(&inspect(true));
        runner.set_show(SHOW_LOOPBACK);
        let report = gather(
            &runner,
            &FakeProbe::always_body(200, "{\"healthy\":false,\"role\":\"active\"}"),
            Platform::Windows,
            &config("proxy", "https://ntfy.example.ts.net"),
            Backend::Container,
        )
        .unwrap();
        assert_eq!(report.health, Some(200));
        assert!(report.container.as_ref().unwrap().is_running());
        assert!(!report.ok, "a 200 with healthy:false is not a healthy gate");
    }

    #[test]
    fn a_200_without_a_healthy_true_body_is_unhealthy() {
        let runner = FakeRunner::with_inspect(&inspect(true));
        runner.set_show(SHOW_LOOPBACK);
        let report = gather(
            &runner,
            &FakeProbe::always_body(200, "ok"),
            Platform::Windows,
            &config("proxy", "https://ntfy.example.ts.net"),
            Backend::Container,
        )
        .unwrap();
        assert!(!report.ok);
    }

    #[test]
    fn vpn_status_reports_a_missing_vpn_rule() {
        let runner = FakeRunner::with_inspect(&inspect(true));
        runner.set_show(SHOW_LOOPBACK);
        let report = gather(
            &runner,
            &FakeProbe::always(200),
            Platform::Windows,
            &config("vpn", "http://100.64.0.10:8810"),
            Backend::Container,
        )
        .unwrap();
        assert!(!report.ok);
        assert_eq!(report.active_portproxy.len(), 1);
    }

    #[test]
    fn an_absent_container_is_unhealthy() {
        let runner = FakeRunner::with_show(SHOW_LOOPBACK);
        let report = gather(
            &runner,
            &FakeProbe::always(503),
            Platform::Windows,
            &config("proxy", "https://ntfy.example.ts.net"),
            Backend::Container,
        )
        .unwrap();
        assert!(!report.ok);
        assert_eq!(report.container, Some(ContainerState::Absent));
        assert_eq!(report.health, Some(503));
    }

    #[test]
    fn a_stopped_container_reports_its_image() {
        let runner = FakeRunner::with_inspect(&inspect(false));
        runner.set_show(SHOW_LOOPBACK);
        let report = gather(
            &runner,
            &FakeProbe::always(503),
            Platform::Windows,
            &config("proxy", "https://ntfy.example.ts.net"),
            Backend::Container,
        )
        .unwrap();
        assert!(!report.ok);
        let container = report.container.as_ref().unwrap();
        assert_eq!(container.label(), "stopped");
        assert_eq!(container.image(), Some("localhost/ntfy:server"));
    }

    #[test]
    fn netsh_failure_is_exit_4() {
        let runner = FakeRunner::with_inspect(&inspect(true));
        runner.fail_on("show", 1);
        let error = gather(
            &runner,
            &FakeProbe::always(200),
            Platform::Windows,
            &config("proxy", "https://ntfy.example.ts.net"),
            Backend::Container,
        )
        .unwrap_err();
        assert_eq!(error.exit_code(), 4);
    }

    #[test]
    fn linux_status_lists_the_publish_binding() {
        let runner = FakeRunner::with_inspect(&inspect(true));
        let report = gather(
            &runner,
            &FakeProbe::always(200),
            Platform::Linux,
            &config("lan", "http://192.168.1.20:8810"),
            Backend::Container,
        )
        .unwrap();
        assert!(report.ok);
        assert_eq!(report.listeners, vec!["0.0.0.0:8810".to_string()]);
        assert!(report.active_portproxy.is_empty());
    }

    #[test]
    fn a_linux_proxy_status_rejects_a_wildcard_binding() {
        let runner = FakeRunner::with_inspect(&inspect(true));
        let report = gather(
            &runner,
            &FakeProbe::always(200),
            Platform::Linux,
            &config("proxy", "https://ntfy.example.ts.net"),
            Backend::Container,
        )
        .unwrap();
        assert!(!report.ok);
        assert_eq!(report.listeners, vec!["0.0.0.0:8810".to_string()]);
    }

    #[test]
    fn status_plan_summary_names_the_mode_and_publish() {
        let runner = FakeRunner::with_inspect(&inspect(true));
        let report = gather(
            &runner,
            &FakeProbe::always(200),
            Platform::Linux,
            &config("proxy", "https://ntfy.example.ts.net"),
            Backend::Container,
        )
        .unwrap();
        assert_eq!(report.summary.mode.as_str(), "proxy");
        assert_eq!(report.summary.publish, "127.0.0.1:8810:8080");
    }

    #[test]
    fn a_native_status_reports_the_asleep_front_without_podman() {
        let runner = FakeRunner::with_show(SHOW_LOOPBACK);
        set_route(&runner, "127.0.0.1\n::1\n", "127.0.0.1\n");
        let report = gather(
            &runner,
            &FakeProbe::always_body(503, "{\"healthy\":false}"),
            Platform::Windows,
            &config("proxy", "https://ntfy.example.ts.net"),
            native("[::1]:8810"),
        )
        .unwrap();
        assert!(report.ok);
        assert!(report.asleep);
        assert_eq!(report.health, Some(503));
        assert_eq!(report.container, None);
        assert_eq!(report.summary.publish, "[::1]:8810");
        assert!(report.portproxy_notes.is_empty());
        assert!(runner
            .calls()
            .iter()
            .all(|(program, _)| program != "podman"));
    }

    #[test]
    fn a_native_vpn_status_names_the_missing_mesh_rule() {
        let runner = FakeRunner::with_show(SHOW_LOOPBACK);
        set_route(&runner, "127.0.0.1\n", "127.0.0.1\n100.64.0.10\n");
        let report = gather(
            &runner,
            &FakeProbe::always(200),
            Platform::Windows,
            &config("vpn", "http://100.64.0.10:8810"),
            native("[::1]:8810"),
        )
        .unwrap();
        assert!(!report.ok);
        assert_eq!(report.active_portproxy.len(), 1);
        assert_eq!(
            report.portproxy_notes,
            vec!["100.64.0.10:8810 -> ::1:8810 rule missing".to_string()]
        );
    }

    #[test]
    fn a_native_rule_without_its_listener_is_unhealthy() {
        let runner = FakeRunner::with_show(SHOW_BOTH);
        set_route(&runner, "127.0.0.1\n", "127.0.0.1\n100.64.0.10\n");
        let report = gather(
            &runner,
            &FakeProbe::always(200),
            Platform::Windows,
            &config("vpn", "http://100.64.0.10:8810"),
            native("[::1]:8810"),
        )
        .unwrap();
        assert!(!report.ok);
        assert_eq!(
            report.portproxy_notes,
            vec!["100.64.0.10:8810 -> ::1:8810 rule only, no listener".to_string()]
        );
    }

    #[test]
    fn a_native_expected_address_that_is_absent_is_unhealthy() {
        let runner = FakeRunner::with_show(SHOW_BOTH);
        set_route(&runner, "127.0.0.1\n", "127.0.0.1\n");
        let report = gather(
            &runner,
            &FakeProbe::always(200),
            Platform::Windows,
            &config("vpn", "http://100.64.0.10:8810"),
            native("[::1]:8810"),
        )
        .unwrap();
        assert!(!report.ok);
        assert_eq!(
            report.portproxy_notes,
            vec!["100.64.0.10:8810 -> ::1:8810 address absent".to_string()]
        );
    }

    #[test]
    fn a_linux_native_status_lists_the_front() {
        let runner = FakeRunner::new();
        let report = gather(
            &runner,
            &FakeProbe::always(200),
            Platform::Linux,
            &config("lan", "http://192.168.1.20:8810"),
            native("127.0.0.1:8810"),
        )
        .unwrap();
        assert!(report.ok);
        assert_eq!(report.listeners, vec!["127.0.0.1:8810".to_string()]);
        assert!(report.active_portproxy.is_empty());
        assert_eq!(runner.count(), 0);
    }

    #[test]
    fn a_native_status_with_no_front_answer_is_unhealthy() {
        let runner = FakeRunner::with_show(SHOW_LOOPBACK);
        set_route(&runner, "127.0.0.1\n", "127.0.0.1\n");
        let report = gather(
            &runner,
            &FakeProbe::always(500),
            Platform::Windows,
            &config("proxy", "https://ntfy.example.ts.net"),
            native("[::1]:8810"),
        )
        .unwrap();
        assert!(!report.ok);
        assert!(!report.asleep);
        assert_eq!(report.health, Some(500));
    }
}
