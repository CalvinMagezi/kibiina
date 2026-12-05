# ADR-0018: One explainer page, kept inside the repository

Status: accepted 2026-12-05. Asked for and approved by the maintainer in a project thread: it is an explainer, not marketing, because Kibiina is not a product being sold, and they want to share it with developer friends. Amends point 6 of ADR-0011.

## Context

ADR-0011 keeps "a marketing site" on the stop list, and CLAUDE.md rule 9 keeps
frontend product work out of this repository. Both exist for a good reason: polish
for outsiders can eat the project (ADR-0007).

The maintainer asked for a public explanation of the idea anyway, for two plain
reasons. The README is written for contributors and does not show what the
layer does for a farm family. And the people we most want to read the threat
model and say what is wrong (`docs/PRODUCT.md`, last paragraph of "What to do
first") are more likely to stay long enough if they can see the idea first.

## Decision

1. **One static page, in `site/`, and nothing more.** No product, no sign-up, no analytics, no hosted service, no brand work beyond the existing kit in `brand/`. It is an explainer, not a marketing site: it states the limits as loudly as the benefits.
2. **It stays honest.** Every claim on the page comes from a file in this repository. Anything not built is labelled "proposed" or "not done". The page repeats the README warning that Kibiina is experimental and unreviewed. A new feature on the page needs the doc that states it.
3. **It obeys the rules the project already holds.** No outside requests (the page sets a policy that forbids them), no personal or instance details, no binary files (the one font is inlined as text), plain words, no dashes. `node site/check.mjs` enforces the checkable parts and runs inside `./scripts/check.sh`.
4. **It must be cheap for the people it is about.** One file, with a budget set in `site/check.mjs` (72 KB, 32 KB gzipped at the time of writing). It works with no script, reads on a cheap phone, and saves as a single file that can be sent through a chat.
5. **Hosting is still the maintainers' decision** (rule 10, `docs/HOSTING.md`). Nothing here deploys the page. Update, 2026-12-05: the maintainer chose GitHub Pages, and `.github/workflows/pages.yml` publishes `site/` from `main`.

## Consequences

- The stop list in ADR-0011 point 6 now reads "a marketing site, other than the one explainer page in `site/`".
- The page is a second place where the status of the project is written. Whoever changes the status table in the README or `docs/NEXT.md` changes the "Where it stands" section of the page in the same pull request.
- The page's log is a toy: it uses the browser's own SHA-256 and AES-GCM to show the idea. It is not the real format, and the page says so.

## Revisit

If the page needs a second file of real content, a build step, a framework or a
tracker, stop and write a new ADR. If nobody outside the team has read it after
a quarter, delete `site/`.
