# ADR-0059: Private files on Windows

Status: accepted 2026-12-23 and built. The Windows rule for G-133 (part of G-261).

## The problem

On Linux, macOS and Android a secret is kept from other accounts by its file
mode. Windows has no mode. A new file takes its folder's list of who may read
it. So the device key, the database with the circle's keys, the hub's secret
and the recovery card were as private as wherever they happened to be put. A
folder on a second disk or the public folder that Windows shares is open to every
account, and a keeper's Windows machine in a shop often has several.

## Decision

1. The default folder on Windows is `%LOCALAPPDATA%\kibiina`: inside the
   person's own profile, private from the start, and not copied to other
   machines by a roaming profile.
2. A folder Kibiina makes (or finds empty) and every secret file that is not in
   a private folder gets a list of its own: this account and the system, with
   nothing taken from above. A folder that already holds things is left alone.
3. A new secret file is opened with no sharing, and its list is set before
   anything is written, so no other account can read it in between.
4. If the drive cannot keep others out (FAT, some network shares), the home
   folder and its keys are refused. A file the person asked to carry away (a
   code, the recovery card) is still written.
5. The list is set and read with `icacls` and `whoami`, which ship with every
   Windows, run by their full path in `System32`.

## Why not the other ways

* **Calling the Windows functions.** They need `unsafe`, which our crates do not
  have (hard rule 6).
* **A crate that wraps them.** The ones found are old or unmaintained. It would
  be a new thing to trust with exactly the job that protects the keys.
* **Only relying on the profile folder.** It does nothing for `--home` elsewhere
  or for files written outside it.
* **Encrypting the secrets with DPAPI.** Good, and not instead of this. It
  belongs to the desktop app (thread T7), which may add it on top.

## Consequences

Making a new home starts two or three short programs. An ordinary command on an
existing home starts none, except where the folder is not private. An
administrator of the machine can still take the files, as `root` can on Linux.
Not tried on a FAT stick or a network share: that they are refused is what
`icacls` documents, not something we have seen.

## What would make us revisit

A wrapper we trust that sets the list without starting a program, or a Windows
keeper whose antivirus or policy blocks `icacls`.
