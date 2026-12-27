//! Typed executor errors: a stable code, a fixed or clipped message, and the
//! output and answer size limits the runner and dispatch enforce.

use std::fmt;

pub const MAX_OUTPUT_BYTES: usize = 256 * 1024;
pub const MAX_ANSWER_BYTES: usize = 512 * 1024;
pub const MAX_ERROR_CHARS: usize = 512;

/// Trims `text`, then keeps at most `MAX_ERROR_CHARS` characters. Taking chars
/// keeps the cut on a char boundary for multi-byte text.
pub fn clip_error_text(text: &str) -> String {
    text.trim().chars().take(MAX_ERROR_CHARS).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HerdrError {
    InvalidMethod,
    UnknownMethod,
    InvalidArgs,
    ExecutionFailed(String),
    SpawnFailed(String),
    Timeout,
    OutputTooLarge,
}

impl HerdrError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidMethod | Self::UnknownMethod | Self::InvalidArgs => "invalid",
            Self::ExecutionFailed(_) => "executor_failed",
            Self::SpawnFailed(_) => "spawn_failed",
            Self::Timeout => "timeout",
            Self::OutputTooLarge => "output_too_large",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::InvalidMethod => "invalid method",
            Self::UnknownMethod => "unknown method",
            Self::InvalidArgs => "invalid args",
            Self::ExecutionFailed(text) | Self::SpawnFailed(text) => text.as_str(),
            Self::Timeout => "executor timed out",
            Self::OutputTooLarge => "executor output too large",
        }
    }
}

impl fmt::Display for HerdrError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for HerdrError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_for_each_variant() {
        assert_eq!(HerdrError::InvalidMethod.code(), "invalid");
        assert_eq!(HerdrError::UnknownMethod.code(), "invalid");
        assert_eq!(HerdrError::InvalidArgs.code(), "invalid");
        assert_eq!(
            HerdrError::ExecutionFailed("boom".into()).code(),
            "executor_failed"
        );
        assert_eq!(
            HerdrError::SpawnFailed("boom".into()).code(),
            "spawn_failed"
        );
        assert_eq!(HerdrError::Timeout.code(), "timeout");
        assert_eq!(HerdrError::OutputTooLarge.code(), "output_too_large");
    }

    #[test]
    fn messages_for_each_variant() {
        assert_eq!(HerdrError::InvalidMethod.message(), "invalid method");
        assert_eq!(HerdrError::UnknownMethod.message(), "unknown method");
        assert_eq!(HerdrError::InvalidArgs.message(), "invalid args");
        assert_eq!(HerdrError::ExecutionFailed("boom".into()).message(), "boom");
        assert_eq!(HerdrError::SpawnFailed("boom".into()).message(), "boom");
        assert_eq!(HerdrError::Timeout.message(), "executor timed out");
        assert_eq!(
            HerdrError::OutputTooLarge.message(),
            "executor output too large"
        );
        assert_eq!(HerdrError::Timeout.to_string(), "executor timed out");
    }

    #[test]
    fn clip_trims_then_truncates_at_max_chars() {
        assert_eq!(clip_error_text("  hello  \n"), "hello");

        // Multi-byte chars: a byte cut at 512 would split them.
        let long = format!("  {}  ", "é".repeat(600));
        let clipped = clip_error_text(&long);
        assert_eq!(clipped.chars().count(), MAX_ERROR_CHARS);
        assert_eq!(clipped, "é".repeat(MAX_ERROR_CHARS));

        assert_eq!(clip_error_text("short"), "short");
    }
}
