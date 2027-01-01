# NeelSearchEngine — Architecture & Code Concepts

The complete mental model of this codebase: what every piece is, why it exists,
and how a search travels through the system. Read this once and you'll never
be confused by the code again.

---

## 1. What this project IS (one paragraph)

NeelSearchEngine is a **search engine you own**. It runs on your own phone or
computer, needs **no API keys**, and searches **DuckDuckGo Lite + Bing RSS +
Wikipedia at the same time**, merging and deduplicating the results. Its one
non-negotiable rule (RULES.md): **never invent anything** — if a provider
fails or rate-limits, the engine says so (`providers: {status: ok|empty|error}`)
and returns only real results. The heavy lifting is written in **Rust** (speed,
tiny memory, real threads); **Python** is only a thin conversational shell
around it; **KittenBridge** (optional) connects a real LLM to live results.

## 2. The big picture

```
        you / your scripts / your AI
                  │
                  ▼
┌─────────── Python layer (thin wrappers) ────────────┐
│ neelsearch.py    NeelSearchEngine  (search/page/    │
│                  turbo/research via subprocess)     │
│ MultiShard.py    sharding facade (talks JSON-lines  │
│                  to the native runner, + plan(),    │
│                  shard_counts_of())                 │
│ SearchEngine.py  SearchAfk = AFK controller +       │
│                  MultiShard from one config         │
│ KittenBridge.py  OPTIONAL LLM bridge:               │
│                  api/LLM ⇄ engine (device/api)      │
│ neel_afk.py      AFK supervisor: sleep cores/       │
│                  pin best core when idle, wake on   │
│                  activity, benchmarks               │
└──────────────────────┬──────────────────────────────┘
                       │ subprocess (command args / JSON-lines stdio)
                       ▼
┌─────────── Rust core (ALL the speed) ───────────────┐
│ `neel-search` binary:                               │
│   search.rs    providers + HTTP agent + page fetch  │
│   lib.rs       engine API, cache, deep mode         │
│   turbo.rs     parallel batch + cross-query ranking │
│   research.rs  search → parallel pages → digest     │
│   main.rs      CLI + HTTP server (127.0.0.1:8080)   │
│   ai.rs / render.rs / util.rs / stats.rs            │
│ `neel-multishard` binary:                           │
│   multishard.rs  shards, waves, sleep/wake, plan    │
└──────────────────────┬──────────────────────────────┘
                       │ HTTPS (ureq + rustls, no OpenSSL)
                       ▼
        DuckDuckGo Lite · Bing RSS · Wikipedia API
```

**The golden rule of this repo (R4 in download.md):** Python never does
speed-critical work. Python *launches* Rust and *parses* Rust's JSON. If you
ever want something faster, you change Rust — not Python loops.

## 3. Anatomy of one search (follow the data)

```python
engine = NeelSearchEngine()          # finds the binary (env → bundled → target/ → PATH)
data = engine.search("rust release")
```

1. `neelsearch.py` builds `["neel-search", "search", "rust release"]` and runs
   it as a subprocess (90s timeout). Non-zero exit → `RuntimeError` with the
   binary's real stderr (honesty at the boundary).
2. `main.rs` parses argv → mode `search` → calls the library.
3. `lib.rs ask()`: trims/validates the query → checks the **in-memory cache**
   (key = limit|deep|lowercased query, TTL `CACHE_TTL` default 300s, max 512
   entries with oldest-eviction). Cache hit → instant answer, `stats.cache_hits++`.
4. Cache miss → `search::web_search_detailed()`:
   - spawns **3 threads** (DuckDuckGo Lite, Bing RSS, Wikipedia), each using the
     **shared HTTP agent** (`search.rs agent()`): custom User-Agent,
     `HTTP_TIMEOUT` (25s) overall, `HTTP_CONNECT_TIMEOUT` (10s) connect,
     `HTTP_RETRIES` (2) with **exponential backoff** (250ms→500ms→…→4s cap),
     `HTTP_MAX_REDIRECTS` (5), strict URL validation, 5 MiB body cap.
   - retries happen ONLY for transient failures (transport errors, 429/500/
     502/503/504) — never for 404/403, never for redirect loops.
   - each provider reports `ok` / `empty` / `error` (+reason) — the merge never
     hides a failure.
5. Results are **merged and deduplicated** (`dedupe_key` normalizes URLs:
   strips `www.`, fragments, trailing slashes; keeps query strings and case).
6. Optional extras run alongside: DDG **instant answer** (its own thread,
   joined at the end) and — only if `GEMINI_API_KEY`/`OPENAI_API_KEY` is set —
   an AI **answer** (`ai.rs`: prompt says "use ONLY these results, cite [n]").
7. The response JSON goes to stdout; Python `json.loads` it into a dict:
   `{query, count, results[{title,url,snippet,engine}], providers, answer, instant}`.
8. `lib.rs` stores the response in the cache. Done — typically 1–3 seconds.

## 4. Component map

### Rust core (`src/`)

| File | Role | Key facts |
|---|---|---|
| `search.rs` | provider layer + HTTP | 3 providers; shared `OnceLock<Agent>`; retries/backoff; `fetch_page()`; `dedupe_key()`; DDG challenge detection; every provider call wrapped in `provider_call()` = circuit breaker + observability; `web_search_detailed` wrapped in single-flight |
| `lib.rs` | engine API | `NeelSearchEngine` struct; two-level cache (memory + disk); `ask`/`ask_deep` (deep fetches top-N pages in parallel into AI context); provider counts recomputed after truncation; best-effort history recording |
| `main.rs` | CLI + server | modes: bare query / `search` / `page` / `turbo` / `research` / `doctor` / `schema` / `history` / `stats` / `clear-cache` / `watch` / `rules`; HTTP routes `/api/search /page /research /suggest /health /stats /schema /rules /shards /shutdown /download.md` + per-shard URLs `/{id}/search/v1` and `/{id}` (history + persistent ids); binds 127.0.0.1 only; friendly bind-conflict error (exit 1, no panic) |
| `turbo.rs` | parallel batch | `run_pool` (channel-per-worker, round-robin split, order restored by index); `aggregate`: global dedupe, **ranked_top by cross-query hits**, latency percentiles, throughput qps; ≤500 queries; threads 1–16 |
| `research.rs` | cited digests | `plan(pages,len)` → include/fetch counts; fetches top pages **via the turbo pool**; per-source honesty (`page.ok/error/null`); JSON (`neel-research/v1`) or Markdown |
| `multishard.rs` + `src/bin/neel-multishard.rs` | Discord-style sharding | config: `Sharding` (count or unlimited), `MultiShard_capacity` (10/shard/wave), named shards (`Multi1_name`...); waves = `shards × capacity`; round-robin assignment; `plan()` previews the exact divide; shard states sleeping/active + idle watchdog (`MultiShard_sleep_after`, falls back to `Afk_time`); RAM guard (95% → exit 137); `--stdio` JSON-lines mode for Python; persistent shard ids (0.3.3) + NetLogs shard lines |
| `ai.rs` | optional LLM answers | Gemini/OpenAI-compatible; results-only prompt with citations |
| `util.rs` | string helpers | percent-encode/decode (`+` handling), HTML escaping, whitespace collapse |
| `render.rs` / `stats.rs` | HTML UI / counters | server pages; requests/searches/cache-hits/**disk-hits/flight-coalesced** counters behind `/stats` |
| `breaker.rs` | per-provider circuit breaker | `NEEL_CB_THRESHOLD` (3) consecutive failures → provider paused `NEEL_CB_COOLDOWN_SECS` (30) with honest "circuit open" error; half-open probe auto-recovers; atomic state, injectable clock in tests |
| `provstats.rs` | provider observability | per-provider calls/ok/empty/error + avg/max latency + last error (truncated 300 chars); powers `/stats` + `doctor` |
| `singleflight.rs` | query coalescing | identical concurrent queries share ONE provider run (Condvar waiters); panicking compute becomes an honest error — waiters never hang; completed flights removed so later queries start fresh |
| `diskcache.rs` | persistent cache | JSONL store, TTL = `CACHE_TTL`, budget `NEEL_DISK_CACHE_MB` (16) with atomic half-compaction; corrupt lines skipped; best-effort — a search NEVER fails because of the disk |
| `history.rs` | query history | bounded JSONL (`NEEL_HISTORY_MAX` 500, keeps newest half); grep filter; records search/turbo/research runs; best-effort |
| `schema.rs` | JSON Schemas | draft-07 schemas for all 10 response types (`neel-search schema`, `/schema`) so AI integrations validate instead of guess |
| `watch.rs` | poll + diff over time | `neel-watch/v1`; normalized-URL diffs; first successful poll = baseline; failed polls recorded honestly |
| `term.rs` | terminal colors | blue fine / yellow device / red error; `NEEL_COLOR`/`NO_COLOR`/`TERM` auto-detection (pure, testable) |
| `rulecode.rs` | NEELRC rule codes | 1299 = working; 4xxx input/routing; 5xxx upstream/engine; 6xxx device; `neel-search rules` + `/rules` |
| `device.rs` | device health peek | `/proc/meminfo` MemAvailable → yellow 6001 class; honest "unknown" when unreadable |
| `netlogs.rs` | NetLogs event logging (0.3.3) | automatic real-event logs (gateway/shard/request/fetching/fetched/warning/alert) with UTC timestamps, `NEEL_LOG_LEVEL` verbosity, colour/plain modes, 2s dedup window, zero credentials |
| `shardid.rs` | persistent shard ids (0.3.3) | `neel-xxxxxx-xxxxx-xxxxxx-xx` ids in `shard_ids.json` (`NEEL_SHARD_IDS_PATH`), preserved across restarts; shared by server shard routes + MultiShard; urandom entropy, atomic save |

### Python layer (thin by design)

| File | Role | Key facts |
|---|---|---|
| `neelsearch.py` | `NeelSearchEngine` class | binary discovery order: `NEEL_SEARCH_BIN` env → bundled `neel_search_bin` → repo `target/` → PATH; `search/page/turbo/research` = subprocess + JSON + `RuntimeError(stderr)`; single-string queries coerced to one query; 0.2.9 ops shims: `schema/history/stats/doctor/clear_cache/clear_history` |
| `MultiShard.py` | sharding facade | spawns `neel-multishard --config … --stdio` **once** (persistent process = shared shard state); JSON-lines `_request`; op-level errors raise (stale-binary protection); `search_many(merge=True)` → dict with `shard_counts`; `plan()` preview; `shard_counts_of(out)` never KeyErrors; config accepts path/dict/AfkConfig |
| `SearchEngine.py` | `SearchAfk` | `neel_afk.AfkController` + a `MultiShard` from the SAME config → one file controls AFK policy and sharding; `shutdown()` restores policy + closes shards |
| `KittenBridge.py` | OPTIONAL LLM bridge | `ask()` = engine search → numbered-results prompt ("answer ONLY from these, cite [n]") → LLM (`none`/`device`=Ollama-style/`api`=OpenAI-style) → `{answer, citations, error}`; HTTP `POST /bridge` server on 127.0.0.1:8090; friendly bind error |
| `neel_afk.py` | AFK supervisor | CPU topology + best-core ranking; idle (`Afk_time`) → pins engine to best core (sysfs offlining attempted, honestly reported when the container forbids it); activity (via `/stats` deltas minus its own polls) → wake + restore; `--benchmark[-live]`; `llm_context.json` export; RAM guard |

### Packaging & release

| File | Role |
|---|---|
| `pyproject.toml` | distribution `NeelSearchEngine`; 5 Python modules; 4 console scripts (`neel-search`, `neel-multishard`, `neel-afk`, `neel-continue`); requires-python ≥3.10. Release profile: `lto = "thin"` + `codegen-units = 4` (faster compiles, near-identical runtime) + `strip = true` |
| `setup.py` | custom build: runs `cargo build --release --locked`, bundles both binaries into `neel_search_bin/` (mode 755) → **prebuilt wheels need no Rust**; platform tag `manylinux_2_34_<arch>`; `_cargo_missing_message()` prints Termux/rustup fixes |
| `MANIFEST.in` | sdist contents (sources, docs, tests, configs, examples) |
| `scripts/build_package.sh` | local builds via `.buildvenv` (modern toolchain → PEP 503 normalized filenames; PyPI rejects anything else) |
| `.github/workflows/publish.yml` | release pipeline: tag `v*` → test job (Rust+Python, tag==version check) → matrix build (x86_64 + aarch64 wheels, sdist) → **trusted publishing** (OIDC, no tokens, attestations) |

## 5. The ten concepts holding it together

1. **Honesty first.** Providers fail; the engine reports `ok/empty/error`
   per provider and returns only real results. Errors are messages, never lies.
   This rule shapes every layer (R3/R8 in download.md).
2. **Thin Python, fat Rust.** Python = convenience shell (launch + parse).
   Rust = HTTP, threads, parsing, sharding, ranking. (R4.)
3. **Discord-style sharding.** A batch divides like guilds divide across
   Discord shards: `wave_limit = shards × capacity`; query *i* → shard
   `i % shards`; `shard_counts` proves the divide; `plan()` previews it
   without executing. Idle shards sleep (`Afk_time`), wake on demand.
4. **Thread pools, not async.** turbo/research use real OS threads with a
   channel-per-worker pool; results carry index tags so order is restored.
   Simple, debuggable, and fast enough (the bottleneck is the network anyway).
5. **Network resilience by config.** Timeouts (overall/connect), bounded
   retries for transient errors only, exponential backoff, redirect cap —
   all env-tunable, all tested.
6. **Phone-safe memory.** 5 MiB page cap, 512-entry cache eviction, 10 MB
   per-shard result budget, RAM guard exit-137 at 95%. Nothing balloons.
7. **JSON-lines stdio protocol.** Python ↔ Rust MultiShard talks one JSON
   object per line over stdin/stdout of a *persistent* process — so shard
   sleep/wake state and logs survive across calls, with zero FFI complexity.
8. **Two install paths.** Wheel = prebuilt binaries (glibc Linux, no Rust
   needed). Sdist = source (Termux/Android builds natively via `pkg install
   rust`). Both produce identical functionality; pip normalizes names, so
   `pip install NeelSearchEngine` always works.
9. **Caching with honest stats.** Identical queries inside `CACHE_TTL` are
   instant (`/stats` shows `cache_hits`); benchmarks therefore measure
   "cached" and "live" modes separately.
10. **CI is the release button.** `git tag vX.Y.Z && git push --tags` →
    GitHub Actions tests, builds both Linux wheels + sdist, publishes via
    trusted publishing (OIDC + attestations). No tokens on any device.

## 6. Data contracts (the JSON you'll actually see)

- **search** → `{query, count, results[{title,url,snippet,engine}],
  providers{name:{status,count,error?}}, answer|null, instant|null}`
- **page** → `{url (final, post-redirect), title, text, truncated}`
- **turbo** (`neel-turbo/v1`) → `{queries_run, wall_seconds, throughput_qps,
  queries_ok/empty/error, results_total, unique_results, latency_s{...},
  providers{name:{ok,empty,error}}, ranked_top[{url,title,hits,engines,queries}],
  per_query[...]}`
- **research** (`neel-research/v1`) → `{topic, count, sources[{n,title,url,
  engine,snippet,page{ok,title,url,excerpt,truncated,elapsed_s}|{ok:false,
  error}|null}], stats{wall_seconds,pages_ok,pages_failed,providers}}`
- **shards (merge=True)** → `{queries, count, results (deduped),
  search_count, shard_counts{name:n}, shards_used[], errors[], providers}`

## 7. Where to change what

| I want to… | Touch | Then |
|---|---|---|
| add a search provider | `src/search.rs` (query fn + provider status) | `cargo test` |
| speed up / extend batches | `src/turbo.rs` | unit tests there |
| change divide/sleep/shard rules | `src/multishard.rs` | `test_multishard.py` |
| add a CLI command | `src/main.rs` match + `print_help` | — |
| add an HTTP endpoint | `src/main.rs handle()` | curl checks |
| change Python API | the matching thin wrapper | its `test_*.py` |
| change AI answering rules | `src/ai.rs` prompt | — |
| release a version | bump `pyproject.toml`+`Cargo.toml`, `cargo update -w`, tag | CI publishes |

Always run before committing: `cargo fmt --check`, `cargo test`,
`python3 -m unittest test_neel_afk test_multishard test_turbo test_kittenbridge test_research`.

## 8. Suggested reading path (learn the code in order)

1. `src/util.rs` (114 lines — smallest file, tests show the style)
2. `src/search.rs` → just `agent()`, `get_with_retry`, `dedupe_key`
3. `src/lib.rs` → `ask_internal` (the flow in section 3, in code)
4. `src/multishard.rs` → `search_many` + `plan` + `planned_pool_names`
   (the divide math)
5. `src/turbo.rs` → `run_pool` + `aggregate` (ranking)
6. `MultiShard.py` → `_request` (the stdio protocol)
7. `neel_afk.py` → the transition logic (biggest file; read after the rest)

Break things on purpose: run the tests, change an assertion, watch them fail,
read the code until you understand why. That's the fastest teacher.

## 9. Doc map

| Doc | What it's for |
|---|---|
| `README.md` | overview + install + env table |
| `TUTORIAL.md` | step-by-step phone guide |
| `SETUP.md` | install/config details |
| `AFK.md` | the sleep/wake daemon |
| `RULES.md` | the bot's config + honesty rules |
| `PUBLISHING.md` | building + releasing to PyPI |
| `download.md` | hand-to-an-AI integration guide (rules R1–R10) |
| `ACTIVITY.md` | the project's history log — every session, every decision |
| `ARCHITECTURE.md` | **this file** |