# NeelSearchEngine v0.2.8 — BEFORE

> **State of the engine at tag `v0.2.8`** (released 2026-12-30, the version
> that was live on PyPI before the 0.2.9 mega-batch). This file is the
> baseline snapshot for BOTH later releases — see **after.md** for the
> current state (v0.3.0) and the item-by-item diffs (D1–D40 for
> v0.2.8→v0.2.9, D41–D56 for v0.2.9→v0.3.0), and **table.md** for the
> 3-way visual comparison (v0.2.8 / v0.2.9 / v0.3.0).

---

## 1. Identity

| | |
|---|---|
| Version | **0.2.8** |
| Released | 2026-12-30 (CI run 52825762364, all jobs green) |
| PyPI | `pip install NeelSearchEngine` → 0.2.8 |
| Binary | `neel-search` ~**3.87 MB**, stripped |
| Tag | `v0.2.8` |

## 2. What the engine IS (one paragraph)

A native Rust scraper-powered search engine for humans and AI agents. It
queries DuckDuckGo Lite + Bing RSS + Wikipedia API in parallel, merges and
dedupes results by normalized URL, reports per-provider honesty
(`ok`/`empty`/`error`), optionally adds AI-cited answers (Gemini /
OpenAI-compatible), and exposes everything through a web UI, JSON HTTP API,
native CLI, Rust library, and thin Python wrappers. No database, no
artificial result limits, single small binary.

## 3. Feature set (what worked)

- **Multi-source scraping** — DDG Lite + Bing RSS + Wikipedia API, parallel
  fan-out, merge/dedupe by normalized URL, per-result `engine` labels
- **Honest provider status** — `providers: {name: {status, count, error?}}`
  with DDG anti-bot challenge detection
- **Enrichment** — DDG instant answers + autocomplete (`/suggest`), fetched
  concurrently with web results
- **No artificial limits** — unlimited results by default (optional
  `MAX_RESULTS`); 5 MiB page body cap (`MAX_PAGE_BYTES`)
- **Page fetcher** — `GET /page?url=...` → `{url, title, text, truncated}`
- **Deep mode** — `--deep N` / `?deep=N` fetches top N pages into AI context
- **AI answers** — optional cited summaries (Gemini / OpenAI-compatible)
- **In-memory cache ONLY** — repeat queries cached for `CACHE_TTL` (300s),
  bounded to 512 entries, **lost completely on restart**
- **Turbo batch** — `run_pool` thread pool, cross-query ranking, latency
  percentiles, throughput (`neel-turbo/v1`)
- **Research digests** — search + parallel page fetches + citations
  (`neel-research/v1`, JSON or Markdown)
- **MultiShard sharding** — native Rust, named shards, waves, idle sleep,
  RAM guard (exit 137), `plan()` preview, `shard_counts_of()`
- **AFK core policy** — `neel_afk.py` daemon: idle core pinning, wake on
  activity, benchmark mode, JSON status/index/LLM-context export
- **KittenBridge** — optional LLM bridge (`none`/`device`/`api` modes),
  search-grounded cited answers
- **Web UI** — search page + results page (see §10 theme)

## 4. CLI commands (complete list)

| Command | What it did |
|---|---|
| `neel-search` | start server on 127.0.0.1:8080 (`PORT` env) |
| `neel-search search "q" [--deep N]` | JSON results + AI answer |
| `neel-search page <url>` | JSON readable page text |
| `neel-search turbo "q1" "q2" ... [--file F \| --stdin] [--threads N --limit N --top N]` | parallel batch + ranking |
| `neel-search research "topic" [--pages N --chars N --format json\|md]` | cited digest |
| `neel-search <bare query>` | implicit search |
| `neel-multishard ...` | shard manager |
| `neel-afk ...` | AFK daemon |
| `python3 KittenBridge.py [--serve \| --ask]` | LLM bridge |

**No** `doctor`, `schema`, `history`, `stats`, `clear-cache`, or `watch`.

## 5. HTTP endpoints (complete list)

| Endpoint | Returns |
|---|---|
| `GET /` | HTML search page |
| `GET /search?q=...[&deep=N]` | HTML results + AI answer |
| `GET /api/search?q=...[&limit=N&deep=N]` | JSON search report |
| `GET /page?url=...` | JSON page content |
| `GET /research?q=...[&pages=&chars=&format=]` | JSON digest / Markdown |
| `GET /suggest?q=...` | autocomplete |
| `GET /health` | `{status, version, ai_enabled}` |
| `GET /stats` | `{uptime_seconds, requests, searches, cache_hits, ai_enabled, version}` — **global counters only** |
| `GET /download.md` | the AI integration guide |

**No** `/schema` endpoint. `/stats` had **no** per-provider stats, **no**
breaker states, **no** disk/flight counters.

## 6. Python API — `neelsearch.NeelSearchEngine` (complete list)

| Method | Returns |
|---|---|
| `.search(query, deep=0)` | search report dict |
| `.page(url)` | page dict |
| `.turbo(queries, threads, limit, top)` | `neel-turbo/v1` report |
| `.research(topic, pages, chars, fmt)` | `neel-research/v1` report |

Plus `KittenBridge` (`.ask/.search/.page/.handle_request`), `MultiShard`
(`.search/.search_many/.plan/.status/.close`, `shard_counts_of`),
`SearchEngine.SearchAfk`.

**No** `.schema()`, `.history()`, `.stats()`, `.doctor()`,
`.clear_cache()`, `.clear_history()`.

## 7. Environment variables (complete list)

| Var | Default |
|---|---|
| `PORT` | 8080 |
| `MAX_RESULTS` | unlimited |
| `CACHE_TTL` | 300 (0=off) |
| `DEEP_PAGE_CHARS` | 4000 |
| `HTTP_TIMEOUT` / `HTTP_CONNECT_TIMEOUT` | 25 / 10 |
| `HTTP_RETRIES` / `HTTP_MAX_REDIRECTS` | 2 / 5 |
| `MAX_PAGE_BYTES` | 5 MiB |
| `GEMINI_API_KEY` / `GEMINI_MODEL` | — / gemini-2.0-flash |
| `OPENAI_API_KEY` / `OPENAI_MODEL` / `OPENAI_BASE_URL` | — / gpt-4o-mini / openai |
| `KITTEN_LLM` / `KITTEN_DEVICE_LLM_URL` / `KITTEN_DEVICE_MODEL` | none / Ollama / llama3.2 |
| AFK config: `afk_config.json` (`Url`, `Sharding`, `Afk_time`, `Ram_limit_percent`, ...) | — |

**No** `NEEL_*` variables: no disk-cache knobs, no history knobs, no cache
entry cap, no breaker knobs.

## 8. Build & performance

| | |
|---|---|
| Release profile | `strip = true` + **`lto = true` (fat LTO)**, default codegen-units (16) |
| Clean-build time (this box, 111 crates) | **~197s** |
| Peak RAM during build | **high** — fat LTO merges everything in one link step; the classic OOM source on small phones / Termux |
| Binary size | ~3.87 MB |
| Repeat-query speed (fresh process) | **cold** — memory cache dies with the process; every restart re-hits all providers (measured baseline: **1.13s** for a typical query) |
| Concurrent duplicate queries | **N identical queries = N full provider runs** (no coalescing) |
| Failing provider behavior | **every query keeps hitting it** until network timeouts expire (up to 25s timeout × retries), even when it is obviously down or rate-limiting |

## 9. Tests

| Suite | Count | Coverage |
|---|---|---|
| Rust (`cargo test`) | **57** | parsers, URL validation, dedupe, provider merge/reporting, HTML/entity handling, turbo pool/aggregation, research plan, multishard waves, AI prompt shapes |
| Python (`unittest`, 5 modules) | **51** | `test_neel_afk`, `test_multishard`, `test_turbo`, `test_kittenbridge`, `test_research` — all mocked subprocess, no network |

**Gaps:** zero end-to-end HTTP server tests (no test ever spawned the
binary and hit a route); zero live wrapper tests; no tests for cache
persistence (there was none), breaker (none), coalescing (none), history
(none), schemas (none).

## 10. UI theme

**Black.** `src/render.rs` CSS: solid black background, plain accents.

## 11. Known limits & weaknesses (what 0.2.9 attacked)

1. **Cache doesn't survive restarts** — Android kills background processes;
   every kill = cold cache = full provider load again.
2. **No circuit breaker** — a rate-limiting/challenge-page provider gets
   hammered on every single query, burning timeouts and making things worse.
3. **No request coalescing** — bursty agents (or sharded batches with
   repeated queries) multiply identical provider calls.
4. **No observability** — rate-limit episodes were invisible; `/stats` had
   no per-provider latency, no error history, no breaker state.
5. **No query history** — no way to see what the engine recently ran.
6. **No response schemas** — AI integrations guessed field names.
7. **No health report** — no single command to check config/cache/breaker
   sanity.
8. **Fat LTO** — slow-ish compiles and heavy peak RAM during builds on
   low-spec devices.
9. **6 known shim/bridge/packaging bugs** (fixed by the Session 18 audit,
   but unreleased until 0.2.9 — see after.md D31–D36): MultiShard op-level
   errors not raised; str→list coercion missing in `search_many`/`plan`/
   turbo; `python3 neelsearch.py turbo ...` didn't delegate; KittenBridge
   bind conflict = raw traceback; tests not shipped in sdist; 4 stale doc
   refs.
10. **Black theme** (changed in 0.2.9 — see D37).

## 12. Rust source map (v0.2.8)

```
src/
  ai.rs          optional LLM answers
  lib.rs         engine API + memory cache
  main.rs        CLI + HTTP server
  multishard.rs  sharding manager (+ src/bin/neel-multishard.rs)
  render.rs      HTML UI (black theme)
  research.rs    cited digests
  search.rs      providers + HTTP + parsers
  stats.rs       global counters
  turbo.rs       parallel batch + ranking
  util.rs        string helpers
```

**10 modules.** No breaker, no observability, no single-flight, no disk
cache, no history, no schema, no watch.

---

*This snapshot is the baseline for the detailed difference log in
**after.md** (§13, items D1–D40).*