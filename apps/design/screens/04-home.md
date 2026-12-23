# Home `home`

Answers one question: are my records safe? One sentence, one button to fix it,
then the facts.

Layout, top to bottom: circle name; a large state block (shape icon, one
sentence, one button when something is wrong); the facts list; a quiet "Send
now".

## The one sentence

Check from the top. Show the first that is true. **Never show "safe" while
anything waits to be sent.** When more than one is true, the block shows the
first and `screen.home.more_problems` links to the list of all of them.

| # | Icon | When | Sentence | Button |
|---|------|------|----------|--------|
| 1 | stop | The records on this device cannot be read | `screen.home.damaged` | `screen.home.check_device` |
| 2 | stop | No room left to save | `screen.home.full` | `screen.home.free_space` |
| 3 | stop | Only this device has the records | `screen.home.only_copy` | `screen.home.add_device` |
| 4 | stop | Pictures or records waiting over 7 days | `screen.home.waiting_long` | `screen.home.send_now` |
| 5 | triangle | Some records are still closed to this device | `screen.home.closed_records` | `screen.home.how` |
| 6 | triangle | A device clock is far wrong | `screen.home.clock`, or `screen.home.clock_name` when the engine says which | `screen.home.how` |
| 7 | dotted | Records or pictures not sent yet | `screen.home.waiting` | `screen.home.send_now` |
| 8 | stop | Every fresh copy is in one place | `screen.home.one_place` | `screen.home.say_places` |
| 9 | stop | The eight words not checked for 90 days (admins) | `screen.home.words_very_old` | `screen.home.check_words` |
| 10 | triangle | Fewer than three fresh copies | `screen.home.few_copies` | `screen.home.add_device` |
| 11 | triangle | Words never checked, or not for 35 days (admins) | `screen.home.words_check` | `screen.home.check_words` |
| 12 | tick | None of the above | `screen.home.safe` | none |

A copy is fresh if that device was seen in the last 14 days. Devices that are
not admins are never asked about the words (G-292).

## Facts

Each is a row: label and value. Tapping a row goes where it can be changed.

| Row | Label | Value |
|-----|-------|-------|
| Last sent | `screen.home.last_sent` | "today 14:05", or `screen.common.never` |
| Waiting to leave | `screen.home.waiting_count` | a count, `screen.home.none_waiting` when zero |
| Copies | `screen.home.copies` | `screen.home.copies_value` (copies and places) |
| Words checked | `screen.home.words_tested` | a date or `screen.common.never`, admins only |
| Keeper | `screen.home.keeper` | `screen.home.keeper_{ok,away,none}` with the keeper's name |
| Data today | `screen.home.data_today` | bytes, from `data.used` |

## Other states

| State | Shows |
|-------|-------|
| Loading after start | Last known sentence, greyed, with `screen.common.checking` |
| Paused | A bar `screen.home.paused` with `screen.home.resume` above the block |
| Offline | The offline bar. The sentence still shows what is true from here: unsent records stay "waiting" |
| Sending | Progress line under Last sent: `screen.common.progress` |
| Send failed | The reason once, under the button (`error.*`), not repeated each try (G-319) |

No signal: the screen is fully usable; "Send now" says `error.network.none` once.

Engine: `circle.status` (`safe`, `unsent`, `copies`, `places`, `health`,
`reasons`, `keeper`, `words_checked`, `words_tested_ms`, `data_today_bytes`,
`paused`), `sync.now`, `sync.resume`, events `status.changed`,
`attention.raised`, `attention.cleared`, `data.used`, `sync.done`.

The rows above come from these: `storage_damaged`, `disk_low`,
`key_change_pending`, `clock_wrong`, `unsent_records`, `unsent_pictures`,
`one_place`, `words_unchecked`, `words_untested`, `words_test_old` and
`few_copies`, plus `copies` for "only this device". The app shows "safe" only
when `circle.status` says `safe` and no row above it is true. The list of all
problems uses `attention.{few_copies,one_place,words_unchecked,words_untested,words_test_old,unsent_records,unsent_pictures,keeper_unreachable,join_request,key_change_pending,two_admins_removed,clock_wrong,disk_low,storage_damaged}`.

**Engine gap:** the contract carries `safe` and `unsent`, but today's engine
counts no waiting records and gives its reasons as English sentences. The engine
service has to build both ([G-536](../../../docs/gaps/G-536.md)).
