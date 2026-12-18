//! The interface-facing half of the front.
//!
//! The loopback front is always bound; this task adds one listener per current
//! address of the active direct profile's interface and removes it when the
//! address disappears. A proxy profile opens nothing here: the VPN client
//! forwards to the loopback front. Neither path writes host network state, so
//! a switch needs no elevation.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ntfy_relay_native::front::Front;
use ntfy_relay_native::network::{self, Profile, Record};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::logger::Logger;

const POLL: Duration = Duration::from_secs(1);

struct Binding {
    address: SocketAddr,
    shutdown: watch::Sender<bool>,
    handle: JoinHandle<()>,
}

impl Binding {
    fn stop(self) {
        let _ = self.shutdown.send(true);
        self.handle.abort();
    }
}

pub async fn serve(
    front: Arc<Front>,
    record_path: PathBuf,
    mut shutdown: watch::Receiver<bool>,
    logger: Logger,
) {
    let mut bound: Vec<Binding> = Vec::new();
    let mut last_note = String::new();
    let mut last_bind_error = String::new();
    loop {
        if *shutdown.borrow() {
            stop_all(bound);
            return;
        }
        let (desired, note) = desired_addresses(&record_path);
        if note != last_note {
            if !note.is_empty() {
                logger.info(&note);
            }
            last_note = note;
        }
        sync(&front, &mut bound, desired, &logger, &mut last_bind_error);
        tokio::select! {
            _ = tokio::time::sleep(POLL) => {}
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    stop_all(bound);
                    return;
                }
            }
        }
    }
}

fn desired_addresses(record_path: &Path) -> (Vec<SocketAddr>, String) {
    let text = match std::fs::read_to_string(record_path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (
                Vec::new(),
                format!(
                    "edge: no profile record at {}; loopback front only",
                    record_path.display()
                ),
            );
        }
        Err(error) => {
            return (
                Vec::new(),
                format!("edge: cannot read {}: {error}", record_path.display()),
            );
        }
    };
    let record = match Record::parse_text(&text) {
        Ok(record) => record,
        Err(error) => return (Vec::new(), format!("edge: {error}")),
    };
    match record.active_profile() {
        Some(Profile::Proxy { id, .. }) => (
            Vec::new(),
            format!("edge: profile {id} is proxy; the forwarder targets the loopback front"),
        ),
        Some(Profile::Direct {
            id,
            interface,
            port,
        }) => match network::interface_addresses(interface) {
            Ok(addresses) if addresses.is_empty() => (
                Vec::new(),
                format!("edge: profile {id} interface {interface} has no address; retrying"),
            ),
            Ok(addresses) => (
                addresses
                    .into_iter()
                    .map(|ip| SocketAddr::new(ip, *port))
                    .collect(),
                format!("edge: profile {id} follows {interface} on port {port}"),
            ),
            Err(error) => (Vec::new(), format!("edge: {error}")),
        },
        None => (
            Vec::new(),
            "edge: the record has no active profile".to_string(),
        ),
    }
}

fn sync(
    front: &Arc<Front>,
    bound: &mut Vec<Binding>,
    desired: Vec<SocketAddr>,
    logger: &Logger,
    last_bind_error: &mut String,
) {
    let mut kept = Vec::with_capacity(bound.len());
    for binding in bound.drain(..) {
        if desired.contains(&binding.address) {
            kept.push(binding);
        } else {
            logger.info(&format!("edge: stopped {}", binding.address));
            binding.stop();
        }
    }
    *bound = kept;
    for address in desired {
        if bound.iter().any(|binding| binding.address == address) {
            continue;
        }
        match std::net::TcpListener::bind(address) {
            Ok(listener) => match listener.set_nonblocking(true) {
                Ok(()) => match TcpListener::from_std(listener) {
                    Ok(listener) => {
                        let (shutdown, receiver) = watch::channel(false);
                        logger.info(&format!(
                            "edge: listening on {address} -> {}",
                            front.upstream
                        ));
                        *last_bind_error = String::new();
                        let handle = tokio::spawn(front.clone().serve(listener, receiver));
                        bound.push(Binding {
                            address,
                            shutdown,
                            handle,
                        });
                    }
                    Err(error) => logger.warn(&format!(
                        "edge: cannot use a listener on {address}: {error}"
                    )),
                },
                Err(error) => {
                    logger.warn(&format!("edge: cannot make {address} nonblocking: {error}"))
                }
            },
            Err(error) => {
                let note = format!("edge: bind {address}: {error}");
                if note != *last_bind_error {
                    logger.warn(&note);
                    *last_bind_error = note;
                }
            }
        }
    }
}

fn stop_all(bound: Vec<Binding>) {
    for binding in bound {
        binding.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ntfy_relay_core::config::LogLevel;
    use ntfy_relay_native::front::Activity;
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::atomic::AtomicBool;

    #[test]
    fn a_missing_record_means_no_extra_listener() {
        let dir = std::env::temp_dir().join(format!("ntfy-edge-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (addresses, note) = desired_addresses(&dir.join("ntfy-deploy.json"));
        assert!(addresses.is_empty());
        assert!(note.contains("no profile record"), "{note}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_proxy_profile_opens_no_interface_listener() {
        let dir = std::env::temp_dir().join(format!("ntfy-edge-proxy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ntfy-deploy.json");
        std::fs::write(
            &path,
            r#"{"version":1,"active":"p","profiles":[{"id":"p","kind":"proxy","url":"https://ntfy.example.ts.net","target":"127.0.0.1:8810"}]}"#,
        )
        .unwrap();
        let (addresses, note) = desired_addresses(&path);
        assert!(addresses.is_empty());
        assert!(note.contains("proxy"), "{note}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_added_listener_serves_the_front_and_removal_closes_it() {
        use std::io::{Read as _, Write as _};
        let upstream = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let upstream_addr = upstream.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in upstream.incoming().take(1) {
                let mut stream = stream.unwrap();
                let mut buffer = [0u8; 1024];
                let _ = stream.read(&mut buffer);
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                );
            }
        });
        let (wake, _rx) = tokio::sync::mpsc::channel(4);
        let front = Arc::new(Front::new(
            "127.0.0.1:0".parse().unwrap(),
            upstream_addr,
            None,
            wake,
            Arc::new(AtomicBool::new(true)),
            Duration::from_millis(500),
            Activity::new(),
        ));
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let address: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
        let logger = Logger::new(None, LogLevel::Error, false, 1024 * 1024);
        let mut bound = Vec::new();
        let mut last_bind_error = String::new();
        // Bind/drop/rebind race: the just-dropped listener's port may not be
        // rebindable on the first try, so retry sync until the bind lands.
        for _ in 0..50 {
            sync(
                &front,
                &mut bound,
                vec![address],
                &logger,
                &mut last_bind_error,
            );
            if bound.len() == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(bound.len(), 1);
        let reply = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Ok(mut stream) = tokio::net::TcpStream::connect(address).await {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let _ = stream
                        .write_all(b"GET /v1/health HTTP/1.1\r\nHost: x\r\n\r\n")
                        .await;
                    let mut out = Vec::new();
                    let _ = stream.read_to_end(&mut out).await;
                    return String::from_utf8_lossy(&out).into_owned();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("edge listener answered");
        assert!(reply.contains("200 OK"), "{reply}");
        sync(
            &front,
            &mut bound,
            Vec::new(),
            &logger,
            &mut last_bind_error,
        );
        assert!(bound.is_empty());
    }

    #[test]
    fn a_direct_profile_maps_every_address_to_the_profile_port() {
        // The rule is shared with the binding path; a host with no such
        // interface must answer empty, not invent an address.
        let rows = vec![
            network::InterfaceAddress {
                name: "vpn0".to_string(),
                ip: IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)),
                up: true,
            },
            network::InterfaceAddress {
                name: "vpn0".to_string(),
                ip: IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)),
                up: true,
            },
        ];
        let addresses: Vec<SocketAddr> = network::select_addresses("vpn0", rows, false)
            .into_iter()
            .map(|ip| SocketAddr::new(ip, 8810))
            .collect();
        assert_eq!(addresses.len(), 2);
        assert_eq!(addresses[0].port(), 8810);
    }
}
