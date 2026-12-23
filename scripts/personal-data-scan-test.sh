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
# A publisher key file under any name: its first line gives it away.
printf 'kibiina-app-''key/3\nargon2id 262144 3 1\n' > notes.txt
git add notes.txt
LEAK="argon2id" expect_hit
git reset -q notes.txt; rm notes.txt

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

# CI runners ignore SIGPIPE. A long text with an early match must still be caught (it was once
# read as clean), and an empty denylist must not fill the log with broken pipe errors.
long="$(mktemp)"
{ printf 'the Zebra Farm owner\n'; awk 'BEGIN { for (i = 0; i < 20000; i++) print "a filler line of ordinary text" }'; } > "$long"
if out=$(trap '' PIPE; scan --text "$long" "$deny" 2>&1); then fail "a match in a long text passed with SIGPIPE ignored"; fi
cp "$long" long.md; git add long.md
if out=$(trap '' PIPE; scan "$deny" 2>&1); then fail "a match in a long file passed with SIGPIPE ignored"; fi
out=$(trap '' PIPE; scan 2>&1) || fail "expected clean without the denylist: $out"
case "$out" in *"Broken pipe"*) fail "the scan prints broken pipe errors";; esac
git reset -q long.md; rm long.md "$long"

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
git commit -qm photo
git rm -q photo.jpg && git commit -qm gone
expect_clean
LEAK="no-text" expect_hit --history
# Bypasses found in review. Each stays closed.
base_commit=$(git rev-parse HEAD)
rewind() { git reset -q --hard "$base_commit"; }
for name in "$(printf 'caf\303\251.jpg')" UPPER.JPG brand/png/rows.db; do
    mkdir -p "$(dirname "$name")"
    printf x > "$name"; git add -A; git commit -qm add
    LEAK="no-text" expect_hit
    LEAK="no-text" expect_hit --history
    rewind
done
printf '+25''6 700 123 456\n' > plus; git add plus; git commit -qm add; git rm -q plus; git commit -qm gone
LEAK="700 123" expect_hit --history
rewind
printf 'jerome''@corp.io\n' > mail; git add mail
LEAK="jerome" expect_hit --staged
git rm -qf mail
main_branch=$(git symbolic-ref --short HEAD)
git checkout -qb side; git commit -q --allow-empty -m side; git checkout -q "$main_branch"
git merge -q --no-ff --no-commit side; printf 'Zebra Farm\n' > merged; git add merged; git commit -qm merge
git rm -q merged; git commit -qm gone
LEAK="Zebra Farm" expect_hit --history "$deny"
rewind; git branch -qD side
git tag -a v0 -m "for Zebra Farm"
LEAK="Zebra Farm" expect_hit --history "$deny"
git tag -d v0 >/dev/null
printf '# Zebra Farm heading\n' > text
LEAK="Zebra Farm" expect_hit --text text "$deny"
rm -f text "$deny"

printf 'Zebra Farm\n' > "$work/names.deny"
printf 'a\0b' > rows.xlsx; git add rows.xlsx
LEAK="no-text" expect_hit --staged
git commit -qm sheet
LEAK="no-text" expect_hit
git rm -q rows.xlsx; git commit -qm gone
expect_clean
LEAK="no-text" expect_hit --history
rewind

echo '*.bin diff' > .gitattributes
printf 'a\0b' > forced.bin; git add -A
LEAK="no-text" expect_hit --staged
git rm -qf forced.bin .gitattributes
{ head -c 9000 /dev/zero | tr '\000' a; printf '\0 Zebra Farm\n'; } > late; git add late; git commit -qm late
LEAK="Zebra Farm" expect_hit "$work/names.deny"
git rm -q late; git commit -qm gone
LEAK="Zebra Farm" expect_hit --history "$work/names.deny"
rewind
: > "Zebra Farm.txt"; git add -A
LEAK="Zebra Farm" expect_hit --staged "$work/names.deny"
git commit -qm named
LEAK="Zebra Farm" expect_hit --history "$work/names.deny"
rewind
printf 'Zebra Farm\r\n' > "$work/crlf.deny"
printf 'Zebra Farm\n' > z; git add z
LEAK="Zebra Farm" expect_hit --staged "$work/crlf.deny"
git rm -qf z
mkdir 'q"d'; : > 'q"d/.env'; git add -A; git commit -qm quoted
LEAK="no-text" expect_hit --history
rewind

# Page media passes only with its exact bytes listed under its exact path.
mkdir -p site/media
printf 'a\0b' > site/media/pic.webp
git add -A
LEAK="no-text" expect_hit --staged
printf '%s  site/media/pic.webp\n' "$(shasum -a 256 < site/media/pic.webp | cut -d' ' -f1)" > site/media/SHA256SUMS
git add -A
expect_clean --staged
expect_clean
git commit -qm media
SCAN_REVS="$base_commit..HEAD" expect_clean --history
cp site/media/pic.webp site/media/other.webp; git add -A
LEAK="no-text" expect_hit --staged
git rm -qf site/media/other.webp
printf 'a\0c' > site/media/pic.webp; git add -A
LEAK="no-text" expect_hit --staged
LEAK="no-text" expect_hit
git commit -qm swapped; printf 'a\0b' > site/media/pic.webp; git add -A; git commit -qm restored
SCAN_REVS="$base_commit..HEAD" LEAK="no-text" expect_hit --history
rewind

python3 -I - "$root/scripts/claude-guard.py" <<'PY'
import runpy, sys
refused = runpy.run_path(sys.argv[1])["refused"]
for bad in ["git commit -m x --no-verify", "git commit -m wip -n", "git commit -nm x", "git push --no-verif", "git push --no-veri", "echo hi # note\ngit push -f", "git push \\\n -f", "git push --mirror",
            "git rebase --no-verify main", "/usr/bin/git push -f",
            "git push origin +main", "git push --force-with-lease", "git -c core.hooksPath=/dev/null commit"]:
    assert refused(bad), bad
for ok in ["grep -- --no-verify scripts/", "git commit -m 'add -n flag'", "git push origin x", "git log -n 3", "git commit -uno -m x", "git merge --no-verify-signatures x",
           "git commit -m x && head -n 1 f"]:
    assert not refused(ok), ok
PY
echo "personal-data-scan-test: ok"
