# Desktop app

One small Rust app for Windows 10 and later and macOS 11 and later, linking
`crates/kibiina-engine`. Built by T7a, T7 and T10 (`docs/app/PLAN.md`).

This folder is its own cargo workspace: its `Cargo.toml` starts with
`[workspace]` and it keeps its own `Cargo.lock`, so its crates never build in
the checks of the command. Its crates are listed in `deps-allowed.txt`
(`docs/app/DEPENDENCIES.md`). Do not commit raster icons: keep vector sources in
`apps/design` and make `.ico` and `.icns` files at build time (G-489).

The window is egui drawn with wgpu, in its own process, with `tray-icon` for the
tray. The measurements and reasons are in `docs/app/DESKTOP_TOOLKIT.md`.

## Layout

| Path | What |
|------|------|
| `core/` | Everything that is not drawing: the tray's decisions, the engine over two pipes, the key store, start at sign in, the second start, the words. Tested without a screen, also against the real engine |
| `app/` | The one program, `kibiina-app`: the tray process and, with `--window`, the window |
| `app/src/window/screens/` | One file for each part of `apps/design/screens`. `app.rs` beside them holds the open screens and matches each answer to the screen that asked |
| `app/src/window/tests.rs` | The screens driven by their labels with no window, against the fake engine and, for a first week of use, the real one |
| `package.sh` | The disk images and the Windows folder, as CI builds them |

The decisions are in [ADR-0055](../../docs/adr/0055-the-desktop-shell.md).

## Working on it

```sh
cd apps/desktop
cargo test
cargo run -p kibiina-app          # KIBIINA_APP_DIR=/tmp/example keeps it apart
```

Linux builds for development only: it needs a display, a Vulkan or OpenGL
driver and the DejaVu fonts, and with no tray it opens the window alone. It has
no file windows there: set `KIBIINA_APP_PICK` to the path to answer with.
The App: desktop tests job runs format, clippy and tests. Nothing here is a
required check.
