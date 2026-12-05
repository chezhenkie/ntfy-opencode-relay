//! The ntfy child: start, health, stop and restart.
//!
//! The relay is the only owner. The child is spawned with its own log file, a
//! null stdin and no console window; the health probe is a plain HTTP GET on
//! the loopback listen. Nothing here interprets ntfy's exit status beyond
//! reporting it.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child as Process, Command, Stdio};
use std::time::{Duration, Instant};

const LOG_LIMIT: u64 = 1024 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const STOP_GRACE: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone)]
pub struct Spec {
    pub binary: PathBuf,
    pub args: Vec<OsString>,
    pub data_dir: PathBuf,
    /// None for a one-shot start that waits for a file instead of health.
    pub health_url: Option<String>,
}

impl Spec {
    /// The production command: `ntfy serve --config <file>`.
    pub fn serve(binary: PathBuf, config: PathBuf, data_dir: PathBuf, health_url: String) -> Self {
        let mut spec = Self::serve_unprobed(binary, config, data_dir);
        spec.health_url = Some(health_url);
        spec
    }

    /// The same command, for a caller that watches a file the server creates
    /// rather than its health endpoint.
    pub fn serve_unprobed(binary: PathBuf, config: PathBuf, data_dir: PathBuf) -> Self {
        Self {
            binary,
            args: vec![
                OsString::from("serve"),
                OsString::from("--config"),
                config.into_os_string(),
            ],
            data_dir,
            health_url: None,
        }
    }

    pub fn log_path(&self) -> PathBuf {
        self.data_dir.join("ntfy.log")
    }
}

pub struct Child {
    spec: Spec,
    process: Option<Process>,
    client: reqwest::blocking::Client,
}

impl Child {
    pub fn new(spec: Spec) -> Result<Self, String> {
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(1))
            .timeout(PROBE_TIMEOUT)
            .build()
            .map_err(|error| format!("ntfy: health client: {error}"))?;
        Ok(Self {
            spec,
            process: None,
            client,
        })
    }

    pub fn pid(&mut self) -> Option<u32> {
        if self.running() {
            self.process.as_ref().map(Process::id)
        } else {
            None
        }
    }

    pub fn spec(&self) -> &Spec {
        &self.spec
    }

    /// True while the process is alive. A dead child clears the handle so the
    /// next start does not try to wait on it.
    pub fn running(&mut self) -> bool {
        let Some(process) = self.process.as_mut() else {
            return false;
        };
        match process.try_wait() {
            Ok(None) => true,
            _ => {
                self.process = None;
                false
            }
        }
    }

    /// `/v1/health` answering 200 with `"healthy":true`. A non-200, an
    /// unreachable port, an unparsable body or `"healthy":false` is unhealthy.
    /// The field is read, not the text, so a detail string cannot pass.
    pub fn healthy(&self) -> bool {
        let Some(url) = &self.spec.health_url else {
            return false;
        };
        match self.client.get(url).send() {
            Ok(response) if response.status().is_success() => response.text().is_ok_and(|body| {
                serde_json::from_str::<serde_json::Value>(&body)
                    .is_ok_and(|value| value.get("healthy") == Some(&serde_json::Value::Bool(true)))
            }),
            _ => false,
        }
    }

    pub fn start(&mut self) -> Result<u32, String> {
        if self.running() {
            return Ok(self.pid().unwrap_or_default());
        }
        let log = open_log(&self.spec.log_path())?;
        let stderr = log
            .try_clone()
            .map_err(|error| format!("ntfy: log clone: {error}"))?;
        let mut command = Command::new(&self.spec.binary);
        command
            .args(&self.spec.args)
            .current_dir(&self.spec.data_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(stderr));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let process = command
            .spawn()
            .map_err(|error| format!("ntfy: spawn {}: {error}", self.spec.binary.display()))?;
        let pid = process.id();
        self.process = Some(process);
        Ok(pid)
    }

    /// Starts when needed and waits for health. The deadline is the whole
    /// budget, so a caller's wake timeout bounds the wait.
    pub fn ensure_healthy(&mut self, timeout: Duration) -> Result<(), String> {
        let health_url = self
            .spec
            .health_url
            .clone()
            .ok_or_else(|| "ntfy: this spec has no health URL".to_string())?;
        if !self.running() {
            // A responder without our child is a foreign ntfy on the same port;
            // starting ours would fail on the bind, so name the conflict.
            if self.healthy() {
                return Err(format!("another ntfy already answers {health_url}"));
            }
            self.start()?;
        }
        let deadline = Instant::now() + timeout;
        loop {
            if self.healthy() {
                return Ok(());
            }
            if !self.running() {
                return Err("ntfy exited before its health check answered".to_string());
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "ntfy did not answer health within {} ms",
                    timeout.as_millis()
                ));
            }
            std::thread::sleep(POLL);
        }
    }

    /// Starts when needed and waits until the server has created `path`. ntfy
    /// creates its auth database on the first start, and its own CLI refuses
    /// every command until that file exists. The caller owns the child and
    /// stops it after the one-shot work.
    pub fn ensure_file(&mut self, path: &Path, timeout: Duration) -> Result<(), String> {
        if !self.running() {
            self.start()?;
        }
        let deadline = Instant::now() + timeout;
        loop {
            if path.exists() {
                return Ok(());
            }
            if !self.running() {
                return Err(format!("ntfy exited before it created {}", path.display()));
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "ntfy did not create {} within {} ms",
                    path.display(),
                    timeout.as_millis()
                ));
            }
            std::thread::sleep(POLL);
        }
    }

    /// Graceful stop with a bounded wait, then a kill. A child started by
    /// another process is never adopted, so there is no orphan to find.
    pub fn stop(&mut self) {
        let Some(mut process) = self.process.take() else {
            return;
        };
        #[cfg(unix)]
        {
            // SIGTERM lets ntfy flush its cache; the kill below is the backstop.
            unsafe {
                libc::kill(process.id() as i32, libc::SIGTERM);
            }
        }
        #[cfg(windows)]
        {
            let _ = process.kill();
        }
        let deadline = Instant::now() + STOP_GRACE;
        loop {
            match process.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
                _ => {
                    let _ = process.kill();
                    let _ = process.wait();
                    return;
                }
            }
        }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        self.stop();
    }
}

fn open_log(path: &Path) -> Result<std::fs::File, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("ntfy: {}: {error}", parent.display()))?;
    }
    if matches!(fs::metadata(path), Ok(meta) if meta.len() >= LOG_LIMIT) {
        let rotated = path.with_extension("log.1");
        let _ = fs::remove_file(&rotated);
        let _ = fs::rename(path, &rotated);
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|error| format!("ntfy: log {}: {error}", path.display()))?;
    let _ = writeln!(
        file,
        "--- ntfy started by ntfy-relay at {} ---",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or_default()
    );
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ntfy-native-child-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A loopback server that answers every request with a 200 health body
    /// until the flag is cleared.
    struct HealthServer {
        port: u16,
        stop: Arc<AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl HealthServer {
        fn start(body: &'static str) -> Self {
            Self::sequence(vec![body])
        }

        /// Answers each request with the next body; the last body repeats.
        fn sequence(bodies: Vec<&'static str>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let port = listener.local_addr().unwrap().port();
            let stop = Arc::new(AtomicBool::new(false));
            let flag = stop.clone();
            let bodies = Arc::new(std::sync::Mutex::new(bodies));
            let handle = std::thread::spawn(move || {
                while !flag.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let mut buffer = [0u8; 1024];
                            let _ = stream.read(&mut buffer);
                            let body = {
                                let mut list = bodies.lock().unwrap();
                                if list.len() > 1 {
                                    list.remove(0)
                                } else {
                                    list[0]
                                }
                            };
                            let response = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            );
                            let _ = stream.write_all(response.as_bytes());
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                port,
                stop,
                handle: Some(handle),
            }
        }

        fn url(&self) -> String {
            format!("http://127.0.0.1:{}/v1/health", self.port)
        }

        fn port(&self) -> u16 {
            self.port
        }
    }

    impl Drop for HealthServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    #[cfg(windows)]
    fn sleeper() -> (PathBuf, Vec<OsString>) {
        (
            PathBuf::from("cmd.exe"),
            vec![
                "/c".into(),
                "ping".into(),
                "-n".into(),
                "60".into(),
                "127.0.0.1".into(),
            ],
        )
    }

    #[cfg(target_os = "linux")]
    fn sleeper() -> (PathBuf, Vec<OsString>) {
        (PathBuf::from("sleep"), vec!["60".into()])
    }

    #[cfg(windows)]
    fn exiter() -> (PathBuf, Vec<OsString>) {
        (
            PathBuf::from("cmd.exe"),
            vec!["/c".into(), "exit".into(), "7".into()],
        )
    }

    #[cfg(target_os = "linux")]
    fn exiter() -> (PathBuf, Vec<OsString>) {
        (PathBuf::from("sh"), vec!["-c".into(), "exit 7".into()])
    }

    fn spec(dir: &Path, program: (PathBuf, Vec<OsString>), health: String) -> Spec {
        Spec {
            binary: program.0,
            args: program.1,
            data_dir: dir.to_path_buf(),
            health_url: Some(health),
        }
    }

    /// A program that creates `path` and then keeps running.
    #[cfg(windows)]
    fn file_writer(path: &Path) -> (PathBuf, Vec<OsString>) {
        (
            PathBuf::from("cmd.exe"),
            vec![
                "/c".into(),
                format!("echo x> {} & ping -n 60 127.0.0.1 >NUL", path.display()).into(),
            ],
        )
    }

    #[cfg(target_os = "linux")]
    fn file_writer(path: &Path) -> (PathBuf, Vec<OsString>) {
        (
            PathBuf::from("sh"),
            vec![
                "-c".into(),
                format!("echo x > '{}'; sleep 60", path.display()).into(),
            ],
        )
    }

    fn unprobed(dir: &Path, program: (PathBuf, Vec<OsString>)) -> Spec {
        Spec {
            binary: program.0,
            args: program.1,
            data_dir: dir.to_path_buf(),
            health_url: None,
        }
    }

    #[test]
    fn health_follows_the_response_body() {
        let dir = scratch("health");
        let server = HealthServer::start("{\"healthy\":true}");
        let child = Child::new(spec(&dir, sleeper(), server.url())).unwrap();
        assert!(child.healthy());

        let unhealthy = HealthServer::start("{\"healthy\":false}");
        let child = Child::new(spec(&dir, sleeper(), unhealthy.url())).unwrap();
        assert!(!child.healthy());

        // The word appears only in a detail string; the field decides.
        let detail = HealthServer::start("{\"healthy\":false,\"detail\":\"healthy true\"}");
        let child = Child::new(spec(&dir, sleeper(), detail.url())).unwrap();
        assert!(!child.healthy());

        let unparsable = HealthServer::start("healthy");
        let child = Child::new(spec(&dir, sleeper(), unparsable.url())).unwrap();
        assert!(!child.healthy());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unreachable_port_is_not_healthy() {
        let dir = scratch("closed");
        let server = HealthServer::start("{\"healthy\":true}");
        let port = server.port();
        drop(server);
        let child = Child::new(spec(
            &dir,
            sleeper(),
            format!("http://127.0.0.1:{port}/v1/health"),
        ))
        .unwrap();
        assert!(!child.healthy());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_started_child_runs_and_stops() {
        let dir = scratch("run");
        let server = HealthServer::start("{\"healthy\":true}");
        let mut child = Child::new(spec(&dir, sleeper(), server.url())).unwrap();
        let pid = child.start().unwrap();
        assert!(pid > 0);
        assert!(child.running());
        assert!(child.pid().is_some());
        child.stop();
        assert!(!child.running());
        assert!(child.pid().is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_healthy_waits_for_the_server() {
        let dir = scratch("ensure");
        // The first probe is refused so the child is started, then health
        // answers: the same order as a real start.
        let server = HealthServer::sequence(vec!["{\"healthy\":false}", "{\"healthy\":true}"]);
        let mut child = Child::new(spec(&dir, sleeper(), server.url())).unwrap();
        child.ensure_healthy(Duration::from_secs(5)).unwrap();
        assert!(child.running());
        child.stop();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_child_that_exits_fails_the_wait_without_the_deadline() {
        let dir = scratch("exit");
        let server = HealthServer::start("{\"healthy\":true}");
        let url = server.url();
        drop(server);
        let mut child = Child::new(spec(&dir, exiter(), url)).unwrap();
        let started = Instant::now();
        let error = child.ensure_healthy(Duration::from_secs(10)).unwrap_err();
        assert!(error.contains("exited"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(5));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_foreign_listener_is_named_instead_of_starting_a_second_child() {
        let dir = scratch("foreign");
        let server = HealthServer::start("{\"healthy\":true}");
        let mut child = Child::new(spec(&dir, sleeper(), server.url())).unwrap();
        let error = child
            .ensure_healthy(Duration::from_millis(300))
            .unwrap_err();
        assert!(error.contains("already answers"), "{error}");
        assert!(child.pid().is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_server_times_out() {
        let dir = scratch("timeout");
        let server = HealthServer::start("{\"healthy\":true}");
        let url = server.url();
        drop(server);
        let mut child = Child::new(spec(&dir, sleeper(), url)).unwrap();
        let error = child
            .ensure_healthy(Duration::from_millis(300))
            .unwrap_err();
        assert!(error.contains("did not answer"), "{error}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unprobed_spec_has_no_health() {
        let dir = scratch("unprobed");
        let child = Child::new(unprobed(&dir, sleeper())).unwrap();
        assert!(!child.healthy());
        let mut child = child;
        let error = child.ensure_healthy(Duration::from_millis(50)).unwrap_err();
        assert!(error.contains("no health URL"), "{error}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_file_waits_for_the_auth_database() {
        let dir = scratch("ensure-file");
        let db = dir.join("auth.db");
        // The program receives the serve arguments; the path is baked into the
        // command, as a fixture.
        let mut child = Child::new(unprobed(&dir, file_writer(&db))).unwrap();
        child.ensure_file(&db, Duration::from_secs(5)).unwrap();
        assert!(db.is_file());
        assert!(child.running());
        child.stop();
        assert!(!child.running());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_file_names_a_child_that_exits() {
        let dir = scratch("ensure-file-exit");
        let db = dir.join("auth.db");
        let mut child = Child::new(unprobed(&dir, exiter())).unwrap();
        let error = child.ensure_file(&db, Duration::from_secs(5)).unwrap_err();
        assert!(error.contains("exited before it created"), "{error}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_file_times_out_without_the_file() {
        let dir = scratch("ensure-file-timeout");
        let db = dir.join("auth.db");
        let mut child = Child::new(unprobed(&dir, sleeper())).unwrap();
        let error = child
            .ensure_file(&db, Duration::from_millis(300))
            .unwrap_err();
        assert!(error.contains("did not create"), "{error}");
        child.stop();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_log_appends_and_rotates_at_the_limit() {
        let dir = scratch("log");
        let path = dir.join("ntfy.log");
        fs::write(&path, vec![b'x'; (LOG_LIMIT + 1) as usize]).unwrap();
        drop(open_log(&path).unwrap());
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("--- ntfy started"));
        assert!(dir.join("ntfy.log.1").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
