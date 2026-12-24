#!/usr/bin/env python3
"""lint-app.py catches what it claims to. Run with: python3 -I scripts/lint-app-test.py"""
import importlib.util
import tempfile
from pathlib import Path

spec = importlib.util.spec_from_file_location("lint_app", Path(__file__).with_name("lint-app.py"))
lint = importlib.util.module_from_spec(spec)
spec.loader.exec_module(lint)

LOCK = '[[package]]\nname = "kibiina-core"\n[[package]]\nname = "sha2"\n'


def tree(files):
    root = Path(tempfile.mkdtemp())
    base = {
        "Cargo.toml": '[workspace]\nmembers = ["crates/*"]\n',
        "Cargo.lock": LOCK,
        "release/deps-allowed.txt": "## hashing\nsha2\n",
        ".github/workflows/check.yml": "# macos is mentioned in a comment only\nruns-on: ubuntu-latest\n",
        "scripts/check.sh": "node --check apps/hosting-probe/probe.js\n",
    }
    base.update(files)
    for rel, text in base.items():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    return root


def says(files, words, desktop=False):
    found = (lint.check_desktop if desktop else lint.check)(tree(files))
    assert any(words in p for p in found), f"want {words!r}, got {found}"


assert lint.check(tree({})) == []
says({"release/deps-allowed.txt": "## hashing\n"}, "sha2 is not in")
says({"release/deps-allowed.txt": "sha2\n"}, "no '## why' heading")
says({"Cargo.toml": '[workspace]\nmembers = ["crates/*", "apps/desktop"]\n'}, "must not be members")
says({".github/workflows/check.yml": "    runs-on: macos-15\n"}, "no macOS runner")
says({".github/workflows/check.yml": "    - { os: macos-latest }\n"}, "no macOS runner")
says({"scripts/check.sh": "cargo build --manifest-path apps/desktop/Cargo.toml\n"}, "must not build the apps")

desktop = {"apps/desktop/Cargo.lock": LOCK + '[[package]]\nname = "gui"\n'}
says(desktop, "gui is not in", desktop=True)
desktop["apps/desktop/deps-allowed.txt"] = "## window\ngui\n"
assert lint.check_desktop(tree(desktop)) == []
assert lint.check_desktop(tree({})) == []
# The desktop lock falls behind when one of our crates gains another of ours.
stale = {
    "crates/kibiina-engine/Cargo.toml": '[dependencies]\nkibiina-qr = { path = "../kibiina-qr" }\n'
    'kibiina-net = { path = "../kibiina-net", optional = true }\n\n[dev-dependencies]\nkibiina-sim.path = "x"\n',
    "apps/desktop/Cargo.lock": '[[package]]\nname = "kibiina-engine"\ndependencies = [\n "sha2",\n]\n',
    "apps/desktop/deps-allowed.txt": "## hashing\nsha2\n",
}
says(stale, "kibiina-engine now needs kibiina-qr")
stale["apps/desktop/Cargo.lock"] = stale["apps/desktop/Cargo.lock"].replace(' "sha2",', ' "kibiina-qr",')
assert lint.check(tree(stale)) == []

kotlin = "apps/android/app/src/main/kotlin/A.kt"
says({kotlin: "import java.net.Socket\n"}, "use no network")
says({kotlin: "val view = WebView(context)\n"}, "use no network")
says({"apps/desktop/core/src/a.rs": "use std::net::TcpStream;\n"}, "use no network")
says({"apps/desktop/app/src/a.rs": "let s = UdpSocket::bind(addr);\n"}, "use no network")
assert lint.check(tree({kotlin: "// java.net.Socket in a comment\nimport java.net.URI\n"})) == []
box = lint.BOX
kept = "".join(f"{line}\n" for line in lint.BOX_KEEPS)
assert lint.check(tree({box: "import android.webkit.WebView\n" + kept})) == []
says({box: "import android.webkit.WebView\n"}, "it must keep")
says({box: kept + "import java.net.Socket\n"}, "only shows the engine's page")
says({box: kept + 'view.addJavascriptInterface(x, "y")\n'}, "only shows the engine's page")
print("lint-app test: ok")
