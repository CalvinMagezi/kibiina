#!/usr/bin/env bash
# Self-test for personal-data-scan.sh: it must catch what it claims to catch,
# honour the benign shapes and the private denylist, and never print the
# matched text. Runs in a throwaway repository.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

cd "$work"
git init -q .
git config user.email "test@example.com"
git config user.name "test"
mkdir scripts
cp "$root/scripts/personal-data-scan.sh" "$root/scripts/personal-data-baseline.txt" scripts/
scan() { bash scripts/personal-data-scan.sh "$@"; }

fail() { echo "FAIL: $*" >&2; exit 1; }
expect_clean() { if ! out=$(scan "$@" 2>&1); then fail "expected clean: $out"; fi; }
expect_hit() {
    if out=$(scan "$@" 2>&1); then fail "expected a finding"; fi
    case "$out" in *"$LEAK"*) fail "scan printed the matched text";; esac
}

git add scripts && git commit -qm base
printf 'plain words, a placeholder /home/user/x and mail to hello@example.com\n' > ok.md
git add ok.md
expect_clean

# Baseline shapes. Each sample is assembled from two halves so this file does
# not itself match the patterns it tests.
for bad in \
    "see /Us""ers/someperson/projects" \
    "cd /ho""me/someperson/code" \
    "mail someone.real""@gmail.com" \
    "host box.tail1234.t""s.net" \
    "call +25""6 700 123 456" \
    "key gh""p_abcdefghijklmnopqrstuvwxyz0123456789" \
    "key AK""IAABCDEFGHIJKLMNOP" ; do
    printf '%s\n' "$bad" > bad.md
    git add bad.md
    LEAK="$(printf '%s' "$bad" | awk '{print $NF}')"
    expect_hit
    git reset -q bad.md; rm bad.md
done

# Private denylist: by file, and by environment variable.
printf 'the Zebra Farm owner\n' > named.md
git add named.md
expect_clean
deny="$(mktemp)"
printf 'Zebra Farm\n' > "$deny"
LEAK="Zebra Farm" expect_hit "$deny"
printf 'a zebra farm in lower case\n' > lower.md
git add lower.md
LEAK="zebra farm" expect_hit "$deny"
git reset -q lower.md; rm lower.md
if out=$(PERSONAL_DENYLIST='Zebra Farm' scan 2>&1); then fail "env denylist not applied"; fi

# The staged mode reads the index, not the working tree.
git reset -q named.md
printf 'Zebra Farm\n' > staged.md
git add staged.md
printf 'clean now\n' > staged.md
LEAK="Zebra Farm" expect_hit --staged "$deny"
git reset -q staged.md; rm staged.md named.md

# History mode sees a line that was added and later removed.
git add ok.md && git commit -qm second
printf 'Zebra Farm\n' > old.md
git add old.md && git commit -qm leak
git rm -q old.md && git commit -qm remove
expect_clean "$deny"
LEAK="Zebra Farm" expect_hit --history "$deny"
# Commit metadata and messages count as history.
mkdir meta && cd meta
git init -q .
git config user.email "test@example.com"
git config user.name "test"
cp -R ../scripts .
git add scripts && git commit -qm base
expect_clean --history
git commit -q --allow-empty -m "met the Zebra Farm owner"
LEAK="Zebra Farm" expect_hit --history "$deny"
git reset -q --hard HEAD~1
GIT_AUTHOR_EMAIL="someone.real""@gmail.com" git commit -q --allow-empty -m id
LEAK="someone.real""@gmail.com" expect_hit --history
printf 'about Zebra Farm\n' > msg
LEAK="Zebra Farm" expect_hit --message msg "$deny"
printf 'fine\n# Zebra Farm in a comment\n' > msg
expect_clean --message msg "$deny"

# Files the scan cannot read are refused.
printf 'x' > photo.jpg
git add photo.jpg
LEAK="no-text" expect_hit --staged
rm -f "$deny"
echo "personal-data-scan-test: ok"
