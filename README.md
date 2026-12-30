# ✨ AI Search

A scraper-powered **AI answer engine** written in Rust. Type a question, it
scrapes live web results (DuckDuckGo HTML, with Bing RSS as fallback), then an
LLM turns those results into a short, cited answer. No API keys needed for the
scraping part; no browser, no extension — just a small Rust binary.

## Features

- 🔎 **Live scraping** — queries DuckDuckGo's HTML endpoint, falls back to Bing RSS
- ✨ **AI answers** — optional summarization with citations `[1] [2]` via
  Google Gemini or any OpenAI-compatible API
- 🧩 **JSON API** — built for humans *and* AI agents
- 🪶 **Tiny stack** — `tiny_http` + `ureq` + `scraper`, single static binary, no database

## Quick start

```bash
cargo run --release
# open http://127.0.0.1:8080
```

## Environment variables

| Variable | Purpose | Default |
|---|---|---|
| `PORT` | Port to listen on (binds 127.0.0.1 only) | `8080` |
| `MAX_RESULTS` | `max_scraper` — results returned per query | `10` |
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
| `GET /api/search?q=...` → 400 | Missing `q` |

### API example

```bash
curl "http://127.0.0.1:8080/api/search?q=what+is+the+capital+of+france"
```

```json
{
  "query": "what is the capital of france",
  "count": 10,
  "results": [{ "title": "...", "url": "...", "snippet": "..." }],
  "answer": { "text": "Paris is the capital of France [1].", "provider": "Gemini gemini-2.0-flash" }
}
```

## Use it as a tool for your LLM

SearchBot is designed so AI agents (and the people building them) can plug
it into their own code:

- **CLI** (easiest for agents): `./target/release/ai-search search "your query"` → JSON on stdout
- **Python**: `from searchbot import SearchBot; SearchBot().search("query")`
- **Rust**: use this repo as a dependency and `use ai_search::SearchBot;`
- **HTTP**: `GET /api/search?q=...`

📜 See [RULES.md](RULES.md) for the rules AI agents should follow when using it.
Users may pair it with their own AI keys (`GEMINI_API_KEY` / `OPENAI_API_KEY`)
to get automatic cited answers. No rate limits are applied.

```python
from searchbot import SearchBot

data = SearchBot().search("latest Rust release")
print(data["answer"]["text"] if data["answer"] else data["results"][0]["url"])
```

## How it works

1. `src/search.rs` scrapes `html.duckduckgo.com` with a plain HTTP client and
   parses titles/links/snippets with `scraper`. If that fails, it falls back to
   `bing.com/search?format=rss`.
2. `src/ai.rs` packs the top results into a prompt and asks Gemini (or an
   OpenAI-compatible endpoint) for a concise, cited answer.
3. `src/render.rs` renders a dark-themed results page; `src/main.rs` wires up
   a tiny threaded HTTP server.

## Disclaimer

This is a hobby scraper. Be polite: don't hammer search engines with rapid
fire, and respect their terms of service. Scraped layouts can change at any
time — that's the nature of scraping.

## License

MIT