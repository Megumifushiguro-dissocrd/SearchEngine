#!/usr/bin/env bash
# Run the native Rust MultiShard binary with the repo config.
#
# Examples:
#   examples/native_multishard.sh
#   examples/native_multishard.sh --status
#   examples/native_multishard.sh --query "python programming language" --limit 5
#   examples/native_multishard.sh --query "rust release" --query "python release" --merge --limit 3
#
# Override config with: CONFIG=/path/to/afk_config.json examples/native_multishard.sh --status
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="$ROOT/target/release/neel-multishard"
CONFIG="${CONFIG:-$ROOT/afk_config.json}"

if [[ ! -x "$BIN" ]]; then
  echo "neel-multishard not built yet — run: (cd \"$ROOT\" && cargo build --release)" >&2
  exit 1
fi

if [[ $# -eq 0 ]]; then
  set -- --status
fi

exec "$BIN" --config "$CONFIG" "$@"
