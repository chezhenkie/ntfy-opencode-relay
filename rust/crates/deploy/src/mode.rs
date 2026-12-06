//! `ntfy-deploy init`, `mode` and `profile`: the profile record and the
//! operator's switch.
//!
//! Detection reads the host interface table and matches an address to the
//! interface that owns it, so the record stores the operating system's name,
//! never the address. A switch writes `active`; the relay edge reads it and
//! rebinds. No command writes host network state.

use std::io::Write;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;

use serde_json::Value;

use ntfy_relay_native::network::{self, Profile, ProxyUrl, Record};

use crate::config::{ConfigError, ContainerConfig, DeployConfig};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub kind: &'static str,
    pub detail: String,
    pub state: String,
}

impl Choice {
    pub fn line(&self, number: usize) -> String {
        format!(
            "{number}) {:<10} {}  [{}]",
            self.id, self.detail, self.state
        )
    }
}

pub const DEFAULT_PORT: u16 = 8810;

/// The switch target named on the command line. The tested names map to the
/// record's ids; an id that exists in the record wins.
pub fn resolve_name<'a>(config: &'a DeployConfig, name: &str) -> Option<&'a Profile> {
    if let Some(profile) = config
        .network
        .profiles
        .iter()
        .find(|profile| profile.id() == name)
    {
        return Some(profile);
    }
    match name {
        "nord" => config
            .network
            .profiles
            .iter()
            .find(|profile| profile.id() == "vpn"),
        _ => None,
    }
}

/// The menu: every profile, with the current state of the interface or target.
/// A profile whose interface is absent stays listed and unhealthy; the record
/// is the source of truth, not the current network.
pub fn menu(config: &DeployConfig) -> Vec<Choice> {
    config
        .network
        .profiles
        .iter()
        .map(|profile| match profile {
            Profile::Direct {
                id,
                interface,
                port,
            } => {
                let addresses = network::interface_addresses(interface).unwrap_or_default();
                let state = if addresses.is_empty() {
                    "interface absent".to_string()
                } else {
                    addresses
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let active = if id == &config.network.active {
                    "active"
                } else {
                    ""
                };
                Choice {
                    id: id.clone(),
                    kind: "direct",
                    detail: format!("{interface}:{port} {active}")
                        .trim_end()
                        .to_string(),
                    state,
                }
            }
            Profile::Proxy { id, url, target } => {
                let active = if id == &config.network.active {
                    "active"
                } else {
                    ""
                };
                Choice {
                    id: id.clone(),
                    kind: "proxy",
                    detail: format!("{url} -> {target} {active}").trim_end().to_string(),
                    state: "forwarder".to_string(),
                }
            }
        })
        .collect()
}

/// Writes the config, after proving the exact text parses and validates.
pub fn write_config(path: &Path, config: &DeployConfig) -> Result<(), ConfigError> {
    let mut text = config.to_json()?;
    text.push('\n');
    DeployConfig::parse_text(&text)?;
    std::fs::write(path, text).map_err(|error| {
        ConfigError::new(format!("config: cannot write {}: {error}", path.display()))
    })
}

/// Writes a config only when no record exists there. Creation is exclusive, so
/// two racing inits cannot both succeed.
pub fn write_new_config(path: &Path, config: &DeployConfig) -> Result<(), ConfigError> {
    let mut text = config.to_json()?;
    text.push('\n');
    DeployConfig::parse_text(&text)?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                ConfigError::new(format!("config: {} already exists", path.display()))
            } else {
                ConfigError::new(format!("config: cannot write {}: {error}", path.display()))
            }
        })?;
    file.write_all(text.as_bytes()).map_err(|error| {
        ConfigError::new(format!("config: cannot write {}: {error}", path.display()))
    })
}

/// The profile for `init --mode`. `base_url` supplies the public name for a
/// proxy profile, or the current address that names the interface for a direct
/// one. The stored record has the interface name, never the address.
pub fn profile_for_mode(
    mode: &str,
    base_url: &str,
    front_target: SocketAddr,
) -> Result<Profile, ConfigError> {
    match mode {
        "tailscale" => {
            let url =
                ProxyUrl::parse(base_url).map_err(|error| ConfigError::new(error.message()))?;
            if url.scheme() != "https" {
                return Err(ConfigError::new(
                    "config: the tailscale profile is a proxy and needs an https url",
                ));
            }
            Ok(Profile::Proxy {
                id: "tailscale".to_string(),
                url: base_url.to_string(),
                target: front_target,
            })
        }
        "nord" => direct_profile("vpn", base_url),
        "lan" => direct_profile("lan", base_url),
        other => Err(ConfigError::new(format!(
            "config: unknown mode {other}; use tailscale, nord, or lan"
        ))),
    }
}

fn direct_profile(id: &str, base_url: &str) -> Result<Profile, ConfigError> {
    let (ip, port) = direct_address(base_url)?;
    let interface = interface_for(ip).ok_or_else(|| {
        ConfigError::new(format!(
            "config: no up interface has {ip}; connect the network and rerun init"
        ))
    })?;
    Ok(Profile::Direct {
        id: id.to_string(),
        interface,
        port,
    })
}

fn direct_address(base_url: &str) -> Result<(IpAddr, u16), ConfigError> {
    let rest = base_url
        .strip_prefix("http://")
        .ok_or_else(|| ConfigError::new("config: a direct base URL must start with http://"))?;
    let rest = rest.split('/').next().unwrap_or(rest);
    let (host, port) = if let Some(stripped) = rest.strip_prefix('[') {
        let end = stripped.find(']').ok_or_else(|| {
            ConfigError::new("config: the base URL has an unterminated IPv6 host")
        })?;
        let host = &stripped[..end];
        let tail = &stripped[end + 1..];
        let port = tail
            .strip_prefix(':')
            .ok_or_else(|| ConfigError::new("config: the base URL needs a port"))?;
        (host, port)
    } else {
        rest.rsplit_once(':')
            .ok_or_else(|| ConfigError::new("config: the base URL needs a port"))?
    };
    let ip = host
        .parse::<IpAddr>()
        .map_err(|_| ConfigError::new("config: a direct base URL needs an address, not a name"))?;
    if ip.is_loopback() || ip.is_unspecified() {
        return Err(ConfigError::new(
            "config: a direct profile needs an interface address",
        ));
    }
    let port = port
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .ok_or_else(|| ConfigError::new("config: the base URL has an invalid port"))?;
    Ok((ip, port))
}

fn interface_for(ip: IpAddr) -> Option<String> {
    network::interface_name_for(ip)
}

/// The first record on a root that has none, plus the default container block.
pub fn initial(
    mode: &str,
    base_url: &str,
    front_target: SocketAddr,
) -> Result<DeployConfig, ConfigError> {
    let profile = profile_for_mode(mode, base_url, front_target)?;
    let network = record_from(vec![profile.clone()], &profile)?;
    Ok(DeployConfig {
        network,
        container: Some(ContainerConfig::default()),
    })
}

fn record_from(profiles: Vec<Profile>, active: &Profile) -> Result<Record, ConfigError> {
    let record = Record {
        version: 1,
        active: active.id().to_string(),
        profiles,
    };
    // Round-trip through the same parser the relay uses.
    Record::parse_text(&record.to_json()).map_err(ConfigError::from)
}

/// The live 0.7.4 file used `mode` and `baseUrl`. The migration keeps the
/// container block, builds the record from the values the operator supplies,
/// finds the interface that owns the address, and writes the record. It is a
/// config migration, not a runtime fallback.
pub fn migrate_text(
    text: &str,
    mode: &str,
    base_url: &str,
    front_target: SocketAddr,
) -> Result<DeployConfig, ConfigError> {
    let value: Value = serde_json::from_str(text)
        .map_err(|error| ConfigError::new(format!("config: invalid JSON: {error}")))?;
    if value.get("mode").is_none() || value.get("baseUrl").is_none() {
        return Err(ConfigError::new(
            "config: the old shape needs mode and baseUrl",
        ));
    }
    let profile = profile_for_mode(mode, base_url, front_target)?;
    let network = record_from(vec![profile.clone()], &profile)?;
    let container = match value.get("container") {
        None | Some(Value::Null) => Some(ContainerConfig::default()),
        Some(raw) => Some(
            serde_json::from_value::<ContainerConfig>(raw.clone()).map_err(|error| {
                ConfigError::new(format!("config: invalid container block: {error}"))
            })?,
        ),
    };
    Ok(DeployConfig { network, container })
}

/// Adds one profile to the record. The id and fields go through the parser, so
/// a new VPN is a data change with the same validation as the examples.
pub fn add_profile(
    config: &DeployConfig,
    id: &str,
    kind: &str,
    interface: Option<&str>,
    url: Option<&str>,
    port: Option<u16>,
    target: Option<SocketAddr>,
) -> Result<DeployConfig, ConfigError> {
    if config.network.profiles.iter().any(|p| p.id() == id) {
        return Err(ConfigError::new(format!(
            "config: profile {id} already exists"
        )));
    }
    let profile = match kind {
        "direct" => Profile::Direct {
            id: id.to_string(),
            interface: interface
                .ok_or_else(|| ConfigError::new("config: a direct profile needs --interface"))?
                .to_string(),
            port: port.unwrap_or(DEFAULT_PORT),
        },
        "proxy" => Profile::Proxy {
            id: id.to_string(),
            url: url
                .ok_or_else(|| ConfigError::new("config: a proxy profile needs --url"))?
                .to_string(),
            target: target.unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], DEFAULT_PORT))),
        },
        other => {
            return Err(ConfigError::new(format!(
                "config: kind must be direct or proxy, not {other}"
            )))
        }
    };
    let mut profiles = config.network.profiles.clone();
    profiles.push(profile);
    let active = config
        .network
        .active_profile()
        .cloned()
        .ok_or_else(|| ConfigError::new("config: the record has no active profile"))?;
    let mut next = config.clone();
    next.network = record_from(profiles, &active)?;
    Ok(next)
}

/// Removes one profile. The active profile and the last profile cannot be
/// removed; switch first, or add the replacement.
pub fn remove_profile(config: &DeployConfig, id: &str) -> Result<DeployConfig, ConfigError> {
    if config.network.active == id {
        return Err(ConfigError::new(
            "config: the active profile cannot be removed; switch first",
        ));
    }
    let profiles: Vec<Profile> = config
        .network
        .profiles
        .iter()
        .filter(|profile| profile.id() != id)
        .cloned()
        .collect();
    if profiles.len() == config.network.profiles.len() {
        return Err(ConfigError::new(format!("config: no profile {id}")));
    }
    if profiles.is_empty() {
        return Err(ConfigError::new(
            "config: the last profile cannot be removed",
        ));
    }
    let active = config
        .network
        .active_profile()
        .cloned()
        .ok_or_else(|| ConfigError::new("config: the record has no active profile"))?;
    let mut next = config.clone();
    next.network = record_from(profiles, &active)?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> DeployConfig {
        DeployConfig::parse_text(
            r#"{
  "version": 1,
  "active": "vpn",
  "profiles": [
    { "id": "tailscale", "kind": "proxy", "url": "https://ntfy.example.ts.net", "target": "127.0.0.1:8810" },
    { "id": "vpn", "kind": "direct", "interface": "NordLynx", "port": 8810 }
  ],
  "container": { "name": "ntfy", "image": "localhost/ntfy:server", "cacheVolume": "ntfy-cache" }
}"#,
        )
        .unwrap()
    }

    #[test]
    fn nord_is_the_direct_vpn_profile() {
        let config = config();
        assert_eq!(resolve_name(&config, "nord").unwrap().id(), "vpn");
        assert_eq!(resolve_name(&config, "vpn").unwrap().id(), "vpn");
        assert!(resolve_name(&config, "mesh").is_none());
    }

    #[test]
    fn the_menu_names_every_profile_and_marks_the_active_one() {
        let menu = menu(&config());
        assert_eq!(menu.len(), 2);
        assert!(menu[0].detail.contains("https://ntfy.example.ts.net"));
        assert!(menu[1].detail.contains("active"));
    }

    #[test]
    fn a_direct_profile_needs_the_address_of_an_up_interface() {
        let error = profile_for_mode("nord", "http://192.0.2.9:8810", target()).unwrap_err();
        assert!(error.message().contains("no up interface"), "{error}");
        let error = profile_for_mode("lan", "http://example.test:8810", target()).unwrap_err();
        assert!(error.message().contains("address"), "{error}");
    }

    #[test]
    fn a_proxy_profile_needs_https_and_a_bare_host() {
        let profile =
            profile_for_mode("tailscale", "https://ntfy.example.ts.net", target()).unwrap();
        assert_eq!(profile.id(), "tailscale");
        assert_eq!(profile.kind(), "proxy");
        assert!(profile_for_mode("tailscale", "http://ntfy.example.ts.net", target()).is_err());
        assert!(profile_for_mode("tailscale", "https://ntfy.example.ts.net/x", target()).is_err());
    }

    #[test]
    fn an_added_profile_round_trips_and_a_duplicate_is_refused() {
        let config = config();
        let next = add_profile(
            &config,
            "home",
            "direct",
            Some("Wi-Fi"),
            None,
            Some(8810),
            None,
        )
        .unwrap();
        assert_eq!(next.network.profiles.len(), 3);
        assert!(add_profile(&next, "home", "direct", Some("Wi-Fi"), None, None, None).is_err());
        assert!(add_profile(&config, "bad", "mesh", None, None, None, None).is_err());
    }

    #[test]
    fn the_active_profile_cannot_be_removed() {
        let config = config();
        assert!(remove_profile(&config, "vpn").is_err());
        let next = remove_profile(&config, "tailscale").unwrap();
        assert_eq!(next.network.profiles.len(), 1);
    }

    #[test]
    fn the_old_064_file_migrates_from_its_address() {
        // 127.0.0.1 is not an interface address for this purpose, so the
        // migration must refuse rather than store it.
        let error = migrate_text(
            r#"{"version":1,"mode":"vpn","baseUrl":"http://127.0.0.1:8810","vpn":{"ip":"127.0.0.1"}}"#,
            "nord",
            "http://127.0.0.1:8810",
            target(),
        )
        .unwrap_err();
        assert!(error.message().contains("interface address"), "{error}");
        let error = migrate_text(r#"{"version":1}"#, "nord", "http://x", target()).unwrap_err();
        assert!(error.message().contains("mode and baseUrl"), "{error}");
    }

    fn target() -> SocketAddr {
        "127.0.0.1:8810".parse().unwrap()
    }
}
