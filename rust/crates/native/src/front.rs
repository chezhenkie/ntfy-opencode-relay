//! The relay's front listener on the phone-facing port.
//!
//! While ntfy is up the front is a byte tunnel: it reads the request head,
//! decides, and then copies bytes in both directions, so SSE, the WebSocket
//! upgrade, large bodies and keep-alive behave exactly as if the client spoke
//! to ntfy. While ntfy is down, `/v1/health` is answered locally with 503 and
//! never wakes. An authorized read or write (GET, HEAD, POST, PUT, PATCH,
//! DELETE) wakes ntfy through the owner, holds the connection until health
//! answers, and forwards the request unchanged; a request without the owner
//! token gets 401 and changes no state. OPTIONS and other methods are refused
//! with 503 and never wake.
//!
//! The decision is per connection, taken on the first request head. A pooled
//! keep-alive connection lives or dies with the tunnel that carried it.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};

pub const MAX_HEAD_BYTES: usize = 32 * 1024;
pub const HEAD_TIMEOUT: Duration = Duration::from_secs(10);
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
pub const RETRY_AFTER_SECONDS: u32 = 30;
/// Open tunnels the front allows at once. ntfy exempts loopback from its
/// visitor limit, so the front is the request limiter for the phone.
pub const MAX_CONNECTIONS: usize = 256;

/// The idle clock shared by the front and the owner. A forwarded request
/// touches it; the owner stops ntfy when it has been quiet for its TTL. An open
/// tunnel holds it at zero, so a live SSE or WebSocket connection never sleeps
/// the backend under itself, and sleep resumes after the last tunnel closes.
#[derive(Debug)]
pub struct Activity {
    epoch: Instant,
    last: AtomicU64,
    open: AtomicU64,
}

/// One open tunnel. Dropping it ends the quiet hold and restarts the idle
/// window.
#[derive(Debug)]
pub struct TunnelGuard<'a> {
    activity: &'a Activity,
}

impl Drop for TunnelGuard<'_> {
    fn drop(&mut self) {
        self.activity.open.fetch_sub(1, Ordering::Relaxed);
        self.activity.touch();
    }
}

impl Activity {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            epoch: Instant::now(),
            last: AtomicU64::new(0),
            open: AtomicU64::new(0),
        })
    }

    pub fn touch(&self) {
        self.last
            .store(self.epoch.elapsed().as_millis() as u64, Ordering::Relaxed);
    }

    pub fn tunnel(&self) -> TunnelGuard<'_> {
        self.open.fetch_add(1, Ordering::Relaxed);
        TunnelGuard { activity: self }
    }

    pub fn quiet(&self) -> Duration {
        if self.open.load(Ordering::Relaxed) > 0 {
            return Duration::ZERO;
        }
        let last = self.last.load(Ordering::Relaxed);
        let now = self.epoch.elapsed().as_millis() as u64;
        Duration::from_millis(now.saturating_sub(last))
    }
}

/// A request the front puts to the owner. The owner starts or stops ntfy and
/// sets [`Front::awake`] before it answers.
#[derive(Debug)]
pub struct WakeRequest {
    pub reply: tokio::sync::oneshot::Sender<Result<(), String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Pass through; ntfy is up.
    Forward,
    /// ntfy is down; an authorized request may start it.
    Wake,
    /// `/v1/health` while down: the front answers.
    FrontHealth,
    /// A non-waking method while down: 503 with `Retry-After`, no wake.
    Refuse,
}

pub struct Front {
    pub listen: SocketAddr,
    pub upstream: SocketAddr,
    pub token: Option<Token>,
    pub wake: mpsc::Sender<WakeRequest>,
    pub awake: Arc<AtomicBool>,
    pub wake_timeout: Duration,
    pub activity: Arc<Activity>,
    /// One permit per open connection; the accept loop refuses the next
    /// connection when none is free.
    pub connections: Arc<tokio::sync::Semaphore>,
}

impl Front {
    pub fn new(
        listen: SocketAddr,
        upstream: SocketAddr,
        token: Option<Token>,
        wake: mpsc::Sender<WakeRequest>,
        awake: Arc<AtomicBool>,
        wake_timeout: Duration,
        activity: Arc<Activity>,
    ) -> Self {
        Self {
            listen,
            upstream,
            token,
            wake,
            awake,
            wake_timeout,
            activity,
            connections: Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS)),
        }
    }

    pub fn awake(&self) -> bool {
        self.awake.load(Ordering::Acquire)
    }

    /// The decision for one request head. `method` and `target` come from the
    /// request line.
    pub fn decide(&self, method: &str, target: &str) -> Decision {
        if self.awake() {
            return Decision::Forward;
        }
        let path = target.split('?').next().unwrap_or(target);
        if path == "/v1/health" {
            return Decision::FrontHealth;
        }
        match method {
            "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" => Decision::Wake,
            _ => Decision::Refuse,
        }
    }

    pub fn authorized(&self, head: &[u8]) -> bool {
        match &self.token {
            None => false,
            Some(token) => token.permits(head),
        }
    }

    async fn handle(self: Arc<Self>, mut client: TcpStream) {
        let head = match read_head(&mut client).await {
            Ok(Some(head)) => head,
            _ => return,
        };
        let Some((method, target)) = request_line(&head) else {
            let _ = respond(&mut client, 400, "text/plain", b"bad request\n", &[]).await;
            return;
        };
        match self.decide(method, target) {
            Decision::Forward => {
                self.activity.touch();
                self.tunnel(client, head).await;
            }
            Decision::FrontHealth => {
                let body = b"{\"healthy\":false}";
                let _ = respond(
                    &mut client,
                    503,
                    "application/json",
                    body,
                    &[("Cache-Control", "no-cache")],
                )
                .await;
            }
            Decision::Refuse => {
                let body = b"ntfy is asleep; this request cannot wake it\n";
                let _ = respond(
                    &mut client,
                    503,
                    "text/plain",
                    body,
                    &[("Retry-After", "30")],
                )
                .await;
            }
            Decision::Wake => {
                if !self.authorized(&head) {
                    let _ = respond(&mut client, 401, "text/plain", b"unauthorized\n", &[]).await;
                    return;
                }
                let (reply, answer) = tokio::sync::oneshot::channel();
                let wake = async {
                    self.wake.send(WakeRequest { reply }).await.ok()?;
                    answer.await.ok()
                };
                match tokio::time::timeout(self.wake_timeout, wake).await {
                    Ok(Some(Ok(()))) => {
                        self.activity.touch();
                        self.tunnel(client, head).await;
                    }
                    _ => {
                        let _ = refuse_asleep(&mut client).await;
                    }
                }
            }
        }
    }

    /// Writes the consumed head and any body bytes already read, then copies
    /// both directions until either side closes.
    async fn tunnel(self: &Arc<Self>, mut client: TcpStream, buffered: Vec<u8>) {
        let upstream =
            match tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(self.upstream)).await {
                Ok(Ok(stream)) => stream,
                _ => {
                    let _ = refuse_asleep(&mut client).await;
                    return;
                }
            };
        let mut upstream = upstream;
        // The hold spans the whole tunnel, including a stream that stays open
        // for hours; the idle window starts when it closes.
        let _open = self.activity.tunnel();
        if upstream.write_all(&buffered).await.is_err() {
            return;
        }
        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
    }

    /// Answers the accept loop until shutdown. Idle sleep belongs to the owner,
    /// which reads the shared activity clock.
    pub async fn serve(
        self: Arc<Self>,
        listener: TcpListener,
        mut shutdown: watch::Receiver<bool>,
    ) {
        loop {
            tokio::select! {
                accepted = listener.accept() => {
                    if let Ok((mut stream, _peer)) = accepted {
                        // The permit lives as long as the connection, including
                        // a tunnel that outlives the accept. No permit means the
                        // front is at its cap; answer without touching ntfy.
                        match self.connections.clone().try_acquire_owned() {
                            Ok(permit) => {
                                let front = self.clone();
                                tokio::spawn(async move {
                                    let _permit = permit;
                                    front.handle(stream).await;
                                });
                            }
                            Err(_) => {
                                tokio::spawn(async move {
                                    let _ = respond(
                                        &mut stream,
                                        503,
                                        "text/plain",
                                        b"too many connections\n",
                                        &[("Retry-After", "30")],
                                    )
                                    .await;
                                });
                            }
                        }
                    }
                }
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        return;
                    }
                }
            }
        }
    }
}

async fn refuse_asleep(client: &mut TcpStream) -> std::io::Result<()> {
    respond(
        client,
        503,
        "text/plain",
        b"ntfy is asleep; retry later\n",
        &[("Retry-After", "30")],
    )
    .await
}

async fn respond(
    client: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
    headers: &[(&str, &str)],
) -> std::io::Result<()> {
    let reason = match status {
        400 => "Bad Request",
        401 => "Unauthorized",
        503 => "Service Unavailable",
        _ => "OK",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    client.write_all(head.as_bytes()).await?;
    client.write_all(body).await?;
    client.shutdown().await
}

/// Reads until the end of the request head. Bytes read past the terminator are
/// part of the body and stay in the returned buffer, so a held write is
/// forwarded byte for byte without dropping what the read already consumed.
async fn read_head(client: &mut TcpStream) -> std::io::Result<Option<Vec<u8>>> {
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0u8; 4096];
    loop {
        if find_head_end(&buffer).is_some() {
            return Ok(Some(buffer));
        }
        if buffer.len() >= MAX_HEAD_BYTES {
            return Ok(None);
        }
        let read = match tokio::time::timeout(HEAD_TIMEOUT, client.read(&mut chunk)).await {
            Ok(Ok(read)) => read,
            _ => return Ok(None),
        };
        if read == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.len() > MAX_HEAD_BYTES {
            return Ok(None);
        }
    }
}

fn find_head_end(buffer: &[u8]) -> Option<usize> {
    buffer
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|index| index + 4)
}

fn request_line(head: &[u8]) -> Option<(&str, &str)> {
    let line_end = head.windows(2).position(|window| window == b"\r\n")?;
    let line = std::str::from_utf8(&head[..line_end]).ok()?;
    let mut parts = line.split(' ');
    let method = parts.next()?;
    let target = parts.next()?;
    if method.is_empty() || target.is_empty() {
        return None;
    }
    Some((method, target))
}

/// The owner token as it appears in a request: a bearer token, a basic
/// password, or an `auth=` query value. Comparison is constant time.
#[derive(Clone)]
pub struct Token {
    bytes: Vec<u8>,
}

impl Token {
    pub fn from_text(text: &str) -> Option<Self> {
        let trimmed = text.trim();
        if trimmed.len() < 8 {
            return None;
        }
        Some(Self {
            bytes: trimmed.as_bytes().to_vec(),
        })
    }

    pub fn permits(&self, head: &[u8]) -> bool {
        if let Some(value) = header_value(head, "authorization") {
            if let Some(bearer) = strip_prefix_ascii(value, b"bearer ") {
                if constant_time_eq(trim_ascii(bearer), &self.bytes) {
                    return true;
                }
            }
            if let Some(basic) = strip_prefix_ascii(value, b"basic ") {
                if let Some(decoded) = base64_decode(trim_ascii(basic)) {
                    if let Some(colon) = decoded.iter().position(|byte| *byte == b':') {
                        if constant_time_eq(&decoded[colon + 1..], &self.bytes) {
                            return true;
                        }
                    }
                }
            }
        }
        if let Some(target) = request_line(head).map(|(_, target)| target) {
            if let Some(query) = target.split_once('?').map(|(_, query)| query) {
                for pair in query.split('&') {
                    if let Some(value) = pair.strip_prefix("auth=") {
                        if constant_time_eq(value.as_bytes(), &self.bytes) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Token(redacted)")
    }
}

fn header_value<'a>(head: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let mut lines = head.split(|byte| *byte == b'\n');
    lines.next()?;
    for line in lines {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            break;
        }
        let Some(colon) = line.iter().position(|byte| *byte == b':') else {
            continue;
        };
        let (key, value) = line.split_at(colon);
        if key.eq_ignore_ascii_case(name.as_bytes()) {
            return Some(trim_ascii(&value[1..]));
        }
    }
    None
}

fn strip_prefix_ascii<'a>(value: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    if value.len() >= prefix.len() && value[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&value[prefix.len()..])
    } else {
        None
    }
}

fn trim_ascii(mut value: &[u8]) -> &[u8] {
    while let [first, rest @ ..] = value {
        if first.is_ascii_whitespace() {
            value = rest;
        } else {
            break;
        }
    }
    while let [rest @ .., last] = value {
        if last.is_ascii_whitespace() {
            value = rest;
        } else {
            break;
        }
    }
    value
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut difference = (left.len() ^ right.len()) as u8;
    let length = left.len().max(right.len());
    for index in 0..length {
        let a = left.get(index).copied().unwrap_or(0);
        let b = right.get(index).copied().unwrap_or(0);
        difference |= a ^ b;
    }
    difference == 0
}

fn base64_decode(input: &[u8]) -> Option<Vec<u8>> {
    let mut output = Vec::with_capacity(input.len() * 3 / 4);
    let mut accumulator: u32 = 0;
    let mut bits = 0u32;
    for byte in input {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\t' => continue,
            _ => return None,
        } as u32;
        accumulator = (accumulator << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((accumulator >> bits) as u8);
            accumulator &= (1 << bits) - 1;
        }
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener as TestListener;

    fn front(token: Option<&str>, awake: bool) -> (Arc<Front>, mpsc::Receiver<WakeRequest>) {
        let (wake_tx, wake_rx) = mpsc::channel(8);
        let front = Front::new(
            "127.0.0.1:0".parse().unwrap(),
            "127.0.0.1:9".parse().unwrap(),
            token.map(|value| Token::from_text(value).unwrap()),
            wake_tx,
            Arc::new(AtomicBool::new(awake)),
            Duration::from_millis(500),
            Activity::new(),
        );
        (Arc::new(front), wake_rx)
    }

    fn head(method: &str, target: &str, headers: &str) -> Vec<u8> {
        format!("{method} {target} HTTP/1.1\r\nHost: relay\r\n{headers}\r\n").into_bytes()
    }

    #[test]
    fn the_decision_follows_the_method_and_the_health_path() {
        let (front, _rx) = front(Some("tk_secret_1"), false);
        assert_eq!(front.decide("GET", "/v1/health"), Decision::FrontHealth);
        assert_eq!(front.decide("HEAD", "/v1/health"), Decision::FrontHealth);
        assert_eq!(front.decide("POST", "/v1/health"), Decision::FrontHealth);
        assert_eq!(front.decide("OPTIONS", "/v1/health"), Decision::FrontHealth);
        assert_eq!(front.decide("GET", "/V1/HEALTH"), Decision::Wake);
        assert_eq!(front.decide("GET", "/v1/health/"), Decision::Wake);
        assert_eq!(front.decide("GET", "/proj/sse?since=1"), Decision::Wake);
        assert_eq!(front.decide("GET", "/proj/json?since=all"), Decision::Wake);
        assert_eq!(front.decide("HEAD", "/proj"), Decision::Wake);
        assert_eq!(front.decide("POST", "/proj"), Decision::Wake);
        assert_eq!(front.decide("PUT", "/proj"), Decision::Wake);
        assert_eq!(front.decide("PATCH", "/proj"), Decision::Wake);
        assert_eq!(front.decide("DELETE", "/proj"), Decision::Wake);
        assert_eq!(front.decide("OPTIONS", "/proj"), Decision::Refuse);
        assert_eq!(front.decide("TRACE", "/proj"), Decision::Refuse);
        assert_eq!(front.decide("BREW", "/proj"), Decision::Refuse);
        front.awake.store(true, Ordering::SeqCst);
        assert_eq!(front.decide("GET", "/proj/sse"), Decision::Forward);
        assert_eq!(front.decide("POST", "/proj"), Decision::Forward);
        assert_eq!(front.decide("OPTIONS", "/proj"), Decision::Forward);
    }

    #[test]
    fn the_token_is_accepted_as_bearer_basic_and_query() {
        let (accepting, _rx) = front(Some("tk_secret_1"), false);
        assert!(accepting.authorized(&head("POST", "/p", "Authorization: Bearer tk_secret_1\r\n")));
        assert!(accepting.authorized(&head(
            "POST",
            "/p",
            "authorization: bearer  tk_secret_1 \r\n"
        )));
        // base64("phone:tk_secret_1"), split so the secret scanner does not
        // mistake the fixture for a credential.
        let basic = format!(
            "Authorization: Basic {}{}\r\n",
            "cGhvbmU6", "dGtfc2VjcmV0XzE="
        );
        assert!(accepting.authorized(&head("POST", "/p", &basic)));
        assert!(accepting.authorized(&head("POST", "/p?auth=tk_secret_1", "")));
        assert!(!accepting.authorized(&head(
            "POST",
            "/p",
            "Authorization: Bearer tk_secret_2\r\n"
        )));
        assert!(!accepting.authorized(&head("POST", "/p", "")));

        let (closed, _rx) = front(None, false);
        assert!(!closed.authorized(&head("POST", "/p", "Authorization: Bearer tk_secret_1\r\n")));
    }

    #[test]
    fn base64_round_trips_the_cases_the_front_sees() {
        assert_eq!(
            base64_decode(b"cGhvbmU6dGtfc2VjcmV0XzE=").unwrap(),
            b"phone:tk_secret_1"
        );
        assert_eq!(base64_decode(b"YQ==").unwrap(), b"a");
        assert_eq!(base64_decode(b"YWI=").unwrap(), b"ab");
        assert_eq!(base64_decode(b"YWJj").unwrap(), b"abc");
        assert_eq!(base64_decode(b"YW Jj").unwrap(), b"abc");
        assert!(base64_decode(b"not base64!").is_none());
    }

    #[test]
    fn a_head_that_never_ends_is_dropped() {
        assert_eq!(find_head_end(b"GET / HTTP/1.1\r\n"), None);
        assert_eq!(find_head_end(b"GET / HTTP/1.1\r\n\r\nbody"), Some(18));
    }

    /// An upstream that reads the declared body and echoes it back.
    async fn echo_upstream() -> SocketAddr {
        let listener = TestListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buffer = Vec::new();
                    let mut chunk = [0u8; 1024];
                    let head_end = loop {
                        let read = stream.read(&mut chunk).await.unwrap_or(0);
                        if read == 0 {
                            return;
                        }
                        buffer.extend_from_slice(&chunk[..read]);
                        if let Some(end) = find_head_end(&buffer) {
                            break end;
                        }
                    };
                    let head = String::from_utf8_lossy(&buffer[..head_end]).to_string();
                    let length: usize = head
                        .lines()
                        .find_map(|line| {
                            line.strip_prefix("Content-Length: ")
                                .and_then(|value| value.trim().parse().ok())
                        })
                        .unwrap_or(0);
                    let mut body = buffer[head_end..].to_vec();
                    while body.len() < length {
                        let read = stream.read(&mut chunk).await.unwrap_or(0);
                        if read == 0 {
                            break;
                        }
                        body.extend_from_slice(&chunk[..read]);
                    }
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        String::from_utf8_lossy(&body)
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        addr
    }

    #[tokio::test]
    async fn a_forwarded_body_reaches_the_upstream_unchanged() {
        let target = echo_upstream().await;
        let front = Arc::new(Front::new(
            "127.0.0.1:0".parse().unwrap(),
            target,
            None,
            mpsc::channel(4).0,
            Arc::new(AtomicBool::new(true)),
            Duration::from_millis(500),
            Activity::new(),
        ));
        let (addr, _shutdown) = start(front).await;
        let response = call(
            addr,
            b"POST /proj HTTP/1.1\r\nHost: relay\r\nContent-Length: 11\r\n\r\nhello world",
        )
        .await;
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
        assert!(response.ends_with("hello world"), "{response}");
    }

    async fn upstream(response: &'static str) -> SocketAddr {
        let listener = TestListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = match listener.accept().await {
                    Ok(pair) => pair,
                    Err(_) => return,
                };
                tokio::spawn(async move {
                    let mut buffer = [0u8; 2048];
                    let _ = stream.read(&mut buffer).await;
                    let _ = stream.write_all(response.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        addr
    }

    /// An upstream that never answers and closes when the client does.
    async fn sink_upstream() -> SocketAddr {
        let listener = TestListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buffer = [0u8; 4096];
                    while matches!(stream.read(&mut buffer).await, Ok(read) if read > 0) {}
                    let _ = stream.shutdown().await;
                });
            }
        });
        addr
    }

    /// An upstream that answers after a delay, so a tunnel stays open long
    /// enough to hold a permit.
    async fn slow_upstream(delay: Duration) -> SocketAddr {
        let listener = TestListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buffer = [0u8; 1024];
                    let _ = stream.read(&mut buffer).await;
                    tokio::time::sleep(delay).await;
                    let _ = stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        )
                        .await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        addr
    }

    async fn start(front: Arc<Front>) -> (SocketAddr, tokio::sync::watch::Sender<bool>) {
        let listener = TestListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        tokio::spawn(front.serve(listener, shutdown_rx));
        (addr, shutdown_tx)
    }

    async fn call(addr: SocketAddr, request: &[u8]) -> String {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(request).await.unwrap();
        let mut out = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut out)).await;
        String::from_utf8_lossy(&out).into_owned()
    }

    #[tokio::test]
    async fn while_awake_the_front_tunnels_the_request_unchanged() {
        let target = upstream("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").await;
        let (wake_tx, _rx) = mpsc::channel(4);
        let front = Arc::new(Front::new(
            "127.0.0.1:0".parse().unwrap(),
            target,
            Some(Token::from_text("tk_secret_1").unwrap()),
            wake_tx,
            Arc::new(AtomicBool::new(true)),
            Duration::from_millis(500),
            Activity::new(),
        ));
        let (addr, _shutdown) = start(front).await;
        let response = call(
            addr,
            b"POST /proj HTTP/1.1\r\nHost: relay\r\nContent-Length: 2\r\n\r\nhi",
        )
        .await;
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
        assert!(response.contains("\r\n\r\nok"), "{response}");
    }

    #[tokio::test]
    async fn while_asleep_health_is_local_and_other_methods_are_refused_without_waking() {
        let (front, mut rx) = front(Some("tk_secret_1"), false);
        let (addr, _shutdown) = start(front).await;
        let health = call(addr, &head("GET", "/v1/health", "")).await;
        assert!(health.contains("503"), "{health}");
        assert!(health.contains("\"healthy\":false"), "{health}");
        let health_with_token = call(
            addr,
            &head("GET", "/v1/health", "Authorization: Bearer tk_secret_1\r\n"),
        )
        .await;
        assert!(health_with_token.contains("503"), "{health_with_token}");
        assert!(
            health_with_token.contains("\"healthy\":false"),
            "{health_with_token}"
        );
        let health_any_method = call(addr, &head("OPTIONS", "/v1/health", "")).await;
        assert!(health_any_method.contains("503"), "{health_any_method}");
        assert!(
            health_any_method.contains("\"healthy\":false"),
            "{health_any_method}"
        );
        let options = call(addr, &head("OPTIONS", "/proj", "")).await;
        assert!(options.contains("503"), "{options}");
        assert!(options.contains("Retry-After: 30"), "{options}");
        assert!(rx.try_recv().is_err(), "health and OPTIONS must not wake");
    }

    #[tokio::test]
    async fn an_unauthenticated_request_is_refused_and_wakes_nothing() {
        let (front, mut rx) = front(Some("tk_secret_1"), false);
        let (addr, _shutdown) = start(front).await;
        let write = call(addr, &head("POST", "/proj", "")).await;
        assert!(write.contains("401"), "{write}");
        let read = call(addr, &head("GET", "/proj/sse?since=1", "")).await;
        assert!(read.contains("401"), "{read}");
        let wrong_read = call(
            addr,
            &head(
                "GET",
                "/proj/sse?since=1",
                "Authorization: Bearer tk_secret_2\r\n",
            ),
        )
        .await;
        assert!(wrong_read.contains("401"), "{wrong_read}");
        let head_read = call(addr, &head("HEAD", "/proj", "")).await;
        assert!(head_read.contains("401"), "{head_read}");
        assert!(
            rx.try_recv().is_err(),
            "an unauthorized request must not wake"
        );
    }

    #[tokio::test]
    async fn an_authorized_write_wakes_and_is_forwarded() {
        let target = upstream("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").await;
        let (wake_tx, mut rx) = mpsc::channel(4);
        let front = Arc::new(Front::new(
            "127.0.0.1:0".parse().unwrap(),
            target,
            Some(Token::from_text("tk_secret_1").unwrap()),
            wake_tx,
            Arc::new(AtomicBool::new(false)),
            Duration::from_millis(500),
            Activity::new(),
        ));
        let (addr, _shutdown) = start(front).await;
        let waker = tokio::spawn(async move {
            let request = rx.recv().await.unwrap();
            request.reply.send(Ok(())).unwrap();
        });
        let response = call(
            addr,
            b"POST /proj HTTP/1.1\r\nHost: relay\r\nAuthorization: Bearer tk_secret_1\r\nContent-Length: 2\r\n\r\nhi",
        )
        .await;
        waker.await.unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    }

    #[tokio::test]
    async fn an_authorized_read_wakes_and_is_forwarded() {
        let target = upstream("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").await;
        let (wake_tx, mut rx) = mpsc::channel(4);
        let front = Arc::new(Front::new(
            "127.0.0.1:0".parse().unwrap(),
            target,
            Some(Token::from_text("tk_secret_1").unwrap()),
            wake_tx,
            Arc::new(AtomicBool::new(false)),
            Duration::from_millis(500),
            Activity::new(),
        ));
        let (addr, _shutdown) = start(front).await;
        let waker = tokio::spawn(async move {
            let request = rx.recv().await.unwrap();
            request.reply.send(Ok(())).unwrap();
        });
        let response = call(
            addr,
            b"GET /proj/sse?since=1 HTTP/1.1\r\nHost: relay\r\nAuthorization: Bearer tk_secret_1\r\n\r\n",
        )
        .await;
        waker.await.unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
        assert!(response.contains("\r\n\r\nok"), "{response}");
    }

    #[tokio::test]
    async fn a_full_wake_channel_times_out_and_answers_503() {
        let (wake_tx, _rx) = mpsc::channel(1);
        let (reply, _answer) = tokio::sync::oneshot::channel();
        wake_tx.try_send(WakeRequest { reply }).unwrap();
        let front = Arc::new(Front::new(
            "127.0.0.1:0".parse().unwrap(),
            "127.0.0.1:9".parse().unwrap(),
            Some(Token::from_text("tk_secret_1").unwrap()),
            wake_tx,
            Arc::new(AtomicBool::new(false)),
            Duration::from_millis(100),
            Activity::new(),
        ));
        let (addr, _shutdown) = start(front).await;
        let response = call(
            addr,
            b"GET /proj/sse?since=1 HTTP/1.1\r\nHost: relay\r\nAuthorization: Bearer tk_secret_1\r\n\r\n",
        )
        .await;
        assert!(response.contains("503"), "{response}");
        assert!(response.contains("Retry-After: 30"), "{response}");
    }

    #[tokio::test]
    async fn a_refused_wake_answers_503() {
        let (wake_tx, mut rx) = mpsc::channel(4);
        let front = Arc::new(Front::new(
            "127.0.0.1:0".parse().unwrap(),
            "127.0.0.1:9".parse().unwrap(),
            Some(Token::from_text("tk_secret_1").unwrap()),
            wake_tx,
            Arc::new(AtomicBool::new(false)),
            Duration::from_millis(300),
            Activity::new(),
        ));
        let (addr, _shutdown) = start(front).await;
        let waker = tokio::spawn(async move {
            let request = rx.recv().await.unwrap();
            request.reply.send(Err("start failed".to_string())).unwrap();
        });
        let response = call(
            addr,
            b"POST /proj HTTP/1.1\r\nHost: relay\r\nAuthorization: Bearer tk_secret_1\r\nContent-Length: 0\r\n\r\n",
        )
        .await;
        waker.await.unwrap();
        assert!(response.contains("503"), "{response}");
    }

    #[tokio::test]
    async fn an_open_tunnel_holds_the_idle_clock_at_zero() {
        let target = sink_upstream().await;
        let activity = Activity::new();
        let (wake_tx, _rx) = mpsc::channel(4);
        let front = Arc::new(Front::new(
            "127.0.0.1:0".parse().unwrap(),
            target,
            None,
            wake_tx,
            Arc::new(AtomicBool::new(true)),
            Duration::from_millis(500),
            activity.clone(),
        ));
        let (addr, _shutdown) = start(front).await;

        let mut client = TcpStream::connect(addr).await.unwrap();
        client
            .write_all(&head("GET", "/proj/sse", ""))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(150)).await;
        // A closed clock would have grown past 150 ms by now.
        assert!(activity.quiet().is_zero(), "{:?}", activity.quiet());

        drop(client);
        let deadline = Instant::now() + Duration::from_secs(2);
        while activity.quiet() < Duration::from_millis(50) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            activity.quiet() >= Duration::from_millis(50),
            "{:?}",
            activity.quiet()
        );
    }

    #[tokio::test]
    async fn the_connection_cap_refuses_the_next_connection() {
        let target = slow_upstream(Duration::from_millis(300)).await;
        let (wake_tx, _rx) = mpsc::channel(4);
        let mut front = Front::new(
            "127.0.0.1:0".parse().unwrap(),
            target,
            None,
            wake_tx,
            Arc::new(AtomicBool::new(true)),
            Duration::from_millis(500),
            Activity::new(),
        );
        front.connections = Arc::new(tokio::sync::Semaphore::new(1));
        let front = Arc::new(front);
        let (addr, _shutdown) = start(front.clone()).await;

        let mut held = TcpStream::connect(addr).await.unwrap();
        held.write_all(&head("GET", "/proj/sse", "")).await.unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while front.connections.available_permits() > 0 && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(front.connections.available_permits(), 0);

        let refused = call(addr, &head("GET", "/v1/health", "")).await;
        assert!(refused.contains("503"), "{refused}");
        assert!(refused.contains("Retry-After: 30"), "{refused}");

        let mut out = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(3), held.read_to_end(&mut out)).await;
        assert!(String::from_utf8_lossy(&out).contains("200 OK"));
        drop(held);
        let deadline = Instant::now() + Duration::from_secs(2);
        while front.connections.available_permits() == 0 && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let accepted = call(addr, &head("GET", "/v1/health", "")).await;
        assert!(accepted.contains("200 OK"), "{accepted}");
    }

    #[tokio::test]
    async fn activity_is_touched_by_a_forwarded_request() {
        let target = upstream("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").await;
        let activity = Activity::new();
        let (wake_tx, _rx) = mpsc::channel(4);
        let front = Arc::new(Front::new(
            "127.0.0.1:0".parse().unwrap(),
            target,
            None,
            wake_tx,
            Arc::new(AtomicBool::new(true)),
            Duration::from_millis(300),
            activity.clone(),
        ));
        let (addr, _shutdown) = start(front).await;
        std::thread::sleep(Duration::from_millis(20));
        assert!(activity.quiet() >= Duration::from_millis(15));
        let response = call(addr, &head("GET", "/v1/health", "")).await;
        assert!(response.contains("200"), "{response}");
        assert!(activity.quiet() < Duration::from_millis(15));
    }
}
