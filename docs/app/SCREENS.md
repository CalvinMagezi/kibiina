# The Kibiina app: screens and details

Input for T8, T9 and T10. A starting spec, not a final design. The engine calls
behind each screen are in [`ENGINE_CONTRACT.md`](ENGINE_CONTRACT.md).

## Rules

- Written for a farmer's relative on a cheap phone. No "hub", "seq", "epoch",
  "roster" or "Noise" on screen. Say "keeper" for the device that stays on.
- One main action per screen. Works one handed. Big touch targets, readable in
  sunlight, the system font size is respected, screen reader labels, never
  colour alone.
- Every screen says what happens with no signal, and nothing is ever lost by
  closing it.
- Every string lives in the strings files. English and Luganda.
- Neutral greys until the owner picks colours. Light and dark.

## Navigation

Phone: Home, Records, Files, People, More. Desktop: the same five in a side
list. Tray menu: status line, Sync now, Open, Pause, Quit.

## First run

| Screen | Content | States and details |
|--------|---------|--------------------|
| Welcome | Three choices: Start a new circle, Join one, Get my records back | Language picker first |
| Name this device | Suggested name, editable | An empty name is refused; never "this device" (G-290). The name cannot change later (G-487) |
| Name the circle | Plain examples | |
| Your eight words | Shown once, write them on paper | Screenshots blocked on Android; no copy button; not spoken aloud unless asked; a card can be printed on desktop |
| Check the words | Ask for three of the eight | Skipping is allowed, with a standing warning on Home |
| Keep it running | Why, then ask for the battery exemption and start at login | Steps for each phone maker with pictures; "not now" is allowed |
| Permissions | Camera only when scanning; notifications; local network | Each explains itself before the system prompt, and has a path when refused |

## Adding people and devices

| Screen | Details |
|--------|---------|
| Invite | Pick a role in plain words (Can look, Can add records, Looks after the circle). Shows a QR code that expires, with the time left |
| Scan | Camera, torch, "can't scan?" gives paste or file |
| Check number | The same number on both screens; both confirm |
| Waiting | "Ask them to approve"; cancel; carries on after the app restarts |
| Joined | First sync with progress and data size; safe to leave |
| Refusals | Expired code, wrong number, not allowed, different version, not on the same network: each says what to do |

## Get my records back

Type the words with suggestions from the word list and a check for each word.
Choose where from (keeper on this network, address by QR or paste, folder,
file). Progress in steps (G-092). Ends with: records back, newest date, and a
"remove the lost device" button. Handle: the keeper refuses the new device
(G-298), a restore stopped half way (ADR-0041), no keeper found.

## Home

One sentence of truth: "Your records are safe", or what is wrong and one button
to fix it. Then: last synced, records waiting to leave this device, copies and
places, words tested, keeper reachable, data used today. Never show "safe" while
unsent records exist.

## Records

A list, newest first, with who and when. Add a note; add a photo (compressed,
size shown); search; filter by person. Kept files never appear as raw records
(G-320). The empty state says what a record is. Undo means a new correcting
entry, and says so.

## Files

Kept folders with their state; keep a folder; fetch to a folder (show the size
before using data, check free space); older versions and bring back; "changed on
two devices" shown plainly; free up space; remove old versions with a preview and
a confirmation.

## People and devices

A list with name, role, last seen, and this device marked. Change role, note
where a device lives, remove (say what removal does and does not do: they keep
what they already saw). After a removal, show the key change finishing and what
to do on the keeper (ADR-0043). Lost my phone: a guided path.

## Keeper mode

Turn this device into the keeper: on or off, address shown as a QR code, devices
seen, space used and limit, share per device, warnings for sleep, unplugged, low
battery, low disk. Name the device that keeps.

## Carry by file

Save a file and share it (share sheet on Android); open one you received; "0
new" when it is a repeat. Register the file type on all three systems so tapping
a file opens the app.

## More

Language; data: Wi-Fi only, daily limit, pause; battery; lock the app with the
device's screen lock; test my words; new words; updates (version, what changed,
go back one); check this device (with fix buttons); export everything in a
readable form; leave the circle; delete from this device (strong confirmation,
says if this is the last copy); licences; about.

## Notifications

Few: the keeper has been unreachable for a day; records not sent for three days;
someone asks to join; a device was added or removed; an update is ready; the
words were never tested after a week. The Android service notification is quiet
and says when it last synced.

## Words for hard moments

No signal; slow signal (say the wait, G-283; never "still working" while
unreachable, G-321); gave up once, not twice (G-319); disk full; clock wrong
(ADR-0042); two admins removed each other; database damaged; engine stopped and
started again; update failed and was undone.

## Small details that bite

- A phone moves between Wi-Fi and mobile data in the middle of a sync: resume,
  never start a big file again from zero.
- Metered networks: notice them and ask before large transfers.
- Android: rotation, process death, Direct Boot (nothing before the first
  unlock), work profiles, SD cards, per app language, back gesture, predictive
  back, edge to edge, 32-bit, 2 GB of memory.
- Desktop: sleep and wake, fast user switching, two users on one computer, paths
  with non ASCII letters and very long paths, antivirus locking files, the
  Windows firewall prompt, the macOS local network prompt, Login Items, high DPI,
  old graphics cards, systems with no tray.
- Security: hide the app switcher preview on secret screens; secrets never in
  logs, crash files, notifications or the clipboard; think of a stolen unlocked
  phone and of a pairing code read over a shoulder.
- Time: store UTC, show local, tolerate wrong clocks.
- Numbers and dates in the person's format.
- Moving from the command line to the app: join the existing circle as a new
  device, never by copying keys.
- Uninstall: warn that this deletes the local copy. Android backup of app data is
  off (no third party copy).
- Logs: local only, short, a "share report" button that shows exactly what it
  sends, with names and addresses removed.
