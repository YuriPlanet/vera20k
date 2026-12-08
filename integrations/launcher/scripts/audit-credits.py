#!/usr/bin/env python3
"""Audit merged & open GitHub PRs against integrations/launcher/src/features/creditsData.ts.

Run from anywhere inside the vera20k repo:
    python3 integrations/launcher/scripts/audit-credits.py

Uses `gh api graphql` and prints:
  - Total merged/open PR counts
  - Any merged or open PR GitHub logins missing from `creditsData.ts`
  - Current open PRs per contributor (to keep `workingOn` fresh)
"""
from __future__ import annotations

import json
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
CREDITS_TS = ROOT / "integrations/launcher/src/features/creditsData.ts"

QUERY = """
query($cursor: String, $states: [PullRequestState!]) {
  repository(owner: "YuriPlanet", name: "vera20k") {
    pullRequests(first: 100, after: $cursor, states: $states, orderBy: {field: CREATED_AT, direction: ASC}) {
      pageInfo { hasNextPage endCursor }
      nodes {
        number
        title
        createdAt
        mergedAt
        author { login }
      }
    }
  }
}
"""


def fetch_prs(state: str) -> list[dict]:
    out: list[dict] = []
    cursor: str | None = None
    while True:
        cmd = [
            "gh", "api", "graphql",
            "-f", f"query={QUERY}",
            "-F", f"states[]={state}",
        ]
        if cursor:
            cmd += ["-f", f"cursor={cursor}"]
        raw = subprocess.check_output(cmd, cwd=ROOT, text=True)
        data = json.loads(raw)["data"]["repository"]["pullRequests"]
        out.extend(data["nodes"])
        if not data["pageInfo"]["hasNextPage"]:
            break
        cursor = data["pageInfo"]["endCursor"]
    return out


def parse_existing_handles() -> set[str]:
    text = CREDITS_TS.read_text(encoding="utf-8")
    return {m.group(1) for m in re.finditer(r"handle:\s*'([^']+)'", text)}


def main() -> int:
    existing = parse_existing_handles()
    existing_lower = {h.lower() for h in existing}

    merged = fetch_prs("MERGED")
    open_prs = fetch_prs("OPEN")

    merged_by_author: dict[str, list[dict]] = defaultdict(list)
    for pr in merged:
        login = (pr.get("author") or {}).get("login")
        if login:
            merged_by_author[login].append(pr)

    open_by_author: dict[str, list[dict]] = defaultdict(list)
    for pr in open_prs:
        login = (pr.get("author") or {}).get("login")
        if login:
            open_by_author[login].append(pr)

    print(f"Merged PRs: {len(merged)} across {len(merged_by_author)} GitHub logins")
    print(f"Open PRs:   {len(open_prs)} across {len(open_by_author)} GitHub logins")
    print(f"Handles in creditsData.ts: {len(existing)}")

    missing_merged = [
        (login, prs)
        for login, prs in sorted(merged_by_author.items(), key=lambda kv: -len(kv[1]))
        if login.lower() not in existing_lower
    ]
    missing_open = [
        (login, prs)
        for login, prs in sorted(open_by_author.items(), key=lambda kv: -len(kv[1]))
        if login.lower() not in existing_lower
    ]

    if missing_merged:
        print("\nMissing merged-PR contributors:")
        for login, prs in missing_merged:
            sample = "; ".join(f"#{p['number']} {p['title']}" for p in prs[-3:])
            print(f"  - {login} ({len(prs)} PRs): {sample}")
    else:
        print("\nAll merged-PR GitHub logins are credited in creditsData.ts.")

    if missing_open:
        print("\nMissing open-PR contributors:")
        for login, prs in missing_open:
            sample = "; ".join(f"#{p['number']} {p['title']}" for p in prs)
            print(f"  - {login}: {sample}")

    print("\nCurrent open PRs (for refreshing workingOn):")
    for login, prs in sorted(open_by_author.items()):
        for p in prs:
            print(f"  - {login}: #{p['number']} {p['title']}")

    return 0


if __name__ == "__main__":
    sys.exit(main())
