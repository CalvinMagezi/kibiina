# Round 2 notes, 2026-12-22, build `37a549c`

Apple chip Mac, Intel Mac and Galaxy Note 10 (Termux), after the six sprints of
round 1 landed. All on one Wi-Fi.

| Check | Result |
|---|---|
| `lab-run.sh` | 3 of 3 on all three (the phone was 0 of 3 on `0ce5877`) |
| `app-smoke.sh` | pass on all three |
| Phone as hub | 20 MB sent from a Mac in 15 s, fetched by the other Mac, sha256 equal |
| Restore, fresh hub | blank phone home: `sync` and `fetch` work at once, sha256 equal, no admin action needed |
| Restore, hub roster from before ADR-0038 | records back, hub refuses the new key and says what to do (G-298). After one admin circle change and `sync`, a second restore works at once |
| `hub --every 30` and `sync --every 30` | records added by separate commands were on the other side 75 s later, both directions |
| `doctor` | nothing to fix on all three |
| Phone with Wi-Fi off | each wait is said, gives up after 91 s (G-309), catches up when the link is back |
| Closed pipe | exit 141 and no text on all three |

Seen on the way: G-318 to G-322.

Not proven on a device: that refused tries no longer shut out an address (the
phone made 6, the old limit was 10). Tests cover it.

Not run: Galaxy A32, a loop left over a day (G-304), a throttled or paid link
(G-311), `sweep --yes` on a live store, the 14 day soak, the offline page fix on
a phone browser (G-286), iPad or Safari, a restore done by another person.

## Hub soak, started 2026-12-22 20:15 UTC, build `37a549c`

Keeper: the Intel Mac on mains power, sleep disabled. Probe: the Galaxy Note 10,
on USB power with a wake lock, one sync a minute. Both stay at home on the same
Wi-Fi. Throwaway circle. The binary is a copy kept beside the soak folder, so
later installs do not change it. The first two probes passed. The 14 days end on
2027-01-05.

The same two devices also carry the day-long loop of G-304 during the first day.
