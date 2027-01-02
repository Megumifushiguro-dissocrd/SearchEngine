//! Query profiling — where did this query's time actually go?
//!
//! `neel-search profile "query"` runs ONE real search and reports the
//! honest breakdown: wall time, per-provider status/counts, how many
//! provider calls THIS query triggered (provstats delta), breaker states,
//! and the rule code. Nothing estimated — every number is measured.

use serde_json::{json, Value};

/// Snapshot of the cumulative provider counters (for delta math).
fn counter_snapshot() -> serde_json::Value {
    crate::provstats::snapshot()
}

fn delta(before: &Value, after: &Value, name: &str, field: &str) -> u64 {
    let b = before[name][field].as_u64().unwrap_or(0);
    let a = after[name][field].as_u64().unwrap_or(0);
    a.saturating_sub(b)
}

/// Pure: build the profile report from measured inputs (testable without
/// running a search).
pub fn build_report(
    query: &str,
    total_ms: u128,
    before: &Value,
    after: &Value,
    providers: &Value,
    result_count: usize,
) -> Value {
    let names = crate::breaker::PROVIDERS.to_vec();
    let mut calls = serde_json::Map::new();
    for name in names {
        calls.insert(
            (*name).to_string(),
            json!({
                "calls_this_query": delta(before, after, name, "calls"),
                "ok_this_query": delta(before, after, name, "ok"),
                "error_this_query": delta(before, after, name, "error"),
            }),
        );
    }
    json!({
        "rule_code": crate::rulecode::WORKING,
        "schema": "neel-profile/v1",
        "query": query,
        "total_ms": total_ms,
        "result_count": result_count,
        "providers": providers,
        "per_provider_this_query": calls,
        "breakers": crate::breaker::status(),
        "note": "per_provider_this_query = real provider calls THIS query triggered (single-flight may reduce the count under concurrency); total_ms is wall time including cache checks",
    })
}

/// Run one real search and profile it (honest measurement, real providers).
pub fn profile_query(query: &str) -> Result<Value, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("empty query".to_string());
    }
    let before = counter_snapshot();
    let t0 = std::time::Instant::now();
    let resp = crate::NeelSearchEngine::new().ask(query)?;
    let total_ms = t0.elapsed().as_millis();
    let after = counter_snapshot();
    let providers = serde_json::to_value(&resp.providers).unwrap_or(Value::Null);
    Ok(build_report(
        query, total_ms, &before, &after, &providers, resp.count,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_math_is_saturating_and_correct() {
        let before = json!({"bing-rss": {"calls": 5, "ok": 4, "error": 1}});
        let after = json!({"bing-rss": {"calls": 8, "ok": 7, "error": 1}});
        assert_eq!(delta(&before, &after, "bing-rss", "calls"), 3);
        assert_eq!(delta(&before, &after, "bing-rss", "ok"), 3);
        assert_eq!(delta(&before, &after, "bing-rss", "error"), 0);
        // Counters never go backwards in practice; saturating keeps it safe.
        let back = json!({"bing-rss": {"calls": 1}});
        assert_eq!(delta(&before, &back, "bing-rss", "calls"), 0);
        assert_eq!(delta(&before, &after, "missing", "calls"), 0);
    }

    #[test]
    fn report_shape_is_complete_and_honest() {
        let before = json!({});
        let after = json!({
            "duckduckgo-lite": {"calls": 1, "ok": 1, "error": 0},
            "bing-rss": {"calls": 1, "ok": 0, "error": 1},
        });
        let providers = json!({
            "duckduckgo-lite": {"status": "ok", "count": 5},
            "bing-rss": {"status": "error", "count": 0, "error": "boom"},
        });
        let v = build_report("q", 1234, &before, &after, &providers, 5);
        assert_eq!(v["schema"], json!("neel-profile/v1"));
        assert_eq!(v["rule_code"], json!(1299));
        assert_eq!(v["total_ms"], json!(1234));
        assert_eq!(
            v["per_provider_this_query"]["duckduckgo-lite"]["calls_this_query"],
            json!(1)
        );
        assert_eq!(
            v["per_provider_this_query"]["bing-rss"]["error_this_query"],
            json!(1)
        );
        assert!(v["note"].as_str().unwrap().contains("real provider calls"));
    }

    #[test]
    fn empty_query_is_rejected() {
        assert!(profile_query("   ").is_err());
    }
}
