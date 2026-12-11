---
type: decision
created_date: 2026-12-10T09:17:27Z
last_modified: 2026-12-10T09:17:27Z
status: accepted
decided_on: 2026-12-10
deciders: operator (bundle authorization 2026-12-10), implementing session
scope: subsystem
tags: burial, dangling-links, health, context, relations
---

# Every read says that a buried id is buried and a prose link to a buried target is its own dangling kind

## Decision
We chose that no read answers for a buried id as if it were missing or live. `context` given a buried id refuses `ENTITY_BURIED`, cited or not, before any fallback to a text search. `relations` refuses `ENTITY_BURIED` for a buried id nothing cites and, for one that is still cited, lists the citing edges under a line that names the burial (`_buried` in the structured form). A body wiki-link with no relationship row behind it whose target is buried reads `DANGLING_LINK_TARGET_BURIED`, a fourth kind in the closed list of dangling-link kinds, whether or not other edges cite the target; its repair names three ways out: restore the target, point the link at a successor, remove the link. An edge with a relationship row to a buried entity stays no dangling link.

## Context
The burial model of 0.30.0 left three readers behind. `context` never asked the engine's not-found answer, which knows burials, and fell back to a text search that answered not found or handed back another entity's cluster. `relations` found a cited buried entity as the stub the citing edges keep and listed it like a live one. The dangling-link collector read an unbacked link to a buried target by whether the store held that stub: `DANGLING_LINK_NOT_RELATED` while another edge cited the target, whose repair (a relate) is refused for a buried entity, and `DANGLING_LINK_TARGET_MISSING` otherwise, although the target reads from history. Such a link arises where prose was written without the engine and taken into a mem with history.

## Consequences
- The dangling-link kinds are four; the kind follows the closed list everywhere it is read: the health includes, the overview include, the strict run and the codes an acknowledgement may name.
- The collector asks the burial record first, so one state of the mem reads one way whatever else cites the target.
- A buried entity has no cluster: its last neighbourhood is not served. The entity read keeps returning its last body.
- A consumer that matched on three kinds sees a new code on links it saw under two other codes before.

## Relationships
- **DERIVED_FROM**: [[a-delete-on-a-mem-with-history-buries-a-mem-has-a-front-and-a-depth]]

## Options

- Read the unbacked link as `DANGLING_LINK_NOT_RELATED` in both states: rejected, that kind's repair is to relate the two, and a relate to a buried entity is refused.
- Let `context` return the buried entity's last neighbourhood from history: rejected, a buried entity has left the graph the clusters are computed over.
- Refuse `relations` for every buried id: rejected, the citing edges of a cited one are live edges of live entities and are what a reader repairing them needs.
