//! The scraper engine of NeelSearchEngine.
//!
//! Primary source: DuckDuckGo **Lite** (phone-friendly, plain HTML, no JS).
//! Secondary source: Bing RSS, queried **in parallel**.
//! Results are merged and deduplicated. No limits, no API keys, no browser.

use crate::util::{clean_ws, percent_decode, percent_encode};
use scraper::{Html, Selector};
use serde::Serialize;
use std::io::Read;
use std::time::Duration;

pub const USER_AGENT: &str = "NeoSearchEngine1.0/MozillaAndroind+11.9";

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
}

pub fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(25))
        .user_agent(USER_AGENT)
        .build()
}

fn fetch(agent: &ureq::Agent, url: &str) -> Result<String, String> {
    let resp = agent.get(url).call().map_err(|e| e.to_string())?;
    let mut body = String::new();
    resp.into_reader()
        .read_to_string(&mut body)
        .map_err(|e| e.to_string())?;
    Ok(body)
}

/// Query every engine in parallel, merge and dedupe. Unlimited results.
pub fn web_search(query: &str) -> Result<Vec<SearchResult>, String> {
    let q = percent_encode(query);

    let lite = std::thread::spawn({
        let agent = agent();
        let q = q.clone();
        move || {
            let url = format!("https://lite.duckduckgo.com/lite/?q={q}");
            fetch(&agent, &url)
                .ok()
                .and_then(|html| {
                    let r = parse_ddg_lite(&html);
                    (!r.is_empty()).then_some(r)
                })
        }
    });

    let bing = std::thread::spawn({
        let agent = agent();
        move || {
            let url = format!("https://www.bing.com/search?q={q}&format=rss");
            fetch(&agent, &url)
                .ok()
                .and_then(|xml| {
                    let r = parse_bing_rss(&xml);
                    (!r.is_empty()).then_some(r)
                })
        }
    });

    let mut out: Vec<SearchResult> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for handle in [lite, bing] {
        if let Ok(Some(results)) = handle.join() {
            for r in results {
                if seen.insert(dedupe_key(&r.url)) {
                    out.push(r);
                }
            }
        }
    }

    if out.is_empty() {
        Err("all engines failed or returned no results".to_string())
    } else {
        Ok(out)
    }
}

/// DuckDuckGo wraps result links in a redirect; unwrap the real URL.
fn resolve_ddg_href(href: &str) -> String {
    if let Some((_, rest)) = href.split_once("uddg=") {
        let encoded: String = rest.chars().take_while(|&c| c != '&').collect();
        return percent_decode(&encoded);
    }
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    String::new()
}

/// Parse DuckDuckGo Lite results: `a.result-link` + `td.result-snippet`.
pub fn parse_ddg_lite(page: &str) -> Vec<SearchResult> {
    let doc = Html::parse_document(page);
    let (Ok(link_sel), Ok(snippet_sel)) = (
        Selector::parse("a.result-link"),
        Selector::parse("td.result-snippet"),
    ) else {
        return Vec::new();
    };

    let links: Vec<_> = doc.select(&link_sel).collect();
    let snippets: Vec<_> = doc.select(&snippet_sel).collect();

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (i, a) in links.iter().enumerate() {
        let url = resolve_ddg_href(a.value().attr("href").unwrap_or(""));
        let title = clean_ws(&a.text().collect::<String>());
        if url.is_empty() || title.is_empty() || !seen.insert(url.clone()) {
            continue;
        }
        let snippet = snippets
            .get(i)
            .map(|s| clean_ws(&s.text().collect::<String>()))
            .unwrap_or_default();
        out.push(SearchResult {
            title,
            url,
            snippet,
            engine: "duckduckgo-lite".to_string(),
        });
    }
    out
}

pub fn parse_bing_rss(xml: &str) -> Vec<SearchResult> {
    let doc = Html::parse_document(xml);
    let (Ok(item_sel), Ok(title_sel), Ok(link_sel), Ok(desc_sel)) = (
        Selector::parse("item"),
        Selector::parse("title"),
        Selector::parse("link"),
        Selector::parse("description"),
    ) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in doc.select(&item_sel) {
        let title = item
            .select(&title_sel)
            .next()
            .map(|t| clean_ws(&t.text().collect::<String>()))
            .unwrap_or_default();
        let url = item
            .select(&link_sel)
            .next()
            .map(|t| clean_ws(&t.text().collect::<String>()))
            .unwrap_or_default();
        let snippet = item
            .select(&desc_sel)
            .next()
            .map(|t| clean_ws(&t.text().collect::<String>()))
            .unwrap_or_default();
        if url.starts_with("http") && !title.is_empty() {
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

fn dedupe_key(url: &str) -> String {
    let base = url.split('#').next().unwrap_or(url);
    base.trim_end_matches('/')
        .to_ascii_lowercase()
}

/// Fetch any page and return its readable text (scripts/styles stripped).
/// No length limit — the whole page comes back.
pub fn fetch_page(agent: &ureq::Agent, url: &str) -> Result<PageContent, String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("only http(s) URLs are supported".to_string());
    }
    let resp = agent.get(url).call().map_err(|e| e.to_string())?;
    let ctype = resp.header("content-type").unwrap_or("").to_ascii_lowercase();
    if !ctype.is_empty()
        && !ctype.contains("html")
        && !ctype.contains("xml")
        && !ctype.contains("text")
    {
        return Err(format!("unsupported content type: {ctype}"));
    }
    let mut body = String::new();
    resp.into_reader()
        .read_to_string(&mut body)
        .map_err(|e| e.to_string())?;

    let title = Html::parse_document(&body)
        .select(&Selector::parse("title").unwrap())
        .next()
        .map(|t| clean_ws(&t.text().collect::<String>()))
        .unwrap_or_default();

    let text = readable_text(extract_body(&body).unwrap_or(&body));
    Ok(PageContent {
        url: url.to_string(),
        title,
        text,
    })
}

fn extract_body(html: &str) -> Option<&str> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<body")?;
    let start = start + lower[start..].find('>')? + 1;
    let end = match lower[start..].find("</body>") {
        Some(p) => start + p,
        None => lower.len(),
    };
    Some(&html[start..end])
}

fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return None;
    }
    (0..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

/// Strip tags, drop <script>/<style> blocks, unescape basic entities,
/// collapse whitespace. Returns the readable text of an HTML fragment.
fn readable_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let after = &rest[lt..];
        let prefix = after.get(..40).unwrap_or(after).to_ascii_lowercase();
        if prefix.starts_with("<script") || prefix.starts_with("<style") {
            let end_tag = if prefix.starts_with("<script") {
                "</script>"
            } else {
                "</style>"
            };
            match find_ci(after, end_tag) {
                Some(p) => {
                    rest = &after[p + end_tag.len()..];
                    continue;
                }
                None => break,
            }
        }
        match after.find('>') {
            Some(p) => rest = &after[p + 1..],
            None => break,
        }
        out.push(' ');
    }
    out.push_str(rest);
    clean_ws(&unescape_basic(&out))
}

fn unescape_basic(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}