#!/usr/bin/env python3
"""NeelSearchEngine AFK / CPU-core policy daemon + benchmark + LLM context.

Config keys (JSON, case-insensitive; see afk_config.json and AFK.md):
  Afk: true|false        true forces AFK mode on start; false = auto-detect idle
  Afk_time: 30           idle seconds before auto AFK (integer seconds only)
  Indexed: true          write JSON artifacts into Directory
  Directory: ./afk_out   output directory for status/index/logs/benchmark JSON
  Url: http://127.0.0.1:8080   engine base URL (http/https; http:127... accepted)

Runtime behavior:
  * polls GET {Url}/stats and detects real work without counting its own polls;
  * after Afk_time idle seconds enters AFK: pins the engine process to the best
    core(s) (highest max frequency) and tries to offline weaker cores; sysfs
    permission failures degrade safely and are reported;
  * wakes on real activity, restoring affinity and waking cores; also restores
    on SIGINT/SIGTERM/exit and recovers a stale state file after a crash;
  * writes atomic JSON status/index/LLM context and bounded JSONL event/metric
    logs when Indexed is true;
  * optional OpenAI-compatible LLM notification over http/https (API key only
    from env), plus --llm-context for pasting/injecting into any LLM;
  * --benchmark measures low-load vs high-load searching (CPU, memory, storage,
    engine RSS/threads, latency) and writes benchmark.json.

The engine's own lack of limits does not override upstream provider limits.
"""

from __future__ import annotations

import argparse
import atexit
import collections
import concurrent.futures
import dataclasses
import datetime as dt
import json
import logging
import os
import pathlib
import re
import shutil
import signal
import ssl
import statistics
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from typing import Any, Iterable

SCHEMA_VERSION = 1
DEFAULT_CONFIG_NAME = "afk_config.json"


def default_config_path() -> pathlib.Path:
    """Resolve the default afk_config.json path for source or installed use.

    Order: NEEL_AFK_CONFIG env var, repo/package-adjacent file if present,
    then afk_config.json in the current working directory.
    """
    env = os.environ.get("NEEL_AFK_CONFIG", "").strip()
    if env:
        return pathlib.Path(env).expanduser().resolve()
    beside = pathlib.Path(__file__).resolve().with_name(DEFAULT_CONFIG_NAME)
    if beside.exists():
        return beside
    return (pathlib.Path.cwd() / DEFAULT_CONFIG_NAME).resolve()
LOG = logging.getLogger("neel_afk")

DEFAULT_RULES: list[dict[str, str]] = [
    {
        "id": "R1",
        "name": "idle_entry",
        "rule": "Enter AFK only after Afk_time seconds with no real activity.",
    },
    {
        "id": "R2",
        "name": "activity_wake",
        "rule": "Any search/API activity wakes the engine immediately and restores all cores/affinity.",
    },
    {
        "id": "R3",
        "name": "best_core_first",
        "rule": "Rank online cores by max frequency (tie: higher CPU id); pin engine to Best_cores.",
    },
    {
        "id": "R4",
        "name": "safe_offline",
        "rule": "Never offline a core until affinity pinning succeeds; never offline CPU0 when Protect_cpu0 is true; keep at least Min_online_cores online.",
    },
    {
        "id": "R5",
        "name": "always_restore",
        "rule": "On wake, signal or exit, wake slept cores and restore the original engine affinity; recover stale state on startup.",
    },
    {
        "id": "R6",
        "name": "honest_degradation",
        "rule": "Permission-denied sysfs/affinity operations are reported in status/logs, never silently faked.",
    },
    {
        "id": "R7",
        "name": "bounded_storage",
        "rule": "Rotate events.jsonl over Max_log_mb and cap metrics.jsonl at Max_metrics_rows.",
    },
    {
        "id": "R8",
        "name": "url_policy",
        "rule": "Only http/https URLs with a host are allowed; shorthand http:127... is normalized; timeout enforced.",
    },
    {
        "id": "R9",
        "name": "llm_privacy",
        "rule": "LLM API keys come only from an env var named by Llm.Api_key_env; keys are never logged or written to JSON.",
    },
    {
        "id": "R10",
        "name": "indexed_output",
        "rule": "When Indexed is true, JSON outputs are written atomically into Directory; when false, nothing is written.",
    },
    {
        "id": "R11",
        "name": "ram_guard",
        "rule": "When memory usage reaches Ram_limit_percent (default 95%), restore CPU policy and terminate with exit code 137; never keep running silently.",
    },
    {
        "id": "R12",
        "name": "shard_policy",
        "rule": "MultiShard shards handle up to MultiShard_capacity (default 10) searches and MultiShard_memory_mb (default 10 MB) each, sleep after MultiShard_sleep_after idle seconds, and write shard logs only when MultiShard_log is a non-empty path.",
    },
]


class ConfigError(ValueError):
    """Invalid user configuration."""


class NetworkError(RuntimeError):
    """Network/HTTP failure talking to the engine or LLM."""


class RamLimitExceeded(RuntimeError):
    """Raised when memory usage reaches the configured safety threshold."""

    def __init__(self, message: str, used_percent: float = 0.0):
        super().__init__(message)
        self.used_percent = float(used_percent)


# ---------------------------------------------------------------------------
# Small helpers
# ---------------------------------------------------------------------------


def now_iso() -> str:
    return dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds").replace("+00:00", "Z")


def clamp(value: float, lo: float, hi: float) -> float:
    return max(lo, min(hi, value))


def atomic_write_text(path: pathlib.Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp = tempfile.mkstemp(prefix=f".{path.name}.", suffix=".tmp", dir=str(path.parent))
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            fh.write(text)
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp, path)
    except BaseException:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise


def atomic_write_json(path: pathlib.Path, data: Any) -> None:
    atomic_write_text(path, json.dumps(data, indent=2, sort_keys=True, ensure_ascii=False) + "\n")


def read_json_file(path: pathlib.Path) -> Any:
    with path.open("r", encoding="utf-8") as fh:
        return json.load(fh)


def read_text(path: str | pathlib.Path, default: str = "") -> str:
    try:
        return pathlib.Path(path).read_text(encoding="utf-8", errors="replace").strip()
    except OSError:
        return default


def read_int(path: str | pathlib.Path) -> int | None:
    txt = read_text(path)
    try:
        return int(txt) if txt else None
    except ValueError:
        return None


def pid_alive(pid: int) -> bool:
    if pid <= 0:
        return False
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    except OSError:
        return False


def _norm_key(key: str) -> str:
    return re.sub(r"[^a-z0-9]", "", key.lower())


def cfg_lookup(data: dict[str, Any], names: Iterable[str], default: Any = None) -> Any:
    norm = {_norm_key(k): v for k, v in data.items()}
    for name in names:
        k = _norm_key(name)
        if k in norm:
            return norm[k]
    return default


def as_bool(value: Any, name: str) -> bool:
    if isinstance(value, bool):
        return value
    if isinstance(value, str):
        low = value.strip().lower()
        if low in ("true", "yes", "1", "on"):
            return True
        if low in ("false", "no", "0", "off"):
            return False
    raise ConfigError(f"{name} must be true or false (got {value!r})")


def as_int(value: Any, name: str, minimum: int = 0, maximum: int = 10**12) -> int:
    if isinstance(value, bool):
        raise ConfigError(f"{name} must be an integer, not a boolean")
    if isinstance(value, int):
        n = value
    elif isinstance(value, str) and re.fullmatch(r"[+-]?\d+", value.strip()):
        n = int(value.strip())
    else:
        raise ConfigError(f"{name} must be an integer (got {value!r})")
    if not (minimum <= n <= maximum):
        raise ConfigError(f"{name} must be between {minimum} and {maximum} (got {n})")
    return n


def as_float(value: Any, name: str, minimum: float = 0.0, maximum: float = 1e12) -> float:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise ConfigError(f"{name} must be a number (got {value!r})")
    f = float(value)
    if not (minimum <= f <= maximum):
        raise ConfigError(f"{name} must be between {minimum} and {maximum} (got {f})")
    return f


def normalize_url(raw: Any, name: str) -> str:
    if not isinstance(raw, str) or not raw.strip():
        raise ConfigError(f"{name} must be a non-empty URL string")
    s = raw.strip()
    if any(c.isspace() or ord(c) < 32 for c in s):
        raise ConfigError(f"{name} contains whitespace/control characters")
    m = re.match(r"^(https?):(.*)$", s, flags=re.IGNORECASE)
    if not m:
        raise ConfigError(f"{name} must use http:// or https:// (got {raw!r})")
    scheme, rest = m.group(1).lower(), m.group(2)
    # Accept "http:127.0.0.1:8080" and "http:/127..." shorthand.
    rest = rest.lstrip("/")
    if not rest:
        raise ConfigError(f"{name} is missing a host")
    url = f"{scheme}://{rest}"
    parsed = urllib.parse.urlsplit(url)
    if parsed.scheme not in ("http", "https") or not parsed.hostname:
        raise ConfigError(f"{name} must be a valid http/https URL with a host (got {raw!r})")
    try:
        _ = parsed.port
    except ValueError as exc:
        raise ConfigError(f"{name} has invalid port: {exc}") from exc
    if any(c in parsed.netloc for c in "\\\"<>"):
        raise ConfigError(f"{name} contains unsafe characters")
    return url


def join_url(base: str, path: str) -> str:
    return base.rstrip("/") + "/" + path.lstrip("/")


def http_request(
    url: str,
    *,
    method: str = "GET",
    payload: Any = None,
    headers: dict[str, str] | None = None,
    timeout: float = 5.0,
    insecure_tls: bool = False,
) -> tuple[int, bytes, str]:
    """Return (status, body_bytes, content_type). Raises NetworkError on transport failure."""
    hdrs = {"User-Agent": "NeelSearchEngine-AFK/1.0"}
    if headers:
        hdrs.update(headers)
    body = None
    if payload is not None:
        body = json.dumps(payload).encode("utf-8")
        hdrs.setdefault("Content-Type", "application/json")
    req = urllib.request.Request(url, data=body, headers=hdrs, method=method)
    ctx = ssl._create_unverified_context() if insecure_tls and url.lower().startswith("https") else None
    try:
        with urllib.request.urlopen(req, timeout=timeout, context=ctx) as resp:
            return resp.getcode(), resp.read(), resp.headers.get("Content-Type", "")
    except urllib.error.HTTPError as exc:
        try:
            err_body = exc.read()
        except Exception:
            err_body = b""
        return exc.code, err_body, exc.headers.get("Content-Type", "") if exc.headers else ""
    except (urllib.error.URLError, TimeoutError, OSError) as exc:
        raise NetworkError(f"{method} {url}: {exc}") from exc


def http_json(
    url: str,
    *,
    method: str = "GET",
    payload: Any = None,
    headers: dict[str, str] | None = None,
    timeout: float = 5.0,
    insecure_tls: bool = False,
) -> tuple[int, Any]:
    code, raw, _ = http_request(
        url, method=method, payload=payload, headers=headers, timeout=timeout, insecure_tls=insecure_tls
    )
    try:
        return code, json.loads(raw.decode("utf-8", errors="replace"))
    except json.JSONDecodeError:
        return code, raw.decode("utf-8", errors="replace")


# ---------------------------------------------------------------------------
# Configuration
# ---------------------------------------------------------------------------


@dataclasses.dataclass
class LlmConfig:
    enabled: bool = False
    url: str = "http://127.0.0.1:11434/v1/chat/completions"
    model: str = "llama3.2"
    api_key_env: str = "OPENAI_API_KEY"
    send_on_transition: bool = True
    timeout: float = 10.0


@dataclasses.dataclass
class AfkConfig:
    afk: bool = False
    afk_time: int = 30
    indexed: bool = True
    directory: pathlib.Path = pathlib.Path("./afk_out")
    directory_raw: str = "./afk_out"
    url: str = "http://127.0.0.1:8080"
    poll_interval: float = 2.0
    sleep_cores: bool = True
    best_cores: int = 1
    protect_cpu0: bool = True
    min_online_cores: int = 1
    cooldown_seconds: int = 1
    dry_run: bool = False
    engine_pid: int = 0
    max_log_mb: float = 10.0
    max_metrics_rows: int = 2000
    stats_timeout: float = 3.0
    metrics_interval: float = 5.0
    log_interval: float = 10.0
    log_level: str = "INFO"
    insecure_tls: bool = False
    ram_limit_percent: float = 95.0
    sharding: int | str = 2
    multi_shard_log: str = ""
    multi_shard_sleep_after: float = 30.0
    multi_shard_capacity: int = 10
    multi_shard_memory_mb: float = 10.0
    description: str = ""
    named_shards: list[dict[str, str]] = dataclasses.field(default_factory=list)
    llm: LlmConfig = dataclasses.field(default_factory=LlmConfig)
    config_path: pathlib.Path = pathlib.Path(DEFAULT_CONFIG_NAME)


def parse_sharding(raw: Any) -> int | str:
    """Parse Sharding: positive integer count or 'unlimited'/'auto'/0."""
    if isinstance(raw, bool):
        raise ConfigError("Sharding must be a positive integer or 'unlimited'")
    if isinstance(raw, int):
        if raw < 0:
            raise ConfigError("Sharding must be >= 0")
        return "unlimited" if raw == 0 else raw
    if isinstance(raw, str):
        s = raw.strip().lower()
        if s in ("unlimited", "auto", "infinite", "infinity"):
            return "unlimited"
        if s == "0":
            return "unlimited"
        if re.fullmatch(r"[1-9]\d*", s):
            return int(s)
    raise ConfigError(f"Sharding must be a positive integer or 'unlimited' (got {raw!r})")


def parse_named_shards(data: dict[str, Any]) -> list[dict[str, str]]:
    """Read MultiN_name / MultiN_description (or _desc) flat config entries."""
    global_description = str(cfg_lookup(data, ["Description"], "") or "").strip()
    found: dict[int, dict[str, str]] = {}
    for key, value in data.items():
        m = re.fullmatch(r"multi(\d+)(?:_(name|description|desc))?", key.strip(), flags=re.IGNORECASE)
        if not m:
            continue
        idx = int(m.group(1))
        field = (m.group(2) or "").lower()
        entry = found.setdefault(idx, {"name": "", "description": global_description})
        if field == "name":
            entry["name"] = str(value or "").strip()
        elif field in ("description", "desc"):
            entry["description"] = str(value or "").strip() or global_description
        elif field == "" and isinstance(value, dict):
            name = cfg_lookup(value, ["Name"], "") or ""
            desc = cfg_lookup(value, ["Description", "Desc"], "") or global_description
            entry["name"] = str(name).strip()
            entry["description"] = str(desc).strip()
    out: list[dict[str, str]] = []
    for idx in sorted(found):
        entry = found[idx]
        name = entry.get("name") or f"shard-{idx}"
        out.append(
            {
                "index": idx,
                "name": name,
                "description": entry.get("description") or global_description,
            }
        )
    return out


def parse_llm_config(data: Any) -> LlmConfig:
    if data is None:
        return LlmConfig()
    if not isinstance(data, dict):
        raise ConfigError("Llm must be an object")
    enabled = as_bool(cfg_lookup(data, ["Enabled"], False), "Llm.Enabled")
    url_raw = cfg_lookup(data, ["Url"], "http://127.0.0.1:11434/v1/chat/completions")
    url = normalize_url(url_raw, "Llm.Url")
    model = str(cfg_lookup(data, ["Model"], "llama3.2")).strip() or "llama3.2"
    api_key_env = str(cfg_lookup(data, ["Api_key_env", "ApiKeyEnv"], "OPENAI_API_KEY")).strip()
    if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", api_key_env):
        raise ConfigError("Llm.Api_key_env must be a valid environment variable name")
    send_on_transition = as_bool(
        cfg_lookup(data, ["Send_on_transition"], True), "Llm.Send_on_transition"
    )
    timeout = as_float(cfg_lookup(data, ["Timeout"], 10.0), "Llm.Timeout", 0.5, 300.0)
    return LlmConfig(
        enabled=enabled,
        url=url,
        model=model,
        api_key_env=api_key_env,
        send_on_transition=send_on_transition,
        timeout=timeout,
    )


def parse_config(data: dict[str, Any], config_path: pathlib.Path) -> AfkConfig:
    if not isinstance(data, dict):
        raise ConfigError("top-level config must be a JSON object")
    afk = as_bool(cfg_lookup(data, ["Afk"], False), "Afk")
    afk_time = as_int(cfg_lookup(data, ["Afk_time", "AfkTime"], 30), "Afk_time", 1, 86400)
    indexed = as_bool(cfg_lookup(data, ["Indexed"], True), "Indexed")
    directory_raw = cfg_lookup(data, ["Directory"], "./afk_out")
    if not isinstance(directory_raw, str) or not directory_raw.strip():
        raise ConfigError("Directory must be a non-empty path string")
    raw_path = pathlib.Path(directory_raw.strip()).expanduser()
    if not raw_path.is_absolute():
        raw_path = (config_path.parent / raw_path).resolve()
    else:
        raw_path = raw_path.resolve()
    url = normalize_url(cfg_lookup(data, ["Url", "Engine_url"], "http://127.0.0.1:8080"), "Url")
    cfg = AfkConfig(
        afk=afk,
        afk_time=afk_time,
        indexed=indexed,
        directory=raw_path,
        directory_raw=directory_raw.strip(),
        url=url,
        poll_interval=as_float(cfg_lookup(data, ["Poll_interval"], 2.0), "Poll_interval", 0.2, 60.0),
        sleep_cores=as_bool(cfg_lookup(data, ["Sleep_cores"], True), "Sleep_cores"),
        best_cores=as_int(cfg_lookup(data, ["Best_cores"], 1), "Best_cores", 1, 64),
        protect_cpu0=as_bool(cfg_lookup(data, ["Protect_cpu0"], True), "Protect_cpu0"),
        min_online_cores=as_int(cfg_lookup(data, ["Min_online_cores"], 1), "Min_online_cores", 1, 64),
        cooldown_seconds=as_int(cfg_lookup(data, ["Cooldown_seconds"], 1), "Cooldown_seconds", 0, 3600),
        dry_run=as_bool(cfg_lookup(data, ["Dry_run"], False), "Dry_run"),
        engine_pid=as_int(cfg_lookup(data, ["Engine_pid"], 0), "Engine_pid", 0, 4194304),
        max_log_mb=as_float(cfg_lookup(data, ["Max_log_mb"], 10.0), "Max_log_mb", 0.1, 1024.0),
        max_metrics_rows=as_int(cfg_lookup(data, ["Max_metrics_rows"], 2000), "Max_metrics_rows", 10, 10**7),
        stats_timeout=as_float(cfg_lookup(data, ["Stats_timeout"], 3.0), "Stats_timeout", 0.2, 60.0),
        metrics_interval=as_float(cfg_lookup(data, ["Metrics_interval"], 5.0), "Metrics_interval", 0.2, 3600.0),
        log_interval=as_float(cfg_lookup(data, ["Log_interval"], 10.0), "Log_interval", 0.2, 3600.0),
        log_level=str(cfg_lookup(data, ["Log_level"], "INFO")).upper(),
        insecure_tls=as_bool(cfg_lookup(data, ["Insecure_tls"], False), "Insecure_tls"),
        ram_limit_percent=as_float(
            cfg_lookup(data, ["Ram_limit_percent", "RamLimit_percent", "RamLimit", "Ram_limit"], 95.0),
            "Ram_limit_percent",
            1.0,
            100.0,
        ),
        sharding=parse_sharding(cfg_lookup(data, ["Sharding", "Shards"], 2)),
        multi_shard_log=str(cfg_lookup(data, ["MultiShard_log", "Multi_shard_log"], "") or "").strip(),
        multi_shard_sleep_after=as_float(
            cfg_lookup(
                data,
                ["MultiShard_sleep_after", "MultiShard_sleep_seconds", "Multi_shard_sleep_after"],
                30.0,
            ),
            "MultiShard_sleep_after",
            0.1,
            86400.0,
        ),
        multi_shard_capacity=as_int(
            cfg_lookup(data, ["MultiShard_capacity", "Multi_shard_capacity"], 10),
            "MultiShard_capacity",
            1,
            1000,
        ),
        multi_shard_memory_mb=as_float(
            cfg_lookup(data, ["MultiShard_memory_mb", "Multi_shard_memory_mb"], 10.0),
            "MultiShard_memory_mb",
            0.1,
            10240.0,
        ),
        description=str(cfg_lookup(data, ["Description"], "") or "").strip(),
        named_shards=parse_named_shards(data),
        llm=parse_llm_config(cfg_lookup(data, ["Llm"])),
        config_path=config_path,
    )
    if cfg.log_level not in ("DEBUG", "INFO", "WARNING", "ERROR"):
        raise ConfigError("Log_level must be DEBUG, INFO, WARNING or ERROR")
    return cfg


def load_config(path: pathlib.Path, overrides: dict[str, Any] | None = None) -> AfkConfig:
    if not path.exists():
        raise ConfigError(f"config not found: {path} (run: python3 neel_afk.py --init-config {path})")
    try:
        data = read_json_file(path)
    except (OSError, json.JSONDecodeError) as exc:
        raise ConfigError(f"cannot read config {path}: {exc}") from exc
    if not isinstance(data, dict):
        raise ConfigError("config root must be a JSON object")
    if overrides:
        data = dict(data)
        data.update({k: v for k, v in overrides.items() if v is not None})
    return parse_config(data, path.resolve())


def sample_config() -> dict[str, Any]:
    return {
        "Afk": False,
        "Afk_time": 30,
        "Indexed": True,
        "Directory": "./afk_out",
        "Url": "http://127.0.0.1:8080",
        "Poll_interval": 2.0,
        "Sleep_cores": True,
        "Best_cores": 1,
        "Protect_cpu0": True,
        "Min_online_cores": 1,
        "Cooldown_seconds": 1,
        "Dry_run": False,
        "Engine_pid": 0,
        "Max_log_mb": 10.0,
        "Max_metrics_rows": 2000,
        "Stats_timeout": 3.0,
        "Metrics_interval": 5.0,
        "Log_interval": 10.0,
        "Log_level": "INFO",
        "Insecure_tls": False,
        "Ram_limit_percent": 95.0,
        "Sharding": 2,
        "MultiShard_log": "",
        "MultiShard_sleep_after": 30.0,
        "MultiShard_capacity": 10,
        "MultiShard_memory_mb": 10.0,
        "Description": "Local MultiShard pool for NeelSearchEngine searches",
        "Multi1_name": "alpha",
        "Multi1_description": "Primary shard: up to 10 searches per batch, 10 MB result budget",
        "Multi2_name": "beta",
        "Multi2_description": "Secondary burst shard for batches over 10 searches",
        "Llm": {
            "Enabled": False,
            "Url": "http://127.0.0.1:11434/v1/chat/completions",
            "Model": "llama3.2",
            "Api_key_env": "OPENAI_API_KEY",
            "Send_on_transition": True,
            "Timeout": 10.0,
        },
    }


# ---------------------------------------------------------------------------
# Bounded, atomic output store
# ---------------------------------------------------------------------------


class StateStore:
    def __init__(self, cfg: AfkConfig):
        self.cfg = cfg
        self.dir = cfg.directory
        self.enabled = cfg.indexed
        self._lock = threading.Lock()
        self._events_tail: collections.deque[dict[str, Any]] = collections.deque(maxlen=100)
        self._metrics_lines = 0
        self._max_log_bytes = max(1024, int(cfg.max_log_mb * 1024 * 1024))
        if not self.enabled:
            return
        try:
            self.dir.mkdir(parents=True, exist_ok=True)
            probe = self.dir / f".write-test-{os.getpid()}"
            probe.write_text("ok", encoding="utf-8")
            probe.unlink()
        except OSError as exc:
            raise ConfigError(f"Directory is not writable: {self.dir}: {exc}") from exc
        metrics = self.dir / "metrics.jsonl"
        if metrics.exists():
            try:
                with metrics.open("r", encoding="utf-8") as fh:
                    self._metrics_lines = sum(1 for _ in fh)
            except OSError:
                self._metrics_lines = 0

    def path(self, name: str) -> pathlib.Path:
        return self.dir / name

    def write_json(self, name: str, data: Any) -> None:
        if not self.enabled:
            return
        with self._lock:
            atomic_write_json(self.path(name), data)

    def _append_jsonl(self, name: str, row: dict[str, Any]) -> None:
        if not self.enabled:
            return
        with self._lock:
            target = self.path(name)
            line = json.dumps(row, sort_keys=True, ensure_ascii=False) + "\n"
            try:
                with target.open("a", encoding="utf-8") as fh:
                    fh.write(line)
                self._rotate_large(target)
            except OSError as exc:
                LOG.warning("cannot append %s: %s", name, exc)

    def _rotate_large(self, target: pathlib.Path) -> None:
        try:
            if target.stat().st_size <= self._max_log_bytes:
                return
        except OSError:
            return
        backup = target.with_name(target.name + ".1")
        try:
            if backup.exists():
                backup.unlink()
            os.replace(target, backup)
        except OSError as exc:
            LOG.warning("log rotation failed for %s: %s", target.name, exc)

    def event(self, kind: str, **data: Any) -> dict[str, Any]:
        record = {"ts": now_iso(), "event": kind, **data}
        with self._lock:
            self._events_tail.append(record)
        self._append_jsonl("events.jsonl", record)
        return record

    def append_metrics(self, row: dict[str, Any]) -> None:
        if not self.enabled:
            return
        self._append_jsonl("metrics.jsonl", row)
        with self._lock:
            self._metrics_lines += 1
            if self._metrics_lines > self.cfg.max_metrics_rows:
                target = self.path("metrics.jsonl")
                try:
                    lines = target.read_text(encoding="utf-8", errors="replace").splitlines()
                    keep = lines[-self.cfg.max_metrics_rows :]
                    atomic_write_text(target, "\n".join(keep) + "\n")
                    self._metrics_lines = len(keep)
                except OSError as exc:
                    LOG.warning("metrics trim failed: %s", exc)

    def write_status(self, status: dict[str, Any]) -> None:
        self.write_json("status.json", status)
        if self.enabled:
            index = {
                "schema": f"neel-afk-index/v{SCHEMA_VERSION}",
                "generated_at": status["generated_at"],
                "Afk": status["Afk"],
                "Afk_time": status["Afk_time"],
                "Indexed": status["Indexed"],
                "Directory": status["Directory"],
                "Url": status["Url"],
                "summary": {
                    "afk_mode": status["Afk_mode"],
                    "idle_seconds": status["idle_seconds"],
                    "engine_pid": status["engine_pid"],
                    "best_cores": status["topology"]["best_cores"],
                    "online_cores": status["topology"]["online_cores"],
                    "last_transition": status["last_transition"],
                },
                "rules": status["rules"],
                "metrics": status["metrics"],
                "usage": status["usage"],
                "files": [
                    "status.json",
                    "index.json",
                    "llm_context.json",
                    "events.jsonl",
                    "metrics.jsonl",
                    "benchmark.json",
                ],
                "events_tail": list(self._events_tail),
            }
            self.write_json("index.json", index)

    def write_llm_context(self, context: dict[str, Any]) -> None:
        self.write_json("llm_context.json", context)

    def write_benchmark(self, data: dict[str, Any]) -> None:
        self.write_json("benchmark.json", data)

    def write_state(self, state: dict[str, Any]) -> None:
        self.write_json("cpu_policy_state.json", state)

    def read_state(self) -> dict[str, Any] | None:
        if not self.enabled:
            return None
        p = self.path("cpu_policy_state.json")
        if not p.exists():
            return None
        try:
            data = read_json_file(p)
            return data if isinstance(data, dict) else None
        except (OSError, json.JSONDecodeError):
            return None

    def clear_state(self) -> None:
        if not self.enabled:
            return
        p = self.path("cpu_policy_state.json")
        try:
            p.unlink()
        except FileNotFoundError:
            pass
        except OSError as exc:
            LOG.warning("cannot clear state file: %s", exc)

    def events_tail(self) -> list[dict[str, Any]]:
        return list(self._events_tail)


# ---------------------------------------------------------------------------
# CPU topology and policy
# ---------------------------------------------------------------------------


@dataclasses.dataclass
class CpuCore:
    cpu_id: int
    max_freq_khz: int
    min_freq_khz: int
    online: bool
    governor: str
    online_path: pathlib.Path | None


def cpu_sys_dir(cpu_id: int) -> pathlib.Path:
    return pathlib.Path(f"/sys/devices/system/cpu/cpu{cpu_id}")


class CoreTopology:
    def __init__(self, cores: list[CpuCore], source: str):
        self.cores = sorted(cores, key=lambda c: c.cpu_id)
        self.source = source

    @classmethod
    def discover(cls) -> "CoreTopology":
        base = pathlib.Path("/sys/devices/system/cpu")
        cores: list[CpuCore] = []
        if base.exists():
            for entry in base.iterdir():
                m = re.fullmatch(r"cpu(\d+)", entry.name)
                if not m:
                    continue
                cid = int(m.group(1))
                cdir = entry
                max_freq = read_int(cdir / "cpufreq" / "cpuinfo_max_freq") or 0
                min_freq = read_int(cdir / "cpufreq" / "cpuinfo_min_freq") or 0
                online_file = cdir / "online"
                online = True
                if online_file.exists():
                    val = read_text(online_file, "1")
                    online = val != "0"
                governor = read_text(cdir / "cpufreq" / "scaling_governor", "")
                cores.append(
                    CpuCore(
                        cpu_id=cid,
                        max_freq_khz=max_freq,
                        min_freq_khz=min_freq,
                        online=online,
                        governor=governor,
                        online_path=online_file if online_file.exists() else None,
                    )
                )
        if cores:
            return cls(cores, "sysfs")
        try:
            ids = sorted(os.sched_getaffinity(0))
        except (AttributeError, OSError):
            ids = list(range(os.cpu_count() or 1))
        fallback = [
            CpuCore(cid, 0, 0, True, "", None)
            for cid in ids
        ]
        return cls(fallback, "affinity_fallback")

    def online_ids(self) -> list[int]:
        return [c.cpu_id for c in self.cores if c.online]

    def best_cores(self, count: int) -> list[int]:
        online = [c for c in self.cores if c.online] or list(self.cores)
        ranked = sorted(online, key=lambda c: (c.max_freq_khz, c.cpu_id), reverse=True)
        return [c.cpu_id for c in ranked[: max(1, count)]]

    def offline_candidates(
        self, best_ids: Iterable[int], protect_cpu0: bool, min_online_cores: int
    ) -> list[int]:
        best = set(best_ids)
        remaining = set(self.online_ids())
        ordered = sorted(
            [c for c in self.cores if c.online and c.cpu_id not in best],
            key=lambda c: (c.max_freq_khz, c.cpu_id),
        )
        out: list[int] = []
        for core in ordered:
            cid = core.cpu_id
            if protect_cpu0 and cid == 0:
                continue
            if core.online_path is None:
                continue
            if len(remaining) - 1 < max(1, min_online_cores):
                break
            remaining.remove(cid)
            out.append(cid)
        return out

    def to_dict(
        self,
        best_ids: Iterable[int],
        engine_affinity: list[int] | None,
        offlined_by_policy: list[int],
    ) -> dict[str, Any]:
        return {
            "source": self.source,
            "cores": [dataclasses.asdict(c) | {"online_path": str(c.online_path) if c.online_path else None} for c in self.cores],
            "best_cores": list(best_ids),
            "online_cores": self.online_ids(),
            "engine_affinity": engine_affinity,
            "offlined_by_policy": offlined_by_policy,
        }


def resolve_engine_pid(preferred: int = 0) -> int:
    if preferred > 0 and pid_alive(preferred):
        return preferred
    candidates: list[int] = []
    proc = pathlib.Path("/proc")
    try:
        entries = list(proc.iterdir())
    except OSError:
        entries = []
    for entry in entries:
        if not entry.name.isdigit():
            continue
        pid = int(entry.name)
        if pid == os.getpid():
            continue
        try:
            cmdline = (entry / "cmdline").read_bytes().replace(b"\x00", b" ").decode("utf-8", "replace")
            comm = read_text(entry / "comm", "")
        except OSError:
            continue
        token_names = [pathlib.Path(tok).name for tok in cmdline.split() if tok]
        if comm == "neel-search" or "neel-search" in token_names:
            candidates.append(pid)
    return max(candidates) if candidates else 0


class CpuPolicy:
    def __init__(self, cfg: AfkConfig, topology: CoreTopology, store: StateStore):
        self.cfg = cfg
        self.topology = topology
        self.store = store
        self.engine_pid = resolve_engine_pid(cfg.engine_pid)
        self.active_state: dict[str, Any] | None = None
        self.last_action: dict[str, Any] | None = None
        self.degraded_reasons: list[str] = []

    def refresh_pid(self) -> int:
        if self.engine_pid and pid_alive(self.engine_pid):
            return self.engine_pid
        self.engine_pid = resolve_engine_pid(self.cfg.engine_pid)
        return self.engine_pid

    def engine_affinity(self) -> list[int] | None:
        pid = self.refresh_pid()
        if not pid:
            return None
        try:
            return sorted(os.sched_getaffinity(pid))
        except (AttributeError, OSError):
            return None

    def _write_online(self, cpu_id: int, online: bool, topo: CoreTopology) -> str | None:
        core = next((c for c in topo.cores if c.cpu_id == cpu_id), None)
        if core is None or core.online_path is None:
            return "no online control file"
        target = "1" if online else "0"
        try:
            core.online_path.write_text(target, encoding="utf-8")
            return None
        except OSError as exc:
            return f"{type(exc).__name__}: {exc}"

    def recover_stale(self) -> dict[str, Any] | None:
        state = self.store.read_state()
        if not state:
            return None
        record: dict[str, Any] = {"action": "recover_stale", "woke": [], "errors": [], "restored_affinity": False}
        topo = CoreTopology.discover()
        offlined = state.get("offlined", [])
        if not isinstance(offlined, list):
            offlined = []
        for cid in offlined:
            err = self._write_online(int(cid), True, topo)
            if err:
                record["errors"].append(f"cpu{cid}: {err}")
            else:
                record["woke"].append(int(cid))
        pid = int(state.get("pid", 0) or 0)
        prev = state.get("previous_affinity")
        if pid and pid_alive(pid) and isinstance(prev, list) and prev:
            try:
                os.sched_setaffinity(pid, {int(c) for c in prev})
                record["restored_affinity"] = True
            except OSError as exc:
                record["errors"].append(f"affinity restore: {type(exc).__name__}: {exc}")
        self.store.clear_state()
        self.last_action = record
        return record

    def enter_afk(self, reason: str) -> dict[str, Any]:
        topo = CoreTopology.discover()
        self.topology = topo
        best = topo.best_cores(self.cfg.best_cores)
        pid = self.refresh_pid()
        record: dict[str, Any] = {
            "action": "enter_afk",
            "reason": reason,
            "pid": pid,
            "best_cores": best,
            "pinned": False,
            "previous_affinity": None,
            "offlined": [],
            "errors": [],
            "dry_run": self.cfg.dry_run,
        }
        if not pid or not pid_alive(pid):
            record["errors"].append("engine process not found; core policy not applied")
            record["degraded"] = True
            self.degraded_reasons = list(record["errors"])
            self.last_action = record
            return record
        try:
            previous = sorted(os.sched_getaffinity(pid))
        except OSError as exc:
            record["errors"].append(f"read affinity: {type(exc).__name__}: {exc}")
            record["degraded"] = True
            self.degraded_reasons = list(record["errors"])
            self.last_action = record
            return record
        record["previous_affinity"] = previous
        if self.cfg.dry_run:
            record["would_pin_to"] = best
            record["would_offline"] = topo.offline_candidates(
                best, self.cfg.protect_cpu0, self.cfg.min_online_cores
            )
            self.active_state = record
            self.last_action = record
            return record
        try:
            os.sched_setaffinity(pid, set(best))
            actual = sorted(os.sched_getaffinity(pid))
            if not actual:
                raise OSError("affinity became empty")
            record["affinity_after"] = actual
            record["pinned"] = True
        except OSError as exc:
            record["errors"].append(f"pin engine to {best}: {type(exc).__name__}: {exc}")
            record["degraded"] = True
            self.degraded_reasons = list(record["errors"])
            self.last_action = record
            return record
        state: dict[str, Any] = {
            "pid": pid,
            "previous_affinity": previous,
            "best_cores": best,
            "offlined": [],
            "started_at": now_iso(),
            "url": self.cfg.url,
        }
        self.store.write_state(state)
        if self.cfg.sleep_cores:
            for cid in topo.offline_candidates(
                best, self.cfg.protect_cpu0, self.cfg.min_online_cores
            ):
                err = self._write_online(cid, False, topo)
                if err:
                    record["errors"].append(f"cpu{cid}: {err}")
                else:
                    state["offlined"].append(cid)
                    self.store.write_state(state)
                    record["offlined"].append(cid)
        record["degraded"] = bool(record["errors"])
        self.active_state = state
        self.degraded_reasons = list(record["errors"])
        self.last_action = record
        return record

    def exit_afk(self, reason: str) -> dict[str, Any]:
        state = self.active_state
        if state is None:
            state = self.store.read_state()
        if state is None:
            record = {"action": "exit_afk", "reason": reason, "woke": [], "restored_affinity": False, "errors": [], "noop": True}
            self.last_action = record
            return record
        record: dict[str, Any] = {
            "action": "exit_afk",
            "reason": reason,
            "woke": [],
            "restored_affinity": False,
            "errors": [],
            "dry_run": bool(state.get("dry_run", False)),
        }
        if state.get("dry_run"):
            self.active_state = None
            self.last_action = record
            return record
        topo = CoreTopology.discover()
        for cid in state.get("offlined", []):
            err = self._write_online(int(cid), True, topo)
            if err:
                record["errors"].append(f"cpu{cid} wake: {err}")
            else:
                record["woke"].append(int(cid))
        if record["woke"]:
            time.sleep(0.05)
        pid = int(state.get("pid", 0) or 0)
        prev = state.get("previous_affinity")
        if pid and pid_alive(pid) and isinstance(prev, list) and prev:
            try:
                os.sched_setaffinity(pid, {int(c) for c in prev})
                record["restored_affinity"] = True
                record["affinity_after"] = sorted(os.sched_getaffinity(pid))
            except OSError as exc:
                record["errors"].append(f"restore affinity: {type(exc).__name__}: {exc}")
        else:
            record["errors"].append("engine pid unavailable for affinity restore")
        self.store.clear_state()
        self.active_state = None
        self.last_action = record
        self.degraded_reasons = list(record["errors"])
        return record

    def status_dict(self) -> dict[str, Any]:
        topo = self.topology
        best = topo.best_cores(self.cfg.best_cores)
        offlined = []
        if self.active_state and isinstance(self.active_state.get("offlined"), list):
            offlined = [int(c) for c in self.active_state["offlined"]]
        elif self.active_state is None:
            st = self.store.read_state()
            if st and isinstance(st.get("offlined"), list):
                offlined = [int(c) for c in st["offlined"]]
        out = topo.to_dict(best, self.engine_affinity(), offlined)
        out.update(
            {
                "engine_pid": self.refresh_pid(),
                "sleep_cores": self.cfg.sleep_cores,
                "protect_cpu0": self.cfg.protect_cpu0,
                "min_online_cores": self.cfg.min_online_cores,
                "dry_run": self.cfg.dry_run,
                "degraded_reasons": list(self.degraded_reasons),
                "last_action": self.last_action,
            }
        )
        return out


# ---------------------------------------------------------------------------
# System / process / engine telemetry
# ---------------------------------------------------------------------------


class CpuSampler:
    """System CPU sampler with a process-sum fallback.

    Some Android containers expose a static/spoofed /proc/stat whose jiffies
    never advance. In that case we sum utime+stime across visible /proc/<pid>
    processes and report CPU percent relative to all online cores, honestly
    labelled via ``last_source``.
    """

    def __init__(self) -> None:
        self._prev: tuple[int, int] | None = None
        self._prev_proc: tuple[float, int] | None = None
        self.last_source = "uninitialized"

    @staticmethod
    def _read() -> tuple[int, int] | None:
        line = read_text("/proc/stat").splitlines()
        if not line or not line[0].startswith("cpu "):
            return None
        parts = line[0].split()[1:]
        try:
            nums = [int(x) for x in parts]
        except ValueError:
            return None
        idle = nums[3] + (nums[4] if len(nums) > 4 else 0)
        return sum(nums), idle

    @staticmethod
    def _proc_sum_seconds() -> float:
        total_ticks = 0
        try:
            ticks = float(os.sysconf("SC_CLK_TCK"))
        except (ValueError, OSError):
            ticks = 100.0
        for entry in os.scandir("/proc"):
            if not entry.name.isdigit():
                continue
            try:
                stat = pathlib.Path(entry.path, "stat").read_text(encoding="utf-8", errors="replace")
                tail = stat[stat.rfind(")") + 2 :].split()
                total_ticks += int(tail[11]) + int(tail[12])
            except (OSError, ValueError, IndexError):
                continue
        return total_ticks / ticks

    def sample(self) -> float:
        now = time.monotonic()
        cur = self._read()
        stat_pct: float | None = None
        if cur is not None:
            if self._prev is not None and cur[0] > self._prev[0]:
                dt_total = cur[0] - self._prev[0]
                dt_idle = max(0, cur[1] - self._prev[1])
                stat_pct = round(clamp(100.0 * (1.0 - dt_idle / dt_total), 0.0, 100.0), 2)
            self._prev = cur
        try:
            proc_seconds = self._proc_sum_seconds()
        except OSError:
            proc_seconds = 0.0
        fallback_pct: float | None = None
        if self._prev_proc is not None:
            wall = now - self._prev_proc[0]
            delta = proc_seconds - self._prev_proc[1]
            if wall > 0 and delta >= 0:
                ncpu = max(1, os.cpu_count() or 1)
                fallback_pct = round(clamp(100.0 * delta / (wall * ncpu), 0.0, 100.0), 2)
        self._prev_proc = (now, proc_seconds)
        if stat_pct is not None:
            self.last_source = "proc_stat"
            return stat_pct
        if fallback_pct is not None:
            self.last_source = "proc_sum_fallback"
            return fallback_pct
        return 0.0


def read_meminfo() -> dict[str, float]:
    vals: dict[str, int] = {}
    for line in read_text("/proc/meminfo").splitlines():
        parts = line.replace(":", " ").split()
        if len(parts) >= 2:
            try:
                vals[parts[0]] = int(parts[1])
            except ValueError:
                pass
    total_kb = vals.get("MemTotal", 0)
    avail_kb = vals.get("MemAvailable", vals.get("MemFree", 0))
    free_kb = vals.get("MemFree", 0)
    total_mb = round(total_kb / 1024.0, 2)
    avail_mb = round(avail_kb / 1024.0, 2)
    used_mb = round(max(0.0, total_mb - avail_mb), 2)
    used_pct = round(100.0 * (1.0 - avail_kb / total_kb), 2) if total_kb else 0.0
    return {
        "total_mb": total_mb,
        "available_mb": avail_mb,
        "free_mb": round(free_kb / 1024.0, 2),
        "used_mb": used_mb,
        "used_percent": clamp(used_pct, 0.0, 100.0),
    }


def read_disk_usage(path: pathlib.Path) -> dict[str, float]:
    probe = path
    while not probe.exists() and probe != probe.parent:
        probe = probe.parent
    try:
        usage = shutil.disk_usage(str(probe))
    except OSError:
        return {"total_mb": 0.0, "used_mb": 0.0, "free_mb": 0.0, "used_percent": 0.0}
    total_mb = usage.total / (1024.0 * 1024.0)
    used_mb = usage.used / (1024.0 * 1024.0)
    free_mb = usage.free / (1024.0 * 1024.0)
    pct = 100.0 * usage.used / usage.total if usage.total else 0.0
    return {
        "total_mb": round(total_mb, 2),
        "used_mb": round(used_mb, 2),
        "free_mb": round(free_mb, 2),
        "used_percent": round(pct, 2),
    }


def read_loadavg() -> list[float]:
    parts = read_text("/proc/loadavg").split()
    out: list[float] = []
    for p in parts[:3]:
        try:
            out.append(float(p))
        except ValueError:
            break
    return out


class ProcessSampler:
    def __init__(self) -> None:
        self._prev: tuple[float, float] | None = None

    def sample(self, pid: int) -> dict[str, Any]:
        if not pid or not pid_alive(pid):
            return {"pid": pid, "alive": False, "rss_mb": 0.0, "threads": 0, "cpu_percent": 0.0}
        base = pathlib.Path(f"/proc/{pid}")
        rss_kb = 0
        threads = 0
        vm_kb = 0
        for line in read_text(base / "status").splitlines():
            if line.startswith("VmRSS:"):
                rss_kb = int(line.split()[1])
            elif line.startswith("VmSize:"):
                vm_kb = int(line.split()[1])
            elif line.startswith("Threads:"):
                threads = int(line.split()[1])
        if rss_kb == 0:
            statm = read_text(base / "statm").split()
            if len(statm) >= 2:
                try:
                    rss_kb = int(statm[1]) * (os.sysconf("SC_PAGE_SIZE") // 1024)
                except (ValueError, OSError):
                    pass
        cpu_seconds = 0.0
        stat = read_text(base / "stat")
        if stat:
            try:
                tail = stat[stat.rfind(")") + 2 :].split()
                ticks = os.sysconf("SC_CLK_TCK")
                cpu_seconds = (int(tail[11]) + int(tail[12])) / float(ticks)
            except (ValueError, IndexError, OSError):
                pass
        now = time.monotonic()
        cpu_pct = 0.0
        if self._prev and now > self._prev[0]:
            cpu_pct = 100.0 * max(0.0, cpu_seconds - self._prev[1]) / (now - self._prev[0])
        self._prev = (now, cpu_seconds)
        return {
            "pid": pid,
            "alive": True,
            "rss_mb": round(rss_kb / 1024.0, 2),
            "vm_mb": round(vm_kb / 1024.0, 2),
            "threads": threads,
            "cpu_percent": round(clamp(cpu_pct, 0.0, 100.0 * max(1, os.cpu_count() or 1)), 2),
        }


class SystemSampler:
    def __init__(self) -> None:
        self.cpu = CpuSampler()
        self.proc = ProcessSampler()

    def sample(self, pid: int, disk_path: pathlib.Path) -> dict[str, Any]:
        cpu_pct = self.cpu.sample()
        return {
            "ts": now_iso(),
            "cpu_percent": cpu_pct,
            "cpu_source": self.cpu.last_source,
            "memory": read_meminfo(),
            "disk": read_disk_usage(disk_path),
            "loadavg": read_loadavg(),
            "engine": self.proc.sample(pid),
        }


class UsageTracker:
    def __init__(self) -> None:
        self.samples = 0
        self.peak_cpu_percent = 0.0
        self.peak_memory_used_percent = 0.0
        self.peak_engine_rss_mb = 0.0
        self.peak_engine_threads = 0
        self.peak_disk_used_percent = 0.0
        self.peak_load1 = 0.0
        self.sum_cpu_percent = 0.0

    def update(self, metrics: dict[str, Any]) -> None:
        self.samples += 1
        cpu = float(metrics.get("cpu_percent", 0.0))
        self.sum_cpu_percent += cpu
        self.peak_cpu_percent = max(self.peak_cpu_percent, cpu)
        mem = metrics.get("memory", {})
        self.peak_memory_used_percent = max(
            self.peak_memory_used_percent, float(mem.get("used_percent", 0.0))
        )
        disk = metrics.get("disk", {})
        self.peak_disk_used_percent = max(
            self.peak_disk_used_percent, float(disk.get("used_percent", 0.0))
        )
        eng = metrics.get("engine", {})
        self.peak_engine_rss_mb = max(self.peak_engine_rss_mb, float(eng.get("rss_mb", 0.0)))
        self.peak_engine_threads = max(self.peak_engine_threads, int(eng.get("threads", 0)))
        loads = metrics.get("loadavg") or [0.0]
        self.peak_load1 = max(self.peak_load1, float(loads[0]))

    def snapshot(self) -> dict[str, Any]:
        avg_cpu = round(self.sum_cpu_percent / self.samples, 2) if self.samples else 0.0
        return {
            "samples": self.samples,
            "avg_cpu_percent": avg_cpu,
            "peak_cpu_percent": round(self.peak_cpu_percent, 2),
            "peak_memory_used_percent": round(self.peak_memory_used_percent, 2),
            "peak_engine_rss_mb": round(self.peak_engine_rss_mb, 2),
            "peak_engine_threads": self.peak_engine_threads,
            "peak_disk_used_percent": round(self.peak_disk_used_percent, 2),
            "peak_load1": round(self.peak_load1, 2),
        }


# ---------------------------------------------------------------------------
# Engine stats and activity detection
# ---------------------------------------------------------------------------


class EngineStatsClient:
    def __init__(self, cfg: AfkConfig):
        self.cfg = cfg
        self.stats_url = join_url(cfg.url, "stats")

    def fetch(self) -> dict[str, Any]:
        try:
            code, data = http_json(
                self.stats_url,
                timeout=self.cfg.stats_timeout,
                insecure_tls=self.cfg.insecure_tls,
            )
        except NetworkError:
            raise
        if code != 200 or not isinstance(data, dict):
            raise NetworkError(f"GET {self.stats_url}: HTTP {code} / non-JSON stats")
        return data


@dataclasses.dataclass
class ActivityResult:
    active: bool = False
    restarted: bool = False
    external_requests: int = 0
    searches_delta: int = 0
    cache_hits_delta: int = 0


class ActivityTracker:
    """Uses /stats counters while subtracting this daemon's own /stats polls."""

    def __init__(self) -> None:
        self.prev_requests: int | None = None
        self.prev_searches: int | None = None
        self.prev_cache_hits: int | None = None

    def update(self, stats: dict[str, Any], own_polls_delta: int = 1) -> ActivityResult:
        try:
            req = int(stats.get("requests", 0))
            searches = int(stats.get("searches", 0))
            cache_hits = int(stats.get("cache_hits", 0))
        except (TypeError, ValueError):
            return ActivityResult()
        if self.prev_requests is None:
            self.prev_requests, self.prev_searches, self.prev_cache_hits = req, searches, cache_hits
            return ActivityResult()
        prev_req = self.prev_requests
        prev_searches = self.prev_searches or 0
        prev_cache = self.prev_cache_hits or 0
        self.prev_requests, self.prev_searches, self.prev_cache_hits = req, searches, cache_hits
        restarted = req < prev_req or searches < prev_searches
        if restarted:
            return ActivityResult(active=True, restarted=True)
        ext = max(0, (req - prev_req) - max(0, own_polls_delta))
        searches_delta = max(0, searches - prev_searches)
        cache_delta = max(0, cache_hits - prev_cache)
        return ActivityResult(
            active=ext > 0 or searches_delta > 0 or cache_delta > 0,
            external_requests=ext,
            searches_delta=searches_delta,
            cache_hits_delta=cache_delta,
        )


# ---------------------------------------------------------------------------
# LLM context and optional OpenAI-compatible notifier
# ---------------------------------------------------------------------------


def build_llm_context(cfg: AfkConfig, status: dict[str, Any], store: StateStore) -> dict[str, Any]:
    state_summary = {
        "Afk": status.get("Afk"),
        "Afk_mode": status.get("Afk_mode"),
        "Afk_time": status.get("Afk_time"),
        "idle_seconds": status.get("idle_seconds"),
        "server_reachable": status.get("server_reachable"),
        "engine_pid": status.get("engine_pid"),
        "topology": status.get("topology", {}),
        "usage": status.get("usage", {}),
        "last_transition": status.get("last_transition"),
        "ram_limit_percent": status.get("config", {}).get("Ram_limit_percent", cfg.ram_limit_percent),
        "sharding": status.get("config", {}).get("Sharding", cfg.sharding),
        "shards": status.get("config", {}).get("shards", cfg.named_shards),
        "multi_shard_log": cfg.multi_shard_log or None,
    }
    files = (
        [
            "status.json",
            "index.json",
            "llm_context.json",
            "events.jsonl",
            "metrics.jsonl",
            "benchmark.json",
        ]
        if cfg.indexed
        else []
    )
    return {
        "schema": f"neel-afk-llm-context/v{SCHEMA_VERSION}",
        "generated_at": status.get("generated_at", now_iso()),
        "role": "You are operating/monitoring NeelSearchEngine's AFK policy service.",
        "instructions": [
            "Treat status fields and events as observed facts; never invent metrics, URLs or results.",
            "If Afk is true, a real /api/search request wakes the engine (all cores + full affinity restored).",
            "Do not claim upstream providers are unlimited: check providers errors in search responses.",
            "If degraded_reasons is non-empty, report the exact permission/affinity limitation honestly.",
            "If ram_limit_percent is reached, the service exits with code 137 after restoring CPU affinity; never claim it kept running.",
            "MultiShard uses Sharding (count or unlimited), 10 searches and a 10 MB result budget per shard, sleeps idle shards, and logs only when MultiShard_log is set.",
            "To change behavior for on-device use, edit the JSON config keys Afk, Afk_time, Indexed, Directory, Url, Sharding, MultiShard_log, Ram_limit_percent, and Llm.",
            "Never print or write API keys; read them only from the configured environment variable.",
        ],
        "rules": DEFAULT_RULES,
        "current_state": state_summary,
        "endpoints": {
            "base_url": cfg.url,
            "health": join_url(cfg.url, "health"),
            "stats": join_url(cfg.url, "stats"),
            "search": join_url(cfg.url, "api/search") + "?q={query}&deep={N}&limit={N}",
            "page": join_url(cfg.url, "page") + "?url={encoded_url}",
            "suggest": join_url(cfg.url, "suggest") + "?q={query}",
        },
        "output_directory": str(cfg.directory) if cfg.indexed else None,
        "files": files,
        "recent_events": store.events_tail()[-20:],
        "suggested_prompt": (
            "Read the provided NeelSearchEngine AFK status JSON, explain whether the engine is "
            "AFK, which CPU cores are best/online/offlined, any degraded permissions, and what "
            "a search request will do. Then answer the user's request using real search results only."
        ),
    }


class LlmNotifier:
    def __init__(self, cfg: AfkConfig):
        self.cfg = cfg

    def notify(self, status: dict[str, Any], store: StateStore) -> dict[str, Any]:
        llm = self.cfg.llm
        if not llm.enabled or not llm.send_on_transition:
            return {"skipped": True, "reason": "disabled"}
        context = build_llm_context(self.cfg, status, store)
        payload = {
            "model": llm.model,
            "temperature": 0.1,
            "messages": [
                {
                    "role": "system",
                    "content": (
                        "You are the NeelSearchEngine AFK policy assistant. Summarize state changes "
                        "concisely and honestly. Never invent facts or reveal secrets."
                    ),
                },
                {"role": "user", "content": json.dumps(context, sort_keys=True)},
            ],
        }
        headers = {"Content-Type": "application/json"}
        api_key = os.environ.get(llm.api_key_env, "").strip()
        if api_key:
            headers["Authorization"] = f"Bearer {api_key}"
        try:
            code, raw, _ = http_request(
                llm.url,
                method="POST",
                payload=payload,
                headers=headers,
                timeout=llm.timeout,
                insecure_tls=self.cfg.insecure_tls,
            )
            ok = 200 <= code < 300
            snippet = raw.decode("utf-8", errors="replace")[:400] if ok else ""
            result = {"ok": ok, "http_status": code, "response_preview": snippet}
            if ok:
                LOG.info("LLM notified: HTTP %s", code)
            else:
                LOG.warning("LLM notification failed: HTTP %s", code)
            return result
        except NetworkError as exc:
            LOG.warning("LLM notification failed: %s", exc)
            return {"ok": False, "error": str(exc)}


# ---------------------------------------------------------------------------
# AFK controller / daemon
# ---------------------------------------------------------------------------


class AfkController:
    def __init__(self, cfg: AfkConfig):
        self.cfg = cfg
        self.store = StateStore(cfg)
        self.sampler = SystemSampler()
        self.client = EngineStatsClient(cfg)
        self.tracker = ActivityTracker()
        self.topology = CoreTopology.discover()
        self.policy = CpuPolicy(cfg, self.topology, self.store)
        self.usage = UsageTracker()
        self.notifier = LlmNotifier(cfg)
        self.afk = False
        self.forced = bool(cfg.afk)
        self.last_activity = time.monotonic()
        self.last_transition = self.last_activity
        self.last_transition_info: dict[str, Any] | None = None
        self._last_metrics_write = 0.0
        self._last_log = 0.0
        self._last_stats_error_log = 0.0
        self._last_server_error: str | None = None
        self._server_reachable = False
        self._stats: dict[str, Any] = {}
        self._activity = ActivityResult()
        self._polls = 0
        self._started = False
        self._shutdown_done = False
        self._stop_event = threading.Event()
        self._sleep_cores_requested = cfg.sleep_cores
        self.cfg.sleep_cores = self._sleep_cores_requested

    def request_stop(self, signum: int | None = None) -> None:
        if signum is not None:
            LOG.info("received signal %s — restoring policy and stopping", signum)
        self._stop_event.set()

    def _check_ram_limit(self, metrics: dict[str, Any]) -> None:
        used = float(metrics.get("memory", {}).get("used_percent", 0.0) or 0.0)
        if used >= self.cfg.ram_limit_percent:
            message = (
                f"RAM usage {used:.2f}% reached limit {self.cfg.ram_limit_percent:.2f}% "
                "— terminating service after restoring policy"
            )
            self.store.event(
                "ram_limit_reached",
                memory_used_percent=used,
                limit_percent=self.cfg.ram_limit_percent,
            )
            LOG.error("%s", message)
            self._stop_event.set()
            raise RamLimitExceeded(message, used)

    def _transition(
        self,
        to_afk: bool,
        reason: str,
        mono: float,
        metrics: dict[str, Any],
        stats: dict[str, Any],
    ) -> dict[str, Any]:
        if to_afk:
            policy_record = self.policy.enter_afk(reason)
        else:
            policy_record = self.policy.exit_afk(reason)
        self.afk = to_afk
        self.last_transition = mono
        info = {
            "ts": now_iso(),
            "to": "afk" if to_afk else "active",
            "reason": reason,
            "idle_seconds": round(max(0.0, mono - self.last_activity), 2),
            "policy": policy_record,
        }
        self.last_transition_info = info
        event = self.store.event(
            "enter_afk" if to_afk else "exit_afk",
            reason=reason,
            idle_seconds=info["idle_seconds"],
            policy=policy_record,
            metrics_summary={
                "cpu_percent": metrics.get("cpu_percent"),
                "memory_used_percent": metrics.get("memory", {}).get("used_percent"),
                "engine_rss_mb": metrics.get("engine", {}).get("rss_mb"),
                "disk_used_percent": metrics.get("disk", {}).get("used_percent"),
            },
            stats=stats,
        )
        LOG.info(
            "transition -> %s (reason=%s, pinned=%s, offlined=%s, degraded=%s)",
            "AFK" if to_afk else "ACTIVE",
            reason,
            policy_record.get("pinned"),
            policy_record.get("offlined", policy_record.get("woke", [])),
            policy_record.get("degraded", bool(policy_record.get("errors"))),
        )
        return event

    def _build_status(
        self,
        mono: float,
        metrics: dict[str, Any],
        stats_ok: bool,
        stats: dict[str, Any],
        activity: ActivityResult,
        transition_event: dict[str, Any] | None = None,
        notification: dict[str, Any] | None = None,
    ) -> dict[str, Any]:
        topo_status = self.policy.status_dict()
        return {
            "schema": f"neel-afk-status/v{SCHEMA_VERSION}",
            "generated_at": now_iso(),
            "Afk": self.afk,
            "Afk_mode": "forced" if self.forced else "auto",
            "Afk_time": self.cfg.afk_time,
            "Indexed": self.cfg.indexed,
            "Directory": str(self.cfg.directory),
            "Url": self.cfg.url,
            "idle_seconds": round(max(0.0, mono - self.last_activity), 2),
            "poll_count": self._polls,
            "server_reachable": stats_ok,
            "server_error": None if stats_ok else self._last_server_error,
            "stats": stats if stats_ok else {},
            "activity": dataclasses.asdict(activity),
            "engine_pid": topo_status.get("engine_pid"),
            "best_cores": topo_status.get("best_cores", []),
            "online_cores": topo_status.get("online_cores", []),
            "topology": topo_status,
            "metrics": metrics,
            "usage": self.usage.snapshot(),
            "rules": DEFAULT_RULES,
            "last_transition": self.last_transition_info,
            "last_event": transition_event,
            "last_notification": notification,
            "config": {
                "Poll_interval": self.cfg.poll_interval,
                "Sleep_cores": self.cfg.sleep_cores,
                "Best_cores": self.cfg.best_cores,
                "Protect_cpu0": self.cfg.protect_cpu0,
                "Min_online_cores": self.cfg.min_online_cores,
                "Cooldown_seconds": self.cfg.cooldown_seconds,
                "Dry_run": self.cfg.dry_run,
                "Max_log_mb": self.cfg.max_log_mb,
                "Max_metrics_rows": self.cfg.max_metrics_rows,
                "Stats_timeout": self.cfg.stats_timeout,
                "Ram_limit_percent": self.cfg.ram_limit_percent,
                "Sharding": self.cfg.sharding,
                "MultiShard_log": self.cfg.multi_shard_log or None,
                "MultiShard_sleep_after": self.cfg.multi_shard_sleep_after,
                "MultiShard_capacity": self.cfg.multi_shard_capacity,
                "MultiShard_memory_mb": self.cfg.multi_shard_memory_mb,
                "shards": self.cfg.named_shards,
                "Llm_enabled": self.cfg.llm.enabled,
                "Llm_url": self.cfg.llm.url if self.cfg.llm.enabled else None,
                "Llm_model": self.cfg.llm.model if self.cfg.llm.enabled else None,
            },
        }

    def snapshot(self) -> dict[str, Any]:
        """One observational status without state transitions or policy actions."""
        mono = time.monotonic()
        pid = self.policy.refresh_pid()
        # Prime the counters, then take one real interval sample so one-shot
        # --status reports measured CPU (and detects frozen /proc/stat).
        self.sampler.sample(pid, self.cfg.directory)
        time.sleep(0.05)
        metrics = self.sampler.sample(pid, self.cfg.directory)
        self.usage.update(metrics)
        self._check_ram_limit(metrics)
        stats_ok = False
        stats: dict[str, Any] = {}
        try:
            stats = self.client.fetch()
            stats_ok = True
        except NetworkError as exc:
            self._last_server_error = str(exc)
        if stats_ok:
            self._stats = stats
        return self._build_status(mono, metrics, stats_ok, stats, ActivityResult())

    def start(self) -> dict[str, Any]:
        if self._started:
            return self._last_status_or_snapshot()
        self._started = True
        stale = self.policy.recover_stale()
        if stale:
            self.store.event("stale_state_recovered", record=stale)
            LOG.warning("recovered stale CPU policy state: %s", stale)
        self.store.event(
            "daemon_start",
            Afk=self.forced,
            Afk_time=self.cfg.afk_time,
            Indexed=self.cfg.indexed,
            Directory=str(self.cfg.directory),
            Url=self.cfg.url,
            engine_pid=self.policy.refresh_pid(),
            llm_enabled=self.cfg.llm.enabled,
        )
        status = self.poll_once(allow_transition=True)
        return status

    def _last_status_or_snapshot(self) -> dict[str, Any]:
        return self.snapshot()

    def poll_once(self, allow_transition: bool = True) -> dict[str, Any]:
        mono = time.monotonic()
        pid = self.policy.refresh_pid()
        metrics = self.sampler.sample(pid, self.cfg.directory)
        self.usage.update(metrics)
        self._check_ram_limit(metrics)
        stats_ok = False
        stats: dict[str, Any] = {}
        try:
            stats = self.client.fetch()
            stats_ok = True
            self._last_server_error = None
        except NetworkError as exc:
            self._last_server_error = str(exc)
            if mono - self._last_stats_error_log >= max(5.0, self.cfg.log_interval):
                LOG.warning("engine stats unavailable: %s", exc)
                self._last_stats_error_log = mono
        self._server_reachable = stats_ok
        if stats_ok:
            self._stats = stats
            self._activity = self.tracker.update(stats, 1)
            if self._activity.active:
                self.last_activity = mono
        else:
            self._activity = ActivityResult()
        self._polls += 1

        transition_event = None
        transitioned = False
        if self.forced:
            desired_afk = True
        elif self.afk:
            desired_afk = not self._activity.active
        else:
            desired_afk = (mono - self.last_activity) >= self.cfg.afk_time
        if (
            allow_transition
            and desired_afk
            and not self.afk
            and not self.forced
            and (mono - self.last_transition) < self.cfg.cooldown_seconds
        ):
            desired_afk = False
        if allow_transition and desired_afk != self.afk:
            reason = (
                "forced_config"
                if self.forced and desired_afk
                else ("idle_timeout" if desired_afk else "activity")
            )
            transition_event = self._transition(
                desired_afk, reason, mono, metrics, stats if stats_ok else {}
            )
            transitioned = True

        status = self._build_status(
            mono, metrics, stats_ok, stats if stats_ok else {}, self._activity, transition_event
        )
        notification = None
        if transitioned and self.cfg.llm.enabled:
            notification = self.notifier.notify(status, self.store)
            status["last_notification"] = notification
            self.store.event(
                "llm_notify",
                to="afk" if self.afk else "active",
                result=notification,
            )
        if mono - self._last_metrics_write >= self.cfg.metrics_interval:
            self.store.append_metrics(
                {
                    "ts": now_iso(),
                    "Afk": self.afk,
                    "idle_seconds": status["idle_seconds"],
                    "server_reachable": stats_ok,
                    "cpu_percent": metrics.get("cpu_percent"),
                    "cpu_source": metrics.get("cpu_source"),
                    "memory_used_percent": metrics.get("memory", {}).get("used_percent"),
                    "memory_available_mb": metrics.get("memory", {}).get("available_mb"),
                    "disk_used_percent": metrics.get("disk", {}).get("used_percent"),
                    "disk_free_mb": metrics.get("disk", {}).get("free_mb"),
                    "engine_rss_mb": metrics.get("engine", {}).get("rss_mb"),
                    "engine_threads": metrics.get("engine", {}).get("threads"),
                    "engine_cpu_percent": metrics.get("engine", {}).get("cpu_percent"),
                    "load1": (metrics.get("loadavg") or [0.0])[0],
                }
            )
            self._last_metrics_write = mono
        self.store.write_status(status)
        if self.cfg.indexed:
            self.store.write_llm_context(build_llm_context(self.cfg, status, self.store))
        if transitioned or mono - self._last_log >= self.cfg.log_interval:
            LOG.info(
                "state=%s idle=%.1fs cpu=%.1f%% mem=%.1f%% engine_rss=%.2fMB threads=%s "
                "best=%s online=%s affinity=%s degraded=%s",
                "AFK" if self.afk else "ACTIVE",
                status["idle_seconds"],
                metrics.get("cpu_percent", 0.0),
                metrics.get("memory", {}).get("used_percent", 0.0),
                metrics.get("engine", {}).get("rss_mb", 0.0),
                metrics.get("engine", {}).get("threads", 0),
                status["best_cores"],
                status["online_cores"],
                status["topology"].get("engine_affinity"),
                status["topology"].get("degraded_reasons", []),
            )
            self._last_log = mono
        return status

    def run(self, duration: float = 0.0) -> None:
        began = time.monotonic()
        try:
            self.start()
            while not self._stop_event.is_set():
                if duration > 0 and time.monotonic() - began >= duration:
                    break
                wait = self.cfg.poll_interval
                if duration > 0:
                    wait = min(wait, max(0.0, duration - (time.monotonic() - began)))
                if self._stop_event.wait(wait):
                    break
                if duration > 0 and time.monotonic() - began >= duration:
                    break
                self.poll_once()
        finally:
            self.shutdown()

    def shutdown(self) -> None:
        if self._shutdown_done:
            return
        self._shutdown_done = True
        self._stop_event.set()
        record = None
        if self.afk or self.policy.active_state is not None:
            record = self.policy.exit_afk("shutdown")
            self.afk = False
        self.store.event(
            "daemon_stop",
            restored_policy=record,
            policy_active=self.policy.active_state is not None,
        )
        try:
            final = self._build_status(
                time.monotonic(),
                self.snapshot().get("metrics", {}),
                self._server_reachable,
                self._stats,
                self._activity,
            )
            self.store.write_status(final)
            if self.cfg.indexed:
                self.store.write_llm_context(build_llm_context(self.cfg, final, self.store))
        except Exception as exc:  # never leave planed cores pinned because status failed
            LOG.warning("final status write failed: %s", exc)
        LOG.info("stopped; AFK policy restored and final status written")


# ---------------------------------------------------------------------------
# Low-load / high-load benchmark
# ---------------------------------------------------------------------------


def _percentile(sorted_vals: list[float], pct: float) -> float:
    if not sorted_vals:
        return 0.0
    k = (len(sorted_vals) - 1) * (pct / 100.0)
    f = int(k)
    c = min(f + 1, len(sorted_vals) - 1)
    return sorted_vals[f] + (sorted_vals[c] - sorted_vals[f]) * (k - f)


def run_benchmark(
    cfg: AfkConfig,
    *,
    requests: int = 6,
    concurrency: int = 2,
    live: bool = False,
    query: str = "python programming language",
    low_seconds: float = 1.5,
) -> dict[str, Any]:
    requests = max(1, requests)
    concurrency = max(1, min(concurrency, requests, 8))
    low_seconds = clamp(low_seconds, 0.3, 30.0)
    store = StateStore(cfg)
    pid = resolve_engine_pid(cfg.engine_pid)
    client = EngineStatsClient(cfg)
    # Unique suffix guarantees live queries miss the engine's 300s cache even
    # when --benchmark-live is run repeatedly; cached mode intentionally hits it.
    nonce = dt.datetime.now(dt.timezone.utc).strftime("%H%M%S") + f"-{os.getpid()}"

    def safe_stats() -> dict[str, Any]:
        try:
            return client.fetch()
        except NetworkError:
            return {}

    low_sampler = SystemSampler()
    disk_before = read_disk_usage(cfg.directory)
    low_sampler.sample(pid, cfg.directory)
    time.sleep(low_seconds)
    low_metrics = low_sampler.sample(pid, cfg.directory)
    low_used = float(low_metrics.get("memory", {}).get("used_percent", 0.0) or 0.0)
    if low_used >= cfg.ram_limit_percent:
        msg = (
            f"RAM usage {low_used:.2f}% reached limit {cfg.ram_limit_percent:.2f}% "
            "— aborting benchmark"
        )
        store.event("ram_limit_reached", memory_used_percent=low_used, limit_percent=cfg.ram_limit_percent, context="benchmark")
        raise RamLimitExceeded(msg, low_used)

    def do_request(index: int) -> dict[str, Any]:
        q = f"{query} {index} run{nonce}" if live else query
        endpoint = join_url(cfg.url, "api/search") + "?" + urllib.parse.urlencode(
            {"q": q, "limit": 5}
        )
        started = time.perf_counter()
        try:
            code, data = http_json(
                endpoint,
                timeout=max(30.0, cfg.stats_timeout * 10.0),
                insecure_tls=cfg.insecure_tls,
            )
            elapsed = time.perf_counter() - started
            ok = code == 200 and isinstance(data, dict) and "results" in data
            return {
                "index": index,
                "query": q,
                "status": code,
                "ok": ok,
                "elapsed_s": round(elapsed, 4),
                "count": data.get("count") if isinstance(data, dict) else None,
                "providers": ({
                    k: v.get("status") for k, v in data.get("providers", {}).items()
                    if isinstance(v, dict)
                } if isinstance(data, dict) and isinstance(data.get("providers"), dict) else {}),
            }
        except NetworkError as exc:
            return {
                "index": index,
                "status": None,
                "ok": False,
                "elapsed_s": round(time.perf_counter() - started, 4),
                "error": str(exc),
            }

    warm = None
    if not live:
        warm = do_request(-1)
    stats_before = safe_stats()

    monitor_samples: list[dict[str, Any]] = []
    stop_monitor = threading.Event()
    monitor_ready = threading.Event()

    def monitor() -> None:
        sampler = SystemSampler()
        try:
            sampler.sample(pid, cfg.directory)
        finally:
            monitor_ready.set()
        while not stop_monitor.is_set():
            try:
                monitor_samples.append(sampler.sample(pid, cfg.directory))
            except Exception:
                pass
            stop_monitor.wait(0.05)
        # Final sample covers the request tail even for sub-50ms cached runs.
        try:
            monitor_samples.append(sampler.sample(pid, cfg.directory))
        except Exception:
            pass

    monitor_thread = threading.Thread(target=monitor, name="afk-bench-monitor", daemon=True)
    monitor_thread.start()
    monitor_ready.wait(timeout=2.0)
    wall_start = time.perf_counter()
    with concurrent.futures.ThreadPoolExecutor(max_workers=concurrency) as pool:
        futures = [pool.submit(do_request, i) for i in range(requests)]
        results = [f.result() for f in futures]
    wall_seconds = time.perf_counter() - wall_start
    stop_monitor.set()
    monitor_thread.join(timeout=2.0)
    stats_after = safe_stats()
    disk_after = read_disk_usage(cfg.directory)

    ok_results = [r for r in results if r.get("ok")]
    latencies = sorted(float(r["elapsed_s"]) for r in ok_results)
    high_cpu = [float(s.get("cpu_percent", 0.0)) for s in monitor_samples] or [0.0]
    high_mem_pct = [
        float(s.get("memory", {}).get("used_percent", 0.0)) for s in monitor_samples
    ] or [0.0]
    high_mem_used = [float(s.get("memory", {}).get("used_mb", 0.0)) for s in monitor_samples] or [0.0]
    high_rss = [float(s.get("engine", {}).get("rss_mb", 0.0)) for s in monitor_samples] or [0.0]
    high_threads = [int(s.get("engine", {}).get("threads", 0)) for s in monitor_samples] or [0]
    high_engine_cpu = [
        float(s.get("engine", {}).get("cpu_percent", 0.0)) for s in monitor_samples
    ] or [0.0]
    cpu_sources = sorted({str(s.get("cpu_source", "")) for s in monitor_samples if s.get("cpu_source")})

    stats_delta = {
        "requests": int(stats_after.get("requests", 0)) - int(stats_before.get("requests", 0)),
        "searches": int(stats_after.get("searches", 0)) - int(stats_before.get("searches", 0)),
        "cache_hits": int(stats_after.get("cache_hits", 0)) - int(stats_before.get("cache_hits", 0)),
    }
    low_cpu = float(low_metrics.get("cpu_percent", 0.0))
    low_mem = float(low_metrics.get("memory", {}).get("used_mb", 0.0))
    result: dict[str, Any] = {
        "schema": f"neel-afk-benchmark/v{SCHEMA_VERSION}",
        "generated_at": now_iso(),
        "engine_pid": pid,
        "config": {
            "Url": cfg.url,
            "Directory": str(cfg.directory),
            "Indexed": cfg.indexed,
            "Afk_time": cfg.afk_time,
        },
        "parameters": {
            "requests": requests,
            "concurrency": concurrency,
            "mode": "live" if live else "cached",
            "query": query,
            "low_seconds": low_seconds,
        },
        "low_load": {
            "window_seconds": low_seconds,
            "cpu_percent": low_cpu,
            "cpu_source": low_metrics.get("cpu_source"),
            "memory_used_percent": low_metrics.get("memory", {}).get("used_percent"),
            "memory_used_mb": low_mem,
            "memory_available_mb": low_metrics.get("memory", {}).get("available_mb"),
            "engine_rss_mb": low_metrics.get("engine", {}).get("rss_mb"),
            "engine_threads": low_metrics.get("engine", {}).get("threads"),
            "engine_cpu_percent": low_metrics.get("engine", {}).get("cpu_percent"),
            "disk_used_mb": disk_before.get("used_mb"),
            "disk_free_mb": disk_before.get("free_mb"),
            "loadavg": low_metrics.get("loadavg", []),
        },
        "warmup": warm,
        "high_load": {
            "wall_seconds": round(wall_seconds, 3),
            "requests_total": requests,
            "requests_ok": len(ok_results),
            "requests_failed": requests - len(ok_results),
            "throughput_rps": round(requests / wall_seconds, 2) if wall_seconds > 0 else 0.0,
            "latency_s": {
                "min": round(latencies[0], 4) if latencies else 0.0,
                "avg": round(statistics.mean(latencies), 4) if latencies else 0.0,
                "p50": round(_percentile(latencies, 50), 4),
                "p95": round(_percentile(latencies, 95), 4),
                "max": round(latencies[-1], 4) if latencies else 0.0,
            },
            "cpu_avg_percent": round(statistics.mean(high_cpu), 2),
            "cpu_peak_percent": round(max(high_cpu), 2),
            "cpu_sources": cpu_sources,
            "engine_cpu_avg_percent": round(statistics.mean(high_engine_cpu), 2),
            "engine_cpu_peak_percent": round(max(high_engine_cpu), 2),
            "memory_avg_used_percent": round(statistics.mean(high_mem_pct), 2),
            "memory_peak_used_percent": round(max(high_mem_pct), 2),
            "memory_peak_used_mb": round(max(high_mem_used), 2),
            "engine_rss_avg_mb": round(statistics.mean(high_rss), 2),
            "engine_rss_peak_mb": round(max(high_rss), 2),
            "engine_threads_peak": max(high_threads),
            "samples": len(monitor_samples),
            "disk_used_mb_after": disk_after.get("used_mb"),
            "disk_used_mb_delta": round(
                float(disk_after.get("used_mb", 0.0)) - float(disk_before.get("used_mb", 0.0)), 2
            ),
            "disk_free_mb_after": disk_after.get("free_mb"),
            "stats_delta": stats_delta,
        },
        "results": results,
        "comparison": {
            "cpu_delta_percent_points": round(
                round(max(high_cpu), 2) - low_cpu, 2
            ),
            "memory_delta_mb": round(max(high_mem_used) - low_mem, 2),
            "storage_delta_mb": round(
                float(disk_after.get("used_mb", 0.0)) - float(disk_before.get("used_mb", 0.0)), 2
            ),
        },
        "success": len(ok_results) == requests,
    }
    store.event(
        "benchmark_complete",
        mode=result["parameters"]["mode"],
        requests_ok=len(ok_results),
        requests_total=requests,
        cpu_peak_percent=result["high_load"]["cpu_peak_percent"],
        memory_peak_used_percent=result["high_load"]["memory_peak_used_percent"],
        engine_rss_peak_mb=result["high_load"]["engine_rss_peak_mb"],
        wall_seconds=result["high_load"]["wall_seconds"],
    )
    if cfg.indexed:
        store.write_benchmark(result)
    return result


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------


def setup_logging(level: str) -> None:
    logging.basicConfig(
        level=getattr(logging, level, logging.INFO),
        format="%(asctime)s %(levelname)s [neel_afk] %(message)s",
        stream=sys.stderr,
    )


def build_parser() -> argparse.ArgumentParser:
    default_cfg = str(default_config_path())
    p = argparse.ArgumentParser(
        description=(
            "NeelSearchEngine AFK/core-policy daemon: idle detection, best-core pinning, "
            "core sleeping, JSON index/status output, LLM context and load benchmark."
        )
    )
    p.add_argument("--config", default=default_cfg, help=f"config JSON path (default: {default_cfg})")
    p.add_argument("--init-config", metavar="PATH", help="write a sample config JSON and exit")
    p.add_argument("--force", action="store_true", help="overwrite existing file with --init-config")
    p.add_argument("--once", action="store_true", help="run one poll (with transition) and exit")
    p.add_argument("--status", action="store_true", help="print observational status JSON and exit")
    p.add_argument("--llm-context", action="store_true", help="print LLM context JSON and exit")
    p.add_argument("--benchmark", action="store_true", help="run low/high search load benchmark")
    p.add_argument("--benchmark-requests", type=int, default=6)
    p.add_argument("--benchmark-concurrency", type=int, default=2)
    p.add_argument("--benchmark-live", action="store_true", help="use unique live queries per request")
    p.add_argument("--benchmark-query", default="python programming language")
    p.add_argument("--benchmark-low-seconds", type=float, default=1.5)
    p.add_argument("--duration", type=float, default=0.0, help="stop after N seconds (0=forever)")
    p.add_argument("--force-afk", action="store_true", help="force Afk=true (sleep cores immediately)")
    p.add_argument("--dry-run", action="store_true", help="log policy actions without changing affinity/sysfs")
    p.add_argument("--no-sleep-cores", action="store_true", help="pin engine affinity only; do not offline cores")
    p.add_argument(
        "--log-level",
        choices=["DEBUG", "INFO", "WARNING", "ERROR"],
        help="override config Log_level",
    )
    return p


def init_config_file(path: pathlib.Path, force: bool) -> int:
    if path.exists() and not force:
        print(f"config already exists: {path} (use --force to overwrite)", file=sys.stderr)
        return 2
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        atomic_write_json(path, sample_config())
    except OSError as exc:
        print(f"cannot write config {path}: {exc}", file=sys.stderr)
        return 1
    print(json.dumps({"written": str(path), "config": sample_config()}, indent=2))
    return 0


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    if args.init_config:
        return init_config_file(pathlib.Path(args.init_config).expanduser().resolve(), args.force)

    overrides: dict[str, Any] = {}
    if args.force_afk:
        overrides["Afk"] = True
    if args.dry_run:
        overrides["Dry_run"] = True
    if args.no_sleep_cores:
        overrides["Sleep_cores"] = False
    if args.log_level:
        overrides["Log_level"] = args.log_level
    try:
        cfg = load_config(pathlib.Path(args.config).expanduser().resolve(), overrides or None)
    except ConfigError as exc:
        print(f"config error: {exc}", file=sys.stderr)
        return 2
    setup_logging(cfg.log_level)

    if args.status:
        controller = AfkController(cfg)
        try:
            status = controller.snapshot()
        except RamLimitExceeded as exc:
            print(f"ram limit reached: {exc}", file=sys.stderr)
            return 137
        if cfg.indexed:
            controller.store.write_status(status)
            controller.store.write_llm_context(build_llm_context(cfg, status, controller.store))
        print(json.dumps(status, indent=2, sort_keys=True))
        return 0

    if args.llm_context:
        controller = AfkController(cfg)
        try:
            status = controller.snapshot()
        except RamLimitExceeded as exc:
            print(f"ram limit reached: {exc}", file=sys.stderr)
            return 137
        context = build_llm_context(cfg, status, controller.store)
        if cfg.indexed:
            controller.store.write_llm_context(context)
        print(json.dumps(context, indent=2, sort_keys=True))
        return 0

    if args.benchmark:
        try:
            result = run_benchmark(
                cfg,
                requests=args.benchmark_requests,
                concurrency=args.benchmark_concurrency,
                live=args.benchmark_live,
                query=args.benchmark_query,
                low_seconds=args.benchmark_low_seconds,
            )
        except RamLimitExceeded as exc:
            print(f"ram limit reached: {exc}", file=sys.stderr)
            return 137
        except Exception as exc:
            print(f"benchmark error: {exc}", file=sys.stderr)
            return 1
        print(json.dumps(result, indent=2, sort_keys=True))
        return 0 if result.get("success") else 1

    if args.once:
        controller = AfkController(cfg)
        try:
            try:
                status = controller.start()
            except RamLimitExceeded as exc:
                print(f"ram limit reached: {exc}", file=sys.stderr)
                return 137
            print(json.dumps(status, indent=2, sort_keys=True))
        finally:
            controller.shutdown()
        return 0

    controller = AfkController(cfg)

    def _handle_signal(signum: int, _frame: Any) -> None:
        controller.request_stop(signum)

    for sig in (signal.SIGINT, signal.SIGTERM):
        try:
            signal.signal(sig, _handle_signal)
        except (ValueError, OSError):
            pass
    atexit.register(controller.shutdown)
    try:
        try:
            controller.run(duration=args.duration)
        except RamLimitExceeded as exc:
            print(f"ram limit reached: {exc}", file=sys.stderr)
            return 137
        except KeyboardInterrupt:
            controller.request_stop()
    finally:
        controller.shutdown()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
