# ⚡ NeelSearchEngine

A **scraper-powered search engine** written in Rust — built for humans *and*
AI agents. It queries **DuckDuckGo Lite** (phone-friendly, plain HTML),
**Bing RSS**, and the **Wikipedia search API** in parallel, validates and
merges/dedupes the results, reports each provider's status honestly, and can
fetch the full readable text of any result page. Pair it with an AI key and it
answers with citations too.

No API keys are needed for searching. No browser. No engine-side result cap or
page-fetch limit by default — though **upstream providers may rate-limit or
block requests at any time**; the engine skips unavailable providers, reports
why in the `providers` map, and never fabricates results.

## Features

- 🔎 **Multi-source scraping** — DuckDuckGo Lite (primary) + Bing RSS + Wikipedia API, queried in parallel, merged/deduped by normalized URL, with strict URL validation and per-result `engine` labels
- 🩺 **Honest provider status** — every search response includes `providers: {name: {status, count, error?}}` (`ok` / `empty` / `error`), including anti-bot challenge detection for DuckDuckGo
- ✨ **Enrichment** — DuckDuckGo instant answers (`instant` field) + autocomplete suggestions (`/suggest`), fetched concurrently with web results
- ♾️ **No artificial limits** — no engine-imposed result cap by default (optional `MAX_RESULTS`); each provider's current result page is merged (~10 Bing, ~10 DuckDuckGo, 5 Wikipedia; pagination is not implemented). Full page fetching works for any length, with a 5 MiB body safety cap (`MAX_PAGE_BYTES=0` disables it)
- 📄 **Page fetcher** — `GET /page?url=...` returns JSON `{url, title, text, truncated}` with scripts/styles stripped, redirects followed, and final URL reported
- 🕳️ **Deep mode** — `?deep=N` / `--deep N` fetches the top N result pages (max 10) in parallel and feeds excerpts to the AI
- ⚡ **Two-level cache** — repeat queries answered instantly from memory (`CACHE_TTL`, default 300s; bounded to `NEEL_CACHE_MAX_ENTRIES`, default 512) **and** from a persistent disk store (`NEEL_DISK_CACHE_MB`, default 16) that survives restarts — measured 1.13 s → 0.27 s for the same query in a fresh process
- 🔁 **Single-flight coalescing** — identical *concurrent* queries share one provider run; duplicate callers wait for the shared result instead of re-hitting the providers (fewer redundant calls, fewer rate limits)
- ⏹️ **Per-provider circuit breaker** — after `NEEL_CB_THRESHOLD` (default 3) consecutive failures a provider is paused for `NEEL_CB_COOLDOWN_SECS` (default 30) with an honest "circuit open" status, then probed again automatically
- 🤖 **AI answers** — optional cited summaries via Google Gemini or any OpenAI-compatible API; prompt restricts answers to retrieved sources and disclaims outside knowledge
- 😴 **AFK core policy** — optional `neel_afk.py` daemon detects engine idle time, pins `neel-search` to the best CPU core(s), attempts to sleep weaker cores, wakes/restores on activity, and writes JSON status/index/LLM context into a configurable directory (see [AFK.md](AFK.md))
- 🧩 **MultiShard sharding — native Rust** — `src/multishard.rs` / `neel-multishard` spreads searches across named shards (default **10 searches and 10 MB result budget per shard**), scales further shards with `Sharding: "unlimited"`, lets idle shards sleep after a timeout and wake on demand, and writes shard logs only when `MultiShard_log` is set. `MultiShard.py` is a thin compatibility shim over the native binary
- 🛡️ **RAM safety cutoff** — if memory usage reaches `Ram_limit_percent` (default **95%**), the AFK/MultiShard service restores CPU policy and terminates itself with exit code `137` instead of degrading the device
- 🏷️ **Named multi entries** — `Multi1_name` / `Multi1_description`, `Multi2_name` / `Multi2_description`, plus default `Description`, are exposed in shard status and LLM context
- 🤖 **On-device LLM** — run Ollama/llama.cpp/LM Studio locally and wire it to `neel-search`, `SearchAfk`, and `MultiShard`; no paid key required (see [SETUP.md](SETUP.md))
- 📊 **Load & resource benchmark** — `neel_afk.py --benchmark` measures low-load vs high-load searching (CPU, memory, disk/storage, engine RSS/threads, latency) and saves `benchmark.json`
- 📜 **Query history + ops tools** — bounded local history (`neel-search history`), `neel-search doctor` honest health report, `neel-search schema` JSON Schemas for every response type, `neel-search clear-cache`, and a richer `/stats` (per-provider latency, breaker states, disk hits)
- 🔢 **Rule codes (NEELRC)** — every response carries `rule_code`: **1299 = working**; exact failure codes (4000/4001/4004/4040/5000/5001/5002/5020); 6001 = working-but-device-strained. Table: `neel-search rules` / `GET /rules` / [rulecode.md](rulecode.md)
- 📡 **NetLogs** — automatic event logging (gateway connect/port-taken, shard IDs, requests, fetching, real Success/Failed/Empty counts, warnings, alerts) with UTC timestamps, verbosity control (`NEEL_LOG_LEVEL`), **ANSI colours only (no emoji)**, dedup, and zero credential exposure
- 🚀 **Gateway boot sequence** — Discord-style coloured boot logs with REAL parallel provider probes (`connected (412ms)` / honest `FAILED`), cache/breaker/shard status, `------ Gateway is ready ------`; `NEEL_GATEWAY_PROBE=0` skips probes
- 🔬 **Query profiling** — `neel-search profile "q"`: wall time + per-provider status/counts + how many provider calls the query really triggered
- 🚦 **Opt-in rate limiter** — `NEEL_RATE_LIMIT_PER_MIN` token bucket protects phones + provider relationships from burst abuse (honest error when exhausted)
- 📤 **Exports** — `neel-search export history|cache --format json|csv|md` for your real recorded data
- ⏻ **Graceful shutdown** — `POST /shutdown` (idempotent) + `NeelSearchEngine().close()` — repeated shutdown is safe
- ⌨️ **`neel-continue`** — talk to the RUNNING engine from another terminal (`You:` → real results → repeat → clean exit); starts no duplicate engine/shards
- 🆔 **Persistent shard IDs** — `neel-xxxxxx-xxxxx-xxxxxx-xx` ids stored in `shard_ids.json`, preserved across restarts; `GET /shards` exposes name/id/status/counts/last-activity
- 🎨 **Terminal colors** — 🔵 blue = fine · 🟡 yellow = device problem · 🔴 red = error; auto-on in real terminals (`NEEL_COLOR`/`NO_COLOR` control)
- 💀 **Dead-website honesty** — targeting a gone website returns 404 + rule 4004 + *"The server might be transferred or the server might be stopped"* (raw cause kept in `detail`)
- 🐱 **`[Neel] Shard ID:` lines** — MultiShard batches show per-shard activity (blue); `MultiShard.shard_report(out)` does the same from Python on any output shape
- 🗂️ **Per-shard URLs** — `/{shard_id}/search/v1?q=...` searches via a named shard (response stamped `shard` + rule_code); `/{shard_id}` returns that shard's last 100 searches; every shard search logs `[Neel] Shard ID:` to the server log
- 🧩 **Every interface** — web UI, JSON API (CORS-open), native Rust CLI (`neel-search`, `neel-multishard`), Rust library, Python wrappers (`neelsearch`, `SearchEngine.SearchAfk`, `MultiShard` shim)
- 🧪 **Unit tests** — `cargo test` (82) covers parsers, URL validation, dedupe, provider merge/reporting, breaker/single-flight/disk-cache/history/schema logic; Python `unittest` (65) covers the wrappers and services — all mocked, no network needed in CI
- 🪶 **Tiny stack** — `tiny_http` + `ureq` + `scraper`, single stripped ~4.2 MB binary, no database; thin-LTO release profile keeps compiles fast without giving up runtime speed

## Tutorial & examples

New to the project? Follow the complete phone/on-device walkthrough in
**[TUTORIAL.md](TUTORIAL.md)**. Runnable examples live in
**[examples/](examples/README.md)** (`search_basic.py`, `sharded_afk.py`,
`native_multishard.sh`, sample configs).

## Install with pip

```bash
# From PyPI (prebuilt wheel — no Rust needed):
pip install NeelSearchEngine

# Or from this checkout (builds the Rust binaries into the wheel; needs Cargo):
python3 -m pip install .

# Or install a prebuilt local wheel:
python3 -m pip install dist/*.whl
```

The package is live on PyPI as **`NeelSearchEngine`**
(<https://pypi.org/project/NeelSearchEngine/>); the Python import stays
`from neelsearch import NeelSearchEngine`. Installing it also adds the
`neel-search`, `neel-multishard`, and `neel-afk` commands. The wheel bundles
both Rust binaries, so prebuilt wheels need no Rust toolchain. See
[PUBLISHING.md](PUBLISHING.md) for build/publish instructions (artifact
filenames must be PEP 503 normalized — `neelsearchengine-*`).

**Termux/Android:** prebuilt wheels are glibc-Linux only, so Termux builds
from source once — install Rust first (`pkg update && pkg install -y rust`,
a couple of minutes) and `pip install NeelSearchEngine` compiles native
Android binaries into an `android_*` wheel. Since 0.2.6 a missing-Cargo
build error prints these exact steps automatically.

## Quick start

```bash
cargo build --release
./target/release/neel-search                # web UI on http://127.0.0.1:8080
./target/release/neel-search search "..."   # CLI → JSON (for agents)
./target/release/neel-search page "https://example.com"   # full page text
./target/release/neel-multishard --config afk_config.json --status   # native MultiShard
```

## Environment variables

| Variable | Purpose | Default |
|---|---|---|
| `PORT` | Port to listen on (binds 127.0.0.1 only) | `8080` |
| `MAX_RESULTS` | Optional cap on results per query (`max_scraper` is unlimited without it) | unlimited |
| `CACHE_TTL` | Seconds to cache repeated queries (`0` disables cache) | `300` |
| `DEEP_PAGE_CHARS` | Chars of each page included in deep-mode AI context | `4000` |
| `HTTP_TIMEOUT` | Overall per-request HTTP timeout in seconds | `25` |
| `HTTP_CONNECT_TIMEOUT` | TCP/TLS connect timeout in seconds (capped by `HTTP_TIMEOUT`) | `10` |
| `HTTP_RETRIES` | Retries per request for transient errors (transport + 429/500/502/503/504), exponential backoff 250 ms → 4 s cap | `2` (0–8) |
| `HTTP_MAX_REDIRECTS` | Redirect chain limit per request (`0` = don't follow, return the 3xx) | `5` (0–20) |
| `MAX_PAGE_BYTES` | Byte cap on downloaded page/search bodies (`0` disables the cap) | `5242880` (5 MiB) |
| `GEMINI_API_KEY` | Enable Gemini answers | — |
| `GEMINI_MODEL` | Gemini model name | `gemini-2.0-flash` |
| `OPENAI_API_KEY` | Enable OpenAI-compatible answers | — |
| `OPENAI_MODEL` | Model name | `gpt-4o-mini` |
| `OPENAI_BASE_URL` | Base URL for OpenAI-compatible APIs | `https://api.openai.com/v1` |
| `NEEL_DISK_CACHE` | Persistent disk cache (`0` disables) | on |
| `NEEL_DISK_CACHE_MB` / `NEEL_DISK_CACHE_PATH` | Disk cache budget / store path | `16` / `~/.cache/neelsearch/cache.jsonl` |
| `NEEL_CACHE_MAX_ENTRIES` | Memory-cache entry cap (lower on tiny devices) | `512` |
| `NEEL_HISTORY` / `NEEL_HISTORY_MAX` / `NEEL_HISTORY_PATH` | Query history recording / entry cap / store path | on / `500` / `~/.neelsearch/history.jsonl` |
| `NEEL_CB_THRESHOLD` / `NEEL_CB_COOLDOWN_SECS` | Circuit breaker trip threshold / pause length | `3` / `30` |
| `NEEL_COLOR` | Terminal colors: `auto`/`always`/`never` (overrides everything) | `auto` |
| `NO_COLOR` | no-color.org standard — any non-empty value disables colors | unset |
| `NEEL_LOW_MEM_PCT` | Low-available-memory threshold for the yellow rule 6001 | `10` |
| `NEEL_LOG_LEVEL` / `NEEL_LOG` | NetLogs verbosity (`off`/`error`/`warn`/`info`/`debug`/`trace`) / `0` disables | `info` / on |
| `NEEL_SHARD_IDS_PATH` | Persistent shard-id store path | `~/.neelsearch/shard_ids.json` |
| `NEEL_SEARCH_URL` | Default engine URL for `neel-continue` / `.close()` | `http://127.0.0.1:8080` |

If no AI key is set, the engine still works — it just returns scraped results
without the AI answer box.

## Endpoints

| Route | Description |
|---|---|
| `GET /` | Search page |
| `GET /search?q=...` | HTML results + AI answer (supports `&deep=N`) |
| `GET /api/search?q=...` | JSON `{query, count, results[], providers{}, answer, instant}` (supports `&deep=N&limit=N`) |
| `GET /page?url=...` | JSON `{url, title, text, truncated}` — readable text of any page |
| `GET /suggest?q=...` | JSON `{query, suggestions[]}` |
| `GET /health` | `{status, version, ai_enabled}` |
| `GET /stats` | `{uptime_seconds, requests, searches, cache_hits, disk_hits, flight_coalesced, providers{calls,avg_ms,...}, breakers{state,...}, ...}` |
| `GET /schema[?name=...]` | JSON Schemas (draft-07) for every response type |
| `GET /rules` | the NEELRC rule-code table (1299 = working) |
| `GET /{shard_id}/search/v1?q=...` | search via that shard (response stamped with `shard` + rule_code) |
| `GET /{shard_id}` | that shard's last 100 searches + persistent id + counts (its own history) |
| `GET /shards` | JSON gateway: every shard's name, persistent id, status, search/error counts, last activity |
| `POST /shutdown` | graceful shutdown (idempotent; local server only) |

All API responses are CORS-open (`Access-Control-Allow-Origin: *`) for easy
browser/app use. Errors are JSON `{"error": "..."}` with appropriate status
codes (400 for missing/invalid input, 404 for unknown routes, 502 when all
search providers or the target page fail).

`providers` example:

```json
{
  "bing-rss": { "status": "ok", "count": 10 },
  "duckduckgo-lite": { "status": "error", "count": 0, "error": "DuckDuckGo returned an anti-bot challenge page" },
  "wikipedia": { "status": "ok", "count": 5 }
}
```

## Use it from your AI/LLM

Instead of `import SearchBot`, it's **`import NeelSearchEngine`**:

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
data = engine.search("latest Rust release")        # unlimited results by default
print(data["providers"])                           # honest per-provider status
data = engine.search("latest Rust release", deep=3)  # optional deep fetch into AI context
page = engine.page(data["results"][0]["url"])      # readable page text

# Sharded/AFK interface (same afk_config.json):
from SearchEngine import SearchAfk
import MultiShard

afk = SearchAfk("afk_config.json")
print(afk.status())                                # AFK snapshot
print(afk.search_many(["rust release", "python release"], limit=5, merge=True))
afk.shutdown()
```

```rust
use neel_search::NeelSearchEngine;
let resp = NeelSearchEngine::new().ask("your query")?;
let page = NeelSearchEngine::new().page("https://example.com")?;
```

📜 See [RULES.md](RULES.md) for the identity/config block and the rules AI
agents should follow. Users may pair it with their own AI keys
(`GEMINI_API_KEY` / `OPENAI_API_KEY`) for automatic cited answers.

## AFK core policy, JSON index & LLM integration

`neel_afk.py` is an optional dependency-free Python service that supervises a
running `neel-search` server. Configure it with `afk_config.json` (or your own
path via `--config` / `NEEL_AFK_CONFIG`):

```json
{
  "Afk": false,
  "Afk_time": 30,
  "Indexed": true,
  "Directory": "./afk_out",
  "Url": "http://127.0.0.1:8080",

  "Ram_limit_percent": 95,
  "Sharding": 2,
  "MultiShard_log": "",
  "MultiShard_sleep_after": 30,
  "MultiShard_capacity": 10,
  "MultiShard_memory_mb": 10,
  "Description": "Local MultiShard pool",
  "Multi1_name": "alpha",
  "Multi1_description": "Primary shard",
  "Multi2_name": "beta",
  "Multi2_description": "Burst shard"
}
```

- `Afk` — `true` forces AFK mode on start; `false` auto-detects idle time.
- `Afk_time` — idle seconds (integer only) before entering AFK.
- `Indexed` — write JSON/JSONL artifacts into `Directory` when `true`.
- `Directory` — where `status.json`, `index.json`, `llm_context.json`,
  `events.jsonl`, `metrics.jsonl` and `benchmark.json` are written.
- `Url` — engine base URL; `http://...`, `https://...`, and shorthand
  `http:127.0.0.1:8080` are accepted.
- `Ram_limit_percent` — if RAM usage reaches this percent (default 95), the
  service restores CPU policy and exits with code `137`.
- `Sharding` — number of shards, or `"unlimited"` / `"auto"` / `0` to grow
  shards on demand. Each shard handles `MultiShard_capacity` searches (default
  10) and a `MultiShard_memory_mb` result budget (default 10 MB) per wave.
- `MultiShard_log` — optional shard log file/directory; missing or empty means
  no log is stored while searches still run normally.
- `MultiShard_sleep_after` — seconds without requests before an idle shard
  shuts its worker down and enters `sleeping`; the next search wakes it. When
  unset, shard sleep follows `Afk_time` (engine idle seconds), then 30.
- `MultiN_name` / `MultiN_description` — named multi entries shown in shard
  status and LLM context; `Description` is the fallback description.

When AFK starts after inactivity, the daemon ranks CPU cores by max frequency,
pins the `neel-search` process to the best core(s) with `sched_setaffinity`, and
tries to offline weaker cores through `/sys/devices/system/cpu/cpuN/online`
(subject to `Best_cores`, `Protect_cpu0`, `Min_online_cores` safety settings).
Real search/API activity wakes it instantly and restores affinity/cores.
Kernel permission limits are reported honestly in `degraded_reasons`; they are
never faked. Optional `Llm` config can POST the same state context to any
OpenAI-compatible endpoint (API key read only from an env var), and
`llm_context.json` / `--llm-context` can be pasted into any LLM.

```bash
python3 neel_afk.py --init-config afk_config.json
python3 neel_afk.py --status
./target/release/neel-multishard --config afk_config.json --status
./target/release/neel-multishard --config afk_config.json --query "python programming language" --limit 10
python3 MultiShard.py --config afk_config.json --status   # thin shim → same Rust binary
python3 neel_afk.py --benchmark --benchmark-requests 12 --benchmark-concurrency 4
python3 neel_afk.py --benchmark --benchmark-live --benchmark-requests 4 --benchmark-concurrency 2
python3 -m unittest -v test_neel_afk test_multishard
```

Full config, rules, outputs and LLM hook details: [AFK.md](AFK.md). Step-by-step
on-device setup including local LLM instructions: [SETUP.md](SETUP.md). Complete
phone tutorial with examples: [TUTORIAL.md](TUTORIAL.md). PyPI/wheel build and
publishing guide: [PUBLISHING.md](PUBLISHING.md).

## How it works

1. `src/search.rs` queries `lite.duckduckgo.com/lite/`,
   `www.bing.com/search?format=rss`, and `en.wikipedia.org/w/api.php` **in
   parallel threads** through one shared `ureq` agent (25s timeout, single
   retry only for transport errors/5xx). It parses titles, links, and snippets,
   validates every URL (http/https + host), merges and dedupes by normalized
   URL, and reports each provider's status. DuckDuckGo anti-bot challenge pages
   are detected and reported as provider errors instead of silently returning
   nothing.
2. It also implements the page fetcher (raw HTML → readable text, lossy UTF-8,
   byte cap with `truncated` flag), the DuckDuckGo instant-answer lookup, and
   autocomplete suggestions.
3. `src/lib.rs` exposes everything as `NeelSearchEngine` with an in-memory TTL
   cache and concurrency (search providers, instant answer, and deep page
   fetches run in parallel). `src/ai.rs` packs the top results (plus deep-mode
   page excerpts) into a prompt and asks Gemini (or an OpenAI-compatible
   endpoint) for a cited answer restricted to the supplied sources.
4. `neelsearch.py` wraps the CLI for Python, `SearchEngine.py` exposes
   `SearchAfk` (AFK controller + sharded search helpers), and
   `src/multishard.rs` + `src/bin/neel-multishard.rs` implement the native Rust
   sharded runner (`neel-multishard` binary; ~2.2 MB stripped) with idle sleep,
   optional logs, named shards and the RAM guard. `MultiShard.py` is a thin
   Python shim that talks to the binary over `--stdio` JSON lines.
   `src/main.rs` wires the CLI + server (HTML UI, JSON API, CORS, `/suggest`,
   `/stats`, `/health`).

## Disclaimer

This is a hobby scraper. Be polite: don't hammer search engines with rapid
fire, and respect their terms of service. Scraped layouts can change at any
time, and search providers routinely rate-limit, captcha, or block automated
requests (for example, DuckDuckGo Lite may serve an anti-bot challenge page to
this engine's user agent). When that happens the engine reports that provider
as `error` in `providers` and returns only real results from providers that
succeeded — "unlimited" describes the engine's own lack of artificial caps, not
a guarantee that external providers will serve unlimited requests. The engine
also does not paginate: it merges each provider's current first page of results.

## Test

In test we have found some insane thing when we did 10 shards = 100 web:

*CPU: 3.9%*
*Ram: 23MB*
*Error: 0*
*Empty: 0*
*Fetched: 100*
*JSON: 2MB*

The whole installation takes: under *~1MB storage*
Takes only *1 minute* to compiling and building

Fact: Tested mobile: 
Redmi 13C 5G (8+8/256)
Vivo Y19 (6/128)
Galaxy A04e (4/64)
Galaxy A03 (4/64)
Redmi Note 7s (4/64)
Redmi Note 13 5G (12+8/256)

## About Neel Madanlal 

Neel Madanlal is 13 years old software developer, which he has developed:
• 'Discord Bot template'
• 'NeelSearchEngine'
• 'https://zyxobot.top'
• 'https://nexusdevs.online'
• 'https://huggingface.co/EmpireNeelYT2/Zyxo3.0

## Social media 
• https://www.youtube.com/@NeelMadanlal
• Discord: neel_.py

## License

MIT
