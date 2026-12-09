---
type: decision
created_date: 2026-12-09T19:30:39Z
last_modified: 2026-12-09T20:18:34Z
status: accepted
decided_on: 2026-12-09
deciders: operator; session memstead-9f
scope: system
tags: health, vital-signs, readings, schema
---

# Health reads the shape of a mem as seven readings that name their cure and refuse no write

## Decision
We chose to let the vital-signs axis of health read how the front of a mem is shaped, as a closed list of seven readings under `readings`: `type_share` (the share of a declared type among the live entities), `uncited_share` (per declared type and relation set, the share of entities no such edge points at), `hub_degree` (per type the highest and the ninetieth-percentile degree, with the top entities), `depth` (from the declared entry types the hops to every entity as highest and ninetieth percentile, and the count that cannot be reached), `clusters` (the cluster count, the largest cluster's share, the single-entity clusters), `components` (the connected parts and the largest one's share) and `citing_buried` (the live entities that cite a buried one). Each is a count, deterministic for one mem state, and names its cure from a closed list: the tidy skill, the remodel skill, relating entities, none. A schema may declare steps `notice` and `warn` on a figure of a reading (`readings:` in the manifest); a figure at `warn` fails the strict run with `MEM_READING_WARN`. No reading refuses a write, and a declaration that tries (a `limit`, a level beyond `warn`) fails at load.

## Context
The bundle bounds a mem's size ([[a-schema-declares-bounds-on-a-mems-front-and-the-engine-measures-and-announces-them]], [[a-bound-may-declare-a-limit-and-the-engine-refuses-the-write-that-grows-past-it]]). The operator asked, 2026-12-09, whether a mem can be kept balanced the way a tree is. For a tree balance means one thing. For a graph it falls into separate questions, each about what a reader pays: how much lands in one read, how many hops reach an entity, how much cannot be reached at all, how evenly the subject is cut. The vital-signs axis already read model truth without a verdict, among it the last-resort type's share ([[a-schema-declares-one-last-resort-type-and-the-vital-signs-health-axis-reads-model-truth-from-it]]) and, since the burial work, how much of the front cites the buried layer.

## Consequences
- The graph a reading walks is the front of the one mem: its live entities and the edges between two of them. An edge to a stub, to a buried entity or into another mem is no part of it. A degree counts an entity's edges in both directions as the store holds them, hops are counted without regard to direction, the ninetieth percentile is the nearest rank, and a share has four decimal places.
- `type_share`, `uncited_share` and `depth` need a declaration and read `not_declared` without one, never zero. The other four are read on every mem.
- The cures: `type_share`, `hub_degree` and `clusters` name the remodel skill (the mem's cut), `uncited_share` the tidy skill (link it or make room), `depth`, `components` and `citing_buried` relating entities (an edge is missing, or points at what has left). `none` is in the vocabulary and unused.
- The readings are computed when the axis is asked for. The strict run does not ask for the axis: it reads the readings of a mem only where its schema declares a step, so a workspace without such a schema pays nothing, and the strict report names a reading at `warn` itself, with its figure, its value, its steps and its cure.
- Like a bound at `warn`, a reading at `warn` is not acknowledgeable: it is about the whole mem, and the way out is the cure or other numbers in the schema.
- The axis keeps its six signals under their keys; the readings stand beside them. The coverage note on the axis now says that the counts stay descriptive and a declared step on a reading is held by the strict run. That sentence is the one change outside the axis's own section.
- The cluster figures rest on the community partition, which runs with a declared resolution and seed: an entity without an edge is a cluster of one.
- Cost accepted: the description of `memstead_health` names the axis and not the readings (it stands at its byte cap); the include help of the command line and the schema guide carry them.

## Relationships
- **MOTIVATED_BY**: [[a-schema-declares-one-last-resort-type-and-the-vital-signs-health-axis-reads-model-truth-from-it]]
- **REFERENCES**: [[a-schema-declares-bounds-on-a-mems-front-and-the-engine-measures-and-announces-them]]
- **REFERENCES**: [[a-bound-may-declare-a-limit-and-the-engine-refuses-the-write-that-grows-past-it]]
- **REFERENCES**: [[a-schema-declares-one-last-resort-type-and-the-vital-signs-health-axis-reads-model-truth-from-it]]

## Options

- One balance score: rejected. No single number is the balance of a graph, and a score would hide which question it answers.
- Refusing writes on a ratio across the mem: rejected. The write that tips such a ratio is often not its cause, since every new entity is uncited at birth and unreachable until something points at it. A bound with a limit is the form that refuses, and it measures what the write itself adds.
- Further graph measures (clustering coefficient, reciprocity, centralities): rejected. None has a named cure, and the 2026-09-04 census records what apparatus without a cause costs.
- A health axis of its own: rejected. Vital signs is the axis for model truth without a verdict.
- A `figure` key with one declaration per figure: rejected for a map of figure to steps on one declaration, so that the entry types of a depth are declared once.
- Marking entry types on the type, as the last-resort type is marked: rejected. One block in the manifest holds everything a reading reads, and a schema's readings are seen in one place.

## Notes

2026-12-09 amendment, after the first grade of the build. The cluster reading first rested on the workspace's community partition, the one the overview shows. A grade refuted it in two states: a workspace whose graph has no edge fell into one cluster (the partition's own shortcut for a graph without edges), and one branch under two mount names read different cluster figures, because the partition is cut over every mem at once and an edge into another mem moved this mem's clusters. Both contradicted what the decision says of the graph a reading walks. The reading now runs the partition on the mem's own front, with the resolution and the seed the mem's schema declares, and an entity without an edge is a cluster of one. The consequence above that names the workspace partition is replaced by this: the cluster figures of a mem do not depend on what stands beside it, and they are not the overview's clusters.

Settled with the same commit: the strict run lists `readings` among what it evaluated where a schema in scope declares a step on a reading, and only then, so its report is unchanged everywhere else. The two skills named as cures read the readings they cure: remodel takes `type_share`, `hub_degree` and `clusters` at a declared step as candidates beside its signals, tidy takes `uncited_share` as a finding. A cure that named a skill which did not read the reading was a pointer into nothing.


2026-12-09 amendment, after the second grade. A third state of the same class was found: `citing_buried` counted a live entity's citation of a buried entity in another mem, so a burial there moved this mem's count while the mem stood still. The class is now closed by a rule, not by one more case. What a reading reads is a closed list, and all of it is the mem's own: its live entities with their types, the edges between two of them with their relationship names, its burial records, and the schema it is pinned to (the declarations on the readings, the weights of the relationships, the resolution and the seed of the partition). Nothing beside the mem moves a figure: not another mem, not an edge into or out of one, not a burial there, not a second name the branch is mounted under. `citing_buried` therefore counts citations of the mem's own buried entities; the older signal `citing_buried_entities` beside the readings keeps listing every citation of a buried entity, another mem's included, and is no reading. `uncited_share` now lists the entities it counts (`uncited_entities`, capped as the axis caps its lists), because its cure, the tidy skill, works on entities and the share alone named none.
