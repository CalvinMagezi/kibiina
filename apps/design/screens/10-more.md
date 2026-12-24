# More `more`

A plain list, grouped. Each row opens one screen or a sheet.
`screen.more.{title,group_data,group_safety,group_device,group_help}`.

| Row | Words |
|-----|-------|
| Apps | `screen.more.apps` ([13](13-apps.md)) |
| Language | `screen.more.language` |
| Data and battery | `screen.more.data` |
| Keeper | `screen.more.keeper` ([08](08-keeper.md)) |
| Send or open a file | `screen.more.carry` ([09](09-carry.md)) |
| Lock the app | `screen.more.lock` |
| My eight words | `screen.more.words` |
| Updates | `screen.more.updates` |
| Check this device | `screen.more.doctor` |
| Export everything | `screen.more.export` |
| Leave the circle | `screen.more.leave` |
| Delete from this device | `screen.more.delete` |
| About | `screen.more.about` |

## Data and battery `data`

| State | Shows |
|-------|-------|
| Normal | `screen.data.{wifi_only,limit,limit_none,pause,used_today,used_month,battery}` |
| Limit reached | `screen.data.limit_reached`; small notes still go, pictures wait |
| Paused | Home shows the pause bar; `screen.data.resume` |

"Wi-Fi only" applies to pictures and files; notes are tiny and always go. Engine: `settings.get`, `settings.set`, `sync.pause`, `sync.resume`.

## Lock the app `lock`

| State | Shows |
|-------|-------|
| Phone has a screen lock | Switch `screen.lock.on`; turning it on or off asks for the screen lock |
| Phone has none | `screen.lock.no_lock`, with a button to system settings |
| Locked | `screen.lock.locked` and the button `screen.lock.unlock`, which asks for the screen lock |

Engine: none. The app lock is the app's own.

## Words `words`

Admins only; others see `screen.words.not_yours`.

| State | Shows |
|-------|-------|
| Choose | `screen.words.{test,new}` |
| Test: typing | The [restore word fields](03-restore.md#type-the-words-restore_words-secret) |
| Test: passed | `screen.words.passed`: your words rebuild all your records |
| Test: failed | `error.words.wrong`, or `screen.words.differs` if the rebuilt copy is not the same, with what to do |
| Test needs the keeper or folder | `screen.words.need_place` |
| New words | Confirm `screen.words.{new_title,new_body,new_do}`: the old card stops working. Then [show](01-first-run.md#your-eight-words-words_show-secret) and [check](01-first-run.md#check-the-words-words_check-secret) |
| New words not sent yet | `screen.words.send_first`: until this device sends, the old words still work elsewhere |

No signal: testing against a keeper needs it in reach. Engine: `words.test`, `words.new`, `words.confirmed`.

## Updates `updates`

| State | Shows |
|-------|-------|
| This build cannot update itself | `screen.updates.{version,off}` |
| Up to date | `screen.updates.{version,current,what_changed}` |
| Newer one in the circle | `screen.updates.{found,download,not_now}` with size; over a paid link the size is the consent |
| Downloading | Progress; resumes |
| Ready to install | `screen.updates.{ready,install,not_now}` with size |
| Installing | `screen.updates.installing`; the system may ask first: `screen.updates.allow` |
| Installed | `screen.updates.installed` |
| Did not install | `screen.updates.install_failed` |
| Going back | `screen.updates.{go_back,go_back_body}` (computers only: Android never installs an older version) |
| Failed and rolled back | `attention.update_rolled_back` |
| Not from our publisher | `screen.updates.untrusted`: not installed |
| No way to check | `screen.updates.offline` |
| A file arrives | `screen.updates.open_file`, with the switch `screen.updates.pass_on`; then `screen.updates.passed_on`, or `screen.updates.other_device` |
| Phones only: give the app away | `screen.updates.share_app` and `screen.updates.share_app_body` |

Updates arrive from the keeper, the circle or a file, never from a third party
store. A build takes one only from the publisher it was built with
([ADR-0057](../../../docs/adr/0057-installers-and-updates.md)). Engine:
`update.status`, `update.download`, `update.open`, `update.prepare`,
`update.failed`.

## Check this device `doctor`

| State | Shows |
|-------|-------|
| Running | `screen.doctor.checking` |
| All fine | `screen.doctor.fine` |
| Problems | One row per check with a tick or a stop sign and a "Fix" button where the app can fix it: `screen.doctor.{fix,problems}` |
| Ask the keeper too | `screen.doctor.ask_keeper` |
| Send a report | `screen.doctor.report` opens the report screen |

Each check is shown by its code:
`check.{private_files,storage,free_space,clock,in_circle,road,keeper,other_devices,words_tested}`.
Its button, when the engine offers one:
`fix.{start_or_join,link_keeper,check_wifi,check_folder,add_device,test_words,set_clock,free_space,restart,restore}`.

Engine: `doctor.run`, `report.build`.

## Share report `report`

Shows the whole report as text before anything leaves: `screen.report.{title,about,share}`.
Names, addresses, paths and words are removed. Engine: `report.build`.

## Export everything `export`

| State | Shows |
|-------|-------|
| Normal | `screen.export.{title,warning,choose,do}`: the export is readable by anyone who has it |
| Running | Progress |
| Done | `screen.export.done` with where |

Engine: `transfer.readable`.

## Leave circle `leave`

| State | Shows |
|-------|-------|
| Confirm | `screen.leave.{title,body,do}`. Leaving deletes the copy on this device, so the words say so |
| Last admin | Blocked: `screen.leave.last_admin` |
| Only copy | Blocked until another device holds it: `screen.leave.only_copy` |
| Unsent records | `screen.leave.unsent`: send first, or lose them |
| Offline | `screen.leave.needs_send`: the others are told when this device can send |
| Left, but still on the list (`still_listed`) | `screen.leave.still_listed` |

Engine: `circle.leave`.

## Delete from this device `delete`

| State | Shows |
|-------|-------|
| Confirm | `screen.delete.{title,body,type_name,do}`: type the circle's name |
| Last copy | A second warning in stop style: `screen.delete.last_copy` |
| Unsent records | `screen.leave.unsent` |
| Done | Back to Welcome |

Before the confirm sheet, `circle.delete_preview` says whether this is the last copy and how much is unsent.

Uninstalling the app deletes the local copy too; Android backup of app data is off. Engine: `circle.delete_preview`, `circle.delete_local`.

## About `about`

`screen.about.{title,version,licences,what}`: version, licences (offline), one line on what Kibiina is.
The licences screen ends with `screen.about.other_software`: the licences of the software inside the
engine, made at build time (`scripts/notices.py`), shown a page at a time (`screen.about.more_text`).
