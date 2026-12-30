mod render;

use ai_search::{SearchBot, SearchResult};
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

/// CLI mode: `ai-search search "query"` prints JSON to stdout.
/// This is the entry point designed for LLM agents — see RULES.md.
fn cli_mode(args: Vec<String>) {
    let mut words = args;
    if matches!(words.first().map(String::as_str), Some("search") | Some("bot")) {
        words.remove(0);
    }
    let query = words.join(" ").trim().to_string();
    if query.is_empty() {
        eprintln!("usage: ai-search search <query...>");
        std::process::exit(2);
    }
    match SearchBot::new().ask(&query) {
        Ok(resp) => println!("{}", serde_json::to_string_pretty(&resp).unwrap()),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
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

    println!("✨ AI Search listening on http://{addr}");
    println!(
        "   AI answers: {}",
        if ai_search::ai::is_configured() {
            "enabled".to_string()
        } else {
            "disabled (set GEMINI_API_KEY or OPENAI_API_KEY)".to_string()
        }
    );
    println!("   CLI mode: ai-search search \"your query\" (JSON output for LLM agents)");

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
        map.insert(ai_search::util::percent_decode(k), ai_search::util::percent_decode(v));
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
        "/" => respond(request, 200, HTML, render::home_page(ai_search::ai::is_configured())),
        "/search" => {
            if q.is_empty() {
                respond(request, 200, HTML, render::home_page(ai_search::ai::is_configured()));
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
        _ => respond(request, 404, HTML, render::not_found()),
    }
}

/// Returns (results, optional AI answer + provider label, optional error).
fn run_search(q: &str) -> (Vec<SearchResult>, Option<(String, String)>, Option<String>) {
    match SearchBot::new().ask(q) {
        Ok(resp) => (resp.results, resp.answer.map(|a| (a.text, a.provider)), None),
        Err(e) => (Vec::new(), None, Some(e)),
    }
}