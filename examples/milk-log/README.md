# Milk log: a sample circle app

One script that runs inside the Kibiina app and keeps its records in the circle.
It is a sealed app (ADR-0068): it has no page and no way to reach the network,
so a person can run it without trusting its publisher with their records. It is
a test piece and a starting point, not a product.

A sealed app says what to show and Kibiina draws it:

| Call | What it does |
|------|--------------|
| `kibiina.show(blocks)` | Draw the screen. Blocks: `{type:"title", text}`, `{type:"text", text, big}`, `{type:"form", id, submit, fields}`, `{type:"button", id, text}`, `{type:"list", items:[{text, note}]}`. A field is `{id, label, kind: "text" \| "number" \| "date" \| "choice", max, required, choices, value}` |
| `kibiina.on(id, fn)` | A form was saved or a button pressed. `fn` gets the form's values as strings |
| `kibiina.clear(form, field)` | Empty a field, or all of them |
| `kibiina.say(text)` | A short line the screen reader reads out |
| `kibiina.me()` | `{app, device_name, role}` |
| `kibiina.list({kind, limit, before})` | `{records: [{id, kind, text, data, author_name, ms, mine}], next, total}`, newest first |
| `kibiina.add({kind, text, data})` | `{id}`. `kind` is a short word, `text` is what a person reads, `data` is your own string |

Draw again as often as you like: a form that did not change keeps what a person
has typed. Split the code with `importScripts("lib.js")`, or load your own data
files with `fetch`; nothing outside the app can be reached.

**Write for an old phone.** The script runs in the phone's own web view, which on
a cheap phone that was never updated may be years old (Chrome 58 on a plain
Android 8). Do not use newer syntax such as `?.`, arrow functions are fine from
Chrome 45, and try the app on such a phone before handing it out.

```sh
kibiina app key new publisher.key
kibiina app pack examples/milk-log --app milk-log --version 1 --key publisher.key --entry app.js --out milk-log-1.kibapp
```

Then open the file with Kibiina, or `kibiina app put milk-log-1.kibapp`.
