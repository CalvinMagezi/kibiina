# ADR-0073: Data beside a photo on a record

Status: proposed. Built on 0004, 0058 and 0069.

## Context

A small program on a hub (a sensor reader, say) wants to write one record that
holds words for a person, a photo, and a few fields a machine reads later. The
layout of ADR-0069 has the words, the mark of ADR-0058, then one JSON object
that holds only `photo`. `records.add` refused the mark in `text` when a photo
came with it, so there was no place for the fields, and `records.list` gave no
`data` for a photo record.

**What problem, for whom, at what scale?** A person who looks after a pen or a
tank wants the picture and the readings to be one record, not two that drift
apart. A reading that has no picture and a picture that has no reading both lose
the other half the day someone asks "what was it when this was taken". The cost
is a few hundred bytes a record, the same bytes the program writes today.

## Decision

1. **`records.add` takes an optional `data` string** (secret, like `text`).
   Without a photo the record is the words, the mark, then `data`: the same
   bytes a caller gets today by putting the mark in `text`.
2. **With a photo** the object after the mark is
   `{"photo":{...},"data":"<the string as given>"}`. The string is kept exactly
   as given and the engine never parses it (ADR-0004). A photo record without
   `data` is byte for byte what ADR-0069 wrote.
3. **`records.list` gives it back as `data`**, for a photo record as for any
   other. It is the program's business, so the engine does not look inside.
4. **Refused with `request.bad_params`, param `data`:** a `data` that is empty,
   that is not a string, or that holds the mark; and a `data` given while `text`
   holds the mark already (one place for it). With a photo, a mark in `text`
   stays refused as before (param `text`). Words and data together stay within
   32 KiB (`file.too_large`).
5. **Older builds lose nothing they showed.** They read the object for `photo`
   only, so they show the words and the photo and ignore `data`. A `data` that
   is not a string (a number, an object, written by another program) is
   ignored by this build the same way: the record lists with its words and
   photo and no `data`. The browser library's layout (ADR-0016) has no
   `data` beside its photo and is read as before.

## Consequences

- No change to the protocol, the spec or any other layer. Android, the desktop
  app and the browser library do not send `data` and need no change.
- Search reads the words, not the data (as in ADR-0069).
- A program that sends a string the person must read should put it in `text`.
- The photo record's `data` is a string inside a JSON object, so its quotes
  are escaped once more inside the record. A reader that wants the original
  reads `data` from the list, not the raw record.

## Revisit

If a program needs the engine to search or sort by a field, give that program
its own kind and records (ADR-0058), not a parser in the engine.
