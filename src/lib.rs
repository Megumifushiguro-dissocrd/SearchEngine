//! NeelSearchEngine — library interface.
//!
//! Rust users and AI agents build against this crate:
//!
//! ```no_run
//! use neel_search::NeelSearchEngine;
//!
//! let engine = NeelSearchEngine::new();
//! let resp = engine.ask("who is Neel?").unwrap();
//! for r in resp.results {
//!     println!("{} — {}", r.title, r.url);
//! }
//! let page = engine.page("https://example.com").unwrap();
//! ```
//!
//! See RULES.md for how LLM agents should drive it via the CLI.

pub mod ai;
pub mod search;
pub mod stats;
pub mod util;

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant as Clock};

pub use search::{PageContent, SearchResult};

/// Unlimited scraper-powered search engine.
///
/// Queries DuckDuckGo Lite, Bing and Wikipedia in parallel, merges the
/// results, enriches them with DuckDuckGo instant answers, caches recent
/// queries, and (when an AI key is configured) generates a cited answer.
pub struct NeelSearchEngine {
    /// 0 = unlimited (default — no limit for fetching). >0 caps results.
    limit: usize,
}

#[derive(Clone, serde::Serialize)]
pub struct SearchResponse {
    pub query: String,
    pub count: usize,
    pub results: Vec<SearchResult>,
    pub answer: Option<Answer>,
    pub instant: Option<InstantAnswer>,
}

#[derive(Clone, serde::Serialize)]
pub struct Answer {
    pub text: String,
    pub provider: String,
}

#[derive(Clone, serde::Serialize)]
pub struct InstantAnswer {
    pub text: String,
    pub url: String,
}

type SearchCache = Mutex<HashMap<String, (Clock, Arc<SearchResponse>)>>;

fn search_cache() -> &'static SearchCache {
    static CACHE: OnceLock<SearchCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// CACHE_TTL seconds (default 300). 0 disables the cache.
fn cache_ttl() -> Option<Duration> {
    let secs = std::env::var("CACHE_TTL")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(300);
    (secs > 0).then(|| Duration::from_secs(secs))
}

fn deep_page_chars() -> usize {
    std::env::var("DEEP_PAGE_CHARS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(4000)
}

impl Default for NeelSearchEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl NeelSearchEngine {
    /// `max_scraper` from RULES.md is *unlimited* by default.
    /// Set MAX_RESULTS env var (or use [`with_limit`](Self::with_limit))
    /// only if you explicitly want a cap.
    pub fn new() -> Self {
        let limit = std::env::var("MAX_RESULTS")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        Self { limit }
    }

    pub fn with_limit(mut self, n: usize) -> Self {
        self.limit = n;
        self
    }

    /// Scrape results only (no AI call). Unlimited by default.
    pub fn search(&self, query: &str) -> Result<Vec<SearchResult>, String> {
        let mut results = search::web_search(query)?;
        if self.limit > 0 {
            results.truncate(self.limit);
        }
        Ok(results)
    }

    /// Scrape + optional AI answer + instant answer. Cached for CACHE_TTL.
    pub fn ask(&self, query: &str) -> Result<SearchResponse, String> {
        stats::SEARCHES.fetch_add(1, Ordering::Relaxed);
        let key = format!("{}|{}", self.limit, query.trim().to_lowercase());

        if let Some(ttl) = cache_ttl() {
            if let Ok(map) = search_cache().lock() {
                if let Some((at, resp)) = map.get(&key) {
                    if at.elapsed() < ttl {
                        stats::CACHE_HITS.fetch_add(1, Ordering::Relaxed);
                        return Ok((**resp).clone());
                    }
                }
            }
        }

        let results = self.search(query)?;
        let answer = ai::summarize(query, &results)
            .map(|(text, provider)| Answer { text, provider });
        let instant = search::instant_answer(&search::agent(), query)
            .map(|(text, url)| InstantAnswer { text, url });
        let resp = SearchResponse {
            query: query.to_string(),
            count: results.len(),
            results,
            answer,
            instant,
        };

        if let Some(ttl) = cache_ttl() {
            if let Ok(mut map) = search_cache().lock() {
                if map.len() > 512 {
                    map.retain(|_, (at, _)| at.elapsed() < ttl);
                }
                map.insert(key, (Clock::now(), Arc::new(resp.clone())));
            }
        }
        Ok(resp)
    }

    /// Deep mode: like [`ask`](Self::ask), but also fetches the full readable
    /// text of the top `deep` results (max 10) in parallel and feeds excerpts
    /// into the AI prompt.
    pub fn ask_deep(&self, query: &str, deep: usize) -> Result<SearchResponse, String> {
        stats::SEARCHES.fetch_add(1, Ordering::Relaxed);
        let results = self.search(query)?;
        let n = deep.min(10).min(results.len());

        let mut handles = Vec::new();
        for (idx, r) in results.iter().take(n).enumerate() {
            let url = r.url.clone();
            handles.push(std::thread::spawn(move || {
                let agent = search::agent();
                (idx, search::fetch_page(&agent, &url).ok())
            }));
        }

        let mut pages: Vec<(usize, PageContent)> = Vec::new();
        for h in handles {
            if let Ok((idx, Some(page))) = h.join() {
                pages.push((idx, page));
            }
        }
        pages.sort_by_key(|(idx, _)| *idx);

        let max_chars = deep_page_chars();
        let mut extra = String::new();
        for (idx, page) in &pages {
            let excerpt: String = page.text.chars().take(max_chars).collect();
            extra.push_str(&format!(
                "--- Full page [{}] {} ({})\n{}\n\n",
                idx + 1,
                page.title,
                page.url,
                excerpt
            ));
        }

        let answer = if extra.is_empty() {
            ai::summarize(query, &results)
        } else {
            ai::summarize_with_context(query, &results, &extra)
        }
        .map(|(text, provider)| Answer { text, provider });
        let instant = search::instant_answer(&search::agent(), query)
            .map(|(text, url)| InstantAnswer { text, url });

        Ok(SearchResponse {
            query: query.to_string(),
            count: results.len(),
            results,
            answer,
            instant,
        })
    }

    /// Fetch the full readable text of any page — no length limit.
    pub fn page(&self, url: &str) -> Result<PageContent, String> {
        search::fetch_page(&search::agent(), url)
    }
}