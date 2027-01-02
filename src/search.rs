//! The scraper engine of NeelSearchEngine.
//!
//! Providers queried in parallel:
//!   - DuckDuckGo **Lite** (primary, phone-friendly plain HTML)
//!   - Bing RSS
//!   - Wikipedia search API (enrichment)
//!
//! Results are merged and deduplicated, with a per-provider status report.
//! Upstream providers may rate-limit or block requests at any time; the
//! engine reports that honestly per provider and never invents results.
//!
//! Plus: DuckDuckGo instant answers, suggestions, and a full page fetcher.

use crate::util::{clean_ws, percent_decode, percent_encode};
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;

pub const USER_AGENT: &str = "NeoSearchEngine1.0/MozillaAndroind+11.9";

const LITE_URL: &str = "https://lite.duckduckgo.com/lite/";
const BING_URL: &str = "https://www.bing.com/search";
const WIKI_URL: &str = "https://en.wikipedia.org/w/api.php";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub engine: String,
}

#[derive(Clone, Serialize)]
pub struct PageContent {
    /// Rule code (NEELRC): 1299 = working.
    pub rule_code: u32,
    pub url: String,
    pub title: String,
    pub text: String,
    /// True when the page body exceeded the memory-safety byte cap.
    pub truncated: bool,
}

/// Per-provider outcome reported in every search response.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ProviderStatus {
    /// "ok" (returned results), "empty" (no results), or "error".
    pub status: String,
    /// Unique results contributed to the merged list (after dedupe).
    pub count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Merged search outcome: results plus the per-provider report.
#[derive(Clone)]
pub struct WebSearchOutcome {
    pub results: Vec<SearchResult>,
    pub providers: BTreeMap<String, ProviderStatus>,
}

/// Parse a positive-integer env var; missing/invalid/zero falls back to `default`.
fn parse_secs_env(raw: Option<String>, default: u64) -> u64 {
    raw.and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(default)
}

/// Parse a count env var clamped into `0..=max`; missing/invalid/out-of-range
/// falls back to `default`.
fn parse_count_env(raw: Option<String>, default: u32, max: u32) -> u32 {
    match raw.and_then(|v| v.trim().parse::<u32>().ok()) {
        Some(n) if n <= max => n,
        _ => default,
    }
}

/// Overall per-request HTTP timeout in seconds (HTTP_TIMEOUT, default 25).
pub fn http_timeout_secs() -> u64 {
    parse_secs_env(std::env::var("HTTP_TIMEOUT").ok(), 25)
}

/// TCP/TLS connect timeout in seconds (HTTP_CONNECT_TIMEOUT, default 10).
/// Always capped by the overall request timeout in `agent()`.
pub fn http_connect_timeout_secs() -> u64 {
    parse_secs_env(std::env::var("HTTP_CONNECT_TIMEOUT").ok(), 10)
}

/// Retries per request after the first attempt (HTTP_RETRIES, default 2,
/// clamped 0..=8). Only transient failures are retried (see `is_retryable`);
/// waits use exponential backoff (see `backoff_ms`).
pub fn http_retries() -> u32 {
    parse_count_env(std::env::var("HTTP_RETRIES").ok(), 2, 8)
}

/// Redirect chain limit per request (HTTP_MAX_REDIRECTS, default 5, clamped
/// 0..=20). `0` returns the 3xx response instead of following it.
pub fn http_max_redirects() -> u32 {
    parse_count_env(std::env::var("HTTP_MAX_REDIRECTS").ok(), 5, 20)
}

/// Byte cap for downloaded bodies (memory safety on phones).
/// Override with MAX_PAGE_BYTES; `0` means no cap.
pub fn max_page_bytes() -> usize {
    match std::env::var("MAX_PAGE_BYTES")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
    {
        Some(0) => usize::MAX,
        Some(n) => n,
        None => 5 * 1024 * 1024,
    }
}

/// Shared HTTP agent: one connection pool for the whole process.
///
/// Timeouts and the redirect limit come from the environment (see
/// `http_timeout_secs` and friends). TLS verification is always on (ureq +
/// rustls with bundled webpki-roots). The engine never downgrades an
/// https:// request to http:// on its own initiative; server-issued
/// redirects are followed up to HTTP_MAX_REDIRECTS and the final URL is
/// reported in `PageContent.url`, so redirects are never silent.
pub fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let timeout = Duration::from_secs(http_timeout_secs());
        let connect = Duration::from_secs(http_connect_timeout_secs()).min(timeout);
        ureq::AgentBuilder::new()
            .timeout(timeout)
            .timeout_connect(connect)
            .redirects(http_max_redirects())
            .user_agent(USER_AGENT)
            .build()
    })
}

/// Exponential backoff constants: retry waits grow 250ms, 500ms, 1s, 2s and
/// cap at 4s.
const BACKOFF_BASE_MS: u64 = 250;
const BACKOFF_CAP_MS: u64 = 4_000;

/// Wait before retry number `attempt` (0-based): exponential from `base_ms`,
/// capped at 4s. Production uses BACKOFF_BASE_MS; tests use 1ms to stay fast
/// and deterministic.
fn backoff_ms_cfg(attempt: u32, base_ms: u64) -> u64 {
    base_ms
        .saturating_mul(1u64 << attempt.min(20))
        .min(BACKOFF_CAP_MS)
}

/// Retry only transient failures: transport errors (except permanently
/// malformed requests and redirect loops) plus rate-limit/server statuses
/// 429/500/502/503/504. Never retry other 4xx (403/404/...), non-transient
/// 5xx such as 501/505, or captcha/block pages (those are 200s or 4xx).
fn is_retryable(err: &ureq::Error) -> bool {
    match err {
        ureq::Error::Status(code, _) => matches!(code, 429 | 500 | 502 | 503 | 504),
        ureq::Error::Transport(t) => !matches!(
            t.kind(),
            ureq::ErrorKind::TooManyRedirects
                | ureq::ErrorKind::InvalidUrl
                | ureq::ErrorKind::UnknownScheme
        ),
    }
}

/// Build a clear, honest error message: what was fetched, how many attempts
/// were made, which phase failed and why. Never claims success; always keeps
/// ureq's underlying message for debugging.
fn describe_error(url: &str, attempts: u32, err: &ureq::Error) -> String {
    let tries = if attempts > 1 {
        format!(" after {attempts} attempts")
    } else {
        String::new()
    };
    match err {
        ureq::Error::Status(code, _) => {
            let hint = match code {
                429 => " (rate limited — the server asked to slow down)",
                502 | 503 | 504 => " (upstream/server error — often temporary)",
                _ => "",
            };
            format!("server returned HTTP {code}{hint} for {url}{tries}")
        }
        ureq::Error::Transport(t) => {
            let full = err.to_string().to_ascii_lowercase();
            let phase = match t.kind() {
                ureq::ErrorKind::Dns => {
                    "DNS lookup failed — the hostname does not exist or the resolver is unreachable"
                        .to_string()
                }
                ureq::ErrorKind::ConnectionFailed => {
                    if full.contains("timed out") || full.contains("timeout") {
                        "TCP connect timed out — the server did not answer the connection attempt; it is likely down, overloaded, or filtering this network".to_string()
                    } else if full.contains("refused") {
                        "connection refused — nothing is listening on that address/port".to_string()
                    } else if full.contains("unreachable") {
                        "host or network unreachable — no route to the server from this machine"
                            .to_string()
                    } else {
                        "connection to the server failed".to_string()
                    }
                }
                ureq::ErrorKind::TooManyRedirects => {
                    let at = t.url().map(|u| u.as_str()).unwrap_or(url);
                    format!("redirect chain exceeded the limit (HTTP_MAX_REDIRECTS) at {at}")
                }
                ureq::ErrorKind::Io => "network error while talking to the server".to_string(),
                ureq::ErrorKind::InvalidUrl => "the URL is not a valid http(s) URL".to_string(),
                ureq::ErrorKind::UnknownScheme => "only http(s) URLs are supported".to_string(),
                other => format!("{other:?}"),
            };
            format!("fetch failed for {url}{tries}: {phase}. Underlying error: {err}")
        }
    }
}

/// GET with bounded retries and exponential backoff; the retry count comes
/// from HTTP_RETRIES (see `http_retries`).
fn get_with_retry(agent: &ureq::Agent, url: &str) -> Result<ureq::Response, String> {
    get_with_retry_cfg(agent, url, http_retries(), BACKOFF_BASE_MS)
}

/// Retryable core of `get_with_retry` with an explicit retry count and
/// backoff base (tests use a 1ms base to stay fast and deterministic).
fn get_with_retry_cfg(
    agent: &ureq::Agent,
    url: &str,
    retries: u32,
    backoff_base_ms: u64,
) -> Result<ureq::Response, String> {
    let mut attempts: u32 = 0;
    loop {
        attempts += 1;
        match agent.get(url).call() {
            Ok(resp) => return Ok(resp),
            Err(e) if is_retryable(&e) && attempts <= retries => {
                std::thread::sleep(Duration::from_millis(backoff_ms_cfg(
                    attempts - 1,
                    backoff_base_ms,
                )));
            }
            Err(e) => return Err(describe_error(url, attempts, &e)),
        }
    }
}

/// Read a response body with lossy UTF-8 decoding and a byte cap.
/// Returns (body, truncated).
fn read_body(resp: ureq::Response, max_bytes: usize) -> Result<(String, bool), String> {
    let limit = max_bytes.saturating_add(1);
    let mut buf = Vec::new();
    resp.into_reader()
        .take(limit.min(u64::MAX as usize) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    let truncated = buf.len() > max_bytes;
    if truncated {
        buf.truncate(max_bytes);
    }
    Ok((String::from_utf8_lossy(&buf).into_owned(), truncated))
}

fn fetch(agent: &ureq::Agent, url: &str) -> Result<String, String> {
    let resp = get_with_retry(agent, url)?;
    let (body, _) = read_body(resp, max_page_bytes())?;
    Ok(body)
}

/// Single-flight table: identical CONCURRENT queries share one provider
/// run (duplicates wait for the shared result instead of re-hitting the
/// providers — fewer redundant calls, fewer rate limits).
static SEARCH_FLIGHT: OnceLock<crate::singleflight::SingleFlight<WebSearchOutcome>> =
    OnceLock::new();

/// Search the web across all providers, returning results plus a
/// per-provider status report. Fails only when no provider yields results.
pub fn web_search_detailed(query: &str) -> Result<WebSearchOutcome, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("empty query".to_string());
    }
    SEARCH_FLIGHT
        .get_or_init(crate::singleflight::SingleFlight::new)
        .run(&query.to_lowercase(), || run_providers(query))
}

/// The actual provider fan-out (kept separate so single-flight can wrap it).
fn run_providers(query: &str) -> Result<WebSearchOutcome, String> {
    let encoded = percent_encode(query);

    let lite_q = encoded.clone();
    let lite = std::thread::spawn(move || {
        provider_call("duckduckgo-lite", || {
            let url = format!("{LITE_URL}?q={lite_q}");
            let html = fetch(agent(), &url)?;
            let parsed = parse_ddg_lite(&html);
            if parsed.is_empty() && is_ddg_challenge(&html) {
                Err("DuckDuckGo returned an anti-bot challenge page".to_string())
            } else {
                Ok(parsed)
            }
        })
    });

    let bing_q = encoded;
    let bing = std::thread::spawn(move || {
        provider_call("bing-rss", || {
            let url = format!("{BING_URL}?q={bing_q}&format=rss");
            let xml = fetch(agent(), &url)?;
            Ok(parse_bing_rss(&xml))
        })
    });

    let wiki_q = query.to_string();
    let wiki = std::thread::spawn(move || {
        provider_call("wikipedia", || wikipedia_results(agent(), &wiki_q))
    });

    let handles: [(
        &'static str,
        std::thread::JoinHandle<Result<Vec<SearchResult>, String>>,
    ); 3] = [
        ("duckduckgo-lite", lite),
        ("bing-rss", bing),
        ("wikipedia", wiki),
    ];

    let mut raw: Vec<(&'static str, Result<Vec<SearchResult>, String>)> = Vec::with_capacity(3);
    for (name, handle) in handles {
        match handle.join() {
            Ok(res) => raw.push((name, res)),
            Err(_) => raw.push((name, Err("provider thread panicked".to_string()))),
        }
    }

    let outcome = merge_provider_results(raw);
    if outcome.results.is_empty() {
        Err(failure_summary(&outcome.providers))
    } else {
        Ok(outcome)
    }
}

/// Run one provider behind its circuit breaker and record observability
/// (calls/ok/empty/error/latency). An open circuit answers immediately with
/// an honest "paused" error instead of waiting on network timeouts for a
/// provider that is clearly down or rate-limiting.
fn provider_call(
    name: &'static str,
    work: impl FnOnce() -> Result<Vec<SearchResult>, String>,
) -> Result<Vec<SearchResult>, String> {
    // Opt-in rate limiter (NEEL_RATE_LIMIT_PER_MIN): self-imposed pacing
    // BEFORE the breaker check; honest error when the bucket stays empty.
    if let Err(e) = crate::ratelimit::acquire() {
        crate::provstats::record(name, false, false, 0, Some(&e));
        crate::netlogs::warning(&e);
        return Err(e);
    }
    if !crate::breaker::allow(name) {
        let err = crate::breaker::paused_error(name);
        crate::provstats::record(name, false, false, 0, Some(&err));
        crate::netlogs::warning(&err); // breaker open — visible, honest
        return Err(err);
    }
    let t0 = std::time::Instant::now();
    let res = work();
    let ms = t0.elapsed().as_millis() as u64;
    match &res {
        Ok(v) => {
            crate::breaker::record_success(name);
            crate::provstats::record(name, true, v.is_empty(), ms, None);
        }
        Err(e) => {
            crate::breaker::record_failure(name);
            crate::provstats::record(name, false, false, ms, Some(e));
        }
    }
    res
}

/// Compatibility helper: merged results only.
pub fn web_search(query: &str) -> Result<Vec<SearchResult>, String> {
    web_search_detailed(query).map(|o| o.results)
}

/// Merge provider results: drop invalid URLs, dedupe by normalized URL,
/// preserve the true engine name, and report each provider honestly.
pub fn merge_provider_results(
    raw: Vec<(&'static str, Result<Vec<SearchResult>, String>)>,
) -> WebSearchOutcome {
    let mut results: Vec<SearchResult> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut providers: BTreeMap<String, ProviderStatus> = BTreeMap::new();

    for (name, outcome) in raw {
        match outcome {
            Err(error) => {
                providers.insert(
                    name.to_string(),
                    ProviderStatus {
                        status: "error".to_string(),
                        count: 0,
                        error: Some(error),
                    },
                );
            }
            Ok(items) => {
                let total = items.len();
                let mut contributed = 0usize;
                for mut item in items {
                    if !is_valid_http_url(&item.url) {
                        continue;
                    }
                    item.engine = name.to_string();
                    if seen.insert(dedupe_key(&item.url)) {
                        results.push(item);
                        contributed += 1;
                    }
                }
                let status = if total == 0 { "empty" } else { "ok" };
                providers.insert(
                    name.to_string(),
                    ProviderStatus {
                        status: status.to_string(),
                        count: contributed,
                        error: None,
                    },
                );
            }
        }
    }

    WebSearchOutcome { results, providers }
}

fn failure_summary(providers: &BTreeMap<String, ProviderStatus>) -> String {
    let parts: Vec<String> = providers
        .iter()
        .map(|(name, p)| match &p.error {
            Some(e) => format!("{name}: error ({e})"),
            None => format!("{name}: {}", p.status),
        })
        .collect();
    format!("no results from any provider — {}", parts.join("; "))
}

/// Strict validation for result/page URLs: http(s) scheme and a host.
pub fn is_valid_http_url(url: &str) -> bool {
    let lower_scheme = |s: &str| {
        url.len() >= s.len() && url.as_bytes()[..s.len()].eq_ignore_ascii_case(s.as_bytes())
    };
    let rest = if lower_scheme("https://") {
        &url["https://".len()..]
    } else if lower_scheme("http://") {
        &url["http://".len()..]
    } else {
        return false;
    };
    if url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '"' | '<' | '>'))
    {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = match host_port.rfind(':') {
        Some(p) if !host_port.starts_with('[') => &host_port[..p],
        _ => host_port,
    };
    if host.is_empty() || host.starts_with(':') || host.starts_with('.') {
        return false;
    }
    // Bracketed IPv6 literal must be closed; plain host must not be just dots.
    if host.starts_with('[') {
        return host.find(']').map(|i| i > 1).unwrap_or(false);
    }
    host.chars().any(|c| c.is_ascii_alphanumeric())
        && !host.starts_with('-')
        && !host.ends_with('-')
}

/// DuckDuckGo wraps result links in a redirect; unwrap the real URL.
fn resolve_ddg_href(href: &str) -> String {
    let candidate = if let Some((_, rest)) = href.split_once("uddg=") {
        let encoded: String = rest.chars().take_while(|&c| c != '&').collect();
        percent_decode(&encoded)
    } else {
        href.to_string()
    };
    if is_valid_http_url(&candidate) {
        candidate
    } else {
        String::new()
    }
}

/// Detect DuckDuckGo's anti-bot challenge page (HTTP 200, no results).
fn is_ddg_challenge(page: &str) -> bool {
    let lower = page.to_ascii_lowercase();
    lower.contains("anomaly") || lower.contains("challenge")
}

/// Parse DuckDuckGo Lite results: `a.result-link` + `td.result-snippet`.
///
/// Rows are walked in document order so a result without a snippet does not
/// shift snippets onto the wrong result. If the markup has no `<tr>` rows
/// (e.g. a bare fragment), fall back to index pairing.
pub fn parse_ddg_lite(page: &str) -> Vec<SearchResult> {
    let doc = Html::parse_document(page);
    let (Ok(link_sel), Ok(snippet_sel), Ok(row_sel)) = (
        Selector::parse("a.result-link"),
        Selector::parse("td.result-snippet"),
        Selector::parse("tr"),
    ) else {
        return Vec::new();
    };

    let mut out: Vec<SearchResult> = Vec::new();
    let mut seen = HashSet::new();
    let mut pending: Option<usize> = None;

    for row in doc.select(&row_sel) {
        if let Some(a) = row.select(&link_sel).next() {
            pending = None;
            let url = resolve_ddg_href(a.value().attr("href").unwrap_or(""));
            let title = clean_ws(&a.text().collect::<String>());
            if !url.is_empty() && !title.is_empty() && seen.insert(url.clone()) {
                out.push(SearchResult {
                    title,
                    url,
                    snippet: String::new(),
                    engine: "duckduckgo-lite".to_string(),
                });
                pending = Some(out.len() - 1);
            }
        }
        if let Some(s) = row.select(&snippet_sel).next() {
            if let Some(idx) = pending {
                if out[idx].snippet.is_empty() {
                    out[idx].snippet = clean_ws(&s.text().collect::<String>());
                    pending = None;
                }
            }
        }
    }

    if out.is_empty() {
        let mut i = 0usize;
        for a in doc.select(&link_sel) {
            let url = resolve_ddg_href(a.value().attr("href").unwrap_or(""));
            let title = clean_ws(&a.text().collect::<String>());
            let snippet = doc
                .select(&snippet_sel)
                .nth(i)
                .map(|s| clean_ws(&s.text().collect::<String>()))
                .unwrap_or_default();
            i += 1;
            if url.is_empty() || title.is_empty() || !seen.insert(url.clone()) {
                continue;
            }
            out.push(SearchResult {
                title,
                url,
                snippet,
                engine: "duckduckgo-lite".to_string(),
            });
        }
    }
    out
}

/// Parse Bing's RSS output. (No HTML parser here — `<link>` is a void
/// element in HTML, which would swallow the URL text.)
pub fn parse_bing_rss(xml: &str) -> Vec<SearchResult> {
    let mut out = Vec::new();
    for item in rss_items(xml) {
        let title = rss_field(item, "title").unwrap_or_default();
        let url = rss_field(item, "link").unwrap_or_default();
        let snippet = rss_field(item, "description").unwrap_or_default();
        if is_valid_http_url(&url) && !title.is_empty() {
            out.push(SearchResult {
                title,
                url,
                snippet,
                engine: "bing-rss".to_string(),
            });
        }
    }
    out
}

fn rss_items(xml: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<item") {
        let after = &rest[start..];
        // Allow "<item>", "<item ...>", but not e.g. "<items>".
        let is_item = match after.as_bytes().get(5) {
            Some(b'>') | Some(b' ') | Some(b'\n') | Some(b'\r') | Some(b'\t') => true,
            _ => false,
        };
        if !is_item {
            rest = &rest[start + 5..];
            continue;
        }
        let Some(open_end) = after.find('>') else {
            break;
        };
        let body = &after[open_end + 1..];
        let Some(close) = body.find("</item>") else {
            break;
        };
        items.push(&body[..close]);
        rest = &body[close + "</item>".len()..];
    }
    items
}

fn rss_field(item: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = item.find(&open)? + open.len();
    let rest = &item[start..];
    let raw = rest[..rest.find(&close)?].trim();
    let raw = raw
        .strip_prefix("<![CDATA[")
        .and_then(|r| r.strip_suffix("]]>"))
        .unwrap_or(raw);
    Some(readable_text(&unescape_basic(raw)))
}

fn wikipedia_results(agent: &ureq::Agent, query: &str) -> Result<Vec<SearchResult>, String> {
    let url = format!(
        "{WIKI_URL}?action=query&list=search&srsearch={}&format=json&srlimit=5",
        percent_encode(query)
    );
    let body = fetch(agent, &url)?;
    Ok(parse_wikipedia(&body))
}

/// Wikipedia search API — enrichment results in the same shape.
/// Takes a raw (unencoded) query.
pub fn search_wikipedia(agent: &ureq::Agent, query: &str) -> Vec<SearchResult> {
    wikipedia_results(agent, query).unwrap_or_default()
}

pub fn parse_wikipedia(json: &str) -> Vec<SearchResult> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let Some(items) = v["query"]["search"].as_array() else {
        return out;
    };
    for it in items {
        let title = it["title"].as_str().unwrap_or("").trim().to_string();
        if title.is_empty() {
            continue;
        }
        let snippet = readable_text(it["snippet"].as_str().unwrap_or(""));
        let slug = percent_encode(&title.replace(' ', "_"))
            .replace("%28", "(")
            .replace("%29", ")")
            .replace("%2F", "/")
            .replace("%3A", ":")
            .replace("%2C", ",")
            .replace("%27", "'");
        out.push(SearchResult {
            title,
            url: format!("https://en.wikipedia.org/wiki/{slug}"),
            snippet,
            engine: "wikipedia".to_string(),
        });
    }
    out
}

/// DuckDuckGo Instant Answer API — a short abstract/answer if one exists.
pub fn instant_answer(agent: &ureq::Agent, query: &str) -> Option<(String, String)> {
    let url = format!(
        "https://api.duckduckgo.com/?q={}&format=json&no_html=1&skip_disambig=1",
        percent_encode(query)
    );
    let body = fetch(agent, &url).ok()?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    let text = ["AbstractText", "Answer", "Definition"]
        .iter()
        .find_map(|k| v[*k].as_str().filter(|s| !s.trim().is_empty()))
        .map(|s| s.trim().to_string())?;
    let raw_link = v["AbstractURL"].as_str().unwrap_or("").trim();
    let link = if is_valid_http_url(raw_link) {
        raw_link.to_string()
    } else {
        String::new()
    };
    Some((text, link))
}

/// DuckDuckGo autocomplete suggestions.
pub fn suggest(agent: &ureq::Agent, query: &str) -> Vec<String> {
    let url = format!(
        "https://duckduckgo.com/ac/?q={}&type=list",
        percent_encode(query)
    );
    let Ok(body) = fetch(agent, &url) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) else {
        return Vec::new();
    };
    v[1].as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// Normalized URL key for deduplication: lowercase scheme/host, strip
/// `www.`, fragment and trailing path slash; path case and query are preserved.
pub fn dedupe_key(url: &str) -> String {
    let no_fragment = url.split('#').next().unwrap_or(url);
    let Some(pos) = no_fragment.find("://") else {
        return no_fragment.trim_end_matches('/').to_ascii_lowercase();
    };
    let (scheme, rest) = no_fragment.split_at(pos + 3);
    let (authority, after_auth) = match rest.find(['/', '?']) {
        Some(p) => rest.split_at(p),
        None => (rest, ""),
    };
    // Perf (Session 22): only pay for lowercase copies when the input
    // actually contains uppercase — behavior is identical to always
    // lowercasing (covered by the dedupe tests below + watch tests).
    let host_src = if authority.len() > 4
        && authority
            .get(..4)
            .is_some_and(|p| p.eq_ignore_ascii_case("www."))
    {
        &authority[4..]
    } else {
        authority
    };
    let host_owned;
    let host = if host_src.bytes().all(|b| !b.is_ascii_uppercase()) {
        host_src
    } else {
        host_owned = host_src.to_ascii_lowercase();
        &host_owned
    };
    let (path, query) = match after_auth.split_once('?') {
        Some((p, q)) => (p.trim_end_matches('/'), Some(q)),
        None => (after_auth.trim_end_matches('/'), None),
    };
    let scheme_owned;
    let scheme = if scheme.bytes().all(|b| !b.is_ascii_uppercase()) {
        scheme
    } else {
        scheme_owned = scheme.to_ascii_lowercase();
        &scheme_owned
    };
    let mut out = String::with_capacity(
        scheme.len() + host.len() + path.len() + query.map_or(0, |q| q.len() + 1) + 1,
    );
    out.push_str(scheme);
    out.push_str(host);
    out.push_str(path);
    if let Some(q) = query {
        out.push('?');
        out.push_str(q);
    }
    out
}

/// Fetch any page and return its readable text (scripts/styles stripped).
/// Subject to the MAX_PAGE_BYTES safety cap; `truncated` reports when hit.
/// True when an error string indicates the TARGET's host is gone (DNS
/// failure, connection refused, host/network unreachable) — as opposed to
/// a local or transient problem. Used to give rule code 4004 + the
/// friendly "transferred or stopped" message instead of a raw fetch error.
pub fn is_target_gone_text(err: &str) -> bool {
    let l = err.to_ascii_lowercase();
    l.contains("dns")
        || l.contains("could not resolve")
        || l.contains("name resolved")
        || l.contains("nodename nor servname")
        || l.contains("connection refused")
        || l.contains("host unreachable")
        || l.contains("network is unreachable")
        || l.contains("no route to host")
}

/// The user-friendly explanation for a gone target (rule code 4004).
pub fn target_gone_message(url: &str) -> String {
    format!(
        "The server might be transferred or the server might be stopped — could not reach {url}"
    )
}

pub fn fetch_page(agent: &ureq::Agent, url: &str) -> Result<PageContent, String> {
    let url = url.trim();
    if !is_valid_http_url(url) {
        return Err("invalid URL: only http(s) URLs with a host are supported".to_string());
    }
    let resp = get_with_retry(agent, url)?;
    let final_url = resp.get_url().to_string();
    let ctype = resp
        .header("content-type")
        .unwrap_or("")
        .to_ascii_lowercase();
    if !ctype.is_empty()
        && !ctype.contains("html")
        && !ctype.contains("xml")
        && !ctype.contains("text")
    {
        return Err(format!("unsupported content type: {ctype}"));
    }
    let (body, truncated) = read_body(resp, max_page_bytes())?;

    let title = Html::parse_document(&body)
        .select(&Selector::parse("title").unwrap())
        .next()
        .map(|t| clean_ws(&t.text().collect::<String>()))
        .unwrap_or_default();

    let text = readable_text(extract_body(&body).unwrap_or(&body));
    Ok(PageContent {
        rule_code: crate::rulecode::WORKING,
        url: final_url,
        title,
        text,
        truncated,
    })
}

fn extract_body(html: &str) -> Option<&str> {
    let start_tag = find_ci(html, "<body")?;
    let open_end = html[start_tag..].find('>')? + start_tag + 1;
    let end = match find_ci(&html[open_end..], "</body>") {
        Some(p) => open_end + p,
        None => html.len(),
    };
    if open_end <= end {
        Some(&html[open_end..end])
    } else {
        None
    }
}

fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return None;
    }
    (0..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

/// Strip tags, drop <script>/<style> blocks, unescape entities,
/// collapse whitespace. Returns the readable text of an HTML fragment.
fn readable_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let after = &rest[lt..];
        let starts_tag = matches!(
            after.as_bytes().get(1),
            Some(b) if b.is_ascii_alphabetic() || matches!(b, b'/' | b'!' | b'?')
        );
        if !starts_tag {
            // A stray '<' (e.g. "2 < 3") is text, not a tag.
            out.push('<');
            rest = &after[1..];
            continue;
        }
        if let Some(end_tag) = raw_text_block_end(after) {
            match find_ci(after, end_tag) {
                Some(p) => {
                    out.push(' ');
                    rest = &after[p + end_tag.len()..];
                    continue;
                }
                // Truncated before the closing tag: drop the raw block.
                None => {
                    rest = "";
                    break;
                }
            }
        }
        match after.find('>') {
            Some(p) => rest = &after[p + 1..],
            None => {
                rest = "";
                break;
            }
        }
        out.push(' ');
    }
    out.push_str(rest);
    clean_ws(&unescape_basic(&out))
}

/// If `after` starts with a `<script` or `<style` opening tag, return its
/// matching closing tag. Avoids allocating a lowercased copy of the document.
fn raw_text_block_end(after: &str) -> Option<&'static str> {
    for (open, close) in [("<script", "</script>"), ("<style", "</style>")] {
        let bytes = after.as_bytes();
        if bytes.len() >= open.len() && bytes[..open.len()].eq_ignore_ascii_case(open.as_bytes()) {
            let next = bytes.get(open.len()).copied();
            if matches!(
                next,
                None | Some(b'>')
                    | Some(b'/')
                    | Some(b' ')
                    | Some(b'\t')
                    | Some(b'\n')
                    | Some(b'\r')
            ) {
                return Some(close);
            }
        }
    }
    None
}

fn unescape_basic(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s.as_bytes()[i] == b'&' {
            if let Some(semi) = s[i..].find(';').filter(|&p| p <= 12) {
                let entity = &s[i + 1..i + semi];
                if let Some(ch) = decode_entity(entity) {
                    out.push(ch);
                    i += semi + 1;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn decode_entity(entity: &str) -> Option<char> {
    match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        "mdash" => Some('—'),
        "ndash" => Some('–'),
        "hellip" => Some('…'),
        "rsquo" => Some('’'),
        "lsquo" => Some('‘'),
        "ldquo" => Some('“'),
        "rdquo" => Some('”'),
        "copy" => Some('©'),
        "reg" => Some('®'),
        "trade" => Some('™'),
        _ => {
            let num = if let Some(hex) = entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
            {
                u32::from_str_radix(hex, 16).ok()
            } else if let Some(dec) = entity.strip_prefix('#') {
                dec.parse::<u32>().ok()
            } else {
                None
            };
            num.and_then(char::from_u32)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ddg_lite() {
        let html = r#"<table>
        <tr><td><a rel="nofollow" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa&amp;rut=x" class='result-link'>Example <b>A</b></a></td></tr>
        <tr><td class='result-snippet'>Snippet <b>one</b></td></tr>
        </table>"#;
        let r = parse_ddg_lite(html);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].url, "https://example.com/a");
        assert_eq!(r[0].title, "Example A");
        assert_eq!(r[0].snippet, "Snippet one");
        assert_eq!(r[0].engine, "duckduckgo-lite");
    }

    #[test]
    fn ddg_lite_drops_invalid_links() {
        let html = r#"<a class="result-link" href="javascript:alert(1)">Bad</a>
        <a class="result-link" href="http://">NoHost</a>
        <a class="result-link" href="https://ok.example/x">Ok</a>"#;
        let r = parse_ddg_lite(html);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].url, "https://ok.example/x");
    }

    #[test]
    fn parses_bing_rss() {
        let xml = r#"<rss><channel><item>
        <title>Example Title</title>
        <link>https://example.org/x</link>
        <description>Hello &amp; welcome</description>
        </item></channel></rss>"#;
        let r = parse_bing_rss(xml);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].title, "Example Title");
        assert_eq!(r[0].url, "https://example.org/x");
        assert_eq!(r[0].snippet, "Hello & welcome");
        assert_eq!(r[0].engine, "bing-rss");
    }

    #[test]
    fn bing_rss_handles_attributes_and_bad_urls() {
        let xml = r#"<rss><channel>
        <item rdf:about="x"><title>Good</title><link>https://example.org/ok</link></item>
        <item><title>Bad</title><link>javascript:alert(1)</link></item>
        <items><title>NotAnItem</title></items>
        </channel></rss>"#;
        let r = parse_bing_rss(xml);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].title, "Good");
    }

    #[test]
    fn parses_wikipedia() {
        let json = r#"{"query":{"search":[{"title":"Python (programming language)","snippet":"A <span class=\"searchmatch\">high-level</span> language"}]}}"#;
        let r = parse_wikipedia(json);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].title, "Python (programming language)");
        assert_eq!(
            r[0].url,
            "https://en.wikipedia.org/wiki/Python_(programming_language)"
        );
        assert_eq!(r[0].snippet, "A high-level language");
        assert_eq!(r[0].engine, "wikipedia");
    }

    #[test]
    fn resolves_ddg_redirect() {
        assert_eq!(
            resolve_ddg_href("//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2F&rut=x"),
            "https://example.com/"
        );
        assert_eq!(
            resolve_ddg_href("https://direct.example/"),
            "https://direct.example/"
        );
        assert_eq!(resolve_ddg_href("/relative"), "");
    }

    #[test]
    fn validates_urls() {
        assert!(is_valid_http_url("https://example.com"));
        assert!(is_valid_http_url("http://example.com:8080/path?q=1"));
        assert!(is_valid_http_url("https://[::1]:8080/x"));
        assert!(!is_valid_http_url("javascript:alert(1)"));
        assert!(!is_valid_http_url("ftp://example.com/file"));
        assert!(!is_valid_http_url("https://"));
        assert!(!is_valid_http_url("https:///path"));
        assert!(!is_valid_http_url("https://exa mple.com"));
        assert!(!is_valid_http_url("/relative"));
    }

    #[test]
    fn dedupes_by_normalized_url() {
        assert_eq!(
            dedupe_key("https://WWW.Example.com/page/#frag"),
            dedupe_key("https://example.com/page/")
        );
        assert_ne!(
            dedupe_key("https://example.com/Page"),
            dedupe_key("https://example.com/page")
        );
    }

    #[test]
    fn merges_providers_without_fabricating() {
        let mk = |title: &str, url: &str, engine: &str| SearchResult {
            title: title.to_string(),
            url: url.to_string(),
            snippet: String::new(),
            engine: engine.to_string(),
        };
        let raw = vec![
            (
                "duckduckgo-lite",
                Ok(vec![
                    mk("A", "https://example.com/page", "wrong"),
                    mk("B", "https://example.com/Page2", "x"),
                ]),
            ),
            (
                "bing-rss",
                Ok(vec![
                    mk("A dup", "https://www.example.com/page/", "x"),
                    mk("C", "https://other.com", "x"),
                    mk("Bad", "javascript:alert(1)", "x"),
                ]),
            ),
            ("wikipedia", Err("timeout".to_string())),
            ("empty-provider", Ok(vec![])),
        ];
        let out = merge_provider_results(raw);
        assert_eq!(out.results.len(), 3);
        assert_eq!(out.results[0].title, "A");
        assert_eq!(out.results[0].engine, "duckduckgo-lite");
        assert_eq!(out.results[1].title, "B");
        assert_eq!(out.results[2].title, "C");
        assert_eq!(out.results[2].engine, "bing-rss");
        assert_eq!(out.providers["duckduckgo-lite"].status, "ok");
        assert_eq!(out.providers["duckduckgo-lite"].count, 2);
        assert_eq!(out.providers["bing-rss"].status, "ok");
        assert_eq!(out.providers["bing-rss"].count, 1);
        let wiki = &out.providers["wikipedia"];
        assert_eq!(wiki.status, "error");
        assert_eq!(wiki.count, 0);
        assert_eq!(wiki.error.as_deref(), Some("timeout"));
        assert_eq!(out.providers["empty-provider"].status, "empty");
        assert_eq!(out.providers["empty-provider"].count, 0);
    }

    #[test]
    fn detects_ddg_challenge() {
        let page =
            "<html><title>DuckDuckGo</title><div id=\"anomaly-modal\">challenge</div></html>";
        assert!(is_ddg_challenge(page));
        assert!(!is_ddg_challenge("<html><table>results</table></html>"));
    }

    #[test]
    fn strips_html_readably() {
        let t = readable_text(
            "<p>Hello <b>world</b></p><script>evil()</script><style>.x{}</style> bye &amp; thanks",
        );
        assert_eq!(t, "Hello world bye & thanks");
    }

    #[test]
    fn drops_unclosed_script_style_and_tag_on_truncation() {
        assert_eq!(readable_text("Hello <style>body{color:red"), "Hello");
        assert_eq!(readable_text("Hello<script>alert(1)"), "Hello");
        assert_eq!(readable_text("Hello <div class=\"cut"), "Hello");
        assert_eq!(readable_text("a<style>x{}</style>b"), "a b");
    }

    #[test]
    fn keeps_stray_less_than_and_decodes_entities() {
        assert_eq!(readable_text("2 < 3 &amp; 4 &#60; 5"), "2 < 3 & 4 < 5");
        assert_eq!(unescape_basic("a&nbsp;b &mdash; c&#x1F600;"), "a b — c😀");
    }

    #[test]
    fn extracts_body_without_lowercasing_document() {
        let html = "<HTML><HEAD><title>T</title></HEAD><BODY class='x'>Hello</BODY></HTML>";
        assert_eq!(extract_body(html), Some("Hello"));
        assert_eq!(extract_body("<p>no body tag</p>"), None);
    }

    #[test]
    fn ddg_snippet_does_not_shift_when_missing() {
        let html = r#"<table>
        <tr><td><a class="result-link" href="https://one.example/">One</a></td></tr>
        <tr><td><a class="result-link" href="https://two.example/">Two</a></td></tr>
        <tr><td class="result-snippet">Second snippet</td></tr>
        </table>"#;
        let r = parse_ddg_lite(html);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].snippet, "");
        assert_eq!(r[1].snippet, "Second snippet");
    }

    #[test]
    fn url_validation_is_strict_and_scheme_case_insensitive() {
        assert!(is_valid_http_url("HTTPS://Example.com/x"));
        assert!(!is_valid_http_url("https://example.com/a\"b"));
        assert!(!is_valid_http_url("https://example.com/<x>"));
    }

    #[test]
    fn dedupe_keeps_query_and_query_slashes() {
        assert_eq!(
            dedupe_key("https://example.com/p/?a=1"),
            dedupe_key("https://example.com/p?a=1")
        );
        assert_ne!(
            dedupe_key("https://example.com/?x=1/"),
            dedupe_key("https://example.com/?x=1")
        );
    }

    #[test]
    fn wikipedia_keeps_slash_and_punctuation_in_titles() {
        let json = r#"{"query":{"search":[{"title":"AC/DC","snippet":"band"}]}}"#;
        let r = parse_wikipedia(json);
        assert_eq!(r[0].url, "https://en.wikipedia.org/wiki/AC/DC");
    }

    // --- HTTP reliability: config parsing, backoff, retries, failures ---

    fn test_agent() -> ureq::Agent {
        ureq::AgentBuilder::new()
            .timeout(std::time::Duration::from_secs(5))
            .timeout_connect(std::time::Duration::from_secs(2))
            .redirects(3)
            .user_agent(USER_AGENT)
            .build()
    }

    /// Minimal scripted HTTP server: responds per hit index (the last entry
    /// repeats), counts connections, and closes after every response
    /// (`Connection: close`), so each retry is a fresh, countable request.
    fn spawn_scripted_server(
        respond: impl Fn(usize) -> (u16, String, Option<String>) + Send + 'static,
    ) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let port = listener.local_addr().expect("local addr").port();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_t = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buf = [0u8; 8192];
                let _ = stream.read(&mut buf); // GET request head
                let n = hits_t.fetch_add(1, Ordering::SeqCst);
                let (status, body, location) = respond(n);
                let mut out = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                if let Some(loc) = location {
                    out.push_str(&format!("Location: {loc}\r\n"));
                }
                out.push_str("\r\n");
                let _ = stream.write_all(out.as_bytes());
                let _ = stream.write_all(body.as_bytes());
                let _ = stream.flush();
            }
        });
        (format!("http://127.0.0.1:{port}"), hits)
    }

    #[test]
    fn backoff_is_exponential_and_capped() {
        assert_eq!(backoff_ms_cfg(0, BACKOFF_BASE_MS), 250);
        assert_eq!(backoff_ms_cfg(1, BACKOFF_BASE_MS), 500);
        assert_eq!(backoff_ms_cfg(2, BACKOFF_BASE_MS), 1000);
        assert_eq!(backoff_ms_cfg(3, BACKOFF_BASE_MS), 2000);
        assert_eq!(backoff_ms_cfg(4, BACKOFF_BASE_MS), 4000);
        assert_eq!(backoff_ms_cfg(9, BACKOFF_BASE_MS), 4000);
        assert_eq!(backoff_ms_cfg(2, 1), 4);
        assert_eq!(backoff_ms_cfg(30, 1), 4000);
    }

    #[test]
    fn env_parsers_reject_bad_values() {
        assert_eq!(parse_secs_env(Some("10".into()), 25), 10);
        assert_eq!(parse_secs_env(Some(" 7 ".into()), 25), 7);
        assert_eq!(parse_secs_env(Some("0".into()), 25), 25);
        assert_eq!(parse_secs_env(Some("abc".into()), 25), 25);
        assert_eq!(parse_secs_env(None, 25), 25);
        assert_eq!(parse_count_env(Some("3".into()), 2, 8), 3);
        assert_eq!(parse_count_env(Some("0".into()), 2, 8), 0);
        assert_eq!(parse_count_env(Some("99".into()), 2, 8), 2);
        assert_eq!(parse_count_env(Some("x".into()), 2, 8), 2);
        assert_eq!(parse_count_env(None, 2, 8), 2);
    }

    #[test]
    fn retries_transient_server_errors_then_succeeds() {
        let (base, hits) = spawn_scripted_server(|n| match n {
            0 => (500, "boom".into(), None),
            1 => (502, "bad gateway".into(), None),
            _ => (200, "<html><body>final ok</body></html>".into(), None),
        });
        let agent = test_agent();
        let resp =
            get_with_retry_cfg(&agent, &format!("{base}/x"), 2, 1).expect("succeeds after retries");
        assert_eq!(resp.status(), 200);
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[test]
    fn gives_up_after_bounded_retries_on_5xx() {
        let (base, hits) = spawn_scripted_server(|_| (503, "unavailable".into(), None));
        let agent = test_agent();
        let err = get_with_retry_cfg(&agent, &format!("{base}/x"), 2, 1).unwrap_err();
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 3);
        assert!(err.contains("503"), "{err}");
        assert!(err.contains("3 attempts"), "{err}");
    }

    #[test]
    fn never_retries_client_errors() {
        let (base, hits) = spawn_scripted_server(|_| (404, "nope".into(), None));
        let agent = test_agent();
        let err = get_with_retry_cfg(&agent, &format!("{base}/x"), 3, 1).unwrap_err();
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(err.contains("404"), "{err}");
    }

    #[test]
    fn retries_rate_limit_429() {
        let (base, hits) = spawn_scripted_server(|n| {
            if n == 0 {
                (429, "slow down".into(), None)
            } else {
                (200, "ok".into(), None)
            }
        });
        let agent = test_agent();
        let resp = get_with_retry_cfg(&agent, &format!("{base}/x"), 2, 1).expect("429 is retried");
        assert_eq!(resp.status(), 200);
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[test]
    fn connection_refused_is_reported_clearly() {
        // Bind and immediately drop to get a definitely-closed port.
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let agent = test_agent();
        let err =
            get_with_retry_cfg(&agent, &format!("http://127.0.0.1:{port}/"), 2, 1).unwrap_err();
        assert!(err.contains("127.0.0.1"), "{err}");
        assert!(
            err.contains("refused") || err.contains("3 attempts"),
            "{err}"
        );
    }

    #[test]
    fn follows_redirects_and_reports_final_url() {
        let (base, hits) = spawn_scripted_server(|n| {
            if n == 0 {
                (302, String::new(), Some("/end".into()))
            } else {
                (
                    200,
                    "<html><head><title>T</title></head><body>hello-redirect</body></html>".into(),
                    None,
                )
            }
        });
        let agent = test_agent();
        let page = fetch_page(&agent, &format!("{base}/start")).expect("follows redirect");
        assert!(page.text.contains("hello-redirect"), "{}", page.text);
        assert!(page.url.ends_with("/end"), "{}", page.url);
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[test]
    fn redirect_loop_is_not_retried_and_reports_clearly() {
        let (base, hits) = spawn_scripted_server(|_| (302, String::new(), Some("/loop".into())));
        let agent = test_agent(); // redirects(3)
        let err = get_with_retry_cfg(&agent, &format!("{base}/loop"), 2, 1).unwrap_err();
        assert!(err.to_ascii_lowercase().contains("redirect"), "{err}");
        // One attempt only (redirect loops are not transient): initial
        // request plus at most 3 followed redirects. A retry bug would
        // multiply this count.
        let n = hits.load(std::sync::atomic::Ordering::SeqCst);
        assert!(n >= 1 && n <= 4, "unexpected request count {n}");
    }

    #[test]
    fn dns_failure_error_includes_url() {
        let agent = test_agent();
        let err = get_with_retry_cfg(&agent, "http://neel-does-not-exist-xyz.invalid/", 0, 1)
            .unwrap_err();
        assert!(
            err.contains("fetch failed for http://neel-does-not-exist-xyz.invalid"),
            "{err}"
        );
    }

    /// Micro-bench for dedupe_key (perf work, Session 22): prints timing,
    /// asserts behavior. `#[ignore]` so normal runs stay fast; run with:
    /// `cargo test --locked dedupe_bench -- --ignored --nocapture`.
    /// Session 22 finding: allocation-skipping is behavior-identical and
    /// helps lowercase (common) URLs; on adversarial mixed-case input the
    /// branch checks cost as much as the saved copies — either way
    /// deduping is sub-millisecond vs ~1s network calls (not the
    /// bottleneck; the real speed levers are shard count, single-flight,
    /// and the disk cache).
    #[test]
    #[ignore]
    fn dedupe_bench() {
        let urls: Vec<String> = (0..200_000)
            .map(|i| {
                format!(
                    "https://www.EXAMPLE-{}.com/Some/Path-{}?q=neel+madan#frag",
                    i % 97,
                    i % 13
                )
            })
            .collect();
        let t0 = std::time::Instant::now();
        let mut sum = 0usize;
        for u in &urls {
            sum += dedupe_key(u).len();
        }
        let elapsed = t0.elapsed();
        // Behavior sanity on the mixed-case/host-www/fragment/path mix.
        assert!(sum > 0);
        eprintln!(
            "dedupe_bench: 200k mixed-case URLs in {:.3?} ({:.0} ns/call, sum={sum})",
            elapsed,
            elapsed.as_nanos() as f64 / 200_000.0
        );
    }
}
