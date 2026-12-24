# ADR-0051: The engine as a service

Status: proposed 2026-12-23. Carries out item 2 of
[ADR-0050](0050-our-own-app.md). The messages are in
[`ENGINE_CONTRACT.md`](../app/ENGINE_CONTRACT.md).

## Context

**What problem does this solve?** An app cannot run a command for each tap and
read its sentences. It needs one long running thing that holds a person's
records, syncs while they are not looking, says what is wrong in codes the app
can put into any language, and can be stopped half way through a slow job.

**What is the value at scale?** Every person who joins by the Android or desktop
app goes through it. Getting it wrong costs them data (a record lost when the
app closes), money (a background sync on a paid link) or their circle (a lock
that two programs both think they hold).

## Decision

1. **`kibiina-engine` owns what happens between requests.** `kibiina engine run`
   serves it over standard input and output. There is no socket and no port, so
   nothing else on the device or the network can talk to it.
2. **One engine a home.** It holds an operating system lock on `engine.lock`,
   which is let go when the process ends for any reason. A second engine
   answers `home.in_use`.
3. **Two workers.** The front one answers what is quick. The back one takes the
   long commands, one at a time (`engine.busy` otherwise), and syncs by itself
   in between. Each opens the home for itself and catches up before a command,
   as two commands on one home do (G-271). The database is the shared truth.
4. **Stopping.** `engine.cancel` is read by a third thread and takes effect
   between steps. When the input ends or `engine.shutdown` comes, long work
   stops and quick requests already read are still done, so a record written
   just before the app closes is kept.
5. **Background sync backs off:** from 20 seconds to 5 minutes in front, from
   60 seconds to 30 minutes behind, twice as long on a low battery, and not at
   all on a paid link when the person chose Wi-Fi only.
6. **The device key can be sealed.** `engine.unlock` gives a 256 bit key from
   the phone's or computer's own key store. The engine seals `device.key` in
   place with XChaCha20-Poly1305 (ADR-0006), which a quantum computer does not
   break at that size. From then on the file is useless without that key, also
   to the command line. If the key store loses the key, the eight words bring
   the circle back. The circle keys in `state.db` are sealed with the same key; what still is not sealed is G-500.
7. **Logic both sides need lives in `kibiina-node`** (people, reading records,
   the sealed key). The loop, the back off, the health codes and the pipe live in
   the engine. The command moves onto the engine in slices, so that each change
   stays small and its own tests keep passing. The first slice adds `engine run`
   and leaves the other commands as they are.
8. **The engine writes codes and values, never sentences**, and nothing but
   protocol lines on standard output. A record that the circle would not count
   is refused, not saved and quietly ignored (G-504).

## Consequences

The command and the app share one set of rules. The app can be killed at any
moment without a half written state, because every write is a database
transaction. Two workers mean two copies of the circle in memory (G-505). A
command named in the contract but not built answers `not_built`, and the app
must show that kindly.

## What would make us revisit

Memory on a 2 GB phone over the 40 MB aim, or a need for two long commands at
once.
