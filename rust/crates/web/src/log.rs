//! Minimal logger seam so `web` does not depend on the app crate.
//!
//! Log lines carry ids, counts, and byte sizes only. Query text, URLs,
//! record text, token bytes, and full hash values never enter a line, under
//! the standing log rule in spec 16 section 8.

pub trait Log: Send + Sync {
    fn info(&self, message: &str);
    fn warn(&self, message: &str);
}

pub struct NoopLog;

impl Log for NoopLog {
    fn info(&self, _message: &str) {}
    fn warn(&self, _message: &str) {}
}
