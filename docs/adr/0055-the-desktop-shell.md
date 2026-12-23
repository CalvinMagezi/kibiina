# ADR-0055: The desktop shell

Status: proposed 2026-12-23. Carries out item 3 of
[ADR-0050](0050-our-own-app.md) with the toolkit picked in
[`DESKTOP_TOOLKIT.md`](../app/DESKTOP_TOOLKIT.md).

## Context

**What problem does this solve?** A person with a Mac or a Windows computer,
often an old one, should be able to keep a circle without a terminal, and the
computer should keep their records moving while they do other things. An office
computer that stays on is also the cheapest keeper many families will have.

**What is the value at scale?** The idle app is what runs all day on every
desktop that joins. It must cost next to nothing in memory, battery and data,
and it must never turn a lost key or a crash into lost records.

## Decision

1. **One program, two processes.** With no flag it is the tray process: it takes
   a per user lock, holds the engine and shows the icon. It never loads the
   graphics stack. The window is the same program started with `--window`, and
   closing it ends it.
2. **The window speaks the engine contract** over its standard input and output.
   The tray passes its requests to the engine and keeps ids apart: the tray's
   start at 2^40, each window's run of ids is its own. A window may not send
   `engine.unlock` or `engine.shutdown`. Words to the tray itself are lines of
   the form `{"host":"..."}`.
3. **The engine runs in the tray process** over two pipes, exactly as
   `kibiina engine run` speaks. If it ends, it is started again, three times at
   most. A panic anywhere in the process starts the app again, three times at
   most.
4. **The device key** lives in the macOS keychain or the Windows Credential
   Manager (not roaming). A new key is made only for a home that is not sealed,
   and read back before use. A sealed home whose key cannot be had is said
   plainly and left alone.
5. **A second start** knocks on the first over a local socket (a named pipe on
   Windows) and ends. No network port is used.
6. **Start at sign in** is turned on once, when there is first a circle, and the
   person can turn it off. It is a LaunchAgent on macOS and the per user `Run`
   key on Windows. It is not set from a disk image or a translocated copy.
7. **Sleep and wake** are noticed by the clock jumping, and the engine is told
   the network changed, which makes it try at once.
8. **The app's own home** is apart from the command's `~/.kibiina`. Moving from
   the command line means joining as a new device.
9. **Third party code** (`apps/desktop/deps-allowed.txt`): egui and wgpu,
   `tray-icon`, `winit`, the platform key stores through `keyring-core`,
   `windows-registry`, `interprocess` (the Windows pipe) and `chrono` (local
   time). Our crates keep `unsafe_code = "forbid"`. No font travels with the
   app: it reads the computer's own.

## Consequences

- Linux builds for development and tests only. There the key store is absent and
  the home is not sealed.
- What the person decides stays in the core library, tested without a screen
  against the real engine. The drawing is thin.
- Not proven on real Macs or Windows computers (G-585).
