# ADR-0067: An admin can hand the publisher's fingerprint to the circle

Status: accepted 2026-12-23 under the maintainer's instruction to clear the
debt and take the recommended answers. Narrows G-230. Adds to ADR-0033.

## Context

A phone trusts an app's publisher by a 64 character fingerprint given by hand
the first time. A relative on a cheap phone will not type 64 hex characters, so
in practice they will take whatever a chat message carries, which is trust on
first use with extra steps. The circle already holds a better road: the phone
joined it by comparing a check number with an admin, face to face or on a call,
and that admin has already checked the publisher once.

## Decision

1. An admin who has installed an app can write an `app.pin` entry:
   `["kibiina-app-pin/1", app name, fingerprint]` (`kibiina app share-publisher`).
2. Only an admin's entry counts, and only while they are an admin. Each admin's
   newest entry is their word. Key changes (ADR-0044) are followed from it.
3. A device with no pin uses it on `app update`, and says it came from the
   person looking after the circle. A pin given by hand or already kept is never
   replaced: the device warns instead.
4. Admins who name different publishers are not guessed between.

## Consequences

- A family phone installs the farm's app with no typing.
- A hostile or fooled admin can point phones that have no pin yet at a publisher
  of their own (G-843). An admin can already add and remove devices, so this is
  within what an admin is trusted with, but it now reaches code, not only data.
- An older build does not know the kind and says a newer build wrote something
  (ADR-0066). It still installs with `--pin`.

## Revisit when

A circle has admins who do not fully trust each other, or one farm's publisher
serves many circles. Then ask for two admins' words.
