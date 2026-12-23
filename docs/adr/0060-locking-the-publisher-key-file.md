# ADR-0060: The publisher key file is locked with a passphrase

Status: accepted 2026-12-23. It builds what ADR-0033 ("Who holds the key")
already decided and closes G-467.

## The problem

ADR-0033 says the publisher key file has a passphrase. The command wrote the key
in plain text. Whoever copied the file, from a drive, a backup or a lost laptop,
could put code on every phone that pinned it.

## Value at scale

One file stands between a stranger and every farm's records. A passphrase costs
the publisher a few seconds a release and nothing to anyone else. No real key
exists yet, so there is nothing to move.

## Decision

1. **Argon2id, then XChaCha20-Poly1305.** Both are already in the tree
   (ADR-0006), so no new crate. Argon2id at 256 MiB, three passes, one lane:
   each guess costs about 0.6 s and 256 MiB on a four core cloud machine. The
   publisher pays it on a computer, never on a phone.
2. **Nothing here for a quantum computer to take apart.** There is no public key
   step. Grover's search halves the strength of the 256-bit seal, which leaves
   128 bits, and each guess at the passphrase still needs Argon2's memory. The
   passphrase is the weak part, on any computer.
3. **The whole secret is inside** (seed, spare hash, key changes). The file
   shows only the Argon2 settings, the salt and the nonce, and the seal is bound
   to all of them.
4. **The file is version 3**, five lines of text: the name
   `kibiina-app-key/3`, `argon2id <KiB> <passes> <lanes>`, the salt, the nonce,
   the sealed bytes. The settings can be raised later without a new version.
5. **A reader refuses to spend more** than 1 GiB, ten passes or four lanes, so a
   planted or damaged file cannot stall the command.
6. **A new passphrase** is at least 15 characters (NIST SP 800-63B for a single
   factor), has at least five different ones, and uses plain letters, numbers,
   spaces and punctuation, so the same keys give the same bytes on any computer.
7. **It is typed, not passed.** There is no option or environment variable for
   it: both end up in shell histories and process lists. From a pipe it is the
   first line.
8. **An unlocked version 2 file signs nothing.** `kibiina app key lock` locks it,
   or gives a locked file a new passphrase. Version 2 keys were only ever for
   tests: deleting a file does not wipe it from a drive. Version 1 stays unread.
9. **A forgotten passphrase is not the end.** The 24 spare words and any release
   make a new key (ADR-0044), with a new passphrase.

## What it does not do

* A short or famous passphrase can be guessed from a copied file, at leisure
  (G-801). Six random words are far past that.
* A program watching the publisher's computer sees the passphrase or the opened
  key. The key is not wiped from memory, and swap or hibernation could keep it
  (G-802). Use an offline machine with an encrypted drive, as before.
* It is not a second signer (G-239) and not a hardware key.

## Not chosen

* **A hardware token.** Stronger against a watched computer, but no common one
  signs ML-DSA-65, and it is one more thing to buy and lose in Kampala.
* **The operating system's keychain.** Ties the file to one computer, and the
  second copy in another building is the point.
* **A generated passphrase.** It would be shown on screen next to the spare
  words and copied onto the same paper.
