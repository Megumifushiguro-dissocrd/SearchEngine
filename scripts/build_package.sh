#!/usr/bin/env bash
# Build the NeelSearchEngine Python wheel + sdist (bundles both Rust binaries).
#
# Uses an isolated venv with the modern `build` toolchain on purpose: PyPI
# requires PEP 503 normalized artifact filenames (neelsearchengine-*) and a
# matching normalized .dist-info directory inside the wheel. The distro python
# (setuptools 68) names artifacts after the raw metadata name
# (NeelSearchEngine-*) and uploads get rejected with HTTP 400. The metadata
# display name stays "NeelSearchEngine"; only filenames/dist-info are
# normalized, and `pip install NeelSearchEngine` keeps working (pip normalizes
# names per PEP 503).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

VENV="$ROOT/.buildvenv"
if [ ! -x "$VENV/bin/python" ]; then
  python3 -m venv "$VENV"
fi
"$VENV/bin/pip" install -q --upgrade pip build

rm -rf build dist ./*.egg-info
# Set NEEL_SKIP_RUST_BUILD=1 to reuse binaries already in target/.
"$VENV/bin/python" -m build --outdir dist

# Sanity check: PyPI only accepts PEP 503 normalized filenames.
for f in dist/*; do
  case "$(basename "$f")" in
    neelsearchengine-*) ;;
    *) echo "ERROR: unexpected artifact name (PyPI needs neelsearchengine-*): $f" >&2; exit 1 ;;
  esac
done

ls -lh dist