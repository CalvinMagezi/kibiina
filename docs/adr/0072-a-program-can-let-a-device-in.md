# ADR-0072: A program can let a device in

Status: proposed. Built on 0013 and 0023.

## Context

A circle's owner may run another program on the same devices (an assistant that
can run commands on them), and want to add a device with one approval instead of
carrying two codes and a secret line between terminals. That program has to read
what the command says, and it has to carry the hub's line to the new device.

The line holds the hub's secret. Carried in plain text it would sit in the
program's memory and logs and in the list of running commands. A careful program
also refuses to carry anything that looks like a password in an address.

**What problem, for whom, at what scale?** Adding a device takes three copies by
hand between two terminals, which a person who does not use a terminal cannot do
at all. With this, an owner with several old laptops and tablets adds each with
one tap on a phone.

## Decision

1. `status --json` and `init --json` print one line of JSON with `"v":1`.
   `status --json` makes no device key on a device that has none.
2. `invite --with-link` also prints the hub's line **sealed to the agreement key
   in the request** (`kib1-link-`, the sealed box of spec 01), never in plain
   text. `join --hub` and the other commands that take a hub line take this code
   too, and only that device can open it.
3. `invite` run again for a device that is a member already gives the keys again
   and writes nothing (as pairing does, ADR-0053).

## Consequences

- The program passes three codes and learns nothing that opens the circle.
- A sealed box is not signed, so whoever can change what reaches the new device
  could point it at another hub. That hub reads nothing (ADR-0023), and the same
  person could already swap the invite, which the invite number guards against
  (spec 02).
- The request code of a hybrid device makes the sealed line about 2,600
  characters.
- A device added this way still gets every record in the circle, like any
  member. Holding sealed copies without reading them is the hub's job.

## Revisit

When a program needs more than these two answers, give it the engine protocol
(`kibiina engine run`) and not more `--json` flags.
