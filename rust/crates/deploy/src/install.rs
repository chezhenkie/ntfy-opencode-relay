//! `ntfy-deploy install|remove`: place the four executables and the bundled
//! ntfy binary, write the config defaults that are missing, register the
//! startup entry, and undo all of it without touching the token or the state.
//!
//! The installer normalizes the host, not the product: it starts and stops the
//! relay through the installed binaries and never writes `ntfy-deploy.json`.

use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use ntfy_relay_native::fetch::{self, Outcome, Store};
use ntfy_relay_native::pin::{self, Asset};
use ntfy_relay_native::server_config::Settings;

use crate::config::ConfigError;
use crate::deploy::DeployError;
use crate::platform::Platform;
use crate::runner::CommandRunner;

pub const STARTUP_TASK: &str = "ntfy-relay-startup";
/// The five-minute watchdog task and units written before 0.7.4. An upgrade
/// removes them when they name this root; a root that does not own them is kept.
pub const LEGACY_WATCHDOG_TASK: &str = "ntfy-relay-watchdog";
const LEGACY_WATCHDOG_SERVICE: &str = "ntfy-relay-watchdog.service";
const LEGACY_WATCHDOG_TIMER: &str = "ntfy-relay-watchdog.timer";
pub const ENV_NAME: &str = "NTFY_RELAY_HOME";
pub const RELAY_CONFIG: &str = "ntfy-relay.json";
pub const AUTH_CONFIG: &str = "ntfy-auth.json";
pub const MANAGED_MARKER: &str = "ntfy-relay-managed.json";

/// The ntfy binary lives under this folder in the root, beside its data and
/// server config. The release carries the upstream archive in the same folder
/// name, next to the four executables.
pub const NATIVE_DIR: &str = "native";
pub const NATIVE_LICENSE: &str = "LICENSE-ntfy";
/// ntfy's data folder, relative to the install root, as the default relay
/// config names it.
pub const NATIVE_DATA_DIR: &str = "native/data";

/// The four executables, without the platform suffix.
pub const BINARIES: [&str; 4] = ["ntfy-relay", "ntfy-deploy", "ntfy-auth", "ntfy-admin"];

/// Highest numbered previous name tried when a running image holds the
/// canonical one. Each number is reused once the file it named is free.
const MAX_PREVIOUS: u32 = 9;

/// The native backend listens here; the relay's own client uses it directly.
const NATIVE_SERVER_PORT: u16 = 8811;
const MANAGED_MARKER_TEXT: &str = "{\"version\":1,\"mode\":\"managed\"}\n";

/// The default relay config names the relay-owned ntfy child and the front.
/// Ports split once: ntfy on the backend port, the front on the published one.
fn relay_config_text(platform: Platform) -> String {
    format!(
        "{{\n  \"ntfy\": {{\n    \"server\": \"http://127.0.0.1:{NATIVE_SERVER_PORT}\",\n    \"native\": {{\n      \"binary\": \"{}\",\n      \"dataDir\": \"{NATIVE_DATA_DIR}\",\n      \"idleMinutes\": 35\n    }}\n  }},\n  \"front\": {{\n    \"listen\": \"{}\"\n  }},\n  \"projectRoots\": [],\n  \"outbound\": {{\n    \"enabled\": true\n  }}\n}}\n",
        native_binary_path(platform),
        front_listen(platform)
    )
}

fn auth_config_text(platform: Platform) -> String {
    format!(
        "{{\n  \"version\": 1,\n  \"native\": {{\n    \"binary\": \"{}\",\n    \"config\": \"{NATIVE_DATA_DIR}/server.yml\"\n  }},\n  \"user\": \"phone\",\n  \"topic\": \"*\",\n  \"permission\": \"rw\",\n  \"tokenLabel\": \"owner\",\n  \"tokenFile\": \"ntfy-token.txt\"\n}}\n",
        native_binary_path(platform)
    )
}

/// The native binary sits under `native/` beside its data and server config.
fn native_binary_path(platform: Platform) -> String {
    format!("{NATIVE_DIR}/{}", binary_name(platform, "ntfy"))
}

/// Windows keeps the IPv6 loopback; Linux binds IPv4 loopback, which a
/// local terminator reaches.
fn front_listen(platform: Platform) -> String {
    let host = match platform {
        Platform::Windows => "[::1]",
        Platform::Linux => "127.0.0.1",
    };
    format!("{host}:{}", crate::mode::DEFAULT_PORT)
}

/// The two deployment shapes of one install root. Standalone keeps the relay
/// autostart; managed removes it and leaves start and stop to the manager, with
/// the marker recording the choice for `ensure`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InstallShape {
    Standalone,
    Managed,
}

/// Directories the installer needs besides the root and its own image.
#[derive(Debug, Clone)]
pub struct InstallPaths {
    pub root: PathBuf,
    pub source: PathBuf,
    /// Linux: the systemd user unit folder.
    pub unit_dir: Option<PathBuf>,
    /// `%LOCALAPPDATA%` on Windows, the user's home on Unix: the folder whose
    /// inherited ACLs the root and its files rely on.
    pub user_base: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport {
    pub lines: Vec<String>,
}

impl InstallReport {
    fn push(&mut self, line: String) {
        self.lines.push(line);
    }
}

pub fn binary_name(platform: Platform, stem: &str) -> String {
    match platform {
        Platform::Windows => format!("{stem}.exe"),
        Platform::Linux => stem.to_string(),
    }
}

/// Default install root: the override, else `%LOCALAPPDATA%\ntfy-relay` on
/// Windows and `~/.local/share/ntfy-relay` on Linux. No home-directory guess
/// beyond that.
pub fn default_root(
    platform: Platform,
    override_value: Option<&std::ffi::OsStr>,
    local_app_data: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    if let Some(value) = override_value.filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(value));
    }
    match platform {
        Platform::Windows => local_app_data
            .filter(|value| !value.is_empty())
            .map(|base| PathBuf::from(base).join("ntfy-relay")),
        Platform::Linux => home.filter(|value| !value.is_empty()).map(|base| {
            PathBuf::from(base)
                .join(".local")
                .join("share")
                .join("ntfy-relay")
        }),
    }
}

/// The per-user folder whose inherited ACLs the root and its files rely on:
/// `%LOCALAPPDATA%` on Windows, `HOME` on Unix.
pub fn per_user_base(platform: Platform) -> Option<PathBuf> {
    let name = match platform {
        Platform::Windows => "LOCALAPPDATA",
        Platform::Linux => "HOME",
    };
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Windows has no owner-only mode, so the token, configs, and runtime file
/// rely on the root's inherited per-user ACLs. A root outside the per-user
/// folder is reported, not tightened; a shared root is the operator's choice.
pub fn acl_warning(platform: Platform, root: &Path, base: Option<&Path>) -> Option<String> {
    let base = base?;
    if is_under(platform, root, base) {
        return None;
    }
    Some(format!(
        "warning: root is outside {}; the token and configs rely on inherited per-user ACLs",
        base.display()
    ))
}

/// Whole-component containment, with the platform's case rule.
fn is_under(platform: Platform, root: &Path, base: &Path) -> bool {
    let parts = |path: &Path| -> Vec<String> {
        path.components()
            .map(|part| {
                let text = part.as_os_str().to_string_lossy().into_owned();
                if platform == Platform::Windows {
                    text.to_lowercase()
                } else {
                    text
                }
            })
            .collect()
    };
    let root = parts(root);
    let base = parts(base);
    root.len() >= base.len() && root[..base.len()] == base[..]
}

/// Standalone install: place the images and missing configs, clear the managed
/// marker, register the relay autostart, then restart the relay.
pub fn install(
    runner: &dyn CommandRunner,
    platform: Platform,
    paths: &InstallPaths,
    dry_run: bool,
) -> Result<InstallReport, DeployError> {
    install_shape(
        runner,
        platform,
        paths,
        InstallShape::Standalone,
        false,
        dry_run,
    )
}

/// Managed install (`--no-autostart`): place the images and missing configs,
/// remove the relay autostart, write the marker, stop a live relay and leave
/// the start to the manager.
pub fn install_managed(
    runner: &dyn CommandRunner,
    platform: Platform,
    paths: &InstallPaths,
    dry_run: bool,
) -> Result<InstallReport, DeployError> {
    install_shape(
        runner,
        platform,
        paths,
        InstallShape::Managed,
        false,
        dry_run,
    )
}

/// `install --migrate-native`: rewrite an existing container root to the
/// native shape, keeping every other key, then run the normal install. A
/// missing config gets the same native default as a fresh install.
pub fn install_migrating(
    runner: &dyn CommandRunner,
    platform: Platform,
    paths: &InstallPaths,
    managed: bool,
    dry_run: bool,
) -> Result<InstallReport, DeployError> {
    let shape = if managed {
        InstallShape::Managed
    } else {
        InstallShape::Standalone
    };
    install_shape(runner, platform, paths, shape, true, dry_run)
}

fn install_shape(
    runner: &dyn CommandRunner,
    platform: Platform,
    paths: &InstallPaths,
    shape: InstallShape,
    migrate: bool,
    dry_run: bool,
) -> Result<InstallReport, DeployError> {
    let mut report = InstallReport { lines: Vec::new() };
    report.push(format!("root: {}", paths.root.display()));
    if let Some(warning) = acl_warning(platform, &paths.root, paths.user_base.as_deref()) {
        report.push(warning);
    }
    report.push(format!("source: {}", paths.source.display()));

    let files = check_release_files(paths, platform)?;
    if !dry_run {
        fs::create_dir_all(&paths.root).map_err(|error| DeployError::Io {
            detail: format!("install: cannot create {}: {error}", paths.root.display()),
        })?;
    }

    for name in &files {
        let target = paths.root.join(name);
        let source = paths.source.join(name);
        if same_bytes(&source, &target).map_err(|error| DeployError::Io {
            detail: format!("install: cannot compare {name}: {error}"),
        })? {
            report.push(format!("install: kept {name}"));
            continue;
        }
        let previous = previous_name(platform, name);
        if dry_run {
            report.push(format!("install: would place {name}"));
            continue;
        }
        let kept = place(&source, &target, &paths.root.join(&previous)).map_err(|error| {
            DeployError::Io {
                detail: format!("install: cannot place {name}: {error}"),
            }
        })?;
        let kept = kept
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or(previous);
        report.push(format!("install: placed {name}, previous {kept}"));
    }

    if migrate {
        migrate_configs(paths, platform, dry_run, &mut report)?;
    } else {
        for (name, text) in [
            (RELAY_CONFIG, relay_config_text(platform)),
            (AUTH_CONFIG, auth_config_text(platform)),
        ] {
            let path = paths.root.join(name);
            if path.exists() {
                report.push(format!("config: kept {name}"));
                continue;
            }
            write_default_config(&path, &text, name, dry_run, &mut report)?;
        }
    }

    install_native(paths, platform, dry_run, &mut report)?;
    write_bootstrap_server_config(paths, migrate, dry_run, &mut report)?;

    let autostart = match shape {
        InstallShape::Standalone => {
            // The marker goes before the entries return, so a crash cannot
            // leave a managed root with a live autostart entry.
            remove_marker(&paths.root, dry_run, &mut report)?;
            if platform == Platform::Windows {
                install_windows(runner, paths, dry_run, &mut report)?;
                true
            } else {
                install_linux(runner, paths, dry_run, &mut report)?
            }
        }
        InstallShape::Managed => {
            if platform == Platform::Windows {
                remove_windows_autostart(runner, paths, dry_run, &mut report)?;
            } else {
                remove_linux(runner, paths, dry_run, &mut report)?;
            }
            write_marker(&paths.root, dry_run, &mut report)?;
            report.push(
                if dry_run {
                    "autostart: would remove"
                } else {
                    "autostart: removed"
                }
                .to_string(),
            );
            false
        }
    };

    if dry_run {
        report.push(
            match shape {
                InstallShape::Standalone => "relay: would restart",
                InstallShape::Managed => "relay: would stop, not start",
            }
            .to_string(),
        );
    } else {
        stop_relay(runner, platform, &paths.root, &mut report)?;
        if shape == InstallShape::Managed {
            report.push("relay: not started, managed".to_string());
        } else {
            start_relay(runner, platform, &paths.root, &mut report)?;
        }
    }
    report.push(
        match (dry_run, shape, autostart) {
            (true, _, _) => "result: planned",
            (false, InstallShape::Managed, _) => "result: installed, managed",
            (false, InstallShape::Standalone, true) => "result: installed",
            (false, InstallShape::Standalone, false) => "result: installed, without autostart",
        }
        .to_string(),
    );
    Ok(report)
}

fn write_default_config(
    path: &Path,
    text: &str,
    name: &str,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    if dry_run {
        report.push(format!("config: would write {name}"));
        return Ok(());
    }
    fs::write(path, text).map_err(|error| DeployError::Io {
        detail: format!("config: cannot write {}: {error}", path.display()),
    })?;
    report.push(format!("config: written {name}"));
    Ok(())
}

/// The explicit container-to-native move. Both files keep every key the
/// operator or an earlier install wrote; only the backend keys change.
fn migrate_configs(
    paths: &InstallPaths,
    platform: Platform,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    migrate_relay_config(paths, platform, dry_run, report)?;
    migrate_auth_config(paths, platform, dry_run, report)
}

fn migrate_relay_config(
    paths: &InstallPaths,
    platform: Platform,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    let path = paths.root.join(RELAY_CONFIG);
    if !path.exists() {
        let text = relay_config_text(platform);
        return write_default_config(&path, &text, RELAY_CONFIG, dry_run, report);
    }
    let mut root = read_config_object(&path, RELAY_CONFIG)?;
    let ntfy = root
        .get_mut("ntfy")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| DeployError::Io {
            detail: format!("config: {} has no ntfy object", path.display()),
        })?;
    if has_native_block(ntfy) {
        report.push(format!("config: kept {RELAY_CONFIG}"));
        return Ok(());
    }
    ntfy.insert(
        "server".to_string(),
        json!(format!("http://127.0.0.1:{NATIVE_SERVER_PORT}")),
    );
    ntfy.insert(
        "native".to_string(),
        json!({
            "binary": native_binary_path(platform),
            "dataDir": NATIVE_DATA_DIR,
            "idleMinutes": 35,
        }),
    );
    if !root.contains_key("front") {
        root.insert(
            "front".to_string(),
            json!({ "listen": front_listen(platform) }),
        );
    }
    if dry_run {
        report.push(format!("config: would migrate {RELAY_CONFIG}"));
        return Ok(());
    }
    write_json_file(&path, &Value::Object(root))?;
    report.push(format!("config: migrated {RELAY_CONFIG}"));
    Ok(())
}

fn migrate_auth_config(
    paths: &InstallPaths,
    platform: Platform,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    let path = paths.root.join(AUTH_CONFIG);
    if !path.exists() {
        let text = auth_config_text(platform);
        return write_default_config(&path, &text, AUTH_CONFIG, dry_run, report);
    }
    let mut root = read_config_object(&path, AUTH_CONFIG)?;
    if has_native_block(&root) {
        report.push(format!("config: kept {AUTH_CONFIG}"));
        return Ok(());
    }
    root.remove("container");
    root.insert(
        "native".to_string(),
        json!({
            "binary": native_binary_path(platform),
            "config": format!("{NATIVE_DATA_DIR}/server.yml"),
        }),
    );
    if dry_run {
        report.push(format!("config: would migrate {AUTH_CONFIG}"));
        return Ok(());
    }
    write_json_file(&path, &Value::Object(root))?;
    report.push(format!("config: migrated {AUTH_CONFIG}"));
    Ok(())
}

/// The relay and auth config loaders treat `"native": null` as no native
/// backend; a key holding null is absent for migration too.
fn has_native_block(map: &Map<String, Value>) -> bool {
    map.get("native").is_some_and(|value| !value.is_null())
}

fn read_config_object(path: &Path, name: &str) -> Result<Map<String, Value>, DeployError> {
    let text = fs::read_to_string(path).map_err(|error| DeployError::Io {
        detail: format!("config: cannot read {}: {error}", path.display()),
    })?;
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(DeployError::Io {
            detail: format!("config: {name} must be a JSON object"),
        }),
        Err(error) => Err(DeployError::Io {
            detail: format!("config: {name} is not valid JSON: {error}"),
        }),
    }
}

fn write_json_file(path: &Path, value: &Value) -> Result<(), DeployError> {
    let mut text = serde_json::to_string_pretty(value).map_err(|error| DeployError::Io {
        detail: format!("config: cannot render {}: {error}", path.display()),
    })?;
    text.push('\n');
    fs::write(path, text).map_err(|error| DeployError::Io {
        detail: format!("config: cannot write {}: {error}", path.display()),
    })
}

pub fn remove(
    runner: &dyn CommandRunner,
    platform: Platform,
    paths: &InstallPaths,
    dry_run: bool,
) -> Result<InstallReport, DeployError> {
    let mut report = InstallReport { lines: Vec::new() };
    report.push(format!("root: {}", paths.root.display()));

    if platform == Platform::Windows {
        if dry_run {
            report.push("relay: would stop".to_string());
        } else {
            stop_relay(runner, platform, &paths.root, &mut report)?;
        }
        remove_windows(runner, &paths.root, dry_run, &mut report)?;
    } else {
        if dry_run {
            report.push("relay: would stop".to_string());
        } else {
            stop_relay(runner, platform, &paths.root, &mut report)?;
        }
        remove_linux(runner, paths, dry_run, &mut report)?;
    }

    for stem in BINARIES {
        let name = binary_name(platform, stem);
        let previous = previous_name(platform, &name);
        let target = paths.root.join(&name);
        let staged = staged_path(&target);
        if staged.exists() {
            let label = staged
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            if dry_run {
                report.push(format!("remove: would delete {label}"));
            } else {
                match fs::remove_file(&staged) {
                    Ok(()) => report.push(format!("remove: deleted {label}")),
                    Err(error) => report.push(format!("remove: kept {label}, {error}")),
                }
            }
        }
        if target.exists() {
            if dry_run {
                report.push(format!("remove: would delete {name}"));
            } else {
                fs::remove_file(&target).map_err(|error| DeployError::Io {
                    detail: format!("remove: cannot delete {name}: {error}"),
                })?;
                report.push(format!("remove: deleted {name}"));
            }
        }
        let canonical = paths.root.join(&previous);
        let mut copies = vec![canonical.clone()];
        for index in 2..=MAX_PREVIOUS {
            copies.push(numbered_previous(&canonical, index));
        }
        for path in copies {
            if !path.exists() {
                continue;
            }
            let label = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or(previous.clone());
            if dry_run {
                report.push(format!("remove: would delete {label}"));
                continue;
            }
            // A previous image can be the running file of an MCP process that
            // outlived its install; it cannot be deleted and is not an error.
            match fs::remove_file(&path) {
                Ok(()) => report.push(format!("remove: deleted {label}")),
                Err(error) => report.push(format!("remove: kept {label}, {error}")),
            }
        }
    }

    if let Some(asset) = native_asset(platform) {
        let binary = paths.root.join(NATIVE_DIR).join(&asset.binary);
        for path in [binary.clone(), fetch::previous_path(&binary)] {
            if !path.exists() {
                continue;
            }
            let label = format!(
                "{NATIVE_DIR}/{}",
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default()
            );
            if dry_run {
                report.push(format!("remove: would delete {label}"));
            } else {
                match fs::remove_file(&path) {
                    Ok(()) => report.push(format!("remove: deleted {label}")),
                    Err(error) => report.push(format!("remove: kept {label}, {error}")),
                }
            }
        }
    }

    report.push("kept: configs, token, state, asks, journal, log".to_string());
    report.push(if dry_run {
        "result: planned".to_string()
    } else {
        "result: removed".to_string()
    });
    Ok(report)
}

fn check_release_files(
    paths: &InstallPaths,
    platform: Platform,
) -> Result<Vec<String>, DeployError> {
    let mut names = Vec::with_capacity(BINARIES.len());
    for stem in BINARIES {
        let name = binary_name(platform, stem);
        if !paths.source.join(&name).is_file() {
            return Err(DeployError::Config(ConfigError::new(format!(
                "install: {name} is missing beside the installer"
            ))));
        }
        names.push(name);
    }
    Ok(names)
}

/// `<stem>.previous.exe` for `ntfy-relay.exe`, `<stem>.previous` on Linux.
pub fn previous_name(platform: Platform, name: &str) -> String {
    match platform {
        Platform::Windows => format!("{}.previous.exe", name.trim_end_matches(".exe")),
        Platform::Linux => format!("{name}.previous"),
    }
}

/// The ntfy asset this target redistributes. The lookup uses the running
/// architecture, which is the one the installer runs on.
fn native_asset(platform: Platform) -> Option<&'static Asset> {
    let os = match platform {
        Platform::Windows => "windows",
        Platform::Linux => "linux",
    };
    let arch = pin::arch_label(std::env::consts::ARCH)?;
    pin::for_platform(os, arch)
}

fn install_native(
    paths: &InstallPaths,
    platform: Platform,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    let Some(asset) = native_asset(platform) else {
        report.push(format!(
            "native: not bundled for {}/{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
        return Ok(());
    };
    let archive = fetch::release_archive(&paths.source, asset);
    if !archive.is_file() {
        report.push(format!(
            "warning: native archive native/{} is missing; ntfy is not installed",
            asset.file
        ));
        return Ok(());
    }
    let store = Store::new(paths.root.join(NATIVE_DIR));
    install_native_asset(&store, &paths.source, asset, dry_run, report)?;
    copy_native_license(paths, dry_run, report);
    Ok(())
}

/// The bootstrap ntfy server config. `ntfy-auth apply` needs this file before a
/// token exists, while the relay writes it only when it starts the child, which
/// needs the token first. The relay replaces the file at start with the active
/// base URL, so this copy carries no base URL and no attachments.
fn write_bootstrap_server_config(
    paths: &InstallPaths,
    migrate: bool,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    let path = paths.root.join(RELAY_CONFIG);
    let text = match fs::read_to_string(&path) {
        Ok(text) => Some(text),
        // A dry run on a fresh root has not written the config yet; the fresh
        // root is native, so the defaults are the plan.
        Err(error) if dry_run && error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            report.push(format!(
                "warning: native: cannot read {}: {error}; server.yml not written",
                path.display()
            ));
            return Ok(());
        }
    };
    let fields = match text {
        None => Some((PathBuf::from(NATIVE_DATA_DIR), default_listen())),
        Some(text) => match bootstrap_fields(&text) {
            Ok(Some(fields)) => Some(fields),
            // A dry-run migration has not written the native block yet; the
            // migration adds it with these defaults.
            Ok(None) if migrate => Some((PathBuf::from(NATIVE_DATA_DIR), default_listen())),
            Ok(None) => None,
            Err(error) => {
                report.push(format!("warning: native: {error}; server.yml not written"));
                return Ok(());
            }
        },
    };
    let Some((data_dir, listen)) = fields else {
        // A container root has no relay-owned child and no server config.
        return Ok(());
    };
    if dry_run {
        report.push("native: would write server.yml".to_string());
        return Ok(());
    }
    let data_dir = if data_dir.is_absolute() {
        data_dir
    } else {
        paths.root.join(&data_dir)
    };
    let settings = Settings {
        listen,
        data_dir: data_dir.clone(),
        base_url: None,
        behind_proxy: false,
    };
    let file = data_dir.join("server.yml");
    fs::create_dir_all(&data_dir).map_err(|error| DeployError::Io {
        detail: format!("native: cannot create {}: {error}", data_dir.display()),
    })?;
    let temp = file.with_file_name("server.yml.tmp");
    let result = (|| -> std::io::Result<()> {
        let mut handle = fs::File::create(&temp)?;
        handle.write_all(settings.render().as_bytes())?;
        handle.sync_all()?;
        drop(handle);
        fs::rename(&temp, &file)
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&temp);
        return Err(DeployError::Io {
            detail: format!("native: cannot write {}: {error}", file.display()),
        });
    }
    report.push("native: wrote server.yml".to_string());
    Ok(())
}

fn default_listen() -> String {
    format!("127.0.0.1:{NATIVE_SERVER_PORT}")
}

/// The data folder and listen address for the bootstrap copy. `None` is a
/// container root, which has no relay-owned child. A field that is present but
/// unusable is an error the caller reports without failing the install.
fn bootstrap_fields(text: &str) -> Result<Option<(PathBuf, String)>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let value: Value = serde_json::from_str(text)
        .map_err(|error| format!("relay config is not valid JSON: {error}"))?;
    let Some(native) = value
        .get("ntfy")
        .and_then(|ntfy| ntfy.get("native"))
        .filter(|native| !native.is_null())
    else {
        return Ok(None);
    };
    let Some(native) = native.as_object() else {
        return Err("ntfy.native is not an object".to_string());
    };
    let data_dir = match native.get("dataDir") {
        None | Some(Value::Null) => PathBuf::from(NATIVE_DATA_DIR),
        Some(Value::String(value)) => PathBuf::from(value),
        Some(_) => return Err("ntfy.native.dataDir is not a string".to_string()),
    };
    let server = value.get("ntfy").and_then(|ntfy| ntfy.get("server"));
    let listen = match server {
        None | Some(Value::Null) => default_listen(),
        Some(Value::String(server)) => listen_from_server(server)
            .ok_or_else(|| format!("ntfy.server {server} is not a loopback http address"))?,
        Some(_) => return Err("ntfy.server is not a string".to_string()),
    };
    Ok(Some((data_dir, listen)))
}

/// `http://127.0.0.1:8811` becomes `127.0.0.1:8811`. Anything else is left to
/// the relay's own config error.
fn listen_from_server(server: &str) -> Option<String> {
    let authority = server.strip_prefix("http://")?;
    let authority = authority.split('/').next()?;
    authority
        .parse::<std::net::SocketAddr>()
        .ok()
        .map(|address| address.to_string())
}

fn install_native_asset(
    store: &Store,
    source: &Path,
    asset: &Asset,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    if dry_run {
        let verb = if store.current(asset) {
            "kept"
        } else {
            "would place"
        };
        report.push(format!(
            "native: {verb} {} {} from native/{}",
            asset.binary,
            pin::version(),
            asset.file
        ));
        return Ok(());
    }
    match store.install_from_release(source, asset) {
        Ok(Outcome::Current) => {
            report.push(format!("native: kept {} {}", asset.binary, pin::version()))
        }
        Ok(Outcome::Installed) => {
            report.push(format!(
                "native: placed {} {}",
                asset.binary,
                pin::version()
            ));
            let previous = store.previous(asset);
            if let Some(name) = previous.file_name() {
                if previous.is_file() {
                    report.push(format!(
                        "native: kept {} as rollback",
                        name.to_string_lossy()
                    ));
                }
            }
        }
        Err(error) => {
            return Err(DeployError::Io { detail: error });
        }
    }
    Ok(())
}

/// The upstream license travels with the redistributed archive and is placed
/// beside the binary, where an operator looking at the install root finds it.
fn copy_native_license(paths: &InstallPaths, dry_run: bool, report: &mut InstallReport) {
    let source = paths.source.join(NATIVE_DIR).join(NATIVE_LICENSE);
    if !source.is_file() {
        return;
    }
    let target = paths.root.join(NATIVE_DIR).join(NATIVE_LICENSE);
    match same_bytes(&source, &target) {
        Ok(true) => {}
        _ => {
            if dry_run {
                report.push(format!("native: would place {NATIVE_LICENSE}"));
            } else if fs::copy(&source, &target).is_ok() {
                report.push(format!("native: placed {NATIVE_LICENSE}"));
            }
        }
    }
}
fn same_bytes(left: &Path, right: &Path) -> std::io::Result<bool> {
    let left_meta = match fs::metadata(left) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    let right_meta = match fs::metadata(right) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    if left_meta.len() != right_meta.len() {
        return Ok(false);
    }
    let mut left_file = fs::File::open(left)?;
    let mut right_file = fs::File::open(right)?;
    let mut left_buf = [0u8; 64 * 1024];
    let mut right_buf = [0u8; 64 * 1024];
    loop {
        let left_read = left_file.read(&mut left_buf)?;
        let right_read = right_file.read(&mut right_buf)?;
        if left_read != right_read {
            return Ok(false);
        }
        if left_read == 0 {
            return Ok(true);
        }
        if left_buf[..left_read] != right_buf[..right_read] {
            return Ok(false);
        }
    }
}

/// Stage the new image beside the target, then rename it over the target. A
/// failed copy restores the outgoing image and removes the staged file, so the
/// target always holds a complete binary. A running MCP process can hold the
/// canonical previous name as its own image; that file cannot be deleted, so
/// the outgoing image moves to the next free numbered name instead. The
/// returned path is the file that now holds the outgoing image.
fn place(source: &Path, target: &Path, previous: &Path) -> std::io::Result<PathBuf> {
    let mut restored = None;
    let mut moved_to = previous.to_path_buf();
    if target.exists() {
        moved_to = free_previous(previous)?;
        fs::rename(target, &moved_to)?;
        restored = Some(moved_to.clone());
    }
    let staged = staged_path(target);
    let result = fs::copy(source, &staged).and_then(|_| fs::rename(&staged, target));
    match result {
        Ok(()) => Ok(moved_to),
        Err(error) => {
            let _ = fs::remove_file(&staged);
            if let Some(previous) = restored {
                let _ = fs::rename(previous, target);
            }
            Err(error)
        }
    }
}

/// `<target>.new` beside the target, on the same volume as the rename.
fn staged_path(target: &Path) -> PathBuf {
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    target.with_file_name(format!("{name}.new"))
}

/// The previous name when it is free, else the first free `<name>.N` variant.
fn free_previous(previous: &Path) -> std::io::Result<PathBuf> {
    if !previous.exists() {
        return Ok(previous.to_path_buf());
    }
    if fs::remove_file(previous).is_ok() {
        return Ok(previous.to_path_buf());
    }
    for index in 2..=MAX_PREVIOUS {
        let alt = numbered_previous(previous, index);
        if !alt.exists() {
            return Ok(alt);
        }
        if fs::remove_file(&alt).is_ok() {
            return Ok(alt);
        }
    }
    Err(std::io::Error::other(format!(
        "{} and its numbered copies up to {MAX_PREVIOUS} are in use",
        previous.display()
    )))
}

/// `ntfy-relay.previous.exe` becomes `ntfy-relay.previous.2.exe`, and the
/// Linux name without a suffix gets the same treatment.
fn numbered_previous(previous: &Path, index: u32) -> PathBuf {
    let name = previous
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let numbered = match name.strip_suffix(".exe") {
        Some(stem) => format!("{stem}.{index}.exe"),
        None => format!("{name}.{index}"),
    };
    previous.with_file_name(numbered)
}

fn stop_relay(
    runner: &dyn CommandRunner,
    platform: Platform,
    root: &Path,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    let pid = endpoint_pid(root);
    let program = root.join(binary_name(platform, "ntfy-admin"));
    let output = runner.run(&program.to_string_lossy(), &["stop".to_string()])?;
    // 0 stopped, 1 still running after the CLI budget, 3 no running relay.
    if !matches!(output.status, 0 | 1 | 3) {
        return Err(DeployError::platform(
            "ntfy-admin",
            format!("stop exited {}: {}", output.status, output.stderr.trim()),
        ));
    }
    if output.status != 1 {
        // A clean stop needs no kill; exit 3 means no relay answered, so the
        // endpoint pid cannot be trusted.
        return Ok(());
    }
    let Some(pid) = pid else {
        report.push("stop: not killed, no endpoint pid".to_string());
        return Ok(());
    };
    if pid_runs_root_relay(runner, platform, root, pid) {
        force_kill(runner, platform, pid);
    } else {
        report.push("stop: not killed, endpoint stale".to_string());
    }
    Ok(())
}

/// True when the pid still runs the relay image under this install root. A
/// stale endpoint file can name any process, and a force kill of an unrelated
/// process is worse than leaving a stuck relay for the operator.
fn pid_runs_root_relay(
    runner: &dyn CommandRunner,
    platform: Platform,
    root: &Path,
    pid: u32,
) -> bool {
    let output = match platform {
        Platform::Windows => runner.run(
            "powershell",
            &[
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-Command".to_string(),
                format!("(Get-Process -Id {pid} -ErrorAction SilentlyContinue).Path"),
            ],
        ),
        Platform::Linux => runner.run("readlink", &["-f".to_string(), format!("/proc/{pid}/exe")]),
    };
    let output = match output {
        Ok(output) if output.status == 0 => output,
        _ => return false,
    };
    let expected = root.join(binary_name(platform, "ntfy-relay"));
    same_path(Path::new(output.stdout.trim()), &expected)
}

fn same_path(left: &Path, right: &Path) -> bool {
    let left = fs::canonicalize(left).unwrap_or_else(|_| left.to_path_buf());
    let right = fs::canonicalize(right).unwrap_or_else(|_| right.to_path_buf());
    #[cfg(windows)]
    {
        left.to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

/// The endpoint file names the daemon that answered the stop. A process still
/// alive after the CLI's 15 s budget is not shutting down; kill it so a second
/// daemon cannot take the lock beside it.
fn force_kill(runner: &dyn CommandRunner, platform: Platform, pid: u32) {
    let pid = pid.to_string();
    let _ = match platform {
        Platform::Windows => runner.run("taskkill", &["/F".to_string(), "/PID".to_string(), pid]),
        Platform::Linux => runner.run("kill", &["-9".to_string(), pid]),
    };
}

pub fn endpoint_pid(root: &Path) -> Option<u32> {
    let text = fs::read_to_string(root.join("ntfy-relay-endpoint.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value
        .get("pid")?
        .as_u64()
        .and_then(|pid| u32::try_from(pid).ok())
}

fn start_relay(
    runner: &dyn CommandRunner,
    platform: Platform,
    root: &Path,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    let program = root.join(binary_name(platform, "ntfy-relay"));
    let output = runner.run_quiet(&program.to_string_lossy(), &["ensure".to_string()])?;
    if output.status != 0 {
        return Err(DeployError::platform(
            "ntfy-relay",
            format!("ensure exited {}: {}", output.status, output.stderr.trim()),
        ));
    }
    let line = output.stdout.lines().next().unwrap_or("started").trim();
    report.push(format!("relay: {line}"));
    Ok(())
}

fn install_windows(
    runner: &dyn CommandRunner,
    paths: &InstallPaths,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    let sid = read_sid(runner)?;
    let root = &paths.root;
    let startup = task_xml_startup(root, &sid);
    register_task(runner, STARTUP_TASK, &startup, root, dry_run, report)?;
    remove_legacy_watchdog_task(runner, root, dry_run, report)?;
    set_env(runner, root, dry_run, report)?;
    Ok(())
}

fn remove_windows(
    runner: &dyn CommandRunner,
    root: &Path,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    delete_task(runner, STARTUP_TASK, root, dry_run, report)?;
    remove_legacy_watchdog_task(runner, root, dry_run, report)?;
    remove_env(runner, dry_run, report)?;
    Ok(())
}

/// Managed install on Windows: take the startup task and the script away and
/// keep the environment and the file layout the manager starts from.
fn remove_windows_autostart(
    runner: &dyn CommandRunner,
    paths: &InstallPaths,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    delete_task(runner, STARTUP_TASK, &paths.root, dry_run, report)?;
    remove_legacy_watchdog_task(runner, &paths.root, dry_run, report)?;
    set_env(runner, &paths.root, dry_run, report)?;
    Ok(())
}

/// `<root>/ntfy-relay-managed.json`: the relay's local autostart state.
/// Another process owns start and stop in this shape; `ensure` reads the
/// marker and starts nothing.
fn write_marker(root: &Path, dry_run: bool, report: &mut InstallReport) -> Result<(), DeployError> {
    let path = root.join(MANAGED_MARKER);
    if dry_run {
        report.push(format!("marker: would write {MANAGED_MARKER}"));
        return Ok(());
    }
    fs::write(&path, MANAGED_MARKER_TEXT).map_err(|error| DeployError::Io {
        detail: format!("marker: cannot write {}: {error}", path.display()),
    })?;
    report.push(format!("marker: written {MANAGED_MARKER}"));
    Ok(())
}

fn remove_marker(
    root: &Path,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    let path = root.join(MANAGED_MARKER);
    if !path.exists() {
        report.push(format!("marker: absent {MANAGED_MARKER}"));
        return Ok(());
    }
    if dry_run {
        report.push(format!("marker: would delete {MANAGED_MARKER}"));
        return Ok(());
    }
    fs::remove_file(&path).map_err(|error| DeployError::Io {
        detail: format!("marker: cannot delete {}: {error}", path.display()),
    })?;
    report.push(format!("marker: deleted {MANAGED_MARKER}"));
    Ok(())
}

fn install_linux(
    runner: &dyn CommandRunner,
    paths: &InstallPaths,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<bool, DeployError> {
    let Some(unit_dir) = &paths.unit_dir else {
        return Err(DeployError::Config(ConfigError::new(
            "install: no systemd user directory is known",
        )));
    };
    let state = systemd_state(runner);
    remove_legacy_watchdog_units(runner, unit_dir, &paths.root, state, dry_run, report)?;
    if state != SystemdState::Ready {
        report.push(unit_skip_line(state).to_string());
        report.push("warning: no autostart, run ntfy-relay ensure after each boot".to_string());
        return Ok(false);
    }
    let units = [(
        "ntfy-relay-startup.service",
        unit_startup_service(&paths.root),
    )];
    for (name, text) in units {
        let path = unit_dir.join(name);
        if dry_run {
            report.push(format!("unit: would write {name}"));
            continue;
        }
        fs::create_dir_all(unit_dir).map_err(|error| DeployError::Io {
            detail: format!("unit: cannot create {}: {error}", unit_dir.display()),
        })?;
        fs::write(&path, text).map_err(|error| DeployError::Io {
            detail: format!("unit: cannot write {}: {error}", path.display()),
        })?;
        report.push(format!("unit: written {name}"));
    }
    for args in [
        vec!["--user", "daemon-reload"],
        vec!["--user", "enable", "ntfy-relay-startup.service"],
    ] {
        run_platform(runner, "systemctl", &args, dry_run, report)?;
    }
    Ok(true)
}

fn remove_linux(
    runner: &dyn CommandRunner,
    paths: &InstallPaths,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    let Some(unit_dir) = &paths.unit_dir else {
        return Err(DeployError::Config(ConfigError::new(
            "remove: no systemd user directory is known",
        )));
    };
    let systemd = systemd_state(runner);
    remove_legacy_watchdog_units(runner, unit_dir, &paths.root, systemd, dry_run, report)?;
    let name = "ntfy-relay-startup.service";
    let path = unit_dir.join(name);
    let existing = match fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(DeployError::Io {
                detail: format!("unit: cannot read {name}: {error}"),
            })
        }
    };
    if let Some(text) = &existing {
        if !unit_names_root(text, &paths.root) {
            // The unit name is shared by every root; a test root or a second
            // install must not disable or delete the live root's login entry.
            report.push(format!("unit: kept {name} (another root)"));
            return Ok(());
        }
    }
    if systemd == SystemdState::Ready {
        run_platform(
            runner,
            "systemctl",
            &["--user", "disable", name],
            dry_run,
            report,
        )?;
    } else {
        report.push(unit_skip_line(systemd).to_string());
    }
    if existing.is_some() {
        if dry_run {
            report.push(format!("unit: would delete {name}"));
        } else {
            fs::remove_file(&path).map_err(|error| DeployError::Io {
                detail: format!("unit: cannot delete {name}: {error}"),
            })?;
            report.push(format!("unit: deleted {name}"));
        }
    }
    if systemd == SystemdState::Ready {
        run_platform(
            runner,
            "systemctl",
            &["--user", "daemon-reload"],
            dry_run,
            report,
        )?;
    }
    Ok(())
}

/// Remove the pre-0.7.4 five-minute watchdog. The service unit carries the
/// root; the timer only names the service, so ownership follows the service
/// file. A pair that names another root stays.
fn remove_legacy_watchdog_units(
    runner: &dyn CommandRunner,
    unit_dir: &Path,
    root: &Path,
    systemd: SystemdState,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    let service = unit_dir.join(LEGACY_WATCHDOG_SERVICE);
    let timer = unit_dir.join(LEGACY_WATCHDOG_TIMER);
    let owned = match fs::read_to_string(&service) {
        Ok(text) => unit_names_root(&text, root),
        Err(_) => false,
    };
    if !owned {
        if service.exists() || timer.exists() {
            report.push("unit: kept ntfy-relay-watchdog (another root)".to_string());
        }
        return Ok(());
    }
    for name in [LEGACY_WATCHDOG_TIMER, LEGACY_WATCHDOG_SERVICE] {
        let path = unit_dir.join(name);
        if !path.exists() {
            continue;
        }
        if systemd == SystemdState::Ready {
            run_platform(
                runner,
                "systemctl",
                &["--user", "disable", "--now", name],
                dry_run,
                report,
            )?;
        }
        if dry_run {
            report.push(format!("unit: would delete {name} (legacy)"));
            continue;
        }
        fs::remove_file(&path).map_err(|error| DeployError::Io {
            detail: format!("unit: cannot delete {name}: {error}"),
        })?;
        report.push(format!("unit: deleted {name} (legacy)"));
    }
    Ok(())
}

/// What the host can do with systemd user units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SystemdState {
    Ready,
    Missing,
    NoUserSession,
}

/// A host without systemd cannot take the user units, and a host whose user
/// manager is not running cannot enable them: `systemctl --version` answers
/// there, but every `--user` call fails. Both probes are read-only, so a dry
/// run reports the same plan as a real run.
fn systemd_state(runner: &dyn CommandRunner) -> SystemdState {
    match runner.run("systemctl", &["--version".to_string()]) {
        Ok(output) if output.status == 0 => {}
        _ => return SystemdState::Missing,
    }
    match runner.run(
        "systemctl",
        &["--user".to_string(), "show-environment".to_string()],
    ) {
        Ok(output) if output.status == 0 => SystemdState::Ready,
        _ => SystemdState::NoUserSession,
    }
}

fn unit_skip_line(state: SystemdState) -> &'static str {
    match state {
        SystemdState::NoUserSession => {
            "unit: skipped, no systemd user session (systemctl --user show-environment failed)"
        }
        _ => "unit: skipped, no systemd (systemctl not found)",
    }
}

fn run_platform(
    runner: &dyn CommandRunner,
    program: &str,
    args: &[&str],
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    if dry_run {
        report.push(format!("command: {program} {}", args.join(" ")));
        return Ok(());
    }
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let output = runner.run(program, &args)?;
    if output.status != 0 {
        return Err(DeployError::platform(
            program,
            format!(
                "{} exited {}: {}",
                args.join(" "),
                output.status,
                output.stderr.trim()
            ),
        ));
    }
    Ok(())
}

/// `whoami /user /fo csv /nh`: the account line ends with the SID.
pub fn parse_sid(text: &str) -> Option<String> {
    let line = text.lines().find(|line| !line.trim().is_empty())?;
    let sid = line.rsplit(',').next()?.trim().trim_matches('"');
    sid.starts_with("S-1-").then(|| sid.to_string())
}

pub fn parse_where(text: &str) -> Option<PathBuf> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(PathBuf::from)
}

fn read_sid(runner: &dyn CommandRunner) -> Result<String, DeployError> {
    let args: Vec<String> = ["/user", "/fo", "csv", "/nh"]
        .iter()
        .map(|arg| arg.to_string())
        .collect();
    let output = runner.run("whoami", &args)?;
    if output.status != 0 {
        return Err(DeployError::platform(
            "whoami",
            format!("exited {}: {}", output.status, output.stderr.trim()),
        ));
    }
    parse_sid(&output.stdout).ok_or_else(|| {
        DeployError::platform("whoami", "the account line carries no SID".to_string())
    })
}

fn register_task(
    runner: &dyn CommandRunner,
    name: &str,
    xml: &str,
    root: &Path,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    if dry_run {
        report.push(format!("task: would register {name}"));
        return Ok(());
    }
    let file = root.join(format!("{name}.xml"));
    fs::write(&file, encode_task(xml)).map_err(|error| DeployError::Io {
        detail: format!("task: cannot write {}: {error}", file.display()),
    })?;
    let args = vec![
        "/Create".to_string(),
        "/TN".to_string(),
        name.to_string(),
        "/XML".to_string(),
        file.to_string_lossy().into_owned(),
        "/F".to_string(),
    ];
    let output = runner.run("schtasks", &args);
    let _ = fs::remove_file(&file);
    let output = output?;
    if output.status != 0 {
        return Err(DeployError::platform(
            "schtasks",
            format!(
                "/Create /TN {name} exited {}: {}",
                output.status,
                output.stderr.trim()
            ),
        ));
    }
    report.push(format!("task: registered {name}"));
    Ok(())
}

fn delete_task(
    runner: &dyn CommandRunner,
    name: &str,
    root: &Path,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    let query = runner.run(
        "schtasks",
        &[
            "/Query".to_string(),
            "/TN".to_string(),
            name.to_string(),
            "/XML".to_string(),
        ],
    )?;
    if query.status != 0 {
        report.push(format!("task: absent {name}"));
        return Ok(());
    }
    if let Some(command) = xml_element(&query.stdout, "Command") {
        let expected = root.join("ntfy-relay.exe");
        if !command.eq_ignore_ascii_case(&expected.to_string_lossy()) {
            // The task name is global; a test root or a second install must
            // not remove the live root's logon entry.
            report.push(format!("task: kept {name} (another root)"));
            return Ok(());
        }
    }
    if dry_run {
        report.push(format!("task: would delete {name}"));
        return Ok(());
    }
    let args = vec![
        "/Delete".to_string(),
        "/TN".to_string(),
        name.to_string(),
        "/F".to_string(),
    ];
    let output = runner.run("schtasks", &args)?;
    if output.status != 0 {
        return Err(DeployError::platform(
            "schtasks",
            format!(
                "/Delete /TN {name} exited {}: {}",
                output.status,
                output.stderr.trim()
            ),
        ));
    }
    report.push(format!("task: deleted {name}"));
    Ok(())
}

/// Delete the pre-0.7.4 five-minute watchdog task when its action names this
/// root. The task name is global, so a task for another root is kept.
fn remove_legacy_watchdog_task(
    runner: &dyn CommandRunner,
    root: &Path,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    if dry_run {
        report.push(format!(
            "task: would delete {LEGACY_WATCHDOG_TASK} (legacy, if present)"
        ));
        return Ok(());
    }
    let query = runner.run(
        "schtasks",
        &[
            "/Query".to_string(),
            "/TN".to_string(),
            LEGACY_WATCHDOG_TASK.to_string(),
            "/XML".to_string(),
        ],
    )?;
    if query.status != 0 {
        report.push(format!("task: absent {LEGACY_WATCHDOG_TASK}"));
        return Ok(());
    }
    if !task_names_root(&query.stdout, root) {
        report.push(format!("task: kept {LEGACY_WATCHDOG_TASK} (another root)"));
        return Ok(());
    }
    let output = runner.run(
        "schtasks",
        &[
            "/Delete".to_string(),
            "/TN".to_string(),
            LEGACY_WATCHDOG_TASK.to_string(),
            "/F".to_string(),
        ],
    )?;
    if output.status != 0 {
        return Err(DeployError::platform(
            "schtasks",
            format!(
                "/Delete /TN {LEGACY_WATCHDOG_TASK} exited {}: {}",
                output.status,
                output.stderr.trim()
            ),
        ));
    }
    report.push(format!("task: deleted {LEGACY_WATCHDOG_TASK} (legacy)"));
    Ok(())
}

/// The 0.6 watchdog ran the relay directly; older roots ran a VBS under the
/// root. Either action names this root when the task belongs to it.
fn task_names_root(xml: &str, root: &Path) -> bool {
    let expected = root.join("ntfy-relay.exe");
    if let Some(command) = xml_element(xml, "Command") {
        if same_path_text(&command, &expected, true) {
            return true;
        }
    }
    if let Some(directory) = xml_element(xml, "WorkingDirectory") {
        if same_path_text(&directory, root, true) {
            return true;
        }
    }
    xml_element(xml, "Arguments")
        .map(|value| text_names_path(&value, root, true))
        .unwrap_or(false)
}

/// True when a systemd unit's working directory or executable names this root.
/// The unit name is shared by every root, so a sibling path with the same prefix
/// does not match.
fn unit_names_root(text: &str, root: &Path) -> bool {
    let binary = root.join("ntfy-relay");
    text.lines().any(|line| {
        let Some((key, value)) = line.trim().split_once('=') else {
            return false;
        };
        match key.trim() {
            "WorkingDirectory" => same_path_text(trim_quotes(value), root, false),
            "ExecStart" => {
                let value = value.trim().trim_start_matches(['-', '@', ':', '+', '!']);
                text_names_path(value, &binary, false)
            }
            _ => false,
        }
    })
}

fn trim_quotes(value: &str) -> &str {
    let value = value.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = value
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return inner;
        }
    }
    value
}

/// Path comparisons normalize both separators and optional trailing slashes:
/// systemd units use forward slashes even when the root has Windows separators.
fn normalize_path_text(text: &str, case_insensitive: bool) -> String {
    let text = text.replace('\\', "/");
    if case_insensitive {
        text.to_lowercase()
    } else {
        text
    }
}

fn trim_trailing_slashes(text: &str) -> &str {
    let trimmed = text.trim_end_matches('/');
    if trimmed.is_empty() && text.starts_with('/') {
        "/"
    } else {
        trimmed
    }
}

fn normalized_path(path: &Path, case_insensitive: bool) -> String {
    let text = normalize_path_text(&path.to_string_lossy(), case_insensitive);
    trim_trailing_slashes(&text).to_string()
}

fn same_path_text(value: &str, path: &Path, case_insensitive: bool) -> bool {
    let value = normalize_path_text(trim_quotes(value), case_insensitive);
    trim_trailing_slashes(&value) == normalized_path(path, case_insensitive)
}

fn boundary_before(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '=' | '"' | '\'' | '(' | '[' | '{' | ',' | ';')
}

fn boundary_after(ch: char) -> bool {
    ch == '/' || boundary_before(ch) || matches!(ch, ')' | ']' | '}')
}

/// True when `text` names `path` as a whole path at a component boundary, so
/// `/srv/relay` matches `/srv/relay/ntfy-relay` but not `/srv/relay-test`.
fn text_names_path(text: &str, path: &Path, case_insensitive: bool) -> bool {
    let text = normalize_path_text(text, case_insensitive);
    let needle = normalized_path(path, case_insensitive);
    if needle.is_empty() {
        return false;
    }
    if needle == "/" {
        return text.contains('/');
    }
    let mut start = 0;
    while let Some(found) = text[start..].find(&needle) {
        let begin = start + found;
        let end = begin + needle.len();
        let before = text[..begin].chars().next_back();
        let after = text[end..].chars().next();
        if before.is_none_or(boundary_before) && after.is_none_or(boundary_after) {
            return true;
        }
        start = begin + text[begin..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

fn env_is_set(runner: &dyn CommandRunner, root: &Path) -> Result<bool, DeployError> {
    let args = vec![
        "query".to_string(),
        r"HKCU\Environment".to_string(),
        "/v".to_string(),
        ENV_NAME.to_string(),
    ];
    let output = runner.run("reg", &args)?;
    if output.status != 0 {
        return Ok(false);
    }
    let Some(value) = registry_value(&output.stdout, ENV_NAME) else {
        return Ok(false);
    };
    let wanted = root.to_string_lossy();
    Ok(value
        .split(';')
        .any(|entry| entry.trim().eq_ignore_ascii_case(&wanted)))
}

/// The data column of one `reg query /v` line. The value may carry spaces, so
/// only the name and type are split off; a sibling prefix never matches.
fn registry_value<'a>(stdout: &'a str, name: &str) -> Option<&'a str> {
    for line in stdout.lines() {
        let trimmed = line.trim_start();
        let mut parts = trimmed.split_whitespace();
        if parts.next() != Some(name) {
            continue;
        }
        let kind = parts.next()?;
        if !kind.starts_with("REG_") {
            continue;
        }
        let rest = trimmed.strip_prefix(name)?;
        let offset = name.len() + rest.find(kind)? + kind.len();
        return Some(trimmed[offset..].trim());
    }
    None
}

fn set_env(
    runner: &dyn CommandRunner,
    root: &Path,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    if env_is_set(runner, root)? {
        report.push(format!("env: kept {ENV_NAME}"));
        return Ok(());
    }
    if dry_run {
        report.push(format!("env: would set {ENV_NAME}"));
        return Ok(());
    }
    let args = vec![ENV_NAME.to_string(), root.to_string_lossy().into_owned()];
    let output = runner.run("setx", &args)?;
    if output.status != 0 {
        return Err(DeployError::platform(
            "setx",
            format!("exited {}: {}", output.status, output.stderr.trim()),
        ));
    }
    report.push(format!("env: set {ENV_NAME}"));
    Ok(())
}

fn remove_env(
    runner: &dyn CommandRunner,
    dry_run: bool,
    report: &mut InstallReport,
) -> Result<(), DeployError> {
    let args = vec![
        "query".to_string(),
        r"HKCU\Environment".to_string(),
        "/v".to_string(),
        ENV_NAME.to_string(),
    ];
    let output = runner.run("reg", &args)?;
    if output.status != 0 {
        report.push(format!("env: absent {ENV_NAME}"));
        return Ok(());
    }
    if dry_run {
        report.push(format!("env: would remove {ENV_NAME}"));
        return Ok(());
    }
    let args = vec![
        "delete".to_string(),
        r"HKCU\Environment".to_string(),
        "/v".to_string(),
        ENV_NAME.to_string(),
        "/f".to_string(),
    ];
    let output = runner.run("reg", &args)?;
    if output.status != 0 {
        return Err(DeployError::platform(
            "reg",
            format!(
                "delete {ENV_NAME} exited {}: {}",
                output.status,
                output.stderr.trim()
            ),
        ));
    }
    report.push(format!("env: removed {ENV_NAME}"));
    Ok(())
}

/// `schtasks /Create /XML` accepts UTF-16 LE with a BOM; without it the parser
/// rejects the declaration and reports the file as malformed.
pub fn encode_task(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(2 + text.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            other => out.push(other),
        }
    }
    out
}

/// The text of the first `<name>...</name>` element, unescaped. Used to read
/// the registered task's command before a delete; an absent element is `None`.
fn xml_element(text: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(xml_unescape(&text[start..end]))
}

fn xml_unescape(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn task_header(description: &str, name: &str, sid: &str, trigger: &str, actions: &str) -> String {
    let mut xml = String::new();
    let _ = write!(
        xml,
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n\
  <RegistrationInfo>\n    <Description>{description}</Description>\n    <URI>\\{name}</URI>\n  </RegistrationInfo>\n\
  <Principals>\n    <Principal id=\"Author\">\n      <UserId>{sid}</UserId>\n      <LogonType>InteractiveToken</LogonType>\n      <RunLevel>LeastPrivilege</RunLevel>\n    </Principal>\n  </Principals>\n\
  <Settings>\n    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\n    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\n    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\n    <StartWhenAvailable>true</StartWhenAvailable>\n    <ExecutionTimeLimit>PT10M</ExecutionTimeLimit>\n    <Hidden>true</Hidden>\n  </Settings>\n\
  <Triggers>{trigger}</Triggers>\n\
  <Actions Context=\"Author\">{actions}</Actions>\n\
</Task>\n"
    );
    xml
}

fn exec_action(program: &Path, arguments: &str, root: &Path) -> String {
    format!(
        "<Exec><Command>{}</Command><Arguments>{}</Arguments><WorkingDirectory>{}</WorkingDirectory></Exec>",
        xml_escape(&program.to_string_lossy()),
        xml_escape(arguments),
        xml_escape(&root.to_string_lossy())
    )
}

/// The release relay is GUI-subsystem, so the task action runs it directly
/// without a console window. Only the relay starts at logon: the container
/// belongs to `apply`, not to boot.
pub fn task_xml_startup(root: &Path, sid: &str) -> String {
    let relay = root.join("ntfy-relay.exe");
    let trigger =
        format!("<LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger>");
    task_header(
        "Starts the relay at logon.",
        STARTUP_TASK,
        sid,
        &trigger,
        &exec_action(&relay, "ensure", root),
    )
}

fn unit_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn unit_header(description: &str, root: &Path) -> String {
    format!(
        "[Unit]\nDescription={description}\n\n[Service]\nType=oneshot\nWorkingDirectory={}\n",
        unit_path(root)
    )
}

pub fn unit_startup_service(root: &Path) -> String {
    format!(
        "{}ExecStart=\"{}\" ensure\n\n[Install]\nWantedBy=default.target\n",
        unit_header("Start the ntfy relay at login.", root),
        unit_path(&root.join("ntfy-relay"))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::FakeRunner;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let base = std::env::temp_dir().join("ntfy-deploy-install-tests");
            let dir = base.join(format!("{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn release(scratch: &Scratch, bytes: &[u8]) -> (PathBuf, PathBuf) {
        let source = scratch.path().join("release");
        let root = scratch.path().join("root");
        fs::create_dir_all(&source).unwrap();
        for stem in BINARIES {
            fs::write(source.join(format!("{stem}.exe")), bytes).unwrap();
        }
        (source, root)
    }

    fn paths(source: PathBuf, root: PathBuf, _scratch: &Scratch) -> InstallPaths {
        InstallPaths {
            root,
            source,
            unit_dir: None,
            user_base: None,
        }
    }

    fn windows_runner() -> FakeRunner {
        let runner = FakeRunner::new();
        runner.set_stdout("whoami", "\"BOX\\user\",\"S-1-5-21-1-2-3-1001\"\n");
        runner.set_stdout(
            "where",
            "C:\\Program Files\\Docker\\Docker\\resources\\bin\\docker.exe\n",
        );
        runner.set_stdout("ensure", "running pid=42\n");
        runner.set_stdout("stop", "");
        runner
    }

    #[test]
    fn binary_names_follow_the_platform() {
        assert_eq!(
            binary_name(Platform::Windows, "ntfy-relay"),
            "ntfy-relay.exe"
        );
        assert_eq!(binary_name(Platform::Linux, "ntfy-relay"), "ntfy-relay");
        assert_eq!(
            previous_name(Platform::Windows, "ntfy-relay.exe"),
            "ntfy-relay.previous.exe"
        );
        assert_eq!(
            previous_name(Platform::Linux, "ntfy-relay"),
            "ntfy-relay.previous"
        );
    }

    #[test]
    fn acl_containment_follows_the_platform_case_rule() {
        assert!(is_under(
            Platform::Windows,
            Path::new("c:/work/appdata/local/ntfy-relay"),
            Path::new("C:/Work/AppData/Local")
        ));
        assert!(!is_under(
            Platform::Windows,
            Path::new("C:/Work/app-other/ntfy-relay"),
            Path::new("C:/Work/app")
        ));
        assert!(!is_under(
            Platform::Linux,
            Path::new("/srv/app-other/ntfy-relay"),
            Path::new("/srv/app")
        ));
    }

    #[test]
    fn a_root_outside_the_per_user_folder_is_reported() {
        let scratch = Scratch::new("acl-root");
        let (source, root) = release(&scratch, b"one");
        let mut paths = paths(source, root, &scratch);
        paths.user_base = Some(scratch.path().to_path_buf());
        let inside = install(&windows_runner(), Platform::Windows, &paths, true).unwrap();
        assert!(!inside
            .lines
            .iter()
            .any(|line| line.starts_with("warning: root is outside")));

        paths.user_base = Some(scratch.path().join("profile"));
        let outside = install(&windows_runner(), Platform::Windows, &paths, true).unwrap();
        assert!(outside
            .lines
            .iter()
            .any(|line| line.starts_with("warning: root is outside")));
    }

    #[test]
    fn the_default_root_follows_the_platform() {
        let overlay = std::ffi::OsStr::new(r"C:\custom");
        assert_eq!(
            default_root(
                Platform::Windows,
                Some(overlay),
                Some(std::ffi::OsStr::new(r"C:\la")),
                None
            ),
            Some(PathBuf::from(overlay))
        );
        assert_eq!(
            default_root(
                Platform::Windows,
                None,
                Some(std::ffi::OsStr::new(r"C:\la")),
                None
            ),
            Some(PathBuf::from(r"C:\la").join("ntfy-relay"))
        );
        assert_eq!(
            default_root(
                Platform::Linux,
                None,
                None,
                Some(std::ffi::OsStr::new("/home/user"))
            ),
            Some(
                PathBuf::from("/home/user")
                    .join(".local")
                    .join("share")
                    .join("ntfy-relay")
            )
        );
        assert_eq!(default_root(Platform::Windows, None, None, None), None);
    }

    #[test]
    fn a_missing_release_file_refuses_before_any_write() {
        let scratch = Scratch::new("missing");
        let (source, root) = release(&scratch, b"one");
        fs::remove_file(source.join("ntfy-auth.exe")).unwrap();
        let runner = windows_runner();
        let error = install(
            &runner,
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
        )
        .unwrap_err();
        assert!(error.to_string().contains("ntfy-auth.exe is missing"));
        assert!(!root.exists());
        assert!(runner.calls().is_empty());
    }

    #[test]
    fn an_identical_install_keeps_the_files_and_restarts_the_relay() {
        let scratch = Scratch::new("identical");
        let (source, root) = release(&scratch, b"one");
        let runner = windows_runner();
        install(
            &runner,
            Platform::Windows,
            &paths(source.clone(), root.clone(), &scratch),
            false,
        )
        .unwrap();
        let runner = windows_runner();
        runner.set_stdout(
            "reg",
            &format!("    NTFY_RELAY_HOME    REG_SZ    {}\n", root.display()),
        );
        let report = install(
            &runner,
            Platform::Windows,
            &paths(source, root, &scratch),
            false,
        )
        .unwrap();
        assert!(report
            .lines
            .contains(&"install: kept ntfy-relay.exe".to_string()));
        assert!(report.lines.contains(&"result: installed".to_string()));
        assert!(runner.calls().iter().all(|(program, _)| program != "setx"));
        let calls = runner.calls();
        assert!(calls
            .iter()
            .any(|(program, args)| program.ends_with("ntfy-admin.exe") && args[0] == "stop"));
        assert!(calls
            .iter()
            .any(|(program, args)| program.ends_with("ntfy-relay.exe") && args[0] == "ensure"));
    }

    #[test]
    fn a_changed_relay_is_kept_as_previous_and_restarted() {
        let scratch = Scratch::new("changed");
        let (source, root) = release(&scratch, b"one");
        let runner = windows_runner();
        install(
            &runner,
            Platform::Windows,
            &paths(source.clone(), root.clone(), &scratch),
            false,
        )
        .unwrap();
        for stem in BINARIES {
            fs::write(source.join(format!("{stem}.exe")), b"two").unwrap();
        }
        let runner = windows_runner();
        let report = install(
            &runner,
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
        )
        .unwrap();
        assert_eq!(fs::read(root.join("ntfy-relay.exe")).unwrap(), b"two");
        assert_eq!(
            fs::read(root.join("ntfy-relay.previous.exe")).unwrap(),
            b"one"
        );
        assert!(report
            .lines
            .iter()
            .any(|line| line == "relay: running pid=42"));
        let calls = runner.calls();
        assert!(calls
            .iter()
            .any(|(program, args)| program.ends_with("ntfy-admin.exe") && args[0] == "stop"));
        assert!(calls
            .iter()
            .any(|(program, args)| program.ends_with("ntfy-relay.exe") && args[0] == "ensure"));
    }

    #[test]
    fn a_failed_copy_restores_the_outgoing_image() {
        let scratch = Scratch::new("restore");
        let source = scratch.path().join("source");
        let target = scratch.path().join("target");
        let previous = scratch.path().join("previous");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("ntfy-relay.exe"), b"new").unwrap();
        fs::write(&target, b"old").unwrap();
        fs::write(&previous, b"older").unwrap();
        fs::remove_dir_all(&source).unwrap();
        assert!(place(&source.join("ntfy-relay.exe"), &target, &previous).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old");
    }

    #[test]
    fn missing_configs_are_written_and_existing_ones_kept() {
        let scratch = Scratch::new("configs");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(RELAY_CONFIG), b"{\"keep\":true}\n").unwrap();
        let runner = windows_runner();
        let report = install(
            &runner,
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
        )
        .unwrap();
        assert_eq!(
            fs::read(root.join(RELAY_CONFIG)).unwrap(),
            b"{\"keep\":true}\n"
        );
        assert!(report
            .lines
            .contains(&"config: kept ntfy-relay.json".to_string()));
        let auth = fs::read_to_string(root.join(AUTH_CONFIG)).unwrap();
        assert!(report
            .lines
            .contains(&"config: written ntfy-auth.json".to_string()));
        let value: serde_json::Value = serde_json::from_str(&auth).unwrap();
        assert_eq!(value["user"], "phone");
        assert_eq!(value["topic"], "*");
        assert_eq!(value["permission"], "rw");
        assert!(value.get("container").is_none());
        assert_eq!(value["native"]["binary"], "native/ntfy.exe");
    }

    #[test]
    fn a_fresh_install_writes_the_bootstrap_server_config() {
        let scratch = Scratch::new("bootstrap");
        let (source, root) = release(&scratch, b"one");
        let report = install(
            &windows_runner(),
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
        )
        .unwrap();
        assert!(report
            .lines
            .contains(&"native: wrote server.yml".to_string()));
        let data = root.join(NATIVE_DATA_DIR);
        let text = fs::read_to_string(data.join("server.yml")).unwrap();
        assert!(text.contains("listen-http: \"127.0.0.1:8811\"\n"), "{text}");
        assert!(
            text.contains(&format!(
                "auth-file: '{}'\n",
                data.join("auth.db").display()
            )),
            "{text}"
        );
        assert!(text.contains("auth-default-access: deny-all\n"), "{text}");
        assert!(text.contains("enable-signup: false\n"), "{text}");
        assert!(!text.contains("\nbase-url:"), "{text}");
        assert!(!text.contains("attachment-"), "{text}");
    }

    #[test]
    fn a_fresh_dry_run_plans_the_server_config_and_writes_nothing() {
        let scratch = Scratch::new("bootstrap-dry");
        let (source, root) = release(&scratch, b"one");
        let report = install(
            &windows_runner(),
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            true,
        )
        .unwrap();
        assert!(report
            .lines
            .contains(&"native: would write server.yml".to_string()));
        assert!(!root
            .join(NATIVE_DIR)
            .join("data")
            .join("server.yml")
            .exists());
    }

    #[test]
    fn the_bootstrap_server_config_follows_the_relay_config() {
        let scratch = Scratch::new("bootstrap-custom");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join(RELAY_CONFIG),
            br#"{"ntfy":{"server":"http://127.0.0.1:18811","native":{"dataDir":"custom/data"}}}"#,
        )
        .unwrap();
        let report = install(
            &windows_runner(),
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
        )
        .unwrap();
        assert!(report
            .lines
            .contains(&"native: wrote server.yml".to_string()));
        let data = root.join("custom/data");
        let text = fs::read_to_string(data.join("server.yml")).unwrap();
        assert!(
            text.contains("listen-http: \"127.0.0.1:18811\"\n"),
            "{text}"
        );
        assert!(
            text.contains(&format!(
                "auth-file: '{}'\n",
                data.join("auth.db").display()
            )),
            "{text}"
        );
    }

    #[test]
    fn an_unparsable_relay_config_warns_and_the_install_still_starts() {
        let scratch = Scratch::new("bootstrap-bad");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(RELAY_CONFIG), b"not json").unwrap();
        let runner = windows_runner();
        let report = install(
            &runner,
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
        )
        .unwrap();
        assert!(
            report
                .lines
                .iter()
                .any(|line| line.contains("warning: native:")
                    && line.contains("server.yml not written")),
            "{:?}",
            report.lines
        );
        assert!(!root
            .join(NATIVE_DIR)
            .join("data")
            .join("server.yml")
            .exists());
        assert!(runner
            .calls()
            .iter()
            .any(|(program, args)| { program.ends_with("ntfy-relay.exe") && args[0] == "ensure" }));
    }

    #[test]
    fn a_container_root_gets_no_server_config() {
        let scratch = Scratch::new("bootstrap-container");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join(RELAY_CONFIG),
            br#"{"ntfy":{"server":"http://127.0.0.1:8810"}}"#,
        )
        .unwrap();
        let report = install(
            &windows_runner(),
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
        )
        .unwrap();
        assert!(!report
            .lines
            .iter()
            .any(|line| line == "native: wrote server.yml"));
        assert!(!root
            .join(NATIVE_DIR)
            .join("data")
            .join("server.yml")
            .exists());
    }

    fn write_container_configs(root: &Path) {
        let relay = serde_json::json!({
            "enabled": true,
            "ntfy": {
                "server": "http://127.0.0.1:8810",
                "tokenFile": "ntfy-token.txt",
                "replayWindowMinutes": 60,
                "maxMessageBytes": 16384
            },
            "projectRoots": ["C:\\Users\\user\\ocdev"],
            "outbound": { "enabled": true }
        });
        fs::write(root.join(RELAY_CONFIG), relay.to_string()).unwrap();
        fs::write(
            root.join(AUTH_CONFIG),
            r#"{"version":1,"container":"ntfy","user":"phone","topic":"*","permission":"rw","tokenLabel":"owner","tokenFile":"ntfy-token.txt"}"#,
        )
        .unwrap();
    }

    #[test]
    fn the_migration_moves_a_container_root_to_native_and_keeps_its_keys() {
        let scratch = Scratch::new("migrate");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        write_container_configs(&root);
        let runner = windows_runner();
        let report = install_migrating(
            &runner,
            Platform::Windows,
            &paths(source.clone(), root.clone(), &scratch),
            false,
            false,
        )
        .unwrap();
        assert!(report
            .lines
            .contains(&"config: migrated ntfy-relay.json".to_string()));
        assert!(report
            .lines
            .contains(&"config: migrated ntfy-auth.json".to_string()));

        let relay: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join(RELAY_CONFIG)).unwrap()).unwrap();
        assert_eq!(relay["ntfy"]["server"], "http://127.0.0.1:8811");
        assert_eq!(relay["ntfy"]["native"]["binary"], "native/ntfy.exe");
        assert_eq!(relay["ntfy"]["native"]["dataDir"], "native/data");
        assert_eq!(relay["ntfy"]["tokenFile"], "ntfy-token.txt");
        assert_eq!(relay["ntfy"]["maxMessageBytes"], 16384);
        assert_eq!(relay["front"]["listen"], "[::1]:8810");
        assert_eq!(
            relay["projectRoots"],
            serde_json::json!(["C:\\Users\\user\\ocdev"])
        );
        assert_eq!(relay["outbound"]["enabled"], true);

        let auth: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join(AUTH_CONFIG)).unwrap()).unwrap();
        assert!(auth.get("container").is_none());
        assert_eq!(auth["native"]["binary"], "native/ntfy.exe");
        assert_eq!(auth["native"]["config"], "native/data/server.yml");
        assert_eq!(auth["user"], "phone");
        assert_eq!(auth["tokenLabel"], "owner");
        assert_eq!(auth["tokenFile"], "ntfy-token.txt");
        let server =
            fs::read_to_string(root.join(NATIVE_DIR).join("data").join("server.yml")).unwrap();
        assert!(
            server.contains("listen-http: \"127.0.0.1:8811\"\n"),
            "{server}"
        );
        assert!(
            server.contains("auth-default-access: deny-all\n"),
            "{server}"
        );

        let again = install_migrating(
            &runner,
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
            false,
        )
        .unwrap();
        assert!(again
            .lines
            .contains(&"config: kept ntfy-relay.json".to_string()));
        assert!(again
            .lines
            .contains(&"config: kept ntfy-auth.json".to_string()));
    }

    #[test]
    fn a_dry_run_migration_writes_nothing() {
        let scratch = Scratch::new("migrate-dry");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        write_container_configs(&root);
        let relay_before = fs::read(root.join(RELAY_CONFIG)).unwrap();
        let auth_before = fs::read(root.join(AUTH_CONFIG)).unwrap();
        let report = install_migrating(
            &windows_runner(),
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
            true,
        )
        .unwrap();
        assert!(report
            .lines
            .contains(&"config: would migrate ntfy-relay.json".to_string()));
        assert!(report
            .lines
            .contains(&"config: would migrate ntfy-auth.json".to_string()));
        assert!(report
            .lines
            .contains(&"native: would write server.yml".to_string()));
        assert_eq!(fs::read(root.join(RELAY_CONFIG)).unwrap(), relay_before);
        assert_eq!(fs::read(root.join(AUTH_CONFIG)).unwrap(), auth_before);
        assert!(!root
            .join(NATIVE_DIR)
            .join("data")
            .join("server.yml")
            .exists());
    }

    #[test]
    fn a_null_native_block_gains_the_native_block_on_migration() {
        let scratch = Scratch::new("migrate-null-native");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        write_container_configs(&root);
        let mut relay: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join(RELAY_CONFIG)).unwrap()).unwrap();
        relay["ntfy"]["native"] = serde_json::Value::Null;
        fs::write(root.join(RELAY_CONFIG), relay.to_string()).unwrap();
        let mut auth: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join(AUTH_CONFIG)).unwrap()).unwrap();
        auth["native"] = serde_json::Value::Null;
        fs::write(root.join(AUTH_CONFIG), auth.to_string()).unwrap();

        let report = install_migrating(
            &windows_runner(),
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
            false,
        )
        .unwrap();
        assert!(report
            .lines
            .contains(&"config: migrated ntfy-relay.json".to_string()));
        assert!(report
            .lines
            .contains(&"config: migrated ntfy-auth.json".to_string()));
        let relay: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join(RELAY_CONFIG)).unwrap()).unwrap();
        assert_eq!(relay["ntfy"]["server"], "http://127.0.0.1:8811");
        assert_eq!(relay["ntfy"]["native"]["binary"], "native/ntfy.exe");
        assert_eq!(relay["ntfy"]["native"]["dataDir"], "native/data");
        assert_eq!(relay["ntfy"]["native"]["idleMinutes"], 35);
        let auth: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join(AUTH_CONFIG)).unwrap()).unwrap();
        assert!(auth.get("container").is_none());
        assert_eq!(auth["native"]["binary"], "native/ntfy.exe");
        assert_eq!(auth["native"]["config"], "native/data/server.yml");
    }

    #[test]
    fn a_real_native_block_is_kept_verbatim_on_migration() {
        let scratch = Scratch::new("migrate-native-kept");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        let relay = "{\n  \"ntfy\": {\n    \"server\": \"http://127.0.0.1:8811\",\n    \"native\": {\"binary\": \"custom/ntfy\", \"dataDir\": \"custom/data\", \"idleMinutes\": 5}\n  },\n  \"projectRoots\": []\n}\n";
        let auth = r#"{"version":1,"native":{"binary":"custom/ntfy","config":"custom/server.yml"},"user":"phone","topic":"*","permission":"rw","tokenLabel":"owner","tokenFile":"ntfy-token.txt"}"#;
        fs::write(root.join(RELAY_CONFIG), relay).unwrap();
        fs::write(root.join(AUTH_CONFIG), auth).unwrap();

        let report = install_migrating(
            &windows_runner(),
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
            false,
        )
        .unwrap();
        assert!(report
            .lines
            .contains(&"config: kept ntfy-relay.json".to_string()));
        assert!(report
            .lines
            .contains(&"config: kept ntfy-auth.json".to_string()));
        assert_eq!(fs::read_to_string(root.join(RELAY_CONFIG)).unwrap(), relay);
        assert_eq!(fs::read_to_string(root.join(AUTH_CONFIG)).unwrap(), auth);
    }

    #[test]
    fn a_malformed_config_stops_the_migration() {
        let scratch = Scratch::new("migrate-bad");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(RELAY_CONFIG), b"not json").unwrap();
        let error = install_migrating(
            &windows_runner(),
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
            false,
        )
        .unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(error.to_string().contains("not valid JSON"), "{error}");
        assert_eq!(fs::read(root.join(RELAY_CONFIG)).unwrap(), b"not json");
    }

    #[test]
    fn the_default_config_loads_in_the_relay() {
        for platform in [Platform::Windows, Platform::Linux] {
            let text = relay_config_text(platform);
            let config = ntfy_relay_core::config::load_config_from_text(
                &text,
                Some(Path::new("config/ntfy-relay.json")),
                Path::new("/home/user"),
            )
            .unwrap();
            assert_eq!(config.ntfy.server, "http://127.0.0.1:8811");
            let native = config.ntfy.native.expect("native");
            assert_eq!(native.data_dir, Path::new("config").join("native/data"));
            assert_eq!(native.idle_minutes, 35);
            assert_eq!(config.front.expect("front").listen, front_listen(platform));
        }
    }

    #[test]
    fn a_migrated_live_config_loads_in_the_relay() {
        let scratch = Scratch::new("migrate-load");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        write_container_configs(&root);
        install_migrating(
            &windows_runner(),
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
            false,
        )
        .unwrap();
        let text = fs::read_to_string(root.join(RELAY_CONFIG)).unwrap();
        let config = ntfy_relay_core::config::load_config_from_text(
            &text,
            Some(&root.join(RELAY_CONFIG)),
            scratch.path(),
        )
        .unwrap();
        assert_eq!(config.ntfy.server, "http://127.0.0.1:8811");
        assert_eq!(
            config.ntfy.native.expect("native").binary,
            root.join("native/ntfy.exe")
        );
        assert_eq!(config.front.expect("front").listen, "[::1]:8810");
        assert_eq!(config.project_roots.len(), 1);
    }

    #[test]
    fn the_default_relay_config_is_native_and_serves_no_topics() {
        let value: serde_json::Value =
            serde_json::from_str(&relay_config_text(Platform::Windows)).unwrap();
        assert_eq!(value["ntfy"]["server"], "http://127.0.0.1:8811");
        assert_eq!(value["ntfy"]["native"]["binary"], "native/ntfy.exe");
        assert_eq!(value["ntfy"]["native"]["dataDir"], "native/data");
        assert_eq!(value["ntfy"]["native"]["idleMinutes"], 35);
        assert_eq!(value["front"]["listen"], "[::1]:8810");
        assert_eq!(value["projectRoots"], serde_json::json!([]));
        assert_eq!(value["outbound"]["enabled"], true);

        let linux: serde_json::Value =
            serde_json::from_str(&relay_config_text(Platform::Linux)).unwrap();
        assert_eq!(linux["ntfy"]["native"]["binary"], "native/ntfy");
        assert_eq!(linux["front"]["listen"], "127.0.0.1:8810");
    }

    #[test]
    fn the_default_auth_config_names_the_native_binary() {
        for (platform, binary) in [
            (Platform::Windows, "native/ntfy.exe"),
            (Platform::Linux, "native/ntfy"),
        ] {
            let value: serde_json::Value =
                serde_json::from_str(&auth_config_text(platform)).unwrap();
            assert!(value.get("container").is_none());
            assert_eq!(value["native"]["binary"], binary);
            assert_eq!(value["native"]["config"], "native/data/server.yml");
            assert_eq!(value["user"], "phone");
            assert_eq!(value["topic"], "*");
            assert_eq!(value["permission"], "rw");
            assert_eq!(value["tokenFile"], "ntfy-token.txt");
        }
    }

    #[test]
    fn the_startup_task_runs_ensure_directly() {
        let root = PathBuf::from(r"C:\relay");
        let xml = task_xml_startup(&root, "S-1-5-21-1");
        assert!(xml.contains("<LogonTrigger>"));
        assert!(xml.contains("<UserId>S-1-5-21-1</UserId></LogonTrigger>"));
        assert!(xml.contains(&format!(
            "<Command>{}</Command>",
            root.join("ntfy-relay.exe").display()
        )));
        assert!(xml.contains("<Arguments>ensure</Arguments>"));
        assert!(xml.contains("<Description>Starts the relay at logon.</Description>"));
        assert!(!xml.contains("Docker"));
    }

    #[test]
    fn a_path_with_xml_characters_is_escaped() {
        let root = PathBuf::from("/srv/a&b/<relay>");
        let xml = task_xml_startup(&root, "S-1-5-21-1");
        let escaped = root
            .to_string_lossy()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        assert!(xml.contains(&escaped), "{xml}");
    }

    #[test]
    fn a_stuck_stop_is_force_killed_from_the_endpoint_pid() {
        let scratch = Scratch::new("stuck");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("ntfy-relay-endpoint.json"),
            "{\"pid\":4242,\"port\":1,\"token\":\"x\"}\n",
        )
        .unwrap();
        let runner = windows_runner();
        runner.fail_on("stop", 1);
        runner.set_stdout(
            "powershell",
            &format!("{}\n", root.join("ntfy-relay.exe").display()),
        );
        let report = install(
            &runner,
            Platform::Windows,
            &paths(source, root, &scratch),
            false,
        )
        .unwrap();
        assert!(report.lines.contains(&"result: installed".to_string()));
        let calls = runner.calls();
        let kill = calls
            .iter()
            .find(|(program, _)| program == "taskkill")
            .expect("taskkill");
        assert_eq!(
            kill.1,
            vec!["/F".to_string(), "/PID".to_string(), "4242".to_string()]
        );
    }

    #[test]
    fn a_stale_endpoint_pid_is_not_killed() {
        let scratch = Scratch::new("stale");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("ntfy-relay-endpoint.json"),
            "{\"pid\":4242,\"port\":1,\"token\":\"x\"}\n",
        )
        .unwrap();
        let runner = windows_runner();
        runner.fail_on("stop", 3);
        let report = install(
            &runner,
            Platform::Windows,
            &paths(source, root, &scratch),
            false,
        )
        .unwrap();
        assert!(report.lines.contains(&"result: installed".to_string()));
        assert!(
            !runner
                .calls()
                .iter()
                .any(|(program, _)| program == "taskkill"),
            "no relay answered, so the pid cannot be trusted"
        );
    }

    #[test]
    fn a_stuck_stop_with_a_foreign_pid_is_not_killed() {
        let scratch = Scratch::new("foreign");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("ntfy-relay-endpoint.json"),
            "{\"pid\":4242,\"port\":1,\"token\":\"x\"}\n",
        )
        .unwrap();
        let runner = windows_runner();
        runner.fail_on("stop", 1);
        runner.set_stdout("powershell", "C:\\Windows\\System32\\notepad.exe\n");
        let report = install(
            &runner,
            Platform::Windows,
            &paths(source, root, &scratch),
            false,
        )
        .unwrap();
        assert!(report
            .lines
            .contains(&"stop: not killed, endpoint stale".to_string()));
        assert!(
            !runner
                .calls()
                .iter()
                .any(|(program, _)| program == "taskkill"),
            "a pid that does not run the root relay must not be killed"
        );
    }

    #[test]
    fn a_failed_copy_leaves_the_old_image_in_place() {
        let scratch = Scratch::new("place-fail");
        let dir = scratch.path();
        let target = dir.join("ntfy-relay.exe");
        fs::write(&target, b"old").unwrap();
        let previous = dir.join("ntfy-relay.previous.exe");
        let source = dir.join("source-dir");
        fs::create_dir_all(&source).unwrap();
        let result = place(&source, &target, &previous);
        assert!(result.is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old");
        assert!(!staged_path(&target).exists());
    }

    #[test]
    fn remove_deletes_a_stale_staged_image() {
        let scratch = Scratch::new("staged-remove");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        let staged = root.join("ntfy-relay.exe.new");
        fs::write(&staged, b"partial").unwrap();
        let runner = windows_runner();
        let report = remove(
            &runner,
            Platform::Windows,
            &paths(source, root, &scratch),
            false,
        )
        .unwrap();
        assert!(!staged.exists());
        assert!(report
            .lines
            .contains(&"remove: deleted ntfy-relay.exe.new".to_string()));
    }

    #[test]
    fn the_endpoint_pid_is_read_from_the_runtime_file() {
        let scratch = Scratch::new("endpoint");
        let root = scratch.path();
        fs::write(
            root.join("ntfy-relay-endpoint.json"),
            "{\"pid\":77,\"port\":5000,\"token\":\"t\"}\n",
        )
        .unwrap();
        assert_eq!(endpoint_pid(root), Some(77));
        fs::write(root.join("ntfy-relay-endpoint.json"), "not json").unwrap();
        assert_eq!(endpoint_pid(root), None);
    }

    #[test]
    fn the_task_file_is_utf16le_with_a_bom() {
        let bytes = encode_task("A\u{e9}");
        assert_eq!(&bytes[..2], &[0xFF, 0xFE]);
        assert_eq!(&bytes[2..], &[0x41, 0x00, 0xE9, 0x00]);
    }

    #[test]
    fn the_linux_startup_unit_names_the_root_and_the_command() {
        let root = PathBuf::from("/home/user/.local/share/ntfy-relay");
        let startup = unit_startup_service(&root);
        assert!(startup.contains("WorkingDirectory=/home/user/.local/share/ntfy-relay"));
        assert!(!startup.contains("apply"));
        assert!(startup.contains("\"/home/user/.local/share/ntfy-relay/ntfy-relay\" ensure"));
        assert!(startup.contains("WantedBy=default.target"));
    }

    #[test]
    fn a_whoami_row_yields_the_sid() {
        let text = "\"DESKTOP-1\\user\",\"S-1-5-21-2929337068-1001\"\n";
        assert_eq!(parse_sid(text).as_deref(), Some("S-1-5-21-2929337068-1001"));
        assert_eq!(parse_sid("nonsense"), None);
    }

    #[test]
    fn where_output_yields_the_first_path() {
        let text = "C:\\Program Files\\Docker\\Docker\\resources\\bin\\docker.exe\r\nC:\\other\\docker.exe\r\n";
        assert_eq!(
            parse_where(text),
            Some(PathBuf::from(
                "C:\\Program Files\\Docker\\Docker\\resources\\bin\\docker.exe"
            ))
        );
        assert_eq!(parse_where(""), None);
    }

    #[test]
    fn an_existing_variable_is_kept() {
        let scratch = Scratch::new("env");
        let (source, root) = release(&scratch, b"one");
        let runner = windows_runner();
        runner.set_stdout(
            "reg",
            &format!("    NTFY_RELAY_HOME    REG_SZ    {}\n", root.display()),
        );
        let report = install(
            &runner,
            Platform::Windows,
            &paths(source, root, &scratch),
            false,
        )
        .unwrap();
        assert!(report
            .lines
            .contains(&"env: kept NTFY_RELAY_HOME".to_string()));
        assert!(runner.calls().iter().all(|(program, _)| program != "setx"));
    }

    #[test]
    fn a_sibling_prefix_is_not_the_configured_variable() {
        let scratch = Scratch::new("env-prefix");
        let (source, root) = release(&scratch, b"one");
        let runner = windows_runner();
        runner.set_stdout(
            "reg",
            &format!("    NTFY_RELAY_HOME    REG_SZ    {}-old\n", root.display()),
        );
        let report = install(
            &runner,
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
        )
        .unwrap();
        assert!(report
            .lines
            .contains(&"env: set NTFY_RELAY_HOME".to_string()));
        let calls = runner.calls();
        let setx = calls.iter().find(|(program, _)| program == "setx").unwrap();
        assert_eq!(setx.1[1], root.display().to_string());
    }

    #[test]
    fn the_registry_value_is_read_exactly() {
        let text = "\r\nHKEY_CURRENT_USER\\Environment\r\n    NTFY_RELAY_HOME    REG_EXPAND_SZ    C:\\A B\\relay;C:\\other\r\n\r\n";
        assert_eq!(
            registry_value(text, "NTFY_RELAY_HOME"),
            Some("C:\\A B\\relay;C:\\other")
        );
        assert_eq!(registry_value(text, "OTHER"), None);
        assert_eq!(
            registry_value("    NTFY_RELAY_HOME    REG_SZ\r\n", "NTFY_RELAY_HOME"),
            Some("")
        );
    }

    #[test]
    fn a_missing_variable_is_set_once() {
        let scratch = Scratch::new("setenv");
        let (source, root) = release(&scratch, b"one");
        let expected = root.display().to_string();
        let runner = windows_runner();
        runner.fail_on("reg", 1);
        let report = install(
            &runner,
            Platform::Windows,
            &paths(source, root, &scratch),
            false,
        )
        .unwrap();
        assert!(report
            .lines
            .contains(&"env: set NTFY_RELAY_HOME".to_string()));
        let calls = runner.calls();
        let setx = calls.iter().find(|(program, _)| program == "setx").unwrap();
        assert_eq!(setx.1[0], "NTFY_RELAY_HOME");
        assert_eq!(setx.1[1], expected);
    }

    #[test]
    fn a_dry_run_changes_nothing() {
        let scratch = Scratch::new("dry");
        let (source, root) = release(&scratch, b"one");
        let paths = paths(source, root.clone(), &scratch);
        let runner = windows_runner();
        runner.fail_on("reg", 1);
        let report = install(&runner, Platform::Windows, &paths, true).unwrap();
        assert!(!root.exists());
        assert!(report
            .lines
            .iter()
            .any(|line| line.starts_with("install: would place")));
        assert!(report
            .lines
            .contains(&"task: would register ntfy-relay-startup".to_string()));
        assert!(report.lines.contains(&"result: planned".to_string()));
        assert!(runner.calls().iter().all(|(program, _)| program != "setx"));
        assert!(runner
            .calls()
            .iter()
            .all(|(program, _)| program != "schtasks"));
    }

    #[test]
    fn a_startup_task_for_another_root_is_kept() {
        let scratch = Scratch::new("task-other-root");
        let root = scratch.path().join("root");
        let runner = FakeRunner::new();
        runner.set_stdout(
            "schtasks",
            "<Task><Actions><Exec><Command>C:\\other\\ntfy-relay.exe</Command></Exec></Actions></Task>",
        );
        let mut report = InstallReport { lines: Vec::new() };
        delete_task(&runner, STARTUP_TASK, &root, false, &mut report).unwrap();
        assert!(
            report.lines.iter().any(|line| line.contains("task: kept")),
            "{:?}",
            report.lines
        );
        assert!(runner
            .calls()
            .iter()
            .all(|(program, args)| !(program == "schtasks" && args[0] == "/Delete")));
    }

    #[test]
    fn a_legacy_watchdog_task_for_this_root_is_deleted() {
        let scratch = Scratch::new("legacy-task");
        let root = scratch.path().join("root");
        let runner = FakeRunner::new();
        let xml = format!(
            "<Task><Actions><Exec><Command>{}</Command><Arguments>ensure</Arguments></Exec></Actions></Task>",
            root.join("ntfy-relay.exe").display()
        );
        runner.set_stdout("schtasks", &xml);
        let mut report = InstallReport { lines: Vec::new() };
        remove_legacy_watchdog_task(&runner, &root, false, &mut report).unwrap();
        assert!(report
            .lines
            .contains(&"task: deleted ntfy-relay-watchdog (legacy)".to_string()));
        assert!(runner.calls().iter().any(|(program, args)| {
            program == "schtasks" && args[0] == "/Delete" && args[2] == LEGACY_WATCHDOG_TASK
        }));
    }

    #[test]
    fn a_legacy_watchdog_task_for_another_root_is_kept() {
        let scratch = Scratch::new("legacy-task-other");
        let root = scratch.path().join("root");
        let runner = FakeRunner::new();
        runner.set_stdout(
            "schtasks",
            "<Task><Actions><Exec><Command>C:\\other\\ntfy-relay.exe</Command></Exec></Actions></Task>",
        );
        let mut report = InstallReport { lines: Vec::new() };
        remove_legacy_watchdog_task(&runner, &root, false, &mut report).unwrap();
        assert!(report
            .lines
            .contains(&"task: kept ntfy-relay-watchdog (another root)".to_string()));
        assert!(runner
            .calls()
            .iter()
            .all(|(program, args)| !(program == "schtasks" && args[0] == "/Delete")));
    }

    #[test]
    fn an_older_vbs_watchdog_task_for_this_root_is_deleted() {
        let scratch = Scratch::new("legacy-vbs");
        let root = scratch.path().join("root");
        let runner = FakeRunner::new();
        let xml = format!(
            "<Task><Actions><Exec><Command>wscript.exe</Command><Arguments>//nologo \"{}\"</Arguments></Exec></Actions></Task>",
            root.join("relay-windows").join("relay-watchdog.vbs").display()
        );
        runner.set_stdout("schtasks", &xml);
        let mut report = InstallReport { lines: Vec::new() };
        remove_legacy_watchdog_task(&runner, &root, false, &mut report).unwrap();
        assert!(report
            .lines
            .contains(&"task: deleted ntfy-relay-watchdog (legacy)".to_string()));
    }

    #[test]
    fn a_legacy_watchdog_task_dry_run_issues_no_command() {
        let scratch = Scratch::new("legacy-task-dry");
        let root = scratch.path().join("root");
        let runner = FakeRunner::new();
        let mut report = InstallReport { lines: Vec::new() };
        remove_legacy_watchdog_task(&runner, &root, true, &mut report).unwrap();
        assert!(runner.calls().is_empty());
        assert!(report
            .lines
            .contains(&"task: would delete ntfy-relay-watchdog (legacy, if present)".to_string()));
    }

    #[test]
    fn legacy_watchdog_units_for_this_root_are_removed() {
        let scratch = Scratch::new("legacy-units");
        let unit_dir = scratch.path().join("units");
        let root = scratch.path().join("root");
        fs::create_dir_all(&unit_dir).unwrap();
        fs::write(
            unit_dir.join(LEGACY_WATCHDOG_SERVICE),
            format!(
                "[Service]\nExecStart={}/ntfy-relay ensure\n",
                root.display()
            ),
        )
        .unwrap();
        fs::write(
            unit_dir.join(LEGACY_WATCHDOG_TIMER),
            "[Timer]\nOnUnitActiveSec=5min\n",
        )
        .unwrap();
        let runner = FakeRunner::new();
        let mut report = InstallReport { lines: Vec::new() };
        remove_legacy_watchdog_units(
            &runner,
            &unit_dir,
            &root,
            SystemdState::Ready,
            false,
            &mut report,
        )
        .unwrap();
        assert!(!unit_dir.join(LEGACY_WATCHDOG_SERVICE).exists());
        assert!(!unit_dir.join(LEGACY_WATCHDOG_TIMER).exists());
        assert!(report
            .lines
            .contains(&"unit: deleted ntfy-relay-watchdog.service (legacy)".to_string()));
        assert!(
            runner
                .calls()
                .iter()
                .filter(|(program, args)| program == "systemctl"
                    && args.contains(&"disable".to_string()))
                .count()
                >= 2
        );
    }

    #[test]
    fn legacy_watchdog_units_for_another_root_are_kept() {
        let scratch = Scratch::new("legacy-units-other");
        let unit_dir = scratch.path().join("units");
        let root = scratch.path().join("root");
        fs::create_dir_all(&unit_dir).unwrap();
        fs::write(
            unit_dir.join(LEGACY_WATCHDOG_SERVICE),
            "[Service]\nExecStart=/other/ntfy-relay ensure\n",
        )
        .unwrap();
        fs::write(
            unit_dir.join(LEGACY_WATCHDOG_TIMER),
            "[Timer]\nOnUnitActiveSec=5min\n",
        )
        .unwrap();
        let runner = FakeRunner::new();
        let mut report = InstallReport { lines: Vec::new() };
        remove_legacy_watchdog_units(
            &runner,
            &unit_dir,
            &root,
            SystemdState::Ready,
            false,
            &mut report,
        )
        .unwrap();
        assert!(unit_dir.join(LEGACY_WATCHDOG_SERVICE).exists());
        assert!(unit_dir.join(LEGACY_WATCHDOG_TIMER).exists());
        assert!(report
            .lines
            .contains(&"unit: kept ntfy-relay-watchdog (another root)".to_string()));
        assert!(runner.calls().is_empty());
    }

    #[test]
    fn a_legacy_watchdog_task_with_a_sibling_prefix_root_is_kept() {
        let root = Path::new(r"C:\x\ntfy");
        let arguments = r#"<Task><Actions><Exec><Command>wscript.exe</Command><Arguments>//nologo "C:\x\ntfy-test\relay-windows\relay-watchdog.vbs"</Arguments></Exec></Actions></Task>"#;
        assert!(!task_names_root(arguments, root));
        let directory = r#"<Task><Actions><Exec><Command>C:\x\ntfy-test\ntfy-relay.exe</Command><WorkingDirectory>C:\x\ntfy-test</WorkingDirectory></Exec></Actions></Task>"#;
        assert!(!task_names_root(directory, root));
        let owned = r#"<Task><Actions><Exec><Command>wscript.exe</Command><Arguments>//nologo "C:\x\ntfy\relay-windows\relay-watchdog.vbs"</Arguments></Exec></Actions></Task>"#;
        assert!(task_names_root(owned, root));
    }

    #[test]
    fn a_task_with_a_quoted_root_path_containing_spaces_is_owned() {
        let root = Path::new(r"C:\A B\ntfy");
        let xml = r#"<Task><Actions><Exec><Command>wscript.exe</Command><Arguments>//nologo "C:\A B\ntfy\relay-windows\relay-watchdog.vbs"</Arguments></Exec></Actions></Task>"#;
        assert!(task_names_root(xml, root));
        let directory = r#"<Task><Actions><Exec><Command>C:\A B\ntfy\ntfy-relay.exe</Command><WorkingDirectory>C:\A B\ntfy</WorkingDirectory></Exec></Actions></Task>"#;
        assert!(task_names_root(directory, root));
    }

    #[test]
    fn a_legacy_watchdog_unit_with_a_sibling_prefix_root_is_kept() {
        let scratch = Scratch::new("legacy-units-prefix");
        let unit_dir = scratch.path().join("units");
        let root = PathBuf::from("/srv/relay");
        let other = PathBuf::from("/srv/relay-test");
        fs::create_dir_all(&unit_dir).unwrap();
        fs::write(
            unit_dir.join(LEGACY_WATCHDOG_SERVICE),
            format!(
                "[Service]\nExecStart={}/ntfy-relay ensure\n",
                other.display()
            ),
        )
        .unwrap();
        fs::write(
            unit_dir.join(LEGACY_WATCHDOG_TIMER),
            "[Timer]\nOnUnitActiveSec=5min\n",
        )
        .unwrap();
        let runner = FakeRunner::new();
        let mut report = InstallReport { lines: Vec::new() };
        remove_legacy_watchdog_units(
            &runner,
            &unit_dir,
            &root,
            SystemdState::Ready,
            false,
            &mut report,
        )
        .unwrap();
        assert!(unit_dir.join(LEGACY_WATCHDOG_SERVICE).exists());
        assert!(unit_dir.join(LEGACY_WATCHDOG_TIMER).exists());
        assert!(report
            .lines
            .contains(&"unit: kept ntfy-relay-watchdog (another root)".to_string()));
        assert!(runner.calls().is_empty());
    }

    #[test]
    fn a_legacy_watchdog_unit_path_with_spaces_is_owned() {
        let scratch = Scratch::new("legacy-units-spaces");
        let unit_dir = scratch.path().join("units");
        let root = scratch.path().join("relay root");
        fs::create_dir_all(&unit_dir).unwrap();
        fs::write(
            unit_dir.join(LEGACY_WATCHDOG_SERVICE),
            format!(
                "[Service]\nExecStart=\"{}/ntfy-relay\" ensure\n",
                unit_path(&root)
            ),
        )
        .unwrap();
        let runner = FakeRunner::new();
        let mut report = InstallReport { lines: Vec::new() };
        remove_legacy_watchdog_units(
            &runner,
            &unit_dir,
            &root,
            SystemdState::Ready,
            false,
            &mut report,
        )
        .unwrap();
        assert!(!unit_dir.join(LEGACY_WATCHDOG_SERVICE).exists());
        assert!(report
            .lines
            .contains(&"unit: deleted ntfy-relay-watchdog.service (legacy)".to_string()));
    }

    #[test]
    fn legacy_watchdog_units_dry_run_keep_the_files() {
        let scratch = Scratch::new("legacy-units-dry");
        let unit_dir = scratch.path().join("units");
        let root = scratch.path().join("root");
        fs::create_dir_all(&unit_dir).unwrap();
        fs::write(
            unit_dir.join(LEGACY_WATCHDOG_SERVICE),
            format!(
                "[Service]\nExecStart={}/ntfy-relay ensure\n",
                root.display()
            ),
        )
        .unwrap();
        let runner = FakeRunner::new();
        let mut report = InstallReport { lines: Vec::new() };
        remove_legacy_watchdog_units(
            &runner,
            &unit_dir,
            &root,
            SystemdState::Ready,
            true,
            &mut report,
        )
        .unwrap();
        assert!(unit_dir.join(LEGACY_WATCHDOG_SERVICE).exists());
        assert!(runner.calls().is_empty());
        assert!(report
            .lines
            .contains(&"unit: would delete ntfy-relay-watchdog.service (legacy)".to_string()));
    }

    #[test]
    fn install_registers_the_startup_task_and_sets_the_variable() {
        let scratch = Scratch::new("tasks");
        let (source, root) = release(&scratch, b"one");
        let runner = windows_runner();
        runner.fail_on("reg", 1);
        let report = install(
            &runner,
            Platform::Windows,
            &paths(source, root, &scratch),
            false,
        )
        .unwrap();
        assert!(report
            .lines
            .contains(&"task: registered ntfy-relay-startup".to_string()));
        let calls = runner.calls();
        let creates = calls
            .iter()
            .filter(|(program, args)| program == "schtasks" && args[0] == "/Create")
            .count();
        assert_eq!(creates, 1);
    }

    #[test]
    fn a_managed_install_removes_the_task_writes_the_marker_and_skips_the_start() {
        let scratch = Scratch::new("managed-windows");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        let runner = windows_runner();
        let report = install_managed(
            &runner,
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
        )
        .unwrap();
        let marker: serde_json::Value =
            serde_json::from_slice(&fs::read(root.join(MANAGED_MARKER)).unwrap()).unwrap();
        assert_eq!(marker["version"], 1);
        assert_eq!(marker["mode"], "managed");
        assert!(marker.get("by").is_none());
        let calls = runner.calls();
        let deletes = calls
            .iter()
            .filter(|(program, args)| program == "schtasks" && args[0] == "/Delete")
            .count();
        assert_eq!(deletes, 1);
        assert!(calls
            .iter()
            .any(|(program, args)| program.ends_with("ntfy-admin.exe") && args[0] == "stop"));
        assert!(
            !calls
                .iter()
                .any(|(program, args)| program.ends_with("ntfy-relay.exe") && args[0] == "ensure"),
            "the manager starts the relay; install must not"
        );
        assert!(report.lines.contains(&"autostart: removed".to_string()));
        assert!(report
            .lines
            .contains(&"relay: not started, managed".to_string()));
        assert!(report
            .lines
            .contains(&"result: installed, managed".to_string()));
    }

    #[test]
    fn a_managed_linux_install_removes_the_unit_and_skips_the_start() {
        let scratch = Scratch::new("managed-linux");
        let source = scratch.path().join("release");
        let root = scratch.path().join("root");
        let unit_dir = scratch.path().join("units");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&unit_dir).unwrap();
        for stem in BINARIES {
            fs::write(source.join(stem), b"one").unwrap();
        }
        fs::write(
            unit_dir.join("ntfy-relay-startup.service"),
            unit_startup_service(&root),
        )
        .unwrap();
        let runner = FakeRunner::new();
        let paths = InstallPaths {
            root: root.clone(),
            source,
            unit_dir: Some(unit_dir.clone()),
            user_base: None,
        };
        let report = install_managed(&runner, Platform::Linux, &paths, false).unwrap();
        assert!(!unit_dir.join("ntfy-relay-startup.service").exists());
        assert!(root.join(MANAGED_MARKER).exists());
        let calls = runner.calls();
        assert!(calls.iter().any(|(program, args)| {
            program == "systemctl" && args.contains(&"disable".to_string())
        }));
        assert!(!calls
            .iter()
            .any(|(program, args)| program.ends_with("ntfy-relay") && args[0] == "ensure"));
        assert!(report.lines.contains(&"autostart: removed".to_string()));
        assert!(report
            .lines
            .contains(&"relay: not started, managed".to_string()));
        assert!(report
            .lines
            .contains(&"result: installed, managed".to_string()));
    }

    #[test]
    fn a_plain_install_deletes_the_marker_and_restores_the_task() {
        let scratch = Scratch::new("restore-shape");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(MANAGED_MARKER), MANAGED_MARKER_TEXT).unwrap();
        let runner = windows_runner();
        let report = install(
            &runner,
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
        )
        .unwrap();
        assert!(!root.join(MANAGED_MARKER).exists());
        let calls = runner.calls();
        let creates = calls
            .iter()
            .filter(|(program, args)| program == "schtasks" && args[0] == "/Create")
            .count();
        assert_eq!(creates, 1);
        assert!(calls
            .iter()
            .any(|(program, args)| program.ends_with("ntfy-relay.exe") && args[0] == "ensure"));
        assert!(report
            .lines
            .contains(&format!("marker: deleted {MANAGED_MARKER}")));
        assert!(report.lines.contains(&"result: installed".to_string()));
    }

    #[test]
    fn a_managed_dry_run_plans_the_removal_and_writes_nothing() {
        let scratch = Scratch::new("managed-dry");
        let (source, root) = release(&scratch, b"one");
        let runner = windows_runner();
        let report = install_managed(
            &runner,
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            true,
        )
        .unwrap();
        assert!(!root.exists());
        assert!(report
            .lines
            .contains(&format!("marker: would write {MANAGED_MARKER}")));
        assert!(report
            .lines
            .contains(&"autostart: would remove".to_string()));
        assert!(report
            .lines
            .contains(&"relay: would stop, not start".to_string()));
        assert!(report.lines.contains(&"result: planned".to_string()));
        assert!(runner
            .calls()
            .iter()
            .all(|(program, args)| !(program == "schtasks" && args[0] == "/Delete")));
        assert!(runner
            .calls()
            .iter()
            .all(|(program, _)| program != "taskkill"));
    }

    #[test]
    fn a_previous_name_held_by_a_running_image_moves_to_a_numbered_copy() {
        let scratch = Scratch::new("previous-locked");
        let (source, root) = release(&scratch, b"one");
        let runner = windows_runner();
        install(
            &runner,
            Platform::Windows,
            &paths(source.clone(), root.clone(), &scratch),
            false,
        )
        .unwrap();
        // A directory stands in for the file a running MCP process keeps open:
        // it cannot be removed, which is what the installer has to survive.
        let canonical = root.join("ntfy-relay.previous.exe");
        fs::create_dir_all(&canonical).unwrap();
        for stem in BINARIES {
            fs::write(source.join(format!("{stem}.exe")), b"two").unwrap();
        }
        let runner = windows_runner();
        let report = install(
            &runner,
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
        )
        .unwrap();
        assert_eq!(fs::read(root.join("ntfy-relay.exe")).unwrap(), b"two");
        assert_eq!(
            fs::read(root.join("ntfy-relay.previous.2.exe")).unwrap(),
            b"one"
        );
        assert!(canonical.is_dir());
        assert!(
            report
                .lines
                .iter()
                .any(|line| line
                    == "install: placed ntfy-relay.exe, previous ntfy-relay.previous.2.exe"),
            "{:#?}",
            report.lines
        );
        let _ = fs::remove_dir_all(canonical);
    }

    #[test]
    fn remove_reports_a_previous_copy_it_cannot_delete() {
        let scratch = Scratch::new("remove-locked");
        let (source, root) = release(&scratch, b"one");
        let runner = windows_runner();
        install(
            &runner,
            Platform::Windows,
            &paths(source.clone(), root.clone(), &scratch),
            false,
        )
        .unwrap();
        let canonical = root.join("ntfy-relay.previous.exe");
        fs::create_dir_all(&canonical).unwrap();
        let runner = windows_runner();
        let report = remove(
            &runner,
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
        )
        .unwrap();
        assert!(canonical.is_dir());
        assert!(
            report
                .lines
                .iter()
                .any(|line| line.starts_with("remove: kept ntfy-relay.previous.exe")),
            "{:#?}",
            report.lines
        );
        assert!(report.lines.contains(&"result: removed".to_string()));
        let _ = fs::remove_dir_all(canonical);
    }

    #[test]
    fn remove_deletes_the_images_and_keeps_the_data() {
        let scratch = Scratch::new("remove");
        let (source, root) = release(&scratch, b"one");
        let runner = windows_runner();
        install(
            &runner,
            Platform::Windows,
            &paths(source.clone(), root.clone(), &scratch),
            false,
        )
        .unwrap();
        fs::write(root.join("ntfy-token.txt"), b"token").unwrap();
        fs::write(root.join("ntfy-relay-state.json"), b"{}").unwrap();
        let runner = windows_runner();
        let report = remove(
            &runner,
            Platform::Windows,
            &paths(source, root.clone(), &scratch),
            false,
        )
        .unwrap();
        for stem in BINARIES {
            assert!(!root.join(format!("{stem}.exe")).exists(), "{stem}");
        }
        assert!(root.join("ntfy-token.txt").exists());
        assert!(root.join("ntfy-relay.json").exists());
        assert!(report.lines.contains(&"result: removed".to_string()));
        assert!(report
            .lines
            .contains(&"kept: configs, token, state, asks, journal, log".to_string()));
    }

    #[test]
    fn a_remove_dry_run_stops_nothing() {
        let scratch = Scratch::new("remove-dry");
        let (source, root) = release(&scratch, b"one");
        fs::create_dir_all(&root).unwrap();
        let runner = windows_runner();
        let report = remove(
            &runner,
            Platform::Windows,
            &paths(source, root, &scratch),
            true,
        )
        .unwrap();
        assert!(report.lines.contains(&"relay: would stop".to_string()));
        assert!(report
            .lines
            .contains(&"task: would delete ntfy-relay-startup".to_string()));
        assert!(report.lines.contains(&"result: planned".to_string()));
        assert!(runner
            .calls()
            .iter()
            .all(|(program, _)| !program.ends_with("ntfy-admin.exe")));
    }

    #[test]
    fn remove_is_idempotent_on_a_half_installed_root() {
        let scratch = Scratch::new("remove-twice");
        let source = scratch.path().join("release");
        let root = scratch.path().join("root");
        fs::create_dir_all(&source).unwrap();
        for stem in BINARIES {
            fs::write(source.join(format!("{stem}.exe")), b"one").unwrap();
        }
        let runner = windows_runner();
        runner.fail_on("reg", 1);
        runner.fail_on("stop", 3);
        let report = remove(
            &runner,
            Platform::Windows,
            &paths(source, root, &scratch),
            false,
        )
        .unwrap();
        assert!(report.lines.contains(&"result: removed".to_string()));
        assert!(report
            .lines
            .contains(&"env: absent NTFY_RELAY_HOME".to_string()));
    }

    #[test]
    fn a_linux_install_writes_the_unit_and_enables_it() {
        let scratch = Scratch::new("linux");
        let source = scratch.path().join("release");
        let root = scratch.path().join("root");
        let unit_dir = scratch.path().join("units");
        fs::create_dir_all(&source).unwrap();
        for stem in BINARIES {
            fs::write(source.join(stem), b"one").unwrap();
        }
        let runner = FakeRunner::new();
        runner.set_stdout("ensure", "started pid=7\n");
        let paths = InstallPaths {
            root: root.clone(),
            source,
            unit_dir: Some(unit_dir.clone()),
            user_base: None,
        };
        let report = install(&runner, Platform::Linux, &paths, false).unwrap();
        assert!(unit_dir.join("ntfy-relay-startup.service").exists());
        assert!(report
            .lines
            .contains(&"unit: written ntfy-relay-startup.service".to_string()));
        let calls = runner.calls();
        assert!(calls.iter().any(|(program, args)| {
            program == "systemctl" && args.contains(&"enable".to_string())
        }));
    }

    #[test]
    fn a_linux_install_without_systemd_reports_the_missing_autostart() {
        let scratch = Scratch::new("linux-no-systemd");
        let source = scratch.path().join("release");
        let root = scratch.path().join("root");
        let unit_dir = scratch.path().join("units");
        fs::create_dir_all(&source).unwrap();
        for stem in BINARIES {
            fs::write(source.join(stem), b"one").unwrap();
        }
        let runner = FakeRunner::new();
        runner.set_stdout("ensure", "started pid=7\n");
        runner.without_program("systemctl");
        let paths = InstallPaths {
            root,
            source,
            unit_dir: Some(unit_dir.clone()),
            user_base: None,
        };
        let report = install(&runner, Platform::Linux, &paths, false).unwrap();
        assert!(!unit_dir.exists());
        assert!(report
            .lines
            .contains(&"unit: skipped, no systemd (systemctl not found)".to_string()));
        assert!(report
            .lines
            .iter()
            .any(|line| line.starts_with("warning: no autostart")));
        assert!(report
            .lines
            .contains(&"result: installed, without autostart".to_string()));
        assert!(report.lines.contains(&"relay: started pid=7".to_string()));
    }

    #[test]
    fn a_linux_install_without_a_user_session_reports_the_missing_autostart() {
        let scratch = Scratch::new("linux-no-user-session");
        let source = scratch.path().join("release");
        let root = scratch.path().join("root");
        let unit_dir = scratch.path().join("units");
        fs::create_dir_all(&source).unwrap();
        for stem in BINARIES {
            fs::write(source.join(stem), b"one").unwrap();
        }
        let runner = FakeRunner::new();
        runner.set_stdout("ensure", "started pid=7\n");
        runner.fail_on_call("systemctl", &["--user", "show-environment"], 1);
        let paths = InstallPaths {
            root,
            source,
            unit_dir: Some(unit_dir.clone()),
            user_base: None,
        };
        let report = install(&runner, Platform::Linux, &paths, false).unwrap();
        assert!(!unit_dir.exists());
        assert!(report.lines.contains(
            &"unit: skipped, no systemd user session (systemctl --user show-environment failed)"
                .to_string()
        ));
        assert!(report
            .lines
            .iter()
            .any(|line| line.starts_with("warning: no autostart")));
        assert!(report
            .lines
            .contains(&"result: installed, without autostart".to_string()));
        assert!(report.lines.contains(&"relay: started pid=7".to_string()));
        assert!(!runner.calls().iter().any(|(program, args)| {
            program == "systemctl" && args.contains(&"enable".to_string())
        }));
    }

    #[test]
    fn a_linux_remove_deletes_a_startup_unit_for_this_root() {
        let scratch = Scratch::new("startup-unit-owned");
        let unit_dir = scratch.path().join("units");
        let root = scratch.path().join("root");
        fs::create_dir_all(&unit_dir).unwrap();
        let unit = unit_startup_service(&root);
        fs::write(unit_dir.join("ntfy-relay-startup.service"), &unit).unwrap();
        let runner = FakeRunner::new();
        let paths = InstallPaths {
            root,
            source: scratch.path().join("release"),
            unit_dir: Some(unit_dir.clone()),
            user_base: None,
        };
        let mut report = InstallReport { lines: Vec::new() };
        remove_linux(&runner, &paths, false, &mut report).unwrap();
        assert!(!unit_dir.join("ntfy-relay-startup.service").exists());
        assert!(report
            .lines
            .contains(&"unit: deleted ntfy-relay-startup.service".to_string()));
        let calls = runner.calls();
        assert!(calls.iter().any(|(program, args)| {
            program == "systemctl" && args.contains(&"disable".to_string())
        }));
        assert!(calls.iter().any(|(program, args)| {
            program == "systemctl" && args.contains(&"daemon-reload".to_string())
        }));
    }

    #[test]
    fn a_linux_remove_keeps_a_startup_unit_for_another_root() {
        let scratch = Scratch::new("startup-unit-other");
        let unit_dir = scratch.path().join("units");
        let root = scratch.path().join("root");
        let other = scratch.path().join("other");
        fs::create_dir_all(&unit_dir).unwrap();
        let unit = unit_startup_service(&other);
        fs::write(unit_dir.join("ntfy-relay-startup.service"), &unit).unwrap();
        let runner = FakeRunner::new();
        let paths = InstallPaths {
            root,
            source: scratch.path().join("release"),
            unit_dir: Some(unit_dir.clone()),
            user_base: None,
        };
        let mut report = InstallReport { lines: Vec::new() };
        remove_linux(&runner, &paths, false, &mut report).unwrap();
        assert_eq!(
            fs::read_to_string(unit_dir.join("ntfy-relay-startup.service")).unwrap(),
            unit
        );
        assert!(
            report
                .lines
                .contains(&"unit: kept ntfy-relay-startup.service (another root)".to_string()),
            "{:?}",
            report.lines
        );
        assert!(!runner.calls().iter().any(|(program, args)| {
            program == "systemctl"
                && (args.contains(&"disable".to_string())
                    || args.contains(&"daemon-reload".to_string()))
        }));
    }

    #[test]
    fn a_linux_remove_dry_run_reports_another_roots_startup_unit_as_kept() {
        let scratch = Scratch::new("startup-unit-other-dry");
        let unit_dir = scratch.path().join("units");
        let root = scratch.path().join("root");
        let other = scratch.path().join("other");
        fs::create_dir_all(&unit_dir).unwrap();
        let unit = unit_startup_service(&other);
        fs::write(unit_dir.join("ntfy-relay-startup.service"), &unit).unwrap();
        let paths = InstallPaths {
            root,
            source: scratch.path().join("release"),
            unit_dir: Some(unit_dir.clone()),
            user_base: None,
        };
        let report = remove(&FakeRunner::new(), Platform::Linux, &paths, true).unwrap();
        assert!(
            report
                .lines
                .contains(&"unit: kept ntfy-relay-startup.service (another root)".to_string()),
            "{:?}",
            report.lines
        );
        assert!(!report.lines.iter().any(|line| {
            line.contains("disable ntfy-relay-startup.service")
                || line.contains("delete ntfy-relay-startup.service")
        }));
        assert_eq!(
            fs::read_to_string(unit_dir.join("ntfy-relay-startup.service")).unwrap(),
            unit
        );
    }

    #[test]
    fn a_linux_remove_with_a_missing_startup_unit_keeps_the_previous_report() {
        let scratch = Scratch::new("startup-unit-missing");
        let unit_dir = scratch.path().join("units");
        let root = scratch.path().join("root");
        fs::create_dir_all(&unit_dir).unwrap();
        let runner = FakeRunner::new();
        let paths = InstallPaths {
            root,
            source: scratch.path().join("release"),
            unit_dir: Some(unit_dir.clone()),
            user_base: None,
        };
        let mut report = InstallReport { lines: Vec::new() };
        remove_linux(&runner, &paths, false, &mut report).unwrap();
        assert!(!report
            .lines
            .iter()
            .any(|line| line.contains("ntfy-relay-startup.service")));
        assert!(!unit_dir.join("ntfy-relay-startup.service").exists());
        let calls = runner.calls();
        assert!(calls.iter().any(|(program, args)| {
            program == "systemctl" && args.contains(&"disable".to_string())
        }));
        assert!(calls.iter().any(|(program, args)| {
            program == "systemctl" && args.contains(&"daemon-reload".to_string())
        }));
    }

    #[test]
    fn a_startup_unit_for_a_sibling_prefix_root_is_kept() {
        let scratch = Scratch::new("startup-unit-prefix");
        let unit_dir = scratch.path().join("units");
        let root = scratch.path().join("relay");
        let other = scratch.path().join("relay-test");
        fs::create_dir_all(&unit_dir).unwrap();
        let unit = unit_startup_service(&other);
        fs::write(unit_dir.join("ntfy-relay-startup.service"), &unit).unwrap();
        let runner = FakeRunner::new();
        let paths = InstallPaths {
            root,
            source: scratch.path().join("release"),
            unit_dir: Some(unit_dir.clone()),
            user_base: None,
        };
        let mut report = InstallReport { lines: Vec::new() };
        remove_linux(&runner, &paths, false, &mut report).unwrap();
        assert_eq!(
            fs::read_to_string(unit_dir.join("ntfy-relay-startup.service")).unwrap(),
            unit
        );
        assert!(report
            .lines
            .contains(&"unit: kept ntfy-relay-startup.service (another root)".to_string()));
        assert!(!runner.calls().iter().any(|(program, args)| {
            program == "systemctl" && args.contains(&"disable".to_string())
        }));
    }

    #[test]
    fn a_startup_unit_path_with_spaces_is_owned() {
        let scratch = Scratch::new("startup-unit-spaces");
        let unit_dir = scratch.path().join("units");
        let root = scratch.path().join("relay root");
        fs::create_dir_all(&unit_dir).unwrap();
        let unit = unit_startup_service(&root);
        fs::write(unit_dir.join("ntfy-relay-startup.service"), &unit).unwrap();
        let runner = FakeRunner::new();
        let paths = InstallPaths {
            root,
            source: scratch.path().join("release"),
            unit_dir: Some(unit_dir.clone()),
            user_base: None,
        };
        let mut report = InstallReport { lines: Vec::new() };
        remove_linux(&runner, &paths, false, &mut report).unwrap();
        assert!(!unit_dir.join("ntfy-relay-startup.service").exists());
        assert!(report
            .lines
            .contains(&"unit: deleted ntfy-relay-startup.service".to_string()));
    }

    #[test]
    fn another_roots_startup_unit_is_kept_without_a_user_session_or_systemd() {
        for (tag, no_session, no_systemd) in
            [("no-session", true, false), ("no-systemd", false, true)]
        {
            let scratch = Scratch::new(tag);
            let unit_dir = scratch.path().join("units");
            let root = scratch.path().join("root");
            let other = scratch.path().join("other");
            fs::create_dir_all(&unit_dir).unwrap();
            let unit = unit_startup_service(&other);
            fs::write(unit_dir.join("ntfy-relay-startup.service"), &unit).unwrap();
            let runner = FakeRunner::new();
            if no_session {
                runner.fail_on_call("systemctl", &["--user", "show-environment"], 1);
            }
            if no_systemd {
                runner.without_program("systemctl");
            }
            let paths = InstallPaths {
                root,
                source: scratch.path().join("release"),
                unit_dir: Some(unit_dir.clone()),
                user_base: None,
            };
            let mut report = InstallReport { lines: Vec::new() };
            remove_linux(&runner, &paths, false, &mut report).unwrap();
            assert_eq!(
                fs::read_to_string(unit_dir.join("ntfy-relay-startup.service")).unwrap(),
                unit
            );
            assert!(report
                .lines
                .contains(&"unit: kept ntfy-relay-startup.service (another root)".to_string()));
            assert!(!report
                .lines
                .iter()
                .any(|line| { line.contains("unit: skipped") || line.contains("unit: deleted") }));
        }
    }

    #[test]
    fn a_linux_remove_without_a_user_session_deletes_the_unit_without_disable_calls() {
        let scratch = Scratch::new("linux-remove-no-user-session");
        let source = scratch.path().join("release");
        let root = scratch.path().join("root");
        let unit_dir = scratch.path().join("units");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&unit_dir).unwrap();
        for stem in BINARIES {
            fs::write(source.join(stem), b"one").unwrap();
        }
        fs::write(
            unit_dir.join("ntfy-relay-startup.service"),
            unit_startup_service(&root),
        )
        .unwrap();
        let runner = FakeRunner::new();
        runner.fail_on_call("systemctl", &["--user", "show-environment"], 1);
        let paths = InstallPaths {
            root,
            source,
            unit_dir: Some(unit_dir.clone()),
            user_base: None,
        };
        let report = remove(&runner, Platform::Linux, &paths, false).unwrap();
        assert!(!unit_dir.join("ntfy-relay-startup.service").exists());
        assert!(report.lines.contains(
            &"unit: skipped, no systemd user session (systemctl --user show-environment failed)"
                .to_string()
        ));
        assert!(report.lines.contains(&"result: removed".to_string()));
        assert!(!runner.calls().iter().any(|(program, args)| {
            program == "systemctl"
                && (args.contains(&"disable".to_string())
                    || args.contains(&"daemon-reload".to_string()))
        }));
    }

    #[test]
    fn a_linux_remove_without_systemd_deletes_the_stale_unit_without_systemctl() {
        let scratch = Scratch::new("linux-remove-no-systemd");
        let source = scratch.path().join("release");
        let root = scratch.path().join("root");
        let unit_dir = scratch.path().join("units");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&unit_dir).unwrap();
        for stem in BINARIES {
            fs::write(source.join(stem), b"one").unwrap();
        }
        fs::write(
            unit_dir.join("ntfy-relay-startup.service"),
            unit_startup_service(&root),
        )
        .unwrap();
        let runner = FakeRunner::new();
        runner.without_program("systemctl");
        let paths = InstallPaths {
            root,
            source,
            unit_dir: Some(unit_dir.clone()),
            user_base: None,
        };
        let report = remove(&runner, Platform::Linux, &paths, false).unwrap();
        assert!(!unit_dir.join("ntfy-relay-startup.service").exists());
        assert!(report
            .lines
            .contains(&"unit: skipped, no systemd (systemctl not found)".to_string()));
        assert!(report.lines.contains(&"result: removed".to_string()));
        assert!(runner
            .calls()
            .iter()
            .filter(|(program, _)| program == "systemctl")
            .all(|(_, args)| *args == ["--version".to_string()]));
    }

    /// A release with the four executables and one bundled native archive.
    fn native_release(scratch: &Scratch) -> (PathBuf, PathBuf, Asset) {
        let (source, root) = release(scratch, b"one");
        let asset = native_fixture(scratch);
        let native = source.join(NATIVE_DIR);
        fs::create_dir_all(&native).unwrap();
        fs::copy(scratch.path().join(&asset.file), native.join(&asset.file)).unwrap();
        (source, root, asset)
    }

    fn native_fixture(scratch: &Scratch) -> Asset {
        use std::io::Write as _;

        let payload = b"ntfy-binary";
        let archive_path = scratch.path().join("ntfy_test.zip");
        {
            let file = fs::File::create(&archive_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("pkg/ntfy.exe", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(payload).unwrap();
            writer.finish().unwrap();
        }
        let payload_path = scratch.path().join("payload");
        fs::write(&payload_path, payload).unwrap();
        Asset {
            os: "windows".to_string(),
            arch: "amd64".to_string(),
            file: "ntfy_test.zip".to_string(),
            sha256: fetch::sha256_file(&archive_path).unwrap(),
            binary_sha256: fetch::sha256_file(&payload_path).unwrap(),
            binary: "ntfy.exe".to_string(),
            kind: ntfy_relay_native::archive::Kind::Zip,
        }
    }

    #[test]
    fn the_bundled_native_binary_is_placed_once() {
        let scratch = Scratch::new("native-place");
        let (source, root, asset) = native_release(&scratch);
        let store = Store::new(root.join(NATIVE_DIR));
        let mut report = InstallReport { lines: Vec::new() };

        install_native_asset(&store, &source, &asset, false, &mut report).unwrap();
        assert!(store.binary(&asset).is_file());
        assert!(
            report
                .lines
                .contains(&format!("native: placed ntfy.exe {}", pin::version())),
            "{:?}",
            report.lines
        );

        let mut again = InstallReport { lines: Vec::new() };
        install_native_asset(&store, &source, &asset, false, &mut again).unwrap();
        assert!(again
            .lines
            .contains(&format!("native: kept ntfy.exe {}", pin::version())));
    }

    #[test]
    fn a_replaced_native_binary_keeps_a_rollback_copy() {
        let scratch = Scratch::new("native-replace");
        let (source, root, asset) = native_release(&scratch);
        let store = Store::new(root.join(NATIVE_DIR));
        let mut report = InstallReport { lines: Vec::new() };
        install_native_asset(&store, &source, &asset, false, &mut report).unwrap();
        fs::write(store.binary(&asset), b"older").unwrap();

        let mut replaced = InstallReport { lines: Vec::new() };
        install_native_asset(&store, &source, &asset, false, &mut replaced).unwrap();
        assert_eq!(fs::read(store.binary(&asset)).unwrap(), b"ntfy-binary");
        assert_eq!(fs::read(store.previous(&asset)).unwrap(), b"older");
        assert!(
            replaced
                .lines
                .contains(&"native: kept ntfy.exe.previous as rollback".to_string()),
            "{:?}",
            replaced.lines
        );
    }

    #[test]
    fn a_dry_run_native_step_writes_nothing() {
        let scratch = Scratch::new("native-dry");
        let (source, root, asset) = native_release(&scratch);
        let store = Store::new(root.join(NATIVE_DIR));
        let mut report = InstallReport { lines: Vec::new() };
        install_native_asset(&store, &source, &asset, true, &mut report).unwrap();
        assert!(!store.binary(&asset).exists());
        assert!(report
            .lines
            .iter()
            .any(|line| line.starts_with("native: would place ntfy.exe")));
    }

    #[test]
    fn a_missing_native_archive_is_a_warning_not_a_failure() {
        let scratch = Scratch::new("native-missing");
        let (source, root) = release(&scratch, b"one");
        let paths = paths(source, root, &scratch);
        let mut report = InstallReport { lines: Vec::new() };
        install_native(&paths, Platform::Windows, true, &mut report).unwrap();
        assert!(report
            .lines
            .iter()
            .any(|line| line.starts_with("warning: native archive native/")));
    }

    #[test]
    fn remove_deletes_the_native_binary_and_keeps_its_data() {
        let scratch = Scratch::new("native-remove");
        let (source, root, asset) = native_release(&scratch);
        let paths = paths(source, root.clone(), &scratch);
        fs::create_dir_all(root.join(NATIVE_DIR).join("data")).unwrap();
        fs::write(root.join(NATIVE_DIR).join(&asset.binary), b"ntfy").unwrap();
        fs::write(
            root.join(NATIVE_DIR).join("ntfy.exe.previous"),
            b"older ntfy",
        )
        .unwrap();
        fs::write(root.join(NATIVE_DIR).join("data").join("auth.db"), b"db").unwrap();

        let report = remove(&windows_runner(), Platform::Windows, &paths, false).unwrap();
        assert!(!root.join(NATIVE_DIR).join(&asset.binary).exists());
        assert!(!root.join(NATIVE_DIR).join("ntfy.exe.previous").exists());
        assert!(root.join(NATIVE_DIR).join("data").join("auth.db").exists());
        assert!(report
            .lines
            .contains(&format!("remove: deleted {NATIVE_DIR}/ntfy.exe")));
        assert!(report
            .lines
            .contains(&format!("remove: deleted {NATIVE_DIR}/ntfy.exe.previous")));
    }
}
