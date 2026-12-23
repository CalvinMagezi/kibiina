# Lab builds: how to get one

Every merge to `main` that touches the code builds the app and the command for
Android, macOS and Windows (`.github/workflows/app.yml`). Nobody needs a build
tool on their own machine.

1. Sign in to GitHub. It does not hand out these files to anyone signed out.
2. Open the repository's **Actions** tab, then **app**, then the newest run on
   `main` with a green mark. A Mac download can arrive hours after the others,
   when GitHub is short of Mac machines.
3. Under **Artifacts** pick one. It downloads as a `.zip`. They are kept for 30
   days.

| Artifact | What is inside | For |
|----------|----------------|-----|
| `kibiina-android` | `kibiina-lab.apk` | Android 8 and later, 64-bit or 32-bit |
| `kibiina-macos-universal` | a `.tar.gz` with the command | any Mac with macOS 11 or later |
| `kibiina-macos-apple-chip`, `kibiina-macos-intel` | the same, half the size | when you know the chip |
| `kibiina-windows-x86_64` | `kibiina.exe` | 64-bit Windows 10 and later |
| `kibiina-app-macos` | the desktop app, `Kibiina-apple-chip.dmg` and `Kibiina-intel.dmg` | macOS 11 and later |
| `kibiina-app-windows-x86_64` | the desktop app, `kibiina-app.exe` | 64-bit Windows 10 and later |

**These are test builds.** None is signed with a key of ours, so anyone who could
change what you downloaded could change what runs. Take them only from this page.
Do not put records you cannot lose in them. They cannot update themselves; real
releases will, and [`UPDATES.md`](UPDATES.md) says how they are made.

## Android

Open the `.apk` on the phone and allow the install when it asks. You can start
a circle, write records, add a phone by sending a file, and get records back
with the eight words. Scanning a code to join is not there yet (it comes with
pairing), and records take no photos yet (G-501).

A newer lab build installs over an older one only once the lab signing key is set
up (`scripts/lab-signing-key.sh`, G-491). Until then remove the old one first,
which also removes everything it kept.

## macOS

```sh
tar -xzf kibiina-*-apple-darwin.tar.gz
xattr -d com.apple.quarantine kibiina-*-apple-darwin/kibiina
./kibiina-*-apple-darwin/kibiina --version
```

The second line removes the mark macOS puts on downloaded files. Without it the
Mac refuses to open an unsigned program.

## The desktop app on a Mac

Open the disk image and drag Kibiina to Applications. The first time, macOS
refuses it because no identity signed it: right click the app, choose **Open**,
then **Open** again, or run `xattr -dr com.apple.quarantine /Applications/Kibiina.app`.
It sits in the menu bar. After an update macOS may ask to allow access to the
keychain: allow it, or the app cannot open its records (G-583).

## The desktop app on Windows

Unzip to a folder that stays, then run `kibiina-app.exe`. It sits by the clock.
If Windows warns that the publisher is unknown, choose **More info**, then
**Run anyway**. To install it instead, rename it to `Kibiina-setup.exe` and open
it: it copies itself to your own folder and adds a Start Menu entry. Remove it
under Settings, Apps. Removing it keeps your records.

## Windows

Unzip, then run `kibiina.exe --version` in a terminal. If Windows warns that the
publisher is unknown, that is true of every unsigned lab build.
