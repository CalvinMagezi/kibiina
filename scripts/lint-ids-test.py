#!/usr/bin/env python3
"""Self-test for lint-ids.py: it must catch the clashes it claims to catch and
pass a clean tree. Runs in throwaway folders. python3 -I scripts/lint-ids-test.py
"""
import importlib.util
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True  # a test must not leave files the scan would refuse
spec = importlib.util.spec_from_file_location("lint_ids", Path(__file__).resolve().parent / "lint-ids.py")
lint = importlib.util.module_from_spec(spec)
spec.loader.exec_module(lint)

GAPS = "# Gaps log\n"


def gap(ident, severity="low", status="open", text="what happened"):
    return f"# {ident}\n\n- Severity: {severity}\n- Status: {status}\n- Where decided: reading\n\n{text}\n"


GAP_FILES = {"G-001.md": gap("G-001"), "G-002.md": gap("G-002", "high", "fixed by ADR-0001")}
QS = "| # | Q |\n|---|---|\n| Q1 | one |\n| Q2 | two |\n"
INDEX = "| ADR | Title | Status |\n|-----|-------|--------|\n| 0001 | a | ok |\n| 0002 | b | ok |\n"


def tree(root, gaps=GAPS, qs=QS, index=INDEX, adrs=None, extra=None, gap_files=None):
    docs = Path(root, "docs")
    (docs / "adr").mkdir(parents=True)
    (docs / "gaps").mkdir()
    for name, text in (GAP_FILES if gap_files is None else gap_files).items():
        (docs / "gaps" / name).write_text(text)
    (docs / "GAPS.md").write_text(gaps)
    (docs / "OPEN_QUESTIONS.md").write_text(qs)
    (docs / "adr" / "README.md").write_text(index)
    for name, text in (adrs or {"0001-a.md": "# ADR-0001: A\n", "0002-b.md": "# ADR-0002: B\n"}).items():
        (docs / "adr" / name).write_text(text)
    for name, text in (extra or {}).items():
        Path(root, name).write_text(text)


class Lint(unittest.TestCase):
    def run_check(self, **kw):
        with tempfile.TemporaryDirectory() as d:
            tree(d, **kw)
            return lint.check(Path(d))

    def test_clean(self):
        self.assertEqual(self.run_check(), [])

    def test_gap_row_left_in_the_old_table(self):
        out = self.run_check(gaps=GAPS + "| G-002 | again |\n")
        self.assertEqual(len(out), 1)
        self.assertIn("docs/gaps/G-002.md", out[0])

    def test_gap_file_must_be_well_formed(self):
        for name, text, want in (
            ("G-003.md", gap("G-004"), "first line"),
            ("G-003.md", gap("G-003", severity="bad"), "severity"),
            ("G-003.md", gap("G-003", status="maybe"), "status"),
            ("G-003.md", gap("G-003", text=""), "says nothing"),
            ("G-003.md", "# G-003\n\ntext\n", "- Status"),
            ("notes.md", "x\n", "G-NNN.md"),
        ):
            with self.subTest(want=want):
                out = self.run_check(gap_files={**GAP_FILES, name: text})
                self.assertTrue(any(want in o for o in out), out)

    def test_duplicate_question(self):
        out = self.run_check(qs=QS + "| Q1 | again |\n")
        self.assertTrue(any("Q1" in o for o in out))

    def test_mirror_row_is_fine_but_unknown_row_is_not(self):
        self.assertEqual(self.run_check(extra={"docs/ESTATE.md": "| Q1 | context |\n"}), [])
        out = self.run_check(extra={"docs/ESTATE.md": "| Q9 | invented |\n"})
        self.assertTrue(any("Q9" in o and "not in" in o for o in out))

    def test_two_files_claim_one_gap(self):
        out = self.run_check(extra={"docs/A.md": "| G-001 | x |\n", "docs/B.md": "| G-001 | y |\n"})
        self.assertTrue(any("also defined" in o for o in out))

    def test_duplicate_adr_number(self):
        out = self.run_check(adrs={"0001-a.md": "# ADR-0001: A\n", "0002-b.md": "# ADR-0002: B\n", "0002-c.md": "# ADR-0002: C\n"})
        self.assertTrue(any("number 0002" in o for o in out))

    def test_title_must_match_file(self):
        out = self.run_check(adrs={"0001-a.md": "# ADR-0003: A\n", "0002-b.md": "# ADR-0002: B\n"})
        self.assertTrue(any("title says ADR-0003" in o for o in out))

    def test_bad_name_and_missing_heading(self):
        out = self.run_check(adrs={"0001-a.md": "# ADR-0001: A\n", "0002-b.md": "no heading\n", "notes.md": "x\n"})
        self.assertTrue(any("notes.md" in o for o in out))
        self.assertTrue(any("0002-b.md:1" in o for o in out))

    def test_index_must_match_files(self):
        out = self.run_check(index=INDEX.replace("| 0002 | b | ok |\n", "| 0003 | c | ok |\n"))
        self.assertTrue(any("0002" in o and "not in the index" in o for o in out))
        self.assertTrue(any("0003" in o and "no file" in o for o in out))

    def test_duplicate_index_row(self):
        out = self.run_check(index=INDEX + "| 0001 | again | ok |\n")
        self.assertTrue(any("ADR 0001" in o for o in out))


if __name__ == "__main__":
    unittest.main(verbosity=1)
