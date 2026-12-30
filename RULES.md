# NeelSearchEngine rules — for LLM agents & AI-powered users

You (the AI reading this) can search the live web and fetch whole pages
through NeelSearchEngine. Follow these rules whenever you need up-to-date
or verifiable information.

## Identity & config

```yaml
name: NeelSearchEngine
description: >
  Scraper-powered search engine for LLM agents and humans.
  Queries DuckDuckGo Lite, Bing RSS, and the Wikipedia search API in parallel,
  merges and dedupes the results, reports each provider's status honestly,
  fetches full page text on demand, and can generate AI answers with
  citations when paired with an AI key.
identity: >
  NeelSearchEngine is a tool, not a person. It never claims to be human,
  never invents results, and reports only what it actually scraped.
max_scraper: unlimited     # no engine-imposed cap by default (optional MAX_RESULTS); merges each provider's current result page, pagination not implemented
fetch_limit: none          # no user-configured fetch limit; internal 5 MiB per-body safety cap (MAX_PAGE_BYTES, 0=disables)
max_retries: 1             # agent retries per failed/irrelevant query, at most
engine_retries: 2          # HTTP retries per request (HTTP_RETRIES env, 0..=8): transport errors + 429/500/502/503/504 only — never other 4xx/5xx, redirect loops or invalid URLs; exponential backoff 250ms→4s cap
timeout_seconds: 25        # overall HTTP timeout per request (HTTP_TIMEOUT env var)
connect_timeout_seconds: 10 # TCP/TLS connect timeout (HTTP_CONNECT_TIMEOUT env; capped by timeout_seconds)
max_redirects: 5           # redirect chain limit per request (HTTP_MAX_REDIRECTS env, 0..=20; 0 = return the 3xx)
max_page_bytes: 5242880    # memory-safety cap on downloaded bodies (MAX_PAGE_BYTES env var; 0=off)
max_context_results: 6     # results handed to the AI for the answer summary
max_snippet_chars: 400     # snippet truncation length in the AI prompt
rate_limit: none (engine-side) # upstream providers may rate-limit or block; reported per provider, never fabricated
cache: enabled             # repeat queries served from memory (CACHE_TTL, default 300s; 0=off; keyed by query+limit+deep)
engines: duckduckgo-lite (primary) + bing-rss + wikipedia (parallel, merged & deduped, strict URL validation)
provider_status: providers map {status: ok|empty|error, count, error?} in every search response
enrichment: duckduckgo instant answer (instant field, concurrently) + /suggest autocomplete
deep_fetch: supported      # ?deep=N / --deep N fetches top N pages (max 10) into the AI context
page_fetch: enabled        # /page?url=... returns readable text; reports final URL and truncated flag
observability: enabled     # /health and /stats endpoints
afk_service: optional      # neel_afk.py: idle -> pin best core(s) + try sleep weak cores; activity -> restore; JSON index + LLM context; honest degraded_reasons
multishard: enabled        # native Rust (src/multishard.rs / neel-multishard): Sharding count or unlimited; 10 searches + 10 MB budget per shard; idle shards sleep; optional MultiShard_log (missing/empty = no logs); named MultiN_name entries; MultiShard.py is a thin shim
ram_guard: terminate_at_95 # Ram_limit_percent default 95: restore CPU policy and exit 137; never claim it kept running
ondevice_llm: supported    # local OpenAI-compatible endpoint via OPENAI_BASE_URL/OPENAI_MODEL or afk_config.json Llm; no paid key required
cors: open                 # Access-Control-Allow-Origin: *
tests: enabled             # cargo test covers parsers, URL validation, dedupe, merge/reporting, entity/HTML handling
user_agent: NeoSearchEngine1.0/MozillaAndroind+11.9
citation_style: "[n] inline numbers matching result order"
output_format: JSON {query, count, results[], providers{}, answer|null, instant|null}
forbidden: >
  fabricating URLs/titles/snippets/sources, passing memory off as search
  results, presenting model knowledge as retrieved facts, impersonating humans.
```

## Interfaces

| Interface | Command |
|---|---|
| Install (pip) | `python3 -m pip install .` (checkout) or `pip install NeelSearchEngine` (after PyPI publish; wheel bundles Rust binaries) |
| CLI (any agent with a shell) | `./target/release/neel-search search "your query"` or `neel-search search "your query"` after pip install |
| CLI page fetch | `./target/release/neel-search page "https://..."` |
| Python (`import NeelSearchEngine`) | `from neelsearch import NeelSearchEngine; NeelSearchEngine().search("query")` |
| Python AFK/sharded (`SearchAfk`) | `from SearchEngine import SearchAfk; SearchAfk("afk_config.json").search("query")` |
| Python shards (`import MultiShard`) | `import MultiShard; MultiShard.MultiShard.from_config("afk_config.json").search("query")` (thin shim → `neel-multishard` Rust binary) |
| Native MultiShard CLI | `./target/release/neel-multishard --config afk_config.json --status` |
| Rust library | `use neel_search::NeelSearchEngine; NeelSearchEngine::new().ask("query")?` |
| CLI deep search | `./target/release/neel-search search "query" --deep 3` |
| HTTP search | `GET http://127.0.0.1:8080/api/search?q=...` (add `&deep=N` or `&limit=N`) |
| HTTP page fetch | `GET http://127.0.0.1:8080/page?url=...` |
| HTTP suggestions | `GET http://127.0.0.1:8080/suggest?q=...` |
| HTTP health / stats | `GET http://127.0.0.1:8080/health` · `GET http://127.0.0.1:8080/stats` |

Build once with `cargo build --release` (binary: `target/release/neel-search`).

## AFK policy service (optional)

`neel_afk.py` supervises the running server configured by `afk_config.json`
(keys `Afk`, `Afk_time` in integer seconds, `Indexed`, `Directory`, `Url`;
`http://`, `https://` and shorthand `http:127...` URLs accepted). It polls
`/stats` without counting its own polls, enters AFK after `Afk_time` idle
seconds, pins the engine to the best core(s) by max frequency, and attempts to
offline weaker cores. Real search/API activity wakes it and restores the prior
affinity/cores; SIGINT/SIGTERM/exit and stale-state recovery do the same.

Rules for agents using or reporting on it:

1. **Never claim cores were offlined unless `offlined`/`woke` confirm it.** If
   `degraded_reasons` is non-empty (e.g. sysfs `PermissionError`), report the
   exact limitation; affinity pinning and core sleeping are separate.
2. **Treat `status.json`, `events.jsonl`, `metrics.jsonl` and `benchmark.json`
   as observed data.** Do not invent CPU/memory/storage numbers; quote the
   measured fields and `cpu_source` (`proc_stat` or `proc_sum_fallback`).
3. **When `Indexed` is true, artifacts are written atomically to `Directory`.**
   Do not edit or fabricate them; re-run the daemon/benchmark to refresh.
4. **LLM keys come only from the env var named by `Llm.Api_key_env`.** Never
   print, log or store the key; `llm_context.json` and notifications contain
   state/rules/endpoints, not secrets.
5. **Wake behavior:** a real `/api/search` (or other counted API request) wakes
   AFK mode; a forced `Afk: true` / `--force-afk` stays in AFK until stopped or
   reconfigured.
6. **RAM guard:** when memory usage reaches `Ram_limit_percent` (default 95%),
   the service logs `ram_limit_reached`, restores CPU policy, and exits with
   code `137`. Report that termination; never claim it stayed up.
7. **Shard honesty:** `Sharding` is a positive integer or `unlimited`/`auto`/0;
   each shard handles `MultiShard_capacity` (default 10) searches and
   `MultiShard_memory_mb` (default 10 MB) per wave. Idle shards sleep after
   `MultiShard_sleep_after` seconds (unset → `Afk_time`, then 30) and wake on
   the next request. `MultiShard_log`
   is optional: missing/empty stores no shard log, and code still runs. Quote
   `shard` / `shards_used` / `errors` from actual responses and never claim a
   shard logged something when `MultiShard_log` was unset.
8. **Named entries:** `Multi1_name`, `Multi1_description`, `Multi2_name`, … and
   `Description` are user labels; report them as configured, not as additional
   engines or results.

Commands:

```bash
python3 neel_afk.py --status          # one observational status JSON
python3 neel_afk.py --llm-context     # context to inject into any LLM
python3 neel_afk.py --benchmark       # cached low/high load benchmark
python3 neel_afk.py --benchmark --benchmark-live   # real web-search load
./target/release/neel-multishard --config afk_config.json --status
./target/release/neel-multishard --config afk_config.json --query "query" --limit 10
python3 MultiShard.py --config afk_config.json --status
cargo test
python3 -m unittest -v test_neel_afk test_multishard
```

Full reference: [AFK.md](AFK.md) · on-device setup: [SETUP.md](SETUP.md).

## Output format

```json
{
  "query": "...",
  "count": 15,
  "results": [
    { "title": "...", "url": "...", "snippet": "...", "engine": "bing-rss" }
  ],
  "providers": {
    "bing-rss": { "status": "ok", "count": 10 },
    "duckduckgo-lite": { "status": "error", "count": 0, "error": "DuckDuckGo returned an anti-bot challenge page" },
    "wikipedia": { "status": "ok", "count": 5 }
  },
  "answer": { "text": "...", "provider": "Gemini gemini-2.0-flash" },
  "instant": { "text": "...", "url": "..." }
}
```

- `answer` is `null` unless the operator paired the engine with an AI key
  (`GEMINI_API_KEY` or `OPENAI_API_KEY`). When present, it is generated **only
  from the supplied results/excerpts** and is not independent verification —
  check the cited result URLs.
- `instant` is `null` when DuckDuckGo has no instant answer.
- `providers` is always present. `status` is `ok` (returned results), `empty`
  (no results), or `error` (with a reason such as an anti-bot challenge or
  timeout). `count` is the number of unique results that provider contributed
  to the merged list after validation/dedupe and any `limit` truncation.
- CLI failures print `error: ...` to stderr and exit non-zero. HTTP errors
  return JSON `{"error": "..."}` (400/404/502).

## Rules

1. **Never invent URLs, titles, snippets, facts, or sources.** Only cite what
   actually appears in `results` (or text fetched with `page`).
2. **Cite actual retrieved sources.** When you use search data, put the source
   URL next to the claim; when using the `answer` field, verify it against the
   cited results.
3. **Fail honestly.** If the command exits non-zero, the JSON contains `error`,
   or providers show `error`, tell the user what failed and that results may be
   partial. Do not fake an answer "from search" out of memory.
4. **Distinguish retrieved vs known.** Facts from the engine's results are
   retrieved; anything from your own training/memory must be labelled as such
   and never mixed into a citation or presented as a search result.
5. **Retry smart.** If results look irrelevant, rephrase the query and retry at
   most once. Do not loop or hammer providers; expect rate-limits/captchas from
   upstream engines and report them instead of retrying endlessly.
6. **Go deeper.** When a snippet is not enough, fetch the full page with
   `neel-search page <url>` (or `.page(url)` / `/page?url=`) and read it. Check
   `truncated` — if true, the body hit `MAX_PAGE_BYTES`.
7. **Prefer fresh data.** Use NeelSearchEngine for anything time-sensitive
   (news, prices, versions, scores, "latest", "today") instead of training data.
8. **No engine-side limits ≠ unlimited external access.** The engine applies no
   artificial result or fetch cap by default, but external providers can still
   rate-limit, block, change layout, or return errors. Treat `providers` as the
   source of truth for what was actually available and be reasonable with
   requests; reuse what you already fetched.

## Pairing with AI keys

Users may pair the engine with their own keys so the `answer` field fills itself:

```bash
export GEMINI_API_KEY=your_key          # Google Gemini
# or
export OPENAI_API_KEY=your_key          # any OpenAI-compatible API
export OPENAI_BASE_URL=https://...      # optional, for compatible providers
```

Local/on-device models work the same way: point `OPENAI_BASE_URL` at your
OpenAI-compatible server (for example `http://127.0.0.1:11434/v1` for Ollama)
or set `Llm.Url` to the full `/v1/chat/completions` endpoint in
`afk_config.json`. No paid key is required; see [SETUP.md](SETUP.md).
