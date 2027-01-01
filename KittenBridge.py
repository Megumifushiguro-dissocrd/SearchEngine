"""KittenBridge — connects any LLM (on-device or API) to NeelSearchEngine.

    api / LLM client  =====>  KittenBridge  =====>  NeelSearchEngine (Rust)

Three ways in:

1. Python:
       from KittenBridge import KittenBridge
       bridge = KittenBridge(llm="none")            # search-only
       r = bridge.ask("who is neel madanlal")       # + device/api LLM answer
2. HTTP API (bridge server):
       python3 KittenBridge.py --serve --port 8090
       curl -s http://127.0.0.1:8090/bridge -H 'Content-Type: application/json' \
            -d '{"query": "who is neel madanlal", "llm": "none"}'
3. One-shot CLI:
       python3 KittenBridge.py --ask "who is neel madanlal" --llm none

LLM modes ("llm" param or KITTEN_LLM env):
- "none"   — search only: real engine results + citations, answer=null
- "device" — on-device LLM via an OpenAI-compatible endpoint (Ollama at
             http://127.0.0.1:11434/v1/chat/completions by default, also
             llama.cpp / LM Studio). Env: KITTEN_DEVICE_LLM_URL,
             KITTEN_DEVICE_MODEL. No API key needed.
- "api"    — cloud OpenAI-compatible API. Env: OPENAI_API_KEY (required),
             OPENAI_BASE_URL (default https://api.openai.com/v1),
             KITTEN_API_MODEL / OPENAI_MODEL (default gpt-4o-mini).

Honesty contract (same as the engine): the LLM is instructed to answer ONLY
from the numbered engine results and cite them; if the LLM is missing or
fails, `answer` is null and `error` explains — results are never invented.
All search heavy lifting stays in the Rust engine; this module is a thin
orchestration shim (stdlib only, no dependencies).
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from neelsearch import NeelSearchEngine

# Rule codes (NEELRC) — mirror of src/rulecode.rs; full table: rulecode.md.
RULE_WORKING = 1299           # working — answer/citations are real
RULE_BAD_REQUEST = 4000       # missing/invalid input
RULE_EMPTY_QUERY = 4001       # empty question
RULE_PROVIDERS_FAILED = 5020  # the engine's search failed (all providers)
RULE_LLM_FAILED = 5002        # the LLM call failed (answer: null, honest)
RULE_INTERNAL = 5000          # anything else went wrong


def _colors_on() -> bool:
    """Terminal-color decision — same contract as the Rust CLI (term.rs):
    NEEL_COLOR=always/never wins; NO_COLOR disables; auto follows TERM
    (and only colorizes when stdout is a real terminal)."""
    neel = os.environ.get("NEEL_COLOR", "").strip().lower()
    if neel == "always":
        return True
    if neel == "never":
        return False
    if os.environ.get("NO_COLOR", "").strip():
        return False
    term = os.environ.get("TERM", "").strip().lower()
    return bool(term) and term != "dumb" and sys.stdout.isatty()


def _paint(color: str, text: str) -> str:
    if not _colors_on():
        return text
    codes = {"blue": "\x1b[1;34m", "yellow": "\x1b[1;33m",
             "red": "\x1b[1;31m", "dim": "\x1b[2m"}
    return f"{codes.get(color, '')}{text}\x1b[0m"

__all__ = ["KittenBridge", "make_server", "serve"]

DEFAULT_DEVICE_URL = "http://127.0.0.1:11434/v1/chat/completions"
DEFAULT_DEVICE_MODEL = "llama3.2"
DEFAULT_API_BASE = "https://api.openai.com/v1"
DEFAULT_API_MODEL = "gpt-4o-mini"

SYSTEM_PROMPT = (
    "You are a research assistant grounded in live search results. "
    "Answer ONLY from the provided numbered search results and cite them "
    "as [1], [2], .... If the results do not contain the answer, say "
    "'The search results do not contain the answer.' Never invent URLs, "
    "titles, quotes, numbers, or facts."
)


class KittenBridge:
    """Bridge: api/LLM -> KittenBridge -> NeelSearchEngine."""

    def __init__(
        self,
        engine: NeelSearchEngine | None = None,
        llm: str | None = None,
        device_url: str | None = None,
        device_model: str | None = None,
        api_base: str | None = None,
        timeout: int = 120,
    ) -> None:
        self.engine = engine if engine is not None else NeelSearchEngine()
        self.llm = (
            llm
            or os.environ.get("KITTEN_LLM", "").strip().lower()
            or "none"
        )
        if self.llm not in ("none", "device", "api"):
            raise ValueError(f"llm must be none|device|api, got {self.llm!r}")
        self.device_url = (
            device_url
            or os.environ.get("KITTEN_DEVICE_LLM_URL", "").strip()
            or DEFAULT_DEVICE_URL
        )
        self.device_model = (
            device_model
            or os.environ.get("KITTEN_DEVICE_MODEL", "").strip()
            or DEFAULT_DEVICE_MODEL
        )
        self.api_base = api_base or DEFAULT_API_BASE
        self.timeout = timeout

    # -- engine passthroughs (Rust does the work) -------------------------

    def search(self, query: str, deep: int = 0) -> dict:
        """Plain engine search passthrough (no LLM)."""
        return self.engine.search(query, deep=deep)

    def page(self, url: str) -> dict:
        """Plain engine page-fetch passthrough (no LLM)."""
        return self.engine.page(url)

    # -- the bridge ---------------------------------------------------------

    def _build_prompt(self, question: str, citations: list[dict]) -> str:
        lines = [f"QUESTION: {question}", "", "SEARCH RESULTS:"]
        for c in citations:
            lines.append(f"[{c['n']}] {c['title']} — {c['url']} ({c['engine']})")
            if c.get("snippet"):
                lines.append(f"    {c['snippet']}")
        lines.append("")
        lines.append(
            "Answer ONLY from the numbered results above, citing [n]. "
            "If they do not contain the answer, say so plainly."
        )
        return "\n".join(lines)

    def _call_llm(self, mode: str, messages: list[dict]) -> tuple[str, str]:
        """OpenAI-compatible chat-completions call for device/api modes."""
        key = None
        if mode == "device":
            url, model = self.device_url, self.device_model
        elif mode == "api":
            key = os.environ.get("OPENAI_API_KEY", "").strip()
            if not key:
                raise RuntimeError(
                    "OPENAI_API_KEY is not set — cannot use llm='api' "
                    "(use llm='none' for search-only or llm='device' for "
                    "an on-device model)"
                )
            base = os.environ.get("OPENAI_BASE_URL", "").strip() or self.api_base
            url = base.rstrip("/") + "/chat/completions"
            model = (
                os.environ.get("KITTEN_API_MODEL", "").strip()
                or os.environ.get("OPENAI_MODEL", "").strip()
                or DEFAULT_API_MODEL
            )
        else:
            raise ValueError(f"unknown llm mode: {mode}")
        body = json.dumps({"model": model, "messages": messages,
                           "temperature": 0.2}).encode()
        headers = {"Content-Type": "application/json"}
        if key:
            headers["Authorization"] = f"Bearer {key}"
        req = urllib.request.Request(url, data=body, headers=headers)
        try:
            with urllib.request.urlopen(req, timeout=self.timeout) as resp:
                data = json.load(resp)
            text = data["choices"][0]["message"]["content"]
            return text, str(data.get("model", model))
        except Exception as exc:  # honest failure, never a fake answer
            raise RuntimeError(f"LLM call failed ({mode} {url}): {exc}") from exc

    def ask(self, question: str, llm: str | None = None,
            limit: int = 5, deep: int = 0) -> dict:
        """question -> engine search -> (optional) LLM answer with citations.

        Engine failures raise RuntimeError (wrapper contract). LLM failures
        are reported honestly in the result ("answer": null, "error": ...).
        `limit` caps how many results go into the LLM prompt (prompt budget),
        not the search itself.
        """
        q = str(question).strip() if question is not None else ""
        if not q:
            raise ValueError("question must be a non-empty string")
        mode = (llm or self.llm or "none").lower()
        if mode not in ("none", "device", "api"):
            raise ValueError(f"llm must be none|device|api, got {mode!r}")
        limit = max(0, int(limit))
        deep = max(0, min(int(deep), 10))

        t0 = time.time()
        data = self.engine.search(q, deep=deep)  # RuntimeError propagates
        all_results = data.get("results") or []
        results = all_results[:limit] if limit > 0 else all_results
        citations = [
            {
                "n": i + 1,
                "title": r.get("title"),
                "url": r.get("url"),
                "engine": r.get("engine"),
                "snippet": r.get("snippet"),
            }
            for i, r in enumerate(results)
        ]

        answer = model = err = None
        if mode != "none":
            prompt = self._build_prompt(q, citations)
            messages = [
                {"role": "system", "content": SYSTEM_PROMPT},
                {"role": "user", "content": prompt},
            ]
            try:
                answer, model = self._call_llm(mode, messages)
            except Exception as exc:
                err = str(exc)

        return {
            "ok": err is None,
            "rule_code": RULE_WORKING if err is None else RULE_LLM_FAILED,
            "question": q,
            "llm": mode,
            "answer": answer,
            "llm_model": model,
            "citations": citations,
            "search": {
                "count": data.get("count"),
                "providers": data.get("providers"),
                "instant": data.get("instant"),
            },
            "elapsed_s": round(time.time() - t0, 3),
            "error": err,
        }

    def handle_request(self, payload: dict) -> dict:
        """API entry point: dict in -> dict out. Never raises on bad input.
        Every response carries a rule_code (NEELRC — see rulecode.md)."""
        if not isinstance(payload, dict):
            return {"ok": False, "rule_code": RULE_BAD_REQUEST,
                    "error": "payload must be a JSON object"}
        q = payload.get("query", payload.get("question"))
        if not isinstance(q, str) or not q.strip():
            return {"ok": False, "rule_code": RULE_EMPTY_QUERY,
                    "error": "missing 'query' (non-empty string)"}
        try:
            limit = int(payload.get("limit", 5))
        except (TypeError, ValueError):
            limit = 5
        try:
            deep = int(payload.get("deep", 0))
        except (TypeError, ValueError):
            deep = 0
        mode = str(payload.get("llm", self.llm) or "none").lower()
        if mode not in ("none", "device", "api"):
            return {"ok": False, "rule_code": RULE_BAD_REQUEST,
                    "error": f"llm must be none|device|api, got {mode!r}"}
        try:
            return self.ask(q, llm=mode, limit=limit, deep=deep)
        except RuntimeError as exc:  # engine search failed (all providers)
            return {"ok": False, "rule_code": RULE_PROVIDERS_FAILED,
                    "question": str(q), "error": str(exc)}
        except ValueError as exc:   # bad input slipped past the checks above
            return {"ok": False, "rule_code": RULE_BAD_REQUEST,
                    "question": str(q), "error": str(exc)}
        except Exception as exc:    # honest catch-all
            return {"ok": False, "rule_code": RULE_INTERNAL,
                    "question": str(q), "error": str(exc)}


# -- HTTP API (api ==== > KittenBridge) -------------------------------------


class _BridgeHandler(BaseHTTPRequestHandler):
    bridge: KittenBridge | None = None

    def log_message(self, *args):  # keep the console clean
        pass

    def _send(self, code: int, obj: dict) -> None:
        body = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Access-Control-Allow-Origin", "*")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = self.path.split("?", 1)[0]
        if path == "/health":
            self._send(200, {"status": "ok", "rule_code": RULE_WORKING,
                             "component": "KittenBridge"})
        elif path == "/":
            self._send(200, {
                "name": "KittenBridge",
                "flow": "api/LLM -> KittenBridge -> NeelSearchEngine (Rust)",
                "endpoints": ["POST /bridge", "GET /health"],
                "llm_modes": ["none", "device", "api"],
            })
        else:
            self._send(404, {"ok": False, "error": "not found"})

    def do_POST(self):
        if self.path.split("?", 1)[0] != "/bridge":
            return self._send(404, {"ok": False, "error": "not found"})
        try:
            n = int(self.headers.get("Content-Length", 0))
            payload = json.loads(self.rfile.read(n) or b"{}")
        except Exception as exc:
            return self._send(400, {"ok": False,
                                    "error": f"invalid JSON body: {exc}"})
        assert self.bridge is not None
        result = self.bridge.handle_request(payload)
        self._send(200, result)

    def do_OPTIONS(self):
        self.send_response(204)
        self.send_header("Access-Control-Allow-Origin", "*")
        self.send_header("Access-Control-Allow-Methods", "GET, POST, OPTIONS")
        self.send_header("Access-Control-Allow-Headers", "Content-Type")
        self.end_headers()


def make_server(port: int = 8090, bridge: KittenBridge | None = None):
    """Build (do not start) the bridge HTTP server on 127.0.0.1."""
    b = bridge if bridge is not None else KittenBridge()
    handler = type("BoundBridgeHandler", (_BridgeHandler,), {"bridge": b})
    return ThreadingHTTPServer(("127.0.0.1", port), handler)


def serve(port: int = 8090, bridge: KittenBridge | None = None) -> None:
    try:
        httpd = make_server(port, bridge)
    except OSError as exc:
        print(
            f"could not bind 127.0.0.1:{port}: {exc}\n"
            "Is another KittenBridge already running? Stop it, or pick a "
            "free port:\n"
            "    python3 KittenBridge.py --serve --port <free-port>",
            file=sys.stderr,
        )
        raise SystemExit(1)
    host, p = httpd.server_address[0], httpd.server_address[1]
    print(_paint("blue", f"KittenBridge serving on http://{host}:{p} "
                         f"(POST /bridge, GET /health)"), flush=True)
    try:
        httpd.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        httpd.server_close()


# -- CLI ---------------------------------------------------------------------


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(
        prog="KittenBridge",
        description="api/LLM -> KittenBridge -> NeelSearchEngine bridge",
    )
    parser.add_argument("--serve", action="store_true",
                        help="run the HTTP bridge server (POST /bridge)")
    parser.add_argument("--port", type=int, default=8090,
                        help="server port (default 8090, binds 127.0.0.1)")
    parser.add_argument("--ask", metavar="QUESTION",
                        help="one-shot: search (+LLM answer) and print JSON")
    parser.add_argument("--llm", choices=["none", "device", "api"],
                        default=None, help="LLM mode (default KITTEN_LLM or none)")
    parser.add_argument("--limit", type=int, default=5,
                        help="results sent to the LLM prompt (default 5)")
    parser.add_argument("--deep", type=int, default=0,
                        help="deep-fetch N pages into engine context (0-10)")
    args = parser.parse_args(argv)

    if args.ask:
        bridge = KittenBridge(llm=args.llm)
        try:
            result = bridge.ask(args.ask, limit=args.limit, deep=args.deep)
        except Exception as exc:
            print(f"error: {exc}", file=sys.stderr)
            return 1
        print(json.dumps(result, indent=2))
        return 0 if result.get("ok") else 1
    if args.serve:
        serve(args.port, KittenBridge(llm=args.llm))
        return 0
    parser.print_help()
    return 2


if __name__ == "__main__":
    raise SystemExit(main())