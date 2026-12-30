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
import sysconfig
from pathlib import Path

from setuptools import Distribution, setup
from setuptools.command.build_py import build_py as _build_py

try:
    from wheel.bdist_wheel import bdist_wheel as _bdist_wheel
except Exception:  # pragma: no cover - wheel is a declared build requirement
    _bdist_wheel = None

ROOT = Path(__file__).resolve().parent
BINARIES = ("neel-search", "neel-multishard")


def _cargo_missing_message() -> str:
    """Platform-aware guidance for the no-Cargo source-build failure.

    Prebuilt wheels only cover glibc Linux (manylinux_2_34 x86_64/aarch64);
    Android/Termux (bionic) and other platforms build from the sdist and
    need a one-time Rust install. Say exactly that instead of a bare error.
    """
    lines = [
        "cargo (the Rust toolchain) was not found while building NeelSearchEngine.",
        "Prebuilt wheels cover glibc Linux only (manylinux_2_34 x86_64/aarch64);",
        "Android/Termux and other platforms build from source and need Cargo once.",
    ]
    # Detect the ANDROID USPACE python (Termux: sysconfig platform
    # "linux-android", /data/data/com.termux, TERMUX_VERSION env), not merely
    # an Android kernel — glibc Ubuntu containers on Android kernels report
    # "android" in platform.platform() but must get the generic rustup hint.
    try:
        plat = (sysconfig.get_platform() or "").lower()
    except Exception:
        plat = ""
    termux = (
        os.path.isdir("/data/data/com.termux")
        or "android" in plat
        or bool(os.environ.get("TERMUX_VERSION", "").strip())
    )
    if termux:
        lines += [
            "",
            "Fix on Termux/Android (one-time, a couple of minutes):",
            "    pkg update && pkg install -y rust",
            "Then retry:  pip install NeelSearchEngine",
            "(The build compiles native Android binaries into an android_* wheel.)",
            "If a later build complains about the linker/clang: pkg install -y binutils clang",
        ]
    else:
        lines += [
            "",
            "Fix on Linux/macOS (one-time):",
            "    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh",
            "Then retry the same pip install command — or install on a glibc Linux",
            "x86_64/aarch64 (glibc >= 2.34) machine to use the prebuilt wheel directly.",
        ]
    lines += [
        "",
        "Already have Rust elsewhere? Set CARGO=/path/to/cargo and retry.",
    ]
    return "\n".join(lines)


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
    raise RuntimeError(_cargo_missing_message())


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
