# ⚡ NeelSearchEngine

An **unlimited, scraper-powered search engine** written in Rust — built for
humans *and* AI agents. It queries **DuckDuckGo Lite** (phone-friendly, plain
HTML) and **Bing RSS in parallel**, merges everything, and can fetch the full
readable text of any result page. Pair it with an AI key and it answers with
citations too.

No API keys needed for searching. No browser. No rate limits. No fetch limits.

## Features

- 🔎 **Multi-source scraping** — DuckDuckGo Lite (primary) + Bing RSS + Wikipedia API, queried in parallel and merged/deduped
- ✨ **Enrichment** — DuckDuckGo instant answers (`instant` field) + autocomplete suggestions (`/suggest`)
- ♾️ **No limits** — unlimited results per query, unlimited page fetching
- 📄 **Page fetcher** — `GET /page?url=...` returns the full readable text of any page (scripts/styles stripped)
- 🕳️ **Deep mode** — `?deep=N` / `--deep N` fetches the top N result pages and feeds excerpts to the AI
- ⚡ **In-memory cache** — repeat queries answered instantly (`CACHE_TTL`, default 300s)
- 🤖 **AI answers** — optional cited summaries via Google Gemini or any OpenAI-compatible API
- 🧩 **Everything interfaces** — web UI, JSON API (CORS-open), CLI, Rust library, Python wrapper
- 🧪 **Unit tests** — `cargo test` covers every parser
- 🪶 **Tiny stack** — `tiny_http` + `ureq` + `scraper`, single static binary, no database

## Quick start

```bash
cargo build --release
./target/release/neel-search                # web UI on http://127.0.0.1:8080
./target/release/neel-search search "..."   # CLI → JSON (for agents)
./target/release/neel-search page "https://example.com"   # full page text
```

## Environment variables

| Variable | Purpose | Default |
|---|---|---|
| `PORT` | Port to listen on (binds 127.0.0.1 only) | `8080` |
| `MAX_RESULTS` | Optional cap on results per query (`max_scraper` is unlimited without it) | unlimited |
| `CACHE_TTL` | Seconds to cache repeated queries (`0` disables cache) | `300` |
| `DEEP_PAGE_CHARS` | Chars of each page included in deep-mode AI context | `4000` |
| `GEMINI_API_KEY` | Enable Gemini answers | — |
| `GEMINI_MODEL` | Gemini model name | `gemini-2.0-flash` |
| `OPENAI_API_KEY` | Enable OpenAI-compatible answers | — |
| `OPENAI_MODEL` | Model name | `gpt-4o-mini` |
| `OPENAI_BASE_URL` | Base URL for OpenAI-compatible APIs | `https://api.openai.com/v1` |

If no key is set, the engine still works — it just returns scraped results
without the AI answer box.

## Endpoints

| Route | Description |
|---|---|
| `GET /` | Search page |
| `GET /search?q=...` | HTML results + AI answer (supports `&deep=N`) |
| `GET /api/search?q=...` | JSON results + AI answer + instant answer (supports `&deep=N&limit=N`) |
| `GET /page?url=...` | JSON `{url, title, text}` — full readable text of any page |
| `GET /suggest?q=...` | JSON autocomplete suggestions |
| `GET /health` | `{status, version, ai_enabled}` |
| `GET /stats` | `{uptime_seconds, requests, searches, cache_hits, ...}` |

All API responses are CORS-open (`Access-Control-Allow-Origin: *`) for easy browser/app use.

## Use it from your AI/LLM

Instead of `import SearchBot`, it's **`import NeelSearchEngine`**:

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
data = engine.search("latest Rust release")        # unlimited results
page = engine.page(data["results"][0]["url"])      # full page text, no limits
```

```rust
use neel_search::NeelSearchEngine;
let resp = NeelSearchEngine::new().ask("your query")?;
let page = NeelSearchEngine::new().page("https://example.com")?;
```

📜 See [RULES.md](RULES.md) for the identity/config block and the rules AI
agents should follow. Users may pair it with their own AI keys
(`GEMINI_API_KEY` / `OPENAI_API_KEY`) for automatic cited answers.
**No limits are applied — fetching has no cap.**

## How it works

1. `src/search.rs` queries `lite.duckduckgo.com/lite/`,
   `bing.com/search?format=rss` and `en.wikipedia.org/w/api.php` **in parallel
   threads**, parses titles/links/snippets, merges and dedupes — unlimited results.
2. It also implements the page fetcher (raw HTML → readable text), the
   DuckDuckGo instant-answer lookup and autocomplete suggestions.
3. `src/ai.rs` packs the top results (plus deep-mode page excerpts) into a
   prompt and asks Gemini (or an OpenAI-compatible endpoint) for a cited answer.
4. `src/lib.rs` exposes everything as `NeelSearchEngine` with an in-memory
   TTL cache, `neelsearch.py` wraps it for Python, `src/main.rs` wires the
   CLI + server (HTML UI, JSON API, CORS, `/suggest`, `/stats`, `/health`).
   `cargo test` covers every parser.

## Disclaimer

This is a hobby scraper. Be polite: don't hammer search engines with rapid
fire, and respect their terms of service. Scraped layouts can change at any
time — that's the nature of scraping.

## License

MIT