//! The scraper engine of NeelSearchEngine.
//!
//! Sources queried in parallel:
//!   - DuckDuckGo **Lite** (primary, phone-friendly plain HTML)
//!   - Bing RSS
//!   - Wikipedia search API (enrichment)
//!
//! Plus: DuckDuckGo instant answers, suggestions, and a full page fetcher.
//! No results limit, no fetch limit, no API keys, no browser.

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

/// One retry on transient failure — no re-encoding needed.
fn fetch_retry(agent: &ureq::Agent, url: &str) -> Result<String, String> {
    fetch(agent, url).or_else(|_| fetch(agent, url))
}

/// Query every engine in parallel, merge and dedupe. Unlimited results.
pub fn web_search(query: &str) -> Result<Vec<SearchResult>, String> {
    let q = percent_encode(query);

    let lite = std::thread::spawn({
        let agent = agent();
        let q = q.clone();
        move || {
            let url = format!("https://lite.duckduckgo.com/lite/?q={q}");
            fetch_retry(&agent, &url).ok().and_then(|html| {
                let r = parse_ddg_lite(&html);
                (!r.is_empty()).then_some(r)
            })
        }
    });

    let bing = std::thread::spawn({
        let agent = agent();
        let q = q.clone();
        move || {
            let url = format!("https://www.bing.com/search?q={q}&format=rss");
            fetch_retry(&agent, &url).ok().and_then(|xml| {
                let r = parse_bing_rss(&xml);
                (!r.is_empty()).then_some(r)
            })
        }
    });

    let wiki = std::thread::spawn({
        let agent = agent();
        move || {
            let r = search_wikipedia(&agent, &q);
            (!r.is_empty()).then_some(r)
        }
    });

    let mut out: Vec<SearchResult> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for handle in [lite, bing, wiki] {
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

/// Parse Bing's RSS output. (No HTML parser here — `<link>` is a void
/// element in HTML, which would swallow the URL text.)
pub fn parse_bing_rss(xml: &str) -> Vec<SearchResult> {
    let mut out = Vec::new();
    for chunk in xml.split("<item>").skip(1) {
        let item = chunk.split("</item>").next().unwrap_or(chunk);
        let title = rss_field(item, "title").unwrap_or_default();
        let url = rss_field(item, "link").unwrap_or_default();
        let snippet = rss_field(item, "description").unwrap_or_default();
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

/// Wikipedia search API — enrichment results in the same shape.
pub fn search_wikipedia(agent: &ureq::Agent, query: &str) -> Vec<SearchResult> {
    let url = format!(
        "https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&format=json&srlimit=5",
        query
    );
    match fetch(&agent, &url) {
        Ok(body) => parse_wikipedia(&body),
        Err(_) => Vec::new(),
    }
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
            .replace("%29", ")");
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
    let link = v["AbstractURL"].as_str().unwrap_or("").to_string();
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

fn dedupe_key(url: &str) -> String {
    let base = url.split('#').next().unwrap_or(url);
    base.trim_end_matches('/').to_ascii_lowercase()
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
    fn strips_html_readably() {
        let t = readable_text(
            "<p>Hello <b>world</b></p><script>evil()</script><style>.x{}</style> bye &amp; thanks",
        );
        assert_eq!(t, "Hello world bye & thanks");
    }
}