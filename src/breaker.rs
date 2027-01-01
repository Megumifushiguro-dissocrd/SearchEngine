//! Per-provider circuit breaker.
//!
//! When a provider fails `NEEL_CB_THRESHOLD` times in a row (transport
//! errors, 5xx, anti-bot challenges), we stop hitting it for
//! `NEEL_CB_COOLDOWN_SECS` and answer immediately with an honest
//! "circuit open" status — no more waiting on network timeouts for a
//! provider that is clearly down or rate-limiting. After the cooldown the
//! next call probes again (half-open): success closes the circuit,
//! failure re-opens it. State is per process; `/stats` and
//! `neel-search doctor` report it.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PROVIDERS: [&str; 3] = ["duckduckgo-lite", "bing-rss", "wikipedia"];

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn env_positive(key: &str, default: usize) -> usize {
    std::env::var(key)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or(default)
}

/// Consecutive-failure threshold before opening (NEEL_CB_THRESHOLD, default 3).
pub fn threshold() -> usize {
    env_positive("NEEL_CB_THRESHOLD", 3)
}

/// Cooldown seconds while open (NEEL_CB_COOLDOWN_SECS, default 30).
pub fn cooldown_secs() -> u64 {
    env_positive("NEEL_CB_COOLDOWN_SECS", 30) as u64
}

/// One provider's breaker state. Transitions are pure w.r.t. an injected
/// clock (`now` ms) so unit tests need no sleeping.
#[derive(Default)]
pub struct BreakerState {
    fails: AtomicUsize,
    opened_at_ms: AtomicU64, // 0 = closed
}

impl BreakerState {
    pub const fn new() -> Self {
        Self {
            fails: AtomicUsize::new(0),
            opened_at_ms: AtomicU64::new(0),
        }
    }

    /// May we hit the provider right now? Open circuits block until the
    /// cooldown elapses; after it, one probe is allowed (half-open). Under
    /// concurrency several probes may slip through — harmless for idempotent
    /// GETs.
    pub fn allow(&self, now: u64, cooldown_ms: u64) -> bool {
        let opened = self.opened_at_ms.load(Ordering::SeqCst);
        opened == 0 || now.saturating_sub(opened) >= cooldown_ms
    }

    pub fn record_success(&self) {
        self.fails.store(0, Ordering::SeqCst);
        self.opened_at_ms.store(0, Ordering::SeqCst);
    }

    pub fn record_failure(&self, now: u64, threshold: usize) {
        let fails = self.fails.fetch_add(1, Ordering::SeqCst) + 1;
        if fails >= threshold.max(1) {
            self.opened_at_ms.store(now, Ordering::SeqCst);
        }
    }

    pub fn state(&self, now: u64, cooldown_ms: u64) -> &'static str {
        let opened = self.opened_at_ms.load(Ordering::SeqCst);
        if opened == 0 {
            "closed"
        } else if now.saturating_sub(opened) >= cooldown_ms {
            "half-open"
        } else {
            "open"
        }
    }

    pub fn consecutive_failures(&self) -> usize {
        self.fails.load(Ordering::SeqCst)
    }
}

static BREAKERS: [BreakerState; 3] = [
    BreakerState::new(),
    BreakerState::new(),
    BreakerState::new(),
];

fn slot(name: &str) -> Option<&'static BreakerState> {
    PROVIDERS
        .iter()
        .position(|p| *p == name)
        .map(|i| &BREAKERS[i])
}

/// May `name` be hit right now? Unknown providers are always allowed.
pub fn allow(name: &str) -> bool {
    match slot(name) {
        None => true,
        Some(b) => b.allow(now_ms(), cooldown_secs() * 1000),
    }
}

pub fn record_success(name: &str) {
    if let Some(b) = slot(name) {
        b.record_success();
    }
}

pub fn record_failure(name: &str) {
    if let Some(b) = slot(name) {
        b.record_failure(now_ms(), threshold());
    }
}

/// `{provider: {state, consecutive_failures}}` for /stats and doctor.
pub fn status() -> serde_json::Value {
    let now = now_ms();
    let cd = cooldown_secs() * 1000;
    let mut map = serde_json::Map::new();
    for p in PROVIDERS {
        if let Some(b) = slot(p) {
            map.insert(
                (*p).to_string(),
                serde_json::json!({
                    "state": b.state(now, cd),
                    "consecutive_failures": b.consecutive_failures(),
                }),
            );
        }
    }
    serde_json::Value::Object(map)
}

/// Honest error text when a call is skipped because the circuit is open.
pub fn paused_error(name: &str) -> String {
    format!(
        "circuit open: {name} paused after {thr} consecutive failures \
         (cooldown {cd}s — see /stats or `neel-search doctor`)",
        thr = threshold(),
        cd = cooldown_secs()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_after_threshold_and_closes_on_success() {
        let b = BreakerState::new();
        assert!(b.allow(1_000, 5_000));
        b.record_failure(1_000, 3);
        b.record_failure(1_100, 3);
        assert!(b.allow(1_200, 5_000), "2 failures < threshold 3");
        b.record_failure(1_300, 3);
        assert!(!b.allow(1_400, 5_000), "open circuit blocks");
        assert_eq!(b.state(1_400, 5_000), "open");
        assert_eq!(b.state(6_400, 5_000), "half-open", "after cooldown");
        assert!(b.allow(6_400, 5_000), "half-open probe allowed");
        b.record_failure(6_500, 3);
        assert!(!b.allow(6_600, 5_000), "failed probe re-opens");
        assert!(b.allow(11_600, 5_000), "cooldown again");
        b.record_success();
        assert_eq!(b.state(11_700, 5_000), "closed");
        assert!(b.allow(11_700, 5_000));
        assert_eq!(b.consecutive_failures(), 0);
    }

    #[test]
    fn success_resets_consecutive_failures() {
        let b = BreakerState::new();
        b.record_failure(1, 3);
        b.record_failure(2, 3);
        b.record_success();
        b.record_failure(3, 3);
        assert!(b.allow(4, 5_000), "failures were reset by success");
    }

    #[test]
    fn unknown_provider_always_allowed_and_safe() {
        assert!(allow("nope-not-a-provider"));
        record_success("nope");
        record_failure("nope");
        assert_eq!(status()["duckduckgo-lite"]["state"], "closed");
    }

    #[test]
    fn paused_error_is_informative() {
        let msg = paused_error("wikipedia");
        assert!(msg.contains("circuit open"), "{msg}");
        assert!(msg.contains("wikipedia"), "{msg}");
    }
}
