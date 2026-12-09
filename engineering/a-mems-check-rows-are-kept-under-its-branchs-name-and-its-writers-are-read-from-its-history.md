---
type: decision
created_date: 2026-12-09T02:59:54Z
last_modified: 2026-12-09T03:14:44Z
status: accepted
decided_on: 2026-12-09
deciders: session memstead-9f
scope: system
tags: checks, independence, mem rename, fork
---

# A mem's check rows are kept under its branch's name and its writers are read from its history

## Decision
We chose to read both from the mem's storage instead of from a name. A git-branch mem's check rows are kept on a ref named after its branch: every mount of the branch reads and writes one set of rows, the ref moves in the transaction that renames the branch, the rows a deleted mem leaves stay its record (listed under its name while no mem carries it), are marked as a deleted mem's by the delete (`refs/memstead/checks-vanished/<name>`) so that no mount under the name reads them as its own, and are set aside under `refs/memstead/checks-retired/` when a rename or a fork takes the name, and each row is read under the name the mem has in the workspace that reads it. The notes of a mem's own record are read under the mem's name as it stands, so a fork or a rename does not cut an entity's writer history. And a backend that keeps history answers which writes changed a file (`MemBackend::path_history`); the burial check counts every one of them beside the writes the notes name.

## Context
Seven independent grades of one acceptance criterion of the burial policy ([[engineering--a-schema-says-per-type-whether-a-cited-entity-may-be-buried]]) each found one more way a check read as an independent, current check of an entity when it was not. Five of the seven had one of two causes that were older than the burial policy and are shared by every reader of the independence reading. First: who wrote an entity was read from the notes writes leave, keyed by the entity's id as written, and a fork, a mem rename and a link rewrite either changed the id's mem prefix or left no note naming the entity. Second: a git-branch mem's check rows lived on a ref named after the name a workspace mounts the mem under, and a rename, a second mount under another name and a delete each let the name and the rows come apart.

## Consequences
- Rows an earlier engine kept under a mount's name, where that name differs from the branch's, stay that mem's rows: they are read beside the branch-named ref and united into it when the mem is pushed or renamed. The first build of this decision did not read them, which would have hidden the check rows of every mem mounted under another name than its branch; the project's own graph workspace mounts three mems that way, and reading it back is what showed the gap. In a workspace that mounts every mem under its branch's name no ref moves.
- Rows a mem deleted by an earlier engine left under its name carry no marker, so a branch mounted under exactly that name by a later engine reads them as rows kept under a mount's name. An engine with this change marks every delete it makes.
- Rows a workspace keeps in its own ledger file (a folder mem's, and those recorded through a mount that may not write into its store) stay keyed by the name they were recorded under.
- Open: the transition gates and the checks axis read an entity's writers from the notes alone, so a mem rename or a fork that rewrote a link in an entity's body is not counted there. The burial check closes this for itself by reading the storage's history; the same reading for the other two is the next step and is in the backlog.

## Relationships
- **MOTIVATED_BY**: [[a-schema-says-per-type-whether-a-cited-entity-may-be-buried]]
- **REFERENCES**: [[a-schema-says-per-type-whether-a-cited-entity-may-be-buried]]

## Options

- Fixing each form where a grade found it: done five times, and each grade found the next form. A name is a second source of truth beside the storage, and every verb that touches the name is one more place where the two can part.
- Refusing a rename onto a name that holds check rows: built after the sixth grade and replaced after the seventh. With rows keyed by the branch, rows without a branch are a vanished mem's and are set aside, which needs no refusal and leaves no dead end.
- Removing a mem's rows when the mem is deleted: built and taken back the same hour. The check ledger is the verification record that outlives a mem, and an existing test holds the engine to listing a deleted mem's rows.
- Binding a check row to the history position it saw: rejected as the fix for the rows. It tells a row of another history apart, and it does not find a later row that sits under another name.
- Reading writers from the storage's history for every reader of the independence reading: not done in this step. The burial check does; the transition gates and the checks axis still read the notes alone.
