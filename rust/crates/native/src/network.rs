//! The network profile record from `docs/specsheet/13-network-vpn-switching.md`.
//!
//! One file owns the phone-facing network choice: the active profile and its
//! record. The edge resolves a direct profile's interface to its current
//! addresses; a proxy profile names the public URL and the loopback target the
//! VPN client forwards to. No address is stored, and this module never writes
//! host network state.

use std::fmt;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::str::FromStr;

use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
struct RecordOut<'a> {
    version: u32,
    active: &'a str,
    profiles: Vec<ProfileOut<'a>>,
}

#[derive(Serialize)]
struct ProfileOut<'a> {
    id: &'a str,
    kind: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    interface: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkError {
    message: String,
}

impl NetworkError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for NetworkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NetworkError {}

/// The active profile selection. The record is data; no code path adds a VPN
/// brand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub version: u32,
    pub active: String,
    pub profiles: Vec<Profile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Profile {
    Direct {
        id: String,
        interface: String,
        port: u16,
    },
    Proxy {
        id: String,
        url: String,
        target: SocketAddr,
    },
}

impl Profile {
    pub fn id(&self) -> &str {
        match self {
            Self::Direct { id, .. } | Self::Proxy { id, .. } => id,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Direct { .. } => "direct",
            Self::Proxy { .. } => "proxy",
        }
    }

    pub fn port(&self) -> u16 {
        match self {
            Self::Direct { port, .. } => *port,
            Self::Proxy { target, .. } => target.port(),
        }
    }

    pub fn direct(&self) -> Option<(&str, u16)> {
        match self {
            Self::Direct {
                interface, port, ..
            } => Some((interface, *port)),
            Self::Proxy { .. } => None,
        }
    }

    pub fn proxy(&self) -> Option<(&str, SocketAddr)> {
        match self {
            Self::Proxy { url, target, .. } => Some((url, *target)),
            Self::Direct { .. } => None,
        }
    }
}

impl Record {
    pub fn parse_text(text: &str) -> Result<Self, NetworkError> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let value: Value = serde_json::from_str(text)
            .map_err(|error| NetworkError::new(format!("network: invalid JSON: {error}")))?;
        let object = value
            .as_object()
            .ok_or_else(|| NetworkError::new("network: record must be a JSON object"))?;
        for key in object.keys() {
            if !matches!(
                key.as_str(),
                "version" | "active" | "profiles" | "container"
            ) {
                return Err(NetworkError::new(format!("network: unknown field {key}")));
            }
        }
        let version = object
            .get("version")
            .and_then(Value::as_u64)
            .ok_or_else(|| NetworkError::new("network: version must be a number"))?;
        if version != 1 {
            return Err(NetworkError::new(format!(
                "network: unsupported version {version}, expected 1"
            )));
        }
        let active = object
            .get("active")
            .and_then(Value::as_str)
            .ok_or_else(|| NetworkError::new("network: active must be a profile id"))?
            .to_string();
        if active.is_empty() {
            return Err(NetworkError::new("network: active must not be empty"));
        }
        let raw_profiles = object
            .get("profiles")
            .and_then(Value::as_array)
            .ok_or_else(|| NetworkError::new("network: profiles must be an array"))?;
        if raw_profiles.is_empty() {
            return Err(NetworkError::new(
                "network: profiles must hold at least one entry",
            ));
        }
        let mut profiles = Vec::with_capacity(raw_profiles.len());
        for raw in raw_profiles {
            let profile = parse_profile(raw)?;
            if profiles
                .iter()
                .any(|known: &Profile| known.id() == profile.id())
            {
                return Err(NetworkError::new(format!(
                    "network: duplicate profile id {}",
                    profile.id()
                )));
            }
            profiles.push(profile);
        }
        if !profiles.iter().any(|profile| profile.id() == active) {
            return Err(NetworkError::new(format!(
                "network: active {active} is not a profile"
            )));
        }
        Ok(Self {
            version: version as u32,
            active,
            profiles,
        })
    }

    /// The canonical record, two-space indented and without a trailing newline.
    /// Field order is fixed so a framework rewrite is a stable diff.
    pub fn to_json(&self) -> String {
        let profiles: Vec<ProfileOut<'_>> = self
            .profiles
            .iter()
            .map(|profile| match profile {
                Profile::Direct {
                    id,
                    interface,
                    port,
                } => ProfileOut {
                    id,
                    kind: "direct",
                    interface: Some(interface),
                    port: Some(*port),
                    url: None,
                    target: None,
                },
                Profile::Proxy { id, url, target } => ProfileOut {
                    id,
                    kind: "proxy",
                    interface: None,
                    port: None,
                    url: Some(url),
                    target: Some(target.to_string()),
                },
            })
            .collect();
        let out = RecordOut {
            version: self.version,
            active: &self.active,
            profiles,
        };
        serde_json::to_string_pretty(&out).unwrap_or_default()
    }

    pub fn load(path: &Path) -> Result<Self, NetworkError> {
        let text = fs::read_to_string(path).map_err(|error| {
            NetworkError::new(format!("network: cannot read {}: {error}", path.display()))
        })?;
        Self::parse_text(&text)
    }

    pub fn active_profile(&self) -> Option<&Profile> {
        self.profiles
            .iter()
            .find(|profile| profile.id() == self.active)
    }

    /// The proxy URL text for the active profile, if it is a proxy.
    pub fn proxy_url(&self) -> Option<&str> {
        self.active_profile()
            .and_then(Profile::proxy)
            .map(|(url, _)| url)
    }

    /// The loopback target of the active proxy profile.
    pub fn proxy_target(&self) -> Option<SocketAddr> {
        self.active_profile()
            .and_then(Profile::proxy)
            .map(|(_, target)| target)
    }

    /// The interface and port of the active direct profile.
    pub fn direct(&self) -> Option<(&str, u16)> {
        self.active_profile().and_then(Profile::direct)
    }
}

fn parse_profile(raw: &Value) -> Result<Profile, NetworkError> {
    let object = raw
        .as_object()
        .ok_or_else(|| NetworkError::new("network: a profile must be an object"))?;
    let id = object
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| NetworkError::new("network: profile id must be a string"))?;
    validate_id(id)?;
    let kind = object
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| NetworkError::new(format!("network: profile {id} has no kind")))?;
    match kind {
        "direct" => {
            for key in object.keys() {
                if !matches!(key.as_str(), "id" | "kind" | "interface" | "port") {
                    return Err(NetworkError::new(format!(
                        "network: profile {id} has unknown field {key}"
                    )));
                }
            }
            let interface = object
                .get("interface")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    NetworkError::new(format!("network: profile {id} has no interface"))
                })?;
            validate_interface(interface)?;
            let port = object
                .get("port")
                .and_then(Value::as_u64)
                .ok_or_else(|| NetworkError::new(format!("network: profile {id} has no port")))?;
            let port = u16::try_from(port)
                .ok()
                .filter(|port| *port > 0)
                .ok_or_else(|| {
                    NetworkError::new(format!("network: profile {id} port is invalid"))
                })?;
            Ok(Profile::Direct {
                id: id.to_string(),
                interface: interface.to_string(),
                port,
            })
        }
        "proxy" => {
            for key in object.keys() {
                if !matches!(key.as_str(), "id" | "kind" | "url" | "target") {
                    return Err(NetworkError::new(format!(
                        "network: profile {id} has unknown field {key}"
                    )));
                }
            }
            let url = object
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| NetworkError::new(format!("network: profile {id} has no url")))?;
            parse_proxy_url(url)?;
            let target = object
                .get("target")
                .and_then(Value::as_str)
                .ok_or_else(|| NetworkError::new(format!("network: profile {id} has no target")))?;
            let target = SocketAddr::from_str(target).map_err(|_| {
                NetworkError::new(format!(
                    "network: profile {id} target {target} is not an address with a port"
                ))
            })?;
            if !target.ip().is_loopback() || target.port() == 0 {
                return Err(NetworkError::new(format!(
                    "network: profile {id} target {target} must be a loopback address"
                )));
            }
            Ok(Profile::Proxy {
                id: id.to_string(),
                url: url.to_string(),
                target,
            })
        }
        other => Err(NetworkError::new(format!(
            "network: profile {id} kind {other} must be direct or proxy"
        ))),
    }
}

fn validate_id(id: &str) -> Result<(), NetworkError> {
    let mut chars = id.chars();
    let first = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    let rest = chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !first || !rest || id.len() > 64 {
        return Err(NetworkError::new(
            "network: profile id must be 1-64 characters from A-Z a-z 0-9 . _ - and start alphanumeric",
        ));
    }
    Ok(())
}

fn validate_interface(interface: &str) -> Result<(), NetworkError> {
    if interface.is_empty() || interface.len() > 128 || interface.chars().any(char::is_control) {
        return Err(NetworkError::new(
            "network: interface must be 1-128 printable characters",
        ));
    }
    Ok(())
}

/// Scheme, host, and the explicit port of a proxy URL. Paths, queries,
/// fragments and credentials are rejected; the record holds a public name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyUrl {
    text: String,
    scheme: String,
    host: String,
    port: Option<u16>,
}

impl ProxyUrl {
    pub fn parse(raw: &str) -> Result<Self, NetworkError> {
        let parsed = parse_proxy_url(raw)?;
        Ok(Self {
            text: raw.to_string(),
            scheme: parsed.0,
            host: parsed.1,
            port: parsed.2,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn scheme(&self) -> &str {
        &self.scheme
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port.unwrap_or(match self.scheme.as_str() {
            "https" => 443,
            _ => 80,
        })
    }

    /// The host:port a forwarder check connects to.
    pub fn authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port())
        } else {
            format!("{}:{}", self.host, self.port())
        }
    }
}

fn parse_proxy_url(raw: &str) -> Result<(String, String, Option<u16>), NetworkError> {
    if raw.is_empty() {
        return Err(NetworkError::new("network: url must not be empty"));
    }
    if raw.chars().any(char::is_whitespace) {
        return Err(NetworkError::new(
            "network: url must not contain whitespace",
        ));
    }
    if raw.contains('?') || raw.contains('#') || raw.contains('\\') || raw.contains('@') {
        return Err(NetworkError::new(
            "network: url must not contain a query, fragment, credentials or backslash",
        ));
    }
    let (scheme, rest) = if let Some(rest) = raw.strip_prefix("https://") {
        ("https", rest)
    } else if let Some(rest) = raw.strip_prefix("http://") {
        ("http", rest)
    } else {
        return Err(NetworkError::new(
            "network: url must start with https:// or http://",
        ));
    };
    if rest.is_empty() || rest.ends_with('/') || rest.contains('/') {
        return Err(NetworkError::new(
            "network: url must name a host and no path or trailing slash",
        ));
    }
    let (host, port) = split_host_port(rest)?;
    validate_host(host)?;
    Ok((scheme.to_string(), host.to_string(), port))
}

fn split_host_port(rest: &str) -> Result<(&str, Option<u16>), NetworkError> {
    if rest.starts_with('[') {
        let end = rest
            .find(']')
            .ok_or_else(|| NetworkError::new("network: url has an unterminated IPv6 host"))?;
        let host = &rest[1..end];
        let tail = &rest[end + 1..];
        if tail.is_empty() {
            return Ok((host, None));
        }
        let port = tail
            .strip_prefix(':')
            .ok_or_else(|| NetworkError::new("network: url has an invalid host"))?;
        return Ok((host, Some(parse_port(port)?)));
    }
    if rest.matches(':').count() > 1 {
        return Err(NetworkError::new(
            "network: url must bracket an IPv6 host address",
        ));
    }
    match rest.rsplit_once(':') {
        Some((host, port)) => Ok((host, Some(parse_port(port)?))),
        None => Ok((rest, None)),
    }
}

fn parse_port(text: &str) -> Result<u16, NetworkError> {
    match text.parse::<u16>() {
        Ok(port) if port > 0 => Ok(port),
        _ => Err(NetworkError::new("network: url has an invalid port")),
    }
}

fn validate_host(host: &str) -> Result<(), NetworkError> {
    if host.is_empty() {
        return Err(NetworkError::new("network: url must include a host"));
    }
    if host.parse::<Ipv4Addr>().is_ok() || host.parse::<Ipv6Addr>().is_ok() {
        return Ok(());
    }
    if host.len() > 253 || host.ends_with('.') {
        return Err(NetworkError::new("network: url has an invalid host name"));
    }
    for label in host.split('.') {
        let valid = !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !valid {
            return Err(NetworkError::new("network: url has an invalid host name"));
        }
    }
    Ok(())
}

/// One address entry from the host interface table. `up` is the operational
/// state; an address on a down interface is not current.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceAddress {
    pub name: String,
    pub ip: IpAddr,
    pub up: bool,
}

/// The addresses the OS currently reports for `name`, loopback and link-local
/// removed, IPv4 before IPv6. An unknown interface is an empty list, not an
/// error: the profile is unhealthy and the edge retries.
pub fn interface_addresses(name: &str) -> Result<Vec<IpAddr>, NetworkError> {
    let interfaces = if_addrs::get_if_addrs().map_err(|error| {
        NetworkError::new(format!("network: cannot read the interface table: {error}"))
    })?;
    let rows = interfaces.into_iter().map(|interface| InterfaceAddress {
        ip: interface.ip(),
        name: interface.name,
        up: !matches!(
            interface.oper_status,
            if_addrs::IfOperStatus::Down
                | if_addrs::IfOperStatus::NotPresent
                | if_addrs::IfOperStatus::LowerLayerDown
        ),
    });
    Ok(select_addresses(name, rows, cfg!(windows)))
}

/// The name of the up interface that owns `ip`, when one exists. Used by the
/// framework to turn an address from a first-run URL into the stored interface
/// name without keeping the address.
pub fn interface_name_for(ip: IpAddr) -> Option<String> {
    let interfaces = if_addrs::get_if_addrs().ok()?;
    let mut names: Vec<String> = interfaces
        .into_iter()
        .filter(|interface| interface.ip() == ip)
        .filter(|interface| {
            !matches!(
                interface.oper_status,
                if_addrs::IfOperStatus::Down
                    | if_addrs::IfOperStatus::NotPresent
                    | if_addrs::IfOperStatus::LowerLayerDown
            )
        })
        .map(|interface| interface.name)
        .collect();
    names.sort();
    names.into_iter().next()
}

/// The pure selection rule: match the interface name, require it to be up,
/// drop loopback, unspecified, multicast and link-local addresses, deduplicate,
/// then sort IPv4 before IPv6 and numerically inside a family.
pub fn select_addresses(
    name: &str,
    rows: impl IntoIterator<Item = InterfaceAddress>,
    case_insensitive: bool,
) -> Vec<IpAddr> {
    let mut addresses = Vec::new();
    for row in rows {
        if !row.up || !name_matches(name, &row.name, case_insensitive) {
            continue;
        }
        if !usable(row.ip) {
            continue;
        }
        if !addresses.contains(&row.ip) {
            addresses.push(row.ip);
        }
    }
    addresses.sort_by_key(|ip| match ip {
        IpAddr::V4(v4) => (0u8, u32::from(*v4), 0u128),
        IpAddr::V6(v6) => (1u8, 0, u128::from(*v6)),
    });
    addresses
}

fn name_matches(configured: &str, actual: &str, case_insensitive: bool) -> bool {
    if case_insensitive {
        configured.eq_ignore_ascii_case(actual)
    } else {
        configured == actual
    }
}

fn usable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !v4.is_loopback() && !v4.is_unspecified() && !v4.is_link_local() && !v4.is_multicast()
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            !v6.is_loopback()
                && !v6.is_unspecified()
                && !v6.is_multicast()
                && (first & 0xffc0) != 0xfe80
        }
    }
}

/// The derived URL for a direct profile: the first usable address the edge
/// binds. IPv4 wins when both families are present, matching `select_addresses`.
pub fn direct_url(interface: &str, port: u16) -> Result<Option<String>, NetworkError> {
    let addresses = interface_addresses(interface)?;
    let Some(ip) = addresses.first() else {
        return Ok(None);
    };
    Ok(Some(format!("http://{}", SocketAddr::new(*ip, port))))
}

/// The base URL of the active profile, read from the record. A direct profile
/// without a current address has no URL; that is an unhealthy profile, not an
/// error.
pub fn base_url(record: &Record) -> Result<Option<String>, NetworkError> {
    match record.active_profile() {
        Some(Profile::Proxy { url, .. }) => Ok(Some(url.clone())),
        Some(Profile::Direct {
            interface, port, ..
        }) => direct_url(interface, *port),
        None => Ok(None),
    }
}

/// Host names an attachment URL may carry: the ntfy server host plus the active
/// profile's public host or addresses. The file is read per fetch so a switch
/// needs no relay restart.
pub fn attachment_hosts(server_host: &str, record: &Record) -> Vec<String> {
    let mut hosts = vec![server_host.to_string()];
    if let Some(profile) = record.active_profile() {
        match profile {
            Profile::Proxy { url, .. } => {
                if let Ok(parsed) = ProxyUrl::parse(url) {
                    add_host(&mut hosts, parsed.host());
                }
            }
            Profile::Direct { interface, .. } => {
                if let Ok(addresses) = interface_addresses(interface) {
                    for ip in addresses {
                        add_host(&mut hosts, &ip.to_string());
                    }
                }
            }
        }
    }
    hosts
}

fn add_host(hosts: &mut Vec<String>, host: &str) {
    if !hosts.iter().any(|known| known.eq_ignore_ascii_case(host)) {
        hosts.push(host.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    const EXAMPLE: &str = r#"{
  "version": 1,
  "active": "vpn",
  "profiles": [
    {
      "id": "tailscale",
      "kind": "proxy",
      "url": "https://ntfy.example.ts.net",
      "target": "127.0.0.1:8810"
    },
    {
      "id": "vpn",
      "kind": "direct",
      "interface": "NordLynx",
      "port": 8810
    },
    {
      "id": "lan",
      "kind": "direct",
      "interface": "Wi-Fi",
      "port": 8810
    }
  ]
}"#;

    fn parse() -> Record {
        Record::parse_text(EXAMPLE).unwrap()
    }

    fn row(name: &str, ip: &str, up: bool) -> InterfaceAddress {
        InterfaceAddress {
            name: name.to_string(),
            ip: ip.parse().unwrap(),
            up,
        }
    }

    #[test]
    fn the_standard_example_parses_and_selects_the_active_profile() {
        let record = parse();
        assert_eq!(record.version, 1);
        assert_eq!(record.active, "vpn");
        let (interface, port) = record.direct().unwrap();
        assert_eq!(interface, "NordLynx");
        assert_eq!(port, 8810);
        assert!(record.proxy_url().is_none());
    }

    #[test]
    fn a_proxy_profile_names_its_url_and_loopback_target() {
        let text = EXAMPLE.replace("\"active\": \"vpn\"", "\"active\": \"tailscale\"");
        let record = Record::parse_text(&text).unwrap();
        assert_eq!(record.proxy_url(), Some("https://ntfy.example.ts.net"));
        assert_eq!(
            record.proxy_target(),
            Some("127.0.0.1:8810".parse().unwrap())
        );
    }

    #[test]
    fn a_container_block_is_not_part_of_the_network_record() {
        let text = EXAMPLE.replace(
            "\n}",
            ",\n  \"container\": { \"name\": \"ntfy\", \"image\": \"localhost/ntfy:server\", \"cacheVolume\": \"ntfy-cache\" }\n}",
        );
        assert_eq!(Record::parse_text(&text).unwrap().active, "vpn");
    }

    #[test]
    fn unknown_fields_and_kinds_are_rejected() {
        let unknown = EXAMPLE.replace(
            "\"interface\": \"NordLynx\",",
            "\"interface\": \"NordLynx\", \"family\": \"ipv4\",",
        );
        assert!(Record::parse_text(&unknown)
            .unwrap_err()
            .message()
            .contains("unknown field"));
        let kind = EXAMPLE.replace("\"kind\": \"direct\"", "\"kind\": \"mesh\"");
        assert!(Record::parse_text(&kind)
            .unwrap_err()
            .message()
            .contains("must be direct or proxy"));
    }

    #[test]
    fn a_missing_or_unknown_active_profile_is_rejected() {
        let missing = EXAMPLE.replace("\"active\": \"vpn\"", "\"active\": \"mesh\"");
        assert!(Record::parse_text(&missing)
            .unwrap_err()
            .message()
            .contains("not a profile"));
        let duplicate = EXAMPLE.replace("\"id\": \"lan\"", "\"id\": \"vpn\"");
        assert!(Record::parse_text(&duplicate)
            .unwrap_err()
            .message()
            .contains("duplicate profile id"));
    }

    #[test]
    fn a_proxy_target_must_be_loopback() {
        let text = EXAMPLE.replace(
            "\"target\": \"127.0.0.1:8810\"",
            "\"target\": \"10.0.0.2:8810\"",
        );
        assert!(Record::parse_text(&text)
            .unwrap_err()
            .message()
            .contains("loopback"));
        let wildcard = EXAMPLE.replace(
            "\"target\": \"127.0.0.1:8810\"",
            "\"target\": \"0.0.0.0:8810\"",
        );
        assert!(Record::parse_text(&wildcard)
            .unwrap_err()
            .message()
            .contains("loopback"));
    }

    #[test]
    fn a_proxy_url_must_be_a_bare_http_or_https_host() {
        for bad in [
            "https://ntfy.example.ts.net/",
            "https://ntfy.example.ts.net/api",
            "https://user:pass@ntfy.example.ts.net",
            "ftp://ntfy.example.ts.net",
        ] {
            let text = EXAMPLE.replace("https://ntfy.example.ts.net", bad);
            assert!(Record::parse_text(&text).is_err(), "{bad}");
        }
        let url = ProxyUrl::parse("https://ntfy.example.ts.net").unwrap();
        assert_eq!(url.host(), "ntfy.example.ts.net");
        assert_eq!(url.port(), 443);
        assert_eq!(url.authority(), "ntfy.example.ts.net:443");
        let v6 = ProxyUrl::parse("http://[fd00::1]:8810").unwrap();
        assert_eq!(v6.host(), "fd00::1");
        assert_eq!(v6.authority(), "[fd00::1]:8810");
    }

    #[test]
    fn a_direct_port_must_be_a_live_port() {
        let zero = EXAMPLE.replace("\"port\": 8810", "\"port\": 0");
        assert!(Record::parse_text(&zero).is_err());
        let big = EXAMPLE.replace("\"port\": 8810", "\"port\": 70000");
        assert!(Record::parse_text(&big).is_err());
    }

    #[test]
    fn selection_matches_the_interface_and_orders_ipv4_first() {
        let rows = vec![
            row("Wi-Fi", "192.168.1.20", true),
            row("Wi-Fi", "fe80::1", true),
            row("Wi-Fi", "127.0.0.1", true),
            row("Wi-Fi", "fd00::2", true),
            row("Other", "10.0.0.5", true),
        ];
        let addresses = select_addresses("Wi-Fi", rows, false);
        assert_eq!(
            addresses,
            vec![
                IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)),
                IpAddr::V6("fd00::2".parse().unwrap())
            ]
        );
    }

    #[test]
    fn a_down_interface_has_no_current_address() {
        let rows = vec![row("NordLynx", "100.64.0.10", false)];
        assert!(select_addresses("NordLynx", rows, false).is_empty());
        let rows = vec![row("NordLynx", "100.64.0.10", true)];
        assert_eq!(select_addresses("NordLynx", rows, false).len(), 1);
    }

    #[test]
    fn windows_names_match_without_case() {
        let rows = vec![row("NORDLYNX", "100.64.0.10", true)];
        assert_eq!(select_addresses("NordLynx", rows, true).len(), 1);
        let rows = vec![row("NORDLYNX", "100.64.0.10", true)];
        assert!(select_addresses("NordLynx", rows, false).is_empty());
    }

    #[test]
    fn a_direct_profile_without_an_address_has_no_base_url() {
        let record = parse();
        // The host this test runs on has no NordLynx; the rule must be an
        // answer, not a panic or an address guess.
        let url = base_url(&record).unwrap();
        if let Ok(addresses) = interface_addresses("NordLynx") {
            if addresses.is_empty() {
                assert!(url.is_none());
            }
        }
    }

    #[test]
    fn attachment_hosts_add_the_active_profile_host() {
        let text = EXAMPLE.replace("\"active\": \"vpn\"", "\"active\": \"tailscale\"");
        let record = Record::parse_text(&text).unwrap();
        assert_eq!(
            attachment_hosts("127.0.0.1", &record),
            vec!["127.0.0.1", "ntfy.example.ts.net"]
        );
        let text = EXAMPLE.replace("\"active\": \"vpn\"", "\"active\": \"lan\"");
        let record = Record::parse_text(&text).unwrap();
        let hosts = attachment_hosts("127.0.0.1", &record);
        assert!(hosts.contains(&"127.0.0.1".to_string()));
        // A host that has no Wi-Fi interface still has the server host.
        assert!(!hosts.is_empty());
    }
}
