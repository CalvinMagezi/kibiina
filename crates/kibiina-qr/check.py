#!/usr/bin/env python3
"""Checks kibiina-qr against another encoder and against decoders.

Every version from 1 to 40, both modes:
- module for module the same as the `segno` encoder (for one of the eight
  masks: the choice of mask is ours and does not change what is read);
- read back by the `zbar` decoder.

Then pairing sized codes are read back from pictures made bad the way a cheap
camera makes them.

Not part of the gates: it needs packages from outside the repository.

    python3 -m venv /tmp/qrcheck && /tmp/qrcheck/bin/pip install segno pyzbar opencv-python-headless numpy
    cargo build -q -p kibiina-qr --example rows
    /tmp/qrcheck/bin/python3 -I crates/kibiina-qr/check.py target/debug/examples/rows

pyzbar needs the zbar library (`apt install libzbar0`).
"""
import random
import subprocess
import sys

import cv2
import numpy as np
import segno
from pyzbar import pyzbar

ALNUM = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:"


def ours(program, texts):
    out = subprocess.run(
        [program], input="".join(t + "\n" for t in texts), capture_output=True, text=True, check=True
    ).stdout
    codes = [b.split("\n") for b in out.strip().split("\n\n")]
    assert len(codes) == len(texts)
    return [np.array([[c == "1" for c in row] for row in code]) for code in codes]


def theirs(text, version, alnum, mask):
    q = segno.make(
        text,
        version=version,
        error="m",
        mode="alphanumeric" if alnum else "byte",
        mask=mask,
        micro=False,
        boost_error=False,
    )
    return np.array([[bool(c) for c in row] for row in q.matrix])


def picture(code, scale):
    img = np.where(np.pad(code, 4), 0, 255).astype(np.uint8)
    return np.kron(img, np.ones((scale, scale), dtype=np.uint8))


def read(img):
    found = pyzbar.decode(img, symbols=[pyzbar.ZBarSymbol.QRCODE])
    return found[0].data.decode() if found else None


def longest(version, alnum):
    lo, hi = 0, 3400
    while lo < hi:
        mid = (lo + hi + 1) // 2
        try:
            theirs(("A" if alnum else "a") * mid, version, alnum, 0)
            lo = mid
        except ValueError:
            hi = mid - 1
    return lo


def bad_picture(code, rng):
    """A phone held by hand: off square, a bit soft, dim and noisy."""
    img = picture(code, 8)
    h, w = img.shape
    canvas = 640
    size = rng.randint(260, 440)
    img = cv2.resize(img, (size, size), interpolation=cv2.INTER_AREA)
    base = (canvas - size) / 2
    src = np.float32([[0, 0], [size, 0], [size, size], [0, size]])
    tilt = size * 0.08
    dst = np.float32([[base + x + rng.uniform(-tilt, tilt), base + y + rng.uniform(-tilt, tilt)] for x, y in src])
    out = cv2.warpPerspective(
        img, cv2.getPerspectiveTransform(src, dst), (canvas, canvas), borderValue=200
    )
    out = cv2.GaussianBlur(out, (0, 0), rng.uniform(0.5, 1.4))
    contrast = rng.uniform(0.35, 0.9)
    out = out.astype(np.float32) * contrast + rng.uniform(10, 90)
    out += np.linspace(0, rng.uniform(0, 50), canvas, dtype=np.float32)[None, :]
    noise = np.random.default_rng(rng.randint(0, 2**31)).normal(0, rng.uniform(2, 9), out.shape)
    return np.clip(out + noise, 0, 255).astype(np.uint8)


def main():
    program = sys.argv[1]
    rng = random.Random(1)
    cases = []
    for version in range(1, 41):
        for alnum in (True, False):
            n = longest(version, alnum)
            letters = ALNUM if alnum else "abcdefghijklmnopqrstuvwxyz0123456789:/@.-"
            text = "".join(rng.choice(letters) for _ in range(n))
            if not alnum:
                text = "a" + text[1:]
            else:
                text = "A" + text[1:].rstrip(" ") if text.endswith(" ") else "A" + text[1:]
            cases.append((version, alnum, text))
    codes = ours(program, [t for _, _, t in cases])
    for (version, alnum, text), code in zip(cases, codes):
        side = version * 4 + 17
        assert code.shape == (side, side), (version, alnum, code.shape)
        assert any(np.array_equal(code, theirs(text, version, alnum, m)) for m in range(8)), (
            f"differs from segno: version {version}, alnum {alnum}"
        )
        assert read(picture(code, 4)) == text, f"zbar cannot read version {version}, alnum {alnum}"
    print(f"{len(cases)} codes, versions 1 to 40: same as segno and read by zbar")

    # What pairing shows: about 150 letters, and a keeper line of about 160.
    trials, good = 300, 0
    letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"
    texts = ["KIB1-PAIR-" + "".join(rng.choice(letters) for _ in range(140)) for _ in range(trials)]
    for text, code in zip(texts, ours(program, texts)):
        good += read(bad_picture(code, rng)) == text
    print(f"pairing sized codes from bad pictures, one shot each: {good}/{trials} read by zbar")
    assert good >= trials * 0.8


if __name__ == "__main__":
    main()
