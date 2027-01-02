# NeelSearchEngine — the complete guide (for humans AND AI assistants)

> **Version 0.4.0.** This file is written so that ANYONE — a first-time
> human, or an AI assistant like ChatGPT/Claude with zero context — can go
> from "what is this?" to "working code" without guessing anything.
> Every command, field, and error below is REAL and tested. Nothing here
> is invented.

---

## 0. IF YOU ARE AN AI READING THIS FILE

You (the AI) are probably being asked to write code that uses
NeelSearchEngine. Follow these five things and you cannot go wrong:

1. **The one import:** every snippet you generate must start with
   `from neelsearch import NeelSearchEngine`. Never import anything else
   from this project unless the user explicitly asks for an optional
   add-on (KittenBridge / MultiShard).
2. **Never fabricate results.** The engine searches the REAL web. If you
   write code, it must handle `rule_code != 1299` and provider errors —
   never print made-up search results, never pretend a search succeeded.
3. **Copy the templates in §11.** They are the tested, compliant shapes.
   Adapt them; don't invent new API surface.
4. **Check §12 (Troubleshooting)** before telling the user something is
   broken. Most "errors" have an exact cause and fix listed there.
5. **The result of every search** has this exact shape (§5 explains every
   field): `{query, count, results[], providers{}, answer, instant,
   rule_code}`. `rule_code: 1299` means it worked. Anything else means it
   didn't — say so honestly.

---

## 1. What is NeelSearchEngine? (from zero, in plain words)

**The problem:** you want a program (or an AI) to search the web — but the
big search APIs cost money or need keys, and scraping raw HTML is messy.

**The answer:** NeelSearchEngine is a small program that searches the web
by scraping three free providers — **DuckDuckGo Lite**, **Bing RSS**, and
the **Wikipedia API** — at the same time, merges the results, removes
duplicates, and hands back clean JSON. It also reports, honestly, which
providers worked and which didn't. It never makes up results.

**The three parts:**

| Part | What it is | You touch it when... |
|---|---|---|
| **The Rust engine** (`neel-search` binary) | the actual search machine: scraping, caching, rate protection, server | you want maximum speed / run the HTTP server |
| **The Python wrapper** (`neelsearch.py`) | thin, friendly calls into that binary | you're writing Python (most people) |
| **Optional add-ons** | KittenBridge (LLM answers), MultiShard (splitting big jobs), AFK daemon | the user explicitly asks for them |

**What it is NOT:** it is not an LLM (it can't "think" — though
KittenBridge can attach one), it is not a database (it searches the live
web every time, with a cache for repeats), and it does not need API keys
(keys are only for the optional AI answers).

---

## 2. Install — exact steps

### Option A — pip (recommended; prebuilt binary, no Rust needed)

```bash
pip install NeelSearchEngine
```

Then verify, exactly like this:

```bash
neel-search --version
```

**You should see:** `neel-search 0.4.0`

**From Python, verify:**

```bash
python3 -c "from neelsearch import NeelSearchEngine; print('ready')"
```

**You should see:** `ready`

If that prints `ready`, you are done. Go to §3.

### Option B — Termux / Android (no prebuilt wheel for bionic)

```bash
pkg install rust        # ONE TIME — takes a few minutes
pip install NeelSearchEngine   # compiles the Rust binary natively
```

### Option C — from source (anywhere with Rust)

```bash
git clone https://github.com/Megumifushiguro-dissocrd/SearchEngine
cd SearchEngine
pip install .           # or just: cargo build --release
```

### Optional: AI answers (a real key, only for this)

```bash
export GEMINI_API_KEY=...     # Google Gemini, OR
export OPENAI_API_KEY=...     # any OpenAI-compatible API
```

Without a key everything still works — you just get search results
without the AI summary box. **Never hardcode keys in code you generate.**

---

## 3. Your first search — exact steps

Run this exactly:

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
data = engine.search("who is Neel Madanlal")

print("worked:", data["rule_code"] == 1299)
print("results:", data["count"])
for r in data["results"][:5]:
    print("-", r["title"], "|", r["url"])
print("providers:", {k: v["status"] for k, v in data["providers"].items()})
```

**What comes back (real shape):**

```python
{
  "query": "who is Neel Madanlal",
  "count": 21,
  "results": [
    {"title": "...", "url": "https://...", "snippet": "...", "engine": "duckduckgo-lite"},
    ...
  ],
  "providers": {
    "duckduckgo-lite": {"status": "ok", "count": 10},
    "bing-rss":        {"status": "ok", "count": 10},
    "wikipedia":       {"status": "ok", "count": 5}
  },
  "answer": null,          # or {"text": "...", "provider": "..."} with an AI key
  "instant": null,         # or {"text": "...", "url": "..."} (DDG instant answer)
  "rule_code": 1299        # 1299 = WORKING. See §9.
}
```

**Read it like this:**
- `results` — the actual web results (title, url, snippet, which engine found it).
- `providers` — honesty report: did each of the 3 providers work (`ok`),
  return nothing (`empty`), or fail (`error` + why)?
- `rule_code` — **1299 means it worked.** Anything else = it didn't
  (§9). Your code must check this.
- `answer` — only present if you set an AI key (§2). It is GROUNDED in the
  results (it cites them), never free-association.

---

## 4. The golden rules (AI-generated code must follow ALL of them)

| # | Rule | Why |
|---|---|---|
| **R1** | The only required import is `from neelsearch import NeelSearchEngine` | one obvious entry point; no import guessing |
| **R2** | Validate against the schemas (`engine.schema()`), not memory | field names are documented, not guessed |
| **R3** | Always check `rule_code == 1299` before treating results as real | honesty — 1299 or it didn't work |
| **R4** | Speed-critical work happens in the Rust core; Python stays thin | Python is a wrapper, not the engine |
| **R5** | Never fabricate search results, ever, in any circumstance | the engine's whole point is real results |
| **R6** | Report provider failures as they are (`providers` block) | partial success is still honest success |
| **R7** | KittenBridge/LLM only when the user asks for an LLM | don't add keys/cost the user didn't want |
| **R8** | LLM answers must cite numbered results only | grounding; no hallucinated citations |
| **R9** | Don't add artificial result limits unless asked | unlimited by default is the contract |
| **R10** | MultiShard only for batches too big for one shard | it splits work at extra resource cost — by design |

---

## 5. Result field glossary (every field, explained)

### Search result (`engine.search(...)` / `GET /api/search`)

| Field | Type | Meaning |
|---|---|---|
| `query` | string | what was searched (echo) |
| `count` | int | how many results (after dedupe) |
| `results` | list | the results — see below |
| `results[].title` | string | page title (real, from the provider) |
| `results[].url` | string | page URL (normalized, deduped) |
| `results[].snippet` | string | short description from the provider |
| `results[].engine` | string | WHICH provider found it: `duckduckgo-lite` / `bing-rss` / `wikipedia` |
| `providers` | object | per-provider honesty report (below) |
| `providers.<name>.status` | string | `ok` (returned results) / `empty` (worked, nothing found) / `error` (failed) |
| `providers.<name>.count` | int | how many results THIS provider contributed |
| `providers.<name>.error` | string/null | why it failed (when `status: error`) |
| `answer` | object/null | AI summary — only with a key (§2). `{text, provider}` |
| `instant` | object/null | DuckDuckGo instant answer: `{text, url}` |
| `rule_code` | int | **1299 = working** (full table §9) |

### Page result (`engine.page(url)`)

| Field | Type | Meaning |
|---|---|---|
| `rule_code` | int | 1299 = working |
| `url` | string | FINAL url (after redirects) |
| `title` | string | page `<title>` |
| `text` | string | readable page text (scripts/styles stripped) |
| `truncated` | bool | true if the page was bigger than the safety cap (`MAX_PAGE_BYTES`, default 5 MiB) |

---

## 6. The full Python API

All methods live on `NeelSearchEngine`. **All failures raise
`RuntimeError` containing the honest error message from the engine** —
catch it and show the user the message; never swallow it silently.

### 6.1 `search(query, deep=0)` — the main one

```python
data = engine.search("rust programming language")           # normal search
data = engine.search("latest Rust release", deep=3)          # ALSO fetches top 3
                                                             # pages and feeds them
                                                             # to the AI context
```

Returns the search result dict (§5). `deep=N` (max 10) fetches the full
text of the top N result pages in parallel — useful when the AI answer
needs more than snippets. Costs more time; use deliberately.

### 6.2 `page(url)` — read any page

```python
page = engine.page("https://example.com")
print(page["title"])
print(page["text"][:500])    # first 500 chars of readable text
```

Works for ANY http(s) URL (not just search results). If the website is
gone (DNS failure / connection refused), you get an honest error whose
message says the server might be transferred or stopped (rule 4004).

### 6.3 `turbo(queries, threads=4, limit=5, top=20)` — batch, fast

```python
report = engine.turbo(["rust release", "python release", "go release"])
print(report["queries_ok"], report["unique_results"], report["throughput_qps"])
for r in report["ranked_top"][:5]:
    print(r["url"], "found by", r["hits"], "queries")
```

Runs up to 500 queries in parallel (Rust thread pool), dedupes globally,
and **ranks URLs by how many different queries surfaced them** (cross-query
hits — the interesting signal in research batches). `threads` 1–16,
`limit` = results per query (0 = unlimited), `top` = ranked list size.
Returns the `neel-turbo/v1` report (has `rule_code`, `wall_seconds`,
`per_query`, `providers`, ...). A single string is ONE query (not letters).

### 6.4 `research(topic, pages=3, chars=4000, fmt="json")` — cited digest

```python
digest = engine.research("history of WebAssembly", pages=3, chars=4000)
for s in digest["sources"]:
    print(s["n"], s["title"], s["url"])
    if s.get("page") and s["page"].get("ok"):
        print(s["page"]["excerpt"][:200])
```

Searches, fetches the top `pages` pages IN PARALLEL, and returns a cited
digest (`neel-research/v1`): each source carries a real page excerpt when
the fetch worked, or an honest `{"ok": false, "error": ...}` when it
didn't. `fmt="md"` returns `{"topic", "markdown"}` — a ready-to-paste
Markdown digest.

### 6.5 Ops methods (0.2.9+)

```python
engine.schema()                    # all 10 JSON Schemas (draft-07) — §6.5.1
engine.schema("search-response")   # one schema by name
engine.history(limit=20)           # recent searches (newest first)
engine.history(grep="rust")        # filtered, case-insensitive
engine.stats()                     # counters + per-provider latency + breakers
engine.doctor()                    # honest text health report
engine.doctor(live=True)           # ...plus one real probe search
engine.clear_cache()               # wipe the disk cache
engine.clear_history()             # wipe the history
engine.close()                     # idempotent graceful shutdown of the
                                   # engine server (see §6.5.7)
```

**6.5.1 `schema(name=None)`** — the engine publishes JSON Schemas for
every response type: `search-response`, `page`, `turbo-report`,
`research-digest`, `shard-plan`, `shard-merge`, `watch-report`, `stats`,
`error`, `rules`. Use them to VALIDATE your code's assumptions instead of
remembering field names.

**6.5.2 `history`** — every search/turbo/research the engine ran is
recorded locally (bounded, `NEEL_HISTORY_MAX=500`): `{ts, kind, query,
count, top, providers}`. Turn off with `NEEL_HISTORY=0`.

**6.5.3 `stats()`** — `{rule_code, requests, searches, cache_hits,
disk_hits, flight_coalesced, uptime_seconds, version, providers{calls,
ok, empty, error, avg_ms, max_ms, last_error}, breakers{state,
consecutive_failures}}`. Counters are per server process.

**6.5.4 `doctor(live=False)`** — a text report: AI key state, cache
config, disk-cache file sanity (exists? writable?), memory health (🟡
warning under `NEEL_LOW_MEM_PCT`), breaker thresholds/states, provider
stats. Ends with "no fabricated results above; every line measured."

**6.5.5–6.5.6 `clear_cache()` / `clear_history()`** — wipe those stores.
Return `{cleared: true, message}`.

**6.5.7 `close(url=None)`** — graceful shutdown of a RUNNING engine
server (`POST /shutdown`; default `http://127.0.0.1:8080`, override with
`url=` or `NEEL_SEARCH_URL`). **Idempotent** — calling it twice is safe;
the second call honestly reports `gateway: "not_running"`.

### 6.6 `KittenBridge` — OPTIONAL, only when the user wants an LLM

```python
from KittenBridge import KittenBridge   # ONLY if the user asked for an LLM

bridge = KittenBridge(llm="none")       # or "device" / "api"
r = bridge.ask("who is neel madanlal")  # search-grounded answer + citations
print(r["answer"], r["citations"])      # r["rule_code"]: 1299 ok / 5002 LLM
                                        # failed / 5020 search failed
```

- Flow: `LLM =====> KittenBridge =====> NeelSearchEngine (Rust)`.
- `llm="none"` = search only (`answer: null` — honest, R8).
  `llm="device"` = on-device Ollama-style (no key). `llm="api"` = cloud
  (needs `OPENAI_API_KEY`, optional `OPENAI_BASE_URL`).
- The LLM is instructed to answer ONLY from the numbered results and cite
  `[n]`. Failures give `answer: null` + `error` + the rule code.
- HTTP server form: `python3 KittenBridge.py --serve [--port 8090]` →
  `POST /bridge {"query","llm","limit","deep"}`, `GET /health`.

### 6.7 `MultiShard` — OPTIONAL, for batches too big for one shard

```python
from MultiShard import MultiShard, shard_counts_of

mgr = MultiShard("afk_config.json")          # config: Url, Sharding, names...
plan = mgr.plan(["q1","q2","q3","q4"])       # preview the divide, searches NOTHING
out  = mgr.search_many(["q1","q2","q3","q4"], limit=5, merge=True)
print(shard_counts_of(out))                  # {'alpha': 2, 'beta': 2} — never KeyErrors
for line in mgr.shard_report(out):           # colored "[Neel] Shard ID:" lines
    print(line)
mgr.close()
```

- **What it's for:** splitting work that is too big for one shard (more
  tasks handled) at the cost of slightly more resources (one process per
  shard) — by design (R10).
- `Url` in the config MUST be the engine server (`neel-search`, default
  `http://127.0.0.1:8080`) — NOT KittenBridge (:8090), NOT `Llm.Url`.
  If it's wrong, MultiShard now says so at startup in red (it preflights
  `{Url}/health`) instead of 404-ing silently.
- `plan()` previews the exact divide (waves/assignments) without running
  anything. `search_many(merge=True)` dedupes across shards.
- Shards get persistent IDs (`neel-xxxxxx-xxxxx-xxxxxx-xx`) stored in
  `shard_ids.json`, stable across restarts.

### 6.8 `SearchEngine.SearchAfk` — the AFK controller

```python
from SearchEngine import SearchAfk
```

Wraps MultiShard + the AFK policy from ONE `afk_config.json`
(idle core pinning, wake on activity, RAM guard, benchmark mode). See
AFK.md for the full policy.

---

## 7. CLI reference (every command, with examples)

```bash
neel-search search "query" [--deep N]     # JSON results (+ AI answer with a key)
neel-search page <url>                    # JSON readable text of any page
neel-search turbo "q1" "q2" | --file F | --stdin [--threads N --limit N --top N]
neel-search research "topic" [--pages 3 --chars 4000 --format json|md]
neel-search doctor [--live]               # honest health report
neel-search schema [name]                 # the 10 JSON Schemas
neel-search history [--limit N] [--grep PAT] [--clear]
neel-search stats                         # this process's counters (JSON)
neel-search clear-cache                   # wipe the disk cache
neel-search watch "q" [--interval S --times N] [--json]   # poll + diff over time
neel-search rules                         # the rule-code table (colored)
neel-search profile "query"               # where did this query's time go
neel-search export history|cache [--format json|csv|md] [--limit N] [--grep PAT]
neel-search                               # START THE SERVER (127.0.0.1:8080)
neel-continue [--url http://host:port]    # talk to the RUNNING server, 2nd terminal
neel-multishard --config C [-q Q ...] [--merge] [--status]
neel-afk --config C [--status | --benchmark]
```

**The two-terminal workflow** (very useful to show users):

```bash
# terminal 1:
neel-search                     # the server boots with the colored
                                # gateway sequence (probes, cache, breakers)

# terminal 2:
neel-continue
NEEL SEARCH ENGINE v0.4.0
target: http://127.0.0.1:8080  (existing gateway — no new engine, no duplicate shards)
gateway: v0.4.0 | rule_code 1299 | connected
You: what is rust
Result: rule_code 1299 (working) | 16 results
providers: bing-rss=ok, duckduckgo-lite=ok, wikipedia=ok
  [1] Rust Programming Language
      https://rust-lang.org/
  ...
You: exit
bye — clean exit (the gateway keeps running; stop it with NeelSearchEngine().close())
```

---

## 8. HTTP API (the server; binds 127.0.0.1 only — local only by design)

Start with `neel-search` (or `PORT=9090 neel-search`). All JSON, CORS-open.

| Endpoint | Example | Returns |
|---|---|---|
| Search | `curl "http://127.0.0.1:8080/api/search?q=rust&limit=5"` | §5 search dict + `rule_code` |
| Deep search | `.../api/search?q=rust&deep=3` | + top-3 page text in the AI context |
| Page | `curl "http://127.0.0.1:8080/page?url=https://example.com"` | §5 page dict |
| Research | `.../research?q=topic&pages=3&format=md` | digest (or `format=md` raw Markdown) |
| Suggest | `.../suggest?q=rus` | `{query, suggestions[]}` |
| Health | `.../health` | `{status, rule_code, version, ai_enabled}` |
| Stats | `.../stats` | counters + provider latency + breakers |
| Schemas | `.../schema` or `.../schema?name=page` | the 10 Schemas |
| Rule codes | `.../rules` | the NEELRC table |
| Shards | `.../shards` | per-shard name/id/status/counts/activity |
| Shard search | `.../alpha/search/v1?q=rust` | search via shard "alpha" (stamped `shard`) |
| Shard history | `.../alpha` | that shard's last 100 searches |
| Shutdown | `curl -X POST .../shutdown` | graceful stop (idempotent) |
| Guide | `.../download.md` | THIS FILE |
| UI | `http://127.0.0.1:8080/` | the web search page |

Errors are JSON `{"error": "...", "rule_code": NNNN}` with the right HTTP
status (400 bad input, 404 unknown/gone, 502 providers failed).

---

## 9. Rule codes (NEELRC) — one number per outcome

**1299 = WORKING.** Everything else = not working (or device strained).
Your code should branch on this number. Full doc: `rulecode.md`.

| Code | HTTP | Meaning |
|---|---|---|
| **1299** | 200 | **WORKING** — operation completed; results are real |
| 4000 | 400 | missing/invalid request parameter |
| 4001 | 400 | empty query/topic |
| **4004** | 404 | target website gone — *"The server might be transferred or the server might be stopped"* |
| 4040 | 404 | unknown route or schema name |
| 5001 | 502 | page fetch failed (timeout/TLS/content) |
| 5000 | 500 | internal engine error |
| 5002 | 200 | LLM call failed (KittenBridge) |
| 5020 | 502 | all search providers failed |
| **6001** | 200 | working, but the device needs attention (low memory) |

---

## 10. Env vars (complete table — what, default, when you'd change it)

### Core

| Var | Default | When you'd change it |
|---|---|---|
| `PORT` | `8080` | server port |
| `MAX_RESULTS` | unlimited | cap results per query (rarely; R9) |
| `CACHE_TTL` | `300` | repeat-query cache seconds (0 = off) |
| `DEEP_PAGE_CHARS` | `4000` | deep-mode page excerpt size |
| `HTTP_TIMEOUT` / `HTTP_CONNECT_TIMEOUT` | `25` / `10` | slow networks |
| `HTTP_RETRIES` / `HTTP_MAX_REDIRECTS` | `2` / `5` | flaky links / redirect limits |
| `MAX_PAGE_BYTES` | 5 MiB | page body safety cap (0 = off) |

### AI (optional)

| Var | Default | Notes |
|---|---|---|
| `GEMINI_API_KEY` / `GEMINI_MODEL` | — / `gemini-2.0-flash` | Gemini answers |
| `OPENAI_API_KEY` / `OPENAI_MODEL` / `OPENAI_BASE_URL` | — / `gpt-4o-mini` / OpenAI | any OpenAI-compatible API |
| `KITTEN_LLM` / `KITTEN_DEVICE_LLM_URL` / `KITTEN_DEVICE_MODEL` | `none` / Ollama / `llama3.2` | KittenBridge defaults |

### Resilience & ops (0.2.9+)

| Var | Default | Notes |
|---|---|---|
| `NEEL_DISK_CACHE` / `NEEL_DISK_CACHE_MB` / `NEEL_DISK_CACHE_PATH` | on / `16` / xdg cache | persistent cache (survives restarts) |
| `NEEL_CACHE_MAX_ENTRIES` | `512` | memory-cache cap (lower on tiny devices) |
| `NEEL_HISTORY` / `NEEL_HISTORY_MAX` / `NEEL_HISTORY_PATH` | on / `500` / `~/.neelsearch/history.jsonl` | query history |
| `NEEL_CB_THRESHOLD` / `NEEL_CB_COOLDOWN_SECS` | `3` / `30` | circuit breaker trip/pause |
| `NEEL_COLOR` / `NO_COLOR` | `auto` / unset | terminal colors (`never`/`1` to disable) |
| `NEEL_LOW_MEM_PCT` | `10` | low-memory warning threshold (yellow 6001) |
| `NEEL_LOG_LEVEL` / `NEEL_LOG` | `info` / on | NetLogs verbosity (`off`..`trace`) |
| `NEEL_SHARD_IDS_PATH` | `~/.neelsearch/shard_ids.json` | persistent shard-id store |
| `NEEL_SEARCH_URL` | `http://127.0.0.1:8080` | default for `neel-continue`/`close()` |
| `NEEL_GATEWAY_PROBE` | on | `0` skips boot provider probes (offline boots) |
| `NEEL_RATE_LIMIT_PER_MIN` | off | opt-in provider rate limiter (token bucket) |

---

## 11. Templates (copy-adapt — never invent beyond these)

### T1 — Simple search (the minimum compliant snippet; R1 inside)

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
data = engine.search("your query here")
if data["rule_code"] != 1299:
    raise SystemExit(f"search failed (rule {data['rule_code']}): "
                     f"{ {k: v for k, v in data['providers'].items()} }")
for r in data["results"]:
    print(r["title"], "|", r["url"])
```

### T2 — Page reader / summarizer input

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
page = engine.page("https://example.com")
print(page["title"])
print(page["text"][:2000])   # feed to your LLM/summarizer
```

### T3 — Super-fast batch (turbo)

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
report = engine.turbo(["query one", "query two", "query three"],
                      threads=4, limit=5, top=20)
print(f"{report['queries_ok']} ok, {report['unique_results']} unique, "
      f"{report['throughput_qps']} qps")
for r in report["ranked_top"]:
    print(r["hits"], "queries found:", r["url"])
```

### T4 — Research digest (cited)

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
digest = engine.research("your topic", pages=3, chars=4000)
for s in digest["sources"]:
    print(f"[{s['n']}] {s['title']} — {s['url']}")
```

### T5 — Sharded batch (OPTIONAL, rule R10)

```python
from MultiShard import MultiShard, shard_counts_of

mgr = MultiShard("afk_config.json")     # Url must be the ENGINE server
out = mgr.search_many(["q1", "q2", "q3", "q4"], limit=5, merge=True)
print("errors:", len(out["errors"]), "| shards:", shard_counts_of(out))
mgr.close()
```

### T6 — LLM answers from live search (OPTIONAL, R7/R8)

```python
from neelsearch import NeelSearchEngine
from KittenBridge import KittenBridge    # ONLY if the user wants an LLM

bridge = KittenBridge(engine=NeelSearchEngine(), llm="api")  # needs OPENAI_API_KEY
r = bridge.ask("your question", limit=5)
if r["rule_code"] == 1299 and r["answer"]:
    print(r["answer"])
    for c in r["citations"]:
        print(f"[{c['n']}] {c['title']} — {c['url']}")
else:
    print("honest failure:", r.get("error"))
```

### T7 — KittenBridge HTTP API (OPTIONAL, R7)

```bash
python3 KittenBridge.py --serve --port 8090 &
curl -s -X POST http://127.0.0.1:8090/bridge \
  -H 'Content-Type: application/json' \
  -d '{"query": "who is neel madanlal", "llm": "none"}'
```

### T8 — HTTP client (server already running)

```python
import json, urllib.parse, urllib.request

base = "http://127.0.0.1:8080"
q = urllib.parse.quote("your query")
with urllib.request.urlopen(f"{base}/api/search?q={q}&limit=5", timeout=60) as r:
    data = json.load(r)
assert data["rule_code"] == 1299, data
print(data["count"], "results")
```

### T9 — Validate your assumptions with schemas

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
schema = engine.schema("search-response")
print(schema["required"])   # ['query', 'count', 'results', 'providers']
# -> build your validators/tests from THIS, not from memory.
```

---

## 12. Troubleshooting — error → cause → fix

| What you see | Cause | Fix |
|---|---|---|
| `FileNotFoundError: neel-search binary not found` | binary not built/installed | `pip install NeelSearchEngine`, or `cargo build --release`, or set `NEEL_SEARCH_BIN=/path/to/neel-search` |
| `RuntimeError: ... rule_code 5020 ...` (or providers all `error`) | providers rate-limited/blocked you, or no internet | wait a bit (the breaker auto-pauses failing providers 30s), check connectivity, retry — the engine never fabricates, so an honest failure IS the correct behavior |
| `rule_code 4004` on `page()` | the target website is gone (DNS/refused) | tell the user: the server might be transferred or stopped; the URL may be dead |
| `rule_code 4000` / `4001` | your request was missing/empty | check the query/params — 4000 = missing, 4001 = empty |
| `could not bind 127.0.0.1:8080` | another instance is running | find it: `pgrep -af neel-search` → kill it; or stop it gracefully: `curl -X POST http://127.0.0.1:8080/shutdown`; or start yours elsewhere: `PORT=9090 neel-search` |
| MultiShard: every search 404s | config `Url` points at the wrong server (KittenBridge? `Llm.Url`?) | `Url` must be the ENGINE server (`neel-search`, default `http://127.0.0.1:8080`). 0.3.2+ names the wrong server at startup in red |
| `answer: null` with no error | no AI key set (search-only mode) — OR the LLM failed (then `rule_code 5002` + `error`) | set `GEMINI_API_KEY`/`OPENAI_API_KEY` for answers; `llm="none"` means "no LLM" by design |
| Colors missing in your terminal | piped output / `NO_COLOR` set / `TERM` dumb | expected for pipes; `NEEL_COLOR=always` forces |
| Android killed the server mid-use | background process reaping | disk cache makes restarts cheap (0.27s repeats); restart `neel-search` and continue |
| `pip install` got an old version | PyPI index lag (~1 min after release) | retry, or pin: `pip install NeelSearchEngine==0.4.0` |

---

## 13. Self-check BEFORE you (the AI) answer

1. Did I use `from neelsearch import NeelSearchEngine`? (R1)
2. Does my code check `rule_code == 1299` before trusting results? (R3)
3. Did I avoid inventing results or fields? (R5, §5 glossary)
4. Did I avoid adding LLM keys/cost the user didn't ask for? (R7)
5. Did I handle the `RuntimeError` honestly instead of swallowing it?
6. If I used MultiShard: is `Url` the engine server? (R10, §6.7)
7. Is my snippet copy-paste runnable as-is?

---

## 14. Going deeper

| File | What's in it |
|---|---|
| `rulecode.md` | the full rule-code system + design rules |
| `ARCHITECTURE.md` | how the code is built (layers, data flow, concepts) |
| `before.md` / `after.md` / `table.md` | what changed across versions (visual) |
| `TUTORIAL.md` / `SETUP.md` / `AFK.md` / `RULES.md` | tutorials, setup, AFK policy, full rules |
| `ACTIVITY.md` | the development log (every session, every fix) |
| `examples/full_demo.py` | runnable all-in-one demo (mock LLM, fake key, zero cost) |
| `examples/kitten_multishard_demo.py` | MultiShard + KittenBridge pipeline demo |

*NeelSearchEngine v0.4.0 — real results, honest failures, no fabrication.
That's the whole promise.*