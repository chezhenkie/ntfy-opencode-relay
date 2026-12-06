//! Deployment config: the network profile record plus the container block.
//!
//! One file, `ntfy-deploy.json`, in the relay install root. The network part is
//! the record from `docs/specsheet/13-network-vpn-switching.md`; the container
//! block is this helper's own and is present only when a container root needs
//! it. Unknown fields fail; there is no legacy shape and no merge with the
//! relay config.

use std::fmt;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use ntfy_relay_native::network::{NetworkError, Record};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    message: String,
}

impl ConfigError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ConfigError {}

impl From<NetworkError> for ConfigError {
    fn from(error: NetworkError) -> Self {
        Self::new(error.message())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ContainerConfig {
    pub name: String,
    pub image: String,
    #[serde(rename = "cacheVolume")]
    pub cache_volume: String,
}

impl Default for ContainerConfig {
    fn default() -> Self {
        Self {
            name: "ntfy".to_string(),
            image: "localhost/ntfy:server".to_string(),
            cache_volume: "ntfy-cache".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeployConfig {
    pub network: Record,
    /// Present on a container root; absent on a native root.
    pub container: Option<ContainerConfig>,
}

impl DeployConfig {
    pub fn parse_text(text: &str) -> Result<Self, ConfigError> {
        let network = Record::parse_text(text)?;
        let value: Value = serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text))
            .map_err(|error| ConfigError::new(format!("config: invalid JSON: {error}")))?;
        let container = match value.get("container") {
            None | Some(Value::Null) => None,
            Some(raw) => Some(
                serde_json::from_value::<ContainerConfig>(raw.clone()).map_err(|error| {
                    ConfigError::new(format!("config: invalid container block: {error}"))
                })?,
            ),
        };
        let config = Self { network, container };
        config.validate()?;
        Ok(config)
    }

    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = fs::read_to_string(path).map_err(|error| {
            ConfigError::new(format!("config: cannot read {}: {error}", path.display()))
        })?;
        Self::parse_text(&text)
    }

    /// The canonical document, two-space indented and without a trailing
    /// newline. The network record keeps the standard shape; the container
    /// block follows when this root has one.
    pub fn to_json(&self) -> Result<String, ConfigError> {
        let mut value: Value = serde_json::from_str(&self.network.to_json())
            .map_err(|error| ConfigError::new(format!("config: cannot serialize: {error}")))?;
        if let Some(container) = &self.container {
            let object = value
                .as_object_mut()
                .ok_or_else(|| ConfigError::new("config: network record is not an object"))?;
            object.insert(
                "container".to_string(),
                serde_json::to_value(container).map_err(|error| {
                    ConfigError::new(format!("config: cannot serialize: {error}"))
                })?,
            );
        }
        serde_json::to_string_pretty(&value)
            .map_err(|error| ConfigError::new(format!("config: cannot serialize: {error}")))
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if let Some(container) = &self.container {
            validate_name("container.name", &container.name)?;
            validate_name("container.cacheVolume", &container.cache_volume)?;
            if container.image.is_empty()
                || container.image.starts_with('-')
                || container.image.chars().any(char::is_whitespace)
            {
                return Err(ConfigError::new(
                    "config: container.image must be a non-empty reference without whitespace",
                ));
            }
        }
        Ok(())
    }

    pub fn active_id(&self) -> &str {
        &self.network.active
    }
}

fn validate_name(field: &str, value: &str) -> Result<(), ConfigError> {
    let mut chars = value.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !first_ok || !rest_ok || value.len() > 64 {
        return Err(ConfigError::new(format!(
            "config: {field} must be 1-64 characters from A-Z a-z 0-9 . _ - and start alphanumeric"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ntfy_relay_native::network::Profile;

    const EXAMPLE: &str = r#"{
  "version": 1,
  "active": "vpn",
  "profiles": [
    { "id": "tailscale", "kind": "proxy", "url": "https://ntfy.example.ts.net", "target": "127.0.0.1:8810" },
    { "id": "vpn", "kind": "direct", "interface": "NordLynx", "port": 8810 },
    { "id": "lan", "kind": "direct", "interface": "Wi-Fi", "port": 8810 }
  ],
  "container": { "name": "ntfy", "image": "localhost/ntfy:server", "cacheVolume": "ntfy-cache" }
}"#;

    #[test]
    fn the_record_and_container_block_parse_together() {
        let config = DeployConfig::parse_text(EXAMPLE).unwrap();
        assert_eq!(config.active_id(), "vpn");
        assert_eq!(config.network.profiles.len(), 3);
        assert_eq!(config.container.as_ref().unwrap().name, "ntfy");
    }

    #[test]
    fn a_native_record_needs_no_container_block() {
        let text = EXAMPLE.replace(
            ",\n  \"container\": { \"name\": \"ntfy\", \"image\": \"localhost/ntfy:server\", \"cacheVolume\": \"ntfy-cache\" }",
            "",
        );
        let config = DeployConfig::parse_text(&text).unwrap();
        assert!(config.container.is_none());
    }

    #[test]
    fn the_written_document_round_trips() {
        let config = DeployConfig::parse_text(EXAMPLE).unwrap();
        let text = config.to_json().unwrap();
        assert_eq!(DeployConfig::parse_text(&text).unwrap(), config);
    }

    #[test]
    fn the_old_mode_shape_is_not_a_record() {
        let error = DeployConfig::parse_text(
            r#"{"version":1,"mode":"vpn","baseUrl":"http://100.64.0.10:8810","behindProxy":false,"port":8810}"#,
        )
        .unwrap_err();
        assert!(error.message().contains("unknown field"), "{error}");
    }

    #[test]
    fn an_unknown_container_field_is_rejected() {
        let text = EXAMPLE.replace(
            "\"cacheVolume\": \"ntfy-cache\"",
            "\"cacheVolume\": \"ntfy-cache\", \"network\": \"host\"",
        );
        assert!(DeployConfig::parse_text(&text).is_err());
    }

    #[test]
    fn the_crate_never_names_the_opencode_config_tree() {
        let crate_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        // Built at run time so this assertion does not match its own source.
        let config_trees = [
            format!(".config{}opencode", '/'),
            format!(".config{}opencode", '\\'),
        ];
        let state_trees = [
            format!(".local{}state{}opencode", '/', '/'),
            format!(".local{}state{}opencode", '\\', '\\'),
        ];
        let mut checked = 0;
        for entry in walk(crate_dir) {
            let text = fs::read_to_string(&entry).unwrap_or_default();
            for forbidden in config_trees.iter().chain(state_trees.iter()) {
                assert!(!text.contains(forbidden), "{}", entry.display());
            }
            checked += 1;
        }
        assert!(checked > 0);
    }

    fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(next) = stack.pop() {
            let entries = match fs::read_dir(&next) {
                Ok(entries) => entries,
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    found.push(path);
                }
            }
        }
        found
    }

    #[test]
    fn a_new_container_block_is_the_example_shape() {
        let config = DeployConfig {
            network: Record::parse_text(
                r#"{"version":1,"active":"vpn","profiles":[{"id":"vpn","kind":"direct","interface":"NordLynx","port":8810}]}"#,
            )
            .unwrap(),
            container: Some(ContainerConfig::default()),
        };
        let text = config.to_json().unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["container"]["name"], "ntfy");
        assert_eq!(value["container"]["cacheVolume"], "ntfy-cache");
        assert_eq!(config.network.active_profile().unwrap().kind(), "direct");
        assert!(matches!(
            config.network.active_profile().unwrap(),
            Profile::Direct { .. }
        ));
    }
}
