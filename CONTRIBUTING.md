# Contributing

Kibiina is open source (MIT or Apache-2.0). You are welcome here, whether you
write Rust, test on a cheap phone, read the specs for holes, or fix a sentence.

Read `README.md` first, then `docs/PRODUCT.md` for the problem and `CLAUDE.md`
for the working rules (they apply to people as much as to AI sessions).

## The two questions

Before building anything, say in the pull request:

1. What problem does this solve for a person with little money and a poor
   connection?
2. How much value does it deliver at the scale we are aiming at?

If a change is protocol elegance with no user, or adds minutes, bytes or things
to remember for the people this is for, we will ask you to hold it.

## Set up

```sh
git clone https://github.com/<owner>/kibiina
cd kibiina
./scripts/install-hooks.sh    # once per clone: formats Rust, checks commits and pushes
./scripts/check.sh            # the gates; must pass before a pull request
```

Rust stable, and Node 22 only for the syntax check of the hosting probe.
`./scripts/setup-dev.sh` says what a machine is missing (add `--web` for the
browser build). To run the tests on a phone or an old laptop, see
`docs/INSTALL.md`.

## What the checks run

| Check | What it stops | Run it yourself |
|-------|---------------|-----------------|
| Personal-data scan, with and without the private denylist | names, hostnames, paths and other private detail in files, history and pull request text | `scripts/personal-data-scan.sh` |
| Secret scan (gitleaks) | keys and tokens in any commit | runs in CI |
| Supply chain | known-bad or unlicensed crates | `cargo audit`, `cargo deny check` |
| Workflow lint | unsafe or unpinned workflow steps | runs in CI (actionlint, zizmor) |
| Gates | format, clippy, every test, doc tests, docs lint, test vectors | `./scripts/check.sh` |
| Install road | the command packs, installs, refuses a damaged copy and passes the device check | `./scripts/packaging-test.sh` |
| Browser scenarios | the WebAssembly build in Chromium | `./scripts/web-test.sh` |

In CI, a push to a branch runs only the scans and the number check. Open a pull
request to get the builds, tests and lints. They also run on `main` and on tags.

Changing a shell script? Run `shellcheck` on it. Changing the installer or the
release workflow? Read `docs/RELEASING.md` first.

## Rules that are easy to break

- **No personal or instance-specific detail, ever.** No real names, family or business names, hostnames, device names, home paths, phone numbers, tokens. Use placeholders (`example.com`, `<owner>/<repo>`, "the owner", `farm iPad`). The scan in `scripts/personal-data-scan.sh` fails the build, and it also checks history.
- **No invented cryptography.** Use audited crates for standard constructions (ADR-0006).
- **Specs and code agree.** If the code must differ from `spec/`, change the spec and add an ADR in the same pull request.
- **Plain words.** No em dashes, no stock marketing words (`scripts/lint-docs.py` checks). Text a user may see is written for a farmer's relative on a cheap phone.
- **Surprises go to the gaps log** (a new file in `docs/gaps/`, see `docs/GAPS.md`). If you hit something the plan did not expect, write it down before you fix it.
- **One concern per pull request.** Small and focused. Add tests with the change.

## Security problems

Do not open a public issue. See `SECURITY.md`.

## Licence

By contributing you agree your work is licensed MIT or Apache-2.0, at the
user's option, as the rest of the project is.
