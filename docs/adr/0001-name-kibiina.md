# ADR-0001: The name is Kibiina

Status: accepted on 2026-12-01, subject to the checks listed below.
Replaces the earlier placeholder, `circle`.

## Context

The project needs a name before anything is published. "Circle" fits the idea
(a group of devices that share one private history) but it is a common word
that is certain to clash with other projects, companies and package names.

A maintainer asked for a name from a language the first users speak. In Luganda,
**ekibiina** (plural **ebibiina**) means a group, club or society, and it is the
word used for savings groups, so it already carries trust and mutual help. The
bare stem `kibiina` is short enough to type and say.

## Decision

- The project, the command line tool and the crates are called **kibiina**.
- In running prose the name is written **Kibiina**. In the logo it is always
  lowercase, `kibiina`, the same way the maintainers' own logo is lowercase.
- The plain-English word for one group of devices stays **circle** in the
  specs, the types and the code until Q21 is answered. Q21 asks whether users
  should see "a kibiina" or "a circle".
- The logo is the five seats mark (concept B), built on the maintainers' design system.
  See `brand/README.md`.

## Checks still to do

1. A Luganda speaker reads the name aloud and confirms it sounds natural alone.
2. A Runyoro or Rutooro speaker confirms the word works there too.

The registry search (GitHub, crates.io, npm, PyPI) was dropped on 2026-12-01
because we do not publish (ADR-0007). If we ever do, run it first.

Avoid truncations such as "ekibi", which means something quite different in
Luganda, and spellings that drop one "i".

## Consequences

The repository, the crates (`kibiina-*`) and the command (`kibiina`) were renamed
on 2026-12-01 when the GitHub repository was created. The old laptop folder
`circle` is retired. The word "circle" in prose and types that means the concept
stays, and so do the domain labels such as `circle/v0/circle-id` in `spec/01`,
because changing a label changes every test vector.

## Revisit

If a check above finds a clash, or at M8.
