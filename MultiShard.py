#!/usr/bin/env python3
"""MultiShard — sharded search runner for NeelSearchEngine.

User-facing config keys (shared with ``afk_config.json`` / ``SearchAfk``):

  Sharding: count          number of shards (positive integer), or
                           "unlimited"/"auto"/0 to grow shards on demand
  MultiShard_log: path     optional log file or directory; missing/empty = no
                           shard log is stored (code still runs normally)
  MultiShard_sleep_after:  seconds without requests before idle shards sleep
  MultiShard_capacity:     searches per shard per wave (default 10)
  MultiShard_memory_mb:    per-shard result memory budget (default 10 MB)
  Multi1_name / Multi1_description / Multi2_name / ...  named shard labels
  Description:             default description for shards
  Ram_limit_percent:       terminate with exit code 137 if RAM hits this %
  Url:                     NeelSearchEngine base URL (http/https)

Each shard owns a lazily created worker thread and a bounded result budget.
When idle for ``MultiShard_sleep_after`` seconds its executor is shut down and
the shard enters the ``sleeping`` state; the next request wakes it again.
"""

from __future__ import annotations

import argparse
import atexit
import collections
import concurrent.futures
import dataclasses
import datetime as dt
import json
import os
import pathlib
import re
import sys
import threading
import time
import urllib.parse
from typing import Any, Callable

import neel_afk as core

SCHEMA_VERSION = 1
USER_AGENT = "NeoSearchEngine1.0/MozillaAndroind+11.9"
DEFAULT_TIMEOUT = 60.0


class ShardMemoryError(RuntimeError):
    """A search result exceeded its shard's memory budget."""


def now_iso() -> str:
    return dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds").replace("+00:00", "Z")


def _resolve_log_path(raw: str, base_dir: pathlib.Path) -> pathlib.Path | None:
    text = (raw or "").strip()
    if not text:
        return None
    trailing_slash = text.endswith(("/", os.sep))
    p = pathlib.Path(text).expanduser()
    if not p.is_absolute():
        p = base_dir / p
    p = p.resolve()
    is_dir = trailing_slash or p.is_dir() or not p.suffix
    if is_dir:
        return p / "multishard.jsonl"
    return p


@dataclasses.dataclass
class MultiShardConfig:
    url: str = "http://127.0.0.1:8080"
    sharding: int | str = 2
    log_path: pathlib.Path | None = None
    sleep_after: float = 30.0
    capacity: int = 10
    memory_mb: float = 10.0
    ram_limit_percent: float = 95.0
    insecure_tls: bool = False
    description: str = ""
    named_shards: list[dict[str, Any]] = dataclasses.field(default_factory=list)
    config_path: pathlib.Path = pathlib.Path("afk_config.json")


def load_multishard_config(source: Any = None) -> MultiShardConfig:
    """Accept a config path, raw dict, AfkConfig, or None (repo default)."""
    if isinstance(source, core.AfkConfig):
        cfg = source
    else:
        if source is None:
            source = pathlib.Path(__file__).resolve().with_name(core.DEFAULT_CONFIG_NAME)
        if isinstance(source, (str, pathlib.Path)):
            path = pathlib.Path(source).expanduser().resolve()
            cfg = core.load_config(path)
        elif isinstance(source, dict):
            base = pathlib.Path.cwd() / core.DEFAULT_CONFIG_NAME
            cfg = core.parse_config(source, base.resolve())
        else:
            raise core.ConfigError(
                "MultiShard config must be a path, dict, or AfkConfig instance"
            )
    log_path = _resolve_log_path(cfg.multi_shard_log, cfg.config_path.parent)
    return MultiShardConfig(
        url=cfg.url,
        sharding=cfg.sharding,
        log_path=log_path,
        sleep_after=cfg.multi_shard_sleep_after,
        capacity=cfg.multi_shard_capacity,
        memory_mb=cfg.multi_shard_memory_mb,
        ram_limit_percent=cfg.ram_limit_percent,
        insecure_tls=cfg.insecure_tls,
        description=cfg.description,
        named_shards=list(cfg.named_shards),
        config_path=cfg.config_path,
    )


class Shard:
    def __init__(
        self,
        manager: "MultiShard",
        shard_id: int,
        name: str,
        description: str,
        capacity: int,
        memory_mb: float,
    ) -> None:
        self.manager = manager
        self.shard_id = shard_id
        self.name = name
        self.description = description
        self.capacity = capacity
        self.memory_limit_mb = memory_mb
        self.memory_budget_bytes = max(1, int(memory_mb * 1024 * 1024))
        self._lock = threading.Lock()
        self._executor: concurrent.futures.ThreadPoolExecutor | None = None
        self.state = "sleeping"
        self.inflight = 0
        self.jobs = 0
        self.errors = 0
        self.wake_count = 0
        self.sleep_count = 0
        self.peak_memory_bytes = 0
        self.last_used = 0.0
        self.created_at = now_iso()

    def _ensure_executor_locked(self) -> bool:
        woke = False
        if self._executor is None:
            self._executor = concurrent.futures.ThreadPoolExecutor(
                max_workers=1,
                thread_name_prefix=f"multishard-{self.shard_id}-{self.name}",
            )
            self.state = "active"
            self.wake_count += 1
            woke = True
        return woke

    def submit(self, fn: Callable[..., Any], *args: Any) -> concurrent.futures.Future:
        woke = False
        with self._lock:
            if self.manager._closed:
                raise RuntimeError("MultiShard manager is closed")
            woke = self._ensure_executor_locked()
            self.last_used = time.monotonic()
            self.inflight += 1
            fut = self._executor.submit(fn, *args)  # type: ignore[union-attr]
        if woke:
            self.manager._log("shard_wake", shard_id=self.shard_id, shard=self.name)
        fut.add_done_callback(self._done)
        return fut

    def _done(self, fut: concurrent.futures.Future) -> None:
        failed = False
        try:
            failed = fut.cancelled() or fut.exception() is not None
        except (concurrent.futures.CancelledError, Exception):
            failed = True
        with self._lock:
            self.inflight = max(0, self.inflight - 1)
            self.last_used = time.monotonic()
            if failed:
                self.errors += 1
            else:
                self.jobs += 1

    def record_memory(self, size_bytes: int) -> None:
        with self._lock:
            self.peak_memory_bytes = max(self.peak_memory_bytes, int(size_bytes))

    def sleep_if_idle(self, now: float, sleep_after: float) -> bool:
        executor = None
        with self._lock:
            if self.state != "active" or self.inflight > 0 or self._executor is None:
                return False
            if now - self.last_used < sleep_after:
                return False
            executor = self._executor
            self._executor = None
            self.state = "sleeping"
            self.sleep_count += 1
        try:
            executor.shutdown(wait=False, cancel_futures=True)
        except Exception:
            pass
        self.manager._log("shard_sleep", shard_id=self.shard_id, shard=self.name)
        return True

    def sleep_now(self) -> bool:
        return self.sleep_if_idle(time.monotonic() + 10**9, 0.0)

    def info(self) -> dict[str, Any]:
        with self._lock:
            return {
                "id": self.shard_id,
                "name": self.name,
                "description": self.description,
                "state": self.state,
                "inflight": self.inflight,
                "jobs": self.jobs,
                "errors": self.errors,
                "wake_count": self.wake_count,
                "sleep_count": self.sleep_count,
                "capacity": self.capacity,
                "memory_limit_mb": self.memory_limit_mb,
                "memory_peak_mb": round(self.peak_memory_bytes / (1024.0 * 1024.0), 4),
                "last_used_iso": (
                    dt.datetime.fromtimestamp(self.last_used, tz=dt.timezone.utc)
                    .isoformat(timespec="seconds")
                    .replace("+00:00", "Z")
                    if self.last_used
                    else None
                ),
            }


class MultiShard:
    """Sharded search manager with idle sleep, optional JSONL logs and RAM guard."""

    def __init__(self, config: Any = None, *, timeout: float = DEFAULT_TIMEOUT) -> None:
        self.config = load_multishard_config(config)
        self.timeout = float(timeout)
        self.url = self.config.url
        self._lock = threading.RLock()
        self._shards: list[Shard] = []
        self._rr = 0
        self._closed = False
        self._events: collections.deque[dict[str, Any]] = collections.deque(maxlen=200)
        self._log_lock = threading.Lock()
        self._log_path = self.config.log_path
        self.log_error: str | None = None
        self._fatal_error: core.RamLimitExceeded | None = None
        self._watchdog_stop = threading.Event()
        self._watchdog: threading.Thread | None = None
        self._init_log()
        self._log(
            "manager_start",
            url=self.url,
            Sharding=self.config.sharding,
            capacity=self.config.capacity,
            memory_mb=self.config.memory_mb,
            sleep_after=self.config.sleep_after,
            log_path=str(self._log_path) if self._log_path else None,
        )
        if isinstance(self.config.sharding, int):
            self._ensure_shards(self.config.sharding)
        elif self.config.named_shards:
            self._ensure_shards(len(self.config.named_shards))
        self._start_watchdog()

    @classmethod
    def from_config(cls, source: Any = None, **kwargs: Any) -> "MultiShard":
        return cls(source, **kwargs)

    # -- logging ---------------------------------------------------------
    def _init_log(self) -> None:
        if not self._log_path:
            return
        try:
            self._log_path.parent.mkdir(parents=True, exist_ok=True)
            probe = self._log_path.parent / f".ms-probe-{os.getpid()}"
            probe.write_text("ok", encoding="utf-8")
            probe.unlink()
        except OSError as exc:
            self.log_error = f"{type(exc).__name__}: {exc}"
            self._log_path = None

    def _log(self, event: str, **fields: Any) -> dict[str, Any]:
        record = {"ts": now_iso(), "event": event, **fields}
        self._events.append(record)
        if self._log_path:
            line = json.dumps(record, sort_keys=True, ensure_ascii=False) + "\n"
            with self._log_lock:
                try:
                    with self._log_path.open("a", encoding="utf-8") as fh:
                        fh.write(line)
                except OSError as exc:
                    self.log_error = f"{type(exc).__name__}: {exc}"
                    self._log_path = None
        return record

    # -- shards ----------------------------------------------------------
    def _shard_def(self, index: int) -> tuple[str, str]:
        defs = self.config.named_shards
        if defs:
            idx = (index - 1) % len(defs)
            entry = defs[idx]
            name = str(entry.get("name") or f"shard-{index}")
            desc = str(entry.get("description") or self.config.description)
            if len(defs) < index:
                # flat names exhausted: cycle names only if count is fixed
                pass
            return name, desc
        return f"shard-{index}", self.config.description

    def _ensure_shards(self, count: int) -> list[Shard]:
        with self._lock:
            while len(self._shards) < count:
                idx = len(self._shards) + 1
                name, desc = self._shard_def(idx)
                # Avoid duplicate display names when cycling definitions.
                existing = {s.name for s in self._shards}
                if name in existing:
                    name = f"{name}-{idx}"
                shard = Shard(
                    self,
                    idx,
                    name,
                    desc,
                    self.config.capacity,
                    self.config.memory_mb,
                )
                self._shards.append(shard)
                self._log(
                    "shard_create",
                    shard_id=idx,
                    shard=name,
                    description=desc,
                    capacity=self.config.capacity,
                    memory_limit_mb=self.config.memory_mb,
                )
            return list(self._shards)

    def _pick_shard(self) -> Shard:
        with self._lock:
            if isinstance(self.config.sharding, int):
                pool = self._ensure_shards(self.config.sharding)
            else:
                minimum = max(1, len(self.config.named_shards))
                pool = self._ensure_shards(minimum)
            shard = pool[self._rr % len(pool)]
            self._rr += 1
            return shard

    def _sleep_after_plan(self) -> float:
        return max(0.1, self.config.sleep_after)

    def _start_watchdog(self) -> None:
        if self._watchdog is not None and self._watchdog.is_alive():
            return
        self._watchdog = threading.Thread(
            target=self._watchdog_loop, name="multishard-watchdog", daemon=True
        )
        self._watchdog.start()

    def _watchdog_loop(self) -> None:
        interval = min(1.0, max(0.05, self._sleep_after_plan() / 2.0))
        while not self._watchdog_stop.wait(interval):
            if self._closed:
                break
            try:
                self.sleep_idle_shards()
                self._check_ram(raise_error=False)
            except Exception as exc:
                self._log("watchdog_error", error=f"{type(exc).__name__}: {exc}")

    def sleep_idle_shards(self) -> list[str]:
        now = time.monotonic()
        slept: list[str] = []
        with self._lock:
            shards = list(self._shards)
        for shard in shards:
            if shard.sleep_if_idle(now, self._sleep_after_plan()):
                slept.append(shard.name)
        return slept

    # -- RAM guard -------------------------------------------------------
    def _check_ram(self, *, raise_error: bool = True) -> None:
        if self._fatal_error is not None and raise_error:
            raise self._fatal_error
        try:
            mem = core.read_meminfo()
            used = float(mem.get("used_percent", 0.0) or 0.0)
        except Exception:
            return
        if used >= self.config.ram_limit_percent:
            message = (
                f"RAM usage {used:.2f}% reached limit {self.config.ram_limit_percent:.2f}% "
                "— shutting down MultiShard"
            )
            self._fatal_error = core.RamLimitExceeded(message, used)
            self._log(
                "ram_limit_reached",
                memory_used_percent=used,
                limit_percent=self.config.ram_limit_percent,
            )
            if raise_error:
                self.close(emit_event=False)
                raise self._fatal_error

    # -- search ----------------------------------------------------------
    def _http_search(self, query: str, limit: int, deep: int, shard: Shard) -> dict[str, Any]:
        params: dict[str, str] = {"q": query, "limit": str(max(1, int(limit)))}
        if deep > 0:
            params["deep"] = str(min(10, int(deep)))
        endpoint = self.url.rstrip("/") + "/api/search?" + urllib.parse.urlencode(params)
        started = time.perf_counter()
        code, data = core.http_json(
            endpoint,
            method="GET",
            headers={"User-Agent": USER_AGENT, "Accept": "application/json"},
            timeout=self.timeout,
            insecure_tls=self.config.insecure_tls,
        )
        elapsed = time.perf_counter() - started
        if code != 200 or not isinstance(data, dict):
            error = data.get("error") if isinstance(data, dict) else f"HTTP {code}"
            return {
                "query": query,
                "count": 0,
                "results": [],
                "providers": {},
                "error": error or f"HTTP {code}",
                "http_status": code,
                "shard": shard.name,
                "shard_id": shard.shard_id,
                "elapsed_s": round(elapsed, 4),
            }
        raw_size = len(json.dumps(data, ensure_ascii=False).encode("utf-8"))
        shard.record_memory(raw_size)
        if raw_size > shard.memory_budget_bytes:
            self._log(
                "memory_limit_exceeded",
                shard_id=shard.shard_id,
                shard=shard.name,
                result_bytes=raw_size,
                memory_limit_mb=shard.memory_limit_mb,
            )
            raise ShardMemoryError(
                f"result size {raw_size} bytes exceeds shard memory budget "
                f"{shard.memory_limit_mb} MB"
            )
        out = dict(data)
        out["shard"] = shard.name
        out["shard_id"] = shard.shard_id
        out["elapsed_s"] = round(elapsed, 4)
        return out

    @staticmethod
    def _safe_worker(
        manager: "MultiShard", shard: Shard, query: str, limit: int, deep: int
    ) -> dict[str, Any]:
        try:
            return manager._http_search(query, limit, deep, shard)
        except ShardMemoryError as exc:
            return {
                "query": query,
                "count": 0,
                "results": [],
                "providers": {},
                "error": str(exc),
                "shard": shard.name,
                "shard_id": shard.shard_id,
            }
        except Exception as exc:
            return {
                "query": query,
                "count": 0,
                "results": [],
                "providers": {},
                "error": f"{type(exc).__name__}: {exc}",
                "shard": shard.name,
                "shard_id": shard.shard_id,
            }

    def search(self, query: str, *, limit: int = 10, deep: int = 0) -> dict[str, Any]:
        """Search one query using an available shard (wakes it if sleeping)."""
        self._check_ram()
        q = str(query).strip()
        if not q:
            raise ValueError("query must not be empty")
        shard = self._pick_shard()
        self._log("search_dispatch", shard_id=shard.shard_id, shard=shard.name, query=q, limit=limit, deep=deep)
        fut = shard.submit(self._safe_worker, self, shard, q, int(limit), int(deep))
        try:
            result = fut.result()
        except Exception as exc:
            result = {
                "query": q,
                "count": 0,
                "results": [],
                "error": f"{type(exc).__name__}: {exc}",
                "shard": shard.name,
                "shard_id": shard.shard_id,
            }
        self._log(
            "search_complete",
            shard_id=shard.shard_id,
            shard=shard.name,
            query=q,
            count=result.get("count"),
            error=result.get("error"),
        )
        self._check_ram()
        return result

    def search_many(
        self,
        queries: list[str],
        *,
        limit: int = 10,
        deep: int = 0,
        merge: bool = False,
        max_queries_per_wave: int | None = None,
    ) -> list[dict[str, Any]] | dict[str, Any]:
        """Search a batch across shards.

        Each shard handles up to ``capacity`` searches per wave. With
        ``Sharding: unlimited`` enough shards are created for the batch.
        ``merge=True`` merges/dedupes all result URLs into one response.
        """
        self._check_ram()
        qs = [str(q).strip() for q in queries if str(q).strip()]
        if not qs:
            return self._merged([], qs) if merge else []
        cap = max(1, self.config.capacity)
        if isinstance(self.config.sharding, int):
            pool = self._ensure_shards(self.config.sharding)
        else:
            need = max(
                len(self.config.named_shards),
                1,
                (len(qs) + cap - 1) // cap,
            )
            pool = self._ensure_shards(need)
        wave_limit = max_queries_per_wave or (len(pool) * cap)
        results: list[dict[str, Any]] = []
        for start in range(0, len(qs), wave_limit):
            wave = qs[start : start + wave_limit]
            futures: list[concurrent.futures.Future] = []
            for idx, q in enumerate(wave):
                shard = pool[idx % len(pool)]
                self._log(
                    "search_dispatch",
                    shard_id=shard.shard_id,
                    shard=shard.name,
                    query=q,
                    limit=limit,
                    deep=deep,
                )
                futures.append(
                    (
                        q,
                        shard,
                        shard.submit(self._safe_worker, self, shard, q, int(limit), int(deep)),
                    )
                )
            for q, shard, fut in futures:
                try:
                    res = fut.result()
                except Exception as exc:
                    res = {
                        "query": q,
                        "count": 0,
                        "results": [],
                        "error": f"{type(exc).__name__}: {exc}",
                        "shard": shard.name,
                        "shard_id": shard.shard_id,
                    }
                results.append(res)
                self._log(
                    "search_complete",
                    shard_id=shard.shard_id,
                    shard=shard.name,
                    query=q,
                    count=res.get("count"),
                    error=res.get("error"),
                )
        self._check_ram()
        if merge:
            return self._merged(results, qs)
        return results

    def _merged(self, results: list[dict[str, Any]], queries: list[str]) -> dict[str, Any]:
        seen: set[str] = set()
        merged: list[dict[str, Any]] = []
        shards_used: set[str] = set()
        errors: list[str] = []
        for res in results:
            if res.get("shard"):
                shards_used.add(str(res["shard"]))
            if res.get("error"):
                errors.append(f"{res.get('query', '')}: {res['error']}")
            for item in res.get("results", []) or []:
                if not isinstance(item, dict):
                    continue
                key = str(item.get("url", "")).strip().lower().rstrip("/")
                if not key or key in seen:
                    continue
                seen.add(key)
                copy = dict(item)
                copy["shard"] = res.get("shard")
                merged.append(copy)
        return {
            "queries": queries,
            "count": len(merged),
            "results": merged,
            "search_count": len(results),
            "shards_used": sorted(shards_used),
            "errors": errors,
            "providers": {},
        }

    # -- lifecycle / status ---------------------------------------------
    def status(self) -> dict[str, Any]:
        with self._lock:
            shards = [s.info() for s in self._shards]
        return {
            "schema": f"neel-multishard-status/v{SCHEMA_VERSION}",
            "generated_at": now_iso(),
            "url": self.url,
            "Sharding": self.config.sharding,
            "shards_limit": self.config.sharding if isinstance(self.config.sharding, int) else "unlimited",
            "capacity_per_shard": self.config.capacity,
            "memory_limit_mb_per_shard": self.config.memory_mb,
            "sleep_after_seconds": self.config.sleep_after,
            "ram_limit_percent": self.config.ram_limit_percent,
            "MultiShard_log": str(self._log_path) if self._log_path else None,
            "log_error": self.log_error,
            "closed": self._closed,
            "shards": shards,
            "recent_events": list(self._events)[-30:],
        }

    def close(self, *, emit_event: bool = True) -> None:
        if self._closed:
            return
        if emit_event:
            self._log("manager_stop")
        self._watchdog_stop.set()
        self._closed = True
        with self._lock:
            shards = list(self._shards)
        for shard in shards:
            shard.sleep_now()
        wd = self._watchdog
        if wd is not None and wd.is_alive() and wd is not threading.current_thread():
            wd.join(timeout=2.0)

    def __enter__(self) -> "MultiShard":
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------


def _build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        description=(
            "MultiShard — run NeelSearchEngine searches through named shards with "
            "idle sleep, optional logs and RAM guard."
        )
    )
    p.add_argument("--config", default=str(pathlib.Path(__file__).resolve().with_name(core.DEFAULT_CONFIG_NAME)))
    p.add_argument("--query", "-q", action="append", default=[], help="query (repeat for batch)")
    p.add_argument("--limit", type=int, default=10)
    p.add_argument("--deep", type=int, default=0)
    p.add_argument("--merge", action="store_true", help="merge/dedupe results of multiple queries")
    p.add_argument("--status", action="store_true", help="print shard manager status and exit")
    p.add_argument("--sleep-after", type=float, default=None, help="override idle sleep seconds")
    p.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT)
    return p


def main(argv: list[str] | None = None) -> int:
    args = _build_parser().parse_args(argv)
    try:
        manager = MultiShard.from_config(args.config, timeout=args.timeout)
    except core.ConfigError as exc:
        print(f"config error: {exc}", file=sys.stderr)
        return 2
    if args.sleep_after is not None:
        manager.config.sleep_after = max(0.1, float(args.sleep_after))
    try:
        manager._check_ram()
        if args.status:
            print(json.dumps(manager.status(), indent=2, sort_keys=True))
            return 0
        if not args.query:
            print("no query given (use --query or --status)", file=sys.stderr)
            return 2
        if len(args.query) == 1:
            out: Any = manager.search(args.query[0], limit=args.limit, deep=args.deep)
        else:
            out = manager.search_many(
                args.query, limit=args.limit, deep=args.deep, merge=args.merge
            )
        print(json.dumps(out, indent=2, sort_keys=True))
        return 0
    except core.RamLimitExceeded as exc:
        print(f"ram limit reached: {exc}", file=sys.stderr)
        return 137
    finally:
        manager.close()


if __name__ == "__main__":
    raise SystemExit(main())
