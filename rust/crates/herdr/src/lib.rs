//! Executor-only Herdr client.
//!
//! The relay's only Herdr caller. It holds no Herdr policy or state: a
//! method name and an args object go in, the installed program runs, and
//! the answer comes back as JSON data or a typed error. The dispatch
//! table in `dispatch` is the method surface; a method joins it only
//! with its adapter and tests.

pub mod dispatch;
pub mod error;
pub mod runner;

pub use error::{clip_error_text, HerdrError, MAX_ANSWER_BYTES, MAX_ERROR_CHARS, MAX_OUTPUT_BYTES};
pub use runner::{CommandRunner, FakeRunner, ProgramOutput, Runner};

use serde_json::Value;

/// One Herdr execution: method and args object in, answer data out.
pub trait HerdrExecutor: Send + Sync {
    fn execute(&self, method: &str, args: &Value) -> Result<Value, HerdrError>;
}

/// Production executor over a program runner.
pub struct Executor<R = CommandRunner> {
    runner: R,
}

impl<R> Executor<R> {
    pub fn new(runner: R) -> Self {
        Self { runner }
    }

    pub fn runner(&self) -> &R {
        &self.runner
    }
}

impl Executor<CommandRunner> {
    /// Executor over the default subprocess runner (10 second timeout,
    /// 256 KiB raw output cap).
    pub fn production() -> Self {
        Self {
            runner: CommandRunner::with_defaults(),
        }
    }
}

impl<R: Runner> HerdrExecutor for Executor<R> {
    fn execute(&self, method: &str, args: &Value) -> Result<Value, HerdrError> {
        dispatch::execute(&self.runner, method, args)
    }
}
