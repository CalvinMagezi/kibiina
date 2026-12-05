#!/usr/bin/env bash
# Fails when a tracked file (or, with --history, any line ever added) matches a
# personal-data pattern.
#
#   personal-data-scan.sh [--history | --staged | --message FILE] [EXTRA_DENYLIST_FILE]
#
# --staged scans the staged version of each added or changed file (the commit
# hook uses it). --history scans every line ever added, plus commit messages, author
# and committer identities and ref names, in every branch ($SCAN_REVS narrows the
# revisions). --message scans one text file (a commit message or PR text).
# Photos, databases, bundles and key files are refused outside brand assets.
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
ALLOW="${PERSONAL_ALLOW:-.personal-data-allow}"
# File types the text scan cannot read, so they may not be committed at all.
BLOCKED='\.(png|jpe?g|heic|gif|webp|pdf|db|sqlite3?|circle|log|pem|key|p12|pfx|zip|gz)$|(^|/)(\.env(\..*)?|denylist)$'
BLOCKED_OK='^(brand/png/|apps/hosting-probe/icon-[0-9]+\.png$)'
message=""
history=0
staged=0
case "${1:-}" in
    --history) history=1; shift ;;
    --staged) staged=1; shift ;;
    --message) message="${2:?--message needs a file}"; shift 2 ;;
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

if [ -n "$message" ]; then
    # Drop git's comment lines and the diff of a verbose commit.
    cleaned=$(sed -e '/^# -* >8 -*$/,$d' -e '/^#/d' "$message" | strip_benign)
    for pair in "$base:" "$extra:-i"; do
        rc=0
        printf '%s\n' "$cleaned" | grep -qE ${pair##*:} -f "${pair%:*}" || rc=$?
        [ "$rc" -le 1 ] || die "grep failed on the message (status $rc)"
        if [ "$rc" -eq 0 ]; then echo "personal-data-scan: the message matches" >&2; exit 1; fi
    done
    echo "personal-data-scan: message clean"
    exit 0
fi

if [ "$history" -eq 1 ]; then
    # Added lines only, attributed to the commit and file they were added in.
    # SCAN_REVS is split on purpose: it holds several git revision arguments.
    read -r -a revs <<< "${SCAN_REVS:---all}"
    hits=$({
        git log "${revs[@]}" --format='@@commit %h%n+++ b/commit-metadata%n+%an <%ae>%n+%cn <%ce>%n%w(0,1,1)%B' | sed 's/^ /+ /'
        git log "${revs[@]}" --no-merges -p --no-color --format='@@commit %h' -U0
        printf '@@commit -\n+++ b/ref-names\n'
        if [ -z "${SCAN_REVS:-}" ]; then git for-each-ref --format='+%(refname:short)'; fi
        } | strip_benign |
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
    list() { git diff --cached --name-only --diff-filter=ACMR -- . ':!Cargo.lock' ':!*.lock'; }
    content() { git show ":$1"; }
else
    list() { git ls-files -- . ':!Cargo.lock' ':!*.lock'; }
    content() { cat -- "$1"; }
fi
while IFS= read -r file; do
    if [ -f "$ALLOW" ] && grep -qxF -- "$file" "$ALLOW"; then continue; fi
    if [ "$staged" -eq 0 ] && [ ! -f "$file" ]; then continue; fi
    if [[ "$file" =~ $BLOCKED ]] && ! [[ "$file" =~ $BLOCKED_OK ]]; then
        echo "file type not allowed: $file"
        hits=$((hits + 1))
        continue
    fi
    # Allowed brand images have no text to scan.
    if [[ "$file" =~ $BLOCKED_OK ]]; then continue; fi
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
