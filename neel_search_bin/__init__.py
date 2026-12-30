"""Bundled native Rust binaries shipped inside the NeelSearchEngine wheel.

The Python modules (`neelsearch`, `MultiShard`, `SearchEngine`, `neel_afk`) use
these helpers to find the compiled `neel-search` and `neel-multishard`
executables without requiring `cargo` at runtime. When running from a source
checkout, the wrappers also fall back to `target/release` and `target/debug`.
"""

from __future__ import annotations

import os
import shutil
import stat
from pathlib import Path

PACKAGE_DIR = Path(__file__).resolve().parent
BINARY_NAMES = ("neel-search", "neel-multishard")


def _cache_copy(name: str, src: Path) -> Path:
    """Copy a non-executable bundled binary into a writable cache dir."""
    cache_root = os.environ.get("XDG_CACHE_HOME", "").strip()
    base = Path(cache_root).expanduser() if cache_root else Path.home() / ".cache"
    target_dir = base / "NeelSearchEngine" / "bin"
    target_dir.mkdir(parents=True, exist_ok=True)
    dst = target_dir / name
    src_stat = src.stat()
    needs_copy = True
    if dst.is_file():
        dst_stat = dst.stat()
        needs_copy = (
            dst_stat.st_size != src_stat.st_size
            or dst_stat.st_mtime < src_stat.st_mtime
        )
    if needs_copy:
        tmp = dst.with_name(f".{name}.{os.getpid()}.tmp")
        shutil.copy2(src, tmp)
        tmp.chmod(0o755)
        os.replace(tmp, dst)
    if not os.access(dst, os.X_OK):
        dst.chmod(dst.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return dst


def binary_path(name: str) -> Path | None:
    """Return the packaged executable path, or None if not bundled."""
    if name not in BINARY_NAMES:
        raise ValueError(f"unknown bundled binary: {name}")
    candidate = PACKAGE_DIR / name
    if not candidate.is_file():
        return None
    if os.access(candidate, os.X_OK):
        return candidate
    try:
        candidate.chmod(
            candidate.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH
        )
    except OSError:
        pass
    if os.access(candidate, os.X_OK):
        return candidate
    # Read-only install location: run a private executable copy instead.
    return _cache_copy(name, candidate)


__all__ = ["BINARY_NAMES", "PACKAGE_DIR", "binary_path"]
