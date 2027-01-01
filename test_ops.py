#!/usr/bin/env python3
"""Wrapper tests for the 0.2.9 ops surface (mocked subprocess — no network).

Pins the Python shim's contract for schema/history/stats/doctor/clear_cache/
clear_history: exact CLI argv, JSON parsing, and honest RuntimeError
propagation (never fabricated data). The Rust side is unit-tested in
src/schema.rs and src/history.rs.
"""

import json
import unittest
from unittest import mock

import neelsearch


class OpsWrapperTests(unittest.TestCase):
    def _engine(self):
        return neelsearch.NeelSearchEngine(binary="/fake/neel-search")

    def _mock_run(self, run, payload=None, returncode=0, stderr=""):
        run.return_value = mock.Mock(
            returncode=returncode,
            stdout=json.dumps(payload) if payload is not None else "",
            stderr=stderr,
        )

    # ---- schema ----

    def test_schema_all_builds_command_and_parses_dict(self):
        eng = self._engine()
        payload = {"search-response": {"type": "object"}, "page": {"type": "object"}}
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            self._mock_run(run, payload)
            out = eng.schema()
        args = run.call_args[0][0]
        self.assertEqual(args, ["/fake/neel-search", "schema"])
        self.assertEqual(out, payload)

    def test_schema_named_passes_name_and_parses_one(self):
        eng = self._engine()
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            self._mock_run(run, {"type": "object", "title": "t"})
            out = eng.schema("search-response")
        args = run.call_args[0][0]
        self.assertEqual(args, ["/fake/neel-search", "schema", "search-response"])
        self.assertEqual(out["title"], "t")

    def test_schema_unknown_name_raises_honest_error(self):
        eng = self._engine()
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            self._mock_run(
                run, returncode=2, stderr="unknown schema 'nope' — available: page, stats"
            )
            with self.assertRaises(RuntimeError) as ctx:
                eng.schema("nope")
        self.assertIn("available:", str(ctx.exception))

    # ---- history ----

    def test_history_builds_command_with_limit(self):
        eng = self._engine()
        recs = [{"kind": "search", "query": "q1", "count": 3}]
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            self._mock_run(run, recs)
            out = eng.history(limit=7)
        args = run.call_args[0][0]
        self.assertEqual(args, ["/fake/neel-search", "history", "--limit", "7"])
        self.assertEqual(out, recs)
        self.assertEqual(out[0]["query"], "q1")

    def test_history_grep_adds_pattern(self):
        eng = self._engine()
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            self._mock_run(run, [])
            eng.history(grep="rust")
        args = run.call_args[0][0]
        self.assertIn("--grep", args)
        self.assertEqual(args[args.index("--grep") + 1], "rust")

    def test_history_limit_clamped_to_at_least_one(self):
        eng = self._engine()
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            self._mock_run(run, [])
            eng.history(limit=0)
        args = run.call_args[0][0]
        self.assertEqual(args[args.index("--limit") + 1], "1")

    # ---- stats ----

    def test_stats_parses_counter_dict(self):
        eng = self._engine()
        payload = {
            "version": "0.2.9",
            "requests": 10,
            "cache_hits": 2,
            "disk_hits": 1,
            "flight_coalesced": 3,
            "providers": {"bing-rss": {"calls": 4}},
            "breakers": {"bing-rss": {"state": "closed"}},
        }
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            self._mock_run(run, payload)
            out = eng.stats()
        self.assertEqual(run.call_args[0][0], ["/fake/neel-search", "stats"])
        self.assertEqual(out["version"], "0.2.9")
        self.assertEqual(out["breakers"]["bing-rss"]["state"], "closed")

    # ---- doctor ----

    def test_doctor_returns_text_report(self):
        eng = self._engine()
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            run.return_value = mock.Mock(returncode=0, stdout="doctor done\n", stderr="")
            out = eng.doctor()
        self.assertEqual(run.call_args[0][0], ["/fake/neel-search", "doctor"])
        self.assertIn("doctor done", out)

    def test_doctor_live_adds_flag(self):
        eng = self._engine()
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            run.return_value = mock.Mock(returncode=0, stdout="ok\n", stderr="")
            eng.doctor(live=True)
        self.assertEqual(run.call_args[0][0], ["/fake/neel-search", "doctor", "--live"])

    def test_doctor_failure_raises(self):
        eng = self._engine()
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            self._mock_run(run, returncode=1, stderr="disk on fire")
            with self.assertRaises(RuntimeError) as ctx:
                eng.doctor()
        self.assertIn("disk on fire", str(ctx.exception))

    # ---- clear_cache / clear_history ----

    def test_clear_cache_reports_success(self):
        eng = self._engine()
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            run.return_value = mock.Mock(
                returncode=0, stdout="disk cache cleared (/tmp/x.jsonl)\n", stderr=""
            )
            out = eng.clear_cache()
        self.assertEqual(run.call_args[0][0], ["/fake/neel-search", "clear-cache"])
        self.assertTrue(out["cleared"])
        self.assertIn("cleared", out["message"])

    def test_clear_history_uses_history_clear_flag(self):
        eng = self._engine()
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            run.return_value = mock.Mock(returncode=0, stdout="history cleared\n", stderr="")
            out = eng.clear_history()
        self.assertEqual(run.call_args[0][0], ["/fake/neel-search", "history", "--clear"])
        self.assertTrue(out["cleared"])

    def test_clear_cache_failure_raises(self):
        eng = self._engine()
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            self._mock_run(run, returncode=1, stderr="permission denied")
            with self.assertRaises(RuntimeError):
                eng.clear_cache()

    # ---- R1 contract ----

    def test_import_contract(self):
        from neelsearch import NeelSearchEngine  # noqa: F401

        self.assertTrue(callable(NeelSearchEngine.schema))
        self.assertTrue(callable(NeelSearchEngine.history))
        self.assertTrue(callable(NeelSearchEngine.stats))
        self.assertTrue(callable(NeelSearchEngine.doctor))
        self.assertTrue(callable(NeelSearchEngine.clear_cache))
        self.assertTrue(callable(NeelSearchEngine.clear_history))


if __name__ == "__main__":
    unittest.main()