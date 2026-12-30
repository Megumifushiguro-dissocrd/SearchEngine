# NeelSearchEngine AFK / Core-Policy Service (`neel_afk.py`)

`neel_afk.py` is a dependency-free Python supervisor/daemon that watches the
running `neel-search` server, enters AFK (away-from-keyboard) mode after
inactivity, shifts the engine onto the best CPU core(s), and honestly reports
any kernel permission limits.

## User config (`afk_config.json`)

The main keys you asked for are top-level, exact names:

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
  "Description": "Local MultiShard pool for NeelSearchEngine searches",
  "Multi1_name": "alpha",
  "Multi1_description": "Primary shard",
  "Multi2_name": "beta",
  "Multi2_description": "Burst shard"
}
```

| Key | Type | Meaning |
|---|---|---|
| `Afk` | `true` or `false` | `true` = force AFK mode immediately on start; `false` = auto-detect idle using `Afk_time`. Runtime state is also reported as `"Afk": true/false` in `status.json`. |
| `Afk_time` | integer seconds only | Idle time before auto AFK (1..86400). Strings like `"30m"` or floats are rejected. |
| `Indexed` | `true` or `false` | When `true`, atomic JSON/JSONL files are written to `Directory`. When `false`, nothing is written. |
| `Directory` | path | Output directory for `.json` / `.jsonl` files. Relative paths resolve next to the config file. |
| `Url` | http/https URL | Search engine base URL. `http://127.0.0.1:8080`, `https://...`, and shorthand `http:127.0.0.1:8080` all work. |
| `Ram_limit_percent` | `95` (1..100) | If memory usage reaches this percent, the service restores CPU policy and exits with code `137` (`ram_limit_reached` event). |
| `Sharding` | `2` | MultiShard count (positive integer), or `"unlimited"` / `"auto"` / `0` to create shards on demand. |
| `MultiShard_log` | `""` (off) | Optional shard log file or directory. Missing/empty means no log is stored and searches still run normally. A directory writes `multishard.jsonl` inside it. |
| `MultiShard_sleep_after` | `30.0` | Seconds without requests before an idle shard sleeps (worker shuts down); next search wakes it. If unset, `Afk_time` governs shard sleep, then 30. |
| `MultiShard_capacity` | `10` | Searches handled per shard per wave. |
| `MultiShard_memory_mb` | `10.0` | Per-shard result memory budget; oversized results return an honest error and log `memory_limit_exceeded` when logging is enabled. |
| `Description` | `""` | Default description for shards without `MultiN_description`. |
| `MultiN_name` / `MultiN_description` | auto | Named multi entries (`Multi1_name`, `Multi1_description`, `Multi2_name`, …), exposed in shard status and LLM context. |

Advanced keys (defaults shown in `afk_config.json`):

| Key | Default | Meaning |
|---|---|---|
| `Poll_interval` | `2.0` | Seconds between `/stats` polls. |
| `Sleep_cores` | `true` | Try to offline non-best cores (sysfs `cpuN/online`). |
| `Best_cores` | `1` | How many top-ranked cores stay active/pinned. |
| `Protect_cpu0` | `true` | Never offline CPU0. |
| `Min_online_cores` | `1` | Safety floor for online cores. |
| `Cooldown_seconds` | `1` | Anti-flap delay before entering AFK after a transition. |
| `Dry_run` | `false` | Log decisions without changing affinity/sysfs. |
| `Engine_pid` | `0` | `0` auto-detects the `neel-search` process. |
| `Max_log_mb` | `10.0` | Rotate `events.jsonl` / `metrics.jsonl` over this size. |
| `Max_metrics_rows` | `2000` | Keep only the newest N metric lines. |
| `Stats_timeout` | `3.0` | Timeout for `/stats` requests. |
| `Metrics_interval` | `5.0` | Minimum seconds between metric log rows. |
| `Log_interval` | `10.0` | Periodic log line interval. |
| `Insecure_tls` | `false` | Allow self-signed HTTPS (use only for trusted local hosts). |
| `Llm` | disabled | Optional OpenAI-compatible notifier (see below). |

## Files written when `Indexed: true`

- `status.json` — latest full status (top-level `Afk`, `Afk_time`, `Indexed`,
  `Directory`, `Url`, topology, affinity, metrics, usage peaks, rules, last
  transition).
- `index.json` — compact index with summary, rules, metrics, recent 100 events.
- `events.jsonl` — append-only event log (`daemon_start`, `enter_afk`,
  `exit_afk`, `llm_notify`, `benchmark_complete`, `daemon_stop`, …).
- `metrics.jsonl` — bounded time-series of CPU %, memory %, disk %, engine RSS,
  threads, engine CPU %, load1, AFK state.
- `llm_context.json` — ready-to-inject context for any LLM.
- `benchmark.json` — latest low/high load benchmark result (CPU, memory,
  storage/disk, engine RSS/threads/CPU, latency percentiles, throughput,
  per-request provider status; `--benchmark-live` uses unique query suffixes so
  runs bypass the 300s cache).
- `cpu_policy_state.json` — crash-recovery record (auto-removed after restore).

CPU percentages are labelled with `cpu_source`: `proc_stat` on normal Linux,
or `proc_sum_fallback` when the container provides a frozen `/proc/stat` (the
fallback sums visible `/proc/<pid>` CPU time; engine CPU is measured from the
engine process's own `/proc/<pid>/stat`). Memory and disk come from
`/proc/meminfo` and `shutil.disk_usage`; RSS/threads/CPU from the engine PID.

## Policy rules (built in)

1. **idle_entry** — enter AFK after `Afk_time` seconds with no real activity.
2. **activity_wake** — any real search/API activity wakes immediately.
3. **best_core_first** — rank cores by max frequency from
   `/sys/devices/system/cpu/cpuN/cpufreq/cpuinfo_max_freq` (tie: higher CPU id);
   pin the engine to `Best_cores` (here CPUs 6 and 7 are 2.2 GHz best; CPU7 wins
   the tie).
4. **safe_offline** — never try to offline cores until affinity pinning
   succeeds; never offline CPU0 if protected; keep `Min_online_cores` online.
5. **always_restore** — wake slept cores and restore the original affinity on
   wake, SIGINT/SIGTERM, exit, and recover a stale state file after a crash.
6. **honest_degradation** — kernel/root permission failures are written to
   `degraded_reasons` and logs; they are never faked as success.
7. **bounded_storage** — rotate logs and cap metrics rows.
8. **url_policy** — only http/https with a host; shorthand normalized; timeouts.
9. **llm_privacy** — API keys only from the env var named by `Llm.Api_key_env`;
   keys never appear in JSON/logs.
10. **indexed_output** — atomic writes only when `Indexed` is true.
11. **ram_guard** — when memory reaches `Ram_limit_percent` (default 95%),
    restore CPU policy and terminate with exit code 137; never keep running
    silently.
12. **shard_policy** — MultiShard shards handle up to `MultiShard_capacity`
    (default 10) searches and `MultiShard_memory_mb` (default 10 MB) each, sleep
    after `MultiShard_sleep_after` idle seconds, and write shard logs only when
    `MultiShard_log` is a non-empty writable path.

Activity detection polls `/stats` and subtracts its own `/stats` polls from the
server's `requests` counter; `searches`, `cache_hits`, and counter resets also
count as activity.

## MultiShard (native Rust: `src/multishard.rs` / `neel-multishard`)

`MultiShard` is the sharded search runner built on the same config file. It is
implemented in Rust (`src/multishard.rs`, CLI `src/bin/neel-multishard.rs`) and
built by `cargo build --release` as a lightweight stripped binary
(`target/release/neel-multishard`, ~2.2 MB). `MultiShard.py` is a thin Python
compatibility shim that runs the binary in `--stdio` JSON-lines mode, so the
same `import MultiShard` / `SearchAfk` Python API stays available without
Python worker threads. It runs real `GET /api/search` requests through named
shards:

- Default shard budget: **10 searches per wave and 10 MB of result data per
  shard** (`MultiShard_capacity`, `MultiShard_memory_mb`).
- **More than 10 searches / results:** `search_many([...])` distributes the
  batch across available shards; `Sharding: "unlimited"` grows the pool by
  `ceil(queries / MultiShard_capacity)` shards. `merge=True` merges and
  dedupes result URLs across queries and records `shards_used` plus per-shard
  `shard_counts` (how many searches each shard handled).
- **Scaling:** any positive `Sharding` count works; the second shard is added
  for overflow/parallel batches and further shards scale the same way.
- **Idle sleep:** after `MultiShard_sleep_after` seconds without a request, a
  shard shuts its worker thread down and reports `state: "sleeping"`; the next
  request wakes it (`wake_count`, `sleep_count` in status). When
  `MultiShard_sleep_after` is unset, `Afk_time` is the idle-sleep knob (then
  default 30).
- **Named entries:** `Multi1_name`, `Multi1_description`, `Multi2_name`, … and
  `Description` appear as each shard's `name`/`description`.
- **Optional logs:** `MultiShard_log` empty/absent → no log file/directory is
  created and no error is raised (`MultiShard_log: null` in status). Set it to a
  directory or `.jsonl`/`.log` path to record `manager_start`,
  `shard_create`, `shard_wake`, `search_dispatch`, `search_complete`,
  `shard_sleep`, `memory_limit_exceeded`, `ram_limit_reached`, `manager_stop`.
  If the configured path is unwritable, `log_error` reports why and searches
  continue without file logging.
- **RAM guard:** every operation checks `/proc/meminfo`; at
  `Ram_limit_percent` (default 95%) it closes shards and raises/exits `137`.

```bash
./target/release/neel-multishard --config afk_config.json --status
./target/release/neel-multishard --config afk_config.json --query "python programming language" --limit 10
./target/release/neel-multishard --config afk_config.json --query "rust release" --query "python release" --merge --limit 5
# Python shim (same native binary):
python3 MultiShard.py --config afk_config.json --status
```

Rust CLI flags: `--config PATH`, `-q/--query TEXT` (repeat for batches),
`--limit N`, `--deep N`, `--merge`, `--status`, `--sleep-after SEC`,
`--timeout SEC`, `--stdio` (JSON-lines mode for wrappers), `--help`,
`--version`.

Python API (same config as `neel_afk.py`):

```python
from SearchEngine import SearchAfk
import MultiShard

afk = SearchAfk("afk_config.json")
print(afk.status())
print(afk.search("python programming language", limit=10))
print(afk.search_many(["rust release", "python release"], limit=5, merge=True))
print(afk.shard_status())
afk.shutdown()

ms = MultiShard.MultiShard.from_config("afk_config.json")
print(ms.status())
ms.close()
```

`SearchAfk` extends `AfkController` (same `start`/`poll_once`/`snapshot`/`run`/
`shutdown`) and adds `status()`, `search()`, `search_many()`, and
`shard_status()`; its sharded operations go through the
`MultiShard` wrapper to the native Rust binary. `from neelsearch import
NeelSearchEngine` remains unchanged. Build the binary first with
`cargo build --release`; set `NEEL_MULTISHARD_BIN` to override its path.

## RAM safety cutoff

Both `neel_afk.py` (controller, status, benchmark, daemon) and the native Rust
`neel-multishard` (`src/multishard.rs`) check memory usage (`used_percent` from
`/proc/meminfo`). When it reaches `Ram_limit_percent` (default 95):

1. a `ram_limit_reached` event records the measured percent and limit;
2. CPU policy is restored on shutdown (same as SIGTERM/exit);
3. the CLI exits with status `137` and prints the reason to stderr.

No process can guarantee instant termination under a hard kernel OOM, but this
guard is checked on every poll/operation/benchmark sample and during the
MultiShard watchdog loop.

## On-device LLM setup

The LLM can run locally on the same device. See [SETUP.md](SETUP.md) for
copy-paste steps, and `example_ondevice_llm.py` for a complete script that
reads the same `afk_config.json` as `SearchAfk`/`MultiShard`:

- **Engine answers:** start Ollama/llama.cpp/LM Studio, set
  `OPENAI_API_KEY=local`, `OPENAI_BASE_URL=http://127.0.0.1:11434/v1`,
  `OPENAI_MODEL=llama3.2`, then start `./target/release/neel-search`.
  `/health` shows `ai_enabled: true` and `/api/search` returns cited `answer`.
- **AFK notifications:** set `Llm.Enabled: true`, `Llm.Url` to the full
  `.../v1/chat/completions` endpoint (e.g.
  `http://127.0.0.1:11434/v1/chat/completions`), `Llm.Model`, and optional
  `Llm.Api_key_env`.
- **Your own script:** `python3 example_ondevice_llm.py --config afk_config.json
  --query "..." --limit 10` (or `--no-llm` to test search only). It uses
  `SearchAfk` + `MultiShard` so URLs, models, and config always match
  NeelSearchEngine.

## Try it

```bash
# First time: write sample config
python3 neel_afk.py --init-config afk_config.json

# Snapshot status / inspect detected CPU topology and engine PID
python3 neel_afk.py --status

# Run forever (Ctrl-C restores everything); or demo for 12 seconds
python3 neel_afk.py
python3 neel_afk.py --duration 12 --force-afk

# Safe test with no system changes
python3 neel_afk.py --duration 10 --force-afk --dry-run

# Print LLM-ready context
python3 neel_afk.py --llm-context

# Benchmark low load vs high search load (cached or --benchmark-live)
python3 neel_afk.py --benchmark --benchmark-requests 6 --benchmark-concurrency 2
python3 neel_afk.py --benchmark --benchmark-live --benchmark-requests 4 --benchmark-concurrency 2

# Sharded searches via native MultiShard and SearchAfk
./target/release/neel-multishard --config afk_config.json --status
./target/release/neel-multishard --config afk_config.json --query "python programming language" --limit 10
python3 MultiShard.py --config afk_config.json --status

# Unit tests (Rust engine + MultiShard, then Python AFK/shim)
cargo test
python3 -m unittest -v test_neel_afk test_multishard
```

Note: on this Android/container environment the sysfs `cpuN/online` files are
not writable, so AFK mode still pins the engine process to the best core via
`os.sched_setaffinity` and reports the offline attempts as degraded/permission
denied. On a rooted/privileged device those cores can actually be offlined.
Also, `/proc/stat` is static/frozen here, so the benchmark's system CPU
measurement uses `proc_sum_fallback` over visible `/proc/<pid>` processes while
engine CPU still comes from the engine's own `/proc/<pid>/stat`.

## LLM integration

Two ways to plug this into an LLM:

1. **Pull/inject context** — read `afk_out/llm_context.json` (or pipe
   `python3 neel_afk.py --llm-context`) into your LLM system/user prompt. It
   includes the current `Afk` state, CPU topology, usage, endpoints, rules and
   suggested instructions.
2. **Push notifications** — enable `Llm.Enabled` and set `Llm.Url` to any
   OpenAI-compatible chat-completions endpoint (`http://` local or `https://`
   remote). Put the key in the environment variable named by `Llm.Api_key_env`
   (default `OPENAI_API_KEY`). On every enter/exit-AFK transition the daemon
   POSTs a compact JSON context (model, messages, temperature 0.1); failures are
   logged and never break search or policy restore.

The LLM endpoints listed in `llm_context.json` are built from the user-editable
`Url`, so changing `http://...` to `https://...` updates all search/stats/page
links automatically.
