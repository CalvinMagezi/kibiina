#!/usr/bin/env python3
"""Docs lint: keeps the writing plain and the repo free of instance details.

Checks every Markdown file for em and en dashes, a short list of stock words,
and strings that look like secrets. Exit code 1 if anything is found.
Run with: python3 -I scripts/lint-docs.py
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SKIP_DIRS = {"target", ".git", "node_modules", "spike", "scripts"}

DASHES = ("—", "–")
STOCK = re.compile(
    r"\b(delve|leverag\w*|robust|seamless\w*|cutting-edge)\b", re.IGNORECASE
)
SECRETS = [
    re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----"),
    re.compile(r"\bghp_[A-Za-z0-9]{20,}\b"),
    re.compile(r"\bsk-[A-Za-z0-9]{20,}\b"),
    re.compile(r"\bAKIA[0-9A-Z]{16}\b"),
]


def files():
    for p in sorted(ROOT.rglob("*.md")):
        if any(part in SKIP_DIRS for part in p.relative_to(ROOT).parts):
            continue
        yield p


def main() -> int:
    problems = []
    for p in files():
        rel = p.relative_to(ROOT)
        for n, line in enumerate(p.read_text(encoding="utf-8").splitlines(), 1):
            if any(d in line for d in DASHES):
                problems.append(f"{rel}:{n}: dash character; use a comma, colon, period or brackets")
            m = STOCK.search(line)
            if m:
                problems.append(f"{rel}:{n}: stock word {m.group(0)!r}")
            for rx in SECRETS:
                if rx.search(line):
                    problems.append(f"{rel}:{n}: looks like a secret")
    if problems:
        print("\n".join(problems))
        print(f"\n{len(problems)} problem(s)")
        return 1
    print("docs lint: clean")
    return 0


if __name__ == "__main__":
    sys.exit(main())
