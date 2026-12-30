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
pub mod util;

pub use search::{PageContent, SearchResult};

/// Unlimited scraper-powered search engine.
///
/// Queries DuckDuckGo Lite and Bing in parallel, merges the results,
/// and (when an AI key is configured) generates a cited answer.
pub struct NeelSearchEngine {
    /// 0 = unlimited (default — no limit for fetching). >0 caps results.
    limit: usize,
}

#[derive(serde::Serialize)]
pub struct SearchResponse {
    pub query: String,
    pub count: usize,
    pub results: Vec<SearchResult>,
    pub answer: Option<Answer>,
}

#[derive(serde::Serialize)]
pub struct Answer {
    pub text: String,
    pub provider: String,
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

    /// Scrape + optional AI answer. Missing AI keys never fail the call —
    /// `answer` is simply `None`.
    pub fn ask(&self, query: &str) -> Result<SearchResponse, String> {
        let results = self.search(query)?;
        let answer = ai::summarize(query, &results)
            .map(|(text, provider)| Answer { text, provider });
        Ok(SearchResponse {
            query: query.to_string(),
            count: results.len(),
            results,
            answer,
        })
    }

    /// Fetch the full readable text of any page — no length limit.
    pub fn page(&self, url: &str) -> Result<PageContent, String> {
        search::fetch_page(&search::agent(), url)
    }
}