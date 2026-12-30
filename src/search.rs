//! The scraper: pulls live results from DuckDuckGo's HTML endpoint,
//! with Bing's RSS output as a fallback. No API keys, no browser.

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

/// Search the web. Tries DuckDuckGo HTML first, falls back to Bing RSS.
pub fn web_search(query: &str) -> Result<Vec<SearchResult>, String> {
    let agent = agent();

    let ddg_url = format!(
        "https://html.duckduckgo.com/html/?q={}",
        percent_encode(query)
    );
    if let Ok(html) = fetch(&agent, &ddg_url) {
        let mut results = parse_ddg_html(&html);
        results.truncate(10);
        if !results.is_empty() {
            return Ok(results);
        }
    }

    let bing_url = format!(
        "https://www.bing.com/search?q={}&format=rss",
        percent_encode(query)
    );
    if let Ok(xml) = fetch(&agent, &bing_url) {
        let mut results = parse_bing_rss(&xml);
        results.truncate(10);
        if !results.is_empty() {
            return Ok(results);
        }
    }

    Err("could not fetch results (DuckDuckGo and Bing both failed)".to_string())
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

pub fn parse_ddg_html(page: &str) -> Vec<SearchResult> {
    let doc = Html::parse_document(page);
    let (Ok(result_sel), Ok(title_sel), Ok(snippet_sel)) = (
        Selector::parse(".result"),
        Selector::parse("a.result__a"),
        Selector::parse(".result__snippet"),
    ) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for r in doc.select(&result_sel) {
        let Some(a) = r.select(&title_sel).next() else {
            continue;
        };
        let url = resolve_ddg_href(a.value().attr("href").unwrap_or(""));
        if url.is_empty() || !seen.insert(url.clone()) {
            continue;
        }
        let title = clean_ws(&a.text().collect::<String>());
        let snippet = r
            .select(&snippet_sel)
            .next()
            .map(|s| clean_ws(&s.text().collect::<String>()))
            .unwrap_or_default();
        out.push(SearchResult {
            title,
            url,
            snippet,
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
            });
        }
    }
    out
}