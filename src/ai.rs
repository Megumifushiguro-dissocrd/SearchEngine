//! AI summarization of scraped results.
//! Supports Google Gemini and any OpenAI-compatible API, auto-detected
//! from environment variables. If neither is configured, the engine
//! simply returns scraped results without an answer.

use crate::search::{self, SearchResult};
use serde_json::json;

const MAX_CONTEXT_RESULTS: usize = 6;
const MAX_SNIPPET_CHARS: usize = 400;

pub fn is_configured() -> bool {
    get_gemini_key().is_some() || get_openai_key().is_some()
}

fn get_gemini_key() -> Option<String> {
    std::env::var("GEMINI_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
}

fn get_openai_key() -> Option<String> {
    std::env::var("OPENAI_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
}

/// Returns `Some((answer_text, provider_label))` when an AI key is set.
pub fn summarize(question: &str, results: &[SearchResult]) -> Option<(String, String)> {
    summarize_with_context(question, results, "")
}

/// Like [`summarize`], but also includes extra live-fetched context
/// (full page excerpts from deep-fetch mode).
pub fn summarize_with_context(
    question: &str,
    results: &[SearchResult],
    extra_context: &str,
) -> Option<(String, String)> {
    let prompt = build_prompt(question, results, extra_context);
    if let Some(key) = get_gemini_key() {
        if let Some(out) = gemini_summarize(&key, &prompt) {
            return Some(out);
        }
    }
    if let Some(key) = get_openai_key() {
        if let Some(out) = openai_summarize(&key, &prompt) {
            return Some(out);
        }
    }
    None
}

fn build_prompt(question: &str, results: &[SearchResult], extra_context: &str) -> String {
    let mut context = String::new();
    for (i, r) in results.iter().take(MAX_CONTEXT_RESULTS).enumerate() {
        let snippet: String = r.snippet.chars().take(MAX_SNIPPET_CHARS).collect();
        context.push_str(&format!(
            "[{}] {}\n{}\n{}\n\n",
            i + 1,
            r.title,
            r.url,
            snippet
        ));
    }
    let extra = if extra_context.is_empty() {
        String::new()
    } else {
        format!("\nFull page excerpts (fetched live):\n{extra_context}")
    };
    format!(
        "You are the answer generator behind a search engine. Answer the user's \
         question directly and concisely (2-6 sentences) using ONLY the supplied \
         web search results and live-fetched page excerpts below. Do not add \
         facts from your own knowledge; if the sources conflict, say so; never \
         invent URLs, titles, quotes, or numbers. Cite sources inline like \
         [1], [2] matching the result numbers. If the sources do not contain \
         the answer, say so briefly.\n\n\
         Question: {question}\n\nWeb search results:\n{context}{extra}"
    )
}

fn gemini_summarize(key: &str, prompt: &str) -> Option<(String, String)> {
    let model = std::env::var("GEMINI_MODEL").unwrap_or_else(|_| "gemini-2.0-flash".to_string());
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
        model, key
    );
    let body = json!({
        "contents": [{ "parts": [{ "text": prompt }] }],
        "generationConfig": { "temperature": 0.2 }
    });
    let resp = search::agent()
        .post(&url)
        .set("Content-Type", "application/json")
        .send_json(body)
        .ok()?;
    let value: serde_json::Value = serde_json::from_str(&resp.into_string().ok()?).ok()?;
    let text = value["candidates"][0]["content"]["parts"][0]["text"]
        .as_str()?
        .trim()
        .to_string();
    if text.is_empty() {
        return None;
    }
    Some((text, format!("Gemini {}", model)))
}

fn openai_summarize(key: &str, prompt: &str) -> Option<(String, String)> {
    let base = std::env::var("OPENAI_BASE_URL")
        .unwrap_or_else(|_| "https://api.openai.com/v1".to_string());
    let model = std::env::var("OPENAI_MODEL").unwrap_or_else(|_| "gpt-4o-mini".to_string());
    let url = format!("{}/chat/completions", base.trim_end_matches('/'));
    let body = json!({
        "model": model,
        "messages": [{ "role": "user", "content": prompt }],
        "temperature": 0.2
    });
    let resp = search::agent()
        .post(&url)
        .set("Authorization", &format!("Bearer {}", key))
        .set("Content-Type", "application/json")
        .send_json(body)
        .ok()?;
    let value: serde_json::Value = serde_json::from_str(&resp.into_string().ok()?).ok()?;
    let text = value["choices"][0]["message"]["content"]
        .as_str()?
        .trim()
        .to_string();
    if text.is_empty() {
        return None;
    }
    Some((text, format!("OpenAI {}", model)))
}
