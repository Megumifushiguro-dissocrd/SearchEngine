# ⚡ NeelSearchEngine

An **unlimited, scraper-powered search engine** written in Rust — built for
humans *and* AI agents. It queries **DuckDuckGo Lite** (phone-friendly, plain
HTML) and **Bing RSS in parallel**, merges everything, and can fetch the full
readable text of any result page. Pair it with an AI key and it answers with
citations too.

No API keys needed for searching. No browser. No rate limits. No fetch limits.

## Features

- 🔎 **Dual-engine scraping** — DuckDuckGo Lite (primary) + Bing RSS, queried in parallel and merged/deduped
- ♾️ **No limits** — unlimited results per query, unlimited page fetching
- 📄 **Page fetcher** — `GET /page?url=...` returns the full readable text of any page (scripts/styles stripped)
- ✨ **AI answers** — optional cited summaries via Google Gemini or any OpenAI-compatible API
- 🧩 **Everything interfaces** — web UI, JSON API, CLI, Rust library, Python wrapper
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
| `GET /search?q=...` | HTML results + AI answer |
| `GET /api/search?q=...` | JSON results + AI answer |
| `GET /page?url=...` | JSON `{url, title, text}` — full readable text of any page |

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

1. `src/search.rs` queries `lite.duckduckgo.com/lite/` and
   `bing.com/search?format=rss` **in parallel threads**, parses titles/links/
   snippets with `scraper`, merges and dedupes — unlimited results.
2. `src/search.rs` also implements the page fetcher: raw HTML → readable text.
3. `src/ai.rs` packs the top results into a prompt and asks Gemini (or an
   OpenAI-compatible endpoint) for a concise, cited answer.
4. `src/lib.rs` exposes everything as `NeelSearchEngine` (Rust lib),
   `neelsearch.py` wraps it for Python, `src/main.rs` wires the CLI + server.

## Disclaimer

This is a hobby scraper. Be polite: don't hammer search engines with rapid
fire, and respect their terms of service. Scraped layouts can change at any
time — that's the nature of scraping.

## License

MIT