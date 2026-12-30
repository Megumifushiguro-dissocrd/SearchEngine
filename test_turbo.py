#!/usr/bin/env python3
"""Wrapper tests for NeelSearchEngine.turbo (mocked subprocess — no network).

The heavy lifting (thread pool, aggregation, ranking) is unit-tested in Rust
(src/turbo.rs); these tests pin the Python shim's contract: exact CLI argv,
JSON parsing, and honest RuntimeError propagation.
"""

import json
import unittest
from unittest import mock

import neelsearch


class TurboWrapperTests(unittest.TestCase):
    def test_turbo_builds_command_and_parses_json(self):
        eng = neelsearch.NeelSearchEngine(binary="/fake/neel-search")
        payload = {
            "schema": "neel-turbo/v1",
            "queries_run": 2,
            "ranked_top": [{"url": "https://x.example/1", "hits": 2}],
        }
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            run.return_value = mock.Mock(
                returncode=0, stdout=json.dumps(payload), stderr=""
            )
            out = eng.turbo(["alpha", "beta"], threads=3, limit=5, top=10)
        args = run.call_args[0][0]
        self.assertEqual(args[:2], ["/fake/neel-search", "turbo"])
        self.assertEqual(args[args.index("--threads") + 1], "3")
        self.assertEqual(args[args.index("--limit") + 1], "5")
        self.assertEqual(args[args.index("--top") + 1], "10")
        self.assertEqual(args[-2:], ["alpha", "beta"])
        self.assertEqual(out["ranked_top"][0]["hits"], 2)

    def test_turbo_raises_honest_runtime_error(self):
        eng = neelsearch.NeelSearchEngine(binary="/fake/neel-search")
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            run.return_value = mock.Mock(
                returncode=1, stdout="", stderr="error: no non-empty queries given"
            )
            with self.assertRaises(RuntimeError) as ctx:
                eng.turbo(["   "])
        self.assertIn("no non-empty queries", str(ctx.exception))

    def test_turbo_coerces_single_string_to_one_query(self):
        eng = neelsearch.NeelSearchEngine(binary="/fake/neel-search")
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            run.return_value = mock.Mock(
                returncode=0, stdout=json.dumps({"queries_run": 1}), stderr=""
            )
            out = eng.turbo("one single query")
        args = run.call_args[0][0]
        self.assertEqual(args[-1], "one single query")  # NOT one arg per letter
        self.assertEqual(out["queries_run"], 1)

    def test_turbo_rejects_empty_list_without_calling_binary(self):
        eng = neelsearch.NeelSearchEngine(binary="/fake/neel-search")
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            with self.assertRaises(ValueError):
                eng.turbo([])
            run.assert_not_called()


if __name__ == "__main__":
    unittest.main()