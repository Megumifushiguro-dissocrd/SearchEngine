# NeelSearchEngine Rule Codes (NEELRC)

> One number per outcome. If it's **working**, the answer is **1299**.
> If it's **not working**, you get the exact failure code (400/404/500/502
> class) — and if the **device** needs attention, a yellow-class code.
> Full table: `neel-search rules` · `GET /rules` · `.schema("rules")`.

---

## 1. The contract

Every NeelSearchEngine JSON response carries a `rule_code` field:

- **Working** → `"rule_code": 1299` — the operation completed and the
  results are real. Never fabricated; see the honesty rules (RULES.md R8).
- **Not working** → the specific 4xxx/5xxx code below + an honest `error`
  message. The HTTP status matches the code's class.
- **Working, device needs attention** → 6xxx (yellow) — the engine keeps
  working, but tells you the device is strained.

The terminal shows the same contract in color:

| Color | Meaning | Example |
|---|---|---|
| 🔵 **BLUE** | the code is fine / working | `[Neel] rule_code 1299 — working: 21 results in 1.1s` |
| 🟡 **YELLOW** | something is wrong with the DEVICE | `low available memory — rule_code 6001` |
| 🔴 **RED** | the code or the engine got an error | `error: all providers failed — rule_code 5020` |

Colors auto-enable in real terminals (Termux included). Control them with
`NEEL_COLOR=always|never` (wins over everything) or `NO_COLOR=1` (the
no-color.org standard). CI pipes stay color-free with zero config.

## 2. The table

| Code | HTTP | Color | Meaning |
|---|---|---|---|
| **1299** | 200 | 🔵 blue | **WORKING** — operation completed; results are real |
| 4000 | 400 | 🔴 red | Not working — missing or invalid request parameter |
| 4001 | 400 | 🔴 red | Not working — empty query/topic |
| **4004** | 404 | 🔴 red | Not working — **target website gone** (DNS failure or connection refused). Human message: *"The server might be transferred or the server might be stopped"* |
| 4040 | 404 | 🔴 red | Not working — unknown route or schema name |
| 5001 | 502 | 🔴 red | Not working — page fetch failed (timeout/TLS/content type) |
| 5000 | 500 | 🔴 red | Not working — internal engine error |
| 5002 | 200 | 🔴 red | Not working — LLM call failed (KittenBridge: `answer: null`, honest) |
| 5020 | 502 | 🔴 red | Not working — all search providers failed |
| **6001** | 200 | 🟡 yellow | Working, but the device needs attention (low available memory; `NEEL_LOW_MEM_PCT`, default 10%) |

Query the live table any time:

```bash
neel-search rules          # colored table in your terminal
curl http://127.0.0.1:8080/rules   # JSON
```

## 3. Where you see them

### Every JSON response (success)

```jsonc
// GET /api/search?q=rust  →  200
{ "query": "rust", "count": 21, "results": [...], "providers": {...},
  "answer": {...}, "instant": {...},
  "rule_code": 1299 }                      // ← working

// GET /page?url=...  →  200
{ "rule_code": 1299, "url": "...", "title": "...", "text": "...", "truncated": false }

// turbo / research / watch reports carry "rule_code": 1299 too,
// as do MultiShard merge reports and KittenBridge ask() results.
```

### Errors (every failure carries its code)

```jsonc
// GET /api/search          →  400   (no q parameter at all)
{ "error": "missing required parameter 'q'", "rule_code": 4000 }

// GET /api/search?q=       →  400   (q present but empty)
{ "error": "empty query — provide ?q=<something to search>", "rule_code": 4001 }

// GET /page?url=https://gone-example.example/   →  404
// The target website DOESN'T EXIST / is unreachable:
{ "error": "The server might be transferred or the server might be stopped — could not reach https://gone-example.example/",
  "rule_code": 4004,
  "detail": "fetch failed ... DNS lookup failed ..." }   // underlying cause kept

// All search providers failed  →  502
{ "error": "all providers failed ...", "rule_code": 5020 }
```

### Terminal (CLI)

```console
$ neel-search search "rust"          # stdout stays pure JSON (pipe-safe)
{ ...search JSON with "rule_code": 1299... }
[Neel] rule_code 1299 — working: 15 results in 0.88s      ← BLUE, on stderr

$ neel-search rules                                          ← colored table
$ neel-search doctor                                         ← status-colored report
[Neel] device: memory OK (rule_code 1299)                    ← blue (or yellow 6001)
$ neel-multishard --config C -q "q1" -q "q2" --merge
[Neel] Shard ID: alpha — 1 searches                          ← BLUE per shard
[Neel] Shard ID: beta — 1 searches
```

## 4. The 4004 story (dead websites)

When you target a website that doesn't exist — DNS says the hostname is
gone, or the server refuses the connection — the engine does NOT dump a
raw resolver error on you. It says:

> **"The server might be transferred or the server might be stopped"**

…with `rule_code: 4004`, HTTP 404, and the raw cause preserved in `detail`
(honesty: you can always see exactly what happened underneath).

Detection covers: DNS failure, connection refused, host/network
unreachable. Timeouts and TLS problems are NOT 4004 (those are transient —
they get 5001/5020 instead).

## 5. Design rules for the codes

1. **1299 means real.** It is never emitted for a fabricated, cached-lie,
   or partial-success state. If some providers failed but others returned
   results, the response is still working (1299) — but the `providers`
   block says honestly which ones errored. (Honesty per provider, not per
   request.)
2. **Codes never change meaning.** 1299 was working in 0.3.0 and stays
   working forever. New outcomes get NEW codes.
3. **4xxx = your side** (input/routing), **5xxx = upstream/engine**,
   **6xxx = your device**. The prefix tells you where to look.
4. **HTTP status always agrees** with the code's class — a 4004 is a 404,
   a 5020 is a 502. No "200 OK with a disaster inside" (except 6001, which
   genuinely IS working).
5. **KittenBridge/MultiShard speak the same language** — `ask()` results
   and shard merge reports carry the same codes (5002 = the LLM failed,
   5020 = the engine's search failed).

## 6. For AI-generated code

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
data = engine.search("who is Neel Madanlal")
assert data["rule_code"] == 1299          # working — results are real
print(data["providers"])                  # per-provider honesty as always
```

```python
# KittenBridge: 1299 ok · 5002 LLM failed · 5020 search failed
r = bridge.ask("what is rust", llm="none")
if r["rule_code"] == 1299:
    use(r["answer"], r["citations"])
```

Validate any response against its schema — all of them advertise
`rule_code`:

```python
schema = engine.schema("search-response")   # draft-07, includes rule_code
```

---

*Source of truth: `src/rulecode.rs` (the constants + table), `src/term.rs`
(the colors), `src/device.rs` (the 6001 memory peek). Tests:
`cargo test rulecode term device`.*