# The app's words

Every word the Android and desktop apps show lives here, once, so no screen has
its own copy. The screen specs in [`../design`](../design/README.md) name the
keys.

- `en.json` and `lg.json`: flat key to text. Keys are `screen.<screen>.<item>`, `error.<code>`, `attention.<code>`, `step.<code>`, and for lists inside results `skip.<why>`, `check.<code>` and `fix.<code>`, matching the engine's codes.
- `{name}` marks something filled in at run time. Both languages use the same names.
- `computer.en.json` and `computer.lg.json`: the desktop app loads these over the others, for the lines that would say "phone" about a computer. A new line that says "this phone" needs one here too.
- Keys starting with `_` describe the file and are not shown.
- There are no plural forms. Write "Records waiting: {count}" or a sentence that reads well for any number, rather than "1 records". Where a sentence above still reads badly for one, change the sentence.
- Error strings use the engine's own parameter names (`{needed_bytes}`, `{bytes}`, `{position}`). The app formats values ending in `bytes` as sizes.
- Plain words. Never the engine's own words (the check lists them).

**Luganda is a draft. A native speaker has to read every line before anyone
relies on it** ([G-539](../../docs/gaps/G-539.md)).

To check the files against the specs, and the colours and their contrast:

```sh
python3 -I apps/strings/check.py          # --list prints every key the specs name
```
