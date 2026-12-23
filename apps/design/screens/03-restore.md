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
| File | `screen.restore_from.file`, system picker, with `screen.restore_from.one_at_a_time` under it. Sends `source` `file` and `path`. The engine updates that file in place (ADR-0065) |
| Local network refused | `screen.permission.network_refused` |

No signal: folder works; keeper only on the same Wi-Fi or hotspot (`screen.common.same_network`). Engine: `restore.start`, event `peer.seen`.

## Progress `restore_progress`

Layout: a list of steps with a tick, the current one with a bar and count, data
used, "you can leave this screen". The engine names each step with a code, and the
words are `step.{connect,search,fetch,check,write}`. The same words serve every
progress bar, with `step.{unlock,send,wait_approval,wait_network}`.

| State | Shows |
|-------|-------|
| Running | `screen.restore_progress.title`, `step.*`, `screen.common.{progress,data_used,safe_to_leave}` |
| Slow | [Slow signal](12-hard-moments.md#slow-signal) |
| Big copy on mobile data | `screen.joined.{big,big_wifi,big_now}` |
| Stopped (app closed, signal lost) | `screen.restore_progress.{stopped,resume}`: the same words are asked again only if the app was closed |
| Another device is restoring right now | `screen.restore_progress.{busy,busy_wait,take_over}`; take over is offered after 2 minutes, with `screen.restore_progress.take_over_warning` (ADR-0041) |
| Another device took over | `error.restore.turn_taken`, start again on this device from nothing (no records are lost) |

Engine: `restore.start`, `engine.cancel`, events `progress`, `data.used`.

## It worked `restore_done`

| State | Shows |
|-------|-------|
| Done | `screen.restore_done.{title,count,newest,older_warning}` |
| Restored, but the keeper does not know this device yet | `screen.restore_done.keeper_unknown`: ask someone who looks after the circle to open their app once, or, if nobody is left, restart the keeper (G-298) |
| Restored from a file | Also `screen.restore_done.no_pictures` (G-840) |
| The file could not be written back | `screen.restore_done.keep_file` |
| Lost device | Main button `screen.restore_done.remove_lost`, goes to [Lost my phone](07-people.md#lost-my-phone-lost). Quiet `screen.restore_done.later` |

Then the normal first run steps: where this device lives, keep it running.

## Ways it stops

| Code | Words | Then |
|------|-------|------|
| `words.wrong` | `error.words.wrong` | Back to the words, kept filled |
| `words.unknown` | `error.words.unknown` | Back to that word |
| `words.replaced` | `error.words.replaced` | A newer card exists: use it |
| `keeper.refused` | `error.keeper.refused` | How to add this device on the keeper |
| `keeper.unreachable` | `error.keeper.unreachable` | Choose another place or try again |
| `restore.nothing_found` | `error.restore.nothing_found` | Choose another place |
| `restore.stopped` | `error.restore.stopped` | Run it again |
| `disk.full` | `error.disk.full` | Show how much is needed, free space, resume |
| `circle.exists` | `error.circle.exists` | Home |
