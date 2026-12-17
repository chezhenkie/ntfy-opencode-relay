//! `ntfy-relay mcp`: the stdio MCP server with the `send_file` tool and,
//! while the web route is active, the `ask` and `result` parity tools
//! (docs/specsheet/16-webstack-io.md section 5).
//!
//! OpenCode spawns this process per directory with the workspace as its
//! working directory, so the current directory is the project root and the
//! folder name is the topic. The tool calls `outbound::files::send_file`
//! directly: no daemon, no lock, no state, and a send is never dropped by the
//! outbound queue. Policy code is shared with the daemon, so the two paths
//! cannot drift. The config is re-read on every tool call: a root with a front
//! publishes through the front, so a send wakes and holds ntfy like a phone
//! write, and a rotated token reaches a running process without a reload.
//! The web tools forward through the `web` crate to gatehouse and pass the
//! reply text back unchanged; session logic stays here and the crate carries
//! transport and hashing only.
//!
//! Protocol: newline-delimited JSON-RPC 2.0 on stdin and stdout. Only stdout
//! carries protocol frames; startup errors go to stderr.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use ntfy_relay_core::config::{load_config, Config};
use ntfy_relay_ntfy::http::{ReqwestTransport, Transport};
use ntfy_relay_ntfy::publish::{NtfyServer, Publisher};
use ntfy_relay_outbound::files::{send_file, SendFileInput, SendFileOutcome};
use ntfy_relay_web::client::{route_is_active, WebClient};
use ntfy_relay_web::transport::{GatehouseTransport, ReqwestGatehouseTransport};
use serde_json::{json, Value};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

/// Tool name. OpenCode renders it as `<server>_<tool>`, so a server named
/// `ntfy` exposes `ntfy_send_file`, the name the plugin used.
pub const TOOL_NAME: &str = "send_file";

/// Same contract text as the plugin tool.
pub const TOOL_DESCRIPTION: &str = "Send an existing local file to the user's phone through ntfy. Use only when the user explicitly asks for a file on the phone.";

/// Web parity tool names. Same names, descriptions, and input schemas as
/// the gatehouse surface (spec 16 section 2).
const ASK_TOOL_NAME: &str = "ask";
const ASK_TOOL_DESCRIPTION: &str = "Fetch the given pages, screen them and answer the query from their text. Returns the record, or a task id and state when it is not done within the wait.";
const RESULT_TOOL_NAME: &str = "result";
const RESULT_TOOL_DESCRIPTION: &str =
    "Read the record for a task id returned by ask. A record is returned once.";

/// Revisions accepted in `initialize`; anything else negotiates down to the
/// newest revision before the 2025-11-25 one.
const PROTOCOL_VERSIONS: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];
const FALLBACK_VERSION: &str = "2025-06-18";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// One request line above this is rejected and the server exits.
pub const MAX_LINE_BYTES: usize = 1024 * 1024;

struct Server {
    transport: Arc<dyn Transport>,
    web_transport: Arc<dyn GatehouseTransport>,
    log: Arc<dyn ntfy_relay_web::log::Log>,
    /// Re-read per tool call so a control root change, a front and a rotated
    /// token reach a running session without an MCP or relay restart.
    config_path: PathBuf,
    project_root: PathBuf,
}

/// Checks the config at startup, resolves the project from the process working
/// directory, and serves until stdin closes. The publish target and the token
/// are read again on every tool call.
pub async fn run(config_path: PathBuf) -> Result<(), String> {
    let config = load_config(&config_path).map_err(|error| error.to_string())?;
    let project_root = std::env::current_dir().map_err(|error| {
        format!("cannot resolve the project directory from the working directory: {error}")
    })?;
    let transport: Arc<dyn Transport> =
        Arc::new(ReqwestTransport::new().map_err(|error| error.to_string())?);
    let web_transport: Arc<dyn GatehouseTransport> = Arc::new(ReqwestGatehouseTransport::new()?);
    // Echo stays off here even when the config asks for it: stdout carries
    // MCP protocol frames in this process, so a log line must never land
    // there. The file and level still follow the config.
    let logger = crate::logger::Logger::new(
        Some(config.logging.file.clone()),
        config.logging.level,
        false,
        crate::logger::MAX_LOG_BYTES,
    );
    let server = Server {
        transport,
        web_transport,
        log: Arc::new(logger),
        config_path,
        project_root,
    };
    serve(
        &server,
        tokio::io::BufReader::new(tokio::io::stdin()),
        tokio::io::stdout(),
    )
    .await
    .map_err(|error| format!("mcp: {error}"))
}

async fn serve<R, W>(server: &Server, mut reader: R, mut writer: W) -> io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    loop {
        let line = match read_line_bounded(&mut reader).await {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                let response = error_response(Value::Null, INVALID_REQUEST, &error.to_string());
                write_frame(&mut writer, &response).await?;
                return Err(error);
            }
            Err(error) => return Err(error),
        };
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let response = match serde_json::from_slice::<Value>(&line) {
            Ok(request) => server.handle(request).await,
            Err(_) => Some(error_response(
                Value::Null,
                PARSE_ERROR,
                "parse error: expected one JSON object",
            )),
        };
        let Some(response) = response else {
            continue;
        };
        write_frame(&mut writer, &response).await?;
    }
    Ok(())
}

/// Reads one newline-terminated request without letting a single line grow
/// past `MAX_LINE_BYTES`. An overlong line is an error, not a truncated parse.
async fn read_line_bounded<R: AsyncBufRead + Unpin>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            if line.is_empty() {
                return Ok(None);
            }
            return Ok(Some(line));
        }
        if let Some(index) = available.iter().position(|byte| *byte == b'\n') {
            if line.len() + index + 1 > MAX_LINE_BYTES {
                return Err(too_long());
            }
            line.extend_from_slice(&available[..=index]);
            reader.consume(index + 1);
            return Ok(Some(line));
        }
        if line.len() + available.len() > MAX_LINE_BYTES {
            return Err(too_long());
        }
        line.extend_from_slice(available);
        let consumed = available.len();
        reader.consume(consumed);
    }
}

fn too_long() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("request line exceeds {MAX_LINE_BYTES} bytes"),
    )
}

async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, response: &Value) -> io::Result<()> {
    let mut frame = serde_json::to_string(response).unwrap_or_default();
    frame.push('\n');
    writer.write_all(frame.as_bytes()).await?;
    writer.flush().await
}

impl Server {
    /// Returns `None` for a notification, which by JSON-RPC gets no reply.
    async fn handle(&self, request: Value) -> Option<Value> {
        let Some(object) = request.as_object() else {
            return Some(error_response(
                Value::Null,
                INVALID_REQUEST,
                "invalid request: expected a JSON object",
            ));
        };
        let id = object.get("id").cloned();
        let method = object.get("method").and_then(Value::as_str);
        let Some(method) = method else {
            return id.map(|id| error_response(id, INVALID_REQUEST, "invalid request: no method"));
        };
        let params = object.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => Ok(initialize_result(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": self.tool_definitions() })),
            "tools/call" => self.call_tool(&params).await,
            other => Err((METHOD_NOT_FOUND, format!("method not found: {other}"))),
        };
        let id = id?;
        Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => error_response(id, code, &message),
        })
    }

    /// `ask` and `result` are listed only while the web route is active
    /// under spec 16 section 6. The config is re-read for the listing, as
    /// `send_file` already re-reads its config per call.
    fn tool_definitions(&self) -> Vec<Value> {
        let mut tools = vec![tool_definition()];
        let active = load_config(&self.config_path)
            .map(|config| route_is_active(config.web.as_ref()))
            .unwrap_or(false);
        if active {
            tools.push(ask_tool_definition());
            tools.push(result_tool_definition());
        }
        tools
    }

    async fn call_tool(&self, params: &Value) -> Result<Value, (i64, String)> {
        let name = params.get("name").and_then(Value::as_str).unwrap_or("");
        let arguments = params
            .get("arguments")
            .filter(|value| value.is_object())
            .cloned()
            .unwrap_or_else(|| json!({}));
        match name {
            TOOL_NAME => self.call_send_file(&arguments).await,
            ASK_TOOL_NAME => self.call_web_ask(&arguments).await,
            RESULT_TOOL_NAME => self.call_web_result(&arguments).await,
            other => Err((INVALID_PARAMS, format!("unknown tool: {other}"))),
        }
    }

    /// One web parity call. The config is re-read per call and the gatehouse
    /// token file is read again inside the client, so a rotated token or a
    /// route change reaches a running process without a restart.
    fn web_client(&self, config: &Config) -> WebClient {
        WebClient::new(config.web.clone(), self.web_transport.clone()).with_log(self.log.clone())
    }

    async fn call_web_ask(&self, arguments: &Value) -> Result<Value, (i64, String)> {
        let query = arguments.get("query").and_then(Value::as_str).unwrap_or("");
        let urls: Vec<String> = arguments
            .get("urls")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|item| item.as_str().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default();
        // An absent or null engine defaults to chromium in the client; a
        // non-string engine becomes the empty string and refuses there.
        let engine = match arguments.get("engine") {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_str().unwrap_or("").to_string()),
        };
        let config = match load_config(&self.config_path) {
            Ok(config) => config,
            Err(error) => {
                return Ok(tool_frame(
                    format!("Not sent: relay config could not be read ({error})."),
                    true,
                ));
            }
        };
        let client = self.web_client(&config);
        match client.ask(query, &urls, engine.as_deref()).await {
            Ok(reply) => Ok(tool_frame(reply.text, reply.is_error)),
            Err(error) => Ok(tool_frame(error.tool_text(), true)),
        }
    }

    async fn call_web_result(&self, arguments: &Value) -> Result<Value, (i64, String)> {
        let task_id = arguments
            .get("taskId")
            .and_then(Value::as_str)
            .unwrap_or("");
        let config = match load_config(&self.config_path) {
            Ok(config) => config,
            Err(error) => {
                return Ok(tool_frame(
                    format!("Not sent: relay config could not be read ({error})."),
                    true,
                ));
            }
        };
        let client = self.web_client(&config);
        match client.result(task_id).await {
            Ok(reply) => Ok(tool_frame(reply.text, reply.is_error)),
            Err(error) => Ok(tool_frame(error.tool_text(), true)),
        }
    }

    async fn call_send_file(&self, arguments: &Value) -> Result<Value, (i64, String)> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        // A non-string message is ignored, like the plugin's `typeof` guard.
        let message = arguments
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string);
        let config = match load_config(&self.config_path) {
            Ok(config) => config,
            Err(error) => {
                return Ok(tool_frame(
                    format!("Not sent: relay config could not be read ({error})."),
                    true,
                ));
            }
        };
        let publisher = match publisher_for(&config, self.transport.clone()) {
            Ok(publisher) => publisher,
            Err(error) => return Ok(tool_frame(format!("Not sent: {error}."), true)),
        };
        let outcome = send_file(
            &publisher,
            &config.project_roots,
            &self.project_root,
            &SendFileInput { path, message },
        )
        .await;
        // A refusal is an answer, not a protocol failure, but `isError` tells
        // the client that the send did not happen.
        let is_error = matches!(outcome, SendFileOutcome::Refused(_));
        Ok(tool_frame(outcome.content(), is_error))
    }
}

/// The publish target for the current config. A front is the phone-facing
/// listener, so a send is an authenticated write there and the front wakes ntfy
/// and holds the request; a root without a front keeps the backend address.
/// The token file is read again here, on every call.
fn publisher_for(config: &Config, transport: Arc<dyn Transport>) -> Result<Publisher, String> {
    let raw = match &config.front {
        Some(front) => format!("http://{}", front.listen),
        None => config.ntfy.server.clone(),
    };
    let server = NtfyServer::parse(&raw).map_err(|error| format!("ntfy target {raw}: {error}"))?;
    let token = std::fs::read_to_string(&config.ntfy.token_file)
        .map_err(|error| {
            format!(
                "cannot read token file {}: {error}",
                config.ntfy.token_file.display()
            )
        })?
        .trim()
        .to_string();
    if token.len() < 10 {
        return Err(format!(
            "token file {} is empty or too short",
            config.ntfy.token_file.display()
        ));
    }
    Ok(Publisher::new(server, Some(token), transport))
}

/// Result frame for one tool call; the tool reports refusals as text.
fn tool_frame(text: String, is_error: bool) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": is_error,
    })
}

fn initialize_result(params: &Value) -> Value {
    let requested = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or("");
    let version = if PROTOCOL_VERSIONS.contains(&requested) {
        requested
    } else {
        FALLBACK_VERSION
    };
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": {
            "name": "ntfy-relay",
            "version": env!("CARGO_PKG_VERSION"),
        },
    })
}

fn tool_definition() -> Value {
    json!({
        "name": TOOL_NAME,
        "description": TOOL_DESCRIPTION,
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "File path, absolute or relative to the project directory.",
                },
                "message": {
                    "type": "string",
                    "description": "Optional short message shown with the file.",
                },
            },
            "required": ["path"],
            "additionalProperties": false,
        },
    })
}

fn ask_tool_definition() -> Value {
    json!({
        "name": ASK_TOOL_NAME,
        "description": ASK_TOOL_DESCRIPTION,
        "inputSchema": {
            "type": "object",
            "required": ["query", "urls"],
            "additionalProperties": false,
            "properties": {
                "query": { "type": "string", "minLength": 1, "maxLength": 2000 },
                "urls": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 5,
                    "items": { "type": "string" },
                },
                "engine": {
                    "type": "string",
                    "enum": ["chromium", "firefox"],
                    "default": "chromium",
                },
            },
        },
    })
}

fn result_tool_definition() -> Value {
    json!({
        "name": RESULT_TOOL_NAME,
        "description": RESULT_TOOL_DESCRIPTION,
        "inputSchema": {
            "type": "object",
            "required": ["taskId"],
            "additionalProperties": false,
            "properties": {
                "taskId": { "type": "string", "pattern": "^[A-Za-z0-9_-]{8,64}$" },
            },
        },
    })
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use ntfy_relay_ntfy::http::{HttpError, HttpRequest, HttpResponse};
    use std::collections::VecDeque;
    use std::fs;
    use std::path::Path;
    use std::sync::Mutex;
    use std::time::Duration;

    use ntfy_relay_web::defence::HashStage;
    use ntfy_relay_web::transport::{GatehouseTransport, TransportReply};

    #[derive(Default)]
    struct Recorder {
        requests: Mutex<Vec<HttpRequest>>,
    }

    #[async_trait::async_trait]
    impl Transport for Recorder {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
            self.requests.lock().unwrap().push(request);
            Ok(HttpResponse {
                status: 200,
                headers: Vec::new(),
                body: Bytes::new(),
            })
        }
    }

    #[derive(Default)]
    struct FakeWebTransport {
        replies: Mutex<VecDeque<TransportReply>>,
        calls: Mutex<Vec<(String, Duration)>>,
    }

    impl FakeWebTransport {
        fn new(replies: Vec<TransportReply>) -> Arc<Self> {
            Arc::new(Self {
                replies: Mutex::new(replies.into()),
                calls: Mutex::new(Vec::new()),
            })
        }

        fn calls(&self) -> Vec<(String, Duration)> {
            self.calls.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl GatehouseTransport for FakeWebTransport {
        async fn post(
            &self,
            _url: &str,
            token: &str,
            _body_hash: &str,
            _body: &[u8],
            timeout: Duration,
        ) -> Result<TransportReply, String> {
            self.calls
                .lock()
                .unwrap()
                .push((token.to_string(), timeout));
            Ok(self
                .replies
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(TransportReply {
                    status: 500,
                    body_hash: None,
                    retry_after: None,
                    body: Vec::new(),
                }))
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ntfy-mcp-unit-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn config_file(
        dir: &Path,
        server: &str,
        token: &Path,
        root: &Path,
        front: Option<&str>,
    ) -> PathBuf {
        let mut value = json!({
            "ntfy": { "server": server, "tokenFile": token },
            "projectRoots": [root],
        });
        if let Some(listen) = front {
            // A front only exists over the relay-owned backend.
            value["ntfy"]["native"] = json!({});
            value["front"] = json!({ "listen": listen });
        }
        let path = dir.join("config.json");
        fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        path
    }

    #[test]
    fn the_front_is_the_publish_target_and_the_backend_is_the_fallback() {
        let dir = scratch("target");
        let token = dir.join("token.txt");
        fs::write(&token, "token-1234567890").unwrap();
        let root = dir.join("proj");
        fs::create_dir_all(&root).unwrap();
        for (listen, expected) in [
            ("127.0.0.1:8810", "http://127.0.0.1:8810/"),
            ("[::1]:8810", "http://[::1]:8810/"),
        ] {
            let path = config_file(&dir, "http://127.0.0.1:8811", &token, &root, Some(listen));
            let config = load_config(&path).unwrap();
            let transport: Arc<dyn Transport> = Arc::new(Recorder::default());
            let publisher = publisher_for(&config, transport).unwrap();
            assert_eq!(publisher.server().as_str(), expected);
        }
        let path = config_file(&dir, "http://127.0.0.1:8811", &token, &root, None);
        let config = load_config(&path).unwrap();
        let transport: Arc<dyn Transport> = Arc::new(Recorder::default());
        let publisher = publisher_for(&config, transport).unwrap();
        assert_eq!(publisher.server().as_str(), "http://127.0.0.1:8811/");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_tool_call_uses_the_front_and_rereads_the_token() {
        let dir = scratch("call");
        let project = dir.join("mcp-proj");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("note.md"), b"hello").unwrap();
        let token = dir.join("token.txt");
        fs::write(&token, "first-token-123456").unwrap();
        let config_path = config_file(
            &dir,
            "http://127.0.0.1:18811",
            &token,
            &project,
            Some("127.0.0.1:18810"),
        );
        let recorder = Arc::new(Recorder::default());
        let transport: Arc<dyn Transport> = recorder.clone();
        let server = Server {
            transport,
            web_transport: Arc::new(FakeWebTransport::default()),
            log: Arc::new(ntfy_relay_web::log::NoopLog),
            config_path,
            project_root: project.clone(),
        };
        let params = json!({ "name": TOOL_NAME, "arguments": { "path": "note.md" } });

        let reply = server.call_tool(&params).await.unwrap();
        assert_eq!(reply["isError"], false, "{reply}");
        {
            let requests = recorder.requests.lock().unwrap();
            assert_eq!(requests.len(), 1);
            assert!(
                requests[0]
                    .url
                    .starts_with("http://127.0.0.1:18810/mcp-proj?"),
                "{}",
                requests[0].url
            );
            let first = fs::read_to_string(&token).unwrap();
            assert_eq!(
                requests[0].header_value("authorization"),
                Some(format!("Bearer {}", first.trim()).as_str())
            );
        }

        // A rotation while the process runs reaches the next call.
        fs::write(&token, "second-token-abcdef").unwrap();
        let reply = server.call_tool(&params).await.unwrap();
        assert_eq!(reply["isError"], false, "{reply}");
        let requests = recorder.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        let second = fs::read_to_string(&token).unwrap();
        assert_eq!(
            requests[1].header_value("authorization"),
            Some(format!("Bearer {}", second.trim()).as_str())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_handshake_echoes_a_known_revision_and_falls_back_otherwise() {
        let known = initialize_result(&json!({ "protocolVersion": "2025-11-25" }));
        assert_eq!(known["protocolVersion"], "2025-11-25");
        let future = initialize_result(&json!({ "protocolVersion": "2027-01-01" }));
        assert_eq!(future["protocolVersion"], FALLBACK_VERSION);
        assert!(future["capabilities"]["tools"].is_object());
    }

    #[test]
    fn the_tool_keeps_the_plugin_contract() {
        let tool = tool_definition();
        assert_eq!(tool["name"], TOOL_NAME);
        assert_eq!(tool["inputSchema"]["required"], json!(["path"]));
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        assert_eq!(tool["inputSchema"]["properties"]["path"]["type"], "string");
    }

    #[tokio::test]
    async fn a_request_line_at_the_cap_is_read_and_a_longer_one_fails() {
        let payload = vec![b'x'; MAX_LINE_BYTES];
        let mut reader = tokio::io::BufReader::new(&payload[..]);
        let line = read_line_bounded(&mut reader).await.unwrap().unwrap();
        assert_eq!(line.len(), MAX_LINE_BYTES);

        let payload = vec![b'x'; MAX_LINE_BYTES + 1];
        let mut reader = tokio::io::BufReader::new(&payload[..]);
        let error = read_line_bounded(&mut reader).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("request line exceeds"));
    }

    fn hashed_json_reply(status: u16, value: &Value) -> TransportReply {
        let body = serde_json::to_vec(value).unwrap();
        TransportReply {
            status,
            body_hash: Some(HashStage::compute(&body)),
            retry_after: None,
            body,
        }
    }

    fn web_sequence(tool_text: &str, is_error: bool) -> Vec<TransportReply> {
        vec![
            hashed_json_reply(
                200,
                &json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "result": {
                        "protocolVersion": "2025-06-18",
                        "capabilities": { "tools": {} },
                        "serverInfo": { "name": "gatehouse", "version": "0.1.0" },
                    },
                }),
            ),
            TransportReply {
                status: 202,
                body_hash: None,
                retry_after: None,
                body: Vec::new(),
            },
            hashed_json_reply(
                200,
                &json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "result": {
                        "content": [{ "type": "text", "text": tool_text }],
                        "isError": is_error,
                    },
                }),
            ),
        ]
    }

    fn web_config_file(dir: &Path, root: &Path, web: Option<Value>) -> PathBuf {
        let mut value = json!({
            "ntfy": { "server": "http://127.0.0.1:18811", "tokenFile": "ntfy-token.txt" },
            "projectRoots": [root],
        });
        if let Some(web) = web {
            value["web"] = web;
        }
        let path = dir.join("config.json");
        fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        path
    }

    fn web_server(config_path: PathBuf, project: PathBuf, fake: Arc<FakeWebTransport>) -> Server {
        Server {
            transport: Arc::new(Recorder::default()),
            web_transport: fake,
            log: Arc::new(ntfy_relay_web::log::NoopLog),
            config_path,
            project_root: project,
        }
    }

    fn listed_names(response: &Value) -> Vec<String> {
        response["result"]["tools"]
            .as_array()
            .expect("tools array")
            .iter()
            .map(|tool| tool["name"].as_str().expect("tool name").to_string())
            .collect()
    }

    #[tokio::test]
    async fn the_web_tools_list_only_while_the_route_is_active() {
        let dir = scratch("listing");
        let project = dir.join("mcp-proj");
        fs::create_dir_all(&project).unwrap();
        let gate_token = dir.join("gatehouse.token");
        fs::write(&gate_token, "gate-token-123").unwrap();
        let active_web = json!({
            "enabled": true,
            "gatehouseUrl": "http://gatehouse.test/mcp",
            "tokenFile": "gatehouse.token",
        });
        let cases: Vec<(Option<Value>, Vec<&str>)> = vec![
            (None, vec!["send_file"]),
            (Some(active_web.clone()), vec!["send_file", "ask", "result"]),
            (
                Some(json!({ "enabled": true, "gatehouseUrl": "http://gatehouse.test/mcp" })),
                vec!["send_file"],
            ),
        ];
        for (index, (web, expected)) in cases.into_iter().enumerate() {
            let request =
                json!({ "jsonrpc": "2.0", "id": index, "method": "tools/list", "params": {} });
            let config_path = web_config_file(&dir, &project, web);
            let server = web_server(
                config_path,
                project.clone(),
                FakeWebTransport::new(Vec::new()),
            );
            let response = server.handle(request).await.expect("tools/list reply");
            assert_eq!(
                listed_names(&response),
                expected,
                "case {index}: {response}"
            );
            if expected.len() == 3 {
                let tools = response["result"]["tools"].as_array().unwrap();
                assert_eq!(tools[1]["description"], ASK_TOOL_DESCRIPTION);
                assert_eq!(
                    tools[1]["inputSchema"]["required"],
                    json!(["query", "urls"])
                );
                assert_eq!(
                    tools[1]["inputSchema"]["properties"]["query"]["maxLength"],
                    2000
                );
                assert_eq!(
                    tools[1]["inputSchema"]["properties"]["engine"]["enum"],
                    json!(["chromium", "firefox"])
                );
                assert_eq!(tools[2]["description"], RESULT_TOOL_DESCRIPTION);
                assert_eq!(
                    tools[2]["inputSchema"]["properties"]["taskId"]["pattern"],
                    "^[A-Za-z0-9_-]{8,64}$"
                );
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_disabled_direct_ask_and_an_invalid_ask_refuse_without_transport() {
        let dir = scratch("web-disabled");
        let project = dir.join("mcp-proj");
        fs::create_dir_all(&project).unwrap();
        fs::write(dir.join("gatehouse.token"), "gate-token-123").unwrap();
        let ask_params = json!({
            "name": "ask",
            "arguments": { "query": "a query", "urls": ["https://example.test"] },
        });

        let fake = FakeWebTransport::new(Vec::new());
        let server = web_server(
            web_config_file(&dir, &project, None),
            project.clone(),
            fake.clone(),
        );
        let reply = server.call_tool(&ask_params).await.unwrap();
        assert_eq!(reply["isError"], true, "{reply}");
        let text: Value =
            serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(text["error"]["code"], "unavailable");
        assert_eq!(text["error"]["details"]["reason"], "disabled");
        assert!(fake.calls().is_empty());

        let web = json!({
            "enabled": true,
            "gatehouseUrl": "http://gatehouse.test/mcp",
            "tokenFile": "gatehouse.token",
        });
        let fake = FakeWebTransport::new(Vec::new());
        let server = web_server(
            web_config_file(&dir, &project, Some(web)),
            project.clone(),
            fake.clone(),
        );
        let reply = server
            .call_tool(&json!({ "name": "ask", "arguments": {} }))
            .await
            .unwrap();
        assert_eq!(reply["isError"], true, "{reply}");
        let text: Value =
            serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(text["error"]["code"], "invalid");
        assert!(fake.calls().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_scripted_record_and_a_gatehouse_tool_error_pass_through_unchanged() {
        let dir = scratch("web-pass");
        let project = dir.join("mcp-proj");
        fs::create_dir_all(&project).unwrap();
        fs::write(dir.join("gatehouse.token"), "gate-token-123\n").unwrap();
        let web = json!({
            "enabled": true,
            "gatehouseUrl": "http://gatehouse.test/mcp",
            "tokenFile": "gatehouse.token",
            "timeoutMs": 5000,
        });
        let config_path = web_config_file(&dir, &project, Some(web));
        let record_text = r#"{"taskId":"task1234abcd","outcome":"done","answer":"a record"}"#;
        let fake = FakeWebTransport::new(web_sequence(record_text, false));
        let server = web_server(config_path.clone(), project.clone(), fake.clone());
        let reply = server
            .call_tool(&json!({
                "name": "ask",
                "arguments": { "query": "a query", "urls": ["https://example.test"], "engine": "firefox" },
            }))
            .await
            .unwrap();
        assert_eq!(reply["isError"], false, "{reply}");
        assert_eq!(reply["content"][0]["text"], record_text);
        let calls = fake.calls();
        assert_eq!(calls.len(), 3);
        for (token, timeout) in &calls {
            assert_eq!(token, "gate-token-123");
            assert_eq!(*timeout, Duration::from_millis(5000));
        }

        let error_text =
            r#"{"error":{"code":"lost","message":"task lost","details":{"reason":"restart"}}}"#;
        let fake = FakeWebTransport::new(web_sequence(error_text, true));
        let server = web_server(config_path, project.clone(), fake);
        let reply = server
            .call_tool(&json!({
                "name": "result",
                "arguments": { "taskId": "task1234abcd" },
            }))
            .await
            .unwrap();
        assert_eq!(reply["isError"], true, "{reply}");
        assert_eq!(reply["content"][0]["text"], error_text);
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_last_line_without_a_newline_is_still_read() {
        let mut reader = tokio::io::BufReader::new(&b"{\"x\":1}"[..]);
        let line = read_line_bounded(&mut reader).await.unwrap().unwrap();
        assert_eq!(line, b"{\"x\":1}");
        assert!(read_line_bounded(&mut reader).await.unwrap().is_none());
    }
}
