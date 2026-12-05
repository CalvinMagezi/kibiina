#!/usr/bin/env bash
# Install the repo's git hooks into this clone (worktrees share them).
# Safe to re-run. pre-commit rustfmts staged
# Rust files and blocks personal data, commit-msg checks messages, pre-push
# checks everything about to be published.

set -euo pipefail

root=$(git rev-parse --show-toplevel)
hooks=$(git -C "$root" rev-parse --path-format=absolute --git-common-dir)/hooks
mkdir -p "$hooks"

# A wrapper, not a symlink: a removed worktree must not leave a hook git silently skips.
marker="# kibiina hook"
for hook in pre-commit commit-msg pre-push; do
    target="$hooks/$hook"
    if [ -e "$target" ] && [ ! -L "$target" ] && ! grep -qxF "$marker" "$target"; then
        echo "Leaving $target alone: it is not ours. Move it aside and re-run." >&2
        exit 1
    fi
    rm -f "$target"
    printf '#!/bin/sh\n%s\nexec bash "$(git rev-parse --show-toplevel)/scripts/%s" "$@"\n' "$marker" "$hook" > "$target"
    chmod +x "$target"
    echo "$hook hook installed"
done
