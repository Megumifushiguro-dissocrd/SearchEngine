#!/usr/bin/env python3
"""Live end-to-end tests for the NeelSearchEngine wrapper against the REAL
binary — but ONLY on routes that never touch the network (schema, stats,
doctor, history, clear_cache, clear_history). Provider-hitting routes are
the manual/live battery's job; CI must stay network-free.

Skipped automatically when the binary isn't built. CI builds it (release)
before running the Python suite.
"""

import json
import os
import tempfile
import unittest

from neelsearch import NeelSearchEngine


def binary_available() -> bool:
    try:
        NeelSearchEngine._find_binary()
        return True
    except FileNotFoundError:
        return False


@unittest.skipUnless(binary_available(), "neel-search binary not built")
class OpsLiveTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.eng = NeelSearchEngine()

    def setUp(self):
        # Env changes are scoped to each test and always restored.
        self._saved = {
            k: os.environ.get(k)
            for k in ("NEEL_HISTORY_PATH", "NEEL_DISK_CACHE_PATH")
        }

    def tearDown(self):
        for k, v in self._saved.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v

    # ---- schema ----

    def test_schema_live_returns_all_ten(self):
        schemas = self.eng.schema()
        expected = {
            "search-response", "page", "turbo-report", "research-digest",
            "shard-plan", "shard-merge", "watch-report", "stats", "error",
            "rules",
        }
        self.assertEqual(set(schemas), expected)
        for name, s in schemas.items():
            self.assertEqual(s["type"], "object", name)
            self.assertTrue(s["$schema"].startswith("http"), name)

    def test_schema_named_live(self):
        one = self.eng.schema("page")
        self.assertIn("url", one["required"])
        self.assertIn("title", one["properties"])

    # ---- stats ----

    def test_stats_live_shape(self):
        st = self.eng.stats()
        self.assertIsInstance(st["version"], str)
        self.assertTrue(st["version"], "version must not be empty")
        for key in (
            "requests", "searches", "cache_hits", "disk_hits",
            "flight_coalesced", "uptime_seconds",
        ):
            self.assertIn(key, st)
            self.assertIsInstance(st[key], int, key)
        self.assertEqual(len(st["providers"]), 3)
        self.assertEqual(len(st["breakers"]), 3)
        for b in st["breakers"].values():
            self.assertEqual(b["state"], "closed")

    # ---- doctor ----

    def test_doctor_live_is_honest_text(self):
        report = self.eng.doctor()
        self.assertIn("doctor", report)
        self.assertIn("breakers", report)
        self.assertIn("history", report)
        # The closing honesty line is part of the contract.
        self.assertIn("no fabricated results", report)

    # ---- history (temp store — no network, no pollution) ----

    def test_history_roundtrip_live(self):
        with tempfile.TemporaryDirectory() as tmp:
            hist = os.path.join(tmp, "history.jsonl")
            os.environ["NEEL_HISTORY_PATH"] = hist
            rec = {
                "ts": 1, "kind": "search", "query": "live-test-q",
                "count": 2, "top": [], "providers": [],
            }
            with open(hist, "w") as f:
                f.write(json.dumps(rec) + "\n")
            recs = self.eng.history(limit=5)
            self.assertEqual(len(recs), 1)
            self.assertEqual(recs[0]["query"], "live-test-q")
            self.assertEqual(recs[0]["count"], 2)

    def test_history_grep_live(self):
        with tempfile.TemporaryDirectory() as tmp:
            hist = os.path.join(tmp, "history.jsonl")
            os.environ["NEEL_HISTORY_PATH"] = hist
            with open(hist, "w") as f:
                f.write(json.dumps({"kind": "search", "query": "keepme"}) + "\n")
                f.write(json.dumps({"kind": "search", "query": "dropme"}) + "\n")
            recs = self.eng.history(limit=10, grep="KEEP")
            self.assertEqual([r["query"] for r in recs], ["keepme"])

    # ---- clear_cache / clear_history ----

    def test_clear_cache_live_temp_store(self):
        with tempfile.TemporaryDirectory() as tmp:
            store = os.path.join(tmp, "cache.jsonl")
            os.environ["NEEL_DISK_CACHE_PATH"] = store
            with open(store, "w") as f:
                f.write("{}\n")
            out = self.eng.clear_cache()
            self.assertTrue(out["cleared"])
            self.assertFalse(os.path.exists(store), "store file must be gone")

    def test_clear_history_live(self):
        with tempfile.TemporaryDirectory() as tmp:
            hist = os.path.join(tmp, "history.jsonl")
            os.environ["NEEL_HISTORY_PATH"] = hist
            with open(hist, "w") as f:
                f.write("{}\n")
            out = self.eng.clear_history()
            self.assertTrue(out["cleared"])
            self.assertFalse(os.path.exists(hist), "history file must be gone")


if __name__ == "__main__":
    unittest.main()