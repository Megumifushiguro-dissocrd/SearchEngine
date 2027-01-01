#!/usr/bin/env python3
"""Tests for the 0.3.3 ops surface: neel-continue (REPL client of a running
engine), engine close() (idempotent shutdown), and their pure helpers.

All HTTP is mocked — no network, no server needed. The Rust side
(/shutdown, /shards, NetLogs, persistent shard ids) is unit-tested in
src/netlogs.rs, src/shardid.rs and tests/http_api.rs.
"""

import io
import json
import os
import unittest
from contextlib import redirect_stdout, redirect_stderr
from unittest import mock

import neelsearch


class UrlResolutionTests(unittest.TestCase):
    def setUp(self):
        self._saved = os.environ.get("NEEL_SEARCH_URL")

    def tearDown(self):
        if self._saved is None:
            os.environ.pop("NEEL_SEARCH_URL", None)
        else:
            os.environ["NEEL_SEARCH_URL"] = self._saved

    def test_default_when_no_env_no_flag(self):
        os.environ.pop("NEEL_SEARCH_URL", None)
        url, rest = neelsearch._resolve_url([])
        self.assertEqual(url, "http://127.0.0.1:8080")
        self.assertEqual(rest, [])

    def test_env_wins_over_default(self):
        os.environ["NEEL_SEARCH_URL"] = "http://10.0.0.5:9090/"
        url, _ = neelsearch._resolve_url([])
        self.assertEqual(url, "http://10.0.0.5:9090", "trailing slash trimmed")

    def test_flag_wins_over_env(self):
        os.environ["NEEL_SEARCH_URL"] = "http://env.example"
        url, rest = neelsearch._resolve_url(["--url", "http://flag.example/", "extra"])
        self.assertEqual(url, "http://flag.example")
        self.assertEqual(rest, ["extra"], "flag consumed from argv")

    def test_dangling_flag_is_ignored(self):
        os.environ.pop("NEEL_SEARCH_URL", None)
        url, rest = neelsearch._resolve_url(["--url"])
        self.assertEqual(url, "http://127.0.0.1:8080")
        self.assertEqual(rest, ["--url"])


class FormatResultTests(unittest.TestCase):
    def test_working_result_block(self):
        data = {
            "rule_code": 1299,
            "count": 2,
            "providers": {"bing-rss": {"status": "ok"}, "wikipedia": {"status": "empty"}},
            "results": [
                {"title": "Rust", "url": "https://rust-lang.org"},
                {"title": "Docs", "url": "https://doc.rust-lang.org"},
            ],
        }
        out = neelsearch._format_result(data)
        self.assertIn("rule_code 1299 (working)", out)
        self.assertIn("2 results", out)
        self.assertIn("bing-rss=ok", out)
        self.assertIn("[1] Rust", out)
        self.assertIn("https://rust-lang.org", out)

    def test_failure_result_block_is_honest(self):
        data = {"rule_code": 5020, "count": 0, "providers": {}, "results": []}
        out = neelsearch._format_result(data)
        self.assertIn("NOT working", out)
        self.assertIn("0 results", out)


class ContinueCliTests(unittest.TestCase):
    def setUp(self):
        self._saved = os.environ.get("NEEL_SEARCH_URL")
        os.environ.pop("NEEL_SEARCH_URL", None)

    def tearDown(self):
        if self._saved is None:
            os.environ.pop("NEEL_SEARCH_URL", None)
        else:
            os.environ["NEEL_SEARCH_URL"] = self._saved

    def _mock_urlopen(self, responses):
        """responses: list of (json_dict) returned in order, or Exception."""
        def side_effect(req, *a, **k):
            item = responses.pop(0)
            if isinstance(item, Exception):
                raise item
            body = json.dumps(item).encode()

            class R:
                def __enter__(self):
                    return self

                def __exit__(self, *a):
                    return False

                def read(self):
                    return body

            return R()

        return mock.patch.object(neelsearch.urllib.request, "urlopen", side_effect=side_effect)

    def test_health_failure_exits_1_with_hint(self):
        with self._mock_urlopen([ConnectionRefusedError("refused")]):
            out, err = io.StringIO(), io.StringIO()
            with redirect_stdout(out), redirect_stderr(err):
                rc = neelsearch.continue_cli([])
        self.assertEqual(rc, 1)
        self.assertIn("not reachable", err.getvalue())
        self.assertIn("neel-search", err.getvalue(), "must tell the user how to fix it")

    def test_repl_multiple_requests_then_clean_exit(self):
        health = {"status": "ok", "version": "0.3.3", "rule_code": 1299}
        search = {
            "rule_code": 1299,
            "count": 1,
            "providers": {"bing-rss": {"status": "ok"}},
            "results": [{"title": "Rust", "url": "https://rust-lang.org"}],
        }
        search2 = dict(search, count=1)
        with self._mock_urlopen([health, search, search2]):
            out = io.StringIO()
            with redirect_stdout(out), mock.patch(
                "builtins.input", side_effect=["what is rust", "and python?", "exit"]
            ):
                rc = neelsearch.continue_cli([])
        text = out.getvalue()
        self.assertEqual(rc, 0)
        self.assertIn("NEEL SEARCH ENGINE v", text)
        self.assertEqual(text.count("Result: rule_code 1299"), 2, "two searches answered")
        self.assertIn("clean exit", text)

    def test_eof_exits_cleanly(self):
        health = {"status": "ok", "version": "0.3.3", "rule_code": 1299}
        with self._mock_urlopen([health]):
            out = io.StringIO()
            with redirect_stdout(out), mock.patch("builtins.input", side_effect=EOFError):
                rc = neelsearch.continue_cli([])
        self.assertEqual(rc, 0)
        self.assertIn("clean exit", out.getvalue())


class CloseTests(unittest.TestCase):
    def setUp(self):
        self._saved = os.environ.get("NEEL_SEARCH_URL")
        os.environ.pop("NEEL_SEARCH_URL", None)

    def tearDown(self):
        if self._saved is None:
            os.environ.pop("NEEL_SEARCH_URL", None)
        else:
            os.environ["NEEL_SEARCH_URL"] = self._saved

    def test_close_reports_gateway_status(self):
        eng = neelsearch.NeelSearchEngine(binary="/fake/neel-search")
        body = json.dumps({"rule_code": 1299, "status": "shutting_down"}).encode()

        class R:
            def __enter__(self):
                return self

            def __exit__(self, *a):
                return False

            def read(self):
                return body

        with mock.patch.object(neelsearch.urllib.request, "urlopen", return_value=R()) as u:
            out = eng.close()
        self.assertTrue(out["closed"])
        self.assertEqual(out["gateway"], "shutting_down")
        self.assertIn("/shutdown", u.call_args[0][0].full_url)

    def test_close_is_idempotent_and_honest_when_nothing_runs(self):
        eng = neelsearch.NeelSearchEngine(binary="/fake/neel-search")
        with mock.patch.object(
            neelsearch.urllib.request,
            "urlopen",
            side_effect=ConnectionRefusedError("refused"),
        ):
            out = eng.close()  # first
            out2 = eng.close()  # repeated — must stay safe
        self.assertTrue(out["closed"])
        self.assertTrue(out2["closed"])
        self.assertEqual(out2["gateway"], "not_running")
        self.assertIn("repeated shutdown is safe", out2.get("note", ""))


class ImportContractTests(unittest.TestCase):
    def test_r1_contract(self):
        from neelsearch import NeelSearchEngine, continue_cli  # noqa: F401

        self.assertTrue(callable(NeelSearchEngine.close))
        self.assertTrue(callable(continue_cli))


if __name__ == "__main__":
    unittest.main()