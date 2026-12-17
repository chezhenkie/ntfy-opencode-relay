//! Relay-to-webstack IO: the gatehouse MCP peer client.
//!
//! The contract is `docs/specsheet/16-webstack-io.md`. This crate carries
//! transport, hashing, log sanitizing, and the defence stage hooks only; it
//! carries no session, topic, or prompt-delivery meaning, and it starts
//! nothing. Every POST body is hashed over its exact bytes into the
//! `bodyHash` head field, and every reply body is verified before parsing.
//! Strict in both directions: there is no bare acceptance on this route.

pub mod client;
pub mod defence;
pub mod log;
pub mod transport;
