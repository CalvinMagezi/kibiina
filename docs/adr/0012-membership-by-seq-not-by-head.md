# ADR-0012: Membership is judged by seq, in causal order, and never refuses at the door

Status: accepted 2026-12-02. Changes how spec 02 reads "validity of an entry".

## Context

Spec 02 said an entry is valid if the member table "computed from the control
log up to H" (the `control_head` the author names) allows it, with a pin for
removed members. Building M2 showed three problems.

1. **Role downgrades could be backdated.** Only removal had a pin. A device demoted from writer to reader could keep writing "as a writer" by naming an old head forever.
2. **Refusing early forks the circle.** Whether a removal is valid can depend on a control entry that has not arrived yet. With two admins removing each other (S19), a replica that refused entries at the door ended with a different surviving admin depending on arrival order. Both replicas held the same entries in the end, and still disagreed.
3. **Clock order locks out a slow admin.** Judging control entries in clock order puts an admin with a slow clock before the entry that made them an admin. They could never act.

## Decision

1. **Everything is judged by the author and the seq, not by the head the author claims.** A device is a member once a valid `member.add` (or the genesis) names it. Its role at seq `s` is the newest role span whose floor is below `s`. A removed device's entries above its pin never count. `role.change` therefore carries a `pin` like removal does: the new role applies to entries above it. `member.pin` raises the newest pin, of a removal or a role change. A pin only goes up. Because the author cannot choose its seq, it cannot backdate.
2. **A verdict, never a refusal.** Check 6 does not stop an entry being stored. Every entry that passes the other checks is kept, and the circle reports it as valid, pending or invalid. Invalid entries stay as evidence and never appear in the history or the state hash. All replicas holding the same entries give the same verdicts in any arrival order, which the tests check with shuffled delivery.
3. **Control entries are judged in causal order.** An entry is judged after the control head it names. Among entries ready at once, replay order decides. A slow clock can no longer put an admin before their own add. A head that is not a control entry makes the entry invalid.
4. **The rest of spec 02 stands:** the recovery member, at most three admins besides it (the owner counts as one), the no-last-admin rule, removal being permanent (a new device key is the way back), contributor kinds, and epoch rotation going up by one.

## Consequences

- A removed or hostile member can still make replicas store its junk, up to what its old keys let it write. Storage is the price of agreement. A per-author cap is needed before a real deployment (G-022).
- `docs/THREAT_MODEL.md`: backdating a head and backdating a role are both closed by the seq rule.
- The `control_head` stays in the header and still does work: it orders judgement and lets a replica hold an entry as pending until the head arrives.
- Vectors V021 to V023 pin the control payload encodings, the circle id and one membership story.

## Revisit

If the stored-junk cost bites, add the per-author cap first. If three admins is
too few in practice, the limit is one constant and a new ADR.
