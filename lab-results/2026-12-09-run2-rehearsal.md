# Lab run 2, rehearsal over USB: Apple chip Mac and Galaxy A32, 2026-12-09

Not a pass of `docs/LAB-RUN-2.md`: the phone was driven by script over a cable
(`adb reverse`), and no tunnel was opened. The maintainer ruled out a third
party tunnel. Build: 9ceabb4 plus the `sw.js` fix of G-286. Chrome 158.

| Step | Result |
|------|--------|
| Link to start screen, token wiped from the address | pass, 0.7 s |
| Copy button, share button present | pass (share sheet not opened) |
| Join by code to records showing | pass, 0.35 s |
| Record from the phone reaches the laptop | pass |
| Host stopped: write, plain message on sync | pass |
| Host stopped: reload opens with all records | FAIL first (G-286), pass with the fix |
| Host back: both hold the same records | pass |
| File road: open, then open again | pass, "1 new" then "0 new" (file put into the page by script, not picked by hand) |
| Host's stored files hold no readable words | pass |
| Persistent storage granted | no, tab not installed |

Not run: install to the home screen, airplane mode, the chat app, the file
picker, any road without a cable.

Mac Chromium: 45 of 45 with the browser, photo, link and store tests, and 3 of 3
for `wasm-boundary-test.sh`.
