# The engine contract, version 1

What an app and the engine say to each other. The code in
`crates/kibiina-engine/src/contract.rs` is the contract; the tables at the end
of this page are written from it and a test fails when they drift. The fixtures
in `crates/kibiina-engine/fixtures/` show every command at work.

## The pipe

- The host starts `kibiina engine run --home <folder>` and writes to its
  standard input. The engine writes to standard output. Its log goes to
  standard error. A desktop app written in Rust may link the crate and use the
  same types without a pipe.
- One message is one line of UTF-8 JSON, ended by `\n`, at most 1 MiB. Numbers
  are whole. Keys do not repeat.
- There is no network port for control. Only the process that started the
  engine can talk to it.
- When standard input ends, the engine finishes what it is writing and exits.
  A dead app never leaves an engine behind it unnoticed.
- One engine holds one home at a time (`home.in_use`).

## Messages

```
{"v":1,"id":1,"cmd":"records.list","params":{"limit":100}}
{"v":1,"re":1,"ok":true,"result":{"records":[],"total":0}}
{"v":1,"re":2,"ok":false,"error":{"code":"circle.none","params":{}}}
{"v":1,"event":"progress","params":{"for":3,"step":"fetch","done":1,"total":4}}
```

- `v` is the protocol version, 1. It changes only when a message would be read
  wrongly. New commands, events, codes and optional fields do not change it.
  An app reads past events and fields it does not know.
- `id` is chosen by the app: a positive number, not reused while running. The
  reply carries it as `re`. When a line had no id to answer, `re` is `null`.
- The engine writes `engine.ready` first. The app then sends `engine.hello` and
  reads `features` to know what this engine can do. A command that is named but
  not built answers `not_built`.
- Replies may come out of order. A long command sends `progress` with `for` set
  to its id, and `engine.cancel` stops it.

## Secrets

Fields marked `*` below are secrets: the eight words, codes, keeper links, the
wrap key, and record text. They are never written to a log, never put in a
command line or an environment variable, never copied to the clipboard by the
app, and the screens that show them are hidden from the app switcher.
`contract::redact` removes them from a line before it is logged; hosts in other
languages do the same with the list above.

The words are sent once, when they are made. The app holds them in memory only
while the two screens that need them are open.

## The device secrets

A phone or laptop can keep a key that never leaves it (Android Keystore, macOS
keychain, Windows DPAPI). The app gives the engine that key with
`engine.unlock`, over the pipe, and the engine seals `device.key` with it. Until
then every command that needs the home answers `engine.locked`. The command line
keeps today's file with owner-only rights.

## What the app must tell the engine

The engine cannot ask the system about the network or the battery. The app
sends `host.state` when it starts and on every change. With `metered` true or
`network` `mobile` and Wi-Fi only set, the engine does not transfer in the
background.

## Words belong to the app

The engine sends codes and values, never sentences. The app maps them to text in
`apps/strings`: `error.<code>`, `attention.<code>`, `step.<code>`,
`skip.<why>`, `check.<code>` and `fix.<code>`. Unknown codes
show the general text for `internal`.

## Build against the fake engine

`kibiina-fake-engine` speaks the protocol from the fixtures, with no circle,
files or network.

```sh
cargo run -p kibiina-engine --bin kibiina-fake-engine -- --scenario join --delay-ms 300
```

Scenarios: `everyday` (a working circle), `first_run`, `join`, `restore` and
`trouble`. A scenario answers what it has; `everyday` answers the rest. A request
that breaks the contract gets `request.bad_params`, so mistakes show early.
It accepts `engine run --home <folder>` too, so a host can start it like the
real engine. `--file` replays a scenario of your own.

A line `{"wait":"join.confirm"}` in a fixture holds the rest of an exchange until
the app sends that command, so pairing behaves as it will.

To change the contract: change `contract.rs`, add or change a fixture, run
`KIBIINA_UPDATE_DOCS=1 cargo test -p kibiina-engine`, and say in the pull
request which screens it touches.

<!-- begin generated: KIBIINA_UPDATE_DOCS=1 cargo test -p kibiina-engine -->

## Commands

`?` marks a value that may be left out. `*` marks a secret.

### `engine.hello`

First message. Says what this engine can do.

- Sends: `protocol` (number), `app_version?` (string), `app_build?` (number), `app_kind?` (`android`, `windows_x86_64`, `macos_apple_chip`, `macos_intel`)
- Gets: `protocol` (number), `engine_version` (string), `locked` (true or false), `has_circle` (true or false), `features` (list of strings)

### `engine.unlock`

Give the key the host keeps (Keystore, keychain, DPAPI) that opens the device secrets.

- Sends: `wrap_key*` (string)
- Gets: `has_circle` (true or false)

### `engine.cancel`

Stop a running command. It answers with `cancelled`.

- Sends: `target` (number)
- Gets: `found` (true or false)

### `engine.shutdown`

Finish what is being written, answer, and exit.

- Sends: nothing
- Gets: nothing

### `circle.create`

Start a circle. The eight words are sent this once and never kept.

- Sends: `device_name` (string), `circle_name` (string)
- Gets: `circle_id` (string), `device_id` (string), `words*` (list of strings)
- Meanwhile: `progress`

### `circle.status`

What the Home screen shows. `safe` is false while records wait to leave this device.

- Sends: nothing
- Gets: `has_circle` (true or false), `device_id` (string), `circle_name?` (string), `device_name?` (string), `role?` (`admin`, `writer`, `contributor`, `reader`), `health?` (`green`, `amber`, `red`), `safe` (true or false), `reasons` (list of strings), `unsent` (number), `copies` (number), `places` (number), `words_checked` (true or false), `data_today_bytes` (number), `paused` (true or false), `last_sync_ms?` (number), `words_tested_ms?` (number), `keeper` (object of `linked` (true or false), `reachable` (true or false), `last_ok_ms?` (number))

### `circle.delete_preview`

What deleting from this device would lose.

- Sends: nothing
- Gets: `other_copies` (number), `unsent` (number), `last_copy` (true or false)

### `circle.leave`

Tell the circle this device goes, when its role allows, then delete the local copy.

- Sends: `confirm` (true or false)
- Gets: `still_listed` (true or false)
- Meanwhile: `progress`

### `circle.delete_local`

Delete this device's copy and keys without telling anyone.

- Sends: `confirm` (true or false)
- Gets: nothing

### `words.list`

The 2,048 words, for suggestions while a person types.

- Sends: nothing
- Gets: `words` (list of strings)

### `words.confirmed`

The person has shown they wrote the words down.

- Sends: nothing
- Gets: nothing

### `words.test`

Prove the words rebuild the circle. Writes nothing.

- Sends: `words*` (list of strings)
- Gets: `passed` (true or false), `records` (number)
- Meanwhile: `progress`

### `words.new`

Make new words. The old card stops working.

- Sends: nothing
- Gets: `words*` (list of strings)
- Meanwhile: `progress`

### `invite.start`

Show a pairing code. `qr_rows` is its picture, one string a row, `1` dark, to be drawn with four light modules around it. Join requests arrive as `pair.request` events.

- Sends: `role` (`admin`, `writer`, `contributor`, `reader`)
- Gets: `invite_id` (string), `ticket*` (string), `qr_rows*` (list of strings), `expires_ms` (number)
- Meanwhile: `pair.request`, `pair.ended`

### `invite.approve`

Let the device in, after both screens showed the same number.

- Sends: `request_id` (string)
- Gets: `device_id` (string)
- Meanwhile: `progress`

### `invite.refuse`

Turn a join request down.

- Sends: `request_id` (string)
- Gets: nothing

### `invite.cancel`

Stop showing a pairing code.

- Sends: `invite_id` (string)
- Gets: nothing

### `invite.check_code`

Long code road: read a request from a paste or a file.

- Sends: `join_code*` (string)
- Gets: `check_number` (string), `device_name` (string)

### `invite.with_code`

Long code road: let the device in and get the invite to send back.

- Sends: `join_code*` (string), `role` (`admin`, `writer`, `contributor`, `reader`), `check_number` (string)
- Gets: `invite_code*` (string), `device_id` (string)

### `join.start`

Join with a scanned or pasted pairing code. Answers when joined.

- Sends: `ticket*` (string), `device_name` (string)
- Gets: `circle_name` (string)
- Meanwhile: `pair.check_number`, `progress`

### `join.confirm`

Say whether both screens show the same number.

- Sends: `target` (number), `same` (true or false)
- Gets: nothing

### `join.state`

A join that was in progress when the app closed.

- Sends: nothing
- Gets: `waiting` (true or false), `check_number?` (string)

### `join.cancel`

Give up a join that is waiting.

- Sends: nothing
- Gets: nothing

### `join.request_code`

Long code road: what a new device sends to an admin.

- Sends: `device_name` (string)
- Gets: `join_code*` (string), `check_number` (string)

### `join.with_invite`

Long code road: join with the invite that came back.

- Sends: `invite_code*` (string)
- Gets: `circle_name` (string)
- Meanwhile: `progress`

### `restore.start`

Get the records back on a blank device from the eight words. A carried file is rewritten to hold this device: keep that one.

- Sends: `words*` (list of strings), `source` (`keeper`, `folder`, `file`), `link?*` (string), `path?` (string), `device_name?` (string), `take_over?` (true or false)
- Gets: `records` (number), `newest_ms?` (number)
- Meanwhile: `progress`

### `records.list`

Records, newest first, up to 100 a page. Kept files are not records. `photo_path` is a small picture, when there is one. `sent` is false while a record of this device has reached no shared place.

- Sends: `before?` (string), `limit?` (number), `query?*` (string), `author_id?` (string)
- Gets: `records` (list of objects of `id` (string), `author_id` (string), `author_name` (string), `ms` (number), `kind` (string), `text*` (string), `data?*` (string), `photo_path?` (string), `sent?` (true or false)), `next?` (string), `total` (number)

### `records.photo`

Get the full photo of a record, from a keeper if it is not here.

- Sends: `id` (string)
- Gets: `path` (string)
- Meanwhile: `progress`

### `records.add`

Write a record. For a photo the app gives a small JPEG, PNG or WebP (at most 8 MiB) and a tiny copy of it (at most 48 KiB), which travels in the record. `data` is a string kept as given, never read by the engine, with or without a photo, and a list gives it back as `data`. It is not empty, holds no U+001E, and `text` then holds none either. Words and data together are at most 32 KiB.

- Sends: `text*` (string), `kind?` (string), `photo_path?` (string), `thumb_path?` (string), `data?*` (string)
- Gets: `id` (string)
- Meanwhile: `progress`

### `files.list`

Kept folders and files. `changed_twice` files were changed on two devices.

- Sends: nothing
- Gets: `folders` (list of strings), `files` (list of objects of `path` (string), `bytes` (number), `ms` (number), `state` (`kept`, `not_sent`, `changed_twice`))

### `files.keep`

Keep a folder in the circle.

- Sends: `folder` (string), `prune?` (true or false)
- Gets: `files` (number), `bytes` (number), `skipped` (list of objects of `path` (string), `why` (`link`, `not_a_file`, `bad_name`, `too_large`, `changed_while_reading`, `unreadable`, `local_changes`, `not_available`))
- Meanwhile: `progress`

### `files.fetch_plan`

What fetching would cost, before any data is used.

- Sends: `folder` (string)
- Gets: `files` (number), `bytes` (number), `free_bytes?` (number)

### `files.fetch`

Write kept files into a folder. Fails with `confirm.needed` above the agreed size.

- Sends: `folder` (string), `agreed_bytes` (number)
- Gets: `files` (number), `skipped` (list of objects of `path` (string), `why` (`link`, `not_a_file`, `bad_name`, `too_large`, `changed_while_reading`, `unreadable`, `local_changes`, `not_available`))
- Meanwhile: `progress`

### `files.versions`

Older versions of one kept file.

- Sends: `path` (string)
- Gets: `versions` (list of objects of `version` (string), `ms` (number), `bytes` (number), `device_name` (string))

### `files.bring_back`

Write an old version to a new file.

- Sends: `path` (string), `version` (string), `to` (string)
- Gets: nothing
- Meanwhile: `progress`

### `files.tidy_plan`

What tidying would free, and how many pieces stay because nothing else holds them or they are new.

- Sends: `days?` (number)
- Gets: `bytes` (number), `unsent` (number), `too_new` (number)

### `files.tidy`

Free sealed copies that a keeper already holds.

- Sends: `days?` (number)
- Gets: `freed_bytes` (number), `unsent` (number)
- Meanwhile: `progress`

### `files.sweep_plan`

What removing old versions would free (ADR-0049).

- Sends: `keep?` (number), `days?` (number)
- Gets: `plan_id` (string), `versions` (number), `bytes` (number)

### `files.sweep`

Remove the old versions of one plan.

- Sends: `plan_id` (string), `confirm` (true or false)
- Gets: `freed_bytes` (number)
- Meanwhile: `progress`

### `devices.list`

Everyone in the circle. A device cannot be renamed after it joins (G-487).

- Sends: nothing
- Gets: `devices` (list of objects of `device_id` (string), `name` (string), `role` (`admin`, `writer`, `contributor`, `reader`), `me` (true or false), `removed` (true or false), `last_seen_ms?` (number), `place?` (string))

### `devices.remove`

Take a device out. It keeps what it already read.

- Sends: `device_id` (string), `confirm` (true or false)
- Gets: `key_change` (`done`, `pending`)
- Meanwhile: `progress`

### `devices.set_role`

Change what a device may do.

- Sends: `device_id` (string), `role` (`admin`, `writer`, `contributor`, `reader`)
- Gets: nothing

### `devices.set_place`

Note where a device lives. Kept on this device only.

- Sends: `device_id` (string), `place` (string)
- Gets: nothing

### `keeper.start`

Turn this device into the keeper.

- Sends: `limit_bytes?` (number), `lan?` (true or false)
- Gets: `link*` (string), `qr_rows*` (list of strings), `address` (string)
- Meanwhile: `progress`

### `keeper.stop`

Stop keeping.

- Sends: nothing
- Gets: nothing

### `keeper.status`

What the keeper screen shows.

- Sends: nothing
- Gets: `on` (true or false), `address?` (string), `devices_seen` (number), `used_bytes` (number), `limit_bytes` (number), `devices` (list of objects of `device_id` (string), `name` (string), `used_bytes` (number), `share_bytes?` (number), `last_seen_ms?` (number)), `warnings` (list of objects of `code` (string))

### `link.set`

Use the keeper that printed this link line.

- Sends: `link*` (string)
- Gets: `reachable` (true or false)
- Meanwhile: `progress`

### `link.check`

Ask the keeper if it answers.

- Sends: nothing
- Gets: `reachable` (true or false)

### `sync.now`

Exchange records now.

- Sends: nothing
- Gets: `sent` (number), `received` (number)
- Meanwhile: `progress`

### `sync.pause`

Stop background syncing until `sync.resume`.

- Sends: nothing
- Gets: nothing

### `sync.resume`

Start background syncing again.

- Sends: nothing
- Gets: nothing

### `host.state`

The app tells the engine what only the system knows. Send on every change.

- Sends: `network` (`wifi`, `mobile`, `other`, `none`), `metered` (true or false), `on_battery` (true or false), `foreground` (true or false), `battery_percent?` (number)
- Gets: nothing

### `settings.get`

Engine settings. Language and theme belong to the app.

- Sends: nothing
- Gets: `wifi_only` (true or false), `daily_limit_bytes` (number), `paused` (true or false)

### `settings.set`

Change some settings. A limit of 0 is no limit.

- Sends: `wifi_only?` (true or false), `daily_limit_bytes?` (number)
- Gets: `wifi_only` (true or false), `daily_limit_bytes` (number), `paused` (true or false)

### `transfer.export`

Write a `.circle` file to carry. It holds the pictures on records that are here, unless `pictures` is false.

- Sends: `to` (string), `pictures?` (true or false)
- Gets: `bytes` (number), `records` (number)
- Meanwhile: `progress`

### `transfer.import`

Read a `.circle` file.

- Sends: `from` (string)
- Gets: `new_records` (number)
- Meanwhile: `progress`

### `transfer.readable`

Write everything in a form a person can read, unsealed.

- Sends: `to` (string)
- Gets: `records` (number), `files` (number)
- Meanwhile: `progress`

### `update.status`

Whether a newer build of the app waits: `off` (this build cannot update itself), `none`, `found` (in the circle, not here yet) or `ready` (checked and kept, to install).

- Sends: nothing
- Gets: `state` (`off`, `none`, `found`, `ready`), `build` (number), `version?` (number), `bytes?` (number), `failed_version?` (number)

### `update.download`

Fetch the newer build the circle carries. Fails with `confirm.needed` above the agreed size.

- Sends: `agreed_bytes` (number)
- Gets: `version` (number)
- Meanwhile: `progress`

### `update.open`

Check a `.kibapp` update file. With `pass_on`, also put it into the circle for other devices.

- Sends: `path` (string), `pass_on?` (true or false)
- Gets: `for_this_device` (true or false), `version` (number), `passed_on` (true or false)
- Meanwhile: `progress`

### `update.prepare`

Write the checked files where the app installs them from.

- Sends: nothing
- Gets: `folder` (string), `file` (string), `version` (number)

### `update.failed`

That version was installed and did not work, or, with `chosen`, the person went back from it. It is not offered again.

- Sends: `version` (number), `chosen?` (true or false)
- Gets: nothing

### `doctor.run`

Check this device and say what to fix.

- Sends: `keeper?` (true or false)
- Gets: `checks` (list of objects of `code` (`private_files`, `storage`, `free_space`, `clock`, `in_circle`, `road`, `keeper`, `other_devices`, `words_tested`), `ok` (true or false), `fix?` (`start_or_join`, `link_keeper`, `check_wifi`, `check_folder`, `add_device`, `test_words`, `set_clock`, `free_space`, `restart`, `restore`))
- Meanwhile: `progress`

### `report.build`

A report to share, with names and addresses removed. Shown before it is sent.

- Sends: nothing
- Gets: `text*` (string)

### `apps.list`

Circle apps: those the circle carries and those on this device (ADR-0058).

- Sends: nothing
- Gets: `apps` (list of objects of `app` (string), `state` (`new`, `unknown_publisher`, `ready`, `update`, `stopped`, `withdrawn`, `problem`), `publisher` (string), `can_go_back` (true or false), `version?` (number), `new_version?` (number), `bytes?` (number), `vouched` (true or false), `sealed` (true or false)), `admin` (true or false)

### `apps.install`

Add an app. `pin` is the publisher's fingerprint a person compared; not needed when an admin vouched for it.

- Sends: `app` (string), `pin?` (string)
- Gets: `version` (number)
- Meanwhile: `progress`

### `apps.update`

Take the newest version. Nothing updates without this.

- Sends: `app` (string)
- Gets: `version` (number), `changed` (true or false)
- Meanwhile: `progress`

### `apps.rollback`

Go back to the version before. Works with no signal.

- Sends: `app` (string)
- Gets: `version` (number)

### `apps.remove`

Take an app off this device. Its records stay in the circle.

- Sends: `app` (string), `confirm` (true or false)
- Gets: nothing

### `apps.add_file`

Put a carried app file (`.kibapp`) into the circle. Installing is still each person's choice.

- Sends: `path` (string)
- Gets: `app` (string), `version` (number), `publisher` (string), `sealed` (true or false)
- Meanwhile: `progress`

### `apps.vouch`

Admin: everyone may take this app from the publisher this device pinned.

- Sends: `app` (string)
- Gets: nothing

### `apps.stop`

Admin: nobody runs this version. Devices that do go back.

- Sends: `app` (string), `version` (number)
- Gets: nothing

### `apps.withdraw`

Admin: take an app away from the circle.

- Sends: `app` (string), `confirm` (true or false)
- Gets: nothing

### `apps.open`

Serve the app to this device only. Show the address at once; it works for two minutes.

- Sends: `app` (string)
- Gets: `url*` (string), `version` (number)

### `apps.close`

Stop serving an app.

- Sends: `app` (string)
- Gets: nothing

## Events

- `engine.ready`: Written once, before anything else. Carries `protocol` (number), `engine_version` (string), `locked` (true or false).
- `progress`: A running command moved on. Carries `for` (number), `step` (string), `done?` (number), `total?` (number), `bytes?` (number).
- `sync.done`: A background sync finished. Carries `sent` (number), `received` (number), `ms` (number).
- `data.used`: Data used with a keeper. Carries `today_bytes` (number), `total_bytes` (number).
- `peer.seen`: A device was heard from. Carries `device_id` (string), `ms` (number).
- `pair.request`: Someone scanned this device's pairing code. Carries `for` (number), `invite_id` (string), `request_id` (string), `device_name` (string), `check_number` (string).
- `pair.ended`: A pairing code is finished without anyone joining. Carries `for` (number), `invite_id` (string), `why` (`expired`, `too_many`, `wrong_number`, `refused`).
- `pair.check_number`: Show this number; the other screen shows it too. Carries `for` (number), `check_number` (string).
- `attention.raised`: Something a person should know. Carries `code` (string), `device_id?` (string), `device_name?` (string), `days?` (number), `count?` (number).
- `attention.cleared`: It is over. Carries `code` (string).
- `status.changed`: Ask `circle.status` again. Carries nothing.
- `records.changed`: Ask `records.list` again. Carries nothing.
- `files.changed`: Ask `files.list` again. Carries nothing.

## Error codes

- `request.bad`: Not a message of this protocol.
- `request.bad_params`: A value is missing or of the wrong type. Carries `param`.
- `request.unknown_command`: This engine has no such command.
- `request.too_long`: A line over 1 MiB.
- `request.duplicate_id`: A request with this id is still running.
- `protocol.unsupported`: The app and the engine do not speak the same version. Carries `engine_protocol`.
- `engine.locked`: Send `engine.unlock` first.
- `engine.bad_key`: The wrap key does not open this device's secrets.
- `engine.busy`: Another long command is running.
- `home.in_use`: Another engine or command holds this folder.
- `home.damaged`: This device's files are damaged.
- `circle.none`: This device is in no circle.
- `circle.exists`: This device is in a circle already.
- `name.bad`: An empty name, or one that would not tell devices apart.
- `words.wrong`: The words do not open any circle there.
- `words.unknown`: A word is not in the list. Carries `position`.
- `words.replaced`: These words were replaced by newer ones.
- `role.not_allowed`: This device's role may not do that.
- `device.unknown`: No such device in this circle.
- `device.self`: Not on this device itself.
- `code.damaged`: A code or link that does not read.
- `code.wrong_kind`: A code meant for another step.
- `code.expired`: The pairing code is too old.
- `code.not_delivered`: The new device was added but did not get the answer. A new code gives it the answer.
- `code.wrong_number`: The check numbers differ.
- `code.other_device`: An invite made for another device.
- `code.other_version`: Made by a version this one does not read.
- `code.refused`: The other side said no.
- `keeper.unreachable`: The keeper did not answer.
- `keeper.refused`: The keeper does not let this device in.
- `keeper.full`: The keeper has no room.
- `keeper.blocked`: The keeper could not open its port.
- `restore.turn_taken`: Another device is restoring with these words.
- `restore.stopped`: A restore stopped half way; run it again.
- `restore.nothing_found`: No records at that place.
- `network.none`: No network.
- `data.limit`: Over today's data limit. Carries `limit_bytes`.
- `disk.full`: Not enough free space. Carries `needed_bytes`.
- `file.not_found`: No such file or folder.
- `file.not_allowed`: The system would not let the engine read or write there.
- `file.too_large`: Larger than the engine takes.
- `file.exists`: Something of that name is there; nothing is written over.
- `file.other_circle`: The file holds another circle's records.
- `clock.wrong`: This device's clock cannot be right.
- `app.unknown`: No such app.
- `app.needs_publisher`: Compare the publisher's fingerprint first.
- `app.bad_publisher`: That is not a publisher's fingerprint.
- `app.other_publisher`: Made by another publisher than the one trusted here.
- `app.damaged`: A signature or a file does not check out.
- `app.older`: Older than what this device already had.
- `app.unsealed`: A web page offered where a sealed app runs.
- `app.waiting`: Some files have not arrived yet. Carries `files`.
- `app.stopped`: An admin stopped this version.
- `app.withdrawn`: An admin took this app away.
- `app.none_before`: No version before this one is here.
- `app.too_many`: The app is writing too fast.
- `app.closed`: Open the app from Kibiina again.
- `confirm.needed`: Ask the person, then send the command again with their answer. Carries `bytes`.
- `update.off`: This build cannot update itself.
- `update.none`: There is no newer version to install.
- `update.untrusted`: Not from our publisher. Nothing was installed.
- `update.damaged`: The update is damaged or forged.
- `update.old`: Not newer than what this device has.
- `update.not_here`: The files of the update have not arrived yet.
- `cancelled`: Stopped by `engine.cancel`.
- `not_built`: Named in the contract, not built in this engine yet.
- `internal`: A fault in the engine. The log has the detail.

## Attention codes

`few_copies`, `one_place`, `words_unchecked`, `words_untested`, `words_test_old`, `unsent_records`, `unsent_pictures`, `keeper_unreachable`, `join_request`, `device_added`, `device_removed`, `key_change_pending`, `two_admins_removed`, `clock_wrong`, `disk_low`, `storage_damaged`, `engine_restarted`, `update_ready`, `update_rolled_back`, `data_limit_reached`.

## Progress steps

`unlock`, `connect`, `search`, `check`, `send`, `fetch`, `write`, `wait_approval`, `wait_network`.

## Why a file was left out

`link`, `not_a_file`, `bad_name`, `too_large`, `changed_while_reading`, `unreadable`, `local_changes`, `not_available`.

## Doctor checks

`private_files`, `storage`, `free_space`, `clock`, `in_circle`, `road`, `keeper`, `other_devices`, `words_tested`.

## Doctor fixes

`start_or_join`, `link_keeper`, `check_wifi`, `check_folder`, `add_device`, `test_words`, `set_clock`, `free_space`, `restart`, `restore`.
<!-- end generated -->
