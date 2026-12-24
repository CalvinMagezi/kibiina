# Releasing and updating the app

How a new version of the app reaches phones and computers, and what the owner
does once and for each release. The reasons are in
[ADR-0057](../adr/0057-installers-and-updates.md).

## Once, on an offline computer

The publisher key decides what every copy of the app will take as an update.
Make it on a computer that is not on the network, never in a cloud session or in
CI.

```sh
kibiina app key new publisher.key        # a passphrase, then 24 words on two papers
kibiina app key show publisher.key       # the fingerprint
```

Put the fingerprint, one line of 64 characters (spaces are fine), in
[`release/publisher.pin`](../../release/publisher.pin) and merge it. It is
public. Every build made after that takes updates from this key only. Read
[`APP_DELIVERY.md`](../APP_DELIVERY.md) for changing keys and for witnesses: a
second signer is cheap to add now and costs a key change later.

The Android app needs its own signing key too, because Android will not update
an app signed by another. Make it once and keep it with the publisher key, with a
copy elsewhere. Lose it and every phone has to remove the app and install again.

```sh
keytool -genkeypair -keystore android-release.p12 -storetype PKCS12 \
  -alias kibiina -keyalg RSA -keysize 4096 -validity 10000 -dname CN=Kibiina
```

## For each release

1. On `main`, get the number: `./scripts/build-number.sh`.
2. Tag and push: `git tag app-v<number> && git push origin app-v<number>`.
   `app-release.yml` makes a draft release with unsigned builds. A Mac build can
   come hours later; the others do not wait for it.
3. Download all the files of the draft into one folder.
4. On the offline computer, with the `kibiina` command built from that tag and
   Android's build tools:

```sh
KIBIINA=./kibiina ANDROID_HOME=<sdk> scripts/app-release.sh \
  --files <downloads> --key publisher.key \
  --keystore android-release.p12 --alias kibiina --out signed
```

   It checks the downloads, signs the APK, makes a signed update file
   (`.kibapp`) for each kind of device, checks each against the pin, and writes
   the download page (`index.html`) and `SHA256SUMS`.
5. Read the files, upload them to the draft and publish it. The command is
   printed at the end.

The `signed` folder is a whole download site: any web host serves it, and so
does a USB stick.

## If the publisher key is lost or stolen

Change to the spare key ([`APP_DELIVERY.md`](../APP_DELIVERY.md)) and ship a
release signed by it. A device that sees the change stops taking the old key,
from the circle or from a file.

Then put the new fingerprint in `release/publisher.pin` and release again. A new
phone that has never seen the change trusts what its build was made with.

## How a version reaches a device

| Road | What happens |
|------|--------------|
| The download page | First install. The person compares the publisher fingerprint with the one given in person |
| A `.kibapp` file | Carried by Bluetooth, a card or a chat. Updates, open it from the Updates screen (Android) |
| The circle | One device puts it in (`pass it on`), the others find it at their next sync and ask before downloading |
| Another phone | Android: Updates, "Give Kibiina to another phone" |

On Android the system installer asks the person. On a computer the app replaces
itself, starts the new build and goes back if it does not work. Under More,
Updates, a computer can also open an update file and go back one version.

## Size

Each update is the whole program: about 6 MB on Android and 16 MB on a computer
(measured from builds, G-656). Put it in the circle over Wi-Fi once and the
others fetch it locally.

## Not done yet

Windows and Mac downloads are not signed for the systems' own checks (G-653).
Nothing has been run on a real phone, Mac or Windows computer (G-652).
