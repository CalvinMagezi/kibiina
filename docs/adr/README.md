# Architecture decision records

One short file per decision that someone will later ask "why". Number in order,
never renumber, never delete. A decision that changes gets a new record that
says it supersedes the old one.

| ADR | Title | Status |
|-----|-------|--------|
| 0001 | The name is Kibiina | accepted, checks pending |
| 0002 | Single-writer logs and no consensus | accepted |
| 0003 | Adopt before build: the spike | proposed, to be decided in M0 |
| 0004 | Opaque payloads | accepted |
| 0005 | Pull-first transport through blind stores | accepted |
| 0006 | Crypto crates | to be written in M0 |
| 0007 | Internal first | accepted |
| 0008 | The log is the truth, the database is a view | accepted, subject to spike numbers |
| 0009 | Rust core, a second reader later, no Go | accepted |
| 0010 | Any device we own can be a blind store | accepted |

Format: Context, Decision, Consequences, and what would make us revisit.
