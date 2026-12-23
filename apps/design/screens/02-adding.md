# Adding people and devices

Two sides: the **inviter** (someone who looks after the circle, already in) and
the **joiner** (the new device). The joiner scans one code. Both screens then
show the same number, and both people confirm it. This stops a stranger who
saw the code, or a swapped message, from getting in.

The engine pairs by QR (ADR-0053). The Android app scans the code; a computer, or
a phone with no camera, pastes it. The network in the room carries the rest; "by file or paste" needs none.

## Invite `invite` (secret)

Reached from People, "Add a person or device". Only for `admin`.

Layout: role choice (three rows with their explanations), main button "Show the
code". Then: the QR large and centred, time left, short line, quiet buttons.

| State | Shows |
|-------|-------|
| Not an admin | The button on People is absent. A deep link here shows `error.role.not_allowed` |
| Choosing role | `screen.invite.{title,role}` and `screen.role.*`; default `writer` |
| Already three people look after the circle | The admin row disabled with `screen.invite.admins_full` |
| Showing code | `screen.invite.{show,scan_this,time_left,cancel,by_file}`; brightness turned up, screen kept on |
| Keeper not reachable and not on one network | `screen.invite.same_network`: both devices must be on the same Wi-Fi, or use a file |
| Code expired | `screen.invite.{expired,new_code}` |
| Someone scanned | Goes to Check number |
| Too many wrong tries | `screen.invite.too_many`, code cancelled |

Leaving the screen cancels the code. No signal: works on the same Wi-Fi or hotspot; otherwise by file. Draw `qr_rows` with four light modules around it. Engine: `invite.start`, `invite.cancel`, events `pair.request`, `pair.ended`.

## Scan `scan`

Layout: camera fills the screen with a square guide, torch button, "Can't
scan?" at the bottom.

| State | Shows |
|-------|-------|
| Looking | `screen.scan.{title,hint,torch,cannot}` |
| Too dark for 5 seconds | `screen.scan.dark` |
| Not one of ours | `screen.scan.wrong_code` |
| An invite that expired | `error.code.expired` |
| Camera refused | `screen.permission.camera`, then paste and file |
| Camera broken or held by another app | `screen.scan.no_camera` |
| Cannot scan | Sheet: `screen.scan.{paste,file}` |

No signal: scanning works; connecting needs the same Wi-Fi or hotspot (`screen.common.same_network`). Engine: `join.start` with the scanned ticket, event `pair.check_number`.

## Check number `check_number`

Both sides. Layout: title, the number in four groups of four in very large
digits, what to do, two buttons side by side and equally sized (no default, so
nobody taps yes by habit).

| State | Shows |
|-------|-------|
| Inviter | `screen.check_number.{title,inviter,match,differ}`, plus who is asking: `screen.check_number.asking` with the name they gave |
| Joiner | `screen.check_number.{title,joiner,match,differ}` |
| A device with that name already in the circle | `screen.check_number.name_taken` above the number |
| They say it differs | Both sides: `error.code.wrong_number`, nothing changed, start again |
| One side confirmed | `screen.check_number.waiting_other` |

No signal mid way: `screen.common.lost_midway`, start again; nothing was added. Engine: `invite.approve` or `invite.refuse`; `join.confirm` or `join.cancel`.

## Waiting `waiting`

Joiner, after confirming.

| State | Shows |
|-------|-------|
| Waiting for approval | `screen.waiting.{title,ask,cancel}` |
| App closed and opened again | Same screen, same number (`screen.waiting.same_number`) |
| Over 10 minutes | `screen.waiting.long`, offer to start again |
| Refused | `error.code.refused` |

No signal: keeps waiting and says `screen.common.offline`. Engine: `join.state` when the app opens again, `join.cancel`, event `progress`.

## Joined `joined`

Layout: tick, circle name, role, first copy progress, "you can use the app now".

| State | Shows |
|-------|-------|
| First copy running | `screen.joined.{title,role,first_copy}` and `screen.common.{progress,data_used,safe_to_leave}` |
| Large first copy on mobile data | Ask first: `screen.joined.{big,big_wifi,big_now}` |
| Done | `screen.joined.done`, then "where does this device live" ([01](01-first-run.md#where-does-this-device-live-place)) |
| Stopped half way | `screen.joined.resume`, carries on from where it stopped |

The progress shows steps from the engine (`step.*`) and counts, never a bare spinner: a first copy of a big circle takes minutes on a cheap phone (G-092).

No signal: `screen.common.offline`; resumes by itself. Engine: events `progress`, `data.used`, `sync.done`.

## By file or paste `join_file`

For different places, broken cameras and no shared network. Three numbered steps
on one screen, each ticked as done.

| State | Shows |
|-------|-------|
| Joiner, step 1: make the request | `screen.join_file.{title,step_request,share_request,your_number}` and the check number |
| Joiner, step 2: open the invite | `screen.join_file.{step_invite,open_invite,paste}` |
| Inviter | `screen.join_file.{inviter_title,open_request}`, then Check number, then `screen.join_file.share_invite` |
| Wrong way round (an invite where a request belongs) | `error.code.wrong_kind` |
| Cut short or not ours | `error.code.damaged` |
| Invite for another device | `error.code.other_device` |

The invite holds sealed keys for one device. Share it to that person only (`screen.join_file.to_them_only`).

No signal: works, the file can go by Bluetooth, USB or later. Engine: `join.request_code`, `invite.check_code`, `invite.with_code`, `join.with_invite`.

## Refusals

Every refusal says what happened, that nothing changed, and what to do.

| Code | When | Words |
|------|------|-------|
| `code.expired` | Code older than its time | `error.code.expired` |
| `code.wrong_number` | A side said "different" | `error.code.wrong_number` |
| `code.refused` | The inviter said no | `error.code.refused` |
| `role.not_allowed` | Not someone who looks after the circle | `error.role.not_allowed` |
| `code.other_version` | The two apps speak different versions | `error.code.other_version` |
| `network.none` | Cannot reach the other device | `error.network.none`, then `screen.common.same_network` |
| `name.bad` | Empty or taken name | `error.name.bad`, back to the name |
| `circle.exists` | This device is in a circle | `error.circle.exists` |
