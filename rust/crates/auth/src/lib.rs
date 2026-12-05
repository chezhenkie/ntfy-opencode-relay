//! `ntfy-auth`: bootstraps the one ntfy principal, its wildcard row, and its
//! token.
//!
//! The crate owns `ntfy-auth.json` in the relay install root and runs only the
//! server CLI, either through `podman exec` or, for a native server, the
//! pinned ntfy binary with its own server config. It never edits `auth.db`,
//! never creates a second server, and never prints a token. Spec
//! `docs/specsheet/11-auth-bootstrap.md`.

pub mod auth;
pub mod config;
pub mod runner;
pub mod server;

#[cfg(test)]
pub(crate) mod test_support;

pub use auth::{AuthEngine, AuthError, Report, StatusReport, TokenState};
pub use config::{AuthConfig, Backend, ConfigError, NativeConfig, Permission};
pub use runner::{CommandOutput, CommandRunner, SystemRunner};
pub use server::{BackendServer, NativeServer, ServerGuard, SystemServer};
