# Hard moments

States any screen can fall into. Each says what is still safe, and one thing to
do. A problem is said once, not on every try (G-319).

## No signal

Offline bar: `screen.common.offline`. Writing, listing, photos and files keep
working. Actions that need another device say `error.network.none` once and offer
carry by file.

## Slow signal

After 10 seconds with no bytes moving, say how long the app will wait:
`screen.common.slow` with a countdown (G-283). Say "still working" only while
bytes are arriving. If the other side cannot be reached, say that, not "working"
(G-321). Then `error.keeper.unreachable` once, with `screen.common.try_again`.

## Network changes

Moving between Wi-Fi and mobile data: transfers carry on from where they were.
If the new network is metered and the rest is over 5 MB, ask
(`screen.joined.big`).

## Disk full

Saving refuses and keeps what was typed: `error.disk.full` with how much is
needed, and `screen.home.free_space`. Nothing half written is left behind.

## Clock wrong

`attention.clock_wrong` for a device whose date looks wrong, `error.clock.wrong`
when this device's clock cannot be right. Records are never refused for another
device's date. Button: `screen.common.open_date_settings`.

## A removal not finished

`attention.key_change_pending`: sending from this device finishes it.

## Two admins removed each other

`attention.two_admins_removed`, with a button to People.

## Database damaged

`attention.storage_damaged` and `error.home.damaged`: do not delete the app.
Ways out in order: `screen.damaged.{export,restore,help}`: export what can be
read, get records back on a fresh install, share a report.

## Engine stopped

`screen.engine.restarting` while the app restarts it, then
`attention.engine_restarted`; after three failures `screen.engine.stopped` with
`screen.engine.{restart,report}`. Records on disk are not affected.

## Update failed and rolled back

`attention.update_rolled_back` once, on the next open. The old version is running
and records are unchanged.

## Lock screen and switching apps

Secret screens show a blank card in the app switcher. A half typed note is kept.
Half typed words are cleared.

## Every code has words

The app shows `error.<code>` for any code the engine sends, and
`error.internal` for one it does not know, with Details and Report. Codes that
have no screen of their own:
`error.{protocol.unsupported,engine.locked,engine.bad_key,engine.busy,home.in_use,circle.none,device.unknown,device.self,file.not_found,file.not_allowed,data.limit,cancelled,not_built}`.
