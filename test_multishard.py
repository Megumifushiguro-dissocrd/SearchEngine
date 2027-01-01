#!/usr/bin/env python3
"""Tests for the native Rust MultiShard, Python shim, SearchAfk and RAM guard."""

from __future__ import annotations

import json
import os
import pathlib
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from unittest import mock
from urllib.parse import parse_qs, urlparse

import MultiShard as ms
import neel_afk as core
from SearchEngine import SearchAfk


class FakeEngine(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        parsed = urlparse(self.path)
        if parsed.path == "/stats":
            payload = {"requests": 1, "searches": 0, "cache_hits": 0}
        elif parsed.path == "/api/search":
            q = parse_qs(parsed.query).get("q", [""])[0]
            item = {
                "title": f"Title {q}",
                "url": f"https://example.com/{q.replace(' ', '-')}",
                "snippet": "x" * 200000 if q == "huge" else "snippet",
                "engine": "test",
            }
            payload = {
                "query": q,
                "count": 1,
                "results": [item],
                "providers": {"test": {"status": "ok", "count": 1}},
                "answer": None,
                "instant": None,
            }
        else:
            payload = {"error": "not found"}
        body = json.dumps(payload).encode("utf-8")
        self.send_response(200 if "error" not in payload else 404)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def setUpModule():
    global SERVER, SERVER_THREAD, ENGINE_URL
    SERVER = ThreadingHTTPServer(("127.0.0.1", 0), FakeEngine)
    SERVER.daemon_threads = True
    SERVER_THREAD = threading.Thread(target=SERVER.serve_forever, daemon=True)
    SERVER_THREAD.start()
    ENGINE_URL = f"http://127.0.0.1:{SERVER.server_address[1]}"


def tearDownModule():
    SERVER.shutdown()
    SERVER.server_close()
    SERVER_THREAD.join(timeout=2)


def cfg_dict(**overrides):
    data = core.sample_config()
    data.update(
        {
            "Indexed": True,
            "Dry_run": True,
            "Sleep_cores": False,
            "Log_level": "ERROR",
            "MultiShard_log": "",
            "Url": ENGINE_URL,
        }
    )
    data.update(overrides)
    return data


def make_manager(tmp: str, **overrides) -> ms.MultiShard:
    data = cfg_dict()
    data.update(
        {
            "Directory": str(pathlib.Path(tmp) / "out"),
            "MultiShard_sleep_after": 0.15,
            "MultiShard_capacity": 2,
            "Sharding": 2,
        }
    )
    data.update(overrides)
    return ms.MultiShard(data, timeout=2.0)


class MultiShardConfigTests(unittest.TestCase):
    def test_parse_new_config_keys_and_named_shards(self):
        with tempfile.TemporaryDirectory() as tmp:
            log_dir = pathlib.Path(tmp) / "logs"
            data = cfg_dict(
                Sharding="unlimited",
                MultiShard_log=str(log_dir) + "/",
                MultiShard_sleep_after=12.5,
                MultiShard_capacity=10,
                MultiShard_memory_mb=10,
                Ram_limit_percent=96.5,
                Description="global-desc",
                Multi1_name="alpha",
                Multi1_description="first shard",
                Multi2_name="beta",
            )
            data.pop("Multi2_description", None)  # exercise Description fallback
            # Python AFK config parser accepts the same keys.
            cfg = core.parse_config(data, pathlib.Path(tmp) / "afk_config.json")
            self.assertEqual(cfg.sharding, "unlimited")
            self.assertEqual(cfg.multi_shard_log, str(log_dir) + "/")
            self.assertEqual(cfg.multi_shard_sleep_after, 12.5)
            self.assertEqual(cfg.multi_shard_capacity, 10)
            self.assertEqual(cfg.multi_shard_memory_mb, 10.0)
            self.assertEqual(cfg.ram_limit_percent, 96.5)
            self.assertEqual(len(cfg.named_shards), 2)
            self.assertEqual(cfg.named_shards[0]["name"], "alpha")
            self.assertEqual(cfg.named_shards[0]["description"], "first shard")
            self.assertEqual(cfg.named_shards[1]["name"], "beta")
            self.assertEqual(cfg.named_shards[1]["description"], "global-desc")

            # Native Rust config/status parser exposes the same fields.
            mgr = ms.MultiShard(data)
            try:
                status = mgr.status()
            finally:
                mgr.close()
            self.assertEqual(status["Sharding"], "unlimited")
            self.assertEqual(status["capacity_per_shard"], 10)
            self.assertEqual(status["memory_limit_mb_per_shard"], 10.0)
            self.assertEqual(status["sleep_after_seconds"], 12.5)
            self.assertEqual(status["ram_limit_percent"], 96.5)
            self.assertEqual(status["MultiShard_log"], str(log_dir / "multishard.jsonl"))
            self.assertEqual(
                [(s["name"], s["description"]) for s in status["shards"]],
                [("alpha", "first shard"), ("beta", "global-desc")],
            )

    def test_sharding_accepts_count_zero_and_rejects_bad(self):
        self.assertEqual(core.parse_sharding(3), 3)
        self.assertEqual(core.parse_sharding("0"), "unlimited")
        self.assertEqual(core.parse_sharding("auto"), "unlimited")
        for bad in (True, -1, "abc", 1.5, None):
            with self.assertRaises(core.ConfigError, msg=repr(bad)):
                core.parse_sharding(bad)
        with tempfile.TemporaryDirectory() as tmp:
            cfg = pathlib.Path(tmp) / "bad.json"
            cfg.write_text(json.dumps(cfg_dict(Sharding="abc")), encoding="utf-8")
            mgr = ms.MultiShard(cfg)
            with self.assertRaises(RuntimeError) as ctx:
                mgr.status()
            self.assertIn("config error", str(ctx.exception))
            mgr.close()

    def test_missing_or_empty_log_path_disables_logging(self):
        with tempfile.TemporaryDirectory() as tmp:
            for raw in (None, "", "   "):
                data = cfg_dict()
                if raw is None:
                    data.pop("MultiShard_log", None)
                else:
                    data["MultiShard_log"] = raw
                mgr = ms.MultiShard(data)
                try:
                    status = mgr.status()
                finally:
                    mgr.close()
                self.assertIsNone(status["MultiShard_log"])
                self.assertIsNone(status["log_error"])

    def test_snake_case_dict_keys_are_accepted_by_shim(self):
        with tempfile.TemporaryDirectory() as tmp:
            log_dir = pathlib.Path(tmp) / "mslogs"
            data = {
                "url": ENGINE_URL,
                "sharding": 1,
                "multi_shard_log": str(log_dir),
                "multi_shard_capacity": 10,
                "multi_shard_memory_mb": 10,
                "multi_shard_sleep_after": 0.5,
                "ram_limit_percent": 95,
                "multi1_name": "solo",
                "multi1_description": "single shard",
            }
            mgr = ms.MultiShard(data)
            try:
                status = mgr.status()
            finally:
                mgr.close()
            self.assertEqual(status["Sharding"], 1)
            self.assertEqual(status["shards"][0]["name"], "solo")
            self.assertEqual(status["MultiShard_log"], str(log_dir / "multishard.jsonl"))


class MultiShardRuntimeTests(unittest.TestCase):
    def test_search_wakes_shard_sleeps_when_idle_logs_and_restores_wake(self):
        with tempfile.TemporaryDirectory() as tmp:
            log_dir = pathlib.Path(tmp) / "shardlogs"
            mgr = make_manager(
                tmp,
                MultiShard_log=str(log_dir),
                MultiShard_sleep_after=0.15,
                Sharding=2,
            )
            try:
                first = mgr.search("alpha query", limit=5)
                self.assertEqual(first["count"], 1)
                self.assertIn(first["shard"], ("alpha", "beta"))
                status = mgr.status()
                self.assertEqual(len(status["shards"]), 2)
                self.assertEqual(status["capacity_per_shard"], 2)
                self.assertEqual(status["memory_limit_mb_per_shard"], 10.0)
                self.assertEqual(
                    status["MultiShard_log"], str(log_dir / "multishard.jsonl")
                )
                self.assertTrue((log_dir / "multishard.jsonl").exists())
                deadline = time.time() + 3.0
                while time.time() < deadline:
                    status = mgr.status()
                    if all(s["state"] == "sleeping" for s in status["shards"]):
                        break
                    time.sleep(0.1)
                self.assertTrue(
                    any(s["state"] == "sleeping" for s in status["shards"])
                )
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
                out = mgr.search("no log", limit=3)
                self.assertEqual(out["count"], 1)
                self.assertIsNone(mgr.status()["MultiShard_log"])
                self.assertIsNone(mgr.status()["log_error"])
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
                merged = mgr.search_many(queries, limit=5, merge=True)
                status = mgr.status()
                self.assertEqual(len(status["shards"]), 3)  # ceil(5 / 2)
                self.assertEqual(merged["search_count"], 5)
                self.assertEqual(merged["count"], 5)
                self.assertEqual(len(merged["shards_used"]), 3)
                self.assertEqual(merged["errors"], [])
                self.assertEqual(
                    sorted(r["url"] for r in merged["results"]),
                    [
                        "https://example.com/q1",
                        "https://example.com/q2",
                        "https://example.com/q3",
                        "https://example.com/q4",
                        "https://example.com/q5",
                    ],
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
                out = mgr.search_many(queries, limit=5, merge=True)
                self.assertEqual(len(mgr.status()["shards"]), 2)  # ceil(11 / 10)
                self.assertEqual(out["search_count"], 11)
                self.assertEqual(out["count"], 11)
                self.assertEqual(len(out["shards_used"]), 2)
                self.assertEqual(out["errors"], [])
                self.assertTrue(all(r["shard"] for r in out["results"]))
            finally:
                mgr.close()

    def test_plan_previews_divide_without_searching(self):
        with tempfile.TemporaryDirectory() as tmp:
            mgr = make_manager(
                tmp,
                Sharding=2,
                Multi1_name="alpha",
                Multi2_name="beta",
                MultiShard_log="",
            )
            try:
                p = mgr.plan([f"q{i}" for i in range(5)])
                self.assertEqual(p["queries_run"], 5)
                self.assertEqual(p["shard_pool"][:2], ["alpha", "beta"])
                self.assertEqual(p["capacity_per_shard"], 2)
                self.assertEqual(sum(w["count"] for w in p["waves"]), 5)
                shards = {a["shard"] for w in p["waves"] for a in w["assignments"]}
                self.assertTrue(shards <= {"alpha", "beta"})
            finally:
                mgr.close()

    def test_shard_counts_of_handles_every_shape(self):
        import MultiShard as ms_mod

        self.assertEqual(
            ms_mod.shard_counts_of({"shard_counts": {"alpha": 3, "beta": 2}}),
            {"alpha": 3, "beta": 2},
        )
        arr = [
            {"shard": "alpha"},
            {"shard": "beta"},
            {"shard": "alpha"},
            {"query": "no shard"},
        ]
        self.assertEqual(ms_mod.shard_counts_of(arr), {"alpha": 2, "beta": 1})
        self.assertEqual(ms_mod.shard_counts_of({"shard": "alpha"}), {"alpha": 1})
        self.assertEqual(ms_mod.shard_counts_of(None), {})

    def test_search_many_and_plan_coerce_single_string(self):
        with tempfile.TemporaryDirectory() as tmp:
            mgr = make_manager(tmp, Sharding=1, MultiShard_log="")
            try:
                out = mgr.search_many("single query string", limit=2, merge=True)
                self.assertEqual(out["search_count"], 1)
                self.assertEqual(out["queries"], ["single query string"])
                p = mgr.plan("just one")
                self.assertEqual(p["queries_run"], 1)
                self.assertEqual(p["waves"][0]["assignments"][0]["query"], "just one")
            finally:
                mgr.close()

    def test_request_raises_on_op_level_error(self):
        # A stale native binary answering {"error": "unknown op: plan"} must
        # raise, not silently return the error dict (downstream KeyError trap).
        import io
        import threading

        import MultiShard as ms_mod

        class FakeProc:
            def __init__(self, line):
                self.stdin = io.StringIO()
                self.stdout = io.StringIO(line + "\n")
                self.stderr = io.StringIO("")

            def poll(self):
                return None

        mgr = ms_mod.MultiShard.__new__(ms_mod.MultiShard)
        mgr._lock = threading.Lock()
        mgr._closed_status = None
        mgr._proc = FakeProc('{"error": "unknown op: plan"}')
        with self.assertRaises(RuntimeError) as ctx:
            mgr._request({"op": "plan", "queries": ["q"]})
        self.assertIn("unknown op", str(ctx.exception))

    def test_twenty_queries_divide_across_two_shards_discord_style(self):
        with tempfile.TemporaryDirectory() as tmp:
            mgr = make_manager(
                tmp,
                Sharding=2,
                MultiShard_capacity=10,
                Multi1_name="alpha",
                Multi1_description="first shard",
                Multi2_name="beta",
                Multi2_description="second shard",
                MultiShard_log="",
            )
            try:
                queries = ["Who is Neel Madanlal"] * 20
                out = mgr.search_many(queries, limit=5, merge=True)
                self.assertEqual(out["search_count"], 20)
                self.assertEqual(sorted(out["shards_used"]), ["alpha", "beta"])
                # Discord-style divide: 20 searches split evenly, each shard
                # handling its own slice (round-robin by query index).
                self.assertEqual(out["shard_counts"], {"alpha": 10, "beta": 10})
                self.assertEqual(out["errors"], [])
            finally:
                mgr.close()

    def test_afk_time_governs_shard_sleep_when_sleep_after_unset(self):
        with tempfile.TemporaryDirectory() as tmp:
            # No MultiShard_sleep_after -> Afk_time is the idle-sleep knob.
            data = cfg_dict(Sharding=1, MultiShard_log="")
            data.pop("MultiShard_sleep_after", None)
            data["Afk_time"] = 12
            mgr = ms.MultiShard(data, timeout=2.0)
            try:
                self.assertEqual(mgr.status()["sleep_after_seconds"], 12.0)
            finally:
                mgr.close()
            # An explicit MultiShard_sleep_after still wins over Afk_time.
            data2 = cfg_dict(
                Sharding=1, MultiShard_log="", Afk_time=12, MultiShard_sleep_after=4.0
            )
            mgr2 = ms.MultiShard(data2, timeout=2.0)
            try:
                self.assertEqual(mgr2.status()["sleep_after_seconds"], 4.0)
            finally:
                mgr2.close()

    def test_shard_memory_budget_is_enforced_and_logged(self):
        with tempfile.TemporaryDirectory() as tmp:
            log_path = pathlib.Path(tmp) / "ms.jsonl"
            mgr = make_manager(
                tmp,
                Sharding=1,
                MultiShard_memory_mb=0.1,  # ~105 KB budget
                MultiShard_log=str(log_path),
                MultiShard_capacity=10,
            )
            try:
                out = mgr.search("huge", limit=100)
                self.assertEqual(out["count"], 0)
                self.assertIn("memory budget", out["error"])
                events = [
                    json.loads(line)["event"]
                    for line in log_path.read_text().splitlines()
                ]
                self.assertIn("memory_limit_exceeded", events)
            finally:
                mgr.close()

    def test_ram_limit_terminates_multishard_operation(self):
        with tempfile.TemporaryDirectory() as tmp:
            log_path = pathlib.Path(tmp) / "ram.jsonl"
            mgr = make_manager(
                tmp,
                Ram_limit_percent=1.0,
                MultiShard_log=str(log_path),
            )
            try:
                with self.assertRaises(core.RamLimitExceeded) as ctx:
                    mgr.search("ram check", limit=1)
                self.assertGreater(ctx.exception.used_percent, 1.0)
                events = [
                    json.loads(line)["event"]
                    for line in log_path.read_text().splitlines()
                ]
                self.assertIn("ram_limit_reached", events)
            finally:
                mgr.close()

    def test_native_cli_ram_limit_exits_137(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg_path = pathlib.Path(tmp) / "afk_config.json"
            events = pathlib.Path(tmp) / "ms.jsonl"
            data = cfg_dict(
                Ram_limit_percent=1.0,
                Directory=str(pathlib.Path(tmp) / "out"),
                MultiShard_log=str(events),
            )
            cfg_path.write_text(json.dumps(data), encoding="utf-8")
            binary = ms._find_binary()
            proc = subprocess.run(
                [binary, "--config", str(cfg_path), "--status"],
                capture_output=True,
                text=True,
                timeout=10,
            )
            self.assertEqual(proc.returncode, 137)
            self.assertIn("ram limit reached", proc.stderr)
            self.assertTrue(events.exists())
            self.assertIn(
                "ram_limit_reached",
                [json.loads(line)["event"] for line in events.read_text().splitlines()],
            )


class SearchAfkAndRamTests(unittest.TestCase):
    def test_search_afk_import_and_search_status_shutdown(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = cfg_dict(
                Directory=str(pathlib.Path(tmp) / "out"),
                Engine_pid=os.getpid(),
                Sharding=1,
                MultiShard_log="",
                MultiShard_sleep_after=0.2,
                Url=ENGINE_URL,
                Poll_interval=0.2,
            )
            afk = SearchAfk(cfg)
            try:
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


class UrlPreflightDiagnosisTests(unittest.TestCase):
    """The pure classifier behind MultiShard._preflight_url — the fix for
    the 'all shards return HTTP 404' mystery: a wrong `Url` (pointing at
    KittenBridge or any non-engine server) is now diagnosed at startup."""

    def test_engine_health_is_ok(self):
        level, msg = ms._health_diagnosis(True, {"status": "ok", "version": "0.3.1"})
        self.assertEqual(level, "ok")
        self.assertIn("Url looks right", msg)

    def test_kittenbridge_health_warns_and_names_it(self):
        body = {"status": "ok", "rule_code": 1299, "component": "KittenBridge"}
        level, msg = ms._health_diagnosis(True, body)
        self.assertEqual(level, "warn")
        self.assertIn("KittenBridge", msg)
        self.assertIn("NOT the NeelSearchEngine engine", msg)
        self.assertIn("neel-search", msg)  # the fix hint

    def test_unreachable_is_info_not_alarm(self):
        level, msg = ms._health_diagnosis(False, None)
        self.assertEqual(level, "info")
        self.assertIn("not reachable", msg)

    def test_unknown_json_warns(self):
        level, _ = ms._health_diagnosis(True, {"hello": "world"})
        self.assertEqual(level, "warn")

    def test_non_json_body_warns(self):
        level, _ = ms._health_diagnosis(True, "<html>oops</html>")
        self.assertEqual(level, "warn")


if __name__ == "__main__":
    unittest.main()
