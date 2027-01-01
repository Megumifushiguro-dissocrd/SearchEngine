//! Per-provider observability: call counts, outcome counts and latency.
//!
//! Powers the `providers` block of `/stats` and `neel-search doctor`, so
//! rate-limit episodes are visible instead of vibes: which provider, how
//! many calls, how many ok/empty/error, average and max latency, and the
//! last error text.

use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub struct ProviderCounter {
    calls: AtomicU64,
    ok: AtomicU64,
    empty: AtomicU64,
    error: AtomicU64,
    latency_sum_ms: AtomicU64,
    latency_max_ms: AtomicU64,
    last_error: Mutex<Option<String>>,
}

impl ProviderCounter {
    pub const fn new() -> Self {
        Self {
            calls: AtomicU64::new(0),
            ok: AtomicU64::new(0),
            empty: AtomicU64::new(0),
            error: AtomicU64::new(0),
            latency_sum_ms: AtomicU64::new(0),
            latency_max_ms: AtomicU64::new(0),
            last_error: Mutex::new(None),
        }
    }

    /// Record one provider call. `ok` = the provider responded and yielded
    /// results; `empty` = responded but no results; otherwise an error.
    pub fn record(&self, ok: bool, empty: bool, latency_ms: u64, err: Option<&str>) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        if ok {
            self.ok.fetch_add(1, Ordering::Relaxed);
            if empty {
                self.empty.fetch_add(1, Ordering::Relaxed);
            }
        } else {
            self.error.fetch_add(1, Ordering::Relaxed);
            if let Some(e) = err {
                if let Ok(mut g) = self.last_error.lock() {
                    *g = Some(e.chars().take(300).collect());
                }
            }
        }
        self.latency_sum_ms.fetch_add(latency_ms, Ordering::Relaxed);
        self.latency_max_ms.fetch_max(latency_ms, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> Value {
        let calls = self.calls.load(Ordering::Relaxed);
        let sum = self.latency_sum_ms.load(Ordering::Relaxed);
        json!({
            "calls": calls,
            "ok": self.ok.load(Ordering::Relaxed),
            "empty": self.empty.load(Ordering::Relaxed),
            "error": self.error.load(Ordering::Relaxed),
            "avg_ms": if calls > 0 { sum / calls } else { 0 },
            "max_ms": self.latency_max_ms.load(Ordering::Relaxed),
            "last_error": self.last_error.lock().map(|g| g.clone()).unwrap_or(None),
        })
    }
}

static COUNTERS: [ProviderCounter; 3] = [
    ProviderCounter::new(),
    ProviderCounter::new(),
    ProviderCounter::new(),
];

fn slot(name: &str) -> Option<&'static ProviderCounter> {
    crate::breaker::PROVIDERS
        .iter()
        .position(|p| *p == name)
        .map(|i| &COUNTERS[i])
}

/// Record one completed provider call (unknown names are ignored).
pub fn record(name: &str, ok: bool, empty: bool, latency_ms: u64, err: Option<&str>) {
    if let Some(c) = slot(name) {
        c.record(ok, empty, latency_ms, err);
    }
}

/// `{provider: {calls, ok, empty, error, avg_ms, max_ms, last_error}}`.
pub fn snapshot() -> Value {
    let mut map = Map::new();
    for p in crate::breaker::PROVIDERS {
        if let Some(c) = slot(p) {
            map.insert((*p).to_string(), c.snapshot());
        }
    }
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counter_math_and_snapshot_shape() {
        let c = ProviderCounter::new();
        c.record(true, false, 100, None);
        c.record(true, true, 300, None);
        c.record(false, false, 0, Some("boom"));
        let s = c.snapshot();
        assert_eq!(s["calls"], json!(3));
        assert_eq!(s["ok"], json!(2));
        assert_eq!(s["empty"], json!(1));
        assert_eq!(s["error"], json!(1));
        assert_eq!(s["avg_ms"], json!(133)); // (100+300+0)/3
        assert_eq!(s["max_ms"], json!(300));
        assert_eq!(s["last_error"], json!("boom"));
    }

    #[test]
    fn zero_calls_avg_is_zero() {
        let c = ProviderCounter::new();
        let s = c.snapshot();
        assert_eq!(s["avg_ms"], json!(0));
        assert!(s["last_error"].is_null());
    }

    #[test]
    fn global_snapshot_has_all_providers() {
        let s = snapshot();
        for p in crate::breaker::PROVIDERS {
            assert!(s[p].is_object(), "missing provider {p}");
            assert!(s[p]["calls"].is_u64());
        }
    }

    #[test]
    fn long_errors_are_truncated() {
        let c = ProviderCounter::new();
        c.record(false, false, 5, Some(&"x".repeat(5000)));
        let s = c.snapshot();
        assert_eq!(s["last_error"].as_str().unwrap().len(), 300);
    }
}
