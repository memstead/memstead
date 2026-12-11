---
type: decision
created_date: 2026-12-10T13:38:48Z
last_modified: 2026-12-10T14:35:02Z
status: accepted
decided_on: 2026-12-10
deciders: operator (bundle authorization 2026-12-10), implementing session
scope: subsystem
tags: mounts, links, relations, rename, export, schema-pin, origin, trust
---

# A branch under two mount names is one mem with two names: targets, exports, pins and trust follow the branch

## Decision
We chose the branch as the identity and the name as the spelling, on every path that judges where a target lies.

1. Targets. On create, update, relate and their batches, a body link or relation target spelled with any mount name of the entity's own branch is read as a target within the mem before any bookkeeping compares it. The dangling scan and the integrity findings read links the same way.
2. Rename. A rename through either name rewrites the links and relation rows of every referrer, whichever name they cite. A referrer in another mem keeps the name it cites, and the cross-mem policy is judged for that name, since that is the grant the referrer's author was given.
3. Export. Every format reads the branch the mount names. The archive keeps the name asked for, and a link spelled with another mount name of the branch is retargeted to the archive's name, so the archive holds no edge into a mem it does not carry. The HTML page anchors such a link within the document, and the llms-txt document links it to the page it holds for the entity.
4. A mount whose storage is gone. An export of a mount whose branch, folder or archive does not exist refuses `MOUNT_UNBACKED`, the code the boot warning for the same state already carries, now also a refusal with `details.mem`, `details.reason` and `details.location`.
5. Pins. `mem set-schema` writes the pin of every mount name of the branch in one act (switch, migration start, migration completion) and a running engine serves the new schema under every name. It judges the mount records as they are stored, not as the process booted with them. A sibling name quarantined for its pin returns with the repair of the first.
6. Trust. A read-only name of a branch that the same workspace mounts writable under another name serves first-party content. This moves a trust boundary and is decided on these grounds: no byte gains a class it lacks under the writable name, where the same reader already receives it unquoted; a name the deployment declares third-party stays third-party; a writable name declared third-party lends nothing; a body merged from a contributor's fork stays third-party under every name, because that mark sits on the entity. A read-only mount of a branch no name writes is unchanged. Every surface labels by this one class: the entity read, search, the overview, the due axis and both document exports.
7. Stored bodies are not rewritten to one name at write time.
8. Rows of a mem's own storage. The anchors file and the trailers of a mem's commits record an entity under the name the write went through. Every such row is an entity of the mem that holds it, so it is read by its path under the name of the mount, without consulting the roster: the anchor reads (by entity, by artifact, by mem), the anchor writes (which find, change and remove a row whatever name wrote it), the entity's history and provenance block, and the anchors an archive carries. The independence reading of the checks axis already read touches this way.

## Context
A workspace may mount one branch under a second name, for instance as a view with a different capability. Each name serves its own entity ids, relation rows are stored bare, and a body keeps the spelling its author wrote. Until 0.30.0 three paths treated the second name as another mem. The link bookkeeping of a write compared targets by exact id, so a link spelled with the other name was an edge into another mem: removing it through the other name left its relation behind, and the dangling scan called it unrelated. The export built its ref from the mount name, so an export through the second name wrote an empty archive with exit 0, as did an export of a mount whose branch was gone. `mem set-schema` wrote the mount record it was called through, and the other record warned `SCHEMA_PIN_MISMATCH` from then on. The limit, the burial guard and the shape readings already judged by the branch.

## Consequences
The closed read list (list, search, entity with and without its provenance, relations, context, overview, health unscoped and scoped, changes, anchors by mem and by entity, checks, gates, due) answers alike through each name, compared by a recorded test after writes through both names in turn. What still differs is the mount's own: the capability flag, the roster lists a name stands in, the overview's Access and Origin lines. Cluster ids are workspace-wide labels and differ per name; member lists are now in id order (they came out in hash order before). Boundaries not built: a relation row an older version stored under the other name is read as stored; a bare slug in a two-name workspace stays ambiguous (`ENTITY_ID_MISSING_MEM`); the diff ripple scan and the scans that decide which mems a write must load compare by name as before. A batch that writes through two names of one branch stays refused whole. The path-under-the-name rule for a mem's own rows also holds where a branch is mounted under one name that differs from the name its rows were written through, for instance in another workspace. The context read, given an id that names no entity, searches the id's path within the mem the id names and no longer the whole id across every mem, so its nearest-match answer no longer depends on which name was asked.

## Relationships
- **DERIVED_FROM**: [[a-mems-check-rows-are-kept-under-its-branchs-name-and-its-writers-are-read-from-its-history]]
- **DERIVED_FROM**: [[report-trust-origin-at-entity-and-check-row-grain-decided-at-merge-time]]

## Options

Refusing a second writable mount of a branch: rejected, the shape is in use for views and the limits and burials of 0.30.0 hold under it. Rewriting stored links to one canonical name at write time: rejected, the body is the author's text and the name a link was written through is not wrong. Naming the archive after the branch: rejected, a caller who exports a name and installs the result expects a mem of that name. A new refusal code for the unreadable export: rejected, `MOUNT_UNBACKED` already names the state and one concept carries one name. Keeping the read-only name third-party: rejected, the two names then answer the closed read list differently for the same bytes, and the quote envelope protects nothing the writable name does not already hand out.
