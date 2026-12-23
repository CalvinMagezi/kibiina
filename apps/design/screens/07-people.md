# People and devices

## List `people`

Layout: devices, each with name, role words, place, last seen, "this device"
marked; main button "Add a person or device" for admins.

| State | Shows |
|-------|-------|
| Only this device | `screen.people.{alone,add}` |
| Normal | `screen.people.{this_device,last_seen,add}` |
| Not seen for 14 days | Triangle and `screen.people.not_seen` |
| Never seen | `screen.people.never_seen` |
| Removed | Under a folded `screen.people.removed` heading |
| Place unknown | `screen.people.no_place`, tap to set |
| Not an admin | No add button, `screen.people.ask_admin` |

The recovery words' hidden member is never listed.

No signal: the list is what this device last knew, with `screen.common.offline`. Engine: `devices.list`, event `status.changed`.

## One device `device`

| State | Shows |
|-------|-------|
| Any | Name, role and its explanation, place, last seen, check mark if fresh |
| Set place | `screen.device.place` with the [place choices](01-first-run.md#where-does-this-device-live-place), kept on this device only (`screen.device.place_local`) |
| Change role (admin) | `screen.device.change_role`, the role rows, a confirm sheet `screen.device.role_confirm` |
| Would leave nobody looking after the circle | Change disabled, `screen.device.last_admin` |
| Admins already three | `screen.invite.admins_full` |
| Name | Shown only. `screen.name_device.fixed`: a name cannot be changed after joining |
| This device | `screen.device.leave` goes to [More](10-more.md#leave-circle-leave) |
| Another device, admin | `screen.device.remove` |

Engine: `devices.set_place`, `devices.set_role`.

## Remove `remove_device`

Confirm sheet, then progress.

| State | Shows |
|-------|-------|
| Confirm | `screen.remove.{title,will,will_not,do}`: they can no longer get new records; they keep what they already saw |
| Removing | `screen.remove.working` |
| Removed, not yet sent | `screen.remove.send_soon`: the change reaches others when this device sends |
| Sent | `screen.remove.done` |
| Keeper step | Once a keeper is used: `screen.remove.keeper_secret`. The keeper changes its secret by itself after the next send (ADR-0043). If this device is not the keeper's owner, `screen.remove.keeper_manual` |
| Two admins removed each other | [Two admins removed each other](12-hard-moments.md#two-admins-removed-each-other) |

No signal: removal is recorded and waits to be sent; say so. Engine: `devices.remove` (`key_change` says whether it is finished), `sync.now`.

## Lost my phone `lost`

A guided path from People or after getting records back. One step per screen.

| Step | Shows |
|------|-------|
| 1. Which one | `screen.lost.{title,which}`: the device list, last seen |
| 2. Remove it | The remove sheet above |
| 3. Its copy | `screen.lost.keeps`: what was on it can still be read by someone who unlocks it |
| 4. Words | If the words were on or near that phone: `screen.lost.{words_question,new_words}` which goes to [new words](10-more.md#words-words) |
| 5. Replace | `screen.lost.add_new` if fewer than three copies remain |
| Not an admin | `screen.lost.ask_admin`, with what to tell them |

Engine: `devices.remove`, `words.new`.
