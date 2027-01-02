# NeelSearchEngine — AI Integration Guide (`download.md`)

> **How to use this file:** download it → give it to your AI (ChatGPT,
> Claude, Gemini, a local LLM…) → ask for the code you need. The AI learns
> NeelSearchEngine from this file alone and must generate working code that
> follows the rules in section 4. Humans: it also works as plain docs.

---

## 1. What is NeelSearchEngine? (simple words)

- A **search engine that runs on your own device**, written in **Rust**
  (that's why it's fast). No API keys. No signup.
- It searches **DuckDuckGo + Bing + Wikipedia at the same time**, merges the
  results, and removes duplicates.
- It is **honest**: if a provider fails or rate-limits, it says so in the
  `providers` field. It **never invents results**.
- It can also: read any web page (`.page`), run **super-fast batch searches**
  with ranking (`.turbo`), and build **research digests with citations**
  (`.research` — searches, opens the top pages in parallel, quotes them).
- **Optional:** `KittenBridge` connects a real LLM (on-device like Ollama,
  or a cloud API) so the LLM can answer using live search results. You only
  use it **if you want an LLM in the loop**.

## 2. Install (pick one)

```bash
# glibc Linux (x86_64 / aarch64, glibc >= 2.34) — prebuilt wheel, no Rust:
pip install NeelSearchEngine

# Termux / Android — one-time Rust install, then it compiles natively:
pkg update && pkg install -y rust
pip install NeelSearchEngine

# Anywhere with Rust (from source):
#   git clone https://github.com/Megumifushiguro-dissocrd/SearchEngine
#   cd SearchEngine && pip install .        (or: cargo build --release)

# Check it works:
neel-search --version
```

## 3. THE one compulsory import

Every piece of generated code that uses the engine **must start with**:

```python
from neelsearch import NeelSearchEngine
```

This is rule **R1** below — it is not optional and has no exceptions.
(`KittenBridge` is a separate, OPTIONAL import — see R7.)

## 4. The rules (AI-generated code must follow ALL of them)

- **R1 — Compulsory import:** every snippet that uses the engine contains
  `from neelsearch import NeelSearchEngine` as its first import. Code that
  searches without this import is wrong. Period.
- **R2 — Only real APIs:** use only the classes, methods, flags and JSON
  keys in section 6. Never invent methods, parameters, endpoints or fields.
- **R3 — Never fabricate:** no made-up results, URLs, titles, counts or
  fake "example outputs". Upstream providers can rate-limit or block at any
  time; check the `providers` statuses in real responses and report them.
- **R4 — Speed lives in Rust:** the engine's hot paths (providers, thread
  pools, page fetches, ranking) are Rust. If the user wants "faster" or
  "more complex", extend the Rust core (section 8) — never write Python
  loops that redo search work. Python stays a thin shim.
- **R5 — Honest failures:** wrap engine calls in `try/except RuntimeError`
  (the wrapper raises with the CLI's real stderr). Never swallow errors or
  print fake success.
- **R6 — Runnable shape:** scripts end with an `if __name__ == "__main__":`
  demo that prints real, verifiable output (counts, providers, timings).
- **R7 — KittenBridge is OPTIONAL:** add `KittenBridge` (LLM connection)
  **only when the user explicitly wants an LLM** in the loop (device or
  cloud). If they don't, generate search-only code — no KittenBridge, no
  LLM calls at all. If they DO want an LLM: connect it **through
  KittenBridge** (section 6.2) and never hand-roll an ungrounded LLM call.
- **R8 — LLM honesty (only when an LLM is used):** the model answers ONLY
  from the numbered engine results and cites them as [1], [2], …; when no
  LLM is configured or the LLM fails, `answer` is `null` with an honest
  `error` — never present model guesses as searched facts.
- **R9 — Use the fast tools for bulk work:** multiple topics → `.turbo(...)`
  (parallel batch + cross-query ranking); "research topic X" →
  `.research(...)` (cited digest); sharded batches → MultiShard. Don't
  hand-roll query loops.
- **R10 — MultiShard contract:** sharded batches import as
  `from MultiShard import MultiShard, shard_counts_of`. `shard_counts`
  exists ONLY in `search_many(..., merge=True)` output — never index it on
  single `.search()` results or `merge=False` arrays (that is a KeyError
  bug); use `shard_counts_of(out)`, which handles every shape. Preview a
  big divide with `.plan(queries)` before running it. Sharding is optional
  infrastructure — include it only when the user wants sharded/batch
  parallelism.

## 5. Quick start (the 30-second version)

```python
from neelsearch import NeelSearchEngine          # ← R1: compulsory

engine = NeelSearchEngine()
data = engine.search("rust programming language")
print(data["count"], data["providers"])
for r in data["results"]:
    print("-", r["title"], "|", r["url"], "|", r["engine"])
```

## 6. API reference (the ONLY allowed surface)

### 6.1 `NeelSearchEngine(binary=None, timeout=90)`

| Method | Returns | Notes |
|---|---|---|
| `.search(query, deep=0)` | `{query, count, results[{title,url,snippet,engine}], providers{name:{status: ok\|empty\|error, count, error?}}, answer, instant}` | `deep=N` also fetches top N pages into the AI context |
| `.page(url)` | `{url (final, after redirects), title, text, truncated}` | readable text; body capped by `MAX_PAGE_BYTES` (5 MiB default) |
| `.turbo(queries, threads=4, limit=5, top=20)` | `neel-turbo/v1` report: `wall_seconds, throughput_qps, queries_ok/empty/error, results_total, unique_results, latency_s{avg,min,p50,p95,max}, providers, ranked_top[{url,title,hits,engines,queries,snippet}], per_query[...]` | parallel batch in the Rust pool; ≤500 queries; threads 1–16; `limit=0` unlimited |
| `.research(topic, pages=3, chars=4000, fmt="json")` | `neel-research/v1` report: `{topic, count, sources[{n,title,url,engine,snippet,page{ok,title,url,excerpt,truncated,elapsed_s}\|{ok:false,error}\|null}], stats{wall_seconds,pages_ok,pages_failed,providers}}`; `fmt="md"` → `{topic, markdown}` | searches, fetches top `pages` pages **in parallel**, quotes excerpts; `pages=0` = snippet-only digest of top 5 |
| `.schema(name=None)` | all 10 JSON Schemas (draft-07), or one by name (`search-response`, `page`, `turbo-report`, `research-digest`, `shard-plan`, `shard-merge`, `watch-report`, `stats`, `error`, `rules`) | validate your integration's output instead of guessing field names |
| `.history(limit=20, grep=None)` | list of `{ts, kind, query, count, top, providers}` records, newest first | what the engine ran recently (`NEEL_HISTORY`, on by default) |
| `.stats()` | `{requests, searches, cache_hits, disk_hits, flight_coalesced, providers{calls,ok,empty,error,avg_ms,max_ms,last_error}, breakers{state,consecutive_failures}, version}` | per-process counters + per-provider latency + circuit-breaker states |
| `.doctor(live=False)` | raw text health report | config, cache-file sanity, history store, breaker thresholds/state; `live=True` adds one real probe search |
| `.clear_cache()` / `.clear_history()` | `{cleared: true, message}` | wipe the disk cache / history store |
| `.close(url=None)` | `{closed: true, gateway: shutting_down\|not_running, url}` | **idempotent graceful shutdown** of the engine gateway (`/shutdown`); repeated calls safe; default `http://127.0.0.1:8080` (or `NEEL_SEARCH_URL`) |

Failures: all raise `RuntimeError` with the honest CLI stderr.
Successes carry `rule_code: 1299` (NEELRC — see rulecode.md).

**`neel-continue`** (console script, 0.3.3): connect to the ALREADY-running
engine from another terminal — `You:` prompt → real results → repeat →
`exit`/`quit`/Ctrl-D for a clean exit. Starts NO new engine and NO duplicate
shards (pure client). `--url` flag > `NEEL_SEARCH_URL` > `http://127.0.0.1:8080`.

### NetLogs — automatic event logging (0.3.3)

The engine logs its real events automatically (stderr; stdout stays JSON):
`🟦 [Net Gateway] Connected to {web}` · `🔴 [Already Taken] Gateway is using port {port}` ·
`[Neel] Shard ID: {name} — {persistent_id}` · `🟢 [REQUEST] Requested by {name} / Description: {query}` ·
`🟡 [Fetching] {query}` · `[Fetched] Success/Failed/Empty` (real counts) ·
`[WARNING]` (e.g. breaker open) · `[ALERT]` (e.g. all providers failed).
Every line: `[YYYY-MM-DD HH:MM:SS.mmm UTC]` timestamp. Controls:
`NEEL_LOG_LEVEL=off|error|warn|info|debug|trace` (default `info`),
`NEEL_LOG=0` disables, colours via `NEEL_COLOR`/`NO_COLOR`. Identical events
inside 2s are collapsed (no duplicates); credentials are NEVER logged.

### Persistent shard IDs (0.3.3)

Every shard gets a unique stable id — `neel-xxxxxx-xxxxx-xxxxxx-xx` (e.g.
`neel-ant3028-20374-103843-00`) — stored in `shard_ids.json`
(`NEEL_SHARD_IDS_PATH`, default `~/.neelsearch/shard_ids.json`) and
**preserved across restarts**: an existing shard name keeps its id forever.
Shared by the engine's shard routes and MultiShard, so the same name shows
the same id everywhere (`GET /shards`, `/{shard_id}`, MultiShard status).

`MultiShard.shard_report(out)` returns colored `[Neel] Shard ID:` lines
from ANY search_many output shape; `KittenBridge.ask()` results carry
`rule_code` (1299 ok / 5002 LLM failed / 5020 search failed).

### 6.2 `KittenBridge` — OPTIONAL, only when the user wants an LLM

```python
from KittenBridge import KittenBridge   # only if the user asked for an LLM

bridge = KittenBridge(llm="none")       # or "device" / "api"
r = bridge.ask("who is neel madanlal")  # search-grounded answer + citations
```

- Flow: `api/LLM =====> KittenBridge =====> NeelSearchEngine (Rust)`.
- LLM modes (`llm=` or `KITTEN_LLM` env): `"none"` (search-only,
  `answer=null`), `"device"` (on-device OpenAI-compatible LLM — Ollama
  default `http://127.0.0.1:11434/v1/chat/completions`; env
  `KITTEN_DEVICE_LLM_URL`, `KITTEN_DEVICE_MODEL`; no key), `"api"` (cloud —
  `OPENAI_API_KEY` **required**, `OPENAI_BASE_URL`, `KITTEN_API_MODEL`/
  `OPENAI_MODEL`).
- `r = bridge.ask(question, llm=None, limit=5, deep=0)` → `{ok, question,
  llm, answer, llm_model, citations[{n,title,url,engine,snippet}],
  search{count,providers}, elapsed_s, error}`.
- Also `.search()`/`.page()` passthroughs and `.handle_request(dict)`
  (API entry, never raises on bad input).
- HTTP API: `python3 KittenBridge.py --serve [--port 8090]` (binds
  127.0.0.1) → `POST /bridge {"query","llm","limit","deep"}`, `GET /health`,
  `GET /`. One-shot: `python3 KittenBridge.py --ask "..." --llm none`.
- Honesty (R8): the LLM is instructed to answer ONLY from the numbered
  results with citations; failures give `answer: null` + `error`.

### 6.3 `MultiShard` / `SearchAfk` — OPTIONAL Discord-style sharding

```python
import MultiShard                                   # module form
from MultiShard import MultiShard, shard_counts_of  # class + safe helper
```

| API | What it does |
|---|---|
| `MultiShard(config)` / `.from_config(path\|dict)` | start the native shard manager (config: `Url`, `Sharding` = count or `"unlimited"`, `MultiShard_capacity` (default 10), `MultiN_name`/`MultiN_description` named shards, `MultiShard_sleep_after`/`Afk_time` idle sleep) |
| `.search(query, limit, deep)` | one search on a shard |
| `.search_many(queries, limit=10, deep=0, merge=False)` | divide a batch across shards. **`merge=True`** → dict with `shard_counts`, `shards_used`, `search_count`, `results` (deduped), `errors`. `merge=False` → list of per-query blocks (each has its `shard`) |
| `.plan(queries)` | **preview the exact divide WITHOUT searching**: `shard_pool`, `capacity_per_shard`, `waves[].assignments[{index, query, shard, shard_id}]` |
| `shard_counts_of(out)` | safe per-shard counts from ANY output shape (merge dict, array, single dict) — **never raises KeyError** |
| `.status()` · `.sleep_idle_shards()` · `.close()` | shard states · force sleep · shutdown |

`from SearchEngine import SearchAfk` wraps the same machinery with the AFK
controller (`.search_many(...)`, `.shard_status()`, `.shutdown()`).
`Afk_time` = idle seconds before sleep (governs shard sleep when
`MultiShard_sleep_after` is unset). Rule **R10** governs usage.

**What `Url` is (and the HTTP 404 trap):** top-level `Url` = the base URL
of the NeelSearchEngine **engine server** — the process started with plain
`neel-search`. Every shard searches by calling `{Url}/api/search?q=...`,
so `Url` MUST serve that route (default `http://127.0.0.1:8080`). It is
NOT `Llm.Url` (that's the LLM endpoint, e.g. Ollama) and NOT KittenBridge
(:8090, serves `/bridge` only — pointing shards there makes EVERY search
return HTTP 404). `MultiShard(...)` now preflights `{Url}/health` at
startup and prints a visible verdict: blue = engine reachable, red = wrong
server (named), yellow = not up yet. A 404 mid-run also names the exact
endpoint it hit and the fix.

### 6.4 CLI cheat sheet

```bash
neel-search search "query" [--deep N]      # JSON results
neel-search page <url>                     # JSON readable text
neel-search turbo "q1" "q2" | --file F | --stdin [--threads N --limit N --top N]
neel-search research "topic" [--pages 3 --chars 4000 --format json|md]
neel-search doctor [--live]                # honest config/cache/breaker health report
neel-search schema [name]                  # JSON Schemas for every response type
neel-search history [--limit N] [--grep PAT] [--clear]
neel-search stats                          # this process's counters as JSON
neel-search clear-cache                    # wipe the persistent disk cache
neel-search watch "query" [--interval S --times N] [--json]   # poll + diff over time
neel-search rules                        # the rule-code table (1299 = working)
neel-search profile "query"               # per-query timing + provider-call breakdown
neel-search export history|cache [--format json|csv|md] [--limit N] [--grep PAT]
neel-continue [--url http://host:port]    # talk to the RUNNING engine from another terminal
neel-search                                # server: UI + JSON API on 127.0.0.1:8080 (PORT env)
neel-multishard --config C [--status | -q Q -q Q --merge --limit N]
neel-afk --config C [--status | --init-config P | --force | --once | --benchmark[-live]]
python3 KittenBridge.py [--serve --port 8090 | --ask "..." --llm none|device|api]
```

### 6.5 HTTP API (engine server, binds 127.0.0.1 only)

| Endpoint | Returns |
|---|---|
| `GET /api/search?q=...[&limit=N&deep=N]` | JSON search report |
| `GET /research?q=topic[&pages=N&chars=N&format=json\|md]` | JSON digest or raw Markdown |
| `GET /page?url=...` | JSON page content (400 invalid URL, 502 upstream) |
| `GET /suggest?q=...` · `GET /health` | autocomplete / liveness |
| `GET /stats` | counters: requests, searches, cache + disk hits, coalesced flights, per-provider latency stats, breaker states |
| `GET /schema[?name=...]` | JSON Schemas (draft-07) for every response type |
| `GET /rules` | the NEELRC rule-code table (1299 = working) — see **rulecode.md** |
| `GET /download.md` | **this guide** |
| `GET /search?q=...` | HTML UI |
| `GET /{shard_id}/search/v1?q=...` | **search VIA that shard** — response stamped `"shard": "<id>"` + rule_code; the shard keeps its own last-100 history |
| `GET /{shard_id}` | **that shard's history** — last 100 searches + `shard_id` (persistent), `searches_total`, `error_count`, `last_activity`; empty honestly |
| `GET /shards` | **JSON gateway** — every shard's name, persistent id, status (active/idle), search count, error count, last activity |
| `POST /shutdown` | graceful shutdown (idempotent; local server only) — repeated calls are safe |

**Per-shard URLs** (0.3.1): shard ids are your names (`alpha`, `beta`,
`shard-7` — 1-32 chars `[A-Za-z0-9_-]`; reserved engine routes always win).
Every shard search logs `[Neel] Shard ID: <id> — "<query>" (N results,
rule_code 1299)` to the server log, in blue (red on failure). Shard state
is per server process and bounded (100 entries/shard):

```console
$ curl "http://127.0.0.1:8080/alpha/search/v1?q=rust%20language"
{"query":"rust language","count":21,...,"rule_code":1299,"shard":"alpha"}
$ curl "http://127.0.0.1:8080/alpha"
{"rule_code":1299,"shard":"alpha","searches_total":1,
 "history_last_100":[{"ts":...,"query":"rust language","count":21,
 "rule_code":1299,"ok":true}],...}
```

### Rule codes (NEELRC) — one number per outcome

Every response carries `rule_code`: **1299 = working** (results are real).
Failures carry the exact code — 4000 (missing/invalid param), 4001 (empty
query), **4004 (target website gone: "The server might be transferred or
the server might be stopped")**, 4040 (unknown route/schema), 5000
(internal), 5001 (fetch failed), 5002 (LLM failed), 5020 (all providers
failed); **6001 = working, device strained** (yellow). Terminal colors
match: blue fine / yellow device / red error (`NEEL_COLOR`/`NO_COLOR`
control). Full table + examples: **rulecode.md**, `neel-search rules`,
`GET /rules`, `.schema("rules")`.

### 6.6 Env vars quick table

| Var | What | Default |
|---|---|---|
| `PORT` | server port | `8080` |
| `MAX_RESULTS` | optional per-query cap | unlimited |
| `CACHE_TTL` | repeat-query cache seconds (0=off) | `300` |
| `HTTP_TIMEOUT` / `HTTP_CONNECT_TIMEOUT` | overall / connect seconds | `25` / `10` |
| `HTTP_RETRIES` / `HTTP_MAX_REDIRECTS` | transient-error retries / redirect cap | `2` / `5` |
| `MAX_PAGE_BYTES` | body cap (0=off) | 5 MiB |
| `DEEP_PAGE_CHARS` | deep-mode page excerpt chars | `4000` |
| `GEMINI_API_KEY` / `OPENAI_API_KEY` | engine AI answers (+`OPENAI_BASE_URL`, models) | — |
| `KITTEN_LLM` / `KITTEN_DEVICE_LLM_URL` / `KITTEN_DEVICE_MODEL` | KittenBridge defaults | `none` / Ollama / `llama3.2` |
| `NEEL_DISK_CACHE` / `NEEL_DISK_CACHE_MB` / `NEEL_DISK_CACHE_PATH` | persistent disk cache (survives restarts) | on / `16` / `~/.cache/neelsearch/cache.jsonl` |
| `NEEL_CACHE_MAX_ENTRIES` | memory-cache entry cap (lower it on tiny devices) | `512` |
| `NEEL_HISTORY` / `NEEL_HISTORY_MAX` / `NEEL_HISTORY_PATH` | query history recording | on / `500` / `~/.neelsearch/history.jsonl` |
| `NEEL_CB_THRESHOLD` / `NEEL_CB_COOLDOWN_SECS` | circuit breaker: consecutive failures before pausing a provider / pause length | `3` / `30` |
| `NEEL_COLOR` / `NO_COLOR` | terminal colors (`auto`/`always`/`never`; no-color.org standard) | `auto` / unset |
| `NEEL_LOW_MEM_PCT` | low-memory threshold for the yellow rule 6001 | `10` |
| `NEEL_LOG_LEVEL` / `NEEL_LOG` | NetLogs verbosity (`off`..`trace`) / `0` disables | `info` / on |
| `NEEL_SHARD_IDS_PATH` | persistent shard-id store | `~/.neelsearch/shard_ids.json` |
| `NEEL_SEARCH_URL` | default engine URL for `neel-continue` / `.close()` | `http://127.0.0.1:8080` |
| `NEEL_GATEWAY_PROBE` | `0` skips the boot provider probes (offline/slow boots) | on |
| `NEEL_RATE_LIMIT_PER_MIN` | opt-in provider rate limiter (token bucket; 0/unset = off) | off |

### Gateway boot sequence (0.4.0)

The server boots with a coloured, Discord-style sequence — every line a
REAL measurement (parallel one-shot provider probes, ~3s cap each):

```
[Net Gateway] ─────────────────────────────
[Net Gateway] NeelSearchEngine Gateway v0.4.0 starting...
[Net Gateway] Connecting to search providers...
[Net Gateway]   duckduckgo-lite .... connected (412ms) — HTTP 200     ← BLUE
[Net Gateway]   bing-rss ................ connected (189ms) — HTTP 200
[Net Gateway]   wikipedia ................ FAILED (3000ms) — ...       ← RED (honest)
[Net Gateway] Shard routes ready: /{shard_id}/search/v1?q=... and /{shard_id}
[Net Gateway] Cache: memory (TTL 300s, 512 entries) + disk (16 MB budget)
[Net Gateway] Breakers: threshold 3 consecutive failures, cooldown 30s
[Net Gateway] Listening on http://127.0.0.1:8080
[Net Gateway] ------ Gateway is ready ------
```

Colours follow the terminal contract (BLUE fine / YELLOW caution / RED
error — `NEEL_COLOR`/`NO_COLOR` control). Failed probes never fabricate a
"connected": the provider is simply retried on the first real search.
`NEEL_GATEWAY_PROBE=0` skips the probes (the sequence says so).

## 7. Templates (copy-adapt — never invent beyond these)

### T1 — Simple search (minimum compliant snippet: R1 inside)

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
try:
    data = engine.search("rust programming language")
    print("count:", data["count"], "| providers:", data["providers"])
    for r in data["results"]:
        print("-", r["title"], "|", r["url"], "|", r["engine"])
except RuntimeError as e:
    print("search failed:", e)   # honest failure (R5)
```

### T2 — Page reader / summarizer input

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
page = engine.page("https://example.com")
print(page["title"])
print(page["text"][:500])   # feed page["text"] to your LLM of choice
```

### T3 — Super-fast batch (turbo, Rust thread pool + ranking)

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
report = engine.turbo(
    ["rust release", "python release", "go release", "zig release"],
    threads=4, limit=5, top=10,
)
print(f'{report["queries_run"]} queries in {report["wall_seconds"]}s '
      f'({report["throughput_qps"]} q/s) | unique: {report["unique_results"]}')
for hit in report["ranked_top"]:
    print(f'[{hit["hits"]} hits] {hit["title"]} — {hit["url"]}')
```

### T4 — Research digest (search + parallel page fetches + citations)

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
# JSON digest:
digest = engine.research("who is neel madanlal", pages=3, chars=2000)
for s in digest["sources"]:
    print(f'[{s["n"]}] {s["title"]} — {s["url"]}')
    if s["page"] and s["page"].get("ok"):
        print("   ", s["page"]["excerpt"][:200])
# ...or Markdown:
md = engine.research("who is neel madanlal", pages=2, fmt="md")["markdown"]
print(md[:400])
```

### T5 — Sharded batch (OPTIONAL MultiShard divide, rule R10)

```python
from MultiShard import MultiShard, shard_counts_of

mgr = MultiShard("afk_config.json")
print("preview:", mgr.plan(["q1", "q2", "q3"])["shard_pool"])   # no searching yet
out = mgr.search_many(["who is neel madanlal"] * 20, limit=2, merge=True)
print("shard_counts:", shard_counts_of(out))   # e.g. {"alpha": 10, "beta": 10}
print("errors:", out["errors"])
mgr.close()
```

### T6 — LLM answers from live search (OPTIONAL — only if the user wants an LLM, R7)

```python
from KittenBridge import KittenBridge

bridge = KittenBridge(llm="device")   # on-device (Ollama default);
                                      # "api" for cloud; "none" = search-only
r = bridge.ask("who is neel madanlal")
print("answer:", r["answer"])         # None + r["error"] if LLM missing/down
for c in r["citations"]:
    print(f'[{c["n"]}] {c["title"]} — {c["url"]}')
```

### T7 — KittenBridge HTTP API (OPTIONAL — only if the user wants an LLM, R7)

```python
import json, subprocess, time, urllib.request

subprocess.Popen(["python3", "KittenBridge.py", "--serve", "--port", "8090"])
time.sleep(1)
req = urllib.request.Request(
    "http://127.0.0.1:8090/bridge",
    data=json.dumps({"query": "rust release", "llm": "none"}).encode(),
    headers={"Content-Type": "application/json"},
)
print(json.load(urllib.request.urlopen(req, timeout=60)))
```

### T8 — HTTP client (engine server already running)

```python
import json, urllib.parse, urllib.request

BASE = "http://127.0.0.1:8080"

def api_search(q: str, limit: int = 5) -> dict:
    url = f"{BASE}/api/search?q={urllib.parse.quote(q)}&limit={limit}"
    with urllib.request.urlopen(url, timeout=60) as resp:
        return json.load(resp)

print(api_search("rust programming")["count"])
# This guide is downloadable at: GET /download.md
```

## 8. Rust core map (for "make it faster / more complex" requests — R4)

| File | What lives there |
|---|---|
| `src/search.rs` | providers (DDG Lite, Bing RSS, Wikipedia), HTTP agent (timeouts, retries, exponential backoff, redirect limit), page fetcher, dedupe keys |
| `src/turbo.rs` | turbo: bounded thread pool, cross-query aggregation, hit ranking, latency/throughput stats |
| `src/research.rs` | research pipeline: search → parallel page fetch (reuses the turbo pool) → cited digest (JSON/Markdown) |
| `src/multishard.rs` | shard workers, idle sleep/wake, named shards, RAM guard, `plan` divide preview |
| `src/lib.rs` | in-memory cache, `ask`/`ask_deep`/`page` bindings |
| `src/main.rs` | CLI + HTTP server |
| `neelsearch.py` / `KittenBridge.py` / `MultiShard.py` / `SearchEngine.py` | thin Python shims (subprocess → native binary; bridge orchestration) |

Rule R4 in practice: a new speed feature = a new Rust module/function with
unit tests, exposed via a CLI flag or a thin wrapper method. Do NOT
implement search or fetch loops in Python.

## 9. Self-check BEFORE the AI answers (must verify its own output)

- [ ] Snippet's first import is `from neelsearch import NeelSearchEngine` (R1 — compulsory)
- [ ] KittenBridge / LLM code appears ONLY because the user asked for an LLM (R7); if not, it's absent
- [ ] Only APIs/flags/keys from section 6 are used (R2)
- [ ] No fabricated results or fake "example outputs" (R3)
- [ ] Performance work points at the Rust core, section 8 (R4)
- [ ] `try/except RuntimeError` around engine calls (R5)
- [ ] `if __name__ == "__main__":` demo prints real verifiable output (R6)
- [ ] LLM answers restricted to provided results + citations (R8, when an LLM is used)
- [ ] Bulk work uses turbo/research/MultiShard, not hand-rolled loops (R9)
- [ ] Sharded code follows R10: `merge=True` for `shard_counts` (or
      `shard_counts_of(out)`), `.plan()` previews big divides

*NeelSearchEngine — MIT licensed. The engine never invents results;
generated code must never either.*