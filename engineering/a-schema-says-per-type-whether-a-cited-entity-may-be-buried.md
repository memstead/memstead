---
type: decision
created_date: 2026-12-09T00:21:19Z
last_modified: 2026-12-10T08:43:48Z
status: accepted
decided_on: 2026-12-09
deciders: operator; session memstead-9f
scope: system
tags: burial, delete, schema, checks
---

# A schema says per type whether a cited entity may be buried

## Decision
We chose to let the schema say, per entity type, whether an entity that others still cite may be buried: `burial.cited` with the values `refuse` (the default, and what a type without the key does), `allow`, and `check` with a named check kind. Under `check` the delete buries only when the entity carries a fresh confirming check of that kind on its current content by an identity that wrote none of it, the standing the self-check transition gate already derives ([[engine--schema-constraint-vocabulary]]). The citing entities are not rewritten: their edges resolve to the buried entity. One reading serves the delete, the deletion a proposal merge lands and the delete preview. The refusal keeps its code `HAS_INCOMING_REFS` and names the kind and the standing in `details.burial_check`.

## Context
The delete guard refuses any delete while an entity in a writable mem refers to the target ([[engine--delete-mutation]]). Since [[engineering--a-delete-on-a-mem-with-history-buries-a-mem-has-a-front-and-a-depth]] a delete on a mem with history destroys nothing, so the guard protected less than it cost: a cited entity could leave the front only after its citations were cut, which means rewriting the citing entities, the loss burial was built to avoid. A bound on a mem that refuses growth needs a way out for cited entities too.

## Consequences
- A schema that declares nothing behaves as before, on every route.
- A buried cited entity leaves a stub at its id for the edges that stay; the store tags it as buried, so it is no open reference for health, integrity or search, and a reload reads the same from storage.
- The delete response lists the entities that still cite what was buried (`cited_by`), and the vital-signs health axis counts how much of the front cites the buried layer (`citing_buried_entities`). Both are readings.
- The declaration rides the schema reply at both verbosity levels, as every legality flag does ([[engineering--every-declared-legality-flag-rides-the-lite-schema-skeleton-under-the-full-replys-key]]).
- The old id of an entity a proposal merge renames is no burial: nothing lets its citations stand, and the guard refuses as before.
- A fork or a renamed mem keeps an entity's writers: every note of a mem's own record is read under the mem's name as it stands. The first build read the notes by the name they were written under, so an entity's story began at the fork or the rename, every check there read `unconfirmable` until the next write, and after one write by a third identity the check of the entity's own creator read independent. Found by the fourth grade of the burial check, fixed for every reader of the independence reading at once.
- A deletion that a proposal merge lands is judged against the target's entity, not the fork's copy.

- A proposal merge records a check of kind `verification` under the merger's identity. A type that names `verification` as its burial check kind therefore reads a merged entity as checked; a schema that wants a judgement of its own for burial names a kind of its own.

## Relationships
- **MOTIVATED_BY**: [[engine:delete-mutation]]
- **REFERENCES**: [[every-declared-legality-flag-rides-the-lite-schema-skeleton-under-the-full-replys-key]]
- **REFERENCES**: [[engine:delete-mutation]]
- **REFERENCES**: [[a-delete-on-a-mem-with-history-buries-a-mem-has-a-front-and-a-depth]]
- **REFERENCES**: [[engine:schema-constraint-vocabulary]]

## Options

- Dropping the referrer guard on every mem with history: rejected. Every existing schema would change behaviour on upgrade, and a mistaken delete of a cited entity would pass in silence.
- An operator's approval per burial: rejected. An independent recorded check is a machine gate that carries the same protection.
- A new refusal code for the unsatisfied check: rejected. The delete is refused because the entity is cited; the check is a second way out of the same refusal, and one code keeps every caller's handling.
- Counting a check by the entity's own author: rejected. An author approving the burial of their own entry is no second look.
- Applying the declaration on a mem without history: rejected. A delete there is final, and a final delete of a cited entity would leave its citations dangling.

## Notes

2026-12-09 amendment, settled by the first independent grade of the build:

- The check that buries is the standing the self-check transition gate derives, held to the entity's own writers whatever else the entity is. The gate compares the checker of an entity that verifies a plan with the plan's executors, which answers whether the work was checked by another party. A burial asks about the entry itself, so whoever wrote any of it cannot be the one whose check buries it, and a write of it without an identity leaves nothing to compare.
- The confirming check is one recorded in a checking role (`checker` or `verifier`), and the newest record of the kind decides.
- A read that says something about a target in another mem reads that mem fresh. The entity read over MCP probes the mems its edges point into, and health probes every mem, before answering.


2026-12-09, second amendment, settled by the second grade: the checker is compared with the entity's own writers and with no one else. The first amendment kept the transition gate's comparison with a plan's executors beside it; that refused an identity that wrote none of the entry, which no surface said and which answers another question than a burial asks. Accepted: a check stays fresh while the entity's content hash is the one it was recorded against, so an edit reverted to identical bytes inside the second of the last write does not stale it.


2026-12-09, third amendment, settled by the third grade: the burial's reading takes the state, the role and the freshness rule from the self-check transition gate and makes the comparison its own. The checker is compared with every write of the entity up to the tip, and a record the gate carried across a gated transition is no check of the current content (`check_stale`). Before, a type that gates a status on the same check kind let the checker make the gated transition itself and bury the entity on the carried record.


2026-12-09, fourth amendment, settled by the fifth grade: for a burial a write of an entity is a write that changed the bytes of its file, read from the storage's own history (every commit of the mem's branch after which the file is another file), beside the writes the notes name. Five grades in a row had each found one more write the notes did not attribute to the entity (the last: a mem rename and a fork that rewrote a link in its body). The notes are a record a writer leaves; the history is what happened. Reading the second closes the class by construction: no later verb can rewrite an entity's file without being counted. A write the record cannot attribute counts as one without an identity. Open beside this decision: the transition gates and the checks axis still read the notes alone.
2026-12-09, fifth amendment, settled after the ninth grade: a check is a check of the entity when the write it names (`checked_write`, stamped by the engine on every row) is a write of that entity in the mem's own history, and the burial reads no other row. Grades six to nine had each found one more door through which a row came to stand under a mem's name after that name had passed to another mem (a rename, a mount under another name, a delete and a fork, a workspace ledger file moved into the store by name). Each door was closed where it stood, and the next grade found the next one. The cause was the key: a row was attributed by a name, and a name can change hands. With the write as the key the doors no longer matter to the burial. A row that names no write (every row an engine before 0.26.0 made) confirms no burial, which costs nothing, since the burial check is new. A check of an entity no engine write names (a file committed by hand) now names the last write of its file. A fork shares its source's history up to the fork, so a check of a write from before the fork is a check of the same bytes in both mems. Open beside this decision: the transition gates and the checks axis still attribute a row by the name it is filed under; two thirds of the rows of this project's own graph name no write, so the same rule there needs a path for old rows first.
2026-12-09, sixth amendment, settled by the tenth grade: placement is the condition to confirm and nothing else. The fifth amendment let the burial read only the rows it could place and take the newest of those, so a newer refusing record that could not be placed fell away and an older confirming one decided (a failed check whose write a branch reset took out of the history; a failed check recorded under an earlier mem name that a fetch dropped). The newest record under the entity's id decides again, among every row the workspace holds for the mem; a newest record that cannot be placed keeps its refusing standing or reads `unconfirmable`, and an entity with no placed record reads `never_checked`. A row filed by name can so stand in the way of a burial and never open one. The importer of a branch's check rows reads them under the mem's name as it stands, as the local reader does.
