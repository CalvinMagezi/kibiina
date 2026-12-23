# Files

Kept files: whole folders (accounts, scanned pages) copied into the circle so
they survive a lost device. Only people who need this use it; a phone-only
relative may never open it.

## Kept folders `files`

Layout: list of folders this device keeps, each with its state; then files the
circle has that this device could fetch; main button "Keep a folder".

| State | Shows |
|-------|-------|
| Empty | `screen.files.{empty,empty_about,keep_folder}` |
| Folder up to date | Tick, `screen.files.kept` with last saved time |
| Saving now | `screen.common.progress` |
| Waiting to send | Dotted circle, `screen.files.waiting` with size |
| Keeper has no room | Triangle, `error.keeper.full` |
| Folder missing (unplugged, renamed, permission removed) | `screen.files.folder_gone`, button to choose again |
| Some files skipped | `screen.files.skipped` with each name and why: `skip.{link,not_a_file,bad_name,too_large,changed_while_reading,unreadable,local_changes,not_available}` |
| In the circle but not here | Row under `screen.files.elsewhere` with size and "Fetch" |

No signal: keeping works and waits to send. Engine: `files.list`, `files.keep`, events `files.changed`, `progress`.

## Fetch `fetch`

Layout: what will be fetched, size, free space here, where to put it, main
button "Fetch".

| State | Shows |
|-------|-------|
| Plan ready | `screen.fetch.{title,size,free,into}` from `files.fetch_plan` |
| Not enough room | `screen.fetch.no_room`; which files fit, smallest first |
| `confirm.needed` (large on mobile data): `error.confirm.needed`, or | Sheet `screen.joined.{big,big_wifi,big_now}` |
| Running | Progress and data used; safe to leave; resumes, never restarts a big file from zero |
| Done | `screen.fetch.done` with counts and `screen.files.skipped` |
| Pieces not arrived yet | `screen.fetch.not_yet` |

Nothing is ever written over without saying so first. Engine: `files.fetch_plan`, `files.fetch`, `engine.cancel`.

## Older versions `versions`

Layout: one file's versions newest first: date, who, size; "Bring back" writes a
new file beside the current one.

| State | Shows |
|-------|-------|
| Normal | `screen.versions.{title,current,bring_back}` |
| Changed on two devices | Both at the top, `screen.versions.two_changes` with "Bring back" for the other one |
| Removed version (freed space) | `screen.versions.freed` with the date |
| Brought back | `screen.versions.saved_as` with the new name |
| Not here yet | `screen.fetch.not_yet` |

No signal: versions held here can be brought back. Engine: `files.versions`, `files.bring_back`.

## Free up space `free_space`

Removes copies on this device that the keeper or folder already holds. It never
touches the person's own files.

| State | Shows |
|-------|-------|
| Preview | `screen.free_space.{title,about,can_free,do}` from `files.tidy_plan` |
| Some not sent yet | `screen.free_space.not_sent`: those stay |
| Done | `screen.free_space.done` |
| Nothing to free | `screen.free_space.nothing` |

Engine: `files.tidy_plan`, then `files.tidy`.

## Remove old versions `sweep`

Only for the device that is the keeper or owns the folder. Two steps: preview,
then confirm.

| State | Shows |
|-------|-------|
| Choose | `screen.sweep.{title,about,keep_n,older_than}` |
| Preview | `screen.sweep.preview` with versions and size from `files.sweep_plan` |
| Cannot | The error's words; nothing is removed |
| Confirm | Sheet `screen.sweep.{confirm_title,confirm_body,confirm}`: this cannot be undone |
| Done | `screen.sweep.done` |

Engine: `files.sweep_plan`, `files.sweep`.
