//! Research pipeline: topic -> live search -> parallel page fetch -> cited digest.
//!
//! One call turns a topic into a research digest: the engine searches all
//! providers, fetches the top result pages IN PARALLEL (reusing the turbo
//! thread pool), and assembles a cited digest (JSON or Markdown). Page
//! fetches are honest: failures are reported per source, never invented.

use crate::search::{self, ProviderStatus, SearchResult};
use crate::turbo;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Max pages fetched per research run.
pub const MAX_PAGES: usize = 10;
/// Default per-page excerpt size (characters).
pub const DEFAULT_CHARS: usize = 4000;

/// Research tunables.
#[derive(Clone, Debug)]
pub struct ResearchOptions {
    /// Top results in the digest; each gets a page fetch. 0 = snippet-only
    /// digest of the top 5 (no fetches). Clamped 0..=MAX_PAGES.
    pub pages: usize,
    /// Per-page excerpt size in characters (unicode-safe). Clamped 200..=20000.
    pub chars: usize,
    /// "json" (default) or "md".
    pub format: String,
}

impl Default for ResearchOptions {
    fn default() -> Self {
        Self {
            pages: 3,
            chars: DEFAULT_CHARS,
            format: "json".to_string(),
        }
    }
}

impl ResearchOptions {
    /// Clamp everything into safe ranges (pure).
    pub fn clamp(&mut self) {
        self.pages = self.pages.min(MAX_PAGES);
        self.chars = self.chars.clamp(200, 20_000);
        if self.format != "md" {
            self.format = "json".to_string();
        }
    }
}

/// How many results go into the digest and how many get page fetches (pure).
pub fn plan(pages: usize, results_len: usize) -> (usize, usize) {
    if pages == 0 {
        (results_len.min(5), 0)
    } else {
        (pages.min(results_len), pages.min(results_len))
    }
}

/// Unicode-safe excerpt (pure).
pub fn excerpt(text: &str, chars: usize) -> String {
    text.chars().take(chars).collect()
}

fn r4(x: f64) -> f64 {
    (x * 10000.0).round() / 10000.0
}

fn providers_json(providers: &BTreeMap<String, ProviderStatus>) -> Value {
    json!(providers
        .iter()
        .map(|(k, st)| {
            (
                k.clone(),
                json!({"status": st.status, "count": st.count, "error": st.error}),
            )
        })
        .collect::<BTreeMap<_, _>>())
}

/// Render the Markdown digest from assembled sources + stats (pure).
pub fn render_markdown(topic: &str, sources: &[Value], stats: &Value) -> String {
    let mut out = format!("# Research digest: {topic}\n\n");
    out.push_str(&format!(
        "_{} sources · {} pages fetched · {} fetch failed(s) · {}s · \
         live providers, nothing invented_\n\n",
        sources.len(),
        stats["pages_ok"].as_u64().unwrap_or(0),
        stats["pages_failed"].as_u64().unwrap_or(0),
        stats["wall_seconds"].as_f64().unwrap_or(0.0),
    ));
    for s in sources {
        let n = s["n"].as_u64().unwrap_or(0);
        out.push_str(&format!(
            "## [{n}] {}\n\n",
            s["title"].as_str().unwrap_or("(untitled)")
        ));
        out.push_str(&format!(
            "- url: {}\n- engine: {}\n",
            s["url"].as_str().unwrap_or(""),
            s["engine"].as_str().unwrap_or("")
        ));
        if let Some(sn) = s["snippet"].as_str() {
            if !sn.is_empty() {
                out.push_str(&format!("- snippet: {sn}\n"));
            }
        }
        if let Some(p) = s.get("page").filter(|p| !p.is_null()) {
            match p.get("ok").and_then(|v| v.as_bool()) {
                Some(true) => {
                    let ptitle = p["title"].as_str().unwrap_or("");
                    let ex = p["excerpt"].as_str().unwrap_or("");
                    out.push_str(&format!(
                        "\n**Page: {ptitle}**\n\n> {}\n",
                        ex.replace('\n', "\n> ")
                    ));
                }
                Some(false) => {
                    let err = p["error"].as_str().unwrap_or("unknown error");
                    out.push_str(&format!("\n_Page fetch failed: {err}_\n"));
                }
                _ => out.push_str("\n_(page status unknown)_\n"),
            }
        } else {
            out.push_str("\n_(snippet only — page not fetched)_\n");
        }
        out.push('\n');
    }
    out
}

/// Run the research pipeline and return the JSON digest (`neel-research/v1`).
pub fn research_json(topic: &str, opts: &ResearchOptions) -> Result<Value, String> {
    let topic = topic.trim();
    if topic.is_empty() {
        return Err("empty topic".to_string());
    }
    let mut opts = opts.clone();
    opts.clamp();
    let t0 = Instant::now();
    let outcome = search::web_search_detailed(topic)?;
    let results = outcome.results;
    let (include, fetch_count) = plan(opts.pages, results.len());
    let to_fetch: Vec<SearchResult> = results[..fetch_count].to_vec();
    let threads = fetch_count.clamp(1, 4);
    let fetched: Vec<(Result<search::PageContent, String>, Duration)> =
        turbo::run_pool(to_fetch, threads, |_idx, r| {
            let t = Instant::now();
            let res = search::fetch_page(search::agent(), &r.url);
            (res, t.elapsed())
        });
    let mut sources: Vec<Value> = Vec::with_capacity(include);
    let mut pages_ok = 0usize;
    let mut pages_failed = 0usize;
    for (i, r) in results[..include].iter().enumerate() {
        let mut src = json!({
            "n": i + 1,
            "title": r.title,
            "url": r.url,
            "snippet": r.snippet,
            "engine": r.engine,
        });
        if i < fetched.len() {
            match &fetched[i].0 {
                Ok(page) => {
                    pages_ok += 1;
                    let ex = excerpt(&page.text, opts.chars);
                    src["page"] = json!({
                        "ok": true,
                        "title": page.title,
                        "url": page.url,
                        "excerpt": ex,
                        "excerpt_chars": ex.chars().count(),
                        "truncated": page.truncated,
                        "elapsed_s": r4(fetched[i].1.as_secs_f64()),
                    });
                }
                Err(e) => {
                    pages_failed += 1;
                    src["page"] = json!({"ok": false, "error": e});
                }
            }
        } else {
            src["page"] = Value::Null;
        }
        sources.push(src);
    }
    let wall = t0.elapsed();
    let stats = json!({
        "wall_seconds": r4(wall.as_secs_f64()),
        "sources": sources.len(),
        "pages_fetched": fetch_count,
        "pages_ok": pages_ok,
        "pages_failed": pages_failed,
        "providers": providers_json(&outcome.providers),
    });
    let report = json!({
        "schema": "neel-research/v1",
        "rule_code": crate::rulecode::WORKING,
        "topic": topic,
        "pages": opts.pages,
        "chars": opts.chars,
        "count": sources.len(),
        "sources": sources,
        "stats": stats,
    });
    // Best-effort history (never fails a run).
    crate::history::record_research(topic, sources.len());
    Ok(report)
}

/// Run the research pipeline and render the raw Markdown digest.
pub fn research_markdown(topic: &str, opts: &ResearchOptions) -> Result<String, String> {
    let report = research_json(topic, opts)?;
    let sources = report["sources"].as_array().cloned().unwrap_or_default();
    let stats = report["stats"].clone();
    Ok(render_markdown(topic.trim(), &sources, &stats))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_normalizes_options() {
        let mut o = ResearchOptions {
            pages: 99,
            chars: 1,
            format: "xml".into(),
        };
        o.clamp();
        assert_eq!(o.pages, MAX_PAGES);
        assert_eq!(o.chars, 200);
        assert_eq!(o.format, "json");
        let mut m = ResearchOptions {
            pages: 3,
            chars: 999_999,
            format: "md".into(),
        };
        m.clamp();
        assert_eq!(m.chars, 20_000);
        assert_eq!(m.format, "md");
    }

    #[test]
    fn plan_controls_include_and_fetch() {
        assert_eq!(plan(0, 12), (5, 0)); // snippet-only top 5, no fetches
        assert_eq!(plan(3, 12), (3, 3)); // normal
        assert_eq!(plan(10, 4), (4, 4)); // fewer results than pages
    }

    #[test]
    fn excerpt_is_unicode_safe() {
        assert_eq!(excerpt("héllo wörld", 5), "héllo");
        assert_eq!(excerpt("abc", 10), "abc");
    }

    #[test]
    fn markdown_renders_citations_failures_and_snippets() {
        let sources = vec![
            json!({"n": 1, "title": "Good Page", "url": "https://g.example",
                   "engine": "duckduckgo-lite", "snippet": "sn1",
                   "page": {"ok": true, "title": "Good Page", "excerpt": "line1\nline2"}}),
            json!({"n": 2, "title": "Bad Fetch", "url": "https://b.example",
                   "engine": "bing-rss", "snippet": "",
                   "page": {"ok": false, "error": "connection timed out"}}),
            json!({"n": 3, "title": "No Fetch", "url": "https://n.example",
                   "engine": "wikipedia", "snippet": "sn3", "page": null}),
        ];
        let stats = json!({"pages_ok": 1, "pages_failed": 1, "wall_seconds": 1.5});
        let md = render_markdown("test topic", &sources, &stats);
        assert!(md.contains("# Research digest: test topic"), "{md}");
        assert!(md.contains("## [1] Good Page"), "{md}");
        assert!(md.contains("**Page: Good Page**"), "{md}");
        assert!(md.contains("> line1\n> line2"), "{md}");
        assert!(
            md.contains("_Page fetch failed: connection timed out_"),
            "{md}"
        );
        assert!(md.contains("_(snippet only — page not fetched)_"), "{md}");
        assert!(md.contains("## [3] No Fetch"), "{md}");
    }

    #[test]
    fn empty_topic_is_an_honest_error() {
        let err = research_json("   ", &ResearchOptions::default()).unwrap_err();
        assert!(err.contains("empty topic"), "{err}");
    }
}
