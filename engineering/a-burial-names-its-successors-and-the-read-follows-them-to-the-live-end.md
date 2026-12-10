---
type: decision
created_date: 2026-12-09T18:33:16Z
last_modified: 2026-12-10T08:47:45Z
status: accepted
decided_on: 2026-12-09
deciders: operator; session memstead-9f
scope: system
tags: burial, delete, successors, tidy
---

# A burial names its successors and the read follows them to the live end

## Decision
We chose to let a delete name the entities that carry the deleted one's substance on. `successors` on the delete (`--successor` on the command line) takes ids of live entities of the same mem; the burial record keeps them as slugs. The read of a buried entity shows them and follows a successor that was buried in turn through its own record: it names the live entities the line ends at (`live_end`) and the buried ones it stops at (`ends_buried`), and with no live end it says that the line ends buried. A buried search hit carries the successors its record names. A successor that cannot stand on the record refuses the whole delete with `INVALID_SUCCESSOR` before anything is staged, each one named with a reason from a closed vocabulary: `not_found`, `buried`, `other_mem`, `self`, and `nothing_buried` for any successor on a delete that buries nothing. The engine merges nothing and writes no prose: whoever condenses several entities into one writes that one and names it where the others are buried.

## Context
A bound on a mem asks for room, and room is made by burying ([[a-delete-on-a-mem-with-history-buries-a-mem-has-a-front-and-a-depth]], [[a-bound-may-declare-a-limit-and-the-engine-refuses-the-write-that-grows-past-it]]). The cheapest room is an entity nothing cites. After that comes condensing: several entities are replaced by one that carries their substance. A reader who then lands on a buried entity, through an old citation or a search of the buried layer, found the last body and nothing that said where the substance went. The burial record had a field for successors from its first build, and no verb filled it.

## Consequences
- The successors are judged before the referrer guard: what the caller wrote is answered before what the graph holds, so the refusal of a wrong successor does not depend on who cites the entity. The delete preview takes the same check and refuses the same way.
- A rename of a successor rewrites the records that name it, in the commit that moves the entity, as the anchors and the origin marks follow a rename. A rename a proposal merge lands does the same.
- A deletion a proposal merge lands takes over the successors the proposer named on the fork where they hold in the target: an entity the merge creates, or one that stands there and that the merge does not remove. One the owner rejected is left out.
- A sealed archive keeps, for a cited buried entity, the live entities its successors lead to, and names no buried entity on the way. They are entities the archive carries anyway, and on an installed mem, which shows no body of a buried entity, they are the one way on from an edge that ends at one. This widens the reduced record of the burial decision by that one field.
- A line of successors cannot come back on itself: a successor is live when it is named, and a restore drops the record of the entity it brings back. The walk still visits each slug once.
- A successor named under another name the workspace mounts the same branch under names the same mem, and a bare slug is read as one of the deleted entity's mem.
- The plugin's tidy skill is the first caller: where a count or a total stands at warn it proposes burials in a stated order (uncited, then superseded, then condensed where the type's burial declaration allows it) and names a successor wherever one carries the buried entity on.
- Cost accepted: an embedder that builds `DeleteEntityArgs` by hand passes one more field, and `delete_entity_with_ctx` takes one more parameter.

- On a mem without history the tidy skill buries nothing: it proposes shrinking and splitting first, names every removal as final on that storage and never calls one a burial, and passes no successors, since a final delete writes no record to hold them.

## Relationships
- **MOTIVATED_BY**: [[a-delete-on-a-mem-with-history-buries-a-mem-has-a-front-and-a-depth]]
- **REFERENCES**: [[a-delete-on-a-mem-with-history-buries-a-mem-has-a-front-and-a-depth]]
- **REFERENCES**: [[a-bound-may-declare-a-limit-and-the-engine-refuses-the-write-that-grows-past-it]]

## Options

- An engine verb that condenses several entities into one: rejected. The engine does not write prose; the agent judges and the engine records.
- A relationship from the buried entity to its successor: rejected. A buried entity holds no edge in the live graph, and its recorded body is not rewritten.
- Accepting a successor in another mem: rejected. The record keeps slugs of its own mem, so a mem that is renamed or published carries its records unchanged.
- Dropping an unusable successor with a warning: rejected. The burial would land with a pointer the caller meant and the record does not hold.
- Accepting successors on a final delete and ignoring them: rejected for the same reason. A folder mem writes no record, so the delete refuses and says that nothing is buried there.
- Recording the live end on the record at burial time: rejected. The end moves whenever a successor is buried or restored; it is read from the records at the time of the read.

- Choosing what to bury by how often an entity is read: rejected. That figure lies outside the mem and differs per machine; citation is in the graph, so the tidy order starts from the entities nothing cites.
- Oldest first as the default order for making room: rejected. Age is not use: an old entity may be the one everything cites.
- A skill of its own for making room: rejected. Making room is graph hygiene and went into the existing tidy skill, which already proposes and applies only what is approved.
