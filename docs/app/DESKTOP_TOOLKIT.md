# The desktop window toolkit

Measured 2026-12-23 (thread T7a, ADR-0050 point 4).

## Pick

**egui, drawn with wgpu, with `tray-icon` for the tray and menu bar icon. The
window runs as its own process.**

- Our code stays MIT or Apache-2.0, and our crates keep `unsafe_code = "forbid"`.
- It opened a window on a Windows machine with no graphics driver.
- It compiles about half as many crates as Slint.
- The tray process never loads the graphics stack. Closing the window ends its
  process, so all of its memory goes back to the computer.

## What was built

Four programs, each with a tray or menu bar icon, the same menu and the same
home screen (a sentence, a button and 50 made-up records). No engine inside.

- **Slint** 1.19, software renderer, its own tray icon, one process.
- **egui** 0.38 drawn with OpenGL (`glow`), and again with `wgpu` (Direct3D 12
  on Windows, Metal on macOS). Tray by `tray-icon`, window in a second process.
- **Page**: tray by `tray-icon`, a small server on `127.0.0.1`, and the browser
  the computer already has.

The code is not kept in the tree. It is in the commits of the pull request that
added this file, with the script that measured it.

## Download size

The Windows figure is an NSIS installer. The Mac figure is a compressed disk
image of one app. Megabytes are millions of bytes.

| | Windows x86_64 | Mac, Apple chip | Mac, Intel | Mac, both chips in one |
|---|---|---|---|---|
| Slint | 4.0 | 5.1 | 5.5 | 10.3 |
| egui, OpenGL | 1.9 | 2.5 | 2.9 | 4.8 |
| **egui, wgpu** | 2.9 | 3.4 | 3.9 | 6.7 |
| Page | 0.24 | 0.31 | 0.68 | 0.98 |

The engine adds to these. The `kibiina` command is 6.3 MB stripped and 2.2 MB
compressed (Linux x86_64 release build). So the chosen shape should be near 6 MB
a chip, well under the 15 MB target. Ship one image per chip, not a joined one.

## Memory and CPU

What the task list shows a person: private working set on Windows, footprint on
macOS. Two runs each, on GitHub's `windows-2022` and `macos-15-intel` machines.
"Closed" is 20 s after the window was closed.

| MB | Windows: idle | open | closed | Intel Mac: idle | open | closed |
|---|---|---|---|---|---|---|
| Slint | 1.4 | 3.7 | 2.6 | 5.8 | 13 | 12 |
| egui, OpenGL | 1.3 | no window | 1.4 | 5.1 | 28 | 5.1 |
| **egui, wgpu** | 1.4 | 17 | 1.4 | 5.2 | 26 | 5.2 |
| Page | 1.2 | see below | 1.2 | 5.0 | see below | 5.0 |

All are far under the 40 MB target. CPU time while idle was zero over a minute
(one run read 10 ms, which is one step of the Mac's clock).

Two figures the table hides, on Windows with the window open:

- Counting shared pages too, Slint used 18 MB and egui with wgpu about 52 MB
  across its two processes.
- egui with wgpu had 271 MB of memory set aside (not used) by the window
  process. The machine had no graphics driver, so Windows drew in software.
  A computer with a driver should set aside less. Not measured.

The window was drawn 0.2 to 0.3 s after it was asked for. The first time on the
Intel Mac, wgpu took 1.6 s.

The page costs the tray process nothing when opened, because the browser holds
it. One more tab cost about 19 MB in an open Chromium on Linux. A browser that
was not running costs hundreds.

## Oldest machines

| | Result |
|---|---|
| Mac builds | Built for macOS 11.0 and the program says so. Not run on 11 |
| Windows builds | C runtime built in. Rust needs Windows 10. Not run on 10 |
| No graphics driver, remote desktop, virtual machine | Slint and egui with wgpu drew a window. egui with OpenGL said it needs OpenGL 2.0 and opened nothing (G-575) |

## Licences and third party code

| | Crates compiled (Windows, Mac) | Licences |
|---|---|---|
| Page | 28, 53 | All on the `deny.toml` list |
| egui, wgpu | 147, 144 | All on the list except the two built-in fonts (OFL-1.1 and the Ubuntu font licence) |
| Slint | 234, 241 | GPL-3.0, or Slint's royalty-free licence which asks for a Slint notice in the app or on the download page. Neither is on the list |

## Why not the others

**Slint** is the lighter one with the window open, needs no graphics hardware
and has its own tray icon. We pass because its licence is not MIT or Apache, so
everyone who ships a fork must pick a Slint licence and meet its terms, and
because the code it generates needs `unsafe` allowed in our crate (G-577).

**The page in the browser** is by far the smallest. We pass because the screen
that shows the eight words would be open to browser extensions, and any program
or other user on the computer can reach a port on `127.0.0.1` (G-576).

**Slint would be the better pick** if egui turns out too poor for screen readers
or for reading in sunlight, and the licence terms are acceptable.

## What this means for the desktop shell (T7)

1. One program, two modes. With no flag it is the tray process, which owns the
   home and runs the engine. Asked to open, it starts itself again as the window.
2. The two speak the engine contract (`ENGINE_CONTRACT.md`) over the child's
   standard input and output. Nothing listens on a port.
3. Turn egui's built-in fonts off and load the system's, or argue for them in
   the dependency list.
4. Add `#![windows_subsystem = "windows"]` so no console opens.
5. Start and stop the window process cleanly: ask it to close, do not kill it.
6. An NSIS installer step needs `windows-2022` or a pinned NSIS: the
   `windows-2025` machines have none.

## Not measured

- Apple chip memory and CPU. GitHub had no Apple chip machine free (G-579).
- Windows 10, macOS 11, a 2 GB or 4 GB machine, or any real old computer (G-578).
- A computer with a real graphics driver on Windows.
- Screen readers, large system text and high DPI screens.
- Battery, the engine inside the program, and code signing.
