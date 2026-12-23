#!/usr/bin/env python3
"""Number lint: gap ids (G-nnn), question ids (Qnn) and ADR numbers must be unique.

Two branches that each take "the next number" collide when both merge. Git sees
no conflict when the lines or file names differ, so the clash sits in main until
a person reads it. This check fails the pull request that makes the clash. CI checks out
the pull request merged into its base, so the second branch to land is the one
that fails, and its author renumbers.

What it checks:
  * docs/gaps/G-nnn.md: one file per gap. The name matches the heading, and the
    file has its severity, status, where-decided line and some text.
  * docs/GAPS.md: holds no gap rows. A row there is a gap that has no file.
  * docs/OPEN_QUESTIONS.md: no two table rows share a Qnn.
  * Another Markdown file may repeat a gap or question row for context, but the
    number must exist in the log, and two other files may not claim one number.
  * docs/adr/NNNN-slug.md: no two files share a number, the file's first line
    says the same number, and docs/adr/README.md lists each file once and lists
    nothing that has no file.

Run with: python3 -I scripts/lint-ids.py [--root DIR]
"""
import re
import sys
from collections import defaultdict
from pathlib import Path

SKIP_DIRS = {"target", ".git", "node_modules", "spike"}
GAP_ROW = re.compile(r"^\|\s*(G-\d+)\s*\|")
Q_ROW = re.compile(r"^\|\s*(Q\d+)\s*\|")
ADR_FILE = re.compile(r"^(\d{4})-[a-z0-9][a-z0-9-]*\.md$")
ADR_HEAD = re.compile(r"^#\s*ADR-(\d{4})\b")
ADR_INDEX_ROW = re.compile(r"^\|\s*(\d{4})\s*\|")
GAP_FILE = re.compile(r"^(G-\d{3,})\.md$")
GAP_FIELDS = ("Severity", "Status", "Where decided")
SEVERITY = ("blocker", "high", "medium", "low")
STATUS = ("open", "decided", "narrowed", "partly fixed", "fixed", "accepted", "closed", "duplicate")


def rows(path, pattern):
    """Yield (id, line number) for each table row in path that matches pattern."""
    for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        m = pattern.match(line)
        if m:
            yield m.group(1), n


def duplicates(found, rel, what):
    where = defaultdict(list)
    for ident, n in found:
        where[ident].append(n)
    return [
        f"{rel}: {what} {ident} is used on lines {', '.join(map(str, lines))}"
        for ident, lines in sorted(where.items())
        if len(lines) > 1
    ]


def markdown_files(root):
    for p in sorted(root.rglob("*.md")):
        if not any(part in SKIP_DIRS for part in p.relative_to(root).parts):
            yield p


def check_gap_files(root):
    """Return the set of gap ids that have a file, and what is wrong with the files."""
    known, problems = set(), []
    for p in sorted((root / "docs" / "gaps").glob("*.md")):
        rel = f"docs/gaps/{p.name}"
        m = GAP_FILE.match(p.name)
        if not m:
            problems.append(f"{rel}: name must be G-NNN.md")
            continue
        ident = m.group(1)
        known.add(ident)
        lines = p.read_text(encoding="utf-8").splitlines()
        if lines[:1] != [f"# {ident}"]:
            problems.append(f"{rel}:1: first line must be '# {ident}'")
        fields, text = {}, False
        for line in lines[1:]:
            f = re.match(r"^- ([A-Za-z ]+):\s*(.*?)\s*$", line)
            if f and f.group(1) in GAP_FIELDS and not text:
                fields[f.group(1)] = f.group(2)
            elif line.strip():
                text = True
        for name in GAP_FIELDS:
            if not fields.get(name):
                problems.append(f"{rel}: needs a line '- {name}: ...'")
        if fields.get("Severity") and not fields["Severity"].startswith(SEVERITY):
            problems.append(f"{rel}: severity must start with one of {', '.join(SEVERITY)}")
        if fields.get("Status") and not fields["Status"].startswith(STATUS):
            problems.append(f"{rel}: status must start with one of {', '.join(STATUS)}")
        if not text:
            problems.append(f"{rel}: says nothing about the gap")
    return known, problems


def check(root):
    problems = []
    gaps = root / "docs" / "GAPS.md"
    questions = root / "docs" / "OPEN_QUESTIONS.md"

    gap_ids, found = check_gap_files(root)
    problems += found
    if gaps.exists():
        for ident, n in rows(gaps, GAP_ROW):
            problems.append(f"docs/GAPS.md:{n}: {ident} has a row here; put it in docs/gaps/{ident}.md")
    if questions.exists():
        problems += duplicates(rows(questions, Q_ROW), "docs/OPEN_QUESTIONS.md", "question")

    # The logs have one home each. Another file may repeat a row for context (the estate
    # page lists Q22 to Q25), but the number must exist in the log, and two other files
    # may not both claim one number.
    question_ids = {i for i, _ in rows(questions, Q_ROW)} if questions.exists() else set()
    for home, pattern, label, log_name, known in (
        (gaps, GAP_ROW, "gap", "docs/gaps/", gap_ids),
        (questions, Q_ROW, "question", "docs/OPEN_QUESTIONS.md", question_ids),
    ):
        seen = {}
        for p in markdown_files(root):
            if p == home:
                continue
            rel = str(p.relative_to(root))
            for ident, n in rows(p, pattern):
                if ident not in known:
                    problems.append(f"{rel}:{n}: defines {label} {ident}, which is not in {log_name}")
                elif ident in seen and seen[ident][0] != rel:
                    problems.append(f"{rel}:{n}: {label} {ident} is also defined in {seen[ident][0]}:{seen[ident][1]}")
                seen.setdefault(ident, (rel, n))

    adr_dir = root / "docs" / "adr"
    if adr_dir.is_dir():
        by_number = defaultdict(list)
        for p in sorted(adr_dir.glob("*.md")):
            if p.name == "README.md":
                continue
            m = ADR_FILE.match(p.name)
            if not m:
                problems.append(f"docs/adr/{p.name}: name must be NNNN-short-words.md")
                continue
            number = m.group(1)
            by_number[number].append(p.name)
            first = p.read_text(encoding="utf-8").splitlines()[:1]
            head = ADR_HEAD.match(first[0]) if first else None
            if not head:
                problems.append(f"docs/adr/{p.name}:1: first line must start with '# ADR-{number}'")
            elif head.group(1) != number:
                problems.append(f"docs/adr/{p.name}:1: title says ADR-{head.group(1)} but the file is number {number}")
        for number, names in sorted(by_number.items()):
            if len(names) > 1:
                problems.append(f"docs/adr: ADR number {number} is used by {', '.join(names)}")

        readme = adr_dir / "README.md"
        if readme.exists():
            listed = list(rows(readme, ADR_INDEX_ROW))
            problems += duplicates(listed, "docs/adr/README.md", "ADR")
            listed_numbers = {i for i, _ in listed}
            for number in sorted(set(by_number) - listed_numbers):
                problems.append(f"docs/adr/README.md: ADR {number} ({by_number[number][0]}) is not in the index")
            for number in sorted(listed_numbers - set(by_number)):
                problems.append(f"docs/adr/README.md: lists ADR {number} but there is no file for it")
    return problems


def main(argv):
    root = Path(__file__).resolve().parent.parent
    if len(argv) == 3 and argv[1] == "--root":
        root = Path(argv[2]).resolve()
    elif len(argv) != 1:
        print(__doc__)
        return 2
    problems = check(root)
    if problems:
        print("\n".join(problems))
        print(
            f"\n{len(problems)} problem(s). Two branches took the same number: the one that "
            "merges second renumbers (and every reference to the new number)."
        )
        return 1
    print("ids lint: clean")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
