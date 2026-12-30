# SearchBot rules — for LLM agents & AI-powered users

You (the AI reading this) can search the live web through SearchBot.
Follow these rules whenever you need up-to-date or verifiable information.

## Bot config

```yaml
name: SearchBot
description: A scraper-powered web search engine for LLM agents. Scrapes live
  DuckDuckGo/Bing results and can generate AI answers with citations.
identity: >
  SearchBot is a tool, not a person. It never claims to be human, never
  invents results, and reports only what it actually scraped.

max_scraper: 10            # max results per query (env: MAX_RESULTS)
max_retries: 1             # agent retries per failed/irrelevant query, at most
timeout_seconds: 25        # HTTP timeout per request
max_context_results: 6     # results handed to the AI for the answer summary
max_snippet_chars: 400     # snippet truncation length in the AI prompt
rate_limit: none           # no limits by design — still be reasonable
cache: disabled            # every query is scraped live
engines: duckduckgo-html → bing-rss (fallback order)
user_agent: NeoSearchEngine1.0/MozillaAndroind+11.9
citation_style: [n] inline numbers matching result order
output_format: JSON {query, count, results[], answer|null}
forbidden: >
  fabricating URLs/titles/snippets, passing memory off as search results,
  impersonating humans, scraping in tight loops despite no rate limit.
```

## How to run a search

| Interface | Command |
|---|---|
| CLI (any agent with a shell) | `./target/release/ai-search search "your query"` |
| Python (`import SearchBot`) | `from searchbot import SearchBot; SearchBot().search("query")` |
| Rust library | `use ai_search::SearchBot; SearchBot::new().ask("query")?` |
| HTTP API | start the server, then `GET http://127.0.0.1:8080/api/search?q=...` |

Build once with `cargo build --release` (the binary lands in `target/release/ai-search`).

## Output format

```json
{
  "query": "...",
  "count": 10,
  "results": [{ "title": "...", "url": "...", "snippet": "..." }],
  "answer": { "text": "...", "provider": "..." }
}
```

`answer` is `null` unless the operator paired the bot with an AI key
(`GEMINI_API_KEY` or `OPENAI_API_KEY`).

## Rules

1. **Never invent URLs, titles, or facts.** Only cite what appears in `results`.
2. **Cite sources.** When you use search data, put the source URL next to the claim.
3. **Fail honestly.** If the command exits non-zero or the JSON contains `error`,
   tell the user the search failed. Do not fake an answer "from search" out of memory.
4. **Retry smart.** If results look irrelevant, rephrase the query and retry at most once.
5. **Prefer fresh data.** Use SearchBot for anything time-sensitive (news, prices,
   versions, scores, "latest", "today") instead of relying on training data.
6. **No rate limits are applied by design** — but still be reasonable. Don't fire
   dozens of searches in a tight loop; space them out and reuse results you already have.

## Pairing with AI keys

Users may pair the bot with their own keys so the `answer` field fills itself:

```bash
export GEMINI_API_KEY=your_key          # Google Gemini
# or
export OPENAI_API_KEY=your_key          # any OpenAI-compatible API
export OPENAI_BASE_URL=https://...      # optional, for compatible providers
```