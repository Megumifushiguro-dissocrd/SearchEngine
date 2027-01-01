//! Native CLI for NeelSearchEngine MultiShard.
//!
//! Examples:
//!   neel-multishard --config afk_config.json --status
//!   neel-multishard --config afk_config.json --query "python programming language" --limit 10
//!   neel-multishard --config afk_config.json --query "rust release" --query "python release" --merge --limit 5
//!   neel-multishard --config afk_config.json --stdio   (JSON-lines process for wrappers)

use neel_search::multishard::{MultiShard, MultiShardConfig, RamError};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::process::ExitCode;

struct Args {
    config: String,
    queries: Vec<String>,
    limit: usize,
    deep: usize,
    merge: bool,
    status: bool,
    stdio: bool,
    timeout: Option<f64>,
    sleep_after: Option<f64>,
    help: bool,
    version: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            config: std::env::var("NEEL_AFK_CONFIG").unwrap_or_else(|_| "afk_config.json".into()),
            queries: Vec::new(),
            limit: 10,
            deep: 0,
            merge: false,
            status: false,
            stdio: false,
            timeout: None,
            sleep_after: None,
            help: false,
            version: false,
        }
    }
}

fn print_help() {
    println!(
        "neel-multishard {} — native Rust MultiShard for NeelSearchEngine\n\n\
         USAGE:\n  \
           neel-multishard --config afk_config.json --status\n  \
           neel-multishard --config afk_config.json --query \"query\" [--limit N] [--deep N]\n  \
           neel-multishard --config afk_config.json --query \"q1\" --query \"q2\" --merge\n  \
           neel-multishard --config afk_config.json --stdio\n\n\
         OPTIONS:\n  \
           --config PATH       config JSON (default afk_config.json or NEEL_AFK_CONFIG)\n  \
           -q, --query TEXT    query (repeat for batch searches)\n  \
           --limit N           results per search (default 10)\n  \
           --deep N            deep fetch N pages (0..=10, default 0)\n  \
           --merge             merge + dedupe results of multiple queries\n  \
           --status            print shard manager status and exit\n  \
           --sleep-after SEC   override idle shard sleep seconds\n  \
           --timeout SEC       HTTP timeout for engine requests (default 60)\n  \
           --stdio             run JSON-lines request/response mode\n  \
           -h, --help          show help\n  \
           -V, --version       show version\n\n\
         Shards handle MultiShard_capacity (default 10) searches and a\n\
         MultiShard_memory_mb (default 10 MB) result budget; Sharding may be a\n\
         count or \"unlimited\". At Ram_limit_percent (default 95%) the process\n\
         exits with code 137.",
        env!("CARGO_PKG_VERSION")
    );
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())),
            _ => (arg.clone(), None),
        };
        let mut take = |name: &str| -> Result<String, String> {
            if let Some(v) = inline.clone() {
                return Ok(v);
            }
            it.next().ok_or_else(|| format!("{name} requires a value"))
        };
        match flag.as_str() {
            "-h" | "--help" => args.help = true,
            "-V" | "--version" => args.version = true,
            "--config" => args.config = take("--config")?,
            "-q" | "--query" => args.queries.push(take("--query")?),
            "--limit" => {
                let v = take("--limit")?;
                args.limit = v
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n >= 1)
                    .ok_or_else(|| format!("--limit must be a positive integer (got {v})"))?;
            }
            "--deep" => {
                let v = take("--deep")?;
                args.deep = v
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n <= 10)
                    .ok_or_else(|| format!("--deep must be 0..=10 (got {v})"))?;
            }
            "--merge" => args.merge = true,
            "--status" => args.status = true,
            "--stdio" => args.stdio = true,
            "--sleep-after" => {
                let v = take("--sleep-after")?;
                let n = v
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite() && *n >= 0.1 && *n <= 86_400.0)
                    .ok_or_else(|| format!("--sleep-after must be 0.1..86400 (got {v})"))?;
                args.sleep_after = Some(n);
            }
            "--timeout" => {
                let v = take("--timeout")?;
                let n = v
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite() && *n >= 1.0 && *n <= 600.0)
                    .ok_or_else(|| format!("--timeout must be 1..600 (got {v})"))?;
                args.timeout = Some(n);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(args)
}

fn ram_json(err: &RamError) -> Value {
    json!({
        "__ram_limit__": true,
        "error": err.message,
        "used_percent": err.used_percent,
        "limit_percent": err.limit_percent,
    })
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
    );
}

fn run_stdio(manager: MultiShard) -> u8 {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let out = json!({"error": format!("invalid JSON request: {e}")});
                let _ = writeln!(stdout, "{}", out);
                let _ = stdout.flush();
                continue;
            }
        };
        let op = req.get("op").and_then(|v| v.as_str()).unwrap_or("");
        let limit = req
            .get("limit")
            .and_then(|v| v.as_u64())
            .map(|n| n.max(1) as usize)
            .unwrap_or(10);
        let deep = req
            .get("deep")
            .and_then(|v| v.as_u64())
            .map(|n| (n.min(10)) as usize)
            .unwrap_or(0);
        let result: Result<Value, RamError> = match op {
            "status" => manager.check_ram().map(|_| manager.status()),
            "search" => {
                let query = req.get("query").and_then(|v| v.as_str()).unwrap_or("");
                manager.search(query, limit, deep)
            }
            "search_many" => {
                let queries: Vec<String> = req
                    .get("queries")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                let merge = req.get("merge").and_then(|v| v.as_bool()).unwrap_or(false);
                manager.search_many(&queries, limit, deep, merge)
            }
            "plan" => {
                let queries: Vec<String> = req
                    .get("queries")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                manager.check_ram().map(|_| manager.plan(&queries))
            }
            "sleep_idle" => Ok(json!({"slept": manager.sleep_idle_shards()})),
            "check_ram" => manager.check_ram().map(|_| json!({"ok": true})),
            "close" => {
                manager.close();
                let out = manager.status();
                let _ = writeln!(stdout, "{}", out);
                let _ = stdout.flush();
                return 0;
            }
            other => Ok(json!({"error": format!("unknown op: {other}")})),
        };
        match result {
            Ok(v) => {
                let _ = writeln!(stdout, "{}", v);
                let _ = stdout.flush();
            }
            Err(e) => {
                let out = ram_json(&e);
                let _ = writeln!(stdout, "{}", out);
                let _ = stdout.flush();
                eprintln!("ram limit reached: {e}");
                return 137;
            }
        }
    }
    manager.close();
    0
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("argument error: {e}");
            return ExitCode::from(2);
        }
    };
    if args.help {
        print_help();
        return ExitCode::SUCCESS;
    }
    if args.version {
        println!("neel-multishard {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let mut cfg = match MultiShardConfig::from_path(&args.config) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("config error: {e}");
            return ExitCode::from(2);
        }
    };
    if let Some(s) = args.sleep_after {
        cfg.sleep_after = s;
    }
    if let Some(t) = args.timeout {
        cfg.timeout = t;
    }
    let manager = MultiShard::new(cfg);
    if args.stdio {
        return ExitCode::from(run_stdio(manager));
    }
    if args.status {
        return match manager.check_ram() {
            Ok(()) => {
                print_json(&manager.status());
                manager.close();
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("ram limit reached: {e}");
                manager.close();
                ExitCode::from(137)
            }
        };
    }
    if args.queries.is_empty() {
        eprintln!("no query given (use --query or --status)");
        manager.close();
        return ExitCode::from(2);
    }
    let result = if args.queries.len() == 1 {
        manager.search(&args.queries[0], args.limit, args.deep)
    } else {
        manager.search_many(&args.queries, args.limit, args.deep, args.merge)
    };
    manager.close();
    match result {
        Ok(v) => {
            print_json(&v);
            print_shard_lines(&v);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("ram limit reached: {e}");
            ExitCode::from(137)
        }
    }
}

/// Human-facing `[Neel] Shard ID:` lines on stderr (stdout stays pure
/// JSON). BLUE = fine; RED = shard errors reported honestly.
fn print_shard_lines(v: &serde_json::Value) {
    use neel_search::term;
    if let Some(obj) = v.get("shard_counts").and_then(|s| s.as_object()) {
        for (name, count) in obj {
            eprintln!(
                "{}",
                term::ok(&format!("[Neel] Shard ID: {name} — {count} searches"))
            );
        }
    } else if let Some(arr) = v.as_array() {
        // per-query blocks each carry a "shard" — list each once
        let mut seen: Vec<String> = Vec::new();
        for item in arr {
            if let Some(s) = item.get("shard").and_then(|s| s.as_str()) {
                if !seen.iter().any(|x| x == s) {
                    seen.push(s.to_string());
                }
            }
        }
        for s in seen {
            eprintln!("{}", term::ok(&format!("[Neel] Shard ID: {s}")));
        }
    } else if let Some(shard) = v.get("shard").and_then(|s| s.as_str()) {
        eprintln!("{}", term::ok(&format!("[Neel] Shard ID: {shard}")));
    }
    if let Some(errs) = v.get("errors").and_then(|e| e.as_array()) {
        if !errs.is_empty() {
            eprintln!(
                "{}",
                term::err(&format!(
                    "[Neel] {} shard error(s) — honest report, nothing fabricated",
                    errs.len()
                ))
            );
        }
    }
}
