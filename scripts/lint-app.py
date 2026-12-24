#!/usr/bin/env python3
"""App rules of ADR-0050, checked by machine.

1. Every third party crate in a lock file has a place in an allow-list, under a
   heading that says why it is there.
2. App builds never hold up the `kibiina` command: the required check does not
   build the apps and has no macOS runner, and the root workspace leaves the
   desktop app out.
3. The apps open no network connection of their own. Everything that leaves a
   device goes through the engine, where `scripts/privacy-test.py` watches it.
   The one web view is the box a circle app runs in (ADR-0058), which may only
   reach the engine's server on the same phone.
4. The desktop app's lock file still knows what our own crates depend on. It
   has its own lock, and only the optional app build would notice (G-548).

Run with: python3 -I scripts/lint-app.py             the command's own rules
          python3 -I scripts/lint-app.py --desktop   the desktop app's crates
"""
import re
import sys
from pathlib import Path

NAME = re.compile(r'^name = "([^"]+)"', re.M)
ROOT_LIST = "release/deps-allowed.txt"
DESKTOP_LIST = "apps/desktop/deps-allowed.txt"
APPS = re.compile(r"apps/(desktop|android)")

# Ways to reach a network, for each app's own code.
NETWORK = (
    ("apps/android/app/src/main", "*.kt",
     re.compile(r"\bjava\.net\.(?!URI\b)|HttpURLConnection|SocketChannel|\bWebView\b|android\.webkit"
                r"|DownloadManager|okhttp|\bCronet")),
    ("apps/desktop/app/src", "*.rs",
     re.compile(r"std::net\b|\bTcpStream\b|\bTcpListener\b|\bUdpSocket\b|\breqwest\b|\bureq\b|\bhyper\b")),
    ("apps/desktop/core/src", "*.rs",
     re.compile(r"std::net\b|\bTcpStream\b|\bTcpListener\b|\bUdpSocket\b|\breqwest\b|\bureq\b|\bhyper\b")),
)


# The box for circle apps, and what must stay in it: without these lines the
# page could load any address.
BOX = "apps/android/app/src/main/kotlin/org/kibiina/app/box/AppViewActivity.kt"
BOX_KEEPS = (
    "if (mayLoad(origin, request.url.toString())) null else refused()",
    "!samePage(origin, request.url.toString())",
)
BOX_NEVER = re.compile(r"\bjava\.net\.(?!URI\b)|HttpURLConnection|SocketChannel|DownloadManager|okhttp"
                       r"|\bCronet|addJavascriptInterface")


def allowed(path):
    """Names in a list, and what is wrong with the list."""
    names, problems, heading = set(), [], False
    for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        line = line.strip()
        if line.startswith("## "):
            heading = True
        elif line and not line.startswith("#"):
            if not heading:
                problems.append(f"{path.name}:{n}: {line} has no '## why' heading above it")
            names.add(line)
    return names, problems


def locked(path):
    """Third party crates in a lock file. Ours are not listed anywhere."""
    names = NAME.findall(path.read_text(encoding="utf-8"))
    return sorted({n for n in names if not n.startswith("kibiina")})


def check_crates(root, lock, lists):
    problems, names = [], set()
    for rel in lists:
        path = root / rel
        if path.exists():
            found, bad = allowed(path)
            names |= found
            problems += bad
    for name in locked(root / lock):
        if name not in names:
            problems.append(f"{lock}: {name} is not in {lists[-1]}. Add it there, with why")
    return problems


def own_needs(manifest):
    """Our own crates that a crate cannot be built without."""
    text = manifest.read_text(encoding="utf-8")
    sections = re.findall(r"^\[dependencies\]\n(.*?)(?=^\[|\Z)", text, re.M | re.S)
    lines = "".join(sections).splitlines()
    return [
        line.split("=")[0].split(".")[0].strip()
        for line in lines
        if line.startswith("kibiina-") and "optional = true" not in line
    ]


def check_desktop_lock(root):
    lock = root / "apps/desktop/Cargo.lock"
    if not lock.exists():
        return []
    problems = []
    for block in lock.read_text(encoding="utf-8").split("[[package]]")[1:]:
        found = NAME.search(block)
        manifest = root / "crates" / (found[1] if found else "") / "Cargo.toml"
        if not manifest.is_file():
            continue
        has = set(re.findall(r'^ "([^" ]+)', block, re.M))
        for need in own_needs(manifest):
            if need not in has:
                problems.append(
                    f"apps/desktop/Cargo.lock: {found[1]} now needs {need}. "
                    "Run `cargo metadata` in apps/desktop and commit the lock file"
                )
    return problems


def code_lines(path):
    """The lines of a workflow or script that are not comments."""
    for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.lstrip().startswith("#"):
            yield n, line


def check_network(root):
    problems = []
    for folder, files, pattern in NETWORK:
        for path in sorted((root / folder).rglob(files)):
            where = path.relative_to(root)
            text = path.read_text(encoding="utf-8")
            if where.as_posix() == BOX:
                problems += check_box(text)
                continue
            for n, line in enumerate(text.splitlines(), 1):
                if not line.lstrip().startswith(("//", "*")) and pattern.search(line):
                    problems.append(f"{where}:{n}: the apps use no network, the engine does")
    return problems


def check_box(text):
    """The box may hold a web view, and nothing else that reaches a network."""
    problems = [f"{BOX}: it must keep `{line}`" for line in BOX_KEEPS if line not in text]
    for n, line in enumerate(text.splitlines(), 1):
        if not line.lstrip().startswith(("//", "*")) and BOX_NEVER.search(line):
            problems.append(f"{BOX}:{n}: the box only shows the engine's page")
    return problems


def check(root):
    problems = check_crates(root, "Cargo.lock", [ROOT_LIST]) + check_network(root)
    problems += check_desktop_lock(root)
    manifest = (root / "Cargo.toml").read_text(encoding="utf-8")
    members = re.search(r"^members\s*=\s*\[(.*?)\]", manifest, re.M | re.S)
    if members and "apps" in members.group(1):
        problems.append("Cargo.toml: apps must not be members of the root workspace")
    for rel in (".github/workflows/check.yml", "scripts/check.sh"):
        path = root / rel
        if not path.exists():
            continue
        for n, line in code_lines(path):
            if APPS.search(line):
                problems.append(f"{rel}:{n}: the required check must not build the apps")
            if rel.endswith(".yml") and "macos" in line.lower():
                problems.append(f"{rel}:{n}: no macOS runner in the required check")
    return problems


def check_desktop(root):
    if not (root / "apps/desktop/Cargo.lock").exists():
        return []
    return check_crates(root, "apps/desktop/Cargo.lock", [ROOT_LIST, DESKTOP_LIST])


def main(argv):
    root = Path(__file__).resolve().parent.parent
    desktop = "--desktop" in argv
    problems = check_desktop(root) if desktop else check(root)
    if problems:
        print("\n".join(problems))
        print(f"\n{len(problems)} problem(s). See docs/app/DEPENDENCIES.md.")
        return 1
    print("app lint: clean")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
