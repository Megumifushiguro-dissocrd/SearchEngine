#!/usr/bin/env python3
"""NeelSearchEngine full-stack demo — ALL THREE pieces in one run.

    1. NeelSearchEngine — live search + page fetch (real providers)
    2. MultiShard       — Discord-style divide: plan() preview + real batch
    3. KittenBridge     — LLM-grounded answers, shown end-to-end with a
                          LOCAL MOCK LLM + FAKE API KEY (on purpose: no real
                          key, no real calls, no cost — the mock just proves
                          the wiring). For real use: point OPENAI_BASE_URL at
                          OpenAI/Gemini with a real key, or llm="device" for
                          on-device Ollama.

Run (engine server must be up for the MultiShard section — shards query it):

    ./target/release/neel-search &          # terminal 1 (if not already running)
    python3 examples/full_demo.py           # terminal 2 (repo root)

Every section prints what it does — read along, that's the lesson.
"""

from __future__ import annotations

import json
import os
import pathlib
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
    print(f"\n{'=' * 66}\n  {title}\n{'=' * 66}", flush=True)


# --------------------------------------------------------------------------
# 0) The mock LLM: a tiny local stand-in for a REAL LLM (Ollama / OpenAI /
#    Gemini all speak this same OpenAI-compatible protocol). It does not
#    "think" — it counts the numbered search results the bridge put in the
#    prompt and answers with that count. That proves the grounding: the LLM
#    only ever sees REAL engine results.
# --------------------------------------------------------------------------
class MockLLM(BaseHTTPRequestHandler):
    def log_message(self, *args):  # keep the console clean
        pass

    def do_POST(self):
        n = int(self.headers.get("Content-Length", 0))
        body = json.loads(self.rfile.read(n) or b"{}")
        messages = body.get("messages") or [{}]
        prompt = messages[-1].get("content", "")
        n_results = sum(
            1 for line in prompt.splitlines()
            if line.startswith("[") and "] " in line
        )
        answer = (
            f"[MOCK LLM — demo only, fake key] I received {n_results} numbered "
            "search results and I answer ONLY from them, citing [n]. A real "
            "LLM (Ollama on-device, or OpenAI/Gemini via API) would replace "
            "me without changing a single line of your code."
        )
        resp = json.dumps(
            {"model": body.get("model", "demo-mock-model"),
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
    # ---- 0) mock LLM + FAKE key (the "use fake api key" part) -------------
    banner("0) Setup — mock LLM server + FAKE API key (demo only)")
    srv = ThreadingHTTPServer(("127.0.0.1", 0), MockLLM)
    port = srv.server_address[1]
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    os.environ["OPENAI_API_KEY"] = "FAKE-DEMO-KEY-do-not-use"       # ← fake!
    os.environ["OPENAI_BASE_URL"] = f"http://127.0.0.1:{port}/v1"   # ← mock!
    print(f"mock LLM listening on 127.0.0.1:{port}/v1/chat/completions")
    print(f"OPENAI_API_KEY  = {os.environ['OPENAI_API_KEY']}")
    print(f"OPENAI_BASE_URL = {os.environ['OPENAI_BASE_URL']}")
    print("NO real key, NO real API calls, NO cost — the mock proves wiring.")

    # ---- 1) NeelSearchEngine: the core wrapper ----------------------------
    banner("1) NeelSearchEngine — live search + page fetch (real providers)")
    from neelsearch import NeelSearchEngine  # ← the compulsory import (R1)

    engine = NeelSearchEngine()
    t0 = time.time()
    data = engine.search("rust programming language")
    print(f"search() in {time.time() - t0:.2f}s | count: {data['count']}")
    print("rule_code:", data.get("rule_code"), "(1299 = working — see rulecode.md)")
    print("providers:", {k: v["status"] for k, v in data["providers"].items()})
    for r in data["results"][:3]:
        print(f"  - {r['title'][:52]} | {r['url'][:52]} | {r['engine']}")
    page = engine.page("https://example.com")
    print(f"page(): '{page['title']}' | text[:60]: {page['text'][:60]!r}")

    # ---- 2) MultiShard: Discord-style divide ------------------------------
    banner("2) MultiShard — plan() preview + real divided batch")
    from MultiShard import MultiShard, shard_counts_of

    if not engine_server_up():
        print("SKIP: engine server not reachable on :8080.")
        print("Start it with `./target/release/neel-search &` and rerun.")
    else:
        cfg = ROOT / "afk_config.json"
        queries = [
            "rust release", "python release", "go release",
            "zig release", "web assembly", "docker compose",
        ]
        mgr = MultiShard(str(cfg))          # spawns the native runner once
        plan = mgr.plan(queries)            # preview — searches NOTHING yet
        print("plan() preview:")
        print("  shard_pool:", plan["shard_pool"],
              "| capacity:", plan["capacity_per_shard"],
              "| wave_limit:", plan["wave_limit"])
        for w in plan["waves"]:
            pairs = [(a["query"], "->", a["shard"]) for a in w["assignments"]]
            print(f"  wave {w['wave']}: {pairs}")
        out = mgr.search_many(queries, limit=2, merge=True)   # merge=True!
        print("after running the batch:")
        print("  search_count:", out["search_count"],
              "| shard_counts:", out["shard_counts"],
              "| shards_used:", out["shards_used"],
              "| errors:", len(out["errors"]))
        print("  shard_counts_of(out):", shard_counts_of(out),
              "  (safe on ANY output shape)")
        print(f"  unique results after dedupe: {out['count']}")
        for r in out["results"][:4]:
            print(f"   - {(r.get('title') or '')[:46]} | shard {r.get('shard')}"
                  f" | {r.get('engine')}")
        mgr.close()

    # ---- 3) KittenBridge: LLM grounded in REAL results ---------------------
    banner("3) KittenBridge — LLM answers grounded in live search (mock LLM)")
    from KittenBridge import KittenBridge

    bridge = KittenBridge(engine=engine, llm="api")   # 'api' mode + our env
    question = "what is the rust programming language used for"
    r = bridge.ask(question, limit=3)
    print("question :", r["question"])
    print("llm mode :", r["llm"], "| ok:", r["ok"], "| model:", r["llm_model"])
    print("answer   :", r["answer"])
    print("citations (the REAL engine results the LLM was grounded in):")
    for c in r["citations"]:
        print(f"  [{c['n']}] {(c['title'] or '')[:48]} — {(c['url'] or '')[:52]}")

    r2 = bridge.ask(question, llm="none", limit=3)    # no-LLM mode
    print("\nwith llm='none': answer =", r2["answer"],
          "| citations:", len(r2["citations"]),
          "(results are still real — rule R8: no LLM → null, never fake)")

    # ---- 4) Ops surface: schema / history / stats / doctor (0.2.9) ---------
    banner("4) Ops — schemas, history, stats, doctor (new in 0.2.9)")
    schemas = engine.schema()
    print("schema():", len(schemas), "schemas —", ", ".join(sorted(schemas)))
    one = engine.schema("search-response")
    print("schema('search-response') requires:", one["required"])
    hist = engine.history(limit=3)
    print(f"history(): {len(hist)} recent record(s) (newest first)")
    for h in hist:
        print(f"  - [{h['kind']}] {h['query'][:44]} ({h['count']} results)")
    st = engine.stats()
    print("stats(): rule_code", st.get("rule_code"), "| version", st["version"],
          "| breakers:", {k: v["state"] for k, v in st["breakers"].items()})
    print("rules CLI: `neel-search rules` — the colored NEELRC table "
          "(1299 blue / 6001 yellow / errors red)")
    print("(counters like requests/searches are per-process — a fresh CLI")
    print(" call starts at 0; the long-running server accumulates them)")
    report = engine.doctor()
    print("doctor() (first 4 lines):")
    for line in report.splitlines()[:4]:
        print("  " + line)

    srv.shutdown()
    banner("Demo complete — nothing above touched a real LLM or a real key.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())