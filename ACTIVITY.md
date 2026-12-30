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

## Session 4 — full audit, reliability fixes, docs accuracy (2026-12-30, ~06:35–07:40)

User directive: audit the whole repository (verify providers, fix/improve, make RULES.md match reality, run full test suite + release build + real CLI/HTTP verification, report honestly).

- [repo] Inspected all files before editing: `Cargo.toml`, `Cargo.lock`, `README.md`, `RULES.md`, `ACTIVITY.md`, `.gitignore`, `neelsearch.py`, and every `src/*.rs` (`main.rs`, `lib.rs`, `search.rs`, `ai.rs`, `render.rs`, `util.rs`, `stats.rs`).
- [phone] Baseline provider probes with UA `NeoSearchEngine1.0/MozillaAndroind+11.9`:
  - DuckDuckGo Lite returned an **anti-bot challenge** page on two probes (0 result links, `anomaly`/`challenge` markers, ~24 KB) — intermittent: a later probe for `python programming language` returned 10 result links, a following probe for `rust release` returned 0 links / 80 challenge markers.
  - Bing RSS: 10 `<item>` entries on every probe.
  - Wikipedia API (`srlimit=5`): 5 results on every probe.
  - Conclusion: provider availability is volatile; engine must report partial failures honestly, not fabricate.
- [phone] `src/search.rs` hardened:
  - Added `ProviderStatus` + `WebSearchOutcome` + `web_search_detailed()`; every response reports per-provider `status` (`ok`/`empty`/`error`), `count`, optional `error`.
  - Detect DuckDuckGo anti-bot challenge page (`anomaly`/`challenge`) and report it as a provider error when no results parsed.
  - Strict `is_valid_http_url()` (case-insensitive scheme, host required, reject whitespace/control/backslash/quotes/angle brackets); applied to results, instant-answer URLs, page fetch.
  - Shared `OnceLock<ureq::Agent>` with `HTTP_TIMEOUT` (default 25s, connect min(10, timeout)); single retry only for transport/5xx with 250 ms backoff (never 4xx).
  - Response bodies decoded lossily UTF-8 with `MAX_PAGE_BYTES` memory-safety cap (default 5 MiB, `0`=off); `PageContent` gains `truncated` bool and reports final redirected URL.
  - Row-aware DuckDuckGo Lite parsing keeps snippets aligned when a result has no snippet (fallback to index pairing for bare fragments); Wikipedia URL encoding keeps `/ : , ' ( )`; dedupe keeps query strings and path case while stripping `www.`, fragment and trailing path slash.
  - Fixed `readable_text()` leaking raw `<style>`/`<script>`/incomplete-tag text when a capped page ends before the closing tag; added boundary-aware script/style detection (`raw_text_block_end`) and regression test.
  - Added tests for missing-snippet alignment, strict URL validation, query-slash dedupe, Wikipedia slash titles, unclosed script/style truncation.
- [phone] `src/lib.rs`: `SearchResponse` now includes `providers`; unified `ask_internal()` cache key includes `limit|deep|trimmed-lowercase query` (deep results cached too), trims query/errors on empty, starts instant answer concurrently with web search, caches with 512-entry oldest-eviction, recomputes provider counts after `limit` truncation, keeps `search()`/`ask()`/`ask_deep()`/`page()` compatible.
- [phone] `src/main.rs`: help/startup text now lists `HTTP_TIMEOUT`, `MAX_PAGE_BYTES`, honest page body cap/result limit wording; `url=` query values keep literal `+`; `/page` invalid URLs return 400 (not 502); JSON serialization errors return 500; updated shared agent call.
- [phone] `src/util.rs`: allocation-free hex percent-encoding, single-pass HTML escaping, added `percent_decode_keep_plus()` + test.
- [phone] `src/ai.rs`: prompt tightened — use ONLY supplied results/page excerpts, no own-knowledge facts, note conflicting sources, never invent URLs/titles/quotes/numbers, cite [n].
- [phone] `src/render.rs`: footers now mention Wikipedia + upstream rate-limit/block honesty.
- [phone] `neelsearch.py`: added optional `deep=` argument, docstrings include `providers`/`truncated`/honest limits, removed overclaims.
- [repo] Docs updated to match reality: README/RULES now document Wikipedia, `providers` shape, `HTTP_TIMEOUT`, `MAX_PAGE_BYTES`, `truncated`, engine-side vs upstream limits, pagination not implemented, retrieved-vs-model-knowledge rule, retry-once cap, cache keys, accurate output format.
- [repo] Version bumped `0.2.0` → `0.2.2` (Cargo.toml + Cargo.lock); `.gitignore` adds `__pycache__/`, `*.pyc`; removed accidentally tracked `__pycache__/neelsearch.cpython-312.pyc`.
- [phone] Test/build results (all after final code edit):
  - `cargo fmt --check` ✅
  - `cargo check --locked` ✅
  - `cargo test --locked` ✅ 22 unit tests + 1 doc test passed
  - `cargo build --release --locked` ✅ (1m17s)
- [phone] Real live verification (new 0.2.2 release binary):
  - CLI `search "python programming language"` → 17 results (10 duckduckgo-lite + 3 bing-rss + 4 wikipedia) + instant answer, `providers` all ok, no bad URLs/empty titles.
  - CLI `search "rust release"` → 21 results (10 + 7 + 4); `search "neel search engine"` → 25 results (10 + 10 + 5).
  - `MAX_RESULTS=3` → `count=3`, provider counts sum to 3.
  - `--deep 2` → valid response with `providers`, `instant`, `answer` keys (no AI key → `answer: null`).
  - CLI `page "https://example.com"` → `{url,title,text,truncated:false}` title "Example Domain"; `MAX_PAGE_BYTES=200` → `truncated:true`, text has no raw `<style>`/`<script>` (fix retested); invalid URL exits 1 with clear error.
  - Python wrapper (`from neelsearch import NeelSearchEngine`): `.search()`, `.search(deep=1)`, `.page()` all worked; no `__pycache__` left.
  - HTTP (server restarted with new binary, 127.0.0.1:8080): `/health` ok version 0.2.2; `/api/search` returns full JSON; repeat query identical and `/stats` shows `cache_hits` increment; `&limit=3` and `&deep=1` respond 200; `/suggest` 200 JSON suggestions; `/page?url=https%3A%2F%2Fexample.com` 200; `?url=...%2Fa+b` preserved `+` (404 from target, 502 from proxy); missing q/url 400 JSON; invalid URL 400; unknown route 404; OPTIONS 204; `/search?q=...` HTML 200 with 17 result articles; `/` 200 mentions Wikipedia.
  - Note: on one limited HTTP request Wikipedia briefly returned `empty` (upstream transient); subsequent requests were `ok`. DDG challenge error path covered by unit tests (`detects_ddg_challenge`, `merges_providers_without_fabricating`); direct probes confirmed challenge pages occur.
- [phone] Server left running on http://127.0.0.1:8080 with new binary (PID 30047).
- Remaining limitations: upstream captchas/rate limits are outside engine control (reported honestly); AI answer not live-tested because no AI key is configured; deep excerpts go only to AI prompt (not returned in JSON); HTML UI does not list per-provider errors (JSON `providers` does); no provider pagination (first result page per provider only); layouts can change.