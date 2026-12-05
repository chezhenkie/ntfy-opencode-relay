//! The native backend: the relay-owned ntfy binary and its server config.
//!
//! ntfy creates `auth.db` on its first start and its CLI refuses every command
//! until that file exists. `apply` therefore starts the server once on a root
//! without the file, waits for it, and stops the child after the writes. The
//! auth-file path comes from the server config, so the CLI and this wait read
//! the same source.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ntfy_relay_native::child::{Child, Spec};

use crate::auth::AuthError;
use crate::config::{AuthConfig, NativeConfig};

pub const BOOTSTRAP_TIMEOUT: Duration = Duration::from_secs(15);
const AUTH_FILE_KEY: &str = "auth-file:";

/// Resolved native paths. `data_dir` is the folder that holds the server
/// config; the relay writes both there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeServer {
    pub binary: PathBuf,
    pub config: PathBuf,
    pub data_dir: PathBuf,
    pub auth_file: PathBuf,
}

impl NativeServer {
    pub fn resolve(native: &NativeConfig, root: &Path) -> Result<Self, AuthError> {
        let binary = AuthConfig::resolve_path(root, &native.binary);
        let config = AuthConfig::resolve_path(root, &native.config);
        if !config.is_file() {
            return Err(AuthError::io(format!(
                "native: {} is missing; start the relay once",
                config.display()
            )));
        }
        if !binary.is_file() {
            return Err(AuthError::io(format!(
                "native: {} is missing; run ntfy-deploy install",
                binary.display()
            )));
        }
        let data_dir = config
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.to_path_buf());
        let auth_file = auth_file_of(&config, &data_dir)?;
        Ok(Self {
            binary,
            config,
            data_dir,
            auth_file,
        })
    }
}

/// A server process this call started, stopped when the guard is dropped.
pub trait ServerGuard {}

/// Starts the native server when the auth file is absent. Tests inject a fake
/// so the engine can be driven without a process.
pub trait BackendServer {
    fn ensure_auth_file(
        &self,
        server: &NativeServer,
    ) -> Result<Option<Box<dyn ServerGuard>>, AuthError>;
}

pub struct SystemServer;

impl BackendServer for SystemServer {
    fn ensure_auth_file(
        &self,
        server: &NativeServer,
    ) -> Result<Option<Box<dyn ServerGuard>>, AuthError> {
        if server.auth_file.exists() {
            return Ok(None);
        }
        let spec = Spec::serve_unprobed(
            server.binary.clone(),
            server.config.clone(),
            server.data_dir.clone(),
        );
        let mut child = Child::new(spec).map_err(AuthError::io)?;
        child
            .ensure_file(&server.auth_file, BOOTSTRAP_TIMEOUT)
            .map_err(AuthError::io)?;
        Ok(Some(Box::new(ServerChild { child })))
    }
}

struct ServerChild {
    child: Child,
}

impl ServerGuard for ServerChild {}

impl Drop for ServerChild {
    fn drop(&mut self) {
        self.child.stop();
    }
}

/// Reads `auth-file` from the flat server config the relay writes. A path with
/// a root component is used as written; a relative path sits beside the
/// config, which is the folder ntfy runs in.
pub fn auth_file_of(config: &Path, data_dir: &Path) -> Result<PathBuf, AuthError> {
    let text = fs::read_to_string(config)
        .map_err(|error| AuthError::io(format!("native: {}: {error}", config.display())))?;
    for line in text.lines() {
        let Some(rest) = line.trim_start().strip_prefix(AUTH_FILE_KEY) else {
            continue;
        };
        let value = yaml_scalar(rest.trim());
        if value.is_empty() {
            break;
        }
        let path = Path::new(&value);
        return Ok(if path.has_root() {
            path.to_path_buf()
        } else {
            data_dir.join(path)
        });
    }
    Err(AuthError::io(format!(
        "native: {} has no auth-file",
        config.display()
    )))
}

fn yaml_scalar(text: &str) -> String {
    if let Some(inner) = text
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
    {
        return inner.replace("''", "'");
    }
    if let Some(inner) = text
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    {
        return inner.to_string();
    }
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    #[test]
    fn auth_file_is_read_from_the_server_config() {
        let dir = TempDir::new("server-auth-file");
        let config = dir.path().join("server.yml");
        let absolute = dir.path().join("data").join("auth.db");
        let text = absolute.display().to_string();
        for line in [
            format!("auth-file: '{text}'\n"),
            format!("auth-file: \"{text}\"\n"),
            format!("auth-file: {text}\n"),
        ] {
            write(&config, &line);
            assert_eq!(
                auth_file_of(&config, dir.path()).unwrap(),
                absolute,
                "{line}"
            );
        }
    }

    #[test]
    fn a_single_quoted_path_is_unescaped() {
        let dir = TempDir::new("server-auth-quote");
        let config = dir.path().join("server.yml");
        let absolute = dir.path().join("it's").join("auth.db");
        let quoted = absolute.display().to_string().replace('\'', "''");
        write(&config, &format!("auth-file: '{quoted}'\n"));
        assert_eq!(auth_file_of(&config, dir.path()).unwrap(), absolute);
    }

    #[test]
    fn a_relative_auth_file_sits_beside_the_config() {
        let dir = TempDir::new("server-relative");
        let config = dir.path().join("server.yml");
        write(
            &config,
            "listen-http: \"127.0.0.1:8811\"\nauth-file: auth.db\n",
        );
        assert_eq!(
            auth_file_of(&config, dir.path()).unwrap(),
            dir.path().join("auth.db")
        );
    }

    #[test]
    fn a_config_without_auth_file_is_named() {
        let dir = TempDir::new("server-no-key");
        let config = dir.path().join("server.yml");
        write(&config, "listen-http: \"127.0.0.1:8811\"\nauth-file:\n");
        let error = auth_file_of(&config, dir.path()).unwrap_err();
        assert!(error.to_string().contains("has no auth-file"), "{error}");
    }

    #[test]
    fn resolve_refuses_a_missing_config_and_binary() {
        let dir = TempDir::new("server-resolve");
        let root = dir.path();
        let missing = NativeConfig {
            binary: "native/ntfy.exe".to_string(),
            config: "native/server.yml".to_string(),
        };
        let error = NativeServer::resolve(&missing, root).unwrap_err();
        assert!(
            error.to_string().contains("start the relay once"),
            "{error}"
        );

        write(&root.join("native/server.yml"), "auth-file: 'auth.db'\n");
        let error = NativeServer::resolve(&missing, root).unwrap_err();
        assert!(error.to_string().contains("ntfy-deploy install"), "{error}");

        write(&root.join("native/ntfy.exe"), "");
        let server = NativeServer::resolve(&missing, root).unwrap();
        assert_eq!(server.data_dir, root.join("native"));
        assert_eq!(server.auth_file, root.join("native/auth.db"));
    }

    #[cfg(unix)]
    #[test]
    fn the_system_server_starts_the_binary_once_for_the_auth_file() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempDir::new("server-start");
        let binary = dir.path().join("ntfy");
        let db = dir.path().join("data/auth.db");
        let config = dir.path().join("data/server.yml");
        write(
            &binary,
            &format!("#!/bin/sh\necho x > '{}'\nexec sleep 60\n", db.display()),
        );
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        write(&config, &format!("auth-file: '{}'\n", db.display()));
        let server = NativeServer {
            binary,
            config,
            data_dir: dir.path().join("data"),
            auth_file: db.clone(),
        };
        let guard = SystemServer.ensure_auth_file(&server).unwrap();
        assert!(db.is_file());
        assert!(guard.is_some());
        drop(guard);
    }

    #[test]
    fn an_existing_auth_file_needs_no_start() {
        let dir = TempDir::new("server-kept");
        let db = dir.path().join("auth.db");
        write(&db, "db");
        let server = NativeServer {
            binary: dir.path().join("missing-ntfy"),
            config: dir.path().join("missing-server.yml"),
            data_dir: dir.path().to_path_buf(),
            auth_file: db,
        };
        assert!(SystemServer.ensure_auth_file(&server).unwrap().is_none());
    }
}
