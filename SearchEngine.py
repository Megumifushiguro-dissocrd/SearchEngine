#!/usr/bin/env python3
"""Unified Python entry point for NeelSearchEngine + SearchAfk + MultiShard.

Usage:

    from SearchEngine import SearchAfk
    import MultiShard

    afk = SearchAfk("afk_config.json")
    print(afk.status())                       # one observational snapshot
    print(afk.search("python programming language", limit=20))
    print(afk.search_many(["rust release", "python release"], limit=5, merge=True))
    print(afk.shard_status())
    afk.shutdown()                            # restores CPU policy + closes shards

``SearchAfk`` is the user-facing name for the AFK/core-policy controller from
``neel_afk.py``. It keeps the normal ``AfkController`` API (``start``,
``poll_once``, ``snapshot``, ``run``, ``shutdown``) and adds a ``MultiShard``
manager configured from the same JSON file, so its ``Url``, shard count,
logging, RAM guard and LLM settings always match NeelSearchEngine.
"""

from __future__ import annotations

import pathlib
from typing import Any

import neel_afk as _afk
from MultiShard import MultiShard
from neel_afk import (
    AfkConfig,
    ConfigError,
    RamLimitExceeded,
    build_llm_context,
    load_config,
    parse_config,
)
from neelsearch import NeelSearchEngine

__all__ = [
    "SearchAfk",
    "MultiShard",
    "NeelSearchEngine",
    "AfkConfig",
    "ConfigError",
    "RamLimitExceeded",
    "build_llm_context",
]


class SearchAfk(_afk.AfkController):
    """AFK controller with integrated sharded search helpers."""

    def __init__(self, config: Any = None, *, multishard: bool = True) -> None:
        cfg = self._coerce_config(config)
        super().__init__(cfg)
        self.multishard: MultiShard | None = MultiShard(cfg) if multishard else None

    @staticmethod
    def _coerce_config(config: Any) -> AfkConfig:
        if isinstance(config, AfkConfig):
            return config
        if config is None:
            default_path = pathlib.Path(__file__).resolve().with_name(_afk.DEFAULT_CONFIG_NAME)
            return load_config(default_path)
        if isinstance(config, (str, pathlib.Path)):
            return load_config(pathlib.Path(config).expanduser().resolve())
        if isinstance(config, dict):
            base = (pathlib.Path.cwd() / _afk.DEFAULT_CONFIG_NAME).resolve()
            return parse_config(config, base)
        raise ConfigError("config must be a JSON path, dict, or AfkConfig")

    # -- user-friendly aliases ------------------------------------------
    def status(self) -> dict[str, Any]:
        """Return one observational status JSON without changing policy."""
        return self.snapshot()

    def search(self, query: str, *, limit: int = 10, deep: int = 0) -> dict[str, Any]:
        """Run one search through MultiShard (wakes sleeping shards)."""
        if self.multishard is None:
            raise ConfigError("MultiShard is disabled for this SearchAfk instance")
        return self.multishard.search(query, limit=limit, deep=deep)

    def search_many(
        self,
        queries: list[str],
        *,
        limit: int = 10,
        deep: int = 0,
        merge: bool = False,
    ) -> Any:
        """Run a query batch across shards (10 searches per shard per wave)."""
        if self.multishard is None:
            raise ConfigError("MultiShard is disabled for this SearchAfk instance")
        return self.multishard.search_many(queries, limit=limit, deep=deep, merge=merge)

    def shard_status(self) -> dict[str, Any]:
        if self.multishard is None:
            return {"enabled": False}
        return self.multishard.status()

    def shutdown(self) -> None:
        try:
            super().shutdown()
        finally:
            if self.multishard is not None:
                self.multishard.close()
