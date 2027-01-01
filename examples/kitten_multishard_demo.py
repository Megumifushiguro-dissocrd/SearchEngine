#!/usr/bin/env python3
"""NeelSearchEngine + MultiShard + KittenBridge — "the assistant pipeline".

The story this demo tells:

    MultiShard splits a research task that is too big for one shard
    (more tasks handled, slightly more resources — by design)
        -> each shard runs NeelSearchEngine (real providers, honest status)
        -> merged + deduped results become the citation pool
        -> KittenBridge hands them to the LLM ... and in this demo the LLM
           role is played by ME (the NeelSearchEngine assistant): a local
           mock that speaks like the assistant and answers ONLY from the
           numbered results, citing [n].

    The wiring is the real thing: point OPENAI_API_KEY/OPENAI_BASE_URL at
    a real LLM (or llm="device" for on-device Ollama) and NOT ONE LINE of
    this script changes — the mock only proves the grounding.

Run (engine server must be up — shards query it):

    ./target/release/neel-search &          # terminal 1 (if not running)
    python3 examples/kitten_multishard_demo.py           # terminal 2

Logs are the lesson: read along — every section prints what it does, the
[Neel] Shard ID lines, and the rule codes (1299 = working, rulecode.md).
Colors: BLUE fine / YELLOW device / RED error (Termux shows them; set
NO_COLOR=1 for plain text).
"""

from __future__ import annotations

import json
import os
import pathlib
import re
import sys
import threading
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# Make the repo root importable no matter where we're run from.
ROOT = pathlib.Path(__file__).resolve().parent.parent
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))


def banner(title: str) -> None:
    print(f"\n{'=' * 70}\n  {title}\n{'=' * 70}", flush=True)


# --------------------------------------------------------------------------
# The "me" LLM: a local stand-in for the assistant behind KittenBridge.
# It parses the numbered results the bridge put in the prompt and answers
# in the assistant's voice, citing [n] — grounded ONLY in real engine
# results (rule R8). A real LLM (Ollama / OpenAI / Gemini — all speak this
# OpenAI-compatible protocol) drops in without changing any wiring.
# --------------------------------------------------------------------------
RESULT_LINE = re.compile(r"^\[(\d+)\] (.+?) — (.+?) \((.+?)\)\s*$")


class MeLLM(BaseHTTPRequestHandler):
    def log_message(self, *args):  # keep the console clean
        pass

    def do_POST(self):
        n = int(self.headers.get("Content-Length", 0))
        body = json.loads(self.rfile.read(n) or b"{}")
        messages = body.get("messages") or [{}]
        prompt = messages[-1].get("content", "")
        question = ""
        results = []
        for line in prompt.splitlines():
            if line.startswith("QUESTION: "):
                question = line[len("QUESTION: "):]
            m = RESULT_LINE.match(line.strip())
            if m:
                results.append(
                    {"n": int(m.group(1)), "title": m.group(2),
                     "url": m.group(3), "engine": m.group(4)}
                )
        # Answer in the assistant's voice, ONLY from the numbered results.
        top = results[:3]
        if top:
            cites = ", ".join(f"[{r['n']}]" for r in top)
            what = "; ".join(f"“{r['title'][:44]}”" for r in top)
            answer = (
                f"I'm the NeelSearchEngine assistant (demo stand-in — the real "
                f"wiring is identical). On “{question[:60]}” the shards brought "
                f"me {len(results)} real results. The strongest sources say: {what} "
                f"— see {cites}. Every claim above traces to a numbered result; "
                f"I add nothing outside them."
            )
        else:
            answer = (
                "I'm the NeelSearchEngine assistant (demo stand-in). The shard "
                "results in my prompt contained no numbered sources I could "
                "cite, so per the honesty rules I say so plainly instead of "
                "inventing an answer."
            )
        resp = json.dumps(
            {"model": body.get("model", "me-assistant-demo"),
             "choices": [{"message": {"content": answer}}]}
        ).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(resp)))
        self.end_headers()
        self.wfile.write(resp)


def engine_server_up() -> bool:
    try:
        with urllib.request.urlopen("http://127.0.0.1:8080/health", timeout=3) as r:
            json.load(r)
        return True
    except Exception:
        return False


def main() -> int:
    # ---- 0) setup: mock "me" LLM + FAKE key -------------------------------
    banner("0) Setup — the assistant ('me') as a local mock LLM + FAKE key")
    srv = ThreadingHTTPServer(("127.0.0.1", 0), MeLLM)
    port = srv.server_address[1]
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    os.environ["OPENAI_API_KEY"] = "FAKE-DEMO-KEY-do-not-use"        # fake!
    os.environ["OPENAI_BASE_URL"] = f"http://127.0.0.1:{port}/v1"    # mock!
    print(f"'me' LLM listening on 127.0.0.1:{port}/v1/chat/completions")
    print("KittenBridge will call THIS — it cannot tell the difference from a")
    print("real OpenAI/Gemini endpoint. Swap in a real key + base URL and the")
    print("SAME code talks to a real LLM. NO real key, NO real API calls here.")

    if not engine_server_up():
        print("\nSKIP: engine server not reachable on :8080.")
        print("Start it with `./target/release/neel-search &` and rerun.")
        srv.shutdown()
        return 1

    # ---- 1) MultiShard: plan the split (searches NOTHING yet) -------------
    banner("1) MultiShard — plan(): splitting a too-big task across shards")
    from MultiShard import MultiShard, shard_counts_of

    mgr = MultiShard(str(ROOT / "afk_config.json"))  # spawns native runner once
    queries = [
        "who is Neel Madanlal",
        "NeelSearchEngine scraper search engine",
        "rust programming language basics",
    ]
    plan = mgr.plan(queries)
    print("rule_code:", plan.get("rule_code"), "(1299 = working)")
    print("shard_pool:", plan["shard_pool"],
          "| capacity/shard:", plan["capacity_per_shard"],
          "| wave_limit:", plan["wave_limit"])
    for w in plan["waves"]:
        pairs = [(a["query"], "->", a["shard"]) for a in w["assignments"]]
        print(f"  wave {w['wave']}: {pairs}")
    print("purpose (from the plan note):")
    print("  " + plan["note"])

    # ---- 2) MultiShard: run the divided batch (real searches) -------------
    banner("2) MultiShard — search_many(merge=True): shards do the work")
    t0 = time.time()
    out = mgr.search_many(queries, limit=3, merge=True)
    print(f"batch done in {time.time() - t0:.2f}s")
    print("rule_code:", out.get("rule_code"),
          "| search_count:", out["search_count"],
          "| unique results after dedupe:", out["count"],
          "| errors:", len(out["errors"]))
    print("shard_counts_of(out):", shard_counts_of(out))
    print("[Neel] Shard ID lines (BLUE = fine, from shard_report()):")
    for line in mgr.shard_report(out):
        print("  " + line)
    print("sample of what the shards found:")
    for r in out["results"][:4]:
        print(f"  - {(r.get('title') or '')[:48]} | shard {r.get('shard')}"
              f" | {r.get('engine')}")
    mgr.close()

    # ---- 3) KittenBridge: 'me' answers from the shard results -------------
    banner("3) KittenBridge — the assistant ('me') answers, grounded in shards")
    from KittenBridge import KittenBridge
    from neelsearch import NeelSearchEngine

    engine = NeelSearchEngine()
    bridge = KittenBridge(engine=engine, llm="api")  # 'api' -> our mock "me"
    question = (
        "who is Neel Madanlal, and what do the shard results say about "
        "NeelSearchEngine?"
    )
    print("question:", question)
    print("(limit=6 -> the top 6 merged shard results go into the prompt)")
    r = bridge.ask(question, limit=6)
    print("rule_code:", r.get("rule_code"),
          "(1299 = working | 5002 would mean the LLM failed)")
    print("llm mode:", r["llm"], "| ok:", r["ok"], "| model:", r["llm_model"])
    print("answer (the assistant, citing only numbered results):")
    print("  " + (r["answer"] or "(none — honest null)"))
    print("citations (the REAL merged shard results the answer is grounded in):")
    for c in r["citations"]:
        print(f"  [{c['n']}] {(c['title'] or '')[:48]} — {(c['url'] or '')[:52]}"
              f" ({c['engine']})")

    # ---- 4) wrap-up --------------------------------------------------------
    banner("4) Wrap-up — what just ran, and how to make it real")
    print("MultiShard  : split the task across shards (alpha/beta), merged +")
    print("              deduped — [Neel] Shard ID lines showed the divide.")
    print("NeelSearch  : every shard result came from the real providers,")
    print("              with honest per-provider status (never fabricated).")
    print("KittenBridge: 'me' answered ONLY from the numbered results [n].")
    print("Rule codes  : 1299 everywhere it worked — see rulecode.md.")
    print()
    print("To make the LLM real (no code changes, just env):")
    print("    export OPENAI_API_KEY=<real key>          # or GEMINI_API_KEY")
    print("    unset OPENAI_BASE_URL                     # real OpenAI endpoint")
    print("    python3 examples/kitten_multishard_demo.py")
    print("Or on-device: KittenBridge(engine=..., llm='device') with Ollama.")

    srv.shutdown()
    banner("Demo complete — real searches, real shards, grounded answer.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())