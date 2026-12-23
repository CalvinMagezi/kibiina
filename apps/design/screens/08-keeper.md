# Keeper mode `keeper`

The keeper is a device that stays on and holds a sealed copy so others can send
and get records when they are not together. Any phone on a charger, or a laptop
at home, can be it. Reached from More. It works on one Wi-Fi or hotspot; from
far away it needs a machine with a public address (say this:
`screen.keeper.far_away`).

Layout: switch "This device is the keeper", state line, the address as QR,
devices seen, space, warnings.

| State | Shows |
|-------|-------|
| Off | `screen.keeper.{title,about,turn_on}` |
| Not an admin | `screen.keeper.admins_only` |
| Starting | `screen.keeper.starting` |
| On | `screen.keeper.{on,address,show_code}` (**secret**), `screen.keeper.seen` with each device's name and last seen |
| On, nobody yet | `screen.keeper.nobody` |
| Space | `screen.keeper.{space,limit,share}`: used and limit, and each device's share this month (ADR-0045) |
| Nearly full (90 percent) | `screen.keeper.nearly_full` |
| Full | `error.keeper.full` |
| Phone may sleep, unplugged, under 20 percent, disk low | One warning row each: `screen.keeper.{warn_sleep,warn_unplugged,warn_battery,warn_disk}` |
| Network changed | Address updates by itself; `screen.keeper.new_address` (T4) |
| Turn off | Confirm sheet `screen.keeper.{off_title,off_body,turn_off}` |
| Port blocked or firewall | `screen.keeper.blocked` |
| Show code | `screen.keeper.{code_about,code_secret}`; anyone who scans it can send sealed files to this keeper, not read them |

No signal: the keeper works for devices on the same Wi-Fi or hotspot even with no internet. Engine: `keeper.start`, `keeper.stop`, `keeper.status`, event `peer.seen`.

## Using a keeper `link`

On a device that is not the keeper and has none yet: `screen.link.{title,about,scan,paste}`.

| State | Shows |
|-------|-------|
| Linking | `screen.link.checking` |
| Linked | `screen.link.done` with the keeper's name |
| Not reachable now | `screen.link.saved_later`: saved, will try again |
| Keeper refuses this device | `error.keeper.refused` |
| Line out of date after a removal | `screen.link.stale` |

Engine: `link.set`, `link.check`.
