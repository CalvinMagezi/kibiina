# ADR-0066: Say when a newer build wrote something

Status: accepted 2026-12-23 under the maintainer's instruction to clear the
debt and take the recommended answers. Answers G-282 for builds from now on.

## Context

Phones do not update on one day. A build that met a record it did not know said
nothing: a person saw an older version of a file, or a shorter list, and trusted
it. Only lab devices run Kibiina today, so this is the last cheap moment to make
every build able to say it.

## Decision

1. Kinds that start with `kibiina.`, `keep.` or `app.` belong to Kibiina. A new
   kind of record from Kibiina takes one of them. A build refuses to let an app
   write one it does not know.
2. A device says that another one runs a newer build when it holds from it: a
   counted record of one of those kinds that it does not know, a `keep.` record
   or a release entry in a newer layout, or a control entry from an admin that it
   cannot read.
3. It is said in health (so `status`, and any app that shows health), and after
   `sync` and `fetch`.
4. Nothing changes in what counts, in any format or in any hash.

## Consequences

* A newer build must keep new things inside these kinds, or raise the layout
  number at the start of the record. Otherwise older builds stay silent.
* Damaged records are not called newer.
* A hostile member could write such a record to make others think they are out
  of date. The names are shown, and removal is the cure.
* Builds from before this say nothing. All lab devices should be updated once.

## Revisit

When a second format version of the entry itself is needed.
