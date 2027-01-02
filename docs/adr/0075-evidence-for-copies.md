# ADR-0075: Say what is known about a copy, and nothing more

Status: accepted 2027-01-02. Builds on 0012, 0036 and 0072. Closes G-860.

## Context

A device could be in a circle, with a shared place named, and hold the only
copy of everything. `status --json` said which route was set and nothing about
whether anything had travelled, whether the place could be read back, or
whether the words had ever rebuilt the circle. A program reading it (HQ) could
only report membership, which a person reads as "backed up".

**What problem, for whom, at what scale?** A family or a small farm with one
phone and one cheap drive or an old computer. They find out that a backup was
never made on the day the phone is lost, and then everything is gone. Saying it
before that day costs one line of text. Without `--probe` or `check-copy` it
costs no data at all.

## Decision

Five things are kept apart, because each can be true without the next:

| What | Where it comes from |
|---|---|
| Joined | the membership in the log |
| Route set | a hub or a shared folder is named |
| Copying | `sent_ms`, `unsent_records`, and with `--probe` `reach` and `waiting_pieces` |
| Verified | `checked_ms`, `check_ok`, `check_current`, written by `check-copy` |
| Restore tested | `restore_tested_ms`, written by `restore-test` |

1. **`status --json` gains `copies`**, one entry for each place, and
   `restore_tested_ms`. The list is present and empty when there is no route.
   A fact this device does not have is left out. `v` stays 1 and no field
   changes its meaning, so an older reader is not affected.
2. **`--probe`** asks each place whether it answers. It is off by default
   because asking a hub uses data.
3. **`check-copy`** reads a place back and rebuilds from it alone: every record
   this device holds, the newest version of each kept file and database, and
   the pieces of pictures and app files held here. It writes nothing to the
   place. Before a large read from a hub it says the size and asks.
4. **A sync refuses a shared folder that went away** (G-860).

## What this does not show

- That the place is on another disk or in another building. A shared folder on
  the same disk passes every check and is lost with the disk.
- That a place will still be there tomorrow. `checked_ms` gives the age.
- That another device has fetched anything. A restore on a second device is the
  only proof of that, and `restore-test` covers records, not the words card.
- A picture or app file this device holds no piece of is not looked for.

## Consequences

- A hub is still started by hand. Joining a circle starts no service, and
  providing a keeper automatically would need its own decision.
- A build that knows `--probe` can be told from one that does not, by
  `unknown option --probe`.
