"""SearchBot — Python wrapper around the AI Search Rust CLI.

Clone the repo, build it once (`cargo build --release`), then in your own
code (or your LLM agent's code):

    from searchbot import SearchBot

    bot = SearchBot()
    data = bot.search("who won the latest match?")
    for r in data["results"]:
        print(r["title"], r["url"])
    if data["answer"]:
        print(data["answer"]["text"])

Pair it with an AI key for automatic cited answers:

    export GEMINI_API_KEY=...      # or OPENAI_API_KEY=...
"""

import json
import shutil
import subprocess
from pathlib import Path


class SearchBot:
    """Scrapes live web results (and optionally AI-summarizes them)."""

    def __init__(self, binary: str | None = None, timeout: int = 60):
        self.binary = binary or shutil.which("ai-search") or self._find_local()
        self.timeout = timeout

    @staticmethod
    def _find_local() -> str:
        here = Path(__file__).resolve().parent
        for cand in (
            here / "target" / "release" / "ai-search",
            here / "target" / "debug" / "ai-search",
        ):
            if cand.exists():
                return str(cand)
        raise FileNotFoundError(
            "ai-search binary not found — run `cargo build --release` first"
        )

    def search(self, query: str) -> dict:
        """Return {"query", "count", "results", "answer"} for the query."""
        proc = subprocess.run(
            [self.binary, "search", query],
            capture_output=True,
            text=True,
            timeout=self.timeout,
        )
        if proc.returncode != 0:
            raise RuntimeError(proc.stderr.strip() or "search failed")
        return json.loads(proc.stdout)


if __name__ == "__main__":
    import sys

    if len(sys.argv) < 2:
        print('usage: python3 searchbot.py "your query"', file=sys.stderr)
        sys.exit(2)
    print(json.dumps(SearchBot().search(" ".join(sys.argv[1:])), indent=2))