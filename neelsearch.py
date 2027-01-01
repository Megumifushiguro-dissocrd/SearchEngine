"""NeelSearchEngine — Python wrapper around the Neel Search Rust CLI.

Clone the repo, build it once (`cargo build --release`), then in your own
code (or your LLM agent's code):

    from neelsearch import NeelSearchEngine

    engine = NeelSearchEngine()
    data = engine.search("who won the latest match?")
    for r in data["results"]:
        print(r["title"], r["url"])
    if data["answer"]:
        print(data["answer"]["text"])
    print(data["providers"])  # per-provider status (ok / empty / error)

    # optional deep mode: fetch the top N pages into the AI context
    data = engine.search("latest Rust release", deep=3)

    # fetch the full readable text of any result page
    # (bodies are capped at MAX_PAGE_BYTES, default 5 MiB for phone safety):
    page = engine.page("https://example.com")
    print(page["text"][:500])

Pair it with an AI key for automatic cited answers:

    export GEMINI_API_KEY=...      # or OPENAI_API_KEY=...

Upstream search providers may rate-limit or block requests; the engine
skips unavailable providers honestly and never invents results.
"""

import json
import os
import shutil
import subprocess
import urllib.parse
import urllib.request
from pathlib import Path


def _package_version() -> str:
    """Installed distribution version; honest fallback for dev checkouts."""
    try:
        import importlib.metadata as md

        return md.version("NeelSearchEngine")
    except Exception:
        return "0.3.3"


class NeelSearchEngine:
    """Scraper-powered search engine for humans and AI agents."""

    def __init__(self, binary: str | None = None, timeout: int = 90):
        self.binary = binary or self._find_binary()
        self.timeout = timeout

    @staticmethod
    def _find_binary() -> str:
        env = os.environ.get("NEEL_SEARCH_BIN", "").strip()
        if env:
            return env
        try:
            from neel_search_bin import binary_path

            bundled = binary_path("neel-search")
            if bundled is not None:
                return str(bundled)
        except Exception:
            pass
        here = Path(__file__).resolve().parent
        for cand in (
            here / "neel_search_bin" / "neel-search",
            here / "target" / "release" / "neel-search",
            here / "target" / "debug" / "neel-search",
        ):
            if cand.exists():
                return str(cand)
        found = shutil.which("neel-search")
        if found:
            return found
        raise FileNotFoundError(
            "neel-search binary not found — run `cargo build --release` "
            "or reinstall the NeelSearchEngine package"
        )

    # Backwards-compatible alias for older callers/tests.
    _find_local = _find_binary

    def search(self, query: str, deep: int = 0) -> dict:
        """Return {"query", "count", "results", "providers", "answer", "instant"}."""
        return self._run("search", query, deep=deep)

    def page(self, url: str) -> dict:
        """Return {"url", "title", "text", "truncated"} — readable page text."""
        return self._run("page", url)

    def turbo(self, queries, threads: int = 4, limit: int = 5, top: int = 20) -> dict:
        """Super-fast batch search — every hot path is in the Rust core.

        Runs all queries in parallel across a Rust thread pool, dedupes
        results globally, ranks URLs by how many queries surfaced them
        (cross-query hits), and reports latency/throughput/provider stats.

        queries: list[str] (max 500); threads clamped 1..=16; limit per
        query (0 = unlimited); top = ranked-list size. Returns the
        "neel-turbo/v1" report dict; raises RuntimeError with the honest
        CLI stderr on failure (never fabricated data).
        """
        if isinstance(queries, str):
            queries = [queries]  # a single string is one query, not letters
        qs = [str(q) for q in queries]
        if not qs:
            raise ValueError("turbo needs at least one query")
        args = [
            self.binary,
            "turbo",
            "--threads", str(threads),
            "--limit", str(limit),
            "--top", str(top),
            *qs,
        ]
        proc = subprocess.run(args, capture_output=True, text=True, timeout=self.timeout)
        if proc.returncode != 0:
            raise RuntimeError(proc.stderr.strip() or "turbo failed")
        return json.loads(proc.stdout)

    def research(self, topic: str, pages: int = 3, chars: int = 4000, fmt: str = "json") -> dict:
        """Research digest — search + parallel page fetches + citations (Rust).

        pages 0-10: top results included AND page-fetched (0 = snippet-only
        digest of the top 5); chars = per-page excerpt size (200-20000);
        fmt "json" -> the neel-research/v1 report dict; fmt "md" ->
        {"topic", "markdown"} with the raw Markdown digest. Raises
        RuntimeError with the honest CLI stderr on failure.
        """
        args = [
            self.binary,
            "research",
            str(topic),
            "--pages", str(pages),
            "--chars", str(chars),
            "--format", str(fmt),
        ]
        proc = subprocess.run(args, capture_output=True, text=True, timeout=self.timeout)
        if proc.returncode != 0:
            raise RuntimeError(proc.stderr.strip() or "research failed")
        if str(fmt) == "md":
            return {"topic": str(topic), "markdown": proc.stdout}
        return json.loads(proc.stdout)

    # ---- ops surface (0.2.9+): thin shims over the native CLI ----

    def schema(self, name: str | None = None):
        """JSON Schemas (draft-07) for every response type the engine emits.

        name=None -> {schema_name: schema} for all 10 schemas; otherwise a
        single schema dict. Raises RuntimeError for unknown names (the CLI
        lists the available ones). Validate your integration's output
        instead of guessing field names.
        """
        args = [self.binary, "schema"]
        if name:
            args.append(str(name))
        return self._run_json(args, "schema failed")

    def history(self, limit: int = 20, grep: str | None = None) -> list:
        """Queries this engine ran recently (newest first).

        Needs history recording (NEEL_HISTORY=1, the default). grep is a
        case-insensitive substring filter on the query text. Returns a list
        of {ts, kind, query, count, top, providers} records.
        """
        args = [self.binary, "history", "--limit", str(max(1, int(limit)))]
        if grep:
            args += ["--grep", str(grep)]
        return self._run_json(args, "history failed")

    def stats(self) -> dict:
        """Counters for this engine process: requests, searches, memory +
        disk cache hits, coalesced flights, per-provider latency stats and
        circuit-breaker states."""
        return self._run_json([self.binary, "stats"], "stats failed")

    def doctor(self, live: bool = False) -> str:
        """Honest offline health report as text: config, cache file sanity,
        history store, breaker thresholds and live breaker/provider state.
        live=True adds one real probe search so provider health is measured,
        not assumed."""
        args = [self.binary, "doctor"]
        if live:
            args.append("--live")
        proc = subprocess.run(args, capture_output=True, text=True, timeout=self.timeout)
        if proc.returncode != 0:
            raise RuntimeError(proc.stderr.strip() or "doctor failed")
        return proc.stdout

    def clear_cache(self) -> dict:
        """Wipe the persistent disk cache (the memory cache dies with the
        process anyway). Returns {"cleared": True, "message": ...}."""
        proc = subprocess.run(
            [self.binary, "clear-cache"], capture_output=True, text=True, timeout=self.timeout
        )
        if proc.returncode != 0:
            raise RuntimeError(proc.stderr.strip() or "clear-cache failed")
        return {"cleared": True, "message": proc.stdout.strip()}

    def clear_history(self) -> dict:
        """Wipe the query history store. Returns {"cleared": True, "message": ...}."""
        proc = subprocess.run(
            [self.binary, "history", "--clear"],
            capture_output=True,
            text=True,
            timeout=self.timeout,
        )
        if proc.returncode != 0:
            raise RuntimeError(proc.stderr.strip() or "history clear failed")
        return {"cleared": True, "message": proc.stdout.strip()}

    def close(self, url: str | None = None) -> dict:
        """Idempotent graceful shutdown of the engine gateway (0.3.3).

        Calls the running engine's ``/shutdown`` endpoint (default
        http://127.0.0.1:8080 — override with ``url=`` or the
        ``NEEL_SEARCH_URL`` env). Repeated shutdown is SAFE: the first
        call stops the gateway, later calls report honestly that nothing
        is running. This subprocess wrapper holds no persistent resources,
        so ``close()`` is always safe to call at the end of your code.
        """
        base = (
            url
            or os.environ.get("NEEL_SEARCH_URL", "").strip()
            or "http://127.0.0.1:8080"
        ).rstrip("/")
        try:
            req = urllib.request.Request(base + "/shutdown", method="POST")
            with urllib.request.urlopen(req, timeout=3) as r:
                data = json.loads(r.read().decode("utf-8", "replace"))
            return {
                "closed": True,
                "gateway": data.get("status", "shutting_down"),
                "url": base,
            }
        except Exception as exc:
            return {
                "closed": True,
                "gateway": "not_running",
                "url": base,
                "note": (
                    f"nothing to shut down ({exc.__class__.__name__}) — "
                    "repeated shutdown is safe"
                ),
            }

    def _run_json(self, args: list, fail_msg: str):
        proc = subprocess.run(args, capture_output=True, text=True, timeout=self.timeout)
        if proc.returncode != 0:
            raise RuntimeError(proc.stderr.strip() or fail_msg)
        return json.loads(proc.stdout)

    def _run(self, mode: str, arg: str, deep: int = 0) -> dict:
        args = [self.binary, mode, arg]
        if mode == "search" and deep > 0:
            args += ["--deep", str(min(deep, 10))]
        proc = subprocess.run(
            args,
            capture_output=True,
            text=True,
            timeout=self.timeout,
        )
        if proc.returncode != 0:
            raise RuntimeError(proc.stderr.strip() or f"{mode} failed")
        return json.loads(proc.stdout)


def cli(argv: list[str] | None = None) -> int:
    """Console entry point: exec the native Rust neel-search binary."""
    import sys

    binary = NeelSearchEngine._find_binary()
    args = list(sys.argv[1:] if argv is None else argv)
    if os.name != "nt":
        os.execv(binary, [binary, *args])
    return subprocess.call([binary, *args])


# ---- neel-continue (0.3.3): talk to a RUNNING engine from another terminal --


def _resolve_url(argv: list) -> tuple:
    """Pure: (--url VALUE) flag wins, then NEEL_SEARCH_URL, then default.
    Returns (url, remaining_argv)."""
    url = os.environ.get("NEEL_SEARCH_URL", "").strip() or "http://127.0.0.1:8080"
    out = list(argv)
    if "--url" in out:
        i = out.index("--url")
        if i + 1 < len(out):
            url = out[i + 1]
            del out[i : i + 2]
    return (url.rstrip("/") or "http://127.0.0.1:8080"), out


def _format_result(data: dict) -> str:
    """Pure: the 'Result:' block for one search response (real data only)."""
    rc = data.get("rule_code")
    verdict = "working" if rc == 1299 else "NOT working"
    lines = [
        f"Result: rule_code {rc} ({verdict}) | {data.get('count', 0)} results"
    ]
    prov = data.get("providers") or {}
    if prov:
        lines.append(
            "providers: " + ", ".join(f"{k}={v.get('status')}" for k, v in prov.items())
        )
    for i, r in enumerate((data.get("results") or [])[:5], 1):
        lines.append(f"  [{i}] {str(r.get('title') or '')[:70]}")
        lines.append(f"      {r.get('url') or ''}")
    answer = data.get("answer")
    if answer and answer.get("text"):
        lines.append("AI answer: " + str(answer["text"])[:300])
    return "\n".join(lines)


def continue_cli(argv: list | None = None) -> int:
    """neel-continue — connect to the ALREADY-RUNNING engine (0.3.3).

    A pure client of the running gateway: starts NO new engine and NO
    duplicate shards. Multiple requests until `exit`/`quit`/Ctrl-D, then a
    clean exit. Target: --url flag > NEEL_SEARCH_URL > http://127.0.0.1:8080.
    """
    import sys

    args = list(sys.argv[1:] if argv is None else argv)
    url, _ = _resolve_url(args)
    version = _package_version()
    print(f"NEEL SEARCH ENGINE v{version}")
    print(f"target: {url}  (existing gateway — no new engine, no duplicate shards)")
    try:
        req = urllib.request.Request(
            url + "/health", headers={"Accept": "application/json"}
        )
        with urllib.request.urlopen(req, timeout=4) as r:
            health = json.loads(r.read().decode("utf-8", "replace"))
    except Exception as exc:
        print(
            f"error: engine not reachable at {url} ({exc}).\n"
            "Start it first in another terminal:  neel-search\n"
            "Then run:  neel-continue [--url http://host:port]",
            file=sys.stderr,
        )
        return 1
    print(
        f"gateway: v{health.get('version', '?')} | rule_code "
        f"{health.get('rule_code', '?')} | connected"
    )
    while True:
        try:
            q = input("You: ").strip()
        except (EOFError, KeyboardInterrupt):
            print()
            break
        if not q:
            continue
        if q.lower() in ("exit", "quit", "q"):
            break
        try:
            target = url + "/api/search?q=" + urllib.parse.quote(q) + "&limit=5"
            with urllib.request.urlopen(target, timeout=90) as r:
                data = json.loads(r.read().decode("utf-8", "replace"))
        except Exception as exc:
            print(f"error: {exc}", file=sys.stderr)
            continue
        print(_format_result(data))
    print("bye — clean exit (the gateway keeps running; stop it with NeelSearchEngine().close())")
    return 0


if __name__ == "__main__":
    import sys

    mode = sys.argv[1] if len(sys.argv) > 1 else "search"
    arg = " ".join(sys.argv[2:])
    if mode in ("search", "page"):
        if not arg:
            print('usage: python3 neelsearch.py [search|page] "..."', file=sys.stderr)
            sys.exit(2)
        engine = NeelSearchEngine()
        print(json.dumps(engine.search(arg) if mode == "search" else engine.page(arg), indent=2))
    else:
        # turbo/research/... — delegate every other mode to the native CLI.
        raise SystemExit(cli(sys.argv[1:]))
