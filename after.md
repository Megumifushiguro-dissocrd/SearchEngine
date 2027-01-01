# NeelSearchEngine v0.2.9 — AFTER

> **State of the engine at tag `v0.2.9`** (released 2027-01-01, live on
> PyPI, verified with a fresh-venv install + live search). Sections 1–12
> mirror **before.md** one-for-one; **§13 is the detailed difference log —
> every single difference, item by item (D1–D40)**. Visual at-a-glance
> version (scorecard + tables + pipeline diagrams): **table.md**.

---

## 1. Identity

| | |
|---|---|
| Version | **0.2.9** |
| Released | 2027-01-01 (CI run 53177103589, all jobs green; PyPI JSON verified; fresh-venv install + live search verified: 15 results, 3/3 providers `ok`) |
| PyPI | `pip install NeelSearchEngine` → 0.2.9 |
| Binary | `neel-search` ~**4.20 MB**, stripped |
| Tag | `v0.2.9` |

## 2. What the engine IS (one paragraph)

Everything v0.2.8 was — a native Rust scraper-powered search engine (DDG
Lite + Bing RSS + Wikipedia, parallel fan-out, honest per-provider status,
optional AI-cited answers, web UI + JSON API + CLI + Rust lib + thin Python
wrappers, no database, no artificial limits) — **plus a resilience & ops
layer**: persistent disk cache that survives Android kills, per-provider
circuit breakers, single-flight query coalescing, per-provider
observability, bounded query history, JSON response schemas, a health
doctor, and a `watch` command that tracks how results change over time.

## 3. Feature set (what works)

Everything from before.md §3, **plus**:

- **Two-level cache** — memory (`CACHE_TTL`, `NEEL_CACHE_MAX_ENTRIES`)
  **and** persistent disk store (`NEEL_DISK_CACHE_MB`, JSONL, atomic
  compaction). Measured: same query **1.13s → 0.27s** in a fresh process.
- **Per-provider circuit breaker** — `NEEL_CB_THRESHOLD` (3) consecutive
  failures → provider paused `NEEL_CB_COOLDOWN_SECS` (30) with an honest
  "circuit open" status; half-open probe auto-recovers.
- **Single-flight coalescing** — identical *concurrent* queries share ONE
  provider run; duplicate callers wait for the shared result (fewer
  redundant calls, fewer rate limits); panicking computes become honest
  errors, waiters never hang.
- **Provider observability** — per-provider calls/ok/empty/error/avg_ms/
  max_ms/last_error in `/stats` and `doctor`.
- **Query history** — bounded JSONL (`NEEL_HISTORY_MAX`), grep filter,
  records search/turbo/research runs; best-effort (never fails a search).
- **JSON Schemas** — 9 draft-07 schemas (`neel-search schema`, `/schema`)
  so AI integrations validate instead of guess.
- **Doctor** — `neel-search doctor [--live]`: honest offline health report
  (config, cache-file sanity, history store, breaker thresholds/state;
  `--live` adds one real probe search).
- **watch** — `neel-search watch "q" [--interval S --times N] [--json]`:
  polls a query, diffs results by normalized URL (www/slash/fragment/host-
  case insensitive); first successful poll = baseline (no fake additions);
  failed polls recorded honestly; `neel-watch/v1` report.

## 4. CLI commands (complete list)

| Command | What it does | **vs 0.2.8** |
|---|---|---|
| `neel-search` | server on 127.0.0.1:8080 (`PORT`) | same |
| `neel-search search "q" [--deep N]` | JSON results + AI answer | same |
| `neel-search page <url>` | JSON readable page text | same |
| `neel-search turbo ...` | parallel batch + ranking | same (+history recording) |
| `neel-search research ...` | cited digest | same (+history recording) |
| `neel-search <bare query>` | implicit search | same |
| **`neel-search doctor [--live]`** | honest health report | **NEW** |
| **`neel-search schema [name]`** | JSON Schemas (all 9, or one) | **NEW** |
| **`neel-search history [--limit N] [--grep PAT] [--clear]`** | query history | **NEW** |
| **`neel-search stats`** | this process's /stats as JSON | **NEW** |
| **`neel-search clear-cache`** | wipe the disk cache | **NEW** |
| **`neel-search watch "q" [--interval S --times N] [--json]`** | poll + diff over time | **NEW** |
| `neel-multishard ...` / `neel-afk ...` / `KittenBridge.py` | unchanged surface | same |

## 5. HTTP endpoints (complete list)

| Endpoint | Returns | **vs 0.2.8** |
|---|---|---|
| `GET /` · `/search?q=` | HTML UI | same (new theme, D37) |
| `GET /api/search?q=...` | JSON search report | same |
| `GET /page?url=...` | JSON page content | same |
| `GET /research?q=...` | JSON digest / Markdown | same |
| `GET /suggest?q=...` | autocomplete | same |
| `GET /health` | `{status, version, ai_enabled}` | same |
| `GET /stats` | **+ `disk_hits`, `flight_coalesced`, `providers{calls,ok,empty,error,avg_ms,max_ms,last_error}`, `breakers{state,consecutive_failures}`** | **enriched** |
| **`GET /schema[?name=...]`** | JSON Schemas (draft-07); 404 for unknown names | **NEW** |
| `GET /download.md` | the AI integration guide | same |

## 6. Python API — `neelsearch.NeelSearchEngine` (complete list)

| Method | Returns | **vs 0.2.8** |
|---|---|---|
| `.search(query, deep=0)` | search report | same |
| `.page(url)` | page dict | same |
| `.turbo(queries, ...)` | `neel-turbo/v1` | same |
| `.research(topic, ...)` | `neel-research/v1` | same |
| **`.schema(name=None)`** | all 9 schemas, or one | **NEW** |
| **`.history(limit=20, grep=None)`** | list of records, newest first | **NEW** |
| **`.stats()`** | counters + provider stats + breakers | **NEW** |
| **`.doctor(live=False)`** | honest text report | **NEW** |
| **`.clear_cache()` / `.clear_history()`** | `{cleared: true, message}` | **NEW** |

`KittenBridge` / `MultiShard` / `SearchAfk`: same surface, with the audit
fixes from D31–D36 (op-level errors now raise, str→list coercion, friendly
bind error).

## 7. Environment variables (complete list)

All v0.2.8 vars (PORT, MAX_RESULTS, CACHE_TTL, DEEP_PAGE_CHARS, HTTP_*,
MAX_PAGE_BYTES, GEMINI_*, OPENAI_*, KITTEN_*, afk_config.json) — **plus 9
new ones**:

| Var | What | Default |
|---|---|---|
| `NEEL_DISK_CACHE` | disk cache on/off | on (`0`=off) |
| `NEEL_DISK_CACHE_MB` | disk cache budget | 16 |
| `NEEL_DISK_CACHE_PATH` | store path | `~/.cache/neelsearch/cache.jsonl` |
| `NEEL_CACHE_MAX_ENTRIES` | memory-cache entry cap (lower on tiny devices) | 512 |
| `NEEL_HISTORY` | history recording on/off | on (`0`=off) |
| `NEEL_HISTORY_MAX` | history entry cap | 500 |
| `NEEL_HISTORY_PATH` | history store path | `~/.neelsearch/history.jsonl` |
| `NEEL_CB_THRESHOLD` | breaker: consecutive failures before pausing | 3 |
| `NEEL_CB_COOLDOWN_SECS` | breaker: pause length | 30 |

## 8. Build & performance

| | v0.2.8 | v0.2.9 | Δ |
|---|---|---|---|
| Release profile | `strip` + `lto = true` (fat) | `strip` + **`lto = "thin"` + `codegen-units = 4`** | D26 |
| Clean-build time (111 crates, this box) | ~197s | **~190s** | −3.5% wall |
| Peak RAM during build | high (fat LTO single link step) | **lower** (the real win for phones/Termux) | D26 |
| Binary size | 3.87 MB | 4.20 MB | +8% (thin LTO eliminates less dead code; negligible on disk) |
| Repeat query, fresh process | 1.13s (cold) | **0.27s** (disk cache) | −76% |
| Concurrent duplicates | N runs | **1 run** (coalesced) | D3 |
| Dead provider | hammered every query | **paused 30s, auto-probe** | D1 |

Runtime for normal searches remains network-bound (provider latency
dominates; measured turbo wall time fluctuates 1.08–1.88s with providers —
no local-code regression).

## 9. Tests

| Suite | v0.2.8 | v0.2.9 | Added |
|---|---|---|---|
| Rust (`cargo test`) | 57 | **100** (89 lib + 10 e2e + 1 doc) | breaker 4, provstats 4, singleflight 6, diskcache 4, history 4, schema 3, watch 7, **`tests/http_api.rs` e2e 10** (first-ever: spawns the real server binary, CI-safe, no network) |
| Python (`unittest`) | 51 (5 modules) | **73** (7 modules) | `test_ops.py` 14 (mocked), `test_ops_live.py` 8 (real binary, network-free routes, temp stores) |
| CI | 5 test modules | **7 test modules** | publish.yml updated |

Gaps closed: end-to-end server coverage, live wrapper coverage, cache
persistence, breaker, coalescing, history, schema, watch.

## 10. UI theme

**Dark blue gradient.** `src/render.rs` CSS: `#000000 → #02060f → #071230
→ #0b1d4a` gradient background with blue accents (was solid black — D37).

## 11. Known limits & weaknesses — status after 0.2.9

1. ~~Cache doesn't survive restarts~~ → **fixed** (D4, disk cache).
2. ~~No circuit breaker~~ → **fixed** (D1).
3. ~~No request coalescing~~ → **fixed** (D3).
4. ~~No observability~~ → **fixed** (D2, D22).
5. ~~No query history~~ → **fixed** (D5).
6. ~~No response schemas~~ → **fixed** (D6).
7. ~~No health report~~ → **fixed** (D15).
8. ~~Fat LTO~~ → **fixed** (D26, thin LTO).
9. ~~6 shim/bridge/packaging bugs~~ → **fixed** (D31–D36).
10. ~~Black theme~~ → **fixed** (D37).

Remaining honest limits (unchanged by design): providers can still
rate-limit (the breaker now handles it gracefully instead of pretending);
pagination is still not implemented (each provider's current page is
merged); `watch` interval is clamped ≥5s out of provider courtesy.

## 12. Rust source map (v0.2.9)

```
src/
  ai.rs           optional LLM answers            (unchanged)
  breaker.rs      per-provider circuit breaker    ★ NEW (206 lines)
  diskcache.rs    persistent JSONL cache          ★ NEW (263 lines)
  history.rs      bounded query history           ★ NEW (253 lines)
  lib.rs          engine API + two-level cache    (modified)
  main.rs         CLI + HTTP server               (modified: +6 modes, +1 route)
  multishard.rs   sharding manager                (unchanged)
  provstats.rs    provider observability          ★ NEW (146 lines)
  render.rs       HTML UI (dark blue theme)       (modified)
  research.rs     cited digests                   (modified: history hook)
  schema.rs       JSON Schemas (draft-07)         ★ NEW (230 lines)
  search.rs       providers + HTTP + parsers      (modified: breaker/stats/single-flight)
  singleflight.rs query coalescing                ★ NEW (205 lines)
  stats.rs        counters (+disk/flight)         (modified)
  turbo.rs        parallel batch + ranking        (modified: history hook)
  util.rs         string helpers                  (unchanged)
  watch.rs        poll + diff over time           ★ NEW (~250 lines)
tests/
  http_api.rs     end-to-end server tests         ★ NEW (228 lines, 10 tests)
```

**10 modules → 17 modules + 1 integration-test file.**

---

## 13. THE DETAILED DIFFERENCE LOG — every difference, v0.2.8 → v0.2.9

**Totals: +3,415 / −82 lines across 35 files** (tag-to-tag `v0.2.8..v0.2.9`),
12 brand-new files, 7 new Rust feature modules, **64 new tests** (32 Rust
lib + 10 Rust end-to-end + 22 Python). Every item below is real, tested
code — nothing padded.

### New resilience features

**D1 — Per-provider circuit breaker** (NEW `src/breaker.rs`, 206 lines, 4 tests)
- *Before:* a rate-limiting or downed provider was hit on **every** query
  until network timeouts expired (up to 25s × retries), wasting time and
  making the rate-limit worse.
- *After:* after `NEEL_CB_THRESHOLD` (3) consecutive failures the provider
  is paused for `NEEL_CB_COOLDOWN_SECS` (30); calls during the pause answer
  immediately with an honest "circuit open" error (recorded in provider
  stats); after the cooldown one half-open probe runs — success closes the
  circuit, failure re-opens it. Atomic state, injectable clock (tests need
  no sleeping).
- *Why:* this is the single biggest "runs better on a phone" fix — the
  engine stops digging its own rate-limit grave.

**D2 — Per-provider observability** (NEW `src/provstats.rs`, 146 lines, 4 tests)
- *Before:* `/stats` had only global counters (requests/searches/cache
  hits). Rate-limit episodes were invisible — diagnosed by vibes.
- *After:* every provider call records calls/ok/empty/error + avg/max
  latency + last error (truncated to 300 chars). Visible via `/stats`,
  `neel-search stats`, `doctor`, and `.stats()`.
- *Why:* honesty extended to *your own* engine — you can now see which
  provider is struggling and when.

**D3 — Single-flight query coalescing** (NEW `src/singleflight.rs`, 205 lines, 6 tests)
- *Before:* N identical concurrent queries = N full provider runs (a sharded
  batch of 20× "who is Neel Madanlal" burned 20× the provider calls).
- *After:* identical concurrent queries share ONE provider run; duplicate
  callers wait (Condvar) for the shared result; the coalescing count shows
  up as `flight_coalesced` in `/stats`. A panicking compute becomes an
  honest error — waiters never hang; completed flights are removed so later
  queries start fresh.
- *Why:* fewer redundant calls = fewer rate limits = faster effective
  throughput for bursty agents.

**D4 — Persistent disk cache** (NEW `src/diskcache.rs`, 263 lines, 4 tests)
- *Before:* memory-only cache, bounded to 512 entries, **gone on every
  restart** — and Android kills background processes constantly.
- *After:* JSONL store at `~/.cache/neelsearch/cache.jsonl` (path/budget
  configurable), TTL = `CACHE_TTL`, budget `NEEL_DISK_CACHE_MB` (16) with
  atomic half-compaction (tmp+rename — a crash mid-compact can't corrupt
  it), corrupt lines skipped, disabled with `NEEL_DISK_CACHE=0`. Checked on
  memory-miss, written on store; best-effort — a search NEVER fails because
  of the disk. New `disk_hits` counter.
- *Measured:* same query **1.13s → 0.27s** in a fresh process (−76%).
- *Why:* restarts stop being expensive; the engine gets resilient to the
  exact thing Android does best (killing things).

**D5 — Bounded query history** (NEW `src/history.rs`, 253 lines, 4 tests)
- *Before:* nothing was recorded. No way to ask "what did the engine just
  run?"
- *After:* JSONL at `~/.neelsearch/history.jsonl`, capped at
  `NEEL_HISTORY_MAX` (500, keeps newest half), grep filter, `--clear`;
  records search/turbo/research runs with `{ts, kind, query, count, top,
  providers}`. Best-effort — never fails or blocks a search.
- *Why:* auditability + agents can revisit what was asked.

### New user-facing tools

**D6 — JSON Schemas for every response type** (NEW `src/schema.rs`, 230 lines, 3 tests)
- *Before:* no schemas; AI integrations guessed field names (download.md
  tables were the only contract).
- *After:* 9 draft-07 schemas — `search-response`, `page`, `turbo-report`,
  `research-digest`, `shard-plan`, `shard-merge`, `watch-report`, `stats`,
  `error` — via `neel-search schema [name]`, `GET /schema[?name=]`, and
  `.schema()`.
- *Why:* generated code can validate its outputs instead of guessing.

**D7 — `watch`: poll + diff over time** (NEW `src/watch.rs`, ~250 lines, 7 tests)
- *Before:* one-shot queries only; no way to track how results change.
- *After:* `neel-search watch "q" [--interval S ≥5] [--times N ≤100]
  [--json]` — each poll runs the normal provider fan-out, diffs by
  normalized URL (www/trailing-slash/fragment/host-case insensitive; paths
  stay case-sensitive per RFC 3986). First *successful* poll = baseline (no
  fake "additions"); failed polls recorded honestly; the next successful
  poll diffs against the last good snapshot. `neel-watch/v1` JSON report.
  Smoke-tested live: caught +1 real new result between polls.
- *Why:* news/page-change tracking with the same honesty rules.

**D15 — `neel-search doctor [--live]`** (in `src/main.rs`)
- *Before:* no health check; config problems surfaced only as search errors.
- *After:* honest offline report — AI key state, cache config, disk-cache
  file sanity (size + parent writable, tested with a real probe file),
  history store, HTTP settings, breaker thresholds + live states, provider
  stats. `--live` adds one real probe search. Closes with "no fabricated
  results above; every line measured."

**D16 — `neel-search schema [name]`** — see D6. Unknown name → exit 2 with
the available list.

**D17 — `neel-search history [--limit N] [--grep PAT] [--clear]`** — see D5.

**D18 — `neel-search stats`** — the `/stats` payload as JSON for the local
process (shared `stats_json()` helper with the HTTP route — one source of
truth).

**D19 — `neel-search clear-cache`** — wipes the disk store
(`diskcache::clear()`; missing file = success, honest IO errors otherwise).

**D20 — `neel-search watch ...`** — see D7.

### API surface changes

**D21 — NEW endpoint `GET /schema[?name=...]`** — serves all 9 schemas or
one; unknown name → 404 `{"error": "unknown schema '...' — available: ..."}`.

**D22 — `/stats` enriched** — adds `disk_hits`, `flight_coalesced`,
`providers{calls,ok,empty,error,avg_ms,max_ms,last_error}` (×3),
`breakers{state,consecutive_failures}` (×3). Old fields unchanged — no
breaking change for existing consumers.

**D23 — NEW Python methods** (thin subprocess shims, `neelsearch.py`):
`.schema(name=None)`, `.history(limit=20, grep=None)`, `.stats()`,
`.doctor(live=False)`, `.clear_cache()`, `.clear_history()` + internal
`_run_json()` helper. All raise `RuntimeError` with the honest CLI stderr
(same contract as `.search()`).

**D25 — 9 new env vars** (table in §7): `NEEL_DISK_CACHE`,
`NEEL_DISK_CACHE_MB`, `NEEL_DISK_CACHE_PATH`, `NEEL_CACHE_MAX_ENTRIES`,
`NEEL_HISTORY`, `NEEL_HISTORY_MAX`, `NEEL_HISTORY_PATH`,
`NEEL_CB_THRESHOLD`, `NEEL_CB_COOLDOWN_SECS`. All have sane defaults —
zero-config upgrade.

### Behavior changes inside existing modules

**D8 — every provider call wrapped** (`src/search.rs`): new
`provider_call(name, work)` runs each provider behind its breaker and
records observability. Open circuit → immediate honest "circuit open"
error (0ms instead of timeout-wait).

**D9 — `web_search_detailed` wrapped in single-flight** (`src/search.rs`):
the whole provider fan-out is keyed by lowercase query; the fan-out itself
moved to `run_providers()` (pure refactor — same behavior when not
coalesced).

**D10 — serde `Deserialize` derives added** (`src/lib.rs`, `src/search.rs`):
`SearchResponse`, `Answer`, `InstantAnswer`, `SearchResult`,
`ProviderStatus` now deserialize (required to read disk-cache entries);
`SearchResult` also derives `Debug` (required by watch diffs). Wire format
of all APIs unchanged.

**D11 — two-level cache in `ask_internal`** (`src/lib.rs`): disk lookup on
memory-miss (increments `disk_hits`, re-seeds memory cache, rewrites
`query` to the current casing); disk store on save; memory cap now from
`NEEL_CACHE_MAX_ENTRIES` (was hardcoded 512).

**D12 — history hook in `ask_internal`** (`src/lib.rs`): successful
non-cached searches record `{query, count, top 5 URLs, ok providers}`.

**D13 — history hooks in turbo/research** (`src/turbo.rs`,
`src/research.rs`): `record_turbo(n_queries, n_ok)` /
`record_research(topic, count)` — best-effort, never fails a run.

**D14 — new counters** (`src/stats.rs`): `DISK_HITS`, `FLIGHT_COALESCED`.

### Build & performance

**D26 — release profile: fat LTO → thin LTO + CGU4** (`Cargo.toml`):
`lto = true` → `lto = "thin"` + `codegen-units = 4`. Measured on clean
builds (111 crates each): **197s → 190s** (−3.5% wall on this box); the
real win is **peak RAM during the link step** — fat LTO merging everything
is the classic OOM source on small phones/Termux, thin LTO + 4 codegen
units cuts it substantially. Runtime is network-bound; no local regression
beyond provider-latency noise (turbo 1.08–1.88s across runs).

**D27 — binary size 3.87 MB → 4.20 MB (+8%)**: thin LTO eliminates less
cross-crate dead code than fat LTO. Negligible on disk; reported honestly
because it's a real trade of the D26 choice.

### Tests & CI

**D28 — Rust: 57 → 100 tests.** New unit tests: breaker 4, provstats 4,
singleflight 6 (incl. real-thread coalescing + panic-safety), diskcache 4
(TTL/corruption/compaction/missing-file), history 4 (roundtrip/cap/grep/
corruption), schema 3, watch 7 (diff/normalization/clamps/report). NEW
`tests/http_api.rs` — **10 end-to-end tests** spawning the REAL server
binary on unique random ports (atomic counter after a port-race bug was
found and fixed): /health, /schema (all/named/404), /stats shape,
/download.md, home HTML, 400 missing-q, 404 unknown route, CORS preflight,
two-servers-coexist. All CI-safe, zero network.

**D29 — Python: 51 → 73 tests.** NEW `test_ops.py` (14 mocked-subprocess
tests pinning the ops shims' argv/JSON/error contract) and NEW
`test_ops_live.py` (8 tests against the REAL binary on network-free routes
— schema/stats/doctor/history-roundtrip/grep/clear_cache/clear_history —
with temp stores + env save/restore; auto-skipped if no binary).

**D30 — CI runs 7 test modules** (`.github/workflows/publish.yml`):
`test_neel_afk test_multishard test_turbo test_kittenbridge test_research
test_ops test_ops_live`.

### Audit fixes (Session 18, commit `b0d01d7` — unreleased until 0.2.9)

**D31 — `MultiShard.py` `_request` now raises on op-level errors** —
previously a failed op inside a successful JSON-lines response could be
swallowed; now it raises (stale-binary protection made honest).

**D32 — str→[str] coercion** — `MultiShard.search_many`/`plan` and
`neelsearch.turbo` previously treated a bare string as an iterable of
characters in some paths; now a single string is always one query.

**D33 — `python3 neelsearch.py turbo ...` delegates to the native CLI** —
previously only `search`/`page` worked via `__main__`; every other mode now
execs the real binary.

**D34 — KittenBridge bind conflict = friendly error** — previously a raw
traceback when port 8090 was taken; now a clear message with the fix.

**D35 — sdist ships the tests** (`MANIFEST.in`) — `pip install` from sdist
now includes the test suite (verifiable installs).

**D36 — 4 stale doc refs fixed** (PUBLISHING.md, TUTORIAL.md) + 3
regression tests added with the fixes.

### UI

**D37 — black → dark blue theme** (commit `273a325`, `src/render.rs` CSS):
solid black → gradient `#000000 → #02060f → #071230 → #0b1d4a` with blue
accents on the home + results pages. Verified live on the running server.

### Docs & examples (Session 19, shipped inside 0.2.9)

**D38 — NEW `ARCHITECTURE.md`** — the full code-concept lesson (layers,
one-search anatomy, component map, the ten concepts, data contracts,
reading path).

**D39 — NEW `examples/full_demo.py`** — all-in-one demo: mock LLM server +
FAKE key (zero real API calls) → `search`/`page` → MultiShard plan +
divided batch → KittenBridge grounded answers → **ops section (schemas/
history/stats/doctor)**. Runs end-to-end; verified.

**D40 — release mechanics + doc updates** — version 0.2.8 → 0.2.9
(`pyproject.toml`, `Cargo.toml`, `Cargo.lock`), tag `v0.2.9`, CI publish
(trusted publishing, x86_64 + aarch64 wheels + sdist), `download.md`
(+ops methods/CLI/endpoints/env vars/schema count), `README.md`
(features/env/endpoints), `MANIFEST.in` (+test_ops, +test_ops_live,
+before/after.md), `ACTIVITY.md` Session 20 log.

---

*Before-snapshot: **before.md**. Verified live: PyPI 0.2.9 JSON + fresh
`pip install --no-cache-dir NeelSearchEngine` → 0.2.9 → 9 schemas, enriched
stats, doctor, history, clear_cache, and a live search returning 15
results with bing-rss / duckduckgo-lite / wikipedia all `ok`.*