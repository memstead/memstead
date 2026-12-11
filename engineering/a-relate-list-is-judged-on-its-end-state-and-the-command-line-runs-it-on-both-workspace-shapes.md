---
type: decision
created_date: 2026-12-10T14:58:53Z
last_modified: 2026-12-10T15:20:04Z
status: accepted
decided_on: 2026-12-10
deciders: operator (bundle authorization 2026-12-10), implementing session
scope: subsystem
tags: relate, batch, required-outgoing, bounds, workspace-shape
---

# A relate list is judged on its end state, and the command line runs it on both workspace shapes

## Decision
We chose to judge a relate list on the state its last entry leaves, for everything a removal must leave in place, and to open `memstead batch-relate` on every workspace shape.

1. End state. The two gates a removed edge answers to (a blocking `required_outgoing`, and a block-tier field value that an edge to an enumerating neighbour backs) are judged once per entity the list took an edge from, on the entity as the list leaves it. A declared limit was already judged that way. A list that removes an edge and adds its replacement therefore lands in either order, as one write.
2. Where the refusal stands. A list that ends short is refused whole with the gate's own code (`MISSING_REQUIRED_OUTGOING`, `CONSTRAINT_UNSATISFIED`) at the last entry that removed an edge from that entity, in the report-all envelope the list already uses. A list of one removal reads exactly as before.
3. Beside other failures too. Where an entry fails for a reason of its own, the end state of the valid entries is still judged and a removal that leaves an entity short is named beside the failing entry, so one refusal names every failing entry. A removal whose replacement is the entry that failed is named as well: that is a true refusal of the list as submitted, like any entry that depends on a failing one, and it is how the list answered before the end-state rule.
4. A single relate is judged at once, as before: removing the only required edge is refused, and so is adding a second edge past the limit.
5. The command line. `memstead batch-relate` runs on a folder workspace and on a workspace that only mounts branches of another store. The engine's relate list never had a shape gate, and `memstead_relate` reached it on every shape. `batch-create` and `batch-update` keep the refusal `UNSUPPORTED_WORKSPACE_SHAPE`.
6. The refusal that names the way. `BOUND_EXCEEDED` on an edge the schema requires as often as it allows names no exit from the closed vocabulary, since no single removal would pass; its message names the list, with the command and the tool, on every shape. The exit vocabulary is unchanged.

## Context
A type may require at least one edge of a relation and allow at most one. Until 0.30.0 that edge could not be pointed elsewhere by an obvious write: a single relate that adds the new edge passes the limit, a single relate that removes the old one breaks the requirement, and of the two list orders only add-then-remove landed, because the limit was judged on the list's net effect and the requirement after each entry in turn. On a folder workspace the command line refused the list altogether, while MCP took it. The refusal's text spoke of a mem-repo only.

## Consequences
One rule now reads the same for the limit and for the requirement: a list is one write and is judged as one. Order inside a list still matters for everything that is validated per entry (an entry sees the edges earlier entries added, the cycle guard walks them, a duplicate add is a no-op). A folder mem's ledger keeps one row per entry of a list, as it did for the MCP call, while the entity file is written once and `changes --since` lists the entity once; a mem with history gets one commit. A list over several source entities on a folder mem lands as it did over MCP: one file per entity, with no commit to make the set atomic. The command line's second shape gate, a constructor on its context that no command called, is removed. The recorded sweep of the plan (every command behind the command line's shape gate and every command that mints the refusal itself, run on a folder workspace with the 0.30.0 binary and the built one) shows `batch-relate` as the one command that answers differently. The receipt of a batch command and the description of `memstead_relate` say one write per touched mem, which holds on both shapes.

## Relationships
- **DERIVED_FROM**: [[a-bound-may-declare-a-limit-and-the-engine-refuses-the-write-that-grows-past-it]]

## Options

A `--replace` flag on `relate` with a matching MCP parameter: rejected, the list already expresses the move and a second form would have to be described on every surface that describes `relate`. A replace form on `update`: rejected, `update` declares relations and unsets them only as a repair. Opening `batch-create` and `batch-update` on folder workspaces: rejected here, they span several entity files. Judging the end state only on a list whose entries are all valid: built first and withdrawn on the first grade, since a list with one invalid entry then no longer named a removal that nothing replaces, and the caller was refused a second time for a fault the first refusal could have named. A new exit name in the `BOUND_EXCEEDED` vocabulary for the list: rejected, the vocabulary names what may leave, and a list is how two of its entries are combined.
