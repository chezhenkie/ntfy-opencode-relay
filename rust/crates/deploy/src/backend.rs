//! The runtime shape of the install root.
//!
//! `ntfy-relay.json` is the record: `ntfy.native` means the relay owns the
//! ntfy child and publishes the phone-facing `front` listener, so deploy has no
//! container to inspect or create. A root without that block keeps the
//! container shape. The file is read only; deploy never writes it.

use std::net::SocketAddr;
use std::path::Path;

use crate::config::ConfigError;
use crate::install::RELAY_CONFIG;

/// `front.listen` cannot be proved before the front exists, so the shape is
/// carried with the address for every later decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Container,
    Native { front: SocketAddr },
}

impl Backend {
    pub fn is_native(self) -> bool {
        matches!(self, Self::Native { .. })
    }

    pub fn front(self) -> Option<SocketAddr> {
        match self {
            Self::Container => None,
            Self::Native { front } => Some(front),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Container => "container",
            Self::Native { .. } => "native",
        }
    }
}

/// Reads `<root>/ntfy-relay.json`. No root or no file means the container
/// shape, which is what a root installed before the native backend has. A file
/// that names `ntfy.native` must also name a parseable `front.listen`.
pub fn detect(root: Option<&Path>) -> Result<Backend, ConfigError> {
    let Some(root) = root else {
        return Ok(Backend::Container);
    };
    let path = root.join(RELAY_CONFIG);
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text, &path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Backend::Container),
        Err(error) => Err(ConfigError::new(format!(
            "config: cannot read {}: {error}",
            path.display()
        ))),
    }
}

/// A valid file without `ntfy.native` keeps the container shape. A file that
/// is not JSON, or a native claim that cannot be resolved, fails: guessing the
/// phone port would be worse than naming the broken file.
pub fn parse(text: &str, path: &Path) -> Result<Backend, ConfigError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let value = serde_json::from_str::<serde_json::Value>(text).map_err(|error| {
        ConfigError::new(format!(
            "config: {} is not valid JSON: {error}",
            path.display()
        ))
    })?;
    let native = value
        .get("ntfy")
        .and_then(|ntfy| ntfy.get("native"))
        .filter(|native| !native.is_null());
    if native.is_none() {
        return Ok(Backend::Container);
    }
    let listen = value
        .get("front")
        .and_then(|front| front.get("listen"))
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            ConfigError::new(format!(
                "config: {} has ntfy.native but no front.listen",
                path.display()
            ))
        })?;
    let front = listen.parse::<SocketAddr>().map_err(|_| {
        ConfigError::new(format!(
            "config: {} front.listen {listen} is not an address with a port",
            path.display()
        ))
    })?;
    Ok(Backend::Native { front })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn path() -> PathBuf {
        PathBuf::from("root").join(RELAY_CONFIG)
    }

    #[test]
    fn a_container_config_has_no_native_block() {
        let text = r#"{"ntfy":{"server":"http://127.0.0.1:8810"}}"#;
        assert_eq!(parse(text, &path()).unwrap(), Backend::Container);
        assert_eq!(parse("{}", &path()).unwrap(), Backend::Container);
        assert_eq!(
            parse(r#"{"ntfy":{"native":null}}"#, &path()).unwrap(),
            Backend::Container
        );
    }

    #[test]
    fn a_file_that_is_not_json_fails() {
        let error = parse("not json", &path()).unwrap_err();
        assert!(error.message().contains("not valid JSON"), "{error}");
    }

    #[test]
    fn a_native_config_names_the_front() {
        let text = r#"{"ntfy":{"native":{"idleMinutes":35}},"front":{"listen":"[::1]:8810"}}"#;
        let backend = parse(text, &path()).unwrap();
        assert_eq!(backend.label(), "native");
        assert_eq!(backend.front().unwrap().to_string(), "[::1]:8810");
    }

    #[test]
    fn a_native_config_without_a_front_fails() {
        let error = parse(r#"{"ntfy":{"native":{}}}"#, &path()).unwrap_err();
        assert!(error.message().contains("front.listen"), "{error}");
    }

    #[test]
    fn a_front_without_a_port_fails() {
        let error = parse(
            r#"{"ntfy":{"native":{}},"front":{"listen":"8810"}}"#,
            &path(),
        )
        .unwrap_err();
        assert!(error.message().contains("address with a port"), "{error}");
    }

    #[test]
    fn a_missing_root_keeps_the_container_shape() {
        assert_eq!(detect(None).unwrap(), Backend::Container);
        let missing =
            std::env::temp_dir().join(format!("ntfy-relay-no-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&missing);
        assert_eq!(detect(Some(&missing)).unwrap(), Backend::Container);
    }
}
