//! Bounded query history: every search appends a small record so users and
//! agents can revisit what was asked (`neel-search history`).
//!
//! JSONL at `$NEEL_HISTORY_PATH` or `~/.neelsearch/history.jsonl`; capped at
//! `NEEL_HISTORY_MAX` entries (default 500); `NEEL_HISTORY=0` disables.
//! Best-effort by design: history NEVER fails or blocks a search.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .ok()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Is history recording enabled? (`NEEL_HISTORY=0` disables; default on.)
pub fn enabled() -> bool {
    !matches!(
        std::env::var("NEEL_HISTORY").ok().as_deref().map(str::trim),
        Some("0")
    )
}

/// Store path: `$NEEL_HISTORY_PATH`, else `~/.neelsearch/history.jsonl`.
pub fn path() -> PathBuf {
    if let Some(p) = std::env::var("NEEL_HISTORY_PATH")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        return PathBuf::from(p);
    }
    home_dir().join(".neelsearch").join("history.jsonl")
}

/// Cap in entries (`NEEL_HISTORY_MAX`, default 500).
pub fn max_entries() -> usize {
    std::env::var("NEEL_HISTORY_MAX")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or(500)
}

/// Pure record builder (testable without IO).
pub fn make_record(
    kind: &str,
    query: &str,
    count: usize,
    top: &[String],
    providers_ok: &[String],
) -> Value {
    json!({
        "ts": now_secs(),
        "kind": kind,
        "query": query,
        "count": count,
        "top": top,
        "providers": providers_ok,
    })
}

/// Pure append with a cap: when the file exceeds `max` entries it is
/// rewritten (atomically) keeping the newest half.
pub fn record_at(path: &Path, rec: &Value, max: usize) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut line = serde_json::to_string(rec)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    line.push('\n');
    use std::io::Write;
    let mut fh = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    fh.write_all(line.as_bytes())?;
    drop(fh);

    let text = std::fs::read_to_string(path)?;
    let n = text.lines().count();
    let cap = max.max(10);
    if n > cap {
        let keep = (cap / 2).max(5);
        let mut kept: Vec<&str> = text.lines().rev().take(keep).collect();
        kept.reverse();
        let tmp = path.with_extension("tmp");
        {
            let mut out = std::fs::File::create(&tmp)?;
            for l in &kept {
                writeln!(out, "{l}")?;
            }
        }
        std::fs::rename(&tmp, path)?;
    }
    Ok(())
}

/// Pure load: newest FIRST, optional substring grep on the query, capped.
pub fn load_at(path: &Path, limit: usize, grep: Option<&str>) -> Vec<Value> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(_) => return Vec::new(),
    };
    let mut out: Vec<Value> = Vec::new();
    for line in text.lines().rev() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            if let Some(pat) = grep {
                let q = v.get("query").and_then(|q| q.as_str()).unwrap_or("");
                if !q.to_lowercase().contains(&pat.to_lowercase()) {
                    continue;
                }
            }
            out.push(v);
            if out.len() >= limit.max(1) {
                break;
            }
        }
    }
    out
}

/// Wipe the store (`neel-search history --clear`).
pub fn clear() -> std::io::Result<()> {
    match std::fs::remove_file(path()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Best-effort env-aware wrappers (never fail a search).
pub fn record_search(query: &str, count: usize, top: &[String], providers_ok: &[String]) {
    if !enabled() {
        return;
    }
    let rec = make_record("search", query, count, top, providers_ok);
    let _ = record_at(&path(), &rec, max_entries());
}

pub fn record_research(topic: &str, count: usize) {
    if !enabled() {
        return;
    }
    let rec = make_record("research", topic, count, &[], &[]);
    let _ = record_at(&path(), &rec, max_entries());
}

pub fn record_turbo(n_queries: usize, n_ok: usize) {
    if !enabled() {
        return;
    }
    let rec = make_record(
        "turbo",
        &format!("turbo batch: {n_queries} queries"),
        n_ok,
        &[],
        &[],
    );
    let _ = record_at(&path(), &rec, max_entries());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "neel-history-{}-{}.jsonl",
            std::process::id(),
            name
        ))
    }

    #[test]
    fn record_and_load_roundtrip_newest_first() {
        let path = test_path("roundtrip");
        let _ = std::fs::remove_file(&path);
        record_at(
            &path,
            &make_record("search", "alpha", 3, &["u1".into()], &["ddg".into()]),
            500,
        )
        .unwrap();
        record_at(&path, &make_record("search", "beta", 5, &[], &[]), 500).unwrap();
        let all = load_at(&path, 10, None);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0]["query"], json!("beta"), "newest first");
        assert_eq!(all[1]["query"], json!("alpha"));
        assert_eq!(all[1]["count"], json!(3));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn cap_keeps_newest_half() {
        let path = test_path("cap");
        let _ = std::fs::remove_file(&path);
        for i in 0..60 {
            record_at(
                &path,
                &make_record("search", &format!("q{i}"), i as usize, &[], &[]),
                20,
            )
            .unwrap();
        }
        let lines = std::fs::read_to_string(&path).unwrap().lines().count();
        assert!(lines <= 20, "capped at half of max, got {lines}");
        let all = load_at(&path, 100, None);
        assert_eq!(all[0]["query"], json!("q59"), "newest survives");
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn grep_filters_case_insensitively() {
        let path = test_path("grep");
        let _ = std::fs::remove_file(&path);
        record_at(
            &path,
            &make_record("search", "Rust Release Notes", 1, &[], &[]),
            500,
        )
        .unwrap();
        record_at(&path, &make_record("search", "python", 2, &[], &[]), 500).unwrap();
        let hits = load_at(&path, 10, Some("RUST"));
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["query"], json!("Rust Release Notes"));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn corrupt_and_missing_files_are_fine() {
        let path = test_path("corrupt");
        std::fs::write(&path, "garbage\n{\"kind\":\"search\",\"query\":\"ok\"}\n").unwrap();
        let all = load_at(&path, 10, None);
        assert_eq!(all.len(), 1);
        std::fs::remove_file(&path).ok();
        assert!(load_at(&Path::new("/nonexistent/neel/history.jsonl"), 5, None).is_empty());
    }
}
