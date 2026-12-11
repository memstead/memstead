---
type: decision
created_date: 2026-12-10T09:17:27Z
last_modified: 2026-12-10T09:44:31Z
status: accepted
decided_on: 2026-12-10
deciders: operator (bundle authorization 2026-12-10), implementing session
scope: component
tags: changes, cursor, folder-mem, ledger
---

# A folder cursor is read in every RFC3339 form at the cursor and written in one

## Decision
We chose to read the `since` cursor of a folder mem as any RFC3339 timestamp (with or without fractional seconds, with `Z` or a numeric offset) and to carry it on in the one 24-character form the ledger writes, at the cursor check (`ops::changes::canonical_folder_cursor`). The parser of the ledger's own form stays exact, and the `head` a call returns stays in that form. A review mark set on a folder mem is read by the same function and stored in the canonical form, so the mark takes every cursor `changes --since` takes, as its help states.

## Context
The ledger's rows are compared with the cursor as text, so the cursor check accepted only the form the engine emits and refused `INVALID_CURSOR` for every other spelling of the same instant, a plain `2026-12-09T14:29:43Z` included. The exact parser is shared with the provenance reader, where round-trip precision is the contract. The review mark validated its target with that exact parser too, while its help named the cursor of `changes --since`; an independent grade found the two apart on the same day and the mark moved to the cursor reader.

## Consequences
- A caller may pass a timestamp from any source; text that is no RFC3339 timestamp still refuses, a mutation's write id among it.
- A fraction finer than a millisecond is cut. The window is every row strictly after the cursor and rows carry milliseconds, so no answer changes.
- `head` echoes the canonical form of a cursor given in another spelling, not the caller's bytes.

## Relationships
- **INFORMED_BY**: [[byte-determinism-is-engineered-at-three-seams-clock-cursor-and-anchor-only-writes]]

## Options

- Make the shared ledger parser lenient: rejected, it reads back what the engine wrote for provenance, where one form is the contract.
- Compare instants instead of text in the replay: rejected, a larger change for the same answers once the cursor is canonical.
