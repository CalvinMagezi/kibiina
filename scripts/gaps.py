#!/usr/bin/env python3
"""Print the gaps log (docs/gaps/G-NNN.md) as one table.

python3 -I scripts/gaps.py [--open] [--severity blocker|high|medium|low]
"""
import argparse
import re
import sys
from pathlib import Path

NAME = re.compile(r"^(G-\d{3,})\.md$")
FIELD = re.compile(r"^- (Severity|Status|Where decided): (.*\S)\s*$")


def read(path):
    """Return the fields of one gap file. Missing fields are left out."""
    lines = path.read_text(encoding="utf-8").splitlines()
    gap = {"head": lines[0] if lines else ""}
    body = []
    for line in lines[1:]:
        m = FIELD.match(line)
        if m and not body:
            gap[m.group(1)] = m.group(2)
        elif line.strip() or body:
            body.append(line)
    gap["Gap"] = " ".join(part.strip() for part in body if part.strip())
    return gap


def gap_files(root):
    """Yield (id, path) for every gap file, in number order."""
    found = []
    for p in (root / "docs" / "gaps").glob("*.md"):
        m = NAME.match(p.name)
        if m:
            found.append((int(m.group(1)[2:]), m.group(1), p))
    for _, ident, p in sorted(found):
        yield ident, p


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--open", action="store_true", help="open, narrowed and partly fixed only")
    ap.add_argument("--severity", choices=["blocker", "high", "medium", "low"])
    args = ap.parse_args(argv)
    print("| ID | Gap | Severity | Status | Where decided |")
    print("|----|-----|----------|--------|---------------|")
    for ident, p in gap_files(Path(__file__).resolve().parent.parent):
        g = read(p)
        if args.open and not g.get("Status", "").startswith(("open", "narrowed", "partly")):
            continue
        if args.severity and not g.get("Severity", "").startswith(args.severity):
            continue
        cells = [ident] + [g.get(k, "").replace("|", "\\|") for k in ("Gap", "Severity", "Status", "Where decided")]
        print("| " + " | ".join(cells) + " |")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except BrokenPipeError:
        sys.exit(0)
