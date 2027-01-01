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
    let (code, _, _) = s.get("/definitely-not-a-route");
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
