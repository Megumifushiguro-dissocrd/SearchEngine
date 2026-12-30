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
  "Url": "http://127.0.0.1:8080"
}
```

| Key | Type | Meaning |
|---|---|---|
| `Afk` | `true` or `false` | `true` = force AFK mode immediately on start; `false` = auto-detect idle using `Afk_time`. Runtime state is also reported as `"Afk": true/false` in `status.json`. |
| `Afk_time` | integer seconds only | Idle time before auto AFK (1..86400). Strings like `"30m"` or floats are rejected. |
| `Indexed` | `true` or `false` | When `true`, atomic JSON/JSONL files are written to `Directory`. When `false`, nothing is written. |
| `Directory` | path | Output directory for `.json` / `.jsonl` files. Relative paths resolve next to the config file. |
| `Url` | http/https URL | Search engine base URL. `http://127.0.0.1:8080`, `https://...`, and shorthand `http:127.0.0.1:8080` all work. |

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

Activity detection polls `/stats` and subtracts its own `/stats` polls from the
server's `requests` counter; `searches`, `cache_hits`, and counter resets also
count as activity.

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

# Unit tests
python3 -m unittest -v test_neel_afk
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
