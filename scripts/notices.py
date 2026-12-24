#!/usr/bin/env python3
"""The licence notices that travel with a build (G-613).

    python3 -I scripts/notices.py --package kibiina-cli --target x86_64-unknown-linux-gnu --out FILE

Reads `cargo metadata` for the crates that go into that program on that target,
and writes their licence files, each text once. Made at build time and not kept
in the repository: the texts carry their authors' names and addresses. The same
sources give the same bytes, so two builds of a release still compare equal.
"""

import argparse
import json
import pathlib
import subprocess
import sys

PREFIXES = ("license", "licence", "copying", "notice", "unlicense")

MIT = """The MIT licence, for those above that are under it:

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""


def shipped(meta, root):
    """The packages from elsewhere that `root` links, by name and version."""
    nodes = {node["id"]: node for node in meta["resolve"]["nodes"]}
    packages = {p["id"]: p for p in meta["packages"]}
    ours = set(meta["workspace_members"])
    start = [p["id"] for p in meta["packages"] if p["name"] == root and p["id"] in ours]
    if not start:
        sys.exit(f"notices: no package {root} in this workspace")
    seen, todo = set(start), list(start)
    while todo:
        for dep in nodes[todo.pop()]["deps"]:
            # A test or build-script dependency is not in the program.
            if any(k["kind"] is None for k in dep["dep_kinds"]) and dep["pkg"] not in seen:
                seen.add(dep["pkg"])
                todo.append(dep["pkg"])
    found = (packages[i] for i in seen - ours)
    return sorted((p for p in found if p["source"]), key=lambda p: (p["name"], p["version"]))


def texts(package):
    folder = pathlib.Path(package["manifest_path"]).parent
    files = [f for f in folder.iterdir() if f.is_file() and f.name.lower().startswith(PREFIXES)]
    if package.get("license_file"):
        named = folder / package["license_file"]
        if named.is_file() and named not in files:
            files.append(named)
    for f in sorted(files, key=lambda f: f.name):
        yield f.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()


def notices(packages):
    out = [
        "Third party software in this program",
        "",
        "Kibiina is built with the Rust standard library (MIT or Apache-2.0) and the",
        "packages below. Their licences follow, each text once.",
        "",
    ]
    by_text, bare = {}, []
    for p in packages:
        label = f"{p['name']} {p['version']}"
        out.append(f"  {label}: {p['license'] or 'see its licence file'}")
        found = list(texts(p))
        if not found:
            bare.append((label, p))
        for text in found:
            by_text.setdefault(text, []).append(label)
    for text, labels in sorted(by_text.items(), key=lambda item: item[1]):
        out += ["", "-" * 72, "For: " + ", ".join(labels), "", text]
    if bare:
        out += ["", "-" * 72, "These came with no licence file. Their authors and licence:", ""]
        for label, p in bare:
            authors = ", ".join(p.get("authors") or []) or "the package's authors"
            out.append(f"  {label}: {p['license']}, by {authors}")
        out += ["", "The Apache-2.0 text is in the LICENSE-APACHE that comes with this program.", "", MIT]
    return "\n".join(out) + "\n"


def main():
    args = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    args.add_argument("--manifest", default="Cargo.toml")
    args.add_argument("--package", required=True)
    args.add_argument("--target", required=True, action="append")
    args.add_argument("--out", required=True)
    args = args.parse_args()
    packages = {}
    for target in args.target:
        meta = json.loads(subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked",
             "--manifest-path", args.manifest, "--filter-platform", target],
            check=True, capture_output=True, encoding="utf-8",
        ).stdout)
        packages.update({(p["name"], p["version"]): p for p in shipped(meta, args.package)})
    out = pathlib.Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(notices([packages[k] for k in sorted(packages)]).encode("utf-8"))
    print(f"notices: {len(packages)} packages into {out}")


if __name__ == "__main__":
    main()
