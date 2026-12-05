# ADR-0020: The explainer page may carry its own pictures and video

Status: accepted 2026-12-05, asked for by the maintainer. Amends ADR-0018 points 3 and 4.

## Context

The page was one text file. Readers found it vague and plain: it did not show how Kibiina works or what it could be used for. ADR-0018 asks for a new decision before a second content file.

## Decision

1. Pictures, and later one short captioned video, live in `site/media/`. They are committed to the repository and served from the same origin. No outside requests.
2. The personal data scan accepts a binary there only when its SHA-256 and path are listed in `site/media/SHA256SUMS`, so a person reviews every byte. A replaced file stays in history, so its old line stays in the list.
3. Pictures load only as the reader reaches them and stay within 200 KB together; the video stays within 2.5 MB (`site/check.mjs`). The video loads only when the reader presses play and is never cached for offline use. It has captions, and its full words are on the page. Its two voices are AI generated, and the page says so.
4. Illustrations are AI made, labelled so on the page, with no text, no real people and nothing taken from any real farm. How the mechanism works is drawn by hand as simple shapes.
5. Possible uses are labelled possible and not built, and match `docs/IDEAS.md`.
6. The HTML keeps its budget.

## Consequences

The page no longer saves as one complete file: a saved copy shows the picture descriptions in place of pictures. The page's own size line now counts words and style only.

## Revisit

If the media costs a reader on a poor connection more than it explains, remove it.
