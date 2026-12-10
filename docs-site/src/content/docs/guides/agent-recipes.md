---
title: Agent recipes
description: "Worked MCP tool-call sequences with real request and response payloads: cold start, search then read, create with recovery, optimistic locking, typed edges."
sidebar:
  order: 5
---

The [MCP tools reference](../../reference/mcp/) is the authoritative surface description — every tool, every parameter, every error code. This page is its on-ramp: five worked sequences an agent actually runs, captured verbatim against a live `memstead-mcp` server over a small workspace (one mem, `my-graph`, pinned to `default@1.3.0`). Requests show the `tools/call` params; responses show the `structured_content` envelope. Long payloads are trimmed where marked (`…`) — nothing is paraphrased. The schema pin shown was refreshed from `default@1.0.0` to the version the shipped binary now writes, so a command copied from this page pins nothing stale; the tool shapes and envelopes are otherwise as captured.

## Recipe 1 — cold start: orient before you touch anything

New session, unknown workspace. `memstead_overview` returns the schema catalogue, mem inventory, and community clusters; then fetch the full schema body for the mem you'll write to. Cache it — schema is workspace-stable, one fetch per session.

**Call 1: `memstead_overview`**

```json
{ "name": "memstead_overview", "arguments": {} }
```

The response's text channel is budget-controlled markdown:

```text
---
_overview_mode: complete
_budget_requested: 8000
_budget_used: 168
_cluster_count: 2
_entity_count: 3
_modularity: 0
_chunk: 1 of 1
_total_chunks: 1
---

…

## Schemas

_(call `memstead_schema(name=<ref>)` for the full per-type catalogue, sections, fields, and relationship vocabulary)_

### default@1.3.0

Built-in memstead schema covering ten knowledge-type kinds: spec, memo, assertion,
concept, inquiry, model, narrative, perspective, principle, process. Spans
spec-authoring and knowledge-capture in a single relationship vocabulary.

## Mems

### my-graph

- **Schema:** default@1.3.0
- **Version:** 0.1.0
- **Entities:** 3
- **By type:** concept=3

## Communities

### Cluster 0 (2 entities)
Idempotency · Retry
- my-graph--idempotency
- my-graph--retry
…
```

**Call 2: `memstead_schema`** — the mem's pin is `default@1.3.0`, so:

```json
{ "name": "memstead_schema", "arguments": { "name": "default@1.3.0" } }
```

```json
{
  "ref": "default@1.3.0",
  "origin": "first-party",
  "relationship_mode": "strict",
  "alias_target_rel_type": "REFERENCES",
  "used_by": ["my-graph"],
  "description": "Built-in memstead schema covering ten knowledge-type kinds: spec, memo, assertion,\nconcept, inquiry, model, narrative, perspective, principle, process. Spans\nspec-authoring and knowledge-capture in a single relationship vocabulary.\n",
  "when_to_use": "Use when you want a general-purpose knowledge graph without authoring a\ncustom schema. …",
  "relationships": [
    {
      "name": "PART_OF",
      "description": "Hierarchical containment — the source is structurally part of the target and meaningless without it.",
      "when_to_use": "Taxonomy. Parent owns the child as a structural part. …",
      "default_weight": 3.0,
      "acyclic": true,
      "manual_authoring": "allow",
      "per_edge_description": "forbidden",
      "allowed_sources": [],
      "allowed_targets": []
    },
    {
      "name": "REFERENCES",
      "description": "Soft reference from the source to the target without ownership or dependency.",
      "when_to_use": "Mentioning, pointing at, citing. Emitted automatically from inline wiki-links — avoid authoring by hand.",
      "default_weight": 0.5,
      "acyclic": false,
      "manual_authoring": "forbidden",
      "per_edge_description": "forbidden",
      "allowed_sources": [],
      "allowed_targets": []
    },
    "… 35 more relationship definitions …"
  ],
  "types": [
    {
      "name": "concept",
      "description": "A precise definition of an abstract idea, term, or mental model —\nenough to distinguish instances from non-instances.\n",
      "sections": [
        {
          "key": "definition",
          "heading": "Definition",
          "required": true,
          "write_rules": ["One or two sentences. What this concept IS — necessary and sufficient conditions. Must enable someone to distinguish instances from non-instances."]
        },
        "… explanation (required), boundaries, significance …"
      ],
      "fields": [
        {
          "name": "maturity",
          "required": true,
          "default": "emerging",
          "enum": ["emerging", "stable", "established"],
          "filterable": "equality",
          "description": "How settled the definition is — emerging, stable, or established."
        },
        "… type, created_date, last_modified, abstraction_level, tags …"
      ],
      "no_self_loop_relationships": ["DEPENDS_ON", "GENERALIZES"]
    },
    "… 9 more types …"
  ]
}
```

Now you know the section keys a `create` must carry, the metadata enums, and which edge types are legal — before the first write, not after the first refusal.

## Recipe 2 — search, then read

No stemming, no wildcards: expand a concept into keyword variants in `query.any` (OR semantics — hits matching more terms rank higher). Then read the winning entity by id.

**Call 1: `memstead_search`**

```json
{
  "name": "memstead_search",
  "arguments": {
    "query": { "any": ["idempotency", "idempotent"] },
    "limit": 5
  }
}
```

```json
{
  "_total": 2,
  "_returned": 2,
  "_offset": 0,
  "_total_tokens": 121,
  "facets": {
    "by_type": { "concept": 2 },
    "by_mem": { "my-graph": 2 },
    "by_expansion": { "primary": 2 },
    "by_level": {}, "by_status": {}, "by_confidence": {}, "by_subsection": []
  },
  "hits": [
    {
      "id": "my-graph--idempotency",
      "title": "Idempotency",
      "entity_type": "concept",
      "mem": "my-graph",
      "origin": "first-party",
      "stub": false,
      "score": 194.1524658203125,
      "score_breakdown": {
        "bm25": 0.0,
        "title_boost": 138.68032836914062,
        "field_weights": { "definition": 55.472129821777344 }
      },
      "matched_terms": {
        "idempotency": [{ "field": "title", "snippet": "**Idempotency**" }],
        "idempotent": [{ "field": "definition", "snippet": "An operation is **idempotent** when applying it twice has the same effect as app..." }]
      },
      "snippet": "**Idempotency**",
      "summary_heading": "Definition",
      "summary_value": "An operation is idempotent when applying it twice has the same effect as applying it once.",
      "tokens": 57
    },
    "… 1 more hit (my-graph--retry, score 59.7) …"
  ]
}
```

**Call 2: `memstead_entity`**

```json
{ "name": "memstead_entity", "arguments": { "id": "my-graph--idempotency" } }
```

```json
{
  "id": "my-graph--idempotency",
  "title": "Idempotency",
  "mem": "my-graph",
  "entity_type": "concept",
  "origin": "first-party",
  "_hash": "f668d8042f4499ee",
  "_mem_schema": "default@1.3.0",
  "_tokens": 57,
  "metadata": {
    "abstraction_level": "concrete",
    "created_date": "2026-07-02T21:13:14Z",
    "last_modified": "2026-07-02T21:13:14Z",
    "maturity": "emerging"
  },
  "sections": {
    "definition": "An operation is idempotent when applying it twice has the same effect as applying it once.",
    "explanation": "It matters for retries — a client can safely resend a request without double-applying it."
  },
  "relationships": []
}
```

Keep `_hash` — it is the optimistic-lock token every mutation on this entity wants (Recipe 4). Note the hit's `tokens` field: it is the `_tokens` the read will report, so it sizes a read before you make it.

## Recipe 3 — create, and recover from a refusal

The engine validates every write against the schema. A refusal is not a dead end: the error envelope's `details` carries exactly what's missing, including the section's `write_rules` — fix from `details` rather than re-fetching the schema.

**Call 1 — refused** (the `concept` type requires an `explanation` section this call doesn't carry):

```json
{
  "name": "memstead_create",
  "arguments": {
    "entity_type": "concept",
    "title": "Optimistic locking",
    "sections": {
      "definition": "Concurrency control that detects conflicts at write time via a version token instead of holding locks."
    }
  }
}
```

```json
{
  "code": "MISSING_REQUIRED_SECTION",
  "message": "missing 1 required section(s) for type 'concept':\n  - 'explanation' (Explanation) — write_rules: Expand the definition. How the concept works, what it entails, why it matters. Use examples and analogies where helpful.\nType guidance:\n  - concept: Concepts are precise definitions …",
  "details": {
    "entity_type": "concept",
    "missing_count": 1,
    "sections": [
      {
        "entity_type": "concept",
        "key": "explanation",
        "heading": "Explanation",
        "write_rules": ["Expand the definition. How the concept works, what it entails, why it matters. Use examples and analogies where helpful."]
      }
    ],
    "type_guidance": { "concept": ["Concepts are precise definitions — each must enable distinguishing instances from non-instances.", "…"] }
  }
}
```

**Call 2 — corrected** (same call plus the named section):

```json
{
  "name": "memstead_create",
  "arguments": {
    "entity_type": "concept",
    "title": "Optimistic locking",
    "sections": {
      "definition": "Concurrency control that detects conflicts at write time via a version token instead of holding locks.",
      "explanation": "Each write carries the hash the writer last saw; the engine refuses when the stored hash moved, so lost updates surface instead of silently winning."
    }
  }
}
```

```json
{
  "id": "my-graph--optimistic-locking",
  "mem": "my-graph",
  "title": "Optimistic locking",
  "file_path": "optimistic-locking.md",
  "_hash": "2027b9e3bed49f5a",
  "_mem_schema": "default@1.3.0",
  "created_date": "2026-07-02T21:15:35Z",
  "write_id": "000000000000000018be958d21f850000000000000000000",
  "durable": true,
  "type_guidance": {},
  "warnings": []
}
```

## Recipe 4 — update under optimistic locking

Every `memstead_update` carries `expected_hash` — the `_hash` from your last read of that entity. If someone else wrote in between, the engine refuses instead of silently overwriting, and hands you the current token in `details`. Leaving the hash out, or passing an empty string, is not a stale hash: the engine refuses `EXPECTED_HASH_REQUIRED` naming the entity, as `memstead_delete`, `memstead_rename` and `memstead_retype` do (an update that only changes anchors, and a stub, need none).

**Call 1 — stale hash, refused:**

```json
{
  "name": "memstead_update",
  "arguments": {
    "id": "my-graph--optimistic-locking",
    "expected_hash": "0000000000000000",
    "sections": { "significance": "The engine uses this token on every memstead_update — pass the _hash from your last read as expected_hash." }
  }
}
```

```json
{
  "code": "HASH_MISMATCH",
  "message": "hash mismatch for my-graph--optimistic-locking — entity was modified concurrently (current: 2027b9e3bed49f5a)",
  "details": {
    "id": "my-graph--optimistic-locking",
    "current": "2027b9e3bed49f5a",
    "is_stub": false
  }
}
```

Before retrying with `details.current`, re-read the entity when your edit depended on its content — the concurrent write that moved the hash may have changed what you're editing.

**Call 2 — fresh hash, accepted:**

```json
{
  "name": "memstead_update",
  "arguments": {
    "id": "my-graph--optimistic-locking",
    "expected_hash": "2027b9e3bed49f5a",
    "sections": { "significance": "The engine uses this token on every memstead_update — pass the _hash from your last read as expected_hash." }
  }
}
```

```json
{
  "id": "my-graph--optimistic-locking",
  "title": "Optimistic locking",
  "_hash": "ea7c45d663f67f89",
  "_mem_schema": "default@1.3.0",
  "modified_date": "2026-07-02T21:16:17Z",
  "modified_sections": { "replaced": ["significance"] },
  "modified_metadata": {},
  "write_id": "000000000000000018be9596cf886a800000000000000000",
  "durable": true,
  "orphan_stubs_removed": [],
  "warnings": []
}
```

The response's `_hash` is the *new* token — chain it into your next mutation without a re-read.

## Recipe 5 — typed edges: the vocabulary is closed, the refusal is the lookup

In a `strict`-mode schema only declared relationship types are legal. Guess wrong and the refusal enumerates the whole legal vocabulary — no separate lookup call needed.

`memstead_relate` takes a `relations` array of operation objects, applied atomically — a single edge is a list of one, and one failing entry refuses the whole list. A list is judged as one write: to point an edge elsewhere that the schema both requires and limits, send the removal and the replacement in one list, in either order (`memstead batch-relate` on the command line, on either workspace shape).

**Call 1 — refused** (`RELATES_TO` is not in the default schema's vocabulary):

```json
{
  "name": "memstead_relate",
  "arguments": {
    "relations": [
      {
        "from": "my-graph--optimistic-locking",
        "rel_type": "RELATES_TO",
        "to": "my-graph--idempotency"
      }
    ]
  }
}
```

```json
{
  "code": "INVALID_REL_TYPE",
  "details": {
    "allowed": [
      { "name": "AGREES_WITH", "when_to_use": null },
      { "name": "BLOCKS", "when_to_use": null },
      { "name": "CAUSED", "when_to_use": null },
      { "name": "DEPENDS_ON", "when_to_use": "Logical dependency where removing the target breaks the source. Not hierarchy (use PART_OF)." },
      { "name": "IMPLEMENTS", "when_to_use": "Concrete implementations pointing at the abstract spec they satisfy." },
      "… 32 more …"
    ]
  }
}
```

**Call 2 — corrected** (a declared type that fits the semantics):

```json
{
  "name": "memstead_relate",
  "arguments": {
    "relations": [
      {
        "from": "my-graph--retry",
        "rel_type": "DEPENDS_ON",
        "to": "my-graph--idempotency"
      }
    ]
  }
}
```

```json
{
  "results": [
    {
      "from": "my-graph--retry",
      "to": "my-graph--idempotency",
      "rel_type": "DEPENDS_ON",
      "action": "added",
      "source": "explicit",
      "_hash": "f559cb6a71019a85"
    }
  ],
  "write_id": "000000000000000018be959d068d4dd80000000000000000",
  "warnings": [],
  "orphan_stubs_removed": [],
  "_mem_schema": "default@1.3.0",
  "durable": true
}
```

Two notes on edges: each `results[]` entry's `_hash` is that source entity's new lock token (relating rewrote its Relationships section) — with a longer `relations` list the whole batch lands all-or-nothing in one write per touched mem, and one failing entry refuses everything (larger lists report every failure under `BATCH_REFUSED`). And `REFERENCES` is `manual_authoring: forbidden` — it's emitted automatically from `[[wiki-links]]` in section bodies; write the link, not the edge.

## Deleting: buried on a mem with history, final on a folder mem

`memstead_delete` takes the entity's `_hash` as `expected_hash`, like an update. What it leaves depends on the storage, and the response's `buried` says which.

On a git-branch mem (the mems a mem-repo holds) the delete **buries**. The entity leaves the front with its edges, and a record keeps its id addressable: `memstead_entity` on the id returns the last body from history with a `_buried` block, `memstead_search` finds it with `include_buried: true` (matched on title, type and one line of summary; each hit then carries `layer`), and a `memstead_create` under the same title brings it back and answers with the warning `BURIED_ID_ADOPTED`. Until then the id takes no update, rename, retype or outgoing edge: `ENTITY_BURIED`. An edge you add *to* a buried entity lands and warns `EDGE_TARGET_BURIED`.

When one entity replaces others (you condensed three notes into one, or a newer entity already says what an older one said), write the replacing entity first and name it on each delete: `successors: ["<id>"]` over MCP, `--successor <id>` on the CLI, each a live entity of the same mem. The burial record keeps them. A later reader who lands on the buried id sees them in the `_buried` block (`successors`), and where a successor was itself buried later, `live_end` names the live entities the line leads to and `ends_buried` those it stops at; a buried search hit carries `successors` too. A successor that does not exist, is buried, lies in another mem or is the entity itself refuses the delete with `INVALID_SUCCESSOR`, each named under `details.refused` with its reason, and nothing is deleted.

On a folder mem (the one `memstead quickstart` creates, and any folder mem mounted beside a mem-repo) a delete is **final**: no history stands behind the files, so nothing can be read back. There is no record a successor could stand on either, so a delete that names one refuses there (`INVALID_SUCCESSOR`, reason `nothing_buried`): say what replaces the entity in the note of the delete or in the replacing entity itself.

Either way a delete refuses with `HAS_INCOMING_REFS` while another entity in a writable mem still points at the target, and names the referrers. One exception, on a mem with history only: the target's type may declare in its schema that a cited entity is buried all the same (`burial.cited: allow`, visible on `memstead_schema`), or buried once it carries a fresh confirming check by an identity that wrote none of it (`burial.cited: check`; the refusal's `details.burial_check` then names the check kind and its standing). The citing entities are not rewritten, their edges resolve to the buried entity, and the delete response lists them under `cited_by`. The [Glossary](../../glossary/#burial) defines the terms.

## Where the reference takes over

Parameter schemas, every error code with its recovery payload, token-budget and chunking behaviour, warnings contracts: [MCP tools](../../reference/mcp/) and the [Error Code Index](../../reference/errors/). For the concepts behind the vocabulary — mem, schema, entity, mount — the [Glossary](../../glossary/) is normative.
