# Icon drafts

The mark is the one in `brand/`: five seats around the shared record, with the
same shape and colours. These are drafts.

| File | Use |
|------|-----|
| `app-icon.svg` | Windows, macOS and store listings |
| `android-foreground.svg`, `android-background.svg` | Android adaptive icon |
| `android-monochrome.svg` | Android themed icon |
| `notification.svg` | Android status bar (white on clear) |
| `tray.svg` | Desktop tray and macOS menu bar (a template image) |
| `tray-attention.svg`, `tray-paused.svg` | Tray states, told apart by shape |

The notification, themed and tray icons are one colour, because the system
paints them. Windows does not paint tray icons, so its build makes them white or
black to suit the taskbar.

Build steps turn these into PNG, ICO, ICNS and Android vectors. Nothing binary
is committed.
