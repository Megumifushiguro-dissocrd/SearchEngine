//! Optional disk-backed cache: identical queries survive server restarts.
//!
//! Android loves killing background processes — a warm disk cache makes
//! restarts cheap. JSONL store, bounded by `NEEL_DISK_CACHE_MB` (default
//! 16), TTL = `CACHE_TTL`, path `$NEEL_DISK_CACHE_PATH` or
//! `$XDG_CACHE_HOME/neelsearch/cache.jsonl` (fallback `~/.cache/...`),
//! disabled with `NEEL_DISK_CACHE=0`.
//!
//! Best-effort by design: any IO error degrades silently to the memory
//! cache — a search NEVER fails because of the disk. Lookup is a linear
//! scan (last entry per key wins) run only on memory-cache misses, so the
//! hot path stays in RAM.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Serialize, Deserialize)]
struct Entry {
    ts: u64,
    key: String,
    value: Value,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Is the disk cache enabled? (`NEEL_DISK_CACHE=0` disables; default on.)
pub fn enabled() -> bool {
    !matches!(
        std::env::var("NEEL_DISK_CACHE")
            .ok()
            .as_deref()
            .map(str::trim),
        Some("0")
    )
}

fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .ok()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Store path: `$NEEL_DISK_CACHE_PATH`, else `$XDG_CACHE_HOME/neelsearch/cache.jsonl`,
/// else `~/.cache/neelsearch/cache.jsonl`.
pub fn path() -> PathBuf {
    if let Some(p) = std::env::var("NEEL_DISK_CACHE_PATH")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        return PathBuf::from(p);
    }
    let base = std::env::var("XDG_CACHE_HOME")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home_dir().join(".cache"));
    base.join("neelsearch").join("cache.jsonl")
}

/// Size budget in bytes (`NEEL_DISK_CACHE_MB`, default 16).
pub fn budget_bytes() -> u64 {
    let mb = std::env::var("NEEL_DISK_CACHE_MB")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(16);
    mb.saturating_mul(1024 * 1024)
}

/// Pure lookup (path + clock injected so tests need no env or sleeping):
/// the LAST entry for `key` wins; expired or missing → `None`. Corrupt
/// lines are skipped silently.
pub fn get_at(path: &Path, key: &str, ttl_secs: u64, now: u64) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut found: Option<Value> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(e) = serde_json::from_str::<Entry>(line) {
            if e.key == key {
                found = if now.saturating_sub(e.ts) < ttl_secs {
                    Some(e.value)
                } else {
                    None
                };
            }
        }
    }
    found
}

/// Append one entry (compacting first when the budget would be exceeded).
pub fn put_at(path: &Path, key: &str, value: &Value, now: u64) -> std::io::Result<()> {
    put_at_budget(path, key, value, now, budget_bytes())
}

/// Pure append with an explicit budget (tests inject small budgets; no env
/// races). Compacts to half the budget when the file would overflow.
pub fn put_at_budget(
    path: &Path,
    key: &str,
    value: &Value,
    now: u64,
    budget: u64,
) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let entry = Entry {
        ts: now,
        key: key.to_string(),
        value: value.clone(),
    };
    let mut line = serde_json::to_string(&entry)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    line.push('\n');
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size > 0 && size + line.len() as u64 > budget {
        compact(path, budget / 2)?;
    }
    use std::io::Write;
    let mut fh = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    fh.write_all(line.as_bytes())?;
    Ok(())
}

/// Keep the newest entries that fit in `keep_bytes`; atomic rewrite
/// (tmp + rename) so a crash mid-compact can't corrupt the store.
pub fn compact(path: &Path, keep_bytes: u64) -> std::io::Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let mut kept: Vec<&str> = Vec::new();
    let mut total = 0usize;
    for line in text.lines().rev() {
        let l = line.len() + 1;
        if total + l > keep_bytes as usize && !kept.is_empty() {
            break;
        }
        total += l;
        kept.push(line);
    }
    kept.reverse();
    let tmp = path.with_extension("tmp");
    {
        use std::io::Write;
        let mut fh = std::fs::File::create(&tmp)?;
        for l in &kept {
            writeln!(fh, "{l}")?;
        }
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Wipe the store (`neel-search clear-cache`).
pub fn clear() -> std::io::Result<()> {
    match std::fs::remove_file(path()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Env/home-aware convenience wrappers (best-effort, never panic).
pub fn get(key: &str, ttl_secs: u64) -> Option<Value> {
    get_at(&path(), key, ttl_secs, now_secs())
}

pub fn put(key: &str, value: &Value) {
    let _ = put_at(&path(), key, value, now_secs());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn test_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "neel-diskcache-{}-{}.jsonl",
            std::process::id(),
            name
        ))
    }

    #[test]
    fn roundtrip_ttl_and_last_write_wins() {
        let path = test_path("roundtrip");
        put_at(&path, "k1", &json!({"a": 1}), 1000).unwrap();
        assert_eq!(get_at(&path, "k1", 500, 1200), Some(json!({"a": 1})));
        assert_eq!(get_at(&path, "k1", 100, 1200), None, "expired");
        assert_eq!(get_at(&path, "k2", 500, 1200), None, "missing key");
        put_at(&path, "k1", &json!({"a": 2}), 1100).unwrap();
        assert_eq!(
            get_at(&path, "k1", 500, 1200),
            Some(json!({"a": 2})),
            "newest write wins"
        );
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn corrupt_lines_are_skipped() {
        let path = test_path("corrupt");
        std::fs::write(
            &path,
            "not json\n{\"ts\": 1, \"key\": \"k\", \"value\": {\"x\": true}}\n{{bad\n",
        )
        .unwrap();
        assert_eq!(get_at(&path, "k", 100, 50), Some(json!({"x": true})));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn compaction_keeps_newest_within_budget() {
        let path = test_path("compact");
        for i in 0..50 {
            put_at_budget(
                &path,
                &format!("k{i}"),
                &json!({"i": i, "pad": "x".repeat(200)}),
                1000 + i,
                2000,
            )
            .unwrap();
        }
        let size = std::fs::metadata(&path).unwrap().len();
        assert!(size < 2000, "file stays near budget, got {size}");
        assert!(
            get_at(&path, "k49", 1_000_000, 1_100).is_some(),
            "newest entry survives compaction"
        );
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn missing_file_is_fine() {
        let path = test_path("missing-file-check");
        let _ = std::fs::remove_file(&path);
        assert_eq!(get_at(&path, "k", 10, 100), None);
        assert!(
            compact(&path, 1000).is_ok(),
            "compacting a missing file is a no-op"
        );
    }
}
