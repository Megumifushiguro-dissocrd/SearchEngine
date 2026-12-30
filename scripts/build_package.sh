#!/usr/bin/env bash
# Build the NeelSearchEngine Python wheel + sdist (bundles both Rust binaries).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

rm -rf build dist ./*.egg-info

if python3 -c "import build" >/dev/null 2>&1; then
  python3 -m build --outdir dist
else
  python3 -m pip wheel . --no-deps --no-build-isolation -w dist
  python3 setup.py sdist --dist-dir dist
fi

ls -lh dist
