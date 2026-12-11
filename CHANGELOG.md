# Changelog

All notable changes to Memstead are documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and the project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.31.0] - 2026-12-11

### Added

- **`memstead checks --migrate` places the rows of a checks ref no
  branch answers to.** Rows left on such a ref by a mem rename under an
  engine before 0.30.0 were seen by no reading. `health --include checks` now names the ref under
  `unplaced_rows` on the mem its rows belong to, with the command, and
  `checks --migrate` places each row on the one mounted branch whose
  history holds the write the row names. A row that names no write, a
  row whose write no mounted branch or more than one holds, and a row of
  a deleted mem are left and counted, a row the mem named in its id
  holds already is counted as held, a second run places nothing and the
  ref keeps its rows. Opening a workspace places nothing.

### Changed

- **A check is a check of the write it names, at every reader
  (breaking).** A check record counts for an entity only when the write
  it names (`checked_write`) is a write of that entity in the mem's own
  history: the branch's commits on git-branch storage, the folder's
  ledger on folder storage (a ledger write is found by its time, so a
  merge of the ledger in your own repository unplaces nothing). Before, a record was read by the name it was
  kept under and by its content hash alone, so a record could confirm an
  entity it was never made for: after a mem took over a name another one
  gave up, after a workspace's older ledger file was moved into the
  store, or after a fetch. Such a record now reads `unconfirmable` where
  it would have confirmed, and keeps a refusing standing of its own.
  Both transition gates on every writing verb, the health `constraints`
  and `checks` axes, the gates brief, a `due` axis dated by a check kind
  and the check file an archive seals read the same placement. A record
  that names no write (made by an engine before 0.26.0) is read by its
  content hash, as before. A storage history that cannot be read gives
  `unconfirmable`, never a confirmation.
- **The writers a checker is compared with are read from the storage's
  history too.** A mem rename rewrites the links into the renamed mem,
  and a fork rewrites the links an entity holds into its own mem; neither
  write names the entities it changed in a note, so whoever renamed or
  forked was no writer of them and could confirm them as an independent
  checker. On git-branch storage every write that changed an entity's
  file now counts as a write of it under that write's identity: the
  renamer's own check reads `self_checked`, and a rewrite of a plan's
  criterion or member makes its writer an executor of that plan. The
  same rewrite made under no identity leaves the rewritten entities
  `unconfirmable` for good, and a later write under an identity does not
  lift that: pass `--identity` on a rename and on a fork. An entity whose file an older
  engine wrote under no identity, in a commit the notes do not name, now
  reads `unconfirmable` where it read `confirmed_independent`. A check
  recorded from now on names the newest write that changed the entity's
  file, which after such a rewrite is the rewrite.
- **A branch under two mount names is one mem for links and relations.**
  Where one branch is mounted under a second name, a body link or a
  relation target spelled with either name is a target within the mem,
  on create, update, relate and their batches. Before, a link spelled
  with the other name was booked as an edge into another mem: removing
  the link through the other name left its relation behind, the
  dangling scan of `health` and `overview` read the link as
  `DANGLING_LINK_NOT_RELATED`, and a relation could be removed while a
  body link to its target stood. A rename through either name now
  rewrites the links and relation rows of every referrer whichever name
  they cite, a referrer in another mem keeps the name it cites, and the
  cross-mem policy is judged by that name. Stored bodies are not
  rewritten to one name: the body is the author's text. A relation row
  an older version stored under the other name is read as stored.
- **An export reads the branch whatever name it is asked through, and
  refuses a mount whose storage is gone (breaking).** `memstead export
  --mem <second name>` built the archive from a ref named after the
  mount, which does not exist, and wrote an empty archive with exit 0.
  Every format (`mem`, `json`, `html`, `llms-txt`) now reads the branch
  the mount names. The archive keeps the name asked for, and a link
  spelled with the other mount name follows it, so the archive has no
  edge into a mem it does not hold; the HTML page anchors such a link
  within the document, and the `llms-txt` document links it to the page
  it holds for the entity. A mount whose branch, folder or archive is
  missing refuses `MOUNT_UNBACKED` with `details.mem`, `details.reason`
  (`missing_ref`, `missing_path`) and `details.location`, the code the
  boot warning for the same state carries, where a missing branch
  exported as an empty archive.
- **`mem set-schema` moves the pin of every mount name of the branch.**
  A switch through one name left the mount record of the other name
  on the old pin: every later command warned `SCHEMA_PIN_MISMATCH` for
  that name, and `health --strict` failed on it. The switch, the start of a migration and its
  completion now write the pin of every mount name of the branch, and
  a running server serves the new schema under every name. Repeating
  the switch through the other name is a no-op. A sibling name that was
  quarantined for its pin returns to service with the repair of the
  first.
- **A read-only name of a branch the workspace writes is first-party.**
  A read-only mount is third-party content and is served quoted. Where
  the same workspace mounts the same branch writable under another
  name, the read-only name now serves the content as first-party, as
  the writable name does: the bytes are the workspace's own. A name the
  deployment declares third-party stays third-party, a writable name
  declared third-party lends nothing, a body merged from a
  contributor's fork stays third-party under every name, and a
  read-only mount of a branch no name writes is unchanged. The
  overview's Origin line names the case, and the due axis and the HTML
  export label the name by the same class (`third_party` on a due row
  was read from the capability alone).

- **An entity's anchors and its history are read under the name asked
  for.** The anchors file of a mem and the trailers of its commits
  record an entity under the name the write went through. Where a
  branch is mounted under a second name, `memstead anchors <id>` found
  no anchor through the name that had not written it, a write through
  that name left the other name's rows behind (a delete orphaned them),
  `anchors --mem` listed ids of the other name,
  `anchors --artifact` listed one name's id once per mount, and
  `entity --provenance` and the entity's history stopped at the first
  write through the other name ("story truncated"). Every row and
  every trailer of a mem's own storage is now read by its path under
  the name of the mount: the three anchor reads, the anchor writes, the
  history and the provenance block answer alike through each name, and
  an archive carries its anchor rows under the archive's name. The
  independence reading of the checks axis already read this way.

- **A relate list moves an edge the schema requires and limits.** A
  type that requires at least one edge of a relation and allows one at
  most left no way to point that edge elsewhere: adding the new edge
  passed the limit, removing the old one broke the requirement, and of
  the two list orders only add-then-remove landed. A relate list
  (`memstead batch-relate`, `memstead_relate` with several entries) is
  now judged on its end state for what a removal must leave in place (a
  blocking `required_outgoing`, a field value an edge backs), as it
  already was for a limit. A list that removes an edge and adds its
  replacement lands in either order as one write; a list that ends
  without the required edge is refused whole at its last removal
  (`MISSING_REQUIRED_OUTGOING`), one that ends above the limit
  `BOUND_EXCEEDED`. A single relate is judged as before.
- **`memstead batch-relate` runs on a folder workspace.** It refused
  there with `UNSUPPORTED_WORKSPACE_SHAPE`, while `memstead_relate` took
  the same list on that shape. A list on one entity writes one file.
  `batch-create` and `batch-update` keep their refusal: they span
  several entity files, and a folder mem has no commit to make that
  atomic. The `BOUND_EXCEEDED` refusal that can name no exit by a single
  relate names the list on both shapes (it spoke of a mem-repo only),
  and the quickstart's shape notice names the two commands that refuse.
  The receipt of a batch command reads "in one write per touched mem"
  (it read "in one commit", which a folder mem does not make).
- **An entity read reports one token figure (breaking).** `_tokens` in
  the structured reply of `memstead_entity` and of `memstead entity
  --json` was the size of the whole rendered document, frontmatter
  and opted-in relations included, while the `_tokens` line of the
  text was the size of the body. Both are now the token count of the
  rendered body, the figure a schema's declared bounds are judged on,
  and `_tokens_unfiltered_body` appears in both exactly when a section
  filter left a part of the body out (the structured reply carried it
  for every filter). A part is a section the entity holds or the
  relationships block, which a filter keeps only under the key
  `relationships`; a filter that named every section and not the block
  reported no unfiltered figure before. The unfiltered figure is the
  `_tokens` of the same read without the filter: on a third-party body
  it now counts the containment notice and delimiters as `_tokens`
  does, where it was the smaller number before. The entities of
  `memstead export --format json` carry the same body figure. A caller
  that sized reads by the structured figure sees smaller numbers.
- **A search hit carries the token figure of the read (breaking).**
  The `tokens` of a hit, the `_tokens` on its line in the text, and
  the `_total_tokens` they sum to were the size of the stored file,
  frontmatter included, so a hit announced 92 tokens for an entity
  whose read reported 57. A hit now carries the `_tokens` an
  unfiltered read of that entity reports, computed by the same
  function, on `memstead search`, `memstead_search` and the metadata
  listing; a caller that sizes a read from the hit gets the number the
  read will state.

- **A schema package that is present and does not load is named with
  its fault (breaking).** `SCHEMA_LOAD_FAILED` is a code of the error
  index: its details carry the package (`name@version`), where it
  lies and what the loader said. Every path that resolves a pin
  answers a present, broken package with it, where it answered
  `SCHEMA_NOT_FOUND` and sent the reader to install a package that
  was there: boot and a mount made beside a running server (the mem
  is quarantined with that reason), `mem set-schema` (also on a
  quarantined mem and below boot), `mem init`, `mem fork --remote`,
  the schema read by ref (`memstead schema <ref>`, `memstead_schema`)
  and the conformance read's target schema. That read resolves its
  target once, also where no mem is in service to be judged against
  it: there a broken ref, and one that names no package, came back as
  an empty result with exit 0. `mem set-schema` and
  `mem fork --remote` give this answer, and `SCHEMA_NOT_FOUND` for a
  package no source holds, also while another mem of the workspace
  is out of service, where they answered `MEM_VIEW_STALE` about that
  other mem before the target was looked at. `mem mount` answers a pin
  that does not resolve with the code of the cause, no longer with
  `INVALID_INPUT` and a code in its message. One broken package in a
  mem-repo's registry no longer takes every mem of the workspace out
  of service: the registry is read package by package, and the mems
  pinned to the other packages serve. `pull --all` goes on moving the
  registry ref when it brings such a package, names it with its fault
  in a notice, and quarantines the mems pinned to it; `reload --full`
  names it under `failures` as `schema-package:<name@version>`, and a
  `reload` of a mounted mem whose package broke since boot quarantines
  the mem and says so. A quarantine keeps the reason
  `SCHEMA_LOAD_FAILED` while the package stays broken, and `reload` or
  `pull --all` bring the mem back once a corrected package is
  installed or pulled. A folder package is matched to its pin through
  a YAML read of its manifest, so `name: 'x'` and a version with a
  trailing comment match as the plain spellings do. Where a source
  holds the pinned name at another version only as a package that
  does not load, the `SCHEMA_NOT_FOUND` trail says so under
  `versions_failed_to_load`. The line `pull --all` prints for a mem
  out of service reads `is quarantined` (it read `is still
  quarantined`, also for a mem the pull itself took out of service),
  and the `MEM_QUARANTINED` message says the mem is out of service
  where it said the mem failed to attach at boot, which was untrue of
  a mem quarantined later.
- **A verb whose subject is a mem out of service answers for that mem
  (breaking).** The entity verbs that lock the whole workspace
  (`rename`, `retype`, `delete`) and a `mem fork` of a local source,
  `--adopt` included, answered `MEM_VIEW_STALE` when the entity's mem
  or the fork's source was quarantined, and with two mems out of
  service they named whichever one the lock met first. They now answer
  `MEM_QUARANTINED` for the mem that was named, with its reason, as
  every other verb that names it does. A verb that is given such a
  mem's name for a new mem answers the same: `mem fork` and
  `mem rename` (they answered `MEM_VIEW_STALE`), `mem init` and
  `memstead_mem_create` (they answered `MEM_STORAGE_RESIDUE_DETECTED`,
  as if the mem were left over from an earlier session) and
  `mem mount` (it answered `MEM_NAME_COLLISION`). A verb whose subject
  is a mem in service still refuses `MEM_VIEW_STALE` while another mem
  is out of service, where it reads the whole workspace. The repair of
  a mem out of service with `mem set-schema` reads no other mem and is
  no longer refused for one: with two mems quarantined, each repair
  answered `MEM_VIEW_STALE` about the other mem, and neither could be
  brought back before the other was taken off the roster.

### Fixed

- **A command's advice after a refusal is a sentence of its own.**
  Where the command line adds its own recovery step to an engine
  refusal (`context` on a text that matches several entities, `changes`
  without a mem, `list`, `uninstall`, `schema install`), the two ran
  together without a stop wherever the engine's message ended without
  one. The message now ends with a stop before the advice.
- **`context` given an id that names no entity searches its path
  within the mem.** The fallback search took the whole id as its text,
  the mem's name included, across every mem. Bodies carry the names
  their authors wrote, so for a branch mounted under two names the
  answer depended on the name the id carried (candidates through one,
  not found through the other), and a candidate was listed once per
  mount name. An id of a mounted mem is now searched by its path
  within that mem; any other text is searched as before.
- **`memstead schema <ref>` for a ref no source holds lists the
  installed packages.** The refusal's `details.available`, which the
  command line prints as the list of schemas to choose from, named the
  built-in schemas alone there, while
  `memstead_schema` listed the packages installed in the workspace
  too. Both now carry the same list.
- **A refused `review-mark set` recommends nothing a mark refuses.**
  On a folder mem a state that is no timestamp was refused in the
  sentence of a changes cursor, which offers the empty string and the
  empty-tree sentinel; `review-mark set` refuses both. The refusal
  (`INVALID_CURSOR`, details unchanged) now names the head
  `memstead review-mark list` shows and `memstead review-mark clear`,
  and says that a mem nothing was written to has no state to mark.
- **The reload report says what `mems_quarantined` lists.** The field
  of a full reload names the mems that refresh took out of service. A
  one-shot `memstead reload --full` boots with a broken mem already out
  of service and reports an empty list, which read as "none
  quarantined". The help of `--full` and the tool's parameter text now
  say so and point to health. The description of `memstead_reload`
  named a retired report field (`mem_removals_skipped`) and said a
  removed mem leaves the roster only on restart; it now lists the
  fields the report has (`mems_unmounted`, `mems_quarantined`).
- **The overview lists a cluster's members in one order.** The member
  list of a cluster came out in the iteration order of a hash map, so
  `overview --include community_members` read differently from call to
  call over an unchanged graph. Members are listed in id order.
- **A running server's schema switch reaches the stored mount record
  when another process switched before it.** A server wrote the mount
  records that differed from the ones it booted with. After another
  process had switched a mem's schema and the server had reloaded, a
  switch by the server back to the schema of its boot wrote nothing,
  and the mount record contradicted the mem's own pin
  (a `SCHEMA_PIN_MISMATCH` warning from then on). The switch now compares
  against the mount records as they are stored.
- **A refused cursor names the changes read of both surfaces.** The
  `INVALID_CURSOR` messages and the refusal of a review-mark diff on a
  mem without a mark told a command-line caller to use
  `memstead_changes_since`, a name only the MCP surface has. They now
  name `memstead changes` for the command line beside it. A review
  mark refused on a folder mem is refused in the words of a folder
  cursor (a timestamp), no longer as a commit that is not known.
- **A search told only what to exclude leaves it out.** `memstead
  search --exclude <term>` without search text dropped the exclusion
  and listed everything; it now returns every entity except the
  matching ones, as the MCP query with only `not` does.
- **`changes --since` on a folder mem takes every RFC3339 timestamp.**
  The cursor was accepted in the one 24-character form the engine
  emits and refused `INVALID_CURSOR` otherwise, so
  `2026-12-09T14:29:43Z` was called no timestamp. A cursor is now read
  with or without fractional seconds and with `Z` or a numeric offset,
  on the command line and over MCP. The `head` a call returns stays in
  the engine's form. `memstead review-mark set` on a folder mem reads
  the same forms, as its help says it does, and stores the mark in the
  engine's form.
- **The reload notice of a write names a command that exists.** When
  a mem had moved under a command by more entities than the notice
  lists in detail, the text pointed to `memstead changes-since`, or for
  a mass change to the MCP tool `memstead_changes_since`; the command
  line has neither. Both now name `memstead changes --mem <mem>
  --since <head>`.
- **`health --mem` reports a read-only mount.** `memstead health --mem
  <name>` and the scoped `memstead_health` refused `UNKNOWN_MEM` for a
  mounted mem that is read-only. The scope now takes every mounted mem
  and reports what the unscoped report holds for it.
- **`context` and `relations` say that a buried id is buried.**
  `memstead context` given a buried id fell back to a text search and
  answered not found, or with the cluster of some other entity; it now
  refuses `ENTITY_BURIED`, whether the id is still cited or not.
  `memstead relations` given a buried id that is still cited listed
  the citing edges without a word about the burial; the listing now
  opens with a line that names it, and `--json` carries `_buried`.
- **`context --json` prints one document when it finds nothing.**
  `memstead context --json` given a text that matched no entity, or
  several, printed a JSON document of its own and then the refusal
  envelope, two documents no JSON reader takes. It now prints the
  envelope alone; the candidates of an ambiguous text are in its
  `details`. The text output is unchanged.
- **A prose link to a buried entity is read as that.** A body
  wiki-link with no relation behind it whose target is buried read
  `DANGLING_LINK_NOT_RELATED` while another edge cited the target (the
  repair it names, a relate, is refused for a buried entity) and
  `DANGLING_LINK_TARGET_MISSING` otherwise. It now reads
  `DANGLING_LINK_TARGET_BURIED` in both states, a fourth kind in the
  closed list, wherever the kinds are read (`health --include
  dangling_links` and `integrity`, `overview --include
  dangling_links`, `health --strict`, an acknowledgement's code). Its
  repair names the three ways out: restore the target, point the link
  at a successor, remove the link. An edge with a relation row to a
  buried entity is no dangling link, as before.

## [0.30.0] - 2026-12-09

### Added

- **Health reads the shape of a mem.** `memstead health --include
  vital_signs` and `memstead_health` report, per mem under `readings`,
  seven figures of how the front is shaped. The list is closed, and
  each reading names its cure (`tidy`, `remodel`, `relate` or `none`):
  - `type_share`: the share of a declared type among the live entities
    (cure: the remodel skill).
  - `uncited_share`: per declared type and relation set, the share of
    entities no such edge points at, with those entities listed (the
    tidy skill).
  - `hub_degree`: per type, the highest and the ninetieth-percentile
    degree, with the top entities listed (the remodel skill).
  - `depth`: from the declared entry types, the hops to every entity as
    highest and ninetieth percentile, and the count that cannot be
    reached (relating entities).
  - `clusters`: the cluster count, the largest cluster's share and the
    count of single-entity clusters (the remodel skill). The partition
    is run on the mem's own graph with the resolution and seed its
    schema declares, so it is not the workspace-wide one the overview
    shows; an entity without an edge is a cluster of one.
  - `components`: the count of connected parts and the largest one's
    share (relating entities).
  - `citing_buried`: the count of live entities that cite a buried
    entity of the same mem (relating entities).
  The readings walk the live entities of the one mem and the edges
  between two of them, and report the same figures for the same state,
  whatever stands beside the mem and under whichever name it is
  mounted: a reading reads the mem's own entities, edges, burial
  records and pinned schema, and nothing else.
  `type_share`, `uncited_share` and `depth` read `not_declared` on a
  schema that declares none, never zero. They are computed when the
  axis is asked for, with every list capped as the axis caps its lists.
  - A schema may declare steps on a figure of a reading: `readings:`
    in the manifest, each entry a `kind`, what the kind reads (`type`,
    `relationships`, `entry_types`) and `thresholds` per figure with the
    levels `notice` and `warn`. `memstead_schema` carries the
    declarations. A figure at `notice` or `warn` is listed beneath its
    reading; one at `warn` fails `health --strict` with the new
    condition `MEM_READING_WARN`, named with its figure, its value and
    its cure, and not acknowledgeable. The strict run reads the
    readings of a mem whose schema declares a step, and its `Evaluated`
    line (`strict.evaluated`) then lists `readings`.
  - No reading refuses a write. A `limit` on a reading, or a level
    beyond `warn`, fails at load (`SCHEMA_VALIDATION_FAILED`), as does
    every other declaration the engine cannot read.
  - The health coverage note on `vital_signs` says so: the counts stay
    descriptive, and a declared step on a reading is held by the strict
    run.
  - The plugin's skills read the readings they are named as the cure
    of: `/remodel` takes `type_share`, `hub_degree` and `clusters` at a
    declared `notice` or `warn` as candidates beside its signals, and
    `/tidy` takes `uncited_share` as a finding.
- **A delete names the successors of what it buries.** `memstead
  delete --successor <id>` (repeatable) and `successors` on
  `memstead_delete` take the entities that carry the deleted one's
  substance on: live entities of the same mem. The burial record keeps
  them and the delete's reply repeats them (`successors`).
  - A reader is led on. The read of a buried entity shows them
    (`_buried.successors`, the lines `_buried_successors` and
    `_buried_live_end` in the text, and the notice) and follows a
    successor that was buried in turn through its own record:
    `live_end` names the live entities the line ends at, `ends_buried`
    the buried ones it stops at, and with an empty `live_end` the
    notice says that the line ends buried. A buried search hit carries
    `successors` and names them in its summary line.
  - A successor that cannot stand refuses the delete with the new code
    `INVALID_SUCCESSOR`, before anything is staged. `details.refused`
    names each with its reason: `not_found` (nothing is written at the
    id), `buried`, `other_mem`, `self`, and `nothing_buried` for any
    successor on a delete that buries nothing (a folder mem, a stub).
    `memstead delete --dry-run` takes the same check and refuses the
    same way; otherwise its preview lists the successors.
  - The record follows the mem. A rename of a successor rewrites the
    records that name it in the commit that moves it. A deletion a
    proposal merge lands keeps the successors the proposer named where
    they hold in the target (an entity the merge creates, or one that
    stands and that the merge does not remove). A sealed archive keeps,
    for a cited buried entity, the live entities its successors lead
    to, so an installed mem names what carries it on.
  - `DeleteEntityArgs` gains the field `successors` and
    `Engine::delete_entity_with_ctx` a parameter of the same name;
    `BurialRecord::sealed` and `BurialSidecar::sealed_for_archive` take
    the live end. Embedders pass an empty list to keep what they had.
- **The plugin's tidy skill makes room where a mem's bounds call for
  it.** `/tidy` reads the health axis `bounds` with its other findings.
  When a bound over a mem or a type (`entity_count`, `total_tokens`)
  stands at `warn` or above, it takes one more step: it reads the
  type's guidance and burial declaration, proposes burials in a stated
  order (uncited entities first, then entities whose substance a newer
  entity already carries, then cited entities condensed into one where
  the type's burial declaration allows it), and applies what was
  approved: every burial with a note, and with `successors` naming the
  entity that carries the buried one on wherever one does. Where the
  declaration asks for a check, the entity waits for it and the skill
  never records that check itself. With every bound below `warn` it
  proposes no removal for room, and a bound on one entity is answered
  on that entity. On a folder mem, where a delete is final, it proposes
  shrinking and splitting first, names every removal as final on that
  storage and calls none a burial. The skill roster is unchanged.
- **A schema declares bounds on the front of a mem.** A type, and the
  schema manifest for the whole mem, take a `bounds:` list. The kinds
  are a closed list: `entity_count` and `total_tokens` (of a type or of
  the mem), `entity_tokens` (one entity), `section_tokens` (one section
  of one entity), `section_share` (a section's share of its entity,
  with an upper and a lower end, read from a declared entity size
  upward) and `edge_count` (the edges of a relation set in a direction
  on one entity). Each bound maps values to the steps `notice` and
  `warn` by ascending thresholds. A malformed declaration refuses at
  load and names the declaration and the fault: an unknown kind, steps
  out of order, a section the type does not declare, a relationship
  outside the vocabulary, a share outside zero to one, a lower end at
  or above the upper, a part the kind needs and lacks.
  - A write says how full the mem stands. Where a create, an update,
    a relate or one of their batch forms leaves a bound it touched at
    `notice` or at `warn`, the reply carries the warning
    `BOUND_APPROACHING` with the kind, what the bound is about
    (`scope`), the value, the thresholds and the step. It is announced
    in the reply of every such write that succeeds, not only when a
    step is crossed, and nothing is refused on it. A write touches the bounds of the mem and
    of the types it wrote entities of, the own bounds of each entity
    written, and the own bounds of the entity at the other end of each
    edge it added, removed or made count (an edge to an id that only
    now holds a live entity), where that end lies in the same mem.
  - One unit. A bound's token figure for an entity is the figure a read
    of it states in the `_tokens` line of its text; a section's figure
    is that of a read narrowed to the section. Only live entities
    count: a buried entity takes part in no bound, and an edge counts
    when both its ends are live entities of the mem.
  - Measured where it can be acted on. A bound has a value for a mem
    the workspace can write. A mem it serves read-only (an installed
    archive, a branch mounted read-only) shows its declarations in the
    schema reply and no value on the overview, on an entity read or on
    the health axis, and it fails no strict run: its reader can change
    nothing of it, and its fill is read in the workspace that writes
    it.
  - Where a writer sees it. The overview's entry for a mem lists every
    count and total bound, the mem's and each type's, with value,
    thresholds and step, also below the first step. `memstead_schema`
    carries the declarations at lite and at full verbosity (`bounds` on
    the schema and on each type), and `memstead type` states a type's in
    words. An entity read shows the entity's own bounds at `notice` or
    above (`_bounds` on the structured reply, closing lines in the
    text).
  - `memstead health --include bounds` lists every bound at `notice` or
    above with per-step counts. A bound at `warn` fails `health
    --strict`: `BOUND_WARN` for a bound on one entity, `MEM_BOUND_WARN`
    for one over a mem or a type, neither acknowledgeable. One at
    `notice` never does. The strict run evaluates the axis
    on every workspace, so its report and the coverage line of every
    health report name `bounds` whatever the schema declares.
  - A bound may declare a `limit`, at or above its steps. A write that
    would leave the value above the limit and higher than it stood
    before is refused with `BOUND_EXCEEDED`, before anything is staged;
    the details carry `kind`, `scope`, `limit`, `value_before`,
    `value_after` and `exits`, the ways out from the closed vocabulary
    `remove_entities`, `shrink_content`, `split_entity`, `remove_edges`
    (only those the engine would itself take). A write that would pass
    more than one limit is told of all: the details are the first
    bound's, `also` lists the others in the same shape with their own
    exits, and the message says how many more there are. An entity
    read shows every bound that declares a limit and measures something
    on the entity, whatever its step.
    The rule is growth: a write that lowers a value or keeps it passes
    however far above the limit the mem stands, so a full mem can be
    worked on and worked down, and the engine never chooses what leaves.
    Asked on create, update, relate, retype, the three batch forms (on
    their net effect, whole or not at all), a create onto a buried id, a
    proposal merge and the conflict resolution; the rehearsal
    (`dry_run`) answers with the refusal the real call would give. A
    retype is refused where the entity would stand above a bound of the
    target type, and a write through one mount name of a branch is
    judged under every writable name the branch is mounted under.
    Loading, pulling, fetching, installing and a schema switch never
    refuse on a bound: a mem above a limit loads and reads, every bound
    surface serves it with `limit` and the step `over`, the health axis
    counts it under `over`, and `health --strict` fails on it.
  - A batch that writes through two names this workspace mounts one
    branch under is refused whole with `INVALID_INPUT` before anything
    is planned, on `batch-create`, `batch-update`, `batch-relate` and
    the list form of `memstead_relate`. It used to commit the branch
    once per name: the second commit met the first as a foreign write,
    the batch landed in part under `RENAME_PARTIAL_FAILURE`, and its
    rehearsal had promised a clean apply.
  - No built-in schema declares a bound, and a schema that declares
    none reads as before on every one of these surfaces. The authoring
    guide (section 8e) carries a worked example of each kind.

- **A delete on a mem with history buries, and the entity stays
  readable, findable and restorable.** On a git-branch mem every
  delete (`memstead delete`, `memstead_delete`, a deletion a proposal
  merge lands) writes a burial record in the same commit, under
  `.memstead/burials/` on the mem's branch: title, type, one line of
  summary, the write that last held the body, the note. The id stays
  addressable:
  - `memstead entity <id>` and `memstead_entity` return the last body
    from history and say that the entity is buried: `_buried` on the
    envelope, and in the text `_buried:`, `_buried_body:` and
    `_buried_last_write:` (the write that last held the body) in the
    frontmatter plus a closing notice. A relationship whose target is
    buried carries `target_buried: true`, also in `memstead relations`.
    A bare slug that only a buried entity carries resolves to it.
  - `memstead search --include-buried` and `memstead_search` with
    `include_buried: true` also match the burial records, on title,
    type and summary, never on the body, by whole words with case and
    diacritics folded as on the front (`cafe` finds `Café`), each of
    the three matched on its own (a phrase is inside one of them or
    matches nothing). Every hit
    then carries `layer` (`front` or `buried`) and the facets count
    `by_layer`, with both keys, a zero included. Without the opt-in a
    search answers as before and never returns a buried entity, under
    any filter.
  - The entity's history reads on, the burial being one touch.
  - A create under the same title lands on the buried id through the
    ordinary write gate, removes the record in the same commit and
    answers with the warning `BURIED_ID_ADOPTED`. The history then
    covers both lives.
  - A buried entity takes no update, rename, retype, outgoing edge or
    second delete, and no other entity can be renamed onto its id: the
    new refusal `ENTITY_BURIED`, which names the restore. An edge added
    from a live entity to a buried one lands with the new warning
    `EDGE_TARGET_BURIED`, resolves, and is no dangling link and no stub
    in health or `status` (`_stub_kind: buried`). `batch-create`,
    `batch-update`, `batch-relate` and a `memstead_relate` list carry
    both notices per entry, rehearsed and real.
  - A graph walk (`related_to`, `expand_via`) does not pass through a
    buried entity: entities that cite the same buried one are not
    neighbours for that. A walk that starts at a buried id still finds
    what cites it.
  - A buried entity is in no count, distribution or community, and
    loading a mem reads no buried body.
  - A `.mem` archive seals, as `.memstead/burials.json`, a reduced
    record (title, type, when it was buried) for each buried entity a
    live one still cites, and nothing of the others: no summary, no
    note, no identity, no body. The provenance member no longer names
    it either (see Changed). Deleting an entity and then publishing
    the mem publishes nothing of it beyond what a citation already
    shows. On an installed mem such an id answers with the record and
    `body: not_carried`, and the edge to it resolves. An archive whose
    records name an entity it also carries, or are keyed by something
    that is no entity slug in normal form, is refused.
  - A proposal merge buries what it deletes and restores what it
    creates onto a buried id, as the direct verbs do, and its receipt's
    `warnings` carry `BURIED_ID_ADOPTED` and `EDGE_TARGET_BURIED`. The
    burial record of a merged deletion points at the proposal and
    repeats none of its words: the merge's note and the disposition's
    reason stay in the proposal record.
  - `memstead delete --dry-run` says what the delete would leave
    (`would_bury` in JSON, a `Leaves:` line in text), and for a stub
    that the reason is the stub: it has no body on any storage.
  The delete responses carry `buried: true|false`, and the CLI says in
  words which it was.

- **A schema says whether a cited entity may be buried.** A type may
  declare `burial.cited` with one of three values. `refuse` is the
  default and what a type without the key does: the delete of an entity
  that a writable mem still cites refuses `HAS_INCOMING_REFS`, as
  before. `allow` buries it. `check` (with a `check_kind`: an engine
  kind or an `x-` kind) buries it only when it carries a fresh
  confirming check of that kind on its current content by an identity
  that wrote none of it, the standing the self-check transition gate
  reads, with the checker compared with every writer of the entity
  itself and no one else (every write that changed the entity's file,
  read from the mem's own history), and a record carried across a
  gated transition not counted. A check counts as one of the entity
  when the write it names (`checked_write`) is a write of that entity
  in the mem's own history: a record that stands among a mem's rows by
  the mem's name alone, or one that names no write, buries nothing.
  The newest record under the entity's id decides, and one that cannot
  be placed refuses.
  Without a confirming check the refusal's `details.burial_check` names the kind and
  the standing, and the message says so. The citing entities are
  not rewritten, their `_hash` stays and their edges resolve to the
  buried entity. An uncited entity is buried freely under every value,
  a deletion that a proposal merge lands follows the same declaration,
  and on a folder mem, where a delete is final, nothing changes.
  - The delete response lists the entities that still cite what was
    buried under `cited_by` (omitted when empty), and the CLI prints
    them. `memstead delete --dry-run` says what the declaration comes
    to (`cited_burial` in JSON: the policy, and under `check` the kind
    and the standing), and that a delete it would refuse leaves the
    entity as it is.
  - The declaration rides `memstead_schema` at lite and at full
    verbosity (`burial` on the type), and `memstead type` says it.
  - `memstead health --include vital_signs` gains
    `citing_buried_entities`: the live entities with an edge to a buried
    one, each with its buried targets. A reading, never a refusal.
  - A value outside the three, `check` without a kind, or a kind under
    another value refuses at schema load and names the allowed values.
    The authoring guide describes the declaration (section 8d).

### Changed

- **A delete on a folder or in-memory mem says that it is final.** The
  behaviour is unchanged: such a mem holds one state, no burial record
  is written and the id names nothing afterwards. New is that the
  delete response carries `buried: false`, the CLI output says the
  delete was final, and the workspace-shape disclosure of `quickstart`,
  `init` and `mem-repo init` names the difference.
- **A read of a deleted entity on a git-branch mem no longer refuses
  `ENTITY_NOT_FOUND`.** It answers with the buried entity (see Added).
  An id that never existed still refuses `ENTITY_NOT_FOUND`. A caller
  that used the refusal to confirm a delete reads the delete response's
  `buried`, or the `_buried` block, instead.
- **The MCP server instructions grew past 12.8 kB** (now within
  13.1 kB) to say what a delete leaves.

- **The `llms-txt` export names each entity's own address.** The type
  line of every entity in the document (`memstead export --format
  llms-txt`, and `/llms-full.txt` on a deployment) now ends with the
  address of that entity's page: absolute under `--base-url` or on a
  deployment, the document-relative `entity/<id>` otherwise. A reader
  holding only this document could not cite an entity before, because
  the id appeared in other entities' links but never in the entity's
  own block.

- **The provenance member of a `.mem` archive speaks of carried
  entities only.** `.memstead/provenance.json` used to keep the newest
  noted record of every id the mem's history knew, so a deleted
  entity's id and the note of its delete left with the archive, and
  so did an id renamed away. It now holds one record per entity the
  archive carries and nothing else, and never takes the note of a
  delete as the rationale of an entity that was brought back after it.
  An installed mem answers `memstead entity <id> --provenance` for the
  carried entities as before.

### Fixed

- **A rehearsed create on a folder mem says that it is a rehearsal.**
  `memstead create --dry-run` on a folder mem printed the heading of a
  landed create (`# Created ...`) although nothing was written; it now
  prints `# Dry run — would create ...`, as on a mem-repo.
- **A mem's check rows belong to its branch, under every name.** A
  git-branch mem keeps its check rows on a ref beside its branch, and
  that ref was named after the name a workspace mounts the mem under.
  Three things followed. `memstead mem rename` moved the branch and
  left the rows behind: the renamed mem read as never checked, and
  after a rename away and back an older confirming record stood where
  a later failed one had been recorded. A second mount of one branch
  under another name kept a second set of rows, so a record made
  through one mount was not read through the other. And the rows a
  deleted mem leaves as its record were read by a mem that was forked
  or mounted under the name later. Now:
  - The ref is named after the branch (`refs/memstead/checks/<branch>`),
    so every mount of a branch reads and writes one set of rows, each
    read under the name the mem has in the workspace that reads it.
  - A rename moves the ref in the transaction that moves the branch.
  - A fetch reads the rows of a branch's ref under the mem's name as it
    stands, as a local read does. Rows recorded while the mem carried
    another name were dropped on the way into another workspace.
  - A delete keeps the rows listed under the mem's name, as before
    (`memstead checks --mem <name>`), and marks them as a deleted
    mem's (`refs/memstead/checks-vanished/<name>`). A fork or a rename
    that takes the name sets them aside
    (`refs/memstead/checks-retired/<name>/<tip>`), and neither a mount
    under the name nor a mem made anew under it reads them.
  - Rows an earlier engine kept under a mount's name, where that name
    differs from the branch's, stay that mem's rows: they are read
    beside the branch-named ref, through every name the workspace
    mounts the branch under, and united into it when the mem is
    pushed or renamed. The same holds for rows the workspace's ledger
    file keeps under such a name. Where a branch of the mount's name
    stands in the store and keeps its own rows on the same ref, the
    rows that name a write of this mem are this mem's. No row is lost, and in a workspace that mounts
    every mem under its branch's name no ref moves at all.
- **The delete guard counts a citation through any mount name of the
  entity's branch.** One branch may be mounted under two names, and
  each mount serves the same entity under an id of its own. The guard
  counted the referrers of the id the delete named, so an entity cited
  as `alias--a` was deleted through `kept--a` without a refusal. It
  now counts the citations of the entity under every name this
  workspace mounts its branch under, on a direct delete, on a deletion
  a proposal merge lands and in the preview.
- **A running server no longer keeps saying that a link's target is
  missing after the target arrived.** A server reloads one mem at a
  time. When it parsed a citing mem before it had caught up with the
  mem the link points into, health carried the warning
  `SUSPICIOUS_NESTED_PREFIX` ("target missing") for that link on every
  later call, until a restart or an explicit reload, while the same
  reply listed nothing dangling. Every reload now clears the pending
  warnings whose target the store holds, as a boot always did.
- **A check of an entity no engine write names records the write it
  saw.** A check row names the write whose result the checker saw
  (`checked_write`), read from the notes the engine's own writes
  leave. An entity whose file was committed to the mem's branch by
  hand has no such note, and its check rows named no write. On a
  storage with history they now name the last write of the entity's
  file.
- **A fork or a mem rename no longer cuts an entity's writers off.**
  The independence reading of a check compares the checker with the
  identities that wrote the entity, read from the mem's own record. A
  fork starts on its source's history and a renamed mem keeps its own,
  both with notes under the earlier mem name, and those notes were not
  found under the new one: an entity's story began at the fork or the
  rename. Until the next write every check there read `unconfirmable`,
  and after one write by a third identity the check of the entity's
  own creator read `confirmed_independent`. Every note of a mem's
  record is now read under the mem's name as it stands. This holds
  wherever the reading is served: the checks axis, the
  `transition_requires_checks` and `transition_requires_self_check`
  gates, and the burial policy's check.
- **A running server no longer serves a citing entity as if its target
  in another mem were untouched.** `memstead_entity` probed only the
  read entity's own mem for writes by other processes, and a
  mem-scoped `memstead_health` only the scoped mem, so a target that a
  sibling process had buried (or created, or deleted) in another mem
  was read from the view taken earlier: no buried mark on the edge, a
  count of zero for the front that cites the buried layer, and in the
  older case a link reported dangling whose target had arrived. The
  entity read now probes the mems its own edges point into, and health
  probes every mem.
- **The `memstead_delete` description no longer promises that PART_OF
  children survive a delete of their parent.** The engine has always
  refused that delete with `HAS_INCOMING_REFS`, a child's edge being an
  incoming reference like any other; the sentence was wrong.
- **`memstead delete --json` on a folder workspace reports the edges it
  removed.** `relations_removed` there carried the number of read-only
  referrers instead of the edge count the mem-repo path and MCP report.
- **A search no longer panics on a title or section whose characters
  change length when lowercased.** The summary snippet was cut with
  byte offsets of the lowercased text (`İ` grows by a byte there), so a
  match after such a character could land inside another one. Over MCP
  the call was never answered. The cut is now made on the original
  text's own offsets.

### Security

- **`serde_json` 1.0.157 and `curve25519-dalek` 5.1.0.** The lock moves
  past RUSTSEC-2026-0649, -0650 and -0659 (`serde_json`: a stack
  overflow on deeply nested untrusted input, a `RawValue` read that
  skipped validation, a non-UTF-8 error message) and RUSTSEC-2026-0620
  (`curve25519-dalek`: a scalar-multiplication bug in the AVX-512
  backend). No engine code changed for them.

## [0.29.1] - 2026-11-26

### Added

- **`[checks.owners]` names the owner of an identity exactly.** Under
  `[checks] independence = "owner"` a workspace can map an identity to
  its owner in `.memstead/workspace.toml` (`"hub/machine-1" = "anna"`);
  the map is read before the part before the first `/`, on the
  checker's side and the writer's alike, wherever independence is
  read. It is for a history whose identities follow an older
  convention: check rows are append-only, so a key named before the
  convention changed cannot be renamed, only read correctly. An
  identity not in the map keeps the prefix reading, and under the
  `identity` policy the map has no effect. 0.29.0 refuses the key, so
  set it once every engine that reads the workspace knows it.

### Fixed

- **A mem delete no longer destroys a branch of another git
  directory.** A workspace with its own mem-repo that mounted a branch
  out of a second workspace's git directory deleted that branch there,
  while the second workspace's roster still named the mem. `mem delete`
  now destroys storage only in the workspace's own mem-repo; for such a
  mount it refuses before anything changes and names `mem unregister`,
  which takes the mount off and leaves the other git directory as it was.
- **A folder mem's delete no longer removes another mem's storage
  inside its folder.** With folder mems `team` and `team/sub` nested on
  disk, deleting `team` removed the folder of `team/sub` while the
  roster still named it. The delete now refuses when its folder holds
  the storage of any other mount the roster names (a folder, an archive
  or a git directory), and names the mems that have to leave first.

## [0.29.0] - 2026-11-26

### Library surface

- **`MemMountParams` gains `check: Option<bool>`, `MemMountResponse`
  gains `check: bool` and `checks_refused`.** A program that builds the
  parameters as a struct literal adds `check: None` to keep a mount's
  meaning as before.

- **`McpServer::with_default_role` joins the library promise**, with
  `Role` re-exported beside it. A program that builds one server per
  caller sets the role a call that declares none records, as it sets
  and pins the identity; a role the call declares still wins. The
  method's behaviour is unchanged; before, it was public but not on the
  list, so it could change in any release.

### Added

- **A mount grants checking apart from writing.** A roster row carries
  `check: true|false` beside its capability, set with `memstead mem
  mount --check true|false` and shown by `memstead mem list`. A
  read-only mount granted `check` records checks (of every kind) and
  nothing else: every mutation still refuses `READ_ONLY_MOUNT`, and
  nothing in the store moves but the mem's checks ref. A writable mount
  denied `check` writes as before and refuses every check with the new
  code `CHECK_NOT_GRANTED`, recording nothing. A row without the field
  records checks exactly when it is writable, as every row did on
  0.28.0. A grant another process changes on the roster takes effect at
  the engine's next operation. A host can so give "approve" as a right
  of its own: write without check, check without write. Measured on
  0.28.0: a check needed a writable mount, so whoever could write a mem
  could also confirm another person's entity in it, and a reviewer
  could not be given checking without writing.

- **Independence can compare identity owners.** A workspace can set
  `[checks] independence = "owner"` in `.memstead/workspace.toml`:
  the author-checker independence reading then counts two identities
  as one party when their parts before the first `/` are equal (an
  identity without `/` is its own owner), so a host that gives one
  person several keys (`anna/laptop`, `anna/agent`) keeps independence
  between people. Every reading follows it: the health checks axis,
  the gates (`transition_requires_checks`,
  `transition_requires_self_check`), the due reading and archive
  sealing. Records keep the full identity. The default, `identity`,
  is the 0.28.0 reading; an unknown value refuses when the workspace
  loads. Set it alike in every workspace of a store, or two of them
  read the same rows differently.

### Changed

- **A git-branch mem keeps its check records in its store.** Until
  0.28.0 every check landed in the ledger file of the workspace that
  recorded it (`.memstead/state/checks/checks.jsonl`), and the store
  carried a mem's rows only as last published by a `push`. Measured on
  0.28.0 with a store and two workspaces that mount one of its mems:
  a check recorded through one workspace read `never_checked` in the
  other, in the store's own workspace and through `entity
  --provenance` there, and a copy of the mem-repo carried no check at
  all. A git-branch mem's rows now live on one ref per mem beside its
  branch, `refs/memstead/checks/<mem>`, in the mem-repo that holds it.
  Every workspace that mounts the mem reads the same rows and the same
  standing from there, an engine already running reads a new row at
  its next operation, a mirror of the mem-repo carries them, and
  `memstead mem mount --remote` brings an adopted mem's rows with its
  branch. A check still moves no mem branch, no registry ref and no
  content hash. Concurrent recorders in several engines and workspaces
  never lose a row: an append that lost the race to another writer
  reads again and retries. `push` pushes the mem's checks ref beside
  the branch (`push --all` every mounted mem's), `fetch` and `pull`
  unite the remote's rows into the local ref; a row dated more than
  five minutes ahead is still refused, named, and kept on the remote.
  The single `__MEMSTEAD_CHECKS` branch earlier engines published is
  still read on a fetch or pull and no longer written. A folder mem, a
  mount that may not check (read-only without the `check` grant, or writable and denied it) and a
  workspace without git-branch storage keep their rows in the
  workspace's ledger file, which every reading still folds in.

- **Migration of existing check rows.** The rows a workspace's ledger
  file holds for its git-branch mems that may check (a writable mount
  not denied `check`, a mount granted it) move into those mems' stores when an engine of this version first opens the workspace, and
  again whenever the file grew since (an older engine appended to it).
  `memstead checks --migrate` runs the move on demand and reports it
  per mem. The move is idempotent and the file keeps its lines; a row
  present in both is read once. Before upgrading a store that several
  workspaces write, keep every workspace's state directory until the
  new engine has opened it, or run `memstead checks --migrate` in it:
  rows of a workspace deleted first are not in the store.

### Fixed

- **`memstead_diff` and `memstead_proposal_brief` follow the roster.**
  Every other MCP call reconciles the mount roster before it serves, so
  a mem another process withdrew refuses `MEM_UNMOUNTED`. Measured on
  0.28.0 in a view whose roster another process had emptied:
  `memstead_diff` of the withdrawn mem still answered with its history
  while `memstead_entity` refused. Both tools now reconcile first.

- **A roster change is named on the reply of the call that saw it,
  refusals included.** Every MCP call reconciles the mount roster before
  it serves, and a change (a mem added, withdrawn, or mounted again
  under another capability, storage, pin or check grant) is reported
  as `MEM_ROSTER_CHANGED`. Measured on 0.28.0: when the call was a
  write that then refused (`EXPECTED_HASH_REQUIRED`, `HASH_MISMATCH`,
  `ENTITY_NOT_FOUND`, an existing entity), or a `memstead_check`, the
  report was dropped, and since the reconciliation had happened no
  later call named the change either. The engine now keeps a report
  until a reply has carried it, and the server adds it to any reply
  that did not: on the text channel and under `warnings`.

- **A running engine follows a schema pin that another workspace
  moved.** A mem's pin is written where the mem lives: on the
  schema-and-config ref of its git directory, or in a folder mem's
  `.memstead/config.json`. A workspace that mounts the mem from there
  (a mem of another workspace's mem-repo, a folder mem another
  workspace also mounts) learned of a moved pin only when its engine
  started. Measured on 0.28.0 with a store, a workspace that mounts
  one of its mems writable, and that workspace's server running: after
  `memstead mem set-schema` in the store, the server's next write of a
  type only the new schema declares answered `UNKNOWN_ENTITY_TYPE`
  naming the old schema, and a type only the old schema declares was
  still written. So it stayed after `memstead_reload` of the mem and
  after `memstead_reload` with `full: true`, until the server was
  started again. The check the engine makes before every operation,
  and again under a write's locks, now also asks whether the mem's pin
  moved, and the mem is served under the new pin from that operation
  on: the write is validated against the new schema, the mem's
  entities are parsed under it, and the `_mem_schema` field of entity
  reads and write replies names it. No restart and no reload is
  needed, and a reload asked for follows the pin too. For a mem of a
  git directory the configuration is read only when the
  schema-and-config ref has moved since the engine last looked. Only a
  moved pin acts: a version, title, description, subject or sync state
  set on the mem, a schema installed beside it, or the pin of another
  mem of the same git directory does not reload the mem. A pin moved
  to a schema the workspace cannot resolve takes the mem out of
  service there, with the reason a start gives (`MEM_QUARANTINED`
  carrying `SCHEMA_NOT_FOUND`), so that no write is validated against
  a schema the mem no longer has; `memstead_reload` brings it back once
  the schema resolves. The workspace's own roster row keeps the pin
  the mem was mounted under, and the health read reports the
  difference as `SCHEMA_PIN_MISMATCH`, as after a start. A migration
  the workspace started itself keeps its target: its writes stay
  validated against it whatever is written into the mem's
  configuration. A server in the workspace that moves the pin follows
  through its own roster as before.

- **A reload of one mem brings a mem back whose schema was installed
  since the engine started.** A mem whose pin does not resolve is out
  of service, and its refusal says to install the schema and run
  `memstead_reload`. Measured on 0.28.0 in a running server: after the
  schema was installed, `memstead_reload` of that mem still answered
  `MEM_QUARANTINED`, because it resolved against the schemas read at
  the start; only `memstead_reload` with `full: true` and a restart
  brought the mem back. A reload of one mem now reads the schema
  sources again when the pin is not among the schemas the engine
  holds.

- **Every reply names a mem's schema pin from its configuration.** The
  engine binds a mem's schema from the pin in the mem's configuration
  and uses the pin on the workspace's roster row only where the
  configuration states none. Several replies named the roster row's
  pin all the same. Measured on 0.28.0 in a workspace that started
  after the owning workspace had moved a mounted mem's pin, the mem
  being served under the new one: `memstead_schema` asked by mem
  returned the old schema; the `_mem_schema` field of
  `memstead_entity`, `memstead_create`, `memstead_update`,
  `memstead_relate`, `memstead_rename`, `memstead_retype`,
  `memstead_delete`, `memstead_mem_delete` and `memstead_changes_since`
  named the old pin, as did `mem_schemas`, `_mem_schema` and the
  per-schema counts of `memstead_health` and the per-schema breakdown
  `memstead health` prints as text, the schema line and `_mem_schema` of
  `memstead_overview`, the `schema_ref` a `memstead_check` of kind
  `conformance` records, `memstead overview`, `memstead health --json`
  and `memstead export --format llms-txt`. With a roster row that
  carries no pin, `memstead_schema` asked by mem refused
  `SCHEMA_NOT_FOUND` for an empty name, in a plain mem-repo workspace
  too; `_mem_schema` was missing from those replies, the health read
  and the overview named an empty schema, and a check of kind
  `conformance` refused `INVALID_INPUT`. All of these now take the pin
  from one reading in the engine: the configuration's pin, the roster
  row's where the configuration states none. The same reading answers
  for the schema `memstead_mem_set_schema` names as the settled pin
  when it starts a migration, for the pin a conformance check is fresh
  under, for the schema a process mem must be pinned to, and for
  `memstead mem list`, `memstead workspace dump` and `memstead export
  --format json`, which read the configuration before and answer as
  they did. Where roster row and configuration name the same pin no
  reply changes. During a migration a workspace started itself the
  replies name the settled pin and the target as before. A start
  beside a roster row that names another pin still raises
  `SCHEMA_PIN_MISMATCH` with both values.

## [0.28.0] - 2026-11-23

### Security

- **A workspace resolves, from another mem-repo, only the schemas its
  mounted mems pin.** A workspace that mounts mems of another
  workspace's mem-repo reads the schemas installed there, so that a
  mounted mem resolves its pin without a second install (since
  0.26.1). It read all of them. A caller in a workspace that mounts a
  mem `alpha` and not a mem `gamma` of the same mem-repo could read
  the schema that only `gamma` pins: `memstead_schema` returned its
  whole body by pin and by bare name, the `available` list of
  `SCHEMA_NOT_FOUND` named it, and `memstead_health` with it as
  `target_schema` and `memstead_mem_set_schema` resolved it. Measured
  on 0.27.1. Such a workspace now takes from another mem-repo the
  schemas that the mems it mounts from there pin (the pin in the mem's
  configuration, the pin and the migration target on the roster row)
  and no others; asked for any other schema of that mem-repo it
  answers as for a name that exists nowhere, so a switch of a mounted
  mem to such a schema is made in the workspace that owns the
  mem-repo, or from a workspace that has installed the same schema
  itself. A workspace's own mem-repo is read whole as before, and so
  is its own `.memstead/schemas/` folder. This narrows what the engine serves
  through a workspace; it does not hide a mem-repo from whoever can
  read its git directory.

### Added

- **A guide on serving several callers from one mem-repo.** "Give each
  caller a view of a store" on the documentation site: the commands
  that make a workspace of engine state only and mount a mem in it
  read-only or writable, what a caller reaches for a mem that is not
  mounted, mounted read-only and mounted writable, how
  `[mcp].disabled_tools` withholds the three tools that change a mem's
  settings, and what such a workspace does not hold: it is a
  configuration, and keeping callers off the files and off the command
  line is the host's part. No new verb, tool or key.

### Changed

- **A mem-repo is packed.** Every write to a git-branch mem stores
  loose objects (three for a create: 9,016 after 3,000 creates), and
  nothing packed them: git packs a repository from its own commands,
  and the engine writes without those. After a write the engine now
  runs `git gc --auto` for the git directory it wrote to, once git's
  own estimate says enough loose objects have gathered there (about
  6,700 by default, judged by one object directory in 256). No process
  is started below that. git's configuration of the directory decides
  when and how, and the engine passes no setting of its own:
  `gc.auto = 0` switches the pack off, `gc.autoDetach` decides whether
  git packs in the background. It needs `git` on the search path;
  without it nothing is packed and no write says so. A write never
  fails, and never reports a failure, because the pack could not start
  or did not succeed. Folder mems have no object store and are not
  touched. A pack with an immediate prune expiry (`git gc --prune=now`)
  is not covered and can destroy a mem beside a running engine: a
  write's objects are protected by the prune grace until its branch
  points at them. The backup guide says who packs and how to pack by
  hand.

### Fixed

- **A refusal for want of a mem-repo names what is missing, and no
  shape.** `UNSUPPORTED_WORKSPACE_SHAPE` read "the workspace at <path>
  is filesystem-shaped; this command needs a mem-repo workspace", and
  the CLI's general advice spoke of "filesystem-mem workspaces". A
  workspace that only mounts git branches of another workspace's git
  directory gets the same refusal from the verbs that act on the store
  and is no filesystem workspace. The message now reads "the workspace
  at <path> has no mem-repo of its own; this command needs one", which
  holds for both. The code and the `path` detail are unchanged.

- **A schema pin is written only where the schema is installed.** A
  workspace that mounts a writable mem of another workspace's mem-repo
  could switch that mem to a schema installed in its own
  `.memstead/schemas/` folder only: for a mem whose entities conform
  to that schema (an empty one, for instance) `memstead_mem_set_schema`
  and `memstead mem set-schema` answered `switched`, the pin was written
  into the mem's configuration in the other mem-repo, and the
  workspace that owns that mem-repo then listed the mem as quarantined
  with `SCHEMA_NOT_FOUND`, as did every other workspace that mounts
  it. Measured on 0.27.1. The switch now refuses `SCHEMA_NOT_FOUND`
  before anything is written, with a message that says the schema must
  be installed where the mem lives, and `details.mem_git_directory`
  names that git directory. The switch below boot follows the same
  rule. A switch to a built-in schema, and any switch in the workspace
  that owns the mem-repo, answer as before.
- **A mem delete over MCP no longer removes a workspace's directory.**
  In a folder workspace, `memstead_mem_delete` of the workspace's one
  mem, on a server in operator mode or under a delete rule, removed
  the mem's folder,
  which is the workspace's own directory: the reply said
  `files_deleted: true` and every other file there was gone with it.
  The engine now refuses any delete of a mem whose folder is not the
  mem's to remove (`INVALID_INPUT`), whatever surface asks: a folder
  that holds this workspace, or that is a workspace's directory or
  lies in a workspace's `mem-repo/` or `.memstead/` (this workspace's
  or another's, found by walking up from the folder). A folder mem
  placed at a store's root, named `mem-repo`, or created inside a git
  directory took the workspace, or every branch in it, with it, over
  the CLI too. A create refuses a folder mem in those places as well;
  the root of a workspace without a `mem-repo/` is where a folder
  workspace keeps its one mem, and stays. Not covered: a folder that
  lies above another workspace without being one, and a folder mem
  whose folder holds another mem's folder. And in a workspace that only mounts a branch of another
  workspace's git directory the tool deleted that branch there, where
  the CLI's `mem delete` refuses; the tool now refuses a branch mount
  too wherever the workspace has no `mem-repo/` of its own
  (`UNSUPPORTED_WORKSPACE_SHAPE`). A folder mem that lies in a folder
  of its own is deleted with that folder as before.

- **A workspace that mounts a git branch is git-backed.** A workspace
  made with `memstead mem mount --new-workspace` keeps engine state
  only and mounts mems out of another workspace's git directory. The
  engine told a workspace's shape by whether a `mem-repo/` directory
  lies in it, so such a view read as the shape made for one folder mem.
  There `workspace grant-cross-link`, `workspace dump` and the
  `batch-*` commands refused `UNSUPPORTED_WORKSPACE_SHAPE` (a grant
  written into the workspace file by hand took effect), and
  `create --mem` naming any mem but the first on the roster answered
  `UNKNOWN_MEM`, the writable ones included. A workspace whose roster
  holds a mount of a git branch now counts as git-backed: those
  commands work in a view, a create lands in whichever writable mem it
  names, a create that names none takes the first writable mount, a
  `changes` report reads whichever mount it names, and a write into a
  read-only mount answers `READ_ONLY_MOUNT` wherever the mount stands
  on the roster. A workspace that holds only
  folder mems keeps its shape and its refusals. What opens is the
  content of the mounts and the workspace's own policy, nothing else:
  the verbs that act on the store itself still refuse wherever the
  workspace has no `mem-repo/` of its own, as before (`mem init`,
  `mem delete`, `mem rename`, `branch-reset`, `fetch`, `pull`, `push`,
  `mem-repo remote-add`, `recover`; in a folder workspace that also
  mounts a branch, `mem unregister` of its own mem too), and
  `schema install` there writes the workspace's own
  `.memstead/schemas/`, never the other workspace's schema ref. The
  list was taken from a run of every command in such workspaces on the
  released and on the new binary: the cross-link grant, the dump, the
  batch verbs, `create` and `changes` are the only commands whose
  answer changed.

- **A strict health read fails on a mem that is out of service.**
  `memstead health --strict` exited 0 on a workspace with a quarantined
  mem unless something else was wrong too: the report listed the mem
  under its quarantine roster and the strict axis did not count it, so
  a gate that reads the referee's exit code passed over a mem nobody
  could read. A quarantined mem is now a configuration defect of the
  strict axis, `MEM_QUARANTINED` with the mem and the quarantine's
  reason, counted once per mem and not acknowledgeable, like a mount
  that resolves to nothing. A gate that passed over such a workspace
  fails now. (A quarantine whose cause the axis counted under a code of
  its own failed the referee before and is counted under both codes
  now: a mem whose own schema pin was changed away from its mount's is
  `SCHEMA_PIN_MISMATCH`. A pin that resolves nowhere with the mount
  and the mem agreeing passed before and fails now.) The help of
  `--strict` no longer says that a refusal of the run has another exit
  status than the verdict: a `--mem` that is quarantined exits 1 too,
  and the code tells the two apart. A strict read scoped with `--mem` to a mem in service is
  not failed by another mem's quarantine, and without `--strict`
  nothing changes.

- **A view with no mount left says so.** A workspace made with
  `memstead mem mount --new-workspace` reads as the shape made for one
  folder mem once its last mount was taken off. Its refusals spoke to
  a folder workspace that has a mem: the cross-link grant and the dump
  advised to migrate with `mem-repo init` or to use the folder verbs
  "here instead", `mem unregister` said only that it runs on mem-repo
  workspaces, a create that named a mem answered `UNKNOWN_MEM` with "A
  filesystem workspace holds one mem" and an empty name, and a create
  or a `changes` that named none answered `UNKNOWN_MEM` for an empty
  name. The refusals now say that the workspace mounts no mem and name
  `memstead mem mount`, which brings one back; a call that names no mem
  answers `NO_WRITABLE_MEM`. The commands themselves still refuse there
  until a mem is mounted.

- **`workspace dump` reads a mount's own branch.** A mount whose name
  differs from its branch (`memstead mem mount other --branch notes`)
  failed the dump with `MEM_ERROR`, "find ref refs/heads/other": the
  snapshot token was looked up under the mem's name. It is read from
  the branch the mount names.

- **A leftover whose schema pin resolves nowhere is refused before
  anything is written.** A create that routes to a reattach (after a
  `mem unregister`, or with `--reattach`) over a leftover pinned to a
  schema version no source holds refused `SCHEMA_NOT_FOUND` only after
  it had cleared the tombstone the unregister left, and advised
  `memstead mem set-schema <name>`, which answers `UNKNOWN_MEM` for a
  name that is off the roster. The refusal now comes first and changes
  nothing, and it names what works there: install the schema package
  (a reattach keeps the pin it finds). For a leftover branch
  `--force-overwrite` is the other way out, as before.

- **A reattach keeps the leftover's own schema pin.** `memstead mem
  init <name> --reattach` (over MCP `memstead_mem_create` with
  `recovery: reattach`), and the reattach a plain create does after a
  `mem unregister`, recorded the schema the call named as the mount's
  pin: the CLI names `default@1.3.0` when no `--schema` is given, so a
  leftover of another schema came back with a reply that said
  `Schema: default@1.3.0`, a mount that contradicted the mem's own pin
  (`SCHEMA_PIN_MISMATCH` under `health --strict`), and a refusal
  `MEM_SCHEMA_NOT_ALLOWED` where the create allowlist names only the
  mem's real schema. A reattach now adopts the leftover as it is: the
  pin is the leftover's, the allowlist judges that schema, and the
  reply names it. A schema named beside a reattach is not applied; an
  overwrite (`--force-overwrite`) still takes the named one.

- **A mem delete does its storage step again when a ref was locked for
  a moment.** A delete takes the mem off the roster and then removes
  its branch and its registry entry in one ref transaction. A lock that
  another process held on the branch's ref for a moment ended that
  step (git takes such a lock when it packs refs; a real pack did not
  hit a delete in 1,000 measured rounds, so the case is built with a
  lock file held by hand): the reply said `Files deleted: false` with the
  warning `MEM_FILES_NOT_DELETED`, the branch stayed, and the warning
  advised to run the delete again, which answered `UNKNOWN_MEM`. The
  step is now repeated as an entity write's is, so a lock held for a
  few hundred milliseconds no longer leaves a branch behind. When the
  lock outlasts the repetition the reply is as before, and its warning
  names the way that works: `memstead mem init <name> --reattach`
  brings the mem back onto the roster, and a delete then removes it
  whole; both calls need what the first delete needed, a rule of the
  workspace's allowlists that covers the name or operator mode, and
  the warning says so. The refusal `mem init` gives for a leftover branch
  (`MEM_STORAGE_RESIDUE_DETECTED`) names the CLI's flags, `--reattach`
  and `--force-overwrite`, beside the recovery values, and no longer
  says that a mem delete removes such a branch; neither does the help
  of `--hard-cleanup-first`, the description of `recovery` on
  `memstead_mem_create` or that tool's own description. A delete of a name that is off the roster
  still answers `UNKNOWN_MEM` and destroys nothing.

- **A write that meets a pack is done again, not refused.** A `git gc`
  of a mem-repo's git directory while an engine wrote to it, by hand or
  as the maintenance git runs after a fetch, could refuse a write.
  Nothing was lost by it, the refused write had written nothing, and
  sending it again worked. Three causes. A pack removes an object
  directory it has just emptied, and an object the engine was about to
  move there failed to land (`MEM_ERROR`, "Could not persist loose
  object"); entity writes, a mem's configuration and schema installs
  now do that step again. A pack of the refs writes each branch's value
  into `packed-refs` and then deletes the branch's own file, while the
  git library reads those two in the other order: a lookup between the
  two steps saw the branch where it stood at the pack before, and the
  pack held a ref's lock for a moment. A write that met either was
  refused with `HASH_MISMATCH`, with `ENTITY_NOT_FOUND` for a create,
  or with a storage error. The engine now looks a ref up so that it
  stays current while the refs are packed, lists branches the same
  way, and does a commit again when the library reports a moved ref
  that has not moved or a lock that was held for a moment. Measured
  with the refs packed in a tight loop beside the writes: about 10 of
  1,500 write rounds refused before, none of 15,000 after. And a pack
  moves objects from loose files into a pack file, so an object the
  engine looks up can be in neither place for an instant (`MEM_ERROR`,
  "could not be found" or "Could not peel reference"); an entity write
  now reads its branch and builds its commit again through a newly
  opened repository. That third cause is rare: it was seen twice in
  about 6,000 write rounds on a loaded machine and could not be
  provoked again, so its repetition is reasoned and not measured. An
  entity write that still meets a pack at the wrong instant is refused
  with nothing lost and nothing written, and can be sent again
  (measured under heavy load: 11 of 24,000, every resend landed). A mem
  rename moves several refs and is not repeated: one that is refused
  completes when sent again. What a mem delete does beside a locked ref
  is the entry above on its storage step.

- **Every verb names a mem that is out of service.** A quarantined mem
  is on the roster and in no view. Entity reads, writes, `health --mem`,
  `changes --mem` and the MCP tools said so, with `MEM_QUARANTINED`,
  which carries the reason and both repairs, or with `MEM_VIEW_STALE`
  from a verb that reads the whole workspace. Some CLI verbs called the
  same mem unknown, or its entity missing, so a caller could not tell a
  mem that is out of service from a mistyped name. These now answer
  `MEM_QUARANTINED` for a quarantined mem where they answered
  `UNKNOWN_MEM`: `search --mem`, `list --mem`, `export --mem` in the
  formats `mem`, `json`, `html` and `llms-txt`, `anchors --mem`,
  `uninstall` and `mem rename`. These answer it for an entity id of a
  quarantined mem where they answered `ENTITY_NOT_FOUND`: `relations`,
  `context`, `delete`, an `export` of a mem in service (named with
  `--mem`) whose `--root` is such an entity, and `update`, `rename` and
  `retype` with `--auto-hash` or `--force`
  (in their other forms `rename` and `retype` read the whole workspace
  first and keep `MEM_VIEW_STALE`, and so does `retype --dry-run`); a
  `check --from` batch reports it per entry inside `BATCH_REFUSED`.
  These readings were empty and refuse now: `anchors <id>` and
  `search --related-to <id>` for an entity of a quarantined mem (the
  search also over MCP, `memstead_search` with `related_to`), and
  `due --mem` and `gates --mem`, which printed an empty reading for a
  quarantined mem and for a name nobody knows alike and now refuse
  `MEM_QUARANTINED` and `UNKNOWN_MEM`.
  Nothing of a quarantined mem is served, as before, and a name the
  roster does not carry is still `UNKNOWN_MEM`. In the engine there is
  now one function that refuses a name which resolved to no mem in
  service, and the refusal for an entity that is in no view asks it
  first. For a program that links the crates: `Engine::unknown_mem` is
  gone, `Engine::unknown_mem_error` is the one to call, and
  `Engine::not_found` may return the mem's refusal. Neither is on the
  library surface.

## [0.27.1] - 2026-11-23

### Security

- **A ref given to `diff` or `changes-since` stays inside the mems the
  workspace mounts.** Several mems lie as branches in one git
  directory, and a workspace may mount some of them and not others.
  `memstead_diff` and `memstead_changes_since` (on the CLI,
  `memstead changes`) take a mem, which selects the git directory, and
  resolved their refs as arbitrary revisions of that directory. A
  caller in a workspace that mounts a mem `alpha` and not a mem `gamma`
  of the same directory could read `gamma` through `alpha`: a diff
  between gamma's tip and its parent, or with gamma's branch name as a
  ref, returned gamma's entity text and titles, and `changes-since`
  with a cursor that named gamma's branch or tip listed gamma's entity
  ids under alpha's prefix, as the sources of renames or as removals
  (an id carries the slug of the title an entity was created with).
  Every other read verb and
  every write refused the mem the workspace does not mount. Measured on
  0.27.0 and 0.26.1. Now `changes-since` takes as its cursor the
  empty-tree hash or a commit that is the tip or an ancestor of the
  named mem's own branch, in every workspace. `diff` takes as either
  ref the empty-tree hash or a commit that is the tip or an ancestor of
  the branch of a mem the workspace mounts in that git directory: the
  named mem, or a mounted peer under either capability, so a diff
  between two mounted mems still works by the peer's branch name. The
  rule is on where a ref is anchored as well as on where it arrives. A
  ref starts at the branch of a mem in scope (short or fully qualified
  name), at `HEAD`, which means the named mem's branch, or at a commit
  hash, full or abbreviated, of a history in scope, and may step to
  parents from there with `~n` and `^n`. A ref anchored anywhere else
  is refused also when its walk would arrive inside a mounted history:
  a fork shares its early commits with the mem it was forked from, and
  serving `<fork>~3` would tell a workspace that does not mount the
  fork that it exists. The two verbs no longer hand a caller's ref to a
  general revision parser, so no other revision syntax is read (tags,
  `@{…}`, `^{…}`, ranges, `<rev>:<path>`, `:/<text>`), a hash is looked
  up among the commits of the histories in scope alone, and no object
  outside them is read. Every ref that is not served refuses exactly as
  a ref that names nothing does, `UNKNOWN_REF` from `diff` and
  `INVALID_CURSOR` from `changes-since`, with the same details and the
  same message apart from the echoed ref: what a workspace does not
  mount does not exist for its callers, not even by the name of its
  branch. Three things a caller may meet. A cursor kept from a history
  that was replaced since (a restore, a `branch-reset`) is no ancestor
  any more and refuses `INVALID_CURSOR`; start again from the
  empty-tree hash. A diff against a ref outside the mounted mems (the
  trunk `main`, the registry ref, a remote-tracking ref) refuses
  `UNKNOWN_REF`. And a tag or any revision form beyond parent steps
  refuses too, where it used to resolve.
  For a program that links the crates: the commit-note reader
  `agent_notes_since` applies the cursor rule against the branch it is
  handed, the empty-tree hash stays good there, and `diff_two_refs`
  and the engine's diff hook take the branches that are readable
  beside the mem's own. None of these is on the library surface.

### Fixed

- **A load waits for a folder mem's lock only so long.** 0.27.0
  bounded a write's wait for a mem's write lock and named one wait it
  left without bound: a folder mem that holds a commit which is decided
  and not applied is completed when it is loaded, and that step waited
  for the mem's write lock for as long as another process held it. A
  fresh `memstead` process therefore hung behind a writer that had
  stopped between its commit point and the end of its commit, and so
  did every direct read of such a mem's storage. Both waits are now
  bounded by the same setting, `write_lock_timeout_secs` in the
  workspace's `[mutations]` table: 30 seconds when absent, `0` to wait
  without bound as before. When the limit passes with the commit still
  unapplied, nothing of the mem is served and nothing in it is touched.
  A fresh process puts the mem out of service as it does any mem that
  fails to load: it is quarantined with the reason `COMMIT_NOT_APPLIED`,
  whose message names the wait and the setting, an operation that names
  the mem refuses `MEM_QUARANTINED` with that reason, and the other mems
  of the workspace are served. An engine that already serves the mem
  waits no longer than the limit in its reload and keeps serving the
  state it had; the change feed of such a mem (`memstead changes`,
  `memstead_changes_since`) refuses `COMMIT_NOT_APPLIED` under the same
  limit, and so does an explicit `reload` of the mem. A direct read of
  storage returns that condition to the engine. The change feed and the
  reload report it as `COMMIT_NOT_APPLIED` and no longer as `MEM_ERROR`;
  a read that has a code of its own keeps that code and carries the
  condition in its text or details: the export of a folder mem
  (`MEM_ERROR`), the conflict read (`INVALID_INPUT`), the anchors read
  (`ANCHORS_SIDECAR_UNREADABLE`), and the provenance parts of an entity
  read, which is answered with them marked unreadable
  (`ANCHORS_SIDECAR_UNREADABLE`, `PROPOSAL_RECORD_UNREADABLE`, an
  `unavailable` note on the mutation provenance). The next load after
  the lock is free completes the commit and reports it
  (`INTERRUPTED_COMMIT_COMPLETED`), as before; a mem that a boot put out
  of service comes back with the next process, or with `reload` in a
  running one, and that reload waits the workspace's limit too. A
  writer that is alive is not disturbed: a commit it finishes within
  the limit lets the load through, and the lock is never broken. A mem
  with no unapplied commit is loaded and read under a held lock at
  once, as before. A wait that ran out is not repeated at once: for as
  long again as the limit, a further load or read through the same
  backend looks at the lock once and answers, and its refusal says that
  it did not wait itself. An engine reloads and reads a mem it serves
  through one backend, so an operation that reloads and then reads
  pays the wait once and not once per step. The change feed and each
  `reload` of a mem that is out of service read through a backend of
  their own and wait the limit anew, so one call of the change feed on
  a served mem can take twice the limit. The engine hands the limit to
  every backend it builds or is handed, at boot and when a mem is
  mounted or brought back, and to all of them when it takes up changed
  settings; a running server takes up an edited `workspace.toml` at a
  workspace-wide `reload`. A reader that walks a folder mem's directory
  with no workspace to ask (publish, the export of a folder mem,
  conflict reads) waits the default of 30 seconds whatever the
  workspace sets, and its refusal says that this is the default and
  that the setting does not reach it. The export of a folder mem now
  refuses while a commit of the mem is unapplied, where it could pack a
  mem with part of a commit in place. A schema
  pin switch on a quarantined mem (`memstead mem set-schema`,
  `memstead_mem_set_schema`), the repair verb of such a mem, wrote the
  mem's config without taking the mem's write lock, which now matters
  because a lock held by a live writer can be what put the mem out of
  service. It takes that lock first and refuses `WRITE_LOCK_TIMEOUT`
  with nothing changed, in the mem or on the roster, while another
  process holds it: after one look when the workspace has other mems in
  service, whose locks the call already holds, and after the limit
  otherwise. The load now names the mem in this refusal, so the quarantine
  roster reads `COMMIT_NOT_APPLIED` where it read `MEM_ERROR`, and the
  refusal's text speaks of a commit the mem holds, since it is no
  longer only a writer's answer. `memstead workspace show` says for `0`
  that a load waits without bound too. For a program that links the crates: the storage
  trait gained `set_lock_wait` and `lock_wait`, with defaults that do
  nothing, since a backend whose commit is one indivisible step never
  waits there. Git-branch mems have no such step and are not touched.

- **A quarantined mount leaves the roster by `mem unregister`.** A mem
  that cannot be brought into service is quarantined, and while one
  mount is quarantined every verb that reads the whole workspace (an
  entity delete, rename or retype, the delete or unregister of another
  mem) refuses `MEM_VIEW_STALE` with cause `out_of_service`. Taking the
  mount off the roster was the way out and worked for a read-only mount
  only: for a write mount `memstead mem unregister <name>` refused
  `UNKNOWN_MEM`, and with the storage gone for good (a removed disk, a
  deleted checkout) nothing but a hand edit of the roster file freed the
  workspace. The unregister now removes a quarantined mount of a branch
  or a folder under either capability, whatever put it out of service.
  It reads none of the mem's entities and does not take the mem's write
  lock. The roster row goes. A write mount whose storage is still there
  and is this workspace's to keep (a branch of its own mem-repo, or a
  folder) gets the `unregistered_at` marker in the mem's config that a
  mount in service gets, so `memstead mem init <name>` reattaches a
  branch without a recovery flag; that marker is the one write. A mount
  of another git directory gets nothing written there, and storage that
  is missing gets nothing written at all. Entities of other writable mems
  that hold edges into the removed mem are no reason to refuse: they
  pointed at nothing since the mem went out of service, and the reply
  lists them as `detached_referrers` (those of mems in service; what
  another quarantined mem holds is unread). Other mounts that are quarantined
  at the same time do not bar the removal, so two of them can be
  removed one after the other. The delete rules apply as for a mount in
  service. A storage-destroying deletion (`memstead mem delete`, and
  `memstead_mem_delete` over MCP, which is always that form) of a
  quarantined mount stays refused and destroys nothing; it now refuses
  `MEM_QUARANTINED`, the code an entity read or a write gets that
  names a quarantined mem, before any lock is taken and whatever else
  in the workspace is out of service. Both refusals a quarantined mount causes name
  `memstead mem unregister <mem>` in their message.

## [0.27.0] - 2026-11-22

### Added

- **A write waits for a mem's lock only so long.** A write that cannot
  take a mem's write lock within a deadline refuses the new code
  `WRITE_LOCK_TIMEOUT` (`details.mem`, `details.waited_ms`) and writes
  nothing, where it used to wait without bound behind a writer that
  never let go. The deadline is `write_lock_timeout_secs` in the
  workspace's `[mutations]` table: 30 seconds when absent, `0` to wait
  without bound as before; a value that is not a non-negative whole
  number refuses when the workspace is loaded. A write over several
  mems that times out on one holds none of their locks afterwards.
  `memstead workspace show` lists the setting. The deadline bounds the
  write's own wait for the lock. One wait is older and still has no
  bound: a folder mem that holds an interrupted commit is completed
  when it is loaded, and that step waits for the lock for as long as
  another process holds it, so a fresh process stays behind a writer
  that hung in the middle of its commit.

- **Laying a mem-repo is a library function.** A program that links
  the engine crates lays a mem-repo with
  `memstead_git_branch::init_mem_repo(<workspace>)`, with no `memstead`
  binary involved, so it never runs a binary whose version differs from
  the crates it links. The supported path to it is the library surface,
  `memstead_mcp::library::init_mem_repo` (see "Library surface" below). The function creates `mem-repo/` with its `main`
  and registry refs and the minimum `.memstead/workspace.toml`, and
  refuses a workspace that already holds a mem-repo without changing
  anything. `memstead mem-repo init` is that function plus its own
  output and the enclosing repository's ignore file; the command
  behaves as before.

- **`memstead mem mount` mounts a mem that already exists as a
  branch.** `memstead mem mount <name>` takes exactly one of
  `--branch <branch>` (a branch of this workspace's own mem-repo, or of
  the mem-repo whose git directory `--gitdir <path>` names) and
  `--remote <remote>`
  (the mem's branch is fetched from that remote and mounted from the
  local branch created at its tip), plus `--capability write|read-only`
  (default `read-only`) and `--schema <name>@<version>`. A mount lays
  no storage and no seed commit: it serves the branch as it is, with
  its history, so a later `pull` fast-forwards. That makes two things
  one command each. A workspace that mounts mems of another workspace's
  mem-repo no longer has its roster file written by hand:
  `--new-workspace` makes the current directory a workspace of engine
  state only. Through a read-only mount no ref, no object and no
  registry entry is ever written into the git directory it names, and
  the unregister of a mount of another mem-repo leaves no tombstone
  there (what is written through a write mount lands there, as it
  must). Lock files follow the rule of every mount: an operation that
  takes a mem's lock lays that mem's lock file under `memstead-locks/`
  of its git directory when it is not there yet, also for a mem
  mounted read-only, whose lock is what holds it still against a
  writer elsewhere. The mount itself, reads, a refused write that names
  the mem or a qualified entity id, and the unregister of a read-only
  mount take no lock of the mounted mem, so they lay nothing there and
  work on a git directory that is not writable. And a mem pushed alone from another store, which
  arrives without its registry entry, is adopted with `--remote` and
  `--schema`, where the route used to be `mem init`, `fetch` and
  `branch-reset` with a throwaway seed. The schema pin and
  configuration are read from the registry of the git directory that
  holds the branch; where it has no entry for the mem, `--schema` names
  the pin (a mount never guesses one and never re-pins), and for a
  branch of the workspace's own mem-repo the entry is written there,
  taken from the fetched copy of the remote's registry when that lists
  the mem. The name is admitted by the workspace's
  `[[mem_management.create]]` rules as for `mem init`, unless operator
  mode is declared. A mount that is refused mounts nothing and leaves
  no branch, no registry entry and no roster row behind: what can
  refuse it on its inputs is judged before any of the three is written,
  a registry entry that stood before the call is never removed, and
  with `--new-workspace` no workspace is left behind. What a refused
  `--remote` mount does leave is its fetch, which comes first because
  the remote's registry may name the pin: the remote-tracking refs and
  the fetched objects stay in the workspace's own mem-repo. Removal is `memstead mem unregister <name>`, which
  now also removes a read-only mount of a branch or a folder: the
  roster row goes and nothing is written to the storage it named. A
  running engine in the workspace serves a mounted mem from its next
  operation on and stops serving it after the unregister. The verb is
  CLI-only: mounting is administration. `pull --all` names the new verb
  for a mem the remote's registry lists and this workspace does not
  mount.

- **A change notice names the writer and the note.** In the `detailed`
  tier of a `mem_changed` notice (up to 50 changed entities) each entry
  now carries `identity`, the declared identity of the newest write to
  that entity inside the notice's range, and `note`, that write's note.
  Either key is absent when that write declared none; a value never
  comes from an older write. A rename is the newest write of the
  renamed entity and of every entity whose links it rewrote; a batch
  gives each of its entities the note its own entry declared, and none
  where that entry declared none. A note is carried whole up to the 280
  characters a write may declare and cut there. A reader
  told that a mem moved no longer needs a second call to learn by whom
  and why. The `ids` and `counts` tiers and the entries of
  `memstead_changes_since` are unchanged. On a git-branch mem the two
  values come from the commit notes of the range, on a folder mem from
  its change ledger. For a program that links the engine: the entries
  of `NoticeChanges::Detailed` are `NoticeEntry` values, which deref to
  the `ChangeEnvelope` they were before.

- **A change notice is relative to the caller.** The `mem_changed`
  notice (and its `MEM_RELOADED` warning) used to describe what the
  engine instance reloaded, so a write made through the same engine by
  another caller told nobody, and a server with several agents had to
  keep one engine per agent. The engine now remembers, per caller and
  mem, the head that caller last saw, and tells each caller what moved
  since, whoever wrote it. A write another caller made through the same
  engine is told on the caller's very next operation, whatever that is,
  also one that reloads nothing itself (an explicit reload, a settings
  write). A write made through another engine is told, as before, on
  the caller's next operation that brings that mem up to date (an
  operation scoped to another mem does not look at it), and from then
  on to every other caller on its very next operation. A notice covers
  everything storage holds for its mem at that moment, so its two heads
  agree with its entries and nothing is told twice. A caller is not
  told about its own write, what the report of a reload it asked for
  lists is not told to it again, and a caller seen for the first time
  is told nothing, about no change that landed before it came. The
  default caller is no first contact: it counts as present since the
  engine started, so the first instance of a shared MCP server is told
  from then on. A program that links the engine names the caller when
  it opens an operation (`OperationScope::begin_as` with a `CallerKey`)
  and takes the notices when it closes it; over MCP, `McpServer::for_caller` gives
  a further server instance over the same engine, with its own client id
  and identity settings, and the response of every tool call the server
  runs carries the notice (`memstead_overview`, which answers in
  markdown, through its `MEM_RELOADED` warning); a call whose parameters
  do not parse, or that names a disabled tool, is not run. No tool's
  parameters change, and the notice keeps its shape. The CLI and the
  stdio MCP server have one caller and are told what they were told
  before, with the one correction listed under Fixed. The engine
  remembers up to 1024 callers and forgets the least recently used; a
  forgotten caller starts over as a first contact.

### Library surface

- **The crates state one supported library surface, and a promise about
  it.** A program that links the engine as a library builds on the
  module `memstead_mcp::library`, which re-exports a closed list:
  booting an engine from a workspace root
  (`engine_from_workspace_root`); building the MCP server over an
  engine it owns (`McpServer::new`) and a further instance over the
  same engine for another caller (`McpServer::for_caller` with a
  `CallerKey`, made by `CallerKey::new`); setting a default identity and pinning an identity
  (`McpServer::with_default_identity`, `McpServer::with_pin_identity`);
  filtering tools (`McpServer::new_with_filter`) and listing them
  (`McpServer::filtered_tool_list`); the default token budget
  (`DEFAULT_TOKEN_BUDGET`); laying a mem-repo (`init_mem_repo`);
  mounting a mem that exists as a branch (`mount_mem`) and
  unregistering a mem (`delete_mem`); and the engine-crate types those
  signatures name. Of `McpServer` and `Engine` the promise covers the
  methods named here and no others. The promise: before 1.0 the library surface changes only in a
  minor release, with a changelog entry under this heading, and never
  in a patch release. Everything else in the crates is internal and may
  change in any release, as before; the crate READMEs say so and name
  the module as the one exception. An item joins the list only by an
  entry under this heading. The engine still ships no transport beyond
  the stdio binary: a program that links it brings its own. A test that
  imports nothing of the engine crates but that module uses every item
  by name, so a removal or a rename stops the build.

### Security

- **url 2.5.9.** Bumped for RUSTSEC-2026-0592 (url 2.5.8, a stack
  overflow in `Url::origin()` on nested `blob:` URLs), which the RustSec
  audit named on the release commit. The crate arrives through the
  CLI's HTTP client, and the engine never calls `Url::origin()`.
  Lockfile only.

### Fixed

- **A running engine mounts a roster row whose schema lives in the
  row's own mem-repo.** When another process added a mount of a mem
  from another mem-repo, pinned to a schema only that mem-repo has
  installed, a running engine quarantined the mem with
  `SCHEMA_NOT_FOUND` until it was restarted: it read the
  schema registries of the mems it already served before it mounted
  the new row. It now reads the registries of the rows it is about to
  mount as well.

- **A running engine follows a roster row that names another storage
  or pin under an unchanged name.** The roster reconciliation compared
  a row with the mount it served by name and capability alone. A name
  taken off the roster and put back onto another branch, another git
  directory or another pin between two operations of a running engine
  kept being served from the old storage, and a write through it
  landed in the store the roster no longer named. A row whose storage
  or pin changed is now a mount to take down and bring up again,
  reported with `MEM_ROSTER_CHANGED` like a capability change.

- **A quarantined mount is tried again whenever the roster is
  written.** A running engine kept a mem quarantined until that mem was
  reloaded by name, also after the cause was gone and the mem had been
  unregistered and mounted again. Every write of the roster file, one
  that leaves its rows as they were included, now makes a running
  engine try its quarantined rows again on its next operation, and so
  does a reload of the whole workspace with `full`. A row that comes
  back is reported as added; one
  that fails again for the storage and pin it had is not reported
  again.

- **A write into a mem mounted read-only refuses before any lock is
  taken.** An entity write into a read-only mount (create, update,
  relate, delete, rename, retype) and `mem set-schema` took write locks
  before they refused `READ_ONLY_MOUNT`, which laid a lock file where
  the mem lives, and refused `MEM_VIEW_STALE` instead where that
  directory is not writable. They now refuse first. A call that names
  its entity by a bare slug is the exception: which mem carries the
  slug is read under the workspace's locks, as before.

- **`mem list` and `mem unregister` work in a workspace of engine
  state only.** A workspace whose mems all live in other git
  directories has no `mem-repo/` of its own; `mem list` failed there
  with `MEM_ERROR` and `mem unregister` refused
  `UNSUPPORTED_WORKSPACE_SHAPE`. `mem list` now lists the mems of any
  workspace shape, and `mem unregister` removes a branch mount in
  either.

- **A note keeps every line it was written with.** On a git-branch mem
  a note line shaped like a commit trailer (`Fix: the wording`,
  `Reason: upstream changed`) ended the note where it stood: the rest
  was read as trailers and dropped, a note that began with such a line
  was lost whole, and a line `Identity: <name>`, `Role: <role>` or
  `Actor: <actor>` in a note was read as that fact of the write, in
  `memstead_changes_since` with notes and in an entity's provenance
  alike (a line `Tool: <tool>` likewise, in `memstead_changes_since`
  with notes). The engine now reads trailers from the last
  paragraph of a commit message alone, where it writes them, so a note
  round-trips whatever its lines look like and the recorded writer is
  only ever the one the write declared. For the same reason a declared
  identity is one line: a line break or other run of whitespace inside
  it is recorded as one space (an identity `carol` followed by a line
  `Role: verifier` used to record a role nobody declared), and every
  trailer the engine writes is one line whatever its value held. A
  batch records the further lines of an entry's note indented, so a
  line that begins with another entry's id stays in the note it was
  written in. Folder mems were not affected by the note parsing.

- **No MCP tool swallows a change notice.** `memstead_check` and
  `memstead_mem_delete` reloaded a mem another process had written and
  then answered without the `mem_changed` notice or the `MEM_RELOADED`
  warning, so an agent whose next call was one of the two was never
  told that its cached hashes were stale. A refused call that returned
  before its response was assembled lost the notice the same way. The
  server now adds a notice the tool did not hand out itself to that
  tool's response, whichever path the tool took: `mem_changed` on the
  structured channel, and the `MEM_RELOADED` warning on the text
  channel where the text is not the JSON body.

- **An installed schema is readable without a README.** `memstead
  schema <name>@<version>` refused `SCHEMA_NOT_FOUND` for a schema that
  was installed in the workspace and serving a mem, when its package
  carried no README, which is what `memstead schema new` scaffolds. The
  read now finds the package where the loader finds it (the workspace's
  schema folder, the registry of each git directory its git-branch
  mounts name, its own mem-repo) and summarises a package without a
  README from what it declares: its entity types and its relationship
  vocabulary. `--json` carries that text as `summary` (`null` when the
  package has a README). A name and version installed nowhere still
  refuse `SCHEMA_NOT_FOUND`.

- **A running engine follows read-only mounts in its roster.** The
  roster reconciliation every operation runs looked at writable mounts
  only. A read-only mount another process added was not served until a
  restart, one it removed kept being served, and a mount downgraded
  from write to read-only disappeared until the next boot. Every roster
  row now counts: a read-only mount is mounted and unmounted like a
  writable one, and a row whose capability changed is remounted under
  the new capability at the next operation. `MEM_ROSTER_CHANGED` lists
  such a mem under both `added` and `removed`. A mem-settings write
  (`mem set-version` and its siblings) that is the first operation
  after the change sees the new capability. A quarantined mount follows
  its row's capability, also when its own reload is what brings it
  back, and a read-only installed mem whose archive is missing stays
  quarantined with the reason that says what to install.

- **A pin change on a quarantined read-only mount is refused.** A
  schema pin change (`mem set-schema`) on a quarantined mount the roster
  gives read-only refuses `READ_ONLY_MOUNT`, in a running engine and
  below boot, where it used to write the pin into storage the workspace
  may only read.

## [0.26.1] - 2026-11-21

### Fixed

- **A mem mounted from another mem-repo resolves its installed schema.**
  A git-branch mount names the git directory that holds the mem, and
  that need not be the mounting workspace's own `mem-repo/`. A schema
  installed with `memstead schema install` is now read from the
  registry of every git directory the workspace's git-branch mounts
  name, then from the workspace's own mem-repo. Before, boot, `reload
  --full`, `mem set-schema` below boot, export and the health schema
  checks read only `<workspace>/mem-repo`, so a workspace holding
  engine state only quarantined such a mem with `SCHEMA_NOT_FOUND`
  although `schema install` already wrote to the mount's git directory.
  When two registries carry the same name and version, the earlier one
  wins: mounts in roster order, then the workspace's own.

## [0.26.0] - 2026-11-12

### Added

- **`pull --all` reconciles two machines that each created a mem.** When
  the schema-and-config ref diverged with no file changed on both sides,
  it merges the histories into a two-parent commit and `push --all` then
  succeeds. A file changed on both sides still refuses
  `LOCAL_DIVERGENCE`, now naming the files. Entity branches stay
  fast-forward only.

- **`conflicts resolve --side merged`** settles a folder-mem conflict
  whose only collision is the `last_modified` timestamp: it keeps git's
  merged file with the later timestamp. Any other block refuses with the
  new code `CONFLICT_NOT_TIMESTAMP_ONLY` (`details.key` or
  `details.section`); a body conflict still takes `ours` or `theirs`.

- **A due date from the check ledger.** A type's `due` block may take
  `check_kind: <kind>` instead of `date_field` (exactly one; `schema
  validate` refuses both or neither). A confirming newest check makes the
  entity due on the check's UTC date plus `offset_days`; otherwise it is
  listed due now with its standing (`never_checked`, `check_stale`,
  `check_failed`, `self_checked`, a role label) under `due_now` in
  `memstead due` and `health --include due`. It refuses no write and
  never fails `health --strict`. Both commands now read `MEMSTEAD_TODAY`
  when `--today` is not given.

- **`memstead-mcp --pin-identity` makes the declared identity the
  session's one identity.** With `--identity <name>` (or
  `MEMSTEAD_IDENTITY`), a tool call whose `identity` differs refuses
  `INVALID_IDENTITY` (`details.declared`, `details.claimed`,
  `details.pinned: true`). Off by default; `--pin-identity` without a
  declared identity refuses at start.

### Changed

- **Export and proposal merge land through the one commit call
  (breaking).** `export --format markdown` takes the write lock and
  commits once; a file it cannot write is named in `refused_entities`
  (`EXPORT_TARGET_NOT_WRITABLE`) instead of being dropped. A proposal
  merge whose later commit fails keeps the landed commits and refuses
  `RENAME_PARTIAL_FAILURE`. Migration: the merge outcome's `warnings` are
  now `WRITE_FOLLOW_UP_FAILED` objects (`code`, `message`, `details`)
  instead of strings. A storage failure while a merge or `proposal
  brief` prepares now refuses instead of reading as empty.

- **Every edge and every ref move passes the write lock.** A body
  wiki-link that lands an edge on an acyclic relationship waits for the
  workspace lock and refuses `RELATIONSHIP_CYCLE` like a declared edge.
  `conflicts resolve` runs the chosen side's rows through
  `INVALID_REL_TYPE`, `INVALID_REL_SHAPE` and `RELATIONSHIP_CYCLE`.
  `pull`, `pull --all`, `branch-reset` and `mem set-schema` take the
  workspace write lock.

- **The scaffold, the gates brief and three messages say what the engine
  does.** `memstead gates` lists `transition_requires_self_check` gates.
  The `schema new` type file marks every key `schema validate` requires.
  A `value_pattern` miss names the field's declared type. `due --help`
  lists `--today`. `memstead schema <built-in>` shows the steps to turn
  an installed copy into a package you author.

- **One spelling per concept in the schema language (breaking).**
  Constraints name a direction `out` / `in` and a relation set
  `relationships` everywhere: `status_propagation` and
  `transition_requires_checks` drop `direction: incoming` / `outgoing`,
  `status_propagation` drops `rel_type` / `rel_types`, and
  `enum_from_neighbour` drops `rel_type`. A retired spelling refuses
  `schema validate` and `schema install` with `SCHEMA_VALIDATION_FAILED`.
  Migration: run `memstead schema migrate <package> --write`. Sealed and
  installed packages keep loading. The schema read, gates brief, health
  constraints axis, `CONSTRAINT_UNSATISFIED` details and the generated
  `type-definition.schema.json` render the new spelling.

- **Independence counts every identity that wrote what was checked
  (breaking).** A check reads `self_checked` when its identity wrote the
  entity at any point up to the checked write, and `unconfirmable` when a
  write in that range has no identity. A new optional ledger field,
  `checked_write`, names that write. `entity --provenance` names the
  creator after a rename on a folder mem. A proposal merge records fork
  writers in `Co-Writer:`, `Unattributed-Writer:` and `Renamed:`
  trailers, so a merger who adopts a proposal with changes reads
  `self_checked` on their check of it.

- **A gated approval no longer outlives an edit of what it approved
  (breaking).** `transition_requires_checks` and
  `transition_requires_self_check` gate only a write that moves an entity
  onto the gated value. A later edit carries no record: the entity reads
  `check_stale` and health reports a standing violation until it is
  checked again. A transition write that also changes content refuses
  `CONSTRAINT_UNSATISFIED`; migration: write required fields before the
  check. A refused retype names its violation in `details.problems`.
  Conflict resolution, batches and proposal merges run both gates on what
  they land.

- **The newest check of a kind is the one made last, not the line the
  ledger holds last (breaking).** Every reader of a standing orders
  records by time of the act (`observed_at`, else `ts`), so two machines
  with the same rows read the same newest record; carried lines add
  `carried_from.depth`. `fetch`, `pull` and `pull --all` refuse a row
  more than five minutes in the future and name it in `checks_refused`;
  a push does the same. `memstead check list` uses this order.

- **A boolean metadata field refuses a value that is neither true nor
  false.** `create`, `update` and `retype` accept `true` / `false` in any
  case and `1` / `0`; anything else refuses `INVALID_FIELD_VALUE`
  (`expected_type: Boolean`) instead of storing `false`.

- **A storage backend's move refuses an occupied target and leaves the
  staged state untouched**, on the folder, in-memory and git-branch
  backends, where it overwrote the target and dropped the staged bytes.

- **A folder mem's config write is crash-safe and its lock is never
  entered while held.** The config is written by temp file and rename,
  under an operating-system lock (`.memstead/locks/config.lock`).

- **A schema-pin change no longer overwrites a concurrent config
  write.** Pin writes are compare-and-set, and the git-branch and
  in-memory backends now honour the expected bytes.

- **`pull --all` never drops a commit that lands during its
  fast-forward.** Each ref move is pinned to the tip it was decided on.

- **An in-memory mem's provenance cursor never hides a record** that
  formats to the same millisecond as another.

- **A folder mem never writes through a symbolic link, nor over its own
  files.** A path through a symlink refuses at staging or commit, a
  `.memstead` link refuses config writes, and under `.memstead/` only
  the declared sidecars are writable.

- **`changes_since` reports an entity renamed from or to a non-entity
  path** as added or removed, where the change was dropped.

- **`MEM_STORAGE_RESIDUE_DETECTED` counts the entities the leftover
  branch holds** in `mem create` and `mem fork` (`details.entity_count`),
  where it always said 0.

- **A write that loses the race on a git-branch mem refuses with the
  entity and its current hash.** `HASH_MISMATCH` now carries a hash a
  retry can use; an entity the other writer removed refuses as not
  found.

- **`batch_update` items naming one entity compose in order.** A later
  item carrying the pre-batch hash refuses with `HASH_MISMATCH` instead
  of overwriting the earlier item.

- **The catch-all section refuses every spelling of a declared
  heading** (case, trailing space) with `SECTION_CONTENT_INVALID`,
  where the text was dropped on the next parse.

- **A patch that completes a section heading refuses**
  `SECTION_CONTENT_INVALID`, where it landed and cost a section's body.

- **An update or relate that does not land leaves no stub behind**,
  whether it refuses, fails to commit, or is a rehearsal.

- **A mem rename's cross-mem grants govern every running engine at
  once.** Running MCP servers adopt the rewritten grants, so an edge to
  the new name no longer refuses `CROSS_MEM_LINK_NOT_ALLOWED`.

- **A git-branch mem whose branch cannot be read reports a storage
  error, never an empty or unconfigured mem.** A missing branch still
  reads as absent.

- **Deleting a git-branch mem never drops a commit that lands during
  the delete.**

- **A git-branch mem's config never lands in a namesake's** (`alpha`
  beside `aaa/alpha`).

- **One unreadable entity no longer fails a git-branch mem's whole
  load.** It is that entity's own read failure; the rest loads.

- **A folder mem's ledger reconciliation and change feed agree with
  what the engine wrote.** Deletes, renames, peer renames and
  `README.md` no longer read as divergence; a rename's ledger line
  names `renamed_from`; a re-created id's rename arrives as one
  `renamed` event.

- **A section may open with an indented code block whose first line
  looks like a heading**, where it was refused `SECTION_CONTENT_INVALID`.

- **Repairing a quarantined mem's schema reports a repair that did not
  take.** `set-schema` returns the re-attach failure on the CLI and over
  MCP instead of `Switched`.

- **A mem delete reports a grant scrub that failed** as
  `WRITE_FOLLOW_UP_FAILED` (step `policy_scrub`).

- **A mem create or delete whose roster write fails leaves a coherent
  workspace.** A failed delete deletes nothing; a failed create leaves
  residue the next create reports (`MEM_STORAGE_RESIDUE_DETECTED`).

- **After a pull or a branch reset the engine serves the branch as it
  now stands, or takes no write.** `branch_reset` reloads the mem, and a
  failed reload after `pull` blocks writes until a reload succeeds.

- **A mem rename resumes only itself.** A rename marks its mem
  (`renamingFrom` in the mem config); a rename from a name no mount holds
  onto a live mem refuses as an unknown mem.

- **A body wiki-link's synthesised edge passes the gates a declared
  edge passes:** `INVALID_REL_SHAPE` and `RELATIONSHIP_CYCLE`, where the
  edge was written and a later load dropped an edge.

- **A body wiki-link reads by one rule at create, at push and on
  rename.** Push accepts a `#anchor` that create accepts, and a rename
  rewrites every legal link spelling (`../`, `.md`, `#anchor`, `|label`)
  and keeps its decorations.

- **A write that reads every mem holds every mem's lock** when its
  schema declares aggregate signals, so its threshold warnings come from
  a locked view.

- **An engine error carries one payload, the same on MCP and the CLI.**
  Code, `details` and message are now equal on both surfaces. Most
  payloads only gain keys; the changes below are what a caller matching
  on codes or keys must update.
  - Added keys: `known_mems` and `writable_mems` on every `UNKNOWN_MEM`,
    `suggestions` on every `ENTITY_NOT_FOUND`, `expected` on
    `UNTERMINATED_FENCE_IN_STORED_BODY`, `proposed_slug` on
    `INVALID_WIKI_LINK_TARGET`, `details.target_schema` and
    `details.reason` on a malformed `target_schema`, `details.message`
    on the removed `schema_types` include key.
  - `UNKNOWN_MEM` puts the mem under `details.name` (retired:
    `details.mem`, and `details.loaded` on `memstead export`) on
    `memstead type`, `list`, `search`, `export`, `create`, `changes`,
    `uninstall`, `memstead_schema`, `projection verify` and the brief.
    The `memstead_health` / `memstead health` refusals match. On
    `memstead_overview` / `memstead overview`, `writable_mems` lists
    writable mems only and the roster moves to `known_mems`. The CLI's
    `MEM_NOT_FOUND` (`memstead anchors --mem`) is now `UNKNOWN_MEM`.
    `MEM_QUARANTINED` moves `details.reason` to `details.reason_message`.
  - `ENTITY_NOT_FOUND` on `memstead_entity`, `memstead entity`,
    `memstead relations`, `delete`, `context`, `check` and the `--force`
    / `--auto-hash` read uses the engine's message (`entity not found:
    <id>`).
  - `memstead_schema` refuses an unknown schema with `SCHEMA_NOT_FOUND`
    (was `ENTITY_NOT_FOUND`), name under `details.name` (was
    `details.id`), plus `details.available`; `memstead schema` (readme
    and install) does the same. An unknown name in its `types` selection
    is `UNKNOWN_ENTITY_TYPE` with `details.declared` (was
    `details.known_types`); `memstead type <unknown>` serves the same
    payload, adding `suggestion`.
  - `INVALID_TITLE` on `memstead create --from` and `batch-create`, and
    `INVALID_ENTITY_ID` on every MCP tool, carry the engine's payload and
    messages.
  - `MEM_ERROR` from `memstead mem` and `memstead workspace dump` adds
    `details.detail`. `memstead publish` outside a workspace refuses
    `WORKSPACE_NOT_INITIALISED` (exit 3 kept); on a workspace that does
    not boot it reports the boot code (`WORKSPACE_STORE_PARSE`, ...) with
    any assembly refusal under `details.assembly`, where it reported
    `ARCHIVE_ASSEMBLY_FAILED`; a schema source or anchors failure reports
    its own code (`ANCHORS_SIDECAR_UNREADABLE`); local validation refuses
    `ARCHIVE_VALIDATION_FAILED` or `EMBEDDED_SCHEMA_INVALID` instead of
    `ARCHIVE_INVALID`. quickstart's seed step reports the boot code
    instead of `INTERNAL`.
  - Projection codes: `projection advance` on a missing binding refuses
    `PROJECTION_NOT_FOUND` (exit 3, was `PROJECTION_ADVANCE_FAILED`),
    which now carries `details.available` on every command;
    `PROJECTION_SCOPE_UNINTERPRETABLE` carries `details.reason`; a
    malformed id under `projection verify` is `PROJECTION_INVALID_NAME`
    (exit 5, was `PROJECTION_VERIFY_FAILED`); a taken binding name on
    edit is `PROJECTION_EXISTS` (exit 5, was `PROJECTION_EDIT_FAILED`).
    `PROJECTION_INIT_FAILED` and `PROJECTION_ENABLE_FAILED` retire for
    `PROJECTION_EDIT_FAILED`, `PROJECTION_EDIT_REFUSED` or
    `WORKSPACE_STORE_*` under `projection init`, `projection enable` and
    quickstart, as `projection edit` reports. An unreadable binding store under `projection brief`,
    `advance`, `exclude` and `verify` reports `WORKSPACE_STORE_*`
    instead of `PROJECTION_LOAD_FAILED`, `PROJECTION_ADVANCE_FAILED`,
    `PROJECTION_EXCLUDE_FAILED` or `PROJECTION_VERIFY_FAILED`.
    `projection init` over an existing binding reads `projection '<id>'
    already exists`.
  - Other retirements: `memstead schema install` outside a workspace
    refuses `WORKSPACE_NOT_INITIALISED` (was `NO_WORKSPACE`); `memstead
    workspace show` reports the store's code (was
    `WORKSPACE_CONFIG_READ_FAILED`); `FINDINGS_STORE_ERROR` under
    `verify-anchors` becomes `WORKSPACE_STORE_*`; `VALIDATION_FAILED`
    retires: `memstead mem` commands outside a workspace refuse
    `WORKSPACE_NOT_INITIALISED`, and on a filesystem-mem workspace `mem
    init`, `mem rename`, `mem delete` and the other `mem` verbs refuse
    `UNSUPPORTED_WORKSPACE_SHAPE` (`details.path`), both exit `1` (was
    `5`, also for `mem fork`). A command that cannot write its output
    file (`export --format llms-txt|html --output`, `schema new`,
    `schema install`) refuses `INTERNAL_IO_ERROR` (was `IO_ERROR`).
  - `init` and `quickstart` share one payload per state:
    `WORKSPACE_ALREADY_EXISTS_ABOVE` (`details.found_at`,
    `details.hint`), `TARGET_NOT_EMPTY` (`details.path`, `details.found`,
    `details.retry`; also for a file target, was `INVALID_INPUT`, and on
    `schema new` beside `SCHEMA_PACKAGE_EXISTS`). `init --name` and
    `quickstart --name` refuse a bad name with `INVALID_MEM_NAME` (was
    `INVALID_INPUT`); `init --schema` refuses a malformed pin.
    `mem-repo init` over an existing mem-repo refuses
    `MEM_DB_ALREADY_EXISTS`; a broken catalogue under `init` is
    `SCHEMA_RESOLVER_INIT_FAILED`.
  - `READ_MEM_SHADOWS_WRITABLE` and `ARCHIVE_VALIDATION_FAILED` under
    `memstead install`, `SCHEMA_MIGRATE_FAILED`, `AMBIGUOUS_QUERY`,
    `CONTEXT_NOT_COMPUTABLE` (now with `details.id`),
    `MEM_NOT_READ_ONLY` and `NO_ACTIVE_BINDING` keep their payloads;
    `export --self-contained` reports the archive validator's codes too.
    `verify-anchors --observations` refusals carry `details.path`.
    `schema install` reads `schema at <path> is invalid` like `schema
    validate`.
  - `NO_WRITABLE_MEM` and `AMBIGUOUS_MEM` are shared by `memstead
    create`, `batch-create`, `changes`, `export` and `publish`; `export
    --format llms-txt|html` without `--mem` refuses with them (was
    `INVALID_INPUT`). A git operation on a non-git mem (`fetch`, `pull`,
    `push`, `branch-reset`, `diff`, `push --all`, `pull --all`,
    `mem-repo remote-add`) stays `INVALID_INPUT` and adds `details.mem`
    and `details.operation`. `push --all` and `pull --all` exit with the
    refused ref's code instead of `INTERNAL`, as does any unmapped
    engine error on the CLI.
  - `REMOTE_STALE` (`status --remote`), `HEALTH_STRICT_VIOLATIONS`
    (`health --strict`), `PROJECTION_VERIFY_FINDINGS` and
    `PROJECTION_VERIFY_INCONCLUSIVE` (`projection verify
    --fail-on-findings` / `--fail-on-inconclusive`) keep their payloads.
  - A refused batch is `BATCH_REFUSED` on list-form `memstead_relate`
    and on `batch-create`, `batch-update` and `batch-relate`, with
    `details.entries`, `applied`, `failed`, `succeeded` and
    `errors_suppressed`. The CLI's `details.results` and
    `details.write_id` retire for `details.entries`. `check --from` keeps
    its payload.
  - `chunk` past the end is `CHUNK_OUT_OF_RANGE` (`details.chunk`,
    `details.total`) on `memstead_overview`, `memstead_entity`,
    `memstead_health`, `overview`, `entity` and `context` (MCP was
    `INVALID_INPUT`).
  - A bad schema pin is `INVALID_INPUT` with `details.pin` and
    `details.reason` on `memstead schema`, `schema install`, `mem init`,
    `mem set-schema`, `memstead_schema` (was `SCHEMA_NOT_FOUND`),
    `memstead_mem_create` and `memstead_mem_set_schema` (retired:
    `details.message`). CLI exit stays `5`.
  - On a filesystem-mem workspace the CLI now runs `update --append`,
    `--patch`, `--patch-all`, `--dry-run`, `create --dry-run` and
    `export --format markdown` instead of refusing `INVALID_INPUT`. An
    update template whose `title` or `entity_type` differs refuses
    `INVALID_INPUT` with `details.field`. The plugin's `/ingest --clear`
    matches `UNSUPPORTED_WORKSPACE_SHAPE` by code.
  - Rust interface: `EngineError::UnknownMem` becomes `{ name,
    known_mems, writable_mems }`, `EngineError::NotFound` gains
    `suggestions`, and `EngineError::InvalidTargetSchema` is new.

- **The engine decides whether a write needs a hash, and refuses a
  missing one with one code everywhere.** Update, delete, rename, retype
  and batch update without a hash refuse a real entity with
  `EXPECTED_HASH_REQUIRED` (`details.field`, `details.id`) on MCP and
  the CLI. It replaces the CLI's `HASH_FLAG_REQUIRED` and the
  `INVALID_INPUT` of MCP retype and batch-update entries; `memstead_delete`
  or `memstead_rename` without `expected_hash`, and `memstead_delete`
  with an empty one, refuse with it too (a stub still deletes).
  `batch-update`'s per-entry `force` now presents the current hash, so a
  racing write refuses `HASH_MISMATCH`. Relate, anchors-only updates and
  dry runs are exempt. Rust interface: the `expected_hash` field of
  `UpdateEntityArgs`, `DeleteEntityArgs`, `RenameEntityArgs` and
  `RetypeEntityArgs` is now an `ExpectedHash` (`Missing`, `Current`,
  `Override`) instead of `Option<String>`.

- **VISION states what reading a mem is worth, measurement by
  measurement**: typed form alone does not improve answers, curation
  saves a reader tokens, a readable source beats the mem where one
  exists, and reading knowledge no source states is unmeasured.

- **A folder mem's write is durable, and costs disk syncs.** A commit
  has one commit point backed by a synced commit record
  (`.memstead/commit.json`), and the ledger line lands with the commit.
  A write now takes tens of milliseconds (about 60 ms on macOS). For
  `MemBackend` implementers: new required `stage_provenance`, new
  `complete_interrupted_commit`, errors `CommitNotApplied` and
  `FollowUpFailed`; `Engine::unregister_writable_mem` and
  `unregister_read_mount` return an `Arc`.

- **`memstead checks` reads an unmounted mem's rows, and the whole
  ledger without `--mem`.** `checks --mem <m>` serves rows for any mem
  name, with `mounted: false` when unmounted, instead of refusing
  `UNKNOWN_MEM`; without `--mem` it lists every row.

### Security

- **pulldown-cmark 0.13.6 and rmcp 3.9.0.** Bumped for RUSTSEC-2026-0414
  and RUSTSEC-2026-0433 (pulldown-cmark 0.13.4, with `ENABLE_WIKILINKS`)
  and RUSTSEC-2026-0462 (rmcp 3.8.0, Streamable HTTP clients). Neither
  reaches the engine's use. Lockfile only.

### Fixed

- **`branch-reset` works on a machine with no git identity.** It signs
  its ref-log entry with the engine's identity instead of refusing with
  `Could not update reflog`.

- **Archives and reports name the right entities.**
  - An exported archive gives each entity of a batch commit its own
    provenance record, note and kind (`create`, `update`, `relate`);
    of two notes in one second the later wins.
  - A red `projection verify` lists the entity behind each `drifted` and
    `wrong` finding (`drifted_anchors`, a `Drifted anchors` section).

- **A refusal names its real cause and its repair (first part).**
  - An empty expected hash counts as missing: MCP `memstead_update`,
    `memstead_rename` and a CLI `batch-update` entry refuse
    `EXPECTED_HASH_REQUIRED` instead of `HASH_MISMATCH`.
  - A relative `--workspace` (or `MEMSTEAD_WORKSPACE`) is made absolute
    at entry, so `details.path` names the path meant.
  - `mem-repo init --remote` raises the engine's remote error, as
    `mem-repo remote-add` does, instead of `MEM_REPO_INIT_FAILED`.
  - `Engine::resolved_schema(mem)` returns the schema or `UNKNOWN_MEM`,
    `MEM_QUARANTINED` or `SCHEMA_NOT_FOUND`.
  - The quickstart and init folder-workspace disclosure no longer claims
    `update --append`, `--patch`, `--dry-run` and `create --dry-run`
    refuse there.
  - `MEM_VIEW_STALE` carries `details.cause` (`drift`, `out_of_service`,
    `lock_unavailable`, `discard_failed`) and a matching message.
  - A batch that loses a race reports `failure_cause: drift` instead of
    `storage`.
  - New code `REMOTE_UNREACHABLE` for a configured remote that cannot be
    reached, with the remote, URL and git's answer. `UNKNOWN_REMOTE`
    stays for an unknown name and names `memstead mem-repo remote-add`.
  - New quarantine code `MEM_REPO_MISSING` for a git-branch mem whose
    `mem-repo/` is absent (was `MEM_ERROR`); restore with `memstead
    mem-repo init --remote <url>` then `memstead pull --all` (embedders
    without the git-branch crate still see `cargo add
    memstead-git-branch`).

- **A long-lived engine sees what a fresh one sees.**
  - A per-mem reload, re-registration or unregistration rebuilds
    cross-mem edges and collects orphan stubs, so a linked delete is
    refused `HAS_INCOMING_REFS` again.
  - A retry after a write whose discard kept failing commits instead of
    refusing `MEM_VIEW_STALE`.
  - `memstead_update`, `memstead_rename`, `memstead_retype` and
    `memstead_delete` resolve a bare slug under the verb's lock
    (`SHORT_ID_RESOLVED`), not refusing `ENTITY_ID_MISSING_MEM`.
  - `MOUNT_UNBACKED` with reason `empty` is derived from the live store.
  - Folder walkers skip a nested mem's subdirectory.
  - `memstead_mem_create` on a folder workspace refuses
    `UNSUPPORTED_WORKSPACE_SHAPE`, as `mem init` does.

- **An entity rename with referrers in other mems loses no concurrent
  write, reaches a mem that was not loaded yet, and can be completed
  after a partial failure.** A failure after a commit landed returns
  `RENAME_PARTIAL_FAILURE` (`details.failure_cause`, `details.mems[]`
  with each entity's state and hash); resending the identical call
  completes it. A stub at the new id no longer refuses
  `ENTITY_ALREADY_EXISTS`.

- **A mem rename holds every writable mem's lock, and its sweep can be
  completed after a partial failure.** The sweep writes provenance per
  rewritten entity; a partial failure returns `RENAME_PARTIAL_FAILURE`,
  a failed reload after commit a `WRITE_FOLLOW_UP_FAILED` warning, and
  the same `mem rename` sent again completes it.

- **A proposal merge and a conflict resolution commit under the write
  lock.** A merge over a moved tip refuses `PROPOSAL_STALE`, and two
  resolutions of one entity can no longer both be acknowledged.

- **A write whose guard reads the whole workspace locks the whole
  workspace.** Cross-mem cycles on an acyclic relationship (names
  normalised, so `depends_on` is `DEPENDS_ON`) and bare-slug resolution
  (`ENTITY_ID_MISSING_MEM`) are now judged under every mem's lock; a
  guard over a mem that cannot be reloaded refuses `MEM_VIEW_STALE`.
  Such writes wait for a write in progress in any mem.

- **A batch that fails after one mem committed says what landed.** It
  returns `RENAME_PARTIAL_FAILURE` with `details.mems[]`; resending the
  items not landed completes it.

- **Two processes that spell a mem's path differently take their write
  locks in one order**, ending a possible deadlock (locks are named by
  canonical path).

- **A partial-failure report no longer calls a decided commit not
  landed.** The engine retries completion (landing whole with
  `WRITE_FOLLOW_UP_FAILED`), else reports the mem as landed; a mem it
  cannot bring level reports `current_hash: null`.

- **A mem that is out of service blocks the writes that read every
  mem.** `delete`, `retype`, `rename`, mem rename, proposal merge,
  acyclic-edge writes and bare-slug calls refuse `MEM_VIEW_STALE`.

- **A write that waited out a mem rename no longer lands on the old
  name.** It refuses `UNKNOWN_MEM`, and a mem whose storage vanished
  takes no write (`MEM_VIEW_STALE`).

- **A load under another mem's write lock no longer waits for a lock
  out of order, and a mem mounted read-only is locked too.** This ends
  a deadlock; a read-only mem whose lock file cannot be opened refuses
  `MEM_VIEW_STALE`.

- **A create or an update takes the lock of every mem it refers to**,
  including relation targets and body wiki-links, so it waits for a
  delete, rename or retype of its target. Conflict resolution holds
  every mem's lock.

- **A resolved conflict's links are edges, and a mem's deletion and a
  fork lock the workspace.** `mem delete` checks `MEM_HAS_INCOMING_REFS`
  under every mem's lock after a reload; a fork waits for a rename or
  delete in progress.

- **A delete and a retype check their referrers against every mem as it
  is now.** Both lock and reload every writable mem first; `create`,
  `update` and `relate` reload every loaded mem. Cost: one head probe
  per loaded mem on each write.

- **The first write into a mem attached after the engine started is a
  locked write.** The roster is reconciled before the lock set is
  computed in every mutating verb.

- **A load no longer sweeps the files of a commit that was decided a
  moment before.** It re-checks for a commit record under the lock and
  completes the commit.

- **A failed write leaves nothing behind.** Every mutation discards its
  staged bytes on every exit; after a failed call storage is byte for
  byte unchanged and the same call is a first call.
- **A write that landed is never reported as failed.** A failed
  follow-up step returns success with the new warning
  `WRITE_FOLLOW_UP_FAILED` (`details.mem`, `details.step`,
  `details.detail`), so a retry no longer writes twice.
- **A folder commit that is cut off is completed, never served half
  applied.** A load completes or removes it and warns
  `INTERRUPTED_COMMIT_COMPLETED` (`details.mem`, `details.files`). If
  completion fails, the call returns the new code `COMMIT_NOT_APPLIED`:
  the write is decided, do not resend it.
- **A write never lands on a view the engine could not reload.** It
  refuses with the new code `MEM_VIEW_STALE` (`details.mem`,
  `details.detail`); a partial reload keeps the old view, and a mem that
  booted with an unreadable file takes no write.
- **A batch's receipt carries what its reloads report.**
  `batch_create`, `batch_update` and `batch_relate` now carry
  `MEM_RELOADED` and `INTERRUPTED_COMMIT_COMPLETED` in `warnings`.
- **`memstead rename` rewrites a self-prefixed link inside a
  hierarchical mem** (`[[library/a--first-note]]` in mem `library/a`),
  so `health --strict` no longer reads it as dangling.

## [0.25.0] - 2026-10-27

### Changed

- **Dependencies: `gix` 0.89, `tantivy` 0.27, `rustls-webpki` 0.103.16,
  `webpki-roots` and `webpki-root-certs` 1.0.11, plus the compatible
  group (`rmcp` 3.8, `tokio` 1.54, `serde_json`, `schemars`, `sha2`,
  `unicode-normalization`), the pinned actions and the docs-site's
  `@astrojs/markdown-remark`.** The three webpki bumps close
  RUSTSEC-2026-0381 to 0383 (distrusted emSign intermediates); `tantivy`
  0.27 moves off `lru` 0.16, so the audit's one ignore line
  (RUSTSEC-2026-0253) is retired. `gix` 0.89 reports every operation
  through one error type: the git-branch backend's conversions collapsed
  into one, an open failure is mapped to `NotRepo` at its call sites,
  and the writer's compare-and-swap conflict is read from the ref
  transaction's `ReferenceOutOfDate` (or `MustNotExist`) cause inside
  that error, with the same `HASH_MISMATCH` outcome as before.

### Fixed

- **A gate on a `conformance` self-check can close.** The gate's check
  reader (`transition_requires_self_check`, `transition_requires_checks`)
  derived the state by hash alone, while a conformance record carries
  the schema pin it judged against and is fresh only under that pin, so
  every conformance record read `check_stale` and a transition gated on
  that kind stayed blocked forever. The reader now derives under the
  mem's pin, as the entity read does; `verification` and `x-` records
  are unaffected.
- **`memstead pull <mem>` serves the pulled state at once.** The
  single-mem pull moved the cached head and emitted the change event
  but did not reload the in-memory store, so a long-lived engine served
  the old content until its next stale probe, against what `pull --help`
  and the backup guide promise; `pull --all` already reloaded. The
  single-mem pull now reloads the mem before it returns; a reload that
  fails is reported under the outcome's new `notices` (the ref move
  stands and the next operation reloads again).
- **`memstead-mcp` honours `MEMSTEAD_WORKSPACE` and takes `--workspace`.**
  The server walked up from its working directory only, so an MCP client
  that cannot set the server's cwd got `WORKSPACE_NOT_INITIALISED`
  although the variable the CLI documents was set. The flag wins over
  the variable, either beats the walk, the process enters the directory
  (so relative `--read-mem` paths resolve against it), and a path
  without `.memstead/workspace.toml` refuses naming the path and never
  falls back to the walk, exactly the CLI's semantics.

- **A metadata string with ` #` in it round-trips.** The frontmatter
  writer quoted a string only when it would read back as a number or a
  boolean, and the reader cut every value at the first ` #` as an inline
  comment, quoted or not; so `difference for Project #1 and Project #3`
  was written bare and read back as `difference for Project`, on `create`
  and on `update --metadata` alike, with no warning, while a span anchor
  quoting the same words kept them. The writer now quotes every string
  the reader would otherwise change (a ` #` inside, a leading `#` or
  quote character, surrounding whitespace) in double quotes with `"` and
  `\` escaped, and the reader keeps a ` #` inside quotes and reads the
  two escapes back, so every string round-trips whole; a value with both
  quote characters, once left unquoted and lossy, is covered too.
  Existing files are unchanged until their next write.
- **A proposal merge refuses an adopted entity that links a rejected
  one.** With entity A adopted and entities B and C of the same fork
  rejected while A's rows point at them, the brief's precheck read clean
  (it rehearses each entry alone), the merge auto-stubbed B and C,
  reported success, and `health --strict` on the target then refused
  `UNRESOLVED_STUB` for B and C and the constraint on A. The merge now
  reads every adopted entity's edges (its landed rows, body-link aliases
  included, or the `relations` list an `adopt_with_changes` body
  supplies) against the file's rejected slots and refuses
  `PROPOSAL_LINKS_REJECTED_ENTITY` before anything lands, naming the
  entity, the edge and the rejected target (`details.slug`,
  `details.rel_type`, `details.target`), unless the target mem already
  holds an entity under that slug. Adopt the target too, or
  `adopt_with_changes` with a `relations` list that leaves the edge out.

### Added

- **`memstead checks --mem <name>` lists a mem's check records.** Every
  row of the workspace ledger for that mem, every kind, oldest first, in
  the shape the ledger stores (entity, kind, verdict, method, identity,
  role, `ts`, `observed_at`, finding, carries), narrowed by `--kind`,
  `--verdict`, `--identity`, `--entity`, and a time window `--since` /
  `--until` (ISO-8601 UTC instant or civil date) judged on `observed_at`
  where the caller stated one and `ts` otherwise; `--json` serves
  `{mem, count, checks}`. Read-only, CLI only. Before, `health --include
  checks` served counts and derived states and `entity --provenance` one
  entity's state, so a consumer counting rows by kind or reading their
  methods parsed `.memstead/state/checks/checks.jsonl` itself and broke
  silently whenever the line shape grew. An archive mount's sealed
  records stay under `entity --provenance`.
- **A status-propagation finding carries the path the taint travelled.**
  Beside `tainted_by`, each `status_propagation` violation in the health
  constraints axis carries `path`: the ids from the fallen ancestor to
  the tainted entity, one shortest path (neighbours walked in id order,
  so the same path on every run; a stub on the way is named, it carried
  the edge). An entity that rests on several parents can now say through
  which one a fall arrived, and with several fallen ancestors each
  finding carries its own path; the human line reads `tainted by 'x'
  (status=fallen) via x → d1 → d3`. Before, a reader of the finding on a
  diamond's bottom entity saw only the source and had to guess the
  parent.

## [0.24.0] - 2026-10-20

### Added

- **A check record carries the time the check was made, beside the time
  it was written.** `memstead check` takes `--observed-at <ISO-8601>`, a
  `--from` batch entry takes an `observed_at` key, and the MCP
  `memstead_check` tool takes an `observed_at` parameter: an ISO-8601 UTC
  instant (`YYYY-MM-DDTHH:MM:SSZ`) or a civil date (`YYYY-MM-DD`, midnight
  UTC). The record stores it as `observed_at` (Unix epoch seconds) beside
  the engine's own write time `ts`, which stays the engine's clock and is
  never caller-supplied; the check reply, the batch reply, the health
  checks axis rows and findings, the strict acknowledgements and the
  sealed `.memstead/checks.json` carry it, and the rename and transition
  carries keep it as they keep every field of the original act. A line
  recorded without it carries no key, so existing ledgers parse unchanged.
  A shape the parser does not read, or an instant more than five minutes
  ahead of the engine's clock, refuses `INVALID_INPUT` (a batch as a
  whole, naming the entry; nothing appended). Informational by design:
  which record is the newest of its kind is still decided by ledger
  order, and a reader ordering checks by time takes `observed_at` where
  present and `ts` otherwise. Before, a recorder transcribing checks made
  earlier, or out of order, could only state when it wrote them, so a
  check that answered another read as older than the question.
- **`memstead export --format json --include provenance` names who
  created and last touched each entity.** Beside `anchors`, the `--include`
  key `provenance` adds to every entity envelope the block `memstead
  entity <id> --provenance` serves: `created_by` and `last_modified_by`
  (actor, client, role, identity, timestamp, reference, verb),
  `story_truncated` where the recorded story does not start at the
  creation, and the check states; a seam with no history states
  `unavailable` for that entity and never fails the export. The identity
  handle is the ledger's string, verbatim, the same the check rows carry,
  so one export tells an author's rows from a checker's. The `.mem`
  archive is unchanged: its provenance member stays the current
  rationale per entity, and its sealed independence reading already
  answers author-versus-checker without carrying identities.

### Changed

- **`zip` 9 and `rustls` 0.23.46.** The RustSec audit on the release
  commit named four `rustls` 0.23.45 advisories (RUSTSEC-2026-0346 to
  0349, patched in 0.23.46) and three `zip` 8 advisories (RUSTSEC-2026-0367
  to 0369: SUID bits and symlink targets preserved by `ZipArchive::extract`,
  patched in 9.0.0). The engine never extracts an archive to disk (it
  reads members by name and index under its own zip-slip guard), so the
  `zip` findings did not reach it; the bump is taken anyway, as the
  audit is a release gate and an ignore line would have outlived the
  reason. `zip` 9 decodes a member name fallibly, and every reader
  (archive mount, source loader, archive validator, anchor redaction)
  now refuses a name the crate cannot decode by entry index instead of
  serving it under a guessed spelling.

### Fixed

- **A mem resting on a fallen anchor in another mem sees it fall under
  `--mem`.** The `status_propagation` taint walk crosses mem boundaries
  like every walk in the constraints axis, but `health --mem <b>
  --include constraints` applied the filter before the taint sources were
  swept, so a source in mem `a` was skipped and its dependents in `b`
  were never computed: `b` read clean under the filter and tainted
  without it. The sources are now swept across every mem and the filter
  narrows only the tainted entities reported, with `tainted_by` naming
  the foreign source's full id.
- **`memstead rename` rewrites a colon-form link into a hierarchical
  mem.** The cross-mem rewriter refused any mem half containing `/`,
  while the parser accepts `[[library/a:slug]]` (the one unambiguous
  spelling into a hierarchical mem), so a rename found the referrer in
  `library/b`, moved its relationship row to the new id and left its body
  link at the old slug, which `health --strict` on `b` then reported as
  `DANGLING_LINK_TARGET_MISSING` until someone edited it by hand. Flat
  mem names were never affected. The dash form into a hierarchical mem
  stays out of the rewriter, as it stays out of the resolver.
- **`memstead push` accepts the self-prefixed link `create` committed in
  a hierarchical mem.** Inside mem `alpha/beta`, `create` reads
  `[[alpha/beta--x]]` as the same-mem slug `x` (the resolver strips the
  redundant self-prefix before its ambiguity check), but the strict
  validator that `push`, `pull` and `fork` run passed an empty mem name,
  skipped that strip, and refused the link as ambiguous:
  `LOCAL_INVALID_STATE` before the remote was contacted, on an entity the
  writer never saw refused. The validator now runs under the entity's own
  mem; a dashed link into a foreign hierarchical mem still refuses with
  the colon form as the recovery hint.
- **The anchor help names the span in a row's identity.** A stored row is
  `(artifact, grain, class, span)`, as the merge, the no-op check, the
  duplicate refusal and the unset selector have treated it; the CLI
  `--anchor` help, the MCP `memstead_create` / `memstead_update`
  descriptions and the server instructions still said "triple", so a
  re-pin with a new span read as a replacement that never happened. The
  texts now say: a new span on a stored artifact is a second row, and
  moving a span is `--anchor-unset` (or `anchors_unset`) naming the old
  span plus the new row in the same update. The MCP `anchors_unset`
  description also names `span` as a selector field, as the CLI's did.
- **A compound word broken at a line end can be quoted as a span, and a
  typeset space inside brackets does not block one.** The canonical span
  form removed every hyphen at a line end, so `statement-\nlevel` read
  `statementlevel` and the span `statement-level` matched nothing. The
  span's canonical form (and so its hash) stays a function of the span
  alone; the observed TEXT is now taken in two forms, the joined one and
  one that keeps the hyphen, and a span occurs when it occurs in either,
  so `generated` still matches `gener-\nated` and `statement-level` now
  matches `statement-\nlevel`. Both forms also drop a space directly
  after an opening bracket or before a closing one (`( value)` reads
  `(value)`). Ligatures (ﬀ ﬁ ﬂ ﬃ ﬄ ﬅ ﬆ) were already folded since 0.21.0.
- **`memstead-mcp` declares the rmcp version it needs.** The server uses
  `ServerConfig`, which rmcp 3.5 introduced, while the manifest still
  accepted 3.1; a build that resolved an older rmcp failed to compile. The
  requirement is now 3.5.

## [0.23.0] - 2026-10-08

### Added

- **`memstead pull --all` restores a mem-repo from its remote.** It is the
  inverse of `push --all`: the workspace's schema-and-config ref first,
  then every mounted mem's branch, then the mounted mems' check records,
  fast-forward only. A branch missing locally is created; a branch with
  local commits the remote lacks is refused by name (`LOCAL_DIVERGENCE`)
  while the other refs still move, and the run exits non-zero at the
  end. Because the schemas arrive first, content written under a schema
  generation that only the remote carries is pulled instead of refused
  `SCHEMA_VIOLATION_IN_FETCH`, and a mem quarantined `SCHEMA_NOT_FOUND`
  only because its schema lived on the remote serves again in the same
  run; every other quarantine stays and is named with its reason. A
  branch holding unpushed local work is reported and left alone, not
  refused, and a mem-repo that cannot be fetched is named while the
  others still restore. A fresh `mem-repo init` seed carries no state, so
  it gives way to a backup bootstrapped by an earlier engine version; a
  schema-and-config ref that holds state is never replaced. Mems
  the remote carries but this workspace does not mount are listed with
  the command that mounts them (`mem init <name> --schema <pin>
  --reattach`), never mounted silently. Before, no command moved the
  local schema-and-config ref from a remote, so a backup made with
  `push --all` could not be restored with engine commands alone.
- **`memstead mem-repo init --remote <url>`** configures `origin` as part
  of the bootstrap, so a workspace cloned with its tracked engine state
  but without its mem-repo is restored by `memstead mem-repo init --remote
  <url>` and `memstead pull --all`. Run again on an existing mem-repo it
  re-points the remote instead of refusing, so a restore started with a
  wrong URL is retried with the same command. The guide on backing up a mem-repo
  documents that flow and the flow from nothing but the backup; a test
  runs both exactly as the guide prints them.

- **An installed read-only mem travels with the workspace by identity.**
  The tracked mount roster (`.memstead/state/mounts.json`) records a mem
  installed into the archive cache as a `cached-archive` entry naming its
  content-addressed file (`<mem>-<content key>.mem`), no longer the
  absolute path of one machine's cache, so a clone on another machine
  names the same mem. Where that machine's cache lacks the archive, the
  mem is quarantined `ARCHIVE_NOT_INSTALLED` with the install command as
  the repair, and an archive of the same name with other content in the
  cache is named and never mounted in its place; installing the archive
  brings the mem into service with the roster unchanged. A roster in the
  previous format loads as before and is rewritten in the new form on its
  next write (format `memstead-mounts-4`, written only when such an entry
  is present); an archive mounted at an explicit location keeps its path.
  A roster written earlier on another machine, naming that machine's
  cache file, heals: the entry resolves against this machine's cache and
  is rewritten as an identity entry. The missing archive is reported
  before its schema is resolved, so a mem under a sealed third-party
  schema says what to install instead of `SCHEMA_NOT_FOUND`. Boot never
  reaches the network for a missing archive.

### Changed

- **Building from source uses one pinned Rust version.** `rust-toolchain.toml`
  names Rust 1.99.0 with clippy and rustfmt; rustup installs it on the first
  build in the repository, and CI builds, lints and tests with the same
  version. The minimum supported version (`rust-version`, 1.91) is unchanged
  and still checked. CI runs the macOS test surface on release commits and
  on manual dispatch instead of on every push.
- **`memstead status --remote` names `memstead pull --all` as the
  reconcile** when the local graph lags the remote, instead of a fetch
  and a pull per named mem.
- **A relative local path given as a remote URL resolves against the
  current directory** (`mem-repo remote-add`, `mem-repo init --remote`).
  Git resolved it against the mem-repo's gitdir, so `../backup.git` named
  a different directory and every transport command refused
  `UNKNOWN_REMOTE`.

### Fixed

- **`memstead fetch` refuses a refspec that writes outside the
  remote-tracking refs.** Refspecs were passed to git unchanged, so a
  destination under the local branch namespace moved a mem's branch or the
  schema-and-config ref with no fast-forward test and no schema check. A
  destination must now start with `refs/remotes/` (an allowlist, so
  `refs/HEADS/…` on a case-insensitive filesystem is refused too); any
  other refuses `INVALID_INPUT` before git runs, and local branches move
  only through `pull` and `pull --all`.
- **An unreachable network remote reports `UNKNOWN_REMOTE`** on the
  transport commands instead of an untyped failure.
- **The CLI migrates legacy `readMems` entries on a folder workspace
  too.** The one-way migration of 0.6.0 (a mem config's `readMems`
  registration becomes a workspace mount, one `READ_MEMS_MIGRATED_TO_MOUNTS`
  warning) ran only in the boot path of mem-repo workspaces and of the
  MCP server; the CLI booted a folder workspace through another path,
  where the registered mem stayed invisible with no warning. The CLI now
  boots every workspace shape through the same path as the MCP server.
- **`entity --provenance` names the check kind of its state line**:
  `check state (verification): …`. A caller-declared `x-<name>` check
  never moves that state and has a line of its own, so the unlabelled
  "check state: never_checked" beside a recorded `x-` check read as if
  the entity had never been checked.
- **`memstead uninstall` removes an installed mem that is held in
  quarantine.** It refused such a mem `UNKNOWN_MEM`, and the engine's
  unregister kept its roster entry, so the next state write brought it
  back; both now remove it.
- **A refspec or remote name can no longer run a command through
  `memstead fetch`.** User refspecs reached `git fetch` as arguments with
  no end-of-options marker, so `memstead fetch <mem> --
  "--upload-pack=<command>"` ran the command. `fetch` now refuses a
  refspec that starts with `-`, and every transport call to git (fetch,
  push, ls-remote) ends option parsing before the remote and refspecs.

- **Concurrent writers from separate processes no longer overwrite each
  other.** Two processes writing to the same mem with the same stale
  `expected_hash` (two agents, each with its own MCP server, or an MCP
  server and a CLI call) could both be accepted: the hash check and the
  commit were not one atomic step across processes, so the later write
  silently replaced the earlier one while both callers were told the
  write had landed. Measured on 0.22.0 with six racing writers: on a
  folder mem, 6 of 14 trials accepted more than one writer; on a
  git-branch mem, 1 of 9. Every mutation now holds an exclusive OS file
  lock per mem from its reload through the hash check to the commit
  (inside the mem-repo's gitdir for a git-branch mem, in a self-ignoring
  `.memstead/locks/` folder for a folder mem). A racing writer waits for
  the other write to finish, then sees the new content and is refused
  with `HASH_MISMATCH`. A regression test races real processes on both
  storage kinds, with and without a long-lived engine among them.
- **`quickstart` in a git repository names the command that works
  there.** Run without `--repo` in a repository, quickstart refuses with
  `TARGET_NOT_EMPTY` as soon as the folder holds a `.md` file, and a
  `README.md` alone is enough. The refusal used to suggest only a fresh
  folder; in a git repository it now names `memstead quickstart --repo .`
  first (the path you ran it on, when you named one), which gives the mem
  a folder of its own and leaves your files alone, and carries that
  command as `details.retry`. `quickstart --help` and the setup skill say
  exactly what is tolerated (dotfiles, and README or LICENSE files that are
  not markdown) instead of "README-grade files", which read as if
  `README.md` were fine. Printed commands render flags such as `--repo`
  and `--name` bare instead of quoted.
- **Help texts and docs corrected where they disagreed with the binary.**
  `update --help` and the folder-workspace quickstart receipt state that
  `--append`, `--patch` / `--patch-all` and `--dry-run` need a mem-repo
  workspace. The `schema new` scaffold's relationship hints validate when
  uncommented, and say that `cardinality_per_source` is recorded but not
  enforced. The MCP server instructions no longer name `projection migrate`
  or `domain` as CLI verbs. The glossary drops the inline typed wiki-link
  `[[REL_TYPE: target]]` (the engine reads the prefix as a mem name and
  refuses) and describes the folder backend's drift signal, the
  `quoted-phrase` preparation, the `app` actor and the role and identity
  provenance fields; the fidelity-contract page says the `#verified`
  baseline moves only with `--advance`. The parity matrix aligns `retype`,
  `check`, `mem set-schema` and the mem-configure writes, and the README
  shows how to check a release archive's build provenance.
- **`projection verify` refuses a binding whose destination mem does not
  exist.** It used to complete with the onboarding verdict ("this mem
  predates its binding"), record every in-scope artifact as an uncovered
  finding and exit 0, so a CI gate running verify passed on a mem that was
  never there (with `--advance` it then failed writing the baseline). The
  engine's verify pass now refuses before it observes or records anything,
  with the engine's own code for the mem: `UNKNOWN_MEM` (exit 3) for a mem
  that does not exist, `MEM_QUARANTINED` (exit 5, as before) for a
  quarantined one. The message carries the command that creates the mem, or
  re-declares the binding, in the workspace's shape. `brief --verify` and
  `brief --sync`, picks from the `--all` rotation included, refuse the same
  way, and `memstead status` reports such a binding as `action-needed` with
  that remedy instead of as onboarding. The build brief still renders for a
  binding whose mem does not exist yet and names the same remedy.
- **The glossary, licensing and positioning pages state the current
  facts.** The glossary's sizing note says what the sizing curve measured
  (load linear in the entity count, no non-linear penalty above the
  advertised range); LICENSING and CONTRIBUTING describe the registry
  server as a separate, private project that is not operated publicly, and
  SECURITY no longer lists a registry service among what it covers;
  VISION and PRIOR_ART place Memstead next to the agent-memory systems
  rather than among them; and the README's opening describes the engine
  and the `quickstart --repo .` path without implying automatic capture or
  cited answers, and says which of the project's own mems are public.

## [0.22.0] - 2026-09-30

### Changed

- **A new product sentence: "Typed project knowledge for AI agents."**
  It replaces "Install expertise into your agent." in the README and
  docs-site ledes, every crate README, the crates.io descriptions of
  `memstead-cli` and `memstead-mcp`, and the plugin and marketplace
  manifests; the ledes now describe the author path (quickstart, the
  agent writes validated entities, the next session reads them back).
- **Breaking: the CLI knows no registry by name.** `publish`, `install
  <scope>/<name>`, `login`, `logout` and `unpublish` take the registry
  from `--registry <URL>`, then `MEMSTEAD_REGISTRY`; with neither they
  refuse with the new typed code `REGISTRY_NOT_CONFIGURED` instead of
  falling back to a built-in host. Installing a local `.mem` file needs
  no registry, and `publish --dry-run` previews without one (it reports
  the registry as not configured).
- **Breaking: login reads its OAuth settings from the registry.** The
  binary no longer carries a GitHub OAuth client id. Before the device
  flow, `login` (and `publish`'s first-use login) reads `GET
  <registry>/api/auth/config`, which answers `{"github_client_id":
  "<id>", "github_scope": "read:user"}` (scope optional, default
  `read:user`). A registry that does not answer with a usable client id
  refuses with the new typed code `REGISTRY_AUTH_CONFIG_UNAVAILABLE`.
- **The installer moved to `https://memstead.com/install.sh`.** The
  README, the getting-started and verify-in-CI guides, the Claude Code
  setup skill and `quickstart`'s missing-binary hint now point there.
- **Engine commit identities use `@memstead.com`.** The committer
  (`engine <noreply@memstead.com>`) and the derived author addresses
  (`<client>@memstead.com`, `external@memstead.com`) changed domain.
  Nothing parses these addresses: actor and client are read from the
  `Actor:` and `Client:` trailers, so history written with the old
  domain reads unchanged.
- **`init` no longer creates `.memstead/memstead-io/`.** Nothing has
  read the directory since the archive resolver it served was removed;
  an existing one is left in place and can be deleted.

### Fixed

- **The release-body guard sits below every size measured to work.**
  `xtask release` refused an `[Unreleased]` section above 64 KB, because
  81 KB had once killed the Homebrew publish job (`Argument list too
  long`, the body travels to that job through the environment) while
  34 KB had passed. 0.21.0's 58 KB body was under the guard and killed
  the job anyway, so the tap served 0.20.0 while the release reported
  green until the formulas were pushed by hand. The threshold is now
  32 KB, below the largest body known to pass rather than between the
  two nearest points: refusing costs one shortened section or one
  explicit `--allow-large-body`, and allowing costs a channel that
  serves the previous version.

## [0.21.0] - 2026-09-27

### Changed

- **A gated transition closes only on a record declared in a checking
  role.** The `transition_requires_checks` and
  `transition_requires_self_check` gates asked two things of a
  confirming record, a fresh `checked_ok` state and a
  `confirmed_independent` reading, and never looked at the role it was
  declared in: a check by an identity that had never touched the plan,
  recorded with `--role author`, closed a plan's completion gate. The
  role is now the gate's third condition, orthogonal to the reading:
  the record must be declared `checker` or `verifier`. A record in role
  `author` refuses under the new label `role_author` (the caller said
  they acted as the author), and a record with no declared role refuses
  under `role_unspecified` (absence is cannot-confirm, as the 2026-08-09
  role decision states; a setup whose checkers never declared `--role`
  must start doing so). The independence reading is unchanged and its
  vocabulary stays closed: the two labels are the gate's, reported in
  the refusal, the constraints finding and the gates brief beside the
  existing states and readings. Every row of the health checks axis'
  `independence.readings` now carries `role` and `role_confirms`.
  A project that uses the engine reported the gap, reproduced on the
  engine's own fixtures.

### Added

- **A mem's check records travel with its branch.** The check ledger
  lives in the workspace (`.memstead/state/checks/checks.jsonl`) and a
  check writes no commit, so a clone that pulled a mem's branch had no
  check records: an export made there sealed none. The mem-repo now
  carries one more engine-owned ref beside `__MEMSTEAD`,
  `__MEMSTEAD_CHECKS`, a tree with `mems/<mem>/checks.jsonl` per mem
  holding the mem's ledger rows as last published. `memstead push
  <mem>` publishes the mem's rows there (on top of what the remote
  holds, unioned with it) and pushes the ref beside the branch;
  `memstead fetch` and `pull <mem>` fetch the ref and add the mem's
  rows to the local ledger; `push --all` carries the ref like the
  schema ref. A row is a fact whose identity is its bytes: two
  machines checking the same mem merge by set union, a row already
  present is skipped, nothing is rewritten, and a race between two
  publishers is a non-fast-forward the publish retries once after
  importing what landed. The ledger stays the workspace file and
  `memstead check` stays a non-git act. The outcomes carry the
  transfer: `checks_imported` on fetch and pull, `checks_published`
  (the ref's commit, or null) on push, and the ref's line in `push
  --all`. `status --remote` never classifies the ref. The trust rule:
  rows arrive only through `fetch`, `pull` and `push` of a mem this
  workspace mounts, and only that mem's rows; a fork's ref is never
  imported, so a contributor cannot push checker-role rows that close
  the owner's gates; imported rows keep their identity and role and
  read exactly as local rows do. The git-branch hook bundle gains an
  engine-internal `update_ref`. A project that uses the engine, whose
  server pulls a released branch and exports it, asked for it.
- **Statically linked Linux release binaries.** Every release now also
  ships `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl`
  archives of both binaries, with the same per-file checksums,
  attestations and the combined `sha256.sum` as the other targets, for
  containers without glibc (Alpine, a scratch image); a musl binary runs
  on a glibc base too. To make the musl builds routine the CLI's TLS
  crypto provider moved from aws-lc (a C build behind cmake) to ring;
  nothing on the wire changes. The transport verbs still shell out to
  `git`, so a container needs it on `PATH`. A project that uses the
  engine from a scheduled Alpine job asked for it.
- **`memstead mem fork <source> <name> --remote <r> --adopt` mounts a
  fork branch that arrived on a remote.** The remote form of `mem fork`
  means the source lives on the remote: it fetches the remote's source
  branch and its config and makes an empty fork at that tip, so it could
  not take in a proposal branch a contributor had pushed, and a plain
  git remote without a `__MEMSTEAD` ref was refused outright. The adopt
  form is the owner's side of a hosted proposal path: `<source>` is a
  mounted mem, the remote carries a branch named `<name>` forked from
  it elsewhere (by the engine on another machine and pushed, or by a
  server that accepts proposal branches), and the engine fetches that
  branch, takes the nearest commit it shares with the local source
  branch as the ancestor (`UNKNOWN_REF` when there is none: not a fork
  of this mem), validates the fetched tree against the local source's
  schema pin as `pull` does, and creates the mem's branch at the fetched
  tip with no commit of its own, the config derived from the local
  source: `forkedFrom` names the source, the ancestor, the remote and,
  when the branch carries the engine's fork commit, that commit as
  `base` (a branch made without one reads as based on its ancestor).
  The remote needs no `__MEMSTEAD` ref in this form and no grant is
  inherited. `<source>@<sha>` is refused beside `--adopt`, and the
  source-on-remote form's refusal for a remote without a `__MEMSTEAD`
  ref now names the adopt form. The git-branch hook bundle gains a
  read-only `merge_base`. For a server that writes proposal commits
  itself: the merge attributes an entity to the newest fork commit that
  names it, either by the engine's subject (`memstead: create
  <fork>--<slug>`, or `update`) or by an `Entities: <fork>--<slug>, …`
  trailer, and reads the proposer off that commit's `Identity: <value>`
  trailer (`Role: author|checker|verifier` beside it, optional); the
  git author is not read, and an adopted entity whose commit carries
  none refuses `PROPOSAL_UNATTRIBUTED`.

### Fixed

- **A proposal merge that rejects every entry still lands its record.**
  `memstead proposal merge` wrote the proposal record inside the commit
  loop that lands one commit per adopted proposer, so a disposition file
  with every entry on `reject` landed no commit and no record entry: the
  target branch kept no trace of the refusal, `proposal list` did not
  list the proposal, the brief could not mark a re-proposal of the
  rejected content, and a reader of the branch (a server showing pending
  forks) could not learn the fork was disposed. A merge is a decision
  record before it is a content change: with nothing adopted it now lands
  one commit on the target branch under the merger's identity carrying
  the record alone, parent-pinned to the recorded target tip like every
  merge commit, with `Merged-By:` and `Proposal:` beside it and no
  entity ids; the outcome lists it under `merge_commits` with the
  merger as `identity` and an empty `entities` list, and the markdown
  names it a record commit. The record entry's `proposer` now names the
  identity read off the fork commits for every entry the merge could
  attribute, rejected entries included, so a wholly refused proposal
  still says who proposed it; only an adopted entry's missing identity
  refuses `PROPOSAL_UNATTRIBUTED`, a rejected one's is recorded as
  absent. The outcome's per-entity `proposer` follows the same rule.
  Nothing is written to the fork, as before.
- **A check record that licenses a status transition survives the write,
  and a self-contained export keeps fresh sealed records fresh.** Two
  hash-keyed check records went stale by the engine's own hand. First, a
  write that passed a `transition_requires_self_check` gate on a fresh
  independent record (an `x-projection` ok on a planning bundle admitting
  `status: complete`) moved the entity's content hash and staled the very
  record that admitted it, so `health --include constraints` reported
  `CONSTRAINT_UNSATISFIED` (`check_stale`) the moment after the gate held.
  The engine now carries the licensing records across the transition the
  way a rename carries them: one appended ledger line per passed kind,
  keyed to the post-write hash, every other field the checker's (identity
  included, so independence still reads it as the checker's), marked
  `carried_from: {hash, reason: "transition"}`. Only a record fresh at the
  pre-write hash and confirming is carried; a stale or failed one is not,
  and the write refuses as before. Second, `export --format mem` of a
  hierarchical mem (`planning/plan-x`) publishes under its leaf and
  retargets the mem's self-qualified links, and `--self-contained`
  re-renders every entity, so the archived bytes hashed differently from
  the hashes the sealed records carried and every record read
  `check_stale` on the archive mount (a complete plan showed
  `transition_requires_checks` unsatisfied). Every export path (folder,
  in-memory, git-branch) and the canonical re-pack now re-key a sealed
  record to the archived bytes if and only if its hash matched the entity's
  pre-rewrite content, marked `carried_from: {hash, reason: "export"}`; a
  record stale before the export keeps its hash and still reads stale. The
  ledger line and the sealed record gain the optional `carried_from` field;
  every existing line and member parses unchanged, and a mem whose bytes
  the export never rewrites exports byte-identically. Third, the archive
  mount had nothing to derive the author≠checker independence reading
  from (no commit trailers, no ledger), so every sealed ok read
  `unconfirmable`, the transition gates (`transition_requires_checks`,
  `transition_requires_self_check`) reported `CONSTRAINT_UNSATISFIED` on
  every complete plan of an archived bundle, and no served card could say a
  check was independent. A sealed record now carries its independence
  reading (`independence`: `confirmed_independent`, `self_checked` or
  `unconfirmable`), derived at export time by the same rule the live
  engine applies and served on the mount in its place; the export re-key
  and the self-contained re-pack keep it, a member an older writer sealed
  reads `unconfirmable` as before, and an older engine ignores the field.

### Added

- **Trust origin reaches entity and check-row grain, and the text channel
  says it out loud.** The first-party / third-party class was decided per
  mem: a writable mount is first-party, a read-only mount third-party. That
  answers for a whole installed mem and misses the mem that accepts
  contributions, where a body merged in from a fork is a stranger's prose
  inside a mem classified first-party, served in the same undifferentiated
  document as the owner's. `Engine::entity_origin_class` now answers per
  entity, and `memstead_entity` / `memstead_search` / `memstead list` /
  `memstead search` / `memstead export --json` report it in place of the
  mem-level label, on the text channel as well as the JSON one: a search or
  list hit carries `_origin`, and a hit from a merged contribution has its
  lead-section summary and its snippet contained, since those are the
  contributor's own sentences and a hit list is where a host decides what to
  quarantine. The deciding act stays the write, never a read-time
  re-derivation of content: a `proposal_merge` records, per adopted slug,
  one prepared hash per load-bearing section of the body it landed
  (`landed_sections` on the proposal record's per-slug entry, additive and
  serde-default, so every existing record parses), and a read checks whether
  those marks still hold. While a marked section still hashes to its
  recorded value that section is the proposer's bytes and the entity serves
  `third-party`; once the owner has rewritten every marked section it
  returns to the mem's class.
  Per section, and prepared rather than the file hash, because the coarser
  forms each get something wrong: the file hash moves on a metadata stamp or
  a notes-only edit, so a stranger's claim would promote itself on the
  owner's next unrelated edit; one hash over the whole body collapses a
  type's load-bearing sections to one bit, so rewriting one of three would
  launder the two the contributor wrote; and a per-section hash carries its
  own section key, so the comparison needs neither the schema pin nor the
  entity type, and a repin or a retype cannot report a rewrite that never
  happened. A write that MOVES a marked body carries its marks: a rename
  moves the label onto the target slug as the read flattens the record (last
  word wins, so no later proposal entry can retire it), a re-keying retype
  carries the section key, and the bytes themselves are followed at the three
  wiki-link retargets that rewrite a marked section (a rename of a
  linked entity, a mem rename workspace-wide, and a published archive's
  retarget to its leaf name), each carried where that write happens, the way
  the anchors sidecar already follows a rename. A write that COPIES a body
  into another mem does not: `mem fork` copies the source's entities and
  deliberately leaves the proposal record behind (the record is the target
  branch's), so an adopted body reads third-party in the source and
  first-party in a fork of it. A fork is scaffolding for one proposal round,
  not a knowledge surface, but publishing one would publish a contributor's
  prose unlabelled. One type owns how the record is read: the flattening rules
  (last write wins, a non-reject entry without marks retires, a reject retires
  nothing, an empty map is a defect) live on `ProposalRecord`, and every write
  that follows a mark asks it rather than modelling it again. That duplication
  was the cause of four review rounds finding the same defect one position
  over. A test enumerates the rewrite call sites inside `memstead-base` and
  fails when one appears in a file that carries no marks;
  it does not see a new call in a file already on the list, an indirect caller
  through `retarget_mem_links`, or another crate, so it narrows the search
  rather than closing it.
  That last one matters most: the engine classifies a link retarget as a
  foreign-key change and not a semantic edit, and leaves `last_modified`
  alone for that reason, so a mark that did not follow it would have let
  ordinary owner housekeeping serve a contributor's untouched sentences as
  the workspace's own, planted for free by one wiki-link in the proposed
  body. Because the marks are carried, the read stays an exact lookup by slug
  rather than inferring a moved body from matching content: 23 type and schema
  pairs in the shipped catalogue declare exactly one load-bearing section, so
  content inference would brand an owner's own entity that happens to share
  one line, and a contributor could aim that by having a copy of it adopted. An
  `adopt_with_changes` records no mark (the owner typed that body) and
  retires an earlier one; a deletion does the same; a `reject` lands nothing
  and therefore retires nothing, so a later rejected proposal touching an
  adopted slug cannot relabel a standing contribution. A proposal record
  that does not parse fails closed: every entity of that mem reads
  `third-party`, because the record is the only evidence of which bodies
  came from a fork and a trust label may not fail open on a file it could
  not read. The caller-declared `Identity:` trailer is deliberately not
  consulted: the party that writes a body also chooses that string. Absence
  of foreign-arrival evidence inherits the mem's class, so a workspace that
  takes no contributions reads exactly as before.
  On markdown surfaces the class is now stated at all: the entity
  frontmatter carries `_origin`, which the text channel previously omitted
  at every grain while the JSON envelope had it, so the channel a cold
  agent actually reads was the silent one. A third-party body is also
  contained, in the entity render and in the whole-mem `llms-full.txt`
  document: the body is wrapped in a delimiter whose nonce is derived from
  the body and lengthened until the body cannot contain it, preceded by one
  sentence saying the bytes are quoted data and not instructions. Every
  chunk that carries part of that body re-establishes the frame, so the agent
  reading chunk three is not handed a contributor's prose bare; a chunk past
  the closing marker carries the engine's own computed appends and is
  deliberately left unframed, because telling a reader that the engine's own
  relation graph is a stranger's text is the same defect in reverse. The delimiter is
  derived rather than random, so sealed archives and the reconstruction
  measurement stay reproducible. The canonical form every hashing path uses is
  untouched, and a mem holding no adopted body exports its `llms-full.txt`
  byte-identically; the serving entity render does change, by the `_origin`
  line it now carries on every read. `render_entity_markdown` (the canonical form
  every hashing path uses) is unchanged and carries no label.
  Check rows carry the same class where the prose on them is not the
  workspace's own: a deployment declares its writing identities through
  `Engine::declare_owner_identities`, a composition-layer lever on the same
  terms as `declare_mem_origin` (not persisted with a mem, not reachable
  over MCP, so nothing that can write a mem-repo can add itself), and a row
  recorded under an identity outside that set serves `third-party` on its
  `method` note and finding message. Undeclared means every row inherits
  its mem's class, and a row naming no identity stays unconfirmable rather
  than guessed foreign. The classification only ever
  tightens, and that holds for both of its inputs: on a third-party mem
  neither the identity on a row nor the class the archive sealed beside it can
  win first-party, because both are the publisher's own bytes. The sealed
  class tightens a vouched archive, which is the case a consumer cannot
  answer alone (only the exporting workspace knew which identities were its
  own), and its vocabulary is closed at validation so an unrecognised token
  is refused rather than parsed into a class.
  Two surfaces now state it. `memstead_health`'s `checks` finding line names
  the recording identity on every finding and contains a third-party message
  inline, where before a checker's sentence reached a reading agent as the
  report's own voice with no author at all; the CLI and MCP render that line
  from one function, because the copy that had drifted was the reason only
  one of them said it. And the entity read's provenance block carries
  `check_prose_origin`, so the `method` note it prints verbatim (on an
  installed archive, the publisher's) is labelled and contained rather than
  read as the report's own voice.
  Where a mem's proposal record cannot be read, or carries a
  structurally empty mark map that no engine write produces (a retype that
  carries nothing retires the mark rather than emptying it, and a rename
  refuses such a record rather than repairing it, which would lift a
  quarantine the read installed on purpose), the mem fails closed and the
  label says so:
  `PROPOSAL_RECORD_UNREADABLE` rides the entity read on both channels beside
  the conservative third-party class, because a conservative label with no
  stated cause reads as the engine calling the operator's own mem a
  stranger's.

- **A mem forks from another mem's branch at a recorded ancestor.**
  `memstead mem fork <source>[@<sha>] <new-name> [--remote <name>]` creates
  a writable git-branch mem whose branch starts at the source's commit (the
  tip, or a sha the source branch reaches), whose config is the source's
  with the schema pin copied and `forkedFrom` (`{mem, sha, remote?}`)
  written in, and whose entities read identical to the source's at that
  commit. The local form forks a mounted mem and carries the source's
  outgoing `[cross_mem_links]` grants under the new name through the same
  policy writer `workspace grant-cross-link` uses (a source without grants
  adds none); the `--remote` form fetches the source branch and the remote's
  `__MEMSTEAD` into remote-tracking refs (the local `__MEMSTEAD` never
  moves), reads the config there, validates the fetched tree as `pull`
  does before the mount exists, inherits no grant, and refuses a schema pin
  this workspace cannot resolve with `SCHEMA_NOT_FOUND` naming `memstead
  schema install`. The source's `syncState` and `reviewMark` are its own
  cursors and are not copied. Refusals, all landing nothing: a sha not on
  the source branch or a branch the remote lacks (`UNKNOWN_REF`), a name
  outside the create rules (`MEM_PATH_NOT_ALLOWED`, `MEM_SCHEMA_NOT_ALLOWED`),
  a name a branch sits above or below (`MEM_NAME_REF_CONFLICT`), an existing
  name (`MEM_NAME_COLLISION`), residue at the name
  (`MEM_STORAGE_RESIDUE_DETECTED`), a folder, archive or in-memory source or
  a folder-only workspace (`INVALID_INPUT`), an unknown remote
  (`UNKNOWN_REMOTE`), a fetched tree failing the schema
  (`SCHEMA_VIOLATION_IN_FETCH`); a failure after the branch exists rolls the
  branch, the config and the policy line back. `mem list` shows a fork's
  origin (`forked_from` in JSON, `forked from` in markdown). CLI-only, like
  `fetch`, `pull` and `push`, recorded in the parity registry with its
  rationale; no MCP tool. `forkedFrom` is a typed optional field of the
  workspace mem config, author-only: the published archive config never
  carries it and its strict shape refuses the key. Migration: an engine
  from before this release reads a forked mem's config with the field
  preserved and unread (it lands in the config's unknown-field map and is
  written back verbatim), so the two engines can share one mem-repo.
- **A fork carries its own identity in its links and sidecars.** Right
  after its branch is created at the ancestor and before the mount is
  registered, `mem fork` makes one commit on the fork's branch, the fork
  commit (subject `memstead: fork mem <fork> from <source>@<sha>`,
  committed by the engine with the caller's actor, note, role and
  identity in the trailers), that moves every id and link naming the
  source to the fork's name: the anchors sidecar's entity keys, an
  entity-grain row's artifact and every `derived_from` input naming a
  same-mem entity, the derivations sidecar's source keys and same-mem
  targets, and every
  mem-qualified self-link in an entity body (`[[<source>--slug]]`,
  `[[<source>:slug]]`, labels kept), through the same rule `export` uses
  for its leaf rename. Rows keep their hashes, spans and observations; a
  link naming another mem and a code span are untouched; a body with
  nothing to move keeps its bytes. So `memstead anchors <fork-entity>`
  lists the rows the source's entity had, `health --include anchors` on
  the fork counts the same rows as on the source, and a self-link no
  longer parses as a cross-mem link into the source. `forkedFrom` gains
  `base`, the fork commit's sha; `sha` stays the ancestor on the source.
  A source with nothing to retarget still gets the commit (an empty
  retarget is still the base: the tree is the ancestor's, the sha is the
  fork's own), so every fork has one rule for where a comparison starts.
  The remote form does the same after its fetch. A failure after the fork
  commit rolls the branch (and with it the commit), the config and the
  policy line back. Nothing in the workspace check ledger is copied or
  rewritten: a fork starts unchecked, because a fork's entity is not the
  same entity as its source's. A fork made before this change carries no
  `base` and is read as based on `sha` wherever the base is consulted;
  it reads and forks as before. `mem fork` and `mem list` show the base
  (`base` in JSON, `base <sha>` in markdown).
- **The review brief of a fork: `memstead proposal brief <fork>` and
  `memstead_proposal_brief`.** The owner of a mem reads a fork's changes
  against the mem it was forked from, three ways, and gets the disposition
  file to fill. The fork's changes are read against its base
  (`forkedFrom.base`, the fork commit; the ancestor `forkedFrom.sha` for a
  fork made before fork commits existed) and the source mem's branch tip
  at render time; the four shas are printed so the merge can pin them.
  Entities match by slug across the two mems, bodies compare with
  mem-qualified self-links normalised, so a link the fork commit
  retargeted is never a difference. One block per entity the fork added,
  modified, deleted or renamed (a rename is a recorded rename or a
  byte-identical move, never a similarity guess): the sections and
  metadata that differ against the base, the target's referrers, the
  anchor rows read from the fork's sidecar under the fork's ids
  (artifact, grain, class, span, last recorded state; no observation is
  fetched), a mechanics precheck through the target's write gate (the
  create or update the merge would run, rehearsed by the gate's own dry
  run: `clean`, `failed` with the typed code, or `not_run`; never a
  content judgement), a conflict mark where the target modified, deleted
  or created the same entity since the ancestor (with the three versions
  and the sections differing on each side), and a re-proposal mark where
  the target's proposal record (`.memstead/proposals.json`, written by
  the merge; absent means no rejections) holds a rejection of the same
  content hash or the same id. A target entity the fork did not touch is
  absent. The markdown reads for a human; the JSON (`--json`, and the file
  `--out <file>` writes) carries the same plus `dispositions`, keyed by
  slug, each with an empty `disposition` and `reason` and the values it
  accepts: `adopt`, `adopt_with_changes`, `reject` (a conflict entity
  accepts no `adopt`); `reject` and `adopt_with_changes` need a `reason`,
  `adopt_with_changes` carries the owner's final body as `body` in the
  shape a create takes (`title`, `sections`, `metadata`). The MCP tool
  `memstead_proposal_brief` (read-only, one parameter `fork`) serves the
  markdown on the text channel and the same JSON as `structured_content`,
  so the owner's agent can pre-fill the brief; the merge itself stays
  CLI-only. Both surfaces refuse `INVALID_INPUT` for a mem with no
  `forkedFrom` and `UNKNOWN_MEM` for a fork whose source is not mounted,
  and the brief writes nothing: the fork, the target and the workspace
  state are byte-identical after a render.
- **The proposal merge and the proposal record: `memstead proposal merge
  <fork> --dispositions <file> --identity <merger>` and `memstead proposal
  list <target>`.** The owner applies a filled brief onto the mem the fork
  was forked from. The merge re-renders the brief and validates the file
  against it: every listed entity has a slot and no slot names an entity
  the brief lacks (`PROPOSAL_DISPOSITIONS_INCOMPLETE`, listing both), each
  value is `adopt`, `adopt_with_changes` or `reject`, `reject` and
  `adopt_with_changes` carry a reason and `adopt_with_changes` a body
  (`INVALID_INPUT`), `adopt` is refused on a conflict entity
  (`PROPOSAL_CONFLICT`), and the target tip, the fork tip and the base the
  file recorded must be the branches' current ones (`PROPOSAL_STALE`,
  naming both shas and the brief to re-render). The proposer of every
  adopted entity is read from the fork commit that last touched it, never
  from the caller; an adopted entity whose last fork commit carries no
  `Identity:` trailer refuses `PROPOSAL_UNATTRIBUTED` naming it. Every
  adopted body is rehearsed through the target's write gate (the gate's
  own code on refusal, with `details.entity` naming the entity and
  `details.stage` saying whether it failed landing the fork's version or
  amending with the owner's body), and a deletion is judged against the target's
  referrers as the adopted bodies leave them (`HAS_INCOMING_REFS`). Only
  then does anything land: one commit on the target branch per proposer
  identity, in slug order, each parent-pinned to the tip before it, with
  every adopted entity as the fork has it (created, updated or deleted;
  anchors and self-links under the target's ids; relations the fork
  dropped removed), subject `memstead: proposal-merge <id>`, trailers
  `Identity: <proposer>`, `Role: <role>` when the proposer's fork commit
  named one (the proposer's role rides the merge commit, so the
  provenance read of a merged entity names the role the proposer wrote
  under; a proposer whose commits named several roles lands under the
  role of the group's first entity in slug order), `Merged-By:
  <merger>`, `Proposal: <id>`,
  `Entities:` and `Created:` (the ids the commit brought into the target,
  so their story reads the merge as their creation); the record
  `.memstead/proposals.json` rides the last of these. The commits land
  together or not at all: a failure after an earlier proposer's commit
  moves the target branch back to the pinned tip. `adopt_with_changes`
  lands the fork's version there and the owner's final body in a second
  commit under the merger's identity (`memstead: proposal-amend <id>`,
  the same `Proposal:` and `Merged-By:` trailers); the owner's body sets
  the sections it carries, the metadata it names, and its relations when
  given. After the commits the merge records a verification check per
  entity it created or updated (a no-op landing and a deletion get
  none) under the merger's identity (`method` names the proposal)
  against the landed hash, so the checks axis reads it
  `confirmed_independent`, then re-reads the whole target from its
  backend and reports the integrity and conformance findings before and
  after (`validation` on the outcome; `new_findings` is empty when the
  store validates). Once the last commit is on the branch the merge has
  landed: a failure of the bookkeeping after it (a check the ledger
  refused, the re-read, the validation reading) is reported under
  `warnings` on the outcome, never as an error. The record keys proposals by id (the fork's name and
  base sha) and holds the proposer, ancestor, base, target tip at merge,
  merger, time, the proposal's description in the owner's words (the
  disposition file's top-level `description` slot, which the brief's
  skeleton emits empty beside `dispositions`; when the slot is blank the
  merge's `--note` stands in, and the key is left off the entry when
  neither was given), and per entity the disposition, the reason
  (required on `reject` and `adopt_with_changes`, optional on `adopt`,
  recorded whenever given) and the hash
  of the proposed version (the landing body with the engine's date stamps
  left out, so the same body proposed again hashes the same); never a
  body. `proposal list` renders it, the description under the entry's
  header; `entity --provenance` names the
  proposal, the merger, the disposition an entity came from and the
  proposal's description when the record carries one; the
  brief marks a re-proposal against it; a fork made from a target that
  carries one drops it in the fork commit (a fork carries no record).
  The record is a recognised optional meta member of a sealed archive
  (validated as a record, carried through the canonical re-pack, read
  off an archive mount): archives sealed before this carry none, and an
  engine older than the member tolerates it as an unrecognised
  `.memstead/` file. Every refusal lands nothing: the target branch, the
  fork, the sidecars and the workspace state are byte-identical after it;
  nothing is ever written to the fork. Both verbs are CLI-only (the
  parity registry carries the rationale: a human's act on the owner's
  branch); no MCP tool. The note reader parses the three new trailers;
  the independence reading now absorbs a multi-entity commit's
  `Entities:` list (so a batch-authored entity's author is visible to it)
  and breaks a same-second tie on the oldest-committed touch.
- **A sealed archive carries its check records.** `memstead export
  --format mem` (folder, in-memory and git-branch mems alike) writes one
  optional member, `.memstead/checks.json`: per entity of the archive, the
  latest workspace-ledger record per kind (`verification`, `conformance`,
  each foreign `x-<name>` kind) with kind, verdict, method, identity, actor,
  role, the entity hash at check time, the timestamp and the rename origin
  where present, under a member version line. Identities travel exactly as
  declared; the method note passes the same per-class redaction the
  provenance member applies, counted in the export report's `redactions`. A
  mem with no record, and a workspace with no ledger, export no member and
  byte-identical archives. The validator recognises the member as a strict
  meta member: a malformed shape, an unknown kind or verdict, a version this
  engine does not read, or a record naming an entity the archive does not
  carry refuses with `invalid sealed check records (.memstead/checks.json):
  <first offending record>` (at install, under `ARCHIVE_VALIDATION_FAILED`),
  and a valid member threads through the canonical re-pack, so `memstead
  install` and the registry keep it. An archive mount derives `entity --provenance`
  (`check_state`, `last_check`, `conformance_state`, the new
  `foreign_checks` list), the MCP entity read with `include_provenance` and
  `health --include checks` from the member with the workspace derivation
  (sealed hash against the sealed entity, conformance also against the pin):
  a record sealed over a later edit reads `check_stale`; an archive without
  the member reads `never_checked` with `sealed.checks_carried: false` and a
  stated `checks_reason` (health: a per-mem `sealed` block); a workspace
  ledger beside an archive mount is never consulted for it, and a writable
  mem never reads a sealed member. The published archive format stays 4 and
  the accepted-format list is unchanged. Migration: an archive sealed before
  this release reads as carrying no check records; an engine from before
  this release installs an archive that carries the member and ignores it
  (its validator tolerates unknown meta members, and its canonical re-pack
  drops them).

- **An anchor carries the span it quotes and resolves on its presence.**
  The anchor element (`memstead_create` / `memstead_update` `anchors[]`,
  the CLI `--anchor <JSON>`) takes `span`, the verbatim words the entity
  quotes, beside `content` on the `url`, `span` and `file` grains of a
  hash-bearing class. With `content` the write refuses `INVALID_ANCHOR`,
  naming the span, unless the span occurs in the content; the row then
  records the span, a hash over its canonical form (`span_hash`) and the
  document's prepared hash (`hash_source: author`). Without `content` the
  row is accepted with the span unverified. A span beside `hash`, on the
  `entity` or `tree` grains, or empty refuses. The comparison runs in the
  canonical span form (NFC, whitespace runs to one space, soft hyphens and
  line-end hyphens removed, typographic quotes, dashes and ligatures to
  ASCII) and is exact beyond it: digits, decimal marks, units, case and
  word order compare exactly, with no similarity threshold anywhere.
  `verify-anchors --observations` with a `content` row resolves a span row
  while the span is present, whatever else on the page changed (the new
  document hash becomes the row's `last_observed`), and reads the new
  anchor state **`span_absent`** once the words are gone, never `drifted`;
  an `absent` observation stays `recheck`, and a `hash` observation
  carries no text and leaves the row as it was. Path rows are checked live
  against the file. The verify report, `memstead anchors`, the health
  `anchors` and `open_questions` axes (`anchors_span_absent`), the
  per-entity read and the fidelity report show the state; findings record
  it as `drifted`-class. The span is part of a row's identity beside
  artifact, grain and class: several spans on one document are several
  rows, `anchors_unset` may name a `span` to remove one, and a payload
  naming one identity twice refuses. **Anchors sidecar version 3:** a
  sidecar carries version 3 only once a row holds a span or a `pinned`
  hash source; version 1 and 2 sidecars load and re-save with every row
  unchanged; an engine that reads only versions 1 and 2 refuses a
  version-3 sidecar typed rather than loading the rows with their span
  dropped: every read surface reports `ANCHORS_SIDECAR_UNREADABLE`
  (`unsupported anchors sidecar version 3`, the mem named, no row
  counted), and an anchor write, a delete or a rename in that mem refuses
  on the same parse error, so nothing is silently rewritten. Upgrade, or
  remove the sidecar to re-record anchors. **Derived and anchored entity-grain rows
  are pinned at write:** written without a hash while the target is
  loaded, the row takes the target's prepared hash as the engine computes
  it then (`hash_source: pinned`), so the next verify reads it against the
  target as it was when the claim was made, never backfilled from a later
  state; an unresolvable target leaves the row hash-less. The
  fidelity-contract page now describes `derived` as hash-bearing, which
  the code always was.

- **The sizing harness measures the warm path.** `xtask sizing-curve`
  spawns one `memstead-mcp` server per size point after the cold leg and
  times `memstead_search`, `memstead_entity` with relations and
  `memstead_overview` per call, request to reply, in microseconds
  (`--warm-iterations`, default 20; `--memstead-mcp` for a pre-built
  server). Results format `sizing-curve/v2` (v1 carried the cold leg
  alone). `docs/sizing-curve.md` carries the measured warm curve: after
  boot a session pays under two milliseconds per search or entity read
  at the advertised ceiling, and the overview is the warm read that
  scales like a load (2.5 µs per entity).

- **Two gated-transition forms the constraint vocabulary lacked.**
  `transition_requires_checks` takes an optional `min_related` (default
  0, the sealed semantics): with `min_related: 1` an entity with no
  related checkable entity can no longer land the gated value vacuously.
  New form `transition_requires_self_check` gates a transition on the
  entity's OWN fresh, independent check record of a declared
  `check_kind` (an engine kind or a foreign `x-<name>` kind the engine
  records verbatim). Both are generic; the workspace-local planning
  generation 0.7.0 is their first user (a plan with no criterion cannot
  complete; a bundle completes only on a recorded `x-projection` check by
  someone other than its author). The check-kind wire grammar now has one
  definition, `memstead_schema::check_kind_wire_is_well_formed`, shared by
  the loader and the check surface. The gates brief names the floor.

### Added

- **`memstead mem set-process-mem <mem> <process-mem>` declares the
  paired process mem; `--clear` returns to the convention.**
  `MemConfig.process_mem` has existed as the declaration that wins
  over the binding-name derivation on the brief and the open-questions
  health axis, but no surface wrote it. The setter sits beside
  `set-title` / `set-description` / `set-internal` on the same
  config-commit path (`--note`, and the session's `--role` /
  `--identity`, ride the commit), and refuses `PROCESS_MEM_NOT_ELIGIBLE`
  (`details.reason`: `not_mounted`, `not_ingest_schema` with the pin the
  mem carries, `self_pairing`) unless the named mem is mounted and
  pinned to an `ingest@*` schema. The same field joins the existing
  `memstead_mem_configure` MCP tool as the optional `process_mem`
  (empty string clears), no new tool; the tool's response carries the
  post-call `process_mem`. Pinned by a CLI test: after the declaration
  `projection brief` renders the `### Paired process mem` block naming
  the declared mem, and `--clear` removes it again.

### Fixed

- **A hierarchical mem's export carries links install accepts, and a
  refused self-contained export leaves no archive behind.** A mem named
  `planning/plan-x` publishes under its leaf `plan-x` (the archive name
  grammar admits no `/`), but its entities kept the links that qualified
  themselves with the workspace path: `[[planning/plan-x--slug]]`, which
  the write path accepts as a self-reference, reads under the leaf as
  the ambiguous dash-slash form, and `[[planning/plan-x:slug]]` as a
  foreign mem — so `install` refused what `export` had written, and
  `--self-contained`, whose strict pass caught it first, left the
  pre-pass archive on disk under a failing command. Every export path
  (folder, in-memory, git-branch) now derives the archive name by one
  rule, `ops::export::archive_identity`, and retargets the mem's own
  qualified links to it (`retarget_mem_links`, both forms, code spans
  untouched; a no-op for a flat mem), and the CLI removes the archive
  when the self-contained pass refuses, naming that nothing was
  written. Found on the first export of a hierarchical mem.

- **A rename keeps the entity's check history, and the independence
  reading follows the rename.** `memstead rename` moved the file, the
  anchors and every incoming link but left the check ledger keyed by
  the old id: the renamed entity read `never_checked` and its records
  sat unreachable. The ledger now carries every line of the old id to
  the new id, marked `renamed_from`, before the rename commits (a
  refusing ledger stops the rename, as a refusing append stops a
  check). The carried line keeps the hash it was checked against, so
  the renamed entity reads `check_stale` — the rename rewrote the file
  (title, self-links) and the verdict is not re-asserted on content
  the checker never saw; the state and the record are visible where
  they were lost. On git-branch mems the independence comparator split
  a rename note on an ASCII `->` the engine never writes (its subject
  reads `old → new`), so a renamed entity had no story: its oldest
  touch vanished and every check on it read `unconfirmable`, or the
  renamer read as its author. The note now joins the old id's story to
  the new one, oldest rename first across a chain.

- **A git-branch mem name that git's ref namespace cannot hold refuses
  before anything is written, a failed seed leaves no config behind,
  and a config left behind is removable.** Git keeps refs as files in
  directories, so `refs/heads/library/sample/notes` cannot exist
  beside the mem branch `library/sample`, in either order of
  creation. `mem init` used to find that out inside its seed commit
  (`git-tree writer: ref ... vanished during CAS recovery`), after the
  mem's config had already landed on `__MEMSTEAD`, leaving a config
  with no mount and no branch that nothing could remove. Three changes,
  each general: (1) `create_mem` probes the mem-repo's local branches
  first and refuses `MEM_NAME_REF_CONFLICT` for a name that an existing
  mem branch sits above or below, naming the branches in
  `details.conflicting_branches` and, for the child case, a sibling
  spelling in `details.suggestion` (`library/sample-notes`); (2) a
  seed commit that fails after the config write rolls the config back
  through a config-only prune that never touches a branch; (3)
  `mem delete <name> --operator-mode` recognises the config-only
  leftover for an unregistered name with no branch, prunes it, and
  reports the blob as `pruned_orphan_config` (`deleted_from_router:
  false`, `files_deleted: true`); agent mode keeps refusing
  `UNKNOWN_MEM`. Pinned by three CLI tests over a real mem-repo.

- **The convention-derived process mem name of a nested destination
  is a sibling, not a child.** Decision, recorded here: for a binding
  `<mem>/<stem>` whose destination is a nested mem (`library/sample`),
  the derived process mem is `<mem>-<stem>` (`library/sample-notes`),
  the last separator hyphenated, because the former derivation
  `library/sample/notes` names a branch git cannot hold beside the
  destination's own. The convention for a single-component destination
  is unchanged (`engine/graph` pairs with `engine/graph`); note that on
  a mem-repo workspace that name is equally a child path of the
  destination's branch, so a git-branch destination pairs either
  through a folder-backed process mem or through the new
  `set-process-mem` declaration. One derivation function
  (`memstead_base::binding_run::derived_process_mem_name`) now feeds
  both consumers; the open-questions health axis had been deriving
  from the binding's stem alone (`proc` for `hold/proc`) while the
  brief derived from the full id, so the two surfaces could pair a
  destination with different mems. They pair identically now.

- **A nested mem name is a legal binding destination.** `memstead
  projection init --mem library/sample` refused
  `PROJECTION_INVALID_NAME` although nested mem names (`team/sub-mem`)
  are first-class everywhere else in the engine: the workspace create
  rules, git-branch mounts, `mem list`. The binding store now keys a mem
  by its path, so the record lands at
  `.memstead/projections/library/sample/notes.json`, the loader
  walks nested tiers, and the per-binding state (`state/findings`,
  `state/advance`) nests the same way. The canonical binding id
  `<mem>/<stem>` splits at its LAST separator, through one shared parser
  (`memstead_base::pipeline_store::parse_binding_id`) that every surface
  uses: the CLI's `enable` / `edit` / `brief` / `advance` / `exclude` /
  `report`, the run resolver, the cursor, the findings and advance
  stores. The traversal guard is unchanged in substance: every component
  of the mem path and the stem still refuses `.`, `..`, backslashes,
  `:` and NUL, so `library/../x` is refused as before. A mem's store
  removal and relocation now move the mem's own record files rather
  than its whole directory, so a nested mem's tier under a parent path
  is never swept away with the parent.

- **Search finds a word whatever Unicode spelling it arrives in.** The
  search tokenizer now normalises text to NFC before splitting it into
  words. Until now a decomposed umlaut (`a` + U+0308, the spelling macOS
  keyboards, Finder-copied names and some IMEs produce) hit the word
  splitter as a non-letter, so a query for `Änderung` typed that way
  became `a` + `nderung` and silently missed every title stored in the
  composed form, and the reverse; every other id surface (slugs,
  wiki-links, entity reads) already folded the two spellings together.
  Indexing and query parsing share the analyzer, so both sides now see
  one canonical form; the snippet renderer drops combining marks when it
  folds, so matched-term offsets hold for either spelling too. Pinned by
  a tokenizer test, a query test in both directions (term and phrase), a
  seeded invariance corpus (`search_is_invariant_under_canonical_normalization`,
  sixteen scripts and spellings) and a new coverage-guided fuzz target
  (`fuzz/fuzz_targets/search_normalization.rs`) asserting that as-typed,
  NFC and NFD queries return the same hits. Compatibility forms
  (NFKC/NFKD: ligatures, the ohm sign) are deliberately not folded.

- **A mem's binding records and their state follow the mem through its
  lifecycle.** A `mem rename` moves every per-mem store directory
  (`projections/<mem>`, `state/findings/<mem>`, `state/advance/<mem>`)
  with the mem and rewrites every id inside that names it (the
  binding's `destination_mem`, every `<mem>/…` binding or artifact id,
  every `<mem>--…` entity id, keys and values alike), then re-records
  the binding records under the new leaf on the schema-and-config ref;
  a destructive `mem delete` removes the directories and prunes every
  row the mem owns on that ref; a `mem create` seeds the ref's rows from
  the records already on disk for its name. Until now a rename left the
  advance state under the old name and the ref's rows under the old
  leaf, and a delete left the records and their rows behind, a binding
  pointing at a mem that no longer existed. An unregister keeps
  everything, as it keeps the branch. `pipeline_store::PER_MEM_STORE_DIRS`
  is the one list a new per-mem state kind joins.

- **A mem deletion carries its provenance note.** `memstead mem delete
  --note` and `memstead_mem_delete`'s `note` reached the engine and were
  lost there: the `__MEMSTEAD` prune commit, the one commit a deletion
  produces on a mem-repo workspace, was written with a context that
  carried no note, no role and no identity. `MemBackend::delete_artifacts`
  now takes the deletion's commit context and the git-branch backend
  formats it into the prune commit like every other mutation's commit;
  `MemDeleteParams` carries `actor` and `client` as the create params
  do. The MCP lifecycle tools (`memstead_mem_create`, `memstead_mem_delete`)
  now set the session's declared role and identity on the engine before
  they mutate, as every entity tool does, and the create's seed commit
  records the session role it used to drop; so both commits carry the
  `Role:` and `Identity:` trailers. A folder-mem deletion still produces
  no commit, and both surfaces' descriptions say where the note lands (the
  retired outer-repo Stop hook is no longer named). Library consumers
  constructing `MemDeleteParams` or implementing the trait adjust; the
  wire is unchanged.

- **The plugin's capability gate trusts a dev build's base version.**
  `binary-version.mjs` read the `+g<sha>` build metadata as doubt and
  answered "cannot confirm" for every development build at or above a
  capability's threshold, which is every build from the tree between two
  releases; two inventory sessions overrode it by hand. The crate version
  moves only in the release commit, so a build's base version is the floor
  of the features it carries: a record at or above the threshold is now
  `capable: true`, release build or not, with the reason naming the build.
  The fail-closed states are unchanged: no record, an unparseable banner,
  or a base version below the threshold still degrade with their reasons.

- **`health --include open_questions` lists a process mem's `open_entries`
  and `already_searched` in a stable order.** Both lists were pushed in the
  store's hash order, so two runs over the same workspace could differ in
  nothing but that order, and a byte-parity gate over the axis (the
  CLI-versus-MCP pin, a fixture diff between two builds) could lie or
  flake. They are ordered by entity id before the cap takes the head
  (found by the plan-01 grader of the projection-crate bundle, 2026-09-10).

### Changed

- **The write gate's two preserved divergences are decided.** Internal,
  wire unchanged. The anchors sidecar is staged under one predicate on
  both update paths: the prepared item's own `anchors_changed` verdict,
  which is what the wire reports (a row that restates what is stored
  writes nothing, in a batch as on the single path; the batch's broader
  "whenever rows are present" predicate could only stage a write that
  changed nothing). The batch refusal (report-all, capped at
  `BATCH_ERROR_REPORT_CAP` with `errors_suppressed` and `not_applied`),
  the rehearsal and applied receipts and the empty-batch result are built
  once in the mutation module and called from batch create, batch update
  and batch relate, each verb passing its own action words; the three
  copies are gone. The golden of the fixture mutation sequence over the
  MCP binary is byte-identical before and after.

- **Every mutating MCP tool takes the per-call `role` and `identity`.**
  `memstead_mem_create`, `memstead_mem_configure`, `memstead_mem_delete`,
  `memstead_mem_set_schema` and `memstead_mem_set_version` accept the two
  optional parameters the entity mutation tools accept, with the same
  descriptions (one constant each), the same validation (`INVALID_ROLE`
  naming the vocabulary, `INVALID_IDENTITY` past 128 characters, both
  before any mutation) and the same fallback to the session's `--role`
  and `--identity`; the commit each tool produces carries the per-call
  values in its `Role:` and `Identity:` trailers. Until now the five
  recorded the session's defaults only, so a lifecycle act under a
  checker's identity could not be attributed. Every existing call shape
  keeps working; the CLI's global flags already cover every verb.

- **Every commit the engine writes carries the mutation's context.**
  A `CommitContext` is built in one place, `CommitContext::new`, and the
  engine reaches it through `Engine::commit_context` (a mutation's tool,
  actor, client and note with the session's role and identity) or
  `Engine::session_commit_context` (the transport's actor and client, set
  at boot by the CLI and at `initialize` by the MCP server). The config
  writes on the schema-and-config ref (a create's config blob, version,
  title, description, subject, sync-state and the engine's version
  stamp), the binding-store edits, the force-overwrite prune and the mem
  rename used to fabricate a context with no role, no identity and no
  client; they now carry the same trailers as every entity mutation, and
  their `Tool:` trailer names the operation (`set_mem_version`,
  `set_mem_sync_state`, `memstead_mem_create`, ...) instead of the
  backend's generic `memstead_mem_config_write`. The anchor writers and
  the mem sweep record the transport's actor, so a CLI-driven
  `projection verify --advance` or `mem rename` reads `Actor: cli` where
  it read `agent`. `MemBackend::write_mem_config`, `write_mem_config_cas`
  and `record_pipeline_edit` take the context; `write_mem_config_with_note`
  is gone; the git-branch hook table's prune and rename dispatchers take
  it too. The CLI's `projection init`, `projection enable` and
  `projection edit` write the binding record through the engine and
  take `--note`: each lands one `memstead_pipeline_edit` commit in the
  destination mem with the session's trailers, where they wrote the file
  with no commit at all (the same edit through MCP always committed). The
  CLI's `mem init` and `mem delete` now carry `Client:` like every other
  CLI commit. `Engine::add_projection_json` and `update_projection_json`
  return the written record; `Engine::write_projection_record` is the
  writer for a record a surface has already shaped and checked. Library
  consumers implementing the trait or calling those writers adjust; the
  wire is unchanged.

- **One write trait, one backend error.** The `MemWriter` trait and
  `MemWriterError` are folded into `MemBackend` and `BackendError` (which
  now carries `Path` and `HashMismatch` directly); the two implementors
  are `FilesystemBackend` and `GitTreeBackend`. The engine maps a
  backend's commit-tip CAS conflict onto its `HashMismatch` envelope, so
  the wire carries one `HASH_MISMATCH` code whichever level detected the
  conflict. Library consumers rename; the wire is unchanged.

- **Reload notices ride an operation scope, not the engine.**
  `Engine::take_mem_changed_notices` is gone. A caller opens a
  `memstead_base::OperationScope` over its engine handle (the MCP lock
  macro does so for every tool call); `reload_if_stale` records its
  `mem_changed` notices into that scope, `finish` hands them out as a
  value together with the handle, opening a scope discards what an
  unscoped caller left, and a dropped scope discards its own. No
  operation can carry another operation's notice into its response, and
  nothing on the engine hands accumulated notices out on demand.

- **The per-mem topology projection is a store-level function.**
  `memstead_base::graph::topology::project_mem_topology(store, louvain,
  mem, chain)` is the one derivation of `{nodes, edges, communities}`;
  `Engine::mem_topology` is that function over the live store after the
  mount check. A consumer that holds a store without an engine (a
  validated archive about to be published) calls it instead of
  re-deriving the projection privately. Byte-identical output.

- **Health is composed through the maintenance loop's one assembly.**
  `memstead_base::ingest::health::compose_health` is the function every
  surface (CLI, MCP, embedders) calls; the kernel composer
  `ops::health_compose::compose_health` now takes the loop's warnings (the
  unanchored-mention findings the bindings' verify passes recorded) as a
  data parameter it never interprets, and `Engine::health()` no longer
  reads the findings store itself. The CLI's JSON and the MCP
  `structured_content` are byte-identical to before; an embedder that read
  `Engine::health()` for the unanchored-mention axis must compose through
  the assembly instead.
- **The maintenance loop is its own crate, `memstead-projection`.** What
  `memstead_base::ingest` held (briefs, change detection, cursors, findings
  and verify reports, the advance gate, prune proposals, refinement,
  selection, status, the health assembly) now lives in
  `memstead-projection`, a workspace crate above the kernel and below the
  binaries; `memstead-base` carries no `ingest` module and no reference to
  the loop, and the wasm build proves the kernel unchanged. The declaration
  layer the write gate consults stays kernel and reaches the loop by name:
  source-scope enumeration (`source_scope`), the deny-path oracle
  (`check_path`), binding-run resolution (`binding_run`, formerly
  `ingest::resolve`) and the binding-intent check (`binding_intent`,
  formerly `ingest::intent`). Consumers that named `memstead_base::ingest::…`
  name `memstead_projection::…` now; the kernel's artifact-path helpers
  (`engine::query::{anchor_base_path, join_pointer, artifact_candidates,
  resolve_across_sources}`) and `Engine::validate_anchor_inputs` are public
  because the loop calls them across the crate boundary. A `test-support`
  feature on `memstead-base` exposes the anchor-figure test accessor to a
  downstream suite; it is never on in a product.

## [0.20.0] - 2026-09-10

### Fixed

- **A mem-repo boot is linear in the mem size, not quadratic.** Loading a
  git-branch mem read every entity through the per-path read, and that read
  opened the repository, peeled the ref and inflated the root tree afresh
  each time, so a 7,500-entity mem inflated a 7,500-entry tree 7,500 times:
  a profile of the cold boot (2026-09-10, 6.2 s on the sizing corpus) put
  96 % of it there, and the sizing curve's super-linear per-entity cost was
  this and nothing else. The backend trait now carries `read_all_entities`,
  one pass over the whole mem; the git-branch backend answers it with a
  single tree walk under `read_entity`'s exact source selection (snapshotted
  parent while writes are staged, live tip between transactions, the
  pending buffer composed over the rows), and the boot and reload paths
  read through it. Folder and archive backends keep the per-path default.

- **`projection advance` no longer drops an authored exclusion under a bare
  `worked`.** A disposition without a rationale over an artifact the
  exclusion ledger holds refuses before any write
  (`PROJECTION_ADVANCE_EXCLUSION_HELD`), naming the artifact and the recorded
  rationale; lifting the exclusion takes the reasoned form
  (`{"disposition": "worked", "rationale": "…"}`). An excluded artifact the
  agent names no verdict for is disposed by its ledger row, so a pass never
  stalls on it. Measured 2026-09-10 on the engine binding: a blanket `worked`
  silently removed two rows, and both artifacts came back as `uncovered` on
  the next exhaustive verify with their reasoning gone.

### Changed

- **Prune proposes and never merges: the `never-clobber` / `conflict-flag`
  guarantee vocabulary is gone.** A binding's `prune` block is now an empty
  object that enables deletion proposals; the `guarantee` key, the
  `PruneGuarantee` type, `prune_guarantee_for_medium`, the
  `PRUNE_GUARANTEE_UNSUPPORTED` refusal, the `clean-delete` disposition and
  the proposal's `base_retrievable` flag are removed, and the fidelity
  report no longer lists a `base-version-unretrievable` degradation. A
  source artifact and the agent-authored entity about it share no common
  ancestor a three-way merge could compare, and the sync loop edits
  anchored entities as its ordinary work, so "has the model side changed
  since the build" had no mechanical answer; the operator fixed
  conflict-flag as the only posture on 2026-08-19 and the vocabulary that
  promised more is now retired. Every proposal presents both sides and
  states the rule the agent decides by: delete when the subject is gone
  from the source and no knowledge mem cites it, keep it as a frozen record
  when one does. A record written with the old `guarantee` key still loads;
  the key is ignored. The binding reference's capability matrix drops its
  "Prune guarantee" column.
- **A `.mem` archive carries a provenance record for every entity.**
  `.memstead/provenance.json` was written only when at least one entity
  carried a rationale note, so an installer could not tell "never noted"
  from "member missing", and the public claim that each entity's rationale
  ships in the archive held only under `require_notes`. The exporter now
  writes the member on every export with a record per carried entity: the
  latest rationale where a noted mutation exists, an explicit no-rationale
  record otherwise. Archives sealed by earlier engines still install; a
  missing member or entity reads as provenance absent, as before.

### Fixed

- **`projection advance` refuses a `worked` artifact whose anchor rows still
  drift.** A pass could repair some of the entities anchored to a changed
  artifact, dispose it as worked (explicitly or through the auto-derivation
  from a fresh anchored write) and advance the baseline while the other
  rows on the destination mem kept the pre-change hash; the graph-health
  lane then reported drift for a change the sync had recorded as absorbed
  (measured 2026-09-09 on the flagship binding: two of sixteen README rows
  re-pinned, fourteen left). The advance gate now resolves the destination
  mem's anchors once per call and refuses, atomically before any write,
  with `PROJECTION_ADVANCE_ANCHORS_DRIFTED` naming each artifact and the
  entities whose rows drift; re-pinning those rows (or rewriting the claim)
  admits the disposition.

## [0.19.0] - 2026-09-09

### Added

- **The blind battery is a committed script.** `ci/blind_battery.py`
  carries the eleven fixed questions of the 2026-09-04 mem-versus-source
  battery and its protocol: `prepare` installs the mem under test into a
  scratch workspace and writes the reader prompts with a seeded A/B order,
  `run` drives the readers and the graders through `claude -p` (a session
  that spawns its own agents drops the answer and verdict files in
  instead), `pair` strips citations and side-revealing phrases, and `tally`
  maps each verdict back to mem or source and writes wins, margins, score
  totals and the graders' error lists per side. `--self-test` exercises the
  stripping, the order and the tally on fixtures and runs in
  `run-tests.sh`. Runs and their records live under `docs/proof/blind-battery/`.

- **The sync brief presents every entity that names a changed artifact.**
  Under the changed slice, the brief lists for each changed artifact the
  entities that anchor it and, headed as steered by mention, the entities
  whose prose names the artifact's path (workspace- or source-relative) or,
  in an inline code span, a symbol the change defines or removes (a
  function, type, constant or variant name read lexically from the file
  against its baseline). The mention lines are the brief's heavy content:
  `projection brief --sync` takes `--budget` and `--include mentions`, and
  when the lines do not fit they degrade to a count plus the include hint,
  never to silence. An artifact with mention-steered entities is no longer
  auto-disposed by its anchors at `projection advance`; its disposition is
  the agent's, so a pass cannot close with a mentioned entity unjudged. The
  index is built from entity bodies at brief time; nothing is stored in
  the mem.

- **Claims about artifacts an entity does not anchor are a finding.** The
  verify pass walks every destination entity's prose (fenced code masked)
  against the binding's enumerated scope and records one
  `unanchored-mention` finding per entity and artifact, naming the section,
  for every in-scope file the entity names by path and carries no anchor on.
  Path matching follows the binding's source join, so a source-relative and
  a workspace-relative spelling of one file are one artifact; an artifact
  excluded with a rationale raises nothing. A finding, never a refusal. The
  fidelity report's coverage block carries the count beside `uncovered` with
  the remedy (`memstead_update` with `anchors`, or `memstead projection
  exclude` with a rationale) and lists each under `unanchored_mentions`, the
  sync brief presents the open ones in their own group, `memstead status`
  counts them, and `memstead health` reports each as an `UNANCHORED_MENTION`
  warning. Motivation: on the engine mem, three entities' claims about the
  folder backend stood falsified for weeks while every anchor they held
  resolved.

- **A `quoted-phrase` preparation: the anchor that says "this text still
  carries these words".** Under a source declaring `preparation:
  quoted-phrase`, the artifact `<path>#<phrase>`, `<url>#<phrase>` or
  `<entity-id>#<phrase>` addresses the occurrence of a literal phrase and
  its prepared form is the phrase itself: the anchor resolves while the
  file, the observed page or the entity's canonical markdown still carries
  the words, whatever else changed around them, and reads `orphaned` once
  they are gone. A url row's supplied observation (`verify-anchors
  --observations`, `content`) is re-prepared under its source's
  preparation, so the phrase is adjudicated and not the whole page; a
  write-time `content` that lacks the phrase refuses as before
  (`INVALID_ANCHOR`, unit absent). The claims register of a project is the
  first consumer: each public claim anchors the surface that asserts it.
- **The entity side of coverage, and entity exclusions.** The fidelity
  report's coverage block names every destination entity no anchor stands
  behind (`unanchored_entities`: nothing in any source backs them, so no
  verify can speak to them; a reading, never a verdict), and `memstead
  projection exclude <binding> --entity-exclusions '{"<id>": "<why>"}'`
  declares the ones that carry no anchor on purpose (a withdrawn claim kept
  as record, an "about this graph" entity): they leave that list and are
  named as excluded with their reason (`excluded_entity_rationales`). An
  id that is not a non-stub entity of the destination mem refuses the whole
  call (`PROJECTION_EXCLUDE_NOT_DESTINATION_ENTITY`); `--exclusions` and
  `--entity-exclusions` may be given together, at least one is required.
- **`memstead anchors --mem <name>` is one mem's anchor roster** with live
  states, and `--grain <span|file|tree|url|entity>` narrows any mode: an
  observer reads `--grain url --json` to learn which pages to fetch for
  `verify-anchors --observations`.

- **A due axis can count from an engine-stamped timestamp and wait for a
  roster.** `due.date_field` may name `created_date` or `last_modified`
  (no declaration needed), `due.offset_days` moves the due date past the
  field's date (an archive window, a review interval), and
  `due.unless_open_via` holds an entity back while any related entity is
  still open (`relationships`, `direction`, the neighbour's `status_field`
  and `open_values`). `memstead health --include due` serves the due brief
  as data (the rows `memstead due` renders, over the default 90-day
  window), with a `## Due` section in the markdown.
- **The anchor resolution figure is a type that carries its population.**
  `AnchorResolutionFigure` in `memstead-base` cannot be constructed,
  deserialized or therefore printed without the population statement it
  was computed over; it prints as one sentence (`388 over 424 counted
  row(s): …`, or as a ratio) and serializes as the three fields every
  surface already emitted (`resolves`, `population`, `fully_adjudicated`).
  The standalone anchor verification and the fidelity report carry the
  figure instead of a bare count, the health anchors axis, `verify-anchors`
  and the health markdown (CLI and MCP text channel) print through it, and
  the fidelity report's resolution line now leads with the ratio and its
  population. A gone artifact's row now spells its state `orphaned`, the
  enum's wire name, in `verify-anchors --json` rows and the flagged-anchors
  markdown, where the CLI spelled `unresolvable`; the per-mem summary count
  keeps the key `unresolvable`. The anchor-state vocabulary is the engine's
  enum alone:
  `AnchorState::ALL`, a doc line per state and a serde round-trip test,
  and `verify-anchors --help` lists the states from it.
- **`memstead status --remote` reports remote staleness.** One read-only
  `git ls-remote` per mem-repo (no fetch, no ref moved) compares every
  mounted git-branch mem and the `__MEMSTEAD` schemas ref against the
  named remote (default `origin`) and classifies each ref `in_sync`,
  `local_ahead`, `behind`, `forked`, `unfetched` (the remote head is not in
  the local object store, so behind or forked, which a fetch tells),
  `missing_local`, `unmounted_remote` (a remote branch nothing mounts,
  whether or not a local ref of that name exists, a notice) or
  `not_on_remote` (a mounted branch never pushed, a notice). Exit 6
  (`REMOTE_STALE`, after the report) when any ref is behind, forked,
  unfetched or missing locally; exit 0
  otherwise, and exit 0 with a named notice when no git-branch mem is
  mounted, no remote is configured, or the remote cannot be reached. The
  comparison rides the `--json` payload as `remote`. The git-branch hooks
  gain an `is_ancestor` read (`git merge-base --is-ancestor`).
- **One frontmatter parser.** The core split in `memstead-base` is now the
  public surface every reader uses: `frontmatter_parts`,
  `body_after_frontmatter`, `split_frontmatter_core` and the `Frontmatter`
  verdict are exported at the crate root, and the llms.txt export, the MCP
  server's `_mem_schema` stamp (which now honours a CRLF fence and a
  byte-order mark) and its wire tests, and the git-branch diff's
  parse-failure classifier read through it instead of their own delimiter
  arithmetic. The core's tests carry the two defect shapes found in
  hand-rolled copies: a carriage-return document, and a fence that is not
  on the first line (no frontmatter). Non-entity documents (a skill's
  SKILL.md) have one helper, `scripts/frontmatter.mjs`, with a command line
  for shell callers and its own tests; the prose checker and the docs-site
  prebuild read through it.
- **`memstead health --strict` is the graph's referee, with acknowledged
  findings.** Strict now evaluates one fixed set whatever `--include`
  says (`integrity`, `anchors`, `stale`, `missing_required_outgoing`,
  `constraints`, `signals`; the report names it under
  `strict.evaluated`) and exits 1 on any unacknowledged entity finding,
  any configuration defect, and any stale acknowledgement. An
  acknowledgement is a check record on the finding's entity whose
  `finding.code` names the health condition, with verdict `failed` and a
  method naming the owner and the plan that closes it; the finding is
  then reported as acknowledged and does not fail the run, and a later
  `ok` on the same condition withdraws it. An acknowledgement that still
  stands while its finding no longer occurs is `STALE_ACKNOWLEDGEMENT`,
  a new condition naming the check record, so the acknowledged set
  shrinks with the repairs. The report carries the whole axis under
  `strict` (findings with their acknowledgements, configuration defects,
  stale acknowledgements, violations by code) and the markdown a
  `## Strict` section. Finding codes spelled `UPPER_SNAKE` are the
  engine's namespace and must name a health condition, refused
  `INVALID_CHECK_FINDING` otherwise; any other spelling stays the
  checker's own vocabulary. The `HEALTH_STRICT_VIOLATIONS` envelope now
  names the violating codes with their counts instead of section labels.
- **A binding's intent is validated against the destination vocabulary.**
  An agent reads an all-caps token in a binding's intent (`DEPENDS_ON`,
  `USES`) as a relationship it may write, so the engine now reads the
  intent against the schema the destination mem pins: every such token of
  three or more characters that is not a relationship of that schema is a
  typed finding, `BINDING_INTENT_UNKNOWN_RELATIONSHIP`, naming the token
  and the vocabulary. A stored binding that carries one keeps loading and
  the finding rides the build, verify and sync briefs and the verify
  report (`report.intent_findings`); `projection init --intent` and a
  `projection edit` patch that sets an intent refuse to write one, with the
  same code. File names (`CLAUDE.md`) and protocol or format acronyms
  (`HTTP`, `JSON`) read as prose. The rule replaces a workspace script that
  once caught the dogfood binding naming `PROVIDED_BY`.

### Fixed

- **A section that stood inside an HTML block is read the way it is
  written.** A `## ` heading inside an HTML block of a kind no blank line
  ends (`<!X`, `<!--`, `<?`) is still a section, but its content had been
  read under that block's context while the generator writes every section
  from a neutral start. Two fuzz inputs found the gap: a `<!--` that was
  inert inside a `<!X` block (opened by the preceding section in one input,
  by the preamble before any heading in the other) became a live comment on
  the re-parse, the tilde fence after it went dead, a `## ` line the fence
  had masked surfaced as a heading, and the second generation carried an
  extra `-->`. The splitter now re-reads every such section from a neutral
  start and splits it where the next parse would have, so the first parse
  already lands on the fixpoint; sections whose heading the referee read as
  a heading are untouched, and canonical bytes of every document that was
  stable before are unchanged (fuzz findings, CI runs 2026-09-08 and
  2026-09-09, corpus members `crash-c9e7bbf7…` and `crash-ce631bf5…`).
- **`memstead search --json` and `memstead list --json` hits carry `origin`.**
  The MCP `memstead_search` envelope stamped the data-origin label
  (`first-party` / `third-party`) on every hit after building the envelope;
  the CLI's `--json` printed the same envelope without it, so a consumer
  branching on the documented key read a missing field. The shared envelope
  builder now takes the origin resolver and stamps the key once, so the two
  surfaces carry one hit shape by construction.
- **The binding-intent check reads relationship-shaped tokens only.** Every
  all-caps word of three or more letters in a binding's intent was read as
  a relationship claim, so ordinary prose (`README`, `MCP`, `JSON`, `API`,
  `CLAUDE`) raised `BINDING_INTENT_UNKNOWN_RELATIONSHIP` on five of six
  bindings in this project's own workspace, and two exemption lists patched
  the symptom. A token is now a claim only when it carries an underscore or
  is a relationship name some schema the engine knows declares; the
  exemption lists are gone. `PROVIDED_BY` against a schema that lacks it is
  still reported.
- **A server booted over a workspace without a mount roster mounts the first
  mem another process creates.** The roster reconciliation stored the first
  observation of a `mounts.json` that did not exist at boot as its baseline
  and mounted nothing, so a `memstead-mcp` started before `memstead mem init`
  answered `UNKNOWN_MEM` until a restart. The first observation is now
  applied like any other change.
- **The mem cache directory never panics on a machine without a data
  directory.** `dirs::data_dir()` returning `None` (no `HOME`, no
  `XDG_DATA_HOME`) hit an `expect` on the MCP boot path; the cache now falls
  back to `memstead/mems` under the temporary directory, and
  `MEMSTEAD_MEM_CACHE` still overrides both.

- **Entity exclusions survive a completed sync pass.** The advance store
  is dropped when a pass completes with nothing durable in it; the two
  guards that decide this tested the artifact exclusion ledger alone, so a
  store whose only content was entity exclusions (`projection exclude
  --entity-exclusions`) vanished on the next completion and the fidelity
  report named those entities as owed again. Both guards now ask one
  predicate over both ledgers.

- **The sealed rationale is readable through the engine.** On an installed
  archive, `memstead entity <id> --provenance` and `memstead_entity` with
  `include_provenance: true` serve the rationale the archive seals for the
  entity (`.memstead/provenance.json`: rationale, kind, actor, timestamp,
  history disposition) under the same `mutation_provenance` block a source
  mem's recorded touches use, in a `sealed` sub-block, where they refused
  with "archives record no history". Where the archive seals no rationale
  for the entity, or ships no payload, the block says so (`carried:
  false`). The archive is read, never modified, and its format is
  unchanged; the history read on an archive keeps refusing, since an
  archive records no touches.
- **The plugin skills and the guides name what exists.** The remodel
  skill's wrong-type branch retypes in place through `memstead_retype`
  (listed in its allowed tools) instead of reporting that no surface can
  retype; the interview skill reads `write_guidance`, the key the health
  projection serves, and the `inject-context` hook reads the interview
  state file from every folder mem's directory and then from the
  workspace root, so the file the skill writes at the root is found in the
  `quickstart --repo` layout too (the mem there is a folder of its own);
  the learn skill ranks on `score` and budgets by `tokens`, the fields
  search serves; the plugin's CLAUDE.md names remodel among the skills
  with neither invocation key and states where state files are written
  and read. The getting-started guide's sample receipt is the receipt
  quickstart prints today (workspace-shape block, verify block), its agent
  list states the `--agent` values beside the display names and says Codex
  receives a printed command rather than a written file; the publish guide
  states the cap as 2 MiB compressed, the unit the registry enforces.
- **The change feed keeps its contract on folder mems.** A folder mem's
  ledger records a rename under the id the entity now carries, and the
  replay served the old id as a bare `added` row no reader could fetch,
  beside an `updated` row for the new one. The replay now pairs a rename
  row with the id that vanished for it (an id the ledger knows, absent
  from the store, never deleted, whose creation instant matches the
  renamed entity's `created_date`; nearest vanished id before the rename
  as the fallback): one `renamed` event with `from_id` and `to_id`, or one
  `added` under the final id when the entity was also created inside the
  window; a rename chain inside one window composes into one event, and
  its intermediate names surface nowhere. An id that vanished with no pair
  and no delete row surfaces as `removed`. `memstead changes` on a
  filesystem-shape workspace serves this same report (`head` included)
  where it printed the raw ledger rows. The `memstead_changes_since`
  description states the folder cursor: `head` is the timestamp of the
  last ledger entry, `since` takes it back, and the same `head` returns
  zero events until the mem moves.
- **Schema prose matches the skeleton it describes.** `project@0.6.0` is
  `project@0.5.0` with its prose corrected and its skeleton byte-for-byte
  the same: the when-to-use pairs the mem with `software@0.5.0` (it named
  `software@0.2.0`), and the cross-mem REFERENCES prose no longer lists a
  `macos` mem. A shipped generation's bytes are sealed by the retention
  ledger, so the correction is a new generation and the dogfood project
  mem re-pins to it. The schema loader gains
  `check_system_message_markers`, run by `schema install`, `schema new`
  and `schema validate`: a package `system_message` that names a bare
  identifier no type, section, metadata field, enum value or relationship
  of the package carries (a retired field, a misspelt key), or a literal
  marker (`Word: <placeholder>`) no section write rule recognises, refuses
  with `SCHEMA_VALIDATION_FAILED` naming the offender. Every built-in
  passes; the test that proves the red case is beside the loader tests.
- **Health tells the truth about mounts, coverage and rehearsals.** A
  mem-branch mount whose branch was missing when a long-running engine
  loaded it (a mount pulled in before its branch, an unborn mem) stayed
  `MOUNT_UNBACKED` and served nothing after the branch arrived, because a
  head appearing where none was cached was adopted silently; the next
  operation now reloads the mem, serves what the branch holds, replaces
  the probe and reports `MEM_RELOADED` with the head the branch appeared
  at (a branch that truly holds nothing keeps warning `empty`). The
  health verdict's coverage line names as examined only the axes the
  pass computed: `missing_required_outgoing`, `constraints`, `signals`
  and `integrity` read as not examined until a pass includes them
  (`--include <axis>`, or `--strict`, which includes each). A relate
  rehearsal (`dry_run: true`) no longer carries `NOTE_MISSING`, as create
  and update never did, and the warning's text no longer claims a commit
  landed. The `include_config` description of `memstead_health` names
  the fields the projection serves (`storage`, `durable`, `vcs.gitdir`,
  `vcs.head`, and `vcs.worktree` only where the mem has a working tree).
- **Six texts now say what the wire serves.** `memstead entity
  --provenance` renders each touch's timestamp as RFC 3339 and an absent
  client or actor as `unrecorded`, where it printed raw epoch seconds and
  "unknown client". `memstead type --help` describes `--mem` as taking
  any mounted mem, a read-only mount included (the flag always did; the
  help said "this writable mem's pin"), and the CLI overview's steer
  reads `memstead type <name> --mem <mem>` whenever the bare form would
  not resolve the type shown: more than one writable mem, or an installed
  archive. The delete operation states one locking design on the CLI
  help, the `memstead_delete` description and the engine mem: the engine
  op takes the entity's current hash on every delete, MCP has the caller
  supply it, the CLI reads it itself right before deleting and so has no
  hash flag (the CLI help had called delete "hashless by design" while
  MCP required the hash). The parity matrix lists all nine `memstead
  projection` verbs (`edit`, `exclude`, `verify` and `check-path` join
  the five it had). The README's search sentence names what a hit's score
  line prints: a BM25 content score with title and per-field boosts.
- **A located span and a url row were silently out of a binding's
  population.** The fidelity report's scope test matched the artifact
  string with its locator attached, so `docs.md#L3-L5`, a dated unit and a
  quoted phrase all read "outside this binding's declared scope", and a
  url row could never be in scope at all; a binding of citation anchors
  adjudicated nothing and reported INCONCLUSIVE. The test now reads the
  path before the locator, and a url row belongs to the binding when it
  names one of the binding's sources (kept under the pre-provenance
  fallback when it names none).

### Changed

- **The open repo opens with the product sentence.** "Install expertise
  into your agent." opens the README's lede, the first line of every
  crate README, the crates.io descriptions of `memstead-cli` and
  `memstead-mcp`, the marketplace manifest and the plugin's manifest and
  README, verbatim from the positioning that is its one source; the
  circulating wordings ("durable, typed memory", "typed, validated model
  of a project", "Work with Memstead knowledge graphs from Claude Code")
  retire from those surfaces. Beside it, the honesty fixes: SECURITY.md
  supports the latest tagged release, which is what `install.sh`,
  Homebrew and crates.io serve, and names `main` as development with no
  support promise; the workspace `homepage` points at memstead.com, the
  product's site, not at the registry host; every crate README's first
  line names the crate's role after the sentence.

- **The names left from the retired two-build split say what holds.**
  `memstead_base::instantiate_lean_backend` is `instantiate_local_backend`,
  `InstantiateError::GitBranchRequiresMemRepoFeature` is
  `GitBranchBackendUnavailable`, and `FullEngineError::Lean` is
  `FullEngineError::Engine`; the doc comments and the two product READMEs
  describe one build with the git-branch backend injected through the
  backend factory. Internal plan labels left the help texts and the MCP
  parameter descriptions, and every `memstead search` and `memstead type`
  flag carries a description.

- **The `projection migrate` verb and the gen-1/v1 binding migration are
  removed.** The engine no longer converts a binding file written in a
  retired format (the version-less gen-2 projection, the `version: 1`
  three-file store); the only bindings that ever existed in those formats
  were this project's own. Such a file still quarantines its binding with
  `PROJECTION_STORE_LEGACY`, never loads and never panics; its message
  names the retired format and `memstead projection init`, through which
  the binding is re-authored.

- **The `file-watcher` Cargo feature of `memstead-base` is removed**, with
  the `notify` dependency and the `watch_mem_repo` / `watch_roster`
  surface behind it. In-process change events (`Engine::subscribe_mem_changes`,
  the opt-in `tokio` broadcast) are unchanged.

- **The search envelope is one stable shape.** `memstead_search` and
  `memstead search --json` now serialise every key the tool description
  names on every response: `warnings` is `[]` when nothing warned, and a
  hit's `score_breakdown`, `matched_terms` and `expansion` are `null`
  where nothing applies (a metadata-only call, a primary hit) instead of
  being omitted. `memstead list --json` carries the same keys. The
  description says which values are `null` when, in the sentence that
  names them; a consumer reads a key and branches on its value, never on
  its presence.
- **The parity generator refuses a registry row the binaries do not
  expose, down to the verb.** `xtask generate-docs` fails, naming the
  row, when `xtask/operations.toml` claims an MCP tool or CLI subcommand
  the live binaries do not have, where the matrix used to print a
  "declared but not exposed" marker into the page: a defective registry
  fails the docs build instead of being published by it. A row may now
  name one verb of a command tree as a path (`cli = "projection edit"`);
  the projection rows do, so a verb the CLI lost fails the build and a
  verb no row names is listed as unaligned.
- **`memstead admin` and `memstead domain` move behind a Cargo feature.**
  The two registry-operator command trees (takedown and deny-list
  moderation; domain-authority signing keys) are compiled only when
  `memstead-cli` is built with `--features registry-ops`. The default
  build, the one cargo-dist ships and `install.sh` installs, has neither
  command: `memstead --help` lists the remaining roster, `memstead admin`
  refuses as an unknown subcommand, and the generated CLI reference and
  parity matrix show no admin or domain entries. `publish`, `unpublish`,
  `login` and `logout` stay, and a `publish --scope <domain>:<handle>` still
  signs with a stored domain key. The gated trees keep their behaviour and
  tests; `run-tests.sh` runs the feature build as its own leg.
- **Two products on crates.io, three dependencies.** `memstead-cli` and
  `memstead-mcp` are the crates a user installs; `memstead-schema`,
  `memstead-base` and `memstead-git-branch` are published only because
  cargo requires every path dependency on the registry at the same
  version. Their READMEs and crate descriptions now say they are
  dependencies of the two products and not supported libraries,
  `release-verify.sh` reads both products on crates.io and names the
  dependency crates as published-as-dependencies, and the publish workflow
  states cargo's rule. The docs index says the registry HTTP API is
  documented by the registry itself (its page and the `openapi.json` copy
  left the site with the committed reference tree).
- **The npm channel is closed.** `@memstead/wasm` is no longer published:
  the site that runs the engine in the browser builds the bundle from the
  tree it is built from, so a published copy of the crate had no consumer
  left. `publish-npm.yml`, `scripts/publish-npm.sh` and
  `crates/memstead-wasm/package.json` are gone, `xtask release` bumps no
  package manifest, `release-verify.sh` checks no npm channel, and the
  parity matrix carries the MCP and CLI columns only (the WASM surface
  reference page leaves with the column; the crate's README documents the
  bundle's JS surface). The `memstead-wasm` crate and the wasm32 CI job
  stay; `wasm-pack build --target web --release` in the crate produces
  the bundle locally. The name stays reserved on npm; the last published
  version stays as it is.
- **The docs reference is rendered at build, never committed.** The
  reference pages under `docs-site/src/content/docs/reference/` (CLI,
  MCP tools, error index, parity matrix, binding format, WASM surface)
  leave the tree: the docs-site `prebuild` renders them with
  `cargo run -p xtask -- generate-docs` from the engine sources of the
  checkout being built, into a path git ignores, so the published
  reference describes the commit it was built from by construction.
  The three gates that guarded the committed copy are gone with it:
  the `.githooks/pre-push` docs-drift arm, the `docs-drift.yml`
  workflow and the `generated-docs` leg of `run-tests.sh`;
  `generate-docs --check` no longer exists. The docs-site build now
  needs a Rust toolchain beside Node (or a pre-rendered tree named by
  `MEMSTEAD_DOCS_REFERENCE_DIR` for images that render it in their own
  stage). The Registry HTTP reference and its `openapi.json`, a copy of
  what the private registry's generator wrote once and never refreshed,
  leave the docs site; the pages that linked it point at the publishing
  guide on memstead.io.
- **The engine ships one flavour.** The `mem-repo` Cargo feature on
  `memstead-cli` and `memstead-mcp` is gone, together with its 212 `cfg`
  sites: the git-branch backend, the multi-mem policy and the lifecycle
  verbs are always compiled, and `--no-default-features` now builds the
  same binaries as the default. The lean `FilesystemMcpServer` and its
  separate description set are gone; `memstead-mcp` boots the one
  `McpServer` on every workspace shape, including the folder-only
  workspace `memstead quickstart` produces, with the same tool roster on
  both. The `memstead-engine` crate is folded into `memstead-base`: the
  lifecycle orchestrators live at `memstead_base::mem_management`, the
  workspace-policy writer at `memstead_base::workspace_config_edit`, and
  `FullEngineError` / `RecoveryAction` at the crate root. The crates.io
  name `memstead-engine` stays reserved and receives no further release;
  depend on `memstead-base` for what it carried. `memstead-base` still
  carries no `gix` dependency, so the wasm build is unchanged. The
  `git-object-storage` feature on `memstead-git-branch`, on by default and
  the only compiled adapter since the cutover, goes the same way: the
  git-tree writer is always compiled. Recorded
  cost of the flavour: a build nothing shipped, kept green only by
  dedicated CI, that sat red for two days in 2026-06 with 33 errors
  because no developer machine compiled it.
- **The overview's lifecycle section follows the served roster.** When
  both `memstead_mem_create` and `memstead_mem_delete` are disabled on a
  server (`[mcp].disabled_tools`, or an embedder's filter), `memstead_overview`
  renders no `## Lifecycle Namespaces` section naming them; the section is a
  function of which tools the server exposes, as the composer already
  declared it to be.
- **The lean CI apparatus goes.** `lean-smoke.yml` and `ci/lean_smoke.py`
  are deleted; the strictness and mutation probes are re-homed as
  `ci/strictness.py` and `ci/mutation.py` and run against the one binary
  in the renamed `smoke.yml` lane, so the end-to-end refusal and hash
  round-trip checks keep running. `run-tests.sh` has no lean legs, the
  parity matrix no lean column, the MCP reference no lean count, and the
  README, build guide and setup skill describe one engine.
- **`memstead-base` retires the `stale-product-name` and `legacy-domain`
  redaction classes.** The leak scan retired their scan lines when the
  vocabulary migration closed; the engine's mirror of the vocabulary now
  matches it.

## [0.18.1] - 2026-09-03

### Fixed

- **A fresh `cargo add` of the published crates compiles again.** A new
  consumer's resolver picked tinyvec 1.13.0 through `unicode-normalization`,
  and that release does not build in the alloc-only configuration the chain
  requests (`cannot find macro vec`), so "Program against the libraries"
  ended in a build error inside a crate the reader never named. The
  workspace's own lock sat on 1.12.0 and CI never saw it; the v0.18.0
  newcomer run did, on rustc 1.98, and the failure reproduces on 1.95.
  `memstead-base` now carries tinyvec as a resolver constraint
  (`>=1.6, <1.13`), unused in code, so every downstream tree resolves a
  version that compiles. The ceiling is lifted once a tinyvec release
  builds alloc-only again.
- **`memstead install` works on the folder workspace shape, as its
  reference always said.** Install stopped being shape-gated in 0.13.0,
  but the archive's sealed schema was still staged into the mem-repo's
  `__MEMSTEAD:schemas/` ref, so on the shape `quickstart` and `init`
  produce a mem published under a vocabulary the workspace had never seen
  refused with a generic `MEM_ERROR` ("staging a schema requires a
  mem-repo workspace"), while the quickstart receipt promised an
  `UNSUPPORTED_WORKSPACE_SHAPE` refusal that no longer existed. The
  v0.18.0 newcomer run met all three stories on the headline registry
  command. An archive-backed mount now resolves its pin from the schema
  package sealed inside its own archive, layered between the workspace
  tier and the built-ins for that mount alone, on every shape and every
  boot path (the CLI, the MCP server's `--read-mem`, a re-attach after
  quarantine). On a mem-repo workspace staging still happens, so
  `memstead schema <pin>` renders the installed package and a second mem
  may pin it; on a folder workspace staging reads and checks the package,
  writes nothing, and reports `CarriedByArchive`: the folder tier's
  `.memstead/schemas/` stays the authoring tier and never holds a third
  party's sealed bytes. The quickstart and init receipts now name what
  the folder shape really cannot do (the atomic `batch-*` commands and
  `memstead recover`) and say that install works on either shape.

## [0.18.0] - 2026-09-03

### Fixed

- **A released binary reports a bare version, and the plugin's capability
  gate can finally tell a release from a dev build.** `memstead --version`
  used to carry `+g<sha>` build metadata on every build, published releases
  included, so a version string alone could not say whether it named a
  release. That mattered because the plugin's capability thresholds ARE
  release numbers, and the crate version does not move between releases: a
  build from any commit after the 0.17.0 tag still called itself 0.17.0,
  including builds predating the commit that added the capability, and the
  gate read it as "at least 0.17.0, therefore capable" and sent a parameter
  the engine rejected. A clean build whose HEAD carries the tag of the
  version it is building (or whose builder sets `MEMSTEAD_RELEASE_VERSION`)
  now omits the sha, so bare semver means release; every other build keeps
  `+g<sha>`. The gate degrades on the sha-bearing form with a "cannot
  confirm" reason naming the build, which is its stated fail-closed
  contract. Engine-version skew is unaffected: it compares semver, which
  ignores build metadata either way.
- **The capability record follows the binary across an upgrade.** `/setup`
  recorded the installed version once and nothing re-recorded it, so the
  record silently described a version that was no longer installed
  (observed: 0.14.0 recorded against 0.17.0 on PATH, understating the
  binary on every gate). Each gate now re-measures the live binary and
  rewrites the record when the two disagree, in both directions. A probe
  that cannot run or cannot be parsed leaves the existing record in force:
  an unreachable binary is not evidence about the version recorded when it
  was reachable.
- **`create --from <file> --mem <name>` no longer drops the `--mem`.** The
  `--from` branch built the payload wholly from the file, so a `--mem`
  beside a mem-less file was ignored and the entity landed in the default
  writable mem. `--mem` now fills in a file that names no mem, and a
  `--mem` naming a different mem than the file refuses `INVALID_INPUT`
  naming both rather than picking one. A create cannot be moved by
  re-running it, which is why the two explicit statements are never
  reconciled silently.
- **A short entity id names its missing prefix.** Every id-taking
  mutation verb (`update`, `delete`, `rename`, `retype`, `relate`, the
  batch forms, and their MCP tools) given a bare slug without the `mem--`
  prefix now resolves it when exactly one mounted mem carries an entity
  of that slug, announcing the resolution as `SHORT_ID_RESOLVED` on the
  response, and otherwise refuses `ENTITY_ID_MISSING_MEM` naming every
  full id that carries the slug (`details.candidates`, empty when none
  does). Before, a bare slug reached the verbs as an id whose mem was
  the empty string, and the caller was told a mem called "" did not
  exist. One resolver in the engine carries the rule; a full id takes
  the path it always took, byte for byte.
- **The health coverage line reports the verdict, not the render.** The
  `anchors` axis was promoted into the `examined` bucket for any pass that
  included it, while `health --strict` fails on an unreadable anchors
  sidecar alone and never on drift, and its own help says drifted anchors
  stay advisory. So a gate reading the coverage line believed the health
  verdict policed anchor drift when the verify surfaces carry that
  statement. `anchors` is now filed advisory on every pass and the line
  renders straight from the registry declaration, which always said so.
  The strict policy is unchanged, so nothing green today goes red
  tomorrow: widening strict instead was rejected on the evidence that the
  one real `--strict` consumer already runs `projection verify` separately
  against a drifted-anchor ceiling. What is given up is the composer's
  "rendered this pass, therefore examined" rule, whose only instance this
  was. One stamped value still feeds CLI markdown, CLI JSON and MCP, so
  the three cannot disagree.
- **`projection verify` and `brief` refuse a quarantined destination.** When
  the binding's destination mem is quarantined (schema pin unresolved, mount
  unbacked) both refuse with `MEM_QUARANTINED` and the boot reason, the same
  typed condition every other read surface reports, instead of measuring the
  empty view. Before, a run under a binary missing a schema version reported
  every artifact uncovered and dirtied three separate stores: it recorded
  bogus `uncovered` findings and a `#verified` baseline, and pruned authored
  dispositions out of the advance ledger, because the exclusion reconcile
  sees sources that appear to hold nothing. The refusal sits above all three,
  so a refused run leaves each byte-identical.
- **The uncovered headline counts the set it describes.** The rollup's
  "N in-scope source artifact(s) carry no anchor" line took N from the
  findings recorded this pass, while the body listed the enumerated coverage
  set; under a cap or a sample those are different numbers, and one run
  printed 17 against a body of 583. That sentence now counts
  `coverage.uncovered`, the very list the body prints. Every other class
  still counts findings, which is what those sentences claim.
- **An ambiguous artifact id is refused with both names.** On a binding with
  several primary sources, a source-relative id carried by more than one of
  them (`docs/a.md` under two pointers) now refuses the whole
  `projection exclude` call with `PROJECTION_EXCLUDE_AMBIGUOUS_ARTIFACT`,
  naming every canonical id it could denote in the message and under
  `details.ambiguous`, and recording nothing. Before, the fold took the first
  source that matched, so the source listed earliest in the binding silently
  won and the exclusion landed on an artifact the caller never named. Either
  canonical (workspace-relative) id is the unambiguous recovery. A binding
  with one source is unaffected in every response. The cross-source rule now
  sits beside the within-source resolver it is often confused with: the
  latter settles which reading wins under ONE pointer and has no opinion on
  two sources carrying the same relative path.
- **Coverage drops the artifacts you excluded on purpose.** After a
  `projection exclude`, the fidelity report no longer lists the excluded
  artifact under `coverage.uncovered` or in the "Uncovered artifacts"
  section: it leaves that set and is counted beside the figures as
  `coverage.excluded` (rendered as `uncovered (no anchor): N; excluded on
  purpose (not owed): M`), so the number a reader or a gate sees is the
  number still owed. Before, an artifact ruled out on purpose kept showing
  up as uncovered and kept being counted. Dropped rather than marked,
  because a reader counts the array. The reasoning stays visible in the
  "Excluded on purpose" block and in `disposed_excluded_rationales`, the
  findings axis is unchanged, and a binding with no exclusions renders
  byte-identically to before: both new clauses are gated on there being an
  exclusion. The subtraction that used to happen in the renderer is gone,
  since the array now arrives net. The fidelity-contract reference states why
  coverage drops what the anchor population names in place.
- **A bare `projection verify` no longer advances the `#verified` baseline.**
  The freshness token the selection loop reads now moves only under a new
  `projection verify --advance` flag, so a gate or a grader that verifies in
  order to READ leaves the destination mem's config byte-identical. Before,
  every completed run bumped it, and the surface's read-only claim was false.
  A run without the flag says so on the report ("Baseline not advanced") and
  carries `advanced: false` in the JSON envelope, so an empty
  `verified_baseline` is never mistaken for a run that had nothing to record.
  Two writes deliberately stay ungated, because neither is a freshness claim:
  the findings store, which is the verify surface's own state outside the
  mem, and the prepared-hash backfill onto hash-less anchors, which is
  measurement machinery. Gating that backfill too was tried and reverted on
  the evidence: withheld, an anchor never leaves `recheck`, and seven
  projection tests went from reporting drift to reporting clean. The `/sync`
  skill's `--verify` and `--inventory` recipes pass the flag, so the token
  keeps a producer now that a bare run no longer writes it; the verify-in-CI
  guide, which documents the gate case, states the opposite and says why.
- **The short-id rule reaches `retype` and the batch renderer.** `retype`
  with `--auto-hash` or `--force` read the id the caller typed in its hash
  preflight and refused a bare slug with `ENTITY_NOT_FOUND` before the
  engine resolver ran; it now routes that preflight through the same seam
  `update`, `delete` and `rename` use. The batch commands' markdown render
  gained the warnings line their `--json` envelope already carried, so a
  `SHORT_ID_RESOLVED` announcement in a batch is no longer JSON-only.
- **`rename` and `delete` print their warnings on the human surface.**
  On a mem-repo workspace both verbs rendered their markdown outcome
  without the `- Warnings:` line every sibling verb carries, so a
  `NOTE_MISSING` hint (and, since the short-id rule landed,
  `SHORT_ID_RESOLVED`) reached only `--json` callers. Both now render the
  same line as `update`, `retype` and `relate`; the JSON envelope is
  unchanged.
- **The lite schema skeleton carries a field's `value_pattern` and a
  type's `last_resort` flag.** The `memstead_schema` lite reply (and the
  CLI `type` markdown that shares the renderer) now renders a metadata
  field's declared pattern under `pattern`, the key the full reply already
  used, and a type's `last_resort: true` beside `leaf`, so an agent that
  plans a write from the skeleton sees every constraint the engine
  enforces (`INVALID_FIELD_VALUE` on a pattern miss) and which type the
  schema names as its fallback. Both keys appear only where a schema
  declares them; a schema declaring neither renders byte-identical to
  before. software@0.5.0 is the first built-in to carry both.
- **A completed schema migration re-stamps the mem's mutation stamp.**
  `memstead mem set-schema` / `memstead_mem_set_schema` now re-stamps the
  engine-owned mutation stamp (the marker the `ENGINE_VERSION_SKEW` hint
  reads) with the target generation when the switch completes, so a
  reader of the marker after a migration sees the generation the mem now
  sits on instead of the one the last entity write validated against. A
  dual-pin entry leaves the marker on the old generation, and the
  response's new `stamped_schema` field names what the marker carries
  after every call. The stamp is now readable without opening the config:
  `memstead mem list --json` carries `mutation_stamp` per mem, and the
  overview's mem entry renders a `Last mutation` line when a stamp exists.
- **The verdict-coverage line files advisory axes under a name that
  says so.** Every verdict surface (`health`, `overview`, `status`,
  `verify-anchors`, `projection verify`, `workspace dump`, and the MCP
  `verdict_coverage` / `_verdict_coverage` stamps) now renders three
  buckets: `examined` (the verdict answers for the axis), `advisory`
  (the surface renders the axis, always or on request, beside the verdict
  and never folds it in), and `not_examined` (the surface never looks at
  the axis; another surface answers for it). Health's stale, conformance,
  check-state and the other rendered-but-advisory axes read `advisory`
  where they read `not_examined`, which every independent reader had
  taken as "not looked at"; the examined set, the promotion of `anchors`
  on include, and every verdict are unchanged. The coverage registry
  refuses an axis filed in two buckets, and the health and MCP references
  state the three buckets. The CLI markdown now prints the line the
  composer stamped instead of re-rendering the static declaration, so
  `--include anchors` promotes `anchors` into `examined` on the markdown
  exactly as the JSON and the MCP payload of the same run do.
- **The parse-generate fixpoint holds when a merged section ends inside
  an open HTML block.** A non-schema section whose content ends inside an
  HTML block of the kinds no blank line ends (`<!X`, `<!--`, `<?`,
  `<![CDATA[`, a `<script>`-family tag) is merged into the catch-all in
  front of later pieces; the open block hid every fence in those pieces
  on the next parse, so a `## ` line a fence had masked in situ surfaced
  as an empty non-schema heading and was dropped a round later, and a
  re-save of an unchanged file produced a diff. The merge's incremental
  context close and the generator's part close now terminate such a
  block with its own end line (`>`, `-->`, `?>`, `]]>`, `</script>`),
  verified against the CommonMark referee the way fence closers are;
  balanced content is untouched. Found by the long-tier fuzzer on the
  0.17.0 release readiness run; the artifact is pinned in the shared
  corpus (`crash-1233c134…`) and a reduced fixture in the parser tests.
- **The wasm health surface no longer traps once the stale axis defers to
  anchor state.** The engine's default mutation clock was
  `SystemTime::now`, which is unimplemented on `wasm32-unknown-unknown`
  and traps the instance; every stamping path and, since the stale axis
  reads anchor state, every `health()` call reached it. The default clock
  is now `wall_clock_now()`, which derives the instant from the JS-backed
  clock on wasm and from `SystemTime::now` everywhere else, so the same
  ISO stamps and the same anchor adjudication come out on every target.
  The wasm test suite's health test (F11) is the regression guard.
- **`projection exclude` resolves the artifact id and refuses an unknown
  one.** An exclusion id written in the source-relative form (relative to
  the source's pointer) is resolved through the binding's source join at
  exclude time, the way the anchor write gate resolves an artifact path,
  so it names the same artifact as the workspace-relative form the report
  uses; the ledger holds the one canonical id (a ledger written before
  keeps working), and the response lists each requested id beside the
  canonical id it was recorded as. An id that resolves to no artifact of
  the binding's source refuses the whole call
  (`PROJECTION_EXCLUDE_NOT_SOURCE_MEMBER`) naming the nearest known ids in
  the message and under `details.nearest`, never recording a no-op.

- **An anchors-only update replaces the row on every mount kind, and
  says so.** `memstead update --anchor` (and `memstead_update` with
  `anchors`) naming a stored (artifact, grain, class) triple replaces the
  row on folder and git-branch mems alike: rewritten hash-less for the
  next verify to backfill when any supplied field differs or the update
  also changed the entity's content (the sync brief's one-update repair,
  which used to keep the old baseline and read `drifted` against the
  content it had just repaired), and a truthful no-op when the row
  restates what is stored (nothing written, no commit, `UPDATE_NOOP`).
  Every update response that carried anchors now says `anchors_changed`.

- **The health mem filter applies to every section and warning.** Under
  `health --mem <m>` and `memstead_health` with `mem`, one rule scopes the
  whole report: the anchors section, the folder-ledger map and the per-mem
  config entries now carry only the named mem (they used to list every
  mem), and every warning is kept only when it concerns that mem, the
  folder-mem out-of-band notice included (a warning attributed to no mem,
  a request notice or a workspace-level condition, concerns every mem and
  stays). Only the mem rosters and `default_writable_mem`, workspace
  facts, stay global. Without a filter the report is
  byte-identical to before. The CLI markdown also files consistency-axis
  rows (the `integrity` include) under their own "Consistency findings"
  heading instead of "Conformance findings".

- **The integrity axis blames no grant after an unmount.** A cross-mem
  edge whose target mem is not mounted is reported once, as the dangling
  finding (`DANGLING_RELATION_TARGET_MISSING`, emitted even when the
  target lingers as a load-time stub of the vanished mem, which the
  dangling-link collector alone kept silent about), and never as
  `CROSS_MEM_EDGE_UNGRANTED` while the grant table still names the pair:
  the grant check now distinguishes "no grant declared" from "target not
  mounted" and only the first carries the re-grant repair. A pair with no
  grant and a mounted target reads exactly as before.

### Added

- **The stale axis defers to anchor state.** An entity carrying at least
  one adjudicated hash-bearing anchor reads by its anchors instead of the
  wall clock: `resolves` keeps it off the stale list (and lists it under
  `anchor_fresh` when the day threshold would have named it), `drifted`
  and `recheck` list it as their own condition whatever its age, each
  such row carrying `clock: anchors` and its `anchor_state`; entities with
  no adjudicated anchor keep the `staleness_threshold_days` reading, their
  rows byte-identical to before, and an anchor-less workspace renders
  unchanged. Derived at read time from the same verification the anchors
  axis runs; nothing stored. `MEMSTEAD_TODAY=YYYY-MM-DD` pins the health
  clock for fixtures, honoured by the CLI and the MCP server alike.

- **`software@0.5.0`: a code mem says only true things.** A new built-in
  generation (0.4.0 stays byte-identical): `contract` gains the `protocol`
  value `engine_state` and an optional `version_axes` field (a csv list of
  `name=constant` pairs) for the durable state files an engine owns and
  later engines must read back; `spec` gains an optional `notes` catch-all
  section for standing remarks (a frozen spec's historical-record marker,
  what superseded it) so Identity stays one sentence of current state, and
  declares `last_resort: true` so the vital-signs axis reads the type-share
  signal on every software mem. The guidance now says what a code-projected
  mem can hold: `spec` is the home type for a surface there and dominates
  by design (the signal worth watching is a cluster with no non-spec entity
  beside its specs), `requirement` belongs to mems with a normative source
  and is absent from a code mem by design, and the failure-mode list names
  only relationships the vocabulary carries.
- **A metadata field declares the shape of its values.** `value_pattern`
  on a metadata field is a regular expression every written value must
  match in full, member by member on a `csv_array` field; a malformed
  value refuses `INVALID_FIELD_VALUE` naming the member and the pattern,
  and a pattern that does not compile refuses at install
  (`InvalidFieldPattern`). The schema render and the MCP skeleton show it
  as `pattern`.

- **A type declares what would resolve its open entities.** The schema
  language gains one optional key on a type, `resolution:` (`condition_section`,
  optional `status_field` with `open_values`, optional `check_kind`), in the
  mould of `due:`. With it the `open_questions` health axis lists, per mem,
  the open entities whose condition section is empty (`resolution_missing`)
  and the open entities whose condition nobody has checked under the
  declared kind (`resolution_unchecked`, from the check ledger at the
  entity's current content, `x-` kinds admitted by name); a type without a
  status field is open in every entity, so a criterion's assertion can be
  its own condition. A reading only: the write path refuses nothing new and
  the engine never judges a condition. The loader validates the declaration
  at install (`InvalidResolutionAxis` naming the offender), and a schema
  package carrying the key refuses at parse on engines before this one, as
  every new key does (format addition; `deny_unknown_fields` intact).

## [0.17.0] - 2026-09-02

### Added

- **The due brief reads `overdue`, and `project@0.5.0` puts milestones on
  the due axis.** `memstead due` names, beside the entities due inside the
  window (`due_soon`, with the days until), every open entity whose
  declared due date has gone by (`overdue`, with the days past); the JSON
  envelope carries both lists as data (`overdue`, `due_soon`, `mems`,
  `through`) beside the prose, each row the entity, its date and status
  and the quoted lead section, no severity and no recommendation. The
  reading rides a type's `due` declaration: the `obligation` built-in has
  it already, and the new `project@0.5.0` generation declares it on
  `milestone` (`target_date` over `status`, open on `planned` and `active`,
  quoting the blockers), so an overdue milestone that was edited yesterday
  finally reads as what it is; the stale axis keeps measuring edit
  recency alone.

- **`engineering@0.4.0`: the decision type sanctions the dated in-place
  amendment.** A later change that keeps a decision's meaning (a corrected
  count, a moved path, a later confirmation, a figure re-measured at a newer
  release) is recorded in place as a dated sentence or paragraph opening
  `Corrected <date>:` or `<date> amendment:`; a change of meaning still
  means a new decision with `SUPERSEDES` and the old body left as history.
  The 0.3.0 rule forbade every in-place edit while the house practice was
  dozens of dated amendments, so the rule was one nobody could enforce. A
  new generation under the append-only rule (0.3.0 is byte-identical in the
  binary); the migration is a pin move, entities that already practise the
  form validate unchanged.

- **`memstead export --format mem` redacts private patterns in the
  archive's authoring provenance.** Every mutation rationale that ships in
  `.memstead/provenance.json` passes through the engine's redaction
  vocabulary: each matched span becomes `[redacted:<class>]` and the
  record keeps its shape and its other fields (redact, never strip). The
  classes are the leak scan's seven `scan` lines, label and pattern
  verbatim, held equal by a test (`ops::redaction`) so a class added to
  one without the other fails naming it. The export report and its JSON
  count redactions per class (`redactions`); the bytes export carries the
  same report (`Engine::export_mem_bytes_report`). Entity bodies are not
  rewritten: the leak scan keeps guarding them, and an archive whose
  bodies carry a private string still refuses at the seal gate.

- **`memstead health` builds its report through the engine's shared
  composer, and takes `--mem`.** The CLI no longer assembles the health
  axes itself: it calls the same `compose_health` the MCP `memstead_health`
  tool runs (now in `memstead-base`, so the lean CLI build shares it too),
  so `memstead health --json` is byte-identical to the tool's
  `structured_content` for every include key and under a mem filter
  (`--mem <name>`, new on the CLI; an unknown name refuses with
  `UNKNOWN_MEM` naming the writable roster). The markdown rendering is
  unchanged and pinned by recorded fixtures; `--strict` reads its Tier-2
  violations off the composed report. The mem-scoped `_mem_schema` anchor
  is set by the composer, so both surfaces carry it.

- **`memstead push --all` publishes the whole mem-repo.** Every mounted
  git-branch mem's declared branch plus the mem-repo's `__MEMSTEAD` ref
  (schemas and mem configs, which the single-mem verb had no route for),
  fast-forward only: one `ls-remote` decides which refs lag, a ref already
  at the remote's SHA is skipped silently, one line per ref moved
  (`<ref> <previous> -> <new>`), so a run with nothing to publish prints
  nothing and exits 0. A ref that cannot fast-forward is refused by name
  (`NON_FAST_FORWARD`, the mem named) while the other lagging refs still
  go, and the run exits non-zero at the end with every refused and pushed
  ref under `details`. `--force` stays on the single-mem verb and is
  refused beside `--all`; folder and archive mounts have no branch and are
  skipped. Engine: `Engine::push_all` over two new transport primitives
  (`ls_remote`, `resolve_ref`) on the git-branch ops table; the MCP
  surface is unchanged.
- **An unreadable anchors sidecar is a typed condition on every read
  surface, never zero rows.** A sidecar the engine cannot read (an unknown
  version, a truncated file, an IO fault, a retired state name) used to
  degrade to "no anchors" everywhere but the binding-scoped fidelity
  report, and a mem then verified clean over rows nobody read. Now one
  condition, one code, `ANCHORS_SIDECAR_UNREADABLE`, rendered by every
  surface from the engine's one sidecar check: `memstead anchors <id>` and
  `memstead verify-anchors` refuse typed (the mem and the parse reason
  named, `fully_adjudicated: false` and an unknown population in the
  details, nothing recorded), `memstead anchors --artifact` carries the
  affected mems under `sidecar_unreadable`, `health --include anchors`
  carries a per-mem `condition` with an unknown population, `health
  --include integrity` lists the finding (id: the mem) and `--strict`
  refuses under either include, and the entity read (CLI `--json` and
  markdown, MCP `memstead_entity`) carries `anchors_sidecar_error`.

### Changed

- **The stub integrity finding is `UNRESOLVED_STUB`** (was `ORPHAN_STUB`:
  a stub is by construction referenced, never orphaned; the name said the
  opposite of the condition). The code changes on every surface that
  emits or names it (health findings, the MCP tool descriptions, the error
  index, the `--strict` summary label `unresolved_stubs`); nothing accepts
  finding codes as input, so there is no retired-name refusal to add.
- **Health and status lists are byte-stable across runs.** `edge_types`
  and `type_distribution` (`memstead status --json`, the health
  composer's summary, the ui-api status endpoint) are ordered by name
  (`Status.edge_types` is a `BTreeMap`); the health `orphans`,
  `missing_fields` and `stale` lists are ordered by entity id. They used
  to follow hash-map iteration order, so two runs, or the CLI and the MCP
  server, could disagree on the order of identical content.

- **One anchor-state name: `resolves`.** The verify surfaces, the health
  `anchors` axis and their text renderings spelled the matching state
  `resolved` while the entity read and the sidecar's `last_observed.state`
  spelled it `resolves` (the `AnchorState` wire form). `resolves` wins
  everywhere: the `resolved` count on `verify-anchors` and `health
  --include anchors` is now `resolves`, and a row state reads `resolves`.
  `resolved` as input (a sidecar row's `last_observed.state`) refuses with
  the vocabulary named, as `ANCHORS_SIDECAR_UNREADABLE`.
- **`health --include anchors` examines anchors.** The `verdict_coverage`
  line lists `anchors` under examined when the axis was rendered, and an
  unreadable sidecar is a strict violation on that run.
- **A sampled `projection verify` honours the binding as declared now.** The
  rotation scheduler used to walk its cached order to the end of a rotation,
  so after `projection edit` added a `deny_paths` entry every sampled run
  kept recording `uncovered` findings for files the binding denied. The
  order is now reconciled against the current item set on every window: a
  departed item leaves it, an arriving item joins the rotation in flight,
  and the recorded window is held to `S(D)` as a second wall. `--full` is
  unchanged.
- **`projection_status` and `projection_rollup` share one scan.**
  `memstead status` and the ui-api status endpoint compute the per-binding
  resolution once (`projection_overview`) and derive the rollup from it; the
  two standalone functions remain and agree, and the rollup's shape is
  unchanged.
- **Authored exclusions key on the artifact and its source.** An exclusion
  records the facet it was declared under, survives any `projection edit`
  that keeps that source, and is dropped when the source leaves the
  declaration; the sync brief now lists the exclusions in force (artifact,
  source, rationale) and reports a dropped one once with its source named.
  Entries recorded before the field existed are attributed on the next
  brief or verify.
- **Mem membership follows reload-before-operation.** Before each operation
  the engine compares a fingerprint of the mount roster
  (`.memstead/state/mounts.json`; a stat, plus a hash only when size or
  mtime moved) with the one it last reconciled on. On a change it mounts
  new entries cold under the boot quarantine rules, unmounts gone entries
  atomically (store slice, schema entry, router slot, search index,
  community partition, pending change notices), re-scans the schema
  sources, and marks the response `MEM_ROSTER_CHANGED` with `added`,
  `removed`, `quarantined` and `failures`. An operation naming a mem that
  left refuses `MEM_UNMOUNTED`. Cross-mem edges into an unmounted mem read
  dangling on the integrity axis. `memstead_reload` `full: true`, `memstead
  reload --full` and the ui-api reload run the same reconciliation forced
  and report removals as applied: the `refresh` block's
  `mem_removals_skipped` is replaced by `mems_unmounted` and
  `mems_quarantined`. The ui-api emits `mem-roster-changed` on its SSE
  channel (`added`, `removed`, `quarantined`) and the web app invalidates
  its mem list and every per-mem read on it. With the `file-watcher`
  feature, `watch_roster` reports writes to the roster file alongside the
  mem-repo refs. Engine: `Engine::reconcile_roster`, `subscribe_roster_changes`.
- **The independence gate compares the executor, not the criterion's
  author.** A check on an acceptance criterion reads
  `confirmed_independent` only when its identity differs from every
  identity that mutated the verified plan, its criteria or its session-log
  notes since the criterion was written; a check under one of those
  identities reads `self_checked`; a check or a record without an identity
  stays `unconfirmable`. Until now the reading compared against the
  criterion entity's creator, so the executing session's own checks read
  independent (found by the evidence-engine bundle, once on a wrong check).
  The `transition_requires_checks` gate consumes the same reading: a plan
  cannot complete on the executor's own checks, and the gate names
  `self_checked` or `unconfirmable` on the entity that holds it open. The
  reading is derived at read time from the append-only provenance record
  (commit trailers on git-branch mems, the ledger on folder mems); no field
  is stamped and every existing check ledger parses unchanged. `health
  --include checks` renders `comparator`, `executors` (the identities each
  ok-checked criterion was compared against) and `readings` (every
  verification record's own reading, so a superseded self-check stays
  visible beside the grader's). Engine: `Engine::executors_of`,
  `independence_of`, `check_standing_provider`.
- **The `vital_signs` health axis.** `health --include vital_signs` (CLI,
  full and lean MCP, one composer) reports per mem the cheap, countable
  model-truth signals the remodel campaign specified: per community, how
  many entities sit on the schema's declared last-resort type
  (`type_share_by_community`; `not_declared` when the schema declares
  none, never a guess from names); bound-source files no entity's anchor
  claims, largest first with sizes (`unclaimed_source_files`; the size
  threshold stays in the skill); files two or more entities claim while
  none owns them (`contested_unowned_files`); entities with no outgoing
  edge, folded into the community of their subject rather than ranked as
  singletons (`zero_outgoing_entities`); declared sections an entity
  carries empty (`empty_declared_sections`). Each signal is a count plus a
  capped list with an explicit `more` remainder; the payload carries no
  verdict, threshold or recommendation. The axis reuses the community
  partition, the anchor sidecar reads and the source enumeration the other
  axes use. The schema language gains `last_resort: true` on a type
  definition, at most one per schema (`MultipleLastResortTypes` at load);
  the built-in schemas do not declare it yet, so their share signal reads
  `not_declared` until a version that does. The `/remodel` skill's scan
  step reads the axis and keeps the thresholds in its own text.
- **Coverage counts describing entities per artifact.** The fidelity report
  states its unit: an artifact counts once when at least one entity anchors
  it, however many anchor rows it carries; `covered_artifacts`,
  `describing_entities` and the `unit` line ride the report's coverage
  block. Historic reports are not rewritten.

## [0.16.0] - 2026-09-02

### Added

- **`/sync --sweep` takes a list of mems.** `--sweep <mem> [<mem>...]`
  walks the named mems in order, one finished before the next starts, a
  mem the workspace does not mount named and skipped; the closing
  per-mem counts name any mem the session did not reach, so the next
  invocation lists exactly those. One mem still works as before.
- **Check records carry a structured finding and accept an open `x-`
  kind.** `memstead check` (single and `--from`) and `memstead_check` take
  an optional `finding {code, message, section?, evidence?}`: persisted on
  the ledger line (serde-default, every existing line still parses),
  echoed on the output, rendered by `health --include checks` under the
  entity's latest verdict (`findings`); a missing `code` or `message`, an
  empty value or an unknown key refuses `INVALID_CHECK_FINDING` naming the
  shape, and nothing is appended. A kind of the form `x-<name>` is
  accepted and recorded verbatim: the engine aggregates only its own two
  kinds, never stamps a pin or moves `check_state` for a foreign kind, and
  lists foreign kinds by count (`foreign_kinds`); any other unknown kind
  keeps refusing `INVALID_CHECK_KIND` with the vocabulary named. The
  independence derivation is unchanged.
- **Chain export: `memstead export --root <id> --via REL[,REL]
  [--direction out|in|both] [--depth N]`** renders, for `--format json`,
  `html` and `llms-txt`, only the subgraph reachable from the root along
  the named rel-types in the given direction — direction applied at every
  hop, the same transitive-closure contract `memstead search` uses — each
  entity with its metadata, sections, relationships and (json) its anchors
  with live state, stubs in the chain marked, references to entities
  outside the chain left unresolved rather than rendered as broken links.
  The json export carries a `chain` block (root, via, direction, depth,
  the nodes and the induced edges with cross-mem targets marked) that
  matches the ui-api topology endpoint for the same scope, whose
  `GET /mems/{mem}/topology` now accepts `root`, `via`, `direction` and
  `depth`. Without `--root` every export is byte-identical to before. An
  unknown rel-type refuses `INVALID_REL_TYPE` naming the vocabulary, an
  unknown root `ENTITY_NOT_FOUND`, `--root` without `--via` (and the
  reverse) `INVALID_INPUT`. No MCP tool: bulk export stays CLI-only.
- **`memstead retype <id> --type <target>` and `memstead_retype`: change
  an entity's type in place.** The id, file path and every incoming edge
  stay; nothing is deleted or re-created. The existing sections and
  metadata are validated against the target type with a report-all
  refusal (every unknown section, missing required section, unknown or
  invalid metadata value and block-tier constraint together, with the
  target's declared sections, its catch-all and a proposed `section_map`
  in the details), `--section-map old=new` renames section keys on the
  way (nothing is moved into the catch-all silently), and every incoming
  and outgoing edge, cross-mem included, is re-checked against the target
  type's relationship pins — a violation refuses `INVALID_REL_SHAPE`
  listing each edge, so the loader never has to drop a shape-invalid edge
  at the next boot. Referrers in a lazy (unloaded) mem are probed through
  storage; a mem that cannot be probed refuses
  `RETYPE_REFERRER_UNPROBEABLE`. One commit lands with the new `retype`
  provenance kind, and the response states that check records and
  derivation baselines on the entity are stale because its content hash
  moved. `dry_run` previews without a hash. The MCP roster grows to 20
  tools (14 lean); `update --from` and the `memstead_update` description
  point at the new verb.
- **Url anchors are observable.** `memstead verify-anchors --mem <m>
  --observations <file>` takes observer-supplied rows `{artifact, hash |
  content | absent: true, observed_at?}` for the one grain the engine never
  observes itself (it never fetches): a url row with a supplied observation
  adjudicates through the same funnel a file anchor does (equal hash
  `resolved`, differing hash `drifted` under `stable` and `recheck` under
  `unstable`, `absent` → `recheck`), `content` is hashed under the write
  path's rule, and a url row without an observation stays `unobserved`. The
  matched observations are recorded on the sidecar rows as `last_observed
  {at, hash, state}` (anchors sidecar version 2; version 1 files load
  unchanged and are rewritten as version 2 on the next anchor write, an
  unknown higher version still refuses), so the per-entity read, `health
  --include anchors` (an `aging` list) and `--include open_questions`
  (`anchors_aging`), `verify-anchors` and the fidelity report all show
  `unobserved for N days` for a row resting on an older observation. A
  malformed observation row refuses the whole run with `INVALID_OBSERVATION`
  before any state changes; rows naming no url anchor are reported as
  unmatched. The `url` grain is now admitted beside every medium (a URL
  never enters a path namespace), so a mem with one filesystem binding
  accepts url anchors; a path-shaped grain whose artifact is a URL refuses
  `INVALID_ANCHOR` naming that rule. The run brief's anchor instruction and
  the docs tell authors to set `hash_stability: stable` on immutable
  documents.
- **`memstead schema migrate <dir>` rewrites an authoring package's
  retired keys into the current schema language.** The keys `schema
  validate` refuses (`propagating_relationships`, the metadata-field
  `optional:`, the retired `examples:` list, the exemplar-relation
  `to:`/`type:` spelling) are rewritten by exactly the translations the
  loader applies to sealed content: one table (`memstead_schema::migrate::
  LEGACY_KEYS`) pinned by the suite against the loader's serde sentinels,
  and a run-time faithfulness check that loads the original through the
  sealed-style read and the rewrite through the authoring read and
  refuses to write unless both resolve the same schema. Dry run by
  default (one line per rewrite, nothing written); `--write` edits the
  files in place, comments and key order preserved. A package that
  carries `optional:` was written when an absent key meant required, so
  its fields declaring neither key get `required: true` — the meaning
  their sealed copies already have, shown in the dry run for the author
  to keep or delete. Never bumps `version`, never touches a sealed copy;
  the report closes with the `validate` → `install` → `mem set-schema`
  steps. Refuses with `SCHEMA_MIGRATE_FAILED` (a `reason` in details)
  when a value cannot be rewritten mechanically or the package fails to
  load for a reason no retired key explains.
- **`memstead schema <pin>` renders workspace-installed packages, not
  only built-ins.** A pinned reference that is no built-in now falls
  through to the workspace's installed stores (the filesystem
  `.memstead/schemas/` layout and the mem-repo's `__MEMSTEAD:schemas/`
  ref), so a workspace-local schema's sealed README — a contract
  carrier, not only documentation — is readable through the same
  sanctioned verb (`origin: "workspace"` on the JSON envelope). Bare
  names stay built-in-only; a pin found nowhere refuses naming both
  stores.
- **`leak-scan.sh` accepts caller-supplied allowlist extensions.** The
  env var `LEAK_SCAN_EXTRA_ALLOW_FILE` names a file of extended-regex
  lines OR'd into the allowlist, for callers scanning a tree with its
  own legitimate self-matches (e.g. a seal gate scanning exported
  archives). Blank lines and `#` comments are skipped; the default
  pattern classes are never weakened.

### Fixed

- **Schema install stamps its authoring provenance portably.** The
  install-provenance stamp recorded the authoring directory as an
  absolute machine-local path, so on every other clone (CI included)
  the authoring-drift health axis reported the package's source as
  missing instead of checking it. A path inside the workspace is now
  stamped workspace-relative and the axis resolves it against the
  current workspace root; out-of-workspace authoring dirs stay
  honestly machine-pinned absolute.
- **A folder mem whose schema was installed onto the mem-repo's
  `__MEMSTEAD:schemas/` ref can now export.** The archive assembler
  resolved schemas only from the filesystem `.memstead/schemas/`
  chain, while the loader resolves pins from the ref — two readers,
  two answers: the mem mounted and wrote but `export --format mem`
  refused with `schema not found`. The folder-mount export paths now
  consult the ref store through a new `GitBranchOps` hook with the
  same precedence the branch export applies, so the archive seals the
  package the loader resolved.
- **Projection status stopped stat-walking the world.** Two costs on
  the status path multiplied into minute-long `memstead status` runs
  (and a hanging UI status endpoint): facet-file enumeration walked
  every directory under a source pointer — build trees and
  node_modules included — even when no scope pattern could match
  there, and `mem_predates_binding` answered "does this mem have
  anchors" by observing (hashing) every anchor against its live
  source. Enumeration now prunes directories outside every allow
  pattern's literal prefix (unanchored `**` scopes keep the full walk),
  and the emptiness question is answered by a sidecar parse
  (`Engine::mem_has_anchors`) that observes nothing. Measured on the
  dogfood workspace: `memstead status` 53s → 0.9s.

- **Plain `tree` anchors adjudicate deterministically instead of resting
  in `recheck` forever.** A `tree` anchor under no code-map preparation
  had no prepared form: observation never yielded a hash, backfill never
  fired, and every verify pass re-queued the same
  `queued-for-adjudication` finding while the report's own remedy
  (`verify --full`) could not drain it. The tree's prepared form is now a
  digest over every scoped file under it — the code map under a code-map
  preparation, the plain per-file prepared-content map otherwise — so a
  hash-less tree anchor backfills on first observation and thereafter
  resolves or drifts from the hash comparison alone, exactly like a file
  anchor. Any scoped-file byte change, and any file joining or leaving
  the tree, moves the digest; a tree with no resolvable source-join or a
  partial enumeration still observes no hash and stays honest `recheck`.
- **An authored exclusion now supersedes a standing `uncovered` finding
  in the store, not only in the presentation filter.** The head-durable
  merge carried an unsampled `uncovered` finding forward even after its
  artifact gained a ledger exclusion, so the verdict line kept counting a
  finding the coverage section already reported as accounted for. The
  merge's accounting closure folds the exclusion ledger in; the stale
  finding closes on the next verify pass.
- **A stored `_`-prefixed metadata key can no longer shadow a computed
  frontmatter field.** The underscore namespace belongs to the read
  channel's computed slots (`_hash`, `_tokens`, `_signals`, ...), but the
  write gate accepted `_hash` as ordinary metadata and the markdown
  renderer emitted the stored copy beside the computed line — an external
  agent test surfaced the duplicate `_hash` after pasting read-response
  frontmatter into a write. Both halves of the shared-gate rule now hold:
  every set path refuses `_`-prefixed metadata keys as `READ_ONLY_FIELD`
  (unset stays permissive, the sanctioned repair for an already-smuggled
  key), and the markdown frontmatter applies the same computed-and-reserved
  filter the JSON envelope always had.

## [0.15.0] - 2026-09-01

### Added

- **New `/remodel` skill — model truth as its own maintenance cadence.**
  Where `/sync` repairs what entities SAY, `/remodel` repairs what a mem
  IS: whether every obligation of the subject has exactly one home
  entity of the right type, substance sits in its declared sections,
  and the graph is wired. A cheap signal scan (`--all` walks every mem
  and descends only where type collapse, unowned source mass, missing
  edges, or empty definition-test sections justify it; `--scan` reports
  without writing) selects the cluster; the round then derives a target
  inventory blind from contract plus source, has it adversarially
  checked by an independent subagent, diffs it against the live
  entities, rebuilds conservatively under a two-gate creation
  discipline (neighbours read first; every symbol claim traced to a
  source line, mechanically verified), and brackets big rebuilds with a
  before/after reconstruction probe. Grown and measured in the
  model-truth benchmark campaign: the shipped loop closed 0 of 51
  frozen model-truth items, the grown round closed 14 per pass and 24
  over all seeds at zero collateral across 300+ control evaluations
  and zero fabricated claims in its final 35 creations.

- **`memstead check --from <file>` records a batch of checks in one
  engine boot.** Payload `{"checks": [{"id", "verdict", "method"?,
  "kind"?}, …]}`; the batch family's contract applies — every entry
  validated up front, any invalid entry refuses the whole batch naming
  EVERY failing entry, nothing recorded on refusal. The need is
  measured: one campaign run paid 242 engine boots for 242 verdicts.

- **`memstead export --format json --include anchors`.** Each entity
  envelope gains its stored provenance anchors, so the file-to-entity
  map a carving or sync pass starts from is one export instead of one
  `memstead anchors <id>` call per entity (139 in the live run).

- **`sections_unset` — a section can be closed.** `memstead_update`
  (MCP, both servers), `memstead update --section-unset KEY`, and
  `batch-update` entries gain the fourth section mode: remove a
  section's heading and body outright. No-op on an absent key
  (symmetric with `metadata_unset`); refused for a schema-REQUIRED
  section (`MISSING_REQUIRED_SECTION` — the right repair there is
  filling, not removing), for `relationships`, and for a key also
  written in the same call (`CONFLICTING_SECTION_MODES`). The
  mutation response reports removals under `modified_sections.unset`.

- **A section takes several patches in one call, applied in order.**
  `patch_sections` accepts a LIST of patches per section on every
  surface — MCP `memstead_update` (a single object stays valid
  unchanged), `update --from`, `batch-update` entries, and repeated
  `--patch`/`--patch-all` flags for one section (which used to refuse
  `duplicate patch`, costing one call per extra edit; two campaigns hit
  it). Patches apply in order against the section's evolving body.

### Changed

- **A declared-but-unwritten optional section is absent, not an empty
  scaffold heading.** The generator emitted every declared optional
  heading whether or not the entity carried the section, and the parser
  materialised every declared key back as present-with-empty — so "no
  heading" and "empty heading" were the same entity, every fresh entity
  sprouted scaffold headings no content ever reached (one campaign
  counted 82 across a mem), and no gesture could close one. Now an
  optional section renders only when the entity carries its key, and
  parsing a document without a heading yields no key for it. Existing
  files are byte-stable (their headings parse as present-with-empty and
  keep rendering); newly created entities no longer carry scaffold
  headings; `sections_unset` is the close gesture and survives the
  round-trip.

- **The sync skill adopts the model-truth campaign's maintenance
  disciplines.** Corrections are applied silently — no dated stamps or
  was-wrong narration in normative sections (the measured sediment
  mechanism: one repair pass had planted 39 dated markers across 27
  entities; git and the check record carry the archaeology, and the
  schema's designated history forms stay exempt). The sweep may cite
  git history as a legitimate source, and cut defects (a fused entity,
  a missing owner) route to `/remodel` — the sweep reports them, never
  re-cuts.
- **The sync skill repairs claim by claim and gains the standing-claim
  sweep.** Three disciplines proven by the drift-benchmark run series
  (closure 0-5/42 before, 13-17/42 per pass and 25/42 over three seeds
  after, zero collateral across 200 control evaluations) now bind the
  repair path: a drifted entity is worked claim by claim instead of a
  gestalt materiality call, every edited entity is re-read once against
  the source, and an entity that contradicts itself gets its normative
  section reconciled with its own dated corrections. New `--sweep <mem>`
  mode: the standing-claim walk over any mem, bound or not, verifying
  what entities assert even where no change signal points, leaving check
  records as its machine-readable trace.

### Fixed

- **An inline `--patch` whose text carries a second `=>` refuses instead
  of corrupting the section.** The splitter took the first occurrence,
  silently mis-splitting OLD from NEW; the ambiguity now refuses with a
  pointer to `--from`, which carries arbitrary text unambiguously.

- **`verify-anchors` backfills first-observed hashes.** Only the
  binding-backed verify backfilled, so a manually re-pinned anchor on a
  binding-less mem read `recheck` forever (`hash_source: backfill` on
  every manual re-pin, live melt). The standalone pass now records
  observed hashes onto hash-less anchors exactly as the binding pass
  does — idempotent, and the recheck queue drains on the next pass.

- **`batch-update` entries tolerate the template `mem` key.**
  `batch-create` accepted it and `update --from` tolerated it while
  `batch-update` refused the whole batch on the unknown field; it now
  validates against the entry id's mem exactly as `update --from` does.

- **`memstead type` marks rel-types the alias machinery owns.** The
  manual-authoring posture now renders beside each relationship
  (`manual authoring FORBIDDEN — emitted from body wiki-links only`),
  so the refusal is visible BEFORE a batch is composed instead of
  arriving after an all-or-nothing `batch-relate` was built around it.


- **Non-JSON CLI errors carry the recovery payload.** The human error path
  printed `code: message` alone and serialized the structured `details`
  only under `--json`, so the recovery data the engine already computes
  (`INVALID_REL_SHAPE`'s allowed endpoint types, `PATCH_OLD_NOT_FOUND`'s
  current content) was invisible exactly where an agent on the text
  channel needed it — one run probed five rel-types in sequence for an
  answer the payload held. The header line keeps its documented shape;
  `details` follows as an indented pretty-printed block on stderr.

- **`PATCH_OLD_NOT_FOUND` names the sections that DO contain the
  substring.** The refusal said only where the patch's `old` was not
  found; when it lives in a different section (the common mistargeting),
  the new `details.found_in_sections` turns three attempts into one.

- **A sub-tree-pointed binding's changed slice honours the pointer join.**
  A `**`-prefixed scope glob was pushed to git verbatim as a repo-wide
  pathspec, so a binding pointing at a subtree (`plugin/graph` points at
  `../public/plugins/claude-code`) was steered by its sync brief at
  changed artifacts across the whole repository — artifacts its own
  enumeration correctly kept out of `S(D)` and its `exclude` gate refused
  as out-of-scope; the two axes provably disagreed (reproduced twice in
  the drift-benchmark, re-reproduced live before the fix). Scope globs
  now anchor at the medium base in the git diff exactly as the
  enumeration anchors them; a deny whose namespace root lies outside the
  repo keeps its conservative repo-wide reading.

- **An accepted exclusion takes effect on the very next sync brief.** The
  brief served the last recorded findings batch as-is, so an artifact
  `projection exclude` had just accepted kept presenting as uncovered
  until a verify pass rewrote the batch; three independent runs read that
  as a repair that did not take, and one live run was steered at ~300
  findings a fresh measurement no longer carried. The brief's findings
  read now consults the durable exclusion ledger and drops excluded
  uncovered findings; superseded batches were already structurally
  excluded and are now pinned by test. The brief's uncovered guidance
  also gained the missing routing: `projection exclude` is the verb whose
  gate accepts a stable artifact (`advance` gates on the changed slice),
  and the brief now prints the buildable command instead of never naming
  the verb.

- **The plugin's entity-bash guard classifies per target instead of
  command-wide.** The hook blocked any command that mentioned an entity
  file AND matched any write pattern anywhere, so a read piped to a
  scratch path (`grep ... entity.md > /tmp/out`), a compound command
  containing an `echo`, and read-only git plumbing on entities whose
  kebab-case names contain words like `install` or `patch` were all
  refused as mutations (five agents rerouted around the guard in one
  campaign day). Now a redirect is a block reason only when its target
  IS an entity file, output-producing verbs (`echo`, `printf`, heredocs)
  are not write patterns by themselves, and entity paths are blanked
  before verb matching so a verb inside a filename never counts. Real
  writes (redirects into entities, `sed -i`, `mv`/`rm`/`cp`, `dd of=`,
  git `checkout`/`restore`/`reset`) block exactly as before.

- **Published command help catches up with the shipped surface.** The
  `projection` command tree's own docs said "five leaves" while nine ship;
  the top-level help now lists all nine verbs. `memstead status` printed a
  Do-next line recommending `projection sync`, a verb the binary does not
  have (now: `projection brief <binding> --sync`). `projection verify`'s
  help and the fidelity report still described findings as keyed
  `(hash(D), source_head)` although the store keys on `hash(D)` alone with
  the head carried as metadata. `uninstall` and `recover` claimed
  "MEM-REPO WORKSPACES ONLY" although both are shape-agnostic. `projection
  init --name`'s help named the retired three-file scaffold. The ingest
  module header no longer frames the subsystem as a port in progress. The
  generated CLI reference picks these up on the next docs build.

## [0.14.0] - 2026-08-29

### Fixed

- **An undeclared cross-schema body link no longer vanishes silently.** A
  wiki-link into a mem whose schema the source schema declares no
  `cross_mem_relationships` entry for (a default-schema scratch mem citing
  a planning mem, found by the graph-plans lifecycle grading) used to
  EMIT the alias edge at write time and then lose it silently at the next
  load — the write showed a relation the graph would not keep. The alias
  pass now respects the declaration at write time: no edge is emitted, the
  write still succeeds, and a typed `CROSS_SCHEMA_LINK_UNDECLARED` warning
  names the target and the declaration gap with the schema-side remedy.

- **A batch-created entity keeps its author.** The per-entity history
  walk treated a `batch-create` commit as truncation, so every
  batch-authored entity served no `created_by` record and the checks
  independence gate degraded to `unconfirmable` for it. A batch-create
  that lists the entity is now recognized as its creation: `created_by`
  carries the batch commit's role and identity trailers, and the walk
  stops there like any single create.

- **A hierarchical mem exports under its leaf name.** `export --format mem`
  on a git-branch mem named with a path (`planning/plan-x`) stamped the
  full path as the archive identity, which the archive slug grammar
  refuses — so such mems could never produce a `.mem`. The archive
  identity is now the leaf segment (`plan-x`), matching the publish
  contract's documented rule; flat names are unchanged. The export
  warning for dangling cross-mem edges now also points at
  `--self-contained` as the remedy.


- **The README and the crates' own descriptions speak one register.** The
  README pitched the published crates as what you program against while every
  library crate's crates.io description called itself an internal surface.
  Both now say the same true thing: a surface you can program against,
  pre-1.0, experimental, no API stability promise (operator decision,
  2026-08-28).

- **A partial enumeration can no longer pose as a population — three
  surfaces, one rule.** The scheduled full walk branched on enumerability
  alone, so a facet whose enumeration was known-incomplete (a malformed or
  retired-dialect scope pattern) was walked and announced as full where an
  explicit `--full` already refused; it now lands in the typed refusal list
  beside the non-enumerable facets. `projection exclude` enumerated the
  membership set unreported, so it refused genuinely in-scope artifacts and
  printed the short count as if it were `S(D)`; it now refuses outright
  under a partial enumeration (`PROJECTION_EXCLUDE_PARTIAL_ENUMERATION`).
  And a code-map tree anchor observed over a partial enumeration would have
  silently changed its stored digest; it now observes no hash and resolves
  `recheck`, the same posture as a failed read.
- **One artifact-resolution rule, one implementation.** The ratified
  candidate priority (source-join first, workspace-relative fallback —
  decision 26+29) was implemented separately by anchor resolution, the
  write-time gate, the reverse anchor lookup, and the population scope
  matcher, and the copies disagreed on a self-nested layout and on climbing
  `../…` artifacts (where the fabricated `<ptr>/../…` join could resolve
  into a sibling tree). All four now construct their candidates through one
  shared function; a climbing artifact never joins, and a `.` pointer reads
  exactly as an empty one on every surface.
- **`rename` rewrites prose-only referrers.** Body wiki-links are not edge
  sources, so a hand-authored file carrying `[[old-slug]]` with no
  `## Relationships` row had no incoming edge and the referrer walk left its
  link stale. The rename now also scans section bodies for links resolving
  to the renamed id — the hand-commit folder-mem model is rewritten like
  every engine-written referrer.
- **The sync brief warns about retired-dialect scope patterns.** The
  migration notes reached only the verify report and the `--full` refusal,
  so a binding running only build and sync was never told its scope selects
  nothing. The operative-data block now names each such pattern and offers
  the mechanical rewrite where one exists.
- **`projection advance` no longer demands `--dispositions` for the
  empty-slice first call.** The flag defaults to `{}` — the shape of a first
  advance over an empty presented slice, which exists only to write the
  baseline.

- **A ledger-excluded artifact is no longer recorded as an uncovered
  finding.** The authored-exclusion ledger gated only the report's
  decoration: the rationales rendered right beside a verdict line that still
  counted the same artifacts as uncovered in the findings store (observed as
  "uncovered: 3" over three excluded artifacts). The exclusion now gates the
  recording itself — an excluded artifact raises no finding, a prior open one
  closes on the next verify, and the rationale keeps rendering. Pinned by an
  integration test that fails on the pre-fix recording.
- **The chunker reads frontmatter through the consolidated core.** Its
  hand-rolled scanner recognised only the newline-terminated opening fence,
  so a `---\r\n` document was treated as having no frontmatter: the chunk
  view prepended a second frontmatter block over the first and the entity
  keys vanished. `frontmatter_parts` now wraps `split_frontmatter_core`, both
  delimiter flavours resolve in one place, and a carriage-return regression
  test pins the repair.
- **CLI/MCP parity: `update --from` accepts `relations_unset`.** The
  repair-shaped relation removal MCP's `memstead_update` offers was refused
  at payload parse on the CLI ("unknown field"), so the repair had no CLI
  equivalent. The key now routes to the same engine semantics (refused
  `REPAIR_NOT_NEEDED` on a conformant entity, pointing at
  `memstead relate --remove` for everyday detachment).

- **The sync brief's drifted-anchor recipe now works as written.** The brief
  told the repairing agent to re-declare a drifted anchor without a hash and
  let the next verify backfill it — but a hashless re-declare deliberately
  KEEPS the stored baseline (incremental anchoring depends on that), so the
  advice cleared nothing: on the 0.13.0 release-readiness pass all 18 drifted
  flagship anchors stayed drifted until the real reset was found. The brief
  now states that reset: `anchors_unset` the row and write it fresh in the
  same update call.
- **`publish-crates.sh` retries a failed upload and re-checks liveness between
  attempts.** The 0.13.0 release lost exactly one crate to a transient
  connection reset from crates.io and failed the whole publish job over it.
  Each crate now gets three attempts, and before a retry the script asks the
  registry whether the upload landed server-side despite the client-side
  error — a live version is success, not a duplicate-publish failure.

### Added

- **`projection verify --fail-on-inconclusive`.** A completed run whose
  rollup verdict is `inconclusive` — no readable change signal, an empty
  enumerated scope — can now fail the job itself: exit 6 with the typed
  `PROJECTION_VERIFY_INCONCLUSIVE`, report rendered first, evaluated
  after `--fail-on-findings` so a substantive result outranks a
  blindness report. Opt-in and additive: without the flag an
  inconclusive run keeps its long-standing exit 0, and the exit contract
  stays three-valued — CI branches on 6 and reads `.code` to tell which
  gate fired. Supersedes the verify-in-CI guide's two-step verdict read
  for opted-in callers (operator decision, 2026-08-28, option c of the
  exit-code entry; shipped as the graph-plans pilot).

- **The gates brief: `memstead gates`.** The engine renders the standing
  of every schema-declared `transition_requires_checks` gate: per gated
  type, the closed entities, and the open ones in dependency order
  (topological over the schema's acyclic edges, prerequisites first),
  each with its related-check coverage and the exact unconfirmed
  entities. The related-set enumeration is the same code the write-time
  refusal runs, so the brief can never disagree with the gate. Brief
  family rules apply: shared engine entry point, CLI verb, deliberately
  no MCP tool.

- **Gated transitions: the `transition_requires_checks` constraint.** A
  schema can now declare that a write landing a metadata field at a named
  value requires every entity related via named relationships (incoming or
  outgoing) to carry a fresh confirming check record — derived
  verification state `checked_ok`; stale and failed checks do not confirm.
  Block-tier by default: the unverified transition refuses at write time
  listing each unconfirmed entity with its derived state; a check that
  goes stale after the transition surfaces as a standing violation on the
  health `constraints` axis. Generic by construction (any schema, any enum
  field, any relation set) — the first consumer is the workspace-local
  planning schema's completion rule ("`complete` requires a check record
  on every VERIFIES-linked criterion"). Evaluated in the single shared
  declared-constraints pass; verdicts ride the check ledger, never an
  entity field, so the gate cannot be satisfied by editing the entity.

- **`memstead projection edit` — the general binding-field patch.** The shared
  `pipeline_edit` layer has carried the full author-editable record (patch
  semantics, validate-before-write, refusals-introduced-only) since the
  projection-promotion work, but no CLI command exposed it: `init` and
  `enable` existed, editing a source list or any other binding field did not,
  a gap the projection-pipeline pilots hit and the backlog carried since
  June. `projection edit <binding> --patch '<json>'` closes it: absent fields
  preserved, `null` clears where clearing is legal, a present block replaces
  whole, `version` stays engine-managed, and a patch that would introduce a
  validation refusal writes nothing and names the refusals
  (`PROJECTION_EDIT_REFUSED`). First consumer: giving a binding additional
  sources over sibling trees.

- **Caller-declared identity in provenance and checks (agent-trust plan 15,
  engine core).** Every mutation and check can now record WHO acted — an
  opaque caller-chosen string (an agent name, a session handle), declared per
  session on the engine and recorded immutably beside actor/client/role: as
  an `Identity:` commit trailer on the git-branch backend, an `identity`
  field on the folder changelog and the check ledger. The entity read's
  provenance block and entity history serve it back. The author≠checker
  independence gate now compares identities and nothing else: equal
  identities read `self_checked`, differing ones `confirmed_independent`,
  a missing identity on either side stays `unconfirmable` — the (actor,
  client) transport pair is recorded context and never again a comparator.
  Same trust model as roles: caller-declared, unverified, tamper-evident in
  append-only history. Absence stays legal forever; records predating the
  field stay `unconfirmable`, never backfilled. Declaration on every
  surface: a per-call `identity` parameter on the MCP mutation and check
  tools (both flavours), `--identity` on both binaries and the
  `MEMSTEAD_IDENTITY` environment variable as session defaults (per-call
  wins over flag wins over environment). Over-length values refuse typed
  (`INVALID_IDENTITY`, cap 128 chars); a missing identity is never refused.

### Changed

- **Dependency refresh across the workspace.** The MCP SDK moves to
  rmcp 3.1 (from 2.2): the server now models the 2026-07-28 protocol
  revision, so `tools/list` replies carry the additive
  `resultType`/`ttlMs`/`cacheScope` fields and tool dispatch returns
  the MRTR `CallToolResponse` wrapper internally; the served tool
  surface and every tool's reply body are unchanged. Alongside: gix
  0.87 (the `tree-editor` feature folded into core; `tree-error`
  replaces it in the manifest), reqwest 0.13 (`rustls-tls` split into
  `rustls` + `webpki-roots` + explicit `form`), dirs 6, base64 0.23,
  and a full `cargo update` of the lockfile. CI actions ride along
  (setup-node v7, checkout v6 on the npm publish job, install-action
  current pin).

- **BREAKING (wire): the entity's type is `entity_type` on every read
  surface.** The MCP entity envelope (and with it the CLI's JSON entity,
  export, and changes payloads, which share the renderer) served the field
  as `type` while the wasm `getEntity` has always served the serialized
  Entity's `entity_type` — the same conceptual read under two spellings,
  found the hard way by a reader following the published README example.
  One spelling now: the envelope carries `entity_type`, `memstead status`'s
  per-type counts carry `entity_type`, and the retired `type` key is gone,
  not aliased (a wire-shape test pins its absence). Out of scope by design:
  the frontmatter `type:` key (on-disk storage format, still refused as a
  read-only metadata key under that name), binding-config `type` (the
  source's medium — a different concept), and the playground's compact
  graph dialect (a foreign consumer's contract, retained per its own
  record). Operator decision 2026-08-28; rides this batch with the
  `format` gate below.

- **BREAKING (config): the workspace mem config's `format` is modeled and
  gated.** `<mem>/.memstead/config.json` could carry any `format` value and
  serde silently dropped it — `"format": 99` verified clean and wrote a
  `#verified` baseline. The field is now modeled: absent means version 1
  (the healthy common case), the known published-config versions stay
  readable (a mounted read-mem's cached config parses through the same
  struct), and an unknown value refuses loudly at parse and in
  `check_config`, matching the binding record, `WorkspaceConfig`, and the
  anchors sidecar. Breaking only for a config carrying a value no engine
  ever wrote.

- **Exemplar relations are authored in the mutation vocabulary.** A type's
  `exemplar.relations` entries now take `target:` / `rel_type:` — the same
  keys `memstead_create` accepts — so the served exemplar and the authoring
  YAML finally speak one spelling. The retired `to:` / `type:` keys refuse
  at authoring load (`memstead schema validate`, install) with a rename
  pointer; sealed content — shipped built-ins, installed workspace schemas —
  keeps loading with the old keys translated, so no existing package
  breaks. Executes the convergence rider from the 2026-08-28 ruling
  "a built-in schema version is minted for meaning, never for spelling".

## [0.13.0] - 2026-08-28

### Fixed

- **A quarantined mem can no longer disappear from `status`, and `type --mem`
  names the quarantine.** Two residuals a closing grade filed against the
  quarantine-fallback work. `memstead type --mem <quarantined>` refused
  `UNKNOWN_MEM` with "no mems loaded", phrasing identical to an empty
  workspace, because the loaded roster was tested before any quarantine
  lookup; the arm now consults the engine's own adjudicator and refuses
  `MEM_QUARANTINED` carrying the typed reason and the repair command. And
  `memstead status`, the roster surface the filesystem-workspace `mem list`
  refusal points at, rendered no quarantine at all, so a quarantined mem read
  as a small healthy workspace; both output forms now carry the quarantine
  roster under the same never-behind-an-opt-in rule `health` follows. Both
  pinned by integration tests that fail on the pre-fix binary.

- **`memstead health` markdown form now serves conformance data it gathers.**
  `--include conformance` was accepted, documented at length in `--help`, and
  had no effect on the default markdown rendering: the `--json` form returned a
  populated `findings` array while the human form printed only the six-line
  summary, so an operator diagnosing a mem by eye was told nothing about
  content the engine was holding and reporting. The markdown rendering now
  carries `## Conformance findings` (with an explicit zero when requested and
  clean, so silence never reads as not-served), `## Body observations`,
  `## Constraint violations` (the same gap one include over), and schema
  format defects. Pinned by an integration test on the folder-workspace shape
  the defect was found on.

### Added

- **A gate: an advertised response field must exist in the emitting source.**
  The tool-description lint checked backticked references against a
  hand-maintained allowlist, so adding a token to that list was
  indistinguishable from shipping the field: a description once advertised
  `body_observations` on `memstead_health`, the generated reference carried it,
  and the suite stayed green while no server emitted the key. A new meta-test
  (`every_response_shape_ref_exists_in_emitting_source`, in
  `memstead-mcp/tests/tool_surface.rs`) holds every allowlisted token to
  existence as a bounded identifier or literal in the source of the crates that
  compose responses; its first run caught and removed one stale entry
  (`details.missing_targets`, referenced by nothing and emitted by nothing). It
  is an existence check, not a per-tool emission proof: that stronger gate
  needs a response-coverage harness and stays tracked.

- **A gate: no release path rests on a quota, and no gate reports a failed read
  as a failure.** One exhausted anonymous GitHub quota on one shared address
  produced two findings an hour apart — the first command a stranger runs, and
  the script that verifies the release those strangers are about to get — with a
  third instance recorded in a workflow comment. The two instances were repaired
  earlier in this sweep; a declared-set gate stops the class returning. The
  gate itself (`scripts/check-release-external-deps.py` and its declaration
  `scripts/release-external-deps.json`) lives in the private workspace repo
  that carries this one as a submodule, not here, and every path it names below
  is relative to that repo — so a reader of this repo alone will not find those
  two files, and the scripts under `public/scripts/` are the subjects it covers
  inside this one. Every
  release-path script's external hosts are declared, a script that contacts a
  host it has not declared fails (in every shape twenty-nine grades have found;
  the docstring lists what is known to escape and says plainly that the list is
  not a proof) — through a URL, a network verb, a classified
  command, a process substitution, or a `/dev/tcp` redirect target — a declaration naming a host the script no longer
  contacts fails, and a host marked quota-bound with no declared fallback fails.
  Subjects are DISCOVERED, not read off the declaration, and discovery is a
  CLOSURE: it starts at the release-path roots and adds every script a
  discovered script names, so a helper the adoption leg invokes is a subject
  whether or not anyone listed it. That is how `scripts/pin-wasm.sh` (reaches
  npm) and `scripts/sync-private-locks.sh` entered scope. A `.mjs` or `.py`
  subject, which the gate cannot read statically at all, is in scope
  unconditionally and declares its hosts by hand, because silence about a file
  the check cannot read is the same failure as silence about an undeclared host.
  One predicate decides whether a subject is read as shell (a shell suffix, or
  a shell shebang) and whether it counts as unreadable, so a subject can never
  be discovered and then analyzed for nothing: an unreadable one still has the
  hosts named in its text compared against its declaration, so declaring a file
  does not stop the gate looking at it.
  The second half checks classification: a verification script whose
  read-failure branch renders a disagreement fails, and so does one that renders
  it agreement; only unmeasured passes — in every region shape twenty grades
  have found, which is not the same as every shape shell accepts. A declared fallback may name that third
  state rather than credentials — the anonymous read is the measurement, so
  authenticating it would change what is measured instead of bounding it. Runs
  as its own job in the repo-hygiene lane beside its sibling declared-set gates,
  with a `--self-test` whose fixtures run through the same walk the tree does,
  each pinned to the message it expects, so a rule that stops working fails the
  self-test rather than going red for some other reason.
  **What it does not do:** it reads shell statically, so it cannot prove what a
  script reaches at runtime. A command or a classifier reached through a
  variable, `eval`, or a builtin taking shell source as a string (`trap 'ssh h'
  EXIT`) is outside its reach — the gate reports nothing there rather than
  guessing — and a `.mjs`/`.py` subject's declaration is a human's
  word rather than a reading. A program handed inline to an interpreter is
  still not read, but it is now REPORTED rather than passed: the call must be
  acknowledged in the declaration, with the host it reaches or with none. Its docstring lists what is known to escape, and says
  plainly that the list is what grades have found rather than a proof that
  nothing else does, and that several entries on it are false positives rather
  than misses — the same caveat applies to this entry.
- **Semantic conformance is now a recordable, schema-bound check.** Every schema
  carries two halves: the structural half the write gate validates, and the
  semantic half (each type's `write_rules` / `writing_guidance` prose) that no
  validator reads. A conformance judgment ("does this entity satisfy its type's
  prose") can now be recorded and its freshness computed without another LLM
  call: `memstead_check` and `memstead check` accept `kind`
  (`verification` | `conformance`; omitted stays exactly today's behaviour, and
  pre-kind ledger lines read as `verification` with no migration). A
  `conformance` record carries the mem's schema pin, stamped by the engine at
  record time and never caller-supplied, and derives stale when the entity's
  content hash moves OR the pin changes; `verification` staleness stays
  hash-only. State derives per (entity, kind) — the kinds never supersede each
  other. The entity provenance block serves `conformance_state` /
  `last_conformance_check` beside the existing fields, the health `checks`
  include serves per-kind counts (JSON and markdown), an unknown kind refuses
  `INVALID_CHECK_KIND` naming the closed vocabulary, and the `/tidy` skill
  documents the conformance pass (worklist from health, judgment against the
  type's schema prose, verdict recorded with the judging model in the method
  note). Verdicts are advisory: nothing gates a write or a read on conformance
  state.

- **Every clean verdict now declares the axes it answers for, and a gate keeps
  it that way.** A sweep found eight instances of one shape: a surface reporting
  clean over state it never examined. The fixes landed one by one; this closes
  the class. A workspace axis vocabulary (the health include keys plus
  `projection` and `mounts`) and per-consumer registries now declare, for every
  CLI subcommand and every MCP tool, either the axes its verdict examined, with
  a stated reason per excluded axis, or why the surface emits no verdict at all
  (`memstead check` stands declared outside the rule: its verdict belongs to the
  caller). Gate tests walk the live clap tree and both MCP tool routers, so a
  new surface fails until it declares and a new axis fails every declaration
  that has not met it. The declaration also rides the output: `health`,
  `status`, `overview`, `workspace dump`, `verify-anchors`, and
  `projection verify` carry a compact `verdict_coverage` line
  (`examined=...; not_examined=...`) in their JSON, markdown, or frontmatter, so
  a reader sees which axes a verdict covers without reading the source.

- **A cross-mem edge whose grant was revoked is now reported, and fails a strict
  run.** Cross-mem links are default-deny and gated on write. Revoke the grant
  afterwards and every edge written under it stayed exactly where it was, loaded
  without comment and exited zero under `--strict`: the workspace's own policy
  file had stopped describing its graph and no surface noticed. Grants were
  policed against the mem roster (delete refuses, rename re-keys) and never
  against the edge set.

  `health --include integrity` now reports `CROSS_MEM_EDGE_UNGRANTED` on the
  consistency axis, naming the referrer, the target, and that the cause is an
  absent grant rather than a missing target, and `--strict` refuses while any
  remain. `memstead workspace revoke-cross-link` names the edges the revocation
  orphans at the moment it happens, rather than leaving them to be discovered on
  a later gate run.

  Never a load refusal and never a quarantine: a policy edit must not take a mem
  offline, because the recovery would need the very links the refusal blocks.
  Revocation is not refused and needs no force flag, it deletes no edges, and
  removing an orphaned edge still needs no grant — so the reported condition is
  always resolvable. The check calls the same resolver the write gate calls,
  including the create-rule default union, so an edge permitted only through
  that union is not reported.

### Changed

- **BREAKING (wire): one spelling for an edge on every input, matching the
  outputs.** The same edge was spelled four ways depending on which door you
  came through, and one surface spoke two of them. `memstead_create`'s
  `relations` and `memstead_update`'s `declare_relations` took `{to, type}`;
  `memstead_relate` entries took `{from, to, type}`; `memstead_update`'s
  `relations_unset` already took `{rel_type, target}`; the CLI batch payloads
  and the private HTTP layer each added their own variant. Outputs were already
  consistent under a rule, so the inputs adopt it rather than the reverse: the
  type is `rel_type` everywhere, both ends are `from`/`to` where both are
  given, and the far end is `target` where the near end is implied by the call.
  So `memstead_create` / `declare_relations` now take `{target, rel_type}`,
  `memstead_relate` takes `{from, to, rel_type}`, and the CLI's
  `--relation REL_TYPE:target-id` joins the same pair. **No alias:** the old
  names are refused, not accepted as synonyms — an alias is the cheap migration
  that makes the defect permanent by keeping both spellings alive in examples,
  transcripts and agent memory. The wire-shape tests that pinned the old
  asymmetry are updated, and a new pin asserts the retired spellings refuse.

- **BREAKING (wire): every mutation's `commit_sha` is now `write_id`, and it is
  no longer documented as a change cursor.** The field was named for git on
  backends that have none: a folder or in-memory mem returns a synthetic opaque
  token, and every tool description glossed it as "per-mem git; gitdir via
  `memstead_health include_config=true`" while the gitdir lookup errors for that
  storage kind and the health projection omits the field, so the pointer
  resolved to nothing on exactly the workspace shape `memstead quickstart`
  produces. The field is renamed rather than removed: it must exist on
  git-branch responses, and omitting it elsewhere would make the response shape
  depend on the backend. `memstead_mem_create`'s `seed_commit_sha` becomes
  `seed_write_id` on the same grounds. The git-branch backend's value is
  unchanged — still the commit SHA of the commit that write produced.
  Consumers reading the old key must rename; there is no alias.
- **The mutation token is no longer advertised as a polling cursor, on any
  backend.** `memstead_changes_since` takes a backend-specific cursor and a
  `write_id` was never one of them on a folder mem: the folder cursor is an
  RFC3339 timestamp and the token is minted from a nanosecond clock as
  fixed-width hex, so it sorts below every ledger timestamp and passing it back
  silently replayed the entire history instead of a delta, with no error. The
  tool description, the CLI `--since` help, the MCP parameter description, the
  server instructions, the `INVALID_CURSOR` message and the folder-mem
  provenance warning now each name the value that IS a cursor: the `head` a
  prior call returned on a git-branch mem, the `ts` of the last ledger entry on
  a folder mem (empty for a first sync; a folder mem returns no `head`).
- **`memstead type` says when the schema it prints is not the workspace's own.**
  Its schema resolution had three silent fallbacks to the engine built-in
  default: no workspace at all, no writable mem loaded, and a resolved mem
  carrying no schema entry. The second is what a **quarantined** mem produces,
  so a workspace whose only mem the engine had correctly refused to load got
  the default schema's name, version and entire type catalogue printed over it
  with no mention of the quarantine — a loud, correct refusal turned into a
  quiet wrong answer three surfaces later. Each fallback now states its own
  condition above the catalogue, and the quarantine case carries the engine's
  own typed reason and repair command rather than restating them. `--json`
  gains a `fallback` field (`code` plus `detail`) on both the success and the
  refusal envelopes, `null` whenever the answer is genuinely the mem's own — a
  stable shape, so branch on the value rather than on the key's presence. The
  refusal arm carries it too: without that, a user whose own schema declares the
  type is told it does not exist, attributed to a schema that is not theirs.
  The cold-start probe outside a workspace is
  deliberately unchanged and silent: there the built-in default IS the answer,
  and a warning on the healthy path teaches readers to ignore warnings.
- **`memstead link` is retired; `memstead install` is the one verb.** Both
  fetched the same archive from the same registry URL and, since the pointer-join
  fix, both landed it in the same mount roster — two names for one act, which is
  what this campaign exists to remove. `install` keeps the name because it is the
  one a newcomer types, and because `install` / `uninstall` is the honest verb
  pair. **`memstead link <scope>/<name>` is gone; use `memstead install
  <scope>/<name>`.**

  The rename is the smaller half. `install` booted the mem-repo-only engine and
  refused a folder-shaped workspace with `UNSUPPORTED_WORKSPACE_SHAPE`, so the
  shape `memstead quickstart` produces had **no working way to attach a
  published mem at all**: `install` refused it and `link` wrote into a void.
  `install` now boots the shape-agnostic engine, which is correct on its own
  terms — a read-mem attaches to the workspace mount roster, and every workspace
  shape carries one. `memstead init`'s next-steps block points at `install`
  accordingly.
- **A binding's scope patterns resolve against its source's pointer, and a
  partial enumeration stops being reported as a percentage.** The facet walk
  honoured the source pointer for the walk and then matched every candidate by
  its *workspace*-relative path, with no join. The two readings coincide only
  for an empty pointer — the shape the scaffolder writes and the only shape the
  enumeration test covered — so under a real pointer a prefix-anchored pattern
  or a bare literal matched nothing, a `**`-prefixed one matched regardless,
  and a scope mixing the two produced a silently truncated denominator that
  coverage, verify sampling, refinement, the exclusion gate and the change
  cursor all computed over. Scope is now source-relative in both the mtime walk
  and the git strategy, which is the convention the anchor artifact decision
  already ratified and the one the rendered brief teaches. Ingest-level
  `deny_paths` stay workspace-relative, deliberately: an ingest deny spans every
  source in a binding, so it has no single pointer to be relative to.

  Three silent degradations went with it. A malformed scope pattern used to
  take the whole glob set with it — one bad allow emptied the enumeration, one
  bad deny disabled every deny — so `memstead projection init` and every other
  binding write now refuse a scope pattern that will not compile, naming it,
  and the enumerator reports rather than drops what it skipped. A partial
  enumeration now reports counts with no percentage and names the patterns that
  were skipped, instead of reducing a truncated set to a ratio. And the deny
  oracle behind `memstead projection check-path` shared a glob library with the
  enumeration but not the two rules that extend it (a literal-base
  directory-prefix block and a malformed-entry fallback), so a path could be
  denied at the hook and still counted in the denominator; one resolver now
  answers both.

  `projection verify --full` refuses a facet whose enumeration is
  known-incomplete rather than reporting complete coverage over it, and its
  empty-walk remedy text now names the retired dialect as the cause where that
  is the cause, instead of telling an author to check patterns that do select
  artifacts. **Existing bindings with prefixed scope patterns must be rewritten
  relative to their source pointer**; the fidelity report names every pattern
  still in the old dialect, whether or not the walk came up empty.
- **`memstead link` attaches a registry mem through the engine, on any workspace
  layout.** It used to walk for the workspace root itself and then read
  `.memstead/config.json` from that root, which only exists in the collapsed
  single-mem layout `memstead init` produces; every repo-overlapping, multi-mem
  and mem-repo workspace refused with `WORKSPACE_CONFIG_READ_FAILED`. The
  command now owns no layout knowledge at all: it boots the engine, which
  resolves whatever shape it is standing in, and hands the fetched archive to
  the same cache-plus-mount path `memstead install <scope>/<name>` uses. The
  attachment lands in the mount roster (`.memstead/state/mounts.json`), so what
  `link` records is what the next boot mounts, and a re-link refreshes it. The
  old success was also inert: the reference went into a `deps` list in
  `.memstead/config.json` that no engine path read, and the archive into a
  workspace-local cache whose only resolver had no callers. Both are gone.
  `deps` is now a hard tombstone in config validation (`LEGACY_FIELD_PRESENT`),
  pointing at `memstead link` / `memstead install`, and the dead Tier 3
  cache resolver is removed. `link` is a mem-repo-feature command now, like
  `install` and `uninstall`; the lean `--no-default-features` build no longer
  carries it.
- **A workspace state write no longer republishes a stale roster over a sibling
  process's registration.** `Engine::persist_state` serialized its cached mount
  list wholesale, so a long-lived process (the MCP server) silently dropped
  every mount another process had registered since that cache was taken: run
  `memstead link` or `memstead install` beside a running server and the
  attachment vanished at the server's next state write, with no warning. The
  write is now a three-way merge against the roster this engine last read or
  wrote, committed through a compare-and-set on `state/mounts.json` (the same
  lockfile shape the folder backend's config compare-and-set uses) with a
  bounded retry, so a mount the writer never touched keeps whatever the file
  says and a mount the writer removed still goes. This is the condition the
  mem-config writers already close by re-reading, reaching the one writer that
  fix did not cover. Quarantined mems are now part of what a state write
  publishes, so a quarantined mount's retained record survives instead of being
  dropped from the file.
- **`DANGLING_LINK` split into the three conditions it was fusing.** One code
  covered a body link whose target has no file, a body link to a written
  entity that the referrer does not relate to, and a relationship row naming
  an entity absent from the store. The three have three different repairs, and
  two of them were not separable from the payload at all: a reader had to
  notice whether `section` was null and guess. `dangling_links` entries now
  carry `kind`, and the consistency axis emits
  `DANGLING_LINK_TARGET_MISSING`, `DANGLING_LINK_NOT_RELATED` or
  `DANGLING_RELATION_TARGET_MISSING` with a `repair` detail. The health strict
  gate refuses on all three, so the split does not widen what passes.

  Breaking for anything that pinned the literal `DANGLING_LINK`: no surface
  emits it any more.

- **Every configured mount appears on every surface that lists mounts.** A
  mount that could not serve was either missing from a roster or present on it
  looking healthy, depending on how each surface built its list. Nine call
  sites reached for a query whose contract is "mems WITH config" while wanting
  to enumerate mounts, so a folder mount whose directory is gone was invisible
  to all of them. `workspace dump`, `mem list`, the changes path, the publish
  path and the export paths now ask for every mount, with config-derived
  fields absent rather than the mount absent.

  `workspace dump` carries a per-mem `serving` block naming why a mount serves
  nothing, and its wire version moves `workspace-dump/v0` → `v1`. The change is
  additive by the letter of the versioning rule, but the MEMBERSHIP of the
  `mems` array changed, and a consumer that assumed every row carries a schema
  pin is broken by that just as surely.

  A folder or archive mount whose storage is gone now quarantines rather than
  serving an empty graph, which ends an incoherence: the same broken mount used
  to quarantine or serve empty depending on whether the mounts file happened to
  carry a schema assertion, a detail unrelated to the breakage. `mem list`
  renders the quarantine roster in both output forms, so quarantine does not
  become a second way to disappear. A present-but-empty mem still only warns.

  Git-branch mounts are deliberately not included: a missing ref is also the
  normal state of a mem never pushed or never cloned, and quarantining it
  strands push, fetch and pull behind the condition they repair.

- **`status` and the change record answer for what they actually examined.**
  Three surfaces stated facts they had not established, and each is now
  either established or declared unestablished.

  A folder mem's drift cursor is its own change ledger, which only the engine
  writes, so an edit made to its files by anything else advanced nothing: the
  engine kept serving pre-edit content and `changes_since` reported the edit
  as never having happened. The cursor stays cheap (a directory walk before
  every operation would change the cost profile of the whole backend), and
  the engine now SAYS it cannot detect such edits, as the health warning
  `OUT_OF_BAND_EDITS_UNDETECTED`. `health --include ledger` reconciles the
  ledger against the files on demand, naming a ledger line with no file
  separately from a file with no ledger line, and writes nothing: tidying the
  ledger would fabricate provenance for a change the engine cannot attribute.
  Git-branch mems gain neither, because their change set is a real two-tree
  diff and the divergence cannot arise there.

  `memstead status` names the subject its verdict answers for, and a
  workspace with no projection bindings reports `nothing-declared` instead of
  `clean` — the old verdict read as a general all-clear over a workspace it
  never looked at. It also names every mem whose durability it could not
  establish, without claiming debt it did not observe.

  Every mutation response carries `durability_basis` beside `durable`, so a
  caller can tell an answer established from a real commit from one read off
  the mount kind. The marker itself is unchanged: removing it would move the
  same guess into every caller.

  `ENGINE_VERSION_SKEW` is now a semver comparison carrying a direction
  (whether the mem was last written by a newer or an older binary). The old
  rule was raw string inequality, so every rebuild between releases read as
  skew, which on any workspace built from source was the common case and
  drowned the real signal. It also fires at write time against the stored
  stamp, not at boot only: boot-only detection meant the first mutation both
  revealed the skew and, by restamping, hid it. Never fatal and never a
  refusal, so a deliberate downgrade still works.

- **A long-lived server can no longer write its boot-time config over a
  sibling's work.** Each mem's config was read once at boot and held for the
  life of the process, which for an MCP server is days. Eight operations cloned
  that cached struct, set one field, and wrote the whole thing back, so anything
  another process had changed in between was gone. The reload-before-operation
  invariant did not help: the staleness probe watches the entity branch on a
  git-branch mem and the change log on a folder mem, and a config-only write
  advances neither.

  All eight now go through one writer that reads the config the backend HAS,
  changes the one field on it, and writes that back. A field a call did not set
  cannot be reverted by it, because the call never had an opinion about it. The
  folder backend's write, which had no compare-and-set and no history to recover
  from, now re-reads before writing and re-applies onto whatever is there.

  When the stored config had moved on since the engine last read it, the
  operation says so on its own response as `CONFIG_WRITE_INTERVENED`, naming the
  fields the other writer had changed. Nothing is refused: the write lands on
  top of theirs. A single-writer workspace never sees the warning.

  The eighth writer is why the damage looked spontaneous: the mutation version
  stamp rides ordinary create, update, relate, rename and delete, so an operator
  saw a config field vanish during an innocuous entity write with no lifecycle
  call in sight. It is covered by the same guarantee and stays exactly as
  dormant as before.

- **An unterminated code fence can no longer swallow the rest of an entity in
  silence.** A fence opened and never closed runs to end of text in CommonMark,
  so every section heading after it was masked and absorbed into the opening
  section's body. The sections then read as empty, the entity read as healthy,
  and the next write appended the closing fence AFTER the absorbed bytes,
  sealing them inside a legitimately fenced block where nothing could tell them
  from prose the author meant to fence.

  Three changes close it. `UNTERMINATED_FENCE` refuses caller-supplied section
  content that would hide a following delimiter. The health conformance axis
  reports an entity already in that state, naming the absorbing section and the
  declared sections buried inside it, and every entity read carries
  `_unread_sections` beside them, so a section that reads as empty because a
  fence swallowed it is never mistaken for one the author left blank.
  `UNTERMINATED_FENCE_IN_STORED_BODY` refuses a write that would freeze the
  absorption; replacing the absorbing section in the same call is the way out,
  so the condition stays recoverable through the engine. Export and archive
  packaging decline the affected entity rather than baking the freeze into a
  `.mem` that would read as clean wherever it is installed.

  Heading recognition is unchanged and nothing is auto-repaired: guessing where
  an author meant to close a fence would rewrite their content. The oracle is
  the markdown referee's existing sentinel probe, not a second fence model.

- **An entity body that carries content its type does not declare is now
  visible as exactly that.** Write an entity by hand with a heading the schema
  does not declare, or a frontmatter key the type does not carry, and the engine
  said nothing. Sometimes it was right and the content survived; sometimes the
  content was gone on the next write. The reader could not tell which case they
  were in, and the engine did not distinguish them either.

  The health conformance axis gains BODY OBSERVATIONS, beside its findings and
  never among them: an undeclared heading absorbed into the catch-all, a heading
  repeated so that later bodies were not kept, and a frontmatter key the next
  write drops. Each states whether the content SURVIVES, which is the
  distinction that was missing. None of them marks an entity unconformant:
  absorbing an undeclared heading is the catch-all working as designed, and
  reporting it as a violation would fail every mem that uses the feature.

  What the axis could see before was a tautology. It linted the parsed section
  keys, which come out of the parser and are declared by construction, so every
  heading a file actually carried was invisible to it. The observations read
  what the FILE carried instead.

  **The engine also stopped handing out a value it would not accept back.** The
  catch-all re-emits absorbed content under its original heading line, so an
  agent that read an entity and wrote that section back in replace mode was
  refused its own value with `SECTION_CONTENT_INVALID`. Inside the catch-all
  only, an undeclared heading is now accepted, because the reparse absorbs it
  straight back rather than forking the entity. A DECLARED heading there still
  refuses, because that one really would fork, and every other section is
  unchanged.

  Its exact complement is a new refusal, `EMPTY_UNDECLARED_HEADING`: an
  undeclared heading with NO body under it is rejected at the write, because the
  catch-all skips empty content and the write would drop it silently. Content
  under the heading survives and is accepted; nothing under it does not and is
  refused. A write against an entity whose stored body already carries absorbed
  content, where the caller introduces none, is not affected.

- **An anchor resolution figure never renders without the population it
  covers, and two checks keep it that way.** A resolution percentage is read by
  gates and by people as health. Every finding this campaign's anchor bundle
  fixed made that percentage mean less than a reader assumes, and not one made
  it wrong in a way anyone could see: the figure was correct over whatever
  happened to be in the sidecar.

  Every surface reporting a figure now states what it was computed over and how
  much of it could not be adjudicated, and the figure and its statement render
  as ONE unit, so a compact or budget-reduced rendering cannot carry the number
  and drop the caveat. Rows the axis could not adjudicate (unobserved, spans
  never checked against their artifact, an entity end nobody reconciled) make
  the verdict inconclusive rather than clean, through the blind-spot mechanism
  that already existed. Exclusions deliberately do not: an out-of-scope or
  other-binding anchor is a complete, correct answer about a row this binding
  does not answer for, and treating it as an unknown would be the same collapse
  this release repairs elsewhere.

  The standalone anchor surface and the health axis stop collapsing two
  conditions into one bucket. An artifact that is GONE is a measured failure; an
  anchor the pass could not observe at all is the absence of a measurement, and
  the repairs differ. They now have their own counts, on the surface a reader
  reaches without a binding in hand.

  Two permanent checks in the repo-hygiene lane, running without anyone choosing
  to run them: one fails on a rendering that shows a resolution count without
  saying what it covered, or on a rendering site nobody declared, so a NEW
  surface starts red rather than starting the cycle again; the other derives the
  anchor-state vocabulary from the enum and fails until a written-down list is
  edited, because adding a state compiles once its match arms are supplied and
  reaches a fully green suite otherwise.

- **An anchors-only update no longer demands a compare-and-swap token for a
  value it cannot move.** Anchors live in a sidecar outside the entity's
  content hash, by deliberate and documented design, so an update that touches
  only anchors cannot change the hash it was being asked to present. Both
  surfaces required one anyway, which cost a read or dry-run roundtrip per
  entity and fell on exactly the backfill flows the anchor dialect exists to
  make attractive.

  `expected_hash` is now optional on `memstead_update` and `--expected-hash`
  optional on `memstead update`, for an anchors-only payload. Any update that
  changes content still requires it and still refuses a mismatch; a payload
  naming neither anchors nor content is still an empty update, with the
  recognised-key list that refusal carries now naming `anchors` and
  `anchors_unset`, which the guard had always checked.

  The requirement is enforced at the surfaces from ONE engine-side predicate,
  so a caller cannot find a write accepted on MCP and refused on the CLI. The
  engine core is unchanged: it has always checked the token only when a caller
  supplies one, and this restores that posture at the edges rather than
  inventing a new rule.

- **A span anchor could be born pointing at lines a file does not have, and a
  re-pin could lose its drift baseline without saying so.** The read path
  handled spans; the write path accepted almost anything. It checked the
  artifact's BASE path, truncating the reference at the first locator
  separator, so the span itself was never looked at.

  A `span` locator that can never address anything is now refused at write
  (`INVALID_ANCHOR`): an empty locator, and a line range that contradicts
  itself (`L0`, `L9-L2`, half a range). Where the caller supplied the content,
  a range beyond the artifact's end refuses too. Where the write path holds no
  content it does not read the source to find out, and the row records that its
  span is unverified instead, so no later surface reports it as adjudicated. A
  reference with no locator addresses the whole file and stays legal, which is
  what a span's hash covers anyway.

  A re-pin that omits `hash` now keeps the baseline already stored. It used to
  drop it, and the next verify's backfill then re-established one silently, so
  drift became unfalsifiable with nothing recording that the history had been
  lost. Supplying a hash still replaces it, and unsetting the row before
  writing it fresh is the explicit way to clear it. Every hash now records
  whether an author pinned it or the backfill inferred it, and the fidelity
  report counts both the unverified spans and the inferred baselines.

  A payload naming one `(artifact, grain, class)` triple twice is refused
  rather than collapsed to its last occurrence: that triple is the sidecar's
  merge identity, so the earlier rows used to disappear and the caller was
  never told. The merge identity itself is unchanged, so the same artifact at
  file grain and at span grain is still two rows.

- **An anchor is an edge with two ends, and the engine checked one of them.** A
  mem whose entity files were gone, but whose sidecar still named them, verified
  clean at a hundred percent: every row resolved against a source that was fine,
  and nothing asked whether the entity end still existed. Coverage counted the
  artifact as covered for the vanished entity, findings named nonexistent ids,
  and the prune pass could propose deleting an entity that was already gone.

  A row whose entity the mem no longer holds is now reported as dangling, on the
  binding report, the standalone anchor surface and health alike, named rather
  than counted. It is its own condition, not a fifth anchor state: the four
  describe the artifact end, and a vanished entity says nothing about the
  source, so folding it into `orphaned` would name the opposite repair. Nothing
  is deleted or rewritten, because the row is the only remaining trace that
  something wrote the mem from outside the engine.

  The check reads an absence from the loaded graph, which is evidence only when
  the graph holds everything the mem has. A mem that is not mounted, is
  quarantined, has not run its lazy load, or carries a file that failed to parse
  is reported as unreconciled instead, with the reason. Every one of those would
  otherwise have turned the mem's whole sidecar into false dangling rows, and a
  zero over an entity end nobody examined reads as health.

- **A binding's fidelity report answers for that binding's anchors.** The anchor
  axis had no notion of the population it covered, so it covered everything in
  the destination mem: a binding's report scored anchors another binding wrote,
  and anchors pointing at artifacts its own scope excludes, and narrowing a
  binding's scope until it matched nothing left its anchors still scoring. Three
  separately reported problems were this one defect. The report, the findings
  pass and the prune proposal now answer for one binding's population;
  provenance decides membership where an anchor records it, the binding's
  declared scope decides where it does not.

  Excluded anchors are named in the report with the reason, never deleted,
  rewritten or silently dropped, and an excluded anchor can no longer raise a
  finding against a binding that did not write it. The report states what its
  denominator counted, giving the distinct-artifact count beside the row count
  so several rows on one artifact cannot read as several artifacts, and says so
  when anchors recording no producing binding are included by the
  pre-provenance fallback. That fallback is deliberate: filtering on the field
  strictly would empty the axis for every mem written before it existed, and an
  empty report reads as success.

- **memstead.ai's playground derives its live session graph from the engine's
  shared topology.** The server behind the playground carried its own
  coordinate-free projection, written when reaching the engine's types meant
  dragging a git library in; `Engine::mem_topology` now lives in the engine
  core that server already depends on, so the re-derivation is gone and what
  remains adapts the shared projection to the wire shape the browser already
  consumes. Nothing in the shipped binary changes. Two behaviours do: an entity
  the community partition never assigned is no longer presented as a member of
  the first cluster, and the per-response community index now ranks the
  clusters present in the projected mem rather than every cluster in the
  workspace.

- **The frontmatter delimiter contract has one implementation.** The tolerant
  split, the borrowing peek and the strict validator each carried their own
  copy of the same ten lines of offset arithmetic, held in step only by a
  differential property test, and the byte-order-mark was stripped in four
  places under three different conventions (one of which had already lost a
  marked file's entire frontmatter). All three are now thin wrappers over
  `split_frontmatter_core`, which strips the mark once and returns borrowed
  slices; the wrappers differ only in what they do with a missing or unclosed
  block, which is the only thing that ever differed. Behaviour is unchanged and
  was proved so: the pre-consolidation implementations were kept alongside the
  core and compared over 12,017 cases (the generated adversarial space plus the
  committed corpus) before being removed. The differential property retired
  with the duplication it existed to hold in step; the corpus replay stays, now
  exercising the core.

  One behaviour did move, and it is a latent inconsistency the consolidation
  exposed rather than a regression: archive validation used to strip the mark
  before handing bytes to the parser, so a marked file inside an archive was
  content-hashed without its mark while the same file read locally was hashed
  with it. Both paths now hash the bytes as they arrived, so the two agree.
- **The MCP tool descriptions are text files, not string literals.** Every
  agent that touches Memstead reads them before it does anything else, which
  makes them the product's most-read prose; as single-line literals inside a
  17,000-line source file they were diffable only as multi-thousand-character
  one-line changes, and no prose checker reached them, because the vocabulary
  lint walks `.md` and `.mdx`. All 32 descriptions across both servers, plus
  both servers' session-start instruction strings, now live under
  `crates/memstead-mcp/descriptions/` and are compiled in with `include_str!`.
  The served bytes are unchanged. rmcp's `#[tool(description = ...)]` accepts
  a string literal and nothing else, so the attribute carries no description
  and a router wrapper stamps each one in; every consumer reaches the router
  through that wrapper.

### Fixed
- **Folder-workspace CLI mutations carry `write_id` in `--json`.** The
  standing reason the token exists on every mutation response is that
  omitting it anywhere would make the response shape depend on the backend —
  and the CLI's folder arms of `create`, `update`, `rename` and `delete` did
  exactly that while the MCP filesystem flavour and the CLI's own `relate`
  and `conflicts` returned it. All four now carry it; a parity test pins the
  field non-empty across the four operations on a quickstart workspace.
- **The commit-less flavour stops promising commits.** The lean
  `memstead_rename` description claimed referrers are rewritten "in one
  per-mem commit" on a substrate that keeps a change ledger and no commits;
  the `memstead_mem_delete` description and the CLI's `mem delete` help said
  "no per-mem commit" without saying for which backend. A new guard walks
  every lean description and refuses any sentence asserting a commit that
  neither negates it nor names the mem-repo flavour as its subject — the
  four `write_id` guards key on the token and were blind to a bare commit
  claim.
- **The lean entity read injects `_hash` only into a document that starts
  with frontmatter.** It previously inserted at the first `---` found
  anywhere, which on a frontmatter-less rendering would have landed the
  field inside body text at the first thematic break or fence; the full
  flavour's starts-with shape is now used on both.
- **A folder mem's change feed refuses a non-timestamp cursor instead of
  silently replaying the whole history.** The folder ledger's cursor is an
  RFC3339 timestamp compared lexically, and a mutation's `write_id` —
  fixed-width hex minted from a nanosecond clock — sorts below every
  timestamp, so passing it back as `since` returned the entire history with
  no error. Now any `since` that is neither empty, nor the empty-tree
  sentinel, nor RFC3339-parseable refuses with the existing `INVALID_CURSOR`
  code, on both the unified engine (MCP full flavour and CLI) and the lean
  filesystem server; the message names the value that IS a cursor. The lean
  server additionally honours the empty-tree sentinel as "from the
  beginning" — before, its hex sorted above every timestamp and silently
  returned an empty window. Callers passing a real timestamp, an empty
  string, or the sentinel are unaffected; a previously-accepted garbage
  cursor now refuses instead of answering wrongly.
- **`INVALID_FIELD_VALUE` and `SECTION_CONTENT_INVALID` are named where the
  schema-conformance vocabulary is listed.** Both are codes the engine can
  produce, and both were missing from the recovery-code lists agents read: an
  agent hitting either had no entry telling it the refusal carries a recovery
  payload. `INVALID_FIELD_VALUE` joins its siblings in the server
  instructions, the `create` and `update` descriptions and both dry-run
  descriptions; `SECTION_CONTENT_INVALID` joins the instructions and the same
  two descriptions. The `create` and `update` descriptions sit against a hard 2048-byte
  cap, so each dropped two repetitions of a cross-reference it made three
  times rather than raising the cap, and each still points at the server
  instructions once.
- **The server instructions no longer advertise five error codes nothing can
  produce.** `MEM_NOT_WRITABLE`, `MEM_BRANCH_MISSING`, `VCS_ERROR`,
  `EXPORT_ERROR` and `WORKSPACE_SCHEMAS_ERROR` were listed in the instruction
  string's error-code enumeration with no construction site anywhere in the
  workspace and no entry in the generated Error Code Index, so an agent was
  told to expect refusals that cannot arrive. `READ_ONLY_FIELD` and
  `SECTION_NOT_UPDATABLE` were the mirror defect: both carry a `details`
  recovery payload and neither was in the recovery-payload list. All of it is
  now gated mechanically rather than by a hand-maintained list. Five checks,
  all derived from the same scan the Error Code Index is built from: the
  instructions may name no code the workspace cannot construct; the canonical
  recovery-payload list may omit no schema-conformance code the engine can
  return; no such code may go unnamed in the MCP prose entirely; no per-tool
  excerpt may name an impossible code; and every per-tool excerpt carries the
  elision marker that declares it an excerpt rather than a complete set. The
  hand-maintained list is what missed `INVALID_FIELD_VALUE` in the first
  place, and it is now held to the first of those rules too.
- **Transport and diff act on the branch the mount declares.** `memstead
  push` and `memstead pull` used to reconstruct their refs from the mem's
  name, so a mem whose declared branch sits under a namespace
  (`refs/heads/team/engine` for mem `engine`) could not be pushed or
  pulled at all — the error named a ref the engine invented, and pull
  blamed the remote for not carrying the mem. Both now derive every ref
  (local, remote-tracking, and the pre-transfer validation ref) from the
  mount's declared branch; the bare `HEAD` shorthand in `memstead diff`
  and a `HEAD`-based `since` in `memstead changes` re-anchor on it too.
  Flat workspaces, where branch and mem name coincide, behave exactly as
  before. The pre-push schema gate additionally stops passing when it
  could not run: validating a ref that does not resolve now refuses
  naming the declared branch instead of silently skipping validation and
  pushing anyway.
- **`release-verify.sh` tells "the channel is wrong" from "I could not
  look".** On the 0.12.0 release an exhausted anonymous REST quota made the
  script render two correctly-serving channels as red, because every one of
  its eight HTTP channel reads classified any failed read as a
  disagreement. Each read now has a third state: a channel whose read
  failed reports as UNMEASURED, naming the cause drawn from the response
  itself (HTTP status, or the rate limit with its reset time), rides the
  report-only exit code, and the verdict line stops claiming "every channel
  serves" when channels went unread. The pre-flight probe now fails on the
  response shapes the channel reads fail on (a rate-limited 403 used to
  pass it), an unresolvable target is a named skip instead of a red run,
  and a mistyped flag is fatal instead of sharing the exit code the CI
  wrapper renders as a green "everything serves" notice. The reads stay
  anonymous by decision: the script measures what a stranger receives.
- **The one-line installer no longer depends on GitHub's anonymous REST
  quota (cold-start finding, major).** `install.sh` resolved "latest" via
  `api.github.com`, so on an address that had spent the 60-per-hour
  anonymous budget (an office, a campus, a CI runner) the entry page's
  first command failed with a bare 403. Resolution now follows the
  release host's own redirect (`/releases/latest` → `/releases/tag/<tag>`),
  which is not quota-bound; no code path contacts the REST API and no
  request is authenticated. A genuinely failed resolution now names the
  probable cause and the `--version <tag>` / `MEMSTEAD_VERSION` escape and
  exits non-zero. Riding along: a failed child-installer download is no
  longer masked by the `curl | sh` pipe (the script downloads first, runs
  second), and a fixture suite with a faked rate-limited API pins all of
  it in the ordinary test run.

## [0.12.0] - 2026-08-24

### Changed
- **Every surface that teaches an install now states the restart wall
  (sealed-gate finding F7).** A running agent session does not attach an
  MCP server added while it runs, and picks up a freshly installed
  plugin's skills only after `/reload-plugins` or a restart. Neither is a
  Memstead defect and neither was stated where the install is taught, so
  the documented next step (`/setup` right after installing) answered
  `Unknown skill`. The README, the plugin README and marketplace entry,
  `install.sh`, both published crate readmes, the setup skill,
  `quickstart --help`, the docs-site getting-started guide and the skills
  page each now carry the disclosure that applies to what they teach, in
  one shared phrasing, and `scripts/check-restart-disclosure.sh` (wired
  into `run-tests.sh`) fails the suite when a surface it holds loses its
  sentence. It holds every file that quotes an install command, plus a
  named few that teach without quoting one. The README and
  getting-started additionally name the non-interactive path for a
  session that cannot restart: wire it before launch (`quickstart` writes
  `.mcp.json` first; `--mcp-config` and `--plugin-dir` load both at
  startup).

### Fixed
- **`export --format mem` and bare `publish` work on every workspace
  `quickstart` and `init` produce (sealed-gate finding F6).** The
  archive assembly resolved the mem's `.memstead/config.json` against
  the WORKSPACE root, which only coincides with the mem folder in the
  legacy single-mem layout, so the README's own sharing example failed
  on the front door's output with `ARCHIVE_ASSEMBLY_FAILED`. Both
  callers now export through the engine, which reads whatever layout it
  booted (the mount roster locates the mem folder and its config), so
  the typed refusals stay backend-symmetric; the legacy folder assembly
  remains only as bare publish's fallback where no engine boots. The
  full quickstart → export → install round trip is pinned in the suite.
- **A relationship row's target never crosses a line (fuzz finding,
  long tier, CI dispatch).** The row pattern captured `[[…]]` across
  newlines, but a generated multi-line token re-enters the mask with
  different structure (a following dash-plus-tab line reads as
  list-item indented code and swallows the closing `]]`), so such a row
  silently vanished one round later. A row is a line: targets spanning
  newlines, which can never exist as entity files, are consistently not
  relationships in any round. Triggering input pinned in the shared
  corpus.
- **Lenient wiki-link decoration stripping runs to a fixpoint (fuzz
  finding, long tier, CI dispatch).** Each strip pass can expose work
  for another: an anchor or alias cut exposes trailing whitespace, and
  trimming that whitespace can expose a `.md` suffix the same pass
  could not see (`x.md` followed by a CR), so the decoded id changed
  between rounds. The lenient decoder now strips and trims until
  nothing changes; the strict decoder still runs one pass and refuses
  the leftover shapes. Triggering input pinned in the shared corpus.
- **The catch-all merge closes fences in context, never per piece in
  isolation (fuzz finding, long tier, local runs).** The same bytes can
  be a fence in one context and prose in another (CR line endings, lazy
  continuation), so a per-piece close judged in isolation injected a
  spurious closer that the generator's part-level close paired into an
  empty fence block, growing the document by two fence lines per round;
  skipping closes entirely instead let a dangling piece fence swallow
  the next piece's heading. The merge now appends pieces raw and makes
  every close decision over the running string after each append, so a
  dangling fence still closes before the next piece and no closer is
  added for a construct the document does not read as a fence. The
  whole ten-crash corpus passes under this design; four earlier
  variants are disproven in the plan's log. Triggering input pinned in
  the shared corpus.
- **A relationship row whose target decodes to an empty path is not a
  relationship (fuzz finding, long tier, local run).** A degenerate raw
  target like `[[specs--]]` survived the row pattern but decoded to an
  empty-path id on the tolerant path; the generator then rendered
  `[[]]`, which the row pattern cannot re-capture, so the row silently
  vanished one round later. Such rows are now skipped at parse, exactly
  as rows that never match the pattern are; both strict gates already
  refuse such targets. Triggering input pinned in the shared corpus.
- **The catch-all re-emits each unknown section under its original
  heading line, byte-verbatim (fuzz finding, long tier, local run).**
  It previously rebuilt the heading from the derived section key, and
  the rebuilt form can mean something else to the CommonMark referee: a
  CR inside a heading is a line ending of its own, so its tail can be a
  live fence opener that the derived key lost; the re-parse then read
  formerly-fenced content as structure and dropped a promoted empty
  heading entirely. Verbatim re-emission makes the reconstruction
  byte-faithful; ordinary single-word unknown headings render exactly
  as before. Triggering input pinned in the shared corpus.
- **Section values are trimmed exactly once (fuzz finding, long tier,
  local run).** `parse_markdown` re-trimmed every section value after
  the splitter had already normalised it, silently promoting a
  whitespace-prefixed first line (a vertical tab before backticks) to
  column 0, where the CommonMark referee saw a fence opener the stored
  form did not have; the section structure then shifted between
  parse-generate rounds. The splitter's trim (leading blank lines
  dropped, first visible line byte-exact, trailing trimmed) is now the
  only content trim. Triggering input pinned in the shared corpus.
- **Every generated part is fence-checked, the title and relationships
  block included (fuzz finding, long tier, local run).** The generator
  fence-terminated only section content, but a TITLE can itself carry a
  live fence opener (CR characters inside it are CommonMark line
  endings of their own, so its tail after a CR is a line that can open
  a fence); the opener then masked every following section heading on
  the next parse and the document collapsed to empty required sections.
  `close_open_fence` now runs over exactly the bytes of every emitted
  part. Triggering input pinned in the shared corpus.
- **The catch-all merge keeps every merged piece fence-balanced (fuzz
  finding, long tier, first local run).** The catch-all reconstruction
  concatenates section contents; a piece ending inside an open code
  fence inverted the mask parity of every piece after it, so a
  `## Specifies` that sat safely inside a fence in one parse surfaced
  as a real duplicate heading in the next, and the duplicate rule
  dropped the tail of the section. Each merged piece now closes its own
  unterminated fence (same oracle helper the generator's section closer
  uses), judged over exactly the bytes emitted, the re-emitted heading
  line included: a heading can itself carry a live fence opener, since
  CR characters inside it are CommonMark line endings of their own, and
  judging the content alone read an in-piece closer as a fresh opener
  and grew the document by one fence line per round. Both triggering
  inputs pinned in the shared corpus.
- **A same-mem relationship target whose path matches the cross-mem
  dash form self-qualifies (fuzz finding, long tier, third dispatch).**
  A same-mem target with a path like `nttype--ospity` rendered as a
  bare wiki-link, which the decoder's tier 0 reads back as the
  cross-mem `nttype:ospity` — a different id, so the edge drifted and
  parse-generate was not a fixpoint. The generator now asks the decoder
  itself whether the bare path re-decodes to the same id and renders
  the colon-qualified form when it does not; unambiguous targets stay
  bare and canonical bytes are unchanged for them. Triggering input
  pinned in the shared corpus.
- **An indented heading-lookalike on a section's first content line no
  longer becomes structure (fuzz finding, long tier, second dispatch).**
  The section splitter's full content trim promoted a first line like
  ` ## Specifies` to column 0 inside stored content; after the
  catch-all re-emit, the next parse read it as a real duplicate section
  heading and the duplicate rule dropped the content, breaking the
  parse-generate fixpoint and losing body text on the tolerant path.
  Leading blank lines still drop, but the first visible line now keeps
  its indentation, so the lookalike stays content forever. The mutation
  path's embedded-heading refusal keeps its own full trim and refuses
  exactly what it refused. Triggering input pinned in the shared corpus.
- **Lenient wiki-link ids are stable under parse-generate (fuzz finding,
  long tier, first dispatch).** The alias and anchor cuts inside the
  decoration strip run after its whitespace trim, so `[[foo |label]]` or
  an anchor following a line break left trailing whitespace inside the
  lenient id; the generated relationship row then re-parsed to a
  different id on the next round, breaking the one-round fixpoint. The
  lenient decoder now trims what the cuts expose. The strict gate is
  untouched and still refuses those shapes; the triggering input is
  pinned in the shared fuzz corpus and replayed by the normal suite.
- **The fuzz workflow builds for the runner's real host triple.** Its first
  dispatch failed before fuzzing: the prebuilt cargo-fuzz binary is
  musl-linked and defaults to its own compile-time target, where
  AddressSanitizer cannot link against static libc. The run step now passes
  `--target` resolved from `rustc -vV`.
- **The sync brief names the drift-clearing move.** Its drifted-findings
  guidance said "update the entity, then re-verify to advance the baseline",
  which leaves a drifted anchor drifted: neither an entity update nor the
  baseline advance re-baselines the anchor hash. The missing two-step
  (re-declare the anchor on the entity without a hash; the next
  binding-backed verify backfills the freshly observed hash) cost a live
  sync session the whole discovery loop on 2026-08-24. The brief states it
  now, in the drifted group's own instruction.

## [0.11.0] - 2026-08-24

### Added
- **Code-map preparation: anchors on code drift on interface changes
  only.** The registry's third flavour, `code-map`, on path-shaped
  sources: a scoped file's prepared form is its interface digest
  (imports, exports, declarations with their signatures; comments,
  formatting and bodies invisible), heuristic and language-family aware
  by extension (JS/TS and the C-like families, Python, a Vue or Svelte
  component's script block, canonical JSON; everything else whole). A `tree` anchor
  under it hashes the code map of every scoped file under the tree (file
  hash and path, path order), which closes the tree grain's
  recorded-but-unhashed residue for code sources; a tree anchor on a
  source without a code map stays unhashed and resolves `recheck`, the
  stated remainder. Write-time `content` on a prepared source is hashed
  through the source's preparation, so the recorded hash is the one
  observation computes, and the build brief tells the agent when a
  source's anchors hash a prepared form. Measured on a 214-file
  JS/Vue/Python corpus: the digest is 4.6% of the raw bytes, and over 300
  commits 252 of 424 scoped file changes (59.4%) were body-only, so a
  code-map anchor stays quiet for them. `PREPARATION_IMPL_VERSION` is 3.
- **Delivery preparation: one file, many units, one order.** The
  preparation registry's second touchpoint is live: a source declaring a
  delivery preparation is delivered as units, addressed `<path>#<key>`,
  in a total order derived from the units' own keys (never discovery or
  directory order), identical on every pass. First flavour,
  `dated-entries`, for path-shaped sources: a unit begins at every line
  opening with an ISO date or date-time (after markdown markers), its key
  is the normalized stamp (an ordinal disambiguates same-stamp entries in
  one file), and a source's units deliver in stamp order across files, so
  a chronological corpus (logs, transcripts, journals, mail threads) is
  never shuffled and unit N assumes only the units before it. A first run
  delivers every unit; a change run delivers only the added, changed and
  removed units at their ordered positions, diffed against the git
  baseline content (without one, every unit of a changed file, flagged as
  coarser). The brief presents the sequence numbered by position, capped
  at the build operation's `batch_size` with the remainder counted and
  re-presented in order as units are disposed; `projection advance`
  accepts unit ids, and an anchor over exactly a unit auto-disposes it (a
  file-level anchor never disposes units). A span anchor `<path>#<key>`
  on such a source hashes the unit, not the file: an unchanged unit in a
  changed file still resolves, a removed unit orphans, an edited one
  drifts. Sources declaring no delivery preparation keep file-granularity
  delivery byte-for-byte. `PREPARATION_IMPL_VERSION` is 2.
- **The preparation slot has a registry, and its first flavour.** A
  source's `preparation` names a preparation the engine registers
  (`memstead-base::preparation`); the engine refuses only an identifier
  the registry does not know (the same `PreparationUnsupported` shape,
  now naming the registered set) on the edit paths and, for a hand-edited
  record, on the brief-render path, whose message no longer speaks of
  facets. A registered identifier over a medium whose anchor namespace
  admits none of its grains refuses too (`PreparationGrainMismatch`). The
  registry is consulted at anchor observation (the prepared form an
  artifact hashes as; the standalone `verify-anchors` and the
  binding-backed verify share that one site and inherit every entry) and
  is reserved at ingest delivery. First flavour, `entity-load-bearing`
  for graph sources: an entity-grain anchor's prepared form is the stable
  serialization of the type's load-bearing sections (the new optional
  `load_bearing` flag on a schema section; else the required sections;
  else every section), so a notes-only edit keeps a dependent's anchor
  resolving while a load-bearing edit drifts it. A source declaring no
  preparation observes byte-for-byte as before. The `url` grain acquires
  its prepared form the way path grains do, over the content its observer
  supplies: anchors accept `content` beside `hash` (the engine computes the
  prepared hash; mutually exclusive with `hash`, refused for the
  `entity`/`tree` grains and non-hash classes), and a url anchor defaults
  to `hash_stability: unstable`. `PREPARATION_IMPL_VERSION` is 1: every
  binding's `hash(D)` changed, so every prior finding is superseded by
  construction and re-derived by the next verify (findings are
  measurements, never content).
- **An untagged release is now a machine-visible state.** 0.9.0 was cut,
  committed and pushed and never tagged; every channel kept serving 0.8.1
  for four days while the tree said otherwise, and nothing noticed.
  `scripts/untagged-release.sh` compares the workspace version against the
  newest tag the remote actually carries (`git ls-remote`, SemVer
  precedence, so `v0.9.0` never outranks `v0.10.0`) and refuses once the
  release commit has sat on `origin/main` for more than a day, naming the
  commit and its date; `scripts/ci-status.sh` runs it before its CI
  readout, derives the repository from `origin` instead of a hard-coded
  name, and counts only the checks of workflows this repository defines
  (GitHub's own Dependabot updater run had painted a green `main` red).
  The `untagged-release` workflow runs the same check daily and on
  dispatch, keeping exactly one issue in step with it (filed when it trips,
  updated while it holds, closed when it clears, nothing on a tagged
  state) through `scripts/untagged-release-issue.sh`.
- **`release-verify.sh` runs inside the release itself.** Declared as
  cargo-dist's post-announce job (`custom-release-verify`, rendered into
  `release.yml` by `dist generate`), it asks every channel from outside
  after `announce` and fails the run when one disagrees with the tag; the
  same workflow runs on dispatch with a tag input, so any past release can
  be re-verified from CI. It also reads the run's own publish jobs and
  fails on one that concluded `skipped` on a non-prerelease (dist's
  `announce` accepts that by design; it is how a channel stays unfed
  behind a green release). The script now has four exit codes: 0 green, 1
  fatal, 2 green with report-only findings (today: the local tree standing
  ahead of the verified tag), 3 skipped for lack of network
  (`MEMSTEAD_VERIFY_OFFLINE=1` simulates it), plus explicit option
  parsing (`--run-id`, `--repo`) beside the positional version.
- **`xtask release` refuses two more states that shipped.** A missing
  flagship directory is a refusal, not a warning, unless
  `--allow-missing-flagship` names the skip (the docs-vs-binary guard then
  runs nowhere, and the cut says so). An `[Unreleased]` section above 64
  KB is refused naming its size unless `--allow-large-body` is passed:
  cargo-dist lifts the section into the GitHub Release body and the
  Homebrew publish job died on 0.6.0's 81 KB of it.

- **`MOUNT_UNBACKED`: a mount that resolves to nothing says so.** A
  git-branch mount whose branch was never created (or was deleted), a
  folder or archive mount whose path is gone, and a mount whose storage
  holds no entity all listed as "zero entities" and sat in the writable
  roster without a word; the dogfood workspace carried two such mounts
  for weeks. Boot and reload now raise `MOUNT_UNBACKED` with
  `details.reason` in `missing_ref | missing_path | empty` and the
  location named; a mount serving at least one entity is silent. The
  backend trait gained `storage_present()` (the branch ref, the folder,
  the archive file) so the probe can tell "never created" from "empty".
  The overview, the cold-start surface, carries it too: an unbacked mem's
  roster entry names the reason and location under `Unbacked:` (the
  structured `mems[].unbacked` field) and the warning rides
  `## Warnings`, so `Entities: 0` is never mistaken for an empty mem.
- **`health --strict` refuses configuration defects.** Always on, no
  include needed: `SCHEMA_PIN_MISMATCH`, `SCHEMA_UNSTAMPED_SOURCE_ROT` and
  `MOUNT_UNBACKED`. With `integrity` included: `DANGLING_LINK` and
  `ORPHAN_STUB`. Stale entities, drifted anchors and
  `SCHEMA_GENERATIONS_BEHIND` stay advisory. A strict run used to exit 0
  on a workspace with three pin mismatches, two rotted schema packages,
  two unbacked mounts, seven stubs and fourteen dangling-link findings.

- **`memstead export --format mem --self-contained`.** A mem that
  references its sibling mems exported with `DANGLING_CROSS_MEM_EDGE_IN_EXPORT`
  warnings and then could not be installed anywhere, not even back into
  the workspace it came from: `install` refuses cross-mem relationship
  rows by design. The flag drops every `## Relationships` row whose
  target lives in another mem, re-packs canonically and proves the
  result with the strict validator `install` runs; each dropped edge is
  reported as `CROSS_MEM_EDGE_DROPPED`. Section text, body wiki-links
  included, is never touched, so an alias row synthesised from a body
  link loses nothing the body does not still say. The dogfood
  workspace's retired `features` mem (fifty such rows, all alias rows)
  is the first archive to round-trip this way.
- **The prose is checked against the binary it describes.**
  `ci/check_prose.py` (built-ins only) runs every `memstead` invocation
  in fenced `bash`/`sh`/`console` blocks and in the `run:` lines of fenced
  `yaml`, every flag attached to one, and every relative link against a
  given binary's `--help` tree; a `--scope whole-file` switch extends the
  sweep to inline code and prose for the documents that want it; a
  docs-site content tree named with `--routes-root` resolves its links
  by route (`../../glossary/`, `/reference/cli/cli/`); placeholders and
  prose phrases are allowlisted by the `xtask/docs-guard-allow.txt`
  format, now with `flag:` and `re:` entries; a directory argument
  stands for every Markdown file below it. `run-tests.sh` gained the leg
  "the public prose describes the binary" over the README, CONTRIBUTING,
  GLOSSARY, VISION, the examples README, `docs/**` (minus the divergence
  corpus), the docs-site guides and concepts and the plugin's Markdown,
  after the checker's own fixture self-test. `xtask release`'s
  docs-vs-binary guard is the same checker at whole-file scope over the
  flagship (the Rust extractor is gone); it still refuses an unknown
  command and still honours `--allow-missing-flagship` and
  `--allow-large-body`. First catch: `docs/proof/reconstruction/README.md`
  documented a `memstead stats` that does not exist.
- **`release-verify.sh --prose` reports the gap between the prose and the
  published tag.** It resolves the highest tag on `origin`
  (`untagged-release.sh --highest-tag`), downloads that release's CLI
  archive once into a cache (`MEMSTEAD_VERIFY_CACHE`), runs the checker's
  user-facing subset (README, guides, plugin; `--prose-set` overrides)
  against the published binary, and prints file and flag per gap as a
  report-only finding (exit 2), never trusting a local binary's version
  string; exit 3 `SKIPPED: no network` when the archive cannot be
  fetched. The same script now checks the changelog: every `## [X.Y.Z]`
  header other than `[Unreleased]` must have a tag on `origin` or a
  "never published" note, and every compare link must name refs that
  exist (`MEMSTEAD_VERIFY_TAGS` seeds the tag list for tests).
- **The plugin gates `--repo` and `--consume` on the recorded binary.**
  Beside the anchors gate, `binary-version.mjs` carries `REPO_MIN` and
  `CONSUME_MIN` (both 0.10.0) in a `CAPABILITIES` table and a
  `capabilityGate(root, name)` (CLI: `gate <dir> [capability]`). Setup
  drops `--repo` from `quickstart` and the ingest router drops
  `--consume` from `projection brief --all` when the recorded binary
  predates the flag, each saying which version it found and which it
  needs; at or above the minimum the flag passes silently; a missing or
  unparseable record degrades the same way. `--fail-on-findings` and
  `--redact-anchors` sit on no skill path and stay ungated.
- **`memstead schema <ref>` renders a built-in package's README for the
  generation it ships in.** Sibling generations of a built-in carry the
  README of their first generation verbatim (the bytes are sealed by the
  retention guard, so no in-place edit may fix them), and 17 of 25 packages
  stated a version that was not theirs. The render substitutes every
  `<name>@<x.y.z>` reference to the package's own name with the resolved
  pin and leaves everything else alone; `<ref>` is a pin (`planning@0.4.0`)
  or a bare name, resolved to its newest generation for a read (`install`
  keeps refusing bare names, so a pin stays explicit). `--json` carries
  `schema`, `name`, `version`, `origin` and the rendered `readme`. The
  `new` / `validate` / `install` subcommands are unchanged. Exercised for
  every built-in in the binary, so a new generation is covered the day it
  ships; `MANIFEST.toml` and the sealed bytes are untouched.

### Fixed
- **`mem set-schema` repairs a `SCHEMA_PIN_MISMATCH` instead of
  declaring a noop.** The noop check compared the target with the mount's
  expectation in `mounts.json`; with the mount ahead of the mem's own
  config (the mismatch the warning names) a target equal to the mount
  answered "noop" and the authoritative config stayed on the old
  generation forever. The check now asks the pin the engine actually
  serves; when the served pin already equals the target and only the
  mount expectation lags, the expectation is aligned and reported as
  switched. An in-flight dual-pin migration still completes through the
  conformance gate.

### Changed
- **`SUSPICIOUS_NESTED_PREFIX` says what it can tell.** When the link's
  prefix is itself a mounted mem the message reads "target missing in
  mem X" (a well-formed cross-mem reference whose target is absent; every
  one of the eight hits on the dogfood graph); when the prefix only
  matches a mem name's last segment it reads "prefix 'X' is not a mounted
  mem" (the rename-drift pattern). `details` gains `target_mem` and
  `prefix_mounted`. The old wording called every case "almost certainly
  mem-rename drift", which was wrong eight times out of eight.
- **`memstead-mcp --version` prints the stamped build version**
  (`<semver>+g<sha>[-dirty]` inside a git checkout), the same string the
  server hands out as `serverInfo.version` and the CLI already printed.
  The bare crate version could not tell a day-stale release binary from a
  fresh build of the same version line, which is exactly what a
  binary-staleness check needs to know. The stamp's `-dirty` suffix now
  reflects modified build inputs only (`crates/`, `Cargo.toml`,
  `Cargo.lock`): a modified doc, workflow or folder-mem file elsewhere in
  the repository changes no byte of the binary. The build script now
  re-runs when those inputs change, not only when a ref moves; before, an
  edit-then-build kept the clean stamp computed at the last commit and the
  `-dirty` suffix could not appear in the ordinary flow.

## [0.10.0] - 2026-08-23

Forward compatibility: this release is one schema-language generation. Schema
packages declaring any of the wave's new keys (`when_field` / `when_value` on
`required_outgoing` blocks, `must_reach`, `relationships.acyclic_sets`,
`status_propagation.rel_types`, `signals`, `relationships.labelling`) need
engine 0.10.0 or later; older engines refuse them at parse
(`deny_unknown_fields`), never load-and-ignore.

### Fixed
- **Three parser defects found by the new adversarial harness, each fixed
  at the parser.** A BOM-prefixed local file silently parsed as all-body
  and lost its entire frontmatter, while the strict validator and the
  archive path strip the BOM; the tolerant parser family (`parse_markdown`,
  `body_after_frontmatter`, `peek_type_from_frontmatter`) now lands on the
  same boundary. A document carrying multiple non-schema sections
  reconstructed its catch-all in hash-random order, so canonical bytes
  differed from parse to parse of the same input; non-schema sections now
  re-emit in document order. A section whose content ends inside an open
  code fence absorbed every section the generator wrote after it on the
  next parse: content shifted between sections and the document grew on
  every parse-generate round. The generator now terminates the open fence
  (balanced content is byte-identical to before), making parse-generate a
  fixpoint after one normalising round. Each fix is pinned by a fixture
  regression test carrying its triggering input.
- **Four README/SECURITY doc-vs-code drifts, reported by an external review of
  the public repository.** The repository table no longer claims the serve and
  bridge crates live here (they are in the private commercial repository; the
  wasm crate stays listed); `memstead_search` is described as ranked lexical
  search (BM25) rather than "exact"; the CI claim now states the actual
  posture (developed on macOS, CI test gate on Linux only); and the trust
  posture's `SECURITY.md` pointer lands on real content — the third-party mem
  trust model (structural-only schema serving, `origin` tagging, the host-side
  residual) is now documented there, with a bypass declared in scope for
  security reports.

### Added
- **Grounded labelling over a declared attack set:
  `relationships.labelling`, plus chain-shape statistics.** A schema can
  name which of its rel-types constitute `attack`; the engine serves the
  grounded labelling (the one argumentation-semantics computation that is
  parameter-free, unique, polynomial, and explainable by construction) as a
  reported observation with its evidence: `accepted` / `defeated` /
  `undecided` per non-stub entity of a declaring mem, a defeated label
  always naming its accepted direct attackers, an undecided one the open
  attacker set that keeps it open. Served on entity reads (`_labelling` on
  the structured envelope; `_label` in the rendered frontmatter plus a
  `## Labelling` evidence section) and on the include-gated `labelling`
  health axis (counts per label, defeated/undecided lists with evidence,
  and `cross_mem_edges_excluded` — a cross-mem attack edge is excluded and
  counted, never guessed). The labelling is deliberately support-blind: a
  defeated supporter never flips what it supports. An optional `support`
  walk (the `must_reach` grammar: `relationships`, `direction`,
  `terminal_types`) adds chain-shape statistics to the read (`depth`,
  `branching`, `terminal_share`, `defeated_in_support`,
  `undecided_in_support`); the engine serves numbers, the reader judges.
  Labels are never stored, never gate writes, and the memo invalidates
  wherever the community memo does (every mutation, drift reload,
  quarantine transitions, apply-commit). The loader refuses empty or
  undeclared attack sets and malformed support blocks; schemas without the
  declaration keep byte-identical responses everywhere.

- **Aggregate signals: `signals` on type definitions, served with their
  evidence.** A type can declare exact, parameter-free counts with declared
  thresholds: this wave ships one `kind`, `edge_load` (count the edges of an
  inline relation set in a named `direction`, optionally restricted via
  `neighbour_field` / `neighbour_value` to edges whose counterpart holds a
  named enum value). `thresholds` map counts to levels of the new two-member
  `SignalLevel` enum (`notice` / `warn`, deliberately not
  `ConstraintSeverity`); below the first threshold the served level is
  `none`. Values are computed at read time, never stored, never part of
  `_hash`, and nothing multiplies, averages, or decays. Served on every
  entity read of a declaring type (`_signals` on the structured envelope;
  headline in the rendered frontmatter plus a `## Signals` contributors
  section), on the new include-gated `signals` health axis (above-`none`
  entities with per-level counts; `warn` participates in `--strict`,
  `notice` never does), and as the new out-of-band warning
  `SIGNAL_THRESHOLD_CROSSED` on mutations that move a signal across a
  threshold in either direction (entity, signal, value, old and new level;
  never error-shaped). The loader refuses bad names, duplicate names,
  undeclared rel-types, empty or non-increasing thresholds, and
  half-declared or undeclared neighbour pairs. Declarations render in the
  `memstead_schema` response at both verbosity levels; schemas without
  signals keep byte-identical responses everywhere.

- **Relation sets for acyclicity and propagation: `relationships.acyclic_sets`
  and `status_propagation.rel_types`.** A schema manifest can now declare
  acyclicity over a SET of rel-types: a write that closes a cycle in the
  union subgraph refuses with the existing `RELATIONSHIP_CYCLE` error, whose
  payload additively gains `acyclic_set` (the declared set) and
  `existing_path_rel_types` (one rel-type per hop, so the path may mix
  rel-types); single-rel-type refusals and the per-definition `acyclic` flag
  stay byte-identical. The boot-time sweep drops on-disk cycle-closing edges
  in a set's union subgraph exactly as it does per rel-type. The
  `status_propagation` constraint accepts `rel_types` (an inline relation
  set) where it accepts `rel_type` today; the single-name key keeps parsing,
  exactly one of the two per declaration, and taint walks the union so it
  crosses rel-type boundaries. The loader refuses undeclared names, a
  rel-type in two sets, sets with fewer than two members, `rel_type` and
  `rel_types` together, and an empty `rel_types`. Both shapes are visible in
  the `memstead_schema` response at both verbosity levels; schemas without
  the declarations keep byte-identical responses.

- **Reachability obligations: `must_reach` on type definitions.** A type can
  now declare that its entities must reach at least one non-stub entity of a
  named set of terminal types (`terminal_types`), following edges of an
  inline relation set (`relationships`) in a named `direction` (`out` / `in`,
  the vocabulary search already speaks), within an optional `max_depth`.
  Evaluated on the health sweep only (the `constraints` axis), never on the
  write path: a transitive gap is created by writes on other entities, so
  the loader refuses `severity: block` (same posture as
  `status_propagation`). Findings echo the whole declaration; a satisfied
  obligation is silent; cycles terminate via visited-set discipline;
  cross-mem edges are followed like any edge; the incoming direction with
  `max_depth: 1` covers the required-incoming-edge case. The loader refuses
  undeclared rel-types, unknown terminal types, unknown directions, empty
  sets, and a zero depth. The `memstead_schema` response shows the
  obligation at both verbosity levels; schemas without the form keep
  byte-identical responses and health output.

- **Conditional edge requirements: `when_field` / `when_value` on
  `required_outgoing` blocks.** A type definition can now declare that an
  outgoing-edge obligation applies only while a named metadata field of the
  entity holds a named enum value (the same two keys `requires_when` already
  uses; absent pair = unconditional block = unchanged behaviour). Semantics
  are identical to unconditional blocks in every other respect: same
  cardinality vocabulary, same warn/block severity model, evaluated on
  create, on update (a metadata flip that arms a block on an entity lacking
  the edge is caught), and on the relate remove path, and surfaced on the
  `missing_required_outgoing` health axis. Wherever the engine names an
  unsatisfied block (the `MISSING_REQUIRED_OUTGOING` refusal payload, the
  write-time warning, the health finding, and the `memstead_schema`
  response at both verbosity levels), a conditional block carries its
  `when_field` and `when_value`, so the reader sees which trigger armed it.
  The loader refuses a condition whose field is undeclared or lacks
  `enum_values`, whose value is outside the enum, or that carries one key
  without the other, with a typed error naming the offender.

- **A coverage-guided fuzzing tier and a committed shared seed corpus for
  the three trust-boundary parsers.** A workspace-excluded `fuzz/` crate
  (cargo-fuzz/libFuzzer) carries three targets: raw bytes through the
  archive validator (nested parsers covered transitively, canonical
  fixpoint asserted), the frontmatter/markdown family through its public
  entry points (mask and idempotence invariants asserted), and the
  content-expression parser and matcher (parse-source-parse stability,
  deterministic matching, coherent failure payloads). A manual-dispatch
  workflow runs the targets on nightly with a stated per-target budget
  and uploads crash artifacts; it is never a required check, and no
  nightly toolchain or fuzz dependency enters the PR-blocking path. The
  seed corpus is materialized to committed files under `fuzz/corpus/`
  (the seeded smoke harnesses' documents, expressions, and archive
  shapes, plus five real tracked `.mem` artifacts harvested as-is) and
  is shared with the smoke tier: the normal suite replays every corpus
  member and asserts the materialized seeds stay valid.
- **A seeded adversarial smoke over the content-expression parser and
  matcher.** Foreign expression strings reach this parser through the
  schema tree published archives embed. The harness generates
  adversarial expressions (fragment assemblies, splices and truncations
  of valid seeds) and asserts: parsing never panics (typed refusals
  only); an accepted expression's verbatim source re-parses to a
  structurally identical expression; the compiled NFA stays linear in
  the expression's terminal count (no adversarial state blowup); and
  matching arbitrary block sequences never panics, is deterministic,
  and reports coherent failure payloads. 9000 cases, under a second; no
  defect found.
- **A seeded adversarial smoke over the archive trust boundary.** Foreign
  bytes through the validating entry point, covering the nested parsers
  (config, strict entity checks, schema loader, id and graph validation,
  the canonical re-pack) transitively: zip-level bit flips, truncations,
  splices, inner-content mutations, and hostile extra entries (traversal
  paths, meta-dir payloads, duplicates) over a seed corpus of valid
  archives. Asserts no input panics the validator, every accepted
  archive's canonical bytes re-validate to the same canonical bytes, and
  the deliberate forward-compat tolerance (unrecognised `.memstead/`
  members) never influences canonical output. Deterministic and bounded
  (4500 cases, well under a second).
- **A seeded adversarial smoke over the frontmatter/markdown parser
  family.** A deterministic, bounded harness (hand-rolled xorshift64, no
  fuzz dependency, about 1s) assembles adversarial inputs from a fragment
  alphabet and mutated realistic documents, asserting on every case: no
  entry point panics; the three frontmatter implementations (tolerant,
  peek, strict) agree on where frontmatter ends and the body begins;
  masking preserves byte length and newline positions; and parse-generate
  is idempotent. Failures reproduce from the seed and case index in the
  panic message.
- **Derived structures are maintained, not discarded.** The search
  index and the community-partition memo key on a rollback-aware
  `DerivedKey` (store generation + schemas epoch): repeated reads
  serve the memo, a refused batch stays recompute-free, a rolled-back
  interim state can never be served as fresh, and a schema switch
  correctly invalidates both (closing a previously masked staleness:
  the index field set and community weights derive from the pinned
  schema). Single mutations maintain the search index in place —
  exactly the touched documents are replaced or removed — with named,
  scoped fallbacks (schema-shape change, index error) that rebuild
  rather than serve stale results; batch and reload paths keep the
  amortized whole-map rebuild. A seeded property test pins identity
  with a from-scratch rebuild across arbitrary mutation sequences,
  refused batches, schema switches, and reloads. Embedders gain
  `Engine::drop_search_indexes` as an explicit memory-release /
  forced-rebuild hook.
- **Cross-mem targets verify against storage — no mount, no load.** A
  write referencing an entity in a mounted-but-unloaded (lazy) mem, or
  in a mem with no mount record at all whose content branch lives in
  the mem-repo, is verified against real storage at write time: a
  tree-lookup-class existence probe (`MemBackend::entity_exists` —
  metadata-class on folder backends, stop-at-entry tree lookup on
  git-branch, never the blob-reading listing walk) plus one resolved
  blob read for the target's entity type when the cross-schema shape
  check needs it. A verified target admits as an ordinary reference
  (its in-store stub carries the load-time kind and no
  `AUTO_STUB_CREATED` / mem-uncreated warning); an absent target keeps
  the exact semantics it had — the typed read-only refusal (now
  answerable without the mem loaded, and never firing for an entity
  storage actually contains), or the forward-reference auto-stub with
  its warnings. Verification never loads a lazy mem and never adds a
  mount — a dossier citing twenty unmounted topic mems pays twenty
  tree lookups, not twenty permanent eager loads. Unmounted-mem
  discovery (branch resolution plus the stored schema pin, so
  cross-schema edge routing keeps its authority) is installed by the
  full workspace boot; lean and embedded engines keep the
  forward-reference mechanic unchanged. No new trust class exists:
  every admitted cross-mem edge is either storage-verified at write
  time or a forward-reference stub with today's semantics, and stub
  kinds remain annotation, not state.
- **Lazy mounts are real: `"lifecycle": "lazy"` defers a mem's entity
  load to first read.** The slot existed since V1, persisted but inert;
  a mount that declares it now resolves only its metadata half at boot
  (config, provenance, schema pin — a broken pin quarantines exactly as
  an eager mount's would) and loads its entities when the first
  operation touches the mem, through the same per-operation funnel every
  MCP call already passes. A scoped operation loads exactly its mem; a
  workspace-scoped or cross-mem one loads every deferred mem first —
  search's graph-walking forms (`related_to`, `expand_via`), overview
  (whose community partition is workspace-global even under a mem
  filter), health (always, mem filter included), and `memstead_entity`'s
  `include_relations` / `include_context` forms (incoming edges and
  community context can originate anywhere) all take the full load; the
  destructive-delete guards, the write-time acyclicity guard (single
  and batch mutation paths alike), the mem-rename reference sweep, and
  parse recovery load fully before adjudicating — so
  no answer is computed over a partial store — and a
  lazy mem is never silently absent: the roster carries it with its pin,
  and load state is observable. The lazy load runs the same validation
  gauntlet an eager boot runs, and a failed deferred load quarantines at
  first read with the same typed reporting. Opt-in per mount; a
  workspace with no lazy mounts boots and serves byte-identically to
  before. On the CLI, `memstead entity` pays only the target mem's load
  (its `--include-relations` form, whose incoming edges can originate
  anywhere, still loads fully); other commands load fully for now.
- **`memstead publish --redact-anchors` — trust metadata without the
  source's identity.** Every artifact reference in the packaged anchors
  sidecar — the `artifact` field and each `derived_from` entry — becomes the
  fixed sentinel `[redacted]`, while the provenance class, `at_version`,
  grain, hash, hash stability, and source name survive: a consumer still
  reads how strongly each entity claims fidelity to a source without
  learning which source. Redact, not strip — and publish-time only: the
  workspace's own sidecar is never touched, and without the flag published
  anchors ride byte-identical to before. The pre-built archive shape
  refuses the flag (its anchors are already baked in), same precedent as
  `--version`. Redaction removes identity, not existence: the kept fields
  still reveal the medium shape, possibly a commit SHA, the author's source
  name, and a hash that permits confirming guessed content — the publish
  guide states this plainly.

  Two hardenings landed with it: the engine-agnostic folder assembler now
  embeds the mem's anchors sidecar (a bare `memstead publish` of a folder
  mem used to ship silently without the anchors its engine-exported sibling
  carries — the publish-strip failure the anchors contract exists to
  close), and archive validation refuses an anchors member carrying an
  empty artifact reference, so a botched redaction is caught rather than
  shipped.
- **`memstead projection check-path` — one deny dialect, engine-answered.**
  Is a path (or a Glob/Grep pattern) hidden by a binding's `deny_paths`? The
  engine now answers directly — single-path and `--batch` stdin forms, the
  verdict naming the matched deny entry — evaluated with the same `globset`
  machinery the enumeration path uses, plus the directory-prefix rule the
  plugin hook carried (`dev/**` also blocks a read of `dev` itself). With
  `--binding` omitted it answers for the *active* binding: the one whose
  brief was last consumed, published as a pointer by consuming renders.
  Generic by design — any consumer gets the same authoritative answer; the
  plugin's PreToolUse deny hook is the first, now a thin subprocess caller.

  Retired with it: the hook's 167-line JavaScript re-implementation of the
  engine's glob semantics (parity was guaranteed only for `*`, `**`, `?`
  and literals — character classes and brace alternates now follow engine
  semantics everywhere), the shared dialect fixture pinning the two
  implementations together, its Rust consumer (which reached from the engine
  crate into the plugin tree by relative path — that cross-boundary
  dependency is gone), and the engine-written deny-list cache. Enforcement
  now reads the active binding's record fresh on every check, so a stale
  deny list can no longer be enforced by construction — the pointer file
  (`.memstead.cache/projection/active-binding.json`) carries only the
  binding id, never a list.
- **`memstead export --format llms-txt` — any mem as one document an agent
  reads in a single pass.** Every non-stub entity once, in stable id order,
  with its type visible and its `[[wiki-links]]` resolved to working Markdown
  links; empty sections are kept, because an explicitly empty slot tells an
  agent the schema asked and nobody answered. `--base-url` renders absolute
  links exactly as a Memstead deployment serves them; without it they are
  document-relative, and there is no third form. Links inside code are left
  alone — resolution scans the engine's masked view and slices from the
  original, so a fenced sample documenting wiki-link syntax survives verbatim.
  A reference that cannot be resolved — a slug two foreign mems both own, or a
  target that does not exist — is named in plain text: never guessed, and never
  left as wiki-link syntax in a document promised as self-contained. This
  is the shape memstead.ai serves at `/llms-full.txt`, and it is now literally
  the same code: the renderer moved into the engine and the served endpoint
  consumes it, so the exported and served documents cannot drift.

  One deliberate change to what a Memstead deployment serves: an
  unresolvable reference on the served pages used to reach the reader as
  literal `[[slug]]` and is now plain text, because the shared renderer fixed
  that leak for both surfaces at once. Everything else the served document
  emits is unchanged.

  The resolver reads the full wiki-link grammar, the canonical colon
  cross-mem form (`[[mem:slug]]`) included — target normalisation is the
  same routine the parser and validators use, not a hand-rolled subset, so a
  fully-qualified reference a live mem legitimately carries resolves instead
  of degrading to plain text. A qualified miss stays a miss: the author
  named a mem, and rebinding the slug elsewhere would be a guess.
- **Graph-medium bindings now measure fidelity instead of performing it.** A
  binding whose source is another mem enumerates that mem's in-scope entities
  as a real `S(D)` denominator, so coverage is computed rather than vacuously
  `0/0` and an unprojected source entity surfaces as a gap. `entity`-grain
  anchors resolve against the live graph: an anchor over a changed source
  entity reports `drifted`, over an unchanged one `resolves`, over a deleted
  one `orphaned`. Previously every graph anchor read "unobserved this pass",
  which meant drift was structurally undetectable while the capability matrix
  claimed full parity — a stale-pinned anchor over a changed entity went
  unflagged. `git`-medium sources enumerate too; they were excluded from the
  same walk for the same reason.
- **Graph scope is an entity selector.** A graph source's `scope` patterns are
  `*`, `type:<entity_type>`, or `id:<glob>` over the full entity id, enforced
  at run time and refused at binding validation if they are anything else.
  `projection init` scaffolds `*` for a graph source instead of the path glob
  `**/*`, which nothing interpreted — a facet could carry scope that looked
  like selection and reached nothing. An unscoped graph facet now refuses like
  every other medium's, and a graph source's brief names its entities and how
  to read the source baseline rather than printing path globs at an agent with
  no glob tool over a mem.
- **`verify --full` refuses an empty enumeration.** A medium the matrix marks
  enumerable whose walk yields no artifacts refuses rather than reporting
  complete coverage of nothing. This is the standing guard: a medium cannot be
  added to the matrix as enumerable without an enumeration arm and still
  return green.
- **`memstead projection verify --fail-on-findings` — a verify a CI job can
  gate on.** Three outcomes a workflow can branch on without parsing output:
  exit `0` the run completed and found nothing, exit `6` the run completed
  and recorded findings, any other nonzero the measurement itself failed.
  Code 6 is dedicated: a run that cannot complete returns its own code
  instead, which is the whole point — a job can tell "the mem and its source
  disagree" from "the engine could not boot". The line is *did the
  measurement complete*, not *was everything well*: an artifact the pass
  could not read is a finding (it was observed), while an input it could not
  read at all refuses — an unreadable anchors sidecar now returns
  `ANCHORS_SIDECAR_UNREADABLE` rather than reporting every artifact
  uncovered. The full report is rendered before the findings exit
  fires, so a red build still carries the report that explains it. Opt-in:
  without the flag verify's exit behaviour on a *measurable* binding is
  byte-for-byte unchanged — clean and drifted both still exit 0. One ungated
  exit did change, deliberately: an unreadable anchors sidecar now refuses
  instead of completing (see Fixed).
- **A rollup verdict on the fidelity report — `clean` / `drifted` /
  `inconclusive`.** The report now opens with the answer instead of with
  denominator provenance, plus the ranked concrete actions. The third value
  is the one that matters: a measurement can complete without being able to
  support a green claim, so a medium with no change signal, an empty
  enumerated scope (the graph-medium `0/0` case), or a pass that adjudicated
  no anchor all resolve to `inconclusive` with the blindness named, never to
  `clean`. Derived from the report's own figures, so the headline cannot
  disagree with the body. A mem that predates its binding is never rendered
  red for pre-binding history alone.
- **A verify-in-CI guide, exercised rather than printed.** The docs site
  gains `guides/verify-in-ci` — the three-outcome table, a copyable
  GitHub Actions job, how to read a red build, the JSON contract, and
  every cap that bounds the gate's honesty. A committed fixture
  workspace (`ci/fixtures/verify-gate/`) and `ci/verify_gate.py` run the
  guide's own command on every `run-tests.sh`, in both polarities plus an
  operational failure, and assert the guide still prints the command the
  harness runs — so the published example and the exercised one cannot
  drift apart silently.
- **`projection verify --json` is versioned.** The payload carries
  `"format": "memstead-verify/v1"` in the house style
  (`memstead-export/v1`, `workspace-dump/v0`) and ships the `rollup` block
  alongside the report — consumers assert the marker, so a future shape
  change fails loudly instead of misparsing.

- **`memstead quickstart --repo <PATH>` — the guided point-at-your-repo
  first session.** One invocation from an existing repository leaves a
  workspace, a mem, a scaffolded `codebase` binding over that tree, agent
  wiring, and a printed brief stating what the starter mem holds (one seed
  entity), what it does not (anything from the repository), and the exact
  command that starts the ingest loop. Nothing is ingested and no
  repository file becomes an entity: the mem takes a folder of its own
  inside the repo, and the engine already excludes every mount's storage
  location from binding enumeration. Without a target path the repository
  *is* the workspace root (clean repo-relative artifact ids, `.memstead/`
  and the agent config where an agent working in the repo finds them);
  with one, the workspace lands there and the out-of-root layout caveat is
  printed with its relocation recipe. The plain path is untouched — its
  arguments, gates, refusals, receipt, and JSON are unchanged, and the
  tolerant-emptiness gate still refuses a populated folder.
- **`memstead_base::binding::scaffold_binding`** — the engine-side
  definition of "a fresh binding" (scoped source, materialised deny
  defaults, capability-matrix-filtered operations, prune where sync
  survives), now shared by `projection init` and the guided quickstart
  path instead of living in one command. `init_filesystem_mem_at` is its
  workspace counterpart: a folder mem in a subdirectory of the workspace
  root, the uncollapsed form of `init_filesystem_mem`.

### Removed
- **The six `memstead_workspace_*` MCP tools.** Workspace policy —
  which mems may be created or deleted, which cross-mem links are
  granted — is the operator deciding what an agent is allowed to do.
  Exposing those switches on the agent's own tool surface handed the
  constrained party the keys to its constraints. The capability is
  unchanged and reachable via `memstead workspace <action>`; a
  policy-gated mutation still refuses with the typed code and now
  names the exact CLI command to report, rather than an MCP tool the
  agent cannot call. The pro server drops from 25 tools to 19; the
  lean server and the memstead.ai session endpoint never carried them.
- **`memstead_base::entity::parser::extract_wiki_links` and its
  `WikiLink` struct.** A public wiki-link extractor that scanned raw
  content with no code-block masking, with zero callers anywhere in the
  workspace. Dead pre-migration semantics standing beside the unified
  extractors is how a future caller reaches for the wrong one; the
  masked strict and lenient extractors are the surface.

### Changed
- **One CommonMark referee for code.** Section splitting, title
  extraction, heading spans, wiki-link extraction, wiki-link rewriting,
  the strict validator and the write-time section guard now share one
  definition of what a code block and an inline code span are, taken
  from `pulldown-cmark` (`memstead_base::markdown`) instead of two
  hand-rolled line scanners that disagreed. Content inside **any**
  CommonMark code block — a backtick or tilde fence at any legal
  indent, a fence inside a list item or blockquote, a fence whose
  would-be closer carries an info string, a fence longer than the one
  that tries to close it, or a plain indented code block — opens no
  section, registers no heading, never becomes an entity title, and
  yields no wikilink on any path. Inline code spans come from the
  parser too, so a multi-backtick span (```` `` ```` / ```` ``` ````) is
  one span rather than a run of mis-paired delimiters that used to
  swallow whole paragraphs of prose — or leave real code spans exposed.
  Heading recognition is unchanged: a section is still an ATX `## ` at
  column 0, setext headings and indented ATX create sections nowhere
  (the contract is now stated in `GLOSSARY.md`). Migration evidence: a
  structural re-parse diff over 766 documents — all 9 mems of the
  dogfood workspace (681 entities), the agentic test workspaces, the
  crate fixtures — changed no section, heading, title or heading span
  anywhere; the only differences are 60 wikilink visibility changes in
  8 documents, every one of them a mis-paired-backtick misparse now
  fixed.
- **The write-time section guard checks what the reparse will see.** It
  masks code blocks first, so a `## ` inside a fenced or indented code
  block is no longer refused as an embedded heading; and it trims
  first, so content whose stored (trimmed) form exposes a column-0
  `## `/`# ` — the indented-code-block-opens-a-section round-trip fork
  — is now refused at ingress instead of forking the entity on its
  next read.
- **A relationship row inside a code block is no longer an edge.** The
  `## Relationships` row parser scanned the section body unmasked, so a
  fenced or indented `- **REFERENCES**: [[target]]` — the obvious thing
  to write in an entity documenting the row syntax — became a real graph
  edge and auto-created a stub, while the strict validator, the link
  extractor, the rewriter and the dangling-link reporter all correctly
  treated that link as invisible. One path synthesising an edge from
  what every other path refuses to see is the asymmetry the one-
  definition rule exists to prevent. Real rows are untouched: the scan
  reads the masked body and takes every captured span from the original,
  so type normalisation, em-dash descriptions and ambiguous-delimiter
  warnings behave exactly as before. Inline code spans count as code
  here too: a row inside a multi-line span was invisible to the
  validator and every extractor while still building an edge.
- **Two more readers joined the one definition.**
  `filesystem::tier3::extract_tier3_refs` (the registry's Tier 3
  `[[scope/name:slug]]` scanner) and health's `enum_from_neighbour`
  bullet harvest both read raw text; a reference or a legal value
  written inside a code sample counted as real. Both now mask.
- **HTML export stops rewriting wiki-links inside code.** The
  exporter's `[[…]]` resolution was a hand-rolled string walk with no
  masking, so a fenced or indented code sample documenting wiki-link
  syntax came out as a rendered link — or marked `*(unresolved)*` —
  inside `<pre><code>`. It now scans the same masked view every other
  reader uses and slices from the original, leaving code byte-identical
  while prose links resolve exactly as before. The renderer's parser
  options are derived from the engine's one dialect rather than
  rebuilt, so a flag added to the reader reaches the renderer too.
- **Merge-conflict detection reads frontmatter too, and is no longer
  blinded by it.** The guard that refuses an entity file carrying git
  conflict markers now scans one rejoined view — raw frontmatter plus
  masked body — instead of masking the whole file. Two consequences:
  markers written into the frontmatter are caught for the first time
  (git writes them wherever the hunks fall), and a conflict triple that
  straddles the `---` terminator is caught as well. Previously a
  frontmatter value that read as a code-fence opener could hide the
  markers, and the file would load with both merge sides fused into one
  body — the outcome the guard exists to prevent. The complement is
  unchanged: a fenced code example documenting conflict markers in a
  section body still does not trip it.
- **A mem rename no longer leaves dangling cross-mem links behind.**
  The mem sweep's wiki-link rewriter takes whole entity files, and
  masked them as markdown; a frontmatter value that read as a fence
  opener blanked the body, so the scan found no links and the rewrite
  reported zero changes — indistinguishable from having nothing to
  rewrite. It now masks the body only.
- **`[[]]` is visible to every path.** The wiki-link pattern the
  extractor uses accepts an empty target, so an empty link routes to
  the same typed refusal the strict validator already emitted instead
  of being invisible to one side of the seam. The read-side lenient
  scanner sees it and decodes nothing, as it does for any target it
  cannot resolve.
- **The build brief tells the truth about its destination, its source and
  its anchor names.** A binding scaffolded before its mem exists (an
  order `projection init` deliberately allows) rendered a brief whose
  whole mandate is "mutate the destination", with nothing saying the mem
  was not there — the agent found out on its first write. The Destination
  block now names the absence and a remedy verified to work in the
  reader's own workspace shape: `mem init` alone in a mem-repo workspace
  that already admits the name, the `workspace allow-create` pair where
  it does not — both steps naming one concrete schema pin the reader can
  copy, resolved from the registry, rather than a `<name@version>`
  placeholder they would have to fetch vocabulary for — and, in a
  filesystem-mem workspace, which holds one mem,
  re-declaring the binding, because the record's folder decides which
  mem's anchors resolve and editing `destination_mem` in place leaves
  every anchored write refusing. A source pointer resolving to nothing on disk is
  named as such, and the Sources block prints the pointer it is talking
  about. And the provenance block promised that an undeclared anchor
  `source` name always refuses; that check fires only for anchors
  carrying a producing binding, and an unknown name over a path that
  resolves workspace-relative is accepted on purpose — so a legacy anchor
  whose binding was renamed keeps writing. The brief now states both
  halves of that contract.
- **`memstead projection init` warns when the declared source does not
  exist.** Declaring a not-yet-present tree stays legal; the silence was
  how a mistyped answer produced a binding that could never yield
  anything.

### Fixed
- **Half the guide's own example was neither run nor pinned.** The printed
  job has two steps; the harness exercised the first and pinned four lines
  from it. A grade ran nine mutations against the second — the step the
  guide calls "what makes the gate trustworthy" — and all nine passed,
  including deleting the step outright, inverting its comparison, and
  dropping `set -o pipefail` so exit 6 stops propagating through `tee`.
  The harness now **executes** that step's script, lifted out of the
  guide's own YAML, against a clean run (must pass) and an inconclusive
  one (must fail) — the case it exists to catch. Pinning proves a step is
  printed; running it proves it works.
- **The verify-in-CI guide's own job passed runs the same guide said were
  not gateable.** Exit `0` means "recorded no findings", which an
  `inconclusive` pass also does — a facet with no readable change signal, an
  empty scope, a graph-source binding. The printed workflow branched on the
  exit code alone, so it went green on exactly those. It now reads
  `rollup.verdict` in a second step and fails on anything but `clean`, and
  the outcomes table says plainly that exit 0 is necessary, not sufficient.
  The underlying gap — the exit-code contract has no third value — is
  recorded in the backlog as an operator call on the external contract.
- **A corrupt anchors sidecar produced a red CI build blaming the mem.** The
  anchor readers degrade a malformed sidecar to "no anchors" — right for a
  reader, wrong for anything concluding from the absence of anchors. A
  fidelity pass read every artifact as uncovered, recorded that as findings
  and exited 6, with nothing on stderr: "no anchors parsed" and "no anchors
  exist" are different facts and only one is the mem's fault. `verify` now
  asks `Engine::anchors_sidecar_error` first and refuses with
  `ANCHORS_SIDECAR_UNREADABLE`. The diagnostic is general — any caller that
  must not confuse unreadable with absent can ask.
- **"Verify is read-only" was false on eleven surfaces, including the ones
  agents read.** Verify mutates no entity, but a completed run records its
  findings store, backfills observed content hashes onto hash-less anchors,
  and writes a `#verified` baseline. The claim is corrected everywhere it was
  made — the CLI's own clap comments (which regenerate into the published
  reference twice), the fidelity-contract page's opening, the glossary, the
  binding-format generator and its JSON schema, the plugin README and `sync`
  skill, and the verify brief an agent reads at run time. Two grading rounds
  were needed to find them all: the first swept the obvious ones, and the
  page that still contradicted itself top-to-bottom survived it.
- **The rollup could render `clean` on a change-blind binding.** It read the
  medium's capability row, which says a `codebase` source *can* signal
  change — while a binding declaring `change_detection: "none"` resolves that
  medium to no strategy at all. Such a run printed a green verdict above a
  body that said "freshness unknowable" two screens down. The derivation now
  reads the resolved signal, so a binding that asked its medium not to report
  change is `inconclusive` and says which facet and why.
- **The fidelity contract named its remaining caps.** The page now also
  states that an mtime `#synced` baseline does not survive a fresh
  checkout, which bounds what a CI gate can honestly claim. (It named
  graph-medium verify as a cap too; that one was fixed rather than
  documented — see the graph-fidelity entry above.) It
  also says outright that verify **writes**: a findings store, an anchor
  hash backfill, and a `#verified` baseline.
- The fidelity-contract page has claimed since it was written that the
  report "opens with a rollup verdict and the top concrete actions". No code
  produced one. It does now — the docs stopped being wrong by the code
  catching up, not by the claim being deleted.
- **The backfill path named a subcommand that does not exist.** The
  fidelity report and three health findings told the reader to run
  `memstead projection sync <binding>`; the CLI has no `projection sync`
  verb — the sync brief is `memstead projection brief <binding> --sync`.
  Four printed sites corrected, the pinning test with them.
- **Superseded `default@1.0.0` citations** in the repo README, the CLI
  crate README, `docs/build.md`, `docs/workspace.toml.example`,
  `docs/sizing-curve.md`, the MCP and schema crate READMEs,
  `examples/README.md`, the plugin setup skill's README and the
  reconstruction proof's recipe — every one taught a schema pin the
  shipped binary no longer writes. (The same misstatement inside the
  sealed built-in schema packages is deliberately left alone: their
  content is hash-pinned by the retention gate.)
- **A refusal offered a remedy that refuses.** `projection brief <binding>
  --sync` and `projection advance` on a binding with no sync block named
  `projection enable sync <binding>` unconditionally — but over a medium
  whose capability row cannot carry sync (a `web` source), that command
  refuses too, bouncing the reader from refusal to remedy to capability gap
  with nothing that closes it. The absent-operation refusal now validates a
  candidate carrying the operation — the same question `enable` asks — and
  names the gap directly where the medium cannot carry it, keeping the
  one-command remedy everywhere it is honest. `concepts/fidelity-contract`
  said web-medium sync is refused "at declaration time, not at run time";
  `projection init` in fact scaffolds build-only with a warning and the
  refusal arrives when sync is asked for, which is what it now says.
- **`/ingest --clear` handed a first-session reader an engine internal.**
  In a filesystem-mem workspace — the shape `memstead quickstart`
  produces — the router echoed the engine's `VALIDATION_FAILED: memstead
  mem delete requires a mem-repo workspace … is filesystem-shaped`, which
  names a workspace shape the reader never chose. It now says what is
  true: such a workspace holds one mem, so there is no paired process mem
  to clear, and starting the build over means removing `.memstead/` and
  the mem's folder and re-running `quickstart`.
- **The crate READMEs and the installer offered only the empty-directory
  entry.** `memstead-cli`'s `## Start`, the `memstead-mcp` wiring
  section, and `install.sh`'s next-step line now name
  `memstead quickstart --repo .` beside it.

## [0.9.0] - 2026-08-19 (cut 2026-08-19, never published; its content ships in 0.10.0)

### Added
- **A pilot-grade GitHub-issues mirror** (`scripts/mirror-issues.mjs`):
  mirrors any repository's issues (body, comments, labels, state, dates)
  one-file-per-issue into a dedicated git repo a normal `filesystem`
  binding consumes — deterministic re-runs, updatedAt-incremental,
  `--full` refetch-and-prune. Deliberately NOT a stable `memstead` CLI
  surface: the tool marks itself pilot-grade, names the open
  forge-medium design questions, and states the freshness gap (the
  mirror is as fresh as its last run; nothing measures it against
  GitHub) at every point of use.

### Changed
- **Anchor artifact paths speak the source dialect.** An anchor's
  artifact path now resolves source-relative first — joined onto the
  pointer its `source` name declares in the mem's bindings, out-of-root
  pointers included — with the workspace-relative form as the fallback
  when the join does not resolve; a path resolving under both joins goes
  to the source-join, deterministically. Anchors without a `source` name
  observe workspace-relative exactly as before. This makes the dialect
  every other binding surface speaks (scope globs, the brief's path
  list, disposition artifact ids) the correct one for anchors too, with
  zero migration of existing sidecars.
- **Write time resolves or refuses.** A path-grain anchor whose artifact
  resolves under no candidate join refuses `INVALID_ANCHOR`
  (`ArtifactUnresolvable`) with every candidate tried in the payload —
  a mutation never stores a silently dead (orphaned-at-birth) anchor.
  The gate skips only when it cannot know: no workspace root, or an
  unreadable binding store.
- **Rendering a rotation brief is a pure read.** `projection brief
  --all` no longer advances the round-robin cursor or per-pair backoff;
  taking the rotation slot is the new explicit `--consume` flag
  (requires `--all`), which the sync skill's loop driver and the ingest
  router pass. The JSON envelope gains `not_rotated`, naming every
  (binding, operation) pair the filter admits but the binding does not
  loop-declare, with the enable remedy; the markdown form prints the
  same as stderr notes.
- **A foreign or garbage-collected sync baseline reseeds instead of
  degrading.** A git-shaped `#synced` baseline the source's repo does
  not contain now reseeds at HEAD (one honest full re-roam, then normal
  change detection) instead of reporting "git signal unavailable"
  forever; the reseed message states the foreign-baseline case
  honestly. `projection brief <id> --sync` on a sync-disabled binding
  refuses `PROJECTION_SYNC_NOT_ENABLED` with the enable remedy in
  `details`.
- **The brief names sources by their declared name** (`**main-app**
  (codebase, primary)`) in the Operative-data section, matching the
  provenance section's instruction; the zero-artifact `projection
  advance` says "No artifacts were presented this pass" instead of
  claiming disposal of nothing.

### Fixed
- **A sealed schema package carries the generation its content was
  written in.** `schema install` used to stamp every unmarked package
  with the current-language format marker — a legacy builtin sealed
  onto `__MEMSTEAD` (or exported into an archive) read back with every
  bare metadata field flipped from required to optional, the exact
  silent flip the 0.6.0 marker contract promises cannot happen. The
  seal paths now carry the source's generation as-found: a legacy
  package seals unmarked (absence IS its legacy claim), a
  current-generation builtin's marker travels with it, and only the
  authoring resolver — which just validated the package under the
  current language — mints a new marker. Workspaces that installed a
  legacy package on an affected engine may hold a mis-stamped seal:
  the affected window, the detection one-liner, and the reinstall
  repair are documented in the docs-site schema-authoring guide
  ("Repair: mis-stamped legacy seals"); `schema install --help`
  points there.
- **Hydrating an archive with an unknown `format` refuses typed.** The
  byte-hydration path (`Engine::from_archive_bytes`, the wasm
  package's `fromSnapshot` included) never consulted the format
  predicate — an archive rewritten to `format: 99` hydrated and served
  every entity. It now refuses with the accepted formats named; every
  reader gate consults the one predicate.
- **`memstead_search` with a mem filter naming no visible mem refuses
  `UNKNOWN_MEM`** instead of succeeding with 0 hits and a
  missing-index warning — an empty result now always means a valid mem
  with no matches, matching every other mem-naming surface.
- **Per-entry batch notes survive on the git-branch backend.** All
  three batch operations (create, update, relate) routed per-entry
  notes through a documented no-op; they now ride the one batch
  commit's note record as `<id>: <note>` lines, retrievable via the
  notes surface. A batch with no notes carries no note record.

### Removed
- **The `memstead-swift` UniFFI crate left the workspace.** Its sole
  consumer — the native macOS app — was retired on 2026-08-18, so the
  in-process embedding surface goes with it: the crate, the xtask UDL
  reference generator, the generated UniFFI docs page, and the parity
  matrix's UniFFI column are all removed. Every remaining engine
  consumer is subprocess (MCP/CLI), HTTP, or wasm; `git log` preserves
  the in-process embedding implementation for any future embedder.

## [0.8.1] - 2026-08-18

### Added
- **The entity envelope answers "what depends on this?".** Every
  `relationships[]` entry now declares its `direction`; a default read
  carries the entity's own outgoing edges (`direction: "out"`, endpoint
  under `target`), and `include_relations: true` adds the incoming
  edges (`direction: "in"`, endpoint under `from`) to the structured
  channel — previously the array was silently one-directional, and an
  agent branching on the envelope saw half the neighbourhood with no
  signal that half was missing (cold-start 0-8-0, F15).
- **`origin` is rendered at the shared envelope layer**, so every
  surface that composes an entity read carries the trust class — the
  CLI's `--json` read included, which previously omitted it while the
  guides promised it on "every read surface"; a script branching on
  trust silently treated third-party content as first-party there
  (cold-start 0-8-0, F9/F13).
- **Folder mems can be re-attached.** `mem init --storage folder
  --location <dir> --reattach` (recovery `reattach` over MCP) adopts an
  existing folder mem — config, entities, and sync state untouched —
  instead of refusing with `CONFIG_ERROR`, closing the gap where
  `mem unregister`'s documented re-init promise held for git-branch
  mems only. The `CONFIG_ERROR` message now names that remedy.

### Changed
- **A batch rehearsal reports itself as one.** `batch-* --dry-run`
  renders "rehearsed — N item(s) valid, nothing written" with
  per-line "would create" markers, where it previously printed the
  same "applied — N item(s) in one commit" as a real run and left the
  reader to discover the empty graph themselves (cold-start 0-8-0, F5).
- **The `UNSUPPORTED_WORKSPACE_SHAPE` remedy names published API.**
  The lean-boot error pointed at a `mem-repo` Cargo feature that does
  not exist on the published crates and named a factory without saying
  how to wire it; it now names
  `memstead_git_branch::workspace_store::engine_from_workspace_root`
  and the `set_backend_factory` alternative (cold-start 0-8-0, F6).
- **The schema scaffold marks its required keys.** Every key a type
  file must carry (`name`, `description`, `when_to_use`, `sections`,
  `metadata_fields`, `title_weight`, `text_fields`,
  `hierarchy_relationship`) now carries the same `REQUIRED` prefix the
  manifest's `community:` block already used, so deleting one is an
  informed act rather than a validate-time surprise (cold-start
  0-8-0, F4).
- **`@memstead/wasm`'s compatibility note is version-agnostic** — the
  rule ("same number as the engine") no longer hardcodes an example
  version that goes stale one release later (cold-start 0-8-0, F8).

## [0.8.0] - 2026-08-15

### Added
- **`@memstead/wasm` joins the release line at 0.7.0.** The package ran
  on its own version track, which is how it came to sit at `0.1.2`
  against a `0.7.0` CLI — unable to read any archive that CLI writes —
  with nothing on either registry page saying so. It is version-matched
  to the engine now, its README states that plainly, and
  `release-verify.sh` compares it like every other channel instead of
  printing a bare number on a track of its own.
- **`@memstead/wasm` can enumerate a snapshot's entity ids** —
  `entityIds(mem?)` returns the sorted ids in a hydrated archive.
  Without it the package could not meet its own stated purpose: a
  browser handed only a `.mem` had no way to learn which ids exist, so
  every caller paired the archive with an id list generated by the CLI
  — defeating the point of shipping something self-contained.

### Changed
- **The HTML export renders declared section headings**, not the
  engine's storage keys — `Current State` where the schema author wrote
  it, rather than `current_state`. The export is the one artifact handed
  to someone with nothing installed, and the declared heading is the
  only place an author controls how their model reads to an outsider.
  Anchors are unaffected (they derive from entity ids).
- **Docs pages name the revision they were generated from.** Every
  footer read `Generated from dev on unbuilt` — placeholders that render
  like data, on a site whose pitch is that its pages are generated from
  the live source. The stamp is now injected by the deploy or derived
  from git, and a build that can determine neither fails rather than
  publishing an unattributable page.
- **No hand-written docs page states a skill count.** The index claimed
  eight against a generated six; the roster page derives its count, and
  a build step now fails if any hand-written page states one at all.
- **Hand-written guides pin the schema the shipped binary writes.**
  Sample commands carried `default@1.0.0`, so a copied `memstead init`
  pinned a mem to an older schema than the default.
- **`memstead_create`'s description shows the relation object
  literally** (`{to, type, description?}`, no source field — the new
  entity is the source), with the full shape and the sibling surfaces'
  different spellings on the `relations` parameter itself. Nothing is
  renamed on any surface.
- **The workspace shape is stated where the choice is made.** `memstead
  quickstart`, `memstead init`, and `memstead mem-repo init` each close
  their receipt with the shape they just created, one concrete thing
  that shape cannot do, and the exact command for the other shape. The
  fork was previously silent on both branches: a newcomer learned that
  `quickstart`'s workspace cannot consume the registry only when
  `memstead install` refused — after the workspace already existed and
  had been modelled.
- **`memstead-mcp`'s boot line names the shape it opened**, not the
  build it was compiled as: `boot: filesystem-mem workspace at …` or
  `boot: mem-repo workspace at …`. The full binary serves both shapes
  and previously logged `mem-repo` for either, which made a genuine
  `UNSUPPORTED_WORKSPACE_SHAPE` refusal read as spurious to anyone
  debugging from the log.
- **`memstead create --relation` works on filesystem-mem workspaces.**
  The guard was CLI-local — the shared `prepare_create` validates and
  materialises inline relations on any backend, and the MCP surface has
  been creating entities with their edges on this shape all along.
  `--help` no longer claims a mem-repo-only limit. (`--dry-run` remains
  unimplemented on that path and still refuses.)
- **`quickstart` names a check its own session can run.** The receipt
  still names the restart for what the restart does — registering the
  MCP tools — and additionally names two verifications that need no
  restart: `<wired-binary> --version` and `memstead overview`. An agent
  session that has just run onboarding cannot restart itself, so the
  last mile of the wiring was previously unverifiable from inside it.

## [0.7.0] - 2026-08-14

### Changed
- **The surfaces a newcomer reads stop withholding what they know.**
  From the 2026-08-13 cold-start run — an agent with no prior
  knowledge of Memstead, working from public surfaces alone. Every
  item here is a sentence that was missing, not a capability:
  - The installer's closing block names `memstead quickstart` as the
    next step, and prints the two plugin commands immediately above
    the `/setup` line that depends on them. It previously ended with
    "In Claude Code, run `/setup`" — a command that does not exist
    until a plugin the installer never mentioned is installed.
  - `batch-create`, `batch-relate`, `batch-update`, `install`,
    `uninstall`, `recover`, and `create --dry-run` say in `--help`
    that they are mem-repo-only, and name the fallback. All seven
    refuse at runtime on the filesystem-mem workspace `quickstart`
    produces — the workspace every getting-started surface leads to —
    and none of them said so before the refusal. (`create
    --relation` already carried the clause; these were the missed
    instances of an established pattern.)
  - The `schema new` scaffold shows the relationship keys whose
    defaults are not the permissive ones — `per_edge_description`
    above all, whose `forbidden` default refuses every
    `relate --description` on that type — plus `source_types`,
    `target_types`, `cardinality_per_source`, and `manual_authoring`,
    as commented lines. The scaffold teaches by example, so a key it
    omits is invisible; a field author hit 38 uniform refusals for
    one absent line.
  - The scaffold marks `community:` as required rather than "the
    defaults are fine" (it is required, and the comment read as
    permission to omit it), and points at the workspace's
    meta-schema as the exhaustive key reference.
  - `memstead type`'s footer no longer tells agents to call
    `memstead_schema` with a **type** name — that tool takes a
    **schema** name, so the hint sent an agent into a typed error on
    its first schema lookup.

### Fixed
- **A published mem now installs on the strength of the schema it
  carries.** `memstead install` could only install mems pinned to a
  schema the installing engine already had — in practice, only the
  built-ins. Every archive embeds its own schema and the archive
  validator read and accepted it, but nothing ever wrote that package
  into the storage the pin resolver consults, so the mount refused
  with `SCHEMA_NOT_FOUND` and advised installing a package that was
  sitting inside the archive. Three of the four mems published on
  memstead.io failed this way, and had since the first release. The
  install now stages the archive's embedded schema into the
  workspace's own schema storage before registering the mount, so a
  third party can publish under a vocabulary of their own authorship
  and anyone can install and read it — offline, with no manual schema
  step and no republishing.
  - Sealed content is read under the generation it was sealed in, by
    the same reader that admitted it: a package the archive validator
    accepts is a package the mount can be registered against. Keys
    retired after a package was sealed (`propagating_relationships`,
    the `optional:` polarity) keep their written meaning on the way in
    — the installing user is not the author and cannot fix a third
    party's bytes. Authoring is unchanged and still strict: `memstead
    schema validate` and `memstead schema install` refuse those keys
    by name so the author can act.
  - An archive whose embedded schema genuinely will not load now
    refuses with `EMBEDDED_SCHEMA_INVALID`, quoting the loader's own
    diagnosis, instead of `SCHEMA_NOT_FOUND` pointing at a package the
    archive contains. Nothing is mounted and nothing staged after such
    a refusal.
  - No leaf of the install flow reports `code: INTERNAL` any more.

### Removed
- The `<workspace>/.memstead.cache/schemas/` layer, which the schema
  registry and the publish-side collector both read and nothing ever
  wrote, together with the dead archive-extraction helper that was to
  have filled it and the `SCHEMA_CACHE_COLLISION` code that guarded
  it. It offered the appearance of a staging mechanism while the pin
  resolver looked elsewhere; there is now one staging path.

## [0.6.0] - 2026-08-10

**The doorway release.** A first-time schema author, modelling a domain the
project had never seen, hit a wall before writing a single entity. This release
takes the wall down, and it is the first release cut on the rule that made it
overdue: **a schema-language change means the next release is due within days**
— no released binary should refuse a key this repository's own examples,
built-ins, and `schema new` scaffold emit.

**The doorway itself** is the headline. Titles are display text — `Müller &
Söhne GmbH & Co. KG`, `Raum 2.OG rechts`, `RFC 2119 §5` all create and
render verbatim, deriving their slug exactly as the pipeline always did, with a
lossy derivation now *warning* rather than refusing. And one polarity rule
covers both declaration kinds: **a section or metadata field is optional unless
it declares `required: true`** — no more silent default on one side and an
explicit key on the other. Around them, the refusals themselves grew up: schema
validation reports every violation in one pass instead of the first, two
refusals now name the fact that would let the caller recover, a binding's scope
excludes the engine's own files, and the friction ledger records *why* a
refusal happened.

**Second beat: a deadline becomes a first-class axis.** A type declares
`due: {date_field, status_field, open_values}` and `memstead due` renders one
deterministic brief across every mounted mem that declares it — the engine
learns one declaration, not one domain. `obligation@0.1.0`, the first
non-software built-in, is that axis's first declarer: the
document-and-deadline pattern (a dated duty with a stated consequence, the
parties, the agreement, the decision trail) with nothing in it naming a domain
or jurisdiction. `export --format html` completes the beat from the other end —
one self-contained file, zero network requests, handed to a person who has
installed nothing. The docs now state the operating model these three assume:
the agent writes, the engine enforces, and a periodically-invoked agent run
measures and advances — the engine does not calculate, and recurrence is the
loop's property, not a missing engine feature.

**Third: the field's friction, closed.** The agent-trust bundle that preceded
the doorway — repair below boot, boot failures that name their cause, anchors
that resolve per medium, rehearsal as the default for batch writes, atomic
`memstead_relate`, read-mems as ordinary mounts, mem rename, dev builds that
identify themselves — plus the fixes the dogfood loop surfaced along the way.

**Breaking changes** (pre-1.0, but an upgrade needs to see them): the metadata
polarity flip retires `optional:` in favour of `required:` — authored schemas
refuse it with a one-sentence inversion, while sealed packages keep their
written meaning through a format marker, so nothing flips silently;
`memstead_relate` takes a `relations: [...]` list instead of a single triple;
and legacy `readMems` config entries migrate one-way to mounts at boot. Every
built-in that changed shipped a *new* version — every prior version stays
byte-sealed and loadable, so out-of-repo pins keep working unchanged.

### Added
- **`export --format html` — a read surface for non-operators.** One
  self-contained HTML file per mem: every entity as a section (title,
  metadata table, sections rendered from markdown), a type-grouped
  navigation index, and the mem's identity block (title, description,
  subject, schema, export date, and — for read-only mounts — the
  third-party trust class). Wiki-links and typed relationships
  resolve to in-document anchors; cross-mem references render
  labelled, never as anchors; stubs render marked. Self-containment
  is a hard line: zero network requests on open — raw HTML in user
  markdown is escaped as text, and external images degrade to plain
  labelled links (an `<a href>` stays clickable; nothing fetches).
  Byte-deterministic given store and export date. Backend-uniform,
  CLI-only (the export family's surface policy) — a file you hand to
  a person: no server, no account, no installed anything.
- **The docs state the operating model — the agent loop is the
  runtime.** README gains "How a Memstead system runs" (the agent
  writes, the engine enforces, and a periodically-invoked agent run
  measures, maintains, and advances what needs advancing — curated
  by agents, enforced by schema, run by the agent loop) and the
  honesty list gains the computation boundary: **the engine does not
  calculate** — it can know a statement is due, hold every input,
  and name what is missing, and producing the output is the agent's
  work. VISION states the same model beside the freshness problem.
  Scheduling, notifications, and recurrence are the loop's
  properties, not missing engine features.
- **`obligation@0.1.0` — the first non-software built-in schema.**
  The document-and-deadline pattern: `obligation` (a dated duty with
  a stated consequence — a liability that forfeits, not a target
  that slips), `party`, `commitment` (the modelled agreement,
  distinct from the artifact evidencing it), and `decision` (the why,
  with its rejected alternatives). Nine typed relationships
  (CONCERNS, OBLIGES, EVIDENCED_BY, ARISES_FROM, REPLACES, BLOCKS,
  PARTY_TO, PART_OF, plus alias REFERENCES with the wildcard
  cross-mem grant, so an obligation mem cites into a mem of any
  schema). The obligation type declares the `due:` axis — the
  due-brief's first declarer — plus block-tier `requires_when`
  (completed_on when done; responsible when criticality is high) and
  a block-severity `required_outgoing` to its subject. Recurrence is
  a label for the maintaining agent, never engine automation. Nothing
  in the schema names a domain or jurisdiction — it is deliberately
  the pattern many domains fork. Doubles as the doorway bundle's
  integration fixture: exemplar titles exercise the widened title
  grammar and fields the flipped `required:` polarity.
- **The due-brief: a schema declares its deadline axis, the engine
  renders it.** A type can declare `due: {date_field, status_field,
  open_values, lead_section?}` — validated at schema load with the
  loader's usual recovery quality (and report-all accumulation) — and
  `memstead due [--within <window>] [--mem <name>]` renders one
  deterministic brief over every mounted mem whose schema declares
  the axis, writable and read-only mounts alike: open entities whose
  date falls inside the window or is already past, **overdue first
  and marked**, then ascending by date (ids as tiebreaker), each
  entry carrying id, title, date, status, and the lead section's
  content. Third-party (read-only) entries carry their origin label
  and quote their content — a stranger's mem states a deadline, it
  does not instruct. Windows are relative (`90d`, `6m`, `2y`;
  **default 90d**); everything overdue is always included. The
  renderer is one shared engine entry point, so the CLI and UniFFI
  (`due_brief`) serve byte-identical content; there is deliberately
  no MCP tool (briefs are the CLI/app family — the MCP instructions'
  CLI-companion note names the verb). The engine never advances a
  date: recurrence is the agent loop's job, by design.

### Changed
- **Metadata fields become opt-in required — absence means optional,
  everywhere.** One rule now covers both declaration kinds: **a
  section or metadata field is optional unless it declares
  `required: true`.** `MetadataFieldDef` gains `required` (defaulted,
  documented in the generated meta-schema); the retired `optional:`
  key refuses on every authoring/install path with a one-sentence
  inversion fix (delete `optional: true`; replace `optional: false`
  with `required: true`), while **sealed** schemas carrying it keep
  loading with inverted-but-equivalent semantics. Because an absent
  key used to mean *required* and now means *optional*, sealed
  packages gain a format marker (`schema-format.json`) written by the
  install/seal path from this change on — **an unmarked sealed
  package keeps its legacy written meaning (absence = required), so
  nothing silently flips in either direction.** Built-ins migrate by
  version bump per the append-only retention manifest:
  `default@1.3.0`, `project@0.4.0`, `software@0.4.0` ship in the new
  language; **every prior version stays byte-sealed and loadable, so
  out-of-repo pins on earlier versions keep working unchanged.**
  `quickstart` pins `default@1.3.0`; the `schema new` scaffold now
  teaches the polarity with one required and one optional field.
  A required field with a `default_value` is auto-filled and never
  refused — required-with-default means "always present", not
  "caller must type it".
- **Titles are display text: the grammar widens, the slug stays, the
  divergence warns.** A title is now any single-line text —
  `Müller & Söhne GmbH & Co. KG`, `Raum 2.OG rechts`,
  `Anhang 4a – Übersicht`, `Acme Inc.`, `RFC 2119 §5` all
  create, render verbatim as the H1 and on every read surface, and
  derive their slug exactly as the permissive pipeline always did
  (characters outside Unicode alphanumerics/whitespace/hyphen
  dropped, whitespace to hyphens, lowercased). When the derivation
  drops characters, the response carries the new typed warning
  `TITLE_CHARS_DROPPED_FROM_SLUG` naming the dropped characters and
  the derived slug — the title↔id divergence stays visible, it just
  stops being fatal. `INVALID_TITLE` refusals remain for control
  characters, titles whose slug derives empty (`§§§`), and over-long
  composed ids. Every title the old grammar admitted produces a
  byte-identical entity; the slug and wiki-link grammars are
  untouched (`[[Natural Title]]` still refuses — link by slug). The
  `TITLE_GRAMMAR_RULE` sentence moved at every embedding site (CLI
  help, MCP descriptions, conformance tests, API reference).

### Fixed
- **A machine with no configured git identity can create a mem
  again.** Ref transactions write a reflog, and the reflog entry's
  committer was sourced from the ambient git config — so on any
  environment without a global `user.name` / `user.email` (a fresh
  laptop, a container, a CI runner) the very first step of
  `memstead quickstart` refused with `MEM_ERROR: … ref transaction
  rejected: The reflog could not be created or updated`. The engine
  already signs its *commit* objects as `engine <noreply@memstead.io>`
  rather than borrowing the user's identity; the reflog now does the
  same, so mem-repo bookkeeping no longer depends on ambient config in
  either place. Nothing about user-authored content changes — the
  author identity on content commits is untouched.
- **Ref-transaction failures name their cause.** The gix errors behind
  a rejected transaction are headlines over a `source()` chain, and the
  conversion rendered only the headline — "The reflog could not be
  created or updated" with the reason deleted. Every such conversion now
  renders the full chain, so the message above arrives as "… : reflog
  messages need a committer which isn't set" and is diagnosable from one
  line.
- **Two source comments no longer describe retired behaviour.** The
  `schema new` scaffold's annotation on `no_self_loop_relationships`
  claimed community-signal propagation — the exact promise the
  `propagating_relationships` rename retired; it now states the
  field's single effect (self-loop refusal on relate) in agreement
  with the `no_self_loop_relationships_effect` note the schema
  response serves. The slug pipeline's doc comment claimed
  Obsidian-style `[[<title>]]` authoring "round-trips without lookup"
  generally; it now states the property's real scope — it holds for
  titles already in slug form (case-less scripts, lowercase
  single-token Latin), while any other title derives a different slug
  and the strict wiki-link decoder refuses the natural form. No
  behaviour changed.

### Changed
- **The friction ledger records why a refusal happened.** For refusals
  whose typed envelope carries a closed, engine-owned reason
  discriminator (today `INVALID_TITLE` — `invalid_chars` /
  `control_chars` / `id_too_long` / `empty` — and
  `MEM_PATH_NOT_ALLOWED` — `no_allowlist_configured` / `no_match` /
  `outside_workspace`), the ledger entry now carries that reason and
  `health --include friction` (CLI and both MCP flavours, one shared
  summary) breaks the code's count down by reason under `by_reason`.
  Refusals without a discriminator record exactly as before — no
  field, no placeholder — and pre-change ledger lines keep parsing
  and counting. The privacy hard line is enforced by construction:
  reasons enter the writer only as `&'static str` selected from a
  per-code vocabulary table (`closed_reason`), so a caller-influenced
  value can select from but never extend the closed set, and the
  module contract now states that vocabulary rule instead of
  enumerating the record's fields.
- **A binding's scope excludes the engine and states its own reach.**
  The engine's own state — `.memstead/`, `.memstead.cache/` (by name,
  wherever they appear), and every mount's *resolved* storage
  location (mem-repo working copy, folder-mem root, archive file) —
  is excluded from every strategy's input set unconditionally: the
  exclusion is not a configurable deny entry, an explicit allow glob
  does not admit it, and it applies identically to the mtime
  enumeration and the git diff pathspecs, so the coverage denominator
  is strategy-invariant and `projection verify`'s own findings store
  never enters its next run's input. Freshly scaffolded
  `codebase`/`filesystem` bindings additionally carry default
  `deny_paths` for platform/tooling debris (`**/.DS_Store`,
  `**/.git/**`, `**/node_modules/**`, `**/Thumbs.db`) —
  **materialised into the record at scaffold time, not injected at
  load**, so the author can see and delete them, and bindings created
  before this change keep behaving exactly as recorded. `projection
  init` whose resolved medium base falls outside the workspace root
  now warns, naming the consequence (workspace-relative `../…`
  artifact ids; source-relative anchors resolving as orphaned) while
  still succeeding.
- **Two refusals now name the fact their caller needs to recover.**
  `MEM_PATH_NOT_ALLOWED` with reason `no_allowlist_configured` names
  the concrete grant command (`memstead workspace allow-create
  '<pattern>' --schema <name@version>` / MCP
  `memstead_workspace_allow_create`; the delete table names
  `allow-delete`) in both the prose and a structured
  `details.remedy` — the cold-start dead-end where the second
  command of a fresh workspace refused without naming the way
  forward is gone, while the default-deny posture stays. `no_match`
  gets its own sentence (rules exist, none matched — with the
  configured patterns and the covering-rule remedy);
  `outside_workspace` gains no remedy, since adding a rule would not
  fix it. `ENTITY_ALREADY_EXISTS` names the title of the entity
  occupying the id (`details.existing_title` /
  `details.existing_is_stub`, mirrored in the message) on every
  producer — create, batch create, rename — so colliding titles that
  derive the same slug are diagnosable from the refusal alone; a
  stub occupant says it is a stub instead of rendering an empty
  title.
- **Schema validation reports every violation at once.** The schema
  loader (shared by `schema validate`, `schema install`, workspace
  boot, and every other loader entry point) now accumulates all
  semantic violations found on successfully parsed structure and
  refuses once, each violation keeping its full recovery material
  (offending object, declared/allowed set, nearest-match suggestion).
  A seven-type schema with violations spread across its files is
  fixed in one edit instead of one validate round per violation. A
  single violation reports exactly as before — never as a one-element
  list — and structural failures (unparseable manifest,
  declared-vs-found type-file mismatch) still short-circuit, since
  everything downstream of them would be noise. Accumulated order is
  deterministic (declaration order; type files sorted by name).
- **The batch family's no-dry-run contract is reversed: rehearsal now
  covers the whole write surface.** `batch-create` / `batch-update` /
  `batch-relate` accept `--dry-run` (engine: a batch-level `dry_run`
  parameter): the FULL validation pass runs — intra-batch reference
  resolution, in-order relate semantics, report-all refusals — then
  the batch stops before any write and reports the would-be per-entry
  receipt with the marker form's empty `commit_sha`. An illegal batch
  refuses with the identical per-entry envelope the real call
  returns. The old contract ("the batch family has no dry-run") was
  set when the family was pure bulk-ingest tooling; pre-validating a
  whole multi-entity build before entity one lands is precisely
  batch-shaped, so the contract is deliberately reversed rather than
  honoured. `memstead_relate` (MCP) and `memstead relate` (CLI) gain
  `dry_run` the same way — a rehearsed relate reports the would-be
  edge and would-be auto-stub (reported, never created), and a
  rehearsed illegal relate refuses exactly as the real call would.
  The filesystem MCP flavour keeps its typed `UNSUPPORTED_PARAM`
  refusal (now also on relate) so no surface silently ignores the
  flag. The rehearsal contract — identical validation, observable
  zero side effects (git refs, working tree, `.memstead/`
  byte-identical), marker form on every rehearsed response — is now
  asserted by tests across create, update, relate, and the batch
  family, including against quarantined and read-only mems.
- **`propagating_relationships` renamed to
  `no_self_loop_relationships` — the name stops lying.** The field's
  only functional effect was always the self-loop refusal on
  `memstead_relate`; its name promised propagation the engine never
  performed, and two external schemas were designed around the
  misreading. The new key says exactly what it does and is now
  optional (empty lists can simply be deleted). The old key refuses
  at authoring/install load with a typed error naming the new key —
  one mechanical rename per schema — while SEALED content (compiled
  built-ins, installed refs) keeps loading with the old key
  translated, so shipped versions never break (install-time strict,
  sealed-tolerant). On a workspace where one mem pins an old-key
  authored schema, that mem quarantines with the rename error as its
  reason (`SCHEMA_LOAD_FAILED`) while every healthy mem serves —
  broken authored schema packages in general no longer take the
  workspace down (the schema-dir walk skips-and-records instead of
  failing boot). Every built-in that carried the old key ships a new
  version with the new spelling (default@1.1.0, engineering@0.2.0,
  ingest@0.3.0, planning@0.3.0, project@0.2.0, software@0.2.0 —
  ingest@0.3.0 additionally declares its three entry types `leaf`);
  the old versions stay sealed and loadable per the retention
  manifest. `memstead quickstart` now pins the current default
  generation.

### Added
- **Dev builds are distinguishable: every version surface carries the
  full build version.** Between releases every dev build reported the
  same crate semver, so the "engine version changed → re-read the
  tool roster" hint and the `ENGINE_VERSION_SKEW` stamp comparison
  could never fire in dogfood or field use. A build script in
  `memstead-base` now best-effort captures the git commit at build
  time (short sha, `-dirty` suffix on a modified tree; empty — and
  harmless — outside a git checkout, e.g. crates.io builds), and
  `build_info::full_version()` renders `<semver>+g<sha>[-dirty]`.
  Consumers: CLI `--version`, both MCP flavours' `serverInfo.version`
  (the full server additionally appends a runtime `Build: …` sentence
  to its instructions when a sha exists; the compile-time semver line
  is unchanged), the overview's `_engine_version`, and the per-mem
  mutation stamp — whose skew comparison now compares full strings,
  so a rebuild between mutations fires the existing warn-tier,
  non-blocking hint. Old plain-semver stamps compare against the full
  value and may fire once — desired, no migration.
- **A pinned built-in with newer generations says so:
  `SCHEMA_GENERATIONS_BEHIND`.** A new default (ungated, warn-tier,
  never blocking) health signal: a mem whose pinned schema resolves
  from the built-in catalogue while the catalogue registers at least
  one strictly-higher version (real semver ordering) surfaces a
  warning naming the pinned ref, the newest available version, and
  the migration verb (`memstead mem set-schema`). The pin keeps
  working — retention seals every shipped version. Locally-installed
  (workspace-storage) pins are silent: the engine only knows
  generations for built-ins. Rides the health JSON `warnings` and
  both markdown renderers, like the skew hint.
- **The check operation: "checked and sound" vs "never checked" vs
  "checked, but changed since" is derived, never declared.** A new
  verb — `memstead_check` (MCP, both flavours; the deliberate single
  tool addition of the agent-trust bundle) and `memstead check`
  (CLI) — records "entity E checked, verdict ok | failed, via method
  M" as an engine-recorded act carrying mutation-provenance identity
  (actor, client, caller-declared role) and the entity's
  `content_hash` at check time. Checking mutates nothing: entity
  markdown, `_hash`, and mem commits are untouched — that
  non-mutation is what makes staleness computable. Records append to
  the workspace's check ledger (`.memstead/state/checks/`,
  append-only, no rotation; persistence failure refuses
  `CHECK_NOT_RECORDED` — never best-effort); a newer check
  supersedes older ones for state derivation but never erases them.
  Derived check state — `never_checked` | `checked_ok` |
  `check_failed` | `check_stale` (entity changed after its last
  check, computed by hash comparison) — serves in the entity read's
  opt-in `mutation_provenance` block alongside the newest check
  record. The verdict vocabulary is closed (`ok` | `failed`;
  `INVALID_VERDICT` names it); unknown entities, read-only and
  quarantined mems refuse typed. A check with an unspecified role
  records honestly but cannot confirm independence downstream.
  The `checks` health axis aggregates per mem: counts of the four
  derived states plus the author≠checker independence gate over
  ok-checked entities — the entity's created-by identity compared
  against its newest check's recorded identity (`self_checked` when
  equal: twice-asserted, not verified; `confirmed_independent` when
  different; `unconfirmable` for an unspecified-role check or an
  unknowable author) — the first real gate built on recorded
  mutation provenance, computed from records, never from fields.
  And binding-less verification no longer observes-and-forgets:
  `memstead verify-anchors` persists its flagged findings (drifted /
  unresolvable) under a mem-scoped `standalone` key in the findings
  store — a keyspace that can never collide with a binding's
  `hash(D)` and never shares its file — and the next pass re-serves
  them as `already_seen` (a repaired source closes its finding).
  Binding-backed findings flows are byte-untouched. And process-mem
  pairing is declarative: a destination mem's config can declare its
  process mem (`processMem` in the mem config) — the declaration wins
  over the binding-name convention through one shared resolution
  function serving both the brief renderer and the open-questions
  health axis, which now pairs even with no binding at all; a
  declaration naming an unmounted mem surfaces as the typed
  `DECLARED_PROCESS_MEM_MISSING` finding, never a silent fallback.
  Without a declaration, name-derivation behaves exactly as before.
  Gate-hardening from the plan's own grading: the CLI's folder-backend
  mutation paths now record their client identity (previously only
  mem-repo commits carried `Client:`), and the independence gate
  treats a record with an unrecorded client half as `unconfirmable` —
  a same-binary author+check can never read as independent.
- **Mutation provenance: who acted, in what role — recorded, not
  declared.** Every mutation records a caller-declared role from the
  closed vocabulary `author` | `checker` | `verifier` (or
  unspecified) immutably alongside the mutation, extending the
  existing trailer/ledger mechanism: a `Role:` commit trailer on
  mem-repo backends, a `role` field in the folder JSONL ledger — one
  shape across backends, absence recorded as absence. Declared per
  call (a `role` parameter on all five MCP mutation verbs) or per
  session (`--role` on both binaries; per-call wins); unknown values
  refuse `INVALID_ROLE` naming the vocabulary; omitting the role is
  legal forever and records unspecified — never refused, never
  defaulted to a real role. The entity read serves the derived
  record opt-in (`include_provenance` on `memstead_entity`,
  `--provenance` on `memstead entity`): a `mutation_provenance`
  block with `created_by` and `last_modified_by` — actor, client,
  role, timestamp, backend reference — derived from append-only
  history; when the recorded story does not start at creation,
  `created_by` is absent and `story_truncated` is true. Default
  responses stay byte-unchanged, and provenance never participates
  in entity markdown or `_hash`. Trust model: roles are
  caller-declared but tamper-evident — bound to specific operations
  in history no verb can edit afterwards, so process gates compare
  recorded identities across operations instead of trusting
  self-written metadata fields.
- **Derivation staleness: "my source changed" is computed, never
  stamped.** A schema can declare a rel-type `derivation: true` —
  the source derives from the target. Explicitly writing such an edge
  (create relations, update declare_relations, relate, and every
  batch sibling) records the target's current content hash as the
  edge's baseline in an engine-owned sidecar
  (`.memstead/derivations.json`, the anchors precedent: same-commit
  staging, invisible in the markdown, excluded from `_hash`). The
  include-gated `stale_derivations` health axis reports every such
  edge whose target's current hash differs from its baseline —
  "source S is stale against target T" — and edges with no baseline
  as `unbaselined`, distinctly, never fabricated as fresh or stale.
  Re-asserting the edge via `memstead_relate` refreshes the baseline
  as the duplicate-add's one effect — the agent's explicit "reviewed,
  still holds" — with the refresh STATED on the response
  (`DERIVATION_BASELINE_REFRESHED` + the sidecar commit's sha, `_hash`
  and markdown untouched); undeclared rel-types keep today's exact
  no-op. Warn-tier forever: staleness is a review signal, never a
  write-block. This delivers, properly declared, the behaviour the
  retired `propagating_relationships` name falsely promised.
- **Open-questions axis: a mem can enumerate what it does not know.**
  `memstead health --include open_questions` (and the MCP counterpart
  on both flavours) serves, per mem, a composed worklist of the
  holding's own holes: its stubs, its never-confirmed (`recheck`) and
  `unresolvable` anchors, its unsatisfied constraints, its dangling
  links — and, when a paired process mem is resolvable for the
  destination, that process mem's open entries, with negative
  findings under a DISTINCT `already_searched` heading ("done, keep
  off" — never flattened into the todo pile). Each item carries its
  kind and the id it hangs on. The axis is a composition of existing
  signals — it computes nothing new and reads each signal from the
  same source its own axis serves, so it can never disagree with
  them. Include-gated (health output is byte-unchanged without it),
  per-kind item cap with an explicit `more` remainder, and an
  unresolvable process pairing is stated per mem rather than silent.
- **Negative findings: "searched, nothing found" is a result, not a
  gap.** ingest@0.5.0 adds a fourth type, `negative_finding` — what
  was sought, the search directions actually walked (`search_path`,
  the load-bearing section: git carries when, only the entry can
  carry where the search looked), and the empty result. It is the
  operational opposite of `coverage_gap`: a gap is work to do (the
  source has material the destination lacks), a negative finding is
  work that is done and must not be silently redone — both types'
  prose names the other and the rule for choosing. Leaf-declared
  (edge-less findings are never orphans), with the same optional
  wiki-link reach into the destination claim the absence bears on,
  and an engine-validated exemplar demonstrating a real absence
  finding. Prior ingest versions stay sealed per the retention
  manifest; the process-mem pairing pins the new version.
- **Schemas teach by example: a type can carry one engine-validated
  exemplar.** A schema type may declare `exemplar:` — one canonical
  entity in the mem markdown shape (title, metadata, sections,
  relations with bare placeholder-slug targets). The engine validates
  every exemplar against its own type through the REAL create path
  (`dry_run` on an in-memory engine) at `memstead schema validate` and
  at install/seal on both backends: a package whose exemplar does not
  conform refuses with a typed error naming the type and the defect —
  no warn-and-carry mode exists, so an exemplar can never drift into
  teaching the wrong shape. `memstead_schema` at `verbosity: full`
  serves each type's exemplar; the lite skeleton is byte-unchanged.
  `memstead type <name>` renders it in the full-depth CLI view. The
  never-validated, never-served `examples:` list is retired: authoring
  loads refuse it with a pointer at `exemplar:`; sealed content keeps
  loading with the key dropped. The worked-example teaching package
  (`memstead-schema/examples/minimal`) models the practice, gated by
  the same validator in CI. Every built-in type carries an exemplar:
  six new manifest-sealed generations ship them (default@1.2.0,
  engineering@0.3.0, ingest@0.4.0, planning@0.4.0, project@0.3.0,
  software@0.3.0 — 44 exemplars, all engine-validated in CI, with
  completeness asserted on the newest version of every name);
  `memstead quickstart` and the ingest process-mem pairing pin the new
  generations; older versions stay sealed and loadable per the
  retention manifest.
- **Friction ledger: the engine measures its own surface's
  learnability.** Every typed refusal the CLI or MCP surface returns
  appends one entry — every value drawn from a closed engine-defined
  vocabulary; never parameters, ids, or message text — to a
  workspace-local, gitignored, size-bounded ledger under
  `.memstead/state/friction/`.
  `memstead health --include friction` (and the MCP counterpart on
  both flavours) summarizes it: counts per refusal code and per verb,
  whole-ledger plus a recent 24h window; without the include, health
  output is unchanged. The ledger is local-only forever — no
  transmission, no registry involvement — and recording is
  best-effort: a ledger write failure is swallowed and the refusal
  returns unchanged, so the instrument never perturbs what it
  measures. Appends are single-write whole lines on an append-mode
  handle, so a CLI invocation beside a running MCP server interleaves
  entries without corruption; the bound is two-generation rotation.
- **Leaf declaration: a type can say its entities are terminal by
  construction.** A schema type may declare `leaf: true`; health's
  orphan axis then exempts that type's edge-less entities (they are
  edge-less by design — counting them as orphans was noise masking
  real orphans, e.g. 7 false ingest-mem orphans per report) and
  instead reports the population as `leaf_entities_by_type`
  (`<schema_ref>:<type>` → count) on `memstead health` and the MCP
  counterpart — visible, never vanished. Leaf means "no edges
  required", not "edges forbidden": leaf entities with edges stay
  legal, and every other health axis, search, and traversal treats
  them like any other entity. The flag is served at both schema
  verbosity levels; output is byte-unchanged for schemas that declare
  nothing.
- **Surface honesty: the MCP instructions tell the whole truth about
  the surface.** Session start now answers "what can this engine do,
  on which surface, at which version" with no out-of-band knowledge:
  both server flavours' instructions carry the engine version, the
  complete grouped tool roster (24 tools full / 12 lean — previously
  13 of 24 were named), and a CLI-companion note naming the verb
  families that deliberately live on the CLI (batch mutation,
  export/install, distribution, bootstrap/repair) and when to reach
  for them — ending the capability-blindness class where an agent
  hand-rolled 175 single-entity calls beside an unannounced
  `batch-create`. The MCP serverInfo version now equals the crate
  version on both flavours (the hardcoded `"0.1.0"` is gone), and
  `memstead_overview` frontmatter gains `_engine_version`. The
  instructions are registry-tested: a bidirectional test fails when
  the text lags or leads the tool registry, the version is pinned to
  the crate by test, and a byte-budget tripwire guards against
  unbounded instruction growth.
- **Quarantine boot: a broken mem disables itself, never the
  workspace.** Mem-level boot failures (unresolvable or missing schema
  pin, backend instantiation or read failure) no longer take the
  workspace down — the mem quarantines with its typed reason and
  repair command while every healthy sibling loads and serves
  normally, ending the outage class where one bad pin held thirteen
  mems hostage. Quarantine is not tolerance: the mem serves nothing;
  reads and writes naming it refuse with the new `MEM_QUARANTINED`
  code carrying the underlying reason (never masquerading as
  `UNKNOWN_MEM` or `ENTITY_NOT_FOUND`), and cross-mem links into it
  degrade like dangling links. The roster rides the existing
  dashboards — overview (`## Quarantined Mems`) and health
  (`quarantined[]`), ungated, byte-unchanged when healthy. Repair
  returns the mem in-process: `mem set-schema` on a quarantined mem
  repins the retained mount and re-attaches; `memstead_reload`
  re-attempts the attach after any external repair. Binding-level
  failures (legacy pre-v2 or corrupt projection configs) likewise
  quarantine only that binding: the workspace boots, healthy bindings
  serve, and the affected binding's projection verbs refuse
  `PROJECTION_QUARANTINED` with the reason naming `memstead projection
  migrate`. The MCP server now starts whenever the process starts: a
  partially broken workspace serves normally, and a wholly unbootable
  one (corrupt store) serves a mem-less diagnostic shell whose
  overview/health answer with the typed boot diagnosis
  (`boot_diagnosis`) instead of the historical silent
  `-32000 Connection closed` exit. The wholesale-abort regression
  tests are replaced by quarantine-behaviour tests as a deliberate
  act.
- **Repair below boot: a fix for a boot failure no longer requires the
  boot.** The verbs boot-failure messages name as remedies now run on
  exactly the workspace whose boot they repair. `memstead mem
  set-schema` falls back to a below-boot repair path when the
  workspace does not boot: it repins through the same target-ref
  resolver and the same value-level config-pin writer the booted path
  uses (no second validation regime), skips only the entity-conformance
  gate (entities are unreadable before boot — the output says so, and
  the next boot's health carries any findings), and never force-writes
  a pin that resolves nowhere. `memstead schema install` never boots at
  all on the mem-repo flavour — it validates through the same
  `validate_schema_package` gate and seals onto the
  `__MEMSTEAD:schemas/` ref directly, so the full recovery path for a
  workspace whose pinned schema cannot be resolved
  (install the missing package, repin, boot green) works end to end on
  an unbootable workspace. `memstead projection migrate` no longer
  deadlocks when its reconcile-cursor seeding meets a workspace that
  still doesn't boot: seeding is explicitly deferred with a
  `RECONCILE_CURSORS_DEFERRED` notice naming the follow-up, and the
  cursor file is kept. The rule itself — repair verbs operate below
  boot — is recorded in the handbook's engine chapter.
- **Built-in retention and version stamps: shipped versions never
  vanish.** The `ingest@0.1.0` built-in — deleted from the catalogue
  by the 2026-08-06 in-place version bump, stranding a workspace
  pinned to it — is restored as a side-by-side directory, and the
  whole failure class is now impossible to reintroduce:
  `builtins/MANIFEST.toml` is the append-only ledger of every
  ever-shipped built-in `(name, version)` with a sealed content hash,
  and a retention test fails CI on removal, in-place edit, or an
  unlisted new version (appending the printed `[[shipped]]` block is
  the whole ceremony). Separately, every mutation now stamps the mem's
  engine-owned config (`mutationStamp`: engine version + resolved
  schema ref, written only when the value changes, riding the
  `__MEMSTEAD` ref so mem-branch cursors never move); boot compares
  the stamp against the running binary and surfaces a divergence as
  the warn-tier `ENGINE_VERSION_SKEW` hint on boot output and
  `memstead health` — informative, never fatal, and silent for
  stamp-less mems and read-only sessions.
- **Typed boot errors: every boot failure names its code and its
  fix.** Boot failures no longer collapse to `ERROR [INTERNAL]` with
  no next step. `BootError` now carries `code()` / `details()` /
  `surface_message()`; the CLI's engine-setup seam lifts them into the
  standard `{code, message, details}` envelope, and the MCP server
  prints the same code and message on stderr before exiting (its
  transport never comes up on a failed boot, so stderr is the
  diagnostic surface). Store-layer failure classes each carry their
  own token (`WORKSPACE_STORE_PARSE`, `WORKSPACE_STORE_IO`,
  `WORKSPACE_STORE_FORMAT_MISMATCH`, `LEGACY_WORKSPACE_LAYOUT`,
  `PROJECTION_STORE_LEGACY` — now real, previously a phantom doc
  comment — `UNKNOWN_BINDING_VERSION`); classes with no mechanical
  remedy say so plainly instead of inventing a command. The
  schema-pin failure message now ends in the repair command the
  source trail calls for: right-name/wrong-version pins name the
  concrete `memstead mem set-schema <mem> <name>@<installed-version>`
  repin (the previously suppressed disappeared-built-in case), and
  name-unknown-everywhere pins name the `memstead schema install`
  path even when no authoring package is present to point at. A
  boot-failure class sweep (`memstead-cli/tests/boot_typed_errors.rs`)
  plus a CLI/MCP parity test pin the contract.
- **The overview names its workspace: `_workspace_root` frontmatter.**
  `memstead_overview` (both server flavours, and the CLI `overview`)
  renders the absolute path of the workspace the serving engine booted
  from as a `_workspace_root` frontmatter slot — the one authoritative
  place a session can learn where `memstead` CLI invocations must point
  (`--workspace <root>`) without inheriting a cwd or an env var from
  the caller. Omitted for engines built straight from a mount list
  (in-memory sketches have no root). The plugin's `/sync` skill now
  resolves the root once (`binary-version.mjs root <dir>` — the
  existing walk-up + `.mcp.json` cd-target probe, new `root`
  subcommand) and passes `--workspace` explicitly on every CLI call it
  issues, so the sync loop works from any directory with zero
  configuration — no more `MEMSTEAD_WORKSPACE` export.
- **Section content format: schemas declare a section's markdown
  shape.** A schema section can carry `content` — a flat expression
  over the mdast block vocabulary (`"(heading(3) list(bullet))+"`,
  operators: sequence, name-alternation, `+ * ?`) — plus
  `item_pattern` (a regex over list items with lazy continuations
  joined, or over paragraph source lines; named groups name the parts
  in refusals), `table` (`columns` pins header names and order,
  `column_patterns` per-cell regexes — judged on the REAL source cell
  count that GFM would silently pad or truncate), `example` (echoed
  verbatim in every format refusal), and `format_severity`
  (`block` default / `warn`). Enforcement uses a real CommonMark
  parser (`pulldown-cmark`, no default features), so the validator
  agrees with the renderer on lazy continuations, mixed bullet
  markers, code blocks containing `- ` lines, and malformed GFM
  delimiter rows. Create judges every written section; update judges
  each touched section on its COMPOSED body; block-tier refuses
  pre-commit with `SECTION_CONTENT_MISMATCH` (found sequence,
  `failed_at` line, `expected_next`, the example) /
  `SECTION_ITEM_PATTERN_MISMATCH` / `INVALID_TABLE_COLUMNS`; standing
  violations of any tier ride `health --include constraints`. Reserved
  headings: `^# ` joins `^## ` as a write-time refusal in every
  section; setext h1/h2 refuse inside format-checked sections; a
  `heading(1)`/`heading(2)` declaration refuses at load. Loader
  honesty with sealed leniency: install and strict validation refuse a
  malformed declaration naming EVERY problem; an already-sealed schema
  carrying one keeps loading, the defect surfaces under
  `schema_format_defects` in health, and the declaration is never
  enforced. The `memstead_schema` response renders every declaration
  at both verbosity levels. First consumer: the auto-managed
  Relationships section's line shape is now enforced through this
  mechanism (the hand-rolled strict-validator check is gone), and the
  built-in `planning` schema adopts `content: "list(bullet)"` on its
  bullet-prescribing sections as version 0.2.0 (0.1.0 unchanged).
- **The constraint vocabulary: schemas declare what is unhealthy to
  keep.** A type can now declare `constraints` in its schema YAML —
  five forms: `requires_when` ("`status: checked` requires
  `checked_by`": a metadata field or section becomes required whenever
  another metadata field holds a declared value), `unique` (a tuple of
  metadata fields unique among the type's entities within one mem —
  defaults to `block`, its whole point is bouncing the duplicate),
  `enum_from_neighbour` (a field's legal values are the bullet entries
  of a named section on the entity reached via a named edge; an
  unbacked value is a finding), `status_propagation` (a terminal
  status value taints every entity reaching it — transitively — via a
  named rel-type and direction; tainted entities are health findings
  naming their tainting ancestor; always warn-tier, and a `block`
  declaration refuses at load rather than becoming a promise the
  engine won't keep), and a `severity` on every `required_outgoing`
  block. One uniform severity model: `warn` (the default — health
  finding, plus a write-time `CONSTRAINT_UNSATISFIED` warning) or
  `block` (write-time refusal on every surface — create, update, and
  the relate-remove that would break a `required_outgoing` block or
  un-back an `enum_from_neighbour` value — plus the same health
  finding for pre-existing violations). `memstead health --include
  constraints` lists standing violations (participates in `--strict`),
  the `memstead_schema` response renders every declaration with its
  severity at both verbosity levels, and malformed declarations
  (unknown field, unknown trigger field or rel-type, a value outside
  the field's enum, a section no type declares, an unevaluated `kind`)
  refuse at schema load with a typed error naming the offender — no
  declaration can load and be silently ignored. Schemas declaring no
  constraints keep byte-identical behavior.
- **`memstead verify-anchors` — a drift statement without a binding.**
  Verifies every anchor in a mem against its declared source and
  reports, per anchor: `resolved`, `drifted` (hash differs under
  `stable` stability), `recheck` (differs under `unstable`, or a hash
  is missing), or `unresolvable` (source absent, or a grain the
  mechanism does not reach) — honestly, never fabricating a state.
  Works on hand-authored mems with no binding at all; binding-backed
  mems report the same states the binding verify sees, because both
  now share one per-anchor resolution mechanism: the old
  workspace-wide single-source gate is gone, so a mem whose bindings
  span multiple media no longer collapses to "unobserved". Read-only —
  no entity change, no commit. `memstead health` gains an
  include-gated `anchors` axis (per-mem counts of the four states) on
  the CLI and both MCP server flavours; without the include, health
  output is unchanged.
- **`memstead_relate` is a list of relation operations, applied
  atomically.** Breaking parameter-shape change: the tool now takes
  `relations: [{from, to, type, remove?, description?}, ...]` plus an
  optional shared `note` — the whole list is all-or-nothing in one
  commit per touched mem, with per-entry validation identical to a
  single operation and in-order semantics (later entries validate
  against the state earlier entries produced). One failing entry
  refuses the whole list and the refusal reports every failing entry:
  a list of one surfaces its entry's own typed code top-level; larger
  lists wrap under `BATCH_REFUSED` with per-entry envelopes. The
  response is a plural `results[]` envelope (per entry: from, to,
  rel_type, action, source, `_hash`) with top-level `commit_sha`,
  `warnings`, and `orphan_stubs_removed`; a list of one routes through
  the single-op engine path, so it behaves exactly like the historical
  single call modulo envelope plurality. Both server flavours. The
  batch-relate CLI command and the pinned MCP batch-tool abstentions
  are unchanged — atomicity arrives as the list form, never a second
  tool. `BatchResult` additionally reports `orphan_stubs_removed`
  (also visible on the CLI batch envelope).
- **Mem curation reaches MCP.** `memstead_mem_create` gains optional
  `title`, `description`, and `subject` parameters (applied at
  creation through the same setters the CLI verbs use), and the new
  `memstead_mem_configure` tool updates the same three fields on an
  existing mem — set what is present: absent fields untouched, empty
  string clears, `clear_subject` clears the subject block as a unit.
  Gate-free like the sibling setters; unknown mems and read-only
  mounts refuse typed. The MCP consumer profile — what the tool
  surface is complete for, and what deliberately stays off it — is
  now written down in `dev/handbook/agent-surfaces.md`, and the batch
  abstention test's rationale argues against that profile (boot cost,
  agent-context cost, atomicity) rather than boot cost alone.
- **Read-mems are ordinary read-only mounts, and `memstead uninstall`
  exists.** Installed read-mems no longer attach to a host writable
  mem's config — `memstead install` (and the MCP server's `--read-mem`
  boot flag) registers the archive as a workspace-level mount with
  `capability: read_only` and its content-addressed cache path, ending
  the one structural special case in the mount model. The `--mem` host
  flag is gone. `memstead uninstall <name>` removes the registration
  symmetrically — the global cache copy survives by default, and a
  re-install re-registers without a download; it refuses while writable
  entities still hold edges into the read-mem
  (`MEM_HAS_INCOMING_REFS`), and refuses writable mems
  (`MEM_NOT_READ_ONLY`). **Breaking config migration:** workspaces
  whose configs still carry legacy `readMems` entries migrate one-way
  at boot — the entries become mounts, the legacy key is removed
  through the engine's own config writers, and one
  `READ_MEMS_MIGRATED_TO_MOUNTS` warning names what moved; a second
  boot is silent. Search and cross-mem references into read-mems
  behave identically before and after.
- **A mem can be renamed.** `memstead mem rename <old> <new>` performs
  a complete rename across every surface that carries the name: entity
  ids re-prefix (ids derive from the mount name), every cross-mem edge
  and wiki-link in every writable mem is rewritten (one commit per
  affected mem, all sharing one logical-operation id), anchors-sidecar
  keys re-key, workspace `[cross_mem_links]` grants naming the mem are
  rewritten on either side, sync-state keys and the
  binding/findings-store paths follow, and the mem's commit history is
  preserved — the branch moves at its tip, never a fresh seed. Agent
  mode requires the old name to pass `[[mem_management.delete]]` and
  the new name `[[mem_management.create]]` (schema pin unchanged);
  operator-mode bypasses both, as with init/delete. Every refusal
  (unknown mem, collision, grammar, read-only mount, allowlists) fires
  before the first write and leaves the workspace byte-identical. An
  interrupted rename is detectable (health reports the dangling
  references as stubs) and completable by re-issuing the same command.
  Works on git-branch and folder-backed mounts; read-only mounts
  refuse. Previously the only path was a hand-built migration
  (measured at ~40 minutes for a 73-entity mem in the field).
- **The sizing curve is measured, not advertised.** A new on-demand
  harness (`cargo run -p xtask -- sizing-curve`) generates graded
  synthetic mem-repo workspaces through the product surface and times
  the four everyday cold-CLI operations (boot, update, search,
  overview) across 500–7,500 entities, writing machine-readable
  results (`sizing-curve/v1`). The committed curve
  (`docs/sizing-curve.md`) records the measured shape: on the cold
  path every operation costs what boot costs — load is the only
  visible cost and grows super-linearly (~0.36 ms/entity at 500 →
  ~0.75 at 7,500) — plus what that implies for the deferred lazy-mount
  / incremental-index / deferred-cross-mem redesigns. The MCP server
  instructions' "designed for 1,000–5,000 entities" statement now
  cites the measured document. The harness runs in temp directories,
  leaves no residue, and is not part of the default test suite.
- **`memstead export --format json` — the bulk read.** One CLI
  invocation, one engine boot, emits the complete non-stub entity set
  as a single JSON document on stdout (`format: "memstead-export/v1"`),
  grouped per mem: per entity the same structured envelope
  `memstead entity --json` produces (id, type, title, metadata,
  sections, relationships with edge source, `_hash`), per group the
  mem's schema pin, `read_only` marker, and entity count.
  Backend-uniform (git-branch and folder mems), observably read-only.
  `--mem <name>` selects one mem (read-only mounts included when named);
  omitting it exports every writable mem, read-mems excluded. External
  projections and check scripts consume this instead of per-entity CLI
  calls (which pay the engine boot each) or raw git against the
  mem-repo. `--output` combined with `--format json` refuses
  (`INVALID_INPUT`) — the document goes to stdout. Deliberately
  CLI-only: the MCP abstention for `memstead_export` stands (a bulk
  dump into an agent context is an anti-feature; agents use
  `memstead_search`/`memstead_entity`).
- **The structured entity envelope carries `title`.** `memstead entity
  --json` and MCP `memstead_entity` now surface the `# H1` display
  title as a top-level field next to `id`/`mem`/`type` — previously
  consumers had to parse the rendered markdown to recover it. Additive.
- **Health includes carry what health knows.** Three closures on the
  health surface. (1) `HealthIssue` gains a structured `code`
  (`MISSING`, `SECTION_HEADING_MISMATCH`, `UNDECLARED_RELATIONSHIP`,
  `INVALID_REL_SHAPE`) — the code stops being a message-string prefix,
  and both `missing_fields` projections (MCP composer and CLI) carry
  per-issue `issues[] {field, code, message}` additively beside the
  byte-identical legacy `missing` field-name array. A heading-mismatch
  finding can no longer surface under a bare "missing" label through a
  projection that drops messages. The Swift/UniFFI `HealthIssue`
  record carries the code too. (2) `config` joins the health include
  catalogue: `memstead health --include config` on the CLI and
  `include: ["config"]` over MCP render the same workspace-config
  projection `include_config: true` always served (one shared
  renderer in `memstead-base`; the boolean stays as a documented
  alias; passing both renders once). (3) The sealed-violator write
  guarantee — a mem pinned to a heading-round-trip-violating sealed
  schema serves writes, with the divergence warning and the persisting
  health finding — is now locked by a test, not by review.
- **The warm server picks up out-of-band installs.** `memstead_reload`
  (and CLI `memstead reload`) gain an additive full-refresh mode:
  `full: true` re-scans the schema sources and the mount manifest on
  top of the workspace-wide content reload, so a schema installed and
  a mem registered out of band become usable in the running process —
  the reported end-to-end blockage (install schema → `memstead_mem_create`
  pinned to it → write an entity) now closes with no restart and no
  operator action. Additive only, deliberately: removals (an
  unregistered/deleted mem, a schema version gone from a source) are
  SKIPPED and reported — they take effect on restart — because
  removing live state can strand entities and cached hashes the
  process is still serving. The response's `refresh` block says what
  changed (`schemas_added`, `mems_mounted`), what was skipped
  (`schema_removals_skipped`, `mem_removals_skipped`), per-item
  `failures` (a failed source or mount never surfaces as newly
  available and never aborts the rest), and `elapsed_ms`. Newly
  mounted mems load cold like any boot-time mount, with the
  workspace-global validation passes batched once per refresh. The
  default reload is byte-for-byte unchanged.
- **Cross-mem wildcard destination, bound to the alias rel-type.** A
  schema's `cross_mem_relationships` may now declare `to_schema: "*"`
  — restricted at load to the rel-type the schema names as its
  `alias_target_rel_type` (a wildcard for any other rel-type refuses,
  naming both; a schema without an alias target cannot use one). The
  binding is the safety argument: the author already permitted soft,
  auto-emitted references of that type, and the wildcard only extends
  that decision across the mem boundary — hand-authored structural
  edges keep requiring a per-destination-schema declaration, and the
  workspace `cross_mem_links` policy, target existence, and
  source-type gates all stay in force. One matcher serves edge
  validation, the load-path edge filter, and the per-edge-description
  posture lookup, so the wildcard is honoured identically at write
  and at reload (previously the store builder silently dropped such
  edges at boot). The built-in `ingest` schema moves to 0.2.0 and
  replaces its two hardcoded destination entries (`software`,
  `project`) with the wildcard, so a process mem links into its paired
  destination whatever schema that destination pins.
- **`SCHEMA_NOT_FOUND` tells the truth in its message.** An unresolved
  schema pin now summarises the resolution trail in the message
  itself — which sources were searched and what each held (e.g.
  `searched local_storage (nothing for "x"), builtin (holds 1.0.0),
  remote (not_configured)`) — so a right-name/wrong-version pin and a
  never-installed package are distinguishable without opening
  `details` (where the structured `sources` trail remains unchanged).
  When the pin fails while a loadable authoring package of that name
  sits in the workspace root uninstalled, the error names the fix:
  `memstead schema install <path>` (message and
  `details.install_hint`). A reported autonomous loop burned five
  rounds and a server restart on the old one-sentence message.
- **Health reports authoring drift for installed schemas.** `memstead
  schema install` from a package directory now stamps the sealed copy
  with the authoring path it was installed from
  (`install-provenance.json`, workspace-local — never exported into
  `.mem` archives). A health run then reports, per stamped pinned
  schema, when the authoring package is MISSING from the working tree
  (`SCHEMA_AUTHORING_SOURCE_MISSING`) and separately when it is
  present but no longer parses equivalent to the sealed copy
  (`SCHEMA_AUTHORING_SOURCE_DIVERGED`) — parsed-schema comparison,
  never raw bytes, so editor-header comment lines and serialisation
  cosmetics never trip it. Both findings participate in `health
  --strict` with no `--include` opt-in. Unstamped schemas — sealed
  before this change, built-ins, archive installs — produce no
  finding (no backfill: a guessed provenance is worse than an absent
  one). The CLI `health` command now also renders engine-level
  warnings (previously MCP-only), which is the surface this axis
  ships on.
- **Folder mems say what provenance means, at creation.** Creating a
  mem on storage without version control (a folder mount — via
  `memstead_mem_create`, `memstead mem init` with folder storage, or
  `memstead init`) now returns a `FOLDER_MEM_PROVENANCE` warning
  stating plainly: mutations ARE recorded in the changelog ledger
  (`.memstead/changelog.jsonl`) with their notes, but there are no
  commits, the returned `commit_sha` is a synthetic placeholder, and
  the content is not durable until the surrounding repository commits
  it. A warning, never a refusal; git-backed mems get no notice.
- **Batch parity: `memstead batch-create` and `memstead batch-relate`.**
  Creation and edge changes gain the atomic batch form updates already
  had, completing the CLI batch family. `batch-create --from
  <file.json>` takes a `creates: [...]` array of single-`create
  --from`-shaped entries (per-entry provenance `note`, no batch-level
  note flag) and creates all of them with one workspace load and one
  commit per touched mem. Intra-batch references resolve as REAL typed
  targets: every entity is staged before per-entry validation, so
  sibling edges get full target-type shape validation, duplicates
  within the batch are refused, and no transient stub or stub warning
  is created for a batch-supplied target — cycles included where the
  schema permits, turning the two-pass bulk-ingest workaround into one
  pass. `batch-relate --from <file.json>` takes a `relates: [...]`
  array mixing additions and removals, applied IN ORDER (a later entry
  sees an earlier entry's edge) with the same one-commit semantics.
  Engine-side, `create_entity` and `relate_entity` are split into the
  prepare/commit halves `batch_update` established, so the batch paths
  share every single-item validation gate by construction. The batch
  commands stay CLI-only (no MCP tool, no UniFFI surface — the
  existing surface test pins the MCP abstention).
- **Batch refusals now report EVERY failing entry.** The whole family
  (`batch-update` upgraded, the two new commands from birth) refuses
  all-or-nothing and names every failing entry with its index and
  typed code — bounded at 50 detailed envelopes with an
  `errors_suppressed` count beyond that (never silent truncation) —
  so one repair cycle fixes the file. Previously `batch-update`
  stopped at the first invalid entry.
- **Metadata values are findable.** The per-mem search index gains one
  tokenized `metadata` field per entity carrying that entity's
  metadata KEYS and VALUES — built from the entity, not the schema, so
  it needs no `filterable` declaration and works for undeclared
  fields. It joins the free-text query at a fixed weight below
  title/section prose, so identifier-shaped values (the motivating
  case: a search for `12/34/567` silently returned zero while an
  entity carried exactly that value) are found without enum/date
  tokens swamping prose ranking. A hit matched through metadata
  reports `field: "metadata"` in its matched-terms breakdown. The
  untokenized `meta_<key>` filter fields, the equality/range filters,
  and their four outcome codes are untouched; prose-only queries
  return the same entities in the same order.
- **A published mem carries its identity and its subject.** `MemConfig`
  gains an optional human-readable `title` (display text, not identity
  — the slug name stays the sole handle everywhere) and an optional
  three-member `subject` block: `scope` (what the mem covers),
  `method` (how its content was arrived at, optional), and
  `exclusions` (what was considered and deliberately left out — prose,
  order preserved, may be empty; exactly three members by design, so
  the block stays reviewable). Both publish verbatim in
  `PublishedMemConfig`; `write_guidance` and `rules` stay author-only.
  `PUBLISHED_MEM_FORMAT` moves 3 → 4; readers accept both via the
  shared `published_format_accepted` predicate (the two mems already
  on the live registry stay installable), writers emit 4, formats 1/2
  keep refusing. New `memstead mem set-title` / `mem set-subject`
  setters mirror `set-description` (empty clears; the subject clears
  as a unit). The mem roster, the workspace overview, and the health
  config projection prefer the title with the name kept visible as
  the addressable slug.
- **An anchor names the source that produced it.** Anchor records gain
  an optional `source` — the NAME of the producing binding's source
  entry — so a discovery run over a multi-source binding is measurable
  per entry point. Present-but-empty refuses `INVALID_ANCHOR`; a name
  the anchor's own (still-resolvable) producing binding does not
  declare refuses with the declared names in the recovery payload; an
  absent or unresolvable binding accepts any non-empty name
  (validation never requires the binding to resolve). The field rides
  every anchor-accepting surface through the shared `AnchorInput`
  (MCP `anchors[]`, CLI `--anchor` on create/update/batch-update);
  the build/one-shot and sync briefs' provenance block now lists the
  binding's declared source names and instructs setting `source`, the
  verify brief notes per-source measurability, and the sync skill's
  capability-gated anchor line names the entry point. Pre-existing
  anchors are never backfilled — an absent value is honest — and the
  sidecar loads unchanged (additive, no version bump).
- **Directional graph traversal.** `related_to` and `expand_via` gain a
  `direction` selector — `out` (edges pointing away from the seed:
  what does this rest on), `in` (edges pointing at it: what rests on
  this), `both` (default — the historical undirected walk, so every
  existing query returns exactly what it always did). The choice
  applies at every hop: depth > 1 is a pure transitive closure in the
  chosen direction, never a mixed walk. Present on the MCP
  `memstead_search` params, the CLI (`--direction`, which also gains
  the previously missing `--expand-via` / `--expand-depth` pair), and
  the UniFFI `SearchScope` record (defaulted — existing Swift call
  sites compile unchanged). Expanded hits report the reaching edge's
  traversal direction (`expansion.via_direction`, and `[out]`/`[in]`
  beside the label in the markdown channel). The dead undirected
  `reachable` walker was deleted; the two live walkers carry the
  selector.
- **Coverage semantics resolve per medium.** A binding can no longer
  assert exhaustive coverage over a medium whose ground set the engine
  cannot enumerate. `coverage_semantics` is now optional on the binding
  record — absent means "not stated", a different fact from "stated as
  exhaustive" — and the effective value resolves per binding (all
  sources on enumerable media → `exhaustive`; any non-enumerable
  source → `curated`, the weaker claim a mixed binding can honestly
  make). A declared `exhaustive` with a non-enumerable source is
  refused by `validate_binding` (typed, names the source, the medium,
  and `curated` as the remedy, reported alongside other refusals).
  `hash_binding` serialises the resolved value, never the `Option`, so
  enumerable-media bindings keep their hash byte-for-byte (findings
  survive) and a web-source binding that declared nothing rehashes
  exactly once. The fidelity report and status gates read the
  effective value; the report marks a resolved (undeclared) value so a
  reader never mistakes a resolution for an author's assertion.
  Legacy migrations now carry coverage through as unstated instead of
  baking in "exhaustive by silence"; the `projection init` scaffold
  asserts nothing.
- **CLI parity and surface honesty (four gaps closed).** (1) One JSON
  template feeds both `create --from` and `update --from`:
  `UpdatePayload` gains `note` (flag wins), `CreatePayload` gains
  `dry_run` (ORs with the flag), and each command *tolerates* the
  other's identity fields with consistency checks instead of silent
  drops (a template `id` must match create's derived slug; a template
  `title`/`entity_type`/`mem` must match the entity on update). The
  optimistic-locking selectors (`auto_hash`, `force`) stay flag-only
  by design — a stored payload must never disable locking. (2)
  `memstead search` gains a repeatable `--range-filter KEY=VALUE`
  using the MCP `range_filters` key grammar and the same engine path,
  so the four typed outcome codes reach the CLI with identical
  meaning. (3) A global `--workspace <path>` flag plus
  `MEMSTEAD_WORKSPACE` (flag wins, then env, then the upward walk)
  points the CLI at a workspace from any working directory; a
  marker-less override refuses naming the tried path and never falls
  back to the walk. The per-subcommand `--workspace` flags on
  `publish`/`link` were folded into the global one. (4) The title
  grammar is stated as a rule derived from the validator
  (`memstead_base::TITLE_GRAMMAR_RULE`): CLI create/rename help embeds
  it at build time, the MCP `memstead_create`/`memstead_rename`
  descriptions carry it verbatim (surface-test-enforced), and a
  conformance test binds the sentence to `validate_and_derive_slug`
  behaviour — covering the characters outside projects found by
  collision (`.`, `(`, `)`, `/`, `:`, em dash).
- **The schema response carries every legality condition on outgoing
  edges.** Both the full and lite `memstead_schema` projections now
  report each type's `required_outgoing` blocks (relationship
  alternatives + cardinality, declaration order; a type with no blocks
  reports an empty list, never a missing key), a top-level
  `propagating_relationships_effect` note states that field's single
  real effect (the self-loop relate refusal — outside schema authors
  had read impact-propagation or evidence obligations into the name),
  and the server-instructions legality-flag enumeration names
  `required_outgoing`. The long-advertised `MISSING_REQUIRED_OUTGOING`
  mutation warning is now real: create and update evaluate the entity's
  blocks once the mutation's edges are known — through the same
  evaluation the health sweep uses, so the two surfaces cannot
  disagree — and warn (never refuse) with the unsatisfied blocks and
  cardinality.
- **Schemas whose section headings cannot round-trip to their keys are
  refused at install.** The heading→key derivation (lowercase, spaces to
  underscores) now lives in one function (`derive_section_key`) shared by
  the entity parser and the schema loader, and a new installation-path
  check (`check_section_heading_roundtrip`) refuses any schema declaring
  a section whose heading does not derive back to its key — the defect
  class where a create writes one heading, a later update writes another,
  and the same file silently carries both while health reports the
  section *missing*. The refusal is typed
  (`SchemaLoadError::SectionHeadingMismatch`, surfacing as
  `SCHEMA_VALIDATION_FAILED` on the wire), names **every** offending
  `(type, key, heading, derived_key)` tuple, and states the fix. It fires on the authoring/installation surfaces only —
  CLI `schema validate`, CLI `schema install`, and the engine's
  `install_schema` primitive (which now validates packages before
  sealing, including a manifest-identity-vs-install-ref check) — never
  on boot, so a schema already sealed into a mem-repo keeps loading.
- **Health distinguishes "section absent" from "content under a
  non-deriving heading".** A sealed schema that violates the round-trip
  rule surfaces per mem as a `SCHEMA_HEADING_ROUNDTRIP_VIOLATION` load
  warning (boot succeeds; the finding lists every offending tuple), and
  an entity whose declared section content sits under the non-deriving
  declared heading gets a distinct `SECTION_HEADING_MISMATCH` health
  issue naming both the found heading and the catch-all the content
  landed in — instead of the misleading "required section is empty"
  report that sends an operator hunting for content that was
  present all along. The parser now retains the file's literal `## `
  heading list per entity (a derived, never-persisted parse artefact)
  to power the distinction.
- **Mutations warn on section-heading divergence.** An update writing a
  section whose declared heading differs from a heading the file
  already carried for the same key emits `SECTION_HEADING_DIVERGENCE`
  naming both headings; the write still commits (refusing would strand
  entities written before the gate existed) and the regenerated file
  carries the declared heading.

### Changed
- **A guard that exists on one write path exists on all of them.** Two
  closures of the same defect class. (1) The cycle family — the
  self-loop refusal on propagating rel-types and the
  `RELATIONSHIP_CYCLE` refusal on acyclic ones — previously ran only
  on `memstead_relate`; the same illegal edge written through
  `memstead_create.relations[]`, `memstead_update.declare_relations`, or a
  batch landed on disk and was then silently dropped by the next
  boot's cycle sweep, announced only as a boot warning the writer
  never saw. All edge-writing verbs now run one shared gate
  (`validate_edge_acyclicity` — one owner, no per-path copies) with
  identical codes and recovery detail; batch-create stages each
  item's edges so an intra-batch cycle refuses exactly like a stored
  one; relate's behaviour is byte-identical. The boot sweep stays as
  the last-resort net for pre-existing data, and its coverage comment
  now tells the truth. (2) `set_mem_schema` was the only lifecycle
  setter without the read-only-mount capability gate — a schema-pin
  change (which starts a migration) was the one lifecycle mutation a
  sealed mount could not refuse. It now refuses `READ_ONLY_MOUNT`
  exactly like its six siblings, and a family-level test enumerates
  all seven so an eighth setter cannot ship ungated.
- **Reserved metadata keys are reserved everywhere.** The engine's
  identity/discriminator triple (`type` / `mem` / `id`) now has one
  reservation with one behaviour across every path. The loader's
  reserved set widens from `type` alone to the full triple, enforced
  on the authoring/installation path (`memstead schema install` /
  `validate`, the engine install primitive) with the typed
  `ReservedSchemaKey` refusal — and, matching the heading-round-trip
  posture, no longer refuses at boot: a schema already sealed that
  violates the rule keeps loading instead of bricking the workspace.
  The create path now refuses a caller-supplied reserved key with the
  same deliberate `READ_ONLY_FIELD` the update path uses, instead of
  the incidental `UNKNOWN_METADATA_FIELD`. And `metadata_unset` may
  now name a reserved key — the sanctioned repair for an entity that
  acquired a smuggled one before the write gates closed (previously
  only delete-and-recreate, destroying provenance and edges);
  removing a reserved key can only move an entity toward the
  invariant, and unsetting `type` never leaves an entity typeless —
  the engine re-seeds the authoritative discriminator, so on a
  healthy entity it is a no-op. Setting a reserved key stays refused
  everywhere; create's stamp-and-proceed posture for engine-managed
  timestamp fields is untouched.
- **Anchors merge; they no longer silently replace.** An update carrying
  `anchors` used to discard the entity's entire prior anchor set —
  observed live as a sync loop regressing an entity's coverage because
  each later batch displaced the earlier one. Anchor writes now
  **merge**: an incoming anchor replaces the existing anchor with the
  same `(artifact, grain, class)` triple and appends otherwise, so
  incremental anchoring works and writing never removes an anchor the
  call did not name. Removal is explicit via the new `anchors_unset`
  on the update surface (MCP `memstead_update`, CLI `--anchor-unset` /
  `--from` payload / batch-update entries): each selector names an
  `artifact` and may narrow by `grain` and/or `class`; a bare artifact
  removes every anchor on it; unset applies before the merge in the
  same mutation; unsetting a nonexistent target is an idempotent no-op
  (the `metadata_unset` / `relations_unset` conventions). Full-replace
  stays expressible — unset the artifact(s) and write the new set in
  one call. Re-sending an entity's full current set produces exactly
  the same stored state as before; an empty or absent `anchors` list
  remains a no-op, never a prune. The sidecar format, `INVALID_ANCHOR`
  validation, and the `_hash` exclusion are unchanged.
- **The lean MCP surface's tool descriptions go through the same lint suite
  as the full server's.** The `tool_surface` description lints (lead-verb
  allowlist, word/byte bounds, TODO markers, backtick-reference resolution
  against the wire schema) covered only the mem-repo `McpServer`; the lean
  `FilesystemMcpServer` descriptions were unlinted and had drifted. Both
  flavours now lint identically, and the drift the first sweep caught is
  fixed: lean leads align with their full-surface counterparts
  (`Remove`/`Connect`/`Return`/`Start`), the lean `memstead_delete`
  description no longer implies a per-call `force` parameter the surface
  doesn't have, the internal kernel symbol `compute_health` no longer leaks
  into the `memstead_health` contract, and the too-thin lean
  `memstead_entity` description now documents `sections`,
  `include_relations`, and `include_context`.
- **The `propagating_relationships` deprecation pointer names its
  successor.** The effect note (both verbosity levels) now points
  schema authors at `status_propagation` — the constraint that
  carries the real propagation semantics — alongside the honest
  single-effect (self-edge refusal) statement.

### Fixed
- **`--force-overwrite`'s documentation stops lying.** The CLI flag
  help and the MCP `memstead_mem_create` recovery-parameter
  description both claimed the destroy-and-recreate recovery path was
  "not yet implemented" — it has been implemented and tested for some
  time (residual branch + config blob pruned in one ref-edit
  transaction, then the normal create path). Both surfaces now state
  the real behaviour; the flag and recovery value are unchanged.
- **Plugin guard hooks now block with their designed message.** The
  entity-edit, entity-bash, and ingest deny hooks wrote their
  `BLOCKED: …` reason to stdout — but Claude Code's exit-2 hook
  contract feeds **stderr** back to the agent, so the agent saw an
  empty "hook error" instead of the message (the blocks themselves
  always held). The reason now lands on stderr, unchanged in wording.
  A new invocation self-test executes all four `hooks.json` command
  strings exactly as written (shell + `CLAUDE_PLUGIN_ROOT` env) with
  violating and benign inputs, so neither the command strings nor the
  message channel can rot unobserved again.
- **The engine stops losing events and moving hashes on wall-clock
  boundaries.** Three determinism defects, each fixed at the
  mechanism. (1) Folder-mem drift cursors strictly advance per
  commit: the changelog append clamps a same-millisecond or
  backwards timestamp to `last + 1ms`, so two commits inside one
  millisecond no longer share a cursor and the second `MemChangedEvent`
  is no longer swallowed by the self-write dedup. Format and the
  lexicographic cursor dialect are unchanged. (2) An anchor-only
  update no longer auto-stamps `last_modified` — the documented
  "anchors never move `_hash`" contract now holds across second
  boundaries, so refreshing anchors never invalidates a cached
  `expected_hash`. (3) Mutation timestamps read an engine-owned
  injectable clock (`Engine::set_mutation_clock`, default system
  clock; stamped format unchanged) — a testing seam that lets
  canonical-byte assertions pin time instead of loosening, closing
  the cross-surface hash-parity flake.
- **The `planning` built-in's `goal` type round-trips its scope
  sections.** `scope_in`/`In Scope` and `scope_out`/`Out of Scope`
  violated the round-trip rule — content written under those headings
  fell through to the catch-all on re-parse. The keys are now
  `in_scope`/`out_of_scope` (headings unchanged), in the built-in and
  its seed-fixture mirror.
- **The legacy `@scope/name` rejection is typed.** The CLI's
  legacy-form refusal leaked code `INTERNAL` through a bare error on
  a user-triggerable path; it now refuses `INVALID_INPUT`. And the
  `READ_MEM_SHADOWS_WRITABLE` recovery prose cited the removed
  `--mem` host flag — it now names the real recovery (mem rename /
  unregister).
- **Mem curation text is visible where mems are listed.** The
  description and subject scope now render on `memstead_overview`'s
  mem roster (Description/Subject lines, only when set) and
  `memstead mem list` appends the description to each row —
  previously two of the three curation fields were writable over MCP
  but invisible on the roster, readable only via a configure
  no-field read-back.
- **The independence gate stops manufacturing identity from
  transport.** The checks axis' author≠checker gate compared the
  recorded `(actor, client)` pair — but that pair names the SURFACE a
  record arrived through, not who acted, so CLI-authored +
  CLI-checked always read `self_checked` even across sessions (false
  conviction, the norm) and a cross-surface author/check read
  `confirmed_independent` (false acquittal via transport). Until a
  caller-declared identity exists, no author/checker comparison can
  be established: every ok-checked entity with recorded provenance
  now lands in `unconfirmable`. `self_checked` and
  `confirmed_independent` stay in the wire shape as explicit empties
  — categories awaiting the caller-identity substrate.
- **Health markdown parity: the text channel says what the JSON
  says.** Both markdown renderers — the MCP text channel's and the
  CLI's — lacked sections for three JSON payloads: `checks` (state
  counts plus the independence gate), `stale_derivations`, and the
  ungated `quarantined` roster (per mem the reason code and the
  message carrying the repair command). Both renderers now render all
  three with consistent wording, following the null-is-a-statement
  pattern: a requested-but-empty axis renders its explicit zero line,
  an absent key renders nothing, and without the includes the output
  is byte-unchanged.
- **A rehearsed relate no longer claims it created a stub.** The
  dry-run relate path reused the real path's `AUTO_STUB_CREATED`
  message ("stub auto-created") although rehearsals write nothing.
  The warning code is unchanged (response-shape stability); the
  message now branches — the rehearsal says the stub "would be
  auto-created by the real call" and names the two follow-ups
  (promote via `memstead_create` first, or let the real call stub).
- **`schema install <builtin>@<version>` resolves every retained
  version.** The collect path looked up the built-in by its
  name-exact directory alone, so any version living in a suffixed
  retention sibling (`planning-0.3`, …) refused `SCHEMA_NOT_FOUND`
  even though the registry registers all retained versions. The path
  now falls back to scanning the embedded catalogue for the (name,
  version) the ref pins — identity from each package's manifest, the
  directory name stays organisational — and an unregistered version
  still refuses.

## [0.4.0] - 2026-07-20

### Changed
- **VISION states what the project's own evidence supports.** The "Core value
  proposition" led with a read-side claim — an LLM reading well-structured
  specs "understands a domain immediately … no guessing" — that the project's
  controlled substrate evaluation (`docs/proof/substrate/`) falsified: against
  equally-curated free-form notes, schema-forced typing showed a signed
  answer-quality delta of ≈ −0.010 ± 0.006, and the observed token saving
  traces to *curation*, which flat notes share. VISION now states that null
  result explicitly and sells only what the mechanism supports: enforcement on
  write, determinism (no model in the query path), git-native accountability,
  ownership, and packaging. Token efficiency is no longer named as a founding
  problem (integrity replaces it), the 5M-entity federation passage reads as an
  open bet naming the unbuilt Indexed Mem tier rather than an achieved
  capability, and the horizon publishing example claims publisher
  accountability instead of avoided scraping. Documentation only — no engine,
  schema, or MCP behaviour changed.
- **The divergence proof package is leak-free and its status is true.** The
  pre-registration package under `docs/proof/divergence/` had never passed
  `scripts/leak-scan.sh`: it embedded an absolute developer home path in a
  captured MCP config and pointed public readers at a planning path that exists
  only in a private repository. Both are repaired (the capture config is now
  repo-root-relative, so the recorded launch command is machine-independent),
  and the package's `Status` no longer claims "no campaign has run" while
  `state.json` records ten completed rounds. Recorded in-place as amendment A5
  per the package's own amendment rule; no pre-registered parameter, prompt,
  band, query, rubric, slice, or model pin was touched, and no result was
  recomputed.
- **BREAKING: one record per pipeline (binding format v2).** The pipeline
  configuration is consolidated into a single versioned record at
  `.memstead/projections/<mem>/<name>.json` (`version: 2`): the standalone
  `mediums/` and `facets/` record kinds are retired, their content folded
  into the binding's inline `sources[]` — each source carries the medium
  half (`type` / `pointer` / `change_detection`) and the facet half
  (`scope` / `engagement` / `preparation`) under the facet's name verbatim,
  so per-source sync watermarks keep resolving. The engine reads **only**
  v2: a pre-v2 store (version-less gen-2 projection or v1 three-file
  binding) refuses at load/boot with a typed error naming
  `memstead projection migrate`, which now converts every prior on-disk
  generation in place (folding medium+facet content inline, removing the
  emptied `mediums/`/`facets/` trees, refusing on orphan records rather
  than dropping them; idempotent on a migrated store). The edit surface is
  projection-only everywhere — the eight medium/facet CRUD methods are gone
  from the engine, UniFFI, and wire surfaces; the cross-record dangling-
  reference error class is gone with the references (in-record source
  validation replaces it: empty/duplicate source names refuse typed).
  `hash(D)` now derives from the record alone, so pre-consolidation verify
  findings are invalidated by construction (re-derivable measurements).
  `Engine::pipeline_configs_json` returns `{ "bindings": [...] }` only.

### Added
- **Per-binding verdict on the projection status drill-down.** Each
  `ProjectionStatus` entry now carries its own resolution — `verdict`
  (`clean` / `onboarding` / `action-needed`, kebab-case like the rollup's),
  `source_moved`, and `findings` counts by class (`unresolvable` / `drifted` /
  `uncovered` / `queued`) — computed by the SAME scan the workspace rollup
  aggregates, so status consumers (the app's Pipeline tab, agents reading the
  HTTP status picture) never re-derive verdicts client-side. Additive wire
  fields; the rollup's semantics are unchanged and now provably shared (one
  scan, two projections).

### Fixed
- **MCP contract now states the true `require_notes` semantics.** The server
  instructions and the `memstead_create` tool description claimed a missing
  note *refuses* with `NOTE_MISSING` when `[mutations].require_notes = true`;
  the engine has always warned and committed ("the policy nudges, it never
  blocks" — behavior test-asserted, and the CLI help said so correctly). The
  descriptions, the pinned instruction copy in the tool-surface suite, and the
  generated MCP reference now say **non-blocking warning**. Contract text only
  — no behavior change on any surface.

### Changed
- `/sync --all` under a recurring loop now **ends the loop on quiescence**:
  a second consecutive nothing-due rotation means the catch-up job is done —
  the skill cancels the schedule driving it and reports quiescence, instead
  of ticking no-ops forever. A standing watch is a deliberate restart at a
  slower cadence. Matches the operator mental model "run until the graph is
  back in sync, then stop".

### Added
- **Per-entity history: `Engine::entity_history`.** Given a mem and an
  entity id, one query returns the entity's recorded story — every
  touch newest-first with when, provenance (actor / client / tool
  verb), and the agent's stated note — with rename chains followed
  through the engine's own rename provenance, so the story starts at
  the entity's first appearance under any prior id, and batch commits
  visible with their batch context (the other ids they touched) without
  polluting those entities' own stories. Bounded and pageable (default
  50 / cap 200, opaque continuation cursor; pages compose without gaps
  or duplicates) and honest about its edges: `story_start` states where
  and why a story truncates (unstitchable rename, records predating the
  changelog), `limitations` names per-backend gaps (folder changelogs
  record renames under the post-rename id only and carry no batch
  attribution), and refusals are typed — `UNKNOWN_MEM`,
  `ENTITY_NOT_FOUND` (an unknown id is never an empty story),
  `INVALID_CURSOR`, and `INVALID_INPUT` on archive mounts (their seam
  records no history; refusing beats fabricating emptiness). A reused
  slug never absorbs the previous holder's story — the walk stops at
  the entity's own creation, so an id freed by rename or delete starts
  a fresh narrative. Built entirely on the existing walks (the
  git-branch commit-note feed, the folder/in-memory provenance log) —
  no new storage, no index.
- **Review marks: one per-mem pointer to the last human-approved state.**
  `MemConfig` gains `reviewMark` (mem-repo state — every sibling process
  sees the same mark; stripped from published archives by the
  `PublishedMemConfig` allowlist), carried in the backend-opaque
  `changes_since` cursor vocabulary. Three engine ops:
  `Engine::review_marks` (every mem's mark + current head),
  `Engine::set_review_mark` (explicit target only, validated per backend
  — garbage SHAs and malformed timestamps refuse `INVALID_CURSOR`;
  clearing is first-class; provenance and require-notes mirror
  `set_mem_sync_state`), and `Engine::review_mark_diff` (the accumulated
  delta since the mark; markless mems refuse with the new
  `REVIEW_MARK_NOT_SET` instead of silently equating "no mark" with "no
  changes"). Marks never gate writes — no mutation path consults them.
  Surfaces: the CLI gains `memstead review-mark list|set|clear|diff`
  (same cursor vocabulary as `memstead changes --since`; `set`/`clear`
  are note-gated warn-and-commit like every mutation), and the overview's
  `## Mems` roster carries a `Review mark` line for marked mems — the
  mark value plus a head-moved indicator, naming `changes_since` as the
  delta read, so agents see review state at cold-start without a new MCP
  tool. Markless mems stay unmarked in the roster (ordinary state, never
  flagged).
- **The mem-change event channel now carries sibling-process writes.**
  `reload_if_stale`'s drift arm emits the same `MemChangedEvent` the
  self-write path always emitted, so a broadcast subscriber (SSE
  forwarders foremost) sees every change to a mem — this engine's own
  commits and out-of-band siblings alike. Previously the channel was
  self-writes only, documented as such; no wire-shape change.
- **Folder mems join cross-process drift detection.** The filesystem
  backend's `current_head` now derives a drift cursor from its
  append-only changelog (the last line's RFC3339-millis `ts` — the same
  dialect `folder_changes_since` accepts), so a sibling process's commit
  to a folder mem triggers the same reload-before-operation /
  `MEM_RELOADED` / `MemChangedEvent` machinery git-branch mems always
  had. Self-write bookkeeping records the backend's own probe answer
  (`record_self_write` probes once post-commit), so an engine's own
  writes never masquerade as sibling drift on any backend. Folder mems
  with no changelog keep the historical no-drift-signal behavior.
- **Bulk per-mem topology projection: `Engine::mem_topology`.** One call
  returns `{nodes, edges, communities}` for a mem — every entity (id,
  title, type, global Louvain cluster id, stub flag), every relationship
  edge sourced in the mem with cross-mem targets marked
  (`target_in_mem: false`, reported at the source mem only, so composing
  all mems yields each edge exactly once), and the mem's community roster
  from the workspace-global partition. Coordinate-free and unpaged by
  contract. Unknown mems refuse with `UNKNOWN_MEM`. Hoists the projection
  UI consumers previously re-derived per surface (serve's private variant,
  the macOS app's paged N+1 assembly).
- **`Actor::App` provenance category (`Actor: app` trailer / changelog
  value).** Human-driven application embedders — the macOS app, the node
  app's HTTP surface, any future UI consumer — get their own caller
  category, distinct from `agent` (LLM over MCP) and `cli`. The paired
  `ClientId` names which software spoke and derives the commit author
  (`<client>@memstead.io`), exactly as agent/cli identities do; `external`
  keeps meaning out-of-band writes the engine discovered rather than
  performed. Additive: existing trailers, readers, and wire values are
  unchanged.
- **`create_mem` seeds commit with the caller's own provenance.**
  `MemCreateParams` gains `actor` + `client`; each transport passes its
  category (MCP `agent`, CLI `cli`, UniFFI/HTTP embedders `app`). The
  previous hardcoded `Actor::Agent` misattributed every non-MCP mem
  creation — including the macOS app's — as an agent write.
- **Schema-level `system_context` in the full `memstead_schema` payload.**
  A schema manifest's `system_message` — the author's voice/posture prose —
  was previously unreachable from the agent surface (its only consumer was
  the `memstead type` CLI markdown). `verbosity: "full"` now serves it as
  top-level `system_context`, wire-named to match the per-type key; schemas
  without the field render unchanged (key omitted). Third-party schemas
  remain structural-only.
- **Explicit `--storage folder|git-branch` override on `memstead mem init` /
  `create_mem`**, enabling mixed-backend workspaces (folder mems beside
  git-branch mems). Omitted, the workspace-shape heuristic is unchanged;
  `folder` forces a plain-markdown folder mem at the mem's location even
  inside a mem-repo workspace — its files sit visibly in the outer tree,
  and the outer-repo `.gitignore` append is skipped; `git-branch` refuses
  with a typed `INVALID_INPUT` in a workspace without `mem-repo/.git/`.
  The mount loader and runtime already dispatched per-mount — only the
  creation surface was missing. MCP and UniFFI wire shapes are unchanged.
- **Folder mems skip `README.md` at load.** A folder mem living visibly
  in a repository tree carries a human-facing README beside its entity
  files; the loader no longer parses it as an entity (quickstart already
  tolerated README-grade files at init — the load side now matches).
- **`memstead export` skips `README.md` too.** The export walker still
  collected it, so exporting a folder mem that carries a README failed
  strict validation with `missing frontmatter at README.md` — what load
  skips, export now skips as well.
- **`WorkspaceConfig` preserves unknown fields instead of refusing.** The
  engine's own runtime machinery writes fields the workspace-shape config
  struct did not model (`syncState` from the projection sync baseline,
  `writeGuidance`), so exporting any projection-maintained folder mem
  failed with `workspace config malformed: unknown field syncState` — and
  a rewrite would have dropped the fields. Unknown fields now flow through
  a flattened extra map and survive read-modify-write round-trips.
- **`--detach-incoming` on `memstead mem delete` — the mem-replacement
  affordance.** Deleting a mem that other Write-Mems still link into
  normally refuses `MEM_HAS_INCOMING_REFS`; with the flag, the delete
  proceeds, the referrers' files stay untouched, their edges degrade to
  unresolved stubs, and a later same-name `memstead mem init` re-adopts
  them — the intended flow when re-homing a mem (backend or location
  change) under a stable name. The response lists every detached referrer
  (`detached_referrers`) so re-adoption can be verified. CLI-only; MCP and
  UniFFI wire shapes are unchanged.
- **`software@0.1.0` declares its outbound knowledge-side cross-mem
  vocabulary, additively.** Two new `cross_mem_relationships` blocks let a
  software mem's entities anchor into their knowledge-side companions:
  `engineering` (REFERENCES / MOTIVATED_BY / DERIVED_FROM / VALIDATES) and
  `project` (REFERENCES / MOTIVATED_BY / DEPENDS_ON / IMPLEMENTS /
  SUPERSEDES / OWNS, OWNS staying actor-sourced) — census-driven from live
  paired-mem content. Intra-mem vocabulary, types, and every existing
  definition are untouched.
- **`project@0.1.0` gains the knowledge cluster — `decision` and `memo`,
  additively.** Field shapes are structurally identical to the `software@` /
  `engineering@` namesakes (decisions and memos migrate between the three
  schemas with metadata verbatim). `principle` additively gains an optional
  `justification` section and optional `authority`/`universality`
  engineering-lineage fields — no existing type, section, or field changes
  shape. The relationship vocabulary gains DERIVED_FROM / SPECIALIZES /
  GENERALIZES / DEFINES; the cross-mem vocabulary widens REFERENCES sources
  to the knowledge types and adds GOVERNS / MOTIVATED_BY / MOTIVATES /
  CONSTRAINS / DEFINES toward software mems plus a new `engineering` block.
  The `engineering@0.1.0` builtin gains its own outbound cross-mem block
  toward software mems (REFERENCES / GOVERNS / MOTIVATED_BY / MOTIVATES /
  IMPLEMENTS / CONSTRAINS) — census-driven from live standing-knowledge
  content.
- **New builtin schema `engineering@0.1.0` — standing engineering
  knowledge.** The knowledge-only counterpart of `software@0.1.0`: three
  types (`decision`, `principle`, `memo`) answering WHY the system is the
  way it is, with field shapes identical to their `software@0.1.0`
  namesakes so entities migrate between the two schemas with metadata
  intact. Current-state types are deliberately absent — a `spec` in a mem
  pinned to this schema refuses `UNKNOWN_ENTITY_TYPE`, making the
  knowledge/system-model class boundary a write-time gate. Census-driven
  strict relationship vocabulary (structural, reasoning, lifecycle, rule,
  abstraction, evidence groups); body wiki-links alias-emit `REFERENCES`.
  `software@0.1.0` is untouched.
- **Out-of-root folder mounts with portable anchoring: `--location` on
  `memstead mem init`.** A folder mem can now live at any path a config can
  express — including outside the workspace root (`--location
  ../public/engineering`, the monorepo/submodule case). The mount record
  keeps the caller's *expressed* form: a relative location serialises into
  `mounts.json` as that relative path, so a clone of the whole tree to a
  different absolute prefix still resolves the mount; an absolute location
  stays absolute (machine-pinned by expression). The location's basename
  must match the mem name's last segment (existing invariant); agent-mode
  creates outside the workspace root still refuse with
  `MEM_PATH_NOT_ALLOWED` / `outside_workspace` — out-of-root placement is
  operator-mode only. MCP and UniFFI wire shapes are unchanged.
- **Prepared-content hashing, hash backfill, and deterministic drift
  adjudication.** Anchor observation on a `path`-medium mem now computes
  the **prepared-content hash** of each present hash-bearing (`anchored` /
  `derived`) `file`/`span` artifact — SHA-256 (house 16-hex form) over a
  minimal canonical form (BOM stripped, CRLF/CR → LF, trailing newlines
  trimmed; binary bytes hash raw) — so a recorded hash adjudicates
  `resolves` / `drifted` (stable medium) / `recheck` (unstable medium)
  deterministically, with no LLM sampling on the hash leg. On first
  observation of a **hash-less** hash-bearing anchor whose artifact
  resolves, `projection verify` records the computed hash onto the anchor
  in the engine-owned anchors sidecar (a completed-run bookkeeping write,
  like the `#verified` baseline — never entity content), reported as
  `hash_backfilled` in the CLI output; the backfill is idempotent and the
  tier-3 recheck queue for such anchors drains instead of re-queueing
  forever. Class semantics hold: `authored` / `informed-by` anchors never
  gain hashes and never adjudicate `drifted`; a `tree`-grain anchor has no
  prepared form this cycle and still resolves `recheck`. Anchor-less mems
  are unaffected (no hashes are computed where no hash-bearing anchor
  exists).
- **`projection verify --full` — the complete measurement.** Walks the
  entire enumerable source `S(D)` (the rotating sample scheduler is
  bypassed and its state untouched), treats the per-run adjudication cap
  as unlimited, and performs the prepared-hash backfill, so the tier-1
  report's coverage and accuracy figures are computed over everything —
  the output leads with the full-measurement statement and carries no
  sampling or truncation caveat, and the JSON `full_resync` decision is
  `forced`. A facet over a non-enumerable medium refuses the whole run
  with the typed `PROJECTION_CAPABILITY_UNSUPPORTED` error instead of
  rendering a fabricated-complete report. Without the flag, the
  capped/sampled loop economics are byte-compatible with before.
- **`/sync --inventory <binding>` — the full stock-take as a sync mode.**
  The plugin's sync skill gains the inventory operation's skill leg: run
  the complete measurement (`projection verify --full`), then repair in
  passes off the rendered sync brief (mutations via the normal MCP
  surface, dispositions via `projection advance`) with a re-verify after
  each, until the brief reports nothing to sync and the re-verify is
  clean or every remaining finding carries a disposition — closing with
  the fidelity report, verdict first. Termination is a hard skill rule:
  the open work (open findings plus artifacts awaiting disposition) must
  strictly shrink every pass; a pass that shrinks nothing ends the run
  with an honest "did not converge" report naming the stuck items, never
  a silent loop. The skill keeps no state of its own — the engine's
  recorded dispositions are the resume point — and engine refusals (sync
  not enabled, non-enumerable medium) are relayed with their remedies,
  never pre-checked or worked around. The default (non-inventory) loop
  path is asserted untouched: renderer-level tests lock the sync brief's
  block sequence and sweep every build/verify/sync brief shape for
  inventory machinery.

### Fixed
- **Verify findings survive source-head movement.** The findings store now
  keys on the binding's `hash(D)` alone; the `source_head` a finding was
  observed at rides as metadata on the finding. Sync briefs present all
  open findings regardless of recorded head, so an open finding keeps
  appearing after the source advances — previously the `(hash(D),
  source_head)` key made every head move hide the open findings from all
  subsequent briefs (a campaign-confirmed leak: an orphan finding hid from
  4+ consecutive briefs). Verify merges each pass: re-observed targets take
  the pass's outcome (clean closes, a cap deferral never downgrades a
  prior `drifted`/`wrong` verdict), unobserved-but-still-open findings
  carry forward, and findings whose artifacts left `S(D)`, gained
  coverage, or whose anchors vanished are closed — resolved findings never
  re-present and the store cannot grow unboundedly. A binding-declaration
  edit still supersedes. The on-disk format is unchanged: existing stores
  in live workspaces load without loss (legacy same-hash per-head batches
  collapse to the latest on the next verify).
- `projection advance` now answers a medium-relative artifact id (the form
  agents naturally type, e.g. `a.rs` where the slice printed `src/a.rs`)
  with a remedy-bearing refusal: the `PROJECTION_ADVANCE_UNKNOWN_ARTIFACT`
  message names the expected workspace-relative dialect and carries the
  concrete corrected id when prefixing the medium root yields a presented
  id (machine-readable as `corrected_artifacts` in the error details). The
  accepted dialect does not widen — the medium-relative form is still
  refused, keeping one id dialect across enumeration, anchors, coverage,
  and advance.
- `update --from` silently dropped `--dry-run` and `--expected-hash` while
  its help text promised the hash-mode flags were respected. Both now apply
  exactly as on the inline path — `--dry-run` forces a dry run (validated,
  nothing written), `--expected-hash` enforces CAS and overrides the file's
  `expected_hash` field — and the content flags (`--section`, `--append`,
  `--patch`/`--patch-all`, `--metadata`/`--metadata-unset`,
  `--declare-relations`, `--anchor`) now conflict with `--from` at parse
  time instead of being silently ignored. The `--from` help states exactly
  which flags apply.
- Three projection-pipeline defects found by a controlled sync campaign
  (every binding with a non-root medium pointer was affected):
  anchor observation double-prefixed workspace-relative artifact ids and
  reported every such anchor `orphaned`; the default-scaffolded `**/*`
  facet scope was lexically re-rooted onto the medium git root, fataling
  git and silently degrading all change detection to no-signal; and
  source enumeration walked `.git`/`.svn`/`.hg` internals into the
  coverage denominator while the dead-deny scan pruned them (two
  walkers, two answers).

### Changed
- The sync brief for a changed slice now carries a bounded **stale-claim
  search** step: extract the changed facts from the changed artifacts,
  search the destination mem for claims about them (`memstead_search`
  variants), and judge only entities whose claims mention a changed fact —
  closing the slice-blinkering blind spot where a falsified claim stood
  because its entity's anchors never intersected the slice. The step is
  bound to the changed facts (a cosmetic change yields an empty fact set
  and instructs nothing — no whole-mem sweep, no live-verify, no rewrite
  license), renders only when the cursor carries actual changed artifacts,
  and the never-rewrite-unchanged-sections rule stays in the brief.
- Build briefs (discovery and one-shot) now carry a **provenance
  instruction**: attach `anchors[]` to every entity mutation, naming the
  source artifact(s) the entity is drawn from. Rendered engine-side so it
  appears exactly when the running binary accepts the parameter — `/ingest`
  runs stop producing unanchored entities that surface as false coverage
  gaps and defeat the advance gate's auto-`worked`.
- The sync brief's disposition window now states the **live auto-`worked`
  behavior** (anchored writes dispose themselves; agents supply
  dispositions only for the residue), replacing the stale
  "auto-derivation lands in a later cycle" note that predated its own
  implementation. The `/sync` skill's advance step aligns.
- The `/sync` skill may now call `memstead_schema` — the schema-discovery
  contract requires it before any create/update, and the absorption of
  `/reconcile`'s write recipes explicitly deferred section/rel-type
  vocabulary to schema lookup at write time.
- The binding edit layer (`memstead-base::pipeline_edit`, reached via the
  UniFFI `add_projection` / `update_projection` methods) now carries the
  **full author-editable binding record** instead of the five
  projection-level fields: the `operations` block, `deny_paths`,
  `coverage_semantics`, `rules`, and `prune` are all authorable through
  the one update seam. Payloads are patches — an absent field is
  preserved (the preserve-operations guarantee, extended to every field),
  explicit `null` clears `intent` / `rules` / `prune` (rules were
  previously set-only), a present `operations` block replaces the block,
  and `version` stays engine-managed. Candidate records are validated
  against the medium-capability matrix before anything is written —
  e.g. declaring `sync` over a `web` medium refuses with the typed
  remedy-bearing message; refusals a stored record already produces
  never block an unrelated edit. Edits that would introduce a dangling
  facet/medium reference are refused; creates refuse duplicates and a
  missing `destination_mem`.
- MCP SDK (`rmcp`) upgraded 1.4 → 2.2, aligning with the MCP 2025-11-25
  spec types. The JSON wire format is unchanged — tool responses,
  envelopes, and `structuredContent` shapes are byte-identical (the
  wire-shape suite passes unmodified); the migration is Rust-API-level
  only (`Content` → `ContentBlock`).
- Crypto dependencies upgraded across the digest-0.11 ecosystem: `sha2`
  0.10 → 0.11 and `ed25519-dalek` 2 → 3 (key generation now seeds from
  `getrandom::SysRng`). Hash strings and signature bytes are unchanged —
  entity `_hash` values, ingest change-detection digests, and publish
  signatures stay byte-identical.

- **Claude Code plugin diet (0.5.0)** — the plugin is cut to its
  adapter core. `/verify` folds into `/sync` as its `--verify <binding>`
  read-only mode (one fewer skill, same capability); `/learn` shrinks to
  its non-obvious rules (variant enumeration, token-budgeted reads,
  third-party-origin distrust); the `check-realization` hook only spawns
  the CLI when `/setup` has recorded an installed binary (one file read
  instead of a doomed subprocess per edit); the entity-edit guard's
  fail-closed branch keys on the resolved mem-dir name instead of a
  hardcoded legacy `specs`; and the `/ingest` router now points at
  `/setup` when the `memstead` binary is missing instead of handing the
  agent an empty prompt.

- **UniFFI `Status` shrunk to its consumer-backed graph counts**
  (`entity_count`, `edge_count`) — a UDL break for the macOS app only.
  The rename-preserving superset fields (`stub_count`, `edge_types`,
  `community_count`, `mem_count`, `types_in_use`, `writable_mems`,
  `read_mems`) are gone: roster facts ride `mem_roster`, health facts
  ride `get_health` (the deferred data-source rework, macos-deferred-ui).
  CLI `memstead status` and every MCP surface are untouched.

- **New UniFFI read `mem_config_json(mem)`** — a mem's declared config as
  JSON in the on-disk `config.json` shape (camelCase; `syncState` carries
  the engine-recorded `#synced`/`#verified` baselines). Backend-uniform: a
  git-branch mem's config lives on the `__MEMSTEAD` ref and was previously
  unreachable from any FFI consumer by file path. Read-only; typed
  NotFound for an unknown mem.

### Fixed
- **The `#verified` baseline is now written.** `projection verify` records
  `<binding>/<facet>#verified = <observed facet head>` on every completed
  run, through the engine's sync-state writer — previously nothing wrote
  the token, so `status`/report rendered "never verified" forever and a
  `trigger: loop` verify was due on every `--all` pass. A failed or
  aborted run never advances the token; the recorded keys surface in the
  verify output (`verified_baseline` in `--json`).

### Removed
- The accidental `memstead-schema` release app: Cargo auto-detected the
  repo-internal `emit_json_schemas` dev tool as a binary, so cargo-dist
  shipped it — installer and Homebrew formula included — in v0.2.0 and
  v0.3.0. The crate is now dist-opted-out; the stray tap formula is
  removed separately.
- **Plugin hooks that served the dogfood topology or non-product
  concerns, not external installers**: the `mem-drift-notify` /
  `mem-drift-snapshot` pair plus their bespoke stdio MCP client (two
  engine boots per conversational turn to pre-announce an event the
  engine already handles via `MEM_RELOADED` / `HASH_MISMATCH`), and the
  `guard-secrets-read` / `guard-secrets-bash` pair (generic secrets
  hygiene with false positives — `.npmrc`, `.env.example` — that Claude
  Code's own `permissions.deny` rules cover declaratively).
- **Dev tooling out of the shipped plugin payload** (a marketplace
  install copies the whole plugin directory): the roster prose lint and
  the plugin architecture guard moved to `scripts/`; the format schemas
  moved to `docs/schemas/` with the frozen `memstead-plugin/v0` tree,
  the never-wired `versions.mjs` format-negotiation layer, and the
  `validate-live-workspace` walker deleted outright (pre-v1 migration is
  the engine's own Rust migrate path).

## [0.3.0] - 2026-07-11

The projection-pipeline release. This is a breaking pre-1.0 release: it
retires the four-primitive ingest config store in favour of a first-class,
versioned **binding**, adds **anchors** as the provenance primitive, and
replaces `memstead stats` with `memstead status`. It ships the binaries the
repo and docs already describe — the shipped Claude Code plugin's ingest
front door calls `memstead projection`, a command that did not exist in the
0.2.0 binaries.

### Added
- `memstead projection` — binding (projection-promotion) tooling. One
  versioned binding file per source→mem obligation replaces the
  `projections/` + `ingests/` store. Subcommands: `projection init`
  (scaffold a fresh v1 binding non-interactively), `projection brief` /
  `projection brief --all` (render the Markdown run-brief an agent
  consumes; `--all` selects the next due binding by round-robin + backoff),
  `projection advance` (record disposition-gated sync-baseline advances),
  `projection migrate` (promote both legacy declaration generations — the
  root-folder layout and the gen-2 four-primitive store — into v1
  bindings), and `projection enable <build|sync|verify>` (add a missing
  operation block).
- **Anchors** — the provenance primitive. `memstead create` and
  `memstead update` accept `--anchor` (and `anchors[]` via `--from`); the
  MCP `memstead_create` / `memstead_update` tools gain an optional
  `anchors[]` parameter on both server flavours. New read-only
  `memstead anchors <id>` lists an entity's anchors and composition, and
  `memstead anchors --artifact <path>` reverse-looks-up every entity whose
  anchor references a path. Anchor sidecars survive `.mem` archive export
  and canonical repack. `memstead_entity` surfaces `anchors` and
  `anchor_composition` as additive fields.
- `memstead status` — node/edge counts, schema distribution, and
  per-binding projection state.
- Typed `INVALID_ANCHOR` error with recovery details across the CLI and
  both MCP flavours.

### Changed
- `memstead status` **replaces** `memstead stats`. Health stays
  lint-focused; on the MCP surface the former stats data is folded into
  `memstead_health` (there is no MCP stats tool).
- Binding format **v1**: one versioned binding file carries `intent`,
  `source_facets`, `reference_mems`, `destination_mem`, `deny_paths`,
  `coverage_semantics`, `rules`, and `operations{build,sync,verify}`.
- The Claude Code plugin's anchors capability gate now keys on the first
  anchors-capable binary (`0.3.0`); a recorded pre-0.3.0 binary fails
  closed to the degraded (no-anchors) path rather than probing by error.

### Removed
- `memstead stats` — superseded by `memstead status`.

## [0.2.0] - 2026-07-04

This release ships the binaries the public documentation already
describes: `v0.1.0` was tagged 71 minutes before `memstead quickstart`
and `memstead schema new` landed, so the published 0.1.0 binaries were
missing the documented newcomer happy path.

### Added
- `memstead quickstart` and `memstead schema new` — the two-command cold start.
  One `quickstart` run creates the workspace, a mem pinned to the built-in
  `default` schema, a seed entity, and the MCP wiring for the agent(s) you pick
  (Claude Code, Codex, Cursor, Gemini CLI).
- CLI transport commands for git-branch workspaces: `fetch`, `pull`, `push`,
  `branch-reset`, and `remote-add`.
- `memstead mem set-description`.
- Docs site: narrative guides and the glossary page.

### Changed
- The build-flavour pair is named lean/full everywhere.
- Export resolves installed schemas on both storage backends.

### Fixed
- `branch_reset` accepts the full-ref branch form on the git-branch backend.
- The pipeline store refuses path-escaping mem/name values.
- Archive read paths enforce the validator's decompression caps.
- The entity loader survives parser panics (per-file isolation boundary).
- Folder-backend archive assembly resolves installed schemas on publish.
- Cold-start round-1 text fixes: `create --help` documents the `--relation`
  filesystem-mem limitation and the `--from` JSON `entity_type` field name;
  built-in schema texts no longer claim an open relationship vocabulary;
  `install.sh` states the `.ai`/`.io`/GitHub origin relationship.

## [0.1.0] - 2026-07-02

First tagged release, with pre-built binaries for macOS, Linux, and Windows
(shell installer at `https://memstead.io/install.sh` and the
`memstead/homebrew-memstead` Homebrew tap).

### Added
- Initial public release of the open engine: the schema layer, the in-memory
  store, the folder and git-branch storage backends, the `memstead` CLI, and the
  `memstead-mcp` MCP server.

[Unreleased]: https://github.com/memstead/memstead/compare/v0.31.0...HEAD
[0.31.0]: https://github.com/memstead/memstead/compare/v0.30.0...v0.31.0
[0.30.0]: https://github.com/memstead/memstead/compare/v0.29.1...v0.30.0
[0.29.1]: https://github.com/memstead/memstead/compare/v0.29.0...v0.29.1
[0.29.0]: https://github.com/memstead/memstead/compare/v0.28.0...v0.29.0
[0.28.0]: https://github.com/memstead/memstead/compare/v0.27.1...v0.28.0
[0.27.1]: https://github.com/memstead/memstead/compare/v0.27.0...v0.27.1
[0.27.0]: https://github.com/memstead/memstead/compare/v0.26.1...v0.27.0
[0.26.1]: https://github.com/memstead/memstead/compare/v0.26.0...v0.26.1
[0.26.0]: https://github.com/memstead/memstead/compare/v0.25.0...v0.26.0
[0.25.0]: https://github.com/memstead/memstead/compare/v0.24.0...v0.25.0
[0.24.0]: https://github.com/memstead/memstead/compare/v0.23.0...v0.24.0
[0.23.0]: https://github.com/memstead/memstead/compare/v0.22.0...v0.23.0
[0.22.0]: https://github.com/memstead/memstead/compare/v0.21.0...v0.22.0
[0.21.0]: https://github.com/memstead/memstead/compare/v0.20.0...v0.21.0
[0.20.0]: https://github.com/memstead/memstead/compare/v0.19.0...v0.20.0
[0.19.0]: https://github.com/memstead/memstead/compare/v0.18.1...v0.19.0
[0.18.1]: https://github.com/memstead/memstead/compare/v0.18.0...v0.18.1
[0.18.0]: https://github.com/memstead/memstead/compare/v0.17.0...v0.18.0
[0.17.0]: https://github.com/memstead/memstead/compare/v0.16.0...v0.17.0
[0.16.0]: https://github.com/memstead/memstead/compare/v0.15.0...v0.16.0
[0.15.0]: https://github.com/memstead/memstead/compare/v0.14.0...v0.15.0
[0.14.0]: https://github.com/memstead/memstead/compare/v0.13.0...v0.14.0
[0.13.0]: https://github.com/memstead/memstead/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/memstead/memstead/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/memstead/memstead/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/memstead/memstead/compare/v0.8.1...v0.10.0
[0.8.1]: https://github.com/memstead/memstead/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/memstead/memstead/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/memstead/memstead/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/memstead/memstead/compare/v0.4.0...v0.6.0
[0.4.0]: https://github.com/memstead/memstead/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/memstead/memstead/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/memstead/memstead/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/memstead/memstead/releases/tag/v0.1.0
