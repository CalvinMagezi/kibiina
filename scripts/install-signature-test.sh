#!/usr/bin/env bash
# Test that install.sh checks the release signature, with a throwaway key and a
# stand-in tarball (no Rust build, runs in seconds). Needs ssh-keygen and, for the
# download cases, curl. Run by check.sh.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
command -v ssh-keygen >/dev/null || { echo "install-signature-test: ssh-keygen missing, skipped"; exit 0; }

fail() { echo "FAIL: $*" >&2; exit 1; }
install_sh() { sh "$root/scripts/install.sh" "$@"; }
refused() { # refused WHY ARGS...: the install must fail, say WHY and put nothing in --dir
  local why="$1"; shift
  if install_sh "$@" 2>"$work/err" >/dev/null; then fail "accepted: $why"; fi
  grep -qi -- "$why" "$work/err" || { cat "$work/err" >&2; fail "refused, but the message lacks '$why'"; }
}

# A throwaway key (never a real one) and a different one for the wrong-signer case.
ssh-keygen -q -t ed25519 -N '' -C 'throwaway test key' -f "$work/key"
ssh-keygen -q -t ed25519 -N '' -C 'other throwaway key' -f "$work/other"
pub="$(cut -d ' ' -f 1,2 "$work/key.pub")"
printf 'kibiina-release namespaces="kibiina-release" %s\n' "$pub" > "$work/signers"
fp="$(ssh-keygen -l -f "$work/key.pub" | awk '{print $2}')"

# A stand-in release: one tarball holding a "kibiina" that prints a version.
target="x86_64-unknown-linux-musl"
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) target="x86_64-unknown-linux-musl" ;;
  Linux-aarch64 | Linux-arm64) target="aarch64-unknown-linux-musl" ;;
  Darwin-arm64) target="aarch64-apple-darwin" ;;
  Darwin-x86_64) target="x86_64-apple-darwin" ;;
  *) echo "install-signature-test: unknown platform, skipped"; exit 0 ;;
esac
rel="$work/release"; mkdir -p "$rel" "$work/pkg"
printf '#!/bin/sh\necho "kibiina 0.0.0-test"\n' > "$work/pkg/kibiina"; chmod 755 "$work/pkg/kibiina"
name="kibiina-0.0.0-test-$target.tar.gz"
tar -czf "$rel/$name" -C "$work/pkg" kibiina
(cd "$rel" && sha256sum "$name" > SHA256SUMS)
"$root/scripts/sign-sums.sh" --sums "$rel/SHA256SUMS" --key "$work/key" --allowed-signers "$work/signers" --out "$rel/SHA256SUMS.sig" >/dev/null
test -s "$rel/SHA256SUMS.sig"

echo "== a hand-carried file with its signed sums installs, and prints the key"
install_sh --file "$rel/$name" --sums "$rel/SHA256SUMS" --sig "$rel/SHA256SUMS.sig" --allowed-signers "$work/signers" \
  --key-fingerprint "$fp" --dir "$work/bin1" | tee "$work/out" >/dev/null
grep -q "Signature on SHA256SUMS is good" "$work/out"
grep -q "$fp" "$work/out"
test -x "$work/bin1/kibiina"

echo "== the same through a download, with the key inside the script (as a release carries it)"
if command -v curl >/dev/null 2>&1; then
  sed -e "s#__KIBIINA_REPO__#example/kibiina#" -e "s#__KIBIINA_VERSION__#0.0.0-test#" \
      -e "s#'__KIBIINA_RELEASE_KEY__'#'kibiina-release namespaces=\"kibiina-release\" $pub'#" \
      "$root/scripts/install.sh" > "$work/release-install.sh"
  KIBIINA_BASE_URL="file://$rel" sh "$work/release-install.sh" --dir "$work/bin2" >/dev/null
  test -x "$work/bin2/kibiina"

  echo "== an https download may not be redirected to anything else"
  mkdir -p "$work/fake-curl"
  # Records its options and then stops, so nothing leaves this machine.
  printf '#!/bin/sh\nprintf "%%s\\n" "$*" >> "%s"\nexit 22\n' "$work/curl.log" > "$work/fake-curl/curl"
  chmod 755 "$work/fake-curl/curl"
  if PATH="$work/fake-curl:$PATH" KIBIINA_BASE_URL="https://example.com/r" sh "$work/release-install.sh" --dir "$work/bin6" >/dev/null 2>&1; then
    fail "installed although every download failed"
  fi
  grep -q -- "--proto =https" "$work/curl.log" || fail "an https download does not insist on https after a redirect"

  echo "== a download whose signature is missing is refused"
  mkdir -p "$work/nosig"; cp "$rel/$name" "$rel/SHA256SUMS" "$work/nosig/"
  if KIBIINA_BASE_URL="file://$work/nosig" sh "$work/release-install.sh" --dir "$work/bin3" 2>"$work/err"; then fail "unsigned release accepted"; fi
  grep -q "not signed" "$work/err"

  echo "== a download whose tarball was swapped is refused"
  mkdir -p "$work/swap"; cp "$rel/SHA256SUMS" "$rel/SHA256SUMS.sig" "$work/swap/"
  printf 'evil' > "$work/pkg/kibiina.evil"; tar -czf "$work/swap/$name" -C "$work/pkg" kibiina.evil
  if KIBIINA_BASE_URL="file://$work/swap" sh "$work/release-install.sh" --dir "$work/bin4" 2>"$work/err"; then fail "swapped tarball accepted"; fi
  grep -q "does not match its checksum" "$work/err"
  test ! -e "$work/bin4/kibiina"
else
  echo "curl missing: download cases skipped"
fi

echo "== a Mac reads its own signed list, so a release does not wait for the Macs (G-488)"
if command -v curl >/dev/null 2>&1; then
  mkdir -p "$work/mac" "$work/fake-uname"
  printf '#!/bin/sh\ncase "$1" in -s) echo Darwin ;; -m) echo arm64 ;; *) echo Darwin ;; esac\n' > "$work/fake-uname/uname"
  chmod 755 "$work/fake-uname/uname"
  mac="kibiina-0.0.0-test-aarch64-apple-darwin.tar.gz"
  cp "$rel/$name" "$work/mac/$mac"
  (cd "$work/mac" && sha256sum "$mac" > SHA256SUMS-macos)
  "$root/scripts/sign-sums.sh" --sums "$work/mac/SHA256SUMS-macos" --key "$work/key" --allowed-signers "$work/signers" \
    --out "$work/mac/SHA256SUMS-macos.sig" >/dev/null
  PATH="$work/fake-uname:$PATH" KIBIINA_BASE_URL="file://$work/mac" sh "$work/release-install.sh" --dir "$work/mbin" >"$work/out"
  grep -q "Signature on SHA256SUMS-macos is good" "$work/out"
  test -x "$work/mbin/kibiina"
  rm "$work/mac/SHA256SUMS-macos.sig"
  if PATH="$work/fake-uname:$PATH" KIBIINA_BASE_URL="file://$work/mac" sh "$work/release-install.sh" --dir "$work/mbin2" >/dev/null 2>"$work/err"; then
    fail "installed a Mac file from an unsigned list"
  fi
  grep -q "not signed" "$work/err"
  test ! -e "$work/mbin2/kibiina"
fi

echo "== refusals"
printf 'kibiina-release namespaces="kibiina-release" %s\n' "$(cut -d ' ' -f 1,2 "$work/other.pub")" > "$work/other-signers"
refused "not valid" --file "$rel/$name" --sums "$rel/SHA256SUMS" --sig "$rel/SHA256SUMS.sig" \
  --allowed-signers "$work/other-signers" --dir "$work/r1"
cp "$rel/SHA256SUMS" "$work/sums.tampered"; printf '%064d  evil.tar.gz\n' 0 >> "$work/sums.tampered"
refused "not valid" --file "$rel/$name" --sums "$work/sums.tampered" --sig "$rel/SHA256SUMS.sig" --allowed-signers "$work/signers" --dir "$work/r2"
cp "$rel/$name" "$work/other-name.tar.gz"
refused "not in the signed" --file "$work/other-name.tar.gz" --sums "$rel/SHA256SUMS" --sig "$rel/SHA256SUMS.sig" --allowed-signers "$work/signers" --dir "$work/r3"
cp "$rel/$name" "$work/damaged.tar.gz"; printf 'x' >> "$work/damaged.tar.gz"
mkdir -p "$work/dam"; cp "$work/damaged.tar.gz" "$work/dam/$name"
refused "does not match its checksum" --file "$work/dam/$name" --sums "$rel/SHA256SUMS" --sig "$rel/SHA256SUMS.sig" --allowed-signers "$work/signers" --dir "$work/r4"
refused "release key is" --file "$rel/$name" --sums "$rel/SHA256SUMS" --sig "$rel/SHA256SUMS.sig" --allowed-signers "$work/signers" \
  --key-fingerprint "SHA256:notthekey" --dir "$work/r5"
refused "nothing to check" --file "$rel/$name" --dir "$work/r6"
# A signature made for another purpose (another namespace) must not pass.
cp "$rel/SHA256SUMS" "$work/other-ns"; ssh-keygen -q -Y sign -f "$work/key" -n something-else "$work/other-ns"
refused "not valid" --file "$rel/$name" --sums "$rel/SHA256SUMS" --sig "$work/other-ns.sig" --allowed-signers "$work/signers" --dir "$work/r7"
for d in r1 r2 r3 r4 r5 r6 r7; do test ! -e "$work/$d/kibiina" || fail "a refused install left a file in $d"; done

echo "== a published release is accepted only when signed, complete and unchanged (G-169)"
good="$work/published"; mkdir -p "$good"
cp "$rel/$name" "$good/"
printf '#!/bin/sh\n' > "$good/install.sh"
(cd "$good" && sha256sum "$name" install.sh > SHA256SUMS)
"$root/scripts/sign-sums.sh" --sums "$good/SHA256SUMS" --key "$work/key" --allowed-signers "$work/signers" --out "$good/SHA256SUMS.sig" >/dev/null
check_release() { sh "$root/scripts/check-release.sh" "$1" "$work/signers"; }
check_release "$good" >/dev/null
bad_release() { # bad_release WHY: a copy of the good one, changed by the command that follows
  why="$1"; shift
  rm -rf "$work/bad"; cp -r "$good" "$work/bad"
  (cd "$work/bad" && "$@")
  if check_release "$work/bad" >/dev/null 2>"$work/err"; then fail "published release accepted: $why"; fi
  grep -q -- "$why" "$work/err" || { cat "$work/err" >&2; fail "refused, but the message lacks '$why'"; }
}
bad_release "not signed" rm SHA256SUMS.sig
bad_release "not the release key" sh -c 'echo "0 extra" >> SHA256SUMS'
bad_release "does not match" sh -c "printf x >> '$name'"
bad_release "not listed" cp "$name" extra.tar.gz
bad_release "missing: install.sh" rm install.sh
# With Mac files: their own list, signed too.
macfile="kibiina-0.0.0-test-x86_64-apple-darwin.tar.gz"
cp "$good/$name" "$good/$macfile"
bad_release "no SHA256SUMS-macos" true
(cd "$good" && sha256sum "$macfile" > SHA256SUMS-macos)
bad_release "no SHA256SUMS-macos.sig" true
"$root/scripts/sign-sums.sh" --sums "$good/SHA256SUMS-macos" --key "$work/key" --allowed-signers "$work/signers" --out "$good/SHA256SUMS-macos.sig" >/dev/null
check_release "$good" >/dev/null
bad_release "does not match SHA256SUMS-macos" sh -c "printf x >> '$macfile'"
bad_release "signature on SHA256SUMS-macos" sh -c 'echo "0 extra" >> SHA256SUMS-macos'
bad_release "missing" rm "$macfile"
bad_release "not listed exactly once in SHA256SUMS-macos" cp "$name" kibiina-9-aarch64-apple-darwin.tar.gz
if sh "$root/scripts/check-release.sh" "$good" "$work/other-signers" >/dev/null 2>&1; then fail "another key accepted"; fi

echo "== the maintainer's signing step signs a draft's lists (G-490)"
draft="$work/draft"; mkdir -p "$draft" "$work/fake-gh"
cp "$rel/$name" "$draft/"
cp "$rel/$name" "$draft/$macfile"
printf '#!/bin/sh\n' > "$draft/install.sh"
(cd "$draft" && sha256sum "$name" install.sh > SHA256SUMS)
# A stand-in for gh: a draft release is a folder, and an upload copies into it.
cat > "$work/fake-gh/gh" <<'GH'
#!/bin/bash
case "$1 $2" in
  "release download")
    while [ $# -gt 0 ]; do [ "$1" = --dir ] && dir="$2"; shift; done
    cp "$FAKE_DRAFT"/* "$dir"/ ;;
  "release upload") cp "$4" "$FAKE_DRAFT"/ ;;
  *) exit 1 ;;
esac
GH
chmod 755 "$work/fake-gh/gh"
sign_draft() {
  echo v0 | FAKE_DRAFT="$draft" PATH="$work/fake-gh:$PATH" "$root/scripts/sign-sums.sh" \
    --tag v0 --repo example/kibiina --key "$work/key" --allowed-signers "$work/signers"
}
if sign_draft >"$work/out" 2>&1; then fail "signed a draft with Mac files that no list names"; fi
grep -q "no SHA256SUMS-macos" "$work/out"
test ! -e "$draft/SHA256SUMS.sig"
(cd "$draft" && sha256sum "$macfile" > SHA256SUMS-macos)
sign_draft >"$work/out" 2>&1 || { cat "$work/out" >&2; fail "the signing step failed"; }
check_release "$draft" >/dev/null

echo "== an unchecked install needs the explicit flag"
out="$(install_sh --file "$rel/$name" --unsigned-ok --dir "$work/bin5" 2>&1)"
case "$out" in *WARNING*) ;; *) fail "no warning on an unchecked install" ;; esac
echo "install signature test passed"
