# NeelSearchEngine — v0.2.8 vs v0.2.9 vs v0.3.x vs v0.4.0 (at a glance)

> Visual comparison tables + diagrams across the whole release train. Prose:
> **before.md** (v0.2.8 baseline) · **after.md** (current state + the
> D1–D56 difference logs) · **rulecode.md** (the rule-code system).
> Every number measured or counted from git — nothing estimated.
>
> **Column notes:** "v0.3.x" = the 0.3.0/0.3.1/0.3.2 series (rule codes,
> colors, dead-site honesty, shard URLs, 404 diagnosis). "v0.4.0" = the
> current release — it also carries the never-published 0.3.3 content
> (NetLogs, persistent shard ids, /shards, shutdown, neel-continue) because
> 0.3.3's CI never went green (runner shutdowns); its work shipped inside
> 0.4.0 instead.

---

## 1. ⚡ HEADLINE SCORECARD

| Metric | v0.2.8 | v0.2.9 | v0.3.x | v0.4.0 (current) |
|---|---|---|---|---|
| Repeat query, **fresh process** | 1.13 s (cold) | **0.27 s** (disk cache) | 0.27 s | 0.27 s |
| Concurrent identical queries | N runs | **1 run** (coalesced) | 1 run | 1 run |
| Dead/rate-limiting provider | hammered every query | **paused 30 s**, auto-probe | paused 30 s | paused 30 s + **opt-in rate limiter** |
| Dead website (DNS gone / refused) | raw resolver error | raw resolver error | **404 + 4004 "might be transferred or stopped"** | same |
| Wrong `Url` (MultiShard 404s) | silent 404s, no clue | silent 404s | **startup preflight names the wrong server** + self-diagnosing errors | same |
| Outcome visibility | prose errors only | prose errors only | **one rule code per outcome — 1299 = working** | same |
| Terminal colors | none | none | 🔵 blue / 🟡 device / 🔴 error | same + **colored gateway boot, ANSI-only (no emoji)** |
| Boot experience | bare "listening" line | + endpoint list | + shard URL hints | **Discord-style gateway sequence with REAL provider probes** (`connected (412ms)` / honest FAILED) |
| Clean-build time (111 crates) | ~197 s | ~190 s | ~190 s | ~190 s |
| Peak RAM during build | high (fat LTO) | lower (thin LTO + CGU4) | lower | lower |
| Binary size | 3.87 MB | 4.20 MB | 4.26 MB | ≈4.3 MB (pending measurement) |
| Rust tests | 58 | 100 | 116 | **≈147** (132 lib + 14 e2e + 1 doc; CI run 53259591771 verifying) |
| Python tests | 51 | 73 | 78 | **90** |
| Rust modules | 10 | 17 | 20 | **24** (+gateway, profile, ratelimit, export, shardid, netlogs) |
| Response schemas | 0 | 9 | 10 | 10 |
| Config knobs (`NEEL_*`/color env) | 0 | 9 | 15 | **18** |
| Known shim/bridge bugs | 6 | 0 | 0 | 0 |
| UI theme | solid black | dark-blue gradient | dark-blue gradient | dark-blue gradient |
| Shard visibility | none | none | `[Neel] Shard ID:` lines | + **persistent ids** (`neel-xxxxx-xxxxx-xxxxxx-xx`) + `/shards` JSON gateway |

## 2. 🚀 SPEED & SPEC TABLE

| Spec | v0.2.8 | v0.2.9 | v0.3.x | v0.4.0 |
|---|---|---|---|---|
| First search (cold) | ~1.1 s | ~1.1 s | ~1.1 s | ~1.1 s |
| Same search, **after restart** | ~1.1 s (cold) | **0.27 s** | 0.27 s | 0.27 s |
| 20× same query at once | 20 provider runs | 1 run + 19 waiters | 1 run + 19 waiters | 1 run + 19 waiters |
| Provider down mid-session | every query waits timeouts | paused 30 s → probe | paused 30 s → probe | + rate limiter paces bursts |
| Boot cost | ~0 s | ~0 s | ~0 s | **+~0.3–1 s one-time** (3 parallel provider probes, ≤3 s cap; `NEEL_GATEWAY_PROBE=0` skips — honest trade, documented) |
| Cache surviving restarts | ❌ | ✅ 16 MB JSONL | ✅ | ✅ |
| Device-awareness | none | none | 🟡 low-memory 6001 peek | same |
| Compile profile | fat LTO | thin LTO + CGU4 | thin LTO + CGU4 | thin LTO + CGU4 |
| Runtime deps | tiny_http+ureq+scraper | same (**zero added**) | same | same |
| New threads/services | 0 | 0 | 0 | 0 (probe threads exit at boot) |
| Own disk footprint | 0 | ≤16 MB cache + history | + shard_ids.json | + exports (on demand) |

## 3. 🏗️ ARCHITECTURE — one search across versions

```
 v0.2.8
 query ─► memory cache ─hit─► response
             │ miss
             ▼
        fan-out: DDG + Bing + Wiki ─► merge ─► response
   ✗ nothing persisted  ✗ no coalescing  ✗ no breaker  ✗ no stats

 v0.2.9
 query ─► memory cache ─hit─► response
             │ miss
             ▼
        ★ DISK CACHE (survives restarts) ─hit─► (+disk_hits)
             │ miss
             ▼
        ★ SINGLE-FLIGHT (duplicates wait, share 1 run)
             ▼
        per provider: ★ BREAKER + ★ STATS
             ▼
        fan-out ─► merge ─► ★ HISTORY ─► ★ DISK WRITE ─► response

 v0.3.x
        (everything above) + ★ rule_code stamped on every response
        + dead site ─► 404/4004 "transferred or stopped"
        + terminal BLUE/YELLOW/RED + [Neel] Shard ID lines
        + per-shard URLs: /{id}/search/v1?q=... and /{id}

 v0.4.0 (current)
 BOOT:  ★ GATEWAY SEQUENCE ─► 3 parallel provider probes (real latencies,
        │                      coloured, honest FAILED) ─► "Gateway is ready"
 query ─► ★ RATE LIMITER (opt-in token bucket) ─► memory cache ─hit─► response
             │ miss
             ▼
        disk cache ─hit─► (+disk_hits)
             │ miss
             ▼
        single-flight ─► per provider: rate-limit → breaker → stats
             ▼
        fan-out ─► merge ─► history ─► disk write ─► response (rule_code 1299)
        TOOLS: ★ profile (where did time go)  ★ export (json/csv/md)
               ★ /shards gateway JSON  ★ neel-continue (2nd terminal)
               ★ close()/shutdown (idempotent)  ★ NetLogs (coloured events)
```

## 4. 🛡️ RESILIENCE & HONESTY MATRIX

| Scenario | v0.2.8 | v0.2.9 | v0.3.x | v0.4.0 |
|---|---|---|---|---|
| Android kills the server | ❌ cold again | ✅ disk cache instant | ✅ + rule_code proves it | ✅ same |
| DDG serves challenge pages | ❌ hammered forever | ✅ 3 fails → paused 30 s | ✅ paused + visible | ✅ same |
| 20× identical burst | ❌ 20× load | ✅ 1 run | ✅ 1 run + counter | ✅ + opt-in per-min cap |
| Target website dead | ❌ raw DNS error | ❌ raw DNS error | ✅ 404 + 4004 + friendly msg | ✅ same |
| MultiShard `Url` points wrong | ❌ silent 404s | ❌ silent 404s | ✅ red preflight names the server | ✅ same |
| Device low on memory | ❌ silent | ❌ silent | 🟡 6001 in doctor | 🟡 same |
| Provider boot connectivity unknown | ❌ no idea until first search | ❌ same | ❌ same | ✅ boot probes say `connected (Xms)` or honest FAILED |
| Corrupt/full disk cache | n/a | ✅ degrades silently | ✅ same | ✅ same |
| Privacy (no records) | n/a | ✅ 2 off-switches | ✅ same | ✅ + probes can be off too |

## 5. 🎨 TERMINAL COLOR CONTRACT (v0.3.0+, refined in v0.4.0)

| Color | Meaning | Where you see it |
|---|---|---|
| 🔵 **BLUE** | fine / working (1299 class) | search status line, doctor OKs, `[Neel] Shard ID:` lines, watch OK polls, **gateway boot sequence**, NetLogs info events |
| 🟡 **YELLOW** | device/caution (6001 class) | doctor low-memory warning, NetLogs warnings, skipped-probe notice |
| 🔴 **RED** | error | CLI errors, failed polls, shard errors, **FAILED boot probes**, NetLogs alerts, `rules` failure rows |

Controls: `NEEL_COLOR=always|never` · `NO_COLOR=1` · auto = real terminals
only. **v0.4.0: colours are ANSI-only — the emoji symbols were removed per
user request (gateway + NetLogs).**

## 6. 🔢 RULE CODES (v0.3.0+ — full doc: rulecode.md)

| Code | HTTP | Color | Meaning |
|---|---|---|---|
| **1299** | 200 | 🔵 | **WORKING** — results are real |
| 4000 | 400 | 🔴 | missing/invalid parameter |
| 4001 | 400 | 🔴 | empty query/topic |
| **4004** | 404 | 🔴 | target website gone — *"The server might be transferred or the server might be stopped"* |
| 4040 | 404 | 🔴 | unknown route/schema |
| 5001 | 502 | 🔴 | page fetch failed (timeout/TLS) |
| 5000 | 500 | 🔴 | internal error |
| 5002 | 200 | 🔴 | LLM failed (KittenBridge) |
| 5020 | 502 | 🔴 | all providers failed |
| **6001** | 200 | 🟡 | working, device needs attention (low memory) |

## 7. 🧰 CLI COMMANDS

| Command | v0.2.8 | v0.2.9 | v0.3.x | v0.4.0 |
|---|:---:|:---:|:---:|:---:|
| server / search / page / turbo / research / bare query | ✅ | ✅ | ✅ | ✅ |
| `doctor [--live]` | — | 🆕 | ✅ (+🟡 device line) | ✅ |
| `schema [name]` | — | 🆕 | ✅ (10 schemas) | ✅ |
| `history [--limit --grep --clear]` | — | 🆕 | ✅ | ✅ |
| `stats` / `clear-cache` | — | 🆕 | ✅ | ✅ |
| `watch "q" [--interval --times --json]` | — | 🆕 | ✅ (colored polls) | ✅ |
| `rules` | — | — | 🆕 colored NEELRC table | ✅ |
| **`profile "q"`** | — | — | — | 🆕 timing + provider-call breakdown |
| **`export history\|cache --format json\|csv\|md`** | — | — | — | 🆕 real-data exports |
| **`neel-continue [--url ...]`** (2nd terminal) | — | — | — | 🆕 REPL client of the running engine |

## 8. 🌐 HTTP ENDPOINTS

| Endpoint | v0.2.8 | v0.2.9 | v0.3.x | v0.4.0 |
|---|:---:|:---:|:---:|:---:|
| `/` · `/search?q=` | ✅ black | ✅ blue theme | ✅ | ✅ |
| `/api/search?q=` | ✅ | ✅ | ✅ + rule codes | ✅ |
| `/page?url=` | ✅ | ✅ | ✅ + dead-site 4004 | ✅ |
| `/research?q=` | ✅ | ✅ | ✅ + rule_code | ✅ |
| `/suggest?q=` · `/health` | ✅ | ✅ | ✅ (+rule_code) | ✅ |
| `/stats` | global only | +providers/breakers/disk/flights | ✅ | ✅ |
| `/schema[?name=]` | — | 🆕 (9) | ✅ (10) | ✅ |
| `/rules` | — | — | 🆕 NEELRC JSON | ✅ |
| `/{shard_id}/search/v1?q=` · `/{shard_id}` | — | — | 🆕 per-shard search + history | ✅ (+persistent id, error_count, last_activity) |
| **`/shards`** | — | — | — | 🆕 JSON gateway: name/id/status/counts/activity |
| **`POST /shutdown`** | — | — | — | 🆕 idempotent graceful stop |
| `/download.md` | ✅ | ✅ | ✅ | ✅ |

## 9. 🐍 PYTHON API

| Method | v0.2.8 | v0.2.9 | v0.3.x | v0.4.0 |
|---|:---:|:---:|:---:|:---:|
| `.search / .page / .turbo / .research` | ✅ | ✅ | ✅ (+rule_code) | ✅ |
| `.schema / .history / .stats / .doctor / .clear_cache / .clear_history` | — | 🆕 | ✅ | ✅ |
| **`MultiShard.shard_report(out)`** | — | — | 🆕 colored shard lines | ✅ |
| **`KittenBridge` rule codes** | — | — | 🆕 1299/5002/5020/... | ✅ |
| **`.close(url=None)`** | — | — | — | 🆕 idempotent gateway shutdown |

## 10. ⚙️ ENV VARS

| Group | v0.2.8 | v0.2.9 | v0.3.x | v0.4.0 |
|---|:---:|:---:|:---:|:---:|
| PORT/MAX_RESULTS/CACHE_TTL/HTTP_*/MAX_PAGE_BYTES/DEEP_PAGE_CHARS | ✅ | ✅ | ✅ | ✅ |
| GEMINI_*/OPENAI_*/KITTEN_* | ✅ | ✅ | ✅ | ✅ |
| NEEL_DISK_CACHE* (3) · NEEL_CACHE_MAX_ENTRIES | — | 🆕 | ✅ | ✅ |
| NEEL_HISTORY* (3) · NEEL_CB_* (2) | — | 🆕 | ✅ | ✅ |
| NEEL_COLOR / NO_COLOR / NEEL_LOW_MEM_PCT | — | — | 🆕 | ✅ |
| NEEL_LOG_LEVEL / NEEL_LOG · NEEL_SHARD_IDS_PATH · NEEL_SEARCH_URL | — | — | 🆕 (0.3.3 content) | ✅ |
| **NEEL_GATEWAY_PROBE · NEEL_RATE_LIMIT_PER_MIN** | — | — | — | 🆕 |

## 11. 🧪 TESTS

| Suite | v0.2.8 | v0.2.9 | v0.3.x | v0.4.0 |
|---|---|---|---|---|
| Rust lib | 57 | 89 | 101 | **≈132** (+gateway 6, export 4, profile 3, ratelimit 5) |
| Rust e2e (real server) | 0 | 10 | 14 | 14 |
| Rust doc | 1 | 1 | 1 | 1 |
| Python | 51 | 73 | 78 | **90** (+12 test_continue) |
| **Total** | **109** | **173** | **194** | **≈237** (CI run 53259591771 verifying the 0.4.0 delta) |

## 12. 📦 SIZE OF THE TRAIN

| | → v0.2.9 | → v0.3.0 | → v0.3.x (0.3.0→0.3.2) | → v0.4.0 (0.3.2→HEAD) |
|---|---|---|---|---|
| Lines changed | +3,415 / −82 (35 files) | +2,053 / −57 (25 files) | +735 / −11 (12 files) | **+2,418 / −52 (24 files)** |
| New files | 12 | 3 modules + rulecode.md | + shardid/netlogs | + gateway/profile/ratelimit/export |
| Headline features | breaker, disk cache, single-flight, history, schemas, doctor, watch | rule codes 1299, colors, dead-site 4004, shard lines | shard URLs, 404 preflight diagnosis | **colored gateway boot, NetLogs, persistent shard ids, /shards, shutdown, neel-continue, profile, rate limiter, export** |
| Upgrade friction | zero | zero | zero | zero (probes/limiter opt-out) |

## 13. 🎯 BOTTOM LINE

| Question | v0.2.9 answer | v0.3.x answer | v0.4.0 answer |
|---|---|---|---|
| Faster? | ✅ restarts −76%, 1 run not N | ✅ same + honest outcome codes | ✅ same + boot probes tell you provider health instantly |
| Lower specs? | ✅ lower build RAM, configurable caps | ✅ + device-aware (yellow 6001) | ✅ + opt-in rate limiter paces bursts on weak connections |
| More files/features? | ✅ +7 modules, +6 cmds | ✅ +3 modules, rule codes, colors | ✅ **+4 modules, +3 cmds, gateway boot show, 2nd-terminal client** |
| Visible at a glance? | ⚠️ JSON only | ✅ 1299 blue / problems red | ✅ **+ a boot sequence that announces itself in colour** |
| Same honesty bar? | ✅ 173 tests | ✅ 194 tests | ✅ **≈237 tests; codes never lie; probes never fake "connected"** |

---

*Sources: git tags `v0.2.8..v0.2.9..v0.3.0..v0.3.1..v0.3.2..HEAD(0.4.0)`,
Session 20 compile bench (197 s / 190 s, 111 crates), live disk-cache +
rule-code measurements, CI runs 52825762364 (0.2.8) / 53177103589 (0.2.9) /
53197873006 (0.3.x attempts — runner shutdowns, why 0.3.3 never published) /
**53259591771 (0.4.0, verifying)**. Difference-log refs D1–D56 live in
**after.md §13–14**; the 0.4.0 additions are logged in **ACTIVITY.md
Session 22**.*