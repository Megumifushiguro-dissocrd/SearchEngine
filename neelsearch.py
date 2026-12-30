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

    # fetch the full readable text of any result page (no limits):
    page = engine.page("https://example.com")
    print(page["text"][:500])

Pair it with an AI key for automatic cited answers:

    export GEMINI_API_KEY=...      # or OPENAI_API_KEY=...
"""

import json
import shutil
import subprocess
from pathlib import Path


class NeelSearchEngine:
    """Unlimited scraper-powered search engine for humans and AI agents."""

    def __init__(self, binary: str | None = None, timeout: int = 90):
        self.binary = binary or shutil.which("neel-search") or self._find_local()
        self.timeout = timeout

    @staticmethod
    def _find_local() -> str:
        here = Path(__file__).resolve().parent
        for cand in (
            here / "target" / "release" / "neel-search",
            here / "target" / "debug" / "neel-search",
        ):
            if cand.exists():
                return str(cand)
        raise FileNotFoundError(
            "neel-search binary not found — run `cargo build --release` first"
        )

    def search(self, query: str) -> dict:
        """Return {"query", "count", "results", "answer"} — unlimited results."""
        return self._run("search", query)

    def page(self, url: str) -> dict:
        """Return {"url", "title", "text"} — full readable text of a page."""
        return self._run("page", url)

    def _run(self, mode: str, arg: str) -> dict:
        proc = subprocess.run(
            [self.binary, mode, arg],
            capture_output=True,
            text=True,
            timeout=self.timeout,
        )
        if proc.returncode != 0:
            raise RuntimeError(proc.stderr.strip() or f"{mode} failed")
        return json.loads(proc.stdout)


if __name__ == "__main__":
    import sys

    mode = sys.argv[1] if len(sys.argv) > 1 else "search"
    arg = " ".join(sys.argv[2:])
    if mode not in ("search", "page") or not arg:
        print('usage: python3 neelsearch.py [search|page] "..."', file=sys.stderr)
        sys.exit(2)
    engine = NeelSearchEngine()
    print(json.dumps(engine.search(arg) if mode == "search" else engine.page(arg), indent=2))