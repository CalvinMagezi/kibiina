# ADR-0007: Internal first

Status: accepted 2026-12-01. Points 3 and 5 are superseded by ADR-0011 (open source from the start). The rest stands.

## Context

The first docs were written as if a stranger would clone this, judge it and
adopt it. That shaped real choices: polish for outsiders, a name that must be
free on every package registry, an outside review as a launch gate, a plan to
"publish 0.1". None of it serves the people this exists for.

What it exists for: the apps the maintainers build, and above all the
systems that will run on a large rural estate. Those apps need a data
layer that survives lost hardware, works when the connection is poor, can be
run by a small team for decades, and is not held hostage by a vendor or a
monthly bill. Nothing on the market gives us that on terms we control, and we
already own the devices to start trying it.

The problem it solves: records and sensor facts for the estate's farms, water,
power, housing and later its residents, kept safely by people who are not
technical, in a place where the internet comes and goes.

The scale of the value: every app we build on the estate, for as long as the
estate runs. Done well it is an asset of the whole place. Done badly it is a
second job for the team. That second possibility is the main risk, so the
rules below are written to keep the cost low.

## Decision

1. **We are the customer.** A decision is good when an estate app, or the team that runs it, is better off this quarter or this decade. It is not good because an outsider might like it.
2. **The bookkeeping app and other apps with outside users are still consumers, not customers.** Their users are users of those apps. Nobody outside the team ever deals with this layer directly.
3. **The source may be opened later as a by-product.** We do not write for outsiders, run a site, promise support, keep an API stable for anyone else, publish to package registries, or chase adoption. If a stranger finds it useful, fine.
4. **Pre-1.0 breaking changes are allowed** when every consumer is ours and a migration script ships with the change. Data format changes are the exception: stored data outlives code, so a format change needs an ADR and a reader for the old format.
5. **The stop list.** We do not spend time on: more brand work, registry name checks, public documentation polish, SDKs in several languages, a licence debate, a code of conduct, a contribution guide, or an outside review as a launch gate. A named internal review before resident data goes in replaces that last one.
6. **What stays serious.** Security (it holds our people's data), recovery (a restore we have actually done), plain words for staff, and the farm's real records as the test of every milestone.
7. **Each milestone ends with a real record from a real app.** A layer with no consumer is the failure we are most likely to fall into.
8. **Use what we own.** Spare phones, spare laptops, the old laptop at home and the servers we already run come before any purchase (ADR-0010, `docs/LAB.md`).

## Consequences

- `docs/PRODUCT.md`, `README.md`, `CLAUDE.md`, `docs/OPEN_QUESTIONS.md` and `docs/BUILD_PLAN.md` are reworded to match. The brand kit stays as it is. It is a nice identity for the team and costs nothing more.
- The name check shrinks to one thing that still matters: a Luganda speaker and a Runyoro speaker say the word sounds natural. Registry searches are dropped.
- Q12 (licence), Q13 (outside reviewer) and Q18 (generalise names before publishing) move from "needed by M8" to "only if we decide to open the source".
- The repo still keeps no secrets, hostnames or personal details. That is plain hygiene and keeps the option to open it, not a design driver.

## Kill criteria

- If the farm app is not running on this layer within 90 days of M5, stop generalising, compare honestly with the closest existing option (the spike in ADR-0003 includes it), and fold what we have back into the farm app.
- If keeping this layer alive takes more than a day a week of the team's time once two apps use it, the design is too big. Cut it.

## Revisit

If another organisation asks to use it and we choose to support them, write a
new ADR first. Until then, no.
