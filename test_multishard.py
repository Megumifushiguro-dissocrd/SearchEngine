#!/usr/bin/env python3
"""Unit tests for MultiShard, SearchEngine.SearchAfk and RAM guard."""

from __future__ import annotations

import json
import os
import pathlib
import tempfile
import time
import unittest
from unittest import mock

import MultiShard as ms
import neel_afk as core
from SearchEngine import SearchAfk


def cfg_dict(**overrides):
    data = core.sample_config()
    data.update(
        {
            "Indexed": True,
            "Dry_run": True,
            "Sleep_cores": False,
            "Log_level": "ERROR",
            "MultiShard_log": "",
        }
    )
    data.update(overrides)
    return data


def make_manager(tmp: str, **overrides) -> ms.MultiShard:
    data = cfg_dict()
    data.update(
        {
            "Directory": str(pathlib.Path(tmp) / "out"),
            "MultiShard_sleep_after": 0.2,
            "MultiShard_capacity": 2,
            "Sharding": 2,
        }
    )
    data.update(overrides)
    cfg = core.parse_config(data, pathlib.Path(tmp) / "afk_config.json")
    return ms.MultiShard(cfg, timeout=1.0)


def fake_search(url, **kwargs):
    if "/stats" in url:
        return 200, {"requests": 1, "searches": 0, "cache_hits": 0}
    parsed = __import__("urllib.parse").parse.urlparse(url)
    q = __import__("urllib.parse").parse.parse_qs(parsed.query).get("q", [""])[0]
    return 200, {
        "query": q,
        "count": 1,
        "results": [
            {
                "title": f"Title {q}",
                "url": f"https://example.com/{q.replace(' ', '-')}",
                "snippet": "snippet",
                "engine": "test",
            }
        ],
        "providers": {"test": {"status": "ok", "count": 1}},
        "answer": None,
        "instant": None,
    }


class MultiShardConfigTests(unittest.TestCase):
    def test_parse_new_config_keys_and_named_shards(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = {
                "Afk": False,
                "Afk_time": 30,
                "Indexed": True,
                "Directory": str(pathlib.Path(tmp) / "out"),
                "Url": "http://127.0.0.1:8080",
                "Sharding": "unlimited",
                "MultiShard_log": "logs/",
                "MultiShard_sleep_after": 12.5,
                "MultiShard_capacity": 10,
                "MultiShard_memory_mb": 10,
                "Ram_limit_percent": 96.5,
                "Description": "global-desc",
                "Multi1_name": "alpha",
                "Multi1_description": "first shard",
                "Multi2_name": "beta",
            }
            cfg = core.parse_config(data, pathlib.Path(tmp) / "afk_config.json")
            self.assertEqual(cfg.sharding, "unlimited")
            self.assertEqual(cfg.multi_shard_log, "logs/")
            self.assertEqual(cfg.multi_shard_sleep_after, 12.5)
            self.assertEqual(cfg.multi_shard_capacity, 10)
            self.assertEqual(cfg.multi_shard_memory_mb, 10.0)
            self.assertEqual(cfg.ram_limit_percent, 96.5)
            self.assertEqual(len(cfg.named_shards), 2)
            self.assertEqual(cfg.named_shards[0]["name"], "alpha")
            self.assertEqual(cfg.named_shards[0]["description"], "first shard")
            self.assertEqual(cfg.named_shards[1]["name"], "beta")
            self.assertEqual(cfg.named_shards[1]["description"], "global-desc")
            mc = ms.load_multishard_config(cfg)
            self.assertEqual(mc.log_path, (pathlib.Path(tmp) / "logs" / "multishard.jsonl").resolve())

    def test_sharding_accepts_count_zero_and_rejects_bad(self):
        self.assertEqual(core.parse_sharding(3), 3)
        self.assertEqual(core.parse_sharding("0"), "unlimited")
        self.assertEqual(core.parse_sharding("auto"), "unlimited")
        for bad in (True, -1, "abc", 1.5, None):
            with self.assertRaises(core.ConfigError, msg=repr(bad)):
                core.parse_sharding(bad)

    def test_missing_or_empty_log_path_disables_logging(self):
        with tempfile.TemporaryDirectory() as tmp:
            for raw in (None, "", "   "):
                data = cfg_dict()
                if raw is None:
                    data.pop("MultiShard_log", None)
                else:
                    data["MultiShard_log"] = raw
                cfg = core.parse_config(data, pathlib.Path(tmp) / "afk_config.json")
                mc = ms.load_multishard_config(cfg)
                self.assertIsNone(mc.log_path)


class MultiShardRuntimeTests(unittest.TestCase):
    def test_search_wakes_shard_sleeps_when_idle_logs_and_restores_wake(self):
        with tempfile.TemporaryDirectory() as tmp:
            log_dir = pathlib.Path(tmp) / "shardlogs"
            mgr = make_manager(
                tmp,
                MultiShard_log=str(log_dir),
                MultiShard_sleep_after=0.2,
                Sharding=2,
            )
            try:
                with mock.patch.object(core, "http_json", side_effect=fake_search):
                    first = mgr.search("alpha query", limit=5)
                self.assertEqual(first["count"], 1)
                self.assertIn(first["shard"], ("alpha", "beta"))
                status = mgr.status()
                self.assertEqual(len(status["shards"]), 2)
                self.assertEqual(status["capacity_per_shard"], 2)
                self.assertEqual(status["memory_limit_mb_per_shard"], 10.0)
                self.assertEqual(status["MultiShard_log"], str(log_dir / "multishard.jsonl"))
                self.assertTrue((log_dir / "multishard.jsonl").exists())
                time.sleep(0.6)
                status = mgr.status()
                self.assertTrue(any(s["state"] == "sleeping" for s in status["shards"]))
                with mock.patch.object(core, "http_json", side_effect=fake_search):
                    second = mgr.search("wake query", limit=5)
                self.assertEqual(second["count"], 1)
                status = mgr.status()
                self.assertTrue(any(s["wake_count"] >= 1 for s in status["shards"]))
                events = [
                    json.loads(line)["event"]
                    for line in (log_dir / "multishard.jsonl").read_text().splitlines()
                ]
                self.assertIn("shard_wake", events)
                self.assertIn("shard_sleep", events)
                self.assertIn("search_complete", events)
            finally:
                mgr.close()
            status = mgr.status()
            self.assertTrue(status["closed"])
            self.assertTrue(all(s["state"] == "sleeping" for s in status["shards"]))

    def test_no_log_path_writes_no_log_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            mgr = make_manager(tmp, MultiShard_log="")
            try:
                with mock.patch.object(core, "http_json", side_effect=fake_search):
                    out = mgr.search("no log", limit=3)
                self.assertEqual(out["count"], 1)
                self.assertIsNone(mgr.status()["MultiShard_log"])
                self.assertIsNone(mgr.log_error)
                self.assertFalse((pathlib.Path(tmp) / "out").exists())
            finally:
                mgr.close()

    def test_search_many_merges_and_unlimited_grows_shards_by_capacity(self):
        with tempfile.TemporaryDirectory() as tmp:
            mgr = make_manager(
                tmp,
                Sharding="unlimited",
                MultiShard_capacity=2,
                MultiShard_log="",
            )
            try:
                queries = ["q1", "q2", "q3", "q4", "q5"]
                with mock.patch.object(core, "http_json", side_effect=fake_search):
                    merged = mgr.search_many(queries, limit=5, merge=True)
                self.assertEqual(len(mgr.status()["shards"]), 3)  # ceil(5 / 2)
                self.assertEqual(merged["search_count"], 5)
                self.assertEqual(merged["count"], 5)
                self.assertEqual(len(merged["shards_used"]), 3)
                self.assertEqual(merged["errors"], [])
                self.assertEqual(
                    sorted(r["url"] for r in merged["results"]),
                    ["https://example.com/q1", "https://example.com/q2", "https://example.com/q3",
                     "https://example.com/q4", "https://example.com/q5"],
                )
            finally:
                mgr.close()

    def test_more_than_ten_searches_spreads_across_shards(self):
        with tempfile.TemporaryDirectory() as tmp:
            mgr = make_manager(
                tmp,
                Sharding="unlimited",
                MultiShard_capacity=10,
                MultiShard_log="",
            )
            try:
                queries = [f"query-{i}" for i in range(11)]
                with mock.patch.object(core, "http_json", side_effect=fake_search):
                    out = mgr.search_many(queries, limit=5, merge=True)
                self.assertEqual(len(mgr.status()["shards"]), 2)  # ceil(11 / 10)
                self.assertEqual(out["search_count"], 11)
                self.assertEqual(out["count"], 11)
                self.assertEqual(len(out["shards_used"]), 2)
                self.assertEqual(out["errors"], [])
                per_shard = {}
                for src in queries:
                    per_shard[src] = None
                self.assertTrue(all(r["shard"] for r in out["results"]))
            finally:
                mgr.close()

    def test_shard_memory_budget_is_enforced_and_logged(self):
        def fake_large(url, **kwargs):
            if "/stats" in url:
                return 200, {"requests": 1, "searches": 0, "cache_hits": 0}
            return 200, {
                "query": "huge",
                "count": 1,
                "results": [{"title": "x", "url": "https://example.com/x", "snippet": "x" * 200000}],
                "providers": {},
            }

        with tempfile.TemporaryDirectory() as tmp:
            mgr = make_manager(
                tmp,
                Sharding=1,
                MultiShard_memory_mb=0.1,  # ~105 KB budget
                MultiShard_log=str(pathlib.Path(tmp) / "ms.jsonl"),
                MultiShard_capacity=10,
            )
            try:
                with mock.patch.object(core, "http_json", side_effect=fake_large):
                    out = mgr.search("huge", limit=100)
                self.assertEqual(out["count"], 0)
                self.assertIn("memory budget", out["error"])
                events = [json.loads(l)["event"] for l in (pathlib.Path(tmp) / "ms.jsonl").read_text().splitlines()]
                self.assertIn("memory_limit_exceeded", events)
            finally:
                mgr.close()

    def test_ram_limit_terminates_multishard_operation(self):
        with tempfile.TemporaryDirectory() as tmp:
            mgr = make_manager(tmp, MultiShard_log=str(pathlib.Path(tmp) / "ram.jsonl"))
            try:
                with mock.patch.object(
                    core, "read_meminfo", return_value={"used_percent": 96.0}
                ):
                    with self.assertRaises(core.RamLimitExceeded) as ctx:
                        mgr.search("ram check", limit=1)
                self.assertEqual(ctx.exception.used_percent, 96.0)
                events = [json.loads(l)["event"] for l in (pathlib.Path(tmp) / "ram.jsonl").read_text().splitlines()]
                self.assertIn("ram_limit_reached", events)
                self.assertTrue(mgr.status()["closed"])
            finally:
                mgr.close()


class SearchAfkAndRamTests(unittest.TestCase):
    def test_search_afk_import_and_search_status_shutdown(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = cfg_dict(
                Directory=str(pathlib.Path(tmp) / "out"),
                Engine_pid=os.getpid(),
                Sharding=1,
                MultiShard_log="",
                MultiShard_sleep_after=0.2,
            )
            cfg["Url"] = "http://127.0.0.1:8080"
            afk = SearchAfk(cfg)
            try:
                with mock.patch.object(core, "http_json", side_effect=fake_search):
                    out = afk.search("hello", limit=5)
                    status = afk.status()
                    self.assertEqual(out["count"], 1)
                    self.assertFalse(status["Afk"])
                    self.assertEqual(status["config"]["Sharding"], 1)
                    self.assertEqual(afk.shard_status()["shards_limit"], 1)
            finally:
                afk.shutdown()
            self.assertTrue(afk.multishard.status()["closed"])

    def test_controller_ram_guard_raises_137_condition_and_logs(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = core.parse_config(
                cfg_dict(
                    Directory=str(pathlib.Path(tmp) / "out"),
                    Engine_pid=os.getpid(),
                    Ram_limit_percent=95.0,
                ),
                pathlib.Path(tmp) / "afk_config.json",
            )
            ctrl = core.AfkController(cfg)
            with mock.patch.object(
                core, "read_meminfo", return_value={"used_percent": 95.5, "used_mb": 7000.0}
            ):
                with self.assertRaises(core.RamLimitExceeded) as ctx:
                    ctrl.snapshot()
            self.assertEqual(ctx.exception.used_percent, 95.5)
            events = [e["event"] for e in ctrl.store.events_tail()]
            self.assertIn("ram_limit_reached", events)
            ctrl.shutdown()


if __name__ == "__main__":
    unittest.main()
