# Gaps log

Everything surprising we find while building and testing goes here, the same
session it is found, before it is fixed. A gap found and fixed silently is
knowledge lost.

Each gap is one file in [`gaps/`](gaps/), so two branches that log a gap at the
same time do not conflict. To read them as one table:

```sh
python3 -I scripts/gaps.py                    # every gap
python3 -I scripts/gaps.py --open             # open, narrowed and partly fixed
python3 -I scripts/gaps.py --severity high    # one severity
```

## How to write one

Make a new file `docs/gaps/G-NNN.md` with the next free number. Never renumber.
Close a gap by changing its status, not by deleting the file. Do not add rows to
this page: CI refuses them.

```
# G-NNN

- Severity: medium
- Status: open
- Where decided: ADR, spec, commit or "reading"

What was expected, what happened instead, and why it matters.
```

Severity: **blocker** (cannot ship the milestone), **high** (data loss, leak or
wrong result is possible), **medium** (works but costs users real trouble),
**low** (rough edge).

Status starts with one of: open, decided (a choice is made and recorded),
narrowed, partly fixed, fixed, accepted (we know and live with it, with a
reason), closed, duplicate. Say more after it if it helps.
