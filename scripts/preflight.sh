#!/usr/bin/env bash
# Run this before `git add`, `git commit` or `git push`, especially where the git
# hooks are not installed (a project thread, a fresh clone, a second worktree).
# It answers two questions without changing your index or your files:
#
#   1. If I ran `git add -A` now, would the personal-data scan refuse anything?
#      That catches a stray binary (a downloaded wheel, an archive, a database, a
#      photo) while it is still only a file on disk.
#   2. Do the commits I have not pushed yet pass the same scan?
#
# A pushed branch is public and every later run reads its whole history, so a
# stray binary that gets committed can only be cleared by deleting the branch.
# Finding it here costs nothing.
#
#   ./scripts/preflight.sh            both checks, then the id lint
#   ./scripts/preflight.sh --files    only the first check (fast)
set -euo pipefail

root="$(git rev-parse --show-toplevel)"
cd "$root"
DENYLIST="${KIBIINA_DENYLIST:-$HOME/.config/kibiina/denylist}"

files_only=0
case "${1:-}" in
  "") ;;
  --files) files_only=1 ;;
  *) echo "usage: scripts/preflight.sh [--files]" >&2; exit 2 ;;
esac

# Scan a scratch index that holds everything `git add -A` would stage, so the real
# index and the working files are left as they are.
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
real_index="$(git rev-parse --path-format=absolute --git-path index)"
if [ -f "$real_index" ]; then cp "$real_index" "$tmp/index"; fi

echo "== working tree: what 'git add -A' would stage"
GIT_INDEX_FILE="$tmp/index" git add -A
if ! GIT_INDEX_FILE="$tmp/index" bash scripts/personal-data-scan.sh --staged "$DENYLIST"; then
  cat >&2 <<'MSG'

preflight: stop. The files named above would be refused by the scan.
  Move or delete them (a download belongs outside the repository), or add the
  pattern to .gitignore. Do not commit them: a pushed branch cannot be cleaned.
MSG
  exit 1
fi

if [ "$files_only" = 1 ]; then
  echo "preflight: the working tree is clean for commit"
  exit 0
fi

echo "== commits not on origin/main"
if git rev-parse --verify --quiet origin/main >/dev/null; then
  SCAN_REVS="HEAD --not origin/main" bash scripts/personal-data-scan.sh --history "$DENYLIST"
else
  echo "(no origin/main here, so the commit check is skipped)"
fi

echo "== ids"
python3 -I scripts/lint-ids.py
echo "preflight: ok"
