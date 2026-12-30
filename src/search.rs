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
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;

pub const USER_AGENT: &str = "NeoSearchEngine1.0/MozillaAndroind+11.9";

const LITE_URL: &str = "https://lite.duckduckgo.com/lite/";
const BING_URL: &str = "https://www.bing.com/search";
const WIKI_URL: &str = "https://en.wikipedia.org/w/api.php";

#[derive(Clone, Serialize)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub engine: String,
}

#[derive(Clone, Serialize)]
pub struct PageContent {
    pub url: String,
    pub title: String,
    pub text: String,
    /// True when the page body exceeded the memory-safety byte cap.
    pub truncated: bool,
}

/// Per-provider outcome reported in every search response.
#[derive(Clone, Serialize, Debug)]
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

fn http_timeout_secs() -> u64 {
    std::env::var("HTTP_TIMEOUT")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(25)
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
pub fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let timeout = Duration::from_secs(http_timeout_secs());
        ureq::AgentBuilder::new()
            .timeout(timeout)
            .timeout_connect(Duration::from_secs(10).min(timeout))
            .user_agent(USER_AGENT)
            .build()
    })
}

/// Retry only on transient failures (transport errors and 5xx),
/// never on 4xx responses such as 403/404.
fn is_retryable(err: &ureq::Error) -> bool {
    match err {
        ureq::Error::Status(code, _) => *code >= 500,
        ureq::Error::Transport(_) => true,
    }
}

fn get_with_retry(agent: &ureq::Agent, url: &str) -> Result<ureq::Response, String> {
    match agent.get(url).call() {
        Ok(resp) => Ok(resp),
        Err(e) if is_retryable(&e) => {
            std::thread::sleep(Duration::from_millis(250));
            agent.get(url).call().map_err(|e| e.to_string())
        }
        Err(e) => Err(e.to_string()),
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

/// Search the web across all providers, returning results plus a
/// per-provider status report. Fails only when no provider yields results.
pub fn web_search_detailed(query: &str) -> Result<WebSearchOutcome, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("empty query".to_string());
    }
    let encoded = percent_encode(query);

    let lite_q = encoded.clone();
    let lite = std::thread::spawn(move || -> Result<Vec<SearchResult>, String> {
        let url = format!("{LITE_URL}?q={lite_q}");
        let html = fetch(agent(), &url)?;
        let parsed = parse_ddg_lite(&html);
        if parsed.is_empty() && is_ddg_challenge(&html) {
            Err("DuckDuckGo returned an anti-bot challenge page".to_string())
        } else {
            Ok(parsed)
        }
    });

    let bing_q = encoded;
    let bing = std::thread::spawn(move || -> Result<Vec<SearchResult>, String> {
        let url = format!("{BING_URL}?q={bing_q}&format=rss");
        let xml = fetch(agent(), &url)?;
        Ok(parse_bing_rss(&xml))
    });

    let wiki_q = query.to_string();
    let wiki = std::thread::spawn(move || -> Result<Vec<SearchResult>, String> {
        wikipedia_results(agent(), &wiki_q)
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
fn dedupe_key(url: &str) -> String {
    let no_fragment = url.split('#').next().unwrap_or(url);
    let Some(pos) = no_fragment.find("://") else {
        return no_fragment.trim_end_matches('/').to_ascii_lowercase();
    };
    let (scheme, rest) = no_fragment.split_at(pos + 3);
    let (authority, after_auth) = match rest.find(['/', '?']) {
        Some(p) => rest.split_at(p),
        None => (rest, ""),
    };
    let lower_host = authority.to_ascii_lowercase();
    let host = lower_host
        .strip_prefix("www.")
        .unwrap_or(lower_host.as_str());
    let (path, query) = match after_auth.split_once('?') {
        Some((p, q)) => (p.trim_end_matches('/'), Some(q)),
        None => (after_auth.trim_end_matches('/'), None),
    };
    let scheme = scheme.to_ascii_lowercase();
    match query {
        Some(q) => format!("{scheme}{host}{path}?{q}"),
        None => format!("{scheme}{host}{path}"),
    }
}

/// Fetch any page and return its readable text (scripts/styles stripped).
/// Subject to the MAX_PAGE_BYTES safety cap; `truncated` reports when hit.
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
}
