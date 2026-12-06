#!/usr/bin/env bash
# Coverage guided fuzzing of everything that reads bytes or text from outside.
# Needs nightly Rust and cargo-fuzz (free, nothing to pay for). See docs/FUZZING.md.
#
#   ./scripts/fuzz.sh list                    the targets
#   ./scripts/fuzz.sh smoke [seconds]         every target, a few seconds each (CI uses 20)
#   ./scripts/fuzz.sh run <target> [seconds]  one target, default one hour
#   ./scripts/fuzz.sh all [seconds]           every target in turn, default ten minutes each
#   ./scripts/fuzz.sh replay <target> <file>  run one saved crash again
#   ./scripts/fuzz.sh keep <target>           print the corpus as small hex seeds, to copy into seeds/
#
# Work files (the growing corpus, crashes) live in $KIBIINA_FUZZ_DIR, never in the repository.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
crate="$root/crates/kibiina-fuzz"
work="${KIBIINA_FUZZ_DIR:-${TMPDIR:-/tmp}/kibiina-fuzz}"
rss="${KIBIINA_FUZZ_RSS_MB:-2048}"
cmd="${1:-help}"

# Name the target ourselves. A prebuilt cargo-fuzz (the CI one is) can default to a musl
# target, where the sanitizer will not build ("incompatible with statically linked libc").
host="$(rustc +nightly -vV 2>/dev/null | sed -n 's/^host: //p')"
host="${host:-x86_64-unknown-linux-gnu}"

targets() { (cd "$crate/fuzz/fuzz_targets" && ls | sed 's/\.rs$//'); }

need() {
    command -v cargo-fuzz >/dev/null 2>&1 || {
        echo "cargo-fuzz is missing: cargo install cargo-fuzz" >&2
        exit 1
    }
    cargo +nightly --version >/dev/null 2>&1 || {
        echo "nightly Rust is missing: rustup toolchain install nightly --profile minimal" >&2
        exit 1
    }
}

prepare() {
    # Seeds are small hex text in the repository. Make raw files from them, in the work folder.
    # One folder per run, so two runs at once do not delete each other's seeds.
    seed="$work/seed-$$"
    rm -rf "$seed"
    mkdir -p "$seed"
    trap 'rm -rf "$seed"' EXIT
    (cd "$root" && cargo run -q -p kibiina-fuzz --example seeds -- binary "$seed" >/dev/null)
}

one() {
    local t="$1" secs="$2" leaks=1
    # `hub_serve` keeps one hub alive between inputs, so its accept thread is still
    # running when the process ends. That is not a leak in the product.
    [ "$t" = hub_serve ] && leaks=0 && export ASAN_OPTIONS="${ASAN_OPTIONS:+$ASAN_OPTIONS:}detect_leaks=0"
    mkdir -p "$work/corpus/$t" "$work/artifacts/$t"
    echo "== $t: $secs s"
    (cd "$crate" && cargo +nightly fuzz run --target "$host" "$t" "$work/corpus/$t" "$seed/$t" \
        -- -artifact_prefix="$work/artifacts/$t/" \
        -max_total_time="$secs" -detect_leaks="$leaks" -rss_limit_mb="$rss" -timeout=10 -max_len=65536 -print_final_stats=0)
}

case "$cmd" in
list) targets ;;
smoke)
    need
    prepare
    for t in $(targets); do one "$t" "${2:-20}"; done
    ;;
run)
    need
    prepare
    one "${2:?target name}" "${3:-3600}"
    ;;
all)
    need
    prepare
    for t in $(targets); do one "$t" "${2:-600}"; done
    ;;
replay)
    need
    (cd "$crate" && cargo +nightly fuzz run --target "$host" "${2:?target}" "${3:?file}" -- -runs=1)
    ;;
keep)
    t="${2:?target name}"
    (cd "$root" && for f in "$work/corpus/$t"/*; do
        [ -f "$f" ] && [ "$(wc -c <"$f")" -le 400 ] && echo "$(basename "$f"): $(od -An -v -tx1 "$f" | tr -d ' \n')"
    done) || true
    ;;
*)
    sed -n '2,13p' "${BASH_SOURCE[0]}"
    ;;
esac
