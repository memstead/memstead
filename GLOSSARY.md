# Glossary

This glossary uses Memstead's **technical register** — the vocabulary that appears in code, MCP tools, schemas, and engine documentation. For the **conceptual register** that frames what Memstead does for end users ("knowledge graph", "planning graph", and similar modal slices), see [VISION.md](VISION.md).

Definitions are normative. Where existing code or docs use different words, they should converge on this file, not the other way around.

Each entry has two parts:

- **Definition** — what the term is, with key properties.
- **Rationale** — why these exact words, what previous misuse this corrects.

---

## Mem

### Definition

> A named, schema-pinned markdown entity graph about exactly one chosen subject — a **typed model of that subject**.

The model's modal flavour (knowledge / planning / inquiry / spec / hybrid) follows from the pinned schema. Mutations are typed and pass exclusively through the engine, leaving append-only structured provenance.

**Lifeforms.** One noun, two states — the live form and the `.mem` file are the same mem, never two kinds of thing (the crate/`.crate`, gem/`.gem` precedent). **Seal** is the verb for producing the sealed form; no second noun is coined for either state.

- **Open** (a *live mem*) — mounted in a workspace, writable. Realised via two [storage backends](#storage-backend): **folder** (a directory on disk — either a subfolder under a multi-mem workspace, or the workspace root itself in the collapsed single-mem form) or **git-branch** (a named branch inside a mem-repo gitdir).
- **Sealed** (a *`.mem` file*) — immutable, content-addressed, publishable to a Memstead registry and transportable as a single file.

**Role.** Atomic unit for [mount](#mount), schema-pin, cross-mem permissions, and registry distribution.

**Granularity (normative).** A mem is the packaged unit — a whole typed model, sized for 1,000–5,000 entities. An [entity](#entity) is never called a mem. This rule defends against the agent-memory reading ("a memory" = one stored fact, as in RAG stores): a Memstead mem is the model, not one of its facts.

**Subject-discipline.** Editorial — ad-hoc scratch mems like `exec-*` are a documented exception whose subject is the session itself.

**Sizing.** A mem is sized for one coherent subject — **1,000–5,000 entities by design**. Beyond ~10,000, the subject discipline usually means: split into sub-mems connected by cross-mem edges. The engine does not hard-cap; operators are nudged toward sub-division. Reasons the cap exists in practice:

- **Subject coherence** — a "subject" with 50k entities is usually three subjects in one bucket.
- **Agent navigation** — agents generate workspace-overviews, walk communities, and reason about structure. At 1k–5k they hold the whole picture; at 100k+ every operation degrades to "subset selection first".
- **Load cost**: measured, and linear. The [sizing curve](https://github.com/memstead/memstead/blob/main/docs/sizing-curve.md) finds workspace load linear in the entity count, validation at boot included, with community detection and the search-index rebuild invisible next to it. A larger mem pays proportionally more on every cold command (about a quarter of a second at 5,000 entities on the measuring machine), not a non-linear penalty.
- **MCP response shapes** — list-returning tools (`memstead_search`, `memstead_overview`) become hostile to agents without aggressive pagination.

For larger corpora the model is **many small mems, federated** rather than one giant mem — see [VISION.md](VISION.md#mem-scaling-many-small-federated)'s tier model (Working Mem for active read/write; Indexed Mem for million-scale read-only query, planned).

### Rationale

The definition separates four things the codebase historically conflated: the *logical collection* (mem), the *storage form* (folder / branch / archive), the *modal flavour* (knowledge / planning / spec / …), and the *mount granularity* (a mem-repo gitdir contains N mems).

Three constraints earn their place in the definition by code-verification:

- **"schema-pinned"** (not "-bound") because `MemConfig.schema: SchemaRef` is a versioned reference lock, not a generic binding. Same verb the next sentence uses ("from the pinned schema") — consistency.
- **"entity graph"** (not "corpus") because typed relationships are first-class: schema-validated vocabulary, traversal, community detection. "Corpus" understates the graph layer.
- **"Mutations are typed and pass exclusively through the engine, with append-only structured provenance"** — without this clause, a mem is indistinguishable from a raw markdown folder. The AGENTS.md rule against direct `.md` edits is not a stylistic convention; it is a definitional property.

Pinning the metaphor to the sealed form (`.mem` registry archive) is what makes "mem" the right word: a sealed archive is exactly a content-addressed subject capsule. Open mems are the same kind of thing in a writable state.

---

## Workspace

### Definition

> A named runtime context that lists a set of mem mounts and the policy that governs them collectively.

The workspace is persisted in a single configuration file at the workspace root. The engine boots one workspace per process; every Claude Code session, MCP server invocation, or CLI command operates against that workspace's mount set.

**Contents.**

- **Workspace metadata** — name, description, format version.
- **Mem mounts** — which mems the workspace mounts, where each is sourced from (folder path, branch reference inside a mem-repo, `.mem` archive), and how each is attached (read / write, eager / lazy, cross-linkable / isolated).
- **Cross-mem permissions** — the directed allowlist for wikilinks between mounted mems.
- **Workspace-level policy** — mutation requirements (mandatory notes, expected-hash discipline), drift behaviour, mem lifecycle allowlists, plugin hooks.
- **Pipeline configuration** — one versioned binding per pipeline, sources inline; persisted centrally.

Schema definitions and per-mem configs are **not** workspace-level — they live with each mount's [storage backend](#storage-backend). The workspace just mounts backends and dispatches schema resolution through them in a fixed order (local → built-in → registry). See [Schema](#schema).

**Role.** Atomic unit for engine boot. Defines the visible mem universe for any agent or CLI invocation operating against this workspace.

### Rationale

The definition separates "workspace" from three concepts historical code conflated it with:

- **Workspace ≠ folder.** A workspace may carry zero, one, or many mem mounts. The single-mem collapsed-folder layout is one configuration of the workspace store, not its definition.
- **Workspace ≠ git repository.** A workspace mounts mems; each mount references a storage backend (folder, git-branch, or archive). A mem-repo is one possible target for git-branch mounts — the same workspace may carry folder-backed mounts alongside it.
- **Workspace ≠ mem.** A mem exists independent of any workspace; any workspace may mount it under its own capability and policy. The single-mem case where workspace and mem collapse to the same folder is a degenerate configuration, not the definition.

---

## Graph

### Definition

> The live, mutable form of typed models in a workspace, at any compositional level.

At its smallest, one mem's content (a mem-graph — homogeneous: one subject, one schema). At its largest, a workspace's full mosaic — every mounted mem-graph united by their cross-mem edges (a workspace-graph — heterogeneous: multi-subject, multi-schema). A graph at one compositional level is built from graphs at smaller levels; the union is itself a graph in the mathematical sense.

**Compositional levels.**

- **Mem-graph** — the content of one [mem](#mem). Homogeneous (one schema, one subject); bounded; no cross-mem edges of its own — cross-mem edges live at the workspace level.
- **Workspace-graph** — every mounted mem-graph plus the cross-mem edges among them. Heterogeneous (multi-schema, multi-subject); the structure a user sees when working in a [workspace](#workspace).

**Role.** The **descriptive** word for the structure a mem contains (and for the workspace-level composite) — never a second name for the unit. The thing you mount, seal, publish, and install is a [mem](#mem); *"a mem is a typed graph of entities"* is the canonical sentence: *graph* describes the shape, *mem* names the unit. When a user says *"graph"*, the level of composition is settled by context — solo subject means mem-graph; multi-subject project means workspace-graph. Both are correct uses of "graph".

### Rationale

Memstead once carried two names for the live unit — a technical noun and "graph" as the prose word bolted alongside it. That split *was* the confusion: two names for one live thing, plus the file extension drifting in as a third. The unit-noun cut settled it — **mem** is the only name for the unit, and *graph* survives strictly as description.

Three things this entry keeps clear:

- **Recursion is a feature, not a problem.** A union of typed sub-graphs with cross-edges is itself a graph — that is the mathematical definition, not a fudge. *"Graph"* therefore works at the mem-level and the workspace-level without needing different words. The same recursion is why *graph* cannot be the unit's name: the workspace-level composite is also a graph, so "graph" as a proper noun would be ambiguous exactly where the unit noun must be countable.
- **Graph is descriptive; mem is the noun.** *"My project graph"* is fine prose — it describes the structure the project's mems compose. The moment the sentence counts, mounts, seals, publishes, or installs the thing, the word is *mem*.
- **"Sub-graph", "area", or "part" disambiguate when needed.** *"My project graph has three sub-graphs: engine, plugin, registry"* works in technical writing; *"three areas"* often reads more naturally in casual speech. Both refer to mem-graphs from the user's prose perspective.

---

## Mount

### Definition

> The act of making one mem — together with its schema and capabilities — available to a running engine. Also the resulting record in the engine's mount registry.

One mount = one mem. If five mems live in the same mem-repo gitdir, that is five mount operations producing five mount records — the shared gitdir is an implementation detail of how the engine reuses a backend handle, not part of the mount concept.

**Properties of a mount.**

- **Mem** — the named subject corpus being made available.
- **Storage** — where the mem's bytes physically live: folder path, branch reference inside a git repository, or archive file.
- **Capability** — read or write.
- **Lifecycle** — eager (loaded at engine start) or lazy (loaded on first access).
- **Cross-linkable** — whether other mounts in the same workspace may reference entities in this one via wikilinks.

**Interfaces that issue mounts.**

- **Rust API** — the most primitive form. The caller passes a list of mount records to the engine constructor directly; in-process embedders use this.
- **CLI** (`memstead`) — reads a [workspace store](#workspace-store) on startup, recovers the mount list, and issues the mount calls against the engine.
- **MCP server** (`memstead-mcp`) — same pattern as the CLI; reads a workspace store, issues mounts, then exposes the running engine over the MCP protocol.

### Rationale

The definition is operations-first. Mount is the verb of making a mem available; the mount record is the noun of the resulting registry entry. Both are per-mem.

Two pitfalls this avoids:

- **"Mount = storage container" is structurally wrong.** An earlier `mem_repo_mounts` helper defined a `Mount` Rust type that wrapped a gitdir handle — one such type per mem-repo, surfacing N mems. That was an implementation helper for sharing a gitdir connection across multiple per-mem mounts, not the conceptual mount; it has since been deleted, with shared gitdir reuse handled inside the git-branch backend itself. The user-facing operation is *"mount this mem with these capabilities"*, not *"mount this gitdir and hope each branch inherits sensible defaults"*.
- **Per-mem capabilities don't need a nested override layer.** If five mems sit in one mem-repo and one of them is read-only while the rest are write, the per-mem mount record is the natural place. A storage-container-level mount would need a sub-property *mem-overrides* — which is just per-mem mounts pretending to be subordinate config.

---

## Workspace store

### Definition

> The persisted form of a workspace's configuration — a logical data structure containing the mount list, the cross-mem permission table, the workspace-level policy, and the workspace-level pipeline configuration. How it reaches durable storage is the responsibility of a replaceable persistence adapter.

The workspace store is logical, not physical. Its content is fixed; the form on disk is an adapter's choice. The store does **not** carry schema definitions or per-mem configs — those live with the [storage backend](#storage-backend) that holds each mem's content, and travel with it (a cloned mem-repo carries its schemas in the same gitdir; a folder workspace carries them in its own `.memstead/`).

**Contents.**

- **Workspace metadata** — name, description, format version.
- **Mount list** — one entry per mounted mem, each carrying the mem's storage reference and attachment properties (capability, lifecycle, cross-linkable). The schema pin lives in per-mem config in the storage backend, not in the mount entry.
- **Cross-mem permissions** — directed allowlist for wikilinks between mounted mems.
- **Workspace-level policy** — mutation requirements (mandatory notes, expected-hash discipline), drift behaviour, mem lifecycle allowlists, plugin hooks.
- **Pipeline configuration** — one versioned binding per pipeline (sources inline). Per-mem records, persisted centrally because they change with workspace lifecycle, not with mem content.

**Role.**

- **Required** by the CLI (`memstead`) and MCP server (`memstead-mcp`) — they consult the workspace store through their configured persistence adapter on every invocation to recover the workspace configuration before issuing mount calls against the engine.
- **Not required** by direct engine API consumers (in-process embedders of the Rust crates) — they construct workspace configuration in memory and pass it to the engine constructor without persisting anything. No adapter involved.

**Persistence adapters.**

- **File adapter** (the default) — distributes the store across files under a single `.memstead/` umbrella at the workspace root:

  ```
  <workspace>/
  ├── .memstead/
  │   ├── workspace.toml        ← operator config (rules, permissions, policy, plugin hooks)
  │   ├── state/mounts.json     ← engine-managed mount records
  │   └── projections/          ← pipeline configs: one versioned binding per pipeline
  │                               (sources inline; declaration + operations)
  ├── <mem folders or storage containers like mem-repo/>
  └── ...
  ```

  Two halves of the store live in separate files: `workspace.toml` carries operator-curated config (mem management rules, cross-mem permissions, mutation policy, plugin hooks); `state/mounts.json` carries engine-managed mount records. The split mirrors two different update frequencies and two different authors — operator edits rules rarely (via `memstead workspace allow-create / grant-cross-link / set-mutations / show`; hand-editing is the fallback for batch edits and `[plugin.*]` sections the CLI does not own); engine writes mount records whenever a mem is mounted or unmounted (`memstead mem init`, `mem mount`, `mem unregister`, `install` and their kin). Keeping them separate avoids merge-conflicts between operator intent and agent state mutations.

  Pipeline configs sit alongside as the `projections/` directory under `.memstead/`.

- **Alternative adapters** (potential, not implemented) — single-file (TOML or JSON; conflates operator-config and engine-state and is therefore discouraged for shared workspaces), SQLite-backed (separate tables for config and state, atomic mount mutations), remote-service-backed, encrypted store, in-memory test fixture. The engine API is adapter-agnostic; new adapters do not change engine behaviour, only the source from which configuration is materialized.

### Rationale

Three reasons to define the workspace store as logical content with a swappable persistence adapter, rather than as one specific file format:

- **Storage form is an implementation choice, not a definitional one.** What the workspace store conceptually contains is fixed. How those contents reach disk is a per-deployment concern. Pinning the definition to "a TOML file" or "a SQLite file" would conflate the two.
- **Configuration is one coherent whole.** The workspace's operator-edited `.memstead/workspace.toml`, the engine-managed `.memstead/state/mounts.json`, the per-mem `.memstead/config.json` (or `.memstead/mems/<mem>/config.json` in multi-mem layouts), and the pipeline directories under `.memstead/` are all expressions of the same logical entity, behind a single persistence adapter.
- **"Store" not "database".** Database implies SQL, indexes, joins, transactions — none of which the concept needs. Store carries the same logical-vs-physical split without that semantic baggage.

**Schemas and per-mem configs are not in the workspace store.** They live with the storage backend that holds each mem's content. This is what keeps a mem-repo (or a folder mem, or an archive) self-contained — clone or copy it, get the mems *and* their schemas and configs. The workspace store is the layer that mounts storage backends; the storage backends own their own per-mem metadata.

---

## Storage backend

### Definition

> The mechanism that holds one mem's bytes — folder of files, branch of a git repository, or `.mem` archive.

A storage backend is referenced per [mount](#mount), not per workspace. Multiple mounts may reference the same underlying resource (e.g. several mounts each pointing at one branch inside a shared mem-repo gitdir); the engine pools shared handles internally, but the conceptual storage backend reference is per-mount.

**Three sibling kinds.**

| Kind | Where bytes live | Writable | History | Mem lifeform |
|---|---|---|---|---|
| **Folder** | A directory on disk containing `.md` entity files plus a per-mem provenance log (today: `.memstead/changes.jsonl`) | yes | no | open |
| **Git-branch** | A named branch inside a `mem-repo/.git/`; entity bytes are git blobs, provenance lives in commit-message trailers | yes | yes (full git log per mem) | open |
| **Archive** | A `.mem` zip file — immutable, content-addressed. Source: locally exported, registry-downloaded, or otherwise materialized | no (sealed) | no | sealed |

**Per-backend schema and per-mem config storage.**

Each backend carries its own [schemas](#schema) and per-mem configs in a parallel layout — schemas live with the storage that holds the mems pinning them.

| Backend | Mem content | Per-mem config | Schemas |
|---|---|---|---|
| **Folder** (multi-mem) | `<workspace>/<mem>/*.md` | `<workspace>/.memstead/mems/<mem>/config.json` | `<workspace>/.memstead/schemas/<name>@<version>/` |
| **Folder** (collapsed single-mem) | `<workspace>/*.md` (workspace root IS the mem) | `<workspace>/.memstead/config.json` | `<workspace>/.memstead/schemas/<name>@<version>/` |
| **Git-branch** | `refs/heads/<mem>` tree | `__MEMSTEAD:mems/<mem>/config.json` | `__MEMSTEAD:schemas/<name>@<version>/` |
| **Archive** | inside `.mem` zip | inside `.mem` zip | inside `.mem` zip |

The git-branch backend's single `__MEMSTEAD` ref carries both schema YAMLs and per-mem configs — one ref, parallel structure with the folder backend's `.memstead/` directory. (It replaced an earlier split into two orphan refs, `__SCHEMAS` for schema YAMLs and `__SYSTEM` for per-mem configs; legacy repos are migrated onto the unified ref.)

The folder backend supports two operator layouts: **multi-mem** (the workspace root is a container; each mem is a subfolder) and **collapsed single-mem** (the workspace IS the one mem; config at root, no `mems/` subfolder). The collapsed form is detected by `.memstead/config.json` at workspace root instead of `.memstead/mems/<name>/config.json` entries.

**Per-mount git-repo (git-branch backend only).**

A git-branch mount's `repo` field is per-mount. Multiple mounts in the same workspace may target the same git-repo (default convention: one `mem-repo/` per workspace, all branches inside) or different repos (e.g. private `planning-repo/` separate from public `mem-repo/`). The workspace store binds them; cross-mem edges resolve through the workspace, not through git. Trade-offs of the multi-repo variant:

- **Cross-mount mutations are not atomic across separate gitdirs.** A refactor that touches two mems in different repos produces two commits that can fail independently. Best-effort semantics with repair-on-next-read replaces single-commit atomicity.
- **Operator overhead multiplies.** Clone / pull / push runs once per repo; sync responsibilities scale with repo count.
- **Workspace portability requires path discipline.** Absolute or external `repo` paths in `state/mounts.json` break on workspace-clone; relative-to-workspace paths or a known shared parent directory keep portability. Installed read-only mems need no discipline of their own: the roster records them by their content-addressed archive name (a `cached-archive` entry), which resolves against each machine's own archive cache.

Default convention: one git-repo per workspace, multi-repo only when the operator has a concrete reason (different sharing model, different visibility, different sync target).

**Capabilities follow from kind.**

- **Folder** and **git-branch** are open backends; mounts using them may carry either `read` or `write` capability.
- **Archive** is sealed; mounts using it always carry `read` capability — write semantics are not defined for content-addressed archives.

**Backend differentiators: where folder deliberately stops short.**

The folder backend is intentionally simple: it carries entity files and per-mem config, nothing more. Two capabilities that the git-branch backend carries in full and the folder backend only in part:

- **Drift detection sees engine writes only.** Git-branch tracks each mem's HEAD SHA; when a sibling writer advances it, the engine emits `MEM_RELOADED` and auto-reloads. Folder derives the same signal from its append-only change log (`MemBackend::current_head` returns the last entry's timestamp, or a marker of its own while a commit that was cut off waits to be completed): every engine mutation, from this process or a sibling's, appends an entry, so a sibling engine's write triggers the same reload and `MEM_RELOADED`. A commit that a crash or an IO error cut off is completed by that reload, which then also carries `INTERRUPTED_COMMIT_COMPLETED`. A change that bypasses the engine (a hand edit, a file-sync service such as iCloud or Dropbox) appends nothing and stays unseen until the next engine write, an explicit reload or a restart; a mem the engine has never written has no change log and no signal.
- **Change history.** Git-branch carries the full git log per mem; the folder backend keeps only an append-only sidecar log — see [Provenance](#provenance--mutation-log) for the per-backend shapes and the trade-off.

The product position: **folder = simple, single-context notes. Git-branch = multi-actor, history-bearing knowledge.** Anyone who needs audit trails, multi-process safety, or drift detection beyond the engine's own writes chooses git-branch. The folder backend is not "git-branch lite" — it is a distinct affordance for users who want their mem to be a plain directory of markdown.

### Rationale

The three kinds map directly to a [mem's](#mem) two lifeforms: folder and git-branch are the open lifeform's two realizations; archive is the sealed lifeform. There are no other lifeforms — if a fourth backend kind appears later (e.g. registry-auto-refreshed archive), it composes existing kinds rather than introducing a new lifeform.

Two pitfalls this avoids:

- **Conflating "storage backend" with "the workspace itself".** The `memstead-git-branch` crate hosts the git-branch backend and nothing more — a sibling to the folder backend and the archive backend. The workspace concept lives above the backends, not inside any one of them.
- **Conflating capability-by-mount with capability-by-backend.** A folder backend can be mounted read-only (a workspace's choice); an archive can only be read (an intrinsic property of content-addressed sealed bytes). Splitting *kind* from *capability* keeps error envelopes and mount semantics consistent — a write attempt against an archive fails at a different layer than a write attempt against a read-only-mounted folder.

---

## Schema

### Definition

> The type vocabulary that constrains a mem's content — what entity types exist, what sections each type has, which sections are required, what relationship types are allowed, what metadata fields are valid.

A schema is the contract that makes a mem a *typed* model rather than a raw markdown collection. Entities in a schema-pinned mem must conform to one of the schema's declared types; mutations are validated at the engine boundary against the schema's section, metadata, and relationship rules, and are refused where they would grow the mem past a limit the schema declares.

**Three roles the term plays.**

- **Schema definition** — the actual type vocabulary, expressed as YAML files (today: `schema.yaml` plus per-type files). Declares types, their sections, metadata fields, relationship vocabulary, write rules. Versioned. The distributable folder form is a **schema package**: the YAML files plus README, optionally carrying a `mem-template.json` (a per-mem config starter consumed client-side at mem creation).
- **Schema pin** — a [mem's](#mem) reference to one specific schema definition: a `name@version` string (e.g. `software@0.1.0`). Stored in the mem's per-mem config inside its [storage backend](#storage-backend).
- **Schema registry** — the resolution mechanism that turns a pin into a definition at engine startup. Consults three sources in order — local storage, built-in, registry — and returns the first match.

**Sources of schema definitions, in resolution order.**

1. **Local storage** — schemas carried by the same storage backend as the mem that pins them:
   - **Git-branch backend** — `__MEMSTEAD:schemas/<name>@<version>/` on the `__MEMSTEAD` ref in the same gitdir.
   - **Folder backend** — `<workspace>/.memstead/schemas/<name>@<version>/` (or `<mem>/.memstead/schemas/<name>@<version>/` for the collapsed single-mem form).
   - **Archive backend** — `schemas/<name>@<version>/` inside the `.mem` zip.
2. **Built-in** — schemas compiled into the engine binary, available on every install (`default` plus the bundled schema packages `software`, `planning`, `project`, `ingest`, `engineering`, `obligation`, each in every generation the engine ships). Used when no local match. Works offline by definition.
3. **Registry** — schemas served by a Memstead registry, fetched on demand and cached locally. Reserved slot; not implemented yet — the third source is diagnostic-only today, with no download path.

**Authoring.**

Schemas are authored where they live — in the storage backend that holds the mems pinning them. A schema added to a git-branch backend's `__MEMSTEAD:schemas/` is authored by committing to that ref. A schema added to a folder backend's `.memstead/schemas/` is authored by writing to that directory. Sealed archives embed their schema at seal time, frozen for transport.

Multiple mems sharing a storage backend (e.g. five mems as five branches in one mem-repo) share schemas at the backend's scope — one copy serves all of them.

### Rationale

Three confusions this entry resolves:

- **"Schema" without qualifier is ambiguous.** Code, docs, and conversation use the bare word for whichever role is contextually relevant — often without distinguishing definition (the YAML), pin (the reference), and registry (the resolver). Naming the roles separately fixes that.
- **Schemas live with their storage.** A mem's schema travels with the storage backend that holds the mem. A cloned mem-repo carries its schemas in the same gitdir; a folder workspace copied to a USB stick carries them under its own `.memstead/`; an archive embeds them in the zip. The workspace store does not host schemas — the workspace is the layer that mounts storage backends, not the layer that owns schema definitions.
- **Resolution-order is fixed and not arbitrary.** Local storage wins so a mem is self-resolvable from its own backend. Built-in is the fallback for shipping defaults (`default@1.3.0` works without network or local authoring). Registry is the third-source fallback for pins neither local nor built-in carries. The order is hard-coded; workspaces do not customise it.

---

## Cross-mem edge

### Definition

> A relationship between an entity in one mounted mem and an entity in another mounted mem of the same workspace.

Encoded as a wikilink in the source entity's markdown: `[[target-mem:target-slug]]`. The target mem is named by the workspace's mount; resolution is workspace-level — the source mem has no knowledge of the target mem's contents.

Within-mem wikilinks (`[[slug]]`) resolve inside the source mem and are **not** cross-mem edges. Cross-mem edges always cross the mem boundary.

**Properties.**

- **Source entity** — lives in a mem mounted in the workspace.
- **Target entity** — lives in another mem mounted in the same workspace, identified by `mem-name:slug`. The target mem's storage backend (folder, git-branch, archive) is irrelevant to the edge.
- **Permission** — every cross-mem edge must be authorised by the workspace's cross-mem permission table. Source mem → target mem must appear in the directed allowlist; otherwise the edge is rejected at validation. Cycles are valid policy.
- **Direction** — edges are directed (one source, one target). A symmetric link requires two edges and reciprocal permission.

**Cross-workspace edges (today: Tier-3 wikilinks like `[[scope/name:slug]]`)** are cross-mem edges to a [mount](#mount) whose storage backend is an archive — typically downloaded from a Memstead registry and mounted as read-only, cross-linkable. The wikilink form is different at the surface, but the edge itself follows the same rules: permission required, target mem must be mounted, target entity must exist.

### Rationale

Two pitfalls this avoids:

- **Cross-mem edges live at the workspace layer, not the mem layer.** A mem has no knowledge of other mems — it carries entities and within-mem wikilinks only. The workspace is the layer that mounts multiple mems, knows their names, and resolves edges between them. This is why the cross-mem permission table belongs in the [workspace store](#workspace-store), not in any single mem's metadata.
- **The Tier-1 / Tier-2 / Tier-3 framing was misleading.** Some docs distinguish three tiers of wikilinks (same-mem, cross-mem-same-mem-repo, cross-repo-via-registry). Only two distinctions exist: within-mem (resolves inside the mem) and cross-mem (resolves through the workspace). The "cross-repo-via-registry" tier collapses into "cross-mem edge to an archive-backed mount" — once the archive is mounted, it is another mem in the workspace. The cross-mem permission table in the [workspace store](#workspace-store) is the single authorisation point for any edge crossing a mem boundary, regardless of the target's storage backend.

---

## Entity

### Definition

> An atomic, addressable element in a mem — a single markdown document conforming to one type from the mem's pinned schema.

An entity is the smallest unit the engine reads, writes, links, or validates. It carries a YAML frontmatter (typed metadata fields) and named sections (typed content blocks). It is referenced by an ID derived from its title and mem, and may declare outgoing relationships to other entities.

**Properties.**

- **ID** — a slug-shaped, mem-prefixed identifier of the form `<mem>--<title-slug>` (e.g. `engine--commit-provenance-trailers`). Renaming an entity changes its ID; the engine rewrites incoming wikilinks atomically as part of the rename operation.
- **Type** — declared in frontmatter; must be one of the types declared by the mem's pinned [schema](#schema).
- **Sections** — named content blocks (e.g. `## Identity`, `## Purpose`, `## Definition`, `## Rationale`). The schema declares which sections each type requires, allows, or treats as catch-all. What *creates* one is a narrow, explicit contract — see below.
- **Metadata fields** — typed key-value pairs in frontmatter (e.g. `created_date`, `tags`, `level`). The schema declares which fields each type requires, their types, and any enum constraints.
- **Outgoing relationships** — typed wikilinks to other entities, either within the mem (`[[slug]]`) or via [cross-mem edges](#cross-mem-edge) (`[[target-mem:target-slug]]`).

**Section contract.** A section is opened by an ATX heading of exactly level 2 — two `#`, one space, at least one more character — starting at **column 0**. Nothing else opens one:

- **Setext headings do not.** A line of `---` or `===` underneath text is a heading to CommonMark, but not to Memstead: it creates no section, anywhere.
- **Indented ATX headings do not.** `  ## Heading` is a heading to CommonMark; it opens no section here.
- **Code-block content never does.** Content inside *any* CommonMark code block — a backtick or tilde fence at any legal indent, inside a list item or blockquote, or a plain indented code block — is invisible to every content reader: it opens no section, registers no heading, never becomes the entity's title, and yields no wikilink. One CommonMark parser draws that boundary for the splitter, the read path, and the write-time validator alike, so what a renderer shows as code is exactly what the engine treats as code.

The contract is deliberately narrower than CommonMark's heading grammar. Widening it would change how existing entities parse for no gain; narrowing what code hides fixed real damage. Deeper headings (`### ` and below) are ordinary content within a section — the engine indexes them for search-time heading paths, but they never split one.

**Identity.** An entity is identified by its ID, not by its file path or storage location. The same entity may be encoded as a `.md` file (folder backend), a git blob (git-branch backend), or a zip entry (archive backend); identity is content plus ID, not encoding.

### Rationale

Two distinctions worth preserving:

- **Entity ≠ file.** Calling an entity a "file" leaks one encoding (folder backend) into the conceptual model. The same entity has different physical forms across the three storage backends; the entity itself is its content plus identity.
- **Entity ≠ raw markdown.** An entity is markdown *constrained by a schema* — its sections, metadata, and relationships all conform to its mem's schema pin. Without that constraint, the markdown is just text; with it, it is a typed entry in a typed model.

---

## Burial

### Definition

> What a delete does on a mem whose storage keeps history: the entity leaves the front of the mem, and a record written in the same commit keeps it addressable by the id it had.

A mem has a **front** and a **depth**. The front is what the branch tip holds: the entities every read, search, count and community works on. The depth is what the mem's history holds. A delete moves an entity from the one to the other. It destroys nothing, and it leaves an address.

**The burial record.** One row per buried entity, engine-owned, kept under `.memstead/burials/` on the mem's branch and outside every entity's content hash: the title and type the entity had, one line of its lead section, the path it lived at, the write that last held its body, when it was buried, the caller's note and identity, and the entities named as carrying its substance on. A record never holds a body.

**Successors.** A delete may name the entities that carry the buried one's substance on: live entities of the same mem (`--successor`, `successors`). The record keeps them, the read of the buried entity and a buried search hit show them, and the read follows a successor that was buried in turn through its own record: it names the live entities the line ends at (`live_end`), or says that the line ends buried (`ends_buried`). A rename of a successor is followed by the records that name it. A successor that does not exist, is buried, lies in another mem or is the entity itself refuses the delete (`INVALID_SUCCESSOR`), and so does any successor on a delete that buries nothing. The engine merges nothing and writes no prose: whoever condenses several entities into one writes that one, and names it where the others are buried.

**What a buried entity still is.**

- **Readable.** A read of the id (`memstead entity`, `memstead_entity`) returns the last body from history and says that it is buried, with the record beside it. Loading a mem reads no buried body.
- **Findable.** A search sees the front by default. With the buried layer included (`--include-buried`, `include_buried: true`) it also matches the records, on title, type and the one-line summary, and every hit names its layer. The body is not searched.
- **An edge target.** An edge from a live entity to a buried one resolves, is reported as pointing at a buried entity and is no dangling link. Adding one answers with the warning `EDGE_TARGET_BURIED`.
- **Restorable.** A create under the same title lands on the buried id, goes through the write gate like any create, removes the record in the same commit and answers with `BURIED_ID_ADOPTED`. The entity's history then covers both lives and the burial between them. The engine writes no old bytes back on its own.

**What it is not.** A buried entity is no live entity: it takes no update, rename, retype or outgoing edge and no second delete, and no other entity can be renamed onto its id (`ENTITY_BURIED`), it is in no count, distribution or community, and the edges it held left the live graph with it (they stay in its recorded body).

**A cited entity.** Whether an entity that others still cite may be buried is the schema's to say, per type (`burial.cited`). By default the delete refuses until the citations are cut (`HAS_INCOMING_REFS`). A type may allow it, or allow it on a fresh confirming check by an identity that wrote none of the entity. The citing entities are then not rewritten: their edges resolve to the buried entity, and the `vital_signs` health axis counts how much of the front cites the buried layer. An uncited entity is buried freely.

**Where there is no depth.** A folder mem and an in-memory mem hold one state and nothing behind it. A delete there is final, writes no record and says so. A sealed archive carries a reduced record (title, type, when it was buried, and the live entities its successors lead to) for each buried entity a live one still cites, and nothing of the others: an installed mem resolves an edge to a buried entity and says that the body is not carried, and deleting an entity before publishing a mem publishes nothing of it beyond what a citation already shows.

### Rationale

- **Buried ≠ deleted.** On a mem with history the bytes of a deleted entity were always still in the store. What was missing was a way to them through the engine, so removal was treated as a loss to be prevented. With an address it is a move between two layers.
- **Buried ≠ archived mem.** An archive is a whole mem sealed for distribution. A burial concerns one entity inside a live mem and stays within it.
- **A record, not a tombstone flag.** The record is data beside the entities, not a field on them: a buried entity has no file at the front to carry a flag.

---

## Subject

### Definition

> The topical focus a [mem](#mem) is *about* — what makes one mem distinct from another that pins the same [schema](#schema).

A mem has exactly one subject. The subject is editorial — not enforced by code. The mem's name and entity content together imply it; convention keeps the entities on-subject.

**Examples.** The Memstead project's own mem-repo carries three mems with the `software` schema; each has a different subject — *the engine codebase*, *the Claude Code plugin*, *the registry server* — while *the project as a whole* is a fourth mem on its own `project` schema. Same software schema, three distinct mems, because three distinct subjects.

**Boundary.**

- **Subject ≠ schema.** Schema is type vocabulary; subject is what the mem is about.
- **Subject ≠ namespace.** Namespace is identifier-scoping; subject is editorial direction.
- **Subject ≠ code-enforced.** The engine cannot judge whether an entity is on-subject; only the operator's discipline keeps the mem coherent. Ad-hoc scratch mems (`exec-*`) are documented exceptions.

### Rationale

Subject earns its own entry because it is the criterion that distinguishes mems *logically* once Schema and Storage are equal. Without it, "why is this its own mem rather than entities in some other mem?" has no principled answer.

---

## Modal flavour

### Definition

> The conceptual genre a mem inhabits — knowledge, planning, inquiry, spec, or hybrid — determined by the [schema](#schema) the mem pins.

| Flavour | Schema constrains entries to … | Mem becomes a … |
|---|---|---|
| **Knowledge** | factual claims, definitions, concepts | knowledge graph |
| **Planning** | deliberation primitives (goal, option, decision, step, risk, open_question) | planning graph |
| **Inquiry** | questions and hypotheses with evidence | inquiry graph |
| **Spec** | prescriptions (specs, requirements, contracts, constraints) | spec graph |
| **Hybrid** | a mix of the above | hybrid model |

The five flavours are **not** hard-coded in the engine. They emerge from each schema's type vocabulary. Adding a new flavour means authoring a new schema with a coherent set of types — no engine change.

**Boundary.**

- A flavour is a *read-back* of the schema choice, not an independent axis. `default` is hybrid because of the types it declares; `planning` is the planning flavour for the same reason.
- The flavours appear in user-facing prose ("create a knowledge graph", "create a spec graph"); the technical glossary uses [Mem](#mem) as the umbrella with [Schema](#schema) as the determining attribute.

### Rationale

Why the entry: in user-facing language, modal flavour is the *concrete name* a person uses when describing what their mem is. The technical register has Mem + Schema; the conceptual register has the modal slice. The two are systematically connected, and naming both keeps register-translation honest.

Why it is not its own enforcement axis: every schema design implies a flavour by what types it includes. Adding a flavour-as-attribute to the engine would be redundant — the schema already encodes it.

---

## Wikilink

### Definition

> A markdown reference to another [entity](#entity), of the form `[[id]]` or `[[mem:id]]`.

Two kinds, distinguished by whether the link crosses a mem boundary:

- **Within-mem wikilink** — `[[entity-slug]]`. Resolves inside the source entity's mem.
- **Cross-mem wikilink** — `[[target-mem:target-slug]]`. Resolves through the workspace; the target mem must be mounted in the same workspace, and a [cross-mem edge](#cross-mem-edge) permission must allow the source-target direction.

A wikilink in an entity's body carries no type. A schema that declares `alias_target_rel_type` records each body link as a relation of that type (typically `REFERENCES`); a schema without it refuses a body link that no declared relation backs (`WIKILINK_WITHOUT_RELATION`). Typed edges are written with `memstead relate` (or `memstead_relate`, or declared inside an update) and stored as entries of the entity's auto-managed `## Relationships` section, `- **DEPENDS_ON**: [[foo]]`; the schema's relationship vocabulary constrains which types are valid. There is no inline typed form: in `[[DEPENDS_ON: foo]]` the part before the colon is read as a mem name, and the write is refused (`INVALID_MEM_NAME`).

**Cross-workspace references** — pointing at mems published by other workspaces (today's `[[scope/name:slug]]` form for registry-published mems) — are not a separate wikilink kind. They are cross-mem wikilinks targeting a [mount](#mount) whose [storage backend](#storage-backend) is an archive, downloaded from a Memstead registry. Once mounted, they resolve like any other cross-mem wikilink.

### Rationale

Two clarifications this entry locks in:

- **Two kinds, not three.** Some docs distinguish three "tiers" (same-mem, cross-mem-same-mem-repo, cross-repo-via-registry). Tier-2 and Tier-3 collapse — both are cross-mem wikilinks; the difference is which storage backend the target uses.
- **Wikilinks are entity content, not workspace state.** A wikilink lives in the source entity's markdown bytes. Resolution and permission-check happen at the workspace layer at read or write time, but the link itself travels with the entity.

---

## Provenance / Mutation log

### Definition

> An append-only structured record of every mutation an entity in a mem undergoes — who, when, what, and optionally why.

Every mutation operation (`create`, `update`, `delete`, `relate`, `rename`, `retype`) produces one log entry. Entries carry:

- **Timestamp** — UTC, ISO-8601.
- **Kind** — `create` / `update` / `delete` / `relate` / `rename` / `retype`.
- **Entity** — the affected entity's ID.
- **Actor** — the surface that initiated the mutation: `agent` (MCP / chat subprocess), `cli` (memstead binary), `app` (a human-driven application embedding or fronting the engine), `external` (out-of-band), `unknown`.
- **Client** — optional name + version (e.g. `claude-code@2.1.136`), picked up from the MCP client handshake.
- **Role** and **Identity**: optional, and present only when the caller declared them (`--role author|checker|verifier` and `--identity <name>` on the CLI or the MCP server, or per MCP call). Caller-declared and unverified; the gates that require an independent checker compare identities and nothing else (under the workspace policy `[checks] independence = "owner"`, their parts before the first `/`, so one person's several keys are one party; `[checks.owners]` names the owner of an identity exactly, ahead of that rule).
- **Note** — optional free-text justification supplied by the agent.

**Realizations per storage backend.**

- **Git-branch backend** — each mutation is one git commit; provenance lives in the commit-message trailer block (`Tool:`, `Actor:`, `Client:`, and `Role:` / `Identity:` when declared). Per-mem provenance is the branch's git log.
- **Folder backend** — each mutation appends one JSON line to `.memstead/changes.jsonl`. Per-mem provenance is that file.
- **Archive backend** — sealed; no provenance writing. The archive freezes state at seal time; original provenance lives in the source backend the archive was exported from.

The data shape is the same; only the persistence form differs.

### Rationale

Why it earns a glossary entry: provenance is load-bearing in the [Mem](#mem) definition ("typed-mutated markdown entity graph … with append-only structured provenance"). Without it, a mem is indistinguishable from a markdown folder. Naming the structure makes the constraint concrete and the per-backend realizations comparable.

Why "append-only" matters: it makes auditing tractable, it makes incremental sync possible (`memstead_changes_since` MCP tool), and it commits the engine to never silently rewriting history.

Why two realizations look so different on disk: git already has commit-message provenance with rich semantics; folder backend has no equivalent, so a sidecar log is the closest analog. Both are append-only; both round-trip through the same engine API.

---

## Pipeline (one record: the binding)

### Definition

> The workspace-level mechanism that populates a mem's content from external bodies of information rather than from direct agent writes.

A pipeline is **one record**: the versioned, hash-keyed **binding** at `.memstead/projections/<mem>/<name>.json`, which alone fully defines the obligation — intent, inline sources, optional read-only reference mems, the destination mem, deny paths, coverage semantics, and its operations (`build`, `sync`, `verify`). It defines what feeds the mem and how the mem is built, measured, and maintained — a single durable relationship, with nothing detachable.

Each entry of the binding's `sources[]` is the full description of one body of information, in two halves the vocabulary still names:

- The **medium half** — *where it lives*: a `type` (codebase, filesystem, graph, git, web), a `pointer`, and an optional change-detection strategy. Passive: it does not fetch, transform, or filter; it only names what's out there.
- The **facet half** — *which part of it, engaged how*: a scope (allow / deny patterns), an optional engagement contract (verbs, tools, discipline), and an optional preparation step (content preparation over load-bearing sections, delivery unitization/ordering, codebase→code-map).

Medium and facet are **description vocabulary only** — there are no standalone medium or facet records. A source's `name` keys its per-source sync/verify state (`<mem>/<binding>/<source>#synced`).

The pipeline is **per-mem** (each mem's bindings declare their own territory) but **persisted centrally in the [workspace store](#workspace-store)** because the configuration changes with workspace lifecycle, not with mem content.

**Build, then measure and maintain.** Populating a mem is only the first half. Once a binding has built content, the engine can **verify** it — deterministically measure how faithfully the destination mem still reflects its sources (grain-classed coverage, anchor resolution, freshness), recording durable findings into an engine-owned store keyed to the binding declaration and the source head. Verify mutates no destination entity, but it is not a pure read: besides the findings store it backfills observed content hashes onto hash-less anchors, which is measurement machinery. Its one write into the mem's own config, the `#verified` freshness baseline, rides `projection verify --advance`, so a gate or a grader that verifies in order to read leaves that config byte-identical. **Sync** is the single maintenance writer — it consumes those findings and the changed-source slice through one brief an agent acts on. **Prune** proposes removing destination entities whose source is gone, presenting both sides and never overwriting a model-side edit. Every repair reaches the mem through the normal mutation surface, driven by the sync brief, not by the measurement path.

**History.** An earlier single `Scope` primitive conflated territory-selection and engagement. A four-primitive model then split territory (**Medium**), engagement (**Facet**), and obligation (Projection), with a separate **Ingest** run-config carrying a write-mode (`discovery` / `refinement` / `one-shot`), trigger, and batch size. The ingest was folded into the binding first (detached run-configs drift; `refinement`-as-writer is replaced by verify + sync). The 2026-07 consolidation then folded the standalone medium and facet records in too — the same reasons applied verbatim: the per-destination-mem store namespacing already capped their reuse at intra-mem sharing that never occurred (every live pipeline was 1:1:1), while every consumer paid for three files, cross-record reference integrity, create-ordering, and orphan cleanup. The engine reads only the single-record v2 format, with no compatibility layer: a file in a prior format is quarantined as retired and re-authored with `memstead projection init`. (The `/ingest` plugin *skill* is unrelated to the retired run-config and stays current — it is the agent-side workflow that drives a binding's `build` operation.)

The source `preparation` slot names an engine-registered preparation: the graded design (2026-08-22) gives it three flavours on text and graph mediums, content preparation (an entity's schema-declared load-bearing sections as its prepared form), delivery preparation (sub-file units in a deterministic total order), and codebase→code-map. PDF/DOCX/audio conversion is an explicit non-goal (agent-side extraction plus the raw-byte hash fallback suffice). The engine owns the **preparation registry** and consults it at two touchpoints: anchor observation asks it for an artifact's prepared form before hashing (the binding-backed verify and the standalone `verify-anchors` share that one site, so both inherit every entry), and ingest delivery asks it for a source's unit sequence (one file, many units, one total order). Four preparations ship today. `entity-load-bearing` over graph sources (touchpoint A): an entity-grain anchor hashes the stable serialization of its type's load-bearing sections (a section's `load_bearing` flag, else the required sections, else every section), so a notes-only edit keeps a dependent's anchor resolving while a load-bearing edit drifts it. `dated-entries` over path-shaped sources (touchpoint B): a file is a sequence of entries opening with an ISO date or date-time, each a delivery unit `<path>#<stamp>`, and the source's units deliver in stamp order across files, identical on every pass; a first run delivers every unit, a change run only the units that changed, at their ordered positions, and a span anchor over a unit hashes the unit rather than its file. `code-map` over path-shaped sources (touchpoint A): a scoped file's prepared form is its interface digest (imports, exports, declarations and signatures; comments, formatting and bodies invisible; heuristic, by language family), and a tree anchor's is the code map of every scoped file under it, so an anchor on code drifts when an interface changes and stays quiet when only an implementation does. `quoted-phrase` over the text-bearing grains `span`, `url` and `entity` (touchpoint A): the artifact `<path-or-url-or-entity>#<phrase>` addresses the occurrence of a literal phrase, and its prepared form is the phrase itself, so the anchor resolves while the text still says those words and reads orphaned once they are gone, whatever else changed around them. The `tree` grain has a prepared form only under `code-map`; elsewhere a tree anchor is recorded but unhashed and resolves `recheck` (the stated remainder). The `url` grain acquires its prepared form the same way path grains do, over the content its observer supplies at write time (the anchor's `content`), and defaults to `hash_stability: unstable`; set `hash_stability: stable` on an immutable document so a changed hash reads as drift. The engine never fetches: a url row is re-adjudicated from observer-supplied observations (`memstead verify-anchors --observations`), each recorded on the row as `last_observed` (anchors sidecar version 2) so every anchor surface can say how long the row has gone unobserved. Every edit path refuses an identifier the registry does not know (`PreparationUnsupported`, naming the registered set); a record that acquired one another way (a hand edit) is accepted at rest and refused when a run would consume it: the brief reports `Ingest "<binding>" is unsupported: source "<name>" declares preparation "<step>", which is not in this engine's preparation registry (registered: …). Skipping.` and exits 0. Nothing silently half-runs. `PREPARATION_IMPL_VERSION` (bumped once per landed or changed implementation) is hashed into every binding's `hash(D)`, so landing or changing an implementation supersedes every prior finding by construction.

### Rationale

Why the pipeline lives at workspace level even though its declarations are per-mem: cross-mem references inside bindings benefit from a central store; mem content (entities) lives in the storage backend, mem configuration lives in the workspace store. Same mem, two persistence layers.

Why one record: fidelity accounting needs one object to key on. `hash(D)` invalidates cleanly when the declaration changes, the `#synced` / `#verified` baselines attach to the very object they measure, and there is no half-configured state left to be in — no detached run-config to drift, no declared-but-never-runnable dead end, no dangling cross-record reference to police. The medium/facet split survives as the two halves of a source *description* because the distinction is real (where it lives vs. which part of it); it stopped being a record boundary because nothing ever shared the records across bindings — the store's per-mem namespacing structurally capped the reuse the normalization existed to enable.

## The two `.well-known` manifests

### Definition

Memstead publishes two different `.well-known/` files whose names invite confusion — cite the right one for the job:

- **`.well-known/memstead-publishing.json`** — the **registry publisher proof** for domain-authority publishing. You generate a signing key for a domain you control (`memstead domain keygen`, a command of the operator's build: it is compiled only with the CLI crate's `registry-ops` Cargo feature, not in the installed binary), host this manifest on that domain, and `memstead publish --scope <domain>:<handle>` signs each publish against it; the registry fetches the manifest fresh and verifies the signature. It lives on *your* domain.
- **`.well-known/memstead-authority.json`** — the **agent-discovery manifest** served by a Memstead deployment itself: it tells an arriving agent where the deployment's MCP and read surfaces are. It lives on the *serving* site.

### Rationale

The names are one word apart and both sit under `.well-known/`, so briefs and docs have mis-cited one for the other. The rule of thumb: **publishing** proves *who you are* to the registry (publisher-side); **authority** tells agents *what is served here* (deployment-side). If you are writing installation or publishing instructions, you almost always mean `memstead-publishing.json`.
