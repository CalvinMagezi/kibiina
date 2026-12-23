# Desktop app

One small Rust app for Windows 10 and later and macOS 11 and later, linking
`crates/kibiina-engine`. Built by T7a, T7 and T10 (`docs/app/PLAN.md`).

This folder is its own cargo workspace: its `Cargo.toml` starts with
`[workspace]` and it keeps its own `Cargo.lock`, so its crates never build in
the checks of the command. Its crates are listed in `deps-allowed.txt`
(`docs/app/DEPENDENCIES.md`). Do not commit raster icons: keep vector sources in
`apps/design` and make `.ico` and `.icns` files at build time (G-489).
