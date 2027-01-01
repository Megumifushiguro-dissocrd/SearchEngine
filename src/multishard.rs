//! Native Rust MultiShard sharding runner.
//!
//! Shards searches across named workers configured by the same
//! `afk_config.json` used by `neel_afk.py` / `SearchAfk`:
//!
//! - `Sharding`: positive shard count or `"unlimited"` / `"auto"` / `0`
//! - `MultiShard_capacity`: searches per shard per wave (default 10)
//! - `MultiShard_memory_mb`: result budget per shard (default 10 MB)
//! - `MultiShard_sleep_after`: idle seconds before a shard sleeps (default 30)
//! - `MultiShard_log`: optional log file/directory; missing/empty = no logs
//! - `MultiN_name` / `MultiN_description` / `Description`: shard labels
//! - `Ram_limit_percent`: terminate at this memory percent (default 95)
//!
//! The implementation is dependency-light (reuses `ureq` and `serde_json`
//! already used by the engine) and exposes a CLI binary `neel-multishard`.

use crate::search::USER_AGENT;
use crate::util::percent_encode;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_TIMEOUT: f64 = 60.0;

// ---------------------------------------------------------------------------
// Config parsing
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Sharding {
    Count(usize),
    Unlimited,
}

impl Sharding {
    pub fn to_json(&self) -> Value {
        match self {
            Sharding::Count(n) => json!(n),
            Sharding::Unlimited => json!("unlimited"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NamedShard {
    pub index: usize,
    pub name: String,
    pub description: String,
}

#[derive(Clone, Debug)]
pub struct MultiShardConfig {
    pub url: String,
    pub sharding: Sharding,
    pub log_path: Option<PathBuf>,
    pub sleep_after: f64,
    pub capacity: usize,
    pub memory_mb: f64,
    pub ram_limit_percent: f64,
    pub timeout: f64,
    pub description: String,
    pub named_shards: Vec<NamedShard>,
}

impl MultiShardConfig {
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read config {}: {e}", path.display()))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| format!("invalid JSON in {}: {e}", path.display()))?;
        let base = path.parent().unwrap_or_else(|| Path::new("."));
        Self::from_value(&value, base)
    }

    pub fn from_value(value: &Value, base_dir: &Path) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "config must be a JSON object".to_string())?;
        let url = normalize_url(
            &get_string(obj, &["Url"]).unwrap_or_else(|| "http://127.0.0.1:8080".into()),
        )?;
        let sharding = parse_sharding(lookup(obj, &["Sharding", "Shards"]).unwrap_or(&json!(2)))?;
        let raw_log = get_string(obj, &["MultiShard_log", "Multi_shard_log"]).unwrap_or_default();
        let log_path = resolve_log_path(&raw_log, base_dir);
        // Shard idle sleep: an explicit MultiShard_sleep_after wins; otherwise
        // the engine-level Afk_time governs shard sleep ("no search requests
        // for N seconds -> sleep"); otherwise 30s. An invalid Afk_time falls
        // back to the default instead of failing config loading.
        let sleep_after = match lookup(
            obj,
            &[
                "MultiShard_sleep_after",
                "MultiShard_sleep_seconds",
                "Multi_shard_sleep_after",
            ],
        ) {
            Some(v) => parse_f64(v, "MultiShard_sleep_after", 0.1, 86_400.0)?,
            None => lookup(obj, &["Afk_time", "Afk_seconds"])
                .and_then(|v| parse_f64(v, "Afk_time", 0.1, 86_400.0).ok())
                .unwrap_or(30.0),
        };
        let capacity = parse_usize(
            lookup(obj, &["MultiShard_capacity", "Multi_shard_capacity"]).unwrap_or(&json!(10)),
            "MultiShard_capacity",
            1,
            1000,
        )?;
        let memory_mb = parse_f64(
            lookup(obj, &["MultiShard_memory_mb", "Multi_shard_memory_mb"]).unwrap_or(&json!(10.0)),
            "MultiShard_memory_mb",
            0.1,
            10_240.0,
        )?;
        let ram_limit_percent = parse_f64(
            lookup(
                obj,
                &[
                    "Ram_limit_percent",
                    "RamLimit_percent",
                    "RamLimit",
                    "Ram_limit",
                ],
            )
            .unwrap_or(&json!(95.0)),
            "Ram_limit_percent",
            1.0,
            100.0,
        )?;
        let timeout = parse_f64(
            lookup(obj, &["Http_timeout"]).unwrap_or(&json!(DEFAULT_TIMEOUT)),
            "Http_timeout",
            1.0,
            600.0,
        )?;
        let insecure_tls = lookup(obj, &["Insecure_tls", "InsecureTls"])
            .map(|v| v.as_bool().unwrap_or(false))
            .unwrap_or(false);
        if insecure_tls {
            return Err(
                "Insecure_tls=true is not supported by native MultiShard; use an http:// \
                 local engine URL or a valid TLS certificate"
                    .into(),
            );
        }
        let description = get_string(obj, &["Description"]).unwrap_or_default();
        let named_shards = parse_named_shards(obj, &description)?;
        Ok(Self {
            url,
            sharding,
            log_path,
            sleep_after,
            capacity,
            memory_mb,
            ram_limit_percent,
            timeout,
            description,
            named_shards,
        })
    }
}

fn lookup<'a>(obj: &'a Map<String, Value>, names: &[&str]) -> Option<&'a Value> {
    for (k, v) in obj {
        for name in names {
            if k.eq_ignore_ascii_case(name) {
                return Some(v);
            }
        }
    }
    None
}

fn get_string(obj: &Map<String, Value>, names: &[&str]) -> Option<String> {
    match lookup(obj, names) {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Null) | None => None,
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        _ => None,
    }
}

fn parse_sharding(raw: &Value) -> Result<Sharding, String> {
    match raw {
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                if u == 0 {
                    Ok(Sharding::Unlimited)
                } else if u <= usize::MAX as u64 {
                    Ok(Sharding::Count(u as usize))
                } else {
                    Err("Sharding is too large".into())
                }
            } else {
                Err(format!(
                    "Sharding must be a positive integer or 'unlimited' (got {raw})"
                ))
            }
        }
        Value::String(s) => {
            let t = s.trim().to_ascii_lowercase();
            match t.as_str() {
                "unlimited" | "auto" | "infinite" | "infinity" | "0" => Ok(Sharding::Unlimited),
                _ => t
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n > 0)
                    .map(Sharding::Count)
                    .ok_or_else(|| {
                        format!("Sharding must be a positive integer or 'unlimited' (got {raw})")
                    }),
            }
        }
        other => Err(format!(
            "Sharding must be a positive integer or 'unlimited' (got {other})"
        )),
    }
}

fn parse_f64(raw: &Value, name: &str, min: f64, max: f64) -> Result<f64, String> {
    let v = match raw {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    };
    match v {
        Some(x) if x.is_finite() && x >= min && x <= max => Ok(x),
        _ => Err(format!(
            "{name} must be between {min} and {max} (got {raw})"
        )),
    }
}

fn parse_usize(raw: &Value, name: &str, min: usize, max: usize) -> Result<usize, String> {
    let v = match raw {
        Value::Number(n) => n.as_u64().map(|u| u as usize),
        Value::String(s) => s.trim().parse::<usize>().ok(),
        _ => None,
    };
    match v {
        Some(x) if x >= min && x <= max => Ok(x),
        _ => Err(format!(
            "{name} must be between {min} and {max} (got {raw})"
        )),
    }
}

fn parse_named_shards(
    obj: &Map<String, Value>,
    global_description: &str,
) -> Result<Vec<NamedShard>, String> {
    let mut found: std::collections::BTreeMap<usize, (String, String)> =
        std::collections::BTreeMap::new();
    for (key, value) in obj {
        let Some((idx, field)) = parse_multi_key(key) else {
            continue;
        };
        let entry = found
            .entry(idx)
            .or_insert_with(|| (String::new(), global_description.trim().to_string()));
        match field {
            "name" => entry.0 = string_value(value),
            "description" | "desc" => {
                let d = string_value(value);
                if !d.trim().is_empty() {
                    entry.1 = d.trim().to_string();
                }
            }
            "" => {
                if let Value::Object(inner) = value {
                    if let Some(name) = get_string(inner, &["Name"]) {
                        entry.0 = name.trim().to_string();
                    }
                    if let Some(desc) = get_string(inner, &["Description", "Desc"]) {
                        if !desc.trim().is_empty() {
                            entry.1 = desc.trim().to_string();
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(found
        .into_iter()
        .map(|(idx, (name, desc))| NamedShard {
            index: idx,
            name: if name.trim().is_empty() {
                format!("shard-{idx}")
            } else {
                name.trim().to_string()
            },
            description: desc,
        })
        .collect())
}

fn string_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Parse `MultiN_name`, `MultiN_description`, `MultiN_desc`, or `MultiN` (object).
fn parse_multi_key(key: &str) -> Option<(usize, &'static str)> {
    let k = key.trim();
    if k.len() <= 5 || !k[..5].eq_ignore_ascii_case("multi") {
        return None;
    }
    let rest = &k[5..];
    let digits_len = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits_len == 0 || digits_len > 9 {
        return None;
    }
    let idx = rest[..digits_len].parse::<usize>().ok()?;
    if idx == 0 {
        return None;
    }
    let tail = rest[digits_len..].to_ascii_lowercase();
    match tail.as_str() {
        "" => Some((idx, "")),
        "_name" => Some((idx, "name")),
        "_description" | "_desc" => Some((idx, "description")),
        _ => None,
    }
}

fn expand_tilde(text: &str) -> PathBuf {
    if text == "~" {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home);
        }
    } else if let Some(rest) = text.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(text)
}

fn resolve_log_path(raw: &str, base_dir: &Path) -> Option<PathBuf> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }
    let trailing_slash = text.ends_with('/') || text.ends_with(std::path::MAIN_SEPARATOR);
    let mut p = expand_tilde(text);
    if p.is_relative() {
        p = base_dir.join(p);
    }
    // Normalize without requiring the path to exist yet.
    let absolute = if p.is_absolute() {
        p
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(p)
    };
    let is_dir = trailing_slash || absolute.is_dir() || absolute.extension().is_none();
    if is_dir {
        Some(absolute.join("multishard.jsonl"))
    } else {
        Some(absolute)
    }
}

fn normalize_url(raw: &str) -> Result<String, String> {
    let t = raw.trim();
    if t.is_empty() {
        return Err("Url must not be empty".into());
    }
    let lower = t.to_ascii_lowercase();
    let normalized = if lower.starts_with("http://") || lower.starts_with("https://") {
        t.to_string()
    } else if let Some(rest) = t.strip_prefix("http:") {
        format!("http://{}", rest.trim_start_matches('/'))
    } else if let Some(rest) = t.strip_prefix("https:") {
        format!("https://{}", rest.trim_start_matches('/'))
    } else if let Some(rest) = lower.strip_prefix("http:") {
        let _ = rest;
        format!("http://{}", &t[5..].trim_start_matches('/'))
    } else if let Some(rest) = lower.strip_prefix("https:") {
        let _ = rest;
        format!("https://{}", &t[6..].trim_start_matches('/'))
    } else {
        return Err(format!("Url must use http:// or https:// (got {raw})"));
    };
    let after = normalized.split_once("://").map(|(_, r)| r).unwrap_or("");
    let host = after.split(['/', '?', '#']).next().unwrap_or("");
    if host.trim().is_empty() {
        return Err(format!("Url must include a host (got {raw})"));
    }
    Ok(normalized.trim_end_matches('/').to_string())
}

// ---------------------------------------------------------------------------
// Time + memory helpers
// ---------------------------------------------------------------------------

fn unix_secs_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn format_unix_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        year, month, day, h, m, s
    )
}

pub fn now_iso() -> String {
    format_unix_utc(unix_secs_now())
}

fn iso_for_instant(instant: Instant) -> String {
    let elapsed = instant.elapsed().as_secs() as i64;
    format_unix_utc(unix_secs_now() - elapsed)
}

#[derive(Clone, Debug)]
pub struct RamError {
    pub used_percent: f64,
    pub limit_percent: f64,
    pub message: String,
}

impl std::fmt::Display for RamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RamError {}

#[derive(Debug, Clone, Copy)]
pub struct MemInfo {
    pub used_percent: f64,
    pub total_kb: f64,
    pub available_kb: f64,
}

pub fn read_meminfo() -> Result<MemInfo, String> {
    let text = std::fs::read_to_string("/proc/meminfo").map_err(|e| e.to_string())?;
    let mut total = None;
    let mut available = None;
    let mut free = 0.0;
    let mut buffers = 0.0;
    let mut cached = 0.0;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(name) = parts.next() else { continue };
        let val = parts
            .next()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        match name.trim_end_matches(':') {
            "MemTotal" => total = Some(val),
            "MemAvailable" => available = Some(val),
            "MemFree" => free = val,
            "Buffers" => buffers = val,
            "Cached" => cached = val,
            _ => {}
        }
    }
    let total = total.ok_or_else(|| "MemTotal missing from /proc/meminfo".to_string())?;
    let available = available.unwrap_or(free + buffers + cached);
    let used_percent = used_percent_kb(total, available);
    Ok(MemInfo {
        used_percent,
        total_kb: total,
        available_kb: available,
    })
}

pub fn used_percent_kb(total_kb: f64, available_kb: f64) -> f64 {
    if total_kb <= 0.0 {
        return 0.0;
    }
    ((total_kb - available_kb).max(0.0) / total_kb * 100.0)
        .max(0.0)
        .min(100.0)
}

// ---------------------------------------------------------------------------
// Logging
// ---------------------------------------------------------------------------

struct LogSink {
    path: Mutex<Option<PathBuf>>,
    write_lock: Mutex<()>,
    error: Mutex<Option<String>>,
    events: Mutex<VecDeque<Value>>,
}

impl LogSink {
    fn new(path: Option<PathBuf>) -> Self {
        let sink = Self {
            path: Mutex::new(None),
            write_lock: Mutex::new(()),
            error: Mutex::new(None),
            events: Mutex::new(VecDeque::with_capacity(200)),
        };
        if let Some(p) = path {
            match Self::probe(&p) {
                Ok(()) => *sink.path.lock().unwrap() = Some(p),
                Err(e) => *sink.error.lock().unwrap() = Some(e),
            }
        }
        sink
    }

    fn probe(path: &Path) -> Result<(), String> {
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        let probe = parent.join(format!(
            ".ms-probe-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&probe, b"ok").map_err(|e| format!("{}: {e}", probe.display()))?;
        let _ = std::fs::remove_file(&probe);
        Ok(())
    }

    fn current_path(&self) -> Option<PathBuf> {
        self.path.lock().unwrap().clone()
    }

    fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    fn log(&self, event: &str, fields: Vec<(&str, Value)>) -> Value {
        let mut map = Map::new();
        map.insert("ts".into(), json!(now_iso()));
        map.insert("event".into(), json!(event));
        for (k, v) in fields {
            map.insert(k.to_string(), v);
        }
        let record = Value::Object(map);
        {
            let mut events = self.events.lock().unwrap();
            if events.len() >= 200 {
                events.pop_front();
            }
            events.push_back(record.clone());
        }
        let path = self.current_path();
        if let Some(path) = path {
            let line = format!("{}\n", serde_json::to_string(&record).unwrap_or_default());
            let _guard = self.write_lock.lock().unwrap();
            let res = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .and_then(|mut f| f.write_all(line.as_bytes()));
            if let Err(e) = res {
                *self.error.lock().unwrap() = Some(format!("{}: {e}", path.display()));
                *self.path.lock().unwrap() = None;
            }
        }
        record
    }

    fn recent_events(&self, limit: usize) -> Vec<Value> {
        let events = self.events.lock().unwrap();
        let len = events.len();
        events
            .iter()
            .skip(len.saturating_sub(limit))
            .cloned()
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Shards, workers and the manager
// ---------------------------------------------------------------------------

struct Job {
    query: String,
    limit: usize,
    deep: usize,
    reply: Sender<Value>,
}

struct ShardState {
    state: &'static str,
    inflight: usize,
    jobs: u64,
    errors: u64,
    wake_count: u64,
    sleep_count: u64,
    peak_memory_bytes: usize,
    last_used: Option<Instant>,
    sender: Option<Sender<Job>>,
    handle: Option<JoinHandle<()>>,
}

struct Shard {
    id: usize,
    name: String,
    /// Persistent user-facing id (neel-xxxxxx-xxxxx-xxxxxx-xx), stored in
    /// shard_ids.json and preserved across restarts.
    persistent_id: String,
    description: String,
    capacity: usize,
    memory_mb: f64,
    memory_budget_bytes: usize,
    created_at: String,
    state: Mutex<ShardState>,
}

impl Shard {
    fn new(
        id: usize,
        name: String,
        persistent_id: String,
        description: String,
        capacity: usize,
        memory_mb: f64,
    ) -> Self {
        Self {
            id,
            name,
            persistent_id,
            description,
            capacity,
            memory_mb,
            memory_budget_bytes: ((memory_mb * 1024.0 * 1024.0).max(1.0)) as usize,
            created_at: now_iso(),
            state: Mutex::new(ShardState {
                state: "sleeping",
                inflight: 0,
                jobs: 0,
                errors: 0,
                wake_count: 0,
                sleep_count: 0,
                peak_memory_bytes: 0,
                last_used: None,
                sender: None,
                handle: None,
            }),
        }
    }

    fn info(&self) -> Value {
        let st = self.state.lock().unwrap();
        let last_used_iso = st.last_used.map(iso_for_instant);
        json!({
            "id": self.id,
            "name": self.name,
            "persistent_id": self.persistent_id,
            "description": self.description,
            "state": st.state,
            "inflight": st.inflight,
            "jobs": st.jobs,
            "errors": st.errors,
            "wake_count": st.wake_count,
            "sleep_count": st.sleep_count,
            "capacity": self.capacity,
            "memory_limit_mb": self.memory_mb,
            "memory_peak_mb": ((st.peak_memory_bytes as f64 / (1024.0 * 1024.0)) * 10000.0).round() / 10000.0,
            "last_used_iso": last_used_iso,
            "created_at": self.created_at,
        })
    }
}

struct Inner {
    config: MultiShardConfig,
    agent: ureq::Agent,
    shards: Mutex<Vec<Arc<Shard>>>,
    rr: AtomicUsize,
    closed: AtomicBool,
    log: LogSink,
    fatal: Mutex<Option<RamError>>,
    watchdog_stop: Arc<AtomicBool>,
    watchdog: Mutex<Option<JoinHandle<()>>>,
}

pub struct MultiShard {
    inner: Arc<Inner>,
}

impl MultiShard {
    pub fn new(config: MultiShardConfig) -> Self {
        let timeout = Duration::from_secs_f64(config.timeout.max(1.0));
        let agent = ureq::AgentBuilder::new()
            .timeout(timeout)
            .timeout_connect(Duration::from_secs(10).min(timeout))
            .user_agent(USER_AGENT)
            .build();
        let log = LogSink::new(config.log_path.clone());
        let inner = Arc::new(Inner {
            config,
            agent,
            shards: Mutex::new(Vec::new()),
            rr: AtomicUsize::new(0),
            closed: AtomicBool::new(false),
            log,
            fatal: Mutex::new(None),
            watchdog_stop: Arc::new(AtomicBool::new(false)),
            watchdog: Mutex::new(None),
        });
        let sharding = inner.config.sharding.clone();
        let named_count = inner.config.named_shards.len();
        let log_path = inner
            .config
            .log_path
            .as_ref()
            .map(|p| p.to_string_lossy().to_string());
        inner.log.log(
            "manager_start",
            vec![
                ("url", json!(inner.config.url)),
                ("Sharding", sharding.to_json()),
                ("capacity", json!(inner.config.capacity)),
                ("memory_mb", json!(inner.config.memory_mb)),
                ("sleep_after", json!(inner.config.sleep_after)),
                ("log_path", json!(log_path)),
            ],
        );
        let initial = match sharding {
            Sharding::Count(n) => Some(n),
            Sharding::Unlimited if named_count > 0 => Some(named_count),
            Sharding::Unlimited => None,
        };
        if let Some(n) = initial {
            ensure_shards(&inner, n);
        }
        start_watchdog(&inner);
        Self { inner }
    }

    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, String> {
        Ok(Self::new(MultiShardConfig::from_path(path)?))
    }

    pub fn from_path_with_timeout(
        path: impl AsRef<Path>,
        timeout: Option<f64>,
    ) -> Result<Self, String> {
        let mut cfg = MultiShardConfig::from_path(path)?;
        if let Some(t) = timeout {
            if !t.is_finite() || t < 1.0 || t > 600.0 {
                return Err(format!("--timeout must be between 1 and 600 (got {t})"));
            }
            cfg.timeout = t;
        }
        Ok(Self::new(cfg))
    }

    pub fn config(&self) -> &MultiShardConfig {
        &self.inner.config
    }

    fn check_ram_impl(inner: &Arc<Inner>, enforce_close: bool) -> Result<(), RamError> {
        if let Some(err) = inner.fatal.lock().unwrap().clone() {
            return Err(err);
        }
        let mem = match read_meminfo() {
            Ok(m) => m,
            Err(_) => return Ok(()),
        };
        if mem.used_percent >= inner.config.ram_limit_percent {
            let message = format!(
                "RAM usage {:.2}% reached limit {:.2}% — terminating service",
                mem.used_percent, inner.config.ram_limit_percent
            );
            let err = RamError {
                used_percent: mem.used_percent,
                limit_percent: inner.config.ram_limit_percent,
                message,
            };
            inner.log.log(
                "ram_limit_reached",
                vec![
                    ("memory_used_percent", json!(mem.used_percent)),
                    ("limit_percent", json!(inner.config.ram_limit_percent)),
                ],
            );
            *inner.fatal.lock().unwrap() = Some(err.clone());
            if enforce_close {
                close_inner(inner, false);
            }
            return Err(err);
        }
        Ok(())
    }

    pub fn check_ram(&self) -> Result<(), RamError> {
        Self::check_ram_impl(&self.inner, true)
    }

    pub fn search(&self, query: &str, limit: usize, deep: usize) -> Result<Value, RamError> {
        self.check_ram()?;
        let q = query.trim();
        if q.is_empty() {
            return Ok(error_result(
                query,
                None,
                "query must not be empty".into(),
                None,
                None,
            ));
        }
        let shard = pick_shard(&self.inner);
        self.inner.log.log(
            "search_dispatch",
            vec![
                ("shard_id", json!(shard.id)),
                ("shard", json!(shard.name)),
                ("query", json!(q)),
                ("limit", json!(limit)),
                ("deep", json!(deep)),
            ],
        );
        let rx = submit_job(&self.inner, &shard, q.to_string(), limit, deep);
        let result = rx.recv().unwrap_or_else(|_| {
            error_result(
                q,
                Some(&shard),
                "shard worker exited without a response".into(),
                None,
                None,
            )
        });
        self.inner.log.log(
            "search_complete",
            vec![
                ("shard_id", json!(shard.id)),
                ("shard", json!(shard.name)),
                ("query", json!(q)),
                ("count", result.get("count").cloned().unwrap_or(Value::Null)),
                ("error", result.get("error").cloned().unwrap_or(Value::Null)),
            ],
        );
        self.check_ram()?;
        Ok(result)
    }

    /// Preview the exact Discord-style divide WITHOUT executing searches.
    /// Mirrors the search_many dispatch (pool sizing, shard naming, wave
    /// chunking, round-robin assignment) — single source of truth.
    pub fn plan(&self, queries: &[String]) -> Value {
        let qs: Vec<String> = queries
            .iter()
            .map(|q| q.trim().to_string())
            .filter(|q| !q.is_empty())
            .collect();
        let cap = self.inner.config.capacity.max(1);
        let named_len = self.inner.config.named_shards.len();
        let pool_len = match self.inner.config.sharding {
            Sharding::Count(n) => n,
            Sharding::Unlimited => named_len.max(1).max((qs.len() + cap - 1) / cap),
        };
        let existing: Vec<String> = self
            .inner
            .shards
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.name.clone())
            .collect();
        let named_names: Vec<String> = self
            .inner
            .config
            .named_shards
            .iter()
            .map(|d| d.name.clone())
            .collect();
        let names = planned_pool_names(&existing, &named_names, pool_len);
        let waves = wave_plan(&qs, &names, cap);
        json!({
            "rule_code": crate::rulecode::WORKING,
            "op": "plan",
            "queries_run": qs.len(),
            "skipped_empty": queries.len().saturating_sub(qs.len()),
            "sharding": self.inner.config.sharding.to_json(),
            "shard_pool": names,
            "capacity_per_shard": cap,
            "wave_limit": (names.len() * cap).max(1),
            "waves": waves,
            "note": "preview only — no searches executed; mirrors the native search_many dispatch. MultiShard splits work too big for one shard: more shards = more tasks handled, at the cost of slightly more resources (one process per shard) — by design.",
        })
    }

    pub fn search_many(
        &self,
        queries: &[String],
        limit: usize,
        deep: usize,
        merge: bool,
    ) -> Result<Value, RamError> {
        self.check_ram()?;
        let qs: Vec<String> = queries
            .iter()
            .map(|q| q.trim().to_string())
            .filter(|q| !q.is_empty())
            .collect();
        if qs.is_empty() {
            return Ok(if merge {
                merge_results(&[], &qs)
            } else {
                Value::Array(Vec::new())
            });
        }
        let cap = self.inner.config.capacity.max(1);
        let pool = match self.inner.config.sharding {
            Sharding::Count(n) => ensure_shards(&self.inner, n),
            Sharding::Unlimited => {
                let need = self
                    .inner
                    .config
                    .named_shards
                    .len()
                    .max(1)
                    .max((qs.len() + cap - 1) / cap);
                ensure_shards(&self.inner, need)
            }
        };
        let wave_limit = (pool.len() * cap).max(1);
        let mut results: Vec<Value> = Vec::with_capacity(qs.len());
        for wave in qs.chunks(wave_limit) {
            let mut pending: Vec<(String, Arc<Shard>, Receiver<Value>)> =
                Vec::with_capacity(wave.len());
            for (idx, q) in wave.iter().enumerate() {
                let shard = pool[idx % pool.len()].clone();
                self.inner.log.log(
                    "search_dispatch",
                    vec![
                        ("shard_id", json!(shard.id)),
                        ("shard", json!(shard.name)),
                        ("query", json!(q)),
                        ("limit", json!(limit)),
                        ("deep", json!(deep)),
                    ],
                );
                let rx = submit_job(&self.inner, &shard, q.clone(), limit, deep);
                pending.push((q.clone(), shard, rx));
            }
            for (q, shard, rx) in pending {
                let res = rx.recv().unwrap_or_else(|_| {
                    error_result(
                        &q,
                        Some(&shard),
                        "shard worker exited without a response".into(),
                        None,
                        None,
                    )
                });
                self.inner.log.log(
                    "search_complete",
                    vec![
                        ("shard_id", json!(shard.id)),
                        ("shard", json!(shard.name)),
                        ("query", json!(q)),
                        ("count", res.get("count").cloned().unwrap_or(Value::Null)),
                        ("error", res.get("error").cloned().unwrap_or(Value::Null)),
                    ],
                );
                results.push(res);
            }
        }
        self.check_ram()?;
        if merge {
            Ok(merge_results(&results, &qs))
        } else {
            Ok(Value::Array(results))
        }
    }

    pub fn sleep_idle_shards(&self) -> Vec<String> {
        sleep_idle_shards(&self.inner)
    }

    pub fn status(&self) -> Value {
        let shards: Vec<Arc<Shard>> = self.inner.shards.lock().unwrap().clone();
        let shard_infos: Vec<Value> = shards.iter().map(|s| s.info()).collect();
        let log_path = self
            .inner
            .log
            .current_path()
            .map(|p| Value::String(p.to_string_lossy().to_string()))
            .unwrap_or(Value::Null);
        json!({
            "schema": format!("neel-multishard-status/v{SCHEMA_VERSION}"),
            "generated_at": now_iso(),
            "url": self.inner.config.url,
            "Sharding": self.inner.config.sharding.to_json(),
            "shards_limit": self.inner.config.sharding.to_json(),
            "capacity_per_shard": self.inner.config.capacity,
            "memory_limit_mb_per_shard": self.inner.config.memory_mb,
            "sleep_after_seconds": self.inner.config.sleep_after,
            "ram_limit_percent": self.inner.config.ram_limit_percent,
            "MultiShard_log": log_path,
            "log_error": self.inner.log.error(),
            "closed": self.inner.closed.load(Ordering::SeqCst),
            "shards": shard_infos,
            "recent_events": self.inner.log.recent_events(30),
        })
    }

    pub fn close(&self) {
        close_inner(&self.inner, true);
    }
}

impl Drop for MultiShard {
    fn drop(&mut self) {
        close_inner(&self.inner, true);
    }
}

/// Mirror `ensure_shards` naming for a hypothetical pool of `pool_len`
/// shards (pure, no side effects): existing names win, then the named-shard
/// cycle, then `shard-{idx}` defaults, with `{name}-{idx}` collision
/// suffixes.
fn planned_pool_names(existing: &[String], named: &[String], pool_len: usize) -> Vec<String> {
    let mut names: Vec<String> = existing.to_vec();
    while names.len() < pool_len {
        let idx = names.len() + 1;
        let mut name = if !named.is_empty() {
            named[(idx - 1) % named.len()].clone()
        } else {
            format!("shard-{idx}")
        };
        if names.iter().any(|n| *n == name) {
            name = format!("{name}-{idx}");
        }
        names.push(name);
    }
    names
}

/// Mirror `search_many` wave chunking + round-robin assignment (pure).
fn wave_plan(qs: &[String], names: &[String], cap: usize) -> Vec<Value> {
    if names.is_empty() {
        return Vec::new();
    }
    let wave_limit = (names.len() * cap.max(1)).max(1);
    qs.chunks(wave_limit)
        .enumerate()
        .map(|(w, chunk)| {
            let assignments: Vec<Value> = chunk
                .iter()
                .enumerate()
                .map(|(idx, q)| {
                    let s = idx % names.len();
                    json!({"index": idx, "query": q, "shard": names[s], "shard_id": s + 1})
                })
                .collect();
            json!({"wave": w, "count": chunk.len(), "assignments": assignments})
        })
        .collect()
}

fn ensure_shards(inner: &Arc<Inner>, count: usize) -> Vec<Arc<Shard>> {
    let mut shards = inner.shards.lock().unwrap();
    let mut created: Vec<(usize, String, String, String)> = Vec::new();
    while shards.len() < count {
        let idx = shards.len() + 1;
        let defs = &inner.config.named_shards;
        let (mut name, desc) = if !defs.is_empty() {
            let entry = &defs[(idx - 1) % defs.len()];
            let desc = if entry.description.is_empty() {
                inner.config.description.clone()
            } else {
                entry.description.clone()
            };
            (entry.name.clone(), desc)
        } else {
            (format!("shard-{idx}"), inner.config.description.clone())
        };
        if shards.iter().any(|s| s.name == name) {
            name = format!("{name}-{idx}");
        }
        // Persistent id: existing names keep their id across restarts
        // (shared shard_ids.json store); new shards get fresh unique ones.
        let persistent_id = {
            let path = crate::shardid::store_path();
            let mut store = crate::shardid::load(&path);
            let pid = crate::shardid::get_or_assign_fresh(
                &mut store,
                &name,
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0),
            );
            let _ = crate::shardid::save(&path, &store); // best-effort
            pid
        };
        let shard = Arc::new(Shard::new(
            idx,
            name.clone(),
            persistent_id.clone(),
            desc.clone(),
            inner.config.capacity,
            inner.config.memory_mb,
        ));
        shards.push(shard);
        created.push((idx, name, persistent_id, desc));
    }
    let snapshot = shards.clone();
    drop(shards);
    for (idx, name, persistent_id, desc) in &created {
        crate::netlogs::shard_id(&format!("{name} — {persistent_id}"));
        inner.log.log(
            "shard_create",
            vec![
                ("shard_id", json!(idx)),
                ("shard", json!(name)),
                ("description", json!(desc)),
                ("capacity", json!(inner.config.capacity)),
                ("memory_limit_mb", json!(inner.config.memory_mb)),
            ],
        );
    }
    snapshot
}

fn pick_shard(inner: &Arc<Inner>) -> Arc<Shard> {
    let pool = match inner.config.sharding {
        Sharding::Count(n) => ensure_shards(inner, n),
        Sharding::Unlimited => {
            let minimum = inner.config.named_shards.len().max(1);
            ensure_shards(inner, minimum)
        }
    };
    let n = inner.rr.fetch_add(1, Ordering::SeqCst);
    pool[n % pool.len()].clone()
}

fn start_watchdog(inner: &Arc<Inner>) {
    let interval = (inner.config.sleep_after / 2.0).max(0.05).min(1.0);
    let weak = Arc::downgrade(inner);
    let stop = inner.watchdog_stop.clone();
    let handle = thread::Builder::new()
        .name("multishard-watchdog".into())
        .spawn(move || loop {
            thread::sleep(Duration::from_secs_f64(interval));
            if stop.load(Ordering::SeqCst) {
                break;
            }
            let Some(inner) = weak.upgrade() else { break };
            if inner.closed.load(Ordering::SeqCst) {
                break;
            }
            let _ = sleep_idle_shards(&inner);
            let _ = MultiShard::check_ram_impl(&inner, false);
        })
        .ok();
    *inner.watchdog.lock().unwrap() = handle;
}

fn sleep_idle_shards(inner: &Arc<Inner>) -> Vec<String> {
    let sleep_after = Duration::from_secs_f64(inner.config.sleep_after.max(0.1));
    let shards: Vec<Arc<Shard>> = inner.shards.lock().unwrap().clone();
    let mut slept = Vec::new();
    for shard in shards {
        let taken = {
            let mut st = shard.state.lock().unwrap();
            if st.state != "active" || st.inflight > 0 || st.sender.is_none() {
                continue;
            }
            let idle = st
                .last_used
                .map(|t| t.elapsed() >= sleep_after)
                .unwrap_or(true);
            if !idle {
                continue;
            }
            st.sender = None;
            st.state = "sleeping";
            st.sleep_count += 1;
            let handle = st.handle.take();
            (st.sleep_count, handle)
        };
        if let Some(h) = taken.1 {
            let _ = h.join();
        }
        inner.log.log(
            "shard_sleep",
            vec![("shard_id", json!(shard.id)), ("shard", json!(shard.name))],
        );
        slept.push(shard.name.clone());
    }
    slept
}

fn submit_job(
    inner: &Arc<Inner>,
    shard: &Arc<Shard>,
    query: String,
    limit: usize,
    deep: usize,
) -> Receiver<Value> {
    let (reply_tx, reply_rx) = mpsc::channel::<Value>();
    let mut woke = false;
    let send_ok;
    {
        let mut st = shard.state.lock().unwrap();
        if inner.closed.load(Ordering::SeqCst) {
            drop(st);
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(error_result(
                &query,
                Some(shard),
                "MultiShard manager is closed".into(),
                None,
                None,
            ));
            return rx;
        }
        if st.sender.is_none() {
            let (tx, rx) = mpsc::channel::<Job>();
            let weak = Arc::downgrade(inner);
            let shard_clone = shard.clone();
            let handle = thread::Builder::new()
                .name(format!("multishard-{}-{}", shard.id, shard.name))
                .spawn(move || worker_loop(weak, shard_clone, rx))
                .ok();
            st.sender = Some(tx);
            st.handle = handle;
            st.state = "active";
            st.wake_count += 1;
            woke = true;
        }
        st.last_used = Some(Instant::now());
        st.inflight += 1;
        send_ok = st
            .sender
            .as_ref()
            .map(|tx| {
                tx.send(Job {
                    query: query.clone(),
                    limit,
                    deep,
                    reply: reply_tx,
                })
                .is_ok()
            })
            .unwrap_or(false);
        if !send_ok {
            st.inflight = st.inflight.saturating_sub(1);
            st.sender = None;
            st.state = "sleeping";
        }
    }
    if woke {
        inner.log.log(
            "shard_wake",
            vec![("shard_id", json!(shard.id)), ("shard", json!(shard.name))],
        );
    }
    if !send_ok {
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(error_result(
            &query,
            Some(shard),
            "could not send job to shard worker".into(),
            None,
            None,
        ));
        return rx;
    }
    reply_rx
}

fn worker_loop(weak: Weak<Inner>, shard: Arc<Shard>, rx: Receiver<Job>) {
    while let Ok(job) = rx.recv() {
        let result = match weak.upgrade() {
            Some(inner) => run_search(&inner, &shard, &job.query, job.limit, job.deep),
            None => error_result(
                &job.query,
                Some(&shard),
                "MultiShard manager exited".into(),
                None,
                None,
            ),
        };
        let has_error = result
            .get("error")
            .map(|v| !v.is_null() && v.as_str().map(|s| !s.is_empty()).unwrap_or(true))
            .unwrap_or(false);
        {
            let mut st = shard.state.lock().unwrap();
            st.inflight = st.inflight.saturating_sub(1);
            st.jobs += 1;
            if has_error {
                st.errors += 1;
            }
            st.last_used = Some(Instant::now());
        }
        let _ = job.reply.send(result);
    }
}

fn error_result(
    query: &str,
    shard: Option<&Arc<Shard>>,
    error: String,
    http_status: Option<u16>,
    elapsed_s: Option<f64>,
) -> Value {
    let mut map = Map::new();
    map.insert("query".into(), json!(query));
    map.insert("count".into(), json!(0));
    map.insert("results".into(), json!([]));
    map.insert("providers".into(), json!({}));
    map.insert("error".into(), json!(error));
    if let Some(code) = http_status {
        map.insert("http_status".into(), json!(code));
    }
    if let Some(s) = shard {
        map.insert("shard".into(), json!(s.name));
        map.insert("shard_id".into(), json!(s.id));
    }
    if let Some(elapsed) = elapsed_s {
        map.insert(
            "elapsed_s".into(),
            json!((elapsed * 10000.0).round() / 10000.0),
        );
    }
    Value::Object(map)
}

/// Build an honest, SELF-DIAGNOSING message for a non-200 engine response.
/// A bare "HTTP 404 / not found" sends people hunting; this names the exact
/// endpoint that was hit and, for 404, the classic cause: `Url` pointing at
/// a server that does not serve the engine route `/api/search` (e.g.
/// KittenBridge on :8090, or the `Llm.Url` endpoint by mistake).
pub fn non200_message(
    status: u16,
    remote_error: Option<&str>,
    endpoint: &str,
    url: &str,
) -> String {
    let base = match remote_error {
        Some(e) if !e.trim().is_empty() => format!("HTTP {status}: {}", e.trim()),
        _ => format!("HTTP {status}"),
    };
    if status == 404 {
        format!(
            "{base} — {endpoint} returned 404: the server at {url} does not serve the \
             engine route /api/search. `Url` must point at the NeelSearchEngine ENGINE \
             server (start it with plain `neel-search`), NOT KittenBridge (:8090, serves \
             /bridge only) and NOT the `Llm.Url` endpoint. Check `Url` in your config."
        )
    } else {
        format!("{base} — endpoint was {endpoint}")
    }
}

fn run_search(inner: &Inner, shard: &Arc<Shard>, query: &str, limit: usize, deep: usize) -> Value {
    let started = Instant::now();
    let mut endpoint = format!(
        "{}/api/search?q={}&limit={}",
        inner.config.url.trim_end_matches('/'),
        percent_encode(query),
        limit.max(1)
    );
    if deep > 0 {
        endpoint.push_str(&format!("&deep={}", deep.min(10)));
    }
    let response = inner
        .agent
        .get(&endpoint)
        .set("Accept", "application/json")
        .call();
    let (status, body) = match response {
        Ok(resp) => {
            let code = resp.status();
            let body = resp.into_string().unwrap_or_default();
            (code, body)
        }
        Err(ureq::Error::Status(code, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            (code, body)
        }
        Err(e) => {
            let elapsed = started.elapsed().as_secs_f64();
            return error_result(
                query,
                Some(shard),
                format!("http request failed: {e}"),
                None,
                Some(elapsed),
            );
        }
    };
    let elapsed = started.elapsed().as_secs_f64();
    if status != 200 {
        let parsed: Option<Value> = serde_json::from_str(&body).ok();
        let remote_error = parsed
            .as_ref()
            .and_then(|v| v.get("error"))
            .and_then(|e| e.as_str())
            .map(|s| s.to_string());
        let message = non200_message(
            status,
            remote_error.as_deref(),
            &endpoint,
            &inner.config.url,
        );
        return error_result(query, Some(shard), message, Some(status), Some(elapsed));
    }
    let data: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => {
            return error_result(
                query,
                Some(shard),
                format!("invalid JSON from engine: {e}"),
                Some(status),
                Some(elapsed),
            )
        }
    };
    if !data.is_object() {
        return error_result(
            query,
            Some(shard),
            "engine returned non-object JSON".into(),
            Some(status),
            Some(elapsed),
        );
    }
    let raw_size = serde_json::to_vec(&data).map(|v| v.len()).unwrap_or(0);
    {
        let mut st = shard.state.lock().unwrap();
        if raw_size > st.peak_memory_bytes {
            st.peak_memory_bytes = raw_size;
        }
    }
    if raw_size > shard.memory_budget_bytes {
        inner.log.log(
            "memory_limit_exceeded",
            vec![
                ("shard_id", json!(shard.id)),
                ("shard", json!(shard.name)),
                ("result_bytes", json!(raw_size)),
                ("memory_limit_mb", json!(shard.memory_mb)),
            ],
        );
        return error_result(
            query,
            Some(shard),
            format!(
                "result size {raw_size} bytes exceeds shard memory budget {} MB",
                shard.memory_mb
            ),
            None,
            Some(elapsed),
        );
    }
    let mut obj = match data {
        Value::Object(o) => o,
        _ => unreachable!(),
    };
    obj.insert("shard".into(), json!(shard.name));
    obj.insert("shard_id".into(), json!(shard.id));
    obj.insert(
        "elapsed_s".into(),
        json!((elapsed * 10000.0).round() / 10000.0),
    );
    Value::Object(obj)
}

fn merge_results(results: &[Value], queries: &[String]) -> Value {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut merged: Vec<Value> = Vec::new();
    let mut shards_used: BTreeSet<String> = BTreeSet::new();
    let mut shard_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut errors: Vec<String> = Vec::new();
    for res in results {
        if let Some(shard) = res.get("shard").and_then(|v| v.as_str()) {
            shards_used.insert(shard.to_string());
            *shard_counts.entry(shard.to_string()).or_insert(0) += 1;
        }
        if let Some(err) = res.get("error").and_then(|v| v.as_str()) {
            if !err.is_empty() {
                let q = res.get("query").and_then(|v| v.as_str()).unwrap_or("");
                errors.push(format!("{q}: {err}"));
            }
        }
        let Some(items) = res.get("results").and_then(|v| v.as_array()) else {
            continue;
        };
        for item in items {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let url = obj.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let key = url.trim().to_ascii_lowercase();
            let key = key.trim_end_matches('/').to_string();
            if key.is_empty() || !seen.insert(key) {
                continue;
            }
            let mut copy = obj.clone();
            if let Some(shard) = res.get("shard") {
                copy.insert("shard".into(), shard.clone());
            }
            merged.push(Value::Object(copy));
        }
    }
    json!({
        "rule_code": crate::rulecode::WORKING,
        "queries": queries,
        "count": merged.len(),
        "results": merged,
        "search_count": results.len(),
        "shards_used": shards_used.into_iter().collect::<Vec<_>>(),
        "shard_counts": shard_counts,
        "errors": errors,
        "providers": {},
    })
}

fn close_inner(inner: &Arc<Inner>, emit_event: bool) {
    if inner.closed.swap(true, Ordering::SeqCst) {
        return;
    }
    if emit_event {
        inner.log.log("manager_stop", vec![]);
    }
    inner.watchdog_stop.store(true, Ordering::SeqCst);
    let shards: Vec<Arc<Shard>> = inner.shards.lock().unwrap().clone();
    let mut to_join: Vec<JoinHandle<()>> = Vec::new();
    let mut slept: Vec<(usize, String)> = Vec::new();
    for shard in shards {
        let mut st = shard.state.lock().unwrap();
        let had_sender = st.sender.take().is_some();
        if st.state == "active" && had_sender {
            st.state = "sleeping";
            st.sleep_count += 1;
            slept.push((shard.id, shard.name.clone()));
        } else {
            st.state = "sleeping";
        }
        if let Some(h) = st.handle.take() {
            if st.inflight == 0 {
                to_join.push(h);
            }
        }
    }
    for h in to_join {
        let _ = h.join();
    }
    for (id, name) in slept {
        inner.log.log(
            "shard_sleep",
            vec![("shard_id", json!(id)), ("shard", json!(name))],
        );
    }
    let wd = inner.watchdog.lock().unwrap().take();
    if let Some(h) = wd {
        if h.thread().id() != thread::current().id() {
            let _ = h.join();
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn base_config() -> Value {
        json!({
            "Afk": false,
            "Afk_time": 30,
            "Indexed": true,
            "Directory": "./out",
            "Url": "http://127.0.0.1:1",
            "Sharding": 2,
            "MultiShard_log": "",
            "MultiShard_sleep_after": 0.2,
            "MultiShard_capacity": 10,
            "MultiShard_memory_mb": 10.0,
            "Ram_limit_percent": 95.0,
            "Description": "global-desc",
            "Multi1_name": "alpha",
            "Multi1_description": "first shard",
            "Multi2_name": "beta"
        })
    }

    #[test]
    fn parses_sharding_values_and_rejects_bad() {
        assert_eq!(parse_sharding(&json!(3)).unwrap(), Sharding::Count(3));
        assert_eq!(parse_sharding(&json!("0")).unwrap(), Sharding::Unlimited);
        assert_eq!(parse_sharding(&json!("auto")).unwrap(), Sharding::Unlimited);
        assert_eq!(
            parse_sharding(&json!("unlimited")).unwrap(),
            Sharding::Unlimited
        );
        for bad in [
            json!(true),
            json!(-1),
            json!("abc"),
            json!(1.5),
            json!(null),
        ] {
            assert!(parse_sharding(&bad).is_err(), "should reject {bad}");
        }
    }

    #[test]
    fn sleep_after_falls_back_to_afk_time() {
        let mut no_sleep_key = base_config().as_object().unwrap().clone();
        no_sleep_key.remove("MultiShard_sleep_after");
        let tmp = Path::new("/tmp/x");
        // explicit MultiShard_sleep_after wins over a different Afk_time
        let mut v = no_sleep_key.clone();
        v.insert("Afk_time".into(), json!(99));
        v.insert("MultiShard_sleep_after".into(), json!(2.5));
        let cfg = MultiShardConfig::from_value(&Value::Object(v), tmp).unwrap();
        assert!((cfg.sleep_after - 2.5).abs() < 1e-9);
        // no explicit key -> Afk_time governs shard sleep
        let mut v = no_sleep_key.clone();
        v.insert("Afk_time".into(), json!(7));
        let cfg = MultiShardConfig::from_value(&Value::Object(v), tmp).unwrap();
        assert!((cfg.sleep_after - 7.0).abs() < 1e-9);
        // invalid Afk_time -> default 30s, never a config error
        let mut v = no_sleep_key.clone();
        v.insert("Afk_time".into(), json!(0));
        let cfg = MultiShardConfig::from_value(&Value::Object(v), tmp).unwrap();
        assert!((cfg.sleep_after - 30.0).abs() < 1e-9);
        // neither key -> default 30s
        let mut bare = no_sleep_key;
        bare.remove("Afk_time");
        let cfg = MultiShardConfig::from_value(&Value::Object(bare), tmp).unwrap();
        assert!((cfg.sleep_after - 30.0).abs() < 1e-9);
    }

    #[test]
    fn merge_counts_searches_per_shard() {
        let results = vec![
            json!({"shard": "alpha", "results": [{"url": "https://a.example/1"}]}),
            json!({"shard": "beta", "results": [{"url": "https://b.example/2"}]}),
            json!({"shard": "alpha", "query": "q3", "error": "boom"}),
        ];
        let merged = merge_results(&results, &["q1".to_string(), "q3".to_string()]);
        assert_eq!(merged["search_count"], json!(3));
        assert_eq!(merged["shard_counts"]["alpha"], json!(2));
        assert_eq!(merged["shard_counts"]["beta"], json!(1));
        assert_eq!(merged["count"], json!(2));
        assert_eq!(merged["errors"], json!(["q3: boom"]));
    }

    #[test]
    fn parses_named_shards_and_log_path() {
        let cfg =
            MultiShardConfig::from_value(&base_config(), Path::new("/tmp/afkconfig")).unwrap();
        assert_eq!(cfg.sharding, Sharding::Count(2));
        assert_eq!(cfg.log_path, None);
        assert_eq!(cfg.named_shards.len(), 2);
        assert_eq!(cfg.named_shards[0].name, "alpha");
        assert_eq!(cfg.named_shards[0].description, "first shard");
        assert_eq!(cfg.named_shards[1].name, "beta");
        assert_eq!(cfg.named_shards[1].description, "global-desc");

        let mut v = base_config();
        v["MultiShard_log"] = json!("logs/");
        let cfg = MultiShardConfig::from_value(&v, Path::new("/tmp/afkconfig")).unwrap();
        assert_eq!(
            cfg.log_path,
            Some(PathBuf::from("/tmp/afkconfig/logs/multishard.jsonl"))
        );
        for empty in [Value::Null, json!(""), json!("   ")] {
            let mut v = base_config();
            v["MultiShard_log"] = empty;
            let cfg = MultiShardConfig::from_value(&v, Path::new("/tmp")).unwrap();
            assert_eq!(cfg.log_path, None);
        }
    }

    #[test]
    fn non200_messages_name_the_endpoint_and_the_404_cause() {
        // 404: must name the endpoint AND the classic wrong-Url cause.
        let m = non200_message(
            404,
            Some("not found"),
            "http://127.0.0.1:8090/api/search?q=x&limit=5",
            "http://127.0.0.1:8090",
        );
        assert!(m.contains("HTTP 404: not found"), "remote error kept: {m}");
        assert!(
            m.contains("http://127.0.0.1:8090/api/search?q=x&limit=5"),
            "endpoint named"
        );
        assert!(m.contains("/api/search"), "route named");
        assert!(m.contains("KittenBridge"), "classic cause named");
        assert!(m.contains("neel-search"), "fix hint present");

        // 500 with no remote error: endpoint named, no 404 lecturing.
        let m2 = non200_message(500, None, "http://h/api/search?q=y&limit=1", "http://h");
        assert!(m2.starts_with("HTTP 500"), "{m2}");
        assert!(m2.contains("http://h/api/search?q=y&limit=1"));
        assert!(!m2.contains("KittenBridge"), "no 404 lecturing for 500");

        // Empty remote error falls back to the bare status.
        let m3 = non200_message(502, Some("  "), "http://h/api/search", "http://h");
        assert!(m3.starts_with("HTTP 502 —"), "{m3}");
    }

    #[test]
    fn normalizes_urls_and_ram_percent() {
        assert_eq!(
            normalize_url("http:127.0.0.1:8080/").unwrap(),
            "http://127.0.0.1:8080"
        );
        assert_eq!(
            normalize_url("https://example.com/api").unwrap(),
            "https://example.com/api"
        );
        assert!(normalize_url("ftp://example.com").is_err());
        assert!((used_percent_kb(1000.0, 50.0) - 95.0).abs() < 1e-9);
        assert_eq!(used_percent_kb(0.0, 0.0), 0.0);
    }

    #[test]
    fn multi_key_parser_handles_name_and_desc() {
        assert_eq!(parse_multi_key("Multi1_name"), Some((1, "name")));
        assert_eq!(
            parse_multi_key("multi2_description"),
            Some((2, "description"))
        );
        assert_eq!(parse_multi_key("Multi3_desc"), Some((3, "description")));
        assert_eq!(parse_multi_key("MultiShard_log"), None);
    }

    fn spawn_fake_engine() -> (String, Arc<AtomicBool>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        thread::spawn(move || {
            while !stop_thread.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let mut buf = [0u8; 4096];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let request = String::from_utf8_lossy(&buf[..n]).to_string();
                        let first = request.lines().next().unwrap_or("");
                        let path = first.split_whitespace().nth(1).unwrap_or("/");
                        let query = path
                            .split("q=")
                            .nth(1)
                            .and_then(|s| s.split('&').next())
                            .unwrap_or("")
                            .replace("%20", " ");
                        let body = if path.starts_with("/api/search") {
                            let mut payload = json!({
                                "query": query,
                                "count": 1,
                                "results": [{
                                    "title": format!("Title {query}"),
                                    "url": format!("https://example.com/{}", query.replace(' ', "-")),
                                    "snippet": "snippet",
                                    "engine": "test"
                                }],
                                "providers": {"test": {"status": "ok", "count": 1}}
                            });
                            if query == "huge" {
                                payload["padding"] = json!("x".repeat(200_000));
                            }
                            payload.to_string()
                        } else {
                            json!({"error": "not found"}).to_string()
                        };
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        (format!("http://{}", addr), stop)
    }

    #[test]
    fn searches_merge_and_sleep_and_log_only_when_configured() {
        let (url, stop) = spawn_fake_engine();
        let tmp = std::env::temp_dir().join(format!("neel-ms-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let log_dir = tmp.join("logs");
        let mut config = base_config();
        config["Url"] = json!(url);
        config["MultiShard_log"] = json!(log_dir.to_string_lossy());
        config["MultiShard_sleep_after"] = json!(0.15);
        config["Sharding"] = json!("unlimited");
        config["MultiShard_capacity"] = json!(2);
        let cfg = MultiShardConfig::from_value(&config, &tmp).unwrap();
        let mgr = MultiShard::new(cfg);
        let queries: Vec<String> = (1..=5).map(|i| format!("q{i}")).collect();
        let merged = mgr.search_many(&queries, 5, 0, true).unwrap();
        assert_eq!(mgr.status()["shards"].as_array().unwrap().len(), 3);
        assert_eq!(merged["search_count"], 5);
        assert_eq!(merged["count"], 5);
        assert_eq!(merged["shards_used"].as_array().unwrap().len(), 3);
        assert_eq!(merged["errors"].as_array().unwrap().len(), 0);
        thread::sleep(Duration::from_millis(500));
        let _ = mgr.sleep_idle_shards();
        let status = mgr.status();
        assert!(status["shards"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["state"] == "sleeping"));
        assert!(status["shards"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["sleep_count"].as_u64().unwrap_or(0) >= 1));
        let log_path = log_dir.join("multishard.jsonl");
        assert!(log_path.exists());
        let text = std::fs::read_to_string(&log_path).unwrap();
        assert!(text.contains("shard_wake"));
        assert!(text.contains("shard_sleep"));
        assert!(text.contains("search_complete"));
        mgr.close();
        assert_eq!(mgr.status()["closed"], true);
        let _ = std::fs::remove_dir_all(&tmp);
        stop.store(true, Ordering::SeqCst);
    }

    #[test]
    fn empty_log_config_writes_no_files() {
        let (url, stop) = spawn_fake_engine();
        let tmp = std::env::temp_dir().join(format!("neel-ms-nolog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mut config = base_config();
        config["Url"] = json!(url);
        config["MultiShard_log"] = json!("");
        let cfg = MultiShardConfig::from_value(&config, &tmp).unwrap();
        let mgr = MultiShard::new(cfg);
        let out = mgr.search("hello", 3, 0).unwrap();
        assert_eq!(out["count"], 1);
        assert!(mgr.status()["MultiShard_log"].is_null());
        assert!(mgr.status()["log_error"].is_null());
        assert!(!tmp.exists());
        mgr.close();
        stop.store(true, Ordering::SeqCst);
    }

    #[test]
    fn memory_budget_is_enforced() {
        let (url, stop) = spawn_fake_engine();
        let mut config = base_config();
        config["Url"] = json!(url);
        config["Sharding"] = json!(1);
        config["MultiShard_memory_mb"] = json!(0.1);
        let cfg = MultiShardConfig::from_value(&config, Path::new("/tmp")).unwrap();
        let mgr = MultiShard::new(cfg);
        let out = mgr.search("huge", 100, 0).unwrap();
        assert_eq!(out["count"], 0);
        assert!(out["error"].as_str().unwrap().contains("memory budget"));
        mgr.close();
        stop.store(true, Ordering::SeqCst);
    }

    #[test]
    fn planned_pool_names_mirror_ensure_shards() {
        assert_eq!(
            planned_pool_names(&[], &[], 3),
            vec!["shard-1", "shard-2", "shard-3"]
        );
        let named = vec!["alpha".to_string(), "beta".to_string()];
        assert_eq!(planned_pool_names(&[], &named, 2), vec!["alpha", "beta"]);
        assert_eq!(
            planned_pool_names(&["alpha".to_string(), "beta".to_string()], &named, 3),
            vec!["alpha", "beta", "alpha-3"]
        );
        assert_eq!(
            planned_pool_names(&["a".to_string(), "b".to_string(), "c".to_string()], &[], 2),
            vec!["a", "b", "c"]
        );
    }

    #[test]
    fn wave_plan_divides_round_robin_in_waves() {
        let names = vec!["alpha".to_string(), "beta".to_string()];
        let qs: Vec<String> = (0..5).map(|i| format!("q{i}")).collect();
        let waves = wave_plan(&qs, &names, 2); // wave_limit 4 -> 4 + 1
        assert_eq!(waves.len(), 2);
        assert_eq!(waves[0]["count"], json!(4));
        let a: Vec<&str> = waves[0]["assignments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["shard"].as_str().unwrap())
            .collect();
        assert_eq!(a, vec!["alpha", "beta", "alpha", "beta"]);
        assert_eq!(waves[1]["count"], json!(1));
        assert_eq!(waves[1]["assignments"][0]["query"], json!("q4"));
        assert!(wave_plan(&qs, &[], 2).is_empty());
    }
}
