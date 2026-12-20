# Lab run 1: three real devices, one morning

The first time Kibiina runs on hardware that is not a cloud machine: an Apple
chip Mac, an Intel Mac and a Samsung Galaxy A32 (a low-end Android phone). This
page is the whole plan. The morning checklist comes first. The rest says what
to expect and what to write down.

**The problem it solves.** Everything we know about speed, size and
reliability comes from one Linux machine. The pilot farm will run on phones like
the A32 over a poor link. Until a real phone runs the code we do not know
whether a one-year history opens in seconds or in minutes (G-027, G-037),
whether the prebuilt file runs at all on a Mac or a phone (G-068), or whether
the eight-word recovery is quick enough on a cheap processor (G-036).

**The value.** One morning, three devices, one results file each. It settles
whether the cheap-phone floor holds, fixes the time budgets in `docs/LAB.md`
with real numbers, and tells the build sessions what to fix first. A failure is
a good result: it goes in `docs/GAPS.md` and costs nothing at the farm.

Kibiina is experimental. The circles in this run are throwaways with throwaway
words. Put nothing real in them (`SECURITY.md`).

## What is on main, and what is not

The commands depend on which pull requests have landed in the build you test.
`lab-run.sh` prints which of these the build has, so the results say it. At the
time of writing (check the Pull requests tab, it moves fast):

| Pull request | What it adds | Commands it brings |
|--------------|--------------|--------------------|
| 8, 10 (merged) | folder keeper, hub loop, install road, device check | `keep`, `fetch`, `sync --every`, `kibiina-device-check` |
| 19, 21 (merged) | a suite id on every key and box, then suite 2 (X-Wing hybrid). New circles use it | `request --out`, `invite @file` |
| 24 (merged) | post-quantum second signature on checkpoints | none |
| 30 (merged) | setup and doctor, codes as files, `bootstrap.sh` | `setup`, `doctor` |
| 39 (merged) | signed releases, the installer checks the signature | `install.sh --sums --sig` |
| 20 (merged) | the hub: one command to serve a circle, one line to link a device | `hub`, `link` |
| 38 (open) | the hub's secure road and a key per device | none |
| 27 (open) | trusted snapshot for fast open | `check` |
| 29 (open) | Android guide `docs/ANDROID.md` | none |

Rule: **all three devices must run the same commit or tag.** Every build says
`0.0.0` (G-191), so the results record where the build came from. If the
three differ, stop and fix that first: a circle made by one build may not open on
a build with a different format, and pull requests 19 and 21 have just changed it.

## Morning checklist

About 90 minutes with a coffee, or 2 hours if the phone builds from source.
Devices can run in parallel from step 3. Replace `<owner>/<repo>` with this
repository.

### 1. Choose the road, and the commit

Merge this kit and any pull request you want in the build first. Then pick one.

**Road A, from source at one commit. Needs no tag and no key. Use this for run 1.**
It builds the same code on all three devices, and the build is the install test.
Find the commit once, then use that same commit on every device:

```sh
git ls-remote https://github.com/<owner>/<repo> refs/heads/main     # the first column
```

**Road B, from release files. The one step only the maintainer does.** It also tests the
release files, and gives the Intel Mac file its first run, but the workflow
refuses a tag until the release key exists (`docs/RELEASING.md`, step 0: two
commands and a pull request that commits the public half). Nothing here pushes a tag.

```sh
git checkout main && git pull
git tag v0.0.0-lab.1 && git push origin v0.0.0-lab.1
```

Wait for the `release` run to go green (about 15 minutes, Actions tab). The draft
is not public, so install from downloaded files, as in step 2. Signing the draft
(`scripts/sign-sums.sh`) is not needed for this run: `--unsigned-ok` installs the
files you downloaded yourself.

### 2. Get the command onto each device

**Road A**, on every device, with the same `<commit>`:

```sh
time (curl -fsSL https://raw.githubusercontent.com/<owner>/<repo>/main/scripts/bootstrap.sh \
  | KIBIINA_REPO=<owner>/<repo> sh -s -- --from-source --ref <commit>)
export PATH="$HOME/.local/bin:$PATH"       # or the line it prints
kibiina --version                          # kibiina 0.0.0
```

It checks what is missing (a C compiler, git, Rust) and says how to get it. It asks
before it installs Rust. Write down the `real` time it prints: nobody has timed a
source build on a phone (G-068). The scripts of the kit are in the source copy it
leaves, `~/.local/share/kibiina/src/scripts/lab/`, so step 3 is already done.

On the Galaxy A32 first read `docs/ANDROID.md` (Termux from F-Droid, `uname -m`,
`termux-wake-lock`, the 32-bit case). A source build there is 20 to 60 minutes and may be
killed for memory: that is a result, record it. If the phone gets a release file
instead (Road B), carry it as a document, not a photo.

**Road B**, on the Mac you work at, signed in to the GitHub command line:

```sh
mkdir -p ~/lab1 && cd ~/lab1
gh release download v0.0.0-lab.1 --repo <owner>/<repo>
sh install.sh --unsigned-ok --file kibiina-0.0.0-lab.1-aarch64-apple-darwin.tar.gz
export PATH="$HOME/.local/bin:$PATH"
kibiina --version
```

The files for each device (`uname -sm` says which):

| Device | File | `uname -sm` |
|--------|------|-------------|
| Apple chip Mac | `kibiina-0.0.0-lab.1-aarch64-apple-darwin.tar.gz` | `Darwin arm64` |
| Intel Mac | `kibiina-0.0.0-lab.1-x86_64-apple-darwin.tar.gz` | `Darwin x86_64` |
| Galaxy A32 (Termux, 64-bit) | `kibiina-0.0.0-lab.1-aarch64-unknown-linux-musl.tar.gz` | `Linux aarch64` |

Carry `install.sh` and the file to the other devices (AirDrop, a USB disk, `adb push`)
and run the same install line with their file name. Tell `lab-run.sh` the tag in
step 4 with `--build v0.0.0-lab.1`.

If install fails, that is the first result. Copy the error and `uname -srm`.

### 3. Get the kit (only on Road B)

On Road A the kit came with the source copy. On Road B, on each device:

```sh
mkdir -p ~/kibiina-kit/scripts/lab && cd ~/kibiina-kit
for f in lab-run.sh lab-pair.sh dogfood-smoke.sh; do
  curl -fsSL -o scripts/lab/$f https://raw.githubusercontent.com/<owner>/<repo>/main/scripts/lab/$f
done
```

It is a few kilobytes, no clone. On the phone, `pkg install curl` first if needed.

### 4. Run the one-device part (no typing)

```sh
cd ~/.local/share/kibiina/src     # Road A. Road B: cd ~/kibiina-kit
sh scripts/lab/lab-run.sh                       # Road B: add --build v0.0.0-lab.1
```

It names the device from the hardware, runs the device check twice (200 and
500 records), then the dogfood smoke test, and writes
`lab-results/<date>-<device>.md`. It copies the whole file to the clipboard when
the device has one. Add `--quick` on the phone if the first part has not finished
in 5 minutes: press Ctrl-C, then `sh scripts/lab/lab-run.sh --quick --records 50`.

### 5. Run the three-device part

One circle, carried by hand, no shared folder. A code is one very long line, about
2,400 characters since suite 2 (G-072): send it by any chat, or as the `.txt` file
each step also saves in Downloads, and give that file's path in place of the code.
Universal Clipboard also works between the two Macs. Use the
M4 Mac as the keeper. Each line is one device. "Send" means any chat.

```sh
# M4 (keeper)
sh scripts/lab/lab-pair.sh start

# Intel Mac and A32, each
sh scripts/lab/lab-pair.sh request           # copies the code. Send it to the M4

# M4, once per code received: copy the code, then
sh scripts/lab/lab-pair.sh invite            # reads the clipboard, or asks you to paste
sh scripts/lab/lab-pair.sh invite '<the code>' # or give the code on the line
# It copies the invite. Send it back to the device the code came from

# Intel Mac and A32, each
sh scripts/lab/lab-pair.sh join              # reads the clipboard, or paste the invite after it

# M4: write the file, send it as a document to both devices
sh scripts/lab/lab-pair.sh export start

# Intel Mac and A32, each (the path is where you saved the file)
sh scripts/lab/lab-pair.sh import ~/Downloads/<the file>
sh scripts/lab/lab-pair.sh write             # a record from this device
sh scripts/lab/lab-pair.sh export back       # send that file to the M4 and to the other device

# Every device, for each file received
sh scripts/lab/lab-pair.sh import <file>

# Every device, last
sh scripts/lab/lab-pair.sh check
```

`check` prints a fingerprint. **Pass: the same fingerprint and the same record
count on all three devices.** Each step is noted in
`lab-results/<date>-<device>-crossdevice.md` with its time. `report` prints that
file and copies it.

On Termux, `termux-clipboard-get` and `-set` need the Termux:API app (from
F-Droid) and `pkg install termux-api`. Without them the scripts ask you to
paste the code, which also works.

`docs/ADD_A_DEVICE.md` is the plain-words version of the request, invite and
join steps. If a step here is hard to follow, say which one in the notes.

### 5b. Over the Wi-Fi with the hub (optional, if `lab-run` says `has hub, link: yes, yes`)

After the steps above, the circle lives in `~/.kibiina-lab/home` on each device. All three
devices on the same Wi-Fi:

```sh
# M4: serves the circle and keeps its own copy fresh. Leave it running
kibiina hub --lan --every 60 --home ~/.kibiina-lab/home      # prints a "kibiina link http://..." line

# Intel Mac and A32, each: paste that line, then sync
kibiina link http://<the line it printed> --home ~/.kibiina-lab/home
kibiina sync --home ~/.kibiina-lab/home                      # says "This used about N KB of data"
sh scripts/lab/lab-pair.sh write && kibiina sync --home ~/.kibiina-lab/home
```

Then `lab-pair.sh check` on all three: same fingerprint. Write down the KB each `sync`
reports: it is the data cost, and the A32 measure for a person on paid data. Some
Wi-Fi blocks devices from seeing each other (`docs/LAB.md`, L0-3): if the link
fails, that is the result, with the router or hotspot named by type. `docs/HUB.md`
has the rest. The hub does not encrypt the road yet (G-080), so use a network you trust.

### 6. Record the results

Quick and from anywhere: open a new "Device report" issue on the repository
for each device, and paste the `lab-run` file and the cross-device file into it.
The form takes both.

Or commit from a clone on the Mac (hooks installed, `./scripts/install-hooks.sh`):
put the files in `lab-results/`, then

```sh
git checkout -b lab-run-1 && git add lab-results
git commit -m "lab: results of run 1" && git push -u origin lab-run-1
```

Look at each file before you share it. The scripts remove your home folder, user
name and computer name. They do not remove anything you typed into "By hand".
Do not commit anything but these text files.

### 7. By hand while you wait (two minutes each)

Fill the "By hand" block at the end of each results file: battery before and
after (the script reads it where it can), whether the phone got warm, battery
saver or low power mode on, and for the phone the data used (Settings,
Connections, Data usage) from before step 2 to after step 5. The scripts use
no network themselves. The data used is what the install and the codes cost.

## What to expect, and the time budget

The reference is the cloud Linux machine the code was built on (4 cores). The
laptop numbers are guesses from it. The phone numbers are a guess too and the
run exists to replace them.

| Part | Reference machine | Expect on a Mac | Expect on the A32 | Stop and write it down if |
|------|-------------------|-----------------|-------------------|---------------------------|
| install from a file | under 5 s | under 30 s | under 1 min | over 5 min |
| install by building | 49 s | 1 to 5 min | 20 to 60 min, may run out of memory | killed, or over 90 min |
| `lab-run.sh`, default | about 35 s | under 1 min | 5 to 15 min | over 20 min |
| device check, 200 records | 3 s | under 5 s | 30 s to 2 min | over 5 min |
| `time, list (replay)` at 200 | 21 ms | under 100 ms | under 1 s | over 5 s |
| `time, restore-test` | 0.1 s | under 1 s | under 5 s | over 15 s (G-036) |
| `time, restore on a blank home` | 0.25 s | under 2 s | under 10 s | over 30 s |
| cross-device steps, each | 5 to 20 ms | under 1 s | under 5 s | over 30 s |

A write costs one full open of the history, so loading records with `kibiina add`
in a loop gets slower as the history grows: 10 ms per record at 250 records and
49 ms at 1,000 on the reference machine (G-190). That is why the second pass is
500 records and not 5,000.

Expected output, in short:

- `lab-run.sh` ends with `result: 3 passed, 0 failed` (or 2 with `--quick`: the
  device check once, and the dogfood test), and `wrote lab-results/...`.
- The device check block ends `result: 14 passed, 0 failed`.
- The dogfood test ends `PASS: keep, sync, fetch and the hub loop work on this device.`
- Each `lab-pair.sh` step prints `ok:` and its time. `FAIL:` ends the step and says why.
- `lab-pair.sh check` prints `fingerprint` and the same words on all three.

## A fourth device: a second Android phone that stays home

A home may have a second phone that stays on a charger and could serve as a
standby hub. It runs the same steps as the A32 below (`docs/ANDROID.md`, Termux
from F-Droid, `uname -m`, `termux-wake-lock`): install, `lab-run.sh`, and as a
member in step 5. Say in the results file which phone it is and that it was
plugged in, because its battery and heat are the question for an always-on
phone. Its results are the second line of G-081 and G-124. The two week test of
which device is a good keeper is `docs/HUB-SOAK.md`: start it once step 5b has
passed.

## The Galaxy A32

`docs/ANDROID.md` is the guide: Termux, which route, 32-bit or 64-bit, and the
known failures. This page adds only what the run needs.

- `uname -m` says `aarch64` for a 64-bit phone: use the release file. `armv8l`
  or `armv7l` is a 32-bit userland: there is no prebuilt file, so build from
  source and time it.
- `termux-wake-lock` first, and keep the screen on while `lab-run.sh` runs. A
  phone that sleeps mid-run gives a bad time, and that is worth saying in the
  notes.
- Note battery saver, free storage (the script reads it) and whether the phone
  was on its charger.
- Results off the phone: `lab-run.sh` copies the file to the clipboard if the
  Termux:API app is there. Otherwise `cp lab-results/*.md ~/storage/downloads/`
  after `termux-setup-storage`, then `adb pull`, or open the file in a text
  viewer and share it to yourself.
- If the command "does not run": record `uname -srm`, `getprop ro.product.model`,
  `getprop ro.build.version.release` and the exact message. A `Killed` during a
  source build means it ran out of memory: record the memory line from
  `/proc/meminfo`.

## When something fails

- Do not fix it on the spot, except to carry on. Copy the output. Run `kibiina doctor`
  and paste what it says: it checks the device and says what is wrong.
- Put it in a Device report issue, or in `docs/GAPS.md` as the next gap
  number, with the step, the device and the build (commit or tag).
- A wrong or missing number is a result. An undetected wrong answer (the
  fingerprints differ and every step said `ok`) is the worst result: say so first.

## After the run

A build session reads the results files, copies the times into
`docs/LAB.md` and the measurements file (`docs/measurements.md`), closes or
rewrites G-027, G-036, G-037 and G-068 with real numbers, and opens a gap for
every surprise. The same kit then runs again on the next build, and the results
files show the change.

Not covered here, and still waiting on a person: S53, the cold-start run by
someone who was not at setup (`docs/LAB.md`), the iPad and Safari, the 14 day
heartbeat (L0-4, L0-5), and the always-on hub on a real network for days (G-081,
scripts and guide ready in `docs/HUB-SOAK.md`).
