# ADR-0046: Keys in the browser are locked with a key that cannot be exported

Status: accepted 2026-12-22. Amends ADR-0015 (which left them in the clear).

## Context

The browser build keeps the device's keys, every key of the circle and the
shared place's token in web storage. They were all in the clear (G-001, G-262),
so anyone who could look at the storage, or any script that copies storage
values off a page, had the lot. A portable signing key cannot live inside
WebCrypto everywhere (spec 01), so signing stays in WebAssembly and needs the
bytes.

## Decision

1. The library makes one AES-256-GCM key with WebCrypto, `extractable: false`,
   and keeps the key object in the circle's database.
2. Locked with it: the device's two secrets, every `key/...` value (the
   circle's keys) and whatever the app asks to keep (`keepSecret`: the ledger
   keeps the store address and token there, no longer in `localStorage`). A
   random 12 byte nonce each time. The slot's name is bound in, so a value
   cannot be moved to another slot.
3. A device from an older version is locked the next time it opens, in one
   write. The token is moved out of `localStorage`.
4. Where there is no WebCrypto (an address that is not secure, G-120) the app
   works as before, `secretsLocked` is false and the ledger says so.
5. If locked secrets cannot be opened, the app says so and changes nothing. It
   never makes new keys over old ones.

## What this is worth, and what it is not

| Someone who has | Before | Now |
|-----------------|--------|-----|
| A look at the storage (dev tools, a dump of its values) | the keys | ciphertext |
| A script that copies every storage value off the page | the keys | ciphertext and a key it cannot send |
| A script written for Kibiina running on this origin | the keys | **still the keys**: it asks the lock key to open them |
| The unlocked device | the app | **still the app** |
| A copy of the browser's profile folder, or a rooted phone | the keys | assume the keys: the browser writes the lock key to the same folder, and we have not checked any browser that protects it further |

So this is not a defence against a hostile script on the same origin. That
still needs an origin of its own for the app (HOSTING.md, G-262) and a page
whose code we can trust (G-038). Removing a lost device is still the defence
against theft. AES-256 is not one of the parts a quantum computer breaks.

The old clear bytes may stay in the browser's files until it rewrites them.
Web storage offers no way to erase them.

## Not chosen

- A passphrase to derive the lock key. It would protect a copied profile, and a
  stolen device that is closed. It asks a farm relative to remember one more
  thing and type it at every open, and a forgotten one locks them out. Revisit
  with the platform's own screen lock (WebAuthn PRF) once it is measured on the
  phones we serve.

## Consequences

- About one extra read and write per key when the app opens. A circle has a
  handful of keys.
- A browser that keeps the data but loses the lock key leaves a device that
  cannot open: clear the app's data and restore with the eight words.
- An older version of the app cannot read a locked database. Updates only move
  forward.
