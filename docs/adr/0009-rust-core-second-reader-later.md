# ADR-0009: Rust core, a second reader later, no Go

Status: accepted 2026-12-01.

## Context

The same core must run in a browser, on cheap Android phones, on a laptop and
on a small always-on box. The maintainers' own stack is already Rust where it matters:
a personal assistant app, and the farm backend with a Kotlin app that carries a Rust binary.
One language across all of it means one team, one set of habits, and a bug
fixed once is fixed everywhere.

Go would add a second ecosystem to maintain. Its smallest standard WebAssembly
output is around 2 MB. TinyGo is much smaller but its standard library is
incomplete. Its garbage collector costs memory the cheapest phones do not have.

## Decision

- **The core is Rust.** `kibiina-core` stays pure: no I/O, no clock, no randomness (hard rule 3 in `CLAUDE.md`).
- **Targets:** WebAssembly for the PWA, UniFFI bindings for Kotlin, the CLI and daemon for laptops and the home server. The same crates feed the HQ adapter when HQ adopts it.
- **No Go,** unless a future piece (a store server, say) clearly wants it. If so it follows the spec and passes the vectors like any other implementation.
- **A second reader, written late and small.** Not to prove independence to outsiders. Its purpose is that the estate's data stays readable in twenty years without our toolchain. Around M8, someone writes a reader in a second language (TypeScript, Python, whatever the team uses then) that opens segments, checks signatures and lists entries from the spec and `conformance/` vectors alone. It runs once a year as a drill. If the PWA needs a pure JavaScript path anyway, that is the second reader.
- **The spec and vectors are the longevity guarantee,** not our code.

## Consequences

- Rust's learning curve is paid once. The team already pays it.
- WebAssembly size and iPad Safari behaviour are checked in the spike (ADR-0003), not assumed.
- A new language is a new ADR with a reason.

## Revisit

If WebAssembly size or speed blocks the PWA on the farm manager's iPad, or no
one on the team can maintain the Rust core within a day a week, rethink the
split, not the whole stack.
