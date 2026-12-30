#!/usr/bin/env python3
"""On-device LLM + NeelSearchEngine + SearchAfk + MultiShard example.

Run a local OpenAI-compatible LLM server (Ollama, llama.cpp, LM Studio, ...),
then:

    # 1) Start NeelSearchEngine server (in another shell)
    ./target/release/neel-search

    # 2) Run this example (no real key is needed for local models)
    python3 example_ondevice_llm.py --query "python programming language" --limit 10

The LLM endpoint/model/API-key env name come from the same afk_config.json
``Llm`` block used by SearchAfk, so the service and your own code always match.
Use --no-llm to just run a sharded search and inspect the raw results.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import urllib.error
import urllib.request

from SearchEngine import SearchAfk, build_llm_context


def ask_local_llm(
    endpoint: str,
    model: str,
    prompt: str,
    *,
    api_key_env: str = "OPENAI_API_KEY",
    timeout: float = 60.0,
) -> str:
    payload = {
        "model": model,
        "temperature": 0.1,
        "messages": [
            {
                "role": "system",
                "content": (
                    "You are a local assistant answering from NeelSearchEngine results. "
                    "Use only the supplied search results and status context. Never invent "
                    "URLs, titles, snippets, numbers or sources. If results are missing or "
                    "providers failed, say so honestly. Cite result URLs or [n] numbers."
                ),
            },
            {"role": "user", "content": prompt},
        ],
    }
    headers = {"Content-Type": "application/json"}
    api_key = os.environ.get(api_key_env, "").strip()
    if api_key:
        headers["Authorization"] = f"Bearer {api_key}"
    req = urllib.request.Request(
        endpoint,
        data=json.dumps(payload).encode("utf-8"),
        headers=headers,
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        data = json.loads(resp.read().decode("utf-8", errors="replace"))
    try:
        return str(data["choices"][0]["message"]["content"]).strip()
    except (KeyError, IndexError, TypeError) as exc:
        raise RuntimeError(f"unexpected LLM response shape: {exc}") from exc


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--config", default="afk_config.json")
    p.add_argument("--query", default="python programming language")
    p.add_argument("--limit", type=int, default=10)
    p.add_argument("--deep", type=int, default=0)
    p.add_argument("--no-llm", action="store_true", help="only search, do not call the LLM")
    p.add_argument("--timeout", type=float, default=60.0)
    args = p.parse_args()

    afk = SearchAfk(args.config)
    try:
        status = afk.snapshot()
        context = build_llm_context(afk.cfg, status, afk.store)
        result = afk.search(args.query, limit=args.limit, deep=args.deep)
        if args.no_llm:
            print(json.dumps(
                {
                    "query": args.query,
                    "count": result.get("count"),
                    "results": result.get("results", []),
                    "providers": result.get("providers", {}),
                    "error": result.get("error"),
                    "shard": result.get("shard"),
                    "shard_status": afk.shard_status(),
                },
                indent=2,
                sort_keys=True,
            ))
            return 0
        if result.get("error"):
            print(f"search failed: {result['error']}", file=sys.stderr)
            return 1
        prompt = json.dumps(
            {
                "instruction": (
                    "Answer the user's query using ONLY the search_results. "
                    "Mention provider errors honestly. Do not add outside facts."
                ),
                "query": args.query,
                "afk_context": context,
                "search_results": result,
            },
            ensure_ascii=False,
        )
        llm = afk.cfg.llm
        if not llm.enabled:
            print(
                "Llm.Enabled is false in config; use --no-llm or enable Llm and set "
                "Llm.Url to your local model endpoint (e.g. "
                "http://127.0.0.1:11434/v1/chat/completions).",
                file=sys.stderr,
            )
            return 2
        answer = ask_local_llm(
            llm.url,
            llm.model,
            prompt,
            api_key_env=llm.api_key_env,
            timeout=max(args.timeout, llm.timeout),
        )
        print(answer)
        return 0
    except urllib.error.URLError as exc:
        print(
            f"could not reach local LLM at {afk.cfg.llm.url}: {exc}. "
            "Start Ollama/llama.cpp/LM Studio and check Llm.Url.",
            file=sys.stderr,
        )
        return 3
    except Exception as exc:
        print(f"error: {type(exc).__name__}: {exc}", file=sys.stderr)
        return 1
    finally:
        afk.shutdown()


if __name__ == "__main__":
    raise SystemExit(main())
