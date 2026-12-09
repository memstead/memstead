---
type: decision
created_date: 2026-12-09T12:25:34Z
last_modified: 2026-12-09T14:03:09Z
status: accepted
decided_on: 2026-12-09
deciders: operator; session memstead-9f
scope: system
tags: bounds, schema, health, overview
---

# A schema declares bounds on a mem's front and the engine measures and announces them

## Decision
We chose to let the schema declare bounds, per type and for the whole mem, in a closed set of six kinds: the count and the token total of a set of entities, and on one entity its tokens, a section's tokens, a section's share of the entity (with an upper and a lower end, read from a declared entity size upward) and the edges of a relation set in a direction. Each bound maps its value by ascending thresholds to the steps `notice` and `warn`. The engine measures against the live entities only and shows the standing wherever a writer looks before writing: the overview's entry for a mem (every count and total bound, also below the first step), the schema reply at both verbosities, the entity read (the entity's own bounds at notice or above), the warning `BOUND_APPROACHING` on every write that leaves a touched bound at notice or above, and the health axis `bounds`, where `warn` fails the strict run and `notice` never does. Nothing is refused on these steps; the refusing step is a separate declaration.

## Context
A mem that agents keep filling grows without end. A schema could say what types and edges a mem has and nothing about how large it should be; the only size statement was prose, the design range of 1,000 to 5,000 entities. The reason for a bound is the reader's attention and token budget, not the machine. The engine already serves declared aggregate signals as counts with thresholds ([[engineering--serve-declared-aggregate-signals-as-counts-with-thresholds-and-evidence]]), and since [[engineering--a-delete-on-a-mem-with-history-buries-a-mem-has-a-front-and-a-depth]] what leaves the front stays within reach, so a bound has a way out.

## Consequences
- One unit: a bound's token figure for an entity is the figure the `_tokens` line of its read's text states, a section's is that line of a read narrowed to the section. The structured envelope of a read carries another figure under the same name (the whole rendered text with its frontmatter); that older two-figure reading is recorded as a defect and not part of this decision.
- A buried entity takes part in no bound, and an edge counts when both its ends are live entities of the mem. Burying is therefore the way a full mem makes room.
- A bound at warn fails the strict run as a defect of the mem, one row per mem and class: `MEM_BOUND_WARN` for the bounds over the mem or a type, `BOUND_WARN` for the bounds on single entities. Neither can be acknowledged. An acknowledgement is keyed by entity and code and would have covered every later bound on the same entity; and the way out of a bound is to make room or to declare other numbers.
- An edge touches both its ends by whatever verb it comes, and a write reports on the mem it went into and on no other.
- The strict run evaluates the axis on every workspace, so every surface that enumerates the health axes by name names `bounds` whatever the schema declares. Everything a bound could have written is absent on a schema that declares none.
- A malformed declaration refuses at load by a typed error that names the declaration and the fault.
- No built-in schema declares a bound.
- A bound has a value where it can be acted on: for a mem the workspace can write. A mem it serves read-only (an installed archive, a branch mounted read-only) shows its declarations in the schema reply and no value on the overview, on an entity read or on the health axis, and it fails no strict run. Two facts decided it: a read of quoted data wraps the body in its quote frame and counts it, so no read there states the figure a bound would use, and the ids a mount renders carry its own name, so one branch measures a few tokens apart under names of other length. A reader can change nothing of such a mem; its fill is read in the workspace that writes it. A branch under two writable names is measured under each name by itself, and each figure is the one a read under that name states.
- The warning rides the reply of a write that succeeds. A batch over several mems that lands in part answers with its failure report, which carries no warning.

## Relationships
- **MOTIVATED_BY**: [[a-delete-on-a-mem-with-history-buries-a-mem-has-a-front-and-a-depth]]
- **REFERENCES**: [[serve-declared-aggregate-signals-as-counts-with-thresholds-and-evidence]]
- **REFERENCES**: [[a-delete-on-a-mem-with-history-buries-a-mem-has-a-front-and-a-depth]]

## Options

- A refusing level on signals: rejected. Signals stay unscored and non-blocking; a bound is its own declaration and reuses their counting.
- Bytes or characters as the unit: rejected. A reader pays tokens, and the figure already stands on every read.
- A per-mem override of a schema's bound: rejected. It is a second source for one number; a mem that needs other numbers pins a schema that declares them.
- Announcing only in the refusal: rejected by the operator. A writer has to know before it writes.
- Announcing only a crossing, as signals do: rejected. A writer that arrives after the crossing would never hear of it; the warning says how full the mem stands after every write that touched the bound.
- Showing the fill in the overview only above the first step: rejected. A writer planning a large write needs the distance to the limit.
- Reporting a bound on a read-only mem with the quote frame counted in, so that the read confirms it: rejected. The frame is the price of that read and no part of the mem; a small entity would double, and a schema's numbers would mean something else in every workspace that installs the mem.
