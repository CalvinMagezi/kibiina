# Circle apps `apps`

Signed web apps that run inside Kibiina and keep their records in the circle
(ADR-0058). Reached from More, and each added app has a button on Home.

**The problem:** an estate app should be one tap, with no web address, account
or data bundle. **The value:** its records are the circle's records, so they
survive a lost phone, and an update never breaks the only copy.

## List `apps`

| State | Shows |
|-------|-------|
| None | `screen.apps.empty` and `screen.apps.add_file` |
| Some | One row per app: its name and `screen.apps.state_{new,unknown_publisher,ready,update,stopped,withdrawn,problem}` |

Title `screen.apps.title`; on More the row is `screen.more.apps`. A button
`screen.apps.add_file` picks a `.kibapp` file; a file shared to Kibiina from a
chat lands on the same screen, which first asks `screen.apps.add_confirm`.
After adding: `screen.apps.file_added`. No
signal: everything already on this phone works. Engine: `apps.list`,
`apps.add_file`.

Home shows a button `screen.apps.open_named` for each app already added.

## One app `app`

| State | Shows |
|-------|-------|
| New, an admin vouched | `screen.apps.vouched`, `screen.apps.box` (a page app: `screen.apps.box_page`), main button `screen.apps.add` with the size |
| New, nobody vouched | `screen.apps.compare`, the publisher's code in groups of four, `screen.apps.box` (a page app: `screen.apps.box_page`), main button `screen.apps.codes_match` |
| Ready | Main `screen.apps.open`, then `screen.apps.shortcut`, `screen.apps.go_back` (if it can), `screen.apps.remove` |
| Update ready | Main `screen.apps.update` with the size, `screen.apps.open`, `screen.apps.go_back` |
| Stopped | `screen.apps.stopped_body`, `screen.apps.go_back` if it can |
| Withdrawn | `screen.apps.withdrawn_body`, `screen.apps.remove` |
| Problem | `screen.apps.problem_body`, `screen.apps.remove` |
| Working | `screen.apps.getting` with progress |
| Updated | `screen.apps.updated` |

For an admin, below a heading `screen.apps.everyone`: `screen.apps.vouch` (then
`screen.apps.vouched_done`), `screen.apps.stop` with a confirm
(`screen.apps.{stop_title,stop_body}`) and `screen.apps.withdraw` with a
confirm (`screen.apps.{withdraw_title,withdraw_body}`).

Removing confirms with `screen.apps.{remove_title,remove_body}`: the records
stay in the circle. Going back confirms with
`screen.apps.{go_back_title,go_back_body}`.

No signal: opening, going back and removing work; adding and updating say what
is missing. Engine: `apps.install`, `apps.update`, `apps.rollback`,
`apps.remove`, `apps.vouch`, `apps.stop`, `apps.withdraw`.

## Running `app_view` (secret)

The app fills the screen under a thin bar with its name and
`screen.common.close`. Screenshots are blocked and the app switcher shows
nothing, because the page shows records. Nothing but the app's own address
loads; links that leave it do nothing. If the page cannot start:
`screen.apps.reopen`. Engine: `apps.open`, `apps.close`.

## On a computer

The same screens, without `screen.apps.shortcut` and `app_view`. The app opens
in the person's own web browser, so `apps.close` is not sent: the tab needs the
server while it is open. Opening from Home goes back to Home. The address is
never put on a command line: it goes into a file only this person can read, and
the browser is asked to open that file.
