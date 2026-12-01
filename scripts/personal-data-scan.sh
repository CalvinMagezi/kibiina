#!/usr/bin/env bash
# Fails when a tracked file (or, with --history, any line ever added) matches a
# personal-data pattern.
#
#   personal-data-scan.sh [--history | --staged] [EXTRA_DENYLIST_FILE]
#
# --staged scans the staged version of each added or changed file (the commit
# hook uses it). --history scans every line ever added, in every branch.
#
# Patterns: the in-repo baseline (scripts/personal-data-baseline.txt), plus an
# optional extra denylist (extended regexes, one per line) from the file
# argument or $KIBIINA_DENYLIST, plus the PERSONAL_DENYLIST environment
# variable. The extra lists live outside the repo so they never ship. Paths in
# .personal-data-allow (one per line) are skipped in the working-tree scan.
# Denylist matching ignores case. Output names files and line numbers only, never the matched text. Any tool
# error (grep status 2 or above, sed or git failure) fails the scan.
set -euo pipefail
export LC_ALL=C

BASELINE="${PERSONAL_BASELINE:-scripts/personal-data-baseline.txt}"
ALLOW=".personal-data-allow"
history=0
staged=0
case "${1:-}" in
    --history) history=1; shift ;;
    --staged) staged=1; shift ;;
esac
EXTRA_FILE="${1:-${KIBIINA_DENYLIST:-}}"

die() { echo "personal-data-scan: $*" >&2; exit 2; }
[ -s "$BASELINE" ] || die "baseline $BASELINE missing"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
deny="$work/deny"

# Patterns only: skip comments, blanks and the "!" benign lines.
patterns() { grep -vE '^(#|!|[[:space:]]*$)' "$1" || [ $? -eq 1 ]; }
# Baseline patterns match as written (secret shapes are case sensitive). The
# private denylist (names, places) matches ignoring case.
base="$work/base"
extra="$work/extra"
patterns "$BASELINE" > "$base"
{
    if [ -n "$EXTRA_FILE" ] && [ -s "$EXTRA_FILE" ]; then patterns "$EXTRA_FILE"; fi
    if [ -n "${PERSONAL_DENYLIST:-}" ]; then printf '%s\n' "$PERSONAL_DENYLIST" | patterns /dev/stdin; fi
} > "$extra"
[ -s "$base" ] || die "no patterns loaded"
# One file for awk: a letter says how each pattern matches.
{ sed 's/^/B/' "$base"; sed 's/^/X/' "$extra"; } > "$deny"

benign_re=$({ grep -E '^!' "$BASELINE" || [ $? -eq 1 ]; } | sed 's/^!//' | paste -sd'|' -)
[ -n "$benign_re" ] || benign_re='^$'
# A control character as the sed delimiter, so patterns may contain any printable character.
d=$'\001'
strip_benign() { sed -E "s${d}(${benign_re})${d}${d}g"; }

if [ "$history" -eq 1 ]; then
    # Added lines only, attributed to the commit and file they were added in.
    hits=$(git log --all --no-merges -p --no-color --format='@@commit %h' -U0 | strip_benign |
        awk -v denyfile="$deny" '
            BEGIN { while ((getline l < denyfile) > 0) { kind[++n] = substr(l, 1, 1); pats[n] = substr(l, 2); if (kind[n] == "X") pats[n] = tolower(pats[n]) } }
            /^@@commit / { commit = $2; next }
            /^\+\+\+ b\// { file = substr($0, 7); next }
            /^\+[^+]/ || /^\+$/ {
                for (i = 1; i <= n; i++) if ((kind[i] == "B" ? $0 : tolower($0)) ~ pats[i]) { seen[file " (commit " commit ")"] = 1; break }
            }
            END { for (k in seen) print k }' | sort)
    if [ -n "$hits" ]; then
        printf 'personal data added in history:\n%s\n' "$hits"
        echo "personal-data-scan: history matches" >&2
        exit 1
    fi
    echo "personal-data-scan: history clean"
    exit 0
fi

hits=0
if [ "$staged" -eq 1 ]; then
    list() { git diff --cached --name-only --diff-filter=ACMR -- . ':!Cargo.lock' ':!*.lock' ':!*.png' ':!*.jpg' ':!*.ico'; }
    content() { git show ":$1"; }
else
    list() { git ls-files -- . ':!Cargo.lock' ':!*.lock' ':!*.png' ':!*.jpg' ':!*.ico'; }
    content() { cat -- "$1"; }
fi
while IFS= read -r file; do
    if [ -f "$ALLOW" ] && grep -qxF -- "$file" "$ALLOW"; then continue; fi
    if [ "$staged" -eq 0 ] && [ ! -f "$file" ]; then continue; fi
    cleaned=$(content "$file" | strip_benign)
    # grep: 0 = matches, 1 = none, 2+ = error. An empty denylist file matches nothing.
    a=""; b=""
    a=$(printf '%s\n' "$cleaned" | grep -nIEf "$base") || { rc=$?; [ "$rc" -eq 1 ] || die "grep failed on $file (status $rc)"; a=""; }
    b=$(printf '%s\n' "$cleaned" | grep -nIiEf "$extra") || { rc=$?; [ "$rc" -eq 1 ] || die "grep failed on $file (status $rc)"; b=""; }
    lines=$(printf '%s\n%s\n' "$a" "$b" | cut -d: -f1 | grep -v '^$' | sort -n | uniq | paste -sd, - || true)
    if [ -n "$lines" ]; then
        echo "personal data in $file (lines $lines)"
        hits=$((hits + 1))
    fi
done < <(list)

if [ "$hits" -gt 0 ]; then
    echo "personal-data-scan: $hits file(s) match" >&2
    exit 1
fi
echo "personal-data-scan: clean"
