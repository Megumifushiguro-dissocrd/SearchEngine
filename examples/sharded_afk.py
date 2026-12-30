#!/usr/bin/env python3
"""Sharded search + AFK snapshot example using SearchAfk and native MultiShard.

Start `./target/release/neel-search` first, then run:

    python3 examples/sharded_afk.py --config afk_config.json \
        --query "python programming language" --query "rust release" --limit 3 --merge

    python3 examples/sharded_afk.py --config afk_config.json --single "android release" --limit 5
    python3 examples/sharded_afk.py --config afk_config.json --status
"""

from __future__ import annotations

import argparse
import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from SearchEngine import SearchAfk  # noqa: E402


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument(
        "--config",
        default=str(ROOT / "afk_config.json"),
        help="path to afk_config.json",
    )
    p.add_argument("--query", "-q", action="append", default=[], help="query (repeat for batch)")
    p.add_argument("--single", help="run one search and print its result object")
    p.add_argument("--limit", type=int, default=5)
    p.add_argument("--deep", type=int, default=0)
    p.add_argument("--merge", action="store_true", help="merge/dedupe results of --query batch")
    p.add_argument("--status", action="store_true", help="only print AFK + shard status")
    args = p.parse_args()

    afk = SearchAfk(args.config)
    try:
        if args.status:
            out = {"afk": afk.status(), "multishard": afk.shard_status()}
            print(json.dumps(out, indent=2, sort_keys=True))
            return 0

        if args.single:
            result = afk.search(args.single, limit=args.limit, deep=args.deep)
            print(json.dumps(result, indent=2, sort_keys=True, ensure_ascii=False))
            return 0 if result.get("error") is None else 1

        queries = args.query or ["python programming language", "rust release"]
        result = afk.search_many(
            queries,
            limit=args.limit,
            deep=args.deep,
            merge=args.merge,
        )
        print(json.dumps(result, indent=2, sort_keys=True, ensure_ascii=False))
        if isinstance(result, list):
            return 0 if all(r.get("error") is None for r in result) else 1
        return 0 if not result.get("errors") else 1
    except Exception as exc:
        print(f"error: {type(exc).__name__}: {exc}", file=sys.stderr)
        return 1
    finally:
        afk.shutdown()


if __name__ == "__main__":
    raise SystemExit(main())
