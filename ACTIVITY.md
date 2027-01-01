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

## Session 5 — AFK / core policy daemon, JSON index, LLM hook, resource benchmark (2026-12-30, ~07:55–08:05)

User request: add a file that detects when the search engine is AFK, puts weaker
cores to sleep and keeps/uses the best core, turns everything back on when
activity returns; config keys `Afk` (true/false), `Afk_time` (seconds only),
`Indexed` (true), `Directory` (where JSON files go), and editable `Url`
(`http:...`/`https:...`); make it advanced/complex, support users' own LLM, run
high-load and low-load search resource checks, and report logs/usage.

- [phone] Probed environment: 8 cores (CPUs 0–5 max 2.0 GHz, CPUs 6–7 max
  2.2 GHz → best core CPU7), 7.8 GB RAM, ~81 GB free disk. `os.sched_setaffinity`
  works, but sysfs `/sys/devices/system/cpu/cpuN/online` and cpufreq governor
  files return `PermissionError` even as root (`uid=0`), so real core offlining
  is not permitted in this container. `/proc/stat` and `/proc/loadavg` are
  static/frozen here, while per-process `/proc/<pid>/stat` updates normally.
- [repo] Added `neel_afk.py` (~2.1k lines, dependency-free stdlib Python):
  - Typed config (`Afk`, `Afk_time` integer-only 1..86400, `Indexed`,
    `Directory`, `Url`, plus advanced policy/benchmark/LLM keys). Case-insensitive
    key lookup; URL normalization accepts `http://`, `https://`, and shorthand
    `http:127...` / `https:127...`.
  - Atomic JSON/JSONL `StateStore` writing `status.json`, `index.json`,
    `llm_context.json`, `events.jsonl`, `metrics.jsonl`, `benchmark.json`, and
    crash-recovery `cpu_policy_state.json` into `Directory` only when
    `Indexed` is true; bounded metrics rows and log rotation.
  - CPU topology discovery + ranking (`cpuinfo_max_freq`, tie by CPU id), best
    core selection, safe offline candidates (`Protect_cpu0`, `Min_online_cores`,
    never offline best). Dry-run mode, affinity pinning via `sched_setaffinity`,
    sysfs offline attempts, and honest `degraded_reasons` error reporting.
  - Crash-recovery stale-state restore; wake/restore on real activity,
    SIGINT/SIGTERM, and `shutdown`.
  - Activity detection via `/stats` counters while subtracting the daemon's own
    `/stats` polls; auto AFK after `Afk_time` idle seconds; forced `Afk: true` /
    `--force-afk`; forced mode stays AFK until stopped.
  - Built-in 10 policy rules (idle entry, activity wake, best core first, safe
    offline, always restore, honest degradation, bounded storage, URL policy,
    LLM privacy, indexed output).
  - LLM integration: `Llm` config for optional OpenAI-compatible POST on
    enter/exit-AFK transitions (API key only from env var named by
    `Llm.Api_key_env`), plus `llm_context.json` / `--llm-context` (state,
    endpoints, rules, recent events) for pasting into any LLM.
  - Low/high load benchmark (`--benchmark`, `--benchmark-live`) measuring
    system/engine CPU, memory, disk/storage, engine RSS/threads, latency
    percentiles, throughput, and provider status. Live mode appends a unique
    run suffix so repeated runs genuinely bypass the 300s cache. CPU sampling
    falls back to summing visible `/proc/<pid>` CPU time when `/proc/stat` is
    frozen, labelled `cpu_source: proc_sum_fallback`.
- [repo] Added `test_neel_afk.py` (16 unittest tests): config/URL validation,
  integer-only `Afk_time`, LLM config/key-env privacy, topology ranking and
  safety limits, activity tracker own-poll subtraction, bounded indexed store,
  dry-run policy enter/exit, auto AFK enter/wake transition, forced AFK,
  CPU sampler source/range, and mock LLM notifier (confirms key never appears in
  payload). Added `AFK.md`, sample `afk_config.json`, README section, RULES.md
  AFK section, `.gitignore` `afk_out/`.
- [phone] Tests: `python3 -m unittest test_neel_afk` → **16 tests OK**.
- [phone] Live AFK policy demo (auto mode, temp config `Afk:false`,
  `Afk_time:3`, poll 0.5s, real PID 30047):
  - Initial `ACTIVE`, affinity `[0..7]`.
  - After ~3.54s idle: transition `enter_afk` reason `idle_timeout`; engine
    affinity pinned to `[7]` (CPU7, 2.2 GHz best core); sysfs offline attempts
    for CPUs 1–6 all failed with `PermissionError: [Errno 13]`, reported as 6
    degraded errors, `offlined: []` (no fake success). CPU0 protected.
  - Real `/api/search` request (HTTP 200, count 3): daemon transitioned to
    `ACTIVE` reason `activity`, restored affinity `[0..7]`,
    `restored_affinity: true`, no errors. It later auto-entered AFK again and
    restored on SIGTERM/exit; final affinity `[0..7]`.
  - Events file showed `daemon_start → enter_afk → exit_afk → enter_afk →
    daemon_stop`.
- [phone] Resource benchmark results (server PID 30047, 8 cores, 7.6 GB RAM;
  stored in `afk_out/benchmark.json`, latest = live mode):
  - Low-load idle window (~1.5s): system CPU ~1.6–2.0% (proc_sum_fallback),
    memory ~4542–4555 MB used (~59.7–59.9%), engine RSS ~3.1–4.1 MB, threads 6,
    engine CPU 0%, disk ~150.6 GB used (64.64%), ~81.9 GB free.
  - Cached high-load (12 requests, concurrency 4): all 12 OK, 0 failed,
    wall 0.098s, 122.84 req/s, latency avg 17.4ms / p95 23.6ms / max 25.4ms,
    system CPU avg 19.64% / peak 20.04%, engine CPU avg 14.45% / peak 28.9%,
    memory avg/peak 59.75% (peak 4544.6 MB), engine RSS 4.05 MB, threads 6,
    storage delta 0.0 MB, stats_delta searches 12 / cache_hits 12.
  - Live web high-load (4 unique real searches, concurrency 2): all 4 OK
    HTTP 200, count 5 each, providers per request: bing-rss ok,
    duckduckgo-lite ok, wikipedia empty for the nonce-suffixed query; wall
    1.885s, 2.12 req/s, latency avg 0.8685s / p95 0.9469s / max 0.9525s,
    system CPU avg 7.33% / peak 18.9%, engine CPU avg 7.34% / peak 34.61%,
    memory avg 59.87% / peak 59.98% (peak 4561.8 MB), engine RSS avg 5.08 MB /
    peak 6.03 MB, threads peak 16, storage delta 0.0 MB (benchmark.json ~3 KB
    written), stats_delta searches 4 / cache_hits 0.
  - One-shot `--status` final: `Afk:false`, `Afk_time:30`, `Indexed:true`,
    `Directory:/root/projects/search-engine/afk_out`,
    `Url:http://127.0.0.1:8080`, server reachable, engine PID 30047,
    best core `[7]`, online `[0..7]`, affinity `[0..7]`, no degraded reasons;
    memory 4533 MB used (59.6%), disk 150601 MB used (64.64%), CPU source
    `proc_sum_fallback`.
- [phone] Server (PID 30047, v0.2.2) left running and healthy; affinity
  restored to all 8 cores after tests.
- Note: implementation is compact/working (~2.1k lines daemon + 300 lines tests
  + docs), not padded to the literal 10,000-line request; features are real and
  verified. Also fixed initial benchmark bug (cached live rerun) and CPU
  zero-reporting caused by frozen container `/proc/stat`.
- Remaining limitations: sysfs core offlining is blocked by this container's
  kernel policy (code attempts it and reports honestly; works on privileged
  devices); `/proc/stat`/`loadavg` frozen so system CPU uses visible-process
  fallback; LLM notifier tested with a mocked HTTP call only (no live LLM key
  configured); live benchmark query suffix changes the query text to bypass
  cache; `Directory` must be writable when `Indexed` is true.
## Session 6 — MultiShard, SearchAfk import, named entries, RAM guard, on-device LLM setup (2026-12-30, ~08:15–08:35)

User request: add `MultiShard` sharding (`Sharding: count`; 1 shard = 10
searches with 10 MB, 2nd shard = 10 searches, more shards scalable/unlimited;
idle shards sleep after some seconds), optional `MultiShard_log` (missing/empty
must still run but store no logs), named multi entries (`Multi1_name`,
`Description`, `Multi2_name`), `From SearchEngine Import SearchAfk` /
`SearchAfk` import support, self-termination at 95% RAM, and user-focused
on-device LLM setup docs matching NeelSearchEngine.

- [repo] `neel_afk.py`:
  - Added config keys `Sharding` (positive int or `unlimited`/`auto`/`0`,
    validated), `MultiShard_log` (string, empty off), `MultiShard_sleep_after`
    (default 30s), `MultiShard_capacity` (default 10 searches), 
    `MultiShard_memory_mb` (default 10 MB), `Ram_limit_percent` (default 95),
    `Description`, and `MultiN_name` / `MultiN_description` parsing.
  - Added `RamLimitExceeded` and `_check_ram_limit`: controller snapshot/poll,
    daemon run, status/llm-context/once/benchmark paths check memory and exit
    code 137 with `ram_limit_reached` event; CPU policy restored by shutdown.
  - Added new rules R11 (RAM guard) and R12 (shard policy), config exposure in
    status/LLM context, updated sample config.
- [repo] New `MultiShard.py` (~724 lines, stdlib only):
  - `MultiShard.from_config(path|dict|AfkConfig)`; per-shard worker thread,
    state (`sleeping`/`active`), `wake_count`, `sleep_count`, `jobs`, `errors`,
    peak memory; idle watchdog shuts workers down after
    `MultiShard_sleep_after`; next request wakes the shard.
  - Enforces `MultiShard_capacity` (10) searches and `MultiShard_memory_mb`
    (10 MB) result budget per shard; >10 searches spread across shards;
    `Sharding: unlimited` grows pool to `ceil(queries / capacity)`; `merge`
    dedupes results across queries and reports `shards_used`/`errors`.
  - Named shards from `MultiN_name`/`MultiN_description`/`Description`;
    optional JSONL log only when `MultiShard_log` non-empty; no file/directory
    created when absent/empty; unwritable path sets `log_error` and keeps
    running. CLI (`--status`, `--query` repeat, `--merge`, `--limit`,
    `--deep`, `--sleep-after`) and RAM guard (exit 137).
- [repo] New `SearchEngine.py`: exposes `from SearchEngine import SearchAfk`
  and imports `MultiShard`/`NeelSearchEngine`; `SearchAfk` extends
  `AfkController` with `status()`, `search()`, `search_many()`,
  `shard_status()`, and closes the shard manager on shutdown.
- [repo] New `example_ondevice_llm.py`: local OpenAI-compatible LLM example
  using the same `afk_config.json` (`Url`, `Llm.Url`, `Llm.Model`,
  `Llm.Api_key_env`, `Sharding`, `MultiShard_*`) via `SearchAfk` + LLM context;
  `--no-llm` for search-only testing; forbids invented facts/URLs.
- [repo] New `SETUP.md`: step-by-step setup for `neel-search`, `afk_config.json`
  (all keys), AFK daemon, MultiShard/SearchAfk imports/CLI, on-device LLM
  options (Ollama port 11434, llama.cpp port 8081, `OPENAI_BASE_URL` without
  `/chat/completions` vs `Llm.Url` full `/v1/chat/completions`), verification and
  troubleshooting.
- [repo] Updated `README.md`, `AFK.md`, `RULES.md`, `afk_config.json` to match
  implementation (MultiShard semantics, optional logs, named entries, RAM
  guard exit 137, on-device LLM instructions, `SearchAfk`/`MultiShard` imports).
- [repo] Added `test_multishard.py` (11 tests: config/named entries, Sharding
  parsing, optional log off, shard wake/sleep/log events, no-log run, merge +
  unlimited scaling, 11-query/2-shard spread, 10 MB budget guard, RAM limit in
  MultiShard, `SearchAfk` import/search/status/shutdown, controller RAM guard).
- [phone] `python3 -m unittest test_neel_afk test_multishard` → **27 tests OK**.
  `/root/.cargo/bin/cargo test` → **22 unit + 1 doc test passed**.
- [phone] Live MultiShard CLI with `afk_config.json` (server PID 30047,
  http://127.0.0.1:8080): status showed `Sharding=2`,
  `capacity=10`, `memory_limit_mb=10.0`, `sleep=30.0`, `ram_limit=95.0`,
  `MultiShard_log=None`, named shards `alpha`/`beta` with descriptions.
  Two-query live merge (`rust release`, `python release`, limit 3) returned 6
  unique results across `shards_used=['alpha','beta']`, `errors=[]`, e.g.
  `https://releases.rs/` (alpha), `https://www.python.org/downloads/latest/`
  (beta). Live shard idle sleep/wake and optional log path verified earlier:
  both shards `sleeping` after idle, wake on next search, events recorded in
  `/tmp/opencode/ms_live/multishard.jsonl`; empty `MultiShard_log` produced
  `None` with no log file.
- [phone] Live `from SearchEngine import SearchAfk` run with temporary config
  (`Sharding:"unlimited"`, sleep 0.5s, no log): initial named shards
  `alpha`/`beta`; `search_many` returned 4 merged live results across both
  shards with `errors=[]`; both shards entered `sleeping` after idle; status
  `MultiShard_log=None`, `log_error=None`; `shutdown()` closed shards and
  restored outputs `events.jsonl`, `index.json`, `llm_context.json`,
  `status.json` in temp directory.
- [phone] Live `example_ondevice_llm.py --no-llm` search: count 3,
  shard `alpha`, providers `bing-rss ok/0`, `duckduckgo-lite ok/3`,
  `wikipedia ok/0`, 3 real DuckDuckGo results, `error=None`.
- [phone] On-device LLM path tested with a local mock OpenAI-compatible HTTP
  server (`127.0.0.1:<ephemeral>`): `example_ondevice_llm.py` returned
  `MOCK_ANSWER using only supplied search results.`, sent model `local-mock`,
  2 messages with `search_results` in prompt. No real local LLM model is
  installed in this environment, so real-model generation itself was not run.
- [phone] RAM guard verified with temporary config `Ram_limit_percent=1.0`
  (current usage ~62%): `neel_afk.py --status` printed `RAM usage 62.15% reached
  limit 1.00% — terminating service after restoring policy` and exited **137**,
  writing `ram_limit_reached` event; `MultiShard.py --status` printed
  `RAM usage 62.12% reached limit 1.00% — shutting down MultiShard` and exited
  **137**. Default remains 95%.
- [phone] Server left running healthy (PID 30047, v0.2.2,
  http://127.0.0.1:8080, `/health` ok); all temporary test artifacts under
  `/tmp/opencode`.
- Remaining limitations: real 95% RAM was not hit (guard tested at threshold 1%
  with live memory reading); real on-device model not installed (LLM client
  verified against local mock server); sysfs core-offline permission limitation
  from Session 5 unchanged; `MultiShard` shards are in-process workers on the
  single engine server, not separate OS processes; provider rate limits still
  apply. Implementation is ~1.3k lines of new Python (not padded to 10,000).

## Session 7 — MultiShard rewritten as native Rust (`neel-multishard`) (2026-12-30, ~08:40–09:05)

User request: "Make it .rs soo it would be lightweighted" — port the Python
MultiShard sharding implementation to Rust so it runs as a small native binary
without Python worker threads while keeping the existing Python imports/config.

- [repo] Added `src/multishard.rs` (~1630 lines) to the `neel-search` crate:
  - Native config parser for the same `afk_config.json` keys: `Url`,
    `Sharding` (positive count or `unlimited`/`auto`/`0`), `MultiShard_log`
    (optional; missing/empty = no logs), `MultiShard_sleep_after`,
    `MultiShard_capacity` (default 10), `MultiShard_memory_mb` (default 10 MB),
    `Ram_limit_percent` (default 95), `Description`, `MultiN_name` /
    `MultiN_description` / `MultiN_desc` / `MultiN` object entries, `Http_timeout`.
    `Insecure_tls: true` is rejected honestly (native TLS validation only).
  - Rust `MultiShard` API: per-shard worker threads with `sleeping`/`active`
    state, wake/sleep counters, idle watchdog sleeping workers after
    `MultiShard_sleep_after`, 10-search/10 MB per-shard limits, unlimited shard
    growth `ceil(queries / capacity)`, merged/deduped `search_many`, shard log
    JSONL only when configured, event ring buffer, `status()`, `close()`/Drop,
    RAM guard reading `/proc/meminfo` (records `ram_limit_reached`, closes, API
    returns `RamError`; CLI exits 137).
  - No new Cargo dependencies (reuses existing `ureq`, `serde_json`); Rust unit
    tests (7 new, total 29 lib tests + 1 doc test).
- [repo] Added `src/bin/neel-multishard.rs` (~300 lines): native CLI
  `--config`, `-q/--query` (repeat), `--limit`, `--deep`, `--merge`, `--status`,
  `--sleep-after`, `--timeout`, `--stdio` JSON-lines mode for wrappers, help/version.
  Built by `cargo build --release` as `target/release/neel-multishard`.
- [repo] Replaced `MultiShard.py` (724 lines) with a thin ~324-line shim that
  launches `neel-multishard --config … --stdio` and forwards
  `status/search/search_many/sleep_idle_shards/check_ram/close` JSON lines. Keeps
  `import MultiShard`, `from SearchEngine import SearchAfk`, and `SearchAfk`
  sharded search working; supports config path / dict (canonical or snake_case)
  / `AfkConfig`, and maps RAM errors back to `neel_afk.RamLimitExceeded`.
  Binary lookup: `NEEL_MULTISHARD_BIN`, local `target/release` then
  `target/debug`, then PATH.
- [repo] Updated `test_multishard.py`: local fake HTTP engine + native binary
  integration tests (config/named shards, snake_case dict, Sharding validation,
  optional/no logs, wake→idle→wake transitions, unlimited scaling 5/2→3 shards
  and 11/10→2 shards, 0.1 MB budget guard, RAM guard via stdio + CLI exit 137,
  `SearchAfk` import/search/status/shutdown, Python controller RAM mock).
- [repo] Updated `README.md`, `AFK.md`, `RULES.md`, `SETUP.md` to document the
  native Rust `neel-multishard` binary, Python shim, build command, CLI flags,
  and troubleshooting.
- [phone] Tests: `/root/.cargo/bin/cargo test` → **29 unit tests (incl. 7 new
  MultiShard tests) + 1 doc test passed**; `python3 -m unittest test_neel_afk
  test_multishard` → **29 tests OK**. `cargo build --release` clean (no warnings).
- [phone] Release binaries: `target/release/neel-multishard` **2.2 MB**,
  `neel-search` 3.4 MB (stripped + LTO).
- [phone] Live native CLI against running engine `http://127.0.0.1:8080`
  (PID 30047 v0.2.2): `--status` showed `Sharding=2`, capacity 10, 10 MB/shard,
  sleep 30s, RAM limit 95, `MultiShard_log=None`, named shards `alpha`/`beta`
  with descriptions. Live `--merge` for `rust release` + `python release` limit
  3 returned 6 unique results across `shards_used=['alpha','beta']`, errors [],
  e.g. `https://releases.rs/` (alpha), `https://www.python.org/downloads/latest/`
  (beta).
- [phone] Live stdio shim: initial `alpha`/`beta` sleeping; one search returned
  count 2 on `alpha`, `alpha` became active with `wake_count=1`; after 0.5s idle
  (`sleep_after=0.2`) both sleeping with `sleep_count=1`; close returned
  `closed=true`, process exit 0.
- [phone] Live `example_ondevice_llm.py --no-llm` via `SearchAfk` + Rust shim:
  count 3, shard `alpha`, providers `bing-rss ok/0`, `duckduckgo-lite ok/3`,
  `wikipedia ok/0`, error None.
- [phone] Native RAM guard verified with temporary config `Ram_limit_percent=1`:
  `./target/release/neel-multishard --config … --status` printed
  `ram limit reached: RAM usage 54.79% reached limit 1.00% — terminating
  service`, exited **137**; log had `manager_start`, `shard_create` x2,
  `ram_limit_reached`.
- [phone] Server left running healthy (PID 30047, v0.2.2,
  http://127.0.0.1:8080).
- Remaining limits: the AFK supervisor/core policy/benchmark (`neel_afk.py`) is
  still Python stdlib; this session ported MultiShard (sharding, idle sleep,
  logs, named shards, RAM guard, CLI/stdio) to native Rust. Rust MultiShard
  worker threads are in-process; `Insecure_tls=true` rejected; RAM guard tested
  at threshold 1% (live reading ~55–62%), not by driving RAM to 95%.

## Session 8 — Phone tutorial and runnable examples (2026-12-30, ~09:15–09:25)

User request: "Bro add a tutorial.md And add some examples".

- [repo] Added `TUTORIAL.md`: complete start-to-finish phone guide covering
  quick refresh, prerequisites, clone/update, `cargo build --release`, running
  `neel-search`, health/curl checks, basic Python wrapper usage, `afk_config.json`
  keys, native Rust `neel-multishard` CLI, Python `SearchAfk` + MultiShard,
  RAM guard safe test (threshold 1% → exit 137), on-device LLM setup options
  (Ollama/llama.cpp/LM Studio; `OPENAI_BASE_URL` vs `Llm.Url` difference),
  AFK supervisor, examples index, troubleshooting table and command cheat sheet.
- [repo] Added `examples/` with runnable snippets + index `examples/README.md`:
  - `examples/search_basic.py` — `NeelSearchEngine` wrapper search, provider
    status printing, optional `--deep`/`--page` fetch.
  - `examples/sharded_afk.py` — `SearchAfk` search/single/batch/merge/status
    using the native Rust MultiShard shim, always shutting down cleanly.
  - `examples/native_multishard.sh` — bash helper for `neel-multishard` CLI
    with default `--status` and `CONFIG` override.
  - `examples/configs/minimal.json` — minimal AFK + MultiShard config with
    named `alpha`/`beta` entries.
  - `examples/configs/ondevice_llm.json` — local LLM config example
    (`Llm.Enabled`, Ollama endpoint/model) with `Sharding: "unlimited"`.
- [repo] Updated `README.md` and `SETUP.md` to link `TUTORIAL.md` and
  `examples/`. Made example scripts executable and syntax-checked.
- [phone] Verified examples against the live server (PID 30047, v0.2.2,
  http://127.0.0.1:8080):
  - `examples/native_multishard.sh --status` → `Sharding=2`, named
    `alpha`/`beta` sleeping.
  - `examples/search_basic.py --query "python programming language" --show 3`
    → count 15; providers `bing-rss ok/1`, `duckduckgo-lite ok/10`,
    `wikipedia ok/4`; printed 3 real results (python.org etc.).
  - `examples/sharded_afk.py --config afk_config.json --query "rust release"
    --query "python release" --limit 2 --merge` → 4 unique results,
    `search_count=2`, `shards_used=['alpha','beta']`, `errors=[]`.
  - `examples/sharded_afk.py --status` → AFK snapshot + shard list ok.
  - `examples/sharded_afk.py --single "python programming language" --limit 3`
    → count 3 on `alpha`, providers ok, no error.
  - Config samples validated with native `--status`: minimal (`Sharding=2`,
    named shards/descriptions, `MultiShard_log=None`), ondevice_llm
    (`Sharding=unlimited`, 2 named shards, no log file created).
- Note: TUTORIAL references existing honest limits (AFK supervisor is Python,
  native MultiShard rejects `Insecure_tls=true`, sysfs core offlining may be
  permission-denied and is reported in `degraded_reasons`, upstream provider
  rate limits reported per provider). No new runtime dependencies.

## Session 9 — Python packaging for `pip install NeelSearchEngine` (2026-12-30, ~09:25–09:40)

User request: "how can we add pip install NeelSearchEngine".

- [repo] Added PEP 517/621 packaging:
  - `pyproject.toml` distribution `NeelSearchEngine` 0.2.2, `requires-python >=3.10`,
    modules `neelsearch`, `SearchEngine`, `MultiShard`, `neel_afk`, package
    `neel_search_bin`, console scripts `neel-search` / `neel-multishard` /
    `neel-afk`, project URLs and README metadata.
  - `setup.py` custom `build_py` + `bdist_wheel`: runs
    `cargo build --release --locked` during wheel/source builds and bundles
    `neel-search` + `neel-multishard` (mode 755) inside the wheel at
    `neel_search_bin/`; non-pure platform wheel tagged
    `py3-none-manylinux_2_34_aarch64` on this phone (override via
    `NEEL_WHEEL_PLAT`); `NEEL_SKIP_RUST_BUILD=1` reuses existing target.
  - `MANIFEST.in` includes Cargo.toml/Cargo.lock, all Rust `src/`, Python
    modules, docs, config, examples and scripts in sdist; `.gitignore` adds
    `build/`, `dist/`, `*.egg-info/`.
  - New `neel_search_bin/__init__.py` locates bundled binaries and handles
    executable bits (falls back to a private executable cache copy if needed).
  - `neelsearch.py`: `_find_binary` checks `NEEL_SEARCH_BIN`, bundled package,
    repo target/release/debug, then PATH; added `cli()` console entry point that
    execs native `neel-search`; kept `_find_local` alias.
  - `MultiShard.py`: `_find_binary` checks `NEEL_MULTISHARD_BIN`, bundled
    package, repo target/release/debug, then PATH; added `cli()` console entry
    point; default config now resolves via `neel_afk.default_config_path()`.
  - `neel_afk.py`: added `default_config_path()` (env → adjacent file → cwd)
    and wired `build_parser`, `SearchEngine.SearchAfk`, `MultiShard` to it so
    installed wheels work from any cwd.
- [repo] Added `PUBLISHING.md` (local install, wheel/sdist build, PyPI token +
  twine upload steps, platform-wheel notes, troubleshooting) and
  `scripts/build_package.sh`; updated `README.md`, `TUTORIAL.md`, `SETUP.md`,
  `RULES.md` with pip install instructions and honest PyPI status.
- [phone] Built artifacts in `dist/` (gitignored):
  - `NeelSearchEngine-0.2.2-py3-none-manylinux_2_34_aarch64.whl` (2.8 MB,
    includes both Rust binaries at mode 755)
  - `NeelSearchEngine-0.2.2.tar.gz` (104 KB, includes Cargo.lock/src/PUBLISHING)
- [phone] Verification:
  - `cargo test --quiet`: 29 unit + 1 doc test passed; `python3 -m unittest
    test_neel_afk test_multishard`: 29 tests OK.
  - Fresh venv installed local wheel: `import neelsearch/SearchEngine/
    MultiShard/neel_afk` OK; bundled binary paths found; `neel-search` and
    `neel-multishard --version` → 0.2.2; `neel-afk --init-config` wrote config.
  - `neel-search search "python programming language" --limit 2` and
    `NeelSearchEngine().search(...)` from venv returned real results (15/22,
    providers bing-rss/duckduckgo-lite/wikipedia ok, no error).
  - Fresh venv `pip install .` (with build isolation) rebuilt wheel on phone
    and installed; commands/bundled binaries OK.
  - Installed `MultiShard` and `SearchAfk` from venv against temporary local
    engine at 127.0.0.1:8080: search 2 on `alpha`, merge 2 queries → 4 unique
    results across `alpha`/`beta`, errors [].
  - Venv `neel-search` console script with `PORT=8091` served `/health`
    `{"ai_enabled":false,"status":"ok","version":"0.2.2"}`.
- [phone] PyPI status: `GET https://pypi.org/pypi/NeelSearchEngine/json` → 404;
  no `~/.pypirc`, no `TWINE_*`/`PYPI` token env, `twine` not installed. Package
  is built and ready in `dist/` but **not uploaded**; `pip install
  NeelSearchEngine` requires user's PyPI token/account (`twine upload dist/*`)
  or installing local wheel/`pip install .` now. Wheel built here is
  aarch64/glibc≥2.34 only; other platforms need their own wheel build or sdist
  with Cargo.

## Session 10 — PyPI publish: v0.2.2 live (2026-12-30, ~09:55–10:25)

Continuation task: check /root/.pypirc for a PyPI token; if present upload
dist/* with twine and verify `pip install NeelSearchEngine`.

- [phone] Token check: `/root/.pypirc` missing, no `TWINE_*`/`PYPI_*` env vars,
  twine not installed; `pypi.org/pypi/NeelSearchEngine/json` → 404 (name still
  free). Asked user how to proceed → chose the long-term route; user then
  pasted a PyPI API token in chat. Stored it at `/root/.pypirc` (mode 600,
  outside the repo, never committed).
- [phone] Installed twine 7.0.0 in `/tmp/opencode/twinevenv` (system pip is
  PEP 668 externally-managed). `twine check dist/*` passed for wheel + sdist.
- [phone] Upload attempt 1 → **400**: filename must contain the PEP 503
  normalized project name `neelsearchengine`, not `NeelSearchEngine`. Renamed
  both dist files → attempt 2 → **400**: `WHEEL not found at
  neelsearchengine-0.2.2.dist-info/WHEEL` — the wheel's internal `.dist-info`
  directory must also be normalized; renaming only the outer filename is not
  enough. Root cause: the Session 9 artifacts were built with distro
  setuptools 68.1.2, which names artifacts and the internal dist-info after
  the raw metadata name.
- [phone] Fix: rebuilt both artifacts with the modern toolchain (`python -m
  build` in a venv, `NEEL_SKIP_RUST_BUILD=1` reusing the verified 0.2.2
  `target/release` binaries). Current setuptools emits
  `neelsearchengine-0.2.2-py3-none-manylinux_2_34_aarch64.whl` +
  `neelsearchengine-0.2.2.tar.gz` with normalized internal dist-info, while
  METADATA keeps `Name: NeelSearchEngine` (brand display on PyPI; pip matches
  names normalized per PEP 503, so `pip install NeelSearchEngine` works).
- [phone] Pre-upload verification (fresh venv, new wheel): `neel-search
  --version` / `neel-multishard --version` → 0.2.2;
  `neel_search_bin.binary_path('neel-search')` → bundled site-packages binary
  (verified from a neutral cwd — from the repo root the source tree shadows
  the installed package); live search → 20 real results. `twine check` passed.
- [phone] **Upload succeeded**: both files accepted; project live at
  <https://pypi.org/project/NeelSearchEngine/0.2.2/>.
- [phone] Post-publish verification:
  - `GET https://pypi.org/pypi/NeelSearchEngine/json` (UA
    NeoSearchEngine1.0/MozillaAndroind+11.9) → 200; name `NeelSearchEngine`,
    version 0.2.2, both files listed.
  - Fresh venv from /tmp (no repo on path): `pip install NeelSearchEngine` →
    installed from PyPI; `neel-search`, `neel-multishard`, `neel-afk` all run;
    `neelsearch`, `SearchEngine`, `MultiShard`, `neel_afk`, `neel_search_bin`
    import; bundled binary path resolves.
  - Live search from the PyPI-installed package: `MAX_RESULTS=2 neel-search
    search "python programming language"` → count 2, providers bing-rss /
    duckduckgo-lite / wikipedia all `ok`, real results (python.org).
- [repo] `scripts/build_package.sh` rewritten: builds via gitignored
  `.buildvenv` with the modern `build` toolchain so artifacts are always PEP
  503 normalized; sanity-checks artifact names and fails loudly otherwise.
  `.gitignore` adds `.buildvenv/`. Re-ran the script end-to-end successfully
  (reproduced both normalized artifacts).
- [repo] Docs updated to published reality: `PUBLISHING.md` (status block,
  build-in-venv requirement + why, .pypirc/twine upload steps, new-version
  flow, troubleshooting rows for both 400s + PEP 668), `README.md` (pip
  install NeelSearchEngine first + PyPI link), `SETUP.md`, `TUTORIAL.md`
  (no longer "not published yet"), this log.
- [repo] Committed + pushed.
- Security note: the API token was pasted into chat and is stored in
  `/root/.pypirc` (600). Recommend rotating it at
  <https://pypi.org/manage/account/token/> when convenient and updating
  `.pypirc` (or moving future releases to GitHub trusted publishing).
- Remaining limits: only the aarch64 Linux wheel + sdist are published (sdist
  needs Cargo); x86_64/macOS/Windows users need CI-built wheels (not set up
  yet); next release requires a version bump (PyPI blocks re-uploads of the
  same version).
- [repo] (~10:45) User asked for the long-term trusted-publishing setup.
  Added `.github/workflows/publish.yml`: triggers on `v*` tag pushes +
  manual `workflow_dispatch` (with `dry_run` input). Jobs: `test` (tag-vs-
  pyproject version check, `cargo test --locked`, release build, Python
  unittests) → `build` matrix (`ubuntu-latest` x86_64 wheel+sdist,
  `ubuntu-24.04-arm` aarch64 wheel; PEP 503 name check; artifacts uploaded)
  → `publish` (`pypa/gh-action-pypi-publish@release/v1`, `id-token: write`,
  no token/password — OIDC trusted publishing; PEP 740 attestations on by
  default). YAML validated. PUBLISHING.md: new section 4 (one-time PyPI
  publisher setup + tag-release flow + dry run), sections renumbered, 2 new
  troubleshooting rows (unknown publisher / duplicate-file errors).
- [user] Pending on PyPI side (project → Manage → Publishing → add
  publisher): Owner `Megumifushiguro-dissocrd`, repository `SearchEngine`,
  workflow `publish.yml`, Environment empty. After that: Actions dry-run to
  validate the pipeline, then first CI release (version bump → tag `v*`).
- [repo] (~11:00) User hit PyPI form errors on the publisher setup.
  Diagnosis: values copied from rendered chat carried invisible Unicode
  characters (U+2069 POP DIRECTIONAL ISOLATE), so PyPI rejected even
  `publish.yml` ("must end with .yml"). User also entered Environment
  `release` — adopted as best practice: publish job now declares
  `environment: name: release`; PUBLISHING.md table/troubleshooting updated
  with the invisible-character warning. Committed + pushed. User to re-enter
  the four values manually (Owner `Megumifushiguro-dissocrd`, repo
  `SearchEngine`, workflow `publish.yml`, Environment `release`).
- [repo] (~11:20) GitHub Actions dry run passed end-to-end
  (run 52733751892: Test ✓, Build linux-x86_64 ✓ wheel+sdist,
  Build linux-aarch64 ✓ wheel, Publish skipped as designed; only cosmetic
  Node.js 20 deprecation annotations). User configured the PyPI trusted
  publisher (Owner Megumifushiguro-dissocrd / SearchEngine / publish.yml /
  Environment: Any — accepts the workflow's `release` environment).
- [repo] Cut the first CI-driven release: version bumped to 0.2.3
  (pyproject.toml, Cargo.toml, Cargo.lock via `cargo update --workspace`),
  committed, tagged `v0.2.3`, pushed — GitHub Actions runs the publish
  workflow via trusted publishing (no token involved).
- [repo] (~11:35) v0.2.3 released entirely via GitHub Actions trusted
  publishing (run 52736013146: Test ✓, Build linux-x86_64 ✓, Build
  linux-aarch64 ✓, Publish ✓ with PEP 740 attestations — no token involved).
  PyPI now serves neelsearchengine-0.2.3 aarch64+x86_64 wheels + sdist; the
  simple index shows provenance/attestation links. Verified from a fresh
  venv: `pip install --no-cache-dir --upgrade NeelSearchEngine` → 0.2.3,
  `neel-search`/`neel-multishard` → 0.2.3, live search OK (all providers).
  Note: an immediately-following plain `pip install` first resolved 0.2.2
  from pip's HTTP cache of the simple index (normal PyPI propagation lag);
  `--upgrade` or `--no-cache-dir` picks 0.2.3 — not a packaging issue.
  Committed log + pushed; test venvs removed.

## Session 11 — HTTP reliability hardening + zyxobot.top timeout root cause (2026-12-30, ~11:40–12:20)

User report: `NeelSearchEngine().page("https://zyxobot.top/")` raised
`RuntimeError: ... Connection Failed: Connect error: connection timed out`.
Directive: inspect the whole repo first, trace the full HTTP path, find the
real root cause (do not assume a longer timeout fixes it), improve connection
reliability (configurable connect/overall timeouts, bounded retries with
exponential backoff, proper redirects, clear errors), preserve all APIs and
functionality, never disable TLS verification or fabricate results, add
tests, run fmt/test/build + the Python snippet. Workflow: EDIT → REVIEW →
FINAL CHECKUP.

- [phone] Root-cause inspection (before any edit):
  - Path traced: neelsearch.py `page()` → CLI subprocess → main.rs
    `eprintln!("error: {e}")` → lib.rs `page()` → search.rs `fetch_page()`
    → `get_with_retry()` → ureq 2.12.1 `call()`; the message is ureq's
    `ErrorKind::ConnectionFailed` + "Connect error" + io timeout
    (stream.rs:426) — i.e. the TCP connect phase never completed.
  - DNS at incident time: zyxobot.top → 176.100.39.73 (A only, no AAAA);
    identical via system resolver, Cloudflare DoH and Google DNS → not DNS
    pollution. Origin IP: AS58087 Florian Kolb / Datalix, Germany.
  - TCP at incident time: blackholed on 443/80/8080/8443/2053 from this
    network (curl 20s, no SYN-ACK); independent vantage points also failed —
    allorigins proxy returned HTTP 522 ("origin connection timed out") and
    the assistant webfetch timed out. Control: example.com connected in
    0.09–0.14s (IPv4+IPv6 egress healthy).
  - Root cause: transient server-side outage (origin down/firewalled at the
    time). The engine reported it faithfully; raising the timeout alone
    could not help (no SYN response at all). The "{url}: " prefix in the
    user's message is not produced by current source (older build or
    paraphrase); new errors always embed the URL explicitly.
  - Recovery confirmed same session: same IP, DNS unchanged; curl → 200
    (connect 0.36s, TLS 0.71s, total 3.5s — slow-ish origin). The exact task
    snippet then printed title "Zyxo - Leveling, giveaways and tickets for
    your server" + text successfully.
- [repo] EDIT — src/search.rs (additive; no public API changed):
  - Pure parsers `parse_secs_env`/`parse_count_env` + pub accessors:
    `http_timeout_secs` (HTTP_TIMEOUT, 25), `http_connect_timeout_secs`
    (HTTP_CONNECT_TIMEOUT, 10, capped by overall timeout), `http_retries`
    (HTTP_RETRIES, default 2, 0..=8), `http_max_redirects`
    (HTTP_MAX_REDIRECTS, default 5, 0..=20; 0 = return the 3xx).
  - `agent()` wires the configurable connect timeout + redirect limit.
  - Exponential backoff `backoff_ms_cfg` (250ms→500→1s→2s→4s cap);
    `get_with_retry` delegates to new testable `get_with_retry_cfg`.
  - `is_retryable` refined: transport errors except TooManyRedirects/
    InvalidUrl/UnknownScheme + statuses 429/500/502/503/504 (was: single
    fixed-250ms retry on any 5xx/transport).
  - New `describe_error`: URL + attempt count + phase classification (DNS /
    connect timeout / refused / unreachable / Io / redirect loop / invalid
    URL / HTTP status with hints) + underlying ureq message retained.
  - Security posture: rustls + bundled webpki-roots (TLS verification always
    on; pure Rust → Termux/Android-friendly); engine never downgrades
    https→http itself; server-issued redirects followed up to the limit and
    the final URL reported in PageContent.url (never silent); no fabricated
    results on failure.
- [repo] src/main.rs: --help ENV section lists the new vars; server startup
  prints an "HTTP: timeout/connect/retries/redirects" config line.
- [repo] Docs: README env table (+3 rows; HTTP_TIMEOUT row corrected),
  RULES.md engine_retries 1→2 + new connect_timeout_seconds/max_redirects.
- [repo] 10 new tests (scripted local TCP server helper): backoff schedule,
  env parsers, retry-then-succeed, bounded give-up with attempt count, no
  retry on 4xx, 429 retried, connection-refused clarity, redirect follow +
  final URL, redirect loop NOT retried, DNS failure includes URL.
- [repo] cargo fmt normalization disclosure: src/multishard.rs +
  src/bin/neel-multishard.rs show diffs because the Session 7 commits were
  never fmt-clean and FINAL CHECKUP requires `cargo fmt --check` to pass.
  Proven byte-identical to `rustfmt(HEAD)` for both files (diff vs a
  rustfmt-formatted HEAD copy is empty) — whitespace/re-wrapping/trailing
  commas only, zero semantic change; all multishard tests stay green.
- [phone] FINAL CHECKUP: `cargo fmt --check` ✓; `cargo test --locked` → 39
  passed (29 existing + 10 new) + 1 doc test, no warnings ✓;
  `cargo build --release --locked` ✓ (neel-search 3.4M, neel-multishard 2.2M);
  `python3 -m unittest test_neel_afk test_multishard` → 29 OK ✓ (package
  compatibility); task snippet on zyxobot.top → SUCCESS after origin
  recovery; controls: example.com page fetch ✓, live search count 12
  (bing-rss ok, duckduckgo-lite ok, wikipedia empty-transient) ✓.
- Remaining limits: origin outages are server-side — the engine now reports
  them with phase-level clarity after bounded retries instead of a bare ureq
  string; the aarch64 wheel on PyPI still bundles the pre-hardening 0.2.3
  binaries until a 0.2.4 release is cut; only Linux wheels published; the
  :8080 server (if still running) is the old 0.2.2 binary — restart onto the
  new build when convenient.
- [repo] (~12:40) v0.2.4 cut and verified via CI trusted publishing:
  version bump (pyproject/Cargo/lock), commit 5ec1fa5, tag v0.2.4 → GitHub
  Actions run 52747533180, all jobs ✓ (Test, Build x86_64, Build aarch64,
  Publish with attestations). PyPI serves neelsearchengine-0.2.4
  aarch64+x86_64 wheels + sdist; the simple index lagged the JSON API by
  ~1–2 min after publish (normal propagation).
- [phone] v0.2.4 verification: fresh venv `pip install --no-cache-dir
  NeelSearchEngine` → 0.2.4; `neel-search`/`neel-multishard --version` →
  0.2.4; `--help` lists HTTP_CONNECT_TIMEOUT / HTTP_RETRIES /
  HTTP_MAX_REDIRECTS; the task snippet `engine.page("https://zyxobot.top/")`
  → SUCCESS (title "Zyxo - Leveling, giveaways and tickets for your server"
  + text); hardened error path live demo vs a TEST-NET blackhole
  (HTTP_CONNECT_TIMEOUT=2 HTTP_RETRIES=1): "fetch failed for
  http://192.0.2.1/ after 2 attempts: TCP connect timed out — the server did
  not answer the connection attempt; it is likely down, overloaded, or
  filtering this network. Underlying error: ..." with exit code 1 (honest
  failure, nothing fabricated).
- [phone] Correction to the Session 11 root-cause note: ureq 2.12.1's own
  Error Display embeds the request URL ("{url}: Connection Failed: ..."), so
  the "{url}: " prefix in the user's original message WAS current-code
  behavior (not an older build). The new describe_error keeps the URL and
  adds attempt count + phase classification + hint on top.
- [phone] Local server hygiene: killed the stale Session 9 test leftover
  (PORT=8091, PID 32255, 0.2.2 venv in /tmp) and the old :8080 server
  (PID 31415, pre-hardening binary); rebuilt target/release at 0.2.4 (1m06s)
  and restarted → /health 0.2.4, startup line "HTTP: timeout 25s · connect
  10s · retries 2 · max redirects 5"; smoke tests: /api/search count 2, all
  providers ok; /page zyxobot.top → title + final URL ✓.
- [repo] Committed log + pushed. `pip install --upgrade NeelSearchEngine`
  now delivers the hardened 0.2.4 binaries (Linux x86_64 + aarch64).
- [user] (~13:00) Termux/Android end-to-end verification on the user's own
  device: `pip install NeelSearchEngine` correctly skipped the glibc
  manylinux wheels (Termux = bionic libc, tag `android_24_arm64_v8a`),
  downloaded the PyPI sdist, compiled both Rust binaries natively with the
  Termux Rust toolchain and installed 0.2.4. Runtime checks all passed:
  `neel-search --version` → 0.2.4; `neel-search page
  "https://zyxobot.top/"` → full JSON (title "Zyxo - Leveling, giveaways and
  tickets for your server", complete text, truncated:false); Python API
  `NeelSearchEngine().page(...)` → title printed. The Android/Termux
  compatibility requirement is now proven on real hardware (sdist → native
  build → bundled binary → CLI + Python wrapper).

## Session 12 — MultiShard: visible Discord-style divide + Afk_time idle sleep (2026-12-30, ~13:15–13:50)

User spec: (1) a batch like 20 searches must divide across shards
Discord-sharding style; (2) shards must really run searches — test query
"Who is Neel Madanlal"; (3) `Afk_time` semantics: set to N → if no search
requests arrive, the system goes to sleep. "And now make the changes."

- [repo] Inspected first: `search_many` already divided batches Discord-style
  (`wave_limit = shards × capacity`; round-robin `pool[idx % pool.len()]`;
  20 queries with Sharding:2 → alpha 10 / beta 10 concurrent). Live-confirmed:
  20 × "Who is Neel Madanlal" → search_count 20, shards_used [alpha, beta],
  errors []. Two real gaps: the divide was invisible in output, and shard
  idle sleep was driven only by `MultiShard_sleep_after`, not `Afk_time`.
- [repo] Changes (src/multishard.rs):
  - merged output now includes `shard_counts` — searches per shard (e.g.
    {"alpha": 10, "beta": 10}): the divide, made visible.
  - shard idle-sleep fallback chain: explicit `MultiShard_sleep_after` wins →
    else `Afk_time` governs ("no search requests for N seconds → sleep") →
    else 30 default. An invalid Afk_time falls back to the default instead of
    failing config loading.
- [repo] Tests: 2 new Rust tests (sleep_after_falls_back_to_afk_time;
  merge_counts_searches_per_shard) + 2 new Python integration tests
  (test_twenty_queries_divide_across_two_shards_discord_style;
  test_afk_time_governs_shard_sleep_when_sleep_after_unset).
  `cargo test` → 41 passed (+1 doc test), no warnings;
  `python3 -m unittest test_neel_afk test_multishard` → 31 OK;
  `cargo fmt --check` ✓; `cargo build --release --locked` ✓.
- [phone] Live demos (engine :8080 v0.2.4, freshly rebuilt native binary):
  - 20 × "Who is Neel Madanlal" → `shard_counts: {'alpha': 10, 'beta': 10}`,
    shards_used [alpha, beta], errors [], 3 unique results after dedupe
    (identical queries dedupe by URL — alpha found 2, beta 1), real
    DuckDuckGo hits with shard attribution.
  - Afk_time-driven sleep: temp config with only `Afk_time: 3` →
    `sleep_after_seconds: 3.0`; search woke alpha; 4.5s idle → alpha
    sleeping; next request woke it (wake_count 1/1, round-robin sent the
    second query to beta). Matches the user spec exactly.
- [repo] Docs: README, SETUP (table + divide explanation + sleep bullet,
  incl. `shard_counts`), AFK (table + merge description + idle sleep),
  RULES.md, TUTORIAL (table) — all document the Afk_time fallback chain.
  Committed + pushed.
- Notes: repo afk_config.json keeps both keys (Afk_time 30 +
  MultiShard_sleep_after 30.0 — consistent; explicit key wins). The change
  is not on PyPI yet (0.2.4 binaries predate it) — a 0.2.5 release awaits
  the user's go-ahead.
- [repo] (~14:10) v0.2.5 released via CI trusted publishing (user asked how to
  update via pip → release cut: commit ca0c29d, tag v0.2.5, run 52763234756,
  all jobs ✓). PyPI now serves neelsearchengine-0.2.5 aarch64+x86_64 wheels +
  sdist. Verified: JSON API and simple index propagated ~1 min apart (normal);
  fresh venv `pip install --no-cache-dir NeelSearchEngine` → 0.2.5;
  `neel-search`/`neel-multishard --version` → 0.2.5; functional check from the
  installed package: 2-query merge → `shard_counts: {'alpha': 1, 'beta': 1}`,
  errors []. Termux upgrade path given: `pip install --upgrade NeelSearchEngine`
  (sdist native rebuild) or `git pull && pip install . --force-reinstall` from
  ~/SearchEngine.
- [repo] (~14:40) Fixed the server bind panic (src/main.rs server_mode): a
  port conflict used to `panic!("could not bind ...")` (exit 101) — which
  confused the Termux upgrade when a stale 0.2.4 engine still held :8080.
  Now prints an actionable error (is another instance running? pgrep/kill
  hint; PORT=<port> alternative) and exits 1. Verified: cargo fmt ✓, 41 tests
  ✓, release build ✓; live bind-conflict test → friendly message + exit 1;
  PORT=8099 binds fine; local :8080 server restarted → /health 0.2.5.
- [phone] Termux upgrade diagnostics (user-reported): 0.2.5 installed cleanly
  (sdist → native `android_24_arm64_v8a` build, 2.84 MB wheel;
  neel-search/neel-multishard --version → 0.2.5). Two environment issues,
  not package bugs: (1) stale 0.2.4 engine holding :8080 → new server could
  not bind (motivated the bind fix above); (2) running the MultiShard test
  from ~/SearchEngine let the stale repo checkout shadow the installed
  package (cwd first on sys.path → repo MultiShard.py / old repo target
  binary → merge output without `shard_counts` → KeyError). Fix communicated:
  kill the stale server, `git pull` the checkout, and run the test from home
  so the installed 0.2.5 package wins.
- [phone] (~14:47) User-requested stress benchmark: fresh venv installed
  NeelSearchEngine 0.2.5 from PyPI; custom driver (scratch, /tmp/opencode/
  neel100/bench100.py) fired 100 unique real-website queries through
  MultiShard with 10 named shards (capacity 10) at the local :8080 engine,
  sampling /proc CPU/RAM/threads + disk throughout and tailing the native
  event log live. Results: wall 34.3s; divide exactly 10/shard; 100/100
  searches returned results (500 web results), 0 errors; latency avg 2.62s /
  p95 7.02s / max 8.06s; providers under burst: bing-rss 100 ok,
  duckduckgo-lite 8 ok/57 empty/35 error and wikipedia 11 ok/89 error (upstream
  rate-limiting of the burst, reported honestly per provider, nothing
  fabricated); engine CPU 4.81s (~0.14 cores), peak RSS 15.4 MB, peak 51
  threads; MultiShard process CPU 0.19s, peak RSS 3.0 MB, 12 threads; system
  RAM peak 4648 MB (61.1%, whole-phone); run artifacts ~0.09 MB (filesystem
  delta 13.09 MB includes unrelated background writes). Native event log
  verified exactly 100 dispatch / 100 complete / 10 wake / 10 sleep.
- [phone] (~15:20) AFK system live test (user request: real logs, RAM, CPU,
  storage): orchestrator (/tmp/opencode/afk_test/run_afk_test.py) ran the real
  neel_afk.py daemon (Afk_time=6s, Poll_interval=0.5s, Indexed=true into a
  dedicated Directory) against the live :8080 engine (pid 28197, v0.2.5).
  Full lifecycle verified from daemon.log/events.jsonl: ACTIVE → auto
  enter_afk after 6.38s idle (engine pinned to best core [7]; sysfs offlining
  of cpu1-6 honestly degraded with PermissionError — offlined=[], no fake
  success) → REAL search while AFK → exit_afk on activity (affinity restored
  0-7; engine threads 4→9, cpu 2.0→14.0%) → second enter_afk (6.49s idle) →
  SIGTERM → "restoring policy and stopping", exit 0. Evidence: 257 metric rows
  (daemon cpu avg 2.40% / max 26.18%, proc_sum_fallback), events with engine
  stats deltas (searches 100→101 — exactly the one test search, own-poll
  subtraction working). Resources: daemon RSS ~28.6 MB; engine RSS 1.4 idle →
  5.24 MB peak; system RAM avg/peak 4624/4648 MB (61%, whole phone); storage
  artifacts 183 KB total (metrics.jsonl 90 KB, llm_context 12 KB, status 9.5 KB,
  index 6.9 KB, events 4.9 KB, benchmark 3.8 KB, cpu_policy_state 225 B);
  disk 64.94% used, test wrote ~0.2 MB. --benchmark cached mode: 6/6 ok,
  wall 0.087s, 69.2 req/s, cpu peak 16.74%, latency avg 12.1 ms; warmup
  real-web 0.84s all providers ok. --benchmark-live (4 unique queries) timed
  out at 300s: DDG/Wikipedia still recovering from the 100-website burst and
  the live run's internal daemon session pinned the engine mid-run; the
  killed subprocess left engine affinity at [7] — detected and RESTORED to
  0-7 (health ok afterwards). Live benchmark deferred until providers
  recover (session 5 precedent: 1.885s wall when healthy). Committed + pushed.

## Session 13 — v0.2.6: platform-aware cargo-missing guidance (2026-12-30, ~16:00–16:40)

User report: a second phone failed `pip install NeelSearchEngine` with
"RuntimeError: cargo not found while building NeelSearchEngine ...
failed-wheel-build-for-install".

- [phone] Diagnosis: that phone runs an Android-userland Python (platform
  tag `android_*`), so neither published glibc manylinux_2_34 wheel
  (x86_64/aarch64) matches; pip correctly fell back to the sdist, whose
  build compiles the Rust engine via cargo — and that phone has no Rust
  toolchain. Not a package defect: the sdist path needs a one-time
  `pkg install rust` (Termux) or rustup (Linux/macOS). The old error text
  said none of this.
- [repo] setup.py: new `_cargo_missing_message()` raised instead of the
  one-line RuntimeError. Platform-aware guidance:
    - Termux/Android detected via /data/data/com.termux, TERMUX_VERSION env,
      or sysconfig.get_platform() containing "android" — the ANDROID USPACE
      python, deliberately NOT platform.platform(), whose kernel string says
      "android13" on glibc Ubuntu containers running on Android kernels and
      would misroute them to Termux hints (verified on this phone:
      `linux-aarch64` userland → rustup hint);
    - Termux branch: `pkg update && pkg install -y rust` + retry (+
      binutils/clang hint for linker issues);
    - other branch: rustup one-liner + note that prebuilt wheels cover
      glibc Linux only + CARGO=/path/to/cargo escape hatch.
- [repo] Docs: README pip section (Termux paragraph), SETUP.md (Termux
  subsection), PUBLISHING.md (troubleshooting row + bionic/manylinux note),
  TUTORIAL.md (new Termux row; fixed the stale "Not on PyPI yet" row —
  published since 0.2.2).
- [repo] Version bumped to 0.2.6 (pyproject + Cargo + lock). 0.2.6 also
  carries the post-0.2.5 server bind-conflict fix (friendly error, exit 1)
  and the Session 10–12 logs.
- [phone] Verification: py_compile OK; hint function exercised for both
  branches (glibc userland → rustup hint; TERMUX_VERSION set → pkg hint);
  cargo fmt --check ✓; cargo test --locked → 41 passed; wheel+sdist 0.2.6
  built via .buildvenv (first attempt hit a transient isolated-backend
  error; clean rebuild: neelsearchengine-0.2.6-py3-none-manylinux_2_34_
  aarch64.whl, 2.9 MB); python3 -m unittest → 31 OK.
- [repo] Committed, tagged v0.2.6, pushed; CI trusted publishing runs;
  PyPI verification appended on completion.
- [repo] (~16:50) Push initially rejected: the user had edited README.md on
  GitHub (two commits: a "## Test" section with their own 10-shard/100-web
  numbers — CPU 3.9%, RAM 23MB, 0 errors, ~1 min build — and a
  "Fact: Tested mobile" phone list: Redmi 13C 5G, Vivo Y19, Galaxy A04e,
  Galaxy A03, Redmi Note 7s, Redmi Note 13 5G). The v0.2.6 release commit
  rebased cleanly on top (both sides' README sections intact). Their web
  edit had accidentally replaced the "## License" heading and dropped the
  "MIT" body line; the section was restored at the file end (trailing
  whitespace cleaned, user content untouched) and folded into the release
  commit before tagging. Tag v0.2.6 moved to the rebased commit; pushed.
- [repo] (~17:10) v0.2.6 verified: CI run 52792731874 all jobs ✓ (Test,
  Build x86_64, Build aarch64, Publish — trusted publishing, no token).
  PyPI latest = 0.2.6 with neelsearchengine-0.2.6 aarch64+x86_64 wheels +
  sdist (JSON API updated first; simple index +~25s, normal). Fresh venv
  `pip install --no-cache-dir --upgrade NeelSearchEngine` → 0.2.6 (first
  attempt hit index lag and got 0.2.5, retry got 0.2.6);
  neel-search/neel-multishard --version → 0.2.6; imports OK. Extracted
  setup.py from the PUBLISHED sdist: contains _cargo_missing_message with
  the Termux `pkg install -y rust` guidance and the rustup branch — so the
  second phone's next failed install self-explains. Committed + pushed.

## Session 14 — turbo super-fast engine + download.md AI guide (2026-12-30, ~17:20–18:05)

User request: (1) a downloadable `download.md` a user hands to any AI, and
the AI understands it and generates code — generated code must compulsory
include the NeelSearchEngine import; (2) "super-fast code": complex, all hot
paths in Rust for speed.

- [repo] New Rust module `src/turbo.rs` (~460 lines incl. 9 offline unit
  tests) — the super-fast engine:
  - `run_pool`: bounded thread pool (channel-per-worker — std mpsc Receiver
    is not cloneable; round-robin static split, input order restored via
    index tags; threads clamped 1..=16).
  - `turbo_search`: parallel fan-out of up to MAX_QUERIES=500 (honest guard
    error) through the existing provider engine (`web_search_detailed`:
    DDG Lite + Bing RSS + Wikipedia in parallel, hardened HTTP layer).
  - `aggregate`: global dedupe via `search::dedupe_key` (made pub),
    cross-query hit ranking (hits desc, stable first-seen tie-break,
    queries/engines per URL), per-query limit (0=unlimited), latency stats
    (avg/min/p50/p95/max), throughput qps, provider ok/empty/error tallies,
    per_query + ranked_top sections. Schema `neel-turbo/v1`.
- [repo] Wiring: `pub mod turbo` (lib.rs); main.rs `turbo` subcommand
  (positional queries | `--file F` | `--stdin`; `--threads/--limit/--top`;
  clamp + honest errors, exit 1); help + endpoints line; `/download.md`
  route serves the guide embedded via `include_str!` (text/markdown).
  MANIFEST.in ships download.md in the sdist; publish.yml CI test job now
  runs `test_turbo` too.
- [repo] `neelsearch.py`: `.turbo(queries, threads=4, limit=5, top=20)` —
  thin subprocess shim (all heavy lifting stays in Rust); ValueError on
  empty list; RuntimeError with the honest CLI stderr. New `test_turbo.py`
  (3 mocked-subprocess tests pin argv/JSON/error contract).
- [repo] `download.md` (~10 KB) — AI Integration Guide: what the engine is;
  install (pip / Termux / cargo); **hard contract R1–R6** for AI-generated
  code (R1: every snippet MUST contain `from neelsearch import
  NeelSearchEngine`; R2: only real APIs; R3: never fabricate results;
  R4: speed work goes in the Rust core — section 5 map; R5: honest
  try/except RuntimeError; R6: runnable __main__ demo); full API reference
  (search/page/turbo, SearchAfk sharding, CLI, HTTP endpoints); 5 generation
  templates T1–T5; AI self-check checklist. Served live at GET /download.md.
- [phone] Verification: cargo fmt --check ✓; cargo test --locked → **50
  passed** (41 + 9 new turbo) + 1 doc test, no warnings ✓; python unittest
  → **34 OK** (31 + 3) ✓; release build ✓ (neel-search 3.5M). Live:
  server restarted (health 0.2.6); /download.md → 200, 10,218 bytes,
  text/markdown ✓; turbo CLI 6 real queries × 3 threads → wall **1.98s**,
  **3.03 q/s**, 6/6 ok, 0 empty/errors, 18 results (all unique), providers
  6/6 ok everywhere (fully recovered), latency avg 0.90s / p95 1.07s,
  ranked_top real ✓; `--file` mode 2 queries ✓; `--stdin` 1 query ✓;
  Python `.turbo()` wrapper → 2 queries, top hit https://releases.rs/ ✓.
- Note: turbo + download.md are unreleased — they ship with the next
  version bump (0.2.7) on the user's go-ahead. Committed + pushed.

## Session 15 — KittenBridge: api/LLM ⇄ NeelSearchEngine bridge (2026-12-30, ~18:10–19:00)

User request: add an import called `import KittenBridge` whose main thing is
connecting `api =====> KittenBridge =====> NeelSearchEngine`, usable for LLMs
running on device or via API; add rules for it and update download.md.

- [repo] New `KittenBridge.py` (~380 lines, stdlib-only — all search stays
  in the Rust engine; the bridge is thin orchestration):
  - `KittenBridge(engine=None, llm="none", device_url, device_model,
    api_base, timeout)`; `.ask(question, llm=None, limit=5, deep=0)` →
    {ok, question, llm, answer, llm_model, citations[{n,title,url,engine,
    snippet}], search{count,providers}, elapsed_s, error}; `.search()` /
    `.page()` passthroughs; `.handle_request(dict)` API entry (never raises
    on bad input).
  - LLM modes: "none" (search-only, answer=null), "device" (on-device
    OpenAI-compatible — Ollama default
    http://127.0.0.1:11434/v1/chat/completions; env KITTEN_DEVICE_LLM_URL /
    KITTEN_DEVICE_MODEL, no key), "api" (cloud OpenAI-compatible —
    OPENAI_API_KEY required with an honest error when missing,
    OPENAI_BASE_URL, KITTEN_API_MODEL/OPENAI_MODEL).
  - Grounding: system prompt + numbered results + "answer ONLY from the
    provided results, cite [n]"; LLM failure → answer null + honest error;
    engine failure → RuntimeError (wrapper contract) or the error field via
    handle_request. Nothing fabricated, ever.
  - HTTP API: `python3 KittenBridge.py --serve [--port 8090]` (127.0.0.1
    bind) → POST /bridge {"query","llm","limit","deep"}, GET /health,
    GET / info, CORS; one-shot CLI `--ask "..." [--llm none|device|api]`.
- [repo] Packaging: py-modules += KittenBridge (pip users get
  `import KittenBridge`); MANIFEST.in include; CI test job now runs
  test_kittenbridge too.
- [repo] `test_kittenbridge.py`: 9 tests (fake engine + mocked LLM + real
  local HTTP server on an ephemeral port): citations only from real
  results, device-prompt grounding (URLs + "ONLY from" present),
  LLM-failure honesty, missing-key honesty, limit/deep clamping,
  engine-failure propagation, request validation, /bridge + /health over
  HTTP. Full suite: **43 OK** (31 + 3 turbo + 9 kittenbridge).
- [repo] download.md updated: section 1 (KittenBridge bullet + module list),
  NEW RULES **R7** (LLM wiring must route through KittenBridge — never
  hand-roll an ungrounded LLM call) + **R8** (LLM answers ONLY from
  provided results, cite [n], honest null+error), section 4.5 full API
  reference (modes/env/methods/HTTP/CLI), Rust-core map row, templates
  T6 (device/api ask) + T7 (HTTP API client), 2 new self-check items.
- [phone] Live verification: `import KittenBridge` ✓; one-shot
  `--ask "who is neel madanlal" --llm none` → ok, 3 real citations
  (Neel Nanda / NEEL BUILDERS / MahaRERA), 0.94s; HTTP server on 8090:
  /health ok, GET / flow info, POST /bridge → ok with 3 real citations ✓
  (the literal api→bridge→engine path); device path proven with a mock
  OpenAI-compatible endpoint (no real on-device model installed here):
  llm=device → grounded answer + 3 citations, 1.22s ✓. Demo server
  stopped afterwards (start anytime with --serve).
- Note: KittenBridge is unreleased — ships with the next version bump
  (0.2.7) on the user's go-ahead, together with turbo + download.md.

## Session 16 — research pipeline + download.md rules rewrite + v0.2.7 (2026-12-30, ~19:00–19:55)

User: "add an insane update + make 0.2.7, add more things and rules, make
the explanation more easier; import NeelSearchEngine compulsory; KittenBridge
is used when user wants LLM — KittenBridge is OPTIONAL according to user."

- [repo] INSANE UPDATE — `src/research.rs` (new Rust module + 5 unit tests):
  `neel-search research "topic"` pipeline — live search → top-N pages fetched
  IN PARALLEL (reuses the turbo thread pool) → cited digest (JSON
  `neel-research/v1` or raw Markdown). Options: --pages 0-10 (0 =
  snippet-only top-5 digest, no fetches), --chars 200-20000 unicode-safe
  excerpts, --format json|md. Per-source honesty: page ok → excerpt + final
  url + truncated + elapsed_s; page failure → {ok:false,error}; pages=0 →
  page:null. Stats: wall_seconds, pages_fetched/ok/failed, providers.
  Wired: lib.rs module, research CLI branch, /research?q=[&pages&chars&
  format] route (md → text/markdown, 400 missing q, 502 upstream), help +
  endpoints line, neelsearch.py .research() shim (json → report; md →
  {topic, markdown}), test_research.py (3 mocked tests), CI test job runs it.
- [repo] download.md REWRITTEN for clarity: simple words throughout, the
  compulsory import (`from neelsearch import NeelSearchEngine`) elevated to
  its own section 3, rules expanded to R1–R9 — R7 revised: KittenBridge is
  OPTIONAL (only when the user wants an LLM; absent otherwise; never
  hand-roll ungrounded LLM calls), R8 LLM honesty, R9 bulk work uses
  turbo/research; templates T1–T8 (new T4 research digest); env table;
  Rust core map includes research.rs; self-check checklist updated.
- [repo] Review catch: the /download.md route lost its .to_string() during
  the /research edit (E0308) — fixed before building.
- [phone] Verification: cargo fmt --check ✓; cargo test --locked → **55
  passed** (50 + 5 research) + 1 doc test, no warnings ✓; python unittest
  → **46 OK** (31 + 3 turbo + 9 kittenbridge + 3 research) ✓; release
  build ✓ (1m29s). Live demos: research CLI json ("who is neel madanlal",
  2 pages) → 2/2 pages ok, 2.0s, all 3 providers ok, real 1200-char
  excerpts (Neel Nanda about page; MahaRERA details); research CLI md
  ("rust programming language") → clean cited digest (rust-lang.org,
  "Version 1.101.0" excerpt); /research route json → 2 sources/2 ok/2.11s
  + md → digest ✓; wrapper .research() → json 2/2 ok 1.18s + md digest ✓.
- [repo] Version bumped to 0.2.7 (pyproject + Cargo + lock); committed,
  tagged v0.2.7, pushed — CI trusted publishing runs; verification
  appended on completion.
- [repo] (~20:20) v0.2.7 verified: CI run 52816050993 all jobs ✓ (Test,
  Build x86_64, Build aarch64, Publish — trusted publishing, no token).
  PyPI latest = 0.2.7 with aarch64+x86_64 wheels (2942/3081 KB) + sdist
  (131 KB). First install attempt resolved 0.2.6 from the lagging simple
  index (no research subcommand / no KittenBridge — the known propagation
  pattern); the retry installed 0.2.7 cleanly. Verified from the fresh
  venv: research CLI markdown digest ✓ ("# Research digest: rust release",
  1 source, 1.48s); `import KittenBridge` ✓; engine.turbo/.research/
  .search/.page all callable ✓; wrapper .research() live ✓ (1 source,
  pages_ok 1, 1.18s). Verification venv cleaned. Committed + pushed.

## Session 17 — MultiShard first-class: plan preview + shard_counts_of + rule R10 (2026-12-30, ~20:40–21:15)

User report: `gemini_multishard.py` on Termux raised `KeyError: 'shard_counts'`
(line 28). Proven diagnosis: shard_counts exists ONLY in `search_many(merge=True)`
output (added 0.2.5, commit e837896); single `search()` dicts and `merge=False`
lists lack it — plus the Termux repo checkout may be stale. (The pasted
`**Yes.**:: command not found` was chat text accidentally pasted into bash —
harmless.) User follow-up: "add Import MultiShard + some complex code and
rules, now work, when you done then ping me."

- [repo] Native `plan` op — single source of truth (no Python logic drift):
  src/multishard.rs pure `planned_pool_names` (mirrors ensure_shards naming:
  existing → named cycle → shard-{idx} → collision suffix) + `wave_plan`
  (mirrors search_many wave chunking + round-robin); `MultiShard::plan()`
  composes the preview envelope (queries_run, skipped_empty, sharding,
  shard_pool, capacity_per_shard, wave_limit, waves[].assignments
  [{index,query,shard,shard_id}], note); stdio "plan" op wired in
  src/bin/neel-multishard.rs. 2 new Rust unit tests.
- [repo] MultiShard.py shim: `.plan(queries)` passthrough + module-level
  `shard_counts_of(out)` — safe per-shard counts from ANY output shape
  (merge dict / array / single dict / None; NEVER a KeyError — the direct
  fix for the user's bug class) + `__all__`.
- [repo] test_multishard.py: +2 tests (plan preview without searching via
  the native binary; shard_counts_of every shape).
- [repo] download.md: section 6.3 rewritten as the full MultiShard API
  reference (import forms, method table incl. plan/shard_counts_of, merge
  semantics); NEW RULE **R10** (MultiShard contract: shard_counts only with
  merge=True, else use shard_counts_of — never index arrays/single dicts;
  plan() previews big divides; sharding only when the user wants it);
  R9 updated; T5 template now uses plan + shard_counts_of; checklist +
  Rust-core map updated.
- [phone] Verification: cargo fmt --check ✓; cargo test --locked → **57
  passed** (55 + 2) + 1 doc test, no warnings ✓; cargo build --release
  --locked ✓ (1m36s); python unittest → **48 OK** (46 + 2) ✓.
- [phone] Live demos: plan() preview without executing searches (pool
  [alpha, beta], capacity 10, wave_limit 20, q1→alpha q2→beta …); 20×
  "Who is Neel Madanlal" merge → shard_counts {alpha: 10, beta: 10},
  errors 0, shard_counts_of matches. Mid-demo the :8080 engine process was
  found dead (Android reaped the background process; connection-refused —
  MultiShard reported it honestly); restarted via setsid (survives shell
  reaping), health 0.2.7, clean rerun done.
- Note: unreleased — ships with the next version bump (0.2.8) on the
  user's go-ahead.
- [repo] (~21:20) Cut v0.2.8: version bumped (pyproject + Cargo + lock via
  `cargo update --workspace`), committed, tagged v0.2.8, pushed — CI trusted
  publishing runs. Release content = Session 17 (native `plan` divide
  preview + `shard_counts_of` safe helper + rule R10 + MultiShard docs) on
  top of 0.2.7 (research/turbo/KittenBridge/download.md). Verification
  appended on completion.
- [repo] (~21:45) v0.2.8 verified: CI run 52825762364 all jobs ✓ (Test,
  Build x86_64, Build aarch64, Publish — trusted publishing, no token).
  PyPI latest = 0.2.8 with aarch64+x86_64 wheels (2947/3088 KB) + sdist
  (133 KB). Fresh-venv install needed 2 attempts (simple-index propagation
  lag — first resolved 0.2.7, then 0.2.8; the known pattern). Verified from
  the installed package: plan() previews the divide without searching
  (pool [alpha, beta], capacity 10, wave_limit 20, q1→alpha q2→beta
  round-robin); shard_counts_of handles merge dict / array / single dict /
  None — never a KeyError. Verification venv cleaned. Committed + pushed.

## Session 18 — Full 3-pass repo audit (autonomous, user asleep): bugs found + fixed (2026-12-30, ~21:50–22:45)

User instruction: "Scan every file properly, find the bug and then solve it...
check 3 times... work 4 hours... don't ask me anything, just decide on your
own." Also reported a Termux ImportError (`test_multishard.py` importing
`shard_counts_of` from a stale `~/SearchEngine` checkout — repo code is
correct since Session 17; user-side `git pull` needed, noted in the report).

- [repo] Pass 1 (Rust core + wiring): read main.rs (turbo/research branches +
  routes), lib.rs (cache/ask/page), util.rs, turbo.rs, research.rs, the
  multishard.rs plan addition, bin stdio dispatch; light rescan of search.rs
  (Session 11-hardened) and ai/render/stats (unchanged since the Session 4
  audit). Result: clean — no Rust bugs; 57 tests green.
- [repo] Pass 2 (Python + packaging): MultiShard.py full read → 2 real bugs
  (silent op-level error dicts; str queries iterated per letter). neelsearch.py
  → turbo str bug + `__main__` mode gap. SearchEngine.py clean. KittenBridge.py
  → raw bind traceback. setup.py / build_package.sh / example_ondevice_llm.py
  clean; all 3 configs validated via native --status. MANIFEST.in → test
  files missing from the sdist.
- [repo] Pass 3 (docs + CI): PUBLISHING.md status pinned a stale 0.2.2 →
  rewritten evergreen; TUTORIAL.md 3 stale version refs fixed; README/RULES/
  download.md/SETUP/AFK current; publish.yml runs all 5 test files ✓.
- [repo] Fixes (6 code + 4 doc + 3 tests):
  1. MultiShard.py `_request` now raises RuntimeError on op-level errors for
     status/plan/sleep_idle/check_ram/close (a stale binary's "unknown op"
     dict can no longer masquerade as a result — the KeyError trap class);
     search/search_many keep their per-query honest errors by design.
  2. MultiShard.py `search_many`/`plan` coerce a single str query to [str]
     (was: one query per letter).
  3. neelsearch.py `turbo` same str coercion.
  4. neelsearch.py `__main__` delegates turbo/research/... to the native CLI.
  5. KittenBridge.py `serve()` friendly bind error + exit 1 (parity with the
     Rust engine bind fix).
  6. MANIFEST.in ships the 5 test files in the sdist.
  7-9. Regression tests: turbo str coercion; shim search_many/plan str
     coercion + op-level error raising (FakeProc stub, no binary needed).
  Docs: PUBLISHING status evergreen; 3 TUTORIAL stale refs.
- [phone] Verification: python unittest → **51 OK** (48 + 3 new); the 3 new
  regression tests pass individually; sdist smoke build includes all test
  files + KittenBridge.py + download.md. No Rust changes → cargo suite stays
  57 green (0.2.8 verification).
- Note: fixes are on main, unreleased — they ship with the next bump (0.2.9)
  on the user's go-ahead. Committed + pushed.

## Session 19 — UI theme (black → dark blue) + NeelSearchEngine full test (2027-01-01)

- [repo] User: no "jarvis" name anywhere + app colors from black → dark blue.
  Search: ZERO matches for "jarvis" in the working tree AND the entire git
  history (`git log -S jarvis -i` empty) — nothing to remove; the zyxo links
  in README are the user's own content, untouched. Restyled src/render.rs
  CSS: body background now a fixed vertical gradient #000000 → #02060f →
  #071230 → #0b1d4a (black → dark blue); purple accents swapped to the blue
  family (logo gradient #4f8dff→#8cc6ff, button #1d4ed8→#3b82f6 + hover,
  focus ring, AI-box tint, brand/title colors); errors stay red, URLs keep
  green. Rebuilt; server restarted — delivered HTML on / and /search carries
  the gradient (verified via curl); /health now reports 0.2.8.
- [phone] Engine test battery (user: "test the search engine" → clarified
  "I mean NeelSearchEngine"). HTTP 7/7: HTML search page (18 live results,
  theme served), API search (3/3 providers ok), cache (cache_hits 0→1),
  page fetch, suggest, error cases 400/400/404/400, stats. CLI: version
  0.2.8, search (16 results), page, turbo 3/3 live, research markdown
  digest, empty query → usage exit 2, invalid URL → honest error exit 1.
  NeelSearchEngine wrapper 12/12: binary discovery; search (18 results,
  2.93s, all providers ok); deep=2 (22 results, answer None honest); page;
  page(invalid) → RuntimeError; turbo list 3/3 (1.14s, ranked_top); turbo
  single string → queries_run 1 (Session 18 audit fix verified live);
  research json (page ok, 300-char excerpt) + md; search("   ") → honest
  RuntimeError; _find_local alias; custom timeout.
- Note: theme + Session 18 audit fixes are unreleased — they ship with the
  next bump (0.2.9) on the user's go-ahead.

## Session 20 — 0.2.9 mega-batch: phone-first resilience & ops (2027-01-01)

User ask: "more files, more features, faster compile+run, lower specs, add
more 5000 lines, make 0.2.9". Delivered autonomously — every line tested,
nothing padded (honest count below).

### What shipped (batches A–H)
- **A** `7654424` — per-provider circuit breaker (`src/breaker.rs`,
  NEEL_CB_THRESHOLD/COOLDOWN), provider observability (`src/provstats.rs`,
  calls/ok/empty/error/latency/last-error), single-flight query
  coalescing (`src/singleflight.rs` — identical concurrent queries share
  ONE provider run; panics become honest errors, waiters never hang). +14 tests.
- **B** `8a9b127` — persistent disk cache (`src/diskcache.rs`, JSONL,
  NEEL_DISK_CACHE_MB budget, atomic compaction, survives Android kills) +
  NEEL_CACHE_MAX_ENTRIES knob. Measured: same query 1.13s → 0.27s in a
  FRESH process. +4 tests.
- **C** `83092a6` — query history (`src/history.rs`, bounded, grep),
  `neel-search doctor [--live]`, `neel-search schema` JSON Schemas
  (`src/schema.rs`), `history`, `stats`, `clear-cache` CLI; `/schema`
  endpoint; `/stats` now exposes disk hits, coalesced flights, per-provider
  latency, breaker states. +7 tests.
- **D** `05728db` — Python ops surface: `.schema() .history() .stats()
  .doctor() .clear_cache() .clear_history()` + `test_ops.py` (14 mocked).
- **F** `bc87150` — `tests/http_api.rs`: 10 END-TO-END tests spawning the
  real server binary (first e2e coverage the repo ever had; CI-safe, no
  network) + port-race fix learned the hard way.
- **G** `bc87150` — `neel-search watch "q" [--interval S --times N]
  [--json]` (`src/watch.rs`, neel-watch/v1): polls a query, diffs results
  by normalized URL; first successful poll = baseline (no fake additions);
  failed polls recorded honestly. +7 tests. + watch-report schema (9 total).
- **H** `bc87150` — `test_ops_live.py`: 8 live wrapper tests against the
  REAL binary on network-free routes (temp stores, env-scoped).

### Compile-speed measurement (honest, clean builds, 111 crates each)
- old profile (lto=true): 197s · new profile (lto="thin", codegen-units=4):
  190s — ~3.5% faster wall time on this box. The real win for phones:
  fat LTO is the peak-RAM hog during builds; thin LTO + CGU4 cuts it
  (relevant for Termux/aarch64). Binary 3.87 MB → 4.20 MB (+8%, thin LTO
  eliminates less dead code) — negligible on disk.
- Runtime: network-bound; turbo wall time fluctuates with provider latency
  (1.08–1.88s across runs) — no local-code regression beyond noise.

### Counts (honest)
- Rust tests: 57 → **100** (89 lib + 10 e2e + 1 doc) · Python: 51 → **73**.
- Line delta v0.2.8 → this commit: **+3,356 / −79 across 33 files**
  (2,080 lines in 10 brand-new files). The ask said ~5000: delivered ~3.4k
  of real, tested code instead of padding to 5k — project precedent is
  real > padded. Docs (download/README/ARCHITECTURE/demo) bring it closer
  to ~3.5k total.
- All gates green before bump: cargo fmt --check · cargo test --locked ·
  cargo build --release --locked · 7 Python unittest modules.

### Release
- 0.2.9 bump + tag in the next commit; ships the unreleased dark-blue
  theme (`273a325`) + Session 18 audit fixes (`b0d01d7`) with it.

### 0.2.9 release verified (Session 20, continued)
- CI run 53177103589: all jobs green (test → x86_64/aarch64 wheels + sdist →
  trusted publishing). PyPI JSON shows latest=0.2.9 (~40s propagation).
- Fresh-venv smoke: `pip install --no-cache-dir NeelSearchEngine` → 0.2.9;
  `.schema()` = 9 schemas incl. watch-report; `.stats()` has disk_hits /
  flight_coalesced / providers / breakers; `.doctor()` honest text;
  `.history()` / `.clear_cache()` ok; LIVE search via the bundled binary:
  15 results, bing-rss/duckduckgo-lite/wikipedia all `ok`.

## Session 21 — 0.3.0 "the insane update": rule codes, colors, dead-site honesty (2027-01-01)

User ask (one giant message): rule codes ("If working prints 1299 code /
If not working then 404 or 400"), dead-website message ("The server might
be transferred or server might be stop"), rulecode.md, more for
KittenBridge + MultiShard (MultiShard = splitting tasks too big for one
shard at slightly-more-resources cost), terminal colors (blue fine /
yellow device / red error) with `[Neel] Shard ID:` lines, docs compared
across v0.2.8/v0.2.9/v0.3.0. Said "0.2.10" first, then "0.3.0 + insane" —
went with **0.3.0** (proper minor bump). Decided everything else alone.

### Shipped
- **NEELRC rule codes** (`src/rulecode.rs`): 1299 = working on EVERY
  response; 4000/4001/4004/4040/5000/5001/5002/5020 failures; 6001
  device-strained. `neel-search rules` + `GET /rules` + 10th schema.
- **Dead-site honesty**: DNS-gone/refused → 404 + 4004 + "The server might
  be transferred or the server might be stopped" + raw detail. Live-
  verified against a dead domain.
- **Terminal colors** (`src/term.rs`): blue/yellow/red contract, auto in
  real terminals, NEEL_COLOR/NO_COLOR control; stderr status lines keep
  stdout JSON pure. Doctor gets a 🟡 device line via `src/device.rs`
  (/proc/meminfo peek, honest "unknown" when unreadable).
- **MultiShard**: `[Neel] Shard ID:` lines (Rust bin + Python
  `shard_report()`), plan() note now states the split-for-more-tasks /
  slightly-more-resources purpose, merge reports carry rule_code.
- **KittenBridge**: rule_code on ask()/handle_request//health (1299/5002/
  5020/4000/4001/5000), blue serving line.
- **Docs**: rulecode.md NEW; after.md restructured (v0.3.0 state + D41–D56
  log); table.md rewritten as 3-way comparison (v0.2.8/v0.2.9/v0.3.0);
  before.md baseline note; README/download.md updated.

### Verified
- Rust: 112 tests green (101 lib +12 rulecode/term/device, 10 e2e, 1 doc).
- Python: 73 green (live schema test expects 10 schemas).
- Live smoke: /health 1299; missing q → 4000; empty q → 4001; dead site →
  404+4004+friendly message; /rules all 10 codes; `rules` CLI colored;
  search stderr blue "rule_code 1299 — working: 15 results in 0.88s";
  doctor device line; multishard `[Neel] Shard ID: alpha/beta` blue;
  KittenBridge --ask rule_code 1299.

### Release
- 0.3.0 bump + tag next; CI → PyPI → fresh-venv verification → ACTIVITY
  final note.

### 0.3.0 release verified (Session 21, continued)
- CI run 53185531347: all jobs green (test → x86_64/aarch64 wheels + sdist →
  trusted publishing). PyPI JSON latest=0.3.0; simple index lagged ~1 min
  (first pip attempt resolved 0.2.9 — the usual retry pattern worked).
- Fresh-venv smoke: `pip install NeelSearchEngine==0.3.0` → 0.3.0;
  `.schema()` = 10 schemas incl. `rules`; `.stats()` rule_code 1299;
  `.doctor()` honest text; LIVE search rule_code **1299**, 19 results,
  bing-rss/duckduckgo-lite/wikipedia all `ok`; KittenBridge ask()
  rule_code 1299; MultiShard.shard_report present.
- Live server on this box: 0.3.0, /health rule_code 1299.

### 0.3.1 — per-shard URLs (Session 21, continuation)
User: "let the code run I will checkout the shard url once" — the
per-shard HTTP URLs from the earlier spec didn't exist yet, so shipped
them: `GET /{shard_id}/search/v1?q=...` (search via a named shard,
response stamped `shard` + rule_code, `[Neel] Shard ID:` log line per
search) and `GET /{shard_id}` (that shard's last 100 searches, bounded +
honestly empty). Reserved routes always win; shard ids validated
(1-32 `[A-Za-z0-9_-]`). +4 e2e tests (116 Rust total). Live-verified:
/alpha empty → /alpha/search/v1 (21 results, 1299) → /beta/search/v1
(25) → /alpha history shows the query + count + rule_code; missing q →
4000. Released as 0.3.1.

### 0.3.2 — MultiShard HTTP 404 diagnosis (Session 21, continuation)
User report: MultiShard init fine, 3 shards allocated, search_many() ->
ALL HTTP 404. Investigation: shards call `{Url}/api/search?q=...` (URL
trimmed of trailing slashes — not the bug); repo code path verified
working with a correct Url (3-shard config, real queries, 0 errors).
REPRODUCED the symptom: Url pointed at KittenBridge (:8090) -> 3/3 errors,
all "HTTP 404: not found" with no indication of cause. Root cause class:
`Url` pointing at a server that does not serve /api/search (KittenBridge,
the `Llm.Url` endpoint by mistake, a path-prefixed proxy, or a stale
server). Fix (integration-level, architecture preserved):
- MultiShard.py: startup `_preflight_url()` — best-effort GET {Url}/health,
  visible colored verdict: dim/blue engine ok, RED names the wrong server
  (e.g. 'KittenBridge') + the fix, yellow "not up yet". Pure classifier
  `_health_diagnosis()` (5 unit tests, no network).
- src/multishard.rs: `non200_message()` — every non-200 now names the exact
  endpoint hit + the 404 cause/fix (1 unit test).
- download.md: what `Url` is + the 404 trap documented.
Verified live: good config -> 3/3 shards, 9 results, 0 errors; bad config
-> red startup warning naming KittenBridge + error carrying endpoint + fix.
Gates: 102+14 Rust (0 warnings), 78 Python.

## Session 22 — 0.3.3: NetLogs, persistent shard ids, neel-continue, shutdown, /shards (2027-01-01)

User spec (8 items): engine() shutdown / NetLogs logging module /
neel-continue CLI / persistent 20-ish-char shard ids in JSON / JSON
gateway endpoint / performance pass / version 0.3.3 / testing.

### Shipped
- **NetLogs** (`src/netlogs.rs`): automatic real-event logging —
  🟦[Net Gateway] connected / 🔴[Already Taken] port / [Neel] Shard ID /
  🟢[REQUEST] name+description / 🟡[Fetching] / [Fetched] Success/Failed/
  Empty (REAL counts) / [WARNING] (breaker open) / [ALERT] (all providers
  failed). UTC timestamps, NEEL_LOG_LEVEL verbosity, colour/plain modes,
  2s dedup window (bounded map), zero credentials, stderr-only (stdout
  stays JSON). Wired: server bind, shard routes, /api/search, breaker,
  multishard shard creation.
- **Persistent shard ids** (`src/shardid.rs`): `neel-xxxxxx-xxxxx-xxxxxx-xx`
  (e.g. neel-ant3028-20374-103843-00) in shard_ids.json
  (NEEL_SHARD_IDS_PATH), preserved across restarts, shared by server shard
  routes + MultiShard. FRESH entropy per new shard (caught + fixed a real
  collision flaw: reused entropy gave identical ids — get_or_assign_fresh).
- **JSON gateway** `GET /shards`: name / shard_id / status(active|idle 60s)
  / search_count / error_count / last_activity. /{shard_id} history now
  carries shard_id + error_count + last_activity. "shards" reserved.
- **Graceful shutdown**: `POST /shutdown` (idempotent, exits 0, NetLogs
  line) + `NeelSearchEngine.close()` (NEEL_SEARCH_URL-aware, honest
  "not_running" on repeats). MultiShard.close() already idempotent.
- **neel-continue** (4th console script): pure client of the RUNNING
  engine — You:/Result: REPL, multiple requests, clean exit on
  exit/quit/Ctrl-D, health check with fix hint, --url > NEEL_SEARCH_URL >
  :8080. No duplicate engine/shards.
- **Perf pass (honest)**: verified ureq 2.12 connection pooling is already
  in place (single shared agents — engine + per-manager); dedupe_key
  allocation-skipping implemented + behavior-proven by tests, BUT bench
  shows no gain on adversarial mixed-case input (7.94->8.09us/call, branch
  checks cost as much as the copies) — kept for the common lowercase case,
  bench #[ignore]d, reported honestly: dedupe is sub-ms vs ~1s network;
  the real speed levers remain shard count, single-flight, disk cache.
  Shard-parallelism is by design (capacity = memory budget) — documented.
- Docs: download.md (NetLogs/shard ids/continue/shutdown/shards + env),
  README (features/endpoints/env), ARCHITECTURE.md (module map + 4 console
  scripts).

### Verification split (phone-friendly)
- Python: 90 tests green LOCALLY (78 + 12 new test_continue).
- Rust: full suite runs in CI (GitHub runners) — phone kept free after the
  user flagged device crawl from repeated local compiles. Local: cargo
  check clean (0 warnings), fmt clean.
- e2e tests added: /shards shape, /shutdown responds+exits, persistent-id
  format in /{shard_id}, isolated NEEL_SHARD_IDS_PATH per test server.

### Release
- 0.3.3 bump + tag next; CI publishes; PyPI + fresh-venv verification.
