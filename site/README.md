# The explainer page

One page that explains Kibiina to a person who has never heard of it: the
problem, how a record is kept safe, what it does with no signal, what it cannot
do yet. See ADR-0018 for why it exists and what it must never become.

## What it is

- One page, `index.html`, with the style, the script, the logo and one font inlined. Pictures and one captioned video sit in `media/`; pictures load as the reader reaches them, the video only on play (ADR-0020). Nothing is fetched from outside.
- Every file in `media/` is listed with its SHA-256 in `media/SHA256SUMS`, or the personal data scan refuses it.
- It keeps a small log of what the visitor reads, chained with SHA-256 and sealed with AES-GCM in their own browser. It never leaves the tab. The "lost phone" scene near the end opens those sealed entries again and checks the chain, so the demonstration is a real check, not a recording.
- It works with scripting off (the text is all there), with reduced motion (the lost phone scene shows its last state), and saved as a file with no network.
- The log in the page is a toy to show the idea. The real format is in `spec/`.

## Run it

```sh
node tools/static-server.mjs site 8080
# open http://127.0.0.1:8080/
node site/check.mjs            # size budget, policy hashes, no outside requests, plain words
node site/check.mjs --stamp    # after editing the script or style: refresh the policy hashes
```

`./scripts/check.sh` runs the check too.

## Hosting

GitHub Pages publishes this folder from `main` (`.github/workflows/pages.yml`). It does not read `_headers`.

## Before another host

- Set the source link: put the repository address in `<meta name="kibiina-repo" content="...">`, or host it on a `github.io` address and the link works itself out. The address is left out of the file on purpose (CLAUDE.md rule 5). With neither, the top link hides and the closing link points at `../README.md`.
- `_headers` holds the response headers for hosts that read that file. The Content-Security-Policy that matters sits inside the page, with hashes of the script and the style. A header policy that is stricter about inline code would break the page, so `_headers` only forbids framing.
- `sw.js` keeps an offline copy on the second visit. It only runs over https or on localhost.
- Test on a real phone before you say it works there. Only desktop Chromium and a phone-sized Chromium window have seen it.

## Keeping it true

The "Where it stands" section copies the status in the README and `docs/NEXT.md`. When one changes, change the other in the same pull request. The numbers on the page are the ones in `docs/measurements.md`.
