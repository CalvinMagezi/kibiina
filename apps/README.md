# apps/

The Kibiina app and the test pages (ADR-0050). The plan is in
`docs/app/PLAN.md`. Consumer apps (farm ledger, bookkeeping) live in their own
repositories.

| Folder | What |
|--------|------|
| `android/` | The Android app (Kotlin) |
| `desktop/` | The desktop app for Windows and macOS (Rust, its own cargo workspace) |
| `strings/` | Every word the app shows, `en.json` and `lg.json` |
| `design/` | Screen specs, colour and size tokens, icon sources |
| `hosting-probe/` | A static page that tests hosts and devices |

App builds run in `.github/workflows/app.yml`. None of its jobs is a required
check.
