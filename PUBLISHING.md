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

> **Status: PUBLISHED** — first release 0.2.2 (2026-12-30); every release
> since is CI-published via GitHub trusted publishing. Live at
> <https://pypi.org/project/NeelSearchEngine/> — `pip install NeelSearchEngine`
> verified from fresh venvs (console commands, imports and bundled binaries
> all work). Uploaded artifacts use the PyPI-required PEP 503 normalized
> filenames `neelsearchengine-<version>-*.whl` / `neelsearchengine-<version>.tar.gz`.
> The project/display name stays `NeelSearchEngine`; pip matches names
> normalized (PEP 503), so `pip install NeelSearchEngine` and
> `pip install neelsearchengine` install the same package.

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

**Important:** build with the modern `build` toolchain in a venv. The distro
python's setuptools (68.x) names artifacts after the raw metadata name
(`NeelSearchEngine-*`) and does not normalize the wheel's internal
`.dist-info` directory — PyPI **rejects** both with HTTP 400 (see section 6).
The current setuptools normalizes filenames and `.dist-info` to
`neelsearchengine-*` while keeping the `NeelSearchEngine` display name in
metadata.

```bash
cd /root/projects/search-engine
bash scripts/build_package.sh   # creates .buildvenv (gitignored), builds dist/
```

Or manually (reuses binaries already built in `target/release`):

```bash
cd /root/projects/search-engine
python3 -m venv .buildvenv
.buildvenv/bin/pip install -U pip build
NEEL_SKIP_RUST_BUILD=1 .buildvenv/bin/python -m build --outdir dist
```

Both produce `dist/neelsearchengine-<version>.tar.gz` and a wheel containing:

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
permission to upload the `NeelSearchEngine` project, then either export it:

```bash
export TWINE_USERNAME=__token__
export TWINE_PASSWORD=pypi-...   # never commit this value
python3 -m twine upload dist/*
```

or configure `~/.pypirc` (this phone already has one, mode 600, used for the
v0.2.2 upload) and run:

```bash
python3 -m venv /tmp/opencode/twinevenv   # once; system pip is PEP 668-managed
/tmp/opencode/twinevenv/bin/pip install twine
cd /root/projects/search-engine
/tmp/opencode/twinevenv/bin/twine check dist/*
/tmp/opencode/twinevenv/bin/twine upload -r pypi dist/*
```

For a **new version**: bump `version` in `pyproject.toml` (and the Rust
crates), `bash scripts/build_package.sh`, then upload as above. The build
script fails loudly if artifact filenames are not PEP 503 normalized.
(Easier: use the automated tag-release flow — section 4.)

After the upload succeeds, verify from any machine:

```bash
python3 -m pip install --upgrade NeelSearchEngine
neel-search --version
neel-multishard --version
python3 -c "from neelsearch import NeelSearchEngine; print(NeelSearchEngine)"
```

## 4. Trusted publishing via GitHub Actions (recommended, no token)

The repo ships `.github/workflows/publish.yml`. On every `v*` tag push it
runs the test suite (Rust + Python, with a tag-vs-version check), builds
wheels for Linux x86_64 (`ubuntu-latest`) and Linux aarch64
(`ubuntu-24.04-arm`) plus the sdist, and uploads everything to PyPI using
OIDC **trusted publishing** — no API token is stored anywhere, and PEP 740
attestations are generated automatically.

**One-time setup on PyPI** (project page → **Manage** → **Publishing** →
*Add a new publisher*, or
<https://pypi.org/manage/project/NeelSearchEngine/settings/publishing/>):

| PyPI field  | Value                                                |
|-------------|------------------------------------------------------|
| Owner       | `Megumifushiguro-dissocrd`                           |
| Repository  | `SearchEngine`                                       |
| Workflow    | `publish.yml`                                        |
| Environment | `release` (the workflow's publish job uses it)       |

Type these values manually or paste from a plain-text source — copying
rendered chat/docs text can append invisible Unicode characters (U+2069),
which makes PyPI reject perfectly good values ("Invalid repository name",
"Workflow name must end with .yml").

**Releasing a new version:**

1. Bump `version` in `pyproject.toml`, `Cargo.toml` and `Cargo.lock`,
   commit, push to `main`.
2. `git tag v<version> && git push origin v<version>` — the workflow builds
   and publishes automatically.
3. Verify: `pip install --upgrade NeelSearchEngine`.

**Safe dry run** (no upload): Actions → *publish* → *Run workflow* →
`dry_run: true`. A non-dry manual run for an already-published version fails
on PyPI duplicate-file errors by design.

Only Linux wheels are built; macOS/Windows users install from the sdist (needs
Cargo) until more platform wheels join the matrix.

## 5. Platform wheels / CI notes

Only the current host platform is built locally. For broad PyPI coverage,
build on each OS/architecture (Linux x86_64/aarch64, macOS, Windows) in CI
and upload all wheels + the sdist together. Users on a platform without a
matching wheel will fall back to the sdist and need `cargo`/Rust installed
unless you provide a wheel for them. CI currently publishes the two Linux
wheels; Android/Termux (bionic libc, `android_*` tags) can never use
manylinux wheels — its supported path is the sdist + `pkg install rust`
native build, which the 0.2.6 error guidance points to.

The wheel tag is controlled by `setup.py`; the default Linux tag is
`manylinux_2_34_<arch>` for x86_64/aarch64 (binaries require at most
`GLIBC_2.34`). Override with `NEEL_WHEEL_PLAT=...` only if you have verified
the target platform compatibility.

## 6. Troubleshooting

| Problem | Fix |
|---|---|
| `cargo not found` during `pip install .` | `export PATH="$HOME/.cargo/bin:$PATH"` or install Rust; prebuilt wheels do not need Cargo |
| `neel-multishard binary not found` | Use the installed package or `cargo build --release` in the repo; verify `python3 -c "import neel_search_bin; print(neel_search_bin.binary_path('neel-multishard'))"` |
| `BackendUnavailable: No module named 'setuptools'` with `--no-build-isolation` | Drop `--no-build-isolation` (pip fetches setuptools/wheel) or install `setuptools wheel` in that venv |
| `No matching distribution found` | Your platform lacks a wheel (only `manylinux_2_34_aarch64` + sdist are published); build on the target platform or install from the sdist (needs Cargo) |
| Wheel installs but `pip` says wrong platform | Rebuild on the target platform; the local wheel is `manylinux_2_34_aarch64` only |
| Upload `400 ... should contain the normalized project name 'neelsearchengine'` | Artifacts are named `NeelSearchEngine-*` (old setuptools). Rebuild via `scripts/build_package.sh` — current setuptools emits `neelsearchengine-*` filenames |
| Upload `400 ... WHEEL not found at neelsearchengine-<version>.dist-info/WHEEL` | The wheel's internal `.dist-info` dir is not normalized (old setuptools). Renaming just the outer `.whl` file is **not** enough — rebuild with the modern toolchain |
| `twine: command not found` / PEP 668 `externally-managed-environment` | System pip refuses installs; use a venv (`/tmp/opencode/twinevenv`) as shown in section 3 |
| CI publish fails: `unknown publisher` / OIDC error | PyPI publisher config mismatch — must be Owner `Megumifushiguro-dissocrd`, repo `SearchEngine`, workflow `publish.yml`, Environment `release` (see section 4); invisible characters copied into the form cause this too |
| Manual CI run fails with duplicate-file errors | Expected for already-published versions; use `dry_run: true` for build-only tests or bump the version |
| `RuntimeError: cargo not found while building NeelSearchEngine` | No compatible prebuilt wheel for that platform (wheels are glibc-Linux `manylinux_2_34` x86_64/aarch64 only) and Rust is missing. **Termux/Android:** `pkg update && pkg install -y rust`, then retry. **Linux/macOS:** install via rustup, or set `CARGO=/path/to/cargo`. Since 0.2.6 the error prints these steps itself |
