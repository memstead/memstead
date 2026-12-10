---
type: decision
created_date: 2026-12-09T15:11:46Z
last_modified: 2026-12-10T08:43:39Z
status: accepted
decided_on: 2026-12-09
deciders: operator; session memstead-9f
scope: system
tags: bounds, schema, mutation, refusal
---

# A bound may declare a limit, and the engine refuses the write that grows past it

## Decision
We chose to let any bound declare a `limit`, at or above its steps, and to refuse with the typed code `BOUND_EXCEEDED` the write that would leave the measured value above the limit and higher than it stood before. The rule is growth: a write that lowers a value or keeps it passes however far above the limit the mem stands. The refusal carries the kind, the scope, the limit, the value before, the value the write would produce, and the ways out from a closed vocabulary (`remove_entities`, `shrink_content`, `split_entity`, `remove_edges`); the engine never chooses what leaves. The judgement reads two stores, the one the write found and the one it would leave, the second built from the first plus the write's parsed files by the functions the commit's store update uses, so the value a refusal names is the value the surfaces would have shown. It is asked once per write with everything the write would write, under the mem's write lock on the reloaded mem and before anything is staged: on create, update, relate and retype, on the three batch forms and on a proposal merge on their net effect, on a create onto a buried id and on the conflict resolution; the rehearsal answers with the refusal the real call would give.

## Context
Declared bounds measure and announce ([[engineering--a-schema-declares-bounds-on-a-mems-front-and-the-engine-measures-and-announces-them]]). An announcement binds only a writer that reads it, and a limit that only turns the strict health run red binds only whoever runs the referee. The operator wanted a hard refusal at the limit, on the condition that the standing is clear beforehand: every writer can know that a mem is full before it writes. Since a delete on a mem with history buries, a refused writer has room to make.

## Consequences
- A value at the limit is within it; the step `over` is served for a value above, on the overview, the entity read, the health axis (counted under `over`) and in the strict run, which fails on it.
- A mem comes to stand above a limit by a switch to a schema with a lower one, or by a write of an engine that knew no limit. It loads and reads as before. Loading, pulling, fetching, installing and a schema switch never refuse on a bound, and no read does.
- A schema that declares no limit is never judged: a write to its mems costs what it cost before.
- A bound that did not hold for an entity before the write read nothing of it then: an entity the write brings, and one a retype brings under the target type's bounds, are refused wherever they would stand above a limit. The first grade showed the other reading's consequence, an entity that lands over its new type's limit.
- A refusal names no exit the engine would itself refuse. `split_entity` is named where the mem, as the refused write would leave it, has room for a second entity as large as the one refused, under every count and every token total: a split moves content and adds an entity, so it never lowers a total. `remove_edges` is named where a counted edge can leave without leaving its source short of a blocking `required_outgoing`; a type that requires as many edges as it allows gets an empty list of exits and the message says so, and its edge is moved by one batch judged on its net effect. `remove_entities` is named where one entity the bound counts can leave by a write of its own, which a cited entity can only where its type's burial policy lets it. The exits hold as the judgement does, under every name the branch is mounted under.
- One branch may be mounted under more than one name, and a token figure counts the ids a mount renders under its own name. A write through one name is judged under every writable name of its branch, with the write's files read as each name reads them; the refusal says under which name the limit would be passed. A batch that writes through two names of one branch is refused whole before anything is planned: it committed the branch once per name, landed in part, and the part that landed could pass a limit. Before the first grade a write through a shorter name could take the mem past its limit under its own name.
- The standing is readable before the write: an entity read shows every bound that declares a limit and measures something on the entity, whatever its step; a bound on a section the entity does not carry, and a share below the declared entity size, measure nothing, and their limits are the declared ones in the schema reply. Without it, an entity's own bound below its first step, and every bound that declares a limit and no step, stood on no surface until the refusal. This was the operator's condition for a hard refusal.
- Rename and delete are not judged. A rename can move a referrer's token figure by the length of an id; it was left off the closed list of routes.
- A bound with a limit and no step tells a writer nothing before it refuses, beyond the standing in the overview. The guide advises room between `warn` and the limit.
- Eight processes started together against a mem one below its count limit land exactly one create; the seven others are refused at the limit, not on a lost race.

- A write that would pass more than one limit is told of all of them (2026-12-09, after a grade found the cost of naming one): the refusal's details are the first bound's, the bounds over the mem and its types before an entity's own, and `also` lists every further one in the same shape with its own exits; the message says how many more there are. Told of one alone, a writer made room for it, sent the write again and was refused for the next, which that room did not help, and on a folder mem the room was a final delete. A refusal at one limit carries no `also` and reads as before.

## Relationships
- **MOTIVATED_BY**: [[a-schema-declares-bounds-on-a-mems-front-and-the-engine-measures-and-announces-them]]
- **REFERENCES**: [[a-schema-declares-bounds-on-a-mems-front-and-the-engine-measures-and-announces-them]]

## Options

- A limit that only fails the strict run: rejected by the operator. It forces only those who run the referee.
- Refusing every write to a mem above its limit: rejected. It locks the mem against the agent that tidies it and against a schema switch that lowers a limit.
- Evicting at the limit: rejected. What leaves is a judgement, and it belongs to the writer under the schema's guidance.
- Judging by deltas computed per verb: rejected. Each verb would carry its own arithmetic for six kinds; one trial store and the measuring functions the surfaces use give one answer for all routes, at the cost of one store clone per write on a schema that declares a limit.
- Judging a batch entry by entry: rejected. A batch that shrinks one entity and grows another by less is no growth; a batch is judged on its net effect and lands whole or not at all.
- New strict codes for a bound over its limit: rejected. The two existing codes name the class (a mem's bound, an entity's bound) and the reading carries the step `over`.

- One combined write that creates and buries as the only form that passes at the limit: rejected. Burying first is an ordinary write that lowers the value, and the create after it is judged on what it finds; no new batch shape is needed.
