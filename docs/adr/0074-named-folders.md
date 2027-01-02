# ADR-0074: Kept folders can have names

Status: accepted 2027-01-02. Builds on 0036 and 0049. Closes G-859.

## Context

A circle keeps one tree of paths. `kibiina keep` saved a folder at its root, so
two folders kept in one circle ran into each other: files of the same name
looked like changes made apart, and `--prune` on one recorded the other as
removed. `fetch` always wrote everything, so a person who wanted the farm book
also paid for a backup kept beside it.

**What problem, for whom, at what scale?** One person, or one family, with
several things worth keeping (a book, photos, a nightly backup) and one circle.
On a paid connection, fetching only what is wanted is the difference between a
few kilobytes and hundreds of megabytes. The cost is one word to type, no new
bytes in the log and no new round trip.

## Decision

1. **A name is the first part of a path.** `keep <folder> --name photos` saves
   `a.jpg` as `photos/a.jpg`. `fetch <folder> --name photos` reads only paths
   under `photos/` and writes them straight into the folder. A name follows the
   rules of a kept path, and may have more than one part.
2. **Nothing new is written.** No new kind, no new field. A build without names
   sees an ordinary folder called `photos`.
3. **`--prune` with a name removes only under that name.**
4. **`--prune` removes only what this folder has had** (G-859), with or without
   a name: kept from it or fetched into it. Anything else the circle holds is
   listed and left. A folder that was moved or copied to a new place counts as a
   new folder until its files are kept or fetched there once.
5. **A name that holds nothing is an error** that lists the names there are.

## Consequences

- `versions` and `bring-back` use the whole path, `photos/a.jpg`.
- `fetch` without a name still writes everything, names as folders.
- A file and a name that are spelt the same get in each other's way, as a file
  and a folder do on any disk. `fetch` says so and leaves it.
- The app (`apps/`) keeps and fetches whole circles as before. Its prune is the
  safer one.
- A name is not access control. Every member can read every name.

## Revisit

If people need to stop a member reading a folder, that is a second circle, not
a name. If the app needs to offer one folder at a time, it can pass a name to
the same two calls.
