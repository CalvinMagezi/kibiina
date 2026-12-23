# ADR-0044: A sleeping next key, so a lost or stolen publisher key is not the end

Status: accepted 2026-12-23 by the maintainer. Part 1 (the next key) is built.
Parts 2 and 3 wait, as recommended. It answers G-231 and G-395, leaves G-234 and
G-239 open, and amends ADR-0033. Nothing has run on a real phone (G-463).

## The problem

Every phone trusts one publisher key by its fingerprint. If the key is lost, each
phone needs a person to visit and pin a new one. If it is stolen, the thief can
put code on every phone, and the code can reach the farm's records. A thief can
also publish a huge version number, and a phone that takes it will refuse every
real release after it, even with a new key (G-395).

A release signed by the old key cannot fix a theft, because the thief can sign
the same thing and point the phones at their own key.

## Value at scale

One publisher and many farms for years. The cost of a lost key grows with every
phone pinned: a journey per farm, paid by people with little money, and apps that
stop getting fixes meanwhile. The fix costs 32 bytes per release, about 5.5 KB
once if a key is ever changed, and one sheet of paper for the maintainer. Farm
users do nothing new. No real phone has pinned a key yet, so it is free to change
now and costs a visit per phone later.

## Recommendation

Build the next key now. Wait on the other two.

### 1. Name the next key before you need it (G-231)

* The publisher makes two keys on day one: the working key, and a next key that
  signs nothing until it is needed.
* The pinned fingerprint covers the working key **and** a hash of the next key's
  public keys. Every release carries that hash in its signed list. A release that
  names a different next key does not match the pin.
* The next key is written on paper as 24 words (the word list the code already
  has) and kept in two buildings. It is never typed into the everyday machine
  except to change keys.
* To change keys, the next key signs a short statement: its own public keys
  (which must match the hash), the hash of a new next key, and the highest
  version that still counts. Only the next key can move a pin.
* A phone that sees the statement, by any road, moves its pin by itself, and
  resets its highest version to the one stated (G-395). A phone that was off for
  a year applies the statements in order.
* Both signature schemes, as for releases (Ed25519 and ML-DSA-65).

A stolen working key still works until the statement reaches a phone. Nothing can
change that for a phone with no signal. A phone that already runs bad code needs
a person.

### 2. A hidden update (G-234): later

A signed "the newest is N" note sent monthly, with a warning after 90 days
without a new one (counted from when the phone last received one, so the phone's
own date does not matter). It never blocks. It means the maintainer takes the key
out every month, and the attack needs a hostile store that is holding back a fix
we badly need. Build it when a second farm depends on releases.

### 3. Two signers (G-239): when there are two people

Two keys held by one person add a way to be locked out and little safety. The
next key already covers loss and theft. When a second person can sign, releases
need both, and the pin says so. ADR-0033 already says this happens before more
than one farm depends on it.

## Consequences

* A new release list version and a new fingerprint. Test pins must be made again.
* Whoever holds the next key's paper controls the pins. Two places, sealed.
* Losing both keys still means visiting every phone.

## What would make us revisit

A second publisher, a key that is lost or leaked in practice, or a change in the
post-quantum signature choice (ADR-0019).

## Question for the maintainer

Should every pin include a sleeping next key, kept as 24 words on paper, built
before the first farm phone pins anything? **Answer (2026-12-23): yes.**

## What was built

* Release list `kibiina-app/2` carries the hash of the spare's public keys, and
  the pin is a hash over the working keys and that hash. Version 1 lists are not
  read. No real phone had pinned a key.
* The change is `kibiina-app-newkey/1` (`crates/kibiina-node/src/app/keys.rs`):
  for each app a last good version, the hash of the old keys, the spare's public
  keys and the hash of the next spare, signed with both schemes under their own
  labels. It can be checked with the pin alone, so a new phone given an old,
  printed fingerprint still finds the publisher.
* It travels three ways: a small `.kibkey` file, a circle entry of kind
  `app.key`, and inside every `.kibapp` file packed after the change.
* The 24 words are 256 bits of key and an 8 bit check made with our own label,
  so a wrong word is caught and the words are no wallet phrase.

## Choices made while building, open to change

* **A version above the last good one stops running.** The phone goes back to
  the version before if that one still counts, and otherwise serves nothing
  until the next release. The served worker then removes the browser's copy.
  The other choice, leaving it running, would keep a thief's code running.
* **Two different changes from one spare move nothing.** A phone says so and
  keeps its key. Picking one would leave farms split with no one knowing.
* A change names each app it speaks for, because version numbers are per app.
