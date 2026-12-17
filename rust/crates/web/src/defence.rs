//! Named defence stage hooks and the hash stage.
//!
//! Transport and hash are active from the first build. `PromptDefence` is a
//! named pass-through slot until the ported defence tiers land behind it
//! (spec 16 sections 4 and 10, phase 4); it receives the outbound ask
//! payload before serialization and returns it unchanged, and it runs on no
//! inbound reply.

use ntfy_relay_control::types::{
    compute_body_hash, is_valid_body_hash, verify_body_hash, BODY_HASH_PREFIX,
};

use crate::client::WebError;

/// One outbound `ask` payload, after field validation and before
/// serialization. The prompt-defence stage screens this value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskPayload {
    pub query: String,
    pub urls: Vec<String>,
    pub engine: String,
}

/// The prompt-defence hook. The pass-through implementation below is the
/// first-build slot; the ported tiers replace it behind this same trait.
pub trait PromptDefence: Send + Sync {
    fn screen(&self, payload: AskPayload) -> Result<AskPayload, WebError>;
}

/// Pass-through prompt-defence slot: returns the payload unchanged.
#[derive(Debug, Default)]
pub struct PassThroughPromptDefence;

impl PromptDefence for PassThroughPromptDefence {
    fn screen(&self, payload: AskPayload) -> Result<AskPayload, WebError> {
        Ok(payload)
    }
}

/// Why an inbound `bodyHash` head field did not verify. Carries short forms
/// only: `blake3:` plus eight hex characters, or `invalid`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashFailure {
    Absent,
    Malformed { received: String },
    Wrong { received: String, expected: String },
}

/// The hash stage. It adds no hashing code of its own: digests come from the
/// `control` crate helpers over the exact transferred bytes.
pub struct HashStage;

impl HashStage {
    /// The `bodyHash` value for exact outbound bytes.
    pub fn compute(bytes: &[u8]) -> String {
        compute_body_hash(bytes)
    }

    /// `blake3:` plus the first eight hex characters for a well-formed
    /// value, or `invalid` for anything else. Never a full hash.
    pub fn short_form(value: &str) -> String {
        if is_valid_body_hash(value) {
            let start = BODY_HASH_PREFIX.len();
            format!("{BODY_HASH_PREFIX}{}", &value[start..start + 8])
        } else {
            "invalid".to_string()
        }
    }

    /// Verifies a supplied head field over the exact received bytes. Absent
    /// fails: bare acceptance is not built on this route.
    pub fn verify(bytes: &[u8], supplied: Option<&str>) -> Result<(), HashFailure> {
        match supplied {
            None => Err(HashFailure::Absent),
            Some(value) if !is_valid_body_hash(value) => Err(HashFailure::Malformed {
                received: Self::short_form(value),
            }),
            Some(value) if !verify_body_hash(bytes, value) => Err(HashFailure::Wrong {
                received: Self::short_form(value),
                expected: Self::short_form(&compute_body_hash(bytes)),
            }),
            Some(_) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_form_never_carries_a_full_hash() {
        let good = compute_body_hash(b"bytes");
        let short = HashStage::short_form(&good);
        assert_eq!(short.len(), BODY_HASH_PREFIX.len() + 8);
        assert!(good.starts_with(&short));
        assert_ne!(short, good);
        for bad in ["", "blake3:xyz", "sha256:0a53", "0a53"] {
            assert_eq!(HashStage::short_form(bad), "invalid", "{bad}");
        }
    }

    #[test]
    fn verify_distinguishes_absent_malformed_and_wrong() {
        let bytes = b"exact bytes";
        let good = compute_body_hash(bytes);
        assert!(HashStage::verify(bytes, Some(&good)).is_ok());
        assert_eq!(HashStage::verify(bytes, None), Err(HashFailure::Absent));
        assert_eq!(
            HashStage::verify(bytes, Some("blake3:nope")),
            Err(HashFailure::Malformed {
                received: "invalid".to_string()
            })
        );
        let wrong = compute_body_hash(b"other bytes");
        assert_eq!(
            HashStage::verify(bytes, Some(&wrong)),
            Err(HashFailure::Wrong {
                received: HashStage::short_form(&wrong),
                expected: HashStage::short_form(&good),
            })
        );
    }

    #[test]
    fn the_pass_through_slot_returns_the_payload_unchanged() {
        let payload = AskPayload {
            query: "a query".to_string(),
            urls: vec!["https://example.test".to_string()],
            engine: "firefox".to_string(),
        };
        let screened = PassThroughPromptDefence.screen(payload.clone()).unwrap();
        assert_eq!(screened, payload);
    }
}
