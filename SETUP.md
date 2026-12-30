# NeelSearchEngine setup — AFK, MultiShard, on-device LLM

This is the step-by-step guide for running NeelSearchEngine together with
`SearchAfk` and `MultiShard` on your own device (phone/Termux/computer), with
an optional LLM running locally on the same device.

Looking for a single phone walkthrough plus copy-paste examples? Start with
**[TUTORIAL.md](TUTORIAL.md)** and [`examples/`](examples/README.md).

---

## 1. Install (pip or Cargo) and start NeelSearchEngine

### Option A — pip install (recommended for Python users)

```bash
# From PyPI (prebuilt wheel; no Rust needed):
pip install NeelSearchEngine
# Or from a checkout (builds Rust binaries into the wheel; needs Cargo):
python3 -m pip install .
neel-search --version
neel-multishard --version
```

Prebuilt wheels bundle `neel-search` and `neel-multishard`; source installs
need Rust/Cargo. See [PUBLISHING.md](PUBLISHING.md) for local wheel builds and
PyPI publishing.

**Termux/Android:** manylinux wheels never match bionic libc, so Termux
always builds from source. One-time setup: `pkg update && pkg install -y rust`,
then `pip install NeelSearchEngine` (a few minutes; produces a native
`android_*` wheel). If a build later complains about the linker/clang:
`pkg install -y binutils clang`. Since 0.2.6 the cargo-missing error prints
these steps automatically.

### Option B — Cargo build from the repository

```bash
cd /path/to/SearchEngine
cargo build --release --locked
./target/release/neel-search
# web UI + JSON API on http://127.0.0.1:8080

./target/release/neel-multishard --config afk_config.json --status
# native Rust MultiShard binary (built by the same cargo build)
```

Check it:

```bash
curl -s http://127.0.0.1:8080/health
curl -s "http://127.0.0.1:8080/api/search?q=python+programming+language&limit=3"
```

The server binds `127.0.0.1` only. All Python tools below use the `Url` value
from your config, so if you change the port/URL start the server with `PORT=...`
and put the same URL in `afk_config.json`.

---

## 2. Create and edit `afk_config.json`

```bash
python3 neel_afk.py --init-config afk_config.json
```

Minimal config:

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
  "Description": "My on-device shard pool",
  "Multi1_name": "alpha",
  "Multi1_description": "Primary shard",
  "Multi2_name": "beta",
  "Multi2_description": "Burst shard",

  "Llm": {
    "Enabled": false,
    "Url": "http://127.0.0.1:11434/v1/chat/completions",
    "Model": "llama3.2",
    "Api_key_env": "OPENAI_API_KEY",
    "Send_on_transition": true,
    "Timeout": 10.0
  }
}
```

### Required AFK keys

| Key | Meaning |
|---|---|
| `Afk` | `true` = force AFK mode immediately on start; `false` = auto-detect idle time. Runtime state is also written as `"Afk": true/false`. |
| `Afk_time` | Idle seconds before entering AFK. Integer seconds only (`30`; `"30m"` is rejected). |
| `Indexed` | `true` writes JSON/JSONL artifacts into `Directory`; `false` writes nothing. |
| `Directory` | Where `status.json`, `index.json`, `llm_context.json`, `events.jsonl`, `metrics.jsonl`, `benchmark.json` go. |
| `Url` | NeelSearchEngine base URL. Accepts `http://...`, `https://...`, and shorthand `http:127.0.0.1:8080` / `https:127.0.0.1:8443`. |

### MultiShard keys

| Key | Default | Meaning |
|---|---|---|
| `Sharding` | `2` | Number of shards, or `"unlimited"` / `"auto"` / `0` to create shards on demand. |
| `MultiShard_capacity` | `10` | Searches handled by one shard per wave. |
| `MultiShard_memory_mb` | `10` | Result memory budget per shard (10 MB). A result over budget returns an honest error instead of overflowing. |
| `MultiShard_sleep_after` | `30` | Seconds without requests before an idle shard shuts its worker down and enters `sleeping`; next request wakes it. If unset, `Afk_time` governs shard sleep, then default 30. |
| `MultiShard_log` | `""` (off) | Optional log target. Missing, `null`, or empty `""` = no shard log is stored, and the code still runs normally. A directory path writes `multishard.jsonl` inside it; a `.log`/`.jsonl` path writes that file. |
| `Ram_limit_percent` | `95` | If memory usage reaches this percent, the service restores CPU policy and exits with code **137** (SIGKILL-style convention). |
| `Description` | `""` | Default description for shards. |
| `MultiN_name` / `MultiN_description` | auto | Named shard labels/descriptions, e.g. `Multi1_name`, `Multi1_description`, `Multi2_name`, `Multi2_description`. |

How MultiShard works:

- Each shard handles up to **10 searches per wave** and has a **10 MB** result
  budget by default.
- Searches divide Discord-sharding style: a batch of N queries is assigned
  round-robin across the shard pool (`query index % shards`), each shard
  handling its slice in parallel; merged output reports `shard_counts`
  (searches per shard, e.g. 20 queries over 2 shards → 10/10) and
  `shards_used`. `Sharding: "unlimited"` grows the pool by
  `ceil(queries / capacity)` shards.
- After `MultiShard_sleep_after` seconds without requests, shards sleep (worker
  threads shut down, state becomes `sleeping`). The next request wakes them.
  When `MultiShard_sleep_after` is unset, `Afk_time` governs, then default 30.
- `MultiShard_log` is optional. If you omit it or leave it empty, no log file or
  directory is created. If configured but unwritable, `log_error` records the
  reason and the service keeps running without file logging.

### AFK core policy

After `Afk_time` idle seconds, the daemon ranks CPU cores by max frequency,
pins `neel-search` to the best core(s), and tries to sleep weaker cores through
`/sys/devices/system/cpu/cpuN/online` (subject to `Best_cores`,
`Protect_cpu0`, `Min_online_cores`). Real search/API activity wakes it and
restores the original affinity/cores. Permission failures are reported in
`degraded_reasons`, never faked.

---

## 3. Run AFK daemon and inspect JSON outputs

```bash
python3 neel_afk.py --config afk_config.json --status
python3 neel_afk.py --config afk_config.json --duration 15 --force-afk --dry-run
python3 neel_afk.py --config afk_config.json
```

Files appear in `Directory` when `Indexed` is true:

- `status.json` — latest state, topology, metrics, usage peaks, config.
- `index.json` — compact summary + rules + recent events.
- `llm_context.json` — ready to paste/inject into any LLM.
- `events.jsonl` — transitions, RAM guard, LLM notifications, benchmark.
- `metrics.jsonl` — bounded CPU/memory/disk/engine time series.
- `benchmark.json` — latest low/high search-load benchmark.

Watch memory: if `read_meminfo` reports `used_percent >= Ram_limit_percent`
(default 95%), the daemon logs `ram_limit_reached`, restores affinity/cores,
and exits with code 137:

```bash
python3 neel_afk.py --config afk_config.json --status
echo "exit=$?"   # 137 when the RAM guard tripped
```

---

## 4. Python imports: `SearchAfk` and `MultiShard` (backed by native Rust)

`MultiShard` itself is implemented in Rust (`src/multishard.rs` +
`src/bin/neel-multishard.rs`, built as `target/release/neel-multishard`).
`MultiShard.py` is a thin compatibility shim that runs that binary in
`--stdio` JSON-lines mode, so there are no Python worker threads and shard
sleep/wake state persists across calls. Build once with `cargo build --release`
before importing. From the repository directory (or with the repository on
`PYTHONPATH`):

```python
from SearchEngine import SearchAfk
import MultiShard

afk = SearchAfk("afk_config.json")          # uses the same config file
print(afk.status())                         # AFK snapshot (state, CPU, RAM, disk)
print(afk.shard_status())                   # shard states/names/descriptions/log path

# One search through an active shard (wakes it if sleeping):
result = afk.search("python programming language", limit=20)
print(result["count"], result["providers"], result.get("shard"))

# Batch of searches across shards; 10 searches and 10 MB per shard:
batch = afk.search_many(
    ["rust release", "python release", "android release"],
    limit=5,
    merge=True,                             # merge + dedupe all result URLs
)
print(batch["count"], batch["shards_used"], batch["errors"])

# Optional: standalone MultiShard manager (same config format)
ms = MultiShard.MultiShard.from_config("afk_config.json")
print(ms.search("example query", limit=10))
ms.close()

afk.shutdown()                              # restores CPU policy + closes shards
```

If you already have an `AfkConfig` object or dict, pass it to
`SearchAfk(cfg)`; the `Url`, `Sharding`, `MultiShard_log`,
`MultiShard_sleep_after`, `Ram_limit_percent`, and `Llm` settings are shared
with `neel_afk.py` and `MultiShard.py`, so the pieces stay matched.

CLI for MultiShard (native Rust, lightweight; Python shim accepts the same flags):

```bash
./target/release/neel-multishard --config afk_config.json --status
./target/release/neel-multishard --config afk_config.json --query "python programming language" --limit 10
./target/release/neel-multishard --config afk_config.json \
  --query "rust release" --query "python release" --merge --limit 5
# or via the thin Python shim:
python3 MultiShard.py --config afk_config.json --status
```

---

## 5. On-device LLM setup

You can run the LLM locally in three ways. Pick one or combine them.

### Option A — NeelSearchEngine's built-in cited answers (easiest)

Start your local OpenAI-compatible server, then start `neel-search` with
matching environment variables.

Ollama example (default port `11434`):

```bash
ollama serve
ollama pull llama3.2
export OPENAI_API_KEY=local          # dummy non-empty key; Ollama ignores it
export OPENAI_BASE_URL=http://127.0.0.1:11434/v1
export OPENAI_MODEL=llama3.2
./target/release/neel-search
```

llama.cpp server example (port `8081`):

```bash
llama-server -m /path/to/model.gguf --port 8081
export OPENAI_API_KEY=local
export OPENAI_BASE_URL=http://127.0.0.1:8081/v1
export OPENAI_MODEL=local-model
./target/release/neel-search
```

Now `GET /api/search?q=...` returns a real `answer` field generated only from
the supplied search results, with citations; `GET /health` shows
`"ai_enabled": true`.

### Option B — AFK transition notifications to your local LLM

In `afk_config.json`:

```json
"Llm": {
  "Enabled": true,
  "Url": "http://127.0.0.1:11434/v1/chat/completions",
  "Model": "llama3.2",
  "Api_key_env": "OPENAI_API_KEY",
  "Send_on_transition": true,
  "Timeout": 30.0
}
```

Start with `export OPENAI_API_KEY=local` if your local server expects an
Authorization header (Ollama accepts it; a key is never written to logs/JSON).
On enter/exit AFK, the daemon POSTs `llm_context` to that endpoint. If the LLM
is offline, the failure is logged and search/AFK policy keep working.

### Option C — your own LLM script using `SearchAfk` (matches NeelSearchEngine)

See [`example_ondevice_llm.py`](example_ondevice_llm.py). It reads the same
`afk_config.json`, runs a sharded search with `SearchAfk`, builds a prompt from
`llm_context` + actual results, and asks the local model while forbidding
invented URLs/facts:

```bash
export OPENAI_API_KEY=local
python3 example_ondevice_llm.py \
  --config afk_config.json \
  --query "python programming language" --limit 10
# If no LLM is running, inspect search-only output:
python3 example_ondevice_llm.py --config afk_config.json \
  --query "python programming language" --limit 3 --no-llm
```

Checklist for matching URLs/ports:

1. `afk_config.json` → `Url` must equal the running engine, e.g.
   `http://127.0.0.1:8080`.
2. `afk_config.json` → `Llm.Url` must be the full
   `.../v1/chat/completions` endpoint of the local LLM (Ollama default
   `http://127.0.0.1:11434/v1/chat/completions`).
3. Built-in engine answers use `OPENAI_BASE_URL` **without**
   `/chat/completions` (e.g. `http://127.0.0.1:11434/v1`), because the engine
   appends `/chat/completions` itself.
4. Use `127.0.0.1` (not `0.0.0.0`) for on-device services; test both with
   `curl` before wiring them together.

---

## 6. Quick verification commands

```bash
cargo test
python3 -m unittest test_neel_afk test_multishard
python3 neel_afk.py --config afk_config.json --status
./target/release/neel-multishard --config afk_config.json --status

# RAM guard test without waiting for real 95% memory (uses threshold 1%):
python3 - <<'PY'
import json
c=json.load(open('afk_config.json')); c['Ram_limit_percent']=1.0
c['Directory']='/tmp/neel_ram_test'; c['MultiShard_log']=''
json.dump(c, open('/tmp/neel_ram_test.json','w'))
PY
python3 neel_afk.py --config /tmp/neel_ram_test.json --status; echo "exit=$?"   # expect exit=137
```

---

## 7. Troubleshooting

- **`config error: Sharding ...`** — use a positive integer or `"unlimited"`/`0`.
- **`ConfigError: Afk_time must be ...`** — use integer seconds only.
- **`ram limit reached ...`** — RAM reached `Ram_limit_percent`; the process
  restored policy and exited 137. Free memory or raise the limit carefully.
- **`MultiShard_log` not created** — that is expected when it is missing or
  empty. Set it to a writable file/directory path to enable shard logs.
- **`neel-multishard binary not found` / `FileNotFoundError`** — run
  `cargo build --release`; both `neel-search` and `neel-multishard` are built.
  Set `NEEL_MULTISHARD_BIN=/path/to/neel-multishard` to use a custom binary.
- **LLM connection refused** — local LLM is not running or wrong port; verify
  `curl http://127.0.0.1:<port>/v1/models` (or `/v1/chat/completions`).
- **Core offline `PermissionError` in `degraded_reasons`** — the container/device
  does not allow writing `cpuN/online`; affinity pinning still works and the
  limitation is reported honestly. On a privileged/rooted device the cores can
  actually be offlined.
