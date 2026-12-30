#!/usr/bin/env python3
"""Setuptools build hook for NeelSearchEngine.

Building a wheel or installing from source runs `cargo build --release --locked`
and bundles the native `neel-search` + `neel-multishard` executables inside the
`neel_search_bin` package. Prebuilt wheels therefore need no Rust toolchain at
install time; source installs need Cargo on the build machine.
"""

from __future__ import annotations

import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path

from setuptools import Distribution, setup
from setuptools.command.build_py import build_py as _build_py

try:
    from wheel.bdist_wheel import bdist_wheel as _bdist_wheel
except Exception:  # pragma: no cover - wheel is a declared build requirement
    _bdist_wheel = None

ROOT = Path(__file__).resolve().parent
BINARIES = ("neel-search", "neel-multishard")


def _find_cargo() -> str:
    env = os.environ.get("CARGO", "").strip()
    if env:
        return env
    found = shutil.which("cargo")
    if found:
        return found
    candidate = Path.home() / ".cargo" / "bin" / "cargo"
    if candidate.exists():
        return str(candidate)
    raise RuntimeError(
        "cargo not found while building NeelSearchEngine. Install Rust (rustup) "
        "or set CARGO=/path/to/cargo; prebuilt wheels do not need Cargo."
    )


def _cargo_target_dir() -> Path:
    raw = os.environ.get("CARGO_TARGET_DIR", "").strip()
    target = Path(raw).expanduser() if raw else ROOT / "target"
    if not target.is_absolute():
        target = ROOT / target
    return target


def build_rust_binaries() -> dict[str, Path]:
    if os.environ.get("NEEL_SKIP_RUST_BUILD") != "1":
        cargo = _find_cargo()
        print("[NeelSearchEngine] cargo build --release --locked", flush=True)
        subprocess.run(
            [cargo, "build", "--release", "--locked"],
            cwd=str(ROOT),
            check=True,
        )
    out_dir = _cargo_target_dir() / "release"
    binaries: dict[str, Path] = {}
    for name in BINARIES:
        src = out_dir / name
        if not src.is_file():
            raise RuntimeError(
                f"expected Rust binary not found: {src} "
                "(run `cargo build --release --locked` first)"
            )
        binaries[name] = src
    return binaries


class BuildPy(_build_py):
    def run(self) -> None:
        binaries = build_rust_binaries()
        super().run()
        dest_dir = Path(self.build_lib) / "neel_search_bin"
        dest_dir.mkdir(parents=True, exist_ok=True)
        for name, src in binaries.items():
            dst = dest_dir / name
            shutil.copy2(src, dst)
            os.chmod(dst, 0o755)


class BinaryDistribution(Distribution):
    def has_ext_modules(self) -> bool:  # wheel is platform-specific
        return True

    def is_pure(self) -> bool:
        return False


def _wheel_platform_tag(fallback: str) -> str:
    override = os.environ.get("NEEL_WHEEL_PLAT", "").strip()
    if override:
        return override
    system = platform.system().lower()
    machine = platform.machine().lower()
    if system == "linux" and machine in ("x86_64", "aarch64"):
        # Built binaries depend only on glibc/libm/libgcc_s and require at most
        # GLIBC_2.34; this tag works on Ubuntu/OpenCode Mobile and PyPI.
        return f"manylinux_2_34_{machine}"
    return fallback


if _bdist_wheel is not None:
    class BdistWheel(_bdist_wheel):
        def finalize_options(self) -> None:
            super().finalize_options()
            self.root_is_pure = False

        def get_tag(self) -> tuple[str, str, str]:
            _py, _abi, plat = super().get_tag()
            plat = _wheel_platform_tag(plat)
            return ("py3", "none", plat)
else:  # pragma: no cover
    BdistWheel = None


cmdclass = {"build_py": BuildPy}
if BdistWheel is not None:
    cmdclass["bdist_wheel"] = BdistWheel

if __name__ == "__main__":
    setup(cmdclass=cmdclass, distclass=BinaryDistribution)
