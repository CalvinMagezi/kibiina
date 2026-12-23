# Lab results

One text file per device per run, written by `scripts/lab/lab-run.sh` and
`scripts/lab/lab-pair.sh` (see `docs/LAB-RUN-1.md`).

- `<date>-<device>.md`: the device, the command, the device check and the dogfood test, with times.
- `<date>-<device>-crossdevice.md`: the steps of the circle carried between devices, with times.

Rules:

- Text only. No photos, no databases, no logs, no binaries.
- A plain label for the device. No names of people, places or accounts. The scripts remove your home folder, user name and computer name from what they write. Read the file before you commit it.
- Do not edit a result afterwards. Add a new file for the next run and say what changed.
- Anything surprising gets its own file in `docs/gaps/`, with the result's file name.
