#!/usr/bin/env bash
# Install the repo's git hooks into this clone (worktrees share them).
# Safe to re-run. pre-commit rustfmts staged
# Rust files and blocks personal data, commit-msg checks messages, pre-push
# checks everything about to be published.

set -euo pipefail

root=$(git rev-parse --show-toplevel)
hooks=$(git -C "$root" rev-parse --path-format=absolute --git-common-dir)/hooks
mkdir -p "$hooks"

for hook in pre-commit commit-msg pre-push; do
    target="$hooks/$hook"
    if [ -e "$target" ] && [ ! -L "$target" ]; then
        echo "Leaving $target alone: it is a file, not our symlink. Move it aside and re-run." >&2
        exit 1
    fi
    chmod +x "$root/scripts/$hook"
    ln -sf "$root/scripts/$hook" "$target"
    echo "$hook hook installed"
done
