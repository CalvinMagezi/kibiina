# Screen specs for the Kibiina app

These specs expand [`docs/app/SCREENS.md`](../../docs/app/SCREENS.md); the plan
is in [`docs/app/PLAN.md`](../../docs/app/PLAN.md).

Every screen of the Android and desktop apps: what is on it, every state it can
be in, the words it shows, and what it asks of the engine. Screen builders (T9
and T10) build from here. A screen or state that is not here gets added here
first.

**The problem:** today only someone who can use a terminal can join a circle.
**The value:** a record keeper or a relative installs one thing, scans one
code, and their records survive a lost phone. Judge every screen against that
person: a farmer's relative on a cheap phone, with a poor connection.

| Spec | Screens |
|------|---------|
| [First run](screens/01-first-run.md) | Language, welcome, name, circle, eight words, check, where it lives, keep it running, permissions, unlock |
| [Adding people](screens/02-adding.md) | Invite, scan, check number, waiting, joined, refusals, by file or paste |
| [Getting records back](screens/03-restore.md) | Words, where from, progress, done, every way it can stop |
| [Home](screens/04-home.md) | The one sentence and the facts under it |
| [Records](screens/05-records.md) | List, record, add note, add photo, search, correct |
| [Files](screens/06-files.md) | Kept folders, keep, fetch, versions, changed twice, free space, sweep |
| [People and devices](screens/07-people.md) | List, device, role, place, remove, lost phone |
| [Keeper mode](screens/08-keeper.md) | Turn this device into the keeper |
| [Carry by file](screens/09-carry.md) | Save, share, open |
| [More](screens/10-more.md) | Settings, data, lock, words, updates, doctor, export, leave, delete, about |
| [Notifications and tray](screens/11-notifications-and-tray.md) | The few notifications, Android service, desktop tray |
| [Hard moments](screens/12-hard-moments.md) | States any screen can fall into |
| [Circle apps](screens/13-apps.md) | Signed web apps inside Kibiina |

Words are in [`../strings`](../strings/README.md). Colours and sizes are in
`tokens.json` and `tokens.css`. Icon drafts (vectors) are in [`icon/`](icon/).

## Colour

The app uses the MTS design system, the same colours as Agent HQ. The values are
the ones in [`brand/tokens.css`](../../brand/tokens.css). `check.py` fails on any
other colour, and on a pair that is too faint to read.

| State | Token | Shape and word as well |
|-------|-------|------------------------|
| Fine | `ok` | tick |
| Needs a look | `warn` | triangle |
| Act now | `danger` | stop sign |
| Waiting | `text_muted` | dotted circle |

- The main button is green (`primary`) with black words and a `primary_border`
  edge. In the light theme the edge is black, because green on white cannot be
  seen in sun.
- Never write green or bright blue text on a light ground. `ok` and `link` hold
  the darker values for that.
- The app follows the phone's light or dark setting. Light reads better
  outdoors. Agent HQ itself starts dark.
- Type is Clear Sans, then the system font. The font files are not in this
  repository, so bundling them is a job for the app builds.

## Rules every screen follows

1. **One main action.** One filled button, at the bottom, within thumb reach. Everything else is quieter.
2. **Nothing is lost by closing it.** A half typed note, a half typed set of words (kept in memory only, never on disk), a join in progress: coming back finds it, or says plainly what to do again.
3. **Every screen says what happens with no signal** (each spec has a "No signal" line).
4. **Never colour alone.** A state has an icon shape and a word: tick (fine), triangle (needs a look), stop sign (act now), dotted circle (waiting).
5. **Big and plain.** Touch targets at least 56 dp. Body text 18 sp. The system font size is respected up to 200 percent: screens scroll, buttons grow, nothing is cut with an ellipsis if it carries meaning.
6. **Screen readers.** Every control has a label. Progress is announced at most once every 10 seconds. The eight words are not read aloud unless the person asks.
7. **No jargon.** Never "hub", "seq", "epoch", "roster", "Noise", "sync", "key" (as in secret key) or "hash" on screen. The device that stays on is the **keeper**. The group is a **circle** (in Luganda, *ekibiina*; open question Q21).
8. **Numbers, sizes and dates** follow the phone's format. Times are stored in UTC and shown local. Sizes are "KB", "MB" and "GB" with one decimal at most.
9. **Data is money.** Before any transfer over 5 MB on a metered network, say the size and ask.

## Navigation

Phone: a bottom bar with five items, always with words under the icons:
`screen.nav.{home,records,files,people,more}`. Desktop: the same five in a side
list. The back gesture always goes one step back and never loses typed text. On
first run there is no bar until the device is in a circle.

## Roles on screen

The engine has four roles. The app offers three when inviting.

| Engine | Words | Offered | Notes |
|--------|-------|---------|-------|
| `reader` | `screen.role.reader` | yes | |
| `writer` | `screen.role.writer` | yes, the default | |
| `admin` | `screen.role.admin` | yes | At most three in a circle (the engine's limit) |
| `contributor` | `screen.role.contributor` | no | Needs record types an app defines. Shown for members who already have it |

Each role has a one line explanation: `screen.role.{reader,writer,admin,contributor}_about`.

## How a spec reads

Each screen has an id (used in code and string keys), a **layout** from top to
bottom, a **states** table, a **no signal** line and the **engine** calls. String
keys are written in full or with braces: `screen.x.{a,b}` means `screen.x.a` and
`screen.x.b`. `check.py` in `../strings` fails if a spec names a key that does
not exist, or a key exists that no spec uses.

Engine names are the commands and events of the
[engine contract](../../docs/app/ENGINE_CONTRACT.md); `check.py` fails on a name
that is not in it. Where today's engine cannot yet do what a screen needs, the spec says
**engine gap** and links a gap file.

## Shared pieces

| Piece | What it is | Words |
|-------|------------|-------|
| Header | Back arrow and title | `screen.common.back` |
| Main button | Full width, bottom | per screen |
| Quiet button | Text only, under the main button | per screen |
| Confirm sheet | Title, one or two plain lines on what happens, the action named on the button (never "OK"), and Cancel | `screen.common.cancel` |
| Progress | Step name, bar, "done of total", data used, "you can leave this screen" | `screen.common.{progress,data_used,safe_to_leave}` |
| Empty | One picture-free sentence on what will be here and the button that fills it | per screen |
| Error | What happened, what is still safe, one button | `error.<code>` and `screen.common.{try_again,close,details}` |
| Offline bar | A thin bar under the header: `screen.common.offline` | |

"Details" on an error shows the stable code, the app version and the time. It
never shows names, addresses or words.

## Secrets on screen

Screens marked **secret** (eight words, invite code, keeper address, link line):
screenshots and screen recording blocked where the system allows it (Android
`FLAG_SECURE`, macOS window sharing off), the app switcher shows a blank card,
nothing is copied to the clipboard unless the spec says so, and nothing from
them goes into logs, notifications or crash files.

## Android details every screen must survive

Rotation and process death keep the current step (not secrets: a words screen
starts again). Before the first unlock after a restart the app does nothing
(no Direct Boot data). Edge to edge layout with insets. Predictive back. Per
app language setting. 2 GB phones and 32-bit builds: no screen loads all
records at once (pages of 50). Work profiles and SD cards: kept folders are
chosen through the system picker, never by a typed path.

## Desktop details

Sleep and wake, fast user switching and two users on one computer: each user has
their own circle and tray icon. Long and non ASCII paths. A file held by
antivirus is retried, then named. Windows firewall and macOS local network
prompts are explained before they appear. High screen scaling. Where there is
no tray, closing the window asks whether to keep running.

## Not settled

- The icon files are drafts and have not been seen on a device.
- Luganda has not been read by a native speaker (G-539).
- Whether "circle" or "kibiina" is the word people see (Q21).
- Nothing here has been tried with a person or on a device.
