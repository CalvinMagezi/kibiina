# Hard moments

States any screen can fall into. Each says what is still safe, and one thing to
do. A problem is said once, not on every try (G-319).

## No signal

Offline bar: `screen.common.offline`. Writing, listing, photos and files keep
working. Actions that need another device say `error.offline` once and offer
carry by file.

## Slow signal

After 10 seconds with no bytes moving, say how long the app will wait:
`screen.common.slow` with a countdown (G-283). Say "still working" only while
bytes are arriving. If the other side cannot be reached, say that, not "working"
(G-321). Then `error.gave_up` once, with `screen.common.try_again`.

## Network changes

Moving between Wi-Fi and mobile data: transfers carry on from where they were.
If the new network is metered and the rest is over 5 MB, ask
(`screen.joined.big`).

## Disk full

Saving refuses and keeps what was typed: `error.storage_full` with how much is
needed, and `screen.home.free_space`. Nothing half written is left behind.

## Clock wrong

`attention.clock_wrong` names whose date looks wrong (this device or another).
Records are never refused for it. Button: `screen.common.open_date_settings` on
this device.

## Some records closed

`attention.keys_owed`: an admin opening their app sends what is needed.

## Records that cannot be opened

`attention.records_damaged` with how many and from whom.

## A device may have been copied

`attention.possible_copy`: two different histories from one device. An admin
should remove it and add it again.

## Two admins removed each other

`attention.admins_conflict`: says who did what, and that the circle keeps one
admin. Button to People.

## Database damaged

`attention.storage_damaged`: do not delete the app. Ways out in order:
`screen.damaged.{export,restore,help}`: export what can be read, get records
back on a fresh install, share a report.

## Engine stopped

`screen.engine.restarting` while the app restarts it; after three failures
`error.engine_stopped` with `screen.engine.{restart,report}`. Records on disk are
not affected.

## Update failed and rolled back

`error.update_rolled_back` once, on the next open. The old version is running and
records are unchanged.

## Lock screen and switching apps

Secret screens show a blank card in the app switcher. A half typed note is kept.
Half typed words are cleared.

## Generic

Any unknown error: `error.unknown`, with Details (the code) and Report.
