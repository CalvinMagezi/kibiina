#!/usr/bin/env python3
"""The page people download the app from (ADR-0057): one HTML file beside the files.

No script, no outside request, no tracker. It works from any web host, a USB stick or a
folder on the local network. The Luganda is a draft (G-539).
"""

import argparse
import hashlib
import html
import pathlib
import sys

# (file, English, Luganda draft, how to open it in English, in Luganda)
DOWNLOADS = [
    (
        "Kibiina.apk",
        "Android phone",
        "Essimu ya Android",
        "Open the file. If the phone asks, allow your browser or file app to install it.",
        "Ggulawo fayilo. Essimu bw'eba ebuuza, kkiriza okugiteeka ku ssimu.",
    ),
    (
        "Kibiina-setup.exe",
        "Windows computer",
        "Kompyuta ya Windows",
        "Open the file. If Windows warns you, choose More info, then Run anyway.",
        "Ggulawo fayilo. Windows bw'ekulabula, londa More info, olwo Run anyway.",
    ),
    (
        "Kibiina-portable.exe",
        "Windows, without installing",
        "Windows, awatali kuteeka",
        "Runs from wherever you keep it, such as a USB stick.",
        "Ekola w'oba ogiterese wonna, gamba ku USB.",
    ),
    (
        "Kibiina-apple-chip.dmg",
        "Mac with an Apple chip",
        "Mac erina chip ya Apple",
        "Drag Kibiina into Applications. If the Mac refuses, open System Settings, "
        "Privacy and Security, then Open Anyway.",
        "Sika Kibiina ogiteeke mu Applications. Mac bw'egaana, genda mu System Settings, "
        "Privacy and Security, olwo Open Anyway.",
    ),
    (
        "Kibiina-intel.dmg",
        "Older Mac with an Intel chip",
        "Mac enkadde erina chip ya Intel",
        "Drag Kibiina into Applications. If the Mac refuses, open System Settings, "
        "Privacy and Security, then Open Anyway.",
        "Sika Kibiina ogiteeke mu Applications. Mac bw'egaana, genda mu System Settings, "
        "Privacy and Security, olwo Open Anyway.",
    ),
]

STYLE = (
    "body{font:18px/1.5 system-ui,sans-serif;margin:0 auto;max-width:40em;padding:1em}"
    "h1{font-size:1.6em}h2{font-size:1.2em;margin-bottom:.2em}"
    "a.get{display:inline-block;padding:.6em 1em;border:2px solid;border-radius:.4em;"
    "font-weight:bold;text-decoration:none}"
    "code{word-break:break-all;font-size:.8em}"
    "@media(prefers-color-scheme:dark){body{background:#111;color:#eee}a{color:#9cf}}"
)


def megabytes(size: int) -> str:
    tenths = (size + 99_999) // 100_000
    return f"{tenths // 10}.{tenths % 10} MB"


def page(folder: pathlib.Path, build: str, publisher: str) -> str:
    e = html.escape
    parts = [
        "<!doctype html>",
        '<html lang="en"><head><meta charset="utf-8">',
        '<meta name="viewport" content="width=device-width,initial-scale=1">',
        '<meta http-equiv="Content-Security-Policy" '
        "content=\"default-src 'none'; style-src 'unsafe-inline'\">",
        f"<title>Kibiina {e(build)}</title><style>{STYLE}</style></head><body>",
        "<h1>Get Kibiina / Funa Kibiina</h1>",
        f"<p>Version {e(build)}. Your records stay on your own devices.<br>"
        "<span lang=\"lg\">Ebiwandiiko byo bisigala ku byuma byo.</span></p>",
    ]
    for name, en, lg, how_en, how_lg in DOWNLOADS:
        path = folder / name
        data = path.read_bytes()
        digest = hashlib.sha256(data).hexdigest()
        parts.append(
            f"<h2>{e(en)} / <span lang=\"lg\">{e(lg)}</span></h2>"
            f'<p><a class="get" href="{e(name)}" download>{e(name)} ({megabytes(len(data))})</a></p>'
            f"<p>{e(how_en)}<br><span lang=\"lg\">{e(how_lg)}</span></p>"
            f"<p><code>SHA-256 {digest}</code></p>"
        )
    parts.append(
        "<h2>Check who made it</h2>"
        "<p>Once installed, Kibiina takes updates only from the publisher with this "
        "fingerprint. Compare it with the one you were given in person.</p>"
        f"<p><code>{e(publisher)}</code></p>"
        "</body></html>"
    )
    return "\n".join(parts) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--files", required=True, type=pathlib.Path)
    ap.add_argument("--build", required=True)
    ap.add_argument("--publisher", required=True)
    args = ap.parse_args()
    missing = [n for n, *_ in DOWNLOADS if not (args.files / n).is_file()]
    if missing:
        print(f"download-page.py: missing {', '.join(missing)}", file=sys.stderr)
        return 66
    (args.files / "index.html").write_text(
        page(args.files, args.build, args.publisher), encoding="utf-8"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
