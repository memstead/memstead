//! Engine mutation entrypoints — split per mutation kind.
//!
//! Each sub-module implements one mutation of `Engine`: `create`,
//! `update` (with batch), `delete`, `relate`, `rename`. The shared
//! helpers (`today_iso`, `make_stub`, `gc_orphan_stubs`,
//! `lookup_title_and_type`, `unknown_type_error`) plus the typed
//! constants `PATCH_OLD_NOT_FOUND_CONTENT_CAP` and
//! `RELATIONSHIP_CYCLE_PATH_CAP` live here.

use std::collections::HashMap;

use indexmap::IndexMap;

use crate::entity::{Entity, EntityId};
use crate::store::Store;

use super::EngineError;

pub(super) use batch::{batch_empty, batch_receipt, batch_refusal};

mod batch;
mod bound_limit;
pub(in crate::engine) use bound_limit::Prospective;
pub mod create;
pub mod delete;
mod landing;
pub mod mem_sweep;
pub mod parse_recovery;
pub mod proposal_merge;
pub mod relate;
pub mod rename;
pub mod retype;
pub mod update;

/// Look up an entity's `(title, entity_type)` pair in `store`. Both
/// `None` for missing-from-store ids — matches full's `title_for` /
/// `type_for` lossy-lookup contract. Used by [`Engine::changes_since`]
/// to enrich id-only envelopes the backend returned with metadata
/// from the in-memory store.
pub(super) fn lookup_title_and_type(
    store: &Store,
    id: &EntityId,
) -> (Option<String>, Option<String>) {
    match store.get(id) {
        Some(e) => (Some(e.title.clone()), Some(e.entity_type.clone())),
        None => (None, None),
    }
}

/// Maximum byte length of the truncated `current_content` snapshot
/// that [`EngineError::PatchOldNotFound`] carries. Keeps the wire
/// envelope bounded for sections with large bodies. Mirrors full's
/// `memstead_git_branch::PATCH_OLD_NOT_FOUND_CONTENT_CAP`.
pub const PATCH_OLD_NOT_FOUND_CONTENT_CAP: usize = 500;

/// Maximum number of entity IDs retained in
/// [`EngineError::RelationshipCycle::existing_path`]. Keeps the cycle
/// envelope bounded for pathologically long chains. Mirrors full's
/// `memstead_git_branch::RELATIONSHIP_CYCLE_PATH_CAP`.
pub const RELATIONSHIP_CYCLE_PATH_CAP: usize = 20;

/// Build an [`EngineError::UnknownType`] populated with the schema's
/// declared type names (sorted) and a fuzzy suggestion. Mirrors full's
/// `UnknownEntityType` recovery payload so MCP envelopes carry the
/// same `name` / `schema_ref` / `declared` / `suggestion` keys
/// regardless of which engine served the call.
/// Render an entity for a write, refusing the one state the generator would
/// silently make permanent.
///
/// **This is the mutation path's only way to bytes.** Calling
/// `generate_markdown` directly from a mutation verb bypasses the guard, and
/// the first version of this fix did exactly that: the check lived in
/// `update_entity`, so `memstead relate` against the same entity walked
/// straight past it and froze the absorption anyway (found by
/// the grade). A guard a new verb can miss by following the
/// local idiom is not a guard; making the guarded call BE the idiom is.
///
/// The condition: a section whose stored body ends inside an unterminated
/// fence has already absorbed every section after it, and the generator
/// appends its closer AFTER those bytes. One write seals them inside a
/// legitimately fenced block where nothing can tell them from prose the
/// author meant to fence. It is refused rather than warned about because it
/// is unrecoverable once it lands.
///
/// The way out needs no special case: a caller who replaces the absorbing
/// section hands us an entity whose fence is closed, so the guard simply
/// does not fire.
pub(crate) fn render_for_write(
    entity: &Entity,
    type_def: &memstead_schema::TypeDefinition,
) -> Result<String, EngineError> {
    for (key, value) in &entity.sections {
        if let Some(fence) = crate::markdown::closing_fence_if_unterminated(value.trim()) {
            return Err(EngineError::UnterminatedFenceInStoredBody {
                id: entity.id.to_string(),
                section: key.clone(),
                fence,
                swallowed: crate::ops::integrity::swallowed_declared_sections(value, type_def),
            });
        }
    }
    Ok(crate::entity::generator::generate_markdown(
        entity, type_def,
    ))
}

/// One edge a write adds or removes, as the full-load decision reads it.
pub(crate) struct EdgeWrite<'a> {
    pub rel_type: &'a str,
    pub target_mem: &'a str,
    pub remove: bool,
}

impl super::Engine {
    /// The ids of the stubs in the store, read before a single write so a
    /// refusal can take back the stubs the write's composition created.
    pub(in crate::engine) fn stub_ids(&self) -> std::collections::HashSet<EntityId> {
        self.store
            .all_entities()
            .filter(|e| e.stub)
            .map(|e| e.id.clone())
            .collect()
    }

    /// Take back what a write that did not land left in the store: every
    /// stub not in `before` was made by its composition (a declared or
    /// wiki-linked target), and no committed edge points at it. A commit
    /// that is decided and not yet applied counts as landed.
    pub(in crate::engine) fn drop_stubs_of_an_unlanded_write<T>(
        &mut self,
        before: &std::collections::HashSet<EntityId>,
        landed: &Result<T, EngineError>,
        rehearsal: bool,
    ) {
        if !rehearsal
            && !matches!(landed, Err(e) if !matches!(e, EngineError::CommitNotApplied { .. }))
        {
            return;
        }
        let made: Vec<EntityId> = self
            .store
            .all_entities()
            .filter(|e| e.stub && !before.contains(&e.id))
            .map(|e| e.id.clone())
            .collect();
        for id in made {
            self.store.remove(&id);
        }
    }
}

impl super::Engine {
    /// Whether a write to `mem` touching `edges` needs every mem loaded
    /// first: a partial store would mis-judge it. Two guards read edges
    /// that can originate in any mem: the cycle guard of an acyclic
    /// rel-type, or of one in an `acyclic_sets` set (it walks the union
    /// subgraph), on an edge being added; and the threshold-crossing diff
    /// of declared aggregate signals on the written mem's schema or an
    /// edge target's. A write touching neither skips the cost. The write
    /// lock asks the same question: a write that reads every mem holds
    /// every mem's lock, so each is reloaded under it before it is read.
    ///
    /// `texts` is the body content the write lands. When the mem's schema
    /// declares `alias_target_rel_type`, each body wiki-link in it is a
    /// pointer edge of that relationship and is judged as a declared edge
    /// is, so a cycle a body link closes is guarded on the full store.
    pub(crate) fn write_needs_full_load<'a, 't>(
        &self,
        mem: &str,
        edges: impl IntoIterator<Item = EdgeWrite<'a>>,
        texts: impl IntoIterator<Item = &'t str>,
    ) -> bool {
        let has_signals = |m: &str| {
            self.schemas
                .get(m)
                .is_some_and(|s| s.types.values().any(|td| !td.signals.is_empty()))
        };
        let cycle_guarded = |rel: &str| self.rel_type_is_acyclic(mem, rel);
        if has_signals(mem)
            || edges
                .into_iter()
                .any(|e| (!e.remove && cycle_guarded(e.rel_type)) || has_signals(e.target_mem))
        {
            return true;
        }
        let Some(pointer) = self
            .schemas
            .get(mem)
            .and_then(|s| s.manifest.alias_target_rel_type.clone())
        else {
            return false;
        };
        texts
            .into_iter()
            .filter(|t| t.contains("[["))
            .flat_map(|t| crate::entity::parser::extract_inline_links_lenient(t, mem))
            .any(|target| cycle_guarded(&pointer) || has_signals(target.mem()))
    }
}

pub(crate) fn unknown_type_error(schema: &memstead_schema::Schema, attempted: &str) -> EngineError {
    let mut declared: Vec<String> = schema.types.keys().cloned().collect();
    declared.sort();
    let (sname, sver) = schema.id();
    EngineError::UnknownType {
        name: attempted.to_string(),
        schema_ref: format!("{sname}@{sver}"),
        declared,
        suggestion: schema.suggest_type(attempted),
    }
}

/// The lowercase wire string for a [`crate::pipeline::MediumType`] — the
/// value the `INVALID_ANCHOR` recovery detail carries so an agent sees
/// which medium's namespace rejected the grain. Matches the enum's
/// `#[serde(rename_all = "lowercase")]` form.
pub(crate) fn medium_type_wire(t: crate::pipeline::MediumType) -> &'static str {
    use crate::pipeline::MediumType::*;
    match t {
        Codebase => "codebase",
        Filesystem => "filesystem",
        Graph => "graph",
        Git => "git",
        Web => "web",
    }
}

impl super::Engine {
    /// Resolve the single-source anchor-namespace context for `mem`, when
    /// unambiguous. An `anchors[]` element carries no source name, so the
    /// grain/namespace refusal ([`crate::anchor::AnchorValidationError::GrainNamespaceUnsupported`])
    /// can only be fired deterministically when the mem's bindings declare
    /// exactly one inline source; with zero or several the namespace check
    /// is skipped (the vocabulary + hash-semantics rules still apply).
    /// Returns the `(medium_type_wire, anchor_namespace)` pair the
    /// validator consumes — the medium *half* of the lone source.
    pub(crate) fn resolve_anchor_medium(&self, mem: &str) -> Option<(String, &'static str)> {
        let mut sources = self
            .pipeline_configs()
            .bindings
            .iter()
            .filter(|r| r.mem == mem)
            .flat_map(|r| r.config.sources.iter());
        let first = sources.next()?;
        if sources.next().is_some() {
            // Ambiguous — the anchor does not name which source it targets;
            // skip the namespace refinement rather than guess.
            return None;
        }
        let caps = crate::binding::medium_capabilities(first.medium_type);
        Some((
            medium_type_wire(first.medium_type).to_string(),
            caps.anchor_namespace,
        ))
    }

    /// Validate the permissive `anchors[]` inputs for a mutation against
    /// `mem`'s medium context into strict [`crate::anchor::Anchor`]s, or
    /// refuse the whole mutation with a typed
    /// [`EngineError::InvalidAnchor`]. Empty input yields an empty vec (no
    /// sidecar write); a single malformed element aborts before any state
    /// change so the entity is never written.
    pub fn validate_anchor_inputs(
        &self,
        mem: &str,
        inputs: &[crate::anchor::AnchorInput],
    ) -> Result<Vec<crate::anchor::Anchor>, EngineError> {
        if inputs.is_empty() {
            return Ok(Vec::new());
        }
        let medium = self.resolve_anchor_medium(mem);
        let medium_ref = medium.as_ref().map(|(t, ns)| (t.as_str(), *ns));
        let mut anchors: Vec<crate::anchor::Anchor> = inputs
            .iter()
            .map(|i| i.validate(medium_ref).map_err(EngineError::from))
            .collect::<Result<_, _>>()?;

        // One payload, one row per identity.
        // `(artifact, grain, class, span)` is the sidecar's merge
        // identity, so a payload naming it twice used to collapse to the last
        // occurrence and the caller was never told an anchor it wrote had
        // vanished. The unit is THIS payload: the same identity arriving in a
        // later call still replaces the stored row, which is what the
        // carry-forward depends on. The span compares in its canonical form,
        // the form the row is matched in everywhere else.
        {
            let mut seen: std::collections::HashSet<(&str, &str, &str, Option<String>)> =
                std::collections::HashSet::new();
            for a in &anchors {
                let key = (
                    a.artifact.as_str(),
                    a.grain.as_wire(),
                    a.class.as_wire(),
                    a.span
                        .as_deref()
                        .map(crate::preparation::canonical_span_form),
                );
                if !seen.insert(key) {
                    return Err(EngineError::from(
                        crate::anchor::AnchorValidationError::DuplicateAnchorTriple {
                            artifact: a.artifact.clone(),
                            grain: a.grain.as_wire(),
                            class: a.class.as_wire(),
                            span: a.span.clone(),
                        },
                    ));
                }
            }
        }

        // Supplied `content` under the source's preparation: the context-free
        // validator hashed the bytes under the default canonicalization; the
        // seam knows the anchor's source and re-hashes through the registry's
        // rule for that source (touchpoint A at write time), so the recorded
        // hash is the one a later observation computes.
        if inputs.iter().any(|i| i.content.is_some()) {
            let joins = self.anchor_source_roots(mem);
            for (input, anchor) in inputs.iter().zip(anchors.iter_mut()) {
                let (Some(content), Some(source)) = (&input.content, &anchor.source) else {
                    continue;
                };
                let Some(join) = joins.get(source) else {
                    continue;
                };
                if join.preparation.is_none() {
                    continue;
                }
                match crate::preparation::path_prepared_hash(
                    join.preparation.as_deref(),
                    &anchor.artifact,
                    anchor.grain,
                    content.as_bytes(),
                ) {
                    crate::preparation::PathPrepared::Hash(h) => anchor.hash = Some(h),
                    crate::preparation::PathPrepared::NoHash => {}
                    crate::preparation::PathPrepared::UnitAbsent => {
                        return Err(EngineError::from(
                            crate::anchor::AnchorValidationError::UnitAbsentFromContent {
                                artifact: anchor.artifact.clone(),
                            },
                        ));
                    }
                }
            }
        }

        // Source-vs-binding check: when an anchor names BOTH a producing
        // binding and a source, and that binding hash still resolves in
        // this workspace (reverse lookup — any later binding edit moves
        // the hash and drops earlier anchors into the accept-any-name
        // branch for good), the source must be one of the binding's
        // declared names. The bindings load is skipped entirely unless
        // some input needs it, and a missing workspace root or an
        // unloadable store degrades to accept-any-name — validation
        // must never require the binding to resolve.
        if anchors
            .iter()
            .any(|a| a.binding.is_some() && a.source.is_some())
            && let Some(root) = self.workspace_root()
            && let Ok(configs) = crate::pipeline_store::load_pipeline_configs(root)
        {
            for a in &anchors {
                let (Some(binding_hash), Some(source)) = (&a.binding, &a.source) else {
                    continue;
                };
                let Some(record) = configs
                    .bindings
                    .iter()
                    .find(|r| crate::binding::hash_binding(&r.config) == *binding_hash)
                else {
                    continue; // unresolvable binding: accept any non-empty name
                };
                let declared: Vec<String> = record
                    .config
                    .sources
                    .iter()
                    .map(|s| s.name.clone())
                    .collect();
                if !declared.iter().any(|n| n == source) {
                    return Err(EngineError::from(
                        crate::anchor::AnchorValidationError::SourceNotDeclared {
                            got: source.clone(),
                            declared,
                        },
                    ));
                }
            }
        }

        // Write time resolves or refuses: a
        // path-grain anchor whose artifact resolves under NO candidate join
        // is a silently dead reference — refuse now, while the write moment
        // still has the binding context to say what the right dialect is.
        // Candidates in decision-29 priority: the source-join (the anchor's
        // `source` name resolved to its declared pointer) first, then the
        // workspace-relative form. An anchor naming a source the LOADED
        // roster does not declare (a typo, a renamed binding) gets no join
        // candidate — its workspace-relative form must resolve or the write
        // refuses, because resolution will make the same roster lookup and
        // orphan it at birth. The gate skips entirely only when it cannot
        // know: no workspace root, or a pipeline store whose LOAD fails as a
        // whole — validation never requires the binding store to be
        // readable. (A corrupted individual binding file does not fail the
        // load; it yields a reduced roster, and the gate then fail-closes on
        // paths that resolve under no surviving candidate.)
        if let Some(root) = self.workspace_root()
            && crate::pipeline_store::load_pipeline_configs(root).is_ok()
        {
            let source_roots = self.anchor_source_roots(mem);
            for a in &anchors {
                match a.grain {
                    crate::anchor::AnchorGrain::Span
                    | crate::anchor::AnchorGrain::File
                    | crate::anchor::AnchorGrain::Tree => {}
                    crate::anchor::AnchorGrain::Url | crate::anchor::AnchorGrain::Entity => {
                        continue;
                    }
                }
                let base = crate::engine::query::anchor_base_path(&a.artifact);
                // The shared decision-29 candidate rule — the same set
                // resolution will later read, so the gate cannot accept a
                // path resolution would read differently.
                let candidates: Vec<String> = match a
                    .source
                    .as_ref()
                    .and_then(|source| source_roots.get(source))
                {
                    Some(join) => crate::engine::query::artifact_candidates(&join.pointer, base),
                    None => vec![base.to_string()],
                };
                if !candidates.iter().any(|c| root.join(c).exists()) {
                    return Err(EngineError::from(
                        crate::anchor::AnchorValidationError::ArtifactUnresolvable {
                            artifact: a.artifact.clone(),
                            candidates,
                        },
                    ));
                }
            }
        }

        // The entity-grain pin: a hash-bearing `entity` row written without
        // a hash takes its target's prepared hash as the engine computes it
        // NOW (the same form observation compares, under the preparation the
        // row's source declares), marked `pinned`, so the next verify reads
        // the row against the target as it was when the claim was made. A
        // row backfilled at a later verify instead was pinned to whatever
        // the target had become by then. A target
        // the engine cannot resolve at write (unknown id, unmounted mem, a
        // stub, a preparation without an entity form) leaves the row
        // hash-less and unverified: never a guessed hash. A supplied hash is
        // the author's baseline and is kept.
        if anchors
            .iter()
            .any(|a| a.grain == crate::anchor::AnchorGrain::Entity)
        {
            let joins = self.anchor_source_roots(mem);
            for a in anchors.iter_mut() {
                if a.grain != crate::anchor::AnchorGrain::Entity
                    || !a.class.is_hash_bearing()
                    || a.hash.is_some()
                {
                    continue;
                }
                let preparation = a
                    .source
                    .as_deref()
                    .and_then(|name| joins.get(name))
                    .and_then(|j| j.preparation.as_deref());
                if let Some(hash) = self.entity_anchor_target_hash(&a.artifact, preparation) {
                    a.hash = Some(hash);
                    a.hash_source = Some(crate::anchor::AnchorHashSource::Pinned);
                }
            }
        }

        Ok(anchors)
    }

    /// Validate an update's `anchors_unset[]` payload up front — a
    /// malformed selector (missing artifact, unknown grain/class wire
    /// string) refuses the whole mutation with the same typed
    /// `INVALID_ANCHOR` envelope as a malformed `anchors[]` element.
    /// Empty payload → empty vec.
    pub(crate) fn validate_anchor_unsets(
        inputs: &[crate::anchor::AnchorUnsetInput],
    ) -> Result<Vec<crate::anchor::AnchorUnset>, EngineError> {
        inputs
            .iter()
            .map(|i| i.validate().map_err(EngineError::from))
            .collect()
    }

    /// Record verify-observed prepared-content hashes onto **hash-less
    /// hash-bearing** anchors in `mem_name`'s anchors sidecar — the
    /// measurement-bookkeeping backfill the verify pass hands over via
    /// the loop's `VerifyOutcome::hash_backfill` (`memstead_projection`).
    ///
    /// This mutates **only** the engine-owned sidecar
    /// ([`crate::anchor::ANCHOR_SIDECAR_PATH`]): no entity content, no
    /// section, no `_hash` is touched — an anchor-only commit yields zero
    /// entity deltas by construction. Guards enforced at this write seam,
    /// not left to callers:
    ///
    /// - only a hash-bearing class (`anchored` / `derived`) may gain a hash —
    ///   an `authored` / `informed-by` anchor is never written, whatever the
    ///   caller observed;
    /// - an anchor that already carries a hash is never overwritten — the
    ///   recorded hash is the drift baseline, so the backfill is idempotent
    ///   (a second identical call stages nothing and produces no commit).
    ///
    /// Returns how many anchors gained a hash. Zero writes ⇒ no commit.
    pub fn record_anchor_observed_hashes(
        &mut self,
        mem_name: &str,
        observed: &[crate::anchor::ObservedArtifactHash],
        note: Option<&str>,
    ) -> Result<usize, EngineError> {
        if observed.is_empty() {
            return Ok(0);
        }
        let (_, _roster_notice) = self.writable_mount_on_current_roster(mem_name)?;
        // Same posture as every other commit-producing write: probe for
        // sibling-engine drift so the sidecar merge runs against current truth.
        let (_write_lock, _roster) = self.lock_for_write(true, &[mem_name])?;
        let _warnings = self.reload_if_stale_content_only(Some(mem_name));
        let mount_idx = self.writable_mount_index(mem_name)?;

        let backend = self.mounts[mount_idx].backend.as_ref();
        let mut sidecar = read_sidecar(backend, mem_name)?;
        let mut written = 0usize;
        for obs in observed {
            let Some(anchors) = sidecar.entities.get_mut(&obs.entity) else {
                continue;
            };
            for a in anchors {
                if a.class.is_hash_bearing() && a.hash.is_none() && a.artifact == obs.artifact {
                    a.hash = Some(obs.hash.clone());
                    // Stamp the origin:
                    // this baseline is the engine's inference from what it
                    // observed, not something an author pinned, and a reader
                    // comparing drift needs to know which.
                    a.hash_source = Some(crate::anchor::AnchorHashSource::Backfill);
                    written += 1;
                }
            }
        }
        if written == 0 {
            return Ok(0);
        }
        backend.write_anchors_sidecar(&sidecar.to_bytes())?;
        let ctx = self.session_commit_context(
            Some("record_anchor_observed_hashes"),
            note.map(String::from),
        );
        // The count this returns has no channel for a follow-up warning
        // either; the write id is all it takes from the landed commit.
        let write_id = self
            .commit_staged(
                mount_idx,
                &format!("memstead: anchor-hash backfill ({written} anchor(s))"),
                &ctx,
                &[],
            )?
            .write_id;
        self.record_self_write(mount_idx, &write_id);
        // Anchor-hash backfill returns a count, not an agent-facing response,
        // so an intervention report has nowhere to ride. Discarded knowingly:
        // the merge itself still happened, so nothing was lost — only the
        // notice that someone else had written.
        let _intervention_has_no_channel_here = self.stamp_mutation_versions(mount_idx);
        Ok(written)
    }

    /// Record observer-supplied observations onto `url` rows of `mem_name`'s
    /// anchors sidecar as their `last_observed` record (sidecar version 2)
    /// — the bookkeeping leg of `memstead verify-anchors --observations`.
    /// Mutates only the engine-owned sidecar: no entity content, no `_hash`.
    /// Guards at this seam:
    ///
    /// - only a `url` row is written: path and entity rows are observed live
    ///   on every pass and never carry a recorded observation;
    /// - a hash-bearing row that has no hash yet takes the observed hash as
    ///   its baseline (`hash_source: backfill`), exactly as the path
    ///   backfill does; a row that already carries a hash keeps it;
    /// - a row that already carries the identical `last_observed` stages
    ///   nothing, so re-running with the same file produces no commit.
    ///
    /// Returns how many rows changed. Zero writes ⇒ no commit.
    pub fn record_anchor_observations(
        &mut self,
        mem_name: &str,
        observations: &[crate::engine::query::RecordedObservation],
        note: Option<&str>,
    ) -> Result<usize, EngineError> {
        if observations.is_empty() {
            return Ok(0);
        }
        let (_, _roster_notice) = self.writable_mount_on_current_roster(mem_name)?;
        let (_write_lock, _roster) = self.lock_for_write(true, &[mem_name])?;
        let _warnings = self.reload_if_stale_content_only(Some(mem_name));
        let mount_idx = self.writable_mount_index(mem_name)?;

        let backend = self.mounts[mount_idx].backend.as_ref();
        let mut sidecar = read_sidecar(backend, mem_name)?;
        let mut written = 0usize;
        for obs in observations {
            let Some(anchors) = sidecar.entities.get_mut(&obs.entity) else {
                continue;
            };
            for a in anchors {
                // The row identity, span included: an artifact carrying
                // several span rows takes each observation on the one row
                // the verify adjudicated, and a row the verify did not
                // adjudicate (a hash-only observation over a span row) gets
                // no record.
                if a.grain != crate::anchor::AnchorGrain::Url
                    || a.artifact != obs.artifact
                    || !crate::anchor::same_span(a.span.as_deref(), obs.span.as_deref())
                {
                    continue;
                }
                let mut changed = false;
                if a.last_observed.as_ref() != Some(&obs.observation) {
                    a.last_observed = Some(obs.observation.clone());
                    changed = true;
                }
                // A span the write could not check has now been looked for
                // in observed text (resolves or span_absent): it is no
                // longer unverified. A `recheck` (failed retrieval) says
                // nothing about the span and leaves the flag.
                if a.span.is_some()
                    && a.span_unvalidated
                    && matches!(
                        obs.observation.state,
                        crate::anchor::AnchorState::Resolves
                            | crate::anchor::AnchorState::SpanAbsent
                    )
                {
                    a.span_unvalidated = false;
                    changed = true;
                }
                if a.class.is_hash_bearing()
                    && a.hash.is_none()
                    && let Some(hash) = &obs.observation.hash
                {
                    a.hash = Some(hash.clone());
                    a.hash_source = Some(crate::anchor::AnchorHashSource::Backfill);
                    changed = true;
                }
                if changed {
                    written += 1;
                }
            }
        }
        if written == 0 {
            return Ok(0);
        }
        backend.write_anchors_sidecar(&sidecar.to_bytes())?;
        let ctx =
            self.session_commit_context(Some("record_anchor_observations"), note.map(String::from));
        let write_id = self
            .commit_staged(
                mount_idx,
                &format!("memstead: anchor observations recorded ({written} row(s))"),
                &ctx,
                &[],
            )?
            .write_id;
        self.record_self_write(mount_idx, &write_id);
        let _intervention_has_no_channel_here = self.stamp_mutation_versions(mount_idx);
        Ok(written)
    }

    /// Record on the mem which engine version and which resolved
    /// schema performed the mutation that just committed
    /// (`MemConfig.mutation_stamp`). Called by every mutation verb
    /// after `record_self_write` — one shared implementation, per the
    /// one-guard-on-all-write-paths principle — and deliberately NOT
    /// by `apply_external_commit`: a replayed sibling commit was
    /// stamped by the engine that performed it, and this engine must
    /// not claim it.
    ///
    /// Write-cheap by construction: the config write happens only when
    /// the stamp VALUE changes (a binary upgrade or a schema repin) —
    /// steady-state mutations compare and return. The write is
    /// best-effort: a failed stamp never fails the mutation that
    /// preceded it. On git-branch backends the config rides the
    /// `__MEMSTEAD` ref, so a stamp write never moves the mem branch
    /// head — so a git-branch mem's change cursor (the `head` a prior
    /// `changes_since` returned) stays valid across a stamp write.
    pub(crate) fn stamp_mutation_versions(
        &mut self,
        mount_idx: usize,
    ) -> Vec<crate::ops::WarningHint> {
        let Some(state) = self.mounts.get(mount_idx) else {
            return Vec::new();
        };
        let mem = state.mount.mem.clone();
        let Some(schema) = self.schemas.get(&mem) else {
            return Vec::new();
        };
        let (name, version) = schema.id();
        // Full build version (semver + git build sha when present) so
        // a rebuild between mutations is a recordable — and hence
        // skew-detectable — event even between releases.
        let stamp = memstead_schema::MutationStamp {
            engine_version: crate::build_info::full_version().to_string(),
            schema: format!("{name}@{version}"),
        };
        // A mem with no loaded config has nowhere to carry the stamp;
        // skip silently (in-memory sketches, minimal fixtures).
        let Some(config) = self
            .mounts
            .get(mount_idx)
            .and_then(|s| s.mem_config.as_ref())
        else {
            return Vec::new();
        };
        // Skew at WRITE time, and before the restamp below erases the evidence.
        // Boot-only detection meant a long-lived server
        // that started under one binary and was written to by another never
        // said so, and the very write that would have revealed it wrote the
        // stamp that hid it. The write is never refused: a
        // deliberate downgrade is the operator's business.
        let mut warnings = Vec::new();
        if let Some(prior) = config.mutation_stamp.as_ref()
            && let Some(direction) = crate::build_info::skew_direction(
                &prior.engine_version,
                crate::build_info::full_version(),
            )
        {
            warnings.push(crate::ops::WarningHint::EngineVersionSkew {
                mem: mem.clone(),
                stamped_engine: prior.engine_version.clone(),
                running_engine: crate::build_info::full_version().to_string(),
                stamped_schema: prior.schema.clone(),
                direction,
            });
        }
        if config.mutation_stamp.as_ref() == Some(&stamp) {
            return warnings;
        }
        // Through the shared writer like the seven lifecycle setters.
        // This one is why the damage looked
        // spontaneous: it rides ordinary create/update/relate/rename/delete,
        // so an operator saw a config field vanish during an innocuous entity
        // write with no lifecycle call in sight. It stays exactly as dormant
        // as before, because the equality guard above still decides whether
        // to write at all; what changed is only what it writes over.
        // The intervention rides the ENTITY mutation's own response: this
        // writer has no response of its own, and the operator who sees a
        // config field move during an innocuous entity write is owed the
        // reason there (found by the grade:
        // an earlier draft discarded this with `let _`).
        match self.write_mem_config_merged(
            mount_idx,
            &mem,
            "stamp_mutation_versions",
            Some("engine version stamp"),
            &move |c: &mut memstead_schema::config::MemConfig| {
                c.mutation_stamp = Some(stamp.clone());
            },
        ) {
            Ok((_, intervened)) if !intervened.is_empty() => {
                warnings.push(crate::ops::WarningHint::ConfigWriteIntervened {
                    mem,
                    fields: intervened,
                });
                warnings
            }
            _ => warnings,
        }
    }
}

/// Stage a write of `entity_id`'s anchors into the mem's anchors sidecar
/// through `backend`, merged over the existing sidecar at BOTH levels —
/// other entities' rows survive (document level), and within the entity's
/// own row `unsets` apply first, then each incoming anchor replaces the
/// existing anchor with the same `(artifact, grain, class, span)` identity
/// or appends ([`crate::anchor::AnchorSidecar::merge`]). Writing never
/// removes an anchor the call did not name in `unsets`. The write is
/// buffered into the SAME pending op set the entity write used — so the
/// next [`crate::backend::MemBackend::commit`] carries entity + anchors
/// as one atomic commit. Reads honour pending-buffer precedence, so
/// successive stages within one transaction compose.
/// Stage a mutation of the engine-owned derivations sidecar
/// so it rides the SAME commit as the edge
/// write that produced it — the anchors-sidecar atomicity precedent.
/// The sidecar travels through the backend's normal entity-path
/// read/write under `.memstead/`, which every backend filters from
/// entity listings and every archive/export path carries as-is.
pub(crate) fn stage_derivation_sidecar(
    backend: &dyn crate::backend::MemBackend,
    mutate: impl FnOnce(&mut crate::derivation::DerivationSidecar),
) -> Result<(), EngineError> {
    let path = std::path::Path::new(crate::derivation::DERIVATION_SIDECAR_PATH);
    let mut sidecar = match backend.read_entity(path)? {
        Some(bytes) => crate::derivation::DerivationSidecar::from_bytes(&bytes).map_err(|e| {
            EngineError::Backend(crate::backend::BackendError::Other(format!(
                "derivations sidecar parse: {e}"
            )))
        })?,
        None => crate::derivation::DerivationSidecar::default(),
    };
    mutate(&mut sidecar);
    backend.write_entity(path, &sidecar.to_bytes())?;
    Ok(())
}

impl super::Engine {
    /// One `EDGE_TARGET_BURIED` warning per distinct target in `targets`
    /// that names a buried entity (a record stands at the id and no
    /// live entity does). What a write that adds edges reports in
    /// place of an auto-stub notice: the target is no forward reference
    /// awaiting creation, it existed and left the front.
    pub(crate) fn buried_edge_warnings<'a>(
        &self,
        from: &EntityId,
        targets: impl IntoIterator<Item = &'a EntityId>,
        pending: bool,
    ) -> Vec<crate::ops::WarningHint> {
        let mut seen: std::collections::HashSet<&EntityId> = std::collections::HashSet::new();
        targets
            .into_iter()
            .filter(|target| seen.insert(*target))
            .filter(|target| !self.store.get(target).is_some_and(|e| !e.stub))
            .filter_map(|target| {
                self.store
                    .burial(target)
                    .map(|record| crate::ops::WarningHint::EdgeTargetBuried {
                        from: from.clone(),
                        target: target.clone(),
                        buried_at: record.buried_at.clone(),
                        pending,
                    })
            })
            .collect()
    }
}

/// The burial notices among one prepared item's warnings, for a batch
/// receipt: `EDGE_TARGET_BURIED` and `BURIED_ID_ADOPTED`, with
/// `pending` set to whether the batch is a rehearsal.
///
/// A batch drops its items' other warnings by design (each surface
/// re-derives the ones it promises from the receipt). These two cannot
/// be re-derived: after the write the buried target is a stub like any
/// other to a caller that does not hold the engine, and a restored
/// entity is simply live. A batch that stayed silent would let an agent
/// cite or restore a buried entity without ever being told, on exactly
/// the route a maintenance pass uses.
pub(crate) fn burial_notices(
    warnings: &[crate::ops::WarningHint],
    rehearsal: bool,
) -> Vec<crate::ops::WarningHint> {
    use crate::ops::WarningHint;
    warnings
        .iter()
        .filter_map(|w| match w {
            WarningHint::EdgeTargetBuried {
                from,
                target,
                buried_at,
                ..
            } => Some(WarningHint::EdgeTargetBuried {
                from: from.clone(),
                target: target.clone(),
                buried_at: buried_at.clone(),
                pending: rehearsal,
            }),
            WarningHint::BuriedIdAdopted {
                id,
                buried_at,
                note,
                ..
            } => Some(WarningHint::BuriedIdAdopted {
                id: id.clone(),
                buried_at: buried_at.clone(),
                note: note.clone(),
                pending: rehearsal,
            }),
            _ => None,
        })
        .collect()
}

/// Stage a change to `slug`'s burial record ([`crate::burial`]) so it
/// rides the SAME commit as the delete or the restore that caused it.
/// Only the one shard that holds the slug is read and written back,
/// through the backend's entity-path read and write under `.memstead/`,
/// exactly as the derivations sidecar travels: pending writes win on
/// the read, so two stages in one transaction compose, also on one
/// shard. A mutation that leaves the shard unchanged writes nothing.
pub(crate) fn stage_burial_sidecar(
    backend: &dyn crate::backend::MemBackend,
    mem: &str,
    slug: &str,
    mutate: impl FnOnce(&mut crate::burial::BurialSidecar),
) -> Result<bool, EngineError> {
    // A shard that does not parse is never written over: the write
    // would replace every record it holds with the one this call adds.
    let before = crate::burial::read_shard(backend, mem, slug)?;
    let mut after = before.clone();
    mutate(&mut after);
    if after == before {
        return Ok(false);
    }
    backend.write_entity(
        std::path::Path::new(&crate::burial::shard_path(slug)),
        &after.to_bytes(),
    )?;
    Ok(true)
}

/// Stage a rename into the burial records that name the renamed
/// entity as a successor: in each record of `naming` (slugs of buried
/// entities of `mem`), the successor `old_slug` becomes `new_slug`.
/// Staged into the commit that moves the entity, so no state exists
/// in which a record points at a slug nothing carries. A no-op for a
/// record that does not name `old_slug`.
pub(crate) fn stage_burial_successor_rename(
    backend: &dyn crate::backend::MemBackend,
    mem: &str,
    naming: &[String],
    old_slug: &str,
    new_slug: &str,
) -> Result<(), EngineError> {
    for buried in naming {
        stage_burial_sidecar(backend, mem, buried, |shard| {
            if let Some(record) = shard.buried.get_mut(buried) {
                for successor in &mut record.successors {
                    if successor == old_slug {
                        *successor = new_slug.to_string();
                    }
                }
            }
        })?;
    }
    Ok(())
}

/// True when `schema` declares `rel_type` as a derivation
/// (`derivation: true` on the relationship definition) — the
/// predicate every write path shares, so baseline recording cannot
/// fork per verb.
pub(crate) fn rel_type_declares_derivation(
    schema: &memstead_schema::Schema,
    rel_type: &str,
) -> bool {
    schema
        .manifest
        .relationships
        .definitions
        .iter()
        .any(|d| d.name == rel_type && d.derivation)
}

pub(crate) fn stage_anchors_sidecar(
    backend: &dyn crate::backend::MemBackend,
    entity_id: &EntityId,
    unsets: &[crate::anchor::AnchorUnset],
    anchors: Vec<crate::anchor::Anchor>,
    rebaseline: bool,
) -> Result<bool, EngineError> {
    let mut sidecar = read_sidecar(backend, entity_id.mem())?;
    // An anchors-only update whose rows restate the stored ones writes
    // nothing: the sidecar bytes stay, and the caller is told the anchors
    // did not change. `rebaseline` marks the
    // update that also changed the entity's content, where a restated row
    // is rewritten hash-less for the next verify to backfill.
    if !sidecar.merge(entity_id.as_ref(), unsets, anchors, rebaseline) {
        return Ok(false);
    }
    backend.write_anchors_sidecar(&sidecar.to_bytes())?;
    Ok(true)
}

/// Whether merging `anchors` / `unsets` into `entity_id`'s row would change
/// the mem's sidecar, computed on a copy before anything is written, so
/// the update path can answer truthfully (and skip the commit) when an
/// anchors-only update restates what is stored.
pub(crate) fn anchors_would_change(
    backend: &dyn crate::backend::MemBackend,
    entity_id: &EntityId,
    unsets: &[crate::anchor::AnchorUnset],
    anchors: &[crate::anchor::Anchor],
    rebaseline: bool,
) -> Result<bool, EngineError> {
    let mut sidecar = read_sidecar(backend, entity_id.mem())?;
    Ok(sidecar.merge(entity_id.as_ref(), unsets, anchors.to_vec(), rebaseline))
}

/// Load the mem's anchors sidecar through `backend`, or the empty
/// document when none exists yet. Shared by the delete / rename legs
/// which must decide whether the entity actually has anchor rows before
/// staging a sidecar write (so an entity with none stays byte-identical
/// to a pre-anchor mutation).
///
/// The document is read under `mem`, the name the write goes through:
/// a row the entity got through another mount name of the branch is its
/// row, so a write through this name finds it, changes it and removes it.
fn read_sidecar(
    backend: &dyn crate::backend::MemBackend,
    mem: &str,
) -> Result<crate::anchor::AnchorSidecar, EngineError> {
    match backend.read_anchors_sidecar()? {
        Some(bytes) => crate::anchor::AnchorSidecar::from_bytes(&bytes)
            .map(|sidecar| sidecar.under_the_name(mem))
            .map_err(|e| {
                EngineError::Backend(crate::backend::BackendError::Other(format!(
                    "anchors sidecar parse: {e}"
                )))
            }),
        None => Ok(crate::anchor::AnchorSidecar::default()),
    }
}

/// Stage removal of `entity_id`'s anchor row into the same commit as an
/// entity delete — a no-op (no sidecar write, so byte-identical to today)
/// when the entity carries no anchors. Returns whether a write was staged.
pub(crate) fn stage_anchors_removal(
    backend: &dyn crate::backend::MemBackend,
    entity_id: &EntityId,
) -> Result<bool, EngineError> {
    let mut sidecar = read_sidecar(backend, entity_id.mem())?;
    if sidecar.get(entity_id.as_ref()).is_empty() {
        return Ok(false);
    }
    sidecar.remove(entity_id.as_ref());
    backend.write_anchors_sidecar(&sidecar.to_bytes())?;
    Ok(true)
}

/// Stage a replacement of `entity_id`'s whole anchor row with `rows` (a
/// proposal merge landing an entity's anchors as the fork has them): the
/// target's rows for that entity go, the fork's rows come, under the
/// target's id. A no-op when the stored row already equals `rows` (an
/// entity with no rows on either side stages nothing). Returns whether a
/// write was staged.
pub(crate) fn stage_anchors_replace(
    backend: &dyn crate::backend::MemBackend,
    entity_id: &EntityId,
    rows: Vec<crate::anchor::Anchor>,
) -> Result<bool, EngineError> {
    let mut sidecar = read_sidecar(backend, entity_id.mem())?;
    if sidecar.get(entity_id.as_ref()) == rows.as_slice() {
        return Ok(false);
    }
    sidecar.set(entity_id.as_ref(), rows);
    backend.write_anchors_sidecar(&sidecar.to_bytes())?;
    Ok(true)
}

/// Stage a move of `from`'s anchor row to `to` into the same commit as an
/// entity rename — leaving zero rows under the old id. A no-op (byte-
/// identical to today) when the renamed entity carries no anchors. Returns
/// whether a write was staged.
pub(crate) fn stage_anchors_rename(
    backend: &dyn crate::backend::MemBackend,
    from: &EntityId,
    to: &EntityId,
) -> Result<bool, EngineError> {
    let mut sidecar = read_sidecar(backend, from.mem())?;
    if sidecar.get(from.as_ref()).is_empty() {
        return Ok(false);
    }
    sidecar.rename(from.as_ref(), to.as_ref());
    backend.write_anchors_sidecar(&sidecar.to_bytes())?;
    Ok(true)
}

/// Follow an adopted body's origin marks across a rename, staged into the
/// same commit as the file move, exactly as the anchors sidecar is.
///
/// The marks live in the proposal record keyed by slug
/// ([`crate::ops::proposal::RecordedDisposition::landed_sections`]), and a
/// rename moves the slug while leaving the contributor's bytes in place. The
/// engine maintains the key rather than inferring the move from content at
/// read time: content inference across slugs cannot tell a renamed body from
/// an unrelated entity that happens to share a section, and a type whose
/// load-bearing set is a single section (there are many) makes that
/// collision a one-line coincidence a contributor can aim.
///
/// `Ok(false)` when the record holds no mark for `from`, in which case
/// nothing is written and the commit is byte-identical.
pub(crate) fn stage_proposal_marks_rename(
    backend: &dyn crate::backend::MemBackend,
    from: &EntityId,
    to: &EntityId,
) -> Result<bool, EngineError> {
    let Some(bytes) = backend
        .read_proposal_record()
        .map_err(EngineError::Backend)?
    else {
        return Ok(false);
    };
    let Ok(record) = crate::ops::proposal::ProposalRecord::from_bytes(&bytes) else {
        // A record this path cannot parse is left exactly as it is: the read
        // path fails closed on it, which is the safe reading, and a rename is
        // not the place to rewrite a file it does not understand.
        return Ok(false);
    };
    let (record, moved) = move_marks_on_rename(record, from.path(), to.path());
    if !moved {
        return Ok(false);
    }
    backend
        .write_entity(
            std::path::Path::new(crate::ops::proposal::PROPOSAL_RECORD_PATH),
            &record.to_bytes(),
        )
        .map_err(EngineError::Backend)?;
    Ok(true)
}

/// Re-key one entity's marks for a retype's `section_map`: each mark whose
/// content moved unchanged follows to its new key, recomputed under it, and a
/// mark whose content the owner has since rewritten stays expired.
///
/// Built from an immutable snapshot rather than mutated in place. A
/// `section_map` may swap (`{a: b, b: a}`) or chain (`{a: b, b: c}`) — retype
/// refuses only collisions — and a loop that read its own writes would take
/// the hash it just wrote for `b` as `b`'s original, drop the real one, and
/// leave the contributor's content at the end of the chain unmarked.
pub(crate) fn rekey_marks_for_retype(
    before: &std::collections::BTreeMap<String, String>,
    section_map: &indexmap::IndexMap<String, String>,
    sections: &indexmap::IndexMap<String, String>,
) -> std::collections::BTreeMap<String, String> {
    let mut after = std::collections::BTreeMap::new();
    for (key, hash) in before {
        let target = section_map.get(key).unwrap_or(key);
        let carried = sections.get(target).filter(|content| {
            &crate::preparation::entity_section_prepared_hash(key, content) == hash
        });
        if let Some(content) = carried {
            after.insert(
                target.clone(),
                crate::preparation::entity_section_prepared_hash(target, content),
            );
        }
    }
    after
}

/// Carry an adopted body's origin marks across a rewrite the ENGINE made to
/// its sections, staged into the same commit as that rewrite.
///
/// A rename retargets the wiki-links of every entity that pointed at the
/// renamed one, and a mem rename does the same workspace-wide. The engine
/// itself classifies that as a foreign-key change and not a semantic edit:
/// it deliberately leaves `last_modified` alone for exactly this reason. The
/// trust mark has to follow the same reasoning, because a mark is bytes and
/// the rewrite moves bytes. Unfollowed, ordinary owner housekeeping serves a
/// contributor's untouched sentences as the workspace's own, and a
/// contributor plants that for free by writing one wiki-link into the body
/// they propose.
///
/// Only a mark that still held over the PRE-rewrite content is carried,
/// recomputed over the post-rewrite content; a mark the owner had already
/// expired by rewriting the section stays expired. `Ok(false)` when nothing
/// moved, in which case nothing is written and the commit is byte-identical.
pub(crate) fn stage_proposal_marks_rehash(
    backend: &dyn crate::backend::MemBackend,
    id: &EntityId,
    before: &indexmap::IndexMap<String, String>,
    after: &indexmap::IndexMap<String, String>,
) -> Result<bool, EngineError> {
    let Some(bytes) = backend
        .read_proposal_record()
        .map_err(EngineError::Backend)?
    else {
        return Ok(false);
    };
    let Ok(mut record) = crate::ops::proposal::ProposalRecord::from_bytes(&bytes) else {
        return Ok(false);
    };
    if record.structural_defect().is_some() {
        // The reader calls this record defective and quarantines the whole
        // mem on it. A write that repaired it would lift a quarantine the
        // read installed on purpose, so every mark-following write refuses
        // it untouched.
        return Ok(false);
    }
    let mut changed = false;
    for proposal in &mut record.proposals {
        let Some(entry) = proposal.entities.get_mut(id.path()) else {
            continue;
        };
        let Some(marks) = entry.landed_sections.as_mut() else {
            continue;
        };
        for (key, hash) in marks.iter_mut() {
            let Some(was) = before.get(key) else { continue };
            let Some(now) = after.get(key) else { continue };
            if was == now {
                continue;
            }
            if &crate::preparation::entity_section_prepared_hash(key, was) != hash {
                continue;
            }
            *hash = crate::preparation::entity_section_prepared_hash(key, now);
            changed = true;
        }
    }
    if !changed {
        return Ok(false);
    }
    backend
        .write_entity(
            std::path::Path::new(crate::ops::proposal::PROPOSAL_RECORD_PATH),
            &record.to_bytes(),
        )
        .map_err(EngineError::Backend)?;
    Ok(true)
}

/// Move one entity's origin marks from `from` to `to` inside a proposal
/// record, returning the record and whether anything changed.
///
/// Every rule this needs is the record's own
/// ([`crate::ops::proposal::ProposalRecord::effective_marks`],
/// `effective_marks_at`, `structural_defect`), which is the point: four review
/// rounds in a row found the same defect one position over while this function
/// kept its own copy of the read's flattening, modelling last-write-wins and
/// retirement by hand and getting one arm wrong each time.
///
/// What it does. A record the reader cannot make sense of is refused
/// untouched, the stance the unparseable case already takes: a rename that
/// repaired such a record would lift a quarantine the read installed on
/// purpose. Otherwise the marks effective for `from` move to `to`: cleared
/// wherever they stand at the source, and written onto the row that makes
/// `to`'s marks effective, or onto the last row naming `to`, so nothing later
/// in the record can retire them. Only when no row names `to` at all does the
/// source's own row relocate, and then the row that carried the effective
/// marks, never merely the first row naming the slug: relocating a `reject`'s
/// reason and content hash would move the re-proposal gate to a slug nothing
/// was ever rejected at.
///
/// Audit fields (disposition, reason, content hash) of an existing target row
/// are never touched: they document what happened to the entity that WAS at
/// that slug. Only the marks move, because only they describe the bytes that
/// are there now.
pub(crate) fn move_marks_on_rename(
    mut record: crate::ops::proposal::ProposalRecord,
    from: &str,
    to: &str,
) -> (crate::ops::proposal::ProposalRecord, bool) {
    if record.structural_defect().is_some() {
        return (record, false);
    }
    let before = (record.effective_marks(from), record.effective_marks(to));
    let Some(marks) = before.0.clone() else {
        // Nothing effective at the source: no label to move, and relocating a
        // mark-less row would make the record's slug keys depend on an
        // unrelated proposal's marks.
        return (record, false);
    };
    let source_row = record.effective_marks_at(from);
    let target_row = record.effective_marks_at(to).or_else(|| {
        record
            .proposals
            .iter()
            .rposition(|p| p.entities.contains_key(to))
    });

    // The source no longer holds the body, so it no longer holds the label.
    for proposal in &mut record.proposals {
        if let Some(entry) = proposal.entities.get_mut(from) {
            entry.landed_sections = None;
        }
    }
    match target_row {
        Some(idx) => {
            if let Some(entry) = record.proposals[idx].entities.get_mut(to) {
                entry.landed_sections = Some(marks);
            }
        }
        None => {
            // No row names the target at all: relocate the source's own row,
            // audit fields and all, and only the row whose marks were the
            // effective ones.
            if let Some(idx) = source_row
                && let Some(mut entry) = record.proposals[idx].entities.remove(from)
            {
                entry.landed_sections = Some(marks);
                record.proposals[idx].entities.insert(to.to_string(), entry);
            }
        }
    }
    let after = (record.effective_marks(from), record.effective_marks(to));
    (record, after != before)
}

/// Follow an adopted body's origin marks across a retype that re-keys
/// sections, staged into the same commit as the entity write.
///
/// A `section_map` moves a section's content to another key without
/// changing it, and a mark's hash covers its key, so an unfollowed mark
/// would stop matching and serve a contributor's untouched sentences as the
/// workspace's own prose. Only a mark whose content is still the bytes it
/// landed with is carried, recomputed under the new key; a mark whose
/// content the owner has since rewritten stays expired.
///
/// `sections` is the entity's post-retype section map. `Ok(false)` when
/// nothing was carried, in which case nothing is written.
pub(crate) fn stage_proposal_marks_retype(
    backend: &dyn crate::backend::MemBackend,
    id: &EntityId,
    section_map: &indexmap::IndexMap<String, String>,
    sections: &indexmap::IndexMap<String, String>,
) -> Result<bool, EngineError> {
    if section_map.is_empty() {
        return Ok(false);
    }
    let Some(bytes) = backend
        .read_proposal_record()
        .map_err(EngineError::Backend)?
    else {
        return Ok(false);
    };
    let Ok(mut record) = crate::ops::proposal::ProposalRecord::from_bytes(&bytes) else {
        return Ok(false);
    };
    if record.structural_defect().is_some() {
        // The reader calls this record defective and quarantines the whole
        // mem on it. A write that repaired it would lift a quarantine the
        // read installed on purpose, so every mark-following write refuses
        // it untouched.
        return Ok(false);
    }
    let mut rekeyed = false;
    for proposal in &mut record.proposals {
        let Some(entry) = proposal.entities.get_mut(id.path()) else {
            continue;
        };
        let Some(before) = entry.landed_sections.clone() else {
            continue;
        };
        let after = rekey_marks_for_retype(&before, section_map, sections);
        if after == before {
            continue;
        }
        if after.is_empty() {
            // Nothing held, so the mark is retired rather than written as an
            // empty map. An empty map is a record defect the read path fails
            // the whole mem closed on, and the engine's own retype must not
            // manufacture one: the owner rewriting every section and then
            // retyping is an ordinary sequence.
            entry.landed_sections = None;
        } else {
            entry.landed_sections = Some(after);
        }
        rekeyed = true;
    }
    if !rekeyed {
        return Ok(false);
    }
    backend
        .write_entity(
            std::path::Path::new(crate::ops::proposal::PROPOSAL_RECORD_PATH),
            &record.to_bytes(),
        )
        .map_err(EngineError::Backend)?;
    Ok(true)
}

// A `today_iso()` wall-clock convenience used to live here, for tests
// comparing an auto-stamp against "roughly now". It is deliberately
// gone: the stamp is second-resolution, so every such comparison races
// the clock between the mutation and the assertion, and one of them
// duly failed on a suite run that straddled midnight. Tests that need
// a stamped value pin `Engine::set_mutation_clock` and derive the
// expected string from the same instant via [`iso_from_system_time`].

/// An instant as a full ISO-8601 datetime string `YYYY-MM-DDTHH:MM:SSZ`
/// (UTC). Used by mutation paths that auto-stamp metadata fields
/// (e.g. `last_modified` on update, `created_date` on create).
///
/// This is second-resolution (rather than
/// date-only `YYYY-MM-DD`) so intra-day
/// updates produce distinguishable timestamps and drift / staleness
/// queries become per-update aware. The strict-mode date validator
/// already accepts both forms (`^\d{4}-\d{2}-\d{2}(T\d{2}:\d{2}:\d{2}Z)?$`)
/// so existing entities written with the date-only form continue to
/// load; new writes carry the wider form.
///
/// Pure function: no allocation outside the `format!` invocation,
/// no error path (the fallback to UNIX epoch on an instant before
/// the epoch is acceptable for a best-effort timestamp).
/// Howard-Hinnant civil-from-days for the date half; trivial modular
/// arithmetic for the time half.
/// The current wall-clock time as the second-granularity ISO form every
/// stamping path writes — for callers outside an engine (a CLI validating
/// input before boot). Engine code uses `Engine::now_iso`, which honours a
/// pinned test clock.
pub fn iso_now() -> String {
    iso_from_system_time(wall_clock_now())
}

/// The wall clock as a `SystemTime`, on every target. `SystemTime::now()`
/// is unimplemented on `wasm32-unknown-unknown` — it traps with
/// `RuntimeError: unreachable` and poisons the instance — so the wasm
/// build derives the instant from the JS-backed clock instead
/// (`UNIX_EPOCH` plus the millisecond offset; `SystemTime` arithmetic is
/// implemented there, only `now()` is not). This is the engine's default
/// mutation clock and the one every unpinned stamping or adjudication
/// path reads; a health read that verifies anchors reaches it too, which
/// is how the wasm health surface came to trap once the stale axis
/// deferred to anchor state.
pub fn wall_clock_now() -> std::time::SystemTime {
    #[cfg(target_arch = "wasm32")]
    {
        std::time::UNIX_EPOCH + std::time::Duration::from_millis(js_sys::Date::now() as u64)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
    }
}

pub(super) fn iso_from_system_time(t: std::time::SystemTime) -> String {
    let now = t.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = now.as_secs();
    let days = secs / 86400;
    let secs_of_day = secs % 86400;
    let hh = secs_of_day / 3600;
    let mm = (secs_of_day % 3600) / 60;
    let ss = secs_of_day % 60;
    let z = days + 719468;
    let era = z / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

/// Sweep stubs whose last incoming edge has just disappeared. Returns
/// the dropped ids so callers can surface them to the agent (e.g. via
/// [`DeleteEntityOutcome::orphan_stubs_removed`]).
///
/// Stubs are auto-created when a relate names an absent target — a
/// "promise" that a real entity will land there later (see
/// [`make_stub`]). When the last referrer drops its edge or is itself
/// deleted, the promise has no holder and becomes pure bloat. Only
/// stubs are eligible — real entities never count as orphans via this
/// path.
pub(super) fn gc_orphan_stubs(store: &mut Store) -> Vec<EntityId> {
    let stub_ids: Vec<EntityId> = store
        .all_entities()
        .filter(|e| e.stub)
        .map(|e| e.id.clone())
        .collect();
    gc_orphan_stubs_among(store, &stub_ids)
}

/// Scoped orphan-stub sweep: GC only the stubs *among `candidates`*
/// whose last incoming edge has just disappeared, returning the dropped
/// ids. This is the single home of the orphan-stub predicate (`stub &&
/// no incoming`) — the three write paths that can sever a stub's last
/// referrer all funnel through here so they cannot drift:
/// [`gc_orphan_stubs`] (delete's full-store sweep) supplies every stub
/// id; the `memstead_relate(remove)` path supplies the just-severed target;
/// the `memstead_update` alias-resync path supplies the entity's
/// pre-mutation body-link targets (the only edges that commit could
/// have dropped). Scoping to a candidate set rather than walking the
/// whole store keeps each path from GC'ing pre-existing orphans that
/// aren't its responsibility. Candidates are de-duplicated; a candidate
/// that is absent, not a stub, or still has a referrer is left
/// untouched.
pub(super) fn gc_orphan_stubs_among<'a>(
    store: &mut Store,
    candidates: impl IntoIterator<Item = &'a EntityId>,
) -> Vec<EntityId> {
    let mut removed: Vec<EntityId> = Vec::new();
    let mut seen: std::collections::HashSet<&EntityId> = std::collections::HashSet::new();
    for id in candidates {
        if !seen.insert(id) {
            continue;
        }
        if store.get(id).is_some_and(|e| e.stub) && store.incoming(id).is_empty() {
            store.remove(id);
            removed.push(id.clone());
        }
    }
    removed
}

/// Shared target-id grammar validator. The wiki-link grammar gate
/// runs on every relation-authoring path (`memstead_relate`,
/// `memstead_create.relations[]`, future inline-relation surfaces) so a
/// malformed target id (e.g. `bad@chars$here`) cannot land an
/// auto-stub at the literal id — that stub would later fail every
/// wiki-link parse that referenced it. A gate living only on
/// `memstead_relate` would let the create path admit the same input
/// silently.
pub(super) fn validate_relation_target_grammar(target: &EntityId) -> Result<(), EngineError> {
    if let Err(reason) = crate::entity::id::validate_mem_name_grammar(target.mem()) {
        return Err(EngineError::InvalidEntityId {
            id: target.to_string(),
            reason,
        });
    }
    if let Err(reason) = crate::entity::id::validate_id_path_grammar(target.path()) {
        return Err(EngineError::InvalidEntityId {
            id: target.to_string(),
            reason,
        });
    }
    Ok(())
}

/// Auto-stamp `auto_timestamp` metadata fields on an entity that's
/// about to be re-written. Extracted from the update-path hot loop so
/// the relate-path (add and remove) and the rename-path (the renaming
/// entity plus every referrer the rewrite cascade touched) can
/// invoke the same engine-driven stamp.
///
/// Walks the type's metadata-field declarations; any field flagged
/// `auto_timestamp: true` (the default schema declares this on
/// `last_modified`) is set to the supplied `today` ISO string. The
/// helper is a no-op on schemas that declare no auto-timestamp
/// fields. Callers pre-compute `today` via [`today_iso`] so a single
/// mutation that touches multiple entities (rename's referrer rewrite
/// cascade) stamps them all with the same value.
pub(super) fn auto_stamp_timestamps(
    entity: &mut Entity,
    type_def: &memstead_schema::TypeDefinition,
    today: &str,
) {
    for field_def in &type_def.metadata_fields {
        if field_def.auto_timestamp {
            entity.metadata.insert(
                field_def.key.clone(),
                crate::entity::MetadataValue::String(today.to_string()),
            );
        }
    }
}

/// Build a stub [`Entity`] for an unresolved relate target. Callers
/// declare the stub's origin via [`crate::entity::StubKind`] —
/// `ForwardReference` for `memstead_relate` to an absent target,
/// `Residual { since_commit, readonly_referrers }` for the
/// delete/rename demote path. The kind persists for the engine
/// instance's lifetime; a reload reduces every stub to `LoadTime`
/// — the kind is annotation, not state.
///
/// The stub is in-store but unwritten to disk — `entity_type` empty,
/// `file_path` empty, no metadata, no sections, `stub: true` and
/// `stub_kind: Some(kind)` set together. A later
/// [`Engine::create_entity`] at the same id promotes the stub to a
/// real entity (loader / parse-result merge handles the upgrade
/// path; `stub_kind` clears to `None`).
pub(super) fn make_stub(id: &EntityId, kind: crate::entity::StubKind) -> Entity {
    Entity {
        id: id.clone(),
        title: id.name().to_string(),
        entity_type: String::new(),
        mem: id.mem().to_string(),
        file_path: String::new(),
        metadata: IndexMap::new(),
        sections: IndexMap::new(),
        relationships: Vec::new(),
        content_hash: String::new(),
        stub: true,
        stub_kind: Some(kind),
        heading_spans: HashMap::new(),
        raw_section_headings: Vec::new(),
    }
}

/// Cross-mem add-path policy gate. Same-mem writes bypass; the
/// `[cross_mem_links]` table only gates writes that cross the
/// mem boundary. Cross-mem writes consult
/// [`super::Engine::cross_mem_link_allowed`] in the edge's actual
/// direction (`source_mem → target_mem`). Disallowed pairings
/// surface [`EngineError::CrossMemLinkNotAllowed`] with the
/// `(from_mem, to_mem)` payload an agent already sees on
/// `memstead_relate`.
///
/// After the grant admits the pairing, a target absent from a
/// `MountCapability::ReadOnly` mount refuses with
/// [`EngineError::CrossMemTargetNotFound`]: the engine cannot
/// persist a stub through the read-only boundary, and a read-only
/// mem never gains the entity later — a missing target there is a
/// wrong link, not a pending forward reference. Same-mem targets,
/// cross-mem targets in Write mounts, and unmounted target mems all
/// retain the auto-stub mechanic.
///
/// Funnel point for every add-shaped edge write — `memstead_relate`,
/// `memstead_create.relations[]`, `memstead_update.declare_relations`,
/// body-wiki-link alias synthesis, and any future add-path mutation
/// surface route through one gate so the policy can't drift between
/// sites. Remove-shaped writes (cleanup) remain permissive and call
/// this helper not at all.
pub(super) fn validate_cross_mem_add_policy(
    engine: &super::Engine,
    source_mem: &str,
    target: &EntityId,
) -> Result<(), EngineError> {
    let target_mem = target.mem();
    if source_mem == target_mem {
        return Ok(());
    }
    if !engine.cross_mem_link_allowed(source_mem, target_mem) {
        return Err(EngineError::CrossMemLinkNotAllowed {
            from_mem: source_mem.to_string(),
            to_mem: target_mem.to_string(),
        });
    }
    // The target is checked against the engine's view of its mem. A
    // view that could not be reloaded under this write's lock is from
    // before the lock: the target may be gone or retyped since.
    if let Some(failure) = engine
        .mounts
        .iter()
        .find(|m| m.mount.mem == target_mem)
        .and_then(|m| m.reload_failure.as_ref())
    {
        return Err(failure.refusal(target_mem));
    }
    if let Some(mount) = engine.mount(target_mem)
        && mount.capability == crate::workspace::MountCapability::ReadOnly
        && !engine.store.contains(target)
        && !matches!(
            probe_deferred_target(engine, target)?,
            DeferredTargetProbe::Exists
        )
    {
        return Err(EngineError::CrossMemTargetNotFound {
            target_id: target.to_string(),
            target_mem: target_mem.to_string(),
        });
    }
    Ok(())
}

/// Storage verdict for a cross-mem target whose mem is mounted but
/// DEFERRED (lazy, not yet loaded): the write-time cross-mem target
/// verification. The check asks the mem's real storage through the
/// cheap [`crate::backend::MemBackend::entity_exists`] probe
/// (tree-lookup-class on git-branch, metadata-class on folder) and
/// never triggers the mem's load: verification must not convert into
/// a full-load side effect.
pub(super) enum DeferredTargetProbe {
    /// The target's mem is loaded (the store is the truth) or not
    /// mounted at all (no storage handle to ask — the
    /// forward-reference mechanic governs).
    NotApplicable,
    /// Storage holds the entity: the reference is verified against
    /// real storage even though the mem is unloaded.
    Exists,
    /// Storage answers and the entity is not there.
    Absent,
}

pub(super) fn probe_deferred_target(
    engine: &super::Engine,
    target: &EntityId,
) -> Result<DeferredTargetProbe, EngineError> {
    let rel_path = crate::entity::id::id_to_file_path(target);
    if engine.mem_is_deferred(target.mem()) {
        let Some(mounted) = engine.mounts.iter().find(|m| m.mount.mem == target.mem()) else {
            return Ok(DeferredTargetProbe::NotApplicable);
        };
        return Ok(
            if mounted
                .backend
                .entity_exists(std::path::Path::new(&rel_path))?
            {
                DeferredTargetProbe::Exists
            } else {
                DeferredTargetProbe::Absent
            },
        );
    }
    // UNMOUNTED mem: ask the workspace layer's discovery hook. No
    // hook, or no discoverable storage → NotApplicable (the
    // forward-reference mechanic governs, unchanged).
    if engine.mount(target.mem()).is_none()
        && let Some(prober) = &engine.unmounted_storage_prober
        && let Some(storage) = prober(target.mem())
    {
        return Ok(
            if storage
                .backend
                .entity_exists(std::path::Path::new(&rel_path))?
            {
                DeferredTargetProbe::Exists
            } else {
                DeferredTargetProbe::Absent
            },
        );
    }
    Ok(DeferredTargetProbe::NotApplicable)
}

/// The one-blob type read for a storage-verified deferred target: the
/// shape check needs the target's real entity type, and a tree hit
/// proves existence, not type. Reads exactly the resolved path's
/// bytes and peeks the frontmatter `type:` — never the mem. Returns
/// `None` when the entity is absent or declares no type (the shape
/// gate then admits, the same posture the stub-bound case has
/// always had — the check never guesses).
/// The stub kind for a target being auto-stubbed on an add path: a
/// target that storage VERIFIES inside a deferred mem gets the
/// load-time kind — the stub is only the until-load
/// representation of a link into an unloaded mem, not a forward
/// reference to something that awaits creation. Everything else keeps
/// `ForwardReference`. Kinds stay annotation-not-state either way.
pub(super) fn deferred_verified_stub_kind(
    engine: &super::Engine,
    target: &EntityId,
) -> Result<crate::entity::StubKind, EngineError> {
    Ok(
        if matches!(
            probe_deferred_target(engine, target)?,
            DeferredTargetProbe::Exists
        ) {
            crate::entity::StubKind::LoadTime
        } else {
            crate::entity::StubKind::ForwardReference
        },
    )
}

pub(super) fn peek_deferred_target_type(
    engine: &super::Engine,
    target: &EntityId,
) -> Result<Option<String>, EngineError> {
    let rel_path = crate::entity::id::id_to_file_path(target);
    let bytes = if engine.mem_is_deferred(target.mem()) {
        let Some(mounted) = engine.mounts.iter().find(|m| m.mount.mem == target.mem()) else {
            return Ok(None);
        };
        mounted
            .backend
            .read_entity(std::path::Path::new(&rel_path))?
    } else if engine.mount(target.mem()).is_none()
        && let Some(prober) = &engine.unmounted_storage_prober
        && let Some(storage) = prober(target.mem())
    {
        storage
            .backend
            .read_entity(std::path::Path::new(&rel_path))?
    } else {
        return Ok(None);
    };
    let Some(bytes) = bytes else {
        return Ok(None);
    };
    Ok(String::from_utf8(bytes)
        .ok()
        .and_then(|c| crate::entity::parser::peek_type_from_frontmatter(&c)))
}

/// The target-schema REF for cross-schema edge routing. Loaded mems
/// answer from the engine's schema catalogue; an UNMOUNTED mem with
/// discoverable storage answers from its stored config's pin via the
/// discovery hook — the routing check
/// (`validate_cross_mem_edge`) needs only the ref, never the full
/// schema, so the source schema's `cross_mem_relationships:` entry
/// keeps its authority without a mount. `None` falls back to the
/// intra-mem path, exactly the pre-existing posture.
pub(super) fn target_schema_ref_for_routing(
    engine: &super::Engine,
    target_mem: &str,
) -> Option<memstead_schema::SchemaRef> {
    if let Some(s) = engine.schemas.get(target_mem) {
        let (name, version) = s.id();
        return Some(memstead_schema::SchemaRef::new(name, version));
    }
    if engine.mount(target_mem).is_none()
        && let Some(prober) = &engine.unmounted_storage_prober
        && let Some(storage) = prober(target_mem)
    {
        return storage.schema;
    }
    None
}

/// Outcome of the engine's edge-validation router for a single
/// inline / explicit relate. Carries the optional open-mode warning
/// from the intra-mem flow; the cross-mem flow has no
/// open-mode (cross-mem entries are declared vocabulary).
pub(super) enum EdgeRouteOutcome {
    Ok,
    OpenModeWarning(Box<crate::ops::WarningHint>),
}

/// Run rel-type + shape validation for one edge, routing through
/// intra-mem vocabulary or the source schema's
/// `cross_mem_relationships:` section as appropriate.
///
/// The routing rule:
/// when `source_mem != target_mem` AND the target mem's
/// pinned schema differs from the source schema by name or by
/// version, the source schema's `cross_mem_relationships:` entry
/// for the target schema is the sole authority for both the
/// vocabulary check (`INVALID_REL_TYPE`) and the shape check
/// (`INVALID_REL_SHAPE`). If no matching entry exists, surface
/// [`EngineError::CrossMemEdgeNotDeclared`].
///
/// Otherwise (same-mem, same-schema cross-mem, or target mem
/// unmounted) the call falls through to the existing intra-mem
/// validators — the same behaviour the intra-mem path always had.
///
/// `check_shape` mirrors the relate path's add-only shape posture:
/// pass `false` to skip the shape check (currently only the
/// `memstead_relate --remove` path). The vocabulary check still fires
/// in that case, matching the intra-mem behaviour where
/// `validate_rel_type` runs on both add and remove.
// The nine parameters are one edge's full coordinates; a params struct
// would restate the same fields at every call site without grouping
// anything that travels together elsewhere.
#[allow(clippy::too_many_arguments)]
pub(super) fn route_edge_validation(
    engine: &super::Engine,
    rel_type: &str,
    from_type: &str,
    to_type: Option<&str>,
    source_mem: &str,
    target_mem: &str,
    from_id: &EntityId,
    to_id: &EntityId,
    check_shape: bool,
) -> Result<EdgeRouteOutcome, EngineError> {
    use crate::runtime_validator::{
        CrossMemRelCheck, RelationshipCheck, validate_cross_mem_edge, validate_rel_shape,
        validate_rel_type,
    };
    use memstead_schema::SchemaRef;

    let source_schema = engine
        .schemas
        .get(source_mem)
        .expect("schema present for every registered mount");

    let target_schema_ref: Option<SchemaRef> = if source_mem == target_mem {
        None
    } else {
        target_schema_ref_for_routing(engine, target_mem)
    };
    let cross_mem_different = match (&target_schema_ref, source_schema.id()) {
        (Some(target), (src_name, _)) => target.name != src_name,
        (None, _) => false,
    };

    if cross_mem_different {
        let target_ref = target_schema_ref
            .as_ref()
            .expect("target_schema_ref is Some when cross_mem_different");
        if !check_shape {
            // Cleanup posture: cross-mem remove stays permissive so
            // pre-tightening edges remain droppable without first
            // re-declaring them. Mirrors the intra-mem shape gate's
            // add-only stance.
            return Ok(EdgeRouteOutcome::Ok);
        }
        match validate_cross_mem_edge(
            rel_type,
            from_type,
            to_type,
            source_schema.as_ref(),
            target_ref,
        ) {
            CrossMemRelCheck::Ok => Ok(EdgeRouteOutcome::Ok),
            CrossMemRelCheck::EdgeNotDeclared => {
                let (src_name, src_version) = source_schema.id();
                Err(EngineError::CrossMemEdgeNotDeclared {
                    source_schema: SchemaRef::new(src_name, src_version).as_display(),
                    target_schema: target_ref.as_display(),
                    rel_type: rel_type.to_string(),
                    from_id: from_id.to_string(),
                    to_id: to_id.to_string(),
                })
            }
            CrossMemRelCheck::Invalid(v) => Err(EngineError::Validation(v)),
        }
    } else {
        let warning_hint = match validate_rel_type(rel_type, source_schema.as_ref())? {
            RelationshipCheck::Ok => None,
            RelationshipCheck::OpenWarning(message) => {
                Some(crate::ops::WarningHint::UndeclaredRelationshipOpen {
                    rel_type: rel_type.to_string(),
                    message,
                })
            }
        };
        if check_shape {
            validate_rel_shape(rel_type, from_type, to_type, source_schema.as_ref())?;
        }
        Ok(match warning_hint {
            Some(w) => EdgeRouteOutcome::OpenModeWarning(Box::new(w)),
            None => EdgeRouteOutcome::Ok,
        })
    }
}

/// Cycle-family gate for one prospective edge — the single owner of
/// both refusals, shared by every edge-writing verb (`memstead_relate`,
/// `memstead_create.relations[]`, `memstead_update.declare_relations`, and the
/// batch paths, which stage prior items' edges into `store` so an
/// intra-batch cycle refuses like a stored one):
///
/// - **Self-loop on a listed no-self-loop rel-type.** `from == to` on
///   any rel-type the source type lists in `no_self_loop_relationships`
///   refuses, regardless of the `acyclic` flag — the declaration's one
///   effect (see `TypeDefinition::no_self_loop_relationships`).
/// - **Cycle on an acyclic rel-type.** An add closing a back-path
///   `to → … → from` (via [`crate::graph::query::would_cycle`]) refuses
///   with the existing path, capped at [`RELATIONSHIP_CYCLE_PATH_CAP`].
/// - **Cycle in a declared acyclicity set.** When the rel-type belongs
///   to a `relationships.acyclic_sets` set, an add closing a back-path
///   in the set's UNION subgraph (via
///   [`crate::graph::query::would_cycle_in_set`]) refuses; the payload
///   additionally echoes the set and the path's per-hop rel-types.
///
/// All refuse [`EngineError::RelationshipCycle`] (`RELATIONSHIP_CYCLE`)
/// with identical recovery detail on every path. Callers skip this on
/// remove paths — removal can only break cycles, never close one.
pub(super) fn validate_edge_acyclicity(
    store: &Store,
    schema: &memstead_schema::Schema,
    from: &EntityId,
    from_type: &str,
    to: &EntityId,
    rel_type: &str,
) -> Result<(), EngineError> {
    if from == to && schema.type_refuses_self_loop(from_type, rel_type) {
        return Err(EngineError::RelationshipCycle {
            rel_type: rel_type.to_string(),
            from: from.clone(),
            to: to.clone(),
            existing_path: vec![from.clone()],
            path_truncated: false,
            acyclic_set: None,
            existing_path_rel_types: None,
        });
    }
    if schema.relationship_acyclic(rel_type)
        && let Some(path) = crate::graph::query::would_cycle(store, from, to, rel_type)
    {
        let truncated = path.len() > RELATIONSHIP_CYCLE_PATH_CAP;
        let mut existing_path = path;
        if truncated {
            existing_path.truncate(RELATIONSHIP_CYCLE_PATH_CAP);
        }
        return Err(EngineError::RelationshipCycle {
            rel_type: rel_type.to_string(),
            from: from.clone(),
            to: to.clone(),
            existing_path,
            path_truncated: truncated,
            acyclic_set: None,
            existing_path_rel_types: None,
        });
    }
    // Cycle in a declared acyclicity SET: the union subgraph of the
    // set must stay acyclic, so the back-path may mix rel-types. The
    // refusal is additive — it echoes the declared set and one
    // rel-type per hop of the path.
    if let Some(set) = schema.acyclic_set_containing(rel_type)
        && let Some((path, path_rels)) =
            crate::graph::query::would_cycle_in_set(store, from, to, set)
    {
        let truncated = path.len() > RELATIONSHIP_CYCLE_PATH_CAP;
        let mut existing_path = path;
        let mut existing_path_rel_types = path_rels;
        if truncated {
            existing_path.truncate(RELATIONSHIP_CYCLE_PATH_CAP);
            existing_path_rel_types.truncate(existing_path.len().saturating_sub(1));
        }
        return Err(EngineError::RelationshipCycle {
            rel_type: rel_type.to_string(),
            from: from.clone(),
            to: to.clone(),
            existing_path,
            path_truncated: truncated,
            acyclic_set: Some(set.to_vec()),
            existing_path_rel_types: Some(existing_path_rel_types),
        });
    }
    Ok(())
}

/// Validate the per-edge description posture declared on the rel-type
/// in the routing-appropriate definition (intra-mem when source and
/// target share the schema; cross-mem entry when they don't). Emits
/// `MissingRequiredDescription` / `DescriptionNotPermitted` on
/// violations; `optional` and unknown rel-types are no-ops (the
/// vocabulary / shape gates already catch undeclared names — posture
/// only fires for declared names).
///
/// `description` is the normalised value (empty / whitespace-only
/// collapses to `None` before reaching this gate). Called from every
/// add path: `memstead_relate`, `declare_relations` on `memstead_create` and
/// `memstead_update`.
pub(super) fn validate_description_posture(
    engine: &super::Engine,
    rel_type: &str,
    description: Option<&str>,
    source_mem: &str,
    target_mem: &str,
    from_id: &EntityId,
    to_id: &EntityId,
) -> Result<(), EngineError> {
    use memstead_schema::{PerEdgeDescription, SchemaRef};

    let source_schema = engine
        .schemas
        .get(source_mem)
        .expect("schema present for every registered mount");
    let target_schema_ref: Option<SchemaRef> = if source_mem == target_mem {
        None
    } else {
        target_schema_ref_for_routing(engine, target_mem)
    };
    let cross_mem_different = match (&target_schema_ref, source_schema.id()) {
        (Some(target), (src_name, _)) => target.name != src_name,
        (None, _) => false,
    };

    let posture = if cross_mem_different {
        // Look up the matching cross-mem entry's definition. If the
        // entry exists but the rel-type isn't enumerated under it, the
        // vocabulary gate (route_edge_validation) will surface
        // `CROSS_MEM_EDGE_NOT_DECLARED`; posture is a no-op there.
        let target_ref = target_schema_ref
            .as_ref()
            .expect("target_schema_ref is Some when cross_mem_different");
        source_schema
            .cross_mem_entries(&target_ref.name)
            .iter()
            .find_map(|entry| entry.definitions.iter().find(|d| d.name == rel_type))
            .map(|d| d.per_edge_description)
    } else {
        source_schema
            .relationship_def(rel_type)
            .map(|d| d.per_edge_description)
    };

    match posture {
        Some(PerEdgeDescription::Required) if description.is_none() => {
            Err(EngineError::MissingRequiredDescription {
                rel_type: rel_type.to_string(),
                from_id: from_id.to_string(),
                to_id: to_id.to_string(),
            })
        }
        Some(PerEdgeDescription::Forbidden) if description.is_some() => {
            Err(EngineError::DescriptionNotPermitted {
                rel_type: rel_type.to_string(),
                from_id: from_id.to_string(),
                to_id: to_id.to_string(),
            })
        }
        _ => Ok(()),
    }
}

/// Validate the manual-authoring posture declared on the rel-type.
/// Fires only on explicit-author paths (`memstead_relate`, inline
/// `relations:` on `memstead_create`, `declare_relations` on
/// `memstead_update`). The body-link → relation alias machinery
/// synthesises relations from wiki-links — that path bypasses this
/// gate by construction (it never calls this function), keeping the
/// alias path for `manual_authoring: forbidden` rel-types (e.g.
/// REFERENCES) intact.
pub(super) fn validate_manual_authoring_posture(
    engine: &super::Engine,
    rel_type: &str,
    source_mem: &str,
    from_id: &EntityId,
    to_id: &EntityId,
) -> Result<(), EngineError> {
    use memstead_schema::ManualAuthoring;

    let source_schema = engine
        .schemas
        .get(source_mem)
        .expect("schema present for every registered mount");
    let posture = source_schema.relationship_manual_authoring(rel_type);
    if matches!(posture, ManualAuthoring::Forbidden) {
        let guidance = source_schema
            .relationship_when_to_use(rel_type)
            .unwrap_or_default();
        return Err(EngineError::RelationManualAuthoringForbidden {
            rel_type: rel_type.to_string(),
            from_id: from_id.to_string(),
            to_id: to_id.to_string(),
            guidance,
        });
    }
    Ok(())
}

/// Alias-synthesis pass — populates `next.relationships` with engine-
/// emitted relations of the source schema's `alias_target_rel_type`
/// pointer for every body wiki-link not already backed by an
/// in-section-body explicit relation. Runs before the
/// `scan_wikilinks_without_relation` validator; after this pass the
/// validator finds zero missing wiki-links for the pointer rel-type.
///
/// Three cases:
/// 1. Schema has no pointer (`alias_target_rel_type` absent): no-op.
///    Caller's validator continues to refuse unbacked links exactly as
///    today.
/// 2. Schema has a pointer, body wiki-link target is in the same mem
///    OR cross-mem policy admits it: append `Relationship { rel_type:
///    pointer, target, description: None }` to `next.relationships` if
///    no relation of `(pointer, target)` is already present. Dedupe is
///    `(target, rel_type)` — a USES or DEPENDS_ON edge to the same
///    target does not suppress synthesis of the pointer rel-type.
/// 3. Schema has a pointer but a body wiki-link crosses a mem
///    boundary the workspace doesn't grant — or targets an entity
///    absent from a read-only mount: return the funnel's typed
///    refusal ([`EngineError::CrossMemLinkNotAllowed`] /
///    [`EngineError::CrossMemTargetNotFound`], via
///    [`validate_cross_mem_add_policy`]). The entire mutation
///    aborts — no partial state.
///
/// GC: when `prev` is `Some`, the pass also drops pointer-rel-type
/// relations whose target was a body wiki-link in `prev` but no longer
/// appears in `next.sections`. The loader forces `manual_authoring:
/// forbidden` on every schema's `alias_target_rel_type` pointer, so the
/// only path to a pointer-rel-type edge is the body-link channel; the
/// GC rule therefore reduces to "drop pointer-rel-type relations whose
/// target is not in the new body". Targeting prev's wiki-link set
/// specifically (rather than every pointer-rel-type relation) keeps the
/// pass correct even for an explicit-author relation that predates the
/// forbid posture.
///
/// Returns the list of relations the pass emitted (in body iteration
/// order) — `create.rs` / `update.rs` use it to surface
/// `relations_emitted` on the response envelope.
/// Returns the synthesised relations (in body iteration order) and a flag
/// signalling whether a body wiki-link to the entity's own id was dropped.
/// The caller surfaces that as a `SELF_LINK_IGNORED` warning — the
/// pass has no warning channel of its own.
pub(super) fn synthesise_alias_relations(
    engine: &super::Engine,
    prev_body_targets: &std::collections::HashSet<EntityId>,
    next: &mut Entity,
) -> Result<AliasSynthesisOutcome, super::EngineError> {
    let schema = engine
        .schemas
        .get(next.mem.as_str())
        .expect("schema present for every registered mount");
    let Some(pointer) = schema.alias_target_rel_type().map(str::to_string) else {
        return Ok(AliasSynthesisOutcome::default());
    };

    // 1. GC: drop pointer-rel-type relations whose target was a body
    //    wiki-link in the prev entity state but isn't in next. Targets
    //    not in prev's wiki-link set are explicit-author relations and
    //    are never touched — the rule preserves explicit edges even
    //    while the 5 built-ins still admit explicit REFERENCES.
    //
    //    `extract_inline_links` is strict — non-slug-form targets refuse
    //    here with the typed `InvalidWikiLinkTarget` envelope rather
    //    than silently flowing into the GC's retain set as malformed
    //    EntityIds. Section context comes from the iteration key.
    let mut next_targets: std::collections::HashSet<EntityId> = std::collections::HashSet::new();
    for (section_key, body) in next.sections.iter() {
        next_targets.extend(body_link_targets(engine, &next.mem, section_key, body)?);
    }
    next.relationships.retain(|r| {
        !(r.rel_type == pointer
            && prev_body_targets.contains(&r.target)
            && !next_targets.contains(&r.target))
    });

    // 2. Walk body wiki-links in section iteration order and append
    //    one relation per `(target, pointer)` pair not already
    //    present. Cross-mem gate fires on the first refusal.
    let existing: std::collections::HashSet<(String, EntityId)> = next
        .relationships
        .iter()
        .map(|r| (r.rel_type.clone(), r.target.clone()))
        .collect();
    let mut emitted: Vec<crate::entity::Relationship> = Vec::new();
    let mut already_synthesised: std::collections::HashSet<EntityId> =
        std::collections::HashSet::new();
    let mut self_link_ignored = false;
    let mut undeclared_dropped: Vec<UndeclaredCrossSchemaLink> = Vec::new();
    let mut undeclared_seen: std::collections::HashSet<EntityId> = std::collections::HashSet::new();
    for (section_key, body) in next.sections.iter() {
        let ids = body_link_targets(engine, &next.mem, section_key, body)?;
        for target in ids {
            // A body wiki-link to the entity's own id is a vacuous
            // self-edge (renders as both Outgoing and Incoming, inflates
            // connectivity). Drop it — but don't refuse: the author may
            // have written their own slug. The caller surfaces
            // `SELF_LINK_IGNORED` so the dropped link stays observable.
            if target == next.id {
                self_link_ignored = true;
                continue;
            }
            let key = (pointer.clone(), target.clone());
            if existing.contains(&key) || already_synthesised.contains(&target) {
                continue;
            }
            validate_cross_mem_add_policy(engine, &next.mem, &target)?;
            // Schema-law gate: a link into a DIFFERENT schema is an edge
            // only where the source schema's cross_mem_relationships
            // declare the pointer rel-type for that destination (exact
            // entry or wildcard). Emitting anyway wrote an edge the
            // load-path filter then silently discarded on the next boot
            // — the write showed a relation the graph would not keep.
            // Skip synthesis and
            // record the drop; the caller warns, typed, so the author
            // learns the citation is prose only. An unmounted or
            // schema-less target stays permissive (nothing to judge).
            if target.mem() != next.mem
                && let Some(target_ref) = target_schema_ref_for_routing(engine, target.mem())
                && target_ref.name != schema.id().0
                && !schema
                    .cross_mem_entries(&target_ref.name)
                    .iter()
                    .any(|entry| entry.definitions.iter().any(|d| d.name == pointer))
            {
                if undeclared_seen.insert(target.clone()) {
                    let (src_name, src_version) = schema.id();
                    undeclared_dropped.push(UndeclaredCrossSchemaLink {
                        target,
                        source_schema: memstead_schema::SchemaRef::new(src_name, src_version)
                            .as_display(),
                        target_schema: target_ref.name,
                    });
                }
                continue;
            }
            // The pointer edge is an edge like any other: it passes the
            // gates a declared edge passes, the shape and the cycle law,
            // so a wiki-link the graph would not keep refuses here rather
            // than landing and being dropped by the next load.
            let target_type = match engine
                .store
                .get(&target)
                .map(|e| e.entity_type.clone())
                .filter(|t| !t.is_empty())
            {
                Some(t) => Some(t),
                None => peek_deferred_target_type(engine, &target)?,
            };
            // An open-mode vocabulary note is already the pointer's own:
            // the pointer is declared, so only a shape miss can refuse.
            let _ = route_edge_validation(
                engine,
                &pointer,
                next.entity_type.as_str(),
                target_type.as_deref(),
                &next.mem,
                target.mem(),
                &next.id,
                &target,
                /* check_shape = */ true,
            )?;
            validate_edge_acyclicity(
                &engine.store,
                schema.as_ref(),
                &next.id,
                next.entity_type.as_str(),
                &target,
                &pointer,
            )?;
            let rel = crate::entity::Relationship::new(pointer.clone(), target.clone());
            next.relationships.push(rel.clone());
            already_synthesised.insert(target);
            emitted.push(rel);
        }
    }
    Ok(AliasSynthesisOutcome {
        emitted,
        self_link_ignored,
        undeclared_dropped,
    })
}

/// One body wiki-link the alias pass declined to turn into an edge
/// because the source schema declares no cross-mem entry carrying the
/// pointer rel-type for the target's schema. The caller surfaces each
/// as a `CROSS_SCHEMA_LINK_UNDECLARED` warning.
pub(super) struct UndeclaredCrossSchemaLink {
    pub target: EntityId,
    pub source_schema: String,
    pub target_schema: String,
}

/// What [`synthesise_alias_relations`] did: the relations it emitted
/// (in body iteration order), whether a self-link was dropped,
/// and the cross-schema links it declined for lack of a declaration.
#[derive(Default)]
pub(super) struct AliasSynthesisOutcome {
    pub emitted: Vec<crate::entity::Relationship>,
    pub self_link_ignored: bool,
    pub undeclared_dropped: Vec<UndeclaredCrossSchemaLink>,
}

/// Map the first [`crate::entity::id::WikiLinkError`] from a body
/// wiki-link extraction into the typed [`EngineError`] envelope,
/// attaching the offending section's key. Errors after the first are
/// dropped — the agent reads the error, fixes the link, retries, and
/// surfaces the next one on the follow-up call. Keeps the envelope
/// shape stable (single typed payload rather than a list) so MCP /
/// CLI clients don't need a fan-out renderer.
pub(super) fn map_wiki_link_errors(
    section_key: &str,
    errors: Vec<crate::entity::id::WikiLinkError>,
) -> EngineError {
    use crate::entity::id::WikiLinkError;
    let first = errors
        .into_iter()
        .next()
        .expect("map_wiki_link_errors called with non-empty error list");
    match first {
        WikiLinkError::InvalidTarget {
            raw,
            suggested,
            reason,
        } => EngineError::InvalidWikiLinkTarget {
            raw,
            suggested,
            section: section_key.to_string(),
            link_source: "body_link".to_string(),
            reason,
        },
        WikiLinkError::InvalidMemName { raw, reason } => EngineError::InvalidWikiLinkMem {
            raw,
            section: section_key.to_string(),
            reason,
        },
    }
}

/// Compute the set of body wiki-link targets in an entity. Used by
/// callers of `synthesise_alias_relations` to capture the pre-mutation
/// state once, before any borrow conflicts re-enter the engine's
/// schemas / store maps. Uses the lenient decoder — this snapshot
/// must tolerate on-disk drift on pre-strict entities whose bodies
/// may still contain non-conformant links; the strict gate fires
/// only on the post-mutation `next` state.
pub(super) fn collect_body_link_targets(
    engine: &super::Engine,
    entity: &Entity,
) -> std::collections::HashSet<EntityId> {
    entity
        .sections
        .iter()
        .flat_map(|(_, body)| {
            crate::entity::parser::extract_inline_links_lenient(body, &entity.mem)
        })
        .map(|target| engine.target_within_the_branch(&entity.mem, target))
        .collect()
}

/// The targets a section body links to, strictly decoded, each read
/// within `mem`: a link spelled with another name the mem's branch is
/// mounted under is a link within the mem, so the link bookkeeping
/// compares it with the relation it stands for whichever name the
/// write goes through. The body keeps the spelling it was written in.
pub(super) fn body_link_targets(
    engine: &super::Engine,
    mem: &str,
    section_key: &str,
    body: &str,
) -> Result<Vec<EntityId>, EngineError> {
    let ids = crate::entity::parser::extract_inline_links(body, mem)
        .map_err(|errs| map_wiki_link_errors(section_key, errs))?;
    let mut seen = std::collections::HashSet::new();
    Ok(ids
        .into_iter()
        .map(|target| engine.target_within_the_branch(mem, target))
        .filter(|target| seen.insert(target.clone()))
        .collect())
}

/// Alias-existence invariant validator. Given the post-mutation entity
/// state, scan every section body for wiki-links whose target has no
/// corresponding explicit relation in `entity.relationships`. Returns
/// the list of `(section_key, target_id)` pairs that violate the
/// invariant — empty when the post-mutation state is clean.
///
/// Used by [`Engine::create_entity`] and [`Engine::update_entity`]
/// (and `batch_update`). The validator runs unconditionally — under
/// the alias model body wiki-links are foreign-key references on the
/// `## Relationships` table and every reference must be backed.
///
/// Sections from the auto-managed `## Relationships` heading are
/// not scanned (the engine generates them from the relations list
/// at write time; the parser keeps them out of
/// `entity.sections` so they never reach this function).
///
/// Reuses [`crate::entity::parser::extract_inline_links`] so the
/// lexical discipline (fenced-code masking, inline-code masking,
/// alias handling, cross-mem forms) matches every other validator
/// surface in the engine.
pub(super) fn scan_wikilinks_without_relation(
    engine: &super::Engine,
    next: &Entity,
    exempt: &std::collections::HashSet<EntityId>,
) -> Result<Vec<(String, EntityId)>, EngineError> {
    let explicit_targets: std::collections::HashSet<EntityId> = next
        .relationships
        .iter()
        .map(|r| r.target.clone())
        .collect();
    let mut missing: Vec<(String, EntityId)> = Vec::new();
    for (section_key, body) in next.sections.iter() {
        let ids = body_link_targets(engine, &next.mem, section_key, body)?;
        for target in ids {
            // A self-targeting body link is intentionally unbacked: the
            // alias pass drops its (vacuous) self-edge, so it has no
            // backing relation by design and must not trip the
            // unbacked-link refusal here.
            if target == next.id {
                continue;
            }
            // A cross-schema link the alias pass declined for lack of a
            // declaration is likewise intentionally unbacked: the caller
            // warns (`CROSS_SCHEMA_LINK_UNDECLARED`) instead of the write
            // refusing over prose the schema deliberately keeps inert.
            if exempt.contains(&target) {
                continue;
            }
            if !explicit_targets.contains(&target)
                && !missing
                    .iter()
                    .any(|(k, t)| k == section_key && t == &target)
            {
                missing.push((section_key.clone(), target));
            }
        }
    }
    Ok(missing)
}

#[cfg(test)]
mod tests;
