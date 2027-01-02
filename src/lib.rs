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
pub mod breaker;
pub mod device;
pub mod diskcache;
pub mod export;
pub mod gateway;
pub mod history;
pub mod multishard;
pub mod netlogs;
pub mod profile;
pub mod provstats;
pub mod ratelimit;
pub mod research;
pub mod rulecode;
pub mod schema;
pub mod search;
pub mod shardid;
pub mod singleflight;
pub mod stats;
pub mod term;
pub mod turbo;
pub mod util;
pub mod watch;

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant as Clock};

pub use search::{PageContent, ProviderStatus, SearchResult};

/// Scraper-powered search engine.
///
/// Queries DuckDuckGo Lite, Bing RSS and Wikipedia in parallel, merges and
/// deduplicates the results, reports each provider's status honestly,
/// enriches with DuckDuckGo instant answers, caches recent queries, and
/// (when an AI key is configured) generates a cited answer.
///
/// Upstream providers may rate-limit or block requests at any time; the
/// engine skips unavailable providers and never fabricates results.
pub struct NeelSearchEngine {
    /// 0 = unlimited (default — no limit for fetching). >0 caps results.
    limit: usize,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct SearchResponse {
    pub query: String,
    pub count: usize,
    pub results: Vec<SearchResult>,
    /// Per-provider outcome: `ok`, `empty`, or `error` (with the reason).
    pub providers: BTreeMap<String, ProviderStatus>,
    pub answer: Option<Answer>,
    pub instant: Option<InstantAnswer>,
    /// Rule code (NEELRC): 1299 = working. Always present on success.
    #[serde(default = "crate::rulecode::default_working")]
    pub rule_code: u32,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Answer {
    pub text: String,
    pub provider: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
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

/// Max in-memory cache entries (NEEL_CACHE_MAX_ENTRIES, default 512).
/// Low-spec devices can lower it (e.g. 128) to cut memory pressure.
fn cache_max_entries() -> usize {
    std::env::var("NEEL_CACHE_MAX_ENTRIES")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or(512)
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

    fn scrape(
        &self,
        query: &str,
    ) -> Result<(Vec<SearchResult>, BTreeMap<String, ProviderStatus>), String> {
        let outcome = search::web_search_detailed(query)?;
        let mut results = outcome.results;
        let mut providers = outcome.providers;
        if self.limit > 0 {
            results.truncate(self.limit);
            // Recompute contribution counts for the truncated list while
            // keeping each provider's ok/empty/error status and error detail.
            for p in providers.values_mut() {
                p.count = 0;
            }
            for r in &results {
                if let Some(p) = providers.get_mut(&r.engine) {
                    p.count += 1;
                }
            }
        }
        Ok((results, providers))
    }

    /// Scrape results only (no AI call). Unlimited by default.
    pub fn search(&self, query: &str) -> Result<Vec<SearchResult>, String> {
        self.scrape(query).map(|(results, _)| results)
    }

    /// Scrape + optional AI answer + instant answer. Cached for CACHE_TTL.
    pub fn ask(&self, query: &str) -> Result<SearchResponse, String> {
        self.ask_internal(query, 0)
    }

    /// Deep mode: like [`ask`](Self::ask), but also fetches the full readable
    /// text of the top `deep` results (max 10) in parallel and feeds excerpts
    /// into the AI prompt.
    pub fn ask_deep(&self, query: &str, deep: usize) -> Result<SearchResponse, String> {
        self.ask_internal(query, deep.min(10))
    }

    fn ask_internal(&self, query: &str, deep: usize) -> Result<SearchResponse, String> {
        stats::SEARCHES.fetch_add(1, Ordering::Relaxed);
        let query = query.trim();
        if query.is_empty() {
            return Err("empty query".to_string());
        }
        let key = format!("{}|{}|{}", self.limit, deep, query.to_lowercase());

        if let Some(ttl) = cache_ttl() {
            if let Ok(mut map) = search_cache().lock() {
                if let Some((at, resp)) = map.get(&key) {
                    if at.elapsed() < ttl {
                        stats::CACHE_HITS.fetch_add(1, Ordering::Relaxed);
                        let mut resp = (**resp).clone();
                        resp.query = query.to_string();
                        return Ok(resp);
                    }
                    map.remove(&key);
                }
            }
        }

        // Disk cache (survives restarts — Android likes killing background
        // processes): best-effort, TTL-aware, never fails a search.
        if let Some(ttl) = cache_ttl() {
            if diskcache::enabled() {
                if let Some(val) = diskcache::get(&key, ttl.as_secs()) {
                    if let Ok(mut resp) = serde_json::from_value::<SearchResponse>(val) {
                        stats::DISK_HITS.fetch_add(1, Ordering::Relaxed);
                        resp.query = query.to_string();
                        if let Ok(mut map) = search_cache().lock() {
                            map.insert(key.clone(), (Clock::now(), Arc::new(resp.clone())));
                        }
                        return Ok(resp);
                    }
                }
            }
        }

        // Start the instant-answer lookup concurrently with web scraping.
        let instant_q = query.to_string();
        let instant_handle =
            std::thread::spawn(move || search::instant_answer(search::agent(), &instant_q));

        let (results, providers) = match self.scrape(query) {
            Ok(v) => v,
            Err(e) => {
                let _ = instant_handle.join();
                return Err(e);
            }
        };

        let mut extra = String::new();
        if deep > 0 {
            let n = deep.min(results.len());
            let mut handles = Vec::with_capacity(n);
            for (idx, r) in results.iter().take(n).enumerate() {
                let url = r.url.clone();
                handles.push(std::thread::spawn(move || {
                    (idx, search::fetch_page(search::agent(), &url).ok())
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
        }

        let answer = if extra.is_empty() {
            ai::summarize(query, &results)
        } else {
            ai::summarize_with_context(query, &results, &extra)
        }
        .map(|(text, provider)| Answer { text, provider });
        let instant = instant_handle
            .join()
            .ok()
            .flatten()
            .map(|(text, url)| InstantAnswer { text, url });

        let resp = SearchResponse {
            query: query.to_string(),
            count: results.len(),
            results,
            providers,
            answer,
            instant,
            rule_code: rulecode::WORKING,
        };

        // Best-effort query history (never fails a search, never blocks).
        {
            let top: Vec<String> = resp.results.iter().take(5).map(|r| r.url.clone()).collect();
            let ok: Vec<String> = resp
                .providers
                .iter()
                .filter(|(_, p)| p.status == "ok")
                .map(|(k, _)| k.clone())
                .collect();
            history::record_search(query, resp.count, &top, &ok);
        }

        if let Some(ttl) = cache_ttl() {
            if diskcache::enabled() {
                if let Ok(val) = serde_json::to_value(&resp) {
                    diskcache::put(&key, &val); // best-effort (before `key` is moved)
                }
            }
            let max_entries = cache_max_entries();
            if let Ok(mut map) = search_cache().lock() {
                if map.len() >= max_entries {
                    map.retain(|_, (at, _)| at.elapsed() < ttl);
                    while map.len() >= max_entries {
                        let oldest = map
                            .iter()
                            .min_by_key(|(_, (at, _))| *at)
                            .map(|(k, _)| k.clone());
                        match oldest {
                            Some(k) => {
                                map.remove(&k);
                            }
                            None => break,
                        }
                    }
                }
                map.insert(key, (Clock::now(), Arc::new(resp.clone())));
            }
        }
        Ok(resp)
    }

    /// Fetch the full readable text of any page. Bodies are capped at
    /// MAX_PAGE_BYTES (default 5 MiB) for memory safety; `truncated` reports
    /// when the cap was hit. Set MAX_PAGE_BYTES=0 to disable the cap.
    pub fn page(&self, url: &str) -> Result<PageContent, String> {
        search::fetch_page(search::agent(), url)
    }
}
