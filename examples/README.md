# NeelSearchEngine examples

Runnable examples for the phone/on-device tutorial: [../TUTORIAL.md](../TUTORIAL.md).

Build first:

```bash
cd /path/to/SearchEngine
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release
```

Start the engine in one terminal (leave it running):

```bash
./target/release/neel-search
```

Then try the examples from another terminal in the repo directory:

| Example | What it shows | Command |
|---|---|---|
| [`search_basic.py`](search_basic.py) | Python wrapper search, provider status, optional page fetch | `python3 examples/search_basic.py --query "python programming language" --show 5` |
| [`sharded_afk.py`](sharded_afk.py) | `SearchAfk` + native MultiShard search/batch/status | `python3 examples/sharded_afk.py --config afk_config.json --single "python programming language" --limit 5` |
| [`sharded_afk.py`](sharded_afk.py) batch | two queries merged across shards | `python3 examples/sharded_afk.py --config afk_config.json --query "rust release" --query "python release" --limit 3 --merge` |
| [`native_multishard.sh`](native_multishard.sh) | native Rust `neel-multishard` CLI (no Python) | `examples/native_multishard.sh --status` |
| [`configs/minimal.json`](configs/minimal.json) | minimal AFK + MultiShard config | copy to `afk_config.json` or pass with `--config` |
| [`configs/ondevice_llm.json`](configs/ondevice_llm.json) | local Ollama-compatible `Llm` config | copy and edit `Llm.Model`/`Llm.Url` |
| [`../example_ondevice_llm.py`](../example_ondevice_llm.py) | local LLM script matching `afk_config.json` | `python3 example_ondevice_llm.py --config afk_config.json --query "python programming language" --limit 5` |
| [`full_demo.py`](full_demo.py) | ALL-IN-ONE: NeelSearchEngine + MultiShard divide (plan + batch) + KittenBridge with a LOCAL MOCK LLM and FAKE key (no real API calls) | `python3 examples/full_demo.py` (engine server running) |

Notes:

- Examples call the real engine, so upstream search providers may occasionally
  return rate-limit or anti-bot errors; the output reports per-provider status
  honestly instead of inventing results.
- `MultiShard_log` is empty in the sample configs: shards run normally and write
  no shard log. Set it to a directory/file path to enable shard logs.
- For a local LLM, run Ollama/llama.cpp/LM Studio first; see
  [../TUTORIAL.md](../TUTORIAL.md#8-on-device-llm-optional).
