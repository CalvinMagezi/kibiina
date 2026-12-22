# Lab run: Mac Apple M4 Pro

- started: 2026-12-08T18:43:46Z (UTC)
- verdict: **PASS**, 3 parts passed, 0 failed, 15 s in all
- kit: docs/LAB-RUN-1.md, scripts/lab/lab-run.sh

## The device

| What | Value |
|------|-------|
| label | Mac Apple M4 Pro |
| model | Mac16,8 |
| os | macOS 27.2.1 |
| kernel and chip | Darwin 27.2.0 arm64 |
| cpu | Apple M4 Pro, 12 cores |
| memory | 24576 MB |
| free disk where results go | 27125 MB |
| battery before | 68%, Battery Power |
| battery after | 68%, Battery Power |

## The command

| What | Value |
|------|-------|
| version | kibiina 0.0.0 |
| built from | 17782fe |
| sha256 of this file | 496eedc22d0f7fae7782c826899a194e937ce976ffab57643dde677c9241200f |
| size | 4786256 bytes |
| start-up (mean of 5 runs of --version) | 6 ms |
| commands | setup doctor init request invite join sync hub link app keep fetch add list members export import remove place status check restore restore-test new-words checkpoint proof verify completions  |
| has hub, link | yes, yes |
| has check (trusted open), verify | yes, yes |

Every build says 0.0.0 (G-191), so "built from" is how builds are told apart.
All three devices must show the same commit or tag, or the cross-device steps prove
nothing. The sha256 differs between chips and is only for checking one file.

## kibiina doctor (on an empty home, so the circle line is expected)

~~~text
kibiina 0.0.0  (home: <temp>)

This machine
  note  the folder holding `kibiina` is not on your PATH, so a new terminal may not find it
        add this line to your shell's start-up file (~/.zshrc or ~/.bashrc):  export PATH="<build folder>:$PATH"
  FIX   this device is not in a circle yet (there is no Kibiina folder here)
        run `kibiina setup` (it asks whether to start a circle, join one, or get one back)
kibiina: see the lines marked FIX above
~~~

## Parts

~~~text
result: 3 passed, 0 failed
  ok    device check, 200 records (2 s)
  ok    device check, 500 records (4 s)
  ok    dogfood smoke test (keep, sync, fetch, hub loop) (8 s)
~~~

## Device check, 200 records

~~~text
kibiina device check
device label: Mac Apple M4 Pro
command: kibiina 0.0.0
os: Darwin 27.2.0 arm64
cpu: Apple M4 Pro, 12 cores
memory: 24576 MB
free disk: 27125 MB
records: 200
time, start a circle: 102 ms
time, write 200 records: 1226 ms
time, first sync: 49 ms
time, join by code: 26 ms
time, second device receives: 47 ms
time, list (replay): 28 ms
time, round trip: 58 ms
time, restore-test: 0.1 s
time, restore on a blank home: 144 ms
steps:
  ok    starts a circle and prints the recovery card
  ok    the card shows eight words
  ok    writes 200 records
  ok    sends them to the shared folder
  ok    a second device joins by code
  ok    the second device receives everything
  ok    the second device lists all 200 (list took 28 ms)
  ok    a record written on the second device reaches the first
  ok    writes a .circle file to carry by hand
  ok    a third device reads that file
  ok    the third device has all 201 records
  ok    status answers
  ok    restore-test passes (the eight words rebuild the circle in 0.1 s)
  ok    a blank device gets 201 records back from the words
result: 14 passed, 0 failed
~~~

## Device check, 500 records

~~~text
kibiina device check
device label: Mac Apple M4 Pro
command: kibiina 0.0.0
os: Darwin 27.2.0 arm64
cpu: Apple M4 Pro, 12 cores
memory: 24576 MB
free disk: 27125 MB
records: 500
time, start a circle: 98 ms
time, write 500 records: 3640 ms
time, first sync: 55 ms
time, join by code: 26 ms
time, second device receives: 84 ms
time, list (replay): 30 ms
time, round trip: 59 ms
time, restore-test: 0.1 s
time, restore on a blank home: 167 ms
steps:
  ok    starts a circle and prints the recovery card
  ok    the card shows eight words
  ok    writes 500 records
  ok    sends them to the shared folder
  ok    a second device joins by code
  ok    the second device receives everything
  ok    the second device lists all 500 (list took 30 ms)
  ok    a record written on the second device reaches the first
  ok    writes a .circle file to carry by hand
  ok    a third device reads that file
  ok    the third device has all 501 records
  ok    status answers
  ok    restore-test passes (the eight words rebuild the circle in 0.1 s)
  ok    a blank device gets 501 records back from the words
result: 14 passed, 0 failed
~~~

## Dogfood smoke test

~~~text

== B reads, then writes its folder
Done. 4 new, 0 already held, 1 sent.
Done. 2 written, 0 removed, 0 already the same.

== the two folders match

== the shared folder holds no readable names

== a hub round: sync --every keeps going until it is stopped

PASS: keep, sync, fetch and the hub loop work on this device.
~~~

## By hand (fill in, or leave blank)

- Anything slow, odd or hard to follow:
- Data used (phone only: Settings, Connections, Data usage, before and after):
- Battery saver or low power mode on? (yes or no):
- Device got hot? (no, warm, hot):
- Install route used (release file, carried file, built from source) and how long it took:

The cross-device steps are in the file made by scripts/lab/lab-pair.sh.
