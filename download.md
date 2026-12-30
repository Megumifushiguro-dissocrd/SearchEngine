# NeelSearchEngine — AI Integration Guide (`download.md`)

> **How to use this file:** download it and hand it to any AI assistant
> (ChatGPT, Claude, Gemini, a local LLM…), then ask for the code you need
> ("write me a script that searches X", "make a batch research tool", …).
> The AI understands NeelSearchEngine from this file alone and must generate
> working code that follows the contract in section 3. Humans: everything
> here also works as plain documentation.

---

## 1. What NeelSearchEngine is

- **Native Rust scraper search engine** — no API keys, no signup. Providers:
  DuckDuckGo Lite (primary) + Bing RSS + Wikipedia, queried **in parallel**,
  merged and deduplicated, with an honest per-provider status report
  (`ok` / `empty` / `error`). Results are **never fabricated**.
- **All hot paths are Rust** (search providers, HTTP agent with configurable
  timeouts/retries/backoff, page fetcher, thread pools, sharding,
  aggregation/ranking). Python is a **thin wrapper** that execs the native
  binary — speed-critical work never lives in Python loops.
- **MultiShard**: Discord-style search sharding (a batch of N queries divides
  round-robin across shards; `shard_counts` shows the divide; idle shards
  sleep and wake on demand).
- **AFK daemon**: idle → sleeps (engine pinned to the best CPU core),
  activity → wakes and restores. `Afk_time` = idle seconds before sleep.
- Installs via pip → console commands: `neel-search`, `neel-multishard`,
  `neel-afk`.

## 2. Install (pick one)

```bash
# glibc Linux (x86_64 / aarch64, glibc >= 2.34) — prebuilt wheel, no Rust:
pip install NeelSearchEngine

# Termux / Android — one-time Rust, then native build (~1-2 min):
pkg update && pkg install -y rust
pip install NeelSearchEngine

# Anywhere with Rust (source build):
#   git clone https://github.com/Megumifushiguro-dissocrd/SearchEngine
#   cd SearchEngine && pip install .        (or: cargo build --release)

# Verify:
neel-search --version
```

Python import (the canonical, **mandatory** line for generated code):

```python
from neelsearch import NeelSearchEngine
```

## 3. HARD CONTRACT for AI-generated code

These rules are compulsory. If you (the AI) generate code that uses
NeelSearchEngine, you MUST:

- **R1 — Mandatory import:** every generated snippet starts with
  `from neelsearch import NeelSearchEngine`. No snippet is complete
  without it.
- **R2 — Only real APIs:** use only the classes, methods, flags and JSON
  keys documented in section 4. Never invent methods, parameters, endpoints
  or fields.
- **R3 — Never fabricate:** no invented results, URLs, titles, counts or
  "example outputs" that pretend to be real. Upstream providers can be
  rate-limited or blocked at any time — the engine reports this honestly and
  generated code must handle it (check `providers` statuses; never assume a
  provider succeeded).
- **R4 — Speed lives in Rust:** if the user asks for "faster", "more
  complex", or "heavy lifting", extend/point at the Rust core (section 5),
  not Python loops. Python stays a thin shim.
- **R5 — Honest failures:** wrap calls in `try/except RuntimeError` — the
  wrapper raises with the CLI's real stderr on failure. Never swallow errors
  silently or print fake success.
- **R6 — Runnable shape:** generated scripts end with an
  `if __name__ == "__main__":` demo and print what they got (counts,
  providers, timings), so the user can verify with real output.

## 4. API reference (the ONLY allowed surface)

### 4.1 `NeelSearchEngine(binary=None, timeout=90)`

Locates the native binary (env `NEEL_SEARCH_BIN` → bundled package → repo
`target/` → PATH).

**`.search(query: str, deep: int = 0) -> dict`**
Returns: `query`, `count`, `results` (list of `{title, url, snippet, engine}`),
`providers` (`{name: {status: ok|empty|error, count, error?}}`), `answer`
(AI summary object or `null` — no AI key configured), `instant` (instant
answer or `null`). `deep=N` also fetches the top N pages into the AI context.

**`.page(url: str) -> dict`**
Returns `{url (final URL after redirects), title, text, truncated}` —
readable text of any page (scripts/styles stripped; body capped by
`MAX_PAGE_BYTES`, default 5 MiB).

**`.turbo(queries, threads=4, limit=5, top=20) -> dict`** — *super-fast*
Runs every query in parallel across a Rust thread pool, dedupes globally,
ranks URLs by cross-query hit count. Returns the `neel-turbo/v1` report:
`queries_requested/run/skipped_empty`, `threads`, `limit_per_query`,
`wall_seconds`, `throughput_qps`, `queries_ok/queries_empty/queries_error`,
`results_total`, `unique_results`, `latency_s {avg,min,p50,p95,max}`,
`providers {name: {ok,empty,error}}`, `ranked_top [{url,title,hits,engines,
queries,snippet}]`, `per_query [{query,count,elapsed_s,error,providers,
results}]`. Limits: ≤500 queries, threads clamped 1..=16, `limit=0` =
unlimited.

**Failures:** all three raise `RuntimeError` containing the honest CLI
stderr (never fake data).

### 4.2 Sharding & AFK (optional, advanced)

```python
from SearchEngine import SearchAfk      # config path or dict
afk = SearchAfk("afk_config.json")
out = afk.search_many(["q1", "q2", ...], limit=5, merge=True)
# out["shard_counts"] shows the Discord-style divide, e.g. {"alpha": 10, "beta": 10}
afk.shutdown()
```

Config keys (see `afk_config.json`): `Url`, `Sharding` (count or
`"unlimited"`), `MultiShard_capacity` (default 10), `Multi1_name`/`Multi2_name`
(named shards), `Afk_time` (idle seconds → sleep; governs shard sleep when
`MultiShard_sleep_after` is unset), `Ram_limit_percent` (default 95 → exit 137).

### 4.3 CLI

```bash
neel-search search "query" [--deep N]     # JSON results (+AI answer if key set)
neel-search page <url>                    # JSON full readable text
neel-search turbo "q1" "q2" ...           # super-fast parallel batch + ranking
neel-search turbo --file queries.txt      # one query per line
cat queries.txt | neel-search turbo --stdin
neel-search turbo ... --threads N --limit N --top N   # 4 / 5 / 20 defaults
neel-search                               # server: UI + JSON API on 127.0.0.1:8080 (PORT env)
neel-multishard --config C [--status | -q Q -q Q --merge --limit N]
neel-afk --config C [--status | --init-config P | --force | --once | --benchmark[-live]]
```

### 4.4 HTTP API (server mode, binds 127.0.0.1 only)

| Endpoint | Returns |
|---|---|
| `GET /api/search?q=...[&limit=N&deep=N]` | JSON search report |
| `GET /page?url=...` | JSON page content (400 invalid URL, 502 upstream) |
| `GET /suggest?q=...` | autocomplete suggestions |
| `GET /health` · `GET /stats` | liveness / counters |
| `GET /download.md` | **this guide** |
| `GET /search?q=...` | HTML UI |

## 5. Rust core map (for "make it faster / more complex" requests)

| File | What lives there |
|---|---|
| `src/search.rs` | providers (DDG Lite, Bing RSS, Wikipedia), HTTP agent (timeouts, retries, exponential backoff, redirect limit), page fetcher, dedupe keys |
| `src/turbo.rs` | **turbo**: bounded thread pool, cross-query aggregation, hit ranking, latency/throughput stats |
| `src/multishard.rs` | shard workers, idle sleep/wake, named shards, RAM guard |
| `src/lib.rs` | in-memory cache, `ask`/`ask_deep`/`page` bindings |
| `src/main.rs` | CLI + HTTP server |
| `neelsearch.py` / `MultiShard.py` / `SearchEngine.py` | thin Python shims (subprocess → native binary) |

Rule R4 in practice: a new speed feature = a new Rust module/function with
unit tests, exposed via CLI flag or a thin wrapper method. Do NOT implement
parallel search loops in Python.

## 6. Generation templates (adapt — never invent beyond these)

### T1 — Simple search (minimum compliant snippet)

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
data = engine.search("rust programming language")
print("count:", data["count"], "| providers:", data["providers"])
for r in data["results"]:
    print("-", r["title"], "|", r["url"], "|", r["engine"])
```

### T2 — Page reader / summarizer input

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
page = engine.page("https://example.com")
print(page["title"])
print(page["text"][:500])   # feed page["text"] to your LLM of choice
```

### T3 — Super-fast batch research (turbo, Rust core)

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

### T4 — Sharded batch (MultiShard divide, honest per-shard counts)

```python
from SearchEngine import SearchAfk

afk = SearchAfk("afk_config.json")   # Sharding: 2, named alpha/beta
out = afk.search_many(["who is neel madanlal"] * 20, limit=2, merge=True)
print("search_count:", out["search_count"], "| shard_counts:", out["shard_counts"])
print("errors:", out["errors"])
afk.shutdown()
```

### T5 — HTTP client (when a server is already running)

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

## 7. Self-check BEFORE answering (AI must verify its own output)

- [ ] Snippet contains `from neelsearch import NeelSearchEngine` (R1)
- [ ] Only APIs/flags/keys from section 4 are used (R2)
- [ ] No fabricated results or fake "example outputs" (R3)
- [ ] Performance work points at the Rust core, section 5 (R4)
- [ ] `try/except RuntimeError` around engine calls (R5)
- [ ] `if __name__ == "__main__":` demo prints real verifiable output (R6)

*NeelSearchEngine — MIT licensed. Report upstream provider errors honestly;
the engine never invents results, and neither should your code.*