#!/usr/bin/env python3
"""Tests for KittenBridge (fake engine + mocked LLM + real local HTTP server).

No network and no real LLM: the engine is faked, the OpenAI-compatible call
is mocked, and the bridge HTTP API is exercised against a local ephemeral
port. Honesty contract is pinned: real results in, citations out, honest
errors when the engine or LLM fails — never fabricated answers.
"""

import json
import os
import threading
import unittest
import urllib.request
from unittest import mock

import KittenBridge as kb


class FakeEngine:
    """Mimics neelsearch.NeelSearchEngine (search/page only)."""

    def __init__(self, fail: bool = False):
        self.fail = fail

    def search(self, query, deep=0):
        if self.fail:
            raise RuntimeError("engine exploded")
        return {
            "query": query,
            "count": 2,
            "results": [
                {"title": "T1", "url": "https://e1/x", "snippet": "S1",
                 "engine": "duckduckgo-lite"},
                {"title": "T2", "url": "https://e2/y", "snippet": "S2",
                 "engine": "wikipedia"},
            ],
            "providers": {"duckduckgo-lite": {"status": "ok", "count": 2}},
            "answer": None,
            "instant": None,
        }

    def page(self, url):
        return {"url": url, "title": "P", "text": "body", "truncated": False}


class AskTests(unittest.TestCase):
    def test_ask_none_returns_citations_from_real_results(self):
        bridge = kb.KittenBridge(engine=FakeEngine(), llm="none")
        r = bridge.ask("who is neel madanlal")
        self.assertTrue(r["ok"])
        self.assertIsNone(r["answer"])
        self.assertEqual(r["llm"], "none")
        self.assertEqual(len(r["citations"]), 2)
        self.assertEqual(r["citations"][0]["url"], "https://e1/x")
        self.assertEqual(r["search"]["count"], 2)

    def test_ask_device_sends_only_real_results_and_answers(self):
        bridge = kb.KittenBridge(engine=FakeEngine(), llm="device")
        with mock.patch.object(
            bridge, "_call_llm", return_value=("ANSWER TEXT", "mock-model")
        ) as m:
            r = bridge.ask("q")
        self.assertEqual(r["answer"], "ANSWER TEXT")
        self.assertEqual(r["llm_model"], "mock-model")
        mode, messages = m.call_args[0]
        self.assertEqual(mode, "device")
        prompt = messages[1]["content"]
        self.assertIn("https://e1/x", prompt)
        self.assertIn("ONLY from", prompt)
        self.assertIn("cite", messages[0]["content"].lower())

    def test_llm_failure_is_honest_not_fabricated(self):
        bridge = kb.KittenBridge(engine=FakeEngine(), llm="device")
        with mock.patch.object(
            bridge, "_call_llm",
            side_effect=RuntimeError("connection refused (device LLM down)"),
        ):
            r = bridge.ask("q")
        self.assertFalse(r["ok"])
        self.assertIsNone(r["answer"])
        self.assertIn("connection refused", r["error"])
        self.assertEqual(len(r["citations"]), 2)  # real results still there

    def test_api_without_key_is_honest(self):
        bridge = kb.KittenBridge(engine=FakeEngine(), llm="api")
        env = {k: v for k, v in os.environ.items() if k != "OPENAI_API_KEY"}
        with mock.patch.dict(os.environ, env, clear=True):
            r = bridge.ask("q")
        self.assertFalse(r["ok"])
        self.assertIn("OPENAI_API_KEY", r["error"])
        self.assertIsNone(r["answer"])

    def test_limit_and_deep_are_clamped(self):
        bridge = kb.KittenBridge(engine=FakeEngine(), llm="none")
        r = bridge.ask("q", limit=1, deep=99)
        self.assertEqual(len(r["citations"]), 1)
        r0 = bridge.ask("q", limit=0)
        self.assertEqual(len(r0["citations"]), 2)  # 0 = no prompt truncation

    def test_engine_failure_propagates_from_ask(self):
        bridge = kb.KittenBridge(engine=FakeEngine(fail=True), llm="none")
        with self.assertRaises(RuntimeError):
            bridge.ask("q")


class HandleRequestTests(unittest.TestCase):
    def test_validation_is_honest(self):
        bridge = kb.KittenBridge(engine=FakeEngine(), llm="none")
        self.assertFalse(bridge.handle_request({})["ok"])
        self.assertFalse(bridge.handle_request({"query": "   "})["ok"])
        self.assertFalse(bridge.handle_request("not-a-dict")["ok"])
        bad = bridge.handle_request({"query": "q", "llm": "quantum"})
        self.assertFalse(bad["ok"])
        self.assertIn("none|device|api", bad["error"])
        good = bridge.handle_request({"query": "q", "llm": "none"})
        self.assertTrue(good["ok"])

    def test_engine_failure_becomes_error_field(self):
        bridge = kb.KittenBridge(engine=FakeEngine(fail=True), llm="none")
        r = bridge.handle_request({"query": "q"})
        self.assertFalse(r["ok"])
        self.assertIn("engine exploded", r["error"])


class ServerTests(unittest.TestCase):
    def test_bridge_health_and_requests_over_http(self):
        bridge = kb.KittenBridge(engine=FakeEngine(), llm="none")
        httpd = kb.make_server(0, bridge)
        port = httpd.server_address[1]
        t = threading.Thread(target=httpd.serve_forever, daemon=True)
        t.start()
        try:
            req = urllib.request.Request(
                f"http://127.0.0.1:{port}/bridge",
                data=json.dumps({"query": "who is neel madanlal"}).encode(),
                headers={"Content-Type": "application/json"},
            )
            with urllib.request.urlopen(req, timeout=10) as resp:
                out = json.load(resp)
            self.assertTrue(out["ok"])
            self.assertEqual(out["llm"], "none")
            self.assertEqual(len(out["citations"]), 2)

            with urllib.request.urlopen(
                f"http://127.0.0.1:{port}/health", timeout=10
            ) as resp:
                self.assertEqual(json.load(resp)["status"], "ok")

            bad = urllib.request.Request(
                f"http://127.0.0.1:{port}/bridge",
                data=b"{}",
                headers={"Content-Type": "application/json"},
            )
            with urllib.request.urlopen(bad, timeout=10) as resp:
                self.assertFalse(json.load(resp)["ok"])
        finally:
            httpd.shutdown()
            httpd.server_close()


if __name__ == "__main__":
    unittest.main()