#!/usr/bin/env python3
"""Unit tests for neel_afk.py (stdlib unittest, no network required)."""

from __future__ import annotations

import json
import os
import pathlib
import tempfile
import time
import unittest

import neel_afk as afk


def make_cfg(tmp: str, **overrides):
    data = afk.sample_config()
    data["Directory"] = tmp
    data["Url"] = "http://127.0.0.1:8080"
    data["Indexed"] = True
    data["Dry_run"] = True
    data["Sleep_cores"] = False
    data["Log_level"] = "ERROR"
    data.update(overrides)
    return afk.parse_config(data, pathlib.Path(tmp) / "config.json")


class UrlAndConfigTests(unittest.TestCase):
    def test_normalize_url_shorthand_and_https(self):
        self.assertEqual(afk.normalize_url("http:127.0.0.1:8080", "Url"), "http://127.0.0.1:8080")
        self.assertEqual(
            afk.normalize_url("https://example.com/api?x=1", "Url"),
            "https://example.com/api?x=1",
        )
        self.assertEqual(afk.normalize_url("http:/localhost:9", "Url"), "http://localhost:9")
        self.assertEqual(
            afk.normalize_url("https:127.0.0.1:8443", "Url"), "https://127.0.0.1:8443"
        )

    def test_normalize_url_rejects_bad(self):
        for bad in ("ftp://example.com", "http://", "http:   ", "not-a-url", "http://a b"):
            with self.assertRaises(afk.ConfigError, msg=bad):
                afk.normalize_url(bad, "Url")

    def test_required_keys_types_and_directory(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = afk.parse_config(
                {
                    "Afk": True,
                    "Afk_time": 7,
                    "Indexed": True,
                    "Directory": "./out-dir",
                    "Url": "http:127.0.0.1:8080",
                },
                pathlib.Path(tmp) / "config.json",
            )
            self.assertTrue(cfg.afk)
            self.assertEqual(cfg.afk_time, 7)
            self.assertTrue(cfg.indexed)
            self.assertEqual(cfg.directory, (pathlib.Path(tmp) / "out-dir").resolve())
            self.assertEqual(cfg.url, "http://127.0.0.1:8080")

    def test_afk_time_rejects_units_and_bool(self):
        with tempfile.TemporaryDirectory() as tmp:
            for bad in ("30m", "5s", 12.5, True, 0, -1):
                data = afk.sample_config()
                data["Afk_time"] = bad
                with self.assertRaises(afk.ConfigError, msg=repr(bad)):
                    afk.parse_config(data, pathlib.Path(tmp) / "c.json")

    def test_llm_config_and_key_env_validation(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = afk.sample_config()
            data["Llm"] = {
                "Enabled": True,
                "Url": "https://llm.example/v1/chat/completions",
                "Model": "m",
                "Api_key_env": "MY_KEY",
                "Send_on_transition": False,
                "Timeout": 3,
            }
            cfg = afk.parse_config(data, pathlib.Path(tmp) / "c.json")
            self.assertTrue(cfg.llm.enabled)
            self.assertEqual(cfg.llm.url, "https://llm.example/v1/chat/completions")
            self.assertEqual(cfg.llm.api_key_env, "MY_KEY")
            self.assertFalse(cfg.llm.send_on_transition)
            data["Llm"]["Api_key_env"] = "bad-name"
            with self.assertRaises(afk.ConfigError):
                afk.parse_config(data, pathlib.Path(tmp) / "c.json")

    def test_init_config_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = pathlib.Path(tmp) / "c.json"
            self.assertEqual(afk.init_config_file(p, force=False), 0)
            self.assertTrue(p.exists())
            self.assertEqual(json.loads(p.read_text())["Afk_time"], 30)
            self.assertEqual(afk.init_config_file(p, force=False), 2)
            self.assertEqual(afk.init_config_file(p, force=True), 0)


class TopologyTests(unittest.TestCase):
    def test_best_core_ranking_protection_and_min_online(self):
        cores = [
            afk.CpuCore(i, 2000000 if i < 6 else 2200000, 0, True, "schedutil", pathlib.Path(f"/tmp/cpu{i}"))
            for i in range(8)
        ]
        topo = afk.CoreTopology(cores, "test")
        self.assertEqual(topo.best_cores(1), [7])
        self.assertEqual(topo.best_cores(2), [7, 6])
        candidates = topo.offline_candidates([7], protect_cpu0=True, min_online_cores=1)
        self.assertNotIn(0, candidates)
        self.assertNotIn(7, candidates)
        self.assertEqual(sorted(candidates), [1, 2, 3, 4, 5, 6])
        limited = topo.offline_candidates([7], protect_cpu0=True, min_online_cores=3)
        self.assertEqual(len(limited), 5)
        unprotected = topo.offline_candidates([7], protect_cpu0=False, min_online_cores=1)
        self.assertIn(0, unprotected)
        self.assertEqual(len(unprotected), 7)  # all but the best core may sleep

    def test_discover_returns_cores(self):
        topo = afk.CoreTopology.discover()
        self.assertGreaterEqual(len(topo.cores), 1)
        self.assertTrue(cfg_lookup_ok(topo.online_ids()))


def cfg_lookup_ok(ids):
    return len(ids) >= 1 and all(isinstance(i, int) for i in ids)


class ActivityTests(unittest.TestCase):
    def test_own_poll_not_counted_but_real_activity_is(self):
        t = afk.ActivityTracker()
        first = t.update({"requests": 10, "searches": 2, "cache_hits": 1}, 1)
        self.assertFalse(first.active)
        second = t.update({"requests": 11, "searches": 2, "cache_hits": 1}, 1)
        self.assertFalse(second.active)
        third = t.update({"requests": 13, "searches": 2, "cache_hits": 1}, 1)
        self.assertTrue(third.active)
        self.assertEqual(third.external_requests, 1)
        fourth = t.update({"requests": 14, "searches": 3, "cache_hits": 1}, 1)
        self.assertTrue(fourth.active)
        self.assertEqual(fourth.searches_delta, 1)
        restarted = t.update({"requests": 2, "searches": 0, "cache_hits": 0}, 1)
        self.assertTrue(restarted.restarted)
        self.assertTrue(restarted.active)


class StoreTests(unittest.TestCase):
    def test_indexed_store_writes_status_index_and_bounds_metrics(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = make_cfg(tmp, Max_metrics_rows=10, Afk_time=5)
            store = afk.StateStore(cfg)
            status = {
                "generated_at": afk.now_iso(),
                "Afk": False,
                "Afk_mode": "auto",
                "Afk_time": 5,
                "Indexed": True,
                "Directory": str(cfg.directory),
                "Url": cfg.url,
                "idle_seconds": 1.0,
                "engine_pid": 0,
                "topology": {"best_cores": [7], "online_cores": [0, 7]},
                "last_transition": None,
                "rules": afk.DEFAULT_RULES,
                "metrics": {},
                "usage": {},
            }
            store.write_status(status)
            for i in range(15):
                store.append_metrics({"i": i})
            store.event("test", n=1)
            self.assertTrue((cfg.directory / "status.json").exists())
            self.assertTrue((cfg.directory / "index.json").exists())
            lines = (cfg.directory / "metrics.jsonl").read_text().splitlines()
            self.assertEqual(len(lines), 10)
            self.assertEqual(json.loads(lines[-1])["i"], 14)
            idx = json.loads((cfg.directory / "index.json").read_text())
            self.assertEqual(idx["Afk"], False)
            self.assertEqual(idx["Afk_time"], 5)
            self.assertEqual(idx["Indexed"], True)
            self.assertEqual(idx["Directory"], str(cfg.directory))
            self.assertEqual(len(idx["rules"]), len(afk.DEFAULT_RULES))
            store.write_state({"pid": 1, "offlined": []})
            self.assertEqual(store.read_state()["pid"], 1)
            store.clear_state()
            self.assertIsNone(store.read_state())

    def test_unindexed_store_writes_nothing(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = make_cfg(tmp, Indexed=False)
            store = afk.StateStore(cfg)
            store.write_json("status.json", {"x": 1})
            store.event("noop")
            store.append_metrics({"x": 1})
            self.assertFalse((cfg.directory / "status.json").exists())
            self.assertFalse((cfg.directory / "events.jsonl").exists())


class TelemetryAndLlmTests(unittest.TestCase):
    def test_cpu_sampler_reports_valid_source_and_percent(self):
        sampler = afk.CpuSampler()
        first = sampler.sample()
        time.sleep(0.1)
        second = sampler.sample()
        for val in (first, second):
            self.assertGreaterEqual(val, 0.0)
            self.assertLessEqual(val, 100.0)
        self.assertIn(sampler.last_source, ("proc_stat", "proc_sum_fallback"))

    def test_llm_notifier_uses_env_key_and_never_embeds_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = make_cfg(tmp, Indexed=False)
            cfg.llm = afk.LlmConfig(
                enabled=True,
                url="https://llm.example/v1/chat/completions",
                model="test-model",
                api_key_env="TEST_NEEL_LLM_KEY",
                send_on_transition=True,
                timeout=1.0,
            )
            store = afk.StateStore(cfg)
            status = {
                "generated_at": afk.now_iso(),
                "Afk": True,
                "Afk_mode": "auto",
                "Afk_time": 30,
                "idle_seconds": 40.0,
                "server_reachable": True,
                "engine_pid": 1,
                "topology": {},
                "usage": {},
                "last_transition": None,
            }
            captured = {}

            def fake_request(url, *, method="GET", payload=None, headers=None, timeout=5.0, insecure_tls=False):
                captured.update(
                    url=url, method=method, payload=payload, headers=headers or {}, timeout=timeout
                )
                return 200, b'{"choices":[{"message":{"content":"ok"}}]}', "application/json"

            original = afk.http_request
            afk.http_request = fake_request
            os.environ["TEST_NEEL_LLM_KEY"] = "super-secret-test-key"
            try:
                result = afk.LlmNotifier(cfg).notify(status, store)
            finally:
                afk.http_request = original
                os.environ.pop("TEST_NEEL_LLM_KEY", None)
            self.assertTrue(result["ok"])
            self.assertEqual(captured["method"], "POST")
            self.assertEqual(captured["headers"]["Authorization"], "Bearer super-secret-test-key")
            self.assertNotIn("super-secret-test-key", json.dumps(captured["payload"]))
            self.assertEqual(captured["payload"]["model"], "test-model")
            body = json.dumps(captured["payload"])
            self.assertIn("neel-afk-llm-context", body)
            self.assertIn("rules", body)


class PolicyAndControllerTests(unittest.TestCase):
    def test_policy_dry_run_enter_exit(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = make_cfg(tmp, Engine_pid=os.getpid(), Dry_run=True, Sleep_cores=True)
            cfg.directory.mkdir(parents=True, exist_ok=True)
            store = afk.StateStore(cfg)
            policy = afk.CpuPolicy(cfg, afk.CoreTopology.discover(), store)
            rec = policy.enter_afk("test")
            self.assertTrue(rec["dry_run"])
            self.assertEqual(rec["pid"], os.getpid())
            self.assertIn("would_pin_to", rec)
            out = policy.exit_afk("test_exit")
            self.assertTrue(out["dry_run"])
            self.assertIsNone(policy.active_state)

    def test_controller_enters_afk_on_idle_and_wakes_on_activity(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = make_cfg(
                tmp,
                Afk_time=1,
                Poll_interval=0.2,
                Engine_pid=os.getpid(),
                Dry_run=True,
                Sleep_cores=False,
                Metrics_interval=0.2,
                Log_interval=60,
            )
            ctrl = afk.AfkController(cfg)
            stats = {"requests": 10, "searches": 1, "cache_hits": 1}
            ctrl.client.fetch = lambda: dict(stats)  # type: ignore[method-assign]
            first = ctrl.poll_once()
            self.assertFalse(first["Afk"])
            time.sleep(1.05)
            second = ctrl.poll_once()
            self.assertTrue(second["Afk"])
            self.assertEqual(second["last_transition"]["reason"], "idle_timeout")
            stats["searches"] = 2
            stats["requests"] = 13
            third = ctrl.poll_once()
            self.assertFalse(third["Afk"])
            self.assertEqual(third["last_transition"]["reason"], "activity")
            events = [
                json.loads(line)["event"]
                for line in (cfg.directory / "events.jsonl").read_text().splitlines()
            ]
            self.assertIn("enter_afk", events)
            self.assertIn("exit_afk", events)
            ctrl.shutdown()
            final = json.loads((cfg.directory / "status.json").read_text())
            self.assertFalse(final["Afk"])
            ctx = afk.build_llm_context(cfg, third, ctrl.store)
            self.assertIn("instructions", ctx)
            self.assertTrue(ctx["endpoints"]["search"].startswith("http://127.0.0.1:8080/"))
            self.assertEqual(ctx["rules"], afk.DEFAULT_RULES)

    def test_forced_afk_enters_immediately(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = make_cfg(
                tmp,
                Afk=True,
                Afk_time=999,
                Engine_pid=os.getpid(),
                Dry_run=True,
                Sleep_cores=False,
            )
            ctrl = afk.AfkController(cfg)
            ctrl.client.fetch = lambda: {"requests": 1, "searches": 0, "cache_hits": 0}  # type: ignore[method-assign]
            # Avoid repository default out dir: cfg.directory is tmp.
            status = ctrl.start()
            self.assertTrue(status["Afk"])
            self.assertEqual(status["last_transition"]["reason"], "forced_config")
            ctrl.shutdown()


if __name__ == "__main__":
    unittest.main()
