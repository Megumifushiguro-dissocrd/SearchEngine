#!/usr/bin/env python3
"""Thin Python shim for the native Rust MultiShard runner (`neel-multishard`).

The sharding engine itself lives in Rust (`src/multishard.rs` +
`src/bin/neel-multishard.rs`) so it runs as a small native binary with no
Python worker threads. This module keeps the user-facing Python API:

    import MultiShard
    ms = MultiShard.MultiShard.from_config("afk_config.json")
    print(ms.status())
    print(ms.search("python programming language", limit=10))
    print(ms.search_many(["rust release", "python release"], limit=5, merge=True))
    ms.close()

Build the binary once with `cargo build --release` (binary:
`target/release/neel-multishard`). A persistent `--stdio` JSON-lines process is
used so shard sleep/wake state and logs are shared across calls.
"""

from __future__ import annotations

import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import urllib.request
from typing import Any

import neel_afk as _core

DEFAULT_CONFIG_NAME = "afk_config.json"


__all__ = ["MultiShard", "shard_counts_of"]


def shard_counts_of(out: Any) -> dict[str, int]:
    """Per-shard search counts from ANY search_many/search output shape.

    - merge=True dict   -> its "shard_counts" map
    - merge=False list  -> counts the "shard" field of each result block
    - single search()   -> {"<its shard>": 1}
    - None / unknown    -> {}

    Never raises KeyError — the safe replacement for ``out["shard_counts"]``.
    """
    if isinstance(out, dict):
        sc = out.get("shard_counts")
        if isinstance(sc, dict):
            return {str(k): int(v) for k, v in sc.items()}
        s = out.get("shard")
        return {str(s): 1} if s else {}
    counts: dict[str, int] = {}
    for r in out or []:
        if isinstance(r, dict):
            s = r.get("shard")
            if s:
                counts[str(s)] = counts.get(str(s), 0) + 1
    return counts


def _health_diagnosis(reachable: bool, body: Any) -> tuple[str, str]:
    """Pure classifier for the Url preflight (unit-testable, no network).

    Returns (level, message) with level in {"ok", "warn", "info"}:
    - the engine's /health carries "version"           -> ok
    - another service's /health carries "component"   -> warn (names it)
    - reachable but unrecognizable / not JSON         -> warn
    - unreachable                                    -> info (may start later)
    """
    if not reachable:
        return (
            "info",
            "engine not reachable at that Url yet — if you haven't started it, "
            "run `neel-search` (shards will connect once it is up)",
        )
    if isinstance(body, dict):
        if "version" in body:
            return ("ok", "engine reachable — Url looks right")
        comp = body.get("component")
        if comp:
            return (
                "warn",
                f"Url points at '{comp}' — that is NOT the NeelSearchEngine engine "
                "server. Shards will get HTTP 404. Point `Url` at the engine "
                "(start it with plain `neel-search`), not at KittenBridge (:8090) "
                "or the `Llm.Url` endpoint.",
            )
        return (
            "warn",
            "Url responds but doesn't look like the NeelSearchEngine engine "
            "(/health had no version). Shards may get HTTP 404 — check `Url`.",
        )
    return (
        "warn",
        "Url responds but not with JSON — shards may get HTTP 404. Check `Url`.",
    )


def _colors_on() -> bool:
    """Terminal-color decision — same contract as the Rust CLI (term.rs)
    and KittenBridge: NEEL_COLOR=always/never wins; NO_COLOR disables;
    auto follows TERM and only colorizes on a real terminal."""
    neel = os.environ.get("NEEL_COLOR", "").strip().lower()
    if neel == "always":
        return True
    if neel == "never":
        return False
    if os.environ.get("NO_COLOR", "").strip():
        return False
    term = os.environ.get("TERM", "").strip().lower()
    return bool(term) and term != "dumb" and sys.stdout.isatty()


def _paint(color: str, text: str) -> str:
    """Paint `text` blue/yellow/red/dim when colors are on; identity off."""
    if not _colors_on():
        return text
    codes = {"blue": "\x1b[1;34m", "yellow": "\x1b[1;33m",
             "red": "\x1b[1;31m", "dim": "\x1b[2m"}
    return f"{codes.get(color, '')}{text}\x1b[0m"


def _find_binary() -> str:
    env = os.environ.get("NEEL_MULTISHARD_BIN", "").strip()
    if env:
        return env
    try:
        from neel_search_bin import binary_path

        bundled = binary_path("neel-multishard")
        if bundled is not None:
            return str(bundled)
    except Exception:
        pass
    here = pathlib.Path(__file__).resolve().parent
    for cand in (
        here / "neel_search_bin" / "neel-multishard",
        here / "target" / "release" / "neel-multishard",
        here / "target" / "debug" / "neel-multishard",
    ):
        if cand.exists():
            return str(cand)
    found = shutil.which("neel-multishard")
    if found:
        return found
    raise FileNotFoundError(
        "neel-multishard binary not found — run `cargo build --release` "
        "or reinstall the NeelSearchEngine package"
    )


def cli(argv: list[str] | None = None) -> int:
    """Console entry point: run the native Rust neel-multishard binary."""
    import sys

    binary = _find_binary()
    args = list(sys.argv[1:] if argv is None else argv)
    if os.name != "nt":
        os.execv(binary, [binary, *args])
    return subprocess.call([binary, *args])


def _normalize_key(key: str) -> str:
    return re.sub(r"[^a-z0-9]", "", str(key).lower())


def _canonicalize_dict(data: dict[str, Any]) -> dict[str, Any]:
    simple = {
        "afk": "Afk",
        "afktime": "Afk_time",
        "indexed": "Indexed",
        "directory": "Directory",
        "url": "Url",
        "ramlimitpercent": "Ram_limit_percent",
        "sharding": "Sharding",
        "shards": "Sharding",
        "multishardlog": "MultiShard_log",
        "multishardsleepafter": "MultiShard_sleep_after",
        "multishardsleepseconds": "MultiShard_sleep_after",
        "multishardcapacity": "MultiShard_capacity",
        "multishardmemorymb": "MultiShard_memory_mb",
        "description": "Description",
        "insecuretls": "Insecure_tls",
        "httptimeout": "Http_timeout",
    }
    out: dict[str, Any] = {}
    for key, value in data.items():
        norm = _normalize_key(key)
        if norm in simple:
            out[simple[norm]] = value
            continue
        m = re.fullmatch(r"multi(\d+)(name|description|desc)", norm)
        if m:
            field = "name" if m.group(2) == "name" else "description"
            out[f"Multi{int(m.group(1))}_{field}"] = value
            continue
    return out


def _config_from_afk(cfg: Any) -> dict[str, Any]:
    """Convert an neel_afk.AfkConfig into canonical JSON config keys."""
    log = str(getattr(cfg, "multi_shard_log", "") or "").strip()
    if log:
        raw = pathlib.Path(log).expanduser()
        if not raw.is_absolute():
            base = pathlib.Path(getattr(cfg, "config_path", DEFAULT_CONFIG_NAME)).parent
            raw = (base / raw).resolve()
        log = str(raw)
    out: dict[str, Any] = {
        "Afk": bool(getattr(cfg, "afk", False)),
        "Afk_time": int(getattr(cfg, "afk_time", 30)),
        "Indexed": bool(getattr(cfg, "indexed", True)),
        "Directory": str(getattr(cfg, "directory", "./afk_out")),
        "Url": str(getattr(cfg, "url", "http://127.0.0.1:8080")),
        "Ram_limit_percent": float(getattr(cfg, "ram_limit_percent", 95.0)),
        "Sharding": getattr(cfg, "sharding", 2),
        "MultiShard_log": log,
        "MultiShard_sleep_after": float(getattr(cfg, "multi_shard_sleep_after", 30.0)),
        "MultiShard_capacity": int(getattr(cfg, "multi_shard_capacity", 10)),
        "MultiShard_memory_mb": float(getattr(cfg, "multi_shard_memory_mb", 10.0)),
        "Description": str(getattr(cfg, "description", "") or ""),
        "Insecure_tls": bool(getattr(cfg, "insecure_tls", False)),
    }
    for entry in getattr(cfg, "named_shards", []) or []:
        idx = int(entry.get("index", 0) or 0)
        if idx <= 0:
            continue
        out[f"Multi{idx}_name"] = str(entry.get("name", "") or "")
        out[f"Multi{idx}_description"] = str(entry.get("description", "") or "")
    return out


class MultiShard:
    """Python facade for the native Rust `neel-multishard --stdio` process."""

    def __init__(
        self,
        config: Any = None,
        *,
        timeout: float | None = None,
        binary: str | None = None,
    ) -> None:
        self._lock = threading.Lock()
        self._closed_status: dict[str, Any] | None = None
        self._temp_config: str | None = None
        self._config_path = self._resolve_config(config)
        self._binary = binary or _find_binary()
        self.timeout = timeout
        args = [self._binary, "--config", self._config_path, "--stdio"]
        if timeout is not None:
            args += ["--timeout", str(timeout)]
        self._proc = subprocess.Popen(
            args,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        self._preflight_url()

    @classmethod
    def from_config(cls, config: Any = None, **kwargs: Any) -> "MultiShard":
        return cls(config, **kwargs)

    def _preflight_url(self) -> None:
        """Best-effort VISIBLE diagnostic: is `Url` actually the engine?

        Prints one colored line to stderr at startup (the terminal contract:
        blue fine / yellow caution / red problem). NEVER raises — the engine
        may simply not be started yet, and init must not fail because of a
        probe."""
        try:
            with open(self._config_path, "r", encoding="utf-8") as fh:
                cfg = json.load(fh)
            url = str(cfg.get("Url") or "").strip().rstrip("/")
            if not url:
                print(
                    _paint(
                        "red",
                        "[Neel] WARNING: config has no `Url` — shards cannot search. "
                        "Set `Url` to the engine server (e.g. http://127.0.0.1:8080).",
                    ),
                    file=sys.stderr,
                )
                return
            try:
                req = urllib.request.Request(
                    url + "/health", headers={"Accept": "application/json"}
                )
                with urllib.request.urlopen(req, timeout=2) as r:
                    body = json.loads(r.read().decode("utf-8", "replace"))
                reachable = True
            except Exception:
                body, reachable = None, False
            level, msg = _health_diagnosis(reachable, body)
            if level == "ok":
                print(
                    _paint("dim", f"[Neel] preflight: {msg} — {url}/health"),
                    file=sys.stderr,
                )
            elif level == "warn":
                print(
                    _paint("red", f"[Neel] WARNING: {msg} (checked {url}/health)"),
                    file=sys.stderr,
                )
            else:
                print(
                    _paint("yellow", f"[Neel] preflight: {msg}"),
                    file=sys.stderr,
                )
        except Exception:
            pass  # preflight is best-effort; it must never break init

    def _resolve_config(self, config: Any) -> str:
        if config is None:
            return str(_core.default_config_path())
        if isinstance(config, (str, pathlib.Path)):
            return str(pathlib.Path(config).expanduser().resolve())
        if isinstance(config, _core.AfkConfig):
            data = _config_from_afk(config)
        elif isinstance(config, dict):
            data = _canonicalize_dict(config)
        elif hasattr(config, "url") and hasattr(config, "sharding"):
            data = _config_from_afk(config)
        else:
            raise _core.ConfigError(
                "MultiShard config must be a path, dict, or AfkConfig instance"
            )
        fd, tmp = tempfile.mkstemp(prefix="neel-multishard-", suffix=".json")
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            json.dump(data, fh, indent=2)
        self._temp_config = tmp
        return tmp

    def _request(self, payload: dict[str, Any]) -> dict[str, Any]:
        with self._lock:
            if self._closed_status is not None:
                raise RuntimeError("MultiShard is closed")
            proc = self._proc
            if proc.stdin is None or proc.stdout is None:
                raise RuntimeError("MultiShard process is not available")
            if proc.poll() is not None:
                raise RuntimeError(self._stderr_message() or "MultiShard process exited")
            try:
                proc.stdin.write(json.dumps(payload, ensure_ascii=False) + "\n")
                proc.stdin.flush()
            except (BrokenPipeError, OSError) as exc:
                raise RuntimeError(
                    self._stderr_message() or f"MultiShard process write failed: {exc}"
                ) from exc
            line = proc.stdout.readline()
            if not line:
                try:
                    proc.wait(timeout=1.0)
                except Exception:
                    pass
                raise RuntimeError(
                    self._stderr_message() or "MultiShard process returned no response"
                )
            resp = json.loads(line)
        if isinstance(resp, dict) and resp.get("__ram_limit__"):
            msg = str(resp.get("error") or "RAM limit reached")
            used = float(resp.get("used_percent") or 0.0)
            self._cleanup_process()
            raise _core.RamLimitExceeded(msg, used)
        # Op-level errors (e.g. a stale native binary answering
        # "unknown op: plan") must raise — silently returning them as
        # results caused confusing KeyErrors downstream. search/search_many
        # keep their per-query honest "error" fields by design.
        op = payload.get("op", "")
        if (
            op in ("status", "plan", "sleep_idle", "check_ram", "close")
            and isinstance(resp, dict)
            and resp.get("error")
        ):
            raise RuntimeError(f"{op} failed: {resp['error']}")
        return resp

    def _stderr_message(self) -> str:
        try:
            if self._proc.poll() is None:
                return ""
            if self._proc.stderr is not None:
                return self._proc.stderr.read().strip()
        except Exception:
            return ""
        return ""

    def status(self) -> dict[str, Any]:
        with self._lock:
            if self._closed_status is not None:
                return self._closed_status
        return self._request({"op": "status"})

    def search(self, query: str, *, limit: int = 10, deep: int = 0) -> dict[str, Any]:
        return self._request(
            {"op": "search", "query": str(query), "limit": int(limit), "deep": int(deep)}
        )

    def search_many(
        self,
        queries: list[str],
        *,
        limit: int = 10,
        deep: int = 0,
        merge: bool = False,
    ) -> Any:
        if isinstance(queries, str):
            queries = [queries]  # a single string is one query, not letters
        return self._request(
            {
                "op": "search_many",
                "queries": [str(q) for q in queries],
                "limit": int(limit),
                "deep": int(deep),
                "merge": bool(merge),
            }
        )

    def plan(self, queries) -> dict[str, Any]:
        """Preview the exact Discord-style divide WITHOUT executing searches.

        Returns {"queries_run", "skipped_empty", "shard_pool",
        "capacity_per_shard", "wave_limit", "waves": [{"wave", "count",
        "assignments": [{"index", "query", "shard", "shard_id"}]}], "note"} —
        computed by the native binary (single source of truth; mirrors the
        search_many dispatch).
        """
        if isinstance(queries, str):
            queries = [queries]  # a single string is one query, not letters
        return self._request({"op": "plan", "queries": [str(q) for q in queries]})

    def shard_report(self, out: Any) -> list[str]:
        """Human-facing ``[Neel] Shard ID:`` report lines from ANY
        search_many/search output shape (merge dict, array of blocks,
        single block) — built on the never-KeyError ``shard_counts_of``.

        BLUE = shard ran fine; RED = shard errors, reported honestly.
        MultiShard's whole purpose: splitting work too big for one shard
        (more tasks handled) at the cost of slightly more resources (one
        process per shard) — by design.
        """
        lines: list[str] = []
        for name, count in shard_counts_of(out).items():
            lines.append(
                _paint("blue", f"[Neel] Shard ID: {name} — {count} searches")
            )
        errors = out.get("errors") if isinstance(out, dict) else None
        if isinstance(errors, list) and errors:
            lines.append(
                _paint(
                    "red",
                    f"[Neel] {len(errors)} shard error(s) — honest report, nothing fabricated",
                )
            )
        return lines

    def sleep_idle_shards(self) -> list[str]:
        resp = self._request({"op": "sleep_idle"})
        return list(resp.get("slept", []))

    def check_ram(self) -> dict[str, Any]:
        return self._request({"op": "check_ram"})

    def _cleanup_process(self) -> None:
        proc = getattr(self, "_proc", None)
        if proc is not None:
            try:
                if proc.stdin is not None and not proc.stdin.closed:
                    proc.stdin.close()
            except Exception:
                pass
            try:
                if proc.poll() is None:
                    proc.wait(timeout=1.0)
            except Exception:
                try:
                    proc.kill()
                except Exception:
                    pass
            for pipe in (proc.stdout, proc.stderr):
                try:
                    if pipe is not None and not pipe.closed:
                        pipe.close()
                except Exception:
                    pass
        tmp = getattr(self, "_temp_config", None)
        if tmp:
            try:
                os.unlink(tmp)
            except OSError:
                pass
            self._temp_config = None

    def close(self) -> None:
        with self._lock:
            if self._closed_status is not None:
                return
        try:
            final = self._request({"op": "close"})
            with self._lock:
                self._closed_status = final if isinstance(final, dict) else None
        except Exception:
            pass
        finally:
            self._cleanup_process()

    def __enter__(self) -> "MultiShard":
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()

    def __del__(self) -> None:
        try:
            if getattr(self, "_closed_status", None) is None:
                self._cleanup_process()
        except Exception:
            pass


if __name__ == "__main__":
    # Delegate CLI usage: `python3 MultiShard.py ...` (prefer the native binary).
    raise SystemExit(cli())
