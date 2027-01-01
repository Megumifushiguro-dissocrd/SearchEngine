//! Super-fast batch search: parallel query fan-out + cross-query ranking.
//!
//! Every hot path is Rust. A bounded thread pool runs
//! `search::web_search_detailed` per query in parallel; aggregation then
//! dedupes results globally, ranks URLs by how many queries surfaced them,
//! and computes latency / throughput / provider statistics. No Python loop
//! participates anywhere in the pipeline — the Python wrapper is a thin shim
//! that execs the native binary.

use crate::search::{self, WebSearchOutcome};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// Cap on queries per turbo run (honest guard against accidental floods).
pub const MAX_QUERIES: usize = 500;

/// Turbo run tunables.
#[derive(Clone, Debug)]
pub struct TurboOptions {
    /// Worker threads (clamped to 1..=16 inside the pool).
    pub threads: usize,
    /// Per-query result cap (0 = unlimited).
    pub limit: usize,
    /// Size of the cross-query ranked list.
    pub top: usize,
}

impl Default for TurboOptions {
    fn default() -> Self {
        Self {
            threads: 4,
            limit: 5,
            top: 20,
        }
    }
}

/// One query's outcome, fed to aggregation.
pub struct QueryOutcome {
    pub query: String,
    pub elapsed: Duration,
    pub outcome: Option<WebSearchOutcome>,
    pub error: Option<String>,
}

/// Split queries into runnable (trimmed, non-empty) and a skipped count. Pure.
pub fn prepare(queries: &[String]) -> (Vec<String>, usize) {
    let mut run = Vec::new();
    let mut skipped = 0usize;
    for q in queries {
        let t = q.trim();
        if t.is_empty() {
            skipped += 1;
        } else {
            run.push(t.to_string());
        }
    }
    (run, skipped)
}

/// Bounded parallel pool: run `worker(index, item)` on `threads` worker
/// threads. Every item is processed exactly once; results come back in input
/// order. Generic over the work fn so unit tests can exercise it offline.
pub fn run_pool<T, R, F>(items: Vec<T>, threads: usize, worker: F) -> Vec<R>
where
    T: Send + 'static,
    R: Send + 'static,
    F: Fn(usize, T) -> R + Send + Sync + 'static,
{
    let n = items.len();
    if n == 0 {
        return Vec::new();
    }
    let threads = threads.clamp(1, 16).min(n);
    // std::mpsc::Receiver is not cloneable: every worker gets its own
    // channel and items are distributed round-robin (static split — the
    // queries are uniformly network-bound; input order is restored via the
    // index tag).
    let mut senders = Vec::with_capacity(threads);
    let mut recvs = Vec::with_capacity(threads);
    for _ in 0..threads {
        let (tx, rx) = mpsc::channel::<(usize, T)>();
        senders.push(tx);
        recvs.push(rx);
    }
    let out = Arc::new(Mutex::new(Vec::with_capacity(n)));
    let worker = Arc::new(worker);
    let mut handles = Vec::with_capacity(threads);
    for rx in recvs {
        let out = Arc::clone(&out);
        let worker = Arc::clone(&worker);
        handles.push(std::thread::spawn(move || {
            for (idx, item) in rx {
                let r = worker(idx, item);
                out.lock().unwrap().push((idx, r));
            }
        }));
    }
    for (idx, item) in items.into_iter().enumerate() {
        let _ = senders[idx % threads].send((idx, item));
    }
    drop(senders); // workers drain their channels and exit
    for h in handles {
        let _ = h.join();
    }
    let mut guard = out.lock().unwrap();
    guard.sort_by_key(|(i, _)| *i);
    let pairs = std::mem::take(&mut *guard);
    drop(guard);
    pairs.into_iter().map(|(_, r)| r).collect()
}

fn r4(x: f64) -> f64 {
    (x * 10000.0).round() / 10000.0
}

/// Latency stats in seconds — pure; percentiles are pinned by tests.
pub fn latency_stats(seconds: &[f64]) -> Value {
    if seconds.is_empty() {
        return json!({"avg": null, "min": null, "p50": null, "p95": null, "max": null});
    }
    let mut v = seconds.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = v.len();
    let pick = |q: f64| v[(q * (n - 1) as f64).round() as usize];
    json!({
        "avg": r4(v.iter().sum::<f64>() / n as f64),
        "min": r4(v[0]),
        "p50": r4(pick(0.5)),
        "p95": r4(pick(0.95)),
        "max": r4(v[n - 1]),
    })
}

/// Provider status tally {provider: {ok, empty, error}} — pure.
pub fn provider_tally(outcomes: &[QueryOutcome]) -> Value {
    let mut map: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    for o in outcomes {
        if let Some(w) = &o.outcome {
            for (name, st) in &w.providers {
                let e = map.entry(name.clone()).or_insert((0, 0, 0));
                match st.status.as_str() {
                    "ok" => e.0 += 1,
                    "empty" => e.1 += 1,
                    _ => e.2 += 1,
                }
            }
        }
    }
    let mut out: BTreeMap<String, Value> = BTreeMap::new();
    for (name, (ok, empty, err)) in map {
        out.insert(name, json!({"ok": ok, "empty": empty, "error": err}));
    }
    json!(out)
}

struct RankedAcc {
    url: String,
    title: String,
    snippet: String,
    engines: Vec<String>,
    queries: Vec<String>,
    hits: usize,
    first_idx: usize,
}

/// Aggregate outcomes into the final turbo report — pure.
pub fn aggregate(
    outcomes: Vec<QueryOutcome>,
    opts: &TurboOptions,
    wall: Duration,
    requested: usize,
    skipped_empty: usize,
) -> Value {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut ranked: Vec<RankedAcc> = Vec::new();
    let mut results_total = 0usize;
    let mut queries_ok = 0usize;
    let mut queries_empty = 0usize;
    let mut queries_error = 0usize;
    let mut latencies: Vec<f64> = Vec::with_capacity(outcomes.len());
    let mut per_query: Vec<Value> = Vec::with_capacity(outcomes.len());

    for o in &outcomes {
        latencies.push(o.elapsed.as_secs_f64());
        let mut items: Vec<&search::SearchResult> = o
            .outcome
            .as_ref()
            .map(|w| w.results.iter().collect())
            .unwrap_or_default();
        if opts.limit > 0 && items.len() > opts.limit {
            items.truncate(opts.limit);
        }
        if o.error.is_some() {
            queries_error += 1;
        } else if items.is_empty() {
            queries_empty += 1;
        } else {
            queries_ok += 1;
        }
        results_total += items.len();

        let providers = o
            .outcome
            .as_ref()
            .map(|w| {
                json!(w
                    .providers
                    .iter()
                    .map(|(k, st)| { (k.clone(), json!({"status": st.status, "count": st.count})) })
                    .collect::<BTreeMap<_, _>>())
            })
            .unwrap_or(Value::Null);

        let mut qresults: Vec<Value> = Vec::with_capacity(items.len());
        for r in &items {
            let key = search::dedupe_key(&r.url);
            match seen.get(&key).copied() {
                Some(idx) => {
                    let acc = &mut ranked[idx];
                    acc.hits += 1;
                    if !acc.engines.iter().any(|e| *e == r.engine) {
                        acc.engines.push(r.engine.clone());
                    }
                    if acc.queries.len() < 5 && !acc.queries.iter().any(|q| *q == o.query) {
                        acc.queries.push(o.query.clone());
                    }
                }
                None => {
                    seen.insert(key, ranked.len());
                    ranked.push(RankedAcc {
                        url: r.url.clone(),
                        title: r.title.clone(),
                        snippet: r.snippet.clone(),
                        engines: vec![r.engine.clone()],
                        queries: vec![o.query.clone()],
                        hits: 1,
                        first_idx: ranked.len(),
                    });
                }
            }
            qresults.push(json!({
                "title": r.title,
                "url": r.url,
                "snippet": r.snippet,
                "engine": r.engine,
            }));
        }

        per_query.push(json!({
            "query": o.query,
            "count": qresults.len(),
            "elapsed_s": r4(o.elapsed.as_secs_f64()),
            "error": o.error,
            "providers": providers,
            "results": qresults,
        }));
    }

    // Rank: hits desc, then first-seen order (stable tie-break).
    ranked.sort_by(|a, b| b.hits.cmp(&a.hits).then(a.first_idx.cmp(&b.first_idx)));
    ranked.truncate(opts.top);
    let top_json: Vec<Value> = ranked
        .iter()
        .map(|a| {
            json!({
                "url": a.url,
                "title": a.title,
                "hits": a.hits,
                "engines": a.engines,
                "queries": a.queries,
                "snippet": a.snippet,
            })
        })
        .collect();

    let run = outcomes.len();
    let wall_s = wall.as_secs_f64();
    json!({
        "schema": "neel-turbo/v1",
        "rule_code": crate::rulecode::WORKING,
        "mode": "turbo",
        "queries_requested": requested,
        "queries_run": run,
        "skipped_empty": skipped_empty,
        "threads": opts.threads,
        "limit_per_query": opts.limit,
        "wall_seconds": r4(wall_s),
        "throughput_qps": if wall_s > 0.0 { json!(r4(run as f64 / wall_s)) } else { Value::Null },
        "queries_ok": queries_ok,
        "queries_empty": queries_empty,
        "queries_error": queries_error,
        "results_total": results_total,
        "unique_results": seen.len(),
        "latency_s": latency_stats(&latencies),
        "providers": provider_tally(&outcomes),
        "ranked_top": top_json,
        "per_query": per_query,
    })
}

/// Run the super-fast batch search and return the full report JSON.
pub fn turbo_search(queries: &[String], opts: &TurboOptions) -> Result<Value, String> {
    let (qs, skipped) = prepare(queries);
    if qs.len() > MAX_QUERIES {
        return Err(format!(
            "too many queries: {} > MAX_QUERIES {MAX_QUERIES}",
            qs.len()
        ));
    }
    if qs.is_empty() {
        return Err("no non-empty queries given".to_string());
    }
    let t0 = Instant::now();
    let outcomes: Vec<QueryOutcome> = run_pool(qs, opts.threads, |_idx, q| {
        let t = Instant::now();
        let res = search::web_search_detailed(&q);
        let elapsed = t.elapsed();
        match res {
            Ok(outcome) => QueryOutcome {
                query: q,
                elapsed,
                outcome: Some(outcome),
                error: None,
            },
            Err(e) => QueryOutcome {
                query: q,
                elapsed,
                outcome: None,
                error: Some(e),
            },
        }
    });
    let wall = t0.elapsed();
    let report = aggregate(outcomes, opts, wall, queries.len(), skipped);
    // Best-effort history (never fails a run).
    crate::history::record_turbo(
        queries.len(),
        report["queries_ok"].as_u64().unwrap_or(0) as usize,
    );
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{ProviderStatus, SearchResult};
    use std::sync::Arc;

    fn outcome(query: &str, urls: &[&str]) -> QueryOutcome {
        let results: Vec<SearchResult> = urls
            .iter()
            .enumerate()
            .map(|(i, u)| SearchResult {
                title: format!("t{i}"),
                url: u.to_string(),
                snippet: format!("s{i}"),
                engine: "test".to_string(),
            })
            .collect();
        let mut providers = BTreeMap::new();
        providers.insert(
            "test".to_string(),
            ProviderStatus {
                status: "ok".to_string(),
                count: results.len(),
                error: None,
            },
        );
        QueryOutcome {
            query: query.to_string(),
            elapsed: Duration::from_millis(10),
            outcome: Some(WebSearchOutcome { results, providers }),
            error: None,
        }
    }

    #[test]
    fn pool_runs_every_item_once_in_order() {
        let items: Vec<usize> = (0..23).collect();
        let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let c = Arc::clone(&counter);
        let out = run_pool(items, 4, move |_idx, item| {
            c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            item * 2
        });
        assert_eq!(counter.load(std::sync::atomic::Ordering::SeqCst), 23);
        assert_eq!(out, (0..23).map(|i| i * 2).collect::<Vec<_>>());
    }

    #[test]
    fn pool_handles_empty_and_more_threads_than_items() {
        let out: Vec<u32> = run_pool(Vec::new(), 4, |_i, x| x);
        assert!(out.is_empty());
        let out = run_pool(vec![1u32, 2], 16, |_i, x| x + 1);
        assert_eq!(out, vec![2, 3]);
    }

    #[test]
    fn prepare_splits_empty_queries() {
        let (run, skipped) = prepare(&[
            "a".to_string(),
            "  ".to_string(),
            "".to_string(),
            "b".to_string(),
        ]);
        assert_eq!(run, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(skipped, 2);
    }

    #[test]
    fn latency_percentiles_are_pinned() {
        let s = latency_stats(&[1.0, 2.0, 3.0, 4.0]);
        assert_eq!(s["avg"], json!(2.5));
        assert_eq!(s["min"], json!(1.0));
        assert_eq!(s["p50"], json!(3.0));
        assert_eq!(s["p95"], json!(4.0));
        assert_eq!(s["max"], json!(4.0));
        assert!(latency_stats(&[])["avg"].is_null());
    }

    #[test]
    fn aggregate_ranks_shared_urls_and_counts() {
        let o1 = outcome(
            "q one",
            &["https://shared.example/x", "https://only1.example/y"],
        );
        let o2 = outcome(
            "q two",
            &["https://shared.example/x/", "https://only2.example/z"],
        );
        let opts = TurboOptions {
            threads: 2,
            limit: 0,
            top: 10,
        };
        let rep = aggregate(vec![o1, o2], &opts, Duration::from_millis(200), 2, 0);
        assert_eq!(rep["unique_results"], json!(3));
        assert_eq!(rep["results_total"], json!(4));
        let top = rep["ranked_top"].as_array().unwrap();
        assert_eq!(top[0]["url"], json!("https://shared.example/x"));
        assert_eq!(top[0]["hits"], json!(2));
        assert_eq!(top[0]["queries"].as_array().unwrap().len(), 2);
        assert_eq!(rep["queries_ok"], json!(2));
        assert!((rep["throughput_qps"].as_f64().unwrap() - 10.0).abs() < 0.01);
    }

    #[test]
    fn aggregate_limit_truncates_per_query() {
        let o = outcome(
            "q",
            &[
                "https://a.example/1",
                "https://a.example/2",
                "https://a.example/3",
            ],
        );
        let opts = TurboOptions {
            threads: 1,
            limit: 2,
            top: 10,
        };
        let rep = aggregate(vec![o], &opts, Duration::from_secs(1), 1, 0);
        assert_eq!(rep["results_total"], json!(2));
        assert_eq!(rep["per_query"][0]["count"], json!(2));
        assert_eq!(rep["per_query"][0]["results"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn aggregate_error_and_empty_buckets() {
        let mut o_err = outcome("bad", &[]);
        o_err.outcome = None;
        o_err.error = Some("all providers failed".to_string());
        let o_empty = outcome("none", &[]);
        let rep = aggregate(
            vec![o_err, o_empty],
            &TurboOptions::default(),
            Duration::from_millis(20),
            2,
            0,
        );
        assert_eq!(rep["queries_error"], json!(1));
        assert_eq!(rep["queries_empty"], json!(1));
        assert_eq!(rep["latency_s"]["avg"], json!(0.01));
    }

    #[test]
    fn provider_tally_counts_statuses() {
        let mut o = outcome("q", &["https://x.example/1"]);
        if let Some(w) = o.outcome.as_mut() {
            let mut p = BTreeMap::new();
            p.insert(
                "ddg".to_string(),
                ProviderStatus {
                    status: "ok".to_string(),
                    count: 1,
                    error: None,
                },
            );
            p.insert(
                "wiki".to_string(),
                ProviderStatus {
                    status: "error".to_string(),
                    count: 0,
                    error: Some("x".to_string()),
                },
            );
            p.insert(
                "bing".to_string(),
                ProviderStatus {
                    status: "empty".to_string(),
                    count: 0,
                    error: None,
                },
            );
            w.providers = p;
        }
        let t = provider_tally(&[o]);
        assert_eq!(t["ddg"]["ok"], json!(1));
        assert_eq!(t["wiki"]["error"], json!(1));
        assert_eq!(t["bing"]["empty"], json!(1));
    }

    #[test]
    fn too_many_queries_is_an_honest_error() {
        let qs: Vec<String> = (0..MAX_QUERIES + 1).map(|i| format!("q{i}")).collect();
        let err = turbo_search(&qs, &TurboOptions::default()).unwrap_err();
        assert!(err.contains("too many queries"), "{err}");
    }
}
