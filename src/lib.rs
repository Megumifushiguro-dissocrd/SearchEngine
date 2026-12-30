//! AI Search library interface.
//!
//! Rust users and AI agents can build against this crate:
//!
//! ```no_run
//! use ai_search::SearchBot;
//! let resp = SearchBot::new().ask("who won the match?").unwrap();
//! for r in resp.results {
//!     println!("{} — {}", r.title, r.url);
//! }
//! ```
//!
//! See RULES.md for how LLM agents should drive it via the CLI.

pub mod ai;
pub mod search;
pub mod util;

pub use search::SearchResult;

/// High-level search bot: scrapes live web results and, when an AI key is
/// configured (GEMINI_API_KEY / OPENAI_API_KEY), generates a cited answer.
pub struct SearchBot {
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

impl Default for SearchBot {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchBot {
    pub fn new() -> Self {
        // max_scraper from RULES.md — override with MAX_RESULTS env var.
        let limit = std::env::var("MAX_RESULTS")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .filter(|n| *n > 0)
            .unwrap_or(10);
        Self { limit }
    }

    /// Cap how many scraped results are returned per query.
    pub fn with_limit(mut self, n: usize) -> Self {
        self.limit = n;
        self
    }

    /// Scrape results only (no AI call).
    pub fn search(&self, query: &str) -> Result<Vec<SearchResult>, String> {
        let mut results = search::web_search(query)?;
        results.truncate(self.limit);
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
}