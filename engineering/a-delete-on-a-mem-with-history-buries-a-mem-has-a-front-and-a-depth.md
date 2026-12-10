---
type: decision
created_date: 2026-12-08T21:52:55Z
last_modified: 2026-12-10T08:43:38Z
status: accepted
decided_on: 2026-12-08
deciders: operator; session memstead-9f
scope: system
tags: burial, delete, history, search
---

# A delete on a mem with history buries: a mem has a front and a depth

## Decision
We chose to make a delete on a mem whose storage keeps history a burial. The entity leaves the front of the mem (the branch tip every read, search, count and community works on) with its edges, and a burial record written in the same commit keeps it addressable in the depth (the mem's history): the entity read returns its last body from history and says that it is buried, a search includes the buried layer on an opt-in and then names each hit's layer, the history query reads on, an edge from a live entity to a buried one resolves, and a create onto the buried id brings the entity back through the ordinary write gate. A buried entity is no live one: it takes no update, rename, retype, outgoing edge or second delete, and it is in no count, distribution or community. A mem whose storage holds one state (folder, in-memory) keeps its final delete and says so. No tool was added: delete buries, create restores.

## Context
Removal was treated as a loss to prevent or repair, by the engine and by every agent working with it. On a git-branch mem the bytes of a deleted entity were always still in the store, but nothing led to them: the change feed carried the id only, search covered the current state, the history query refused an id the store no longer held, and no verb read an older state ([[engine--delete-mutation]], [[engine--per-entity-history-narrative-query]]). The operator's reading, 2026-12-08: the value is in letting things leave the front, and reaching the deeper layer through the engine has to be an ordinary act. It is also the precondition for a schema-declared bound on a mem: a bound that refuses a write needs a way out, and the way out must not be destruction.

## Consequences
- A read of a deleted entity on a git-branch mem no longer refuses `ENTITY_NOT_FOUND`; it answers with the buried entity. A caller that used the refusal to confirm a delete reads the delete response's `buried` instead.
- Burial records only accumulate, so they are kept in up to 256 shard documents under `.memstead/burials/`, by the first byte of the slug's hash, and keyed by slug. One document would be rewritten whole by every delete. Measured 2026-12-08 on the release build: 20,000 buried entities beside 2,000 live ones cost a cold boot 155 ms against 145 ms, and a default search answers identically.
- A record never holds a body, and loading a mem reads none. The write a record names is checked against the mem's own history before anything is read, since a record is data that travels with the mem.
- A stub that stands at a buried id is tagged by the store itself at the one door every stub passes, and is no open reference for health, integrity or search.
- A create onto a buried id continues the entity's story: the history walk goes on through that creation to the delete that buried it. An id reused after a rename still starts a new story.
- The engine writes no old bytes back on its own. Content from before a schema change re-enters through the validator like any write, so a restore after a schema switch may need its content adapted.
- An archive seals the records without bodies; an installed mem resolves an edge to a buried entity and says that the body is not carried.
- A burial document that cannot be read or parsed is an error a load hears, never an empty set of records.
- Cost accepted: a buried body whose type the mem's current schema no longer declares does not parse and is shown as a record without body.

## Relationships
- **MOTIVATED_BY**: [[engine:delete-mutation]]
- **REFERENCES**: [[engine:delete-mutation]]
- **REFERENCES**: [[engine:per-entity-history-narrative-query]]
- **REFERENCES**: [[a-burial-names-its-successors-and-the-read-follows-them-to-the-live-end]]

## Options

- A separate bury verb beside delete: rejected. On a mem with history a delete destroys nothing, so two verbs would name one act twice, and the tool count would grow.
- A restore verb that writes the old bytes back: rejected. Bytes from before a schema change would pass no validator, and one validator gates every ingress.
- Buried entities kept as files in a folder of the branch: rejected. Load cost and every tree walk would grow with what was meant to leave the front.
- One sidecar document for all records: rejected after the first build. Every delete would rewrite a document that grows without bound, and the store would keep each rewrite.
- A full-text index over history: rejected for now. Its cost grows with everything ever written; title, type and one line of summary on the record answer whether there was something on a subject, and the read fetches the rest.
- Reading an unreadable burial document as empty: rejected. It would turn every buried entity into one that never existed and every edge to it into a dangling one, without a word.
- Burial records on a folder mem: rejected. A record there would claim a body that cannot be read.

- Refusing a new edge to a buried id: rejected. Pointing at something one knows was there is what the depth is for. A relate or a body wiki-link from a live entity to a buried one lands and carries the warning `EDGE_TARGET_BURIED`; the read of the source marks the target buried, and the schema's burial policy decides whether a cited entity may be buried at all.
- Carrying title and type on the removed event of the change feed: rejected. The event keeps the shape every other removal has (the id); a consumer that wants what was removed reads the buried entity, which answers with title, type and last body.

## Notes

2026-12-08 amendment: the consequence above on archives is narrower than first written. An archive seals a reduced record (title, type, when it was buried) and only for a buried entity that a live entity of the mem still cites; the summary, the note, the identity and every uncited record stay behind. Reason: the full record carried a line of the removed body and the caller's note out with a published archive, so deleting an entity and then publishing the mem still published part of it. Also settled the same day, by independent grades of the build: a rename onto the id of a buried entity is refused; the routes that write several entries in one call and a proposal merge carry the burial notices and restore as the single verbs do; a graph walk does not pass through a buried entity.


2026-12-09 amendment, settled by three further independent grades of the build:

- A burial record is matched the way the front matches: through the front's analyzer, by whole words with case and diacritics folded, each of its three fields (title, type, summary) on its own. A second matcher with rules of its own was the cause of two findings in a row.
- Nothing an archive publishes carries the note of a burial. The provenance member holds one record per carried entity and never a delete's note. The burial record of a deletion that a proposal merge lands carries a pointer to the proposal and repeats none of its words: the merge's note and the disposition's reason have one home, the proposal record, which an archive seals by its own design.
- Under read-only referrers the id of a deleted entity stays their target: the buried entity on a mem with history, a residual stub on a mem that holds one state. The warning keeps its code and says both.
- The cold-boot cost held at 1.06 to 1.10 times the baseline across four independent measurements at 2,000 live and 20,000 buried entities (bound: 2.0).


2026-12-09 amendment, with the successors decision ([[a-burial-names-its-successors-and-the-read-follows-them-to-the-live-end]]): the reduced record an archive seals for a cited buried entity also keeps the live entities its successors lead to. They are entities the archive carries anyway; a buried entity on the way is not named. The summary, the note, the identity and every uncited record stay behind as before.
