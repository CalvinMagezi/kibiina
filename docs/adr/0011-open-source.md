# ADR-0011: Open source from the start

Status: accepted 2026-12-01. Supersedes points 3 and 5 of ADR-0007 and the
"internal tool" wording elsewhere. The rest of ADR-0007 stands.

## Context

ADR-0007 made us the only customer and said the source "may be opened later".
That is now decided: Kibiina is an open source project, in the open from the
first commit that carries real work.

The problem has not moved. A small group with a poor connection and little
money still needs records that survive a lost phone and cost nothing a month.
That is true well beyond one farm. What changes is the value at scale. A tested,
free way to keep a group's records safe is worth far more if a clinic, a school
or a savings group can reuse it and trust it. It also gets reviewed by people
who are not us, which is the only way a security-sensitive layer earns trust.

The risk is the one ADR-0007 named: polish for outsiders can eat the project.
So the order of work does not change. The first consumers are still the
pilots (`docs/CONSUMERS.md`). Open source changes what the repository must be
safe to contain and what we promise to people who read it.

## Decision

1. **The repository is public-safe at all times.** Nothing personal or instance-specific is ever committed: names, family or business details, real hostnames, device names, home paths, store credentials, tokens. A scan fails the build when it finds any (`scripts/personal-data-scan.sh`). Instance-specific patterns live in a private denylist outside the repository, never in it.
2. **History is clean.** The history was rewritten once, before the first public push of real work, so the first commit is already free of personal detail. The scan can also check history (`--history`).
3. **Licence:** MIT or Apache-2.0, at the user's option. Settled. The licence debate is closed.
4. **Contributions are welcome and kept cheap.** `CONTRIBUTING.md` says how to run the gates. `SECURITY.md` says how to report a problem privately. No promise of support, a roadmap date or an API freeze before 1.0.
5. **Priorities do not change.** The pilot farm and the bookkeeping app decide what gets built first. A request from outside moves up only if it also helps a consumer, or if it is a security fix. The kill criteria of ADR-0007 still apply.
6. **Still on the stop list** (amended by ADR-0018: one explainer page in `site/` is allowed): a marketing site, registry name hunts, SDKs in many languages, and brand work beyond the existing kit. A Rust crate may be published to crates.io once the log core is stable and reviewed, not before.
7. **Plain words stay the rule.** User-facing text is written for a farmer's relative on a cheap phone. Docs for contributors are plain too.

## Consequences

- `README.md`, `CLAUDE.md`, `CONTRIBUTING.md`, `SECURITY.md` and the status of ADR-0007 are updated in the same change.
- Q12 (licence) is answered. Q13 (outside reviewer) becomes a wanted thing instead of a gate. Q18 (generalise names before publishing) is done by this change.
- Examples and fixtures use placeholders only. Test keys are throwaway and labelled.
- The security notice stays at the top of the README: experimental, unreviewed, do not store anything you cannot afford to lose or leak.

## Kill criteria

Unchanged from ADR-0007. If keeping this layer alive costs more than a day a
week once two apps use it, cut it. Open source does not excuse a layer with no
consumer.
