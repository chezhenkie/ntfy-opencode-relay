//! Transport seam for the gatehouse MCP peer.
//!
//! One async post operation takes the URL, bearer token, `bodyHash` value,
//! exact body bytes, and timeout, and returns the status, the optional
//! `bodyHash` head field, the optional `Retry-After` head field, and the
//! exact reply bytes. The production implementation is reqwest over rustls
//! with proxies disabled and redirects left unfollowed. Error strings pass
//! through `without_url`, so a failed exchange never logs the request URL.

use std::time::Duration;

use async_trait::async_trait;

/// One gatehouse reply as received, before any hash check or parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportReply {
    pub status: u16,
    pub body_hash: Option<String>,
    pub retry_after: Option<String>,
    pub body: Vec<u8>,
}

/// The transport stage. Implementations return error strings with no URL,
/// token, or body bytes in them.
#[async_trait]
pub trait GatehouseTransport: Send + Sync {
    async fn post(
        &self,
        url: &str,
        token: &str,
        body_hash: &str,
        body: &[u8],
        timeout: Duration,
    ) -> Result<TransportReply, String>;
}

/// reqwest-backed transport. Build once per process and share it.
pub struct ReqwestGatehouseTransport {
    client: reqwest::Client,
}

impl ReqwestGatehouseTransport {
    pub fn new() -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| sanitize(&error.to_string()))?;
        Ok(Self { client })
    }
}

#[async_trait]
impl GatehouseTransport for ReqwestGatehouseTransport {
    async fn post(
        &self,
        url: &str,
        token: &str,
        body_hash: &str,
        body: &[u8],
        timeout: Duration,
    ) -> Result<TransportReply, String> {
        let response = self
            .client
            .post(url)
            .timeout(timeout)
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("bodyHash", body_hash)
            .body(body.to_vec())
            .send()
            .await
            .map_err(|error| sanitize(&error.to_string()))?;
        let status = response.status().as_u16();
        let body_hash = header_value(&response, "bodyhash");
        let retry_after = header_value(&response, "retry-after");
        let body = response
            .bytes()
            .await
            .map_err(|error| sanitize(&error.to_string()))?
            .to_vec();
        Ok(TransportReply {
            status,
            body_hash,
            retry_after,
            body,
        })
    }
}

fn header_value(response: &reqwest::Response, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

/// Drops the `for url (...)` tail transport errors carry, so a logged or
/// returned failure never includes the request URL.
pub(crate) fn without_url(message: &str) -> &str {
    match message.find(" for url (") {
        Some(start) => &message[..start],
        None => message,
    }
}

/// `without_url` plus a character cap, for error strings that reach a log
/// line or a tool error.
pub(crate) fn sanitize(message: &str) -> String {
    without_url(message).chars().take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_drops_the_url_tail_and_caps_the_length() {
        let line = "connect failed for url (http://secret.example/mcp?x=1)";
        assert_eq!(sanitize(line), "connect failed");
        let long = "x".repeat(500);
        assert_eq!(sanitize(&long).chars().count(), 200);
        assert_eq!(sanitize("plain failure"), "plain failure");
    }
}
