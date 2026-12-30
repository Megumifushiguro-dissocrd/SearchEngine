#!/usr/bin/env python3
"""Basic NeelSearchEngine example using the Python wrapper (CLI-backed).

Run from anywhere after `cargo build --release`:

    python3 examples/search_basic.py --query "python programming language" --show 5
    python3 examples/search_basic.py --query "rust release" --deep 1 --page
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from neelsearch import NeelSearchEngine  # noqa: E402


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--query", default="python programming language")
    p.add_argument("--show", type=int, default=5, help="how many results to print")
    p.add_argument("--deep", type=int, default=0, help="deep-fetch top N pages (0..10)")
    p.add_argument("--page", action="store_true", help="also fetch readable text of result #1")
    args = p.parse_args()

    engine = NeelSearchEngine()
    try:
        data = engine.search(args.query, deep=max(0, min(10, args.deep)))
    except Exception as exc:
        print(f"search failed: {exc}", file=sys.stderr)
        return 1

    print(f"query: {data.get('query')}")
    print(f"count: {data.get('count')}")
    providers = data.get("providers") or {}
    for name in sorted(providers):
        info = providers[name]
        line = f"  {name}: {info.get('status')} (count={info.get('count')})"
        if info.get("error"):
            line += f" error={info['error']}"
        print(line)

    results = data.get("results") or []
    if not results:
        print("no results (check providers above for errors/rate limits)")
        return 1

    print(f"\nfirst {min(args.show, len(results))} result(s):")
    for i, r in enumerate(results[: max(0, args.show)], 1):
        print(f"{i}. {r.get('title')}")
        print(f"   {r.get('url')}")
        snippet = (r.get("snippet") or "").replace("\n", " ").strip()
        if snippet:
            print(f"   {snippet[:160]}")
        print(f"   engine={r.get('engine')}")

    if args.page:
        url = results[0].get("url")
        if url:
            print(f"\nfetching page text: {url}")
            try:
                page = engine.page(url)
            except Exception as exc:
                print(f"page fetch failed: {exc}", file=sys.stderr)
                return 1
            text = (page.get("text") or "").strip()
            print(f"title: {page.get('title')}")
            print(f"truncated: {page.get('truncated')}")
            print(f"text preview: {text[:400]}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
