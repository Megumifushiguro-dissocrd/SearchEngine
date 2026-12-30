mod render;

use neel_search::{NeelSearchEngine, SearchResult};
use std::collections::HashMap;
use tiny_http::{Header, Response, Server, StatusCode};

const HTML: &str = "text/html; charset=utf-8";
const JSON: &str = "application/json; charset=utf-8";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        cli_mode(args);
        return;
    }
    server_mode();
}

/// CLI mode — the entry point designed for LLM agents. See RULES.md.
///
///   neel-search search <query...>   → JSON results (+ answer if key set)
///   neel-search page <url>          → JSON full readable text of a page
fn cli_mode(args: Vec<String>) {
    let engine = NeelSearchEngine::new();
    let mut words = args;
    let mode = words
        .first()
        .map(String::as_str)
        .unwrap_or("search")
        .to_string();

    match mode.as_str() {
        "search" | "bot" => {
            words.remove(0);
            let query = words.join(" ").trim().to_string();
            if query.is_empty() {
                eprintln!("usage: neel-search search <query...>");
                std::process::exit(2);
            }
            match engine.ask(&query) {
                Ok(resp) => println!("{}", serde_json::to_string_pretty(&resp).unwrap()),
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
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
        _ => {
            // Bare query without a subcommand: treat everything as the query.
            let query = words.join(" ").trim().to_string();
            match engine.ask(&query) {
                Ok(resp) => println!("{}", serde_json::to_string_pretty(&resp).unwrap()),
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
        }
    }
}

fn server_mode() {
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);
    let addr = format!("127.0.0.1:{port}");
    let server = Server::http(&addr).unwrap_or_else(|e| panic!("could not bind {addr}: {e}"));

    println!("⚡ NeelSearchEngine listening on http://{addr}");
    println!(
        "   AI answers: {}",
        if neel_search::ai::is_configured() {
            "enabled".to_string()
        } else {
            "disabled (set GEMINI_API_KEY or OPENAI_API_KEY)".to_string()
        }
    );
    println!("   Fetch limits: none (unlimited)");
    println!("   CLI: neel-search search \"query\"  |  neel-search page <url>");

    for request in server.incoming_requests() {
        std::thread::spawn(move || handle(request));
    }
}

fn respond(request: tiny_http::Request, status: u16, content_type: &str, body: String) {
    let _ = request.respond(
        Response::from_string(body)
            .with_status_code(StatusCode(status))
            .with_header(Header::from_bytes("Content-Type", content_type).unwrap()),
    );
}

fn parse_params(qs: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in qs.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(neel_search::util::percent_decode(k), neel_search::util::percent_decode(v));
    }
    map
}

fn handle(request: tiny_http::Request) {
    let url = request.url().to_string();
    let (path, query) = match url.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (url.clone(), String::new()),
    };
    let path = path.split('#').next().unwrap_or("/").to_string();
    let params = parse_params(&query);
    let q = params.get("q").cloned().unwrap_or_default().trim().to_string();

    match path.as_str() {
        "/" => respond(request, 200, HTML, render::home_page(neel_search::ai::is_configured())),
        "/search" => {
            if q.is_empty() {
                respond(request, 200, HTML, render::home_page(neel_search::ai::is_configured()));
            } else {
                let (results, answer, error) = run_search(&q);
                let body = render::search_page(&q, &results, answer.as_ref(), error.as_deref());
                respond(request, 200, HTML, body);
            }
        }
        "/api/search" => {
            if q.is_empty() {
                let err = serde_json::json!({ "error": "missing required parameter 'q'" });
                respond(request, 400, JSON, err.to_string());
                return;
            }
            let (results, answer, error) = run_search(&q);
            let mut obj = serde_json::Map::new();
            obj.insert("query".into(), serde_json::json!(q));
            obj.insert("count".into(), serde_json::json!(results.len()));
            obj.insert(
                "results".into(),
                serde_json::to_value(&results).unwrap_or_default(),
            );
            obj.insert(
                "answer".into(),
                answer
                    .as_ref()
                    .map(|(text, provider)| {
                        serde_json::json!({ "text": text, "provider": provider })
                    })
                    .unwrap_or(serde_json::Value::Null),
            );
            if let Some(e) = &error {
                obj.insert("error".into(), serde_json::json!(e));
            }
            respond(request, 200, JSON, serde_json::Value::Object(obj).to_string());
        }
        "/page" => {
            let target = params.get("url").cloned().unwrap_or_default();
            if target.is_empty() {
                let err = serde_json::json!({ "error": "missing required parameter 'url'" });
                respond(request, 400, JSON, err.to_string());
                return;
            }
            match NeelSearchEngine::new().page(&target) {
                Ok(page) => match serde_json::to_value(&page) {
                    Ok(v) => respond(request, 200, JSON, v.to_string()),
                    Err(e) => respond(request, 500, JSON, json_err(&e.to_string())),
                },
                Err(e) => respond(request, 502, JSON, json_err(&e)),
            }
        }
        _ => respond(request, 404, HTML, render::not_found()),
    }
}

fn json_err(msg: &str) -> String {
    serde_json::json!({ "error": msg }).to_string()
}

/// Returns (results, optional AI answer + provider label, optional error).
fn run_search(q: &str) -> (Vec<SearchResult>, Option<(String, String)>, Option<String>) {
    match NeelSearchEngine::new().ask(q) {
        Ok(resp) => (resp.results, resp.answer.map(|a| (a.text, a.provider)), None),
        Err(e) => (Vec::new(), None, Some(e)),
    }
}