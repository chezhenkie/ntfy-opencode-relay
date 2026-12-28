//! Startup auto-switch among the stored network profiles.
//!
//! On a native relay start, the active profile is chosen from the profiles
//! already in `ntfy-deploy.json`: the first available profile in record order.
//! A direct profile is available when its interface has a usable current
//! address; a proxy profile when its public URL accepts a TCP connection. The
//! daemon only rewrites `active` when the choice differs; it never adds or
//! removes a profile and writes no host network state.

use std::fs;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use ntfy_relay_native::network::{self, Profile, ProxyUrl, Record};
use serde_json::Value;

use crate::logger::Logger;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);

/// Runs the startup selection for the record at `path`. A missing record is a
/// root without the network record and is left alone; an unreadable or invalid
/// record logs one warning and leaves the file untouched.
pub fn run(path: &Path, logger: &Logger) {
    choose_and_write(path, logger, &profile_available);
}

fn choose_and_write(
    path: &Path,
    logger: &Logger,
    available: &dyn Fn(&Profile) -> Result<bool, String>,
) {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            logger.warn(&format!(
                "network: auto cannot read {}: {error}",
                path.display()
            ));
            return;
        }
    };
    let record = match Record::parse_text(&text) {
        Ok(record) => record,
        Err(error) => {
            logger.warn(&format!(
                "network: auto skipped: {}",
                plain(error.message())
            ));
            return;
        }
    };
    let previous = record.active.clone();
    let chosen = match select(&record, available) {
        Ok(chosen) => chosen,
        Err(error) => {
            logger.warn(&format!("network: auto skipped: {}", plain(&error)));
            return;
        }
    };
    match chosen {
        Some(id) if id != previous => match write_active(path, id) {
            Ok(()) => logger.info(&format!("network: auto active {previous} -> {id}")),
            Err(error) => logger.warn(&format!("network: auto could not switch to {id}: {error}")),
        },
        Some(_) => {}
        None => logger.info(&format!(
            "network: auto no stored profile available; active {previous} unchanged"
        )),
    }
}

fn plain(message: &str) -> &str {
    message.strip_prefix("network: ").unwrap_or(message)
}

/// The first available profile in record order. Record order is the startup
/// preference order; an unavailable active profile does not block a later one.
/// An error from the probe leaves the record untouched rather than treating an
/// unknown interface table as unavailable.
fn select<'a>(
    record: &'a Record,
    available: &dyn Fn(&Profile) -> Result<bool, String>,
) -> Result<Option<&'a str>, String> {
    for profile in &record.profiles {
        if available(profile)? {
            return Ok(Some(profile.id()));
        }
    }
    Ok(None)
}

/// A direct profile is available when its interface has a usable current
/// address. A proxy profile is available when its public URL accepts a TCP
/// connection, which proves the VPN client's forwarder is running.
fn profile_available(profile: &Profile) -> Result<bool, String> {
    match profile {
        Profile::Direct { interface, .. } => network::interface_addresses(interface)
            .map(|addresses| !addresses.is_empty())
            .map_err(|error| error.message().to_string()),
        Profile::Proxy { url, .. } => Ok(proxy_reachable(url)),
    }
}

/// Probes the public URL with one TCP connection. Name resolution and the
/// connects run on a helper thread so a slow resolver cannot hold relay start
/// past the same timeout used for an unreachable forwarder.
fn proxy_reachable(url: &str) -> bool {
    let Ok(parsed) = ProxyUrl::parse(url) else {
        return false;
    };
    let host = parsed.host().to_string();
    let port = parsed.port();
    let (sender, receiver) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("auto-probe".to_string())
        .spawn(move || {
            let _ = sender.send(tcp_reachable(&host, port));
        });
    if spawned.is_err() {
        return false;
    }
    receiver.recv_timeout(CONNECT_TIMEOUT).unwrap_or(false)
}

fn tcp_reachable(host: &str, port: u16) -> bool {
    let Ok(addresses) = (host, port).to_socket_addrs() else {
        return false;
    };
    for address in addresses {
        if TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).is_ok() {
            return true;
        }
    }
    false
}

/// Rewrites only the `active` field, so the profile order and the container
/// block stay as written. The resulting text is parsed before it is written.
fn write_active(path: &Path, active: &str) -> Result<(), String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let record = Record::parse_text(&text).map_err(|error| error.message().to_string())?;
    if !record.profiles.iter().any(|profile| profile.id() == active) {
        return Err(format!("network: no profile {active}"));
    }
    let mut value: Value =
        serde_json::from_str(&text).map_err(|error| format!("network: invalid JSON: {error}"))?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| "network: record must be a JSON object".to_string())?;
    object.insert("active".to_string(), Value::String(active.to_string()));
    let mut next = serde_json::to_string_pretty(&value)
        .map_err(|error| format!("network: cannot serialize: {error}"))?;
    next.push('\n');
    Record::parse_text(&next).map_err(|error| error.message().to_string())?;
    fs::write(path, next).map_err(|error| format!("cannot write {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ntfy_relay_core::config::LogLevel;
    use std::net::TcpListener;

    const EXAMPLE: &str = r#"{
  "version": 1,
  "active": "vpn",
  "profiles": [
    { "id": "vpn", "kind": "direct", "interface": "NordLynx", "port": 8810 },
    { "id": "tailscale", "kind": "proxy", "url": "https://ntfy.example.ts.net", "target": "127.0.0.1:8810" },
    { "id": "lan", "kind": "direct", "interface": "Wi-Fi", "port": 8810 }
  ],
  "container": { "name": "ntfy", "image": "localhost/ntfy:server", "cacheVolume": "ntfy-cache" }
}"#;

    fn logger() -> Logger {
        Logger::new(None, LogLevel::Error, false, 1024)
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ntfy-autoswitch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("ntfy-deploy.json")
    }

    fn id_is(wanted: &'static str) -> impl Fn(&Profile) -> Result<bool, String> {
        move |profile: &Profile| Ok(profile.id() == wanted)
    }

    #[test]
    fn the_first_available_profile_in_record_order_wins() {
        let record = Record::parse_text(EXAMPLE).unwrap();
        assert_eq!(select(&record, &id_is("vpn")).unwrap(), Some("vpn"));
        assert_eq!(
            select(&record, &id_is("tailscale")).unwrap(),
            Some("tailscale")
        );
        assert_eq!(select(&record, &id_is("lan")).unwrap(), Some("lan"));
        assert_eq!(select(&record, &|_| Ok(false)).unwrap(), None);
        // Several available profiles resolve to the earlier record entry.
        let vpn_and_tailscale = |profile: &Profile| Ok(matches!(profile.id(), "vpn" | "tailscale"));
        assert_eq!(select(&record, &vpn_and_tailscale).unwrap(), Some("vpn"));
    }

    #[test]
    fn the_startup_step_rewrites_only_active_and_keeps_profiles_and_container() {
        let path = scratch("switch");
        let log = path.parent().unwrap().join("relay.log");
        fs::write(&path, EXAMPLE).unwrap();
        let info = Logger::new(Some(log.clone()), LogLevel::Info, false, 1024);
        choose_and_write(&path, &info, &id_is("tailscale"));
        info.flush();
        drop(info);
        let text = fs::read_to_string(&path).unwrap();
        let record = Record::parse_text(&text).unwrap();
        assert_eq!(record.active, "tailscale");
        let ids: Vec<&str> = record.profiles.iter().map(Profile::id).collect();
        assert_eq!(ids, vec!["vpn", "tailscale", "lan"]);
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["container"]["name"], "ntfy");
        assert_eq!(value["container"]["cacheVolume"], "ntfy-cache");
        let written = fs::read_to_string(&log).unwrap();
        assert!(
            written.contains("network: auto active vpn -> tailscale"),
            "{written}"
        );
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn an_unavailable_set_leaves_the_record_untouched() {
        let path = scratch("untouched");
        fs::write(&path, EXAMPLE).unwrap();
        let before = fs::read_to_string(&path).unwrap();
        choose_and_write(&path, &logger(), &|_| Ok(false));
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_same_available_active_profile_writes_nothing() {
        let path = scratch("same");
        let text = EXAMPLE.replace("\"active\": \"vpn\"", "\"active\": \"tailscale\"");
        fs::write(&path, &text).unwrap();
        choose_and_write(&path, &logger(), &id_is("tailscale"));
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_probe_error_leaves_the_record_untouched() {
        let path = scratch("error");
        fs::write(&path, EXAMPLE).unwrap();
        let before = fs::read_to_string(&path).unwrap();
        choose_and_write(&path, &logger(), &|_| {
            Err("interface table failed".to_string())
        });
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn an_invalid_record_is_left_untouched() {
        let path = scratch("invalid");
        fs::write(&path, "not json").unwrap();
        choose_and_write(&path, &logger(), &|_| Ok(true));
        assert_eq!(fs::read_to_string(&path).unwrap(), "not json");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn proxy_reachability_checks_a_live_tcp_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let url = format!("http://127.0.0.1:{port}");
        assert!(proxy_reachable(&url));
        drop(listener);
        assert!(!proxy_reachable(&url));
    }

    #[test]
    fn an_unknown_active_id_and_a_missing_record_are_refused_quietly() {
        let path = scratch("refuse");
        fs::write(&path, EXAMPLE).unwrap();
        assert!(write_active(&path, "mesh")
            .unwrap_err()
            .contains("no profile"));
        assert_eq!(fs::read_to_string(&path).unwrap(), EXAMPLE);
        let missing = path.parent().unwrap().join("absent.json");
        choose_and_write(&missing, &logger(), &|_| Ok(true));
        assert!(!missing.exists());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
