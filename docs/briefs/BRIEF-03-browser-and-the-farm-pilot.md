# Session brief 3: the browser build and the farm pilot slice (M5 to M7)

For: the coding sessions after BRIEF-02. Read `docs/BUILD_PLAN.md` M5 to M7,
`docs/CONSUMERS.md` (the farm first), `docs/HOSTING.md`, `docs/LAB.md`, and the
probe reports collected so far. Same ground rules as brief 1.

The aim is concrete: the farm manager's iPad and a relative's phone are in a
circle with the owner's laptop, through a free static page and a blind store, and
a relative can add old records and see them appear for the others.

## Before you start: two decisions from the maintainer

1. **Host.** Read the probe results and `docs/HOSTING.md`. Ask the maintainer which host was chosen and why. Do not pick one for them.
2. **Blind store.** Ask which store was chosen (Q3). Check its terms for business use, whether a browser can talk to it directly (cross-origin rules), whether put-if-absent is atomic, and how credentials are scoped. Write the findings in `docs/HOSTING.md` with dates.

If either is undecided, build against the folder store and a small stand-in
adapter, and say so.

## Part 1: the browser build

1. Compile `kibiina-core`, `kibiina-store` and the sync logic to WebAssembly. Keep the build reproducible and record the output size in `docs/measurements.md`.
2. A TypeScript wrapper with the seven calls in `docs/CONSUMERS.md`. Sketch to start from, change it if the code disagrees:

   ```ts
   createCircle(tag: string): Promise<{ circle: Circle; recoveryCard: RecoveryCard }>
   circle.invite(role: Role, kinds?: string[]): Promise<Invite>      // text + QR data
   joinCircle(invite: string): Promise<Circle>
   circle.append(kind: string, payload: unknown): Promise<EntryRef>
   circle.entries(query?): AsyncIterable<EntryView>                   // author, road, clock flags
   circle.onChange(cb): Unsubscribe
   circle.health(): Promise<Health>
   circle.restoreTest(): Promise<RestoreResult>
   circle.exportBundle() / importBundle(file)
   circle.checkpoint() / circle.proof(checkpoint)
   ```

   Count the calls honestly. If a consumer needs more than seven in its first month, record that as a gap.
3. IndexedDB store, with OPFS only if the probe showed it works on the iPad. A one-writer lock across tabs (S43). Crash safety (S40).
4. The blind store adapter for the chosen store, with polling on open, on a timer while visible and on a button.
5. Bundle signing and a service worker that refuses unsigned updates (threat model, mitigation 2). Updates apply only when the user taps "update".
6. Blobs: downsized photos, 64 KiB chunks, thumbnails inside the entry, resumable upload (spec 07, S46).

**Checkpoint G:** `examples/ledger-pwa` runs on a laptop browser with two tabs
as two devices, converges, survives a killed tab and shows health. Show the maintainer.

## Part 2: the iPad and the phones

1. Put the example on the chosen host. the owner installs it on the iPad and a phone.
2. Run scenarios S40 to S44 and record each result in `docs/LAB.md`. Be suspicious of anything that passes on the first try on iOS.
3. Answer S41 from the probe's canary data and write down the rule the real app must follow (for example "always ask for persistent storage, and show a warning if the answer is no").
4. Measure S48 on the oldest phone the maintainer has.

**Checkpoint H:** iPad and phone in one circle with the laptop. the owner writes on
the iPad offline, goes online, sees it on the laptop.

## Part 3: people, not code

These are the scenarios that decide whether this is worth anything.

1. **S49**: a relative joins from an invite on her own phone. Use the script in `docs/LAB.md`. Do not help. Log every pause.
2. **S51**: she adds 20 records from a paper book. Check attribution and that she cannot change existing rows.
3. **S50**: the farm manager records a day offline; the owner sees it within 15 minutes of Wi-Fi.
4. **S52**: the iPad is declared lost, removed, and a new one joined.
5. Fix what confused real people before adding any feature.

**Checkpoint I:** the owner reads the results log and decides whether the pilot can
start. If a relative could not join unaided, the join flow is the next task.

## Part 4: M6 and M7, in parallel

- Keep the weekly soak running. Triage new gaps within a week.
- M7: the farm app in its own repository adopts the wrapper. Its ledger tables, import pipeline (workbook to drafts) and screens are its own work. This repository supplies the library and the example only.
- The bookkeeping adapter lives in a separate crate that depends on both the circle and the books ledger. The books ledger stays local-only by its own boundary test.
- Decide with the maintainer about a personal assistant app (Q10) after the dogfood week.

## What to keep asking

- What would a relative with a cheap phone and a bad connection do here?
- How many minutes, bytes and things to remember did this just cost her?
- What is the worst day, and does the app say plainly what to do?
