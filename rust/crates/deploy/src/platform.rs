//! Platform rules: the podman publish argument and the Windows portproxy.
//!
//! Pure functions only. The binary decides which platform it runs on and the
//! command runner performs the result; tests cover both platforms on any host.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crate::config::{ConfigError, DeployConfig, Mode};

/// Port ntfy listens on inside the container.
pub const CONTAINER_PORT: u16 = 8080;
/// Listen on ipv4: the Windows portproxy forwards to the IPv6 loopback the
/// container or the front listens on.
pub const LOOPBACK_ADDRESS: &str = "127.0.0.1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Linux,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
        }
    }
}

/// One executable command. The program is a literal name, never a shell line.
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortproxyEntry {
    pub listen_address: String,
    pub listen_port: u16,
    pub connect_address: String,
    pub connect_port: u16,
}

impl fmt::Display for PortproxyEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{} -> {}:{}",
            self.listen_address, self.listen_port, self.connect_address, self.connect_port
        )
    }
}

/// The podman `-p` value. Windows always publishes inside WSL; the Windows
/// portproxy, not the container binding, is the exposure boundary. Linux
/// selects the address that the mode needs.
pub fn publish_spec(platform: Platform, config: &DeployConfig) -> Result<String, ConfigError> {
    match platform {
        Platform::Windows => Ok(format!("{}:{CONTAINER_PORT}", config.port)),
        Platform::Linux => {
            match config.mode {
                // The relay always reaches ntfy through loopback; proxy mode
                // therefore binds loopback only.
                Mode::Proxy => Ok(format!(
                    "{LOOPBACK_ADDRESS}:{}:{CONTAINER_PORT}",
                    config.port
                )),
                // vpn and lan publish all interfaces so loopback health and the
                // relay stay reachable in every mode. Deny-all auth and the host
                // firewall bound the exposure.
                Mode::Vpn | Mode::Lan => Ok(format!("{}:{CONTAINER_PORT}", config.port)),
            }
        }
    }
}

/// The container shape publishes inside WSL, so the Windows portproxy connects
/// to the VM's IPv6 loopback. The native front supplies its own address.
pub fn container_target(config: &DeployConfig) -> SocketAddr {
    SocketAddr::from((Ipv6Addr::LOCALHOST, config.port))
}

/// Portproxy rules that must exist for the mode, forwarding to `target`. The
/// loopback listener stays in every mode; `vpn` adds the VPN listener and `lan`
/// adds the base URL host, so a phone on either network reaches the server.
/// The front and the container both listen on the deploy port.
pub fn expected_portproxy(config: &DeployConfig, target: SocketAddr) -> Vec<PortproxyEntry> {
    let mut entries = vec![PortproxyEntry {
        listen_address: LOOPBACK_ADDRESS.to_string(),
        listen_port: config.port,
        connect_address: target.ip().to_string(),
        connect_port: target.port(),
    }];
    let extra = if config.mode == Mode::Vpn {
        config.vpn_ip().map(|ip| ip.to_string())
    } else {
        config.lan_ip().map(|ip| ip.to_string())
    };
    if let Some(address) = extra {
        entries.push(PortproxyEntry {
            listen_address: address,
            listen_port: config.port,
            connect_address: target.ip().to_string(),
            connect_port: target.port(),
        });
    }
    entries
}

/// Listen addresses this config owns: the loopback listener, a stored VPN
/// address, and the current LAN host. A mode switch also passes the previous
/// config, so a row only that config owned is removed.
pub fn managed_addresses(config: &DeployConfig) -> Vec<String> {
    let mut addresses = vec![LOOPBACK_ADDRESS.to_string()];
    if let Some(vpn) = config.vpn_ip() {
        addresses.push(vpn.to_string());
    }
    if let Some(lan) = config.lan_ip() {
        addresses.push(lan.to_string());
    }
    addresses
}

/// Parses `netsh interface portproxy show v4tov6`. Header and separator lines
/// are skipped; a row is four whitespace-separated fields that start with an
/// IPv4 listener address and two valid ports.
pub fn parse_portproxy_show(text: &str) -> Vec<PortproxyEntry> {
    let mut entries = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() != 4 {
            continue;
        }
        if fields[0].parse::<Ipv4Addr>().is_err() {
            continue;
        }
        let (Ok(listen_port), Ok(connect_port)) =
            (fields[1].parse::<u16>(), fields[3].parse::<u16>())
        else {
            continue;
        };
        entries.push(PortproxyEntry {
            listen_address: fields[0].to_string(),
            listen_port,
            connect_address: fields[2].to_string(),
            connect_port,
        });
    }
    entries
}

/// Commands that turn `current` into `expected` for the addresses this tool
/// manages. Deletions run before additions. Unrelated rows are left alone.
pub fn portproxy_commands(
    current: &[PortproxyEntry],
    expected: &[PortproxyEntry],
    managed: &[String],
    port: u16,
) -> Vec<PlatformCommand> {
    let mut commands = Vec::new();
    for entry in current {
        if entry.listen_port != port || !managed.iter().any(|a| a == &entry.listen_address) {
            continue;
        }
        if !expected.contains(entry) {
            commands.push(netsh_delete(entry));
        }
    }
    for entry in expected {
        if !current.contains(entry) {
            commands.push(netsh_add(entry));
        }
    }
    commands
}

pub fn netsh_show() -> PlatformCommand {
    PlatformCommand {
        program: "netsh",
        args: vec![
            "interface".to_string(),
            "portproxy".to_string(),
            "show".to_string(),
            "v4tov6".to_string(),
        ],
    }
}

/// Windows: the addresses with a socket listening on `port`. iphlpsvc can hold
/// a portproxy row without the listener behind it after a VPN reconnect, so the
/// row alone does not prove the route.
pub fn listener_probe(port: u16) -> PlatformCommand {
    PlatformCommand {
        program: "powershell",
        args: vec![
            "-NoProfile".to_string(),
            "-NonInteractive".to_string(),
            "-Command".to_string(),
            format!(
                "Get-NetTCPConnection -State Listen -LocalPort {port} -ErrorAction SilentlyContinue | Select-Object -ExpandProperty LocalAddress"
            ),
        ],
    }
}

/// Windows: the IPv4 addresses assigned to this host. It separates a row whose
/// listener is missing from an address the VPN has not brought up yet.
pub fn host_address_probe() -> PlatformCommand {
    PlatformCommand {
        program: "powershell",
        args: vec![
            "-NoProfile".to_string(),
            "-NonInteractive".to_string(),
            "-Command".to_string(),
            "Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue | Select-Object -ExpandProperty IPAddress".to_string(),
        ],
    }
}

/// One canonical address per line; headers, blanks and duplicates are dropped.
pub fn parse_addresses(text: &str) -> Vec<String> {
    let mut addresses: Vec<String> = Vec::new();
    for line in text.lines() {
        let Ok(address) = line.trim().parse::<IpAddr>() else {
            continue;
        };
        let address = address.to_string();
        if !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    addresses
}

/// True when a socket listens on `address`. A wildcard covers every address.
pub fn listening_on(listeners: &[String], address: &str) -> bool {
    listeners
        .iter()
        .any(|listener| listener == address || listener == "0.0.0.0" || listener == "::")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteFaultKind {
    /// The row exists and the address is on the host, but nothing listens.
    RuleOnly,
    /// The listen address is not on this host.
    AddressAbsent,
    /// The row is missing while the address exists; a listener may still answer.
    RuleMissing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteFault {
    pub entry: PortproxyEntry,
    pub kind: RouteFaultKind,
}

impl RouteFault {
    pub fn line(&self) -> String {
        match self.kind {
            RouteFaultKind::RuleOnly => format!("{} rule only, no listener", self.entry),
            RouteFaultKind::AddressAbsent => format!("{} address absent", self.entry),
            RouteFaultKind::RuleMissing => format!("{} rule missing", self.entry),
        }
    }
}

/// Differences between the rows the mode requires and what the host actually
/// listens on. `active` is the table as netsh reports it.
pub fn route_faults(
    expected: &[PortproxyEntry],
    active: &[PortproxyEntry],
    listeners: &[String],
    host_addresses: &[String],
) -> Vec<RouteFault> {
    let mut faults = Vec::new();
    for entry in expected {
        let rule = active.contains(entry);
        let address = host_addresses
            .iter()
            .any(|host| host == &entry.listen_address);
        if !address {
            faults.push(RouteFault {
                entry: entry.clone(),
                kind: RouteFaultKind::AddressAbsent,
            });
        } else if !listening_on(listeners, &entry.listen_address) {
            let kind = if rule {
                RouteFaultKind::RuleOnly
            } else {
                RouteFaultKind::RuleMissing
            };
            faults.push(RouteFault {
                entry: entry.clone(),
                kind,
            });
        } else if !rule {
            faults.push(RouteFault {
                entry: entry.clone(),
                kind: RouteFaultKind::RuleMissing,
            });
        }
    }
    faults
}

/// Delete then add, in that order, so iphlpsvc creates the listener again.
pub fn portproxy_readd(entry: &PortproxyEntry) -> Vec<PlatformCommand> {
    vec![netsh_delete(entry), netsh_add(entry)]
}

fn netsh_delete(entry: &PortproxyEntry) -> PlatformCommand {
    PlatformCommand {
        program: "netsh",
        args: vec![
            "interface".to_string(),
            "portproxy".to_string(),
            "delete".to_string(),
            "v4tov6".to_string(),
            format!("listenaddress={}", entry.listen_address),
            format!("listenport={}", entry.listen_port),
        ],
    }
}

fn netsh_add(entry: &PortproxyEntry) -> PlatformCommand {
    PlatformCommand {
        program: "netsh",
        args: vec![
            "interface".to_string(),
            "portproxy".to_string(),
            "add".to_string(),
            "v4tov6".to_string(),
            format!("listenaddress={}", entry.listen_address),
            format!("listenport={}", entry.listen_port),
            format!("connectaddress={}", entry.connect_address),
            format!("connectport={}", entry.connect_port),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DeployConfig;

    const SHOW: &str = "
Listen on ipv4:             Connect to ipv6:

Address         Port        Address         Port
--------------- ----------  --------------- ----------
127.0.0.1       8810        ::1             8810
100.64.0.10   8810        ::1             8810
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

    #[test]
    fn windows_always_publishes_the_container_port() {
        for mode in ["proxy", "vpn", "lan"] {
            let base = match mode {
                "proxy" => "https://ntfy.example.ts.net",
                "vpn" => "http://100.64.0.10:8810",
                _ => "http://192.168.1.20:8810",
            };
            let config = config(mode, base);
            assert_eq!(
                publish_spec(Platform::Windows, &config).unwrap(),
                "8810:8080"
            );
        }
    }

    #[test]
    fn linux_publish_follows_the_mode() {
        let proxy = config("proxy", "https://ntfy.example.ts.net");
        assert_eq!(
            publish_spec(Platform::Linux, &proxy).unwrap(),
            "127.0.0.1:8810:8080"
        );
        let vpn = config("vpn", "http://100.64.0.10:8810");
        assert_eq!(publish_spec(Platform::Linux, &vpn).unwrap(), "8810:8080");
        let lan = config("lan", "http://192.168.1.20:8810");
        assert_eq!(publish_spec(Platform::Linux, &lan).unwrap(), "8810:8080");
    }

    fn rules(config: &DeployConfig) -> Vec<PortproxyEntry> {
        expected_portproxy(config, container_target(config))
    }

    #[test]
    fn expected_rules_follow_the_mode() {
        let proxy = config("proxy", "https://ntfy.example.ts.net");
        let expected = rules(&proxy);
        assert_eq!(expected.len(), 1);
        assert_eq!(expected[0].listen_address, "127.0.0.1");
        assert_eq!(expected[0].connect_address, "::1");

        let vpn = config("vpn", "http://100.64.0.10:8810");
        let expected = rules(&vpn);
        assert_eq!(expected.len(), 2);
        assert_eq!(expected[1].listen_address, "100.64.0.10");

        let lan = config("lan", "http://192.168.1.20:8810");
        let expected = rules(&lan);
        assert_eq!(expected.len(), 2);
        assert_eq!(expected[1].listen_address, "192.168.1.20");
    }

    #[test]
    fn a_lan_base_url_host_name_adds_no_row() {
        let lan = config("lan", "https://ntfy.example.internal");
        assert_eq!(rules(&lan).len(), 1);
        assert_eq!(
            managed_addresses(&lan),
            vec!["127.0.0.1".to_string(), "100.64.0.10".to_string()]
        );
    }

    #[test]
    fn show_output_parses_rows_and_skips_headers() {
        let entries = parse_portproxy_show(SHOW);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].listen_address, "127.0.0.1");
        assert_eq!(entries[1].listen_address, "100.64.0.10");
        assert_eq!(entries[1].connect_address, "::1");
    }

    #[test]
    fn proxy_removes_the_vpn_entry() {
        let proxy = config("proxy", "https://ntfy.example.ts.net");
        let commands = portproxy_commands(
            &parse_portproxy_show(SHOW),
            &rules(&proxy),
            &managed_addresses(&proxy),
            proxy.port,
        );
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].args[2], "delete");
        assert!(commands[0]
            .args
            .contains(&"listenaddress=100.64.0.10".to_string()));
    }

    #[test]
    fn vpn_adds_the_vpn_entry() {
        let vpn = config("vpn", "http://100.64.0.10:8810");
        let commands = portproxy_commands(
            &parse_portproxy_show(""),
            &rules(&vpn),
            &managed_addresses(&vpn),
            vpn.port,
        );
        assert_eq!(commands.len(), 2);
        assert!(commands.iter().all(|command| command.args[2] == "add"));
        assert!(commands.iter().any(|command| command
            .args
            .contains(&"listenaddress=100.64.0.10".to_string())));
    }

    #[test]
    fn lan_swaps_the_vpn_entry_for_the_lan_entry() {
        let lan = config("lan", "http://192.168.1.20:8810");
        let commands = portproxy_commands(
            &parse_portproxy_show(SHOW),
            &rules(&lan),
            &managed_addresses(&lan),
            lan.port,
        );
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0].args[2], "delete");
        assert!(commands[0]
            .args
            .contains(&"listenaddress=100.64.0.10".to_string()));
        assert_eq!(commands[1].args[2], "add");
        assert!(commands[1]
            .args
            .contains(&"listenaddress=192.168.1.20".to_string()));
    }

    #[test]
    fn a_previous_lan_entry_is_removed_outside_lan_mode() {
        let current = "127.0.0.1 8810 ::1 8810\n192.168.1.20 8810 ::1 8810\n";
        let vpn = config("vpn", "http://100.64.0.10:8810");
        let mut managed = managed_addresses(&vpn);
        managed.push("192.168.1.20".to_string());
        let commands = portproxy_commands(
            &parse_portproxy_show(current),
            &rules(&vpn),
            &managed,
            vpn.port,
        );
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0].args[2], "delete");
        assert!(commands[0]
            .args
            .contains(&"listenaddress=192.168.1.20".to_string()));
        assert_eq!(commands[1].args[2], "add");
        assert!(commands[1]
            .args
            .contains(&"listenaddress=100.64.0.10".to_string()));
    }

    #[test]
    fn a_matching_table_produces_no_commands() {
        let vpn = config("vpn", "http://100.64.0.10:8810");
        let commands = portproxy_commands(
            &parse_portproxy_show(SHOW),
            &rules(&vpn),
            &managed_addresses(&vpn),
            vpn.port,
        );
        assert!(commands.is_empty());
    }

    #[test]
    fn a_wrong_target_is_replaced() {
        let text = "127.0.0.1 8810 127.0.0.1 8810";
        let proxy = config("proxy", "https://ntfy.example.ts.net");
        let commands = portproxy_commands(
            &parse_portproxy_show(text),
            &rules(&proxy),
            &managed_addresses(&proxy),
            proxy.port,
        );
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0].args[2], "delete");
        assert_eq!(commands[1].args[2], "add");
    }

    #[test]
    fn addresses_parse_one_per_line_and_dedupe() {
        let text = "127.0.0.1\n\n100.64.0.10\n127.0.0.1\n::1\nnot an address\n";
        assert_eq!(
            parse_addresses(text),
            vec![
                "127.0.0.1".to_string(),
                "100.64.0.10".to_string(),
                "::1".to_string()
            ]
        );
    }

    #[test]
    fn the_listener_probe_names_the_deploy_port() {
        let command = listener_probe(8810);
        assert_eq!(command.program, "powershell");
        assert!(command.args[3].contains("Get-NetTCPConnection"));
        assert!(command.args[3].contains("-LocalPort 8810"));
        let hosts = host_address_probe();
        assert!(hosts.args[3].contains("Get-NetIPAddress"));
    }

    #[test]
    fn a_route_with_its_listener_has_no_fault() {
        let vpn = config("vpn", "http://100.64.0.10:8810");
        let expected = rules(&vpn);
        let faults = route_faults(
            &expected,
            &expected,
            &["127.0.0.1".to_string(), "100.64.0.10".to_string()],
            &["127.0.0.1".to_string(), "100.64.0.10".to_string()],
        );
        assert!(faults.is_empty());
    }

    #[test]
    fn a_wildcard_listener_covers_a_managed_address() {
        let proxy = config("proxy", "https://ntfy.example.ts.net");
        let expected = rules(&proxy);
        let faults = route_faults(
            &expected,
            &expected,
            &["0.0.0.0".to_string()],
            &["127.0.0.1".to_string()],
        );
        assert!(faults.is_empty());
    }

    #[test]
    fn a_row_without_its_listener_is_rule_only() {
        let vpn = config("vpn", "http://100.64.0.10:8810");
        let expected = rules(&vpn);
        let faults = route_faults(
            &expected,
            &expected,
            &["127.0.0.1".to_string()],
            &["127.0.0.1".to_string(), "100.64.0.10".to_string()],
        );
        assert_eq!(faults.len(), 1);
        assert_eq!(faults[0].kind, RouteFaultKind::RuleOnly);
        assert_eq!(
            faults[0].line(),
            "100.64.0.10:8810 -> ::1:8810 rule only, no listener"
        );
    }

    #[test]
    fn an_address_that_is_not_on_the_host_is_absent() {
        let vpn = config("vpn", "http://100.64.0.10:8810");
        let expected = rules(&vpn);
        let faults = route_faults(
            &expected,
            &expected,
            &["127.0.0.1".to_string()],
            &["127.0.0.1".to_string()],
        );
        assert_eq!(faults.len(), 1);
        assert_eq!(faults[0].kind, RouteFaultKind::AddressAbsent);
        assert!(faults[0].line().contains("address absent"));
    }

    #[test]
    fn a_missing_row_is_reported() {
        let proxy = config("proxy", "https://ntfy.example.ts.net");
        let expected = rules(&proxy);
        let faults = route_faults(
            &expected,
            &[],
            &["127.0.0.1".to_string()],
            &["127.0.0.1".to_string()],
        );
        assert_eq!(faults.len(), 1);
        assert_eq!(faults[0].kind, RouteFaultKind::RuleMissing);
    }

    #[test]
    fn a_repair_deletes_before_it_adds() {
        let proxy = config("proxy", "https://ntfy.example.ts.net");
        let commands = portproxy_readd(&rules(&proxy)[0]);
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0].args[2], "delete");
        assert_eq!(commands[1].args[2], "add");
        assert_eq!(commands[0].args[5], "listenport=8810");
    }
}
