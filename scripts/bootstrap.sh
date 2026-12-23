#!/bin/sh
# Get the `kibiina` command onto this machine with one line, whatever it has
# or lacks. It tells you what it is about to do, never uses root, and changes
# nothing outside your home folder except what you say yes to.
#
#   curl -fsSL https://raw.githubusercontent.com/<owner>/<repo>/main/scripts/bootstrap.sh | KIBIINA_REPO=<owner>/<repo> sh
#
# or, from a clone:   sh scripts/bootstrap.sh
#
# What it does, in order:
#   1. If the repository has a published release, installs that (scripts/install.sh).
#   2. Otherwise builds from source: checks for git, a C compiler and Rust, says
#      how to get what is missing, and builds a shallow copy of the code.
#   3. Puts `kibiina` and `kibiina-device-check` in <prefix>/bin and tells you
#      the one line to add to your shell if that folder is not on your PATH.
#
# Options:
#   --from-source   skip the release check and build from source
#   --ref REF       build this branch, tag or commit (default: main). Pin a
#                   commit you have read if you want to know exactly what runs
#   --prefix DIR    install under DIR/bin (default: ~/.local)
#   --yes           say yes to installing Rust when it is missing
#   --dry-run       print what would happen and change nothing
#   -h, --help      this text
#
# Environment: KIBIINA_REPO (<owner>/<repo>), KIBIINA_REF, KIBIINA_PREFIX,
# KIBIINA_SRC (where the source copy lives), KIBIINA_GIT_URL (to build from a
# mirror or a local clone).
#
# Honest limits: until releases are signed (docs/RELEASING.md), "latest release"
# and "main" are whatever the maintainer's account says they are. A pinned
# commit you have read is the strongest choice available today.
set -eu

REPO="${KIBIINA_REPO:-}"
REF="${KIBIINA_REF:-main}"
PREFIX="${KIBIINA_PREFIX:-${HOME:?HOME is not set}/.local}"
SRC="${KIBIINA_SRC:-${XDG_DATA_HOME:-${HOME}/.local/share}/kibiina/src}"
GIT_URL="${KIBIINA_GIT_URL:-}"
from_source=0
assume_yes=0
dry=0

say() { printf '%s\n' "$*"; }
step() { printf '\n== %s\n' "$*"; }
die() { printf 'bootstrap: %s\n' "$*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }
usage() { sed -n '2,32p' "$0" | sed 's/^# \{0,1\}//'; }

while [ $# -gt 0 ]; do
  case "$1" in
    --from-source) from_source=1; shift ;;
    --ref) [ $# -ge 2 ] || die "--ref needs a branch, tag or commit"; REF="$2"; shift 2 ;;
    --prefix) [ $# -ge 2 ] || die "--prefix needs a folder"; PREFIX="$2"; shift 2 ;;
    --yes | -y) assume_yes=1; shift ;;
    --dry-run) dry=1; shift ;;
    -h | --help) usage; exit 0 ;;
    *) die "unknown option $1 (try --help)" ;;
  esac
done

# Inside a clone, the repository is the one we are in.
here=""
case "$0" in */bootstrap.sh | bootstrap.sh) [ -f "$0" ] && here="$(cd "$(dirname "$0")" && pwd)" ;; esac
if [ -z "$GIT_URL" ] && [ -z "$REPO" ] && [ -n "$here" ] && [ -f "$here/../Cargo.toml" ] && [ -d "$here/../.git" ]; then
  GIT_URL="$(cd "$here/.." && pwd)"
fi
if [ -z "$GIT_URL" ]; then
  [ -n "$REPO" ] || die "which repository? Set KIBIINA_REPO=<owner>/<repo>, for example by running the one line from the README."
  GIT_URL="https://github.com/$REPO"
fi

# Ask a yes or no question at the keyboard, even when this script was piped in
# (then standard input is the script, so we use the terminal). No terminal, no.
ask_yes() {
  if [ "$assume_yes" -eq 1 ]; then return 0; fi
  if (exec </dev/tty) 2>/dev/null; then
    printf '%s [y/N] ' "$1" >/dev/tty
    read -r answer </dev/tty || return 1
    case "$answer" in y | Y | yes | YES) return 0 ;; esac
  fi
  return 1
}

os="$(uname -s)"
arch="$(uname -m)"
step "This machine"
say "$os on $arch. Installing under $PREFIX/bin. No root needed."
if [ "$dry" -eq 1 ]; then say "(dry run: nothing will be changed)"; fi

# 1. A published release is the quickest road.
if [ "$from_source" -eq 0 ] && [ -n "$REPO" ] && have curl; then
  step "Looking for a published release"
  rel="https://github.com/$REPO/releases/latest/download/install.sh"
  if curl --proto '=https' --tlsv1.2 -fsIL --connect-timeout 15 "$rel" >/dev/null 2>&1; then
    say "Found one. Installing it with its own installer."
    if [ "$dry" -eq 1 ]; then say "would run: curl -fsSL $rel | sh -s -- --dir $PREFIX/bin"; exit 0; fi
    curl --proto '=https' --tlsv1.2 -fsSL "$rel" | sh -s -- --dir "$PREFIX/bin"
    release_done=1
  else
    say "None yet. Building from source instead."
  fi
fi

if [ "${release_done:-0}" -eq 0 ]; then
  # 2. From source.
  step "What building needs"
  need_fix=0
  if have git; then say "  ok       git"; else
    say "  MISSING  git"; need_fix=1
  fi
  if have cc || have gcc || have clang; then say "  ok       a C compiler (the SQLite store is compiled in)"; else
    say "  MISSING  a C compiler"; need_fix=1
  fi
  if have cargo && have rustc; then say "  ok       Rust $(rustc --version | awk '{print $2}')"; need_rust=0; else
    say "  MISSING  Rust"; need_rust=1
  fi
  if [ "$need_fix" -eq 1 ]; then
    case "$os" in
      Darwin) say "Install the Apple tools first:  xcode-select --install" ;;
      Linux)
        if [ -n "${PREFIX_TERMUX:-}" ] || [ -d /data/data/com.termux ]; then
          say "In Termux:  pkg install git clang"
        else
          say "On Debian or Ubuntu:  sudo apt install git build-essential"
        fi ;;
    esac
    [ "$dry" -eq 1 ] || die "install what is marked MISSING, then run this again."
  fi
  if [ "$need_rust" -eq 1 ]; then
    if [ -d /data/data/com.termux ]; then
      say "In Termux:  pkg install rust"
      [ "$dry" -eq 1 ] || die "install Rust, then run this again."
    elif [ "$dry" -eq 1 ]; then
      say "would offer to install Rust with rustup (minimal profile, in your home folder)"
    elif ask_yes "Rust is missing. Install it with rustup (https://rustup.rs, in your home folder, about 300 MB)?"; then
      have curl || die "need curl to fetch rustup."
      curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal
      # shellcheck disable=SC1091 # written by rustup
      . "${CARGO_HOME:-$HOME/.cargo}/env"
    else
      die "Rust is needed to build. Install it from https://rustup.rs (or run this again with --yes), then run this again."
    fi
  fi

  step "Fetching the source ($REF)"
  if [ "$dry" -eq 1 ]; then
    say "would get $GIT_URL at $REF into $SRC"
    say "would run: cargo install --locked --path $SRC/crates/kibiina-cli --root $PREFIX"
    exit 0
  fi
  mkdir -p "$(dirname "$SRC")"
  if [ -d "$SRC/.git" ]; then
    git -C "$SRC" remote set-url origin "$GIT_URL"
  else
    rm -rf "$SRC"
    git init -q "$SRC"
    git -C "$SRC" remote add origin "$GIT_URL"
  fi
  git -C "$SRC" fetch -q --depth 1 origin "$REF" || die "could not fetch '$REF' from $GIT_URL. Check the name, and your connection."
  git -C "$SRC" checkout -q --detach FETCH_HEAD
  commit="$(git -C "$SRC" rev-parse HEAD)"
  say "Source is at commit $commit"
  say "(To build exactly this later: KIBIINA_REF=$commit)"

  min="$(sed -n 's/^rust-version = "\(.*\)"$/\1/p' "$SRC/Cargo.toml" | head -n 1)"
  have_ver="$(rustc --version | awk '{print $2}')"
  if [ -n "$min" ] && [ "$(printf '%s\n%s\n' "$min" "$have_ver" | sort -V | head -n 1)" != "$min" ]; then
    die "this needs Rust $min or newer and you have $have_ver. Run: rustup update stable"
  fi

  step "Building (a few minutes on a laptop, much longer on a phone)"
  # cargo builds in a temporary folder and removes it, so the 0.4 GB of build
  # files do not stay on a small device.
  cargo install --locked --path "$SRC/crates/kibiina-cli" --root "$PREFIX"
  if [ -f "$SRC/scripts/device-smoke.sh" ]; then
    cp "$SRC/scripts/device-smoke.sh" "$PREFIX/bin/kibiina-device-check"
    chmod 755 "$PREFIX/bin/kibiina-device-check"
  fi
fi

[ "$dry" -eq 1 ] && exit 0
bin="$PREFIX/bin/kibiina"
[ -x "$bin" ] || die "the build finished but $bin is not there."
"$bin" --version >/dev/null 2>&1 || die "$bin does not run on this device. Please report the output of: uname -a"
step "Installed"
say "$("$bin" --version) in $PREFIX/bin"

# 3. PATH.
case ":${PATH:-}:" in
  *":$PREFIX/bin:"*) on_path=1 ;;
  *) on_path=0 ;;
esac
if [ "$on_path" -eq 0 ]; then
  case "${SHELL:-}" in
    */zsh) rc="$HOME/.zshrc"; line="export PATH=\"$PREFIX/bin:\$PATH\"" ;;
    */fish) rc="$HOME/.config/fish/config.fish"; line="fish_add_path $PREFIX/bin" ;;
    *)
      if [ "$os" = "Darwin" ]; then rc="$HOME/.bash_profile"; else rc="$HOME/.bashrc"; fi
      line="export PATH=\"$PREFIX/bin:\$PATH\"" ;;
  esac
  say ""
  say "$PREFIX/bin is not on your PATH yet, so a new terminal will not find \`kibiina\`."
  say "The one line to add to $rc:"
  say "  $line"
  if [ "$assume_yes" -eq 0 ] && ask_yes "Add that line to $rc for you?"; then
    mkdir -p "$(dirname "$rc")"
    printf '\n# added by the Kibiina bootstrap\n%s\n' "$line" >>"$rc"
    say "Added. Open a new terminal, or run:  . $rc"
  else
    say "Not added. Run it yourself, or run \`$bin\` by its full path."
  fi
fi

say ""
say "Next:"
say "  kibiina setup        asks what you want and does it step by step"
say "  kibiina doctor       checks this device and says how to fix what is wrong"
say "  kibiina completions  prints tab completion for your shell (bash, zsh or fish)"
