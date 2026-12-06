//! `ntfy-deploy`: the network profile record, the container shape, and the
//! install/remove host integration.
//!
//! The crate owns `ntfy-deploy.json` and the container environment. It never
//! touches the relay daemon, its config, or its token, writes no host network
//! state, and reads no OpenCode file. The network standard is
//! `docs/specsheet/13-network-vpn-switching.md`; the request lifecycle is in
//! `docs/specsheet/10-deploy-mode.md`.

pub mod backend;
pub mod config;
pub mod deploy;
pub mod install;
pub mod mode;
pub mod platform;
pub mod runner;
pub mod status;

#[cfg(test)]
pub(crate) mod test_support;

pub use backend::Backend;
pub use config::{ConfigError, ContainerConfig, DeployConfig};
pub use deploy::{DeployError, Deployer, HealthProbe, HealthReply, HealthRetry, Report, TcpHealth};
pub use install::{install, remove, InstallPaths, InstallReport};
pub use mode::Choice;
pub use platform::Platform;
pub use runner::{CommandOutput, CommandRunner, SystemRunner};
