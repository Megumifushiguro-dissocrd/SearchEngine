# ⚡ Activity Log

Detailed record of every action taken on the phone and in the repos.
Newest entries at the bottom. Times are UTC.

---

## Session 1 — original `search-engine` build (2026-12-30, ~03:30–03:45)

- [phone] Checked environment: Rust toolchain missing; GitHub CLI logged in as `Megumifushiguro-dissocrd`.
- [phone] Verified GitHub user `EmpireNeelYT2` does not exist (API returned 404). Asked user → chose to push under the current account.
- [phone] Installed Rust via rustup (stable, minimal profile).
- [phone] Discovered no C linker (`cc`) → installed `build-essential` via apt.
- [phone] Scaffolded `/root/projects/search-engine`: `Cargo.toml`, `src/main.rs`, `src/search.rs` (DuckDuckGo HTML scraper + Bing RSS fallback), `src/ai.rs` (Gemini/OpenAI summaries), `src/render.rs`, `src/util.rs`, `README.md`, `.gitignore`.
- [phone] `cargo build` — clean compile in 2m10s.
- [phone] Smoke test: `/` → HTTP 200; `/api/search?q=rust+programming+language` → 10 live DuckDuckGo results. ✅
- [repo] Committed, created **`Megumifushiguro-dissocrd/search-engine`** (public) and pushed at **03:45:48 UTC**.

## Session 1b — rules config block (~04:30–04:40)

- [repo] Added `Bot config` block to `RULES.md` (name, description, identity, max_scraper, timeouts, limits, forbidden actions).
- [phone] Wired `max_scraper` to a `MAX_RESULTS` env var in `src/lib.rs`; rebuilt release binary (1m11s).
- [phone] Verified: `MAX_RESULTS=3` → exactly 3 results returned. ✅
- [repo] Committed + pushed. Server restarted on http://127.0.0.1:8080.

## Session 2 — SearchEngine v2: NeelSearchEngine (2026-12-30, ~04:40–05:10)

User directives: use DuckDuckGo **Lite** (not html.duckduckgo.com — breaks on phone), don't touch the `ally-discord-bot` repo, create a fresh repo named **SearchEngine**, rename `SearchBot` → **NeelSearchEngine**, no fetch limits.

- [phone] Probed live markup before coding:
  - `lite.duckduckgo.com/lite/?q=...` → 23 KB, works. Results are `a.result-link` + `td.result-snippet`, links wrapped in `uddg=` redirects (decoder already existed).
  - `mojeek.com` → returns a Captcha page. Rejected as an engine.
  - `bing.com/search?format=rss` → works. Kept as the parallel secondary engine.
- [repo] Confirmed `ally-discord-bot` and all other repos left untouched.
- [phone] Rewrote `src/search.rs`:
  - Primary engine switched to **DuckDuckGo Lite**; removed the html.duckduckgo.com parser entirely.
  - Engines now queried **in parallel** (threads), results merged + deduped by normalized URL.
  - Removed the hard 10-result cap → **unlimited fetching** (`MAX_RESULTS` is now an optional opt-in cap).
  - Added per-result `engine` field.
  - Added **page fetcher**: `fetch_page()` — any URL → `{url, title, text}` with scripts/styles stripped, entities unescaped, no length limit.
- [phone] Renamed everything to NeelSearchEngine branding:
  - package `ai-search` → `neel-search`, lib crate → `neel_search`, struct `SearchBot` → `NeelSearchEngine`
  - Python wrapper: deleted `searchbot.py`, added `neelsearch.py` → `from neelsearch import NeelSearchEngine` (with `.search()` and `.page()`)
  - CLI: `neel-search search "query"` + new `neel-search page <url>`
  - UI rebranded (⚡ NeelSearchEngine, engine tag per result, `/page` in footer)
  - New HTTP route `GET /page?url=...`
- [repo] `RULES.md` rewritten in the requested `name: / description: / max_scraper:` format — `max_scraper: unlimited`, `fetch_limit: none`, plus identity, engines, page_fetch, forbidden actions.
- [repo] `README.md` rewritten for v2; this `ACTIVITY.md` added.
- [phone] Built release binary, tested: parallel search (lite+bing merge), `MAX_RESULTS` opt-in cap, page fetcher, Python import.
- [repo] Created fresh public repo **`Megumifushiguro-dissocrd/SearchEngine`** and pushed. Old `search-engine` repo left as-is, untouched.
- [phone] Restarted server: http://127.0.0.1:8080

## Session 3 — "add more things" (2026-12-30, ~05:10–05:40)

- [phone] Probed extra engines: Ecosia (blocked), Brave (captcha), Yahoo (empty), Startpage (challenge) → all rejected. DDG Lite + Bing RSS remain the web engines.
- [phone] Verified JSON APIs: Wikipedia search API ✅, DuckDuckGo instant answer ✅, DuckDuckGo autocomplete ✅.
- [phone] `src/search.rs`: added **Wikipedia** as 3rd parallel engine; added `instant_answer()` and `suggest()`; added one-retry fetch; rewrote Bing RSS parser (unit test caught `<link>` void-element bug in HTML parsing).
- [phone] `src/lib.rs`: added in-memory **cache** (`CACHE_TTL`, default 300s, 0=off, 512-entry prune), `ask_deep()` (parallel full-page fetch of top N results → AI context), instant answers in the response.
- [phone] `src/ai.rs`: `summarize_with_context()` for deep-mode page excerpts.
- [phone] `src/main.rs`: CORS + OPTIONS, `/health`, `/stats`, `/suggest`, `/api/search?deep=N&limit=N`, CLI `--help` / `--version` / `--deep N`.
- [phone] Added 8 unit tests (DDG Lite, Bing RSS, Wikipedia, redirect decode, HTML stripping, percent roundtrip, escaping, whitespace). `cargo test --release` → 8 passed + 1 doc test. ✅
- [phone] Live test: "python programming language" → **17 merged results** (10 DDG Lite + 3 Bing RSS + 4 Wikipedia) + instant answer. ✅
- [phone] Rebuilt release (1m19s), killed old server, restarted new binary.
- [repo] Updated README.md + RULES.md + this log; committed and pushed to `SearchEngine`.