//! `neel-search watch` — poll a query over time and report what changed.
//!
//! Each poll runs the normal provider fan-out; results are diffed against
//! the last GOOD snapshot by normalized URL (`search::dedupe_key`: www,
//! trailing slash and case insensitive). The first poll is a baseline (no
//! fake "additions"); failed polls are recorded honestly and the next
//! successful poll diffs against the last good snapshot. Built for
//! tracking news/pages that change (`neel-watch/v1` report).

use crate::search::{dedupe_key, ProviderStatus, SearchResult};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

/// Provider courtesy: never poll faster than this.
pub const MIN_INTERVAL_SECS: u64 = 5;
pub const DEFAULT_INTERVAL_SECS: u64 = 30;
pub const DEFAULT_TIMES: u32 = 3;
pub const MAX_TIMES: u32 = 100;

/// What changed between two polls (by normalized URL).
#[derive(Debug, Clone)]
pub struct WatchDelta {
    pub added: Vec<SearchResult>,
    pub removed: Vec<SearchResult>,
    pub kept: usize,
}

/// Pure diff: `added` = in next but not prev, `removed` = in prev but not
/// next, `kept` = count present in both.
pub fn diff_polls(prev: &[SearchResult], next: &[SearchResult]) -> WatchDelta {
    let prev_keys: HashSet<String> = prev.iter().map(|r| dedupe_key(&r.url)).collect();
    let next_keys: HashSet<String> = next.iter().map(|r| dedupe_key(&r.url)).collect();
    let added = next
        .iter()
        .filter(|r| !prev_keys.contains(&dedupe_key(&r.url)))
        .cloned()
        .collect();
    let removed = prev
        .iter()
        .filter(|r| !next_keys.contains(&dedupe_key(&r.url)))
        .cloned()
        .collect();
    let kept = next
        .iter()
        .filter(|r| prev_keys.contains(&dedupe_key(&r.url)))
        .count();
    WatchDelta {
        added,
        removed,
        kept,
    }
}

/// One poll's honest record (failures included).
#[derive(Debug, Clone)]
pub struct PollRecord {
    pub poll: usize,
    pub ts: u64,
    pub count: usize,
    pub added: usize,
    pub removed: usize,
    pub ok: bool,
    pub error: Option<String>,
}

/// Interval clamp: never below provider courtesy, missing/invalid = default.
pub fn clamp_interval(v: Option<u64>) -> u64 {
    v.unwrap_or(DEFAULT_INTERVAL_SECS).max(MIN_INTERVAL_SECS)
}

/// Poll-count clamp: 1..=MAX_TIMES, missing/invalid = default.
pub fn clamp_times(v: Option<u32>) -> u32 {
    v.unwrap_or(DEFAULT_TIMES).clamp(1, MAX_TIMES)
}

/// The `neel-watch/v1` report from the poll records.
pub fn build_report(
    query: &str,
    interval_s: u64,
    polls_requested: u32,
    records: &[PollRecord],
    providers_last: &BTreeMap<String, ProviderStatus>,
) -> Value {
    json!({
        "schema": "neel-watch/v1",
        "rule_code": crate::rulecode::WORKING,
        "query": query,
        "interval_s": interval_s,
        "polls_requested": polls_requested,
        "polls_run": records.len(),
        "first_count": records.first().map(|r| r.count).unwrap_or(0),
        "latest_count": records.last().map(|r| r.count).unwrap_or(0),
        "total_added": records.iter().map(|r| r.added).sum::<usize>(),
        "total_removed": records.iter().map(|r| r.removed).sum::<usize>(),
        "per_poll": records.iter().map(|r| json!({
            "poll": r.poll,
            "ts": r.ts,
            "count": r.count,
            "added": r.added,
            "removed": r.removed,
            "ok": r.ok,
            "error": r.error,
        })).collect::<Vec<_>>(),
        "providers_last": providers_last,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(url: &str) -> SearchResult {
        SearchResult {
            title: format!("t-{url}"),
            url: url.to_string(),
            snippet: "s".into(),
            engine: "test".into(),
        }
    }

    #[test]
    fn diff_detects_added_removed_and_kept() {
        let prev = vec![r("https://a.example/1"), r("https://b.example/2")];
        let next = vec![r("https://b.example/2"), r("https://c.example/3")];
        let d = diff_polls(&prev, &next);
        assert_eq!(d.added.len(), 1);
        assert_eq!(d.added[0].url, "https://c.example/3");
        assert_eq!(d.removed.len(), 1);
        assert_eq!(d.removed[0].url, "https://a.example/1");
        assert_eq!(d.kept, 1);
    }

    #[test]
    fn empty_prev_means_everything_is_new() {
        let d = diff_polls(&[], &[r("https://a.example/1")]);
        assert_eq!(d.added.len(), 1);
        assert_eq!(d.kept, 0);
        let d2 = diff_polls(&[r("https://a.example/1")], &[]);
        assert_eq!(d2.removed.len(), 1);
        assert_eq!(d2.kept, 0);
    }

    #[test]
    fn normalization_ignores_www_slash_fragments_and_host_case() {
        // Same page, different surface forms dedupe_key treats as equal:
        // www prefix, trailing slash, fragment, host case. (Paths stay
        // case-sensitive — RFC 3986 — so both sides use the same path case.)
        let prev = vec![r("https://WWW.Example.COM/Path/")];
        let next = vec![r("https://example.com/Path#section-2")];
        let d = diff_polls(&prev, &next);
        assert_eq!(d.kept, 1, "same normalized URL = kept");
        assert!(d.added.is_empty());
        assert!(d.removed.is_empty());
    }

    #[test]
    fn genuinely_different_paths_are_changes() {
        let prev = vec![r("https://example.com/Path")];
        let next = vec![r("https://example.com/other")];
        let d = diff_polls(&prev, &next);
        assert_eq!(d.kept, 0);
        assert_eq!(d.added.len(), 1);
        assert_eq!(d.removed.len(), 1);
    }

    #[test]
    fn identical_lists_are_no_change() {
        let xs = vec![r("https://a.example/1"), r("https://b.example/2")];
        let d = diff_polls(&xs, &xs);
        assert_eq!(d.kept, 2);
        assert!(d.added.is_empty());
        assert!(d.removed.is_empty());
    }

    #[test]
    fn clamps_are_provider_courteous() {
        assert_eq!(clamp_interval(None), DEFAULT_INTERVAL_SECS);
        assert_eq!(
            clamp_interval(Some(1)),
            MIN_INTERVAL_SECS,
            "never faster than 5s"
        );
        assert_eq!(clamp_interval(Some(60)), 60);
        assert_eq!(clamp_times(None), DEFAULT_TIMES);
        assert_eq!(clamp_times(Some(0)), 1);
        assert_eq!(clamp_times(Some(10_000)), MAX_TIMES);
    }

    #[test]
    fn report_shape_is_complete_and_honest() {
        let mut providers = BTreeMap::new();
        providers.insert(
            "bing-rss".to_string(),
            ProviderStatus {
                status: "ok".to_string(),
                count: 2,
                error: None,
            },
        );
        let records = vec![
            PollRecord {
                poll: 1,
                ts: 100,
                count: 5,
                added: 0,
                removed: 0,
                ok: true,
                error: None,
            },
            PollRecord {
                poll: 2,
                ts: 130,
                count: 0,
                added: 0,
                removed: 5,
                ok: false,
                error: Some("providers all failed".into()),
            },
            PollRecord {
                poll: 3,
                ts: 160,
                count: 6,
                added: 1,
                removed: 0,
                ok: true,
                error: None,
            },
        ];
        let v = build_report("q", 30, 3, &records, &providers);
        assert_eq!(v["schema"], json!("neel-watch/v1"));
        assert_eq!(v["polls_run"], json!(3));
        assert_eq!(v["first_count"], json!(5));
        assert_eq!(v["latest_count"], json!(6));
        assert_eq!(v["total_added"], json!(1));
        assert_eq!(v["total_removed"], json!(5));
        assert_eq!(v["per_poll"].as_array().unwrap().len(), 3);
        assert_eq!(v["per_poll"][1]["ok"], json!(false));
        assert!(v["per_poll"][1]["error"]
            .as_str()
            .unwrap()
            .contains("failed"));
        assert_eq!(v["providers_last"]["bing-rss"]["status"], json!("ok"));
    }
}
