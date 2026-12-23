#!/usr/bin/env bash
# Fails when a tracked file (or, with --history, any line ever added) matches a
# personal-data pattern.
#
#   personal-data-scan.sh [--history | --staged | --message FILE | --text FILE] [EXTRA_DENYLIST_FILE]
#
# --staged scans the staged version of each added or changed file (the commit
# hook uses it). --history scans every line ever added, plus commit messages, author
# and committer identities and ref names, in every branch ($SCAN_REVS narrows the
# revisions). --message scans a commit message, --text any other text, comments included.
# Anything git sees as binary is refused outside brand assets, as are env, key
# and log files. Page media under site/media/ is allowed only when its SHA-256
# and path are listed in site/media/SHA256SUMS, so a person reviews every byte.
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
BLOCKED='\.(png|jpe?g|heic|heif|gif|webp|tiff?|bmp|mov|mp4|pdf|db|sqlite3?|circle|log|pem|key|p12|pfx|zip|gz)$|(^|/)(\.env(\..*)?|denylist)$'
BLOCKED_OK='^(brand/png/[^/]+|apps/hosting-probe/icon-[0-9]+)\.png$'
MEDIA='^site/media/[a-z0-9-]+\.(webp|jpg|mp4)$'
MEDIA_LIST=site/media/SHA256SUMS
# True when stdin holds the exact bytes the manifest lists for this path.
listed_media() {
    local sum
    [[ "$1" =~ $MEDIA ]] && [ -f "$MEDIA_LIST" ] || return 1
    sum=$(shasum -a 256) || die "shasum failed"
    grep -qxF -- "${sum%% *}  $1" "$MEDIA_LIST"
}
# Names arrive unquoted, and an extension in capitals is the same file type.
gitq() { git -c core.quotepath=off "$@"; }
blocked() {
    local rc=1
    shopt -s nocasematch
    if [[ "$1" =~ $BLOCKED ]] && ! [[ "$1" =~ $BLOCKED_OK ]]; then rc=0; fi
    shopt -u nocasematch
    return "$rc"
}
# The blob itself is read, so no .gitattributes entry or late NUL byte hides a binary.
has_nul() { [ "$(git cat-file blob "$1" | tr -dc '\000' | wc -c)" -gt 0 ]; }
# Reads "git --raw -z" records and prints "blob<TAB>path" for each added file.
raw_blobs() {
    local meta path sha mode
    while IFS= read -r -d '' meta; do
        meta="${meta#$'\n'}"
        [[ "$meta" == :* ]] || continue
        IFS= read -r -d '' path
        read -r _ mode _ sha _ <<< "$meta"
        case "$mode" in 000000 | 160000) continue ;; esac
        printf '%s\t%s\n' "$sha" "$path"
    done
}
# Prints why each "blob<TAB>path" line on stdin may not be committed.
refused_files() {
    local sha path
    while IFS=$'\t' read -r sha path; do
        if [[ "$path" =~ $MEDIA ]] && git cat-file blob "$sha" | listed_media "$path"; then
            continue
        fi
        if blocked "$path"; then
            echo "file type not allowed: $path"
        elif ! [[ "$path" =~ $BLOCKED_OK ]] && has_nul "$sha"; then
            echo "binary file not allowed: $path"
        fi
    done
}
# Line numbers of stdin that match either pattern list, with one engine for every mode.
match_lines() {
    local input="$work/input" rc
    cat > "$input"
    : > "$work/found"
    rc=0; grep -naEf "$base" "$input" >> "$work/found" || rc=$?
    [ "$rc" -le 1 ] || die "grep failed (status $rc)"
    rc=0; grep -naiEf "$extra" "$input" >> "$work/found" || rc=$?
    [ "$rc" -le 1 ] || die "grep failed (status $rc)"
    cut -d: -f1 "$work/found" | sort -n -u
}
message=""
comments=1
history=0
staged=0
case "${1:-}" in
    --history) history=1; shift ;;
    --staged) staged=1; shift ;;
    --message) message="${2:?--message needs a file}"; shift 2 ;;
    --text) message="${2:?--text needs a file}"; comments=0; shift 2 ;;
esac
EXTRA_FILE="${1:-${KIBIINA_DENYLIST:-}}"

die() { echo "personal-data-scan: $*" >&2; exit 2; }
[ -s "$BASELINE" ] || die "baseline $BASELINE missing"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Patterns only: skip comments, blanks and the "!" benign lines.
patterns() { tr -d '\r' < "$1" | grep -vE '^(#|!|%|[[:space:]]*$)' || [ $? -eq 1 ]; }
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
benign_re=$({ grep -E '^!' "$BASELINE" || [ $? -eq 1 ]; } | sed 's/^!//' | paste -sd'|' -)
[ -n "$benign_re" ] || benign_re='^$'
# A control character as the sed delimiter, so patterns may contain any printable character.
d=$'\001'
# "%" lines are benign only where a mailbox name starts, so a longer name is still found.
bounded_re=$({ grep -E '^%' "$BASELINE" || [ $? -eq 1 ]; } | sed 's/^%//' | paste -sd'|' -)
[ -n "$bounded_re" ] || bounded_re='^$'
strip_benign() {
    sed -E -e "s${d}(^\+?|[^A-Za-z0-9._%+'-])(${bounded_re})${d}\1${d}g" -e "s${d}(${benign_re})${d}${d}g"
}

if [ -n "$message" ]; then
    # Drop git's comment lines and the diff of a verbose commit.
    if [ "$comments" -eq 1 ]; then
        cleaned=$(sed -e '/^# -* >8 -*$/,$d' -e '/^#/d' "$message" | strip_benign)
    else
        cleaned=$(strip_benign < "$message")
    fi
    # A file, never a pipe: grep -q stops at the first match, and under pipefail the writer's
    # broken pipe would then be read as "no match" wherever SIGPIPE is ignored (CI runners).
    printf '%s\n' "$cleaned" > "$work/message"
    for pair in "$base:" "$extra:-i"; do
        rc=0
        grep -qE ${pair##*:} -f "${pair%:*}" "$work/message" || rc=$?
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
    {
        git log "${revs[@]}" --format='@@commit %h%n+%an <%ae>%n+%cn <%ce>%n%w(0,1,1)%B' | sed 's/^ /+ /'
        gitq log "${revs[@]}" -p --diff-merges=first-parent --text --no-textconv --no-ext-diff --no-color --format='@@commit %h' -U0
        printf '@@commit refs\n'
        if [ -z "${SCAN_REVS:-}" ]; then
            git for-each-ref --format='%(refname:short)%0a%(taggername) %(taggeremail)%0a%(contents)' | sed 's/^/+/'
        fi
        printf '@@commit names\n'
        gitq log "${revs[@]}" -m --no-renames --name-only --format= | sort -u | sed 's/^/+/'
    } | tr '\000' ' ' | strip_benign |
        awk -v labels="$work/labels" '
            /^@@commit / { commit = $2; file = "commit metadata"; header = 0; next }
            /^diff --git / { header = 1; next }
            /^@@ / { header = 0; next }
            header { if (/^\+\+\+ /) file = substr($0, 7); next }
            /^\+/ { print substr($0, 2); print file " (commit " commit ")" > labels }' > "$work/added"
    : >> "$work/labels"
    match_lines < "$work/added" > "$work/numbers"
    hits=$(awk 'NR == FNR { want[$1] = 1; next } FNR in want' "$work/numbers" "$work/labels" | sort -u)
    gitq log "${revs[@]}" -m --no-renames --raw --no-abbrev -z --format= | raw_blobs | sort -u > "$work/blobs"
    refused=$(refused_files < "$work/blobs")
    if [ -n "$refused" ]; then hits+="${hits:+$'\n'}$refused"; fi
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
    list() { git diff --cached --name-only -z --diff-filter=ACMRT -- . ':!Cargo.lock' ':!*.lock'; }
    content() { git show ":$1"; }
    against=HEAD
    git rev-parse -q --verify HEAD >/dev/null || against=$(git hash-object -t tree /dev/null)
else
    list() { git ls-files -z -- . ':!Cargo.lock' ':!*.lock'; }
    content() { cat -- "$1"; }
    # Compared with the empty tree, so every file in the index is listed.
    against=$(git hash-object -t tree /dev/null)
fi
git diff --cached --raw --no-abbrev -z --no-renames --diff-filter=AMT "$against" | raw_blobs > "$work/blobs"
refused=$(refused_files < "$work/blobs")
if [ -n "$refused" ]; then
    printf '%s\n' "$refused"
    hits=1
fi
# File names are published too.
gitq diff --cached --name-only --no-renames --diff-filter=AMT "$against" > "$work/names"
named=$(strip_benign < "$work/names" | match_lines | wc -l)
if [ "$named" -gt 0 ]; then
    echo "personal data in $((named)) file name(s)"
    hits=$((hits + 1))
fi

while IFS= read -r -d '' file; do
    if [ -f "$ALLOW" ] && grep -qxF -- "$file" "$ALLOW"; then continue; fi
    if [ "$staged" -eq 0 ] && [ ! -f "$file" ]; then continue; fi
    # Allowed brand images have no text to scan.
    if [[ "$file" =~ $BLOCKED_OK ]]; then continue; fi
    if [[ "$file" =~ $MEDIA ]] && content "$file" | listed_media "$file"; then continue; fi
    cleaned=$(content "$file" | tr '\000' ' ' | strip_benign)
    # grep: 0 = matches, 1 = none, 2+ = error. An empty denylist file matches nothing.
    a=""; b=""
    # A file again: grep does not read its input at all when the pattern list is empty, and a
    # pipe would then print "Broken pipe" for every tracked file.
    printf '%s\n' "$cleaned" > "$work/content"
    a=$(grep -nIEf "$base" "$work/content") || { rc=$?; [ "$rc" -eq 1 ] || die "grep failed on $file (status $rc)"; a=""; }
    b=$(grep -nIiEf "$extra" "$work/content") || { rc=$?; [ "$rc" -eq 1 ] || die "grep failed on $file (status $rc)"; b=""; }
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
