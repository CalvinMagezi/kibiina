# ADR-0040: A listing comes in pages, one question says what is new, and each place has its own notes

Status: proposed 2026-12-23. Adds to ADR-0021 (the hub). Changes no file
format. Closes G-085, G-155, G-158 and G-413.

## Context

A sync over a hub with nothing new cost three calls and up to 12.5 KB at 150
records, and more as the history grew: the client listed directories whole.
A listing was one request that could not resume, so on a link that drops every
30 KB a long one never arrived, and a new phone could not catch up. A browser
had the same trouble with any file longer than a run of the link.

While reading for this we found that a device with two places (a hub and a
folder) kept one set of notes for both. Once its history was long, new records
went to the first place only.

## Decision

1. **Pages.** `list` takes `after=` and `limit=`. A page that is not the last
   carries `x-kibiina-more: 1`. Clients ask for 200 names, and check that each
   name sorts after the one before, so a broken hub cannot loop them.
2. **One question for what is new.** `heads=1` returns the last name of each
   directory under the prefix. A device lists only the directories where that
   name is past what it holds. A store that answers this is asked for news
   even when the history is short, with a whole listing once a day as before.
3. **Nothing to send, nothing asked.** A device whose own log the store is
   known to hold does not list its own directory.
4. **Notes per place.** What a place holds, when it was listed whole, the
   pointer and the key drops sent there are noted under the place's name.
   Linking a hub or naming a folder forgets the notes of that kind. The
   pointer is sent when it changes and once a day.
5. **Old and new together.** A call without `limit` gets the whole listing, so
   an older client still works. An older hub calls the new query a bad prefix,
   and the client then asks the old way. An older store that ignores `heads`
   sends every name, and the client works out the newest itself.

## Consequences

- A sync with nothing new is one request, about 600 bytes on loopback.
- A young circle learns of a lost file, or of a second device writing as the
  same member, at the daily whole listing and not at every sync, as a long
  one already did.
- The hub walks its folder for each page and each question (G-416).
- After the update each place is listed whole once.
- The browser uses pages, `ETag` and `Range`, not `after` yet (G-414).

## What would make us revisit

A real link where the hello, not the listing, is what hurts. A hub holding so
many files that walking them shows. A circle with so many devices that the
list of newest names is itself long.
