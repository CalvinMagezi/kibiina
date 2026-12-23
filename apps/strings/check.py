#!/usr/bin/env python3
"""Checks the app's words and colours against the specs and the engine contract.

- en.json and lg.json hold the same keys with the same {placeholders}.
- Every key a screen spec names exists, and every screen key is used by a spec.
- Every error, attention and step code of the engine contract has words, and no
  words exist for a code that is not in it.
- Every engine command and event a spec names is in the contract.
- No engine jargon in anything a person reads.
- The tokens use brand colours only and keep their contrast.

Run with: python3 -I apps/strings/check.py
"""
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DESIGN = HERE.parent / "design"
CONTRACT = HERE.parent.parent / "docs" / "app" / "ENGINE_CONTRACT.md"

PREFIXES = ("screen", "error", "attention", "step", "skip", "check", "fix")
FILE_NAME = re.compile(r"\.(py|md|json|css|svg|sh)$")
KEY = re.compile(r"^[a-z]+(\.[a-z0-9_]+)+$")
CODE_SPAN = re.compile(r"`([^`\n]+)`")
PLACEHOLDER = re.compile(r"\{([a-z_]+)\}")
JARGON = re.compile(
    r"\b(hub|seq|epoch|roster|noise|sync|syncs|synced|syncing|hash|payload|ciphertext)\b",
    re.IGNORECASE,
)
# Engine events that look like string keys.
EVENTS = {"attention.raised", "attention.cleared"}


def expand(text):
    """`a.{b,c}_d` to `a.b_d`, `a.c_d`."""
    m = re.search(r"\{([a-z0-9_.]+(,[a-z0-9_.]+)+)\}", text)
    if not m:
        return [text]
    out = []
    for part in m.group(1).split(","):
        out += expand(text[: m.start()] + part + text[m.end() :])
    return out


def contract():
    """Names and codes, read from the generated tables of the contract."""
    text = CONTRACT.read_text(encoding="utf-8").split("<!-- begin generated", 1)[1]

    def section(title):
        return text.split(f"\n## {title}\n", 1)[1].split("\n## ", 1)[0]

    errors = {}
    for line in section("Error codes").splitlines():
        m = re.match(r"- `([a-z_.]+)`:(.*)", line)
        if m:
            _, _, carries = m.group(2).partition("Carries ")
            errors[m.group(1)] = set(re.findall(r"`([a-z_]+)`", carries))
    return {
        "calls": set(re.findall(r"^### `([a-z_.]+)`", section("Commands"), re.M))
        | set(re.findall(r"^- `([a-z_.]+)`:", section("Events"), re.M)),
        "error": errors,
        "attention": set(re.findall(r"`([a-z_]+)`", section("Attention codes"))),
        "step": set(re.findall(r"`([a-z_]+)`", section("Progress steps"))),
        "skip": set(re.findall(r"`([a-z_]+)`", section("Why a file was left out"))),
        "check": set(re.findall(r"`([a-z_]+)`", section("Doctor checks"))),
        "fix": set(re.findall(r"`([a-z_]+)`", section("Doctor fixes"))),
    }


def spec_names():
    """Every backticked name in the specs: string keys, wildcards and the rest."""
    keys, wild, other = {}, set(), {}
    for path in sorted(DESIGN.rglob("*.md")):
        for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            where = f"{path.relative_to(DESIGN)}:{n}"
            for span in CODE_SPAN.findall(line):
                if span.startswith("screen.x."):
                    continue
                for name in expand(span):
                    if FILE_NAME.search(name):
                        continue
                    if name.split(".")[0] not in PREFIXES or name in EVENTS:
                        if KEY.match(name):
                            other.setdefault(name, where)
                    elif name.endswith(".*"):
                        wild.add(name[:-2])
                    elif KEY.match(name):
                        keys.setdefault(name, where)
    return keys, wild, other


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
    brand = (HERE.parent.parent / "brand" / "tokens.css").read_text(encoding="utf-8").lower()
    known = set(re.findall(r"#[0-9a-f]{6}\b", brand))
    for theme, colours in tokens["colour"].items():
        for name, value in colours.items():
            if value.lower() not in known:
                problems.append(
                    f"tokens {theme}.{name}: {value} is not in brand/tokens.css"
                )
            if f"--kb-{name.replace('_', '-')}: {value.lower()};" not in css:
                problems.append(f"tokens.css lacks {theme}.{name} {value}")
        for fg, bg, least in tokens["contrast"]:
            got = contrast(colours[fg], colours[bg])
            if got < least:
                problems.append(
                    f"tokens {theme}: {fg} on {bg} is {got:.1f}, needs {least}"
                )


def check_computer(en, problems):
    """The desktop app's replacements, where "phone" would be wrong."""
    ce, cl = load("computer.en.json"), load("computer.lg.json")
    for k in sorted(set(ce) ^ set(cl)):
        problems.append(f"computer.*.json: {k} is in one language only")
    for name, words in (("computer.en.json", ce), ("computer.lg.json", cl)):
        for k, v in words.items():
            if k not in en:
                problems.append(f"{name}: {k} replaces nothing in en.json")
                continue
            if sorted(PLACEHOLDER.findall(v)) != sorted(PLACEHOLDER.findall(en[k])):
                problems.append(f"{name}: {k} has other placeholders than en.json")
            if not v.strip() or "\u2014" in v or "\u2013" in v or JARGON.search(PLACEHOLDER.sub("", v)):
                problems.append(f"{name}: {k} is empty or uses words people should not see")


def main():
    problems = []
    en, lg = load("en.json"), load("lg.json")
    keys, wild, other = spec_names()
    engine = contract()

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

    for k, where in sorted(keys.items()):
        if k not in en:
            problems.append(f"{where}: no words for {k}")
    for prefix in ("error", "attention", "step", "skip", "check", "fix"):
        for code in sorted(engine[prefix]):
            if f"{prefix}.{code}" not in en:
                problems.append(f"en.json lacks {prefix}.{code} from the engine contract")
        for k in sorted(en):
            top, _, code = k.partition(".")
            if top == prefix and code not in engine[prefix]:
                problems.append(f"en.json: {k} is not a code of the engine contract")
    for code, params in engine["error"].items():
        for extra in set(PLACEHOLDER.findall(en.get(f"error.{code}", ""))) - params:
            problems.append(f"error.{code}: the engine does not send {{{extra}}}")
    for k in sorted(en):
        used = k in keys or any(k.startswith(w + ".") for w in wild)
        if k.startswith("screen.") and not used:
            problems.append(f"en.json: no screen spec uses {k}")

    spaces = {c.split(".")[0] for c in engine["calls"]}
    for name, where in sorted(other.items()):
        if name.split(".")[0] in spaces and name not in engine["calls"] | set(engine["error"]):
            problems.append(f"{where}: {name} is not in the engine contract")

    check_computer(en, problems)
    check_tokens(problems)

    if problems:
        print("\n".join(problems))
        print(f"\n{len(problems)} problem(s)")
        return 1
    print(f"app words: clean ({len(en)} strings in two languages)")
    return 0


if __name__ == "__main__":
    if "--list" in sys.argv:
        print("\n".join(sorted(spec_names()[0])))
        sys.exit(0)
    sys.exit(main())
