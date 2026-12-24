# First run

The order for a new circle: language, welcome, name this device, name the
circle, eight words, check the words, where it lives, keep it running, Home.
Joining skips the circle and words steps ([02](02-adding.md)). Getting records
back goes to [03](03-restore.md). Each finished step is remembered, so closing
the app resumes at the next one.

## Language `language`

Layout: two large buttons, each written in its own language. No title needed
beyond `screen.language.title`. Preselected from the phone's language.

| State | Shows |
|-------|-------|
| Normal | `screen.language.{title,english,luganda}`, main button `screen.common.continue` |

No signal: nothing changes. Engine: none, language and theme belong to the app. Changeable later in More.

## Welcome `welcome`

Layout: mark, one line `screen.welcome.line`, then three choices as large rows
with a short line under each:
`screen.welcome.{new,new_about,join,join_about,restore,restore_about}`.

| State | Shows |
|-------|-------|
| Normal | The three rows |
| Engine starting | Rows disabled, `screen.common.starting` |
| Engine failed to start | [Engine stopped](12-hard-moments.md#engine-stopped) |

No signal: all three work up to the point that needs another device. Engine: event `engine.ready`, then `engine.unlock` with the key the phone keeps (Keystore, keychain, DPAPI) and `engine.hello`.

## Name this device `name_device`

Layout: title, one line why, one text field with a suggestion, main button.

| State | Shows |
|-------|-------|
| Normal | `screen.name_device.{title,why,label}`. Suggestion: the phone's model name, never "this device" (G-290) |
| Empty | Button disabled, `screen.name_device.empty` |
| Too long (over 40 characters) | Field stops accepting, `screen.name_device.too_long` |
| Same name already in the circle (join only, once known) | `screen.name_device.taken`, can still go on |

`screen.name_device.fixed` under the field: the name cannot be changed once the device has joined.

No signal: nothing changes. Engine: sent with `circle.create` or `join.start`.

## Name the circle `name_circle`

Layout: title, one field, three tap-to-fill examples.

| State | Shows |
|-------|-------|
| Normal | `screen.name_circle.{title,label,example_farm,example_family,example_business}` |
| Empty | Button disabled |
| Creating | Spinner on the button, `screen.name_circle.making` |
| Failed | `error.disk.full` or `error.internal`, stays on screen |

No signal: works, everything is local. Engine: `circle.create`.

## Your eight words `words_show` (secret)

Layout: title, warning, the eight words numbered in one column in large type,
where to keep them, main button "I have written them down".

| State | Shows |
|-------|-------|
| Normal | `screen.words_show.{title,why,write,keep_apart,done}` |
| Screen reader on | Words hidden behind `screen.words_show.read_aloud`, spoken only when pressed, with `screen.words_show.read_aloud_warning` first |
| Desktop | Extra quiet button `screen.words_show.print` (opens the system print dialog, nothing saved to a file) |
| Left and came back before pressing done | Words shown again. They are held in memory only; if the app was closed, `screen.words_show.gone`: a new set is made and the old one stops working |

No copy button. Words are never in the clipboard, a file, a notification or a log.

**Engine gap:** if the app is closed between `circle.create` and this screen, the words are lost and `words.new` must run. That is acceptable only because nothing else uses the circle yet.

No signal: works. Engine: `circle.create` returns the words once; `words.new` if lost.

## Check the words `words_check` (secret)

Layout: title, three fields "Word number 2", "Word number 5", "Word number 7"
(random each time), suggestions above the keyboard from the word list, main
button.

| State | Shows |
|-------|-------|
| Normal | `screen.words_check.{title,why,word_n}` |
| Not in the word list | Under the field at once: `screen.words_check.not_a_word` |
| Wrong word | `screen.words_check.wrong`, and a button back to the words |
| Right | `screen.words_check.right`, goes on |
| Skipped | Confirm sheet `screen.words_check.{skip,skip_title,skip_body,skip_confirm}`. Home then keeps a warning until checked |

The first four letters of a word are enough. The words are English even when the app is in Luganda (`screen.words_check.english`, G-539).

No signal: works. Engine: `words.confirmed`.

## Where does this device live `place`

Why this screen exists: the app cannot call records safe while every copy is in
one place, and it only knows places someone told it ([G-537](../../../docs/gaps/G-537.md)).

Layout: title, one line why, choices as rows: home, farm, shop or office, other
(free text), main button. Quiet button: not now.

| State | Shows |
|-------|-------|
| Normal | `screen.place.{title,why,home,farm,work,other,other_label,not_now}` |

No signal: works. Engine: `devices.set_place` (this device). Place notes are kept on the device that wrote them, so [People](07-people.md) lets each device's place be set.

## Keep it running `keep_running`

Shown on Android and desktop after the first records can be sent. Layout:
title, why, what will be asked, main button that opens the system's own
question, quiet "not now".

| State | Shows |
|-------|-------|
| Android, battery limit on | `screen.keep_running.{title,why,battery,allow,not_now}` |
| Android, phone maker known to close apps (Samsung, Tecno, Infinix, Xiaomi) | Numbered steps for that maker, without pictures yet ([G-556](../../../docs/gaps/G-556.md)): `screen.keep_running.{maker,maker_step}` and `screen.keep_running.{samsung_1,samsung_2,samsung_3,xiaomi_1,xiaomi_2,xiaomi_3,tecno_1,tecno_2,tecno_3}`, with `screen.permission.open_settings` |
| Desktop | `screen.keep_running.{start_at_login,start_at_login_about}` with a switch, on by default |
| Refused | `screen.keep_running.refused`, goes on. Home shows nothing about it unless records fall behind |
| Already allowed | Screen is skipped |

No signal: works. Engine: `host.state` tells it about battery and network. The battery and start at login questions are the system's own.

## Permissions

Never asked on first run all at once. Each is asked at the moment it is needed,
after our own screen says why.

| Permission | Asked when | Why (ours, first) | If refused |
|------------|-----------|-------------------|-----------|
| Camera | Scan is opened | `screen.permission.camera` | Scan screen shows paste and file instead, with `screen.permission.open_settings` |
| Notifications | After joining | `screen.permission.notifications` | Nothing breaks. Home shows what a notification would have said |
| Files (Android) | First time keeping a folder ([06](06-files.md)) | `screen.permission.files` | No folder is kept |
| Local network (macOS, newer Android) | First time looking for another device | `screen.permission.network` | `screen.permission.network_refused`; carry by file still works |

The dialog's buttons are `screen.permission.{allow,not_now}`.

## Unlock `unlock`

Only if the person turned on the app lock in More.

| State | Shows |
|-------|-------|
| Locked | Mark and `screen.unlock.{title,button}`, the system's screen lock prompt opens at once |
| Cancelled or failed | Stays locked, button to try again |
| Screen lock removed from the phone | The app opens and says `screen.unlock.no_lock` once, and turns its lock off |

No records, names or counts are visible while locked. Background work carries on. Engine: none. The app lock is the app's own; `engine.unlock` is a different thing (the key that opens the device secrets).
