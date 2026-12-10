---
title: Author a schema
description: "Scaffold a custom schema with memstead schema new, validate and install it, and pin a mem to it — no hand-copied YAML."
sidebar:
  order: 3
---

A [schema](../../glossary/#schema) is what makes a mem *typed*: it declares the entity types, the sections each type must carry, the metadata fields, and the relationship vocabulary — and the engine enforces all of it on every write. The built-in `default` schema is a general-purpose starting point; the moment your domain has its own vocabulary, author your own — or fork a closer built-in. For document-and-deadline domains (contracts, compliance, permits, grants, maintenance), start from `obligation` — the first non-software built-in: dated duties with stated consequences, the agreements they arise from, the parties they bind, and the decisions taken over them, with the `due:` axis wired so `memstead due` answers "what is due next". Nothing in it names a domain; it is deliberately a fork target. A built-in installs sealed, so a plain copy of it does not validate as a package you author: `memstead schema obligation` prints the package README followed by the steps that do (install, copy, remove the seal marker `schema-format.json`, set your own `name:` and `version:`, `memstead schema migrate --write`, validate). The same steps follow the README of every built-in.

This guide takes you from a working workspace (see [Getting started](../../guides/getting-started/)) to a mem pinned to a custom schema. You never hand-copy YAML — `memstead schema new` scaffolds a valid package, and the whole remaining flow is the commands it prints.

## 1. Scaffold the package

From inside your workspace (this walkthrough uses a workspace/mem named `recipes`):

```bash
memstead schema new cookbook
```

```text
# Schema package scaffolded

`cookbook@0.1.0` at `cookbook` (schema.yaml + types/note.yaml, one commented example type).

Edit the package, then:

1. `memstead schema validate cookbook`
2. `memstead schema install cookbook`
3. `memstead delete recipes--welcome-to-memstead` — the quickstart seed — the pin below switches atomically only when every entity conforms to the new schema
4. `memstead mem set-schema recipes cookbook@0.1.0`
```

The scaffold is a complete schema package — one folder, two files:

- **`cookbook/schema.yaml`** — the manifest: name, version, description, the `types:` roster, the relationship vocabulary (`strict` mode with `PART_OF`, `RELATES_TO`, `REFERENCES`, and the required `_default` fallback), and `alias_target_rel_type: REFERENCES` so body wiki-links auto-emit edges.
- **`cookbook/types/note.yaml`** — one commented example type: a required `summary` section, an optional catch-all `details` section, one required and one optional metadata field, search weights, and `write_rules` guidance served to agents.

Every line carries a comment explaining what to change. The scaffold validates clean *unmodified* — you can run the printed follow-up first and shape the schema afterwards. In the type file, a key marked `REQUIRED` must stay: `schema validate` refuses a type without it. That covers the type's own `write_rules` (it may be an empty list) and one section carrying `catch_all: true`, besides `name`, `description`, `when_to_use`, `sections`, `metadata_fields`, the search weights, `hierarchy_relationship`, `updatable_fields`, `health_required_fields` and `staleness_threshold_days`; a `REQUIRED` list's comment names the keys each of its entries needs. Everything unmarked is optional.

One rule covers sections and metadata fields alike: **a declaration is optional unless it says `required: true`** — absence means optional. A required metadata field with a `default_value` is auto-filled and never refused (required-with-default means "always present", not "caller must type it"). The retired `optional:` key refuses at authoring load with the one-line inversion fix; sealed schemas that still carry it keep loading with equivalent semantics.

## 2. Validate

```bash
memstead schema validate cookbook
```

```text
# Schema valid

`cookbook@0.1.0` — 1 type(s) at `cookbook`
```

This is the same validation the engine runs at load, without touching the workspace. Any conformance error exits non-zero (`SCHEMA_VALIDATION_FAILED`) with the YAML line and column where the parse layer provides it — re-run after every edit.

### Retired keys: migrate instead of hand-editing

A package written under an older schema language can fail validation on nothing but retired spellings — `propagating_relationships` (now `no_self_loop_relationships`), the metadata-field `optional:` (now `required:`, opposite polarity), the `examples:` list (replaced by the validated `exemplar:`), the exemplar-relation `to:`/`type:` pair (now `target:`/`rel_type:`), and in constraint entries the direction values `incoming` / `outgoing` on `status_propagation` and `transition_requires_checks` (now `in` / `out`) and the relation keys `rel_type` / `rel_types` on `status_propagation` and `rel_type` on `enum_from_neighbour` (now one `relationships` list: `rel_type: X` becomes `relationships: [X]`). The refusal is `SCHEMA_VALIDATION_FAILED`, naming the retired spelling and its replacement. `memstead schema migrate` rewrites them by exactly the translations the engine applies when it reads sealed content:

```bash
memstead schema migrate cookbook            # dry run: one line per rewrite, nothing written
memstead schema migrate cookbook --write    # apply in place; comments and key order stay
memstead schema validate cookbook
```

The dry run is the review step. One thing to read carefully there: a package that carries `optional:` was written when an absent key meant *required*, and its sealed copies still read that way. The migration conserves that meaning by inserting `required: true` on every metadata field that declared neither key — delete the line where you did not mean it. The verb never bumps `version` (whether a spelling change deserves a new one is your call) and never edits a sealed copy inside a mem; those keep loading as they are.

**Engine version.** The constraint spellings `in` / `out` and `relationships`, and the due axis's `check_kind` (section 8b), arrived with engine 0.26.0. A package that uses them needs 0.26.0 or later: an older engine refuses it at parse, as it refuses every key it does not know. A package migrated for 0.26.0 therefore no longer loads on 0.25.0 or earlier, while a copy installed before the migration keeps loading on both.

## 3. Install into the workspace

```bash
memstead schema install cookbook
```

```text
# Schema installed

`cookbook@0.1.0` → `<workspace>/.memstead/schemas/cookbook@0.1.0` (2 file(s))
```

Installing copies the validated package into the workspace's schema store so mems can pin it. The command validates before copying and is idempotent.

### Repair: mis-stamped legacy seals (engines 0.6.0 – 0.8.1)

In that engine window, `schema install` stamped every unmarked package as
current-language at seal time. A **legacy** package (one authored before the
metadata-polarity flip, with bare `optional:`-style fields) installed by an
affected engine therefore carries a wrong generation marker: its bare
metadata fields silently read as *optional* instead of *required*.

**Detect** — the marker's presence inside a legacy package's sealed copy IS
the mis-stamp. On a git-branch workspace:

```bash
git --git-dir mem-repo/.git cat-file -e '__MEMSTEAD:schemas/<legacy-pkg>/schema-format.json' \
  && echo "mis-stamped"
```

Current-language packages legitimately carry the marker — only a package you
know to be legacy-authored is implicated.

**Repair** — re-run `memstead schema install` for the affected schema with a
fixed engine (0.8.2+). The seal then carries the source's generation
as-found, and the package's fields read with their written meaning again.

## 4. Pin the mem

A mem switches schema atomically only when every entity it holds conforms to the target. A quickstart workspace carries one seed entity of the default schema's `concept` type, which the scaffold doesn't declare — remove it first (the scaffold's printed follow-up includes this step):

```bash
memstead delete recipes--welcome-to-memstead
memstead mem set-schema recipes cookbook@0.1.0
```

```text
# Mem `recipes` schema: Switched

- Pin: cookbook@0.1.0
- Migration target: <none>
```

If non-conforming entities remain instead, the mem enters *dual-pin migration*: writes validate against the target schema and the response lists the entities to repair; re-issue `set-schema` after repairing to complete the switch.

## 5. Write against your schema

The mem now accepts your types — and refuses what your schema refuses:

```bash
memstead create --type note --title "Sourdough starter" \
  --section summary="Flour and water, fed daily; ready when it doubles in four hours."
```

```text
# Created `recipes--sourdough-starter`

- Title: Sourdough starter
- Mem: recipes
- File: sourdough-starter.md
- Hash: `d749c7f127a6ef2e`
```

Leave out the required section and the refusal quotes your own `write_rules` back:

```text
memstead: ERROR [MISSING_REQUIRED_SECTION]: missing 1 required section(s) for type 'note':
  - 'summary' (Summary) — write_rules: One or two sentences. Must stand alone in a search result.
```

## 6. Shape it into your domain

Now iterate on the package: rename `note` into your first real type (the filename stem, its `name:` field, and the manifest's `types:` entry must agree), add types one file at a time, and grow the relationship vocabulary. After each edit: `schema validate`, `schema install`, and bump `version:` when a published mem depends on it. The scaffold's comments cover each knob — sections, metadata fields, search weights, hierarchy and propagation, staleness.

A metadata field can declare the shape of its values with `value_pattern`, a regular expression the engine anchors at both ends and checks on every write; on a `csv_array` field each member is checked on its own, so a list of shaped entries (`name=constant` pairs, ticket keys, quarter labels) refuses the one malformed member by name (`INVALID_FIELD_VALUE`, the pattern quoted as the expected format, the message naming the field's declared type: `number`, `date` or `string`). A pattern that does not compile refuses at install. The schema render and the MCP skeleton show it as `pattern`.

For full worked schemas to read (not copy — the scaffold already gave you a valid base), see the [examples](https://github.com/memstead/memstead/tree/main/examples): `agent-program` (a single-mem, execution-flavoured schema) and the `reimpl-source`/`reimpl-target` pair (a two-mem model with cross-mem links).

## 7. Declare keep-health constraints

Beyond what is *legal to write*, a type can declare what is *unhealthy to keep*: a `constraints:` list on the type definition, drawn from a closed vocabulary of six kinds, plus the same knobs on the type's `required_outgoing` blocks, all under one uniform `severity` model: `warn` (a health finding on the health report) or `block` (a write-time refusal, plus a health finding for pre-existing violations). Each form in turn:

- **`requires_when`** — a field or section becomes required when another metadata field holds a declared value (`status: checked` requires `checked_by`). Defaults to `warn`.
- **`required_outgoing` severity and condition** — each required-edge block on the type can carry `severity: block`, promoting its historical `MISSING_REQUIRED_OUTGOING` warning to a refusal, and an optional `when_field` / `when_value` pair (the same two keys `requires_when` uses): the block then applies only while that metadata field holds that enum value. The trigger field must be declared with `enum_values`; every payload naming the unsatisfied block echoes the trigger.
- **`unique`** — a tuple of metadata fields unique among entities of this type within the mem. Defaults to `block`: the point is bouncing the duplicate at write time.
- **`enum_from_neighbour`** — a field whose legal values are the bullet-list entries of a named section on an entity this one reaches over an outgoing edge of one of the named `relationships`; a value nothing backs is a violation. Defaults to `warn`.
- **`status_propagation`** — a terminal value of a named status field taints every entity reaching it over the named `relationships` in `direction` (`in`: the entities whose edges point at the terminal entity, and their dependents; `out`: the entities it points at). The relation set walks the union, so a taint crosses rel-type boundaries. Tainted entities surface as health findings naming their tainting ancestor and the path the taint travelled (`path`: the ids from the ancestor to the tainted entity, one shortest path, so an entity with several parents says through which one the fall arrived). Always warn-tier (a parent falling *after* the child was written cannot retroactively make that write illegal). It supersedes the retired `propagating_relationships` key, whose sole self-loop-refusal behaviour now lives under the honestly named `no_self_loop_relationships` (optional; the old key refuses at authoring load with a typed rename error).
- **`transition_requires_checks`** — a write that moves `field` onto `to_value` requires every entity related over the named `relationships` in `direction` (`in` / `out`) to carry a fresh confirming check record (derived verification state `checked_ok`; stale and failed do not confirm). The graded-completion gate as data: "a plan may become `complete` only when every criterion pointing VERIFIES at it has been checked". Defaults to `block`; the refusal lists each unconfirmed entity with the state it derived. An empty related set satisfies; pair with `required_outgoing` where at least one related entity must exist, or set `min_related` (default 0): `min_related: 1` refuses the vacuous case, an entity nothing points at landing the gated value with nothing to check. Verdicts ride the check ledger (`memstead check`), never an entity field, so the gate cannot be satisfied by editing the entity. A record confirms only when it is fresh, independent (recorded under an identity that is none of the executors; with `[checks] independence = "owner"` in `.memstead/workspace.toml`, two identities with the same part before the first `/` count as one, so one person's several keys never confirm that person's work; a table `[checks.owners]` beside it names the owner of an identity exactly, ahead of that rule, for keys of an older naming convention: `"hub/machine-1" = "anna"`) and declared in a checking capacity, role `checker` or `verifier`; a record in role `author` refuses under the label `role_author`, one with no role under `role_unspecified`.
- **`transition_requires_self_check`** — a write that moves `field` onto `to_value` requires the entity ITSELF to carry a fresh confirming check record of `check_kind` (`verification`, `conformance`, or a foreign `x-<name>` kind the engine records verbatim), declared in role `checker` or `verifier` and recorded under an identity that wrote none of the content it checked: no identity on any write of the entity up to the write the check saw (the record names it in `checked_write`; under `[checks] independence = "owner"`, no identity with the same part before the first `/`). A write in that range without an identity makes the reading `unconfirmable`. The closing-contract gate as data: "a bundle may become `complete` only once someone else has recorded that its decisions were projected". The engine requires the recorded act and never judges what it asserts. Defaults to `block`; the refusal names the kind and the standing the entity derived instead (`never_checked`, `check_stale`, `self_checked`, ...). A malformed `check_kind` refuses at `schema validate`.

**Both gates guard the transition, not the state.** A write is gated when, after it, the entity holds the gated value and before it the entity did not exist, was of a type without the form, or held another value. A write that leaves an entity at the gated value is not gated. The approval stands for the content that was checked and for nothing written later: edit an approved entity and the write commits, the check stays behind with the old content, the entity reads `check_stale`, and the health `constraints` axis reports the gate as a standing violation (so `health --strict` fails) until a new check is recorded or the entity leaves the value.

**A check is a check of the write it names.** Every reader of a check's standing (both gates on every writing verb, the health `constraints` and `checks` axes, the gates brief, a `due` axis dated by a check kind, and the check file an archive seals) counts a record for an entity only when the write the record names (`checked_write`, stamped by the engine when the check is recorded) is a write of that entity in the mem's own history (the branch's commits on git-branch storage, the folder's ledger on folder storage). The name a record is kept under places nothing: a mem can take over a name another one gave up, and records reach a name through a workspace's older ledger file or a fetch. Such a record keeps its own refusing standing, or reads `unconfirmable` where it would have confirmed, and the entity is checked again. A record that names no write (one an engine before 0.26.0 made) is read by its content hash, as before. The writers a checker is compared with are everyone whose write changed the entity's file, read from the storage's history as well as from the notes writes leave: a mem rename rewrites the links that point into the renamed mem and a fork rewrites the links an entity holds into its own mem, and whoever renamed or forked is then a writer of each entity that was rewritten (and an executor of a plan whose criterion or member was). The same rewrite made under no identity leaves those entities `unconfirmable`, and a later write under an identity does not lift that: a write under no identity is a writer no checker can be compared with, so pass `--identity` on a rename and on a fork. A folder mem keeps no such history: its writers are the writes its own ledger (`.memstead/changes.jsonl`) records, and a record is placed by those, so a folder started again under a name another folder mem gave up takes over none of that mem's records. A ledger write is found by its time where its line no longer stands at the position the record names: a merge of the folder's ledger in your own repository interleaves lines and unplaces nothing.

**On a self-check gate, write everything else first.** The check names the content it saw, so the transition write may change nothing but the gated field (the engine-stamped timestamps aside); only then does the record carry over to the new content. A transition write that changes anything else refuses `CONSTRAINT_UNSATISFIED` (unless a check already names the exact content the write produces), its `changed` list naming what else it touched. A field the schema requires at the gated value (a `requires_when` on `status: approved`, say an `approved_on` date) must therefore be written before the check, then the check recorded, then the status set in a write of its own. A `transition_requires_checks` gate carries nothing, because its checks sit on the related entities, so its transition write may change content too.

**The newest check is the one made last.** Where a gate, the health report or the due axis reads "the newest record of a kind", it takes the record whose act is latest: its `observed_at` (set with `memstead check --observed-at` when a recorder transcribes a check made earlier), else its write time `ts`. The order the ledger holds its lines in never decides, so a transcribed old verdict recorded today does not overrule a later one. A line the engine carried across a transition stands over the record it carried; equal times are ordered by the rows' bytes, so two machines holding the same rows read the same newest record. A record dated more than five minutes ahead of the engine's clock refuses `INVALID_INPUT`, and `fetch`, `pull` and `pull --all` refuse such a row from another machine and name it under `checks_refused`.

```yaml
# types/note.yaml (the scaffold's type: status is active or archived)
constraints:
  - kind: requires_when          # an archived note names where it came from
    field: source
    when_field: status
    when_value: archived
    severity: block
  - kind: transition_requires_self_check
    field: status                # archiving needs someone else's x-review
    to_value: archived           # check of exactly this content
    check_kind: x-review
  - kind: transition_requires_checks
    field: status                # and every note pointing PART_OF at this
    to_value: archived           # one checked, at least one of them
    relationships: [PART_OF]
    direction: in
    min_related: 1
  - kind: status_propagation
    field: status                # an archived note taints the notes under it
    value: archived
    relationships: [PART_OF]
    direction: in
  - kind: unique                 # one note per source
    fields: [source]             # severity defaults to block for unique
```

A malformed declaration — an unknown `kind`, an undeclared field or relationship — refuses at `schema validate` / `schema install` with a typed error; nothing loads and gets silently ignored. Declared constraints render on the `memstead_schema` MCP response at both verbosity levels. The exact shape of every form is in the generated IDE-validation reference [`crates/memstead-schema/generated/type-definition.schema.json`](https://github.com/memstead/memstead/tree/main/crates/memstead-schema/generated).

## 8. Reasoning forms: reachability, acyclicity sets, signals, labelling

Four further declarations turn chain structure into something the engine checks or reports. All are optional, additive, and served on the `memstead_schema` response at both verbosity levels; schema packages declaring any of them need engine 0.10.0 or later (older engines refuse the unknown keys at parse).

**`must_reach`** (on a type) — entities of the type must reach at least one entity of a named terminal-type set, following an inline relation set in a named direction (`out` / `in`), within an optional `max_depth`. Health-sweep only, always warn-tier (the loader refuses `block`: a reachability gap is created by writes on *other* entities). Direction `in` with `max_depth: 1` covers "must have at least one incoming edge of these types".

```yaml
# types/note.yaml: every note sits under some other note
must_reach:
  - relationships: [PART_OF]
    direction: out
    terminal_types: [note]
    max_depth: 12          # optional; absent = unbounded
```

**`acyclic_sets`** (on the manifest's `relationships:` block) — acyclicity over the *union* subgraph of a set of rel-types, for cycles no single rel-type contains (a support chain alternating two rel-types, two hierarchies that must jointly stay acyclic). A write closing a cycle in the union refuses with `RELATIONSHIP_CYCLE`; the payload echoes the set and one rel-type per hop of the existing path. Each set names two or more declared rel-types; a rel-type may appear in at most one set; the per-relationship `acyclic: true` flag keeps its exact meaning and may coexist.

```yaml
# schema.yaml: no cycle that alternates PART_OF and RELATES_TO
relationships:
  mode: strict
  acyclic_sets:
    - [PART_OF, RELATES_TO]
```

**`signals`** (on a type) — exact, parameter-free counts with declared thresholds, served with their evidence on every read of the type. One kind in this generation, `edge_load`: count edges of an inline relation set in a named direction, optionally restricted to edges whose counterpart holds a named enum value (`neighbour_field` / `neighbour_value`). Thresholds map counts to `notice` / `warn` (its own two-member level enum, not the constraint severity; below the first threshold the level is `none`). Served as `_signals` on the entity envelope and the `signals` health axis (`warn` participates in `health --strict`); a write moving a signal across a threshold carries the out-of-band `SIGNAL_THRESHOLD_CROSSED` warning, never an error. Values are computed at read time — never stored, never part of `_hash` — and nothing multiplies, averages, or decays. A raw count is gameable by one author repeating one objection; bind your schema's prose to the numbers accordingly.

```yaml
# types/note.yaml: how many notes point at this one
signals:
  - name: link_load
    kind: edge_load
    relationships: [RELATES_TO, REFERENCES]
    direction: in
    thresholds:
      - at_least: 1
        level: notice
      - at_least: 3
        level: warn
```

**`labelling`** (on the manifest's `relationships:` block) — name which rel-types constitute *attack*, and the engine serves the grounded labelling of that attack graph: unattacked entities `accepted`, targets of an accepted attacker `defeated`, entities whose attackers are all defeated `accepted`, the rest `undecided` (cycles stay open). The one argumentation semantics that is parameter-free, unique, and polynomial — and the most sceptical: one unanswered attack defeats a well-supported claim, so a defeated label always names its accepted direct attackers and an undecided one the open attacker set. Served as `_labelling` on entity reads and the `labelling` health axis; computed per mem (cross-mem attack edges are excluded and counted); a label is a reported observation, never a stored value, never a write gate. The labelling is deliberately **support-blind**: a defeated supporter never flips what it supports — the optional `support` walk adds chain-shape statistics (`depth`, `branching`, `terminal_share`, `defeated_in_support`, `undecided_in_support`) so the reader sees that defeat as a number and judges.

```yaml
# schema.yaml: two attack rel-types added beside the scaffold's definitions
relationships:
  mode: strict
  definitions:
    - name: REBUTS
      description: The source argues that the target is false.
      default_weight: 1.0
    - name: UNDERCUTS
      description: The source argues that the target's grounds do not carry it.
      default_weight: 1.0
  labelling:
    attack: [REBUTS, UNDERCUTS]
    support:               # optional; enables the shape statistics
      relationships: [PART_OF]
      direction: out
      terminal_types: [note]
```

## 8b. Declare what is due

A type whose entities fall due can declare a **due axis**, so the
engine can say what is due next without knowing your vocabulary. The
date comes from one of two places, and the block declares exactly one
of them. From a date the entity carries:

```yaml
due:
  date_field: last_modified    # a date-typed field, or created_date / last_modified
  offset_days: 365             # optional: days added to that date (default 0)
  status_field: status         # an enum-typed metadata field
  open_values: [active]
  lead_section: details        # optional: quoted beside the entry
```

Or from the check ledger, when "due" means "due for its next review":

```yaml
due:
  check_kind: x-review         # verification, conformance, or an x-<name> kind
  offset_days: 730             # a review every two years
  status_field: status
  open_values: [active]
```

With `check_kind`, nobody types a date. When the newest record of that
kind (the one made last, as section 7 defines it) confirms the entity
(verdict ok, fresh against the current content, independent, in a
checking role), the entity is due on the UTC date of that check plus
`offset_days`, so recording a check moves the due date. When it does not
confirm, the entity is due now, and the brief says why instead of
inventing a date: `never_checked`, `check_stale`, `check_failed`,
`self_checked`, or a role label. `schema validate` refuses a block that
declares both `date_field` and `check_kind`, or neither. The key needs
engine 0.26.0 or later; older engines refuse it at parse.

`memstead due` renders the brief across every mounted mem whose schema
declares the axis: open entities whose date has gone by under **overdue**
with the days past, open entities due inside the window (default 90 days,
`--within 30d`) under **due_soon** with the days until, entities without
a confirming check under **due_now** with their standing, each quoting
the lead section when the entity carries it. `--json` carries the lists
as data beside the prose; `memstead health --include due` reads the same
axis. Both take today's date from `--today <YYYY-MM-DD>`, else the
`MEMSTEAD_TODAY` environment variable, else the clock. The reading rides
the declaration and nothing else: the engine names the state and never
judges it (no severity, no recommendation), it refuses no write and
never fails `health --strict`, the stale axis keeps measuring edit
recency, and a type without `due:` contributes nothing. A closed entity
(its status outside `open_values`) never appears. The loader validates
the declaration at install: the fields must exist with those shapes and
every open value must be in the status enum.

## 8c. Declare what would resolve an open entity

A type whose entities can be open (a question, a criterion, a risk) can
declare a **resolution condition**: the section where an open entity says
what would resolve it, and the check kind under which that condition
counts as checked. In the mould of the due axis:

```yaml
resolution:
  status_field: status               # optional: an enum-typed metadata field
  open_values: [active]              # its values under which the entity is open
  condition_section: details         # a declared section of the type
  check_kind: verification           # optional: verification (default),
                                     # conformance, or an x-<name> kind
```

With it `memstead health --include open_questions` answers two questions
per mem without reading prose: the open entities whose condition section
is empty (`resolution_missing`) and the open entities whose condition
nobody has checked under the declared kind (`resolution_unchecked`, read
from the check ledger at the entity's current content; a caller-declared
`x-` kind counts by name). A type without `status_field` is open in every
entity, which suits a criterion whose assertion is its own condition. The
declaration is a reading: the write path refuses nothing new, the
section's `required` flag stays your choice, and the engine never judges
whether a condition is well-formed. The loader validates the shape at
install (the section must exist, the field must be an enum carrying every
open value, the kind must be well-formed); an engine older than the key
refuses the package at parse, naming `resolution`, as every new key.

## 8d. Declare whether a cited entity may be buried

On a mem with history a delete buries: the entity leaves the front and
stays readable by its id (see the [Glossary](../../glossary/#burial)).
An entity that others still cite is a different matter, and by default
its delete refuses `HAS_INCOMING_REFS` until the citations are cut, which
means rewriting the citing entities. A type can declare otherwise:

```yaml
burial:
  cited: check                       # refuse | allow | check
  check_kind: x-burial               # under `check` only: verification,
                                     # conformance, or an x-<name> kind
```

`cited` takes one of three values:

- `refuse` (the default, and what a type without the key does): the
  delete of a cited entity refuses `HAS_INCOMING_REFS`.
- `allow`: the delete buries the cited entity. The citing entities are
  not rewritten, their `_hash` stays, and their edges resolve to the
  buried entity (`target_buried: true` on a read). The delete response
  lists them under `cited_by`.
- `check`: the delete buries the cited entity only when it carries a
  fresh confirming check of `check_kind` on its current content,
  recorded in the role `checker` or `verifier` by an identity that wrote
  none of it. The standing is read as the `transition_requires_self_check`
  constraint reads it, with the checker compared with the entity's own
  writers whatever else the entity is: whoever wrote any of it cannot be
  the one whose check buries it, a write of it without an identity
  leaves nothing to compare, and any other identity confirms. Every
  write that changed the entity's file counts, up to its current state,
  read from the mem's own history: also a write another verb made (a mem
  rename or a fork that rewrote a link in its body). The newest record
  of the kind decides, and it is fresh while the entity's content hash
  is the one it was recorded against. A record the engine carried across
  a gated transition (a type may gate a status on the same kind) is no
  check of what stands now and reads `check_stale`: the entity is
  checked again after the transition. Without a confirming
  standing the delete refuses `HAS_INCOMING_REFS`, and
  `details.burial_check` names the kind and the standing:
  `never_checked`, `check_stale` (the entity changed after the check),
  `check_failed`, `self_checked` (the checker wrote some of it),
  `unconfirmable` (a write of it carries no identity), or `role_author`
  / `role_unspecified` (the record was not made in a checking role).
  Recording the check is then a second way out beside cutting the
  citations. Name a kind of your own (`x-burial`, say) when the check
  is to mean "looked at for burial": `verification` is the kind an
  ordinary review records, and a proposal merge records one under the
  merger's identity for every entity it lands, so under `verification`
  such an entity carries a confirming record from the merge itself.
  A check counts as a check of the entity when the write it names
  (`checked_write`, stamped by the engine when the check is recorded)
  is a write of that entity in the mem's own history, and only such a
  record confirms. The name a record is kept under places nothing: a
  record that came to stand among a mem's rows by the mem's name (a mem
  that took over a name another one gave up, a workspace's older ledger
  file) names a write of another history and is no check of this
  entity, whatever id and content hash it carries; an entity with no
  record of its own reads `never_checked`. A record that names no write
  (one an engine before 0.26.0 made) confirms no burial either. The
  newest record under the entity's id still decides, among all the
  workspace holds for the mem: where it cannot be placed it keeps its
  own refusing standing, or reads `unconfirmable` where it would have
  confirmed, and the entity is checked again. So a failed check stays
  in the way also after its write left the history (a branch reset).
  A fork shares its source's history up to the fork, so a check of a
  write from before the fork is a check of the same bytes in both. The
  burial reads the records this workspace holds: one another workspace
  made and this one has not fetched is not known here.

An uncited entity is buried freely under every value. "Cited" means what
the delete guard has always counted: a referrer in a writable mem, the
same or another. A target whose only referrers sit in read-only mounts
keeps its own path. A deletion that a proposal merge lands follows the
same declaration, read against the target's entity. On a folder mem a
delete is final and the declaration changes nothing there: a final
delete of a cited entity would leave its citations dangling.

`memstead health --include vital_signs` reads how much of the front
cites the buried layer (`citing_buried_entities`: the live entities with
an edge to a buried one, each with its buried targets; the reading
`citing_buried` of section 8f carries the count and may carry steps). It
is a count, never a refusal. The loader validates the declaration at install: a
value outside the three, `check` without a kind, or a kind under another
value refuses and names the allowed values. An engine older than the key
refuses the package at parse, naming `burial`, as every new key.

## 8e. Declare how large the front may grow

A mem that agents keep filling grows without end unless its schema says
how large it should be. A **bound** is that statement: a count or a token
figure with thresholds, declared per type and for the whole mem. The
engine measures each bound against the live entities and shows how full
the mem stands wherever a writer looks before writing. The steps
`notice` and `warn` announce and refuse nothing; a bound that also
declares a `limit` refuses the write that would grow past it (below).

On a type (`types/<name>.yaml`), one bound of each kind:

```yaml
# bounds: a type
bounds:
  # How many live entities of this type the mem holds.
  - kind: entity_count
    thresholds:
      - { at_least: 300, level: notice }
      - { at_least: 400, level: warn }
    # Optional, on any kind: the value no write may grow past.
    limit: 500
  # Their tokens together.
  - kind: total_tokens
    thresholds:
      - { at_least: 120000, level: notice }
      - { at_least: 160000, level: warn }
  # The size of one entity.
  - kind: entity_tokens
    thresholds:
      - { at_least: 800, level: notice }
      - { at_least: 1200, level: warn }
  # The size of one section of one entity.
  - kind: section_tokens
    section: summary
    thresholds:
      - { at_least: 300, level: notice }
  # A section's share of its entity, with an upper and a lower end,
  # read only on an entity of the declared size or more.
  - kind: section_share
    section: summary
    min_entity_tokens: 200
    thresholds:
      - { at_least: 0.8, level: notice }
    lower:
      - { at_most: 0.05, level: notice }
  # The edges of a relation set in a direction on one entity.
  - kind: edge_count
    relationships: [RELATES_TO]
    direction: out
    thresholds:
      - { at_least: 12, level: notice }
      - { at_least: 20, level: warn }
```

For the whole mem (`schema.yaml`), the two kinds that range over every
entity:

```yaml
# bounds: the mem
bounds:
  - kind: entity_count
    thresholds:
      - { at_least: 1500, level: notice }
      - { at_least: 2000, level: warn }
  - kind: total_tokens
    thresholds:
      - { at_least: 600000, level: notice }
```

The kinds are a closed list. `entity_count` and `total_tokens` range
over a set of entities, a type's or the mem's. `entity_tokens`,
`section_tokens`, `section_share` and `edge_count` are measured on one
entity and declared on its type. `thresholds` is the upper end: steps
with ascending `at_least`, `notice` before `warn`. A `section_share`
also takes `lower`, steps with descending `at_most`, for a section that
has become too small a part of its entity; a lower end for edges stays
with `required_outgoing` and the reachability declarations.

**One unit.** A token figure is the figure a read reports: for an entity
the `_tokens` line of its read's text, for a section that line of a read
narrowed to the section (`memstead entity <id> --section <key>`). A
share is the one divided by the other. Only live entities count: a
buried entity takes part in no bound, and an edge counts when both its
ends are live entities of the mem. A section an entity does not carry is
not measured. A bound is measured where it can be acted on: for a mem
the workspace can write. A mem it serves read-only (an installed
archive, a branch mounted read-only) shows its declarations in the
schema reply and no value on any surface; its fill is read in the
workspace that writes it.

**Where a writer sees it.**

- The overview's entry for a mem lists every count and total bound, the
  mem's and each type's, with its value, its thresholds and its step,
  also below the first step: a writer planning a large write needs the
  distance.
- `memstead_schema` carries the declarations at both verbosity levels
  (`bounds` on the schema and on each type), and `memstead type` states
  a type's in words.
- An entity read shows the entity's own bounds that stand at `notice`
  or above, and every measured one that declares a limit whatever its
  step (`_bounds` on the structured reply, closing lines in the text).
  A bound that measures nothing on the entity has no line: one on a
  section the entity does not carry, and a share on an entity below the
  declared size.
- A create, an update, a relate and their batch forms answer with the
  warning `BOUND_APPROACHING` for every bound the write touched that
  stands at `notice` or `warn` afterwards, with `kind`, `scope`,
  `value`, `thresholds` and `step`. It is said in the reply of every such
  write that succeeds, not only when a step is crossed; a batch over
  several mems that lands in part answers with its failure report,
  which carries no warning.
- `memstead health --include bounds` lists every bound at `notice` or
  above. One at `warn` fails `health --strict` (`BOUND_WARN` for a bound
  on one entity, `MEM_BOUND_WARN` for one over a mem or a type); one at
  `notice` never does. Neither can be acknowledged: the way out of a
  bound is to make room or to declare other numbers.

**A limit refuses.** Any bound may add `limit`, a number at or above its
steps (a bound may also declare a limit and no step). A write that would
leave the value above the limit, and higher than it stood before, is
refused with `BOUND_EXCEEDED` before anything is written. A value at the
limit is within it. The details carry `kind`, `scope`, `limit`,
`value_before`, `value_after` and `exits`: the ways out, from the closed
vocabulary `remove_entities`, `shrink_content`, `split_entity` and
`remove_edges`. A write that would pass more than one limit is told of
all of them: the details are those of the first (a bound over the mem
or a type before an entity's own), and `also` lists the others in the
same shape, each with its own exits, so that room is not made for one
limit while another still refuses. Only exits the engine would itself take are named: the
removal of entities where one the bound counts can leave by a write of
its own (a cited entity leaves only where its type's burial policy
lets it); the split of an entity where a second entity of its size
would fit under every count and token total, under every name the
branch is mounted under; the removal of an edge where no blocking
`required_outgoing` holds it in place. Where none holds the list is
empty and the message says what opens one: a citation removed first, or
for a type that requires as many edges as it allows, one batch that
removes an edge and adds the other. The engine never chooses what
leaves.

- The rule is growth. A write that lowers a value or keeps it passes,
  however far above the limit the mem stands, so a full mem can always
  be worked on and worked down. A mem comes to stand above a limit by a
  switch to a schema with a lower one, or by a rename, which is not
  judged and changes the ids its referrers carry; it then loads and
  reads as before, every surface above serves the bound with its
  `limit` and the step `over`, and `health --strict` fails on it.
- It is asked on create, update, relate and retype, on the three batch
  forms (judged on their net effect, landing whole or not at all), on a
  create onto a buried id, on a proposal merge and on the conflict
  resolution. The rehearsal (`--dry-run`, `dry_run`) answers with the
  refusal the real call would give. A retype brings the entity under
  the target type's bounds: it is refused where the entity would stand
  above one of them. A rename and a delete are not judged, and no read,
  load, pull, fetch, install or schema switch refuses on a bound.
- A branch mounted under more than one name is judged under each
  writable one: a token figure counts the ids a mount renders under its
  own name, so the same entity reads a few tokens apart, and a write
  through one name is refused where it would pass a limit under
  another. The refusal's `scope.mem` says under which.
- The standing is read beforehand: counts and totals in the overview's
  entry for the mem, whatever their step; an entity's own bounds on its
  read, from `notice` on and always where they declare a limit and
  measure something; and every declared number in the schema reply
  (`memstead type` in words for a type's). A new entity has no read
  yet, and neither has a section an entity does not carry yet: their
  limits are the declared ones. The health axis lists what stands at
  `notice` or above.
- Declare a limit where an oversize front costs every reader, and leave
  room between `warn` and the limit: the warning is what lets a writer
  make room before it is refused.

A schema that declares no bound changes nothing on any of these
surfaces. Bounds are declared in the schema and nowhere else: a mem that
needs other numbers pins a schema that declares them. The loader
validates the declaration at install and names the declaration and the
fault: an unknown kind, steps out of order, a section the type does not
declare, a relationship outside the vocabulary, a share outside zero to
one, a lower end at or above the upper, a part a kind needs and lacks
(`section_share` without `min_entity_tokens`) or does not read, a limit
below a step or outside the kind's range.

## 8f. Declare how the front should be shaped

A bound (section 8e) says how large the front may grow. A reading says
how it is shaped. `memstead health --include vital_signs` reads seven
figures per mem under `readings`, a closed list. Each answers one
question a reader of the mem pays for, and each names what cures it:

| Reading | What it reads | Figures | Cure |
|---|---|---|---|
| `type_share` | the share of a declared type among the live entities | `share` | the remodel skill |
| `uncited_share` | per declared type and relation set, the share of entities no such edge points at, with those entities listed | `share` | the tidy skill |
| `hub_degree` | per type, how many edges its most loaded entities carry, with the top entities listed | `highest`, `p90` | the remodel skill |
| `depth` | from the declared entry types, how many hops lie to every entity | `highest`, `p90`, `unreachable` | relating entities |
| `clusters` | how the clusters of the mem's own graph are sized | `count`, `largest_share`, `single_entity` | the remodel skill |
| `components` | whether the graph hangs together | `count`, `largest_share` | relating entities |
| `citing_buried` | how many live entities cite a buried entity of the mem | `count` | relating entities |

There is no single balance score, on purpose: no one number is the
balance of a graph, and a score would hide which question it answers.

The readings walk the front of the one mem: its live entities and the
edges between two of them. An edge to a stub, to a buried entity or into
another mem is no part of that graph. (Where one branch is mounted under
two names, an edge to the branch under its other name is an edge within
the mem.) A degree counts an entity's edges
in both directions, hops are counted without regard to an edge's
direction, `p90` is the smallest figure with nine tenths of the values
at or below it, and a share has four decimal places. The clusters are a
partition of that same graph, run with the resolution and the seed the
schema declares under `community`; an entity without an edge is a
cluster of one. It is not the partition the overview shows, which is cut
over every mem of the workspace at once. What a reading
reads is the mem's own and nothing else: its live entities, the edges
between them, its burial records and the schema it is pinned to. So the
figures are the same for the same state of the mem, whatever stands
beside it and under whichever name it is mounted: an edge into another
mem moves none of them, and neither does a burial there (`citing_buried`
counts citations of the mem's own buried entities; the signal
`citing_buried_entities` lists a citation of another mem's as well).

Three readings say nothing until the schema says what to read, and read
`not_declared` without that, never zero: `type_share` and
`uncited_share` need a `type`, `depth` needs `entry_types`. The others
are read on every mem. Declare them in the manifest (`schema.yaml`):

```yaml
readings:
  - kind: type_share            # how much of the mem sits on one type
    type: note
    thresholds:
      share: [{ at_least: 0.6, level: notice }, { at_least: 0.8, level: warn }]
  - kind: uncited_share         # notes no RELATES_TO edge points at
    type: note
    relationships: [RELATES_TO] # omit to count an edge of any relationship
    thresholds:
      share: [{ at_least: 0.5, level: notice }]
  - kind: depth                 # hops from where a reader starts
    entry_types: [index]
    thresholds:
      highest: [{ at_least: 6, level: notice }]
      unreachable: [{ at_least: 1, level: warn }]
  - kind: hub_degree            # omit `type` to hold every type to it
    thresholds:
      highest: [{ at_least: 40, level: warn }]
  - kind: components
    thresholds:
      count: [{ at_least: 2, level: notice }]
```

`thresholds` maps a figure of the reading to its steps, in ascending
order of `at_least`. A share lies between 0 and 1, every other figure is
a whole count. The steps are `notice` and `warn`, and that is all a
reading has: **no reading refuses a write.** The write that tips a ratio
across a mem is often not its cause, since every new entity is uncited
at birth and unreachable until something points at it. A `limit`, or a
level beyond `warn`, fails at load and says so.

- A reading with a figure at `notice` or `warn` shows it beneath its
  line in the health output, and under `standing` in the structured
  reply, where every figure with declared steps stands with its value,
  its steps and its `step` (`none` below the first).
- A figure at `warn` fails `memstead health --strict` with the
  condition `MEM_READING_WARN`. The report names the reading, the
  figure, its value, its steps and the cure. Like a bound, it is not
  acknowledgeable: the way out is the cure, or other numbers in the
  schema. One at `notice` passes. The strict run reads the readings of
  a mem whose schema declares a step on one, and its `Evaluated` line
  then lists `readings` beside the axes it always evaluates.
- `memstead_schema` carries the declarations (`readings`).

The cures are a closed list. **The tidy skill** links what nothing cites
or proposes it for removal. **The remodel skill** recuts the mem where
one type, one hub or one cluster holds too much. **Relating entities**
is an edge that is missing: from an entry towards what cannot be
reached, between two parts with no path between them, or from an entity
that still cites a buried one to the live end its buried read names.

Declare a step where you know what the figure should be for your
subject, and leave the rest undeclared: a reading without steps is still
read, and costs nothing until health is asked for it. A schema that
declares no reading changes nothing on any other surface. The loader
validates the declarations at install and names the kind and the fault:
an unknown kind, a `type` or `entry_types` a kind needs and lacks or
does not read, a type or relationship the schema does not declare, a
figure the kind does not have, a step out of range or out of order, a
level beyond `warn`, a `limit`, or two declarations for the same thing.

## 9. Declare a section's markdown shape

A section declaration can also pin the markdown structure of its body — a flat `content` expression over the mdast block vocabulary (`paragraph`, `list`, `table`, `code`, `blockquote`, `heading`, `thematicBreak`, `html`), with attribute forms (`list(bullet)`, `list(ordered)`, `heading(3)`–`heading(6)`, `code(lang=json)`) and regular operators: sequence by space, alternation `(paragraph | list)`, repetition `+` `*` `?`. Optional companions:

- **`item_pattern`** — an implicitly anchored regex applied to each repeating unit (list items, paragraph lines); named capture groups name the parts in refusal payloads. Legal only when the expression contains exactly one of `list` / `paragraph`.
- **`table`** — the table contract: `columns` pins header names and order; `column_patterns` maps column name → per-cell regex.
- **`example`** — one conforming snippet, echoed verbatim in every format refusal.
- **`format_severity`** — reuses the constraint severity model; defaults to `block` (a shape violation is deterministic and one-round-trip repairable), `warn` stays available per section.

```yaml
# types/note.yaml: a section added beside the scaffold's two
sections:
  - key: ingredients
    heading: Ingredients
    required: true
    search_weight: 1.0
    content: "list(bullet)"
    item_pattern: '(?<amount>[\d/.]+\s?\w*) (?<ingredient>.+)'
    example: |
      - 500g flour
      - 300ml water
```

A section with no `content` stays free-form, exactly as before. Violations refuse (or warn) with `SECTION_CONTENT_MISMATCH`, `SECTION_ITEM_PATTERN_MISMATCH`, or `INVALID_TABLE_COLUMNS` — each carrying the declared expression, the found block sequence, and the `example` — indexed in the [Error Code Index](../../reference/errors/). The full key shapes live in the same generated reference as the constraints.

## 10. Teach by example — one validated exemplar per type

LLMs learn from examples far better than from rules. A type may carry one canonical `exemplar:` — a complete entity in the mem markdown shape — and the engine **validates it through the real create path** at `memstead schema validate` and at install: a package whose exemplar does not conform refuses with a typed error naming the type and the defect. There is no warn-and-carry mode, so an exemplar can never drift into teaching a shape the validator would refuse — the failure mode that kills every hand-maintained example in ordinary documentation.

```yaml
# types/note.yaml
exemplar:
  title: "Classic Bolognese"
  metadata:
    status: active
    source: "A family recipe card"
  sections:
    summary: "Slow-simmered Italian meat sauce over fresh pasta."
    details: |
      - Brown the soffritto before the meat.
      - Simmer for at least three hours.
  relations:
    - target: fresh-egg-pasta
      rel_type: RELATES_TO
```

The pieces:

- **`title`** drives the id slug exactly as a real create would.
- **`metadata`** is validated like a real create's overrides — enums included; required-no-default fields must be present. Engine-stamped fields (`created_date`, …) are omitted.
- **`sections`** must cover every required section, and each body must satisfy the section's declared `content` format.
- **`relations`** speak the mutation vocabulary (`target:` / `rel_type:` — the same keys `memstead_create` takes, so what an agent copies from the served exemplar is exactly what the write gate accepts; the retired `to:` / `type:` spelling refuses at authoring load with a rename pointer). Targets are **bare placeholder slugs** (no `mem--` prefix — an exemplar lives outside any mem). Rel-type legality and edge shape are validated; target existence never is.

Exemplars are optional per type; the built-in reference schemas carry one on every type. Agents see them via `memstead_schema` at `verbosity: full` and in `memstead type <name>` — the lite skeleton every session fetches stays unchanged. The retired `examples:` list (never validated, never served) refuses at authoring load with a pointer here.

## Where next

- The [Glossary](../../glossary/#schema) defines schema, schema pin, and migration precisely.
- [Publish a mem](../../guides/publish-a-mem/) — a published `.mem` archive carries its schema with it.
