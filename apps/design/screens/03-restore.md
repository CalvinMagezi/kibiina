# Getting records back

For the worst day: the phone is gone. The person has the eight words on paper
and somewhere the records live (the keeper, a folder). They may be stressed and
not the person who set it up. One step per screen, and never blame them.

## Type the words `restore_words` (secret)

Layout: eight numbered fields, one focused at a time, suggestions above the
keyboard from the word list, "next" moves on. Paste into a field is allowed
only one word at a time.

| State | Shows |
|-------|-------|
| Normal | `screen.restore_words.{title,why,word_n}` |
| Not a word | Under that field: `screen.words_check.not_a_word` with the nearest suggestions |
| All eight are words | Button on: `screen.common.continue` |
| Left the screen | Fields cleared; `screen.restore_words.cleared` |

Words are English even in Luganda (`screen.words_check.english`). Four letters are enough.

No signal: works up to here. Engine: `words.list` for suggestions.

## Where are your records `restore_from`

Layout: rows, best first: keeper found on this network, scan or type the
keeper's address, a folder, a saved file.

| State | Shows |
|-------|-------|
| Looking for a keeper | `screen.restore_from.{title,looking}` |
| Keeper found | Row with its name: `screen.restore_from.found` |
| None found after 15 seconds | `screen.restore_from.none_found`, the other rows stay |
| Address | `screen.restore_from.{scan_address,type_address}` |
| Folder | `screen.restore_from.folder`, system picker |
| File | `screen.restore_from.file`. **Engine gap:** a saved `.circle` file cannot be used to get records back yet ([G-535](../../../docs/gaps/G-535.md)). Hide this row until it can |
| Local network refused | `screen.permission.network_refused` |

No signal: folder works; keeper only on the same Wi-Fi or hotspot (`error.not_same_network`). Engine: `restore.start`, event `peer.seen`.

## Progress `restore_progress`

Layout: a list of steps with a tick, the current one with a bar and count, data
used, "you can leave this screen". The engine names each step with a code; the
words are `step.{checking_words,finding_circle,copying_records,checking_records,adding_device}`.
The same codes and `step.{making_circle,sending,receiving,saving_files}` serve every other progress bar.

| State | Shows |
|-------|-------|
| Running | `screen.restore_progress.title`, `step.*`, `screen.common.{progress,data_used,safe_to_leave}` |
| Slow | [Slow signal](12-hard-moments.md#slow-signal) |
| Big copy on mobile data | `screen.joined.{big,big_wifi,big_now}` |
| Stopped (app closed, signal lost) | `screen.restore_progress.{stopped,resume}`: the same words are asked again only if the app was closed |
| Another device is restoring right now | `screen.restore_progress.{busy,busy_wait,take_over}`; take over is offered after 2 minutes, with `screen.restore_progress.take_over_warning` (ADR-0041) |
| Another device took over | `error.restore_taken_over`, start again on this device from nothing (no records are lost) |

Engine: `restore.start`, `engine.cancel`, events `progress`, `data.used`.

## It worked `restore_done`

| State | Shows |
|-------|-------|
| Done | `screen.restore_done.{title,count,newest,older_warning}` |
| Restored, but the keeper does not know this device yet | `screen.restore_done.keeper_unknown`: ask someone who looks after the circle to open their app once, or, if nobody is left, restart the keeper (G-298) |
| Lost device | Main button `screen.restore_done.remove_lost`, goes to [Lost my phone](07-people.md#lost-my-phone-lost). Quiet `screen.restore_done.later` |

Then the normal first run steps: where this device lives, keep it running.

## Ways it stops

| Code | Words | Then |
|------|-------|------|
| `words_wrong` | `error.words_wrong` | Back to the words, kept filled |
| `words_old` | `error.words_old` | A newer card exists: use it |
| `words_other_circle` | `error.words_other_circle` | Start again |
| `keeper_refused` | `error.keeper_refused` | How to add this device on the keeper |
| `not_found` | `error.records_not_found` | Choose another place |
| `storage_full` | `error.storage_full` | Show how much is needed, free space, resume |
| `already_in_circle` | `error.already_in_circle` | Home |
