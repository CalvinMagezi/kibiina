#!/usr/bin/env python3
"""Claude Code PreToolUse hook: refuse commands that skip hooks or force push. Best effort."""
import json
import re
import shlex
import sys


def refused(command):
    if re.search(r"core\.hookspath", command, re.IGNORECASE):
        return True
    lexer = shlex.shlex(command.replace("\\\n", " ").replace("\n", " ; "), posix=True, punctuation_chars=True)
    lexer.whitespace_split = True
    lexer.commenters = ""
    try:
        words = list(lexer)
    except ValueError:
        return "--no-veri" in command
    verb, seen_git = None, False
    for word in words:
        if word and set(word) <= set(";&|()"):
            verb, seen_git = None, False
        elif word.rsplit("/", 1)[-1] == "git":
            seen_git = True
        elif seen_git and verb is None and word in ("commit", "push", "merge", "rebase", "pull", "am"):
            verb = word
        elif verb and word.startswith("--no-veri") and word != "--no-verify-signatures":
            return True
        elif verb == "commit" and re.match(r"-[a-ln-tv-z]*n", word):
            return True
        elif verb == "push" and (word.startswith(("--force", "--mirror", "+")) or re.match(r"-[a-z]*f", word)):
            return True
    return False


if __name__ == "__main__":
    if refused(json.load(sys.stdin).get("tool_input", {}).get("command", "")):
        print("Blocked: this repository is public. Do not skip hooks or force push.", file=sys.stderr)
        sys.exit(2)
