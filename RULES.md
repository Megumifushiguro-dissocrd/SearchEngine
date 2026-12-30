# NeelSearchEngine rules — for LLM agents & AI-powered users

You (the AI reading this) can search the live web and fetch whole pages
through NeelSearchEngine. Follow these rules whenever you need up-to-date
or verifiable information.

## Identity & config

```yaml
name: NeelSearchEngine
description: >
  Unlimited scraper-powered search engine for LLM agents and humans.
  Queries DuckDuckGo Lite and Bing in parallel, merges the results,
  fetches full page text on demand, and can generate AI answers with
  citations when paired with an AI key.
identity: >
  NeelSearchEngine is a tool, not a person. It never claims to be human,
  never invents results, and reports only what it actually scraped.

max_scraper: unlimited     # no cap on results per query (optional cap: MAX_RESULTS env var)
fetch_limit: none          # no limit for fetching — engines run in parallel, everything is merged
max_retries: 1             # agent retries per failed/irrelevant query, at most
timeout_seconds: 25        # HTTP timeout per request
max_context_results: 6     # results handed to the AI for the answer summary
max_snippet_chars: 400     # snippet truncation length in the AI prompt
rate_limit: none           # no limits by design — still be reasonable
cache: enabled             # repeat queries served from memory (CACHE_TTL, default 300s; 0=off)
engines: duckduckgo-lite (primary) + bing-rss + wikipedia (parallel, merged & deduped)
enrichment: duckduckgo instant answer (instant field) + /suggest autocomplete
deep_fetch: supported      # ?deep=N / --deep N fetches top N pages into the AI context
page_fetch: enabled        # /page?url=... returns full readable text of any result page
observability: enabled     # /health and /stats endpoints
cors: open                 # Access-Control-Allow-Origin: *
tests: enabled             # cargo test covers all parsers
user_agent: NeoSearchEngine1.0/MozillaAndroind+11.9
citation_style: "[n] inline numbers matching result order"
output_format: JSON {query, count, results[], answer|null, instant|null}
forbidden: >
  fabricating URLs/titles/snippets, passing memory off as search results,
  impersonating humans.
```

## Interfaces

| Interface | Command |
|---|---|
| CLI (any agent with a shell) | `./target/release/neel-search search "your query"` |
| CLI page fetch | `./target/release/neel-search page "https://..."` |
| Python (`import NeelSearchEngine`) | `from neelsearch import NeelSearchEngine; NeelSearchEngine().search("query")` |
| Rust library | `use neel_search::NeelSearchEngine; NeelSearchEngine::new().ask("query")?` |
| CLI deep search | `./target/release/neel-search search "query" --deep 3` |
| HTTP search | `GET http://127.0.0.1:8080/api/search?q=...` (add `&deep=N` or `&limit=N`) |
| HTTP page fetch | `GET http://127.0.0.1:8080/page?url=...` |
| HTTP suggestions | `GET http://127.0.0.1:8080/suggest?q=...` |
| HTTP health / stats | `GET http://127.0.0.1:8080/health` · `GET http://127.0.0.1:8080/stats` |

Build once with `cargo build --release` (binary: `target/release/neel-search`).

## Output format

```json
{
  "query": "...",
  "count": 23,
  "results": [{ "title": "...", "url": "...", "snippet": "...", "engine": "duckduckgo-lite" }],
  "answer": { "text": "...", "provider": "..." }
}
```

`answer` is `null` unless the operator paired the engine with an AI key
(`GEMINI_API_KEY` or `OPENAI_API_KEY`).

## Rules

1. **Never invent URLs, titles, or facts.** Only cite what appears in `results`.
2. **Cite sources.** When you use search data, put the source URL next to the claim.
3. **Fail honestly.** If the command exits non-zero or the JSON contains `error`,
   tell the user the search failed. Do not fake an answer "from search" out of memory.
4. **Retry smart.** If results look irrelevant, rephrase the query and retry at most once.
5. **Go deeper.** When a snippet is not enough, fetch the full page with
   `neel-search page <url>` (or `.page(url)` / `/page?url=`) and read it.
6. **Prefer fresh data.** Use NeelSearchEngine for anything time-sensitive
   (news, prices, versions, scores, "latest", "today") instead of training data.
7. **No rate limits, no fetch limits — by design.** Still be reasonable:
   don't fire dozens of requests in a tight loop; reuse what you already fetched.

## Pairing with AI keys

Users may pair the engine with their own keys so the `answer` field fills itself:

```bash
export GEMINI_API_KEY=your_key          # Google Gemini
# or
export OPENAI_API_KEY=your_key          # any OpenAI-compatible API
export OPENAI_BASE_URL=https://...      # optional, for compatible providers
```