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
from pathlib import Path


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
