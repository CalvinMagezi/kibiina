# Add a device to your circle

This is the whole road for putting Kibiina on a new laptop, Mac or phone and
bringing it into a circle you already have. It takes about five minutes, plus
the time to send two small files.

You need: a device that is already in the circle, the new device, and one
shared folder both can reach (Dropbox, Google Drive, OneDrive, iCloud, a shared
drive or a USB disk). Whoever runs that folder sees only scrambled files.

## In the same room: one code

When both devices are on the same Wi-Fi, or one shares a hotspot with the
other, no file is needed (ADR-0053).

1. On the device that looks after the circle: `kibiina pair` (add `--role` for
   another role). It shows a code to scan, and the same code as text.
2. On the new device: `kibiina pair <the code> --label "Field phone"`.
3. Both show the same number. Read it to each other and say `y` on both.

The new device is in, with the records and the keeper's line. A camera on a
phone will read the code once the app has its scan screen (G-540). Far apart,
or no shared network: use the files below.

## The five steps

**1. On the new device, get the command.**

```sh
curl -fsSL https://raw.githubusercontent.com/CalvinMagezi/kibiina/main/scripts/bootstrap.sh | KIBIINA_REPO=CalvinMagezi/kibiina sh
```

It uses a published release if there is one. Until there is, it builds from
source: it checks for git, a C compiler and Rust first, says how to get what is
missing, and asks before installing Rust. It never uses root. At the end it
prints the one line to add to your shell if `kibiina` is not found yet.
Pin what you build with `KIBIINA_REF=<commit you have read>`.

**2. On the new device, ask to join.**

```sh
kibiina setup        # choose 2
```

It asks for a name for this device and which shared folder to use, then writes
`~/kibiina-request-<name>.txt` and prints a **check number** of sixteen digits.
Send that file to the device that is already in (chat, e-mail, USB disk). Keep
the number on the screen: you will read it out in the next step.

**3. On a device already in the circle, let it in.**

```sh
kibiina setup        # choose 1, "Let another device in"
```

Give it the request file. It shows the name and the check number. Ask the person
with the new device to read theirs to you, on a call or face to face, not in the
chat the file came in. Only say yes if every digit matches. It writes `~/kibiina-invite-<number>.txt` and syncs.
Send that file back to the new device.

**4. On the new device, finish.**

```sh
kibiina setup        # choose 3
```

Give it the invite file and choose the same shared folder. It joins and syncs.
If the folder looks empty, the other device's files have not finished arriving:
wait for the sync tool and run `kibiina sync`.

**5. Check.**

```sh
kibiina doctor       # says what is wrong and what to type to fix it
kibiina members      # the new device is listed
```

Do this once per new device. After that, `kibiina sync` is all you run.

## Why files, and not a pasted code

A suite 1 request is about 170 characters. For a suite 2 device (the
post-quantum one, ADR-0019) a request and an invite are each about 2,400. That is too long to
read out, wraps and breaks in chat, and a terminal on a Mac can cut a pasted
line short (G-105). So the road is files. The commands accept all of these for a
code, and ignore wrapping and spaces:

```sh
kibiina join @invite.txt --folder <the shared folder>
kibiina join invite.txt  --folder <the shared folder>
cat invite.txt | kibiina join - --folder <the shared folder>
```

## By hand, without `setup`

```sh
# new device
kibiina request --label "laptop B" --out request.txt --folder <the shared folder>
# existing device
kibiina invite @request.txt --out invite.txt && kibiina sync
# new device
kibiina join @invite.txt --folder <the shared folder> && kibiina sync
```

## What the two files are

- The **request** holds the new device's public keys and the name it gave itself.
  It is not secret. It is not proof of who sent it: that is why you compare
  the check number. `kibiina invite` shows it and asks. A script that has
  already compared it adds `--yes`.
- The **invite** holds the circle's keys, sealed so that only the new device can
  open them. Send it to the person who asked, not to a group. Both files are
  written readable by you alone.
- If the numbers do not match, say no: nothing changes. If you let in the wrong
  one, `kibiina remove <device number>` on an admin device takes it out and
  changes the keys.

## When something goes wrong

| You see | Do |
|---------|----|
| `that is an invite code, not a request code` | you sent the files the wrong way round |
| `may have been cut short when it was pasted` | send the file, do not paste |
| `no shared folder is set` | `kibiina sync --folder <the shared folder>` |
| `kibiina: command not found` | add the line the bootstrap printed to your shell file, open a new terminal |
| `this device is already in a circle` | it is done. To use another circle on this machine, give it its own place: `--home <folder>` |
| anything else | `kibiina doctor` |

Not here yet: a device with no shared folder at all (the hub is a separate
change), and a phone with no terminal (use the browser build, `docs/INSTALL.md`).
