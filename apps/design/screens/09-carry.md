# Carry by file

No network at all: one device saves a file, another opens it. The file is
sealed, so it is safe on a chat or a USB stick: nobody without the circle's
keys can read it.

## Save and share `carry_out`

Reached from More and from Home when the keeper is away.

| State | Shows |
|-------|-------|
| Normal | `screen.carry.{title,about,save,share}` with the size |
| Large (over 16 MB) | `screen.carry.large`: chat apps may refuse it. The file holds the pictures on records, so `screen.carry.without_pictures` makes a smaller one |
| Saving | `screen.common.progress` |
| Saved | `screen.carry.saved` with the file name `name-date.circle` |
| No room | `error.disk.full` |

Android uses the share sheet; desktop a save dialog. Engine: `transfer.export`.

## Open a received file `carry_in`

The app registers the `.circle` file type on Android, Windows and macOS, so
tapping the file opens it here.

| State | Shows |
|-------|-------|
| Asked first (Android) | `screen.carry.confirm`: any app on the phone can hand over a file |
| Reading | `screen.carry.reading` |
| New records | `screen.carry.got` with the count |
| Nothing new | `screen.carry.nothing_new` (opening the same file twice is fine) |
| Some entries refused | `screen.carry.refused` with the count |
| From another circle | `error.file.other_circle` |
| Damaged or not ours | `screen.carry.damaged` |
| This device not in a circle | `screen.carry.join_first`, with join and get-records-back buttons |

No signal: all of it works. Engine: `transfer.import`.
