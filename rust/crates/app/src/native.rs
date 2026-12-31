//! The relay-owned ntfy process and the phone-facing front.
//!
//! `start` writes the ntfy server config, verifies and starts the pinned
//! binary, and spawns the supervisor thread that owns the child. The front
//! shares the awake flag and the idle clock, so an authorized phone request can
//! wake ntfy and the last real request or open tunnel keeps it awake. The
//! relay's own publisher wakes ntfy through [`WakingTransport`]; the SSE reader
//! does not, because a subscription reconnect must never start the backend.

use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use ntfy_relay_core::config::Config;
use ntfy_relay_native::child::{Child, Spec};
use ntfy_relay_native::front::{Activity, Front, Token, WakeRequest};
use ntfy_relay_native::server_config::Settings;
use ntfy_relay_ntfy::http::{HttpError, HttpRequest, HttpResponse, Transport};

use crate::logger::Logger;

const START_TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(200);

struct Shared {
    awake: Arc<AtomicBool>,
    activity: Arc<Activity>,
    idle: Option<Duration>,
    stopping: AtomicBool,
    /// The server config template; the base URL is replaced when the active
    /// network profile or the direct interface address changes.
    settings: Settings,
    config_path: PathBuf,
    network_path: Option<PathBuf>,
    base_url: Mutex<Option<String>>,
}

pub struct Native {
    shared: Arc<Shared>,
    wake: tokio::sync::mpsc::Sender<WakeRequest>,
    thread: Mutex<Option<JoinHandle<()>>>,
    wake_timeout: Duration,
    token: Option<String>,
    upstream: SocketAddr,
    logger: Logger,
}

impl Native {
    /// Writes the server config, starts the child and waits for health. The
    /// caller has already checked that the config names a native backend.
    pub fn start(
        config: &Config,
        token: Option<String>,
        logger: Logger,
        network_path: Option<PathBuf>,
    ) -> Result<Arc<Self>, String> {
        let native = config
            .ntfy
            .native
            .as_ref()
            .ok_or_else(|| "native: no ntfy.native block".to_string())?;
        let listen = listen_of(&config.ntfy.server)?;
        let base_url = network_path.as_deref().and_then(network_base_url);
        let settings = Settings {
            listen: listen.clone(),
            data_dir: native.data_dir.clone(),
            // The deployment URL gives absolute attachment links; without it
            // ntfy starts but serves no attachment files.
            base_url: base_url.clone(),
            behind_proxy: false,
        };
        fs::create_dir_all(&native.data_dir)
            .map_err(|error| format!("native: {}: {error}", native.data_dir.display()))?;
        let config_path = native.data_dir.join("server.yml");
        let text = settings.render();
        if fs::read_to_string(&config_path).ok().as_deref() != Some(text.as_str()) {
            fs::write(&config_path, text)
                .map_err(|error| format!("native: {}: {error}", config_path.display()))?;
            logger.info(&format!("native: wrote {}", config_path.display()));
        }
        if !native.binary.is_file() {
            return Err(format!(
                "native: {} is missing; run ntfy-deploy install",
                native.binary.display()
            ));
        }
        let health_url = format!("http://{listen}/v1/health");
        let spec = Spec::serve(
            native.binary.clone(),
            config_path.clone(),
            native.data_dir.clone(),
            health_url,
        );
        let mut child = Child::new(spec)?;
        child.ensure_healthy(START_TIMEOUT)?;
        logger.info(&format!(
            "native: ntfy pid={} listen={listen}",
            child.pid().unwrap_or_default()
        ));

        let shared = Arc::new(Shared {
            awake: Arc::new(AtomicBool::new(true)),
            activity: Activity::new(),
            idle: (native.idle_minutes > 0)
                .then(|| Duration::from_secs(u64::from(native.idle_minutes) * 60)),
            stopping: AtomicBool::new(false),
            settings,
            config_path,
            network_path,
            base_url: Mutex::new(base_url),
        });
        let (wake, requests) = tokio::sync::mpsc::channel(16);
        let thread_shared = shared.clone();
        let thread_logger = logger.clone();
        let handle = thread::Builder::new()
            .name("ntfy-child".to_string())
            .spawn(move || supervise(child, requests, thread_shared, thread_logger))
            .map_err(|error| format!("native: supervisor thread: {error}"))?;

        Ok(Arc::new(Self {
            shared,
            wake,
            thread: Mutex::new(Some(handle)),
            wake_timeout: config.front.as_ref().map_or(START_TIMEOUT, |front| {
                Duration::from_millis(front.wake_timeout_ms)
            }),
            token,
            upstream: listen_addr(&config.ntfy.server)?,
            logger,
        }))
    }

    pub fn awake(&self) -> bool {
        self.shared.awake.load(Ordering::Acquire)
    }

    pub fn note_activity(&self) {
        self.shared.activity.touch();
    }

    /// Asks the supervisor to start ntfy and waits for health. A wake that
    /// fails is logged by the supervisor and reported as false here.
    pub async fn wake(&self) -> bool {
        if self.awake() {
            self.note_activity();
            return true;
        }
        let (reply, answer) = tokio::sync::oneshot::channel();
        if self.wake.send(WakeRequest { reply }).await.is_err() {
            return false;
        }
        match tokio::time::timeout(START_TIMEOUT, answer).await {
            Ok(Ok(Ok(()))) => true,
            Ok(Ok(Err(detail))) => {
                self.logger.warn(&format!("native: wake failed: {detail}"));
                false
            }
            Ok(Err(_)) => false,
            Err(_) => {
                self.logger
                    .warn("native: wake timed out waiting for the supervisor");
                false
            }
        }
    }

    /// The front for the configured listen address, sharing this service's
    /// awake flag, idle clock and wake channel.
    pub fn front(&self, listen: &str) -> Result<Front, String> {
        let listen: SocketAddr = listen
            .parse()
            .map_err(|_| format!("front: {listen} is not an address such as [::1]:8810"))?;
        Ok(Front::new(
            listen,
            self.upstream,
            self.token.as_deref().and_then(Token::from_text),
            self.wake.clone(),
            self.shared.awake.clone(),
            self.wake_timeout,
            self.shared.activity.clone(),
        ))
    }

    pub fn shutdown(&self) {
        self.shared.stopping.store(true, Ordering::SeqCst);
        let handle = self
            .thread
            .lock()
            .map(|mut slot| slot.take())
            .ok()
            .flatten();
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn supervise(
    mut child: Child,
    mut requests: tokio::sync::mpsc::Receiver<WakeRequest>,
    shared: Arc<Shared>,
    logger: Logger,
) {
    let mut last_config_check = Instant::now();
    loop {
        if shared.stopping.load(Ordering::SeqCst) {
            child.stop();
            return;
        }
        if last_config_check.elapsed() >= Duration::from_secs(1) {
            last_config_check = Instant::now();
            refresh_base_url(&mut child, &shared, &logger);
        }
        while let Ok(request) = requests.try_recv() {
            let result = if shared.awake.load(Ordering::SeqCst) {
                Ok(())
            } else {
                let result = child.ensure_healthy(START_TIMEOUT);
                match &result {
                    Ok(()) => {
                        shared.awake.store(true, Ordering::SeqCst);
                        shared.activity.touch();
                        logger.info("native: ntfy woke");
                    }
                    Err(error) => {
                        shared.awake.store(false, Ordering::SeqCst);
                        logger.error(&format!("native: wake failed: {error}"));
                    }
                }
                result
            };
            let _ = request.reply.send(result);
        }
        if !child.running() && shared.awake.load(Ordering::SeqCst) {
            shared.awake.store(false, Ordering::SeqCst);
            logger.warn("native: ntfy stopped");
        }
        if let Some(idle) = shared.idle {
            if shared.awake.load(Ordering::SeqCst) && shared.activity.quiet() >= idle {
                child.stop();
                shared.awake.store(false, Ordering::SeqCst);
                logger.info(&format!(
                    "native: ntfy asleep after {} minutes quiet",
                    idle.as_secs() / 60
                ));
            }
        }
        thread::sleep(POLL);
    }
}

/// A profile switch or a direct address change moves the phone-facing base URL.
/// ntfy reads the base URL only at start and needs it for attachment links, so
/// the child is restarted with a re-rendered server config. The relay and the
/// front are never restarted.
fn refresh_base_url(child: &mut Child, shared: &Arc<Shared>, logger: &Logger) {
    let next = shared.network_path.as_deref().and_then(network_base_url);
    let current = shared
        .base_url
        .lock()
        .map(|slot| slot.clone())
        .unwrap_or(None);
    if next == current {
        return;
    }
    let mut settings = shared.settings.clone();
    settings.base_url = next.clone();
    if let Err(error) = fs::write(&shared.config_path, settings.render()) {
        logger.error(&format!(
            "native: cannot write {}: {error}",
            shared.config_path.display()
        ));
        return;
    }
    child.stop();
    let result = child.ensure_healthy(START_TIMEOUT);
    if let Ok(mut slot) = shared.base_url.lock() {
        // A failed start still records the attempt, so the watcher does not
        // restart in a loop; a later wake or deploy change retries.
        *slot = next.clone();
    }
    match result {
        Ok(()) => {
            shared.awake.store(true, Ordering::SeqCst);
            shared.activity.touch();
            logger.info(&format!(
                "native: base url {}; ntfy restarted",
                next.as_deref().unwrap_or("none")
            ));
        }
        Err(error) => {
            shared.awake.store(false, Ordering::SeqCst);
            logger.error(&format!("native: base url restart failed: {error}"));
        }
    }
}

/// The active profile's base URL. A proxy profile names it; a direct profile
/// derives it from the interface's current address. A missing record, an
/// absent address, or an invalid record means no attachments until it settles.
fn network_base_url(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let record = ntfy_relay_native::network::Record::parse_text(&text).ok()?;
    ntfy_relay_native::network::base_url(&record).ok().flatten()
}

fn listen_of(server: &str) -> Result<String, String> {
    let url = url::Url::parse(server).map_err(|_| format!("native: {server} is not a URL"))?;
    let host = match url.host() {
        Some(url::Host::Ipv4(address)) => address.to_string(),
        Some(url::Host::Ipv6(address)) => format!("[{address}]"),
        Some(url::Host::Domain(domain)) => domain.to_string(),
        None => return Err(format!("native: {server} has no host")),
    };
    let port = url
        .port_or_known_default()
        .ok_or_else(|| format!("native: {server} has no port"))?;
    Ok(format!("{host}:{port}"))
}

fn listen_addr(server: &str) -> Result<SocketAddr, String> {
    let listen = listen_of(server)?;
    listen
        .parse()
        .map_err(|_| format!("native: {listen} is not a socket address"))
}

/// A transport that starts ntfy before a publish when it is asleep. The relay
/// and the MCP are the two publishers; both reach ntfy through a front or this
/// relay, so a wake here covers the relay's own pushes.
pub struct WakingTransport {
    inner: Arc<dyn Transport>,
    native: Arc<Native>,
}

impl WakingTransport {
    pub fn new(inner: Arc<dyn Transport>, native: Arc<Native>) -> Self {
        Self { inner, native }
    }
}

#[async_trait]
impl Transport for WakingTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        if !self.native.awake() && !self.native.wake().await {
            return Err(HttpError::Transport("ntfy is asleep".to_string()));
        }
        let result = self.inner.send(request).await;
        self.native.note_activity();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_base_url_comes_from_the_active_profile() {
        let dir = std::env::temp_dir().join(format!("ntfy-native-network-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ntfy-deploy.json");
        assert_eq!(network_base_url(&path), None);
        fs::write(
            &path,
            r#"{"version":1,"active":"proxy","profiles":[{"id":"proxy","kind":"proxy","url":"https://ntfy.example.ts.net","target":"127.0.0.1:8810"}]}"#,
        )
        .unwrap();
        assert_eq!(
            network_base_url(&path).as_deref(),
            Some("https://ntfy.example.ts.net")
        );
        fs::write(&path, r#"{"version":1,"active":"vpn","profiles":[]}"#).unwrap();
        assert_eq!(network_base_url(&path), None);
        fs::write(&path, r#"{"version":1,"mode":"vpn"}"#).unwrap();
        assert_eq!(network_base_url(&path), None);
        fs::write(&path, "not json").unwrap();
        assert_eq!(network_base_url(&path), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_listen_address_carries_brackets_for_ipv6() {
        assert_eq!(
            listen_of("http://127.0.0.1:8811").unwrap(),
            "127.0.0.1:8811"
        );
        assert_eq!(listen_of("http://[::1]:8811").unwrap(), "[::1]:8811");
        assert_eq!(
            listen_of("http://localhost:8811").unwrap(),
            "localhost:8811"
        );
        assert!(listen_of("not a url").is_err());
    }

    #[test]
    fn the_upstream_socket_address_parses() {
        assert_eq!(
            listen_addr("http://127.0.0.1:8811").unwrap(),
            "127.0.0.1:8811".parse::<SocketAddr>().unwrap()
        );
        assert_eq!(
            listen_addr("http://[::1]:8811").unwrap(),
            "[::1]:8811".parse::<SocketAddr>().unwrap()
        );
    }
}
