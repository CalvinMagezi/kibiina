# Milk log: a sample circle app

A folder of web files that runs inside the Kibiina app and keeps its records in
the circle (ADR-0058). It is a test piece and a starting point, not a product.

What `window.kibiina` gives a page:

| Call | Answer |
|------|--------|
| `kibiina.me()` | `{app, device_name, role}` |
| `kibiina.list({kind, limit, before})` | `{records: [{id, kind, text, data, author_name, ms, mine}], next, total}`, newest first |
| `kibiina.add({kind, text, data})` | `{id}`. `kind` is a short word, `text` is what a person reads, `data` is your own string |

Put `<script src="kibiina-start.js" data-confirms-start></script>` first, and
call `kibiinaStarted()` when the first screen works, so a broken update is put
aside by itself (ADR-0048). There is no network and no inline script. Records
from other devices are other people's words: set them with `textContent`.

**Write for an old phone.** The page runs in the phone's own web view, which on
a cheap phone that was never updated may be years old (Chrome 58 on a plain
Android 8). Do not use newer syntax such as `?.` or newer calls such as
`replaceChildren`, and try the app on such a phone before handing it out.

```sh
kibiina app key new publisher.key
kibiina app pack examples/milk-log --app milk-log --version 1 --key publisher.key --out milk-log-1.kibapp
```

Then open the file with Kibiina, or `kibiina app put milk-log-1.kibapp`.
