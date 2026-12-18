//! Relay configuration: defaults, validation, home expansion, path resolution.
//!
//! Mirrors `loadConfigFromText` and `validateConfig` in
//! `ntfy-inbox-relay.mjs`, with one deliberate difference: `opencode.command`
//! is ignored. The Rust client talks HTTP directly, so no child process and no
//! PATH lookup is needed; existing Node config files still load unchanged.

use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::adapter::Delivery;

/// Defaults are paths inside the install root: a relative value resolves
/// against the config file directory, which is the root itself.
pub const DEFAULT_NTFY_TOKEN_FILE: &str = "ntfy-token.txt";
pub const DEFAULT_STATE_FILE: &str = "ntfy-relay-state.json";
pub const DEFAULT_LOG_FILE: &str = "ntfy-relay.log";
pub const DEFAULT_INBOX_DIR: &str = ".ntfy-inbox";
pub const DEFAULT_MAX_FILE_BYTES: u64 = 15 * 1024 * 1024;
pub const DEFAULT_MAX_MESSAGE_BYTES: usize = 16_384;
pub const DEFAULT_REPLAY_WINDOW_MINUTES: i64 = 60;
pub const DEFAULT_OPENCODE_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_WEB_TIMEOUT_MS: u64 = 120_000;
pub const DEFAULT_TURN_INLINE_MAX_BYTES: usize = 3400;
pub const DEFAULT_AUTO_ATTACH_MAX_FILES: usize = 8;
pub const DEFAULT_AUTO_ATTACH_MAX_FILE_BYTES: u64 = 10_485_760;
pub const DEFAULT_AUTO_ATTACH_MAX_TOTAL_BYTES: u64 = 31_457_280;

#[derive(Debug)]
pub struct ConfigError {
    message: String,
}

impl ConfigError {
    fn new(message: impl Into<String>) -> Self {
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

#[derive(Debug, Clone, PartialEq)]
pub struct NtfyConfig {
    pub server: String,
    pub token_file: PathBuf,
    pub replay_window_minutes: f64,
    pub max_message_bytes: usize,
    /// Present when the relay owns the ntfy process.
    pub native: Option<NativeConfig>,
}

/// The relay-owned ntfy child. The binary and the data folder are relative to
/// the config file unless absolute; the server config is derived from them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeConfig {
    pub binary: PathBuf,
    pub data_dir: PathBuf,
    /// Sleep ntfy after this much quiet; 0 never sleeps.
    pub idle_minutes: u32,
}

/// The phone-facing listener. It proxies to `ntfy.server` and verifies a wake
/// with the owner token before it starts anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontConfig {
    pub listen: String,
    pub wake_timeout_ms: u64,
}

/// The prompt-defence tier for the relay-to-webstack route (docs/specsheet
/// 16 sections 4 and 6). Operator config only; an absent value means
/// `Standard`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WebDefenceProfile {
    Cheap,
    #[default]
    Standard,
    Max,
}

impl WebDefenceProfile {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "cheap" => Some(Self::Cheap),
            "standard" => Some(Self::Standard),
            "max" => Some(Self::Max),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cheap => "cheap",
            Self::Standard => "standard",
            Self::Max => "max",
        }
    }
}

/// The relay-to-webstack route (docs/specsheet 16). Absent means off. When
/// not enabled, the URL and token values are not validated, so a root can
/// pre-stage the section before the token is minted; an enabled section
/// with a bad URL or a missing token file refuses web calls as unavailable
/// without rejecting relay startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebConfig {
    pub enabled: bool,
    pub gatehouse_url: Option<String>,
    pub token_file: Option<PathBuf>,
    pub defence_profile: WebDefenceProfile,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpencodeConfig {
    /// Interim server address; discovery is still open (docs/specsheet 04, row 5).
    pub base_url: Option<String>,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelConfig {
    pub provider_id: String,
    pub id: String,
    pub variant: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterConfig {
    pub name: String,
    pub agent: Option<String>,
    pub model: Option<ModelConfig>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutingConfig {
    pub prefer_running: bool,
    pub delivery: Delivery,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesConfig {
    pub inbox_dir: String,
    pub max_file_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundEvents {
    pub session_idle: bool,
    pub session_error: bool,
    pub permission_asked: bool,
    pub question_asked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuppressSubagents {
    pub session_idle: bool,
    pub session_error: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnTextConfig {
    pub inline_max_bytes: usize,
    pub attachment_prefix: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoAttachConfig {
    pub enabled: bool,
    pub extensions: Vec<String>,
    pub max_files: usize,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
}

/// Outbound push policy, mirroring the plugin defaults. The daemon starts with
/// `enabled: false` so the patched plugin stays the only publisher until the
/// cutover; the plugin is removed after `outbound` replaces it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundConfig {
    pub enabled: bool,
    pub events: OutboundEvents,
    pub suppress_subagents: SuppressSubagents,
    pub permission_delay_ms: u64,
    pub turn_text: TurnTextConfig,
    pub auto_attach: AutoAttachConfig,
}

pub const DEFAULT_AUTO_ATTACH_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "tiff", "svg", "avif", "heic", "mp3", "wav", "ogg",
    "flac", "m4a", "aac", "opus", "mp4", "webm", "mov", "mkv", "pdf", "txt", "md", "csv", "docx",
    "xlsx", "pptx", "epub", "zip", "7z", "tar", "gz",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "debug" => Some(Self::Debug),
            "info" => Some(Self::Info),
            "warn" => Some(Self::Warn),
            "error" => Some(Self::Error),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }

    pub fn as_rank(self) -> u8 {
        match self {
            Self::Debug => 10,
            Self::Info => 20,
            Self::Warn => 30,
            Self::Error => 40,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoggingConfig {
    pub file: PathBuf,
    pub heartbeat_minutes: f64,
    pub level: LogLevel,
    pub echo: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub enabled: bool,
    pub ntfy: NtfyConfig,
    /// The front listener; none means the phone reaches ntfy directly.
    pub front: Option<FrontConfig>,
    /// The relay-to-webstack route; none means the section is absent.
    pub web: Option<WebConfig>,
    pub project_roots: Vec<PathBuf>,
    pub opencode: OpencodeConfig,
    pub adapter: AdapterConfig,
    pub routing: RoutingConfig,
    pub files: FilesConfig,
    pub outbound: OutboundConfig,
    pub logging: LoggingConfig,
    pub state_file: PathBuf,
    pub config_path: Option<PathBuf>,
    /// Top-level keys the loader does not read. The caller warns once.
    pub unknown_keys: Vec<String>,
}

/// Top-level config keys this loader reads.
const TOP_LEVEL_KEYS: &[&str] = &[
    "enabled",
    "ntfy",
    "front",
    "web",
    "projectRoots",
    "opencode",
    "adapter",
    "routing",
    "files",
    "outbound",
    "logging",
    "stateFile",
];

/// Nested keys this loader reads by name. A key outside these sets is reported
/// in `unknown_keys` instead of failing, so a typo is visible without a
/// rejected start. `ntfy.native`, `front` and the `outbound` objects stay
/// strict because a wrong value there changes the listener or the wire path.
const NTFY_KEYS: &[&str] = &[
    "server",
    "tokenFile",
    "replayWindowMinutes",
    "maxMessageBytes",
    "native",
];
const OPENCODE_KEYS: &[&str] = &["baseUrl", "timeoutMs"];
const WEB_KEYS: &[&str] = &[
    "enabled",
    "gatehouseUrl",
    "tokenFile",
    "timeoutMs",
    "defenceProfile",
];
const ADAPTER_KEYS: &[&str] = &["name", "agent", "model"];
const MODEL_KEYS: &[&str] = &["providerID", "id", "variant"];
const ROUTING_KEYS: &[&str] = &["delivery", "preferRunning"];
const FILES_KEYS: &[&str] = &["inboxDir", "maxFileBytes"];
const LOGGING_KEYS: &[&str] = &["file", "heartbeatMinutes", "level", "echo"];

/// `~` and `~/` expansion. Absolute and other values are returned unchanged.
pub fn expand_home(value: &str, home: &Path) -> PathBuf {
    if value == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = value
        .strip_prefix("~/")
        .or_else(|| value.strip_prefix("~\\"))
    {
        return home.join(rest);
    }
    PathBuf::from(value)
}

/// `USERPROFILE` first on Windows, then `HOME`, matching `os.homedir()`.
/// Unix reads `HOME` only; a stray `USERPROFILE` must not move the state,
/// token, log, or control paths.
pub fn home_dir() -> Option<PathBuf> {
    home_dir_from(|name| env::var_os(name))
}

fn home_dir_from(mut get: impl FnMut(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    #[cfg(windows)]
    if let Some(value) = get("USERPROFILE").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(value));
    }
    get("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// The install root: `NTFY_RELAY_HOME` for tests, else the directory that
/// holds the running binary. There is no home-directory fallback.
pub fn install_root() -> Option<PathBuf> {
    if let Some(value) = env::var_os("NTFY_RELAY_HOME") {
        if !value.is_empty() {
            return Some(PathBuf::from(value));
        }
    }
    env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
}

pub fn default_config_path(root: &Path) -> PathBuf {
    root.join("ntfy-relay.json")
}

/// Reads and validates one config file. Relative paths resolve against its
/// directory, which is what an operator editing the file expects.
pub fn load_config(file: &Path) -> Result<Config, ConfigError> {
    let text = fs::read_to_string(file).map_err(|error| {
        ConfigError::new(format!("config: cannot read {}: {error}", file.display()))
    })?;
    let home = home_dir();
    load_config_with_home(&text, Some(file), home.as_deref())
}

/// Testable core of `loadConfig`: JSON, defaults, validation, path resolution.
pub fn load_config_from_text(
    text: &str,
    config_path: Option<&Path>,
    home: &Path,
) -> Result<Config, ConfigError> {
    load_config_with_home(text, config_path, Some(home))
}

/// As [`load_config_from_text`], but the home directory is optional: it is
/// needed only to expand a `~` path, so a config of absolute and relative
/// paths loads on a host without `HOME` or `USERPROFILE`.
pub fn load_config_with_home(
    text: &str,
    config_path: Option<&Path>,
    home: Option<&Path>,
) -> Result<Config, ConfigError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let raw: Value = serde_json::from_str(text)
        .map_err(|error| ConfigError::new(format!("config: invalid JSON: {error}")))?;
    let mut merged = defaults();
    deep_merge(&mut merged, raw);
    let base_dir = match config_path {
        Some(path) => path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(".")),
        None => env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    };
    resolve(&merged, &base_dir, home, config_path.map(Path::to_path_buf))
}

fn defaults() -> Value {
    json!({
        "enabled": true,
        "ntfy": {
            "server": "",
            "tokenFile": DEFAULT_NTFY_TOKEN_FILE,
            "replayWindowMinutes": DEFAULT_REPLAY_WINDOW_MINUTES,
            "maxMessageBytes": DEFAULT_MAX_MESSAGE_BYTES,
            "native": null,
        },
        "front": null,
        "projectRoots": [],
        "opencode": {
            "baseUrl": null,
            "timeoutMs": DEFAULT_OPENCODE_TIMEOUT_MS,
        },
        "adapter": {
            "name": "opencode",
            "agent": null,
            "model": null,
        },
        "routing": {
            "preferRunning": true,
            "delivery": "queue",
        },
        "files": {
            "inboxDir": DEFAULT_INBOX_DIR,
            "maxFileBytes": DEFAULT_MAX_FILE_BYTES,
        },
        "outbound": {
            "enabled": false,
            "events": {
                "session.idle": true,
                "session.error": true,
                "permission.asked": true,
                "question.asked": true,
            },
            "suppressSubagents": {
                "session.idle": true,
                "session.error": true,
            },
            "permissionNotificationDelayMs": 15000,
            "turnText": {
                "inlineMaxBytes": DEFAULT_TURN_INLINE_MAX_BYTES,
                "attachmentPrefix": "turn",
            },
            "autoAttach": {
                "enabled": true,
                "extensions": DEFAULT_AUTO_ATTACH_EXTENSIONS,
                "maxFiles": DEFAULT_AUTO_ATTACH_MAX_FILES,
                "maxFileBytes": DEFAULT_AUTO_ATTACH_MAX_FILE_BYTES,
                "maxTotalBytes": DEFAULT_AUTO_ATTACH_MAX_TOTAL_BYTES,
            },
        },
        "logging": {
            "file": DEFAULT_LOG_FILE,
            "heartbeatMinutes": 5,
            "level": "info",
            "echo": false,
        },
        "stateFile": DEFAULT_STATE_FILE,
    })
}

/// Node `deepMerge`: objects merge recursively, everything else replaces.
fn deep_merge(base: &mut Value, extra: Value) {
    match (base, extra) {
        (Value::Object(base_map), Value::Object(extra_map)) => {
            for (key, value) in extra_map {
                match base_map.get_mut(&key) {
                    Some(slot) => deep_merge(slot, value),
                    None => {
                        base_map.insert(key, value);
                    }
                }
            }
        }
        (slot, value) => *slot = value,
    }
}

fn field<'a>(parent: Option<&'a Value>, name: &str) -> Option<&'a Value> {
    parent.and_then(|value| value.get(name))
}

fn require_string(value: Option<&Value>, name: &str) -> Result<String, ConfigError> {
    match value.and_then(Value::as_str).map(str::trim) {
        Some(text) if !text.is_empty() => Ok(text.to_string()),
        _ => Err(ConfigError::new(format!(
            "config: {name} must be a non-empty string"
        ))),
    }
}

/// `http://` is allowed only for a loopback host; HTTPS is always allowed.
/// The wire layer in `ntfy` applies the same rule to publish and attach.
fn allowed_server(url: &url::Url) -> bool {
    match url.scheme() {
        "https" => true,
        "http" => host_is_loopback(url),
        _ => false,
    }
}

fn host_is_loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

fn validate_server(value: &str) -> Result<(), ConfigError> {
    if value.is_empty() {
        return Err(ConfigError::new("config: ntfy.server must not be empty"));
    }
    if value.chars().any(|c| c.is_whitespace() || c == '\u{feff}') {
        return Err(ConfigError::new(
            "config: ntfy.server must not contain whitespace",
        ));
    }
    if !value.contains("://") {
        return Err(ConfigError::new(
            "config: ntfy.server must start with http:// or https://",
        ));
    }
    let url = url::Url::parse(value)
        .map_err(|_| ConfigError::new("config: ntfy.server is not a valid URL"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ConfigError::new(
            "config: ntfy.server must start with http:// or https://",
        ));
    }
    if !allowed_server(&url) {
        return Err(ConfigError::new(
            "config: ntfy.server must use https unless the host is loopback",
        ));
    }
    if url.host_str().is_none() {
        return Err(ConfigError::new("config: ntfy.server must include a host"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(ConfigError::new(
            "config: ntfy.server must not contain a query or fragment",
        ));
    }
    if !url.username().is_empty() || url.password().is_some() || has_credentials(value) {
        return Err(ConfigError::new(
            "config: ntfy.server must not contain credentials",
        ));
    }
    Ok(())
}

/// Mirrors the wire helper of the same name: an `@` in the authority before
/// the first path separator. The URL parser drops some forms, so the raw text
/// is checked as well.
fn has_credentials(raw: &str) -> bool {
    let Some(scheme_end) = raw.find("://") else {
        return false;
    };
    let authority = &raw[scheme_end + 3..];
    let end = authority.find('/').unwrap_or(authority.len());
    authority[..end].contains('@')
}

/// A plain relative path: no root, no Windows drive or prefix, no `.` or `..`.
/// Rejecting the drive colon in text keeps `C:foo` a config error on Unix too.
fn valid_inbox_dir(value: &str) -> bool {
    if value.is_empty() || value.starts_with(['/', '\\']) || value.contains(':') {
        return false;
    }
    value
        .split(['/', '\\'])
        .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn resolve_path(value: &str, base_dir: &Path, home: Option<&Path>) -> Result<PathBuf, ConfigError> {
    let expanded = match home {
        Some(home) => expand_home(value, home),
        None if value == "~" || value.starts_with("~/") || value.starts_with("~\\") => {
            return Err(ConfigError::new(format!(
                "config: {value} needs a home directory to expand ~"
            )))
        }
        None => PathBuf::from(value),
    };
    Ok(if expanded.is_absolute() {
        expanded
    } else {
        base_dir.join(expanded)
    })
}

fn resolve(
    raw: &Value,
    base_dir: &Path,
    home: Option<&Path>,
    config_path: Option<PathBuf>,
) -> Result<Config, ConfigError> {
    let enabled = require_bool(raw.get("enabled"), "enabled")?;

    let ntfy = raw.get("ntfy");
    let server = require_string(field(ntfy, "server"), "ntfy.server")?;
    validate_server(&server)?;
    let token_file = require_string(field(ntfy, "tokenFile"), "ntfy.tokenFile")?;
    let replay_window_minutes = require_integer(
        field(ntfy, "replayWindowMinutes"),
        "ntfy.replayWindowMinutes",
        1,
        10_080,
    )? as f64;
    let max_message_bytes = require_integer(
        field(ntfy, "maxMessageBytes"),
        "ntfy.maxMessageBytes",
        1,
        1_048_576,
    )? as usize;
    let native = parse_native(ntfy, base_dir, home, &server)?;
    let front = parse_front(raw.get("front"), &server)?;
    if front.is_some() && native.is_none() {
        return Err(ConfigError::new(
            "config: front needs ntfy.native; the front proxies to the relay-owned backend",
        ));
    }

    // An empty list is a running relay with no topics; the control path can
    // remove the last root, so the loader must accept what it writes.
    let roots = match raw.get("projectRoots") {
        Some(Value::Array(items)) => items,
        _ => return Err(ConfigError::new("config: projectRoots must be an array")),
    };
    let mut project_roots = Vec::with_capacity(roots.len());
    for root in roots {
        let root = require_string(Some(root), "projectRoots[]")?;
        project_roots.push(resolve_path(&root, base_dir, home)?);
    }

    let opencode = raw.get("opencode");
    let base_url = match field(opencode, "baseUrl") {
        None | Some(Value::Null) => None,
        value => Some(require_string(value, "opencode.baseUrl")?),
    };
    if let Some(raw) = &base_url {
        crate::net::BaseUrl::parse(raw)
            .map_err(|error| ConfigError::new(format!("config: opencode.baseUrl: {error}")))?;
    }
    let timeout_ms = require_integer(
        field(opencode, "timeoutMs"),
        "opencode.timeoutMs",
        1,
        600_000,
    )? as u64;

    let adapter = raw.get("adapter");
    if !adapter.is_some_and(Value::is_object) {
        return Err(ConfigError::new("config: adapter must be an object"));
    }
    let name = require_string(field(adapter, "name"), "adapter.name")?;
    if name != "opencode" {
        return Err(ConfigError::new("config: adapter.name must be opencode"));
    }
    let agent = match field(adapter, "agent") {
        None | Some(Value::Null) => None,
        value => Some(require_string(value, "adapter.agent")?),
    };
    let model = match field(adapter, "model") {
        None | Some(Value::Null) => None,
        Some(value) if value.is_object() => {
            let provider_id =
                require_string(field(Some(value), "providerID"), "adapter.model.providerID")?;
            let id = require_string(field(Some(value), "id"), "adapter.model.id")?;
            let variant = match field(Some(value), "variant") {
                None | Some(Value::Null) => None,
                value => Some(require_string(value, "adapter.model.variant")?),
            };
            Some(ModelConfig {
                provider_id,
                id,
                variant,
            })
        }
        Some(_) => {
            return Err(ConfigError::new(
                "config: adapter.model must be an object or null",
            ))
        }
    };

    let routing = raw.get("routing");
    let delivery = match field(routing, "delivery").and_then(Value::as_str) {
        Some(value) => Delivery::parse(value)
            .ok_or_else(|| ConfigError::new("config: routing.delivery must be queue or steer"))?,
        None => {
            return Err(ConfigError::new(
                "config: routing.delivery must be queue or steer",
            ))
        }
    };
    let prefer_running = match field(routing, "preferRunning") {
        Some(Value::Bool(value)) => *value,
        _ => {
            return Err(ConfigError::new(
                "config: routing.preferRunning must be a boolean",
            ))
        }
    };

    let files = raw.get("files");
    let inbox_dir = require_string(field(files, "inboxDir"), "files.inboxDir")?;
    if !valid_inbox_dir(&inbox_dir) {
        return Err(ConfigError::new(
            "config: files.inboxDir must be a plain relative path without . or ..",
        ));
    }
    let max_file_bytes = require_integer(
        field(files, "maxFileBytes"),
        "files.maxFileBytes",
        1,
        16_777_216,
    )? as u64;

    let web = parse_web(raw.get("web"), base_dir, home)?;

    let outbound = parse_outbound(raw.get("outbound"))?;

    let logging = raw.get("logging");
    let log_file = require_string(field(logging, "file"), "logging.file")?;
    let heartbeat_minutes = require_integer(
        field(logging, "heartbeatMinutes"),
        "logging.heartbeatMinutes",
        1,
        1_440,
    )? as f64;
    let level_text = field(logging, "level").and_then(Value::as_str);
    let level = level_text.and_then(LogLevel::parse).ok_or_else(|| {
        ConfigError::new("config: logging.level must be debug, info, warn, or error")
    })?;
    let echo = match field(logging, "echo") {
        Some(Value::Bool(value)) => *value,
        _ => return Err(ConfigError::new("config: logging.echo must be a boolean")),
    };

    let state_file = require_string(raw.get("stateFile"), "stateFile")?;

    let mut unknown_keys: Vec<String> = raw
        .as_object()
        .map(|object| {
            object
                .keys()
                .filter(|key| !TOP_LEVEL_KEYS.contains(&key.as_str()))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    for (name, allowed) in [
        ("ntfy", NTFY_KEYS),
        ("web", WEB_KEYS),
        ("opencode", OPENCODE_KEYS),
        ("adapter", ADAPTER_KEYS),
        ("routing", ROUTING_KEYS),
        ("files", FILES_KEYS),
        ("logging", LOGGING_KEYS),
    ] {
        if let Some(object) = raw.get(name).and_then(Value::as_object) {
            collect_unknown_keys(object, allowed, name, &mut unknown_keys);
        }
    }
    if let Some(model) = raw
        .get("adapter")
        .and_then(Value::as_object)
        .and_then(|adapter| adapter.get("model"))
        .and_then(Value::as_object)
    {
        collect_unknown_keys(model, MODEL_KEYS, "adapter.model", &mut unknown_keys);
    }
    unknown_keys.sort();

    Ok(Config {
        enabled,
        ntfy: NtfyConfig {
            server: server.trim_end_matches('/').to_string(),
            token_file: resolve_path(&token_file, base_dir, home)?,
            replay_window_minutes,
            max_message_bytes,
            native,
        },
        front,
        web,
        project_roots,
        opencode: OpencodeConfig {
            base_url,
            timeout_ms,
        },
        adapter: AdapterConfig { name, agent, model },
        routing: RoutingConfig {
            prefer_running,
            delivery,
        },
        files: FilesConfig {
            inbox_dir,
            max_file_bytes,
        },
        outbound,
        logging: LoggingConfig {
            file: resolve_path(&log_file, base_dir, home)?,
            heartbeat_minutes,
            level,
            echo,
        },
        state_file: resolve_path(&state_file, base_dir, home)?,
        config_path,
        unknown_keys,
    })
}

/// `ntfy.native` or none. A relay-owned child needs a loopback HTTP server,
/// because it is the same process on the same host and there is no TLS there.
fn parse_native(
    ntfy: Option<&Value>,
    base_dir: &Path,
    home: Option<&Path>,
    server: &str,
) -> Result<Option<NativeConfig>, ConfigError> {
    let raw = match field(ntfy, "native") {
        None | Some(Value::Null) => return Ok(None),
        Some(value @ Value::Object(_)) => value,
        Some(_) => {
            return Err(ConfigError::new(
                "config: ntfy.native must be an object or null",
            ))
        }
    };
    let url = url::Url::parse(server)
        .map_err(|_| ConfigError::new("config: ntfy.server is not a valid URL"))?;
    if url.scheme() != "http" || !host_is_loopback(&url) {
        return Err(ConfigError::new(
            "config: ntfy.native needs ntfy.server on a loopback http address",
        ));
    }
    reject_unknown_keys(
        raw.as_object().expect("checked object"),
        &["binary", "dataDir", "idleMinutes"],
        "ntfy.native",
    )?;
    let default_binary = if cfg!(windows) {
        "native/ntfy.exe"
    } else {
        "native/ntfy"
    };
    let binary = match field(Some(raw), "binary") {
        None => default_binary.to_string(),
        value => require_string(value, "ntfy.native.binary")?,
    };
    let data_dir = match field(Some(raw), "dataDir") {
        None => "native/data".to_string(),
        value => require_string(value, "ntfy.native.dataDir")?,
    };
    let idle_minutes = match field(Some(raw), "idleMinutes") {
        None => 35,
        value => require_integer(value, "ntfy.native.idleMinutes", 0, 1_440)? as u32,
    };
    Ok(Some(NativeConfig {
        binary: resolve_path(&binary, base_dir, home)?,
        data_dir: resolve_path(&data_dir, base_dir, home)?,
        idle_minutes,
    }))
}

/// `front` or none. The front stays on loopback; the edge owns the interface
/// address. Validation rejects a non-loopback address, a bad address and a
/// port collision with ntfy itself.
fn parse_front(value: Option<&Value>, server: &str) -> Result<Option<FrontConfig>, ConfigError> {
    let raw = match value {
        None | Some(Value::Null) => return Ok(None),
        Some(value @ Value::Object(_)) => value,
        Some(_) => return Err(ConfigError::new("config: front must be an object or null")),
    };
    reject_unknown_keys(
        raw.as_object().expect("checked object"),
        &["listen", "wakeTimeoutMs"],
        "front",
    )?;
    let listen = require_string(raw.get("listen"), "front.listen")?;
    let address: std::net::SocketAddr = listen.parse().map_err(|_| {
        ConfigError::new("config: front.listen must be an address such as [::1]:8810")
    })?;
    if !address.ip().is_loopback() {
        return Err(ConfigError::new(
            "config: front.listen must be a loopback address",
        ));
    }
    let upstream = url::Url::parse(server)
        .map_err(|_| ConfigError::new("config: ntfy.server is not a valid URL"))?;
    if upstream
        .port_or_known_default()
        .is_some_and(|port| port == address.port())
    {
        return Err(ConfigError::new(
            "config: front.listen and ntfy.server share a port",
        ));
    }
    let wake_timeout_ms = match raw.get("wakeTimeoutMs") {
        None => 20_000,
        value => require_integer(value, "front.wakeTimeoutMs", 1_000, 120_000)? as u64,
    };
    Ok(Some(FrontConfig {
        listen,
        wake_timeout_ms,
    }))
}

/// `web` or none. The section is optional and absent means off. Wrong JSON
/// types for its fields are config errors like the other sections; the URL
/// form and the token-file presence are not loader rules, because an
/// enabled section with a bad URL or no token file refuses web calls as
/// unavailable without rejecting relay startup (spec 16 section 6).
fn parse_web(
    value: Option<&Value>,
    base_dir: &Path,
    home: Option<&Path>,
) -> Result<Option<WebConfig>, ConfigError> {
    let raw = match value {
        None | Some(Value::Null) => return Ok(None),
        Some(value @ Value::Object(_)) => value,
        Some(_) => return Err(ConfigError::new("config: web must be an object or null")),
    };
    let enabled = match raw.get("enabled") {
        None => false,
        Some(Value::Bool(enabled)) => *enabled,
        Some(_) => return Err(ConfigError::new("config: web.enabled must be a boolean")),
    };
    let timeout_ms = match raw.get("timeoutMs") {
        None => DEFAULT_WEB_TIMEOUT_MS,
        value => require_integer(value, "web.timeoutMs", 1, 3_600_000)? as u64,
    };
    let gatehouse_url = match raw.get("gatehouseUrl") {
        None | Some(Value::Null) => None,
        Some(Value::String(url)) => Some(url.trim().to_string()),
        Some(_) => {
            return Err(ConfigError::new(
                "config: web.gatehouseUrl must be a string",
            ))
        }
    };
    let token_file = match raw.get("tokenFile") {
        None | Some(Value::Null) => None,
        Some(Value::String(path)) if path.trim().is_empty() => None,
        Some(Value::String(path)) => Some(resolve_path(path.trim(), base_dir, home)?),
        Some(_) => return Err(ConfigError::new("config: web.tokenFile must be a string")),
    };
    let defence_profile = match raw.get("defenceProfile") {
        None | Some(Value::Null) => WebDefenceProfile::Standard,
        Some(Value::String(value)) => WebDefenceProfile::parse(value.trim()).ok_or_else(|| {
            ConfigError::new("config: web.defenceProfile must be cheap, standard or max")
        })?,
        Some(_) => {
            return Err(ConfigError::new(
                "config: web.defenceProfile must be a string",
            ))
        }
    };
    Ok(Some(WebConfig {
        enabled,
        gatehouse_url,
        token_file,
        defence_profile,
        timeout_ms,
    }))
}

fn require_bool(value: Option<&Value>, name: &str) -> Result<bool, ConfigError> {
    match value {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(ConfigError::new(format!(
            "config: {name} must be a boolean"
        ))),
    }
}

fn require_integer(
    value: Option<&Value>,
    name: &str,
    min: i64,
    max: i64,
) -> Result<i64, ConfigError> {
    match value.and_then(Value::as_i64) {
        Some(value) if (min..=max).contains(&value) => Ok(value),
        _ => Err(ConfigError::new(format!(
            "config: {name} must be an integer between {min} and {max}"
        ))),
    }
}

fn require_object<'a>(
    value: Option<&'a Value>,
    name: &str,
) -> Result<&'a serde_json::Map<String, Value>, ConfigError> {
    value
        .and_then(Value::as_object)
        .ok_or_else(|| ConfigError::new(format!("config: {name} must be an object")))
}

fn collect_unknown_keys(
    object: &serde_json::Map<String, Value>,
    allowed: &[&str],
    prefix: &str,
    out: &mut Vec<String>,
) {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            out.push(format!("{prefix}.{key}"));
        }
    }
}

fn reject_unknown_keys(
    object: &serde_json::Map<String, Value>,
    allowed: &[&str],
    name: &str,
) -> Result<(), ConfigError> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(ConfigError::new(format!(
                "config: {name}.{key} is not a supported property"
            )));
        }
    }
    Ok(())
}

fn parse_outbound(raw: Option<&Value>) -> Result<OutboundConfig, ConfigError> {
    let raw = raw
        .filter(|value| value.is_object())
        .ok_or_else(|| ConfigError::new("config: outbound must be an object"))?;
    let enabled = require_bool(raw.get("enabled"), "outbound.enabled")?;

    let events = require_object(raw.get("events"), "outbound.events")?;
    reject_unknown_keys(
        events,
        &[
            "session.idle",
            "session.error",
            "permission.asked",
            "question.asked",
        ],
        "outbound.events",
    )?;
    let events = OutboundEvents {
        session_idle: require_bool(events.get("session.idle"), "outbound.events.session.idle")?,
        session_error: require_bool(events.get("session.error"), "outbound.events.session.error")?,
        permission_asked: require_bool(
            events.get("permission.asked"),
            "outbound.events.permission.asked",
        )?,
        question_asked: require_bool(
            events.get("question.asked"),
            "outbound.events.question.asked",
        )?,
    };

    let suppress = require_object(raw.get("suppressSubagents"), "outbound.suppressSubagents")?;
    reject_unknown_keys(
        suppress,
        &["session.idle", "session.error"],
        "outbound.suppressSubagents",
    )?;
    let suppress_subagents = SuppressSubagents {
        session_idle: require_bool(
            suppress.get("session.idle"),
            "outbound.suppressSubagents.session.idle",
        )?,
        session_error: require_bool(
            suppress.get("session.error"),
            "outbound.suppressSubagents.session.error",
        )?,
    };

    let permission_delay_ms = require_integer(
        raw.get("permissionNotificationDelayMs"),
        "outbound.permissionNotificationDelayMs",
        0,
        300_000,
    )? as u64;

    let turn_text = require_object(raw.get("turnText"), "outbound.turnText")?;
    reject_unknown_keys(
        turn_text,
        &["inlineMaxBytes", "attachmentPrefix"],
        "outbound.turnText",
    )?;
    let inline_max_bytes = require_integer(
        turn_text.get("inlineMaxBytes"),
        "outbound.turnText.inlineMaxBytes",
        1,
        4096,
    )? as usize;
    let attachment_prefix = turn_text
        .get("attachmentPrefix")
        .and_then(Value::as_str)
        .filter(|value| valid_attachment_prefix(value))
        .ok_or_else(|| {
            ConfigError::new(
                "config: outbound.turnText.attachmentPrefix must be 1-32 characters from A-Z a-z 0-9 . _ - and start alphanumeric",
            )
        })?
        .to_string();

    let auto_attach = require_object(raw.get("autoAttach"), "outbound.autoAttach")?;
    let auto_enabled = require_bool(auto_attach.get("enabled"), "outbound.autoAttach.enabled")?;
    let raw_extensions = auto_attach
        .get("extensions")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ConfigError::new("config: outbound.autoAttach.extensions must be an array")
        })?;
    let mut extensions = Vec::with_capacity(raw_extensions.len());
    for extension in raw_extensions {
        let value = extension.as_str().filter(|value| valid_extension(value));
        let Some(value) = value else {
            return Err(ConfigError::new(
                "config: outbound.autoAttach.extensions must contain 1-16 character alphanumeric extensions",
            ));
        };
        extensions.push(value.to_ascii_lowercase());
    }
    let max_files = require_integer(
        auto_attach.get("maxFiles"),
        "outbound.autoAttach.maxFiles",
        1,
        16,
    )? as usize;
    let max_file_bytes = require_integer(
        auto_attach.get("maxFileBytes"),
        "outbound.autoAttach.maxFileBytes",
        1,
        20_971_520,
    )? as u64;
    let max_total_bytes = require_integer(
        auto_attach.get("maxTotalBytes"),
        "outbound.autoAttach.maxTotalBytes",
        max_file_bytes as i64,
        41_943_040,
    )? as u64;

    Ok(OutboundConfig {
        enabled,
        events,
        suppress_subagents,
        permission_delay_ms,
        turn_text: TurnTextConfig {
            inline_max_bytes,
            attachment_prefix,
        },
        auto_attach: AutoAttachConfig {
            enabled: auto_enabled,
            extensions,
            max_files,
            max_file_bytes,
            max_total_bytes,
        },
    })
}

fn valid_attachment_prefix(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 || !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    bytes
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn valid_extension(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty() && bytes.len() <= 16 && bytes.iter().all(u8::is_ascii_alphanumeric)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("temp")
            .join("core-config-tests")
    }

    fn home() -> PathBuf {
        root().join("home")
    }

    fn base() -> PathBuf {
        root().join("cfg-dir")
    }

    fn minimal() -> Value {
        json!({
            "ntfy": { "server": "https://ntfy.test" },
            "projectRoots": ["projects"],
        })
    }

    #[test]
    fn partial_config_merges_defaults_and_resolves_paths() {
        let config = load_config_from_text(
            &json!({
                "ntfy": {
                    "server": "https://ntfy.test/",
                    "tokenFile": "~/alt-config/token.txt"
                },
                "projectRoots": ["projects"],
                "logging": { "file": "~/alt-state/relay.log" },
                "stateFile": "~/alt-state/state.json"
            })
            .to_string(),
            Some(&base().join("ntfy-relay.json")),
            &home(),
        )
        .unwrap();

        assert_eq!(config.ntfy.server, "https://ntfy.test");
        assert_eq!(config.ntfy.token_file, home().join("alt-config/token.txt"));
        assert_eq!(config.project_roots[0], base().join("projects"));
        assert_eq!(config.logging.file, home().join("alt-state/relay.log"));
        assert_eq!(config.state_file, home().join("alt-state/state.json"));
        assert_eq!(config.config_path, Some(base().join("ntfy-relay.json")));
    }

    #[test]
    fn defaults_keep_the_node_caps() {
        let config = load_config_from_text(&minimal().to_string(), None, &home()).unwrap();
        assert!(config.enabled);
        assert_eq!(config.ntfy.replay_window_minutes, 60.0);
        assert_eq!(config.ntfy.max_message_bytes, 16_384);
        assert_eq!(config.files.inbox_dir, ".ntfy-inbox");
        assert_eq!(config.files.max_file_bytes, 15 * 1024 * 1024);
        assert_eq!(config.routing.delivery, Delivery::Queue);
        assert!(config.routing.prefer_running);
        assert_eq!(config.logging.level, LogLevel::Info);
        assert!(!config.logging.echo);
        assert_eq!(config.opencode.timeout_ms, 30_000);
        assert_eq!(config.adapter.name, "opencode");
    }

    #[test]
    fn defaults_live_in_the_install_root() {
        let config = load_config_from_text(
            &minimal().to_string(),
            Some(&base().join("ntfy-relay.json")),
            &home(),
        )
        .unwrap();
        assert_eq!(config.ntfy.token_file, base().join("ntfy-token.txt"));
        assert_eq!(config.logging.file, base().join("ntfy-relay.log"));
        assert_eq!(config.state_file, base().join("ntfy-relay-state.json"));
        assert_eq!(default_config_path(&base()), base().join("ntfy-relay.json"));
    }

    #[test]
    fn invalid_documents_are_rejected() {
        let error = load_config_from_text("{", None, &home()).unwrap_err();
        assert!(error.message().contains("invalid JSON"), "{error}");

        let mut empty_roots = minimal();
        empty_roots["projectRoots"] = json!("projects");
        let error = load_config_from_text(&empty_roots.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("projectRoots"), "{error}");

        let mut escape = minimal();
        escape["files"] = json!({ "inboxDir": "../escape" });
        let error = load_config_from_text(&escape.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("inboxDir"), "{error}");

        let mut delivery = minimal();
        delivery["routing"] = json!({ "delivery": "later" });
        let error = load_config_from_text(&delivery.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("delivery"), "{error}");

        let mut scheme = minimal();
        scheme["ntfy"]["server"] = json!("ntfy.test");
        let error = load_config_from_text(&scheme.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("http://"), "{error}");

        let mut wrong_adapter = minimal();
        wrong_adapter["adapter"] = json!({ "name": "pi" });
        let error = load_config_from_text(&wrong_adapter.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("adapter.name"), "{error}");
    }

    #[test]
    fn unknown_top_level_keys_are_reported_once_and_do_not_block() {
        let mut raw = minimal();
        raw["ntfyServe"] = json!({ "server": "https://elsewhere" });
        raw["stateFil"] = json!("typo");
        let config = load_config_from_text(
            &raw.to_string(),
            Some(&base().join("ntfy-relay.json")),
            &home(),
        )
        .unwrap();
        assert_eq!(config.unknown_keys, vec!["ntfyServe", "stateFil"]);
        // The known value still wins over the unknown look-alike.
        assert_eq!(config.ntfy.server, "https://ntfy.test");
        assert_eq!(config.state_file, base().join(DEFAULT_STATE_FILE));

        let plain = load_config_from_text(&minimal().to_string(), None, &home()).unwrap();
        assert!(plain.unknown_keys.is_empty());
    }

    #[test]
    fn nested_unknown_keys_are_reported_and_do_not_block() {
        let mut raw = minimal();
        raw["ntfy"]["tokenfile"] = json!("typo");
        raw["opencode"] = json!({ "timeoutMS": 30_000 });
        raw["adapter"] = json!({
            "name": "opencode",
            "mode": "subagent",
            "model": { "providerID": "p", "id": "m", "temperature": 0.2 }
        });
        raw["routing"] = json!({ "preferrunning": true });
        raw["files"] = json!({ "inboxdir": ".inbox" });
        raw["logging"] = json!({ "heartbeatminutes": 5 });
        let config = load_config_from_text(&raw.to_string(), None, &home()).unwrap();
        assert_eq!(
            config.unknown_keys,
            vec![
                "adapter.mode",
                "adapter.model.temperature",
                "files.inboxdir",
                "logging.heartbeatminutes",
                "ntfy.tokenfile",
                "opencode.timeoutMS",
                "routing.preferrunning",
            ]
        );
    }

    #[test]
    fn server_url_rules_match_the_wire_layer() {
        for bad in [
            "https://ntfy.example/?x=1",
            "https://ntfy.example/#f",
            "https://user:pw@ntfy.example",
            "https://user@ntfy.example",
            "https://ntfy .example",
            "\u{feff}https://ntfy.example",
        ] {
            let mut raw = minimal();
            raw["ntfy"]["server"] = json!(bad);
            let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
            assert!(error.message().contains("ntfy.server"), "{bad:?}: {error}");
        }
        for good in [
            "https://ntfy.example",
            "https://ntfy.example/base",
            "http://127.0.0.1:8811",
            "http://[::1]:8811",
        ] {
            let mut raw = minimal();
            raw["ntfy"]["server"] = json!(good);
            assert!(
                load_config_from_text(&raw.to_string(), None, &home()).is_ok(),
                "{good}"
            );
        }
    }

    #[test]
    fn absolute_paths_load_without_a_home_directory() {
        let prefix = if cfg!(windows) { "C:" } else { "" };
        let token = format!("{prefix}/abs/token.txt");
        let roots = format!("{prefix}/srv/projects");
        let log = format!("{prefix}/var/log/relay.log");
        let state = format!("{prefix}/var/lib/relay-state.json");
        let raw = json!({
            "ntfy": { "server": "https://ntfy.test", "tokenFile": &token },
            "projectRoots": [&roots],
            "logging": { "file": &log },
            "stateFile": &state
        });
        let config = load_config_with_home(
            &raw.to_string(),
            Some(&base().join("ntfy-relay.json")),
            None,
        )
        .unwrap();
        assert_eq!(config.ntfy.token_file, PathBuf::from(token.as_str()));
        assert_eq!(config.project_roots, vec![PathBuf::from(roots.as_str())]);
        assert_eq!(config.logging.file, PathBuf::from(log.as_str()));
        assert_eq!(config.state_file, PathBuf::from(state.as_str()));

        let mut tilde = minimal();
        tilde["stateFile"] = json!("~/state.json");
        let error = load_config_with_home(&tilde.to_string(), None, None).unwrap_err();
        assert!(error.message().contains("home directory"), "{error}");
    }

    #[test]
    fn home_expansion_leaves_absolute_paths_alone() {
        let home = home();
        assert_eq!(expand_home("~", &home), home);
        assert_eq!(expand_home("~/x/y", &home), home.join("x/y"));
        assert_eq!(expand_home("~\\x", &home), home.join("x"));
        assert_eq!(
            expand_home("/already/abs", &home),
            PathBuf::from("/already/abs")
        );
        assert_eq!(expand_home("relative", &home), PathBuf::from("relative"));
    }

    #[test]
    fn adapter_agent_and_model_are_optional() {
        let mut raw = minimal();
        raw["adapter"] = json!({ "name": "opencode", "agent": null, "model": null });
        let config = load_config_from_text(&raw.to_string(), None, &home()).unwrap();
        assert_eq!(config.adapter.agent, None);
        assert_eq!(config.adapter.model, None);

        raw["adapter"] = json!({
            "name": "opencode",
            "agent": "build",
            "model": { "providerID": "p", "id": "m", "variant": "max" }
        });
        let config = load_config_from_text(&raw.to_string(), None, &home()).unwrap();
        assert_eq!(config.adapter.agent.as_deref(), Some("build"));
        assert_eq!(
            config.adapter.model,
            Some(ModelConfig {
                provider_id: "p".to_string(),
                id: "m".to_string(),
                variant: Some("max".to_string()),
            })
        );
    }

    #[test]
    fn outbound_defaults_match_the_plugin_and_stay_disabled() {
        let config = load_config_from_text(&minimal().to_string(), None, &home()).unwrap();
        let outbound = &config.outbound;
        assert!(!outbound.enabled);
        assert!(outbound.events.session_idle);
        assert!(outbound.events.session_error);
        assert!(outbound.events.permission_asked);
        assert!(outbound.events.question_asked);
        assert!(outbound.suppress_subagents.session_idle);
        assert!(outbound.suppress_subagents.session_error);
        assert_eq!(outbound.permission_delay_ms, 15_000);
        assert_eq!(outbound.turn_text.inline_max_bytes, 3400);
        assert_eq!(outbound.turn_text.attachment_prefix, "turn");
        assert!(outbound.auto_attach.enabled);
        assert_eq!(outbound.auto_attach.max_files, 8);
        assert_eq!(outbound.auto_attach.max_file_bytes, 10_485_760);
        assert_eq!(outbound.auto_attach.max_total_bytes, 31_457_280);
        assert!(outbound.auto_attach.extensions.contains(&"png".to_string()));
        assert!(outbound.auto_attach.extensions.contains(&"gz".to_string()));
    }

    #[test]
    fn outbound_values_are_validated() {
        let mut raw = minimal();
        raw["outbound"] = json!({
            "enabled": true,
            "events": { "session.idle": false },
            "permissionNotificationDelayMs": 0,
            "turnText": { "inlineMaxBytes": 100, "attachmentPrefix": "turn-1" },
            "autoAttach": {
                "enabled": false,
                "extensions": ["MD", "png"],
                "maxFiles": 2,
                "maxFileBytes": 1000,
                "maxTotalBytes": 2000
            }
        });
        let config = load_config_from_text(&raw.to_string(), None, &home()).unwrap();
        assert!(config.outbound.enabled);
        assert!(!config.outbound.events.session_idle);
        assert!(config.outbound.events.session_error);
        assert_eq!(config.outbound.permission_delay_ms, 0);
        assert_eq!(config.outbound.turn_text.inline_max_bytes, 100);
        assert_eq!(config.outbound.turn_text.attachment_prefix, "turn-1");
        assert!(!config.outbound.auto_attach.enabled);
        assert_eq!(config.outbound.auto_attach.extensions, vec!["md", "png"]);
        assert_eq!(config.outbound.auto_attach.max_files, 2);

        let mut bad_delay = minimal();
        bad_delay["outbound"] = json!({ "permissionNotificationDelayMs": 300001 });
        let error = load_config_from_text(&bad_delay.to_string(), None, &home()).unwrap_err();
        assert!(
            error.message().contains("permissionNotificationDelayMs"),
            "{error}"
        );

        let mut bad_prefix = minimal();
        bad_prefix["outbound"] = json!({ "turnText": { "attachmentPrefix": "-turn" } });
        let error = load_config_from_text(&bad_prefix.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("attachmentPrefix"), "{error}");

        let mut bad_total = minimal();
        bad_total["outbound"] =
            json!({ "autoAttach": { "maxFileBytes": 2000, "maxTotalBytes": 1000 } });
        let error = load_config_from_text(&bad_total.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("maxTotalBytes"), "{error}");

        let mut bad_event = minimal();
        bad_event["outbound"] = json!({ "events": { "session.turn": true } });
        let error = load_config_from_text(&bad_event.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("session.turn"), "{error}");
    }

    #[test]
    fn web_section_is_absent_by_default_and_parses_when_present() {
        let plain = load_config_from_text(&minimal().to_string(), None, &home()).unwrap();
        assert_eq!(plain.web, None);

        let mut raw = minimal();
        raw["web"] = json!({
            "enabled": true,
            "gatehouseUrl": "http://gatehouse.test/mcp",
            "tokenFile": "gatehouse.token",
            "timeoutMs": 45000,
        });
        let config = load_config_from_text(
            &raw.to_string(),
            Some(&base().join("ntfy-relay.json")),
            &home(),
        )
        .unwrap();
        assert_eq!(
            config.web,
            Some(WebConfig {
                enabled: true,
                gatehouse_url: Some("http://gatehouse.test/mcp".to_string()),
                token_file: Some(base().join("gatehouse.token")),
                defence_profile: WebDefenceProfile::Standard,
                timeout_ms: 45_000,
            })
        );
        assert!(config.unknown_keys.is_empty());

        let mut raw = minimal();
        raw["web"] = json!({ "gatehouseUrl": "https://gatehouse.test/mcp" });
        let config = load_config_from_text(&raw.to_string(), None, &home()).unwrap();
        let web = config.web.expect("web section");
        assert!(!web.enabled);
        assert_eq!(web.timeout_ms, DEFAULT_WEB_TIMEOUT_MS);
        assert_eq!(web.token_file, None);
        assert_eq!(web.defence_profile, WebDefenceProfile::Standard);
    }

    #[test]
    fn web_defence_profile_values_parse_and_default() {
        for (value, expected) in [
            ("cheap", WebDefenceProfile::Cheap),
            ("standard", WebDefenceProfile::Standard),
            ("max", WebDefenceProfile::Max),
        ] {
            let mut raw = minimal();
            raw["web"] = json!({ "defenceProfile": value });
            let config = load_config_from_text(&raw.to_string(), None, &home()).unwrap();
            assert_eq!(
                config.web.expect("web section").defence_profile,
                expected,
                "{value}"
            );
            assert_eq!(expected.as_str(), value);
        }
        assert_eq!(WebDefenceProfile::default(), WebDefenceProfile::Standard);
    }

    #[test]
    fn web_values_are_not_validated_while_disabled_but_unknown_keys_are_reported() {
        let mut raw = minimal();
        raw["web"] = json!({
            "enabled": false,
            "gatehouseUrl": "not a url at all",
            "tokenFile": "",
            "defenceProfile": "max",
            "bogus": 1,
        });
        let config = load_config_from_text(&raw.to_string(), None, &home()).unwrap();
        let web = config.web.expect("web section");
        assert!(!web.enabled);
        assert_eq!(web.gatehouse_url.as_deref(), Some("not a url at all"));
        assert_eq!(web.token_file, None);
        assert_eq!(web.defence_profile, WebDefenceProfile::Max);
        assert_eq!(config.unknown_keys, vec!["web.bogus"]);
        assert!(!config
            .unknown_keys
            .iter()
            .any(|key| key == "web.defenceProfile"));
    }

    #[test]
    fn web_bad_types_are_config_errors() {
        let mut raw = minimal();
        raw["web"] = json!({ "enabled": "yes" });
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("web.enabled"), "{error}");

        let mut raw = minimal();
        raw["web"] = json!("on");
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("config: web must"), "{error}");

        let mut raw = minimal();
        raw["web"] = json!({ "enabled": true, "timeoutMs": 0 });
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("web.timeoutMs"), "{error}");

        let mut raw = minimal();
        raw["web"] = json!({ "enabled": true, "gatehouseUrl": 12 });
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("web.gatehouseUrl"), "{error}");

        let mut raw = minimal();
        raw["web"] = json!({ "enabled": true, "defenceProfile": "turbo" });
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("web.defenceProfile"), "{error}");

        let mut raw = minimal();
        raw["web"] = json!({ "enabled": true, "defenceProfile": 3 });
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("web.defenceProfile"), "{error}");
    }

    #[test]
    fn bom_and_open_code_command_are_accepted() {
        let mut raw = minimal();
        raw["opencode"] = json!({
            "command": ["opencode"],
            "baseUrl": "http://127.0.0.1:4096",
            "timeoutMs": 30000
        });
        let text = format!("\u{feff}{}", raw);
        let config = load_config_from_text(&text, None, &home()).unwrap();
        assert_eq!(
            config.opencode.base_url.as_deref(),
            Some("http://127.0.0.1:4096")
        );
    }

    #[test]
    fn opencode_base_url_follows_the_transport_rule() {
        let mut raw = minimal();
        raw["opencode"] = json!({ "baseUrl": "http://192.168.1.20:4096" });
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("config: opencode.baseUrl: base URL must use HTTPS"),
            "{error}"
        );

        raw["opencode"] = json!({ "baseUrl": "https://oc.example" });
        let config = load_config_from_text(&raw.to_string(), None, &home()).unwrap();
        assert_eq!(
            config.opencode.base_url.as_deref(),
            Some("https://oc.example")
        );

        raw["opencode"] = json!({ "baseUrl": "http://127.0.0.1:4096/api" });
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(
            error.to_string().contains("must not carry a path"),
            "{error}"
        );
    }

    #[test]
    fn plain_http_is_accepted_only_on_loopback() {
        for server in [
            "http://127.0.0.1:8810",
            "http://localhost:8810",
            "http://[::1]:8810",
            "https://ntfy.example",
        ] {
            let mut raw = minimal();
            raw["ntfy"]["server"] = json!(server);
            assert!(
                load_config_from_text(&raw.to_string(), None, &home()).is_ok(),
                "{server}"
            );
        }
        for server in ["http://ntfy.example", "http://203.0.113.10:8810"] {
            let mut raw = minimal();
            raw["ntfy"]["server"] = json!(server);
            let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
            assert!(error.message().contains("https"), "{server}: {error}");
        }
    }

    #[test]
    fn booleans_are_strict_including_enabled() {
        for value in [json!("false"), json!(0), json!(null)] {
            let mut raw = minimal();
            raw["enabled"] = value;
            let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
            assert!(error.message().contains("enabled"), "{error}");
        }
        let mut raw = minimal();
        raw["enabled"] = json!(false);
        let config = load_config_from_text(&raw.to_string(), None, &home()).unwrap();
        assert!(!config.enabled);
    }

    #[test]
    fn numeric_limits_are_integers_within_bounds() {
        for value in [json!(0.5), json!(0), json!(1e300), json!("60")] {
            let mut raw = minimal();
            raw["ntfy"]["maxMessageBytes"] = value;
            let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
            assert!(error.message().contains("maxMessageBytes"), "{error}");
        }
        for value in [json!(0.5), json!(0), json!(1e300)] {
            let mut raw = minimal();
            raw["ntfy"]["replayWindowMinutes"] = value;
            let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
            assert!(error.message().contains("replayWindowMinutes"), "{error}");
        }
        let mut raw = minimal();
        raw["logging"]["heartbeatMinutes"] = json!(1e300);
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("heartbeatMinutes"), "{error}");
    }

    #[test]
    fn inbox_dir_must_be_a_plain_relative_path() {
        for value in ["C:foo", "/abs", "..", "../escape", "a/../../b", ".", ""] {
            let mut raw = minimal();
            raw["files"] = json!({ "inboxDir": value });
            let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
            assert!(error.message().contains("inboxDir"), "{value}: {error}");
        }
        let mut raw = minimal();
        raw["files"] = json!({ "inboxDir": "inbox/files" });
        let config = load_config_from_text(&raw.to_string(), None, &home()).unwrap();
        assert_eq!(config.files.inbox_dir, "inbox/files");
    }

    #[test]
    fn native_and_front_are_absent_by_default() {
        let config = load_config_from_text(&minimal().to_string(), None, &home()).unwrap();
        assert!(config.ntfy.native.is_none());
        assert!(config.front.is_none());
    }

    #[test]
    fn native_fills_the_default_binary_and_data_folder() {
        let mut raw = minimal();
        raw["ntfy"]["server"] = json!("http://127.0.0.1:8811");
        raw["ntfy"]["native"] = json!({});
        let config = load_config_from_text(
            &raw.to_string(),
            Some(&base().join("ntfy-relay.json")),
            &home(),
        )
        .unwrap();
        let native = config.ntfy.native.expect("native");
        let expected = if cfg!(windows) {
            base().join("native/ntfy.exe")
        } else {
            base().join("native/ntfy")
        };
        assert_eq!(native.binary, expected);
        assert_eq!(native.data_dir, base().join("native/data"));
        assert_eq!(native.idle_minutes, 35);
    }

    #[test]
    fn native_paths_resolve_against_the_config_folder() {
        let mut raw = minimal();
        raw["ntfy"]["server"] = json!("http://127.0.0.1:8811");
        raw["ntfy"]["native"] = json!({
            "binary": "~/ntfy/ntfy",
            "dataDir": "data/ntfy",
            "idleMinutes": 0
        });
        let config = load_config_from_text(
            &raw.to_string(),
            Some(&base().join("ntfy-relay.json")),
            &home(),
        )
        .unwrap();
        let native = config.ntfy.native.unwrap();
        assert_eq!(native.binary, home().join("ntfy/ntfy"));
        assert_eq!(native.data_dir, base().join("data/ntfy"));
        assert_eq!(native.idle_minutes, 0);
    }

    #[test]
    fn native_needs_a_loopback_http_server() {
        let mut raw = minimal();
        raw["ntfy"]["server"] = json!("https://ntfy.test");
        raw["ntfy"]["native"] = json!({});
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("loopback http"), "{error}");

        // Plain HTTP off loopback is refused by the transport rule first.
        let mut raw = minimal();
        raw["ntfy"]["server"] = json!("http://203.0.113.10:8811");
        raw["ntfy"]["native"] = json!({});
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("https"), "{error}");
    }

    #[test]
    fn native_and_front_values_are_bounded() {
        let mut raw = minimal();
        raw["ntfy"]["server"] = json!("http://127.0.0.1:8811");
        raw["ntfy"]["native"] = json!({ "idleMinutes": 1441 });
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("idleMinutes"), "{error}");

        let mut raw = minimal();
        raw["front"] = json!({ "listen": "[::1]:8810", "wakeTimeoutMs": 999 });
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("wakeTimeoutMs"), "{error}");
    }

    #[test]
    fn front_needs_a_native_backend() {
        let mut raw = minimal();
        raw["front"] = json!({ "listen": "127.0.0.1:8810" });
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("ntfy.native"), "{error}");
    }

    #[test]
    fn front_needs_a_parseable_address_that_is_not_the_upstream_port() {
        let mut raw = minimal();
        raw["ntfy"]["server"] = json!("http://127.0.0.1:8811");
        raw["ntfy"]["native"] = json!({});
        raw["front"] = json!({ "listen": "[::1]:8810" });
        let config = load_config_from_text(&raw.to_string(), None, &home()).unwrap();
        let front = config.front.unwrap();
        assert_eq!(front.listen, "[::1]:8810");
        assert_eq!(front.wake_timeout_ms, 20_000);

        raw["front"] = json!({ "listen": "127.0.0.1:8811" });
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("share a port"), "{error}");

        raw["front"] = json!({ "listen": "8810" });
        let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
        assert!(error.message().contains("[::1]:8810"), "{error}");
    }

    #[test]
    fn front_listen_must_be_loopback() {
        for listen in ["0.0.0.0:8810", "[::]:8810", "192.0.2.10:8810"] {
            let mut raw = minimal();
            raw["ntfy"]["server"] = json!("http://127.0.0.1:8811");
            raw["ntfy"]["native"] = json!({});
            raw["front"] = json!({ "listen": listen });
            let error = load_config_from_text(&raw.to_string(), None, &home()).unwrap_err();
            assert!(error.message().contains("loopback"), "{listen}: {error}");
        }

        for listen in ["127.0.0.1:8810", "[::1]:8810"] {
            let mut raw = minimal();
            raw["ntfy"]["server"] = json!("http://127.0.0.1:8811");
            raw["ntfy"]["native"] = json!({});
            raw["front"] = json!({ "listen": listen });
            assert!(
                load_config_from_text(&raw.to_string(), None, &home()).is_ok(),
                "{listen}"
            );
        }
    }

    #[test]
    fn several_project_roots_are_allowed() {
        let mut raw = minimal();
        raw["projectRoots"] = json!(["one", "two"]);
        let config = load_config_from_text(
            &raw.to_string(),
            Some(&base().join("ntfy-relay.json")),
            &home(),
        )
        .unwrap();
        assert_eq!(
            config.project_roots,
            vec![base().join("one"), base().join("two")]
        );
    }

    #[test]
    fn an_empty_root_list_serves_nothing() {
        let mut raw = minimal();
        raw["projectRoots"] = json!([]);
        let config = load_config_from_text(&raw.to_string(), None, &home()).unwrap();
        assert!(config.project_roots.is_empty());
    }

    #[test]
    fn home_dir_reads_home_on_unix_even_with_userprofile() {
        let result = home_dir_from(|name| match name {
            "USERPROFILE" => Some(std::ffi::OsString::from("/foreign")),
            "HOME" => Some(std::ffi::OsString::from("/home/real")),
            _ => None,
        });
        #[cfg(unix)]
        assert_eq!(result, Some(PathBuf::from("/home/real")));
        #[cfg(windows)]
        assert_eq!(result, Some(PathBuf::from("/foreign")));
    }
}
