mod render;

use neel_search::stats;
use neel_search::{NeelSearchEngine, SearchResult};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use tiny_http::{Header, Response, Server, StatusCode};

const HTML: &str = "text/html; charset=utf-8";
const JSON: &str = "application/json; charset=utf-8";

fn started() -> &'static Instant {
    static STARTED: OnceLock<Instant> = OnceLock::new();
    STARTED.get_or_init(Instant::now)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        cli_mode(args);
        return;
    }
    server_mode();
}

fn print_help() {
    println!(
        "neel-search {} — unlimited scraper-powered search engine for humans and AI agents\n\n\
         USAGE (server):\n  \
           neel-search                        start web UI + JSON API on 127.0.0.1:8080 (PORT to change)\n  \
           SHARD URLS (per-shard search + history):\n  \
             http://HOST:PORT/{{shard_id}}/search/v1?q=...   search via that shard\n  \
             http://HOST:PORT/{{shard_id}}                    that shard's last 100 searches\n\n\
         USAGE (agent CLI):\n  \
           neel-search search \"query\"         JSON results + AI answer (if key set)\n  \
           neel-search search \"q\" --deep 3    also fetch top 3 pages into the AI context\n  \
           neel-search page <url>             JSON full readable text of any page\n  \
           neel-search turbo \"q1\" \"q2\" ...    superfast parallel batch + cross-query ranking\n  \
           neel-search turbo --file F | --stdin  [--threads N --limit N --top N]\n  \
           neel-search research \"topic\"        search + parallel page fetch + cited digest\n  \
           neel-search research \"t\" --pages 3 --chars 4000 --format json|md\n  \
            neel-search doctor [--live]         config + cache + breaker health report\n  \
            neel-search schema [name]           JSON Schemas for every response type\n  \
            neel-search history [--limit N] [--grep PAT] [--clear]\n  \
            neel-search stats                   this process's /stats as JSON\n  \
            neel-search clear-cache             wipe the persistent disk cache\n  \
            neel-search watch \"query\" [--interval S --times N] [--json]   poll + diff results over time\n  \
            neel-search rules                        the rule-code table (1299 = working)\n  \
            neel-search profile \"query\"                per-query timing + provider-call breakdown\n  \
            neel-search export history|cache [--format json|csv|md] [--limit N] [--grep PAT]\n\n\
         FLAGS:\n  \
           --deep N        deep-fetch N result pages (max 10)\n  \
           -h, --help      show this help\n  \
           -V, --version   show version\n\n\
         ENV:\n  \
           PORT, MAX_RESULTS (unlimited by default), CACHE_TTL (seconds, 0=off),\n  \
           DEEP_PAGE_CHARS, HTTP_TIMEOUT (seconds, default 25),\n  \
           HTTP_CONNECT_TIMEOUT (seconds, default 10), HTTP_RETRIES (default 2),\n  \
           HTTP_MAX_REDIRECTS (default 5, 0=return 3xx),\n  \
           MAX_PAGE_BYTES (default 5 MiB, 0=off), GEMINI_API_KEY | OPENAI_API_KEY\n  \
           (+ GEMINI_MODEL, OPENAI_MODEL, OPENAI_BASE_URL)\n  \
            NEEL_DISK_CACHE (0=off), NEEL_DISK_CACHE_MB (16), NEEL_DISK_CACHE_PATH,\n  \
            NEEL_HISTORY (0=off), NEEL_HISTORY_MAX (500), NEEL_HISTORY_PATH,\n  \
            NEEL_CACHE_MAX_ENTRIES (512), NEEL_CB_THRESHOLD (3), NEEL_CB_COOLDOWN_SECS (30),\n  \
            NEEL_COLOR (auto|always|never), NO_COLOR, NEEL_LOW_MEM_PCT (10),\n  \
            NEEL_GATEWAY_PROBE (0=off boot probes), NEEL_RATE_LIMIT_PER_MIN (0/unset=off)",
        env!("CARGO_PKG_VERSION")
    );
}

/// CLI mode — the entry point designed for LLM agents. See RULES.md.
fn cli_mode(args: Vec<String>) {
    if args.iter().any(|w| w == "--help" || w == "-h") {
        print_help();
        return;
    }
    if args.iter().any(|w| w == "--version" || w == "-V") {
        println!("neel-search {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    // extract --deep N / --deep=N
    let mut deep: usize = 0;
    let mut words: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--deep" {
            if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<usize>().ok()) {
                deep = v;
                i += 2;
                continue;
            }
        } else if let Some(v) = args[i].strip_prefix("--deep=") {
            if let Ok(n) = v.parse::<usize>() {
                deep = n;
                i += 1;
                continue;
            }
        }
        words.push(args[i].clone());
        i += 1;
    }

    let engine = NeelSearchEngine::new();
    let mode = words
        .first()
        .map(String::as_str)
        .unwrap_or("search")
        .to_string();

    let run_search = |query: String| {
        let t0 = Instant::now();
        let res = if deep > 0 {
            engine.ask_deep(&query, deep)
        } else {
            engine.ask(&query)
        };
        match res {
            Ok(resp) => {
                // stdout stays pure JSON (pipe-safe); the human-facing
                // status line goes to stderr, in BLUE when it's fine.
                println!("{}", serde_json::to_string_pretty(&resp).unwrap());
                eprintln!(
                    "{}",
                    neel_search::term::ok(&format!(
                        "[Neel] rule_code 1299 — working: {} results in {:.2}s",
                        resp.count,
                        t0.elapsed().as_secs_f64()
                    ))
                );
            }
            Err(e) => {
                eprintln!("{}", neel_search::term::err(&format!("error: {e}")));
                eprintln!(
                    "{}",
                    neel_search::term::err(&format!(
                        "{} — {}",
                        neel_search::term::rule_code(neel_search::rulecode::PROVIDERS_FAILED),
                        neel_search::rulecode::describe(neel_search::rulecode::PROVIDERS_FAILED)
                    ))
                );
                std::process::exit(1);
            }
        }
    };

    match mode.as_str() {
        "search" | "bot" => {
            words.remove(0);
            let query = words.join(" ").trim().to_string();
            if query.is_empty() {
                eprintln!("usage: neel-search search <query...> [--deep N]");
                std::process::exit(2);
            }
            run_search(query);
        }
        "page" => {
            words.remove(0);
            let url = words.join(" ").trim().to_string();
            if url.is_empty() {
                eprintln!("usage: neel-search page <url>");
                std::process::exit(2);
            }
            match engine.page(&url) {
                Ok(page) => println!("{}", serde_json::to_string_pretty(&page).unwrap()),
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
        }
        "turbo" => {
            // Super-fast parallel batch search (Rust core: src/turbo.rs).
            let mut threads = 4usize;
            let mut limit = 5usize;
            let mut top = 20usize;
            let mut file: Option<String> = None;
            let mut use_stdin = false;
            let mut qs: Vec<String> = Vec::new();
            let mut i = 1usize;
            while i < words.len() {
                let w = words[i].as_str();
                let next = words.get(i + 1).cloned();
                match w {
                    "--threads" | "--limit" | "--top" => {
                        let n: usize = match next.and_then(|v| v.parse().ok()) {
                            Some(n) => n,
                            None => {
                                eprintln!("usage: {w} needs a number");
                                std::process::exit(2);
                            }
                        };
                        match w {
                            "--threads" => threads = n,
                            "--limit" => limit = n,
                            _ => top = n,
                        }
                        i += 2;
                    }
                    "--file" => {
                        match next {
                            Some(p) => file = Some(p),
                            None => {
                                eprintln!("usage: --file needs a path");
                                std::process::exit(2);
                            }
                        }
                        i += 2;
                    }
                    "--stdin" => {
                        use_stdin = true;
                        i += 1;
                    }
                    other => {
                        qs.push(other.to_string());
                        i += 1;
                    }
                }
            }
            if let Some(path) = file {
                let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
                    eprintln!("error: cannot read {path}: {e}");
                    std::process::exit(1);
                });
                qs.extend(text.lines().map(str::to_string));
            }
            if use_stdin {
                use std::io::Read;
                let mut buf = String::new();
                if std::io::stdin().read_to_string(&mut buf).is_err() {
                    eprintln!("error: cannot read stdin");
                    std::process::exit(1);
                }
                qs.extend(buf.lines().map(str::to_string));
            }
            let opts = neel_search::turbo::TurboOptions {
                threads: threads.clamp(1, 16),
                limit,
                top,
            };
            match neel_search::turbo::turbo_search(&qs, &opts) {
                Ok(report) => println!("{}", serde_json::to_string_pretty(&report).unwrap()),
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
        }
        "research" => {
            // Research pipeline (Rust core: src/research.rs).
            let mut pages = 3usize;
            let mut chars = neel_search::research::DEFAULT_CHARS;
            let mut format = "json".to_string();
            let mut topic_words: Vec<String> = Vec::new();
            let mut i = 1usize;
            while i < words.len() {
                let w = words[i].as_str();
                let next = words.get(i + 1).cloned();
                match w {
                    "--pages" | "--chars" => {
                        let n: usize = match next.and_then(|v| v.parse().ok()) {
                            Some(n) => n,
                            None => {
                                eprintln!("usage: {w} needs a number");
                                std::process::exit(2);
                            }
                        };
                        if w == "--pages" {
                            pages = n;
                        } else {
                            chars = n;
                        }
                        i += 2;
                    }
                    "--format" => {
                        format = match next {
                            Some(f) if f == "md" || f == "json" => f,
                            _ => {
                                eprintln!("usage: --format needs json|md");
                                std::process::exit(2);
                            }
                        };
                        i += 2;
                    }
                    other => {
                        topic_words.push(other.to_string());
                        i += 1;
                    }
                }
            }
            let topic = topic_words.join(" ").trim().to_string();
            if topic.is_empty() {
                eprintln!(
                    "usage: neel-search research \"topic\" [--pages N] [--chars N] [--format json|md]"
                );
                std::process::exit(2);
            }
            let opts = neel_search::research::ResearchOptions {
                pages,
                chars,
                format: format.clone(),
            };
            if format == "md" {
                match neel_search::research::research_markdown(&topic, &opts) {
                    Ok(md) => println!("{md}"),
                    Err(e) => {
                        eprintln!("error: {e}");
                        std::process::exit(1);
                    }
                }
            } else {
                match neel_search::research::research_json(&topic, &opts) {
                    Ok(report) => println!("{}", serde_json::to_string_pretty(&report).unwrap()),
                    Err(e) => {
                        eprintln!("error: {e}");
                        std::process::exit(1);
                    }
                }
            }
        }
        "doctor" => {
            words.remove(0);
            let live = words.iter().any(|w| w == "--live");
            cli_doctor(live);
        }
        "schema" => {
            words.remove(0);
            let name = words.join(" ").trim().to_string();
            if name.is_empty() {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&neel_search::schema::all()).unwrap()
                );
            } else {
                match neel_search::schema::schema(&name) {
                    Some(s) => println!("{}", serde_json::to_string_pretty(&s).unwrap()),
                    None => {
                        eprintln!(
                            "unknown schema '{name}' — available: {}",
                            neel_search::schema::NAMES.join(", ")
                        );
                        std::process::exit(2);
                    }
                }
            }
        }
        "history" => {
            words.remove(0);
            cli_history(words);
        }
        "clear-cache" | "clearcache" => {
            words.remove(0);
            match neel_search::diskcache::clear() {
                Ok(()) => println!(
                    "disk cache cleared ({})",
                    neel_search::diskcache::path().display()
                ),
                Err(e) => {
                    eprintln!("{}", neel_search::term::err(&format!("error: {e}")));
                    std::process::exit(1);
                }
            }
        }
        "rules" => {
            words.remove(0);
            cli_rules();
        }
        "profile" => {
            words.remove(0);
            let query = words.join(" ").trim().to_string();
            if query.is_empty() {
                eprintln!("usage: neel-search profile <query...>");
                std::process::exit(2);
            }
            match neel_search::profile::profile_query(&query) {
                Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap()),
                Err(e) => {
                    eprintln!("{}", neel_search::term::err(&format!("error: {e}")));
                    std::process::exit(1);
                }
            }
        }
        "export" => {
            words.remove(0);
            let kind = words.first().cloned().unwrap_or_default();
            let mut format = "json".to_string();
            let mut limit: usize = 100;
            let mut grep: Option<String> = None;
            let mut i = 1;
            while i < words.len() {
                match words[i].as_str() {
                    "--format" => {
                        format = words.get(i + 1).cloned().unwrap_or_default();
                        i += 2;
                    }
                    "--limit" => {
                        limit = words.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(100);
                        i += 2;
                    }
                    "--grep" => {
                        grep = words.get(i + 1).cloned();
                        i += 2;
                    }
                    other => {
                        eprintln!("unknown export option: {other}");
                        std::process::exit(2);
                    }
                }
            }
            let result = match kind.as_str() {
                "history" => neel_search::export::export_history(&format, limit, grep.as_deref()),
                "cache" => neel_search::export::export_cache(&format),
                _ => {
                    eprintln!("usage: neel-search export history|cache [--format json|csv|md] [--limit N] [--grep PAT]");
                    std::process::exit(2);
                }
            };
            match result {
                Ok(text) => print!("{text}"),
                Err(e) => {
                    eprintln!("{}", neel_search::term::err(&format!("error: {e}")));
                    std::process::exit(1);
                }
            }
        }
        "stats" => {
            words.remove(0);
            println!("{}", serde_json::to_string_pretty(&stats_json()).unwrap());
        }
        "watch" => {
            words.remove(0);
            let mut interval: Option<u64> = None;
            let mut times: Option<u32> = None;
            let mut as_json = false;
            let mut query_words: Vec<String> = Vec::new();
            let mut i = 0;
            while i < words.len() {
                match words[i].as_str() {
                    "--interval" => {
                        interval = words.get(i + 1).and_then(|s| s.parse().ok());
                        i += 2;
                    }
                    "--times" => {
                        times = words.get(i + 1).and_then(|s| s.parse().ok());
                        i += 2;
                    }
                    "--json" => {
                        as_json = true;
                        i += 1;
                    }
                    other => {
                        query_words.push(other.to_string());
                        i += 1;
                    }
                }
            }
            let query = query_words.join(" ").trim().to_string();
            if query.is_empty() {
                eprintln!(
                    "usage: neel-search watch <query...> [--interval S] [--times N] [--json]"
                );
                std::process::exit(2);
            }
            cli_watch(&query, interval, times, as_json);
        }
        _ => {
            // Bare query without a subcommand: treat everything as the query.
            let query = words.join(" ").trim().to_string();
            if query.is_empty() {
                print_help();
                std::process::exit(2);
            }
            run_search(query);
        }
    }
}

/// Real per-provider outcome counts of a search response:
/// (success, failed, empty) — feeds the NetLogs [Fetched] block.
fn provider_counts(resp: &neel_search::SearchResponse) -> (usize, usize, usize) {
    let mut succ = 0;
    let mut fail = 0;
    let mut empt = 0;
    for p in resp.providers.values() {
        match p.status.as_str() {
            "ok" => succ += 1,
            "error" => fail += 1,
            _ => empt += 1, // "empty" or anything else non-ok
        }
    }
    (succ, fail, empt)
}

/// Rule code for a missing/empty `q` parameter (missing = 4000,
/// present-but-empty = 4001).
fn q_err_code(params: &HashMap<String, String>) -> (u32, &'static str) {
    if params.contains_key("q") {
        (
            neel_search::rulecode::EMPTY_QUERY,
            "empty query — provide ?q=<something to search>",
        )
    } else {
        (
            neel_search::rulecode::BAD_REQUEST,
            "missing required parameter 'q'",
        )
    }
}

/// The /stats payload, shared by the HTTP endpoint and `neel-search stats`.
fn stats_json() -> serde_json::Value {
    serde_json::json!({
        "rule_code": neel_search::rulecode::WORKING,
        "uptime_seconds": started().elapsed().as_secs(),
        "requests": stats::REQUESTS.load(Ordering::Relaxed),
        "searches": stats::SEARCHES.load(Ordering::Relaxed),
        "cache_hits": stats::CACHE_HITS.load(Ordering::Relaxed),
        "disk_hits": stats::DISK_HITS.load(Ordering::Relaxed),
        "flight_coalesced": stats::FLIGHT_COALESCED.load(Ordering::Relaxed),
        "ai_enabled": neel_search::ai::is_configured(),
        "version": env!("CARGO_PKG_VERSION"),
        "providers": neel_search::provstats::snapshot(),
        "breakers": neel_search::breaker::status(),
    })
}

/// `neel-search doctor` — honest offline health report: config, cache file
/// sanity (writable?), history store, breaker thresholds and live breaker /
/// provider state. `--live` adds one real probe search so provider health
/// is measured, not assumed.
fn cli_doctor(live: bool) {
    let v = env!("CARGO_PKG_VERSION");
    println!("neel-search {v} — doctor");

    println!(
        "  ai:          {}",
        if neel_search::ai::is_configured() {
            "configured (key present)"
        } else {
            "not configured (optional; set GEMINI_API_KEY or OPENAI_API_KEY)"
        }
    );
    println!(
        "  cache:       memory TTL {}s · max {} entries · disk {} ({} MB budget)",
        std::env::var("CACHE_TTL").unwrap_or_else(|_| "300".into()),
        std::env::var("NEEL_CACHE_MAX_ENTRIES").unwrap_or_else(|_| "512".into()),
        if neel_search::diskcache::enabled() {
            "on"
        } else {
            "off (NEEL_DISK_CACHE=0)"
        },
        std::env::var("NEEL_DISK_CACHE_MB").unwrap_or_else(|_| "16".into()),
    );

    // Device memory peek — the YELLOW class (rule code 6001).
    match neel_search::device::low_memory(None) {
        Some(true) => println!(
            "  {} {}",
            neel_search::term::warn("[NEEL] device:"),
            neel_search::term::warn(
                "low available memory — rule_code 6001 (consider closing other apps)"
            ),
        ),
        Some(false) => println!(
            "  {} {}",
            neel_search::term::ok("[Neel] device:"),
            neel_search::term::ok("memory OK (rule_code 1299)")
        ),
        None => {
            println!("  device:      memory unknown (no readable /proc/meminfo — not guessed)")
        }
    }

    // Disk cache file sanity: exists? size? parent writable?
    let dc = neel_search::diskcache::path();
    let w_s = if writable(&dc) {
        neel_search::term::ok("true")
    } else {
        neel_search::term::err("false")
    };
    match std::fs::metadata(&dc) {
        Ok(m) => println!(
            "  diskcache:   {} at {} (writable: {})",
            fmt_bytes(m.len()),
            dc.display(),
            w_s
        ),
        Err(_) => println!(
            "  diskcache:   no store yet at {} (created on first search; parent writable: {})",
            dc.display(),
            w_s
        ),
    }

    // History store sanity.
    let h = neel_search::history::path();
    let n = std::fs::read_to_string(&h)
        .map(|t| t.lines().filter(|l| !l.trim().is_empty()).count())
        .unwrap_or(0);
    println!(
        "  history:     {} entries at {} (recording: {})",
        n,
        h.display(),
        if neel_search::history::enabled() {
            "on"
        } else {
            "off (NEEL_HISTORY=0)"
        }
    );

    println!(
        "  http:        timeout {}s · connect {}s · retries {} · max redirects {} · page cap {}",
        neel_search::search::http_timeout_secs(),
        neel_search::search::http_connect_timeout_secs(),
        neel_search::search::http_retries(),
        neel_search::search::http_max_redirects(),
        fmt_bytes(neel_search::search::max_page_bytes() as u64),
    );
    println!(
        "  breakers:    threshold {} consecutive failures · cooldown {}s",
        neel_search::breaker::threshold(),
        neel_search::breaker::cooldown_secs()
    );
    println!(
        "  breaker now: {}",
        serde_json::to_string(&neel_search::breaker::status()).unwrap()
    );
    println!(
        "  providers:   {}",
        serde_json::to_string(&neel_search::provstats::snapshot()).unwrap()
    );

    if live {
        println!("  live probe:  running one search to measure provider health...");
        match neel_search::search::web_search_detailed("hello world") {
            Ok(o) => {
                println!("  live probe:  OK — {} results", o.results.len());
                for (name, p) in &o.providers {
                    println!("    {name}: {} ({})", p.status, p.count);
                }
            }
            Err(e) => println!("  live probe:  FAILED — {e}"),
        }
        println!(
            "  breakers after probe: {}",
            serde_json::to_string(&neel_search::breaker::status()).unwrap()
        );
    }
    println!(
        "{}",
        neel_search::term::ok("doctor done — no fabricated results above; every line measured.")
    );
}

/// Can we create/write a file next to `p`? (best-effort, honest bool)
fn writable(p: &std::path::Path) -> bool {
    let dir = p.parent().unwrap_or(std::path::Path::new("."));
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".neel-doctor-{}", std::process::id()));
    if std::fs::write(&probe, b"ok").is_err() {
        return false;
    }
    let _ = std::fs::remove_file(&probe);
    true
}

fn fmt_bytes(n: u64) -> String {
    if n == u64::MAX {
        return "unlimited".to_string();
    }
    if n >= 1024 * 1024 {
        format!("{:.1} MiB", n as f64 / (1024.0 * 1024.0))
    } else if n >= 1024 {
        format!("{:.1} KiB", n as f64 / 1024.0)
    } else {
        format!("{n} B")
    }
}

/// `neel-search rules` — the rule-code table, colored by class:
/// BLUE = working, YELLOW = device attention, RED = error.
fn cli_rules() {
    println!(
        "{}",
        neel_search::term::ok("NeelSearchEngine Rule Codes (NEELRC) — full doc: rulecode.md")
    );
    println!();
    for (code, meaning, http, cls) in neel_search::rulecode::table() {
        let line = format!("{code:>5}   HTTP {http}   {meaning}");
        let painted = match cls {
            "blue" => neel_search::term::ok(&line),
            "yellow" => neel_search::term::warn(&line),
            _ => neel_search::term::err(&line),
        };
        println!("{painted}");
    }
    println!();
    println!(
        "{}",
        neel_search::term::dim("blue = fine · yellow = device problem · red = error (NEEL_COLOR/NO_COLOR control colors)")
    );
}

/// `neel-search watch` — poll a query over time, report what changed.
/// The first poll is the baseline (no fake "additions"); failed polls are
/// recorded honestly and the next successful poll diffs against the last
/// good snapshot. Interval is clamped to >= NEEL watch::MIN_INTERVAL_SECS
/// out of provider courtesy.
fn cli_watch(query: &str, interval: Option<u64>, times: Option<u32>, as_json: bool) {
    let interval = neel_search::watch::clamp_interval(interval);
    let times = neel_search::watch::clamp_times(times);
    let mut records: Vec<neel_search::watch::PollRecord> = Vec::new();
    let mut prev: Vec<SearchResult> = Vec::new();
    let mut providers_last = std::collections::BTreeMap::new();
    let mut all_failed = true;
    let mut have_baseline = false;
    for n in 1..=times {
        if n > 1 {
            std::thread::sleep(std::time::Duration::from_secs(interval));
        }
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        match neel_search::search::web_search_detailed(query) {
            Ok(outcome) => {
                all_failed = false;
                providers_last = outcome.providers.clone();
                // First SUCCESSFUL poll = baseline (no fake "additions");
                // later polls diff against the last good snapshot (failed
                // polls in between don't corrupt the diff).
                let delta = if !have_baseline {
                    have_baseline = true;
                    neel_search::watch::WatchDelta {
                        added: vec![],
                        removed: vec![],
                        kept: outcome.results.len(),
                    }
                } else {
                    neel_search::watch::diff_polls(&prev, &outcome.results)
                };
                if !as_json {
                    println!(
                        "{}",
                        neel_search::term::ok(&format!(
                            "[poll {n}/{times}] {} results | +{} new, -{} gone (kept {})",
                            outcome.results.len(),
                            delta.added.len(),
                            delta.removed.len(),
                            delta.kept
                        ))
                    );
                    for x in &delta.added {
                        println!("  + {} | {}", x.title, x.url);
                    }
                    for x in &delta.removed {
                        println!("  - {} | {}", x.title, x.url);
                    }
                }
                records.push(neel_search::watch::PollRecord {
                    poll: n as usize,
                    ts,
                    count: outcome.results.len(),
                    added: delta.added.len(),
                    removed: delta.removed.len(),
                    ok: true,
                    error: None,
                });
                prev = outcome.results;
            }
            Err(e) => {
                if !as_json {
                    println!(
                        "{}",
                        neel_search::term::err(&format!("[poll {n}/{times}] error: {e}"))
                    );
                }
                records.push(neel_search::watch::PollRecord {
                    poll: n as usize,
                    ts,
                    count: 0,
                    added: 0,
                    removed: 0,
                    ok: false,
                    error: Some(e),
                });
            }
        }
    }
    if as_json {
        let report =
            neel_search::watch::build_report(query, interval, times, &records, &providers_last);
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    }
    if all_failed {
        eprintln!(
            "{}",
            neel_search::term::err(
                "watch: every poll failed — nothing to report (no fabricated results)"
            )
        );
        std::process::exit(1);
    }
}

/// `neel-search history` — list / grep / clear the query history store.
fn cli_history(words: Vec<String>) {
    let mut limit: usize = 20;
    let mut grep: Option<String> = None;
    let mut clear = false;
    let mut i = 0;
    while i < words.len() {
        match words[i].as_str() {
            "--limit" => {
                limit = words.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(20);
                i += 2;
            }
            "--grep" => {
                grep = words.get(i + 1).cloned();
                i += 2;
            }
            "--clear" => {
                clear = true;
                i += 1;
            }
            other => {
                eprintln!("unknown history option: {other} (try --limit N, --grep PAT, --clear)");
                std::process::exit(2);
            }
        }
    }
    if clear {
        match neel_search::history::clear() {
            Ok(()) => {
                println!(
                    "history cleared ({})",
                    neel_search::history::path().display()
                );
                return;
            }
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
    }
    let recs = neel_search::history::load_at(&neel_search::history::path(), limit, grep.as_deref());
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::Value::Array(recs)).unwrap()
    );
}

fn server_mode() {
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);
    let addr = format!("127.0.0.1:{port}");
    let server = match Server::http(&addr) {
        Ok(s) => {
            neel_search::netlogs::gateway_connected(&addr);
            s
        }
        Err(e) => {
            neel_search::netlogs::gateway_port_taken(port);
            eprintln!(
                "could not bind {addr}: {e}\n\
                 Is another NeelSearchEngine already running on port {port}?\n\
                 Find it with:  pgrep -af neel-search    (stop it with: kill <pid>)\n\
                 Or stop the old one gracefully:  curl -X POST http://127.0.0.1:{port}/shutdown\n\
                 Or start this one on a free port:  PORT=<port> neel-search"
            );
            std::process::exit(1);
        }
    };

    // Discord-style gateway boot sequence — real provider probes, honest
    // latencies (NEEL_GATEWAY_PROBE=0 skips the probes; the sequence then
    // says so instead of faking "connected").
    let probes = if neel_search::gateway::probe_enabled() {
        let p = neel_search::gateway::probe_all();
        for x in p.iter().filter(|x| !x.ok) {
            neel_search::netlogs::warning(&format!(
                "provider probe failed: {} — {} (retried on first search)",
                x.name, x.detail
            ));
        }
        p
    } else {
        Vec::new()
    };
    let cache_note = if neel_search::diskcache::enabled() {
        format!(
            "memory (TTL {}s, {} entries) + disk ({} MB budget)",
            std::env::var("CACHE_TTL").unwrap_or_else(|_| "300".into()),
            std::env::var("NEEL_CACHE_MAX_ENTRIES").unwrap_or_else(|_| "512".into()),
            std::env::var("NEEL_DISK_CACHE_MB").unwrap_or_else(|_| "16".into()),
        )
    } else {
        format!(
            "memory (TTL {}s, {} entries) + disk OFF",
            std::env::var("CACHE_TTL").unwrap_or_else(|_| "300".into()),
            std::env::var("NEEL_CACHE_MAX_ENTRIES").unwrap_or_else(|_| "512".into()),
        )
    };
    let breaker_note = format!(
        "threshold {} consecutive failures, cooldown {}s",
        neel_search::breaker::threshold(),
        neel_search::breaker::cooldown_secs()
    );
    for line in neel_search::gateway::boot_lines_colored(
        env!("CARGO_PKG_VERSION"),
        &probes,
        &cache_note,
        &breaker_note,
        &addr,
        neel_search::term::color_enabled(),
    ) {
        println!("{line}");
    }
    println!(
        "   AI answers: {}",
        if neel_search::ai::is_configured() {
            "enabled".to_string()
        } else {
            "disabled (set GEMINI_API_KEY or OPENAI_API_KEY)".to_string()
        }
    );
    let cap = neel_search::search::max_page_bytes();
    let cap = if cap == usize::MAX {
        "none".to_string()
    } else {
        format!("{cap} bytes")
    };
    println!(
        "   Result limit: none (optional MAX_RESULTS) · page body cap: {} · cache TTL: {}s",
        cap,
        std::env::var("CACHE_TTL").unwrap_or_else(|_| "300".into())
    );
    println!(
        "   HTTP: timeout {}s · connect {}s · retries {} · max redirects {}",
        neel_search::search::http_timeout_secs(),
        neel_search::search::http_connect_timeout_secs(),
        neel_search::search::http_retries(),
        neel_search::search::http_max_redirects(),
    );
    println!("   Endpoints: / · /search?q= · /api/search?q=[&deep=N&limit=N] · /page?url= · /research?q=[&pages=&chars=&format=] · /suggest?q= · /stats · /health · /schema[?name=] · /rules · /shards · /shutdown · /download.md");
    println!("   Shard URLs: /{{shard_id}}/search/v1?q=... (search via that shard) · /{{shard_id}} (its last 100 searches)");

    for request in server.incoming_requests() {
        std::thread::spawn(move || handle(request));
    }
}

fn respond(request: tiny_http::Request, status: u16, content_type: &str, body: String) {
    let _ = request.respond(
        Response::from_string(body)
            .with_status_code(StatusCode(status))
            .with_header(Header::from_bytes("Content-Type", content_type).unwrap())
            .with_header(Header::from_bytes("Access-Control-Allow-Origin", "*").unwrap())
            .with_header(
                Header::from_bytes("Access-Control-Allow-Methods", "GET, OPTIONS").unwrap(),
            )
            .with_header(Header::from_bytes("Access-Control-Allow-Headers", "*").unwrap()),
    );
}

fn parse_params(qs: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in qs.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = neel_search::util::percent_decode(k);
        let value = if key == "url" {
            neel_search::util::percent_decode_keep_plus(v)
        } else {
            neel_search::util::percent_decode(v)
        };
        map.insert(key, value);
    }
    map
}

fn handle(request: tiny_http::Request) {
    stats::REQUESTS.fetch_add(1, Ordering::Relaxed);
    if request.method().as_str() == "OPTIONS" {
        let _ = request.respond(
            Response::empty(StatusCode(204))
                .with_header(Header::from_bytes("Access-Control-Allow-Origin", "*").unwrap())
                .with_header(
                    Header::from_bytes("Access-Control-Allow-Methods", "GET, OPTIONS").unwrap(),
                )
                .with_header(Header::from_bytes("Access-Control-Allow-Headers", "*").unwrap()),
        );
        return;
    }

    let url = request.url().to_string();
    let (path, query) = match url.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (url.clone(), String::new()),
    };
    let path = path.split('#').next().unwrap_or("/").to_string();
    let params = parse_params(&query);
    let q = params
        .get("q")
        .cloned()
        .unwrap_or_default()
        .trim()
        .to_string();

    match path.as_str() {
        "/" => respond(
            request,
            200,
            HTML,
            render::home_page(neel_search::ai::is_configured()),
        ),
        "/health" => respond(
            request,
            200,
            JSON,
            serde_json::json!({
                "status": "ok",
                "rule_code": neel_search::rulecode::WORKING,
                "version": env!("CARGO_PKG_VERSION"),
                "ai_enabled": neel_search::ai::is_configured()
            })
            .to_string(),
        ),
        "/shards" => {
            // JSON gateway: real shard info (name, persistent id, status,
            // search count, error count, last activity).
            respond(request, 200, JSON, shards_gateway_json().to_string());
        }
        "/shutdown" => {
            // Graceful shutdown (local server only — it binds 127.0.0.1).
            // Idempotent: once the process is exiting, repeat callers get a
            // connection refused, which close() reports honestly.
            neel_search::netlogs::emit(
                neel_search::netlogs::Level::Warn,
                "[Neel]",
                "shutdown requested — closing gateway and owned resources",
            );
            respond(
                request,
                200,
                JSON,
                serde_json::json!({
                    "rule_code": neel_search::rulecode::WORKING,
                    "status": "shutting_down",
                })
                .to_string(),
            );
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(150));
                std::process::exit(0);
            });
        }
        "/rules" => {
            let v = serde_json::json!({
                "rule_code": neel_search::rulecode::WORKING,
                "rule_codes": neel_search::rulecode::table()
                    .iter()
                    .map(|(code, meaning, http, color)| serde_json::json!({
                        "code": code,
                        "meaning": meaning,
                        "http": http,
                        "color": color,
                    }))
                    .collect::<Vec<_>>(),
            });
            respond(request, 200, JSON, v.to_string());
        }
        "/stats" => {
            respond(request, 200, JSON, stats_json().to_string());
        }
        "/schema" => {
            let name = params.get("name").cloned().unwrap_or_default();
            let v = if name.is_empty() {
                neel_search::schema::all()
            } else {
                match neel_search::schema::schema(&name) {
                    Some(s) => s,
                    None => {
                        respond(
                            request,
                            404,
                            JSON,
                            json_err_rc(
                                neel_search::rulecode::NOT_FOUND,
                                &format!(
                                    "unknown schema '{name}' — available: {}",
                                    neel_search::schema::NAMES.join(", ")
                                ),
                            ),
                        );
                        return;
                    }
                }
            };
            respond(request, 200, JSON, v.to_string());
        }
        "/suggest" => {
            if q.is_empty() {
                let (code, msg) = q_err_code(&params);
                respond(request, 400, JSON, json_err_rc(code, msg));
                return;
            }
            let suggestions = neel_search::search::suggest(neel_search::search::agent(), &q);
            let v = serde_json::json!({ "query": q, "suggestions": suggestions });
            respond(request, 200, JSON, v.to_string());
        }
        "/search" => {
            if q.is_empty() {
                respond(
                    request,
                    200,
                    HTML,
                    render::home_page(neel_search::ai::is_configured()),
                );
            } else {
                let deep = param_usize(&params, "deep").min(10);
                let (results, answer, error) = run_search(&q, deep);
                let body = render::search_page(&q, &results, answer.as_ref(), error.as_deref());
                respond(request, 200, HTML, body);
            }
        }
        "/api/search" => {
            if q.is_empty() {
                let (code, msg) = q_err_code(&params);
                respond(request, 400, JSON, json_err_rc(code, msg));
                return;
            }
            let engine = match param_usize(&params, "limit") {
                0 => NeelSearchEngine::new(),
                n => NeelSearchEngine::new().with_limit(n),
            };
            let deep = param_usize(&params, "deep").min(10);
            // NetLogs: real request + fetch events (never fabricated).
            neel_search::netlogs::request("api-client", &q);
            neel_search::netlogs::fetching(&q);
            let outcome = if deep > 0 {
                engine.ask_deep(&q, deep)
            } else {
                engine.ask(&q)
            };
            match outcome {
                Ok(resp) => {
                    let (succ, fail, empt) = provider_counts(&resp);
                    neel_search::netlogs::fetched(succ, fail, empt);
                    match serde_json::to_string(&resp) {
                        Ok(body) => respond(request, 200, JSON, body),
                        Err(e) => respond(
                            request,
                            500,
                            JSON,
                            json_err_rc(neel_search::rulecode::INTERNAL, &e.to_string()),
                        ),
                    }
                }
                Err(e) => {
                    neel_search::netlogs::alert(&format!(
                        "api search failed (rule_code 5020): {e}"
                    ));
                    respond(
                        request,
                        502,
                        JSON,
                        json_err_rc(neel_search::rulecode::PROVIDERS_FAILED, &e),
                    )
                }
            }
        }
        "/page" => {
            let target = params.get("url").cloned().unwrap_or_default();
            if target.is_empty() {
                respond(
                    request,
                    400,
                    JSON,
                    json_err_rc(
                        neel_search::rulecode::BAD_REQUEST,
                        "missing required parameter 'url'",
                    ),
                );
                return;
            }
            match NeelSearchEngine::new().page(&target) {
                Ok(page) => match serde_json::to_value(&page) {
                    Ok(v) => respond(request, 200, JSON, v.to_string()),
                    Err(e) => respond(
                        request,
                        500,
                        JSON,
                        json_err_rc(neel_search::rulecode::INTERNAL, &e.to_string()),
                    ),
                },
                Err(e) if e.starts_with("invalid URL") => respond(
                    request,
                    400,
                    JSON,
                    json_err_rc(neel_search::rulecode::BAD_REQUEST, &e),
                ),
                // The target website is GONE (DNS failure / connection
                // refused): the honest, human answer is "transferred or
                // stopped" — rule code 4004, HTTP 404 class.
                Err(e) if neel_search::search::is_target_gone_text(&e) => {
                    let friendly = neel_search::search::target_gone_message(&target);
                    respond(
                        request,
                        404,
                        JSON,
                        serde_json::json!({
                            "error": friendly,
                            "rule_code": neel_search::rulecode::TARGET_GONE,
                            "detail": e,
                        })
                        .to_string(),
                    )
                }
                Err(e) => respond(
                    request,
                    502,
                    JSON,
                    json_err_rc(neel_search::rulecode::FETCH_FAILED, &e),
                ),
            }
        }
        "/research" => {
            let topic = params.get("q").cloned().unwrap_or_default();
            if topic.trim().is_empty() {
                respond(
                    request,
                    400,
                    JSON,
                    json_err("missing required parameter 'q'"),
                );
                return;
            }
            let pages = param_usize(&params, "pages");
            let chars_raw = param_usize(&params, "chars");
            let chars = if chars_raw == 0 {
                neel_search::research::DEFAULT_CHARS
            } else {
                chars_raw
            };
            let format = if params.get("format").map(|f| f == "md").unwrap_or(false) {
                "md"
            } else {
                "json"
            };
            let opts = neel_search::research::ResearchOptions {
                pages,
                chars,
                format: format.to_string(),
            };
            if format == "md" {
                match neel_search::research::research_markdown(&topic, &opts) {
                    Ok(md) => respond(request, 200, "text/markdown; charset=utf-8", md),
                    Err(e) => respond(
                        request,
                        502,
                        JSON,
                        json_err_rc(neel_search::rulecode::PROVIDERS_FAILED, &e),
                    ),
                }
            } else {
                match neel_search::research::research_json(&topic, &opts) {
                    Ok(report) => respond(request, 200, JSON, report.to_string()),
                    Err(e) => respond(
                        request,
                        502,
                        JSON,
                        json_err_rc(neel_search::rulecode::PROVIDERS_FAILED, &e),
                    ),
                }
            }
        }
        "/download.md" => respond(
            request,
            200,
            "text/markdown; charset=utf-8",
            include_str!("../download.md").to_string(),
        ),
        // ---- Per-shard URLs (0.3.1) --------------------------------------
        //   GET /{shard_id}/search/v1?q=...  -> search VIA that shard
        //   GET /{shard_id}                  -> that shard's last 100 searches
        // Shard ids are caller-chosen names (alpha, beta, shard-7, ...);
        // reserved engine routes always win. Bounded: 100 entries per shard.
        _ => {
            let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
            let valid_shard = |id: &str| is_shard_id(id) && !RESERVED_SHARD_NAMES.contains(&id);
            match segs.as_slice() {
                [id] if valid_shard(id) => {
                    let (total, errors, last_activity, pid, entries) = shard_history(id);
                    let v = serde_json::json!({
                        "rule_code": neel_search::rulecode::WORKING,
                        "shard": id,
                        "shard_id": pid,
                        "searches_total": total,
                        "error_count": errors,
                        "last_activity": last_activity,
                        "history_last_100": entries,
                        "note": "per-shard history for this server process — the last 100 searches run through /{id}/search/v1; persistent id survives restarts",
                    });
                    respond(request, 200, JSON, v.to_string())
                }
                [id, "search", "v1"] if valid_shard(id) => {
                    if q.is_empty() {
                        let (code, msg) = q_err_code(&params);
                        respond(request, 400, JSON, json_err_rc(code, msg));
                        return;
                    }
                    // NetLogs: who asked + what for (real event).
                    neel_search::netlogs::request(id, &q);
                    neel_search::netlogs::fetching(&q);
                    let engine = NeelSearchEngine::new();
                    match engine.ask(&q) {
                        Ok(resp) => {
                            let (succ, fail, empt) = provider_counts(&resp);
                            neel_search::netlogs::fetched(succ, fail, empt);
                            let hit = ShardHit {
                                ts: now_secs(),
                                query: q.clone(),
                                count: resp.count,
                                rule_code: neel_search::rulecode::WORKING,
                                ok: true,
                            };
                            shard_record(id, &hit);
                            eprintln!(
                                "{}",
                                neel_search::term::ok(&format!(
                                    "[Neel] Shard ID: {id} — \"{}\" ({} results, rule_code 1299)",
                                    q, resp.count
                                ))
                            );
                            // Stamp the shard identity onto the response.
                            let mut v = match serde_json::to_value(&resp) {
                                Ok(v) => v,
                                Err(e) => {
                                    respond(
                                        request,
                                        500,
                                        JSON,
                                        json_err_rc(
                                            neel_search::rulecode::INTERNAL,
                                            &e.to_string(),
                                        ),
                                    );
                                    return;
                                }
                            };
                            if let Some(map) = v.as_object_mut() {
                                map.insert("shard".to_string(), serde_json::json!(id));
                            }
                            respond(request, 200, JSON, v.to_string())
                        }
                        Err(e) => {
                            shard_record(
                                id,
                                &ShardHit {
                                    ts: now_secs(),
                                    query: q.clone(),
                                    count: 0,
                                    rule_code: neel_search::rulecode::PROVIDERS_FAILED,
                                    ok: false,
                                },
                            );
                            neel_search::netlogs::alert(&format!(
                                "shard {id} search failed (rule_code 5020): {e}"
                            ));
                            eprintln!(
                                "{}",
                                neel_search::term::err(&format!(
                                    "[Neel] Shard ID: {id} — \"{}\" FAILED (rule_code 5020): {e}",
                                    q
                                ))
                            );
                            respond(
                                request,
                                502,
                                JSON,
                                json_err_rc(neel_search::rulecode::PROVIDERS_FAILED, &e),
                            )
                        }
                    }
                }
                _ => respond(request, 404, HTML, render::not_found()),
            }
        }
    }
}

// ---- Per-shard state (bounded, in-process) --------------------------------

/// One recorded search through a shard (ring-buffer entry).
#[derive(Clone, serde::Serialize)]
struct ShardHit {
    ts: u64,
    query: String,
    count: usize,
    rule_code: u32,
    ok: bool,
}

#[derive(Default)]
struct ShardState {
    ring: VecDeque<ShardHit>,
    total: u64,
    errors: u64,
    last_activity: u64,
    /// Persistent id (neel-xxxxx-xxxxx-xxxxxx-xx), assigned on first use
    /// and stored in the shared shard_ids.json (preserved across restarts).
    persistent_id: String,
}

static SHARDS: OnceLock<Mutex<HashMap<String, ShardState>>> = OnceLock::new();

fn shards() -> &'static Mutex<HashMap<String, ShardState>> {
    SHARDS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Shard ids: 1-32 chars of [A-Za-z0-9_-] (paths like /alpha, /shard-7).
fn is_shard_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Engine routes that always win over shard paths.
const RESERVED_SHARD_NAMES: [&str; 11] = [
    "search",
    "api",
    "page",
    "research",
    "suggest",
    "health",
    "stats",
    "schema",
    "rules",
    "download.md",
    "shards",
];

/// Persistent-id store for server-side shard routes (shared file with
/// MultiShard; best-effort — a broken store degrades to fresh ids).
static SHARD_ID_STORE: OnceLock<Mutex<HashMap<String, neel_search::shardid::ShardIdRecord>>> =
    OnceLock::new();

fn shard_id_store() -> &'static Mutex<HashMap<String, neel_search::shardid::ShardIdRecord>> {
    SHARD_ID_STORE.get_or_init(|| {
        let path = neel_search::shardid::store_path();
        Mutex::new(neel_search::shardid::load(&path))
    })
}

/// Get (assigning on first use, with FRESH entropy so ids never collide)
/// the persistent id for a shard name, and persist the store (best-effort).
fn persistent_shard_id(name: &str) -> String {
    let mut guard = shard_id_store().lock().unwrap_or_else(|e| e.into_inner());
    let id = neel_search::shardid::get_or_assign_fresh(&mut guard, name, now_secs());
    let path = neel_search::shardid::store_path();
    let _ = neel_search::shardid::save(&path, &guard); // best-effort
    id
}

/// Record one search in a shard's ring (capped at 100) + cumulative totals.
fn shard_record(id: &str, hit: &ShardHit) {
    let mut map = shards().lock().unwrap_or_else(|e| e.into_inner());
    let needs_id = !map
        .get(id)
        .map(|st| !st.persistent_id.is_empty())
        .unwrap_or(false);
    if needs_id {
        // Drop the shards lock before touching the id store (no nested locks).
        drop(map);
        let pid = persistent_shard_id(id);
        neel_search::netlogs::shard_id(&format!("{id} — {pid}"));
        map = shards().lock().unwrap_or_else(|e| e.into_inner());
        map.entry(id.to_string()).or_default().persistent_id = pid;
    }
    let st = map.entry(id.to_string()).or_default();
    st.total += 1;
    st.last_activity = hit.ts;
    if !hit.ok {
        st.errors += 1;
    }
    st.ring.push_back(hit.clone());
    while st.ring.len() > 100 {
        st.ring.pop_front();
    }
    // Mirror usage into the persistent store (best-effort).
    drop(map);
    let mut guard = shard_id_store().lock().unwrap_or_else(|e| e.into_inner());
    neel_search::shardid::record_use(&mut guard, id, !hit.ok, now_secs());
    let _ = neel_search::shardid::save(&neel_search::shardid::store_path(), &guard);
}

/// (cumulative total, errors, last activity, persistent id, last-100
/// entries newest-first) for a shard.
fn shard_history(id: &str) -> (u64, u64, u64, String, Vec<serde_json::Value>) {
    let map = shards().lock().unwrap_or_else(|e| e.into_inner());
    match map.get(id) {
        None => {
            drop(map);
            (0, 0, 0, persistent_shard_id(id), Vec::new())
        }
        Some(st) => {
            let entries = st
                .ring
                .iter()
                .rev()
                .map(|h| {
                    serde_json::json!({
                        "ts": h.ts,
                        "query": h.query,
                        "count": h.count,
                        "rule_code": h.rule_code,
                        "ok": h.ok,
                    })
                })
                .collect();
            (
                st.total,
                st.errors,
                st.last_activity,
                st.persistent_id.clone(),
                entries,
            )
        }
    }
}

/// The /shards gateway payload: real shard info (name, persistent id,
/// status, search count, error count, last activity).
fn shards_gateway_json() -> serde_json::Value {
    let now = now_secs();
    let map = shards().lock().unwrap_or_else(|e| e.into_inner());
    let mut list: Vec<serde_json::Value> = Vec::new();
    for (name, st) in map.iter() {
        let idle = now.saturating_sub(st.last_activity) >= 60;
        list.push(serde_json::json!({
            "name": name,
            "shard_id": st.persistent_id,
            "status": if idle { "idle" } else { "active" },
            "search_count": st.total,
            "error_count": st.errors,
            "last_activity": st.last_activity,
        }));
    }
    // Stable, readable order.
    list.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or("")
            .cmp(b["name"].as_str().unwrap_or(""))
    });
    serde_json::json!({
        "rule_code": neel_search::rulecode::WORKING,
        "shards": list,
        "note": "server-side shard routes (/{id}/search/v1 + /{id}); persistent ids live in shard_ids.json and survive restarts",
    })
}

fn param_usize(params: &HashMap<String, String>, key: &str) -> usize {
    params
        .get(key)
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(0)
}

fn json_err(msg: &str) -> String {
    serde_json::json!({ "error": msg }).to_string()
}

/// Error envelope WITH its rule code (NEELRC) — see rulecode.md.
fn json_err_rc(code: u32, msg: &str) -> String {
    serde_json::json!({ "error": msg, "rule_code": code }).to_string()
}

/// Returns (results, optional AI answer + provider label, optional error).
fn run_search(
    q: &str,
    deep: usize,
) -> (Vec<SearchResult>, Option<(String, String)>, Option<String>) {
    let engine = NeelSearchEngine::new();
    let res = if deep > 0 {
        engine.ask_deep(q, deep)
    } else {
        engine.ask(q)
    };
    match res {
        Ok(resp) => (
            resp.results,
            resp.answer.map(|a| (a.text, a.provider)),
            None,
        ),
        Err(e) => (Vec::new(), None, Some(e)),
    }
}
