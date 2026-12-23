#!/usr/bin/env python3
"""Checks the app's words and colours against the screen specs.

- en.json and lg.json hold the same keys with the same {placeholders}.
- Every key a screen spec names exists, and every key is used by a spec.
- No engine jargon in anything a person reads.
- The grey tokens keep their contrast.

Run with: python3 -I apps/strings/check.py
"""
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DESIGN = HERE.parent / "design"

PREFIXES = ("screen", "error", "attention", "step")
KEY = re.compile(r"^[a-z]+(\.[a-z0-9_]+)+$")
CODE_SPAN = re.compile(r"`([^`\n]+)`")
PLACEHOLDER = re.compile(r"\{([a-z_]+)\}")
JARGON = re.compile(
    r"\b(hub|seq|epoch|roster|noise|sync|syncs|synced|syncing|hash|payload|ciphertext)\b",
    re.IGNORECASE,
)
# Engine events that look like string keys.
EVENTS = {"attention.raised", "attention.cleared"}
# A wildcard this short would mark every error as used and hide dead ones.
TOO_WIDE = {"error", "attention", "screen"}


def expand(text):
    """`a.{b,c}_d` to `a.b_d`, `a.c_d`."""
    m = re.search(r"\{([a-z0-9_,]+)\}", text)
    if not m or "," not in m.group(1):
        return [text]
    out = []
    for part in m.group(1).split(","):
        out += expand(text[: m.start()] + part + text[m.end() :])
    return out


def spec_keys():
    exact, wild = {}, set()
    for path in sorted(DESIGN.rglob("*.md")):
        for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            for span in CODE_SPAN.findall(line):
                if span.split(".")[0] not in PREFIXES or span.startswith("screen.x."):
                    continue
                for key in expand(span):
                    if key.endswith(".*"):
                        wild.add(key[:-2])
                    elif KEY.match(key) and key not in EVENTS:
                        exact.setdefault(key, f"{path.relative_to(DESIGN)}:{n}")
    return exact, wild


def load(name):
    def no_twice(pairs):
        seen = {}
        for k, v in pairs:
            if k in seen:
                raise SystemExit(f"{name}: key written twice: {k}")
            seen[k] = v
        return seen

    text = (HERE / name).read_text(encoding="utf-8")
    data = json.loads(text, object_pairs_hook=no_twice)
    return {k: v for k, v in data.items() if not k.startswith("_")}


def luminance(colour):
    out = 0.0
    for i, weight in zip((1, 3, 5), (0.2126, 0.7152, 0.0722)):
        c = int(colour[i : i + 2], 16) / 255
        out += weight * (c / 12.92 if c <= 0.03928 else ((c + 0.055) / 1.055) ** 2.4)
    return out


def contrast(a, b):
    hi, lo = sorted((luminance(a), luminance(b)), reverse=True)
    return (hi + 0.05) / (lo + 0.05)


def check_tokens(problems):
    tokens = json.loads((DESIGN / "tokens.json").read_text(encoding="utf-8"))
    css = (DESIGN / "tokens.css").read_text(encoding="utf-8").lower()
    for theme, colours in tokens["colour"].items():
        for name, value in colours.items():
            r, g, b = value[1:3], value[3:5], value[5:7]
            if not r == g == b:
                problems.append(f"tokens {theme}.{name}: {value} is not a grey")
            if f"--kb-{name.replace('_', '-')}: {value.lower()};" not in css:
                problems.append(f"tokens.css lacks {theme}.{name} {value}")
        for fg, bg, least in tokens["contrast"]:
            got = contrast(colours[fg], colours[bg])
            if got < least:
                problems.append(
                    f"tokens {theme}: {fg} on {bg} is {got:.1f}, needs {least}"
                )


def main():
    problems = []
    en, lg = load("en.json"), load("lg.json")
    exact, wild = spec_keys()

    for k in sorted(set(en) - set(lg)):
        problems.append(f"lg.json lacks {k}")
    for k in sorted(set(lg) - set(en)):
        problems.append(f"en.json lacks {k}")
    for name, words in (("en.json", en), ("lg.json", lg)):
        for k, v in words.items():
            if not KEY.match(k) or k.split(".")[0] not in PREFIXES:
                problems.append(f"{name}: bad key {k}")
            if not v.strip():
                problems.append(f"{name}: {k} is empty")
            if "\u2014" in v or "\u2013" in v:
                problems.append(f"{name}: {k} has a long dash")
            if JARGON.search(PLACEHOLDER.sub("", v)):
                problems.append(f"{name}: {k} uses a word people should not see")
    for k in sorted(set(en) & set(lg)):
        if sorted(PLACEHOLDER.findall(en[k])) != sorted(PLACEHOLDER.findall(lg[k])):
            problems.append(f"{k}: placeholders differ between en and lg")

    for k, where in sorted(exact.items()):
        if k not in en:
            problems.append(f"{where}: no words for {k}")
    for k in sorted(en):
        used = k in exact or any(
            k.startswith(w + ".") for w in wild if w not in TOO_WIDE
        )
        if not used:
            problems.append(f"en.json: no screen spec uses {k}")

    check_tokens(problems)

    if problems:
        print("\n".join(problems))
        print(f"\n{len(problems)} problem(s)")
        return 1
    print(f"app words: clean ({len(en)} strings in two languages)")
    return 0


if __name__ == "__main__":
    if "--list" in sys.argv:
        print("\n".join(sorted(spec_keys()[0])))
        sys.exit(0)
    sys.exit(main())
