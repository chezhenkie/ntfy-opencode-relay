//! Injected time source.
//!
//! Row 10 in `docs/specsheet\04-rust-relay-decisions.md`: control holds and
//! cooldowns use a monotonic source, so an NTP step or a manual clock change
//! cannot extend or expire them. Replay arithmetic and log timestamps use wall
//! time and never go through this trait. Sources are never mixed: values are
//! only comparable inside one clock instance.
//!
//! The free helpers below are wall-clock helpers for stamps, replay
//! arithmetic, and backoff jitter. They are not `Clock` sources and their
//! values must not be compared with trait values.

use std::time::{SystemTime, UNIX_EPOCH};

/// Milliseconds from a fixed origin, valid only for comparing values produced
/// by the same clock instance.
pub trait Clock {
    fn now_ms(&self) -> i64;
}

/// Wall-clock milliseconds since the Unix epoch; 0 before the epoch.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// `Math.round(ms * (0.8 + Math.random() * 0.4))` without a PRNG dependency,
/// seeded from the wall-clock sub-second nanoseconds.
pub fn jitter(ms: i64) -> i64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos())
        .unwrap_or(0);
    let factor = 0.8 + (nanos as f64 / 1_000_000_000.0) * 0.4;
    (ms as f64 * factor).round() as i64
}
