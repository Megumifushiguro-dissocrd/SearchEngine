# NeelSearchEngine — Phone Tutorial (setup, examples, on-device LLM)

This is the complete start-to-finish guide for running **NeelSearchEngine** on
your phone: the Rust search engine, native Rust **MultiShard**, the **AFK**
supervisor, and optional **on-device LLM** integration. No paid API key is
required.

> Tested environment: OpenCode Mobile Ubuntu / Termux-like shell on Android.
> Commands assume `bash` and the repo root as the current directory unless
> noted otherwise.

---

## 0. Already set up? Quick refresh

If `/root/projects/search-engine` already exists on your phone:

```bash
cd /root/projects/search-engine
export PATH="$HOME/.cargo/bin:$PATH"
git pull origin main
cargo build --release
./target/release/neel-multishard --config afk_config.json --status
```

If your copy lives elsewhere (for example `~/SearchEngine`), use that folder
for `cd` instead.

---

## 1. What you get

| Piece | File / binary | Language | Purpose |
|---|---|---|---|
| Search engine server + CLI | `target/release/neel-search` | Rust | Scrapes DuckDuckGo Lite, Bing RSS, Wikipedia; web UI + JSON API |
| Search Python wrapper | `neelsearch.py` | Python | `from neelsearch import NeelSearchEngine` |
| Native MultiShard | `target/release/neel-multishard` | Rust (~2.2 MB) | Sharded searches, idle sleep, logs, named shards, RAM guard |
| Python MultiShard shim | `MultiShard.py` | Python | Thin `--stdio` wrapper over the Rust binary |
| AFK supervisor | `neel_afk.py` | Python stdlib | Idle detection, best-core pinning, JSON/LLM context, benchmark |
| SearchAfk entry | `SearchEngine.py` | Python | `from SearchEngine import SearchAfk` |
| Local LLM example | `example_ondevice_llm.py` | Python | Uses your local OpenAI-compatible model with search results |
| Examples | `examples/` | Python/shell/JSON | Copy-paste runnable examples |

---

## 2. Prerequisites on your phone

You need:

- `git`
- Rust / Cargo (`rustc`, `cargo`)
- Python 3 with `pip` (runtime modules are stdlib-only; `pip install .` also needs setuptools/wheel and Rust/Cargo; prebuilt wheels bundle the Rust binaries)
- `curl` (for quick checks)

Check:

```bash
git --version
python3 --version
cargo --version || echo "add ~/.cargo/bin to PATH"
```

If `cargo` is not found:

```bash
export PATH="$HOME/.cargo/bin:$PATH"
```

Add that line to your `~/.bashrc` if you want it permanent.

---

## 3. Get the code, build, or pip install

### Install with pip (no manual Cargo step for prebuilt wheels)

From a checkout on the phone, this builds the Rust binaries during wheel
creation and installs the package + commands (`neel-search`,
`neel-multishard`, `neel-afk`):

```bash
cd /root/projects/search-engine
export PATH="$HOME/.cargo/bin:$PATH"
python3 -m pip install .
# Later, after publishing to PyPI:
# pip install NeelSearchEngine
```

Or build and install a local wheel:

```bash
bash scripts/build_package.sh
python3 -m pip install --force-reinstall dist/*.whl
```

The installed wheel contains both native binaries, so Rust/Cargo is only
needed when installing from source or building a wheel. The local phone wheel
is `manylinux_2_34_aarch64`; build on other platforms for other architectures.
See [PUBLISHING.md](PUBLISHING.md) for uploading to PyPI (published since
0.2.2: <https://pypi.org/project/NeelSearchEngine/>).

### First time (clone)

```bash
cd /root/projects          # or your own folder
git clone https://github.com/Megumifushiguro-dissocrd/SearchEngine.git search-engine
cd search-engine
```

### Update an existing copy

```bash
cd /root/projects/search-engine
git pull origin main
```

If `git pull` refuses because of local changes, run `git status` first and
back up anything you changed before continuing.

### Build release binaries

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release
```

This builds both:

- `target/release/neel-search` (~3.4 MB)
- `target/release/neel-multishard` (~2.2 MB)

Run the tests once to confirm everything matches:

```bash
cargo test
python3 -m unittest test_neel_afk test_multishard
```

On the phone, the Rust release build can take a couple of minutes; that is
normal because release optimizations are enabled.

---

## 4. Start NeelSearchEngine

Open a terminal in the repo and start the server (it binds `127.0.0.1:8080`):

```bash
cd /root/projects/search-engine
./target/release/neel-search
```

Leave that terminal running. Open a second terminal for searches and examples.

Check it is alive:

```bash
curl -s http://127.0.0.1:8080/health
# {"ai_enabled":false,"status":"ok","version":"<current>"}

curl -s "http://127.0.0.1:8080/api/search?q=python+programming+language&limit=3"
```

If port 8080 is busy, start on another port and update `Url` in
`afk_config.json` to the same URL:

```bash
PORT=8090 ./target/release/neel-search
```

### Run the server in the background (optional)

```bash
nohup ./target/release/neel-search >/tmp/neel-search.log 2>&1 &
echo $! >/tmp/neel-search.pid
```

To stop it later:

```bash
kill "$(cat /tmp/neel-search.pid)" 2>/dev/null || pkill -f './target/release/neel-search'
```

### Direct CLI without the server

```bash
./target/release/neel-search search "python programming language"
./target/release/neel-search page "https://example.com"
```

---

## 5. Basic Python usage

From the repo directory:

```python
from neelsearch import NeelSearchEngine

engine = NeelSearchEngine()
data = engine.search("python programming language")
print(data["count"])
print(data["providers"])       # per-provider ok / empty / error
for r in data["results"][:5]:
    print(r["title"], r["url"], r["engine"])

page = engine.page(data["results"][0]["url"])
print(page["title"], page["truncated"])
print(page["text"][:400])
```

Or run the example directly:

```bash
python3 examples/search_basic.py --query "python programming language" --show 5
python3 examples/search_basic.py --query "rust release" --deep 1 --page
```

The output prints each provider's honest status. If DuckDuckGo/Bing/Wikipedia
rate-limit or block a request, that provider is reported as `error` or `empty`;
results are never fabricated.

---

## 6. Configure AFK + MultiShard (`afk_config.json`)

Generate the default config:

```bash
python3 neel_afk.py --init-config afk_config.json --force
```

Or copy a smaller sample:

```bash
cp examples/configs/minimal.json afk_config.json
```

Key fields:

| Key | Example | Meaning |
|---|---|---|
| `Afk` | `false` | `true` forces AFK mode immediately; `false` auto-detects idle |
| `Afk_time` | `30` | Idle seconds before auto AFK (integer seconds only) |
| `Indexed` | `true` | Write AFK JSON/JSONL outputs into `Directory` |
| `Directory` | `"./afk_out"` | AFK outputs directory |
| `Url` | `"http://127.0.0.1:8080"` | Running engine URL |
| `Ram_limit_percent` | `95` | At or above this RAM %, stop with exit code `137` |
| `Sharding` | `2` or `"unlimited"` | Number of shards, or grow shards on demand |
| `MultiShard_capacity` | `10` | Searches per shard per wave |
| `MultiShard_memory_mb` | `10` | Result budget per shard |
| `MultiShard_sleep_after` | `30` | Idle seconds before a shard sleeps (unset → `Afk_time`, then 30) |
| `MultiShard_log` | `""` | Optional shard log path; empty = no logs, still runs |
| `Multi1_name` / `Multi1_description` | `"alpha"` / `"Primary shard"` | Named shard labels |
| `Multi2_name` / `Multi2_description` | `"beta"` / `"Overflow shard"` | More named shards |

`Sharding` examples:

- `"Sharding": 1` → one shard.
- `"Sharding": 2` → two shards; with capacity 10, up to 20 searches per wave.
- `"Sharding": "unlimited"` → for a batch, creates
  `ceil(queries / MultiShard_capacity)` shards.

Optional shard log: set `"MultiShard_log": "./shard_logs"` (directory) or
`"MultiShard_log": "./shard_logs/multishard.jsonl"` (file). If the path is
missing or empty, no log is stored and shard searches still work normally.

---

## 7. MultiShard examples

### Native Rust CLI (no Python needed)

```bash
./target/release/neel-multishard --config afk_config.json --status

./target/release/neel-multishard --config afk_config.json \
  --query "python programming language" --limit 10

./target/release/neel-multishard --config afk_config.json \
  --query "rust release" --query "python release" --merge --limit 5
```

Or via the helper script:

```bash
examples/native_multishard.sh --status
examples/native_multishard.sh --query "python programming language" --limit 5
examples/native_multishard.sh --query "rust release" --query "python release" --merge --limit 3
```

Useful flags: `--config PATH`, `-q/--query TEXT` (repeat), `--limit N`,
`--deep N`, `--merge`, `--status`, `--sleep-after SEC`, `--timeout SEC`,
`--stdio`.

### Python `SearchAfk` + `MultiShard`

```python
from SearchEngine import SearchAfk

afk = SearchAfk("afk_config.json")
try:
    print(afk.status())                  # AFK snapshot
    print(afk.shard_status())            # shards, states, names, log path
    print(afk.search("python programming language", limit=5))
    batch = afk.search_many(
        ["rust release", "python release"],
        limit=3,
        merge=True,
    )
    print(batch["count"], batch["shards_used"], batch["errors"])
finally:
    afk.shutdown()
```

Note: `SearchAfk` is the Python AFK controller; its sharded search calls go
through `MultiShard.py`, which runs the native Rust `neel-multishard` binary.
The Python status snapshot and config remain compatible with the repo config.

Run the example:

```bash
python3 examples/sharded_afk.py --config afk_config.json \
  --single "python programming language" --limit 5

python3 examples/sharded_afk.py --config afk_config.json \
  --query "rust release" --query "python release" --limit 3 --merge

python3 examples/sharded_afk.py --config afk_config.json --status
```

### RAM guard

Both `neel_afk.py` and `neel-multishard` check memory usage. At
`Ram_limit_percent` (default `95`), they log `ram_limit_reached`, restore CPU
policy where applicable, and exit with code `137`.

Safe test without actually filling RAM (uses threshold `1%`):

```bash
python3 - <<'PY'
import json
c = json.load(open("afk_config.json"))
c["Ram_limit_percent"] = 1.0
c["Directory"] = "/tmp/neel_ram_test"
c["MultiShard_log"] = ""
json.dump(c, open("/tmp/neel_ram_test.json", "w"), indent=2)
PY
./target/release/neel-multishard --config /tmp/neel_ram_test.json --status
echo "exit=$?"   # expect 137
```

---

## 8. On-device LLM (optional)

You can run the model locally on the phone with Ollama, llama.cpp server, or
LM Studio. No paid key is required.

### Option A — engine's built-in cited `answer`

Start your local OpenAI-compatible server, then start `neel-search` with:

Ollama example (default port `11434`):

```bash
ollama serve
ollama pull llama3.2

export OPENAI_API_KEY=local          # dummy non-empty key; Ollama accepts it
export OPENAI_BASE_URL=http://127.0.0.1:11434/v1
export OPENAI_MODEL=llama3.2
./target/release/neel-search
```

llama.cpp example:

```bash
llama-server -m /path/to/model.gguf --port 8081
export OPENAI_API_KEY=local
export OPENAI_BASE_URL=http://127.0.0.1:8081/v1
export OPENAI_MODEL=local-model
./target/release/neel-search
```

Then check:

```bash
curl -s http://127.0.0.1:8080/health
# "ai_enabled": true
curl -s "http://127.0.0.1:8080/api/search?q=python+programming+language&limit=3"
```

Important URL difference:

- Engine env `OPENAI_BASE_URL` is the base URL **without**
  `/chat/completions`, e.g. `http://127.0.0.1:11434/v1`.
- `afk_config.json` `Llm.Url` is the **full** endpoint, e.g.
  `http://127.0.0.1:11434/v1/chat/completions`.

### Option B — AFK transition notifications

Copy the example config and edit model/port if needed:

```bash
cp examples/configs/ondevice_llm.json afk_config.json
export OPENAI_API_KEY=local
python3 neel_afk.py --config afk_config.json
```

On `enter_afk` / `exit_afk`, the daemon POSTs context to `Llm.Url`. If the
local model is offline, the failure is logged and search/AFK policy keep
working.

### Option C — your own script using search results

```bash
python3 example_ondevice_llm.py --config afk_config.json \
  --query "python programming language" --limit 5
```

If no local LLM is running yet, test search-only mode:

```bash
python3 example_ondevice_llm.py --config afk_config.json \
  --query "python programming language" --limit 3 --no-llm
```

Checklist for matching URLs/ports:

1. `afk_config.json` `Url` matches the running engine (`http://127.0.0.1:8080`).
2. `Llm.Url` is the full local `.../v1/chat/completions` endpoint.
3. `OPENAI_BASE_URL` for the engine has no `/chat/completions`.
4. Use `127.0.0.1` for on-device services.

---

## 9. AFK supervisor

Snapshot without changing CPU policy:

```bash
python3 neel_afk.py --config afk_config.json --status
```

Safe dry run with forced AFK:

```bash
python3 neel_afk.py --config afk_config.json --duration 12 --force-afk --dry-run
```

Run for real:

```bash
python3 neel_afk.py --config afk_config.json
```

What happens:

- After `Afk_time` idle seconds, the daemon ranks CPU cores by max frequency,
  pins `neel-search` to the best core(s) (`sched_setaffinity`), and attempts to
  offline weaker cores through `/sys/devices/system/cpu/cpuN/online`.
- Real `/api/search` activity wakes it and restores affinity/cores.
- `SIGINT`/`SIGTERM`/exit restores state; crash recovery restores stale state.
- If the kernel denies core offlining (common in unprivileged phone
  containers), the exact permission error is reported in `degraded_reasons`;
  it is never faked as success.
- Outputs in `Directory` when `Indexed` is true: `status.json`, `index.json`,
  `llm_context.json`, `events.jsonl`, `metrics.jsonl`, `benchmark.json`.

Benchmark examples:

```bash
python3 neel_afk.py --config afk_config.json --benchmark --benchmark-requests 12 --benchmark-concurrency 4
python3 neel_afk.py --config afk_config.json --benchmark --benchmark-live --benchmark-requests 4 --benchmark-concurrency 2
```

---

## 10. Examples folder

All examples are listed in [`examples/README.md`](examples/README.md):

| File | Purpose |
|---|---|
| `examples/search_basic.py` | Basic search + provider status + optional page fetch |
| `examples/sharded_afk.py` | `SearchAfk` + MultiShard single/batch/merge/status |
| `examples/native_multishard.sh` | Native Rust `neel-multishard` CLI wrapper |
| `examples/configs/minimal.json` | Minimal AFK + MultiShard config |
| `examples/configs/ondevice_llm.json` | Local LLM config example |
| `example_ondevice_llm.py` | Local LLM question-answering script using `SearchAfk` |

Quick runs:

```bash
python3 examples/search_basic.py --query "python programming language" --show 5
python3 examples/sharded_afk.py --config afk_config.json --status
python3 examples/sharded_afk.py --config afk_config.json --single "python programming language" --limit 5
python3 examples/sharded_afk.py --config afk_config.json --query "rust release" --query "python release" --merge --limit 3
examples/native_multishard.sh --status
```

---

## 11. Troubleshooting

| Problem | Fix |
|---|---|
| `cargo: command not found` | `export PATH="$HOME/.cargo/bin:$PATH"` (only needed for source installs/builds; prebuilt wheels bundle Rust binaries) |
| `cargo not found while building` on Termux/Android | No glibc wheel matches bionic libc: `pkg update && pkg install -y rust`, then `pip install NeelSearchEngine` again (0.2.6+ prints this fix automatically) |
| `NeelSearchEngine` not found by pip | Published on PyPI since 0.2.2 — check `pip index versions NeelSearchEngine`; if your platform has no wheel, pip falls back to the sdist (needs Cargo). See [PUBLISHING.md](PUBLISHING.md) |
| `neel-multishard binary not found` | Run `cargo build --release`; or set `NEEL_MULTISHARD_BIN=/path/to/neel-multishard` |
| `neel-search binary not found` | Run `cargo build --release` |
| Port 8080 busy | Start server with `PORT=8090 ./target/release/neel-search` and set `Url` to `http://127.0.0.1:8090` |
| Search error `all engines failed` (old binary) | Rebuild with `cargo build --release`; current versions report per-provider errors instead |
| Provider shows `error` / `empty` | Upstream rate-limit/anti-bot/transient failure; wait/retry later or rephrase query. Results are never invented |
| `config error: Sharding ...` | Use a positive integer or `"unlimited"`/`"auto"`/`0` |
| `ConfigError: Afk_time must be ...` | Use integer seconds only, e.g. `30` (not `"30m"`) |
| `Insecure_tls=true is not supported` in MultiShard | Use an `http://` local engine URL or valid TLS; native MultiShard validates certificates |
| MultiShard log not created | Expected when `MultiShard_log` is empty/missing. Set a writable file/dir path to enable |
| RAM limit exit `137` | Memory reached `Ram_limit_percent` (default 95%). Free RAM or raise the limit carefully |
| Core offline `PermissionError` in `degraded_reasons` | Device/container forbids writing `cpuN/online`; affinity pinning still works, and the limitation is reported honestly |
| Local LLM connection refused | Start Ollama/llama.cpp/LM Studio and verify `Llm.Url` / `OPENAI_BASE_URL` |
| `git pull` rejected | Check `git status`; back up local changes before updating |

---

## 12. Command cheat sheet

```bash
# install / package
python3 -m pip install .
# or: pip install NeelSearchEngine   (after PyPI upload)
bash scripts/build_package.sh

# build
cargo build --release

# server + checks
./target/release/neel-search
curl -s http://127.0.0.1:8080/health

# CLI search
./target/release/neel-search search "python programming language"
./target/release/neel-search page "https://example.com"

# native MultiShard
./target/release/neel-multishard --config afk_config.json --status
./target/release/neel-multishard --config afk_config.json --query "python programming language" --limit 5
./target/release/neel-multishard --config afk_config.json --query "rust release" --query "python release" --merge --limit 3

# AFK
python3 neel_afk.py --config afk_config.json --status
python3 neel_afk.py --config afk_config.json --duration 12 --force-afk --dry-run

# tests
cargo test
python3 -m unittest test_neel_afk test_multishard

# examples
python3 examples/search_basic.py --query "python programming language" --show 5
python3 examples/sharded_afk.py --config afk_config.json --single "python programming language" --limit 5
examples/native_multishard.sh --status
```

For deeper reference see [README.md](README.md), [SETUP.md](SETUP.md),
[AFK.md](AFK.md), and [RULES.md](RULES.md).
