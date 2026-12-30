# Publishing NeelSearchEngine to PyPI (`pip install NeelSearchEngine`)

The repository is now a real Python package:

- PyPI distribution name: **`NeelSearchEngine`**
- Python import: **`from neelsearch import NeelSearchEngine`**
- Console commands installed: `neel-search`, `neel-multishard`, `neel-afk`
- Python modules installed: `neelsearch`, `SearchEngine`, `MultiShard`, `neel_afk`
- The wheel bundles both native Rust binaries (`neel-search` and
  `neel-multishard`) inside `neel_search_bin/`, so users who install a
  prebuilt wheel do **not** need Rust/Cargo.
- Installing from source (`.`, git checkout, or sdist) runs
  `cargo build --release --locked` during the build; that path needs Rust.

> **Status:** the package metadata and local wheel are ready, but
> `pip install NeelSearchEngine` from PyPI will only work after the wheel/sdist
> are uploaded to PyPI (an account/API token or trusted-publishing setup is
> required). Until then use `pip install .` from this checkout or install the
> built wheel from `dist/`.

## 1. Install locally right now

From the repository root on the phone:

```bash
cd /root/projects/search-engine
export PATH="$HOME/.cargo/bin:$PATH"
python3 -m pip install .
```

Or build a wheel and install it (also works in a venv):

```bash
bash scripts/build_package.sh       # creates dist/*.whl and dist/*.tar.gz
python3 -m pip install --force-reinstall dist/*.whl
```

The wheel built on the phone is platform-specific
(`manylinux_2_34_aarch64`, executable on glibc ≥ 2.34 aarch64 such as the
OpenCode Mobile Ubuntu environment). Do not copy that wheel to x86_64 or
macOS; build a wheel on/for that platform or publish a Rust sdist fallback.

## 2. Build release artifacts

Option A (recommended, if the `build` package is installed):

```bash
python3 -m pip install --user --upgrade build twine
cd /root/projects/search-engine
python3 -m build
```

Option B (offline/phone-friendly, uses existing setuptools + wheel):

```bash
cd /root/projects/search-engine
bash scripts/build_package.sh
```

Both produce `dist/NeelSearchEngine-0.2.2.tar.gz` and a wheel containing:

- `neelsearch.py`, `SearchEngine.py`, `MultiShard.py`, `neel_afk.py`
- `neel_search_bin/__init__.py`
- `neel_search_bin/neel-search` (Rust binary, executable)
- `neel_search_bin/neel-multishard` (Rust binary, executable)

Check package metadata and the wheel before uploading:

```bash
python3 -m twine check dist/*
python3 -m zipfile -l dist/*.whl
```

## 3. Publish to PyPI

Create a PyPI API token at <https://pypi.org/manage/account/token/> with
permission to upload the new `NeelSearchEngine` project, then either export it:

```bash
export TWINE_USERNAME=__token__
export TWINE_PASSWORD=pypi-...   # never commit this value
python3 -m twine upload dist/*
```

or configure `~/.pypirc` and run `python3 -m twine upload dist/*`.

After the upload succeeds, verify from any machine:

```bash
python3 -m pip install --upgrade NeelSearchEngine
neel-search --version
neel-multishard --version
python3 -c "from neelsearch import NeelSearchEngine; print(NeelSearchEngine)"
```

## 4. Platform wheels / CI notes

Only the current host platform is built locally. For broad PyPI coverage,
build on each OS/architecture (Linux x86_64/aarch64, macOS, Windows) in CI
and upload all wheels + the sdist together. Users on a platform without a
matching wheel will fall back to the sdist and need `cargo`/Rust installed
unless you provide a wheel for them.

The wheel tag is controlled by `setup.py`; the default Linux tag is
`manylinux_2_34_<arch>` for x86_64/aarch64 (binaries require at most
`GLIBC_2.34`). Override with `NEEL_WHEEL_PLAT=...` only if you have verified
the target platform compatibility.

## 5. Troubleshooting

| Problem | Fix |
|---|---|
| `cargo not found` during `pip install .` | `export PATH="$HOME/.cargo/bin:$PATH"` or install Rust; prebuilt wheels do not need Cargo |
| `neel-multishard binary not found` | Use the installed package or `cargo build --release` in the repo; verify `python3 -c "import neel_search_bin; print(neel_search_bin.binary_path('neel-multishard'))"` |
| `BackendUnavailable: No module named 'setuptools'` with `--no-build-isolation` | Drop `--no-build-isolation` (pip fetches setuptools/wheel) or install `setuptools wheel` in that venv |
| `No matching distribution found` | The package has not been uploaded to PyPI yet, or your platform lacks a wheel; install from checkout/wheel or build from sdist |
| Wheel installs but `pip` says wrong platform | Rebuild on the target platform; the local wheel is `manylinux_2_34_aarch64` only |
