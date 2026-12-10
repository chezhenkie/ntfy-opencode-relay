//! Prompt delivery: resolve a target, send text and saved files, and describe
//! the ack. The adapter owns the wire body and retries; inbound owns the
//! routing order and the user-visible outcome.

use std::fmt;

use ntfy_relay_core::adapter::{
    AdapterError, Delivery, ProjectEntry, PromptFile, PromptRequest, PromptSkill, Session,
    SessionApi,
};

use crate::routing::{resolve, Hints, Resolved, Windows, ROUTE_SESSION_LIMIT};
use crate::session::session_title;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliverError {
    NoSession,
    /// An explicitly named session is not in the project snapshot.
    NotFound,
    /// An explicitly named session is a child session; a child never receives
    /// a routed prompt, explicit or not.
    ChildSession,
    Adapter(AdapterError),
}

impl DeliverError {
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Adapter(error) => error.status(),
            Self::NoSession | Self::NotFound | Self::ChildSession => None,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::NoSession => "no session in project; relay never creates one".to_string(),
            Self::NotFound => "session not found in project".to_string(),
            Self::ChildSession => "child session cannot receive a prompt".to_string(),
            Self::Adapter(error) => error.message().to_string(),
        }
    }
}

impl fmt::Display for DeliverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for DeliverError {}

/// One prompt to deliver: the entry, the routing hints, and the body.
pub struct DeliveryRequest<'a> {
    pub entry: &'a ProjectEntry,
    pub hints: Hints<'a>,
    pub prefer_running: bool,
    pub windows: Windows,
    pub now: i64,
    pub text: &'a str,
    pub delivery: Delivery,
    pub files: &'a [PromptFile],
}

/// Send one prompt to the resolved session. Free text never creates a session.
/// The resolution reads the live snapshot; the caller persists the returned
/// target after a successful prompt.
pub async fn deliver_prompt(
    adapter: &dyn SessionApi,
    request: DeliveryRequest<'_>,
) -> Result<Resolved, DeliverError> {
    let resolved = resolve_target(
        adapter,
        request.entry,
        request.hints,
        request.prefer_running,
        request.windows,
        request.now,
    )
    .await?;
    prompt_session(
        adapter,
        request.entry,
        &resolved.session.id,
        request.text,
        request.delivery,
        request.files,
    )
    .await?;
    Ok(resolved)
}

/// Send one prompt to a named session. The control line names the session
/// explicitly; it must be in the project snapshot and not a child session.
pub async fn deliver_prompt_to(
    adapter: &dyn SessionApi,
    entry: &ProjectEntry,
    session_id: &str,
    text: &str,
    delivery: Delivery,
    files: &[PromptFile],
) -> Result<Session, DeliverError> {
    let signals = adapter
        .session_signals(entry, ROUTE_SESSION_LIMIT)
        .await
        .map_err(DeliverError::Adapter)?;
    let Some(signal) = signals
        .iter()
        .find(|signal| signal.session.id == session_id)
    else {
        return Err(DeliverError::NotFound);
    };
    if signal.parent_id.is_some() {
        return Err(DeliverError::ChildSession);
    }
    prompt_session(adapter, entry, session_id, text, delivery, files).await?;
    Ok(signal.session.clone())
}

/// Send one prompt to a session the caller already holds, with the same
/// `@skill` resolution as a routed prompt. Used after a create, where the new
/// session may not be in the next snapshot yet.
pub async fn prompt_session(
    adapter: &dyn SessionApi,
    entry: &ProjectEntry,
    session_id: &str,
    text: &str,
    delivery: Delivery,
    files: &[PromptFile],
) -> Result<(), DeliverError> {
    let skills = resolve_prompt_skills(adapter, entry, text).await?;
    adapter
        .prompt(PromptRequest {
            session_id,
            text,
            delivery,
            files,
            skills: &skills,
        })
        .await
        .map_err(DeliverError::Adapter)
}

async fn resolve_prompt_skills(
    adapter: &dyn SessionApi,
    entry: &ProjectEntry,
    text: &str,
) -> Result<Vec<PromptSkill>, DeliverError> {
    if !text.contains('@') {
        return Ok(Vec::new());
    }
    let available = adapter.skills(entry).await.map_err(DeliverError::Adapter)?;
    Ok(crate::mention::resolve_mentions(text, &available))
}

/// Queue a compaction on the resolved session. The server steers it before
/// the next model call, so the caller persists the target like a prompt.
pub async fn deliver_compact(
    adapter: &dyn SessionApi,
    entry: &ProjectEntry,
    hints: Hints<'_>,
    prefer_running: bool,
    windows: Windows,
    now: i64,
) -> Result<Resolved, DeliverError> {
    let resolved = resolve_target(adapter, entry, hints, prefer_running, windows, now).await?;
    adapter
        .compact(&resolved.session.id)
        .await
        .map_err(DeliverError::Adapter)?;
    Ok(resolved)
}

async fn resolve_target(
    adapter: &dyn SessionApi,
    entry: &ProjectEntry,
    hints: Hints<'_>,
    prefer_running: bool,
    windows: Windows,
    now: i64,
) -> Result<Resolved, DeliverError> {
    let signals = adapter
        .session_signals(entry, ROUTE_SESSION_LIMIT)
        .await
        .map_err(DeliverError::Adapter)?;
    resolve(&signals, hints, now, prefer_running, windows).ok_or(DeliverError::NoSession)
}

/// Ack suffix and body for a delivered prompt, matching the Node relay.
pub fn delivery_ack(session: &Session, delivery: Delivery) -> (&'static str, String) {
    let suffix = match delivery {
        Delivery::Queue => "queued",
        Delivery::Steer => "steering",
    };
    let verb = match delivery {
        Delivery::Queue => "queued to",
        Delivery::Steer => "steering",
    };
    let title = session_title(&session.id, session.title.as_deref());
    (suffix, format!("{verb} {title}"))
}

/// Ack for a queued compaction.
pub fn compact_ack(session: &Session) -> (&'static str, String) {
    let title = session_title(&session.id, session.title.as_deref());
    ("compaction", format!("compaction queued to {title}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ack_text_names_the_delivery_and_target() {
        let session = Session {
            id: "ses_1".to_string(),
            title: Some("Fix links".to_string()),
            ..Session::default()
        };
        assert_eq!(
            delivery_ack(&session, Delivery::Queue),
            ("queued", "queued to Fix links".to_string())
        );
        assert_eq!(
            delivery_ack(&session, Delivery::Steer),
            ("steering", "steering Fix links".to_string())
        );
    }

    #[test]
    fn no_session_has_the_exact_error_text() {
        let error = DeliverError::NoSession;
        assert_eq!(
            error.message(),
            "no session in project; relay never creates one"
        );
        assert_eq!(error.status(), None);
    }
}
