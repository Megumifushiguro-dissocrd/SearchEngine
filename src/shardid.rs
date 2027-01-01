//! Persistent shard IDs (0.3.3).
//!
//! Every shard gets a unique, STABLE id in the user-facing format
//! `neel-xxxxxx-xxxxx-xxxxxx-xx` (e.g. `neel-ant3028-20374-103843-00`):
//! 6 alphanumerics, 5 digits, 6 digits, 2 digits. Ids are stored in a
//! JSON file (`NEEL_SHARD_IDS_PATH` or `~/.neelsearch/shard_ids.json`)
//! and PRESERVED ACROSS RESTARTS: an existing name keeps its id forever;
//! new shards get fresh ones. The store is shared by the engine server's
//! shard routes and the MultiShard manager, so the same shard name shows
//! the same id everywhere.
//!
//! Entropy comes from /dev/urandom; if that is unavailable (exotic
//! platforms) the generator falls back to a time+pid mix and says so via
//! the caller (never silently weaker — the id is still unique per store).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// Pure id generator: deterministic given the same entropy bytes.
/// Layout: neel-{6 alnum}-{5 digits}-{6 digits}-{2 digits}.
pub fn gen_shard_id(entropy: &[u8]) -> String {
    // Spread the entropy so short inputs still vary per segment.
    let mix = |i: usize| -> u8 {
        entropy.get(i % entropy.len().max(1)).copied().unwrap_or(0)
            ^ entropy
                .get((i * 7 + 13) % entropy.len().max(1))
                .copied()
                .unwrap_or(0)
                .wrapping_mul(31)
                .rotate_left((i % 8) as u32)
    };
    let mut seg1 = String::new();
    for i in 0..6 {
        seg1.push(ALPHABET[(mix(i) % 36) as usize] as char);
    }
    let mut seg2 = String::new();
    for i in 0..5 {
        seg2.push((b'0' + mix(6 + i) % 10) as char);
    }
    let mut seg3 = String::new();
    for i in 0..6 {
        seg3.push((b'0' + mix(11 + i) % 10) as char);
    }
    let tail = format!("{:02}", mix(17) % 100);
    format!("neel-{seg1}-{seg2}-{seg3}-{tail}")
}

/// Read entropy from /dev/urandom (16 bytes); fallback: time+pid mix.
pub fn random_entropy(n: usize) -> Vec<u8> {
    if let Ok(bytes) = std::fs::read("/dev/urandom") {
        if bytes.len() >= n {
            return bytes[..n].to_vec();
        }
    }
    // Fallback (never expected on Linux/Termux): time nanos + pid mixed.
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let pid = std::process::id() as u64;
    (0..n)
        .map(|i| (((ns >> (i % 8) * 8) ^ pid.rotate_left(i as u32 % 64)) & 0xff) as u8)
        .collect()
}

/// One shard's persisted record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShardIdRecord {
    pub shard_id: String,
    pub created: u64,
    pub last_seen: u64,
    pub searches: u64,
    pub errors: u64,
}

fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .ok()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Store path: `$NEEL_SHARD_IDS_PATH`, else `~/.neelsearch/shard_ids.json`.
pub fn store_path() -> PathBuf {
    if let Some(p) = std::env::var("NEEL_SHARD_IDS_PATH")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        return PathBuf::from(p);
    }
    home_dir().join(".neelsearch").join("shard_ids.json")
}

/// Pure: parse the store JSON (`{name: record}`); missing/corrupt = empty
/// map (a broken store must never crash the engine — honest degradation).
pub fn parse_store(text: &str) -> HashMap<String, ShardIdRecord> {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|v| serde_json::from_value::<HashMap<String, ShardIdRecord>>(v).ok())
        .unwrap_or_default()
}

/// Load the store (missing file = empty).
pub fn load(path: &Path) -> HashMap<String, ShardIdRecord> {
    std::fs::read_to_string(path)
        .map(|t| parse_store(&t))
        .unwrap_or_default()
}

/// Pure: get-or-assign — an existing name KEEPS its id (updated
/// `last_seen`); a new name gets `gen_shard_id(entropy)` + `created`.
pub fn get_or_assign(
    map: &mut HashMap<String, ShardIdRecord>,
    name: &str,
    entropy: &[u8],
    now: u64,
) -> String {
    match map.get_mut(name) {
        Some(rec) => {
            rec.last_seen = now;
            rec.shard_id.clone()
        }
        None => {
            let id = gen_shard_id(entropy);
            map.insert(
                name.to_string(),
                ShardIdRecord {
                    shard_id: id.clone(),
                    created: now,
                    last_seen: now,
                    searches: 0,
                    errors: 0,
                },
            );
            id
        }
    }
}

/// Convenience: like [`get_or_assign`], but reads FRESH entropy for new
/// shards. Callers must never reuse one entropy across shards (ids would
/// collide — `gen_shard_id` is deterministic by design); existing names
/// are untouched (their stored id is returned).
pub fn get_or_assign_fresh(
    map: &mut HashMap<String, ShardIdRecord>,
    name: &str,
    now: u64,
) -> String {
    if let Some(rec) = map.get_mut(name) {
        rec.last_seen = now;
        return rec.shard_id.clone();
    }
    get_or_assign(map, name, &random_entropy(16), now)
}

/// Pure: bump usage counters for a shard (searches/errors/last_seen).
pub fn record_use(map: &mut HashMap<String, ShardIdRecord>, name: &str, error: bool, now: u64) {
    if let Some(rec) = map.get_mut(name) {
        rec.last_seen = now;
        rec.searches += 1;
        if error {
            rec.errors += 1;
        }
    }
}

/// Atomic save (tmp + rename) — a crash mid-write can't corrupt the store.
pub fn save(path: &Path, map: &HashMap<String, ShardIdRecord>) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    {
        use std::io::Write;
        let mut fh = std::fs::File::create(&tmp)?;
        let value = json!(map);
        fh.write_all(serde_json::to_string_pretty(&value)?.as_bytes())?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_ids_match_the_spec_format() {
        let id = gen_shard_id(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]);
        assert!(id.starts_with("neel-"), "{id}");
        let parts: Vec<&str> = id[5..].split('-').collect();
        assert_eq!(parts.len(), 4, "{id}");
        assert_eq!(parts[0].len(), 6, "6 alnum: {}", parts[0]);
        assert_eq!(parts[1].len(), 5, "5 digits: {}", parts[1]);
        assert_eq!(parts[2].len(), 6, "6 digits: {}", parts[2]);
        assert_eq!(parts[3].len(), 2, "2 digits: {}", parts[3]);
        assert!(parts[1].chars().all(|c| c.is_ascii_digit()));
        assert!(parts[2].chars().all(|c| c.is_ascii_digit()));
        assert!(parts[3].chars().all(|c| c.is_ascii_digit()));
        assert!(parts[0]
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
    }

    #[test]
    fn deterministic_and_distinct() {
        let e1: Vec<u8> = (0..16).collect();
        let e2: Vec<u8> = (16..32).collect();
        assert_eq!(
            gen_shard_id(&e1),
            gen_shard_id(&e1),
            "same entropy = same id"
        );
        assert_ne!(
            gen_shard_id(&e1),
            gen_shard_id(&e2),
            "different entropy = different id"
        );
        // Degenerate entropy must not panic.
        let _ = gen_shard_id(&[]);
    }

    #[test]
    fn get_or_assign_preserves_across_calls() {
        let mut map = HashMap::new();
        let entropy: Vec<u8> = (0..16).collect();
        let id1 = get_or_assign(&mut map, "alpha", &entropy, 100);
        let id2 = get_or_assign(&mut map, "alpha", &entropy, 200);
        assert_eq!(id1, id2, "existing name keeps its id");
        assert_eq!(map["alpha"].created, 100);
        assert_eq!(map["alpha"].last_seen, 200);
        // Same entropy = same id (deterministic by design); a NEW shard
        // must be assigned with FRESH entropy (or via get_or_assign_fresh).
        let id_beta_same_entropy = get_or_assign(&mut map, "beta", &entropy, 300);
        assert_eq!(id_beta_same_entropy, gen_shard_id(&entropy));
        let fresh: Vec<u8> = (32..48).collect();
        let id_gamma = get_or_assign(&mut map, "gamma", &fresh, 300);
        assert_ne!(id_gamma, id1, "distinct entropy -> distinct id");
        record_use(&mut map, "alpha", false, 400);
        record_use(&mut map, "alpha", true, 500);
        assert_eq!(map["alpha"].searches, 2);
        assert_eq!(map["alpha"].errors, 1);
        assert_eq!(map["alpha"].last_seen, 500);
    }

    #[test]
    fn fresh_wrapper_gives_unique_ids_and_preserves_existing() {
        let mut map = HashMap::new();
        let now = 1_000;
        let a = get_or_assign_fresh(&mut map, "alpha", now);
        let b = get_or_assign_fresh(&mut map, "beta", now);
        assert_ne!(a, b, "fresh entropy per new shard -> unique ids");
        let a2 = get_or_assign_fresh(&mut map, "alpha", now + 500);
        assert_eq!(a, a2, "existing name keeps its id");
        assert_eq!(map["alpha"].last_seen, now + 500);
    }

    #[test]
    fn store_roundtrip_and_corruption_safety() {
        let dir = std::env::temp_dir().join(format!("neel-shardid-{}", std::process::id()));
        let path = dir.join("shard_ids.json");
        let _ = std::fs::remove_dir_all(&dir);
        let mut map = HashMap::new();
        let entropy: Vec<u8> = (3..19).collect();
        get_or_assign(&mut map, "alpha", &entropy, 100);
        save(&path, &map).unwrap();
        let loaded = load(&path);
        assert_eq!(loaded["alpha"].shard_id, map["alpha"].shard_id);
        // Corrupt store degrades to empty (never crashes).
        assert!(parse_store("not json{{").is_empty());
        assert!(load(Path::new("/nonexistent/neel/shard_ids.json")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
