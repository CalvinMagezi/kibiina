# The hub soak: two weeks, two devices

**The problem.** The hub is the plan for a home with no shared folder: one
device that stays on, and phones that sync with it. It has run only on a cloud
machine, on loopback (G-081). We do not know whether an old laptop or a spare
phone stays reachable for two weeks under battery saving and Wi-Fi sleep, or
what a round costs in data on a real link. If the answer is no, the home needs
another plan before anyone is told their records are safe there.

**The value.** One number: how much of the time the hub was unreachable, against
the stop number of 2 percent (BRIEF-04). It also says how much data the other
device spends on keeping in step, which is what a family on a paid bundle feels.

The scripts are `scripts/lab/hub-soak.sh` (and `hub-soak-test.sh`, which runs
them for a minute on one machine so the tooling is trusted before the long run).
The run itself needs two real devices on one network and two weeks. A cloud
session cannot do it.

## Before you start

- Both devices run the same build (`docs/LAB-RUN-1.md`, step 1 and 2).
- The circle exists on both and the second device has joined through the hub
  (`docs/LAB-RUN-1.md`, step 5b: `link`, `join`, then one `sync` from the first).
  Use a throwaway circle with throwaway words (`SECURITY.md`).
- The keeper is the always-on device: a laptop on its charger, or a spare phone
  on its charger. Turn off sleep for it, and on an Android phone set Termux to
  "unrestricted" battery use (`docs/ANDROID.md`, G-124).
- The probe is a different device on the same Wi-Fi, one that goes about like a
  person's phone: it may be asleep, off the Wi-Fi or out of the house. A probe
  that is off the network counts as a failure, so run the probe on a device that
  stays home if you want to measure the hub, or one that travels if you want to
  measure what a person feels. Say which in the notes.

## The run

On the keeper (leave it running; Ctrl-C stops it):

```sh
sh scripts/lab/hub-soak.sh keeper --dir ~/hub-soak
```

It holds the device awake where it can (a wake lock in Termux, `caffeinate` on a
Mac), writes a heartbeat every minute, runs the hub, starts it again if it stops
and notes each stop. It prints a `kibiina link` line, also kept in
`~/hub-soak/link.txt`. It listens on the local network. Pass `--listen ADDRESS:PORT` to pick
the address yourself.

On the other device, once, then leave it running:

```sh
kibiina link <the line> --home ~/.kibiina-lab/home
sh scripts/lab/hub-soak.sh probe --dir ~/hub-soak --home ~/.kibiina-lab/home
```

The probe runs `kibiina sync` once a minute, the way a person's phone would, and
notes if it worked, how many seconds it took and how many bytes the hub road
used. A failed sync takes about 30 seconds: the command tries six times. So a hub
that restarts within half a minute is not counted. That is on purpose (G-283).

Once a day, on either device:

```sh
sh scripts/lab/hub-soak.sh report --dir ~/hub-soak
```

## Reading the report

```text
from ... to ... (335h42m), 19800 probes: 19610 ok, 190 failed
outages: 6, longest 41m00s, down 3h10m of 336h: 0.94 percent
a good sync took 1 s at the median, 4 s at the slowest
data used by the probe: 180.0 KB a day (2520000 bytes in all)
WITHIN: stop number is under 2 percent down; this run 0.94 percent
```

- **Down** is counted from the first failed probe to the next good one, so it is
  a little more than the real outage, never less.
- **Longest outage** and the keeper's stops say why: a keeper stop with an exit
  code is the hub crashing or being killed; a heartbeat gap is the whole device
  asleep or off. Read them with the dates against what you remember (power cut,
  Wi-Fi reboot, a phone that was not charging).
- Under 14 days the report says `NOT A FULL SOAK`. A pass before 14 days is a
  good sign, not a result.
- Write the numbers, the devices, the Wi-Fi and the battery settings in the
  results file (`lab-results/`) and in G-081 and G-124 when done.

## What this does not answer

- The poor link of a real farm. This is a good home network. L1-1 in
  `docs/LAB.md` cuts the link on purpose; the soak does not.
- Whether the hub keeps up with a big circle. It is a small throwaway circle.
- Whether an app on top of Kibiina feels fast. This measures reach and data.
