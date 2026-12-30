#!/usr/bin/env python3
"""Wrapper tests for NeelSearchEngine.research (mocked subprocess — no network).

The pipeline itself (search + parallel page fetch + digest assembly) is
unit-tested in Rust (src/research.rs); these tests pin the Python shim's
contract: exact CLI argv, JSON/Markdown handling, honest RuntimeError.
"""

import json
import unittest
from unittest import mock

import neelsearch


class ResearchWrapperTests(unittest.TestCase):
    def test_research_json_builds_command_and_parses(self):
        eng = neelsearch.NeelSearchEngine(binary="/fake/neel-search")
        payload = {
            "schema": "neel-research/v1",
            "topic": "rust",
            "count": 1,
            "sources": [{"n": 1, "title": "T", "url": "https://x/1",
                         "page": {"ok": True, "excerpt": "e"}}],
            "stats": {"pages_ok": 1, "pages_failed": 0},
        }
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            run.return_value = mock.Mock(
                returncode=0, stdout=json.dumps(payload), stderr=""
            )
            out = eng.research("rust", pages=2, chars=1500)
        args = run.call_args[0][0]
        self.assertEqual(args[:2], ["/fake/neel-search", "research"])
        self.assertEqual(args[2], "rust")
        self.assertEqual(args[args.index("--pages") + 1], "2")
        self.assertEqual(args[args.index("--chars") + 1], "1500")
        self.assertEqual(args[args.index("--format") + 1], "json")
        self.assertEqual(out["schema"], "neel-research/v1")
        self.assertTrue(out["sources"][0]["page"]["ok"])

    def test_research_markdown_returns_raw_text_envelope(self):
        eng = neelsearch.NeelSearchEngine(binary="/fake/neel-search")
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            run.return_value = mock.Mock(
                returncode=0, stdout="# Research digest: rust\n\n## [1] T\n", stderr=""
            )
            out = eng.research("rust", fmt="md")
        self.assertEqual(out["topic"], "rust")
        self.assertIn("# Research digest: rust", out["markdown"])
        args = run.call_args[0][0]
        self.assertEqual(args[args.index("--format") + 1], "md")

    def test_research_raises_honest_runtime_error(self):
        eng = neelsearch.NeelSearchEngine(binary="/fake/neel-search")
        with mock.patch.object(neelsearch.subprocess, "run") as run:
            run.return_value = mock.Mock(
                returncode=1, stdout="", stderr="error: empty topic"
            )
            with self.assertRaises(RuntimeError) as ctx:
                eng.research("   ")
        self.assertIn("empty topic", str(ctx.exception))


if __name__ == "__main__":
    unittest.main()