# Notifications and tray

## Notifications

Few, each at most once until its cause clears. Never records, names of files or
words in the text. Tapping one opens the screen that fixes it. They follow the engine's `attention.raised` codes; the longer waits (a day, three days, a week) are the app's to time.

| When | Words | Opens |
|------|-------|-------|
| Keeper not reachable for a day | `screen.notify.keeper_away` | Home |
| Records not sent for three days | `screen.notify.unsent` | Home |
| Someone asks to join (admins) | `screen.notify.join_request` | Check number |
| A device was added or removed | `screen.notify.{added,removed}` | People |
| Update ready | `screen.notify.update` | Updates |
| Words never checked after a week (admins) | `screen.notify.words` | Words |

No signal: the first two are about exactly that, and fire from local time.

Android groups these under one channel the person can turn off, named `screen.notify.channel`.

## Android service notification

Quiet, ongoing, no sound, lowest importance the system allows:
`screen.service.{title,last_sent,waiting,paused}`. Its button: `screen.service.pause`
or `screen.service.resume`. If the system killed the engine and it restarted,
nothing extra is shown.

## Desktop tray

Menu: a status line (the Home sentence), `screen.tray.{send_now,open,pause,resume,quit}`,
and, when a newer build waits, `screen.tray.update` with its size; while it
installs, `screen.updates.installing`, and if it could not be put in
place, `screen.updates.install_failed`, which tries again.

| State | Icon |
|-------|------|
| Fine | [`tray.svg`](../icon/tray.svg) |
| Needs a look | [`tray-attention.svg`](../icon/tray-attention.svg) |
| Paused | [`tray-paused.svg`](../icon/tray-paused.svg) |

Quit asks once: `screen.tray.quit_body` (nothing is sent while closed).
Closing the window keeps the tray; the first time, say so: `screen.tray.still_running`.
Where there is no tray, closing asks `screen.tray.keep_running`.

Engine: event `status.changed`, `attention.raised`, `sync.now`, `sync.pause`, `engine.shutdown`.
