//! Native ntfy backend: pinned asset, fetch and verify, server config, child
//! supervision and the relay's front listener.
//!
//! The relay owns the ntfy process. This crate has no CLI; `ntfy-relay` and
//! `ntfy-deploy` call it. See `relay-front-plan.md`.

pub mod archive;
pub mod child;
pub mod fetch;
pub mod front;
pub mod network;
pub mod pin;
pub mod server_config;
