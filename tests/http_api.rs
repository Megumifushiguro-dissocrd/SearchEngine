//! End-to-end HTTP API tests: spawn the REAL server binary on a random
//! 127.0.0.1 port and exercise every no-network route (/health, /schema,
//! /stats, /download.md, /, error paths, CORS preflight).
//!
//! Provider-hitting routes (/api/search etc.) are deliberately NOT tested
//! here — they need the internet and belong to the manual/live battery.
//! Everything tested here is deterministic and CI-safe.

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Owns a spawned server child; kills it on drop so no orphans survive.
struct Server {
    child: Child,
    base: String,
}

/// Globally unique per start() call, even across parallel test threads —
/// two tests must never compute the same candidate port.
static NEXT_PORT_SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl Server {
    fn start() -> Server {
        let pid = std::process::id();
        for attempt in 0..8 {
            let n = NEXT_PORT_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let port = 21000 + ((pid as u32 * 617 + n * 131 + attempt * 7) % 40000) as u16;
            let mut child = Command::new(env!("CARGO_BIN_EXE_neel-search"))
                .env("PORT", port.to_string())
                // Isolate the persistent shard-id store per test server so
                // e2e runs never touch (or race on) the user's real store.
                .env(
                    "NEEL_SHARD_IDS_PATH",
                    format!("/tmp/neel-shardids-{}-{}.json", std::process::id(), n),
                )
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("failed to spawn neel-search");
            let base = format!("http://127.0.0.1:{port}");
            if wait_healthy(&base, &mut child) {
                return Server { child, base };
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        panic!("could not start the neel-search server on any candidate port");
    }

    fn get(&self, path: &str) -> (u16, String, Option<String>) {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(15))
            .build();
        match agent.get(&format!("{}{path}", self.base)).call() {
            Ok(resp) => {
                let code = resp.status();
                let body = resp.into_string().unwrap_or_default();
                (code, body, None)
            }
            Err(ureq::Error::Status(code, resp)) => {
                (code, resp.into_string().unwrap_or_default(), None)
            }
            Err(e) => panic!("GET {path} failed: {e}"),
        }
    }

    fn request(&self, method: &str, path: &str) -> (u16, String, Option<String>) {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(15))
            .build();
        match agent
            .request(method, &format!("{}{path}", self.base))
            .call()
        {
            Ok(resp) => {
                let code = resp.status();
                let cors = resp
                    .header("Access-Control-Allow-Origin")
                    .map(str::to_string);
                (code, resp.into_string().unwrap_or_default(), cors)
            }
            Err(ureq::Error::Status(code, resp)) => {
                (code, resp.into_string().unwrap_or_default(), None)
            }
            Err(e) => panic!("{method} {path} failed: {e}"),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Poll /health until the server answers. If the child dies while we poll
/// (e.g. the port was taken), fail fast instead of "succeeding" against
/// somebody else's server.
fn wait_healthy(base: &str, child: &mut Child) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(2))
        .build();
    while Instant::now() < deadline {
        if child.try_wait().ok().flatten().is_some() {
            return false; // died at boot — almost certainly a port conflict
        }
        if let Ok(resp) = agent.get(&format!("{base}/health")).call() {
            if resp.status() == 200 {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

#[test]
fn health_reports_version_and_ai_flag() {
    let s = Server::start();
    let (code, body, _) = s.get("/health");
    assert_eq!(code, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["status"], serde_json::json!("ok"));
    assert_eq!(v["version"], serde_json::json!(env!("CARGO_PKG_VERSION")));
    assert!(v["ai_enabled"].is_boolean());
}

#[test]
fn schema_endpoint_serves_all_and_one() {
    let s = Server::start();
    let (code, body, _) = s.get("/schema");
    assert_eq!(code, 200);
    let all: serde_json::Value = serde_json::from_str(&body).unwrap();
    for name in neel_search::schema::NAMES {
        assert!(all[name].is_object(), "missing schema {name}");
    }

    let (code, body, _) = s.get("/schema?name=page");
    assert_eq!(code, 200);
    let one: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(one["type"], serde_json::json!("object"));
    assert!(one["required"].is_array());
}

#[test]
fn schema_unknown_name_is_honest_404() {
    let s = Server::start();
    let (code, body, _) = s.get("/schema?name=definitely-not-a-schema");
    assert_eq!(code, 404);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(v["error"].as_str().unwrap().contains("unknown schema"));
}

#[test]
fn stats_exposes_counters_providers_and_breakers() {
    let s = Server::start();
    let (code, body, _) = s.get("/stats");
    assert_eq!(code, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    for key in [
        "requests",
        "searches",
        "cache_hits",
        "disk_hits",
        "flight_coalesced",
        "uptime_seconds",
        "version",
    ] {
        assert!(v[key].is_number() || key == "version", "missing {key}");
    }
    let providers = v["providers"].as_object().unwrap();
    assert_eq!(providers.len(), 3, "one entry per provider");
    let breakers = v["breakers"].as_object().unwrap();
    assert_eq!(breakers.len(), 3);
    for b in breakers.values() {
        assert_eq!(b["state"], serde_json::json!("closed"));
    }
}

#[test]
fn download_md_serves_the_ai_guide() {
    let s = Server::start();
    let (code, body, _) = s.get("/download.md");
    assert_eq!(code, 200);
    assert!(body.contains("NeelSearchEngine"), "guide body looks wrong");
}

#[test]
fn home_page_is_html() {
    let s = Server::start();
    let (code, body, _) = s.get("/");
    assert_eq!(code, 200);
    assert!(body.to_lowercase().contains("<html"), "not an HTML page");
}

#[test]
fn missing_query_is_a_400_with_honest_error() {
    let s = Server::start();
    let (code, body, _) = s.get("/api/search");
    assert_eq!(code, 400);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(v["error"].as_str().unwrap().contains("q"));
}

#[test]
fn unknown_route_is_404() {
    let s = Server::start();
    // Multi-segment unknown paths 404. NOTE: a SINGLE segment like
    // /something-is-a-valid-shard-id-and-serves-that-shard's-history
    // (possibly empty) — that's the per-shard URL contract, not a 404.
    let (code, _, _) = s.get("/a/b");
    assert_eq!(code, 404);
    let (code, _, _) = s.get("/definitely/not/a/route/at/all");
    assert_eq!(code, 404);
}

#[test]
fn cors_preflight_is_open() {
    let s = Server::start();
    let (code, _, cors) = s.request("OPTIONS", "/api/search");
    assert_eq!(code, 204);
    assert_eq!(cors.as_deref(), Some("*"));
}

#[test]
fn shard_history_endpoint_is_1299_and_honestly_empty() {
    let s = Server::start();
    let (code, body, _) = s.get("/neeltest-alpha");
    assert_eq!(code, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["rule_code"], serde_json::json!(1299));
    assert_eq!(v["shard"], serde_json::json!("neeltest-alpha"));
    assert_eq!(v["searches_total"], serde_json::json!(0));
    assert_eq!(v["history_last_100"].as_array().unwrap().len(), 0);
    // Persistent id: assigned on first sight, spec format, isolated store.
    let pid = v["shard_id"].as_str().unwrap_or("");
    assert!(pid.starts_with("neel-"), "persistent id format: {pid}");
    assert_eq!(pid.split('-').count(), 4, "{pid}");
}

#[test]
fn shards_gateway_lists_real_shard_info() {
    let s = Server::start();
    // Fresh server: no shard searches yet -> honestly empty list.
    let (code, body, _) = s.get("/shards");
    assert_eq!(code, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["rule_code"], serde_json::json!(1299));
    assert!(v["shards"].as_array().unwrap().is_empty());
}

#[test]
fn shutdown_endpoint_responds_then_process_exits() {
    let mut s = Server::start();
    let (code, body, _) = s.get("/shutdown");
    assert_eq!(code, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["status"], serde_json::json!("shutting_down"));
    assert_eq!(v["rule_code"], serde_json::json!(1299));
    // The process must exit on its own shortly after responding.
    let mut exited = false;
    for _ in 0..60 {
        if s.child.try_wait().ok().flatten().is_some() {
            exited = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(exited, "server must exit after /shutdown (graceful)");
}

#[test]
fn reserved_routes_still_win_over_shard_paths() {
    let s = Server::start();
    // /stats must NOT be treated as a shard id named "stats".
    let (code, body, _) = s.get("/stats");
    assert_eq!(code, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(
        v.get("shard").is_none(),
        "stats must not become a shard response"
    );
    assert!(v["rule_code"].is_number());
}

#[test]
fn shard_search_missing_q_is_4000_and_empty_q_is_4001() {
    let s = Server::start();
    // No q parameter AT ALL -> 4000 (missing parameter).
    let (code, body, _) = s.get("/neeltest-beta/search/v1");
    assert_eq!(code, 400);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["rule_code"], serde_json::json!(4000));
    // q present but empty -> 4001 (empty query).
    let (code, body, _) = s.get("/neeltest-beta/search/v1?q=%20");
    assert_eq!(code, 400);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["rule_code"], serde_json::json!(4001));
}

#[test]
fn invalid_shard_ids_and_unknown_subpaths_are_404() {
    let s = Server::start();
    assert_eq!(s.get("/bad!id").0, 404, "invalid chars in shard id");
    assert_eq!(s.get("/bad!id/search/v1").0, 404);
    assert_eq!(s.get("/neeltest-gamma/other").0, 404, "unknown subpath");
    assert_eq!(s.get("/a/b/c/d/e").0, 404, "too many segments");
}

#[test]
fn two_servers_on_distinct_ports_do_not_interfere() {
    // Guards the friendly-bind-error path indirectly: a second server
    // instance must coexist when given its own port (the common dev case).
    let a = Server::start();
    let b = Server::start();
    assert_ne!(a.base, b.base);
    let (ca, _, _) = a.get("/health");
    let (cb, _, _) = b.get("/health");
    assert_eq!((ca, cb), (200, 200));
    // Both die cleanly with their guards — no orphans, no port fights.
}
