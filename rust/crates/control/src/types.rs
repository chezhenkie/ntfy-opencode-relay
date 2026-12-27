//! Request, response, and error shapes for the control endpoint.

use serde::{Deserialize, Serialize};

/// Network mode name accepted by the deploy helper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Tailscale,
    Nord,
    Lan,
}

impl Mode {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "tailscale" => Some(Self::Tailscale),
            "nord" => Some(Self::Nord),
            "lan" => Some(Self::Lan),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tailscale => "tailscale",
            Self::Nord => "nord",
            Self::Lan => "lan",
        }
    }
}

/// Failure classes shared by the endpoint and the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    Invalid,
    NotFound,
    Conflict,
    Covered,
    Unsupported,
    Internal,
    Unauthorized,
    ExecutorFailed,
    SpawnFailed,
    Timeout,
    OutputTooLarge,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::NotFound => "not-found",
            Self::Conflict => "conflict",
            Self::Covered => "covered",
            Self::Unsupported => "unsupported",
            Self::Internal => "internal",
            Self::Unauthorized => "unauthorized",
            Self::ExecutorFailed => "executor_failed",
            Self::SpawnFailed => "spawn_failed",
            Self::Timeout => "timeout",
            Self::OutputTooLarge => "output_too_large",
        }
    }

    pub fn status(self) -> u16 {
        match self {
            Self::Invalid => 400,
            Self::NotFound => 404,
            Self::Conflict | Self::Covered => 409,
            Self::Unsupported => 501,
            Self::Internal => 500,
            Self::Unauthorized => 401,
            Self::ExecutorFailed | Self::SpawnFailed | Self::Timeout | Self::OutputTooLarge => 500,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct PathRequest {
    pub path: String,
}

#[derive(Debug, Deserialize)]
pub struct ModeRequest {
    pub mode: String,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicsData {
    pub roots: Vec<String>,
    pub topics: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StatusData {
    pub pid: u32,
    pub started: String,
    pub roots: Vec<String>,
    pub topics: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ModePlanData {
    pub mode: Mode,
    pub deploy: String,
    pub command: Vec<String>,
}

/// One `POST /v1/prompt` file entry: a host path with the sender
/// `bodyHash` beside it. The object form is required in version 2, so a
/// bare path string fails the request body parse. The digest covers the
/// exact file bytes and is verified before delivery.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PromptFileInput {
    pub path: String,
    #[serde(rename = "bodyHash")]
    pub body_hash: String,
}

/// `POST /v1/prompt` body. `project` is a discovered project path (its topic
/// also resolves); a null `session` routes like a phone prompt, or creates a
/// session when `create` is set. `files` are the host paths the relay
/// attaches, each carrying a sender `bodyHash` (see `PromptFileInput`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PromptRequest {
    pub project: String,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub files: Vec<PromptFileInput>,
    #[serde(default)]
    pub create: bool,
}

/// `POST /v1/reply` body. Exactly one of `permission` (with `decision`) or
/// `form` (with free `text`) is set, and `session` names its session.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
pub struct ReplyRequest {
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub permission: Option<String>,
    #[serde(default)]
    pub form: Option<String>,
    #[serde(default)]
    pub decision: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
}

/// `POST /v1/wake/ack` body.
#[derive(Debug, Deserialize)]
pub struct WakeAckRequest {
    pub id: String,
}

/// `POST /v1/herdr` body: one executor method name and its args object.
/// `args` defaults to an empty object when omitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HerdrRequest {
    pub method: String,
    #[serde(default = "empty_herdr_args")]
    pub args: serde_json::Value,
}

fn empty_herdr_args() -> serde_json::Value {
    serde_json::Value::Object(serde_json::Map::new())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionData {
    pub id: String,
    pub topic: String,
    pub project: String,
    pub parent: Option<String>,
    pub title: Option<String>,
    pub updated: i64,
    pub viewed: i64,
    pub running: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionsData {
    pub sessions: Vec<SessionData>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptData {
    pub session: String,
    pub topic: String,
    pub project: String,
    pub created: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyData {
    /// `permission` or `form`.
    pub kind: String,
    pub session: String,
    /// The permission id or the form id the reply named.
    pub id: String,
    pub decision: Option<String>,
    pub already_answered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskData {
    pub session: String,
    pub permission: String,
    pub code: String,
    pub topic: String,
    pub title: String,
    pub pushed: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormData {
    pub session: String,
    pub form: String,
    pub topic: String,
    pub title: String,
    pub pushed: i64,
}

/// One pending wake a manager polls on `GET /v1/wake` and clears with
/// `POST /v1/wake/ack` after it starts the service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WakeData {
    pub id: String,
    pub service: Option<String>,
    pub topic: Option<String>,
    pub session: Option<String>,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WakesData {
    pub wakes: Vec<WakeData>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WakeAckData {
    pub id: String,
    pub acked: bool,
}

/// Bridge-lane target. `session` null routes exactly like a prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeTarget {
    pub project: String,
    #[serde(default)]
    pub session: Option<String>,
}

/// One bridge-lane envelope. The relay validates the id, kind, reply pointer,
/// bridge prefix and target, and passes `action` and `args` unchanged. The
/// originator generates `id`; a response names the entry it answers in `reply`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeEnvelope {
    pub v: u32,
    pub id: String,
    pub kind: String,
    pub bridge: String,
    pub target: BridgeTarget,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub args: serde_json::Value,
    #[serde(default)]
    pub reply: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeIdData {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeAckData {
    pub id: String,
    pub acked: bool,
}

/// `bodyHash` value prefix. The full value is this prefix plus the 64
/// lowercase hex characters of the unkeyed BLAKE3 digest over the exact
/// body bytes it covers.
pub const BODY_HASH_PREFIX: &str = "blake3:";

/// Computes the `bodyHash` value for exact body bytes.
pub fn compute_body_hash(bytes: &[u8]) -> String {
    format!("{BODY_HASH_PREFIX}{}", blake3::hash(bytes).to_hex())
}

/// True when the value is `blake3:` plus 64 lowercase hex characters.
pub fn is_valid_body_hash(value: &str) -> bool {
    let Some(hex) = value.strip_prefix(BODY_HASH_PREFIX) else {
        return false;
    };
    hex.len() == 64
        && hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// True when the value is well formed and equals the digest of the bytes.
pub fn verify_body_hash(bytes: &[u8], value: &str) -> bool {
    is_valid_body_hash(value) && compute_body_hash(bytes) == value
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetData {
    pub topic: String,
    pub session: Option<String>,
    pub pending: Option<String>,
}

/// `GET /v1/stats` body: the machine-readable read for a control client. It
/// carries ids and counts only, never message bodies or file content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatsData {
    pub pid: u32,
    pub started: String,
    pub phase: String,
    pub queue: usize,
    #[serde(rename = "lastEventAge")]
    pub last_event_age: i64,
    #[serde(rename = "frontAsleep")]
    pub front_asleep: bool,
    pub topics: Vec<String>,
    pub targets: Vec<TargetData>,
    pub asks: Vec<AskData>,
    pub forms: Vec<FormData>,
    pub wakes: Vec<WakeData>,
}

/// One success body, ready to write as an HTTP response.
pub fn ok_json<T: Serialize>(data: T) -> (u16, String) {
    (
        200,
        serde_json::json!({"ok": true, "data": data}).to_string(),
    )
}

/// One failure body, ready to write as an HTTP response.
pub fn error_json(code: ErrorCode, message: &str) -> (u16, String) {
    (
        code.status(),
        serde_json::json!({"ok": false, "error": {"code": code.as_str(), "message": message}})
            .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_names_round_trip() {
        for (text, mode) in [
            ("tailscale", Mode::Tailscale),
            ("nord", Mode::Nord),
            ("lan", Mode::Lan),
        ] {
            assert_eq!(Mode::parse(text), Some(mode));
            assert_eq!(mode.as_str(), text);
        }
        assert_eq!(Mode::parse("vpn"), None);
    }

    #[test]
    fn error_codes_map_to_status() {
        assert_eq!(ErrorCode::Invalid.status(), 400);
        assert_eq!(ErrorCode::Unauthorized.status(), 401);
        assert_eq!(ErrorCode::NotFound.status(), 404);
        assert_eq!(ErrorCode::Covered.status(), 409);
        assert_eq!(ErrorCode::Internal.status(), 500);
        assert_eq!(ErrorCode::Unsupported.status(), 501);
        for (code, text) in [
            (ErrorCode::ExecutorFailed, "executor_failed"),
            (ErrorCode::SpawnFailed, "spawn_failed"),
            (ErrorCode::Timeout, "timeout"),
            (ErrorCode::OutputTooLarge, "output_too_large"),
        ] {
            assert_eq!(code.status(), 500);
            assert_eq!(code.as_str(), text);
        }
    }

    #[test]
    fn bodies_carry_the_envelope() {
        let (status, body) = ok_json(TopicsData {
            roots: vec!["/srv".into()],
            topics: vec!["app".into()],
        });
        assert_eq!(status, 200);
        let value: serde_json::Value = serde_json::from_str(&body).expect("json");
        assert_eq!(value["ok"], true);
        assert_eq!(value["data"]["roots"][0], "/srv");
        assert_eq!(value["data"]["topics"][0], "app");

        let (status, body) = error_json(ErrorCode::Covered, "inside a root");
        assert_eq!(status, 409);
        let value: serde_json::Value = serde_json::from_str(&body).expect("json");
        assert_eq!(value["ok"], false);
        assert_eq!(value["error"]["code"], "covered");
        assert_eq!(value["error"]["message"], "inside a root");
    }

    #[test]
    fn a_prompt_body_defaults_the_optional_fields() {
        let request: PromptRequest =
            serde_json::from_str(r#"{"project":"/srv/app"}"#).expect("prompt body");
        assert_eq!(request.project, "/srv/app");
        assert_eq!(request.session, None);
        assert_eq!(request.text, "");
        assert!(request.files.is_empty());
        assert!(!request.create);
    }

    #[test]
    fn a_prompt_file_entry_is_a_hashed_object_only() {
        let hash = compute_body_hash(b"file bytes");
        let mut body =
            String::from(r#"{"project":"/srv/app","files":[{"path":"/srv/app/b.txt","bodyHash":""#);
        body.push_str(&hash);
        body.push_str(r#""}]}"#);
        let request: PromptRequest = serde_json::from_str(&body).expect("prompt body");
        assert_eq!(request.files.len(), 1);
        assert_eq!(request.files[0].path, "/srv/app/b.txt");
        assert_eq!(request.files[0].body_hash, hash);
        for incomplete in [
            r#"{"project":"/srv/app","files":["/srv/app/a.txt"]}"#,
            r#"{"project":"/srv/app","files":[{"path":"/srv/app/b.txt"}]}"#,
            r#"{"project":"/srv/app","files":[{"bodyHash":"blake3:x"}]}"#,
        ] {
            assert!(
                serde_json::from_str::<PromptRequest>(incomplete).is_err(),
                "{incomplete}"
            );
        }
    }

    #[test]
    fn a_reply_answer_uses_camel_case() {
        let (_, body) = ok_json(ReplyData {
            kind: "permission".to_string(),
            session: "ses_1".to_string(),
            id: "per_1".to_string(),
            decision: Some("once".to_string()),
            already_answered: true,
        });
        let value: serde_json::Value = serde_json::from_str(&body).expect("json");
        assert_eq!(value["data"]["alreadyAnswered"], true);
        assert_eq!(value["data"]["decision"], "once");
    }

    #[test]
    fn body_hash_matches_the_shared_vectors() {
        let tile = concat!(
            "---\n",
            "id: 77\n",
            "title: Vector tile\n",
            "status: messages\n",
            "priority: medium\n",
            "class: standard\n",
            "created: 2026-12-14T00:00:00Z\n",
            "---\n",
            "\n",
            "Body line one.\n",
            "Body line two.\n",
        );
        assert_eq!(tile.len(), 145);
        let envelope = concat!(
            r#"{"v":1,"id":"0123456789abcdef","kind":"request","#,
            r#""bridge":"bridge:kanban","target":{"project":"proj-a","session":null},"#,
            r#""action":"read_board","args":{"board":"proj-a"},"reply":null}"#,
        );
        assert_eq!(envelope.len(), 179);
        for (bytes, expected) in [
            (
                &[][..],
                "blake3:af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
            ),
            (
                b"foton bridge".as_slice(),
                "blake3:0a534f79752a022900660b747bbf5d460f0edc0a7f89644ae5620fcaf74d41e5",
            ),
            (
                tile.as_bytes(),
                "blake3:9dfa9ebd599518cf6e28512836d4da6f57a04542d24d4a0e75c34e169c331b31",
            ),
            (
                envelope.as_bytes(),
                "blake3:3d783645fe19b85c229bf7d4798213ec3aaab40062804ca9611badac87d4ce49",
            ),
            (
                &[0x63u8, 0x61, 0x66, 0xc3, 0xa9][..],
                "blake3:e4e52b2a0ab9d8584bf4b913af316d96865f92f305b17a0d50b6677bd9ec71c0",
            ),
        ] {
            assert_eq!(compute_body_hash(bytes), expected);
            assert!(verify_body_hash(bytes, expected), "{expected}");
            assert!(!verify_body_hash(b"tampered", expected), "{expected}");
        }
    }

    #[test]
    fn body_hash_format_is_checked() {
        let good = compute_body_hash(b"foton bridge");
        assert!(is_valid_body_hash(&good));
        for value in [
            "",
            "blake3:",
            "blake3:0a53",
            "0a534f79752a022900660b747bbf5d460f0edc0a7f89644ae5620fcaf74d41e5",
            "sha256:0a534f79752a022900660b747bbf5d460f0edc0a7f89644ae5620fcaf74d41e5",
            "blake3:0A534F79752A022900660B747BBF5D460F0EDC0A7F89644AE5620FCF74D41E5",
            "blake3:0a534f79752a022900660b747bbf5d460f0edc0a7f89644ae5620fcaf74d41e5x",
        ] {
            assert!(!is_valid_body_hash(value), "{value}");
            assert!(!verify_body_hash(b"foton bridge", value), "{value}");
        }
    }

    #[test]
    fn herdr_request_defaults_args_to_an_empty_object() {
        let request: HerdrRequest =
            serde_json::from_str(r#"{"method":"status"}"#).expect("herdr body");
        assert_eq!(request.method, "status");
        assert_eq!(request.args, serde_json::json!({}));

        let request: HerdrRequest =
            serde_json::from_str(r#"{"method":"hc.read","args":{"target":"review","lines":10}}"#)
                .expect("herdr body");
        assert_eq!(
            request.args,
            serde_json::json!({"target": "review", "lines": 10})
        );

        let value = serde_json::to_value(&request).expect("json");
        assert_eq!(
            value,
            serde_json::json!({
                "method": "hc.read",
                "args": {"target": "review", "lines": 10}
            })
        );
    }

    #[test]
    fn herdr_request_requires_a_string_method() {
        for bad in [r#"{"args":{}}"#, r#"{"method":42}"#] {
            assert!(serde_json::from_str::<HerdrRequest>(bad).is_err(), "{bad}");
        }
        let request: HerdrRequest =
            serde_json::from_str(r#"{"method":"status","args":null}"#).expect("herdr body");
        assert_eq!(request.method, "status");
        assert_eq!(request.args, serde_json::Value::Null);
    }

    #[test]
    fn error_json_reports_a_herdr_failure() {
        let (status, body) = error_json(ErrorCode::Timeout, "executor timed out");
        assert_eq!(status, 500);
        let value: serde_json::Value = serde_json::from_str(&body).expect("json");
        assert_eq!(value["ok"], false);
        assert_eq!(value["error"]["code"], "timeout");
        assert_eq!(value["error"]["message"], "executor timed out");
    }
}
