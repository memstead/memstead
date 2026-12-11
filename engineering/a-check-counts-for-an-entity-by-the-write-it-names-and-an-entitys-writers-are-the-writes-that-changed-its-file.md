---
type: decision
created_date: 2026-12-10T16:23:15Z
last_modified: 2026-12-10T16:54:12Z
status: accepted
decided_on: 2026-12-10
deciders: operator (bundle authorization 2026-12-10), implementing session
scope: subsystem
tags: checks, independence, gates, history, migration
---

# A check counts for an entity by the write it names, and an entity's writers are the writes that changed its file

## Decision
We chose one placement rule for every reader and one source for writers.

1. Placement. A row counts for an entity only when the write it names (`checked_write`) is a write of that entity in the mem's own history: a write whose note names the entity or, where the storage keeps a history, one that changed its file, at its present id or an earlier one. A row that names another write reads `unconfirmable` where it would have confirmed and keeps a refusing standing of its own. A history that cannot be read gives `unconfirmable`. Both transition gates on every writing verb, the health `constraints` and `checks` axes, the gates brief, a `due` axis dated by a check kind and the sealed check file of an archive read this one rule.
2. Rows that name no write (made before 0.26.0) keep the reading their content hash gives them, at every reader but the burial, which stays stricter.
3. Writers. Every commit that changed an entity's file is a write of it under that commit's identity, beside the notes story. For a criterion the same writes of the plan, its criteria and its members enter the executor set, and a write of the criterion's own file that names it nowhere and carries no identity gives `unconfirmable`. A recorded check names the newest write that changed the entity's file.
4. A mem without a storage history (folder, in-memory) has the writes its own ledger records, and a row is placed by those: a folder started again under a name another folder mem gave up takes over none of that mem's rows. Its writers are read from the ledger, as before. A ledger write is named by its time and its line position, and it is found by the time alone where the position moved: the ledger lives in the user's repository and a merge interleaves its lines.
5. Rows on a checks ref no branch answers to are placed only by `memstead checks --migrate`: a row goes to the one mounted branch whose history holds its named write. Rows that name no write, that none or several branches hold, or that a deleted mem left are not placed; the ref keeps its rows. The health checks axis names such a ref and the command while it holds a row that can be placed.

## Context
A check row was read by the name it was kept under and by its content hash. On a mem whose storage keeps a history that let a row confirm an entity it was never made for: a mem started again under a name another one gave up, rows moved from a workspace's older ledger file into the store, rows brought in by a fetch, a fork under a name a folder mem had held. The burial reading already asked whether the write a row names is a write of the entity; the gates, the health axes, the gates brief, the due axis and the sealed archive did not. Writers were read from the notes writes leave, and two writes name no entity in a note: a mem rename rewrites the links into the renamed mem, a fork rewrites the links an entity holds into its own mem. Whoever renamed or forked could then confirm the rewritten entities as an independent checker. A mem renamed under an engine before 0.30.0 left its rows on a checks ref no branch answers to, which no reading saw.

## Consequences
An entity whose only anonymous write is an old one now reads `unconfirmable` where the notes story alone had promoted it: on this project's own workspace two entities of one mem changed from `confirmed_independent`, both created under no identity by a commit the notes story did not count, and both stay so. After a mem rename or a fork made under no identity the rewritten entities read `unconfirmable` for good: a later write under an identity does not lift it, so a rename and a fork want `--identity`. An anonymous update whose note names a criterion still leaves an outsider's check of it `confirmed_independent`, as before; only the unnamed write of its own file counts against it. The health checks axis still reads the rows of all mems for its counts while the gates read one mem's rows; both place by the same rule. A reading costs one history walk per mem (about 40 ms on a branch of 3000 commits). A foreign row that names no write and whose hash fits is still read as the entity's own: the stated price of keeping old rows. Two states the rule guards cannot be built with the released verbs (a plain re-init reattaches the kept storage; a fork onto branch residue is refused) and are covered by the force-overwrite and folder-name forms.

## Relationships
- **DERIVED_FROM**: [[a-mems-check-rows-are-kept-under-its-branchs-name-and-its-writers-are-read-from-its-history]]

## Options

Reading placement from the name alone, with a marker written when a name changes hands: rejected, the marker would have to be written by every verb that can hand a name on, and a fetch or a hand-copied ledger writes none. Refusing the import of foreign rows at fetch and at the ledger move: rejected, it closes two doors and leaves the reading itself unguarded. Treating a foreign row that names no write as `unconfirmable` too: rejected, every row made before 0.26.0 on a mem that never changed hands would lose its standing. Placing orphaned rows on open: rejected, a row changes hands only when asked, and a read must write nothing. Placing an orphaned row by the name of its ref: rejected, that is the name-based reading this decision removes. One history walk per entity: rejected for cost, the engine reads the branch's whole file history in one pass, once per reading.
