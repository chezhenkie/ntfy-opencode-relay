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

/// `POST /v1/prompt` body. `project` is a discovered project path (its topic
/// also resolves); a null `session` routes like a phone prompt, or creates a
/// session when `create` is set. `files` are host paths the relay attaches.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PromptRequest {
    pub project: String,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub files: Vec<String>,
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
pub struct BridgeInboxData {
    pub inbox: Vec<BridgeEnvelope>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeAckData {
    pub id: String,
    pub acked: bool,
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
}
