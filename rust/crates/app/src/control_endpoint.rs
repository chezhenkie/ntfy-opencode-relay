//! Daemon side of the loopback control endpoint.
//!
//! The listener, framing, and bearer check live in `ntfy_relay_control::server`.
//! This module routes one request and forwards the calls that need the running
//! discovery, config write, or shutdown to the main loop.

use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ntfy_relay_control::policy::{self, PolicyError};
use ntfy_relay_control::runtime::{new_token, ControlFile};
use ntfy_relay_control::server::{Handler, Request, Response, Server};
use ntfy_relay_control::types::{
    compute_body_hash, is_valid_body_hash, verify_body_hash, BridgeEnvelope, ErrorCode,
    HerdrRequest, Mode, ModePlanData, ModeRequest, PathRequest, PromptRequest, ReplyRequest,
    TopicsData, WakeAckRequest, WakeData,
};
use ntfy_relay_core::adapter::PermissionDecision;
use ntfy_relay_core::config::Config;
use ntfy_relay_herdr::{HerdrError, HerdrExecutor, MAX_ANSWER_BYTES};
use tokio::sync::mpsc as call_channel;

use crate::discovery::ProjectMap;
use crate::logger::Logger;

/// How long a request waits for the main loop before answering `internal`.
pub const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
/// `sessions`, `prompt` and `reply` wait on the OpenCode API, whose own
/// timeout is 30 s; the handler wait covers one call with margin. Every other
/// route keeps `REPLY_TIMEOUT`.
pub const OPENCODE_REPLY_TIMEOUT: Duration = Duration::from_secs(35);

pub enum ControlCall {
    Topics(mpsc::Sender<Response>),
    Add {
        path: String,
        reply: mpsc::Sender<Response>,
    },
    Remove {
        path: String,
        reply: mpsc::Sender<Response>,
    },
    Status(mpsc::Sender<Response>),
    Stop(mpsc::Sender<Response>),
    Sessions(mpsc::Sender<Response>),
    Prompt {
        request: PromptRequest,
        reply: mpsc::Sender<Response>,
    },
    ReplyPermission {
        session: String,
        permission: String,
        decision: PermissionDecision,
        reply: mpsc::Sender<Response>,
    },
    ReplyForm {
        session: String,
        form: String,
        text: String,
        reply: mpsc::Sender<Response>,
    },
    Stats(mpsc::Sender<Response>),
    Wake(mpsc::Sender<Response>),
    WakeAck {
        id: String,
        reply: mpsc::Sender<Response>,
    },
    Bridge {
        envelope: BridgeEnvelope,
        /// The exact envelope bytes as received, delivered as prompt text
        /// without re-serialization.
        body: String,
        reply: mpsc::Sender<Response>,
    },
    BridgeQueue {
        entry: BridgeInboxEntry,
        reply: mpsc::Sender<Response>,
    },
    BridgeInbox(mpsc::Sender<Response>),
    BridgeAck {
        id: String,
        reply: mpsc::Sender<Response>,
    },
}

pub struct AppHandler {
    calls: call_channel::Sender<ControlCall>,
    deploy: PathBuf,
    herdr: Arc<dyn HerdrExecutor>,
    logger: Logger,
}

impl AppHandler {
    fn ask(&self, make: impl FnOnce(mpsc::Sender<Response>) -> ControlCall) -> Response {
        self.ask_timeout(make, REPLY_TIMEOUT)
    }

    fn ask_timeout(
        &self,
        make: impl FnOnce(mpsc::Sender<Response>) -> ControlCall,
        timeout: Duration,
    ) -> Response {
        let (reply, answer) = mpsc::channel();
        if self.calls.blocking_send(make(reply)).is_err() {
            return Response::error(ErrorCode::Internal, "relay is stopping");
        }
        match answer.recv_timeout(timeout) {
            Ok(response) => response,
            Err(RecvTimeoutError::Timeout) => {
                Response::error(ErrorCode::Internal, "relay did not answer")
            }
            Err(RecvTimeoutError::Disconnected) => {
                Response::error(ErrorCode::Internal, "relay is stopping")
            }
        }
    }

    fn edit(&self, body: &[u8], add: bool) -> Response {
        let path = match serde_json::from_slice::<PathRequest>(body) {
            Ok(request) => request.path,
            Err(_) => {
                return Response::error(ErrorCode::Invalid, "body must be {\"path\":\"<folder>\"}")
            }
        };
        self.ask(move |reply| {
            if add {
                ControlCall::Add { path, reply }
            } else {
                ControlCall::Remove { path, reply }
            }
        })
    }

    fn prompt(&self, body: &[u8]) -> Response {
        let request: PromptRequest = match serde_json::from_slice(body) {
            Ok(request) => request,
            Err(_) => {
                return Response::error(
                    ErrorCode::Invalid,
                    "body must be {\"project\":\"<path>\",\"text\":\"<text>\",\"files\":[{\"path\":\"<path>\",\"bodyHash\":\"blake3:<64 hex>\"}]}",
                )
            }
        };
        if request.project.trim().is_empty() {
            return Response::error(ErrorCode::Invalid, "project is required");
        }
        if request
            .session
            .as_deref()
            .is_some_and(|session| session.trim().is_empty())
        {
            return Response::error(ErrorCode::Invalid, "session must be an id or null");
        }
        if request.create && request.session.is_some() {
            return Response::error(ErrorCode::Invalid, "create needs a null session");
        }
        if request.text.trim().is_empty() && request.files.is_empty() {
            return Response::error(ErrorCode::Invalid, "text or at least one file is required");
        }
        for file in &request.files {
            let path = &file.path;
            if !Path::new(path).is_file() {
                return Response::error(ErrorCode::Invalid, &format!("file not found: {path}"));
            }
            let hash = &file.body_hash;
            if !is_valid_body_hash(hash) {
                return Response::error(
                    ErrorCode::Invalid,
                    "file bodyHash must be blake3: plus 64 lowercase hex characters",
                );
            }
            let bytes = match std::fs::read(path) {
                Ok(bytes) => bytes,
                Err(_) => {
                    return Response::error(ErrorCode::Invalid, &format!("file not found: {path}"))
                }
            };
            if !verify_body_hash(&bytes, hash) {
                return Response::error(ErrorCode::Invalid, "file bodyHash mismatch");
            }
        }
        self.ask_timeout(
            move |reply| ControlCall::Prompt { request, reply },
            OPENCODE_REPLY_TIMEOUT,
        )
    }

    fn reply(&self, body: &[u8]) -> Response {
        let request: ReplyRequest = match serde_json::from_slice(body) {
            Ok(request) => request,
            Err(_) => {
                return Response::error(
                    ErrorCode::Invalid,
                    "body must name a session and a permission or form id",
                )
            }
        };
        let Some(session) = request.session.filter(|value| !value.trim().is_empty()) else {
            return Response::error(ErrorCode::Invalid, "session is required");
        };
        let session = session.trim().to_string();
        let permission = request.permission.filter(|value| !value.trim().is_empty());
        let form = request.form.filter(|value| !value.trim().is_empty());
        match (permission, form) {
            (Some(_), Some(_)) => {
                Response::error(ErrorCode::Invalid, "give permission or form, not both")
            }
            (None, None) => {
                Response::error(ErrorCode::Invalid, "permission or form id is required")
            }
            (Some(permission), None) => {
                let Some(decision) = request.decision.as_deref().and_then(parse_decision) else {
                    return Response::error(
                        ErrorCode::Invalid,
                        "decision must be once, always, or reject",
                    );
                };
                let permission = permission.trim().to_string();
                self.ask_timeout(
                    move |reply| ControlCall::ReplyPermission {
                        session,
                        permission,
                        decision,
                        reply,
                    },
                    OPENCODE_REPLY_TIMEOUT,
                )
            }
            (None, Some(form)) => {
                let form = form.trim().to_string();
                let text = request.text.unwrap_or_default();
                self.ask_timeout(
                    move |reply| ControlCall::ReplyForm {
                        session,
                        form,
                        text,
                        reply,
                    },
                    OPENCODE_REPLY_TIMEOUT,
                )
            }
        }
    }

    fn wake_ack(&self, body: &[u8]) -> Response {
        let request: WakeAckRequest = match serde_json::from_slice(body) {
            Ok(request) => request,
            Err(_) => return Response::error(ErrorCode::Invalid, "body must be {\"id\":\"<id>\"}"),
        };
        if request.id.trim().is_empty() {
            return Response::error(ErrorCode::Invalid, "body must be {\"id\":\"<id>\"}");
        }
        let id = request.id.trim().to_string();
        self.ask(move |reply| ControlCall::WakeAck { id, reply })
    }

    fn bridge_deliver(&self, body: &[u8]) -> Response {
        let parsed = match parse_bridge_carrier(body) {
            Ok(parsed) => parsed,
            Err(error) => return error,
        };
        self.ask_timeout(
            move |reply| ControlCall::Bridge {
                envelope: parsed.envelope,
                body: parsed.body,
                reply,
            },
            OPENCODE_REPLY_TIMEOUT,
        )
    }

    fn bridge_queue(&self, body: &[u8]) -> Response {
        let parsed = match parse_bridge_carrier(body) {
            Ok(parsed) => parsed,
            Err(error) => return error,
        };
        let entry = BridgeInboxEntry {
            envelope: parsed.envelope,
            body: parsed.body,
            body_hash: parsed.body_hash,
        };
        self.ask(move |reply| ControlCall::BridgeQueue { entry, reply })
    }

    fn bridge_ack(&self, body: &[u8]) -> Response {
        let request: WakeAckRequest = match serde_json::from_slice(body) {
            Ok(request) => request,
            Err(_) => return Response::error(ErrorCode::Invalid, "body must be {\"id\":\"<id>\"}"),
        };
        if request.id.trim().is_empty() {
            return Response::error(ErrorCode::Invalid, "body must be {\"id\":\"<id>\"}");
        }
        let id = request.id.trim().to_string();
        self.ask(move |reply| ControlCall::BridgeAck { id, reply })
    }

    fn herdr(&self, body: &[u8]) -> Response {
        let response = match serde_json::from_slice::<HerdrRequest>(body) {
            Ok(request) => match self.herdr.execute(&request.method, &request.args) {
                Ok(data) => {
                    let mut inner = Response::ok(data);
                    let wrapped = wrap_body_hash(inner.clone());
                    if wrapped.body.len() > MAX_ANSWER_BYTES {
                        inner =
                            Response::error(ErrorCode::OutputTooLarge, "executor answer too large");
                    }
                    inner
                }
                Err(error) => {
                    let code = match &error {
                        HerdrError::InvalidMethod
                        | HerdrError::UnknownMethod
                        | HerdrError::InvalidArgs => ErrorCode::Invalid,
                        HerdrError::ExecutionFailed(_) => ErrorCode::ExecutorFailed,
                        HerdrError::SpawnFailed(_) => ErrorCode::SpawnFailed,
                        HerdrError::Timeout => ErrorCode::Timeout,
                        HerdrError::OutputTooLarge => ErrorCode::OutputTooLarge,
                    };
                    Response::error(code, error.message())
                }
            },
            Err(_) => Response::error(
                ErrorCode::Invalid,
                "body must be {\"method\":\"<method>\",\"args\":{}}",
            ),
        };
        self.logger.info(&format!(
            "herdr http={} bytes={}",
            response.status,
            response.body.len()
        ));
        response
    }
}

/// The reply decisions the control line accepts: the OpenCode labels, plus
/// the phone verbs `allow` and `deny` as aliases.
fn parse_decision(value: &str) -> Option<PermissionDecision> {
    match value.trim().to_ascii_lowercase().as_str() {
        "once" | "allow" => Some(PermissionDecision::Once),
        "always" => Some(PermissionDecision::Always),
        "reject" | "deny" => Some(PermissionDecision::Reject),
        _ => None,
    }
}

fn is_envelope_id(value: &str) -> bool {
    value.len() == 16
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// One parsed bridge-lane carrier: the validated envelope, the exact
/// envelope bytes as received, and the sender hash.
#[derive(Debug)]
struct ParsedBridge {
    envelope: BridgeEnvelope,
    body: String,
    body_hash: String,
}

/// Top-level carrier keys used only to detect the wrapper form. Both
/// keys together are the wrapper, neither key is the bare form refused
/// in version 2, and exactly one key is a malformed carrier.
#[derive(serde::Deserialize)]
struct CarrierProbe {
    #[serde(rename = "bodyHash", default)]
    body_hash: Option<String>,
    #[serde(default)]
    body: Option<Box<serde_json::value::RawValue>>,
}

/// POST routes that accept the request carrier and answer with the response
/// carrier: the four control actions the bridge client sends plus the herdr
/// executor.
const CARRIER_POST_ROUTES: [&str; 5] = [
    "/v1/prompt",
    "/v1/reply",
    "/v1/wake/ack",
    "/v1/bridge/ack",
    "/v1/herdr",
];

/// GET routes whose answer carries the response carrier.
const CARRIER_GET_ROUTES: [&str; 3] = ["/v1/sessions", "/v1/stats", "/v1/wake"];

/// POST routes whose answer carries the response carrier: the control
/// actions above, the two bridge-lane deliveries, and the herdr executor.
/// Lane requests keep their own carrier parsing, which requires the wrapper
/// in version 2.
const RESPONSE_CARRIER_POST_ROUTES: [&str; 7] = [
    "/v1/prompt",
    "/v1/reply",
    "/v1/wake/ack",
    "/v1/bridge/ack",
    "/v1/herdr",
    "/v1/bridge",
    "/v1/bridge/reply",
];

/// GET routes whose answer carries the response carrier: the control reads
/// above plus the lane inbox. The inbox outer JSON is wrapped; each entry
/// inside keeps its stored sender `bodyHash`.
const RESPONSE_CARRIER_GET_ROUTES: [&str; 4] =
    ["/v1/sessions", "/v1/stats", "/v1/wake", "/v1/bridge/inbox"];

/// True for the fixed method and path pairs that carry the control-action
/// request wrapper. Every other POST keeps its own request parsing, and a
/// wrong method on a carrier path answers bare.
fn carrier_route(method: &str, path: &str) -> bool {
    match method {
        "POST" => CARRIER_POST_ROUTES.contains(&path),
        "GET" => CARRIER_GET_ROUTES.contains(&path),
        _ => false,
    }
}

/// True for the fixed method and path pairs whose handler answer carries
/// the response wrapper. Pre-routing refusals and wrong methods stay bare.
fn response_carrier_route(method: &str, path: &str) -> bool {
    match method {
        "POST" => RESPONSE_CARRIER_POST_ROUTES.contains(&path),
        "GET" => RESPONSE_CARRIER_GET_ROUTES.contains(&path),
        _ => false,
    }
}

/// Splits the required `{bodyHash, body}` wrapper from a request body
/// and returns the sender hash with the exact inner object bytes. A bare
/// body is refused `bodyHash required` before parsing, and a malformed
/// carrier is refused before any route acts on it.
fn split_carrier(body: &[u8]) -> Result<(String, String), Response> {
    let invalid = |message: &str| Response::error(ErrorCode::Invalid, message);
    let carrier_keys = serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|value| {
            value
                .as_object()
                .map(|object| (object.contains_key("bodyHash"), object.contains_key("body")))
        });
    match carrier_keys {
        Some((true, true)) => {
            let probe = serde_json::from_slice::<CarrierProbe>(body)
                .map_err(|_| invalid("malformed bodyHash carrier"))?;
            let (Some(hash), Some(raw)) = (&probe.body_hash, &probe.body) else {
                return Err(invalid("malformed bodyHash carrier"));
            };
            let raw_text = raw.get();
            if !raw_text.trim_start().starts_with('{') {
                return Err(invalid("malformed bodyHash carrier"));
            }
            if !is_valid_body_hash(hash) {
                return Err(invalid(
                    "bodyHash must be blake3: plus 64 lowercase hex characters",
                ));
            }
            if !verify_body_hash(raw_text.as_bytes(), hash) {
                return Err(invalid("bodyHash mismatch"));
            }
            Ok((hash.clone(), raw_text.to_owned()))
        }
        Some((true, false)) | Some((false, true)) => Err(invalid("malformed bodyHash carrier")),
        _ => Err(invalid("bodyHash required")),
    }
}

/// The request bytes a carrier POST route parses: the exact inner `body`
/// member bytes of the verified wrapper.
fn request_carrier(body: &[u8]) -> Result<Vec<u8>, Response> {
    Ok(split_carrier(body)?.1.into_bytes())
}

/// Wraps one carrier answer. The digest covers the exact bytes the
/// relay serialized once, and the wrapper carries those bytes unchanged.
fn wrap_body_hash(response: Response) -> Response {
    let hash = compute_body_hash(response.body.as_bytes());
    Response::new(
        response.status,
        format!("{{\"bodyHash\":\"{hash}\",\"body\":{}}}", response.body),
    )
}

/// Parses one bridge carrier. The digest over the exact `body` bytes is
/// verified before the envelope is parsed, and a mismatch or a bare body
/// is refused here, before delivery or queueing. Carrier content is
/// never logged.
fn parse_bridge_carrier(body: &[u8]) -> Result<ParsedBridge, Response> {
    let (hash, raw_text) = split_carrier(body)?;
    let envelope = parse_bridge_envelope(raw_text.as_bytes())?;
    Ok(ParsedBridge {
        envelope,
        body: raw_text,
        body_hash: hash,
    })
}

/// Parses and validates one bridge-lane envelope. The relay checks the id,
/// kind, reply pointer, bridge prefix and target, and passes `action` and
/// `args` unchanged. Envelope content is never logged.
fn parse_bridge_envelope(body: &[u8]) -> Result<BridgeEnvelope, Response> {
    let invalid = |message: &str| Response::error(ErrorCode::Invalid, message);
    let envelope: BridgeEnvelope =
        serde_json::from_slice(body).map_err(|_| invalid("body must be a bridge envelope"))?;
    if envelope.v != 1 {
        return Err(invalid("bridge envelope v must be 1"));
    }
    if !is_envelope_id(&envelope.id) {
        return Err(invalid(
            "bridge envelope id must be 16 lowercase hex characters",
        ));
    }
    if envelope.kind != "request" && envelope.kind != "response" {
        return Err(invalid("bridge envelope kind must be request or response"));
    }
    match (envelope.kind.as_str(), &envelope.reply) {
        ("request", Some(_)) => {
            return Err(invalid("a request envelope has no reply pointer"));
        }
        ("response", None) => {
            return Err(invalid("a response envelope needs a reply pointer"));
        }
        ("response", Some(reply)) if !is_envelope_id(reply) => {
            return Err(invalid(
                "bridge envelope reply must be 16 lowercase hex characters",
            ));
        }
        _ => {}
    }
    if !envelope.bridge.starts_with("bridge") {
        return Err(invalid("bridge envelope bridge must start with bridge"));
    }
    if envelope.target.project.trim().is_empty() {
        return Err(invalid("bridge envelope target project is required"));
    }
    if envelope
        .target
        .session
        .as_deref()
        .is_some_and(|session| session.trim().is_empty())
    {
        return Err(invalid(
            "bridge envelope target session must be an id or null",
        ));
    }
    Ok(envelope)
}

impl Handler for AppHandler {
    fn handle(&self, request: Request) -> Response {
        let path = request.path.as_str();
        let method = request.method.as_str();
        let known = matches!(
            path,
            "/v1/topics"
                | "/v1/topics/add"
                | "/v1/topics/remove"
                | "/v1/status"
                | "/v1/stop"
                | "/v1/mode/plan"
                | "/v1/sessions"
                | "/v1/prompt"
                | "/v1/reply"
                | "/v1/stats"
                | "/v1/wake"
                | "/v1/wake/ack"
                | "/v1/bridge"
                | "/v1/bridge/inbox"
                | "/v1/bridge/ack"
                | "/v1/bridge/reply"
                | "/v1/herdr"
        );
        if !known {
            return Response::error(ErrorCode::NotFound, "unknown path");
        }
        let carrier = carrier_route(method, path);
        let body: std::borrow::Cow<'_, [u8]> = if carrier && method == "POST" {
            match request_carrier(&request.body) {
                Ok(body) => std::borrow::Cow::Owned(body),
                Err(error) => return wrap_body_hash(error),
            }
        } else {
            std::borrow::Cow::Borrowed(&request.body)
        };
        let response = match (method, path) {
            ("GET", "/v1/topics") => self.ask(ControlCall::Topics),
            ("POST", "/v1/topics/add") => self.edit(&body, true),
            ("POST", "/v1/topics/remove") => self.edit(&body, false),
            ("GET", "/v1/status") => self.ask(ControlCall::Status),
            ("POST", "/v1/stop") => self.ask(ControlCall::Stop),
            ("POST", "/v1/mode/plan") => mode_plan(&body, &self.deploy),
            ("GET", "/v1/sessions") => {
                self.ask_timeout(ControlCall::Sessions, OPENCODE_REPLY_TIMEOUT)
            }
            ("POST", "/v1/prompt") => self.prompt(&body),
            ("POST", "/v1/reply") => self.reply(&body),
            ("GET", "/v1/stats") => self.ask(ControlCall::Stats),
            ("GET", "/v1/wake") => self.ask(ControlCall::Wake),
            ("POST", "/v1/wake/ack") => self.wake_ack(&body),
            ("POST", "/v1/bridge") => self.bridge_deliver(&body),
            ("GET", "/v1/bridge/inbox") => self.ask(ControlCall::BridgeInbox),
            ("POST", "/v1/bridge/ack") => self.bridge_ack(&body),
            ("POST", "/v1/bridge/reply") => self.bridge_queue(&body),
            ("POST", "/v1/herdr") => self.herdr(&body),
            _ => Response::fail(405, ErrorCode::Invalid, "method not allowed"),
        };
        if response_carrier_route(method, path) {
            wrap_body_hash(response)
        } else {
            response
        }
    }
}

/// Pending bridge wakes for the control line. A relay event records a wake;
/// a manager polls `pending` and clears one with `ack` after it starts the
/// service. No relay event records a wake yet, so the list starts empty and
/// stays empty until a producer is wired.
pub struct Wakes {
    inner: Mutex<Vec<WakeData>>,
    #[cfg(test)]
    next: AtomicU64,
}

impl Wakes {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Vec::new()),
            #[cfg(test)]
            next: AtomicU64::new(1),
        }
    }

    /// Records one wake and returns it as polled. The id is unique per relay
    /// process even for wakes recorded in the same millisecond.
    #[cfg(test)]
    pub fn record(
        &self,
        service: Option<String>,
        topic: Option<String>,
        session: Option<String>,
        at: i64,
    ) -> WakeData {
        let sequence = self.next.fetch_add(1, Ordering::SeqCst);
        let wake = WakeData {
            id: format!("wake-{at}-{sequence}"),
            service,
            topic,
            session,
            at,
        };
        self.lock().push(wake.clone());
        wake
    }

    pub fn pending(&self) -> Vec<WakeData> {
        self.lock().clone()
    }

    /// Clears one wake by id. False means the id is not pending.
    pub fn ack(&self, id: &str) -> bool {
        let mut pending = self.lock();
        let before = pending.len();
        pending.retain(|wake| wake.id != id);
        pending.len() != before
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<WakeData>> {
        self.inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

impl Default for Wakes {
    fn default() -> Self {
        Self::new()
    }
}

/// One pending agent-to-bridge entry: the validated envelope for its id,
/// the exact envelope bytes as received, and the sender hash. The bytes
/// and hash are returned unchanged on a poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeInboxEntry {
    pub envelope: BridgeEnvelope,
    pub body: String,
    pub body_hash: String,
}

/// Pending agent-to-bridge bridge-lane envelopes, oldest first. An entry
/// stays until the bridge acks it by its own id or the relay process
/// restarts. A second entry with an id already pending is refused.
pub struct BridgeInbox {
    inner: Mutex<Vec<BridgeInboxEntry>>,
}

impl BridgeInbox {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Vec::new()),
        }
    }

    /// Queues one entry. False means an entry with its id is already pending.
    pub fn queue(&self, entry: BridgeInboxEntry) -> bool {
        let mut pending = self.lock();
        if pending
            .iter()
            .any(|queued| queued.envelope.id == entry.envelope.id)
        {
            return false;
        }
        pending.push(entry);
        true
    }

    pub fn pending(&self) -> Vec<BridgeInboxEntry> {
        self.lock().clone()
    }

    /// Clears one entry by id. False means the id is not pending.
    pub fn ack(&self, id: &str) -> bool {
        let mut pending = self.lock();
        let before = pending.len();
        pending.retain(|entry| entry.envelope.id != id);
        pending.len() != before
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<BridgeInboxEntry>> {
        self.inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

/// Builds the `GET /v1/bridge/inbox` response. Each item is the wrapper
/// form with its stored `bodyHash` beside the stored body bytes. The
/// dispatch wraps this outer JSON in the response carrier.
pub fn bridge_inbox_response(entries: &[BridgeInboxEntry]) -> Response {
    let mut out = String::from("{\"ok\":true,\"data\":{\"inbox\":[");
    for (index, entry) in entries.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("{\"bodyHash\":");
        out.push_str(
            &serde_json::to_string(&entry.body_hash).unwrap_or_else(|_| "\"\"".to_string()),
        );
        out.push_str(",\"body\":");
        out.push_str(&entry.body);
        out.push('}');
    }
    out.push_str("]}}");
    Response::new(200, out)
}

impl Default for BridgeInbox {
    fn default() -> Self {
        Self::new()
    }
}

fn mode_plan(body: &[u8], deploy: &Path) -> Response {
    let request: ModeRequest = match serde_json::from_slice(body) {
        Ok(request) => request,
        Err(_) => {
            return Response::error(
                ErrorCode::Invalid,
                "body must be {\"mode\":\"tailscale|nord|lan\"}",
            )
        }
    };
    let Some(mode) = Mode::parse(&request.mode) else {
        return Response::error(ErrorCode::Invalid, "mode must be tailscale, nord, or lan");
    };
    Response::ok(ModePlanData {
        mode,
        deploy: deploy.to_string_lossy().into_owned(),
        command: vec![
            "ntfy-deploy".to_string(),
            "mode".to_string(),
            mode.as_str().to_string(),
        ],
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootChange {
    Add,
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootEdit {
    pub roots: Vec<PathBuf>,
    pub resolved: PathBuf,
    pub dropped: Vec<String>,
}

pub fn edit_roots(
    current: &[PathBuf],
    change: RootChange,
    input: &str,
    home: &Path,
) -> Result<RootEdit, (ErrorCode, String)> {
    match change {
        RootChange::Add => {
            let resolved = policy::resolve(input, home).map_err(policy_error)?;
            let dropped = current
                .iter()
                .filter(|root| policy::contains(&resolved, root))
                .map(|root| root.display().to_string())
                .collect();
            let roots = policy::add(current, resolved.clone()).map_err(policy_error)?;
            Ok(RootEdit {
                roots,
                resolved,
                dropped,
            })
        }
        RootChange::Remove => {
            let resolved = policy::resolve_for_removal(input, home).map_err(policy_error)?;
            let roots = policy::remove(current, &resolved).map_err(policy_error)?;
            Ok(RootEdit {
                roots,
                resolved,
                dropped: Vec::new(),
            })
        }
    }
}

fn policy_error(error: PolicyError) -> (ErrorCode, String) {
    (error.code(), error.message().to_string())
}

pub fn topics_data(config: &Config, projects: &ProjectMap) -> TopicsData {
    TopicsData {
        roots: config
            .project_roots
            .iter()
            .map(|root| root.to_string_lossy().into_owned())
            .collect(),
        topics: projects.topics(),
    }
}

/// The listener plus the runtime file. The call receiver is handed to the main
/// loop, so this value only owns the stop path.
pub struct Endpoint {
    server: Server,
    root: PathBuf,
}

pub fn start(
    root: &Path,
    logger: &Logger,
    herdr: Arc<dyn HerdrExecutor>,
) -> Result<(Endpoint, call_channel::Receiver<ControlCall>), String> {
    let token = new_token();
    let (calls_tx, calls) = call_channel::channel(8);
    let deploy = root.join(format!("ntfy-deploy{}", std::env::consts::EXE_SUFFIX));
    let handler = Arc::new(AppHandler {
        calls: calls_tx,
        deploy,
        herdr,
        logger: logger.clone(),
    });
    let mut server = Server::start(token.clone(), handler)
        .map_err(|error| format!("control: cannot bind 127.0.0.1: {error}"))?;
    let file = ControlFile {
        pid: std::process::id(),
        port: server.port(),
        token,
    };
    if let Err(error) = file.write(root) {
        server.stop();
        return Err(format!(
            "control: cannot write {}: {error}",
            ControlFile::path(root).display()
        ));
    }
    logger.info(&format!(
        "control listening 127.0.0.1:{} file={}",
        server.port(),
        ControlFile::path(root).display()
    ));
    Ok((
        Endpoint {
            server,
            root: root.to_path_buf(),
        },
        calls,
    ))
}

/// Posts `stop` to the endpoint under `root`. `Ok(false)` means no runtime
/// file or no listener, which is what a host without a relay looks like.
pub fn request_stop(root: &Path) -> Result<bool, String> {
    use ntfy_relay_control::client::{Client, ClientError};
    let client = match Client::connect(root) {
        Ok(client) => client,
        Err(ClientError::NoRelay) => return Ok(false),
        Err(error) => return Err(error.to_string()),
    };
    match client.request("POST", "/v1/stop", None) {
        Ok((200, _)) => Ok(true),
        Ok((status, _)) => Err(format!("control stop answered {status}")),
        Err(ClientError::NoRelay) => Ok(false),
        Err(error) => Err(error.to_string()),
    }
}

impl Endpoint {
    pub fn stop(&mut self) {
        self.server.stop();
        ControlFile::remove(&self.root);
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ntfy_relay_core::test_support::Scratch;
    use ntfy_relay_herdr::{Executor, FakeRunner, ProgramOutput};
    use serde_json::{json, Value};
    use std::fs;

    fn temp(tag: &str) -> Scratch {
        Scratch::new(&format!("app-control-{tag}"))
    }

    fn quiet_herdr() -> Arc<dyn HerdrExecutor> {
        Arc::new(Executor::new(FakeRunner::new(Vec::new())))
    }

    fn plain() -> AppHandler {
        AppHandler {
            calls: call_channel::channel(1).0,
            deploy: PathBuf::from("/install/ntfy-deploy.exe"),
            herdr: quiet_herdr(),
            logger: quiet_logger(),
        }
    }

    fn wrapped(body: &str) -> String {
        let hash = compute_body_hash(body.as_bytes());
        format!(r#"{{"bodyHash":"{hash}","body":{body}}}"#)
    }

    /// Checks one response wrapper against its exact inner bytes and returns
    /// the parsed inner body.
    fn verified_inner(response: &Response) -> Value {
        let value: Value = serde_json::from_str(&response.body).expect("wrapper json");
        let hash = value["bodyHash"].as_str().expect("wrapper hash");
        assert!(is_valid_body_hash(hash), "{}", response.body);
        let start = response.body.find(",\"body\":").expect("wrapper body") + ",\"body\":".len();
        let inner = &response.body[start..response.body.len() - 1];
        assert_eq!(
            compute_body_hash(inner.as_bytes()),
            hash,
            "{}",
            response.body
        );
        serde_json::from_str(inner).expect("inner json")
    }

    async fn run(handler: &AppHandler, method: &str, path: &str, body: &[u8]) -> Response {
        let handler = AppHandler {
            calls: handler.calls.clone(),
            deploy: handler.deploy.clone(),
            herdr: handler.herdr.clone(),
            logger: handler.logger.clone(),
        };
        let method = method.to_string();
        let path = path.to_string();
        let body = body.to_vec();
        tokio::task::spawn_blocking(move || handler.handle(Request { method, path, body }))
            .await
            .expect("blocking task")
    }

    #[tokio::test]
    async fn a_call_is_forwarded_and_its_answer_returned() {
        let (tx, mut rx) = call_channel::channel(4);
        tokio::spawn(async move {
            while let Some(call) = rx.recv().await {
                if let ControlCall::Topics(reply) = call {
                    let _ = reply.send(Response::ok(TopicsData {
                        roots: vec!["/srv".into()],
                        topics: vec!["app".into()],
                    }));
                }
            }
        });
        let handler = AppHandler {
            calls: tx,
            deploy: PathBuf::from("/install/ntfy-deploy.exe"),
            herdr: quiet_herdr(),
            logger: quiet_logger(),
        };
        let response = run(&handler, "GET", "/v1/topics", b"").await;
        assert_eq!(response.status, 200);
        let value: Value = serde_json::from_str(&response.body).expect("json");
        assert_eq!(value["data"]["roots"][0], "/srv");
        assert_eq!(value["data"]["topics"][0], "app");
    }

    #[tokio::test]
    async fn unknown_paths_and_wrong_methods_differ() {
        let handler = plain();
        let unknown = run(&handler, "GET", "/v1/nope", b"").await;
        assert_eq!(unknown.status, 404);
        let wrong = run(&handler, "GET", "/v1/stop", b"").await;
        assert_eq!(wrong.status, 405);
        let value: Value = serde_json::from_str(&wrong.body).expect("json");
        assert_eq!(value["ok"], false);
    }

    #[tokio::test]
    async fn a_mode_plan_names_the_helper_and_the_mode() {
        let handler = plain();
        let response = run(&handler, "POST", "/v1/mode/plan", br#"{"mode":"nord"}"#).await;
        assert_eq!(response.status, 200);
        let value: Value = serde_json::from_str(&response.body).expect("json");
        assert_eq!(value["data"]["mode"], "nord");
        assert_eq!(value["data"]["deploy"], "/install/ntfy-deploy.exe");
        assert_eq!(
            value["data"]["command"],
            json!(["ntfy-deploy", "mode", "nord"])
        );

        let bad = run(&handler, "POST", "/v1/mode/plan", br#"{"mode":"vpn"}"#).await;
        assert_eq!(bad.status, 400);
        let missing = run(&handler, "POST", "/v1/mode/plan", b"{}").await;
        assert_eq!(missing.status, 400);
    }

    #[tokio::test]
    async fn a_missing_path_body_is_invalid() {
        let handler = plain();
        let response = run(&handler, "POST", "/v1/topics/add", b"{}").await;
        assert_eq!(response.status, 400);
        let value: Value = serde_json::from_str(&response.body).expect("json");
        assert_eq!(value["error"]["code"], "invalid");
    }

    #[test]
    fn an_add_reports_the_roots_it_covers() {
        let home = temp("edit-add");
        let root = home.join("root");
        let old = root.join("old");
        fs::create_dir_all(&old).unwrap();
        let edit = edit_roots(
            std::slice::from_ref(&old),
            RootChange::Add,
            &root.to_string_lossy(),
            &home,
        )
        .expect("edit");
        assert_eq!(edit.roots, vec![root.clone()]);
        assert_eq!(edit.dropped, vec![old.display().to_string()]);
    }

    #[test]
    fn a_duplicate_and_a_covered_root_are_conflicts() {
        let home = temp("edit-conflict");
        let root = home.join("root");
        let inner = root.join("inner");
        fs::create_dir_all(&inner).unwrap();
        let duplicate = edit_roots(
            std::slice::from_ref(&root),
            RootChange::Add,
            &root.to_string_lossy(),
            &home,
        )
        .unwrap_err();
        assert_eq!(duplicate.0, ErrorCode::Conflict);
        let covered = edit_roots(
            std::slice::from_ref(&root),
            RootChange::Add,
            &inner.to_string_lossy(),
            &home,
        )
        .unwrap_err();
        assert_eq!(covered.0, ErrorCode::Covered);
    }

    #[test]
    fn a_remove_of_a_missing_folder_still_edits_the_list() {
        let home = temp("edit-remove");
        let gone = home.join("gone");
        let edit = edit_roots(
            std::slice::from_ref(&gone),
            RootChange::Remove,
            &gone.to_string_lossy(),
            &home,
        )
        .expect("edit");
        assert!(edit.roots.is_empty());
        let unknown =
            edit_roots(&[], RootChange::Remove, &gone.to_string_lossy(), &home).unwrap_err();
        assert_eq!(unknown.0, ErrorCode::Conflict);
    }

    fn quiet_logger() -> Logger {
        Logger::new(None, ntfy_relay_core::config::LogLevel::Info, false, 1024)
    }

    #[test]
    fn an_unwritable_runtime_file_fails_the_start() {
        let root = temp("runtime-fail");
        fs::create_dir_all(ControlFile::path(&root)).unwrap();
        let result = start(&root, &quiet_logger(), quiet_herdr());
        let error = match result {
            Ok(_) => panic!("start succeeded without a runtime file"),
            Err(error) => error,
        };
        assert!(error.contains("cannot write"), "{error}");
    }

    #[test]
    fn a_stop_without_a_runtime_file_is_not_an_error() {
        let root = temp("stop-missing");
        assert_eq!(request_stop(&root), Ok(false));
    }

    struct StopHandler;

    impl Handler for StopHandler {
        fn handle(&self, request: Request) -> Response {
            assert_eq!(request.path, "/v1/stop");
            Response::ok(())
        }
    }

    #[test]
    fn a_stop_request_reaches_the_endpoint() {
        let root = temp("stop-live");
        let server = Server::start("tok".to_string(), Arc::new(StopHandler)).unwrap();
        ControlFile {
            pid: std::process::id(),
            port: server.port(),
            token: "tok".to_string(),
        }
        .write(&root)
        .unwrap();
        assert_eq!(request_stop(&root), Ok(true));
        ControlFile::remove(&root);
    }

    #[tokio::test]
    async fn invalid_prompt_bodies_are_refused_before_the_loop() {
        let handler = plain();
        for body in [
            "{}".to_string(),
            r#"{"project":"/srv/app"}"#.to_string(),
            r#"{"project":"/srv/app","session":"ses_1","create":true,"text":"hi"}"#.to_string(),
            r#"{"project":"/srv/app","session":"","text":"hi"}"#.to_string(),
        ] {
            let response = run(&handler, "POST", "/v1/prompt", wrapped(&body).as_bytes()).await;
            assert_eq!(response.status, 400, "{body}: {}", response.body);
        }
        let missing = std::env::temp_dir().join("ntfy-control-endpoint-missing.txt");
        let _ = fs::remove_file(&missing);
        let body = serde_json::json!({
            "project": "/srv/app",
            "text": "hi",
            "files": [{"path": missing.to_string_lossy(), "bodyHash": compute_body_hash(b"missing")}]
        })
        .to_string();
        let response = run(&handler, "POST", "/v1/prompt", wrapped(&body).as_bytes()).await;
        assert_eq!(response.status, 400);
        assert!(
            response.body.contains("file not found"),
            "{}",
            response.body
        );
    }

    #[tokio::test]
    async fn invalid_reply_and_wake_ack_bodies_are_refused() {
        let handler = plain();
        for body in [
            "{}",
            r#"{"session":"ses_1"}"#,
            r#"{"session":"ses_1","permission":"per_1","form":"frm_1","decision":"once"}"#,
            r#"{"session":"ses_1","permission":"per_1"}"#,
            r#"{"session":"ses_1","permission":"per_1","decision":"maybe"}"#,
            r#"{"permission":"per_1","decision":"once"}"#,
        ] {
            let response = run(&handler, "POST", "/v1/reply", wrapped(body).as_bytes()).await;
            assert_eq!(response.status, 400, "{body}: {}", response.body);
        }
        let response = run(&handler, "POST", "/v1/wake/ack", wrapped("{}").as_bytes()).await;
        assert_eq!(response.status, 400);
    }

    #[tokio::test]
    async fn wrong_methods_on_the_open_code_paths_are_405() {
        let handler = plain();
        for (method, path) in [
            ("GET", "/v1/prompt"),
            ("POST", "/v1/sessions"),
            ("POST", "/v1/stats"),
            ("POST", "/v1/wake"),
            ("GET", "/v1/wake/ack"),
            ("GET", "/v1/bridge"),
            ("POST", "/v1/bridge/inbox"),
            ("GET", "/v1/bridge/reply"),
            ("GET", "/v1/bridge/ack"),
        ] {
            let response = run(&handler, method, path, b"").await;
            assert_eq!(response.status, 405, "{method} {path}");
        }
    }

    #[tokio::test]
    async fn a_prompt_is_forwarded_and_its_answer_returned() {
        use ntfy_relay_control::types::PromptData;

        let (tx, mut rx) = call_channel::channel(4);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let recorded = seen.clone();
        tokio::spawn(async move {
            if let Some(ControlCall::Prompt { request, reply }) = rx.recv().await {
                recorded.lock().unwrap().push((
                    request.project.clone(),
                    request.text.clone(),
                    request.session.clone(),
                ));
                let _ = reply.send(Response::ok(PromptData {
                    session: "ses_1".to_string(),
                    topic: "app".to_string(),
                    project: "/srv/app".to_string(),
                    created: false,
                }));
            }
        });
        let handler = AppHandler {
            calls: tx,
            deploy: PathBuf::from("/install/ntfy-deploy.exe"),
            herdr: quiet_herdr(),
            logger: quiet_logger(),
        };
        let response = run(
            &handler,
            "POST",
            "/v1/prompt",
            wrapped(r#"{"project":"/srv/app","text":"fix it"}"#).as_bytes(),
        )
        .await;
        assert_eq!(response.status, 200);
        let value: Value = serde_json::from_str(&response.body).expect("json");
        assert!(
            value["bodyHash"].as_str().is_some_and(is_valid_body_hash),
            "{}",
            response.body
        );
        assert_eq!(value["body"]["data"]["session"], "ses_1");
        assert_eq!(
            seen.lock().unwrap().as_slice(),
            &[("/srv/app".to_string(), "fix it".to_string(), None)]
        );
    }

    #[tokio::test]
    async fn invalid_bridge_envelopes_are_refused_before_the_loop() {
        let handler = plain();
        for body in [
            r#"{"v":2,"id":"a1b2c3d4e5f60718","kind":"request","bridge":"bridge:mail","target":{"project":"/srv/app","session":null},"action":"read","args":{},"reply":null}"#,
            r#"{"v":1,"id":"XYZ","kind":"request","bridge":"bridge:mail","target":{"project":"/srv/app","session":null},"action":"read","args":{},"reply":null}"#,
            r#"{"v":1,"id":"a1b2c3d4e5f60718","kind":"response","bridge":"bridge:mail","target":{"project":"/srv/app","session":null},"action":"read","args":{},"reply":null}"#,
            r#"{"v":1,"id":"a1b2c3d4e5f60718","kind":"request","bridge":"bridge:mail","target":{"project":"/srv/app","session":null},"action":"read","args":{},"reply":"a1b2c3d4e5f60718"}"#,
            r#"{"v":1,"id":"a1b2c3d4e5f60718","kind":"request","bridge":"mail","target":{"project":"/srv/app","session":null},"action":"read","args":{},"reply":null}"#,
            r#"{"v":1,"id":"a1b2c3d4e5f60718","kind":"other","bridge":"bridge:mail","target":{"project":"/srv/app","session":null},"action":"read","args":{},"reply":null}"#,
        ] {
            let response = run(&handler, "POST", "/v1/bridge", wrapped(body).as_bytes()).await;
            assert_eq!(response.status, 400, "{body}: {}", response.body);
        }
        let queued = run(
            &handler,
            "POST",
            "/v1/bridge/reply",
            wrapped(r#"{"v":1,"id":"a1b2c3d4e5f60718","kind":"response","bridge":"bridge:mail","target":{"project":"/srv/app","session":"ses_1"},"action":"read","args":{},"reply":null}"#)
                .as_bytes(),
        )
        .await;
        assert_eq!(queued.status, 400, "{}", queued.body);
    }

    #[test]
    fn a_wrapper_carrier_verifies_before_the_envelope_is_parsed() {
        let body = concat!(
            r#"{"v":1,"id":"0123456789abcdef","kind":"request","#,
            r#""bridge":"bridge:kanban","target":{"project":"proj-a","session":null},"#,
            r#""action":"read_board","args":{"board":"proj-a"},"reply":null}"#,
        );
        let hash = "blake3:3d783645fe19b85c229bf7d4798213ec3aaab40062804ca9611badac87d4ce49";
        let wrapped_body = format!(r#"{{"bodyHash":"{hash}","body":{body}}}"#);
        let parsed = parse_bridge_carrier(wrapped_body.as_bytes()).expect("wrapper carrier");
        assert_eq!(parsed.body, body);
        assert_eq!(parsed.body_hash, hash);
        assert_eq!(parsed.envelope.id, "0123456789abcdef");

        let wrong = format!(
            "{{\"bodyHash\":\"blake3:{}\",\"body\":{body}}}",
            "0".repeat(64)
        );
        let refused = parse_bridge_carrier(wrong.as_bytes()).expect_err("wrong hash");
        assert_eq!(refused.status, 400);
        assert!(
            refused.body.contains("bodyHash mismatch"),
            "{}",
            refused.body
        );

        let malformed = format!(r#"{{"bodyHash":"{hash}x","body":{body}}}"#);
        let refused = parse_bridge_carrier(malformed.as_bytes()).expect_err("malformed hash");
        assert_eq!(refused.status, 400);
        assert!(
            refused.body.contains("bodyHash must be"),
            "{}",
            refused.body
        );

        let lone_hash = format!("{{\"bodyHash\":\"{hash}\",{}", &body[1..]);
        let refused = parse_bridge_carrier(lone_hash.as_bytes()).expect_err("lone bodyHash");
        assert_eq!(refused.status, 400);
        assert!(
            refused.body.contains("malformed bodyHash carrier"),
            "{}",
            refused.body
        );

        let lone_body = format!("{{\"body\":{body},{}", &body[1..]);
        let refused = parse_bridge_carrier(lone_body.as_bytes()).expect_err("lone body");
        assert_eq!(refused.status, 400);
        assert!(
            refused.body.contains("malformed bodyHash carrier"),
            "{}",
            refused.body
        );

        let spaced = r#"{ "v" : 1, "id" : "a1b2c3d4e5f60718", "kind" : "request", "bridge" : "bridge:mail", "target" : { "project" : "/srv/app", "session" : null } }"#;
        let spaced_hash = compute_body_hash(spaced.as_bytes());
        let parsed =
            parse_bridge_carrier(wrapped(spaced).as_bytes()).expect("wrapped spaced carrier");
        assert_eq!(parsed.body, spaced);
        assert_eq!(parsed.body_hash, spaced_hash);

        let refused = parse_bridge_carrier(spaced.as_bytes()).expect_err("bare carrier");
        assert_eq!(refused.status, 400);
        assert!(
            refused.body.contains("bodyHash required"),
            "{}",
            refused.body
        );
    }

    #[test]
    fn the_inbox_response_returns_stored_bytes_and_hash_unchanged() {
        use ntfy_relay_control::types::BridgeTarget;
        let envelope = BridgeEnvelope {
            v: 1,
            id: "a1b2c3d4e5f60718".to_string(),
            kind: "request".to_string(),
            bridge: "bridge:mail".to_string(),
            target: BridgeTarget {
                project: "/srv/app".to_string(),
                session: None,
            },
            action: "read".to_string(),
            args: serde_json::json!({}),
            reply: None,
        };
        let body = serde_json::to_string(&envelope).expect("envelope json");
        let hash = ntfy_relay_control::types::compute_body_hash(body.as_bytes());
        let first = BridgeInboxEntry {
            envelope: envelope.clone(),
            body: body.clone(),
            body_hash: hash.clone(),
        };
        let second = BridgeInboxEntry {
            envelope,
            body: body.clone(),
            body_hash: hash.clone(),
        };
        let response = bridge_inbox_response(&[first, second]);
        assert_eq!(response.status, 200);
        assert!(response.body.contains(&hash), "{}", response.body);
        let value: Value = serde_json::from_str(&response.body).expect("json");
        let items = value["data"]["inbox"].as_array().expect("inbox items");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["bodyHash"], hash);
        assert_eq!(items[0]["body"]["id"], "a1b2c3d4e5f60718");
        assert_eq!(items[1]["bodyHash"], hash);
        assert_eq!(items[1]["body"]["id"], "a1b2c3d4e5f60718");
        assert!(response.body.contains(&body), "{}", response.body);
    }

    #[test]
    fn bridge_inbox_queues_oldest_first_and_refuses_a_duplicate_id() {
        use ntfy_relay_control::types::BridgeTarget;
        let envelope = |id: &str| BridgeEnvelope {
            v: 1,
            id: id.to_string(),
            kind: "request".to_string(),
            bridge: "bridge:mail".to_string(),
            target: BridgeTarget {
                project: "/srv/app".to_string(),
                session: Some("ses_1".to_string()),
            },
            action: "read".to_string(),
            args: serde_json::json!({}),
            reply: None,
        };
        let entry = |env: BridgeEnvelope| {
            let body = serde_json::to_string(&env).expect("envelope json");
            BridgeInboxEntry {
                body_hash: compute_body_hash(body.as_bytes()),
                body,
                envelope: env,
            }
        };
        let inbox = BridgeInbox::new();
        let first = envelope("a1b2c3d4e5f60718");
        assert!(inbox.queue(entry(first.clone())));
        assert!(!inbox.queue(entry(envelope("a1b2c3d4e5f60718"))));
        assert!(inbox.queue(entry(envelope("b1b2c3d4e5f60718"))));
        let pending = inbox.pending();
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].envelope.id, first.id);
        assert!(inbox.ack(&first.id));
        assert!(!inbox.ack(&first.id));
        assert_eq!(inbox.pending()[0].envelope.id, "b1b2c3d4e5f60718");
    }

    #[test]
    fn wakes_record_poll_and_ack_by_id() {
        let wakes = Wakes::new();
        let first = wakes.record(
            Some("svc-a".to_string()),
            Some("proj".to_string()),
            None,
            100,
        );
        let second = wakes.record(None, None, Some("ses_1".to_string()), 100);
        assert_ne!(first.id, second.id);
        assert_eq!(wakes.pending().len(), 2);
        assert_eq!(wakes.pending()[0].id, first.id);
        assert!(wakes.ack(&first.id));
        assert!(!wakes.ack(&first.id));
        assert_eq!(wakes.pending(), vec![second]);
    }

    #[test]
    fn a_control_request_carrier_verifies_before_the_route_parses() {
        let body =
            r#"{"project":"proj-a","text":"hello","session":null,"files":[],"create":false}"#;
        let hash = compute_body_hash(body.as_bytes());
        let wrapped_body = format!(r#"{{"bodyHash":"{hash}","body":{body}}}"#);
        assert_eq!(
            request_carrier(wrapped_body.as_bytes())
                .expect("wrapped")
                .as_slice(),
            body.as_bytes()
        );
        let refused = request_carrier(body.as_bytes()).expect_err("bare body");
        assert_eq!(refused.status, 400);
        assert!(
            refused.body.contains("bodyHash required"),
            "{}",
            refused.body
        );

        let wrong = format!(
            "{{\"bodyHash\":\"blake3:{}\",\"body\":{body}}}",
            "0".repeat(64)
        );
        let refused = request_carrier(wrong.as_bytes()).expect_err("wrong hash");
        assert_eq!(refused.status, 400);
        assert!(
            refused.body.contains("bodyHash mismatch"),
            "{}",
            refused.body
        );

        let lone = format!(r#"{{"bodyHash":"{hash}"}}"#);
        assert!(request_carrier(lone.as_bytes()).is_err());
        let nonobject = format!(r#"{{"bodyHash":"{hash}","body":"x"}}"#);
        assert!(request_carrier(nonobject.as_bytes()).is_err());
    }

    #[test]
    fn a_carrier_answer_wraps_the_exact_serialized_bytes() {
        let inner = Response::ok(json!({"id": "wake-1"})).body;
        let answer = wrap_body_hash(Response::new(200, inner.clone()));
        let hash = compute_body_hash(inner.as_bytes());
        assert_eq!(answer.status, 200);
        assert_eq!(
            answer.body,
            format!(r#"{{"bodyHash":"{hash}","body":{inner}}}"#)
        );
    }

    #[test]
    fn carrier_routes_are_the_fixed_pairs() {
        for (method, path) in [
            ("POST", "/v1/prompt"),
            ("POST", "/v1/reply"),
            ("POST", "/v1/wake/ack"),
            ("POST", "/v1/bridge/ack"),
            ("POST", "/v1/herdr"),
            ("GET", "/v1/sessions"),
            ("GET", "/v1/stats"),
            ("GET", "/v1/wake"),
        ] {
            assert!(carrier_route(method, path), "{method} {path}");
            assert!(response_carrier_route(method, path), "{method} {path}");
        }
        for (method, path) in [
            ("POST", "/v1/bridge"),
            ("POST", "/v1/bridge/reply"),
            ("GET", "/v1/bridge/inbox"),
        ] {
            assert!(!carrier_route(method, path), "{method} {path}");
            assert!(response_carrier_route(method, path), "{method} {path}");
        }
        for (method, path) in [
            ("GET", "/v1/topics"),
            ("POST", "/v1/topics/add"),
            ("GET", "/v1/prompt"),
            ("GET", "/v1/herdr"),
            ("POST", "/v1/sessions"),
            ("GET", "/v1/bridge"),
        ] {
            assert!(!carrier_route(method, path), "{method} {path}");
            assert!(!response_carrier_route(method, path), "{method} {path}");
        }
    }

    #[tokio::test]
    async fn carrier_routes_take_wrapped_requests_and_answer_wrapped() {
        use ntfy_relay_control::types::WakeAckData;
        let (tx, mut rx) = call_channel::channel(4);
        tokio::spawn(async move {
            while let Some(call) = rx.recv().await {
                match call {
                    ControlCall::WakeAck { id, reply } => {
                        let _ = reply.send(Response::ok(WakeAckData { id, acked: true }));
                    }
                    ControlCall::Stats(reply) => {
                        let _ = reply.send(Response::ok(json!({"pid": 1})));
                    }
                    _ => {}
                }
            }
        });
        let handler = AppHandler {
            calls: tx,
            deploy: PathBuf::from("/install/ntfy-deploy.exe"),
            herdr: quiet_herdr(),
            logger: quiet_logger(),
        };
        let inner = r#"{"id":"wake-1"}"#;
        let hash = compute_body_hash(inner.as_bytes());
        let wrapped_body = format!(r#"{{"bodyHash":"{hash}","body":{inner}}}"#);
        let answer = run(&handler, "POST", "/v1/wake/ack", wrapped_body.as_bytes()).await;
        assert_eq!(answer.status, 200, "{}", answer.body);
        let value: Value = serde_json::from_str(&answer.body).expect("wrapper json");
        assert!(
            value["bodyHash"].as_str().is_some_and(is_valid_body_hash),
            "{}",
            answer.body
        );
        assert_eq!(value["body"]["ok"], true);
        assert_eq!(value["body"]["data"]["id"], "wake-1");

        let wrong = format!(
            "{{\"bodyHash\":\"blake3:{}\",\"body\":{inner}}}",
            "0".repeat(64)
        );
        let refused = run(&handler, "POST", "/v1/wake/ack", wrong.as_bytes()).await;
        assert_eq!(refused.status, 400);
        let value: Value = serde_json::from_str(&refused.body).expect("refusal wrapper");
        assert!(
            value["bodyHash"].as_str().is_some_and(is_valid_body_hash),
            "{}",
            refused.body
        );
        assert!(
            value["body"]["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("bodyHash mismatch")),
            "{}",
            refused.body
        );

        let stats = run(&handler, "GET", "/v1/stats", b"").await;
        let value: Value = serde_json::from_str(&stats.body).expect("stats wrapper");
        assert_eq!(value["body"]["data"]["pid"], 1);
    }

    #[tokio::test]
    async fn lane_routes_answer_wrapped_and_the_inbox_outer_is_wrapped() {
        use ntfy_relay_control::types::BridgeTarget;
        let envelope = BridgeEnvelope {
            v: 1,
            id: "a1b2c3d4e5f60718".to_string(),
            kind: "request".to_string(),
            bridge: "bridge:mail".to_string(),
            target: BridgeTarget {
                project: "/srv/app".to_string(),
                session: None,
            },
            action: "read".to_string(),
            args: json!({}),
            reply: None,
        };
        let stored_body = serde_json::to_string(&envelope).expect("envelope json");
        let stored_hash = compute_body_hash(stored_body.as_bytes());
        let entry = BridgeInboxEntry {
            envelope: envelope.clone(),
            body: stored_body.clone(),
            body_hash: stored_hash.clone(),
        };
        let inner_inbox = bridge_inbox_response(std::slice::from_ref(&entry)).body;
        let (tx, mut rx) = call_channel::channel(4);
        let inbox_entry = entry.clone();
        tokio::spawn(async move {
            while let Some(call) = rx.recv().await {
                match call {
                    ControlCall::Bridge { reply, .. } => {
                        let _ = reply.send(Response::new(
                            200,
                            "{\"ok\":true,\"data\":{\"id\":\"a1b2c3d4e5f60718\"}}".to_string(),
                        ));
                    }
                    ControlCall::BridgeQueue { reply, .. } => {
                        let _ = reply.send(Response::error(
                            ErrorCode::Conflict,
                            "bridge id already pending",
                        ));
                    }
                    ControlCall::BridgeInbox(reply) => {
                        let _ =
                            reply.send(bridge_inbox_response(std::slice::from_ref(&inbox_entry)));
                    }
                    _ => {}
                }
            }
        });
        let handler = AppHandler {
            calls: tx,
            deploy: PathBuf::from("/install/ntfy-deploy.exe"),
            herdr: quiet_herdr(),
            logger: quiet_logger(),
        };
        let delivered = run(
            &handler,
            "POST",
            "/v1/bridge",
            wrapped(&stored_body).as_bytes(),
        )
        .await;
        let inner = "{\"ok\":true,\"data\":{\"id\":\"a1b2c3d4e5f60718\"}}";
        assert_eq!(delivered.status, 200, "{}", delivered.body);
        assert_eq!(
            delivered.body,
            format!(
                "{{\"bodyHash\":\"{}\",\"body\":{inner}}}",
                compute_body_hash(inner.as_bytes())
            )
        );
        let queued_body = r#"{"v":1,"id":"b1b2c3d4e5f60718","kind":"response","bridge":"bridge:mail","target":{"project":"/srv/app","session":"ses_1"},"action":"read","args":{},"reply":"a1b2c3d4e5f60718"}"#;
        let refused = run(
            &handler,
            "POST",
            "/v1/bridge/reply",
            wrapped(queued_body).as_bytes(),
        )
        .await;
        assert_eq!(refused.status, 409, "{}", refused.body);
        let value: Value = serde_json::from_str(&refused.body).expect("refusal wrapper");
        assert!(
            value["bodyHash"].as_str().is_some_and(is_valid_body_hash),
            "{}",
            refused.body
        );
        assert_eq!(value["body"]["ok"], false);
        assert!(
            value["body"]["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("already pending")),
            "{}",
            refused.body
        );
        let inbox = run(&handler, "GET", "/v1/bridge/inbox", b"").await;
        assert_eq!(inbox.status, 200, "{}", inbox.body);
        let value: Value = serde_json::from_str(&inbox.body).expect("inbox wrapper");
        assert_eq!(
            value["bodyHash"],
            compute_body_hash(inner_inbox.as_bytes()),
            "{}",
            inbox.body
        );
        assert_eq!(value["body"]["data"]["inbox"][0]["bodyHash"], stored_hash);
        assert_eq!(
            value["body"]["data"]["inbox"][0]["body"]["id"],
            "a1b2c3d4e5f60718"
        );
    }

    #[tokio::test]
    async fn bare_json_is_refused_on_all_seven_carrier_post_routes() {
        let handler = plain();
        for path in [
            "/v1/prompt",
            "/v1/reply",
            "/v1/wake/ack",
            "/v1/bridge/ack",
            "/v1/herdr",
            "/v1/bridge",
            "/v1/bridge/reply",
        ] {
            let response = run(&handler, "POST", path, br#"{"id":"wake-1"}"#).await;
            assert_eq!(response.status, 400, "{path}: {}", response.body);
            let value: Value = serde_json::from_str(&response.body).expect("refusal wrapper");
            let hash = value["bodyHash"].as_str().expect("wrapper hash");
            assert!(is_valid_body_hash(hash), "{path}: {}", response.body);
            let body_start =
                response.body.find(",\"body\":").expect("wrapper body") + ",\"body\":".len();
            let inner = &response.body[body_start..response.body.len() - 1];
            assert_eq!(
                compute_body_hash(inner.as_bytes()),
                hash,
                "{path}: {}",
                response.body
            );
            assert_eq!(value["body"]["error"]["code"], "invalid");
            assert_eq!(value["body"]["error"]["message"], "bodyHash required");
        }
    }

    #[tokio::test]
    async fn prompt_files_verify_a_supplied_hash_before_delivery() {
        let home = temp("prompt-file-hash");
        let file_path = home.join("note.txt");
        fs::write(&file_path, b"attachment bytes").unwrap();
        let path = file_path.to_string_lossy().into_owned();
        let hash = compute_body_hash(b"attachment bytes");
        let captured: Arc<Mutex<Vec<PromptRequest>>> = Arc::new(Mutex::new(Vec::new()));
        let seen = captured.clone();
        let (tx, mut rx) = call_channel::channel(4);
        tokio::spawn(async move {
            while let Some(call) = rx.recv().await {
                if let ControlCall::Prompt { request, reply } = call {
                    seen.lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .push(request);
                    let _ = reply.send(Response::new(200, "{\"ok\":true,\"data\":{}}".to_string()));
                }
            }
        });
        let handler = AppHandler {
            calls: tx,
            deploy: PathBuf::from("/install/ntfy-deploy.exe"),
            herdr: quiet_herdr(),
            logger: quiet_logger(),
        };
        let prompt = |files: Value| {
            let inner = json!({"project": "proj-a", "text": "", "files": files}).to_string();
            wrapped(&inner)
        };
        let hashed = run(
            &handler,
            "POST",
            "/v1/prompt",
            prompt(json!([{"path": path, "bodyHash": hash}])).as_bytes(),
        )
        .await;
        assert_eq!(hashed.status, 200, "{}", hashed.body);
        let bare = run(
            &handler,
            "POST",
            "/v1/prompt",
            prompt(json!([path.as_str()])).as_bytes(),
        )
        .await;
        assert_eq!(bare.status, 400, "{}", bare.body);
        assert!(bare.body.contains("body must be"), "{}", bare.body);
        {
            let seen = captured.lock().unwrap_or_else(|poison| poison.into_inner());
            assert_eq!(seen.len(), 1);
            assert_eq!(seen[0].files[0].path, path);
            assert_eq!(seen[0].files[0].body_hash, hash);
        }
        for (files, message) in [
            (
                json!([{"path": path.clone(), "bodyHash": "blake3:not-hex"}]),
                "file bodyHash must be",
            ),
            (
                json!([{"path": path.clone(), "bodyHash": format!("blake3:{}", "0".repeat(64))}]),
                "file bodyHash mismatch",
            ),
            (json!([{"path": path.clone()}]), "body must be"),
        ] {
            let refused = run(&handler, "POST", "/v1/prompt", prompt(files).as_bytes()).await;
            assert_eq!(refused.status, 400, "{}", refused.body);
            let value: Value = serde_json::from_str(&refused.body).expect("refusal wrapper");
            assert!(
                value["body"]["error"]["message"]
                    .as_str()
                    .is_some_and(|text| text.contains(message)),
                "{}",
                refused.body
            );
            assert_eq!(
                captured
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .len(),
                1,
                "refused prompt reached delivery"
            );
        }
        let missing = home.join("absent.txt").to_string_lossy().into_owned();
        let refused = run(
            &handler,
            "POST",
            "/v1/prompt",
            prompt(json!([{"path": missing, "bodyHash": hash}])).as_bytes(),
        )
        .await;
        assert_eq!(refused.status, 400, "{}", refused.body);
        assert!(refused.body.contains("file not found"), "{}", refused.body);
    }

    #[tokio::test]
    async fn wrong_and_malformed_hashes_are_refused_on_herdr() {
        let exec = Arc::new(Executor::new(FakeRunner::new(vec![])));
        let herdr: Arc<dyn HerdrExecutor> = exec.clone();
        let handler = AppHandler {
            calls: call_channel::channel(1).0,
            deploy: PathBuf::from("/install/ntfy-deploy.exe"),
            herdr,
            logger: quiet_logger(),
        };
        let inner = r#"{"method":"status","args":{}}"#;
        let wrong = format!(
            "{{\"bodyHash\":\"blake3:{}\",\"body\":{inner}}}",
            "0".repeat(64)
        );
        let response = run(&handler, "POST", "/v1/herdr", wrong.as_bytes()).await;
        assert_eq!(response.status, 400, "{}", response.body);
        let body = verified_inner(&response);
        assert_eq!(body["ok"], false);
        assert_eq!(body["error"]["code"], "invalid");
        assert_eq!(body["error"]["message"], "bodyHash mismatch");

        let hash = compute_body_hash(inner.as_bytes());
        let malformed = format!(r#"{{"bodyHash":"{hash}x","body":{inner}}}"#);
        let response = run(&handler, "POST", "/v1/herdr", malformed.as_bytes()).await;
        assert_eq!(response.status, 400, "{}", response.body);
        let body = verified_inner(&response);
        assert_eq!(body["ok"], false);
        assert_eq!(body["error"]["code"], "invalid");
        assert_eq!(
            body["error"]["message"],
            "bodyHash must be blake3: plus 64 lowercase hex characters"
        );
        assert_eq!(exec.runner().call_count(), 0);
    }

    #[tokio::test]
    async fn unknown_herdr_methods_are_refused_with_no_spawn() {
        let exec = Arc::new(Executor::new(FakeRunner::new(vec![])));
        let herdr: Arc<dyn HerdrExecutor> = exec.clone();
        let handler = AppHandler {
            calls: call_channel::channel(1).0,
            deploy: PathBuf::from("/install/ntfy-deploy.exe"),
            herdr,
            logger: quiet_logger(),
        };
        for inner in [
            r#"{"method":"hc.bogus","args":{}}"#,
            r#"{"method":"banana","args":{}}"#,
        ] {
            let response = run(&handler, "POST", "/v1/herdr", wrapped(inner).as_bytes()).await;
            assert_eq!(response.status, 400, "{inner}: {}", response.body);
            let body = verified_inner(&response);
            assert_eq!(body["ok"], false);
            assert_eq!(body["error"]["code"], "invalid");
            assert_eq!(body["error"]["message"], "unknown method");
        }
        assert_eq!(exec.runner().call_count(), 0);
    }

    #[tokio::test]
    async fn invalid_herdr_methods_and_args_are_refused_with_no_spawn() {
        let exec = Arc::new(Executor::new(FakeRunner::new(vec![])));
        let herdr: Arc<dyn HerdrExecutor> = exec.clone();
        let handler = AppHandler {
            calls: call_channel::channel(1).0,
            deploy: PathBuf::from("/install/ntfy-deploy.exe"),
            herdr,
            logger: quiet_logger(),
        };
        let long = "a".repeat(65);
        for inner in [
            json!({"method": "", "args": {}}).to_string(),
            json!({"method": long, "args": {}}).to_string(),
            json!({"method": "status\u{0000}", "args": {}}).to_string(),
        ] {
            let response = run(&handler, "POST", "/v1/herdr", wrapped(&inner).as_bytes()).await;
            assert_eq!(response.status, 400, "{inner}: {}", response.body);
            let body = verified_inner(&response);
            assert_eq!(body["error"]["code"], "invalid");
            assert_eq!(body["error"]["message"], "invalid method");
        }
        let response = run(
            &handler,
            "POST",
            "/v1/herdr",
            wrapped(r#"{"method":"status","args":[]}"#).as_bytes(),
        )
        .await;
        assert_eq!(response.status, 400, "{}", response.body);
        let body = verified_inner(&response);
        assert_eq!(body["error"]["code"], "invalid");
        assert_eq!(body["error"]["message"], "invalid args");

        let response = run(&handler, "POST", "/v1/herdr", wrapped("{}").as_bytes()).await;
        assert_eq!(response.status, 400, "{}", response.body);
        let body = verified_inner(&response);
        assert_eq!(body["error"]["code"], "invalid");
        assert_eq!(
            body["error"]["message"],
            "body must be {\"method\":\"<method>\",\"args\":{}}"
        );
        assert_eq!(exec.runner().call_count(), 0);
    }

    #[tokio::test]
    async fn a_herdr_call_runs_the_executor_and_wraps_the_verified_answer() {
        let exec = Arc::new(Executor::new(FakeRunner::new(vec![Ok(ProgramOutput::ok(
            "{\"ready\":true}",
        ))])));
        let herdr: Arc<dyn HerdrExecutor> = exec.clone();
        let handler = AppHandler {
            calls: call_channel::channel(1).0,
            deploy: PathBuf::from("/install/ntfy-deploy.exe"),
            herdr,
            logger: quiet_logger(),
        };
        let response = run(
            &handler,
            "POST",
            "/v1/herdr",
            wrapped(r#"{"method":"status","args":{}}"#).as_bytes(),
        )
        .await;
        assert_eq!(response.status, 200, "{}", response.body);
        let body = verified_inner(&response);
        assert_eq!(body["ok"], true);
        assert_eq!(body["data"], json!({"ready": true}));
        assert_eq!(
            exec.runner().calls(),
            vec![("herdr-app".to_string(), vec!["status".to_string()])]
        );
    }

    #[tokio::test]
    async fn a_failed_herdr_execution_is_wrapped_as_executor_failed() {
        let exec = Arc::new(Executor::new(FakeRunner::new(vec![Ok(
            ProgramOutput::failed("", "boom"),
        )])));
        let herdr: Arc<dyn HerdrExecutor> = exec.clone();
        let handler = AppHandler {
            calls: call_channel::channel(1).0,
            deploy: PathBuf::from("/install/ntfy-deploy.exe"),
            herdr,
            logger: quiet_logger(),
        };
        let response = run(
            &handler,
            "POST",
            "/v1/herdr",
            wrapped(r#"{"method":"status","args":{}}"#).as_bytes(),
        )
        .await;
        assert_eq!(response.status, 500, "{}", response.body);
        let body = verified_inner(&response);
        assert_eq!(body["ok"], false);
        assert_eq!(body["error"]["code"], "executor_failed");
        assert_eq!(body["error"]["message"], "boom");
        assert_eq!(exec.runner().call_count(), 1);
    }

    #[tokio::test]
    async fn typed_herdr_errors_are_wrapped_with_their_codes() {
        for (queued, code, message) in [
            (Err(HerdrError::Timeout), "timeout", "executor timed out"),
            (
                Err(HerdrError::SpawnFailed("missing hc".to_string())),
                "spawn_failed",
                "missing hc",
            ),
            (
                Err(HerdrError::OutputTooLarge),
                "output_too_large",
                "executor output too large",
            ),
        ] {
            let exec = Arc::new(Executor::new(FakeRunner::new(vec![queued])));
            let herdr: Arc<dyn HerdrExecutor> = exec.clone();
            let handler = AppHandler {
                calls: call_channel::channel(1).0,
                deploy: PathBuf::from("/install/ntfy-deploy.exe"),
                herdr,
                logger: quiet_logger(),
            };
            let response = run(
                &handler,
                "POST",
                "/v1/herdr",
                wrapped(r#"{"method":"status","args":{}}"#).as_bytes(),
            )
            .await;
            assert_eq!(response.status, 500, "{code}: {}", response.body);
            let body = verified_inner(&response);
            assert_eq!(body["ok"], false);
            assert_eq!(body["error"]["code"], code);
            assert_eq!(body["error"]["message"], message);
        }
    }

    #[tokio::test]
    async fn an_oversized_herdr_answer_is_refused() {
        let stdout = json!({"text": "a".repeat(600 * 1024)}).to_string();
        let exec = Arc::new(Executor::new(FakeRunner::new(vec![Ok(ProgramOutput::ok(
            stdout,
        ))])));
        let herdr: Arc<dyn HerdrExecutor> = exec.clone();
        let handler = AppHandler {
            calls: call_channel::channel(1).0,
            deploy: PathBuf::from("/install/ntfy-deploy.exe"),
            herdr,
            logger: quiet_logger(),
        };
        let response = run(
            &handler,
            "POST",
            "/v1/herdr",
            wrapped(r#"{"method":"status","args":{}}"#).as_bytes(),
        )
        .await;
        assert_eq!(response.status, 500, "{}", response.body);
        let body = verified_inner(&response);
        assert_eq!(body["ok"], false);
        assert_eq!(body["error"]["code"], "output_too_large");
        assert_eq!(body["error"]["message"], "executor answer too large");
    }

    #[tokio::test]
    async fn get_on_herdr_is_405() {
        let handler = plain();
        let response = run(&handler, "GET", "/v1/herdr", b"").await;
        assert_eq!(response.status, 405, "{}", response.body);
        let body: Value = serde_json::from_str(&response.body).expect("json");
        assert_eq!(body["ok"], false);
        assert_eq!(body["error"]["code"], "invalid");
    }

    #[tokio::test]
    async fn herdr_logs_counts_only_without_method_args_or_output() {
        let dir = temp("herdr-log");
        let file = dir.join("relay.log");
        let logger = Logger::new(
            Some(file.clone()),
            ntfy_relay_core::config::LogLevel::Info,
            false,
            64 * 1024,
        );
        logger.init().unwrap();
        let exec = Arc::new(Executor::new(FakeRunner::new(vec![
            Ok(ProgramOutput::ok("{\"text\":\"UNIQUE-RESULT-TOKEN\"}")),
            Ok(ProgramOutput::failed("", "UNIQUE-ERROR-TOKEN")),
        ])));
        let herdr: Arc<dyn HerdrExecutor> = exec.clone();
        let handler = AppHandler {
            calls: call_channel::channel(1).0,
            deploy: PathBuf::from("/install/ntfy-deploy.exe"),
            herdr,
            logger: logger.clone(),
        };
        let request = json!({
            "method": "pane.split",
            "args": {"direction": "UNIQUE-ARGS-TOKEN"},
        })
        .to_string();
        let success = run(&handler, "POST", "/v1/herdr", wrapped(&request).as_bytes()).await;
        assert_eq!(success.status, 200, "{}", success.body);
        let failure = run(
            &handler,
            "POST",
            "/v1/herdr",
            wrapped(r#"{"method":"status","args":{}}"#).as_bytes(),
        )
        .await;
        assert_eq!(failure.status, 500, "{}", failure.body);

        logger.flush();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("herdr http=200 bytes="), "{text}");
        assert!(text.contains("herdr http=500 bytes="), "{text}");
        for secret in [
            "pane.split",
            "UNIQUE-ARGS-TOKEN",
            "UNIQUE-RESULT-TOKEN",
            "UNIQUE-ERROR-TOKEN",
        ] {
            assert!(!text.contains(secret), "log leaked {secret}: {text}");
        }
    }
}
