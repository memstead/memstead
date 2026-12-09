//! `Engine::delete_entity` — remove an entity from a mount's backend
//! and the in-memory store. On a backend that keeps history the delete
//! buries: a record staged into the same commit keeps the id
//! addressable ([`crate::burial`]). On one that keeps none it is final.

use std::path::Path;

use crate::entity::EntityId;
use crate::ops::WarningHint;
use crate::provenance::ProvenanceKind;
use crate::vcs::{Actor, ClientId, CommitContext};
use crate::workspace::MountCapability;

use super::super::{DeleteEntityArgs, DeleteEntityOutcome, Engine, EngineError, ReferrerInfo};
use super::{gc_orphan_stubs, make_stub};

/// The would-be delete outcome for an entity, derived purely from the
/// in-memory graph (no mutation). `write_referrers` are the Write-Mem
/// sources that block a delete (`HAS_INCOMING_REFS`); `readonly_referrers`
/// are ReadOnly-mount sources that instead trigger the residual-stub
/// demotion. Both empty ⇒ a clean removal. Shared by [`Engine::delete_entity`]
/// (the real guard) and the CLI `delete --dry-run` preview so the preview's
/// verdict cannot drift from the real outcome.
#[derive(Debug, Clone)]
pub struct DeleteReferrers {
    pub write_referrers: Vec<ReferrerInfo>,
    pub readonly_referrers: Vec<EntityId>,
}

impl DeleteReferrers {
    /// Whether write-mem referrers cite the target: the case the
    /// referrer guard is about. Whether the delete then refuses is the
    /// burial policy's to say ([`Engine::cited_burial_verdict`]).
    pub fn is_cited(&self) -> bool {
        !self.write_referrers.is_empty()
    }
}

/// What the delete of an entity that write-mem referrers cite comes to,
/// by the burial policy its type declares
/// ([`memstead_schema::BurialPolicy`]). One reading for the delete, the
/// deletion a proposal merge lands and the delete preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CitedBurialVerdict {
    /// The delete refuses `HAS_INCOMING_REFS`: the type declares
    /// nothing or `refuse`, or the delete would not bury (the mem's
    /// storage holds one state, or the target is a stub), and a final
    /// delete of a cited entity would leave its citations dangling.
    Refuse,
    /// The type allows it: the delete buries, the citing entities are
    /// not rewritten and their edges resolve to the buried entity.
    Allow,
    /// The type asks for a check of `check_kind`, and the entity
    /// carries a fresh confirming one by an identity that wrote none of
    /// it: the delete buries.
    CheckConfirmed { check_kind: String },
    /// The type asks for a check of `check_kind` and the entity's
    /// standing under it does not confirm: the delete refuses and names
    /// both.
    CheckRefused {
        check_kind: String,
        standing: String,
    },
}

impl CitedBurialVerdict {
    /// Whether the delete of the cited entity goes through as a burial.
    pub fn buries(&self) -> bool {
        matches!(self, Self::Allow | Self::CheckConfirmed { .. })
    }

    /// The refused check, for the refusal that names it.
    pub fn refused_check(&self) -> Option<crate::engine::BurialCheckRefusal> {
        match self {
            Self::CheckRefused {
                check_kind,
                standing,
            } => Some(crate::engine::BurialCheckRefusal {
                check_kind: check_kind.clone(),
                standing: standing.clone(),
            }),
            _ => None,
        }
    }
}

impl Engine {
    /// Classify an entity's incoming referrers by the source mount's
    /// capability — the read-only core of the delete guard. Write-Mem
    /// referrers block the delete; ReadOnly referrers trigger the
    /// residual-stub demotion. Per-source dedup collapses an N-edge
    /// source into one [`ReferrerInfo`] carrying every rel-type. A
    /// referrer in an unmounted mem is treated as Write
    /// (safe-by-default: refuse rather than silently demote).
    ///
    /// Pure read — no disk, commit, lock, or store mutation. Used by
    /// [`Self::delete_entity`] and the CLI `delete --dry-run` preview so
    /// both compute the same verdict from one implementation.
    pub fn classify_delete_referrers(&self, id: &EntityId) -> DeleteReferrers {
        let mut write_referrers: Vec<ReferrerInfo> = Vec::new();
        let mut readonly_referrers: Vec<EntityId> = Vec::new();
        // One branch may be mounted under more than one name, and each
        // mount serves the same entity under an id of its own. A
        // citation of any of those ids cites the entity: the guard
        // counts them all, whichever name the delete came through. A
        // citing entity of the same branch is seen once per mount as
        // well; it is counted once, under the name the delete came
        // through.
        let names = self.mount_names_of_the_branch(id.mem());
        let ids_of_the_entity: Vec<EntityId> = std::iter::once(id.clone())
            .chain(
                names
                    .iter()
                    .skip(1)
                    .map(|name| EntityId::new(name, id.path())),
            )
            .collect();
        for edge in ids_of_the_entity
            .iter()
            .flat_map(|target| self.store.incoming(target).iter())
        {
            // A body link by which an entity names itself is no
            // citation, under whichever of its ids it does so: under its
            // own id the engine emits no edge for it at all, and under
            // another mount's id the edge is only that same link seen
            // through the other mount. (A relation an entity declares
            // to itself is counted, as it always was.)
            if matches!(edge.source, crate::store::EdgeSource::BodyLink)
                && edge.from.path() == id.path()
                && names.iter().any(|name| name == edge.from.mem())
            {
                continue;
            }
            let from = if names.iter().any(|name| name == edge.from.mem()) {
                EntityId::new(id.mem(), edge.from.path())
            } else {
                edge.from.clone()
            };
            let from_mem = from.mem().to_string();
            let cap = self
                .mounts
                .iter()
                .find(|m| m.mount.mem == from_mem)
                .map(|m| m.mount.capability)
                .unwrap_or(MountCapability::Write);
            match cap {
                MountCapability::Write => {
                    let from_id = from.to_string();
                    if let Some(existing) =
                        write_referrers.iter_mut().find(|r| r.from_id == from_id)
                    {
                        if !existing.rel_types.contains(&edge.rel_type) {
                            existing.rel_types.push(edge.rel_type.clone());
                        }
                    } else {
                        write_referrers.push(ReferrerInfo {
                            from_id,
                            rel_types: vec![edge.rel_type.clone()],
                            mem: from_mem,
                        });
                    }
                }
                MountCapability::ReadOnly => {
                    if !readonly_referrers.contains(&from) {
                        readonly_referrers.push(from);
                    }
                }
            }
        }
        DeleteReferrers {
            write_referrers,
            readonly_referrers,
        }
    }

    /// What the burial policy says about deleting `entity` while
    /// write-mem referrers cite it. The check standing is read as the
    /// self-check transition gate reads it, with the checker compared
    /// with the entity's own writers ([`Self::burial_check_standing`]),
    /// against the entity's current content. Pure read.
    pub fn cited_burial_verdict(&self, entity: &crate::entity::Entity) -> CitedBurialVerdict {
        let keeps_history = self
            .mounts
            .iter()
            .find(|m| m.mount.mem == entity.mem)
            .is_some_and(|m| m.backend.keeps_history());
        if entity.stub || !keeps_history {
            return CitedBurialVerdict::Refuse;
        }
        let Some(type_def) = self
            .schemas
            .get(&entity.mem)
            .and_then(|schema| schema.get_type(&entity.entity_type))
        else {
            return CitedBurialVerdict::Refuse;
        };
        match type_def.cited_burial() {
            memstead_schema::CitedBurial::Refuse => CitedBurialVerdict::Refuse,
            memstead_schema::CitedBurial::Allow => CitedBurialVerdict::Allow,
            memstead_schema::CitedBurial::Check(kind) => {
                let standing = self.burial_check_standing(entity, kind);
                if standing.confirms() {
                    CitedBurialVerdict::CheckConfirmed {
                        check_kind: kind.to_string(),
                    }
                } else {
                    CitedBurialVerdict::CheckRefused {
                        check_kind: kind.to_string(),
                        standing: standing.label().to_string(),
                    }
                }
            }
        }
    }

    /// Delete an entity from its mount.
    ///
    /// What the delete leaves depends on the storage, and
    /// [`DeleteEntityOutcome::buried`] says which. Where the backend
    /// keeps history (git-branch) the entity is buried: its file leaves
    /// the tip with its edges, and a burial record written in the same
    /// commit names the write that last held the body, so the entity
    /// read, a search over the buried layer, the history query and a
    /// create onto the id all still reach it. Where the backend holds
    /// one state (folder, in-memory) the delete is final and no record
    /// is written. A stub has no body either way.
    ///
    /// Binary semantics — there is no force flag. The engine partitions
    /// incoming references by the source mem's
    /// [`MountCapability`]:
    ///
    /// - any **Write-Mem** referrers → refuse with typed
    ///   [`EngineError::HasIncomingRefs`] carrying the structured
    ///   referrer list, unless the entity's type declares that a cited
    ///   entity may be buried and the delete buries
    ///   ([`Self::cited_burial_verdict`]): then the delete proceeds,
    ///   the citing entities are not rewritten, and their edges resolve
    ///   to the buried entity;
    /// - only **ReadOnly-mount** referrers → delete the file +
    ///   commit, then demote the in-memory entity to a stub at the
    ///   same id so the surviving incoming edges keep a valid target.
    ///   Where the delete buried (a storage with history) that stub
    ///   reads as the buried entity; where the delete is final it is
    ///   a residual stub. A `RESIDUAL_STUB_FOR_READONLY_REFERRERS`
    ///   warning rides on the outcome;
    /// - no referrers → clean removal (file + store entry + cascading
    ///   edges). Orphaned stubs whose last incoming edge was the
    ///   deleted entity are GC'd.
    ///
    /// Optimistic-locking via `args.expected_hash` matches
    /// `update_entity`. Stubs (no on-disk file) skip the backend
    /// write and commit but still log provenance.
    pub fn delete_entity(
        &mut self,
        args: DeleteEntityArgs,
        actor: Actor,
        client: Option<&ClientId>,
        note: Option<&str>,
    ) -> Result<DeleteEntityOutcome, EngineError> {
        // A short id resolves (or refuses) before anything reads its mem.
        let mut args = args;

        // Delete's guard is `HAS_INCOMING_REFS`, and an incoming edge
        // can originate in ANY mem. The guard is only truthful over a
        // view of every mem that was taken under that mem's lock: a
        // relation a sibling process added from another mem is not in a
        // view this engine loaded earlier, and a deferred mem's
        // referrers are in no view at all. So the delete locks every
        // writable mount, reloads every mem and loads the deferred ones
        // before it reads a referrer.
        let (_write_lock, reloaded) = self.lock_workspace_for_entity_write(true, &args.id)?;
        // A bare slug is resolved under the lock, against the reloaded
        // view: which mem carries a slug is a fact about every mem.
        let (resolved, short_hint) = self.resolve_entity_id(&args.id)?;
        args.id = resolved;
        let id = &args.id;
        let mem = id.mem().to_string();
        let mut drift_warnings: Vec<WarningHint> = short_hint.into_iter().collect();
        drift_warnings.extend(reloaded);

        let mount_idx = self.writable_mount_index(&mem)?;

        let entity = self
            .store
            .get(id)
            .ok_or_else(|| self.not_found(id.as_ref()))?;
        // A stub at a buried id marks where an entity was: there is
        // nothing left at the front to delete, and dropping the stub
        // would cut the edges that still point at the buried entity.
        if entity.stub
            && let Some(refusal) = self.buried_refusal(id)
        {
            return Err(refusal);
        }

        // A stub has no content to protect: it deletes with no hash, and a
        // non-empty one refuses with `details.is_stub` (the corrective
        // action is the empty hash, not a re-read).
        args.expected_hash.check(id, entity, true, true)?;

        let file_path = entity.file_path.clone();
        let entity_is_stub = entity.stub;

        // The successors the caller named, checked before the referrer
        // guard and before anything is staged: each a live entity of
        // this mem. One that is not refuses the whole delete, so no
        // burial lands with a pointer the caller meant and the record
        // does not hold. What the caller wrote is judged before what
        // the graph holds, so the answer to a wrong successor does not
        // depend on who cites the entity.
        let successors = self.successors_for_burial(id, &args.successors)?;

        // Partition incoming refs by the source mem's mount capability
        // (Write-Mem referrers block; ReadOnly trigger the residual-stub
        // demotion). The classification is shared with the CLI
        // `delete --dry-run` preview so the two cannot disagree about the
        // outcome.
        let DeleteReferrers {
            write_referrers,
            readonly_referrers,
        } = self.classify_delete_referrers(id);
        // Cited from a writable mem: the type's burial policy decides.
        // A schema that declares nothing refuses, as the guard always did.
        if !write_referrers.is_empty() {
            let verdict = self.cited_burial_verdict(entity);
            if !verdict.buries() {
                return Err(EngineError::HasIncomingRefs {
                    id: id.to_string(),
                    referrers: write_referrers,
                    burial_check: verdict.refused_check(),
                });
            }
        }
        let cited_by: Vec<EntityId> = write_referrers
            .iter()
            .map(|r| EntityId(r.from_id.clone()))
            .collect();

        // An edge that survives the delete needs its target: the id
        // keeps a stub, which reads as the buried entity where the
        // delete buries.
        let demote_to_stub = !readonly_referrers.is_empty() || !cited_by.is_empty();
        let removed_incoming: Vec<String> =
            readonly_referrers.iter().map(|id| id.to_string()).collect();

        // Pre-delete edge count so the response carries the correct
        // value regardless of whether we drop the entity or demote it
        // to a stub. On the demote path we only retain incoming edges
        // (outgoing are severed because the source entity is gone),
        // so the cascade still removes `outgoing` worth of edges.
        let relations_removed = if demote_to_stub {
            self.store.outgoing(id).len()
        } else {
            self.store.outgoing(id).len() + self.store.incoming(id).len()
        };

        // Stubs have no on-disk file (empty file_path) and were never
        // committed as their own grain — the relate that materialised
        // them committed the source entity's markdown, the stub itself
        // is in-memory + edge-index only. Routing a stub delete through
        // `backend.delete_entity` trips `BackendError::Path("mem-
        // relative path is empty"))`. Skip the backend write + commit
        // for stubs; provenance still records the explicit drop so
        // memstead_changes_since consumers see the event.
        let backend = self.mounts[mount_idx].backend.as_ref();
        let record = self.provenance_record(ProvenanceKind::Delete, id, actor, client, note);
        let mut warnings: Vec<WarningHint> = Vec::new();
        // Where the storage keeps history, a delete buries: the body
        // stays in the write before this one, and the record staged
        // below is its address ([`crate::burial`]). Where it keeps none
        // (a folder, an in-memory store) the delete is final and no
        // record is written, so nothing claims a body that cannot be
        // read. A stub has no body either way.
        let burial = if !entity_is_stub && backend.keeps_history() {
            backend
                .current_head()?
                .map(|last_write| crate::burial::BurialRecord {
                    title: entity.title.clone(),
                    entity_type: entity.entity_type.clone(),
                    summary: entity
                        .sections
                        .values()
                        .map(|text| crate::burial::one_line_summary(text))
                        .find(|line| !line.is_empty())
                        .unwrap_or_default(),
                    file_path: file_path.clone(),
                    last_write,
                    buried_at: self.now_iso(),
                    note: note
                        .map(str::trim)
                        .filter(|n| !n.is_empty())
                        .map(String::from),
                    identity: self.current_identity().map(String::from),
                    successors: successors.clone(),
                })
        } else {
            None
        };
        let write_id = if entity_is_stub {
            // No file, so no commit: the record of the drop is the
            // whole write and is appended on its own.
            warnings.extend(self.append_record(mount_idx, &record)?.warnings);
            String::new()
        } else {
            backend.delete_entity(Path::new(&file_path))?;
            // Remove the entity's anchor row in the SAME commit as the
            // delete so no orphaned anchor for a deleted entity survives.
            // A no-op when the entity had no anchors (byte-identical).
            super::stage_anchors_removal(backend, id)?;
            // The burial record rides the same commit as the removal:
            // no state exists in which the file is gone and its address
            // is not written.
            if let Some(burial) = &burial {
                super::stage_burial_sidecar(backend, &mem, id.path(), |shard| {
                    shard.set(id.path(), burial.clone());
                })?;
            }
            let commit_subject = format!("memstead: delete {id}");
            let ctx = self.commit_context(
                Some("delete_entity"),
                actor,
                client.cloned(),
                note.map(String::from),
            );
            // The record lands with the commit, so a delete that is in
            // storage can no longer fail on its provenance afterwards.
            let landed = self.commit_staged(mount_idx, &commit_subject, &ctx, &[record])?;
            warnings.extend(landed.warnings);
            landed.write_id
        };

        let mut stamp_warnings: Vec<WarningHint> = Vec::new();
        if !write_id.is_empty() {
            self.record_self_write(mount_idx, &write_id);
            stamp_warnings = self.stamp_mutation_versions(mount_idx);
        }

        warnings.extend(std::mem::take(&mut stamp_warnings));
        // Reload-before-operation drift notice, surfaced first.
        warnings.append(&mut drift_warnings);
        let orphan_stubs_removed = if demote_to_stub {
            // Demote: drop outgoing edges (the source is gone), then
            // upsert a stub at the same id so the surviving incoming
            // edges from ReadOnly mounts retain a valid target. This
            // mirrors the state a fresh boot would produce — the
            // parser would re-emit a `LoadTime` stub at this id from
            // the surviving ReadOnly wiki-links.
            self.store.remove_edges_from(id);
            self.store.upsert(
                id.clone(),
                make_stub(
                    id,
                    crate::entity::StubKind::Residual {
                        since_commit: write_id.clone(),
                        readonly_referrers: readonly_referrers.clone(),
                    },
                ),
            );
            if !readonly_referrers.is_empty() {
                warnings.push(WarningHint::ResidualStubForReadOnlyReferrers {
                    id: id.clone(),
                    referrers: readonly_referrers,
                });
            }
            // Don't GC orphan stubs on the demote path — the entity we
            // just demoted is itself a stub now and would be flagged
            // as orphan if we count its surviving incoming edges
            // wrong. Its incoming edges from ReadOnly are real and
            // keep it alive; siblings are unaffected.
            Vec::new()
        } else {
            self.store.remove(id);
            // Sweep stubs whose last referrer was the deleted entity.
            // Common case: the deleted entity had a relate edge to a
            // stub target and was the only one holding it in-graph.
            gc_orphan_stubs(&mut self.store)
        };

        // The record enters the view as it entered storage. On the
        // demote path the stub left at the id reads as buried: its
        // target can be read from history.
        let buried = burial.is_some();
        if let Some(burial) = burial {
            self.store.bury(id, burial);
        }

        self.invalidate_communities();
        // Incremental: the deleted id is removed from
        // its index whether it left the store or demoted to a Residual
        // stub (stubs are excluded either way); GC'd orphan stubs were
        // never indexed.
        self.maintain_search_indexes(std::slice::from_ref(id));

        // `require_notes` provenance nudge — single engine-level
        // enforcement point. Gated on a landed commit: a stub delete
        // skips the backend write (empty `write_id`, nothing to
        // attribute), so it doesn't demand a note.
        if !write_id.is_empty()
            && let Some(w) = self.note_missing_warning("delete_entity", note)
        {
            warnings.push(w);
        }

        Ok(DeleteEntityOutcome {
            id: id.clone(),
            file_path,
            removed_incoming,
            relations_removed,
            write_id,
            orphan_stubs_removed,
            buried,
            cited_by,
            successors: successors
                .iter()
                .map(|slug| EntityId::new(id.mem(), slug))
                .collect(),
            warnings,
        })
    }

    /// Positional + CommitContext wrapper around
    /// [`Self::delete_entity`]. Bundles `id`, `expected_hash` and the
    /// named successors into a [`DeleteEntityArgs`].
    pub fn delete_entity_with_ctx(
        &mut self,
        id: &EntityId,
        expected_hash: crate::ExpectedHash,
        successors: Vec<EntityId>,
        ctx: &CommitContext<'_>,
    ) -> Result<DeleteEntityOutcome, EngineError> {
        let args = DeleteEntityArgs {
            id: id.clone(),
            expected_hash,
            successors,
        };
        self.delete_entity(args, ctx.actor, ctx.client.as_ref(), ctx.note.as_deref())
    }
}

#[cfg(test)]
mod tests {

    use tempfile::TempDir;

    use crate::backend::MemBackend;
    use crate::engine::test_helpers::*;
    use crate::engine::{
        CreateEntityArgs, DeleteEntityArgs, Engine, EngineError, RelateEntityArgs,
    };
    use crate::ops::WarningHint;
    use crate::storage::FilesystemBackend;

    /// Seed a folder-backed engine with one anchored entity; return the
    /// engine and the create outcome.
    fn engine_with_anchored(
        tmp: &TempDir,
        title: &str,
    ) -> (Engine, crate::engine::CreateEntityOutcome) {
        let mem_dir = tmp.path().to_path_buf();
        let writer = FilesystemBackend::new(mem_dir.clone());
        let mut engine = Engine::from_mounts(vec![(
            folder_mount("specs", mem_dir),
            Box::new(writer) as Box<dyn MemBackend>,
        )])
        .unwrap();
        let (actor, client) = cli_actor();
        let mut args: CreateEntityArgs = empty_create_args("specs", title);
        args.anchors = vec![crate::anchor::AnchorInput {
            artifact: Some("src/lib.rs".into()),
            grain: Some("file".into()),
            class: Some("anchored".into()),
            hash: Some("h1".into()),
            hash_stability: Some("stable".into()),
            ..Default::default()
        }];
        let outcome = engine
            .create_entity(args, actor, Some(&client), None)
            .unwrap();
        (engine, outcome)
    }

    #[test]
    fn delete_removes_entity_anchors_no_orphan() {
        let tmp = TempDir::new().unwrap();
        let (mut engine, seeded) = engine_with_anchored(&tmp, "Anchored Doomed");
        assert_eq!(engine.entity_anchors(&seeded.id).len(), 1);
        let (actor, client) = cli_actor();
        engine
            .delete_entity(
                DeleteEntityArgs {
                    id: seeded.id.clone(),
                    expected_hash: crate::ExpectedHash::Current(seeded.content_hash.clone()),
                    successors: Vec::new(),
                },
                actor,
                Some(&client),
                None,
            )
            .unwrap();
        // The entity's anchor row is gone — no orphaned anchor for a
        // deleted entity.
        assert!(engine.entity_anchors(&seeded.id).is_empty());
        assert!(engine.anchors_referencing_artifact("src/lib.rs").is_empty());
    }

    /// A mem without history: the delete is final. No burial record is
    /// written, the outcome says so, and the id names nothing
    /// afterwards. Checked on both backends that keep one state.
    #[test]
    fn a_delete_on_a_mem_without_history_is_final() {
        let tmp = TempDir::new().unwrap();
        let folder = Engine::from_mounts(vec![(
            folder_mount("specs", tmp.path().to_path_buf()),
            Box::new(FilesystemBackend::new(tmp.path().to_path_buf())) as Box<dyn MemBackend>,
        )])
        .unwrap();
        let in_memory = Engine::from_mounts(vec![(
            in_memory_mount("specs"),
            Box::new(crate::storage::InMemoryBackend::new()) as Box<dyn MemBackend>,
        )])
        .unwrap();
        for mut engine in [folder, in_memory] {
            let (actor, client) = cli_actor();
            let made = engine
                .create_entity(
                    empty_create_args("specs", "Doomed"),
                    actor,
                    Some(&client),
                    None,
                )
                .unwrap();
            let outcome = engine
                .delete_entity(
                    DeleteEntityArgs {
                        id: made.id.clone(),
                        expected_hash: crate::ExpectedHash::Current(made.content_hash.clone()),
                        successors: Vec::new(),
                    },
                    actor,
                    Some(&client),
                    Some("gone"),
                )
                .unwrap();
            assert!(!outcome.buried, "one state, nothing behind it: not buried");
            assert!(!outcome.write_id.is_empty(), "the delete landed");
            assert!(engine.burial(&made.id).is_none(), "no record is written");
            assert!(
                engine.entity_view(&made.id).is_none(),
                "the id names nothing"
            );
            assert_eq!(
                engine.not_found(made.id.as_ref()).code(),
                "ENTITY_NOT_FOUND"
            );
            assert!(
                engine
                    .mounts
                    .iter()
                    .all(|m| m.backend.read_burial_documents().unwrap().is_empty()),
                "storage holds no burial document"
            );
            // The same title can be created again as a new entity, with
            // no adoption announced.
            let again = engine
                .create_entity(
                    empty_create_args("specs", "Doomed"),
                    actor,
                    Some(&client),
                    None,
                )
                .unwrap();
            assert!(
                again
                    .warnings
                    .iter()
                    .all(|w| w.code() != "BURIED_ID_ADOPTED"),
                "{:?}",
                again.warnings
            );
        }
    }

    /// The engine's own delete path
    /// already stages the anchor removal, so the dangling detector must find
    /// nothing afterwards. A fix that turned correct engine behaviour into a
    /// finding would make every delete noisy.
    #[test]
    fn delete_through_the_engine_leaves_no_dangling_row() {
        let tmp = TempDir::new().unwrap();
        let (mut engine, seeded) = engine_with_anchored(&tmp, "Anchored Doomed");
        let (actor, client) = cli_actor();
        engine
            .delete_entity(
                DeleteEntityArgs {
                    id: seeded.id.clone(),
                    expected_hash: crate::ExpectedHash::Current(seeded.content_hash.clone()),
                    successors: Vec::new(),
                },
                actor,
                Some(&client),
                None,
            )
            .unwrap();
        let report = engine.verify_mem_anchors("specs").unwrap();
        assert_eq!(report.unreconciled, None, "the entity end was examined");
        assert_eq!(
            report.dangling, 0,
            "the delete path took the row with it, so there is nothing to report"
        );
    }

    /// On the standalone surface. The artifact is present and
    /// its hash matches, which is exactly the case that used to count as
    /// `resolved` for an entity that no longer exists.
    #[test]
    fn a_row_whose_entity_vanished_reads_dangling_not_resolved() {
        let tmp = TempDir::new().unwrap();
        let (_engine, seeded) = engine_with_anchored(&tmp, "Anchored Vanishing");
        // Out of band, which is the whole condition: the engine's own delete
        // would have taken the sidecar row with it.
        std::fs::remove_file(tmp.path().join(format!(
            "{}.md",
            seeded.id.as_ref().split_once("--").unwrap().1
        )))
        .unwrap();
        let engine = Engine::from_mounts(vec![(
            folder_mount("specs", tmp.path().to_path_buf()),
            Box::new(FilesystemBackend::new(tmp.path().to_path_buf())) as Box<dyn MemBackend>,
        )])
        .unwrap();
        drop(seeded);
        let report = engine.verify_mem_anchors("specs").unwrap();
        assert_eq!(report.dangling, 1);
        assert_eq!(
            report.figure.count_for_assertions(),
            0,
            "never evidence of health"
        );
        assert_eq!(
            report.unresolvable, 0,
            "and never folded into the artifact-end bucket, whose repair is the opposite"
        );
        assert_eq!(report.anchors[0].state, "dangling");
    }

    #[test]
    fn delete_entity_removes_file_and_store_entry() {
        let tmp = TempDir::new().unwrap();
        let (mut engine, seeded) = engine_with_seed(&tmp, "Doomed");
        let (actor, client) = cli_actor();
        let outcome = engine
            .delete_entity(
                DeleteEntityArgs {
                    id: seeded.id.clone(),
                    expected_hash: crate::ExpectedHash::Current(seeded.content_hash.clone()),
                    successors: Vec::new(),
                },
                actor,
                Some(&client),
                None,
            )
            .unwrap();
        assert_eq!(outcome.id, seeded.id);
        assert_eq!(outcome.removed_incoming, Vec::<String>::new());
        // Store no longer carries the entity.
        assert!(engine.get_entity(&seeded.id).is_none());
        // On-disk file gone.
        assert!(!tmp.path().join(&seeded.file_path).exists());
        // Provenance log records the delete.
        let log = std::fs::read_to_string(tmp.path().join(".memstead/changes.jsonl")).unwrap();
        assert!(log.contains("\"kind\":\"delete\""));
    }

    #[test]
    fn delete_entity_rejects_hash_mismatch() {
        let tmp = TempDir::new().unwrap();
        let (mut engine, seeded) = engine_with_seed(&tmp, "Locked");
        let (actor, client) = cli_actor();
        let err = engine
            .delete_entity(
                DeleteEntityArgs {
                    id: seeded.id.clone(),
                    expected_hash: crate::ExpectedHash::Current("nope".to_string()),
                    successors: Vec::new(),
                },
                actor,
                Some(&client),
                None,
            )
            .unwrap_err();
        match err {
            EngineError::HashMismatch {
                id,
                current,
                is_stub,
            } => {
                assert_eq!(id, seeded.id.to_string());
                assert_eq!(current, seeded.content_hash);
                assert!(!is_stub, "real entity must not flag as stub");
            }
            other => panic!("expected HashMismatch, got {other:?}"),
        }
    }

    /// A stub delete with a non-empty `expected_hash` used to
    /// trip the hash-mismatch path with `(current: )` empty paren,
    /// misdirecting the agent toward `memstead_entity`-based hash recovery.
    /// The recovery is `expected_hash: ""` — stubs have no content
    /// hash. The typed envelope now surfaces `is_stub: true` and the
    /// message names the corrective action directly.
    #[test]
    fn delete_entity_on_stub_with_non_empty_hash_surfaces_is_stub_flag() {
        let tmp = TempDir::new().unwrap();
        let (mut engine, _seed) = engine_with_seed(&tmp, "Anchor");
        let (actor, client) = cli_actor();
        // Materialise a stub via the forward-reference relate path: the
        // stub keeps its incoming USES edge from the source, but
        // `delete_entity` checks `expected_hash` BEFORE it partitions
        // incoming refs, so the bogus-hash mismatch below fires
        // regardless of the referrer. (The former body-wiki-link-drop
        // trick no longer leaves an orphan to delete — the update path
        // now runs the orphan-stub GC sweep alongside relate-remove and
        // delete.)
        let stub_id = crate::EntityId::new("specs", "stub-target");
        let source = engine
            .create_entity(
                empty_create_args("specs", "Source With Link"),
                actor,
                Some(&client),
                None,
            )
            .unwrap();
        engine
            .relate_entity(
                RelateEntityArgs {
                    source: source.id.clone(),
                    expected_hash: Some(source.content_hash.clone()),
                    rel_type: "USES".to_string(),
                    target: stub_id.clone(),
                    remove: false,
                    description: None,
                    dry_run: false,
                },
                actor,
                Some(&client),
                None,
            )
            .unwrap();
        assert!(
            engine.store().contains(&stub_id),
            "forward-reference relate must materialise stub"
        );

        // Stub delete with a non-empty (bogus) expected_hash —
        // pre-fix the message read `current is ` with an empty trailing
        // value; now `is_stub: true` and the message names the fix.
        let err = engine
            .delete_entity(
                DeleteEntityArgs {
                    id: stub_id.clone(),
                    expected_hash: crate::ExpectedHash::Current("definitely-non-empty".to_string()),
                    successors: Vec::new(),
                },
                actor,
                Some(&client),
                None,
            )
            .unwrap_err();
        match err {
            EngineError::HashMismatch {
                id,
                current,
                is_stub,
            } => {
                assert_eq!(id, stub_id.to_string());
                assert!(current.is_empty(), "stub has no content hash");
                assert!(is_stub, "is_stub must be true on a stub mismatch");
                let msg = format!(
                    "{}",
                    EngineError::HashMismatch {
                        id,
                        current,
                        is_stub
                    }
                );
                assert!(
                    msg.contains("stub") && msg.contains("expected_hash: \"\""),
                    "stub message must name the corrective action; got: {msg}",
                );
            }
            other => panic!("expected HashMismatch, got {other:?}"),
        }
    }

    /// `memstead_delete id=<stub> expected_hash=""` end-to-end. The pre-fix
    /// path tripped `BackendError::Path("mem-relative
    /// path is empty"))` because stubs carry an empty `file_path` and
    /// the backend's `delete_entity` rejected the empty path. The fix
    /// routes stub deletes around the backend write — stubs are
    /// in-memory + edge-index only, never committed as their own grain.
    #[test]
    fn delete_entity_on_stub_with_empty_hash_succeeds_via_in_memory_route() {
        let tmp = TempDir::new().unwrap();
        let (mut engine, _anchor) = engine_with_seed(&tmp, "Anchor");
        let (actor, client) = cli_actor();

        // Inject an orphan stub (zero incoming edges) directly into the
        // store. Organic mutation paths can no longer leave one — the
        // relate-remove, delete, and update-via-alias-resync sweeps all
        // GC orphans the moment a stub's last referrer drops — so a
        // white-box insertion is the only way to set up the "delete a
        // pre-existing orphan stub" case this test exercises (e.g. a
        // legacy in-memory artifact).
        let stub_id = crate::EntityId::new("specs", "ghost-target");
        engine.store.upsert(
            stub_id.clone(),
            super::make_stub(&stub_id, crate::entity::StubKind::ForwardReference),
        );
        assert!(
            engine.store().contains(&stub_id),
            "injected orphan stub must be in store"
        );

        let outcome = engine
            .delete_entity(
                DeleteEntityArgs {
                    id: stub_id.clone(),
                    expected_hash: crate::ExpectedHash::Current(String::new()),
                    successors: Vec::new(),
                },
                actor,
                Some(&client),
                None,
            )
            .expect("stub delete with expected_hash=\"\" must succeed");

        assert_eq!(outcome.id, stub_id);
        // Backend write was skipped — no commit grain for a stub.
        assert!(
            outcome.write_id.is_empty(),
            "stub deletes skip the backend write; write_id is empty"
        );
        // In-memory store no longer carries the stub.
        assert!(
            !engine.store().contains(&stub_id),
            "stub must be gone from the in-memory store"
        );
        // Subsequent lookups behave like a normal not-found.
        assert!(engine.get_entity(&stub_id).is_none());
        // Provenance log records the delete (the changes feed must see
        // explicit stub drops just like real deletes).
        let log = std::fs::read_to_string(tmp.path().join(".memstead/changes.jsonl")).unwrap();
        assert!(log.contains("\"kind\":\"delete\""));
    }

    #[test]
    fn delete_entity_refuses_on_write_mem_referrers_with_typed_payload() {
        let tmp = TempDir::new().unwrap();
        let (mut engine, target) = engine_with_seed(&tmp, "Target");
        let (actor, client) = cli_actor();
        // Create a second entity that points at `target`.
        let source = engine
            .create_entity(
                empty_create_args("specs", "Source"),
                actor,
                Some(&client),
                None,
            )
            .unwrap();
        engine
            .relate_entity(
                RelateEntityArgs {
                    source: source.id.clone(),
                    expected_hash: Some(source.content_hash.clone()),
                    rel_type: "USES".to_string(),
                    target: target.id.clone(),
                    remove: false,
                    description: None,
                    dry_run: false,
                },
                actor,
                Some(&client),
                None,
            )
            .unwrap();

        // Delete refuses — the engine has no force flag; the agent
        // removes the offending references first.
        let err = engine
            .delete_entity(
                DeleteEntityArgs {
                    id: target.id.clone(),
                    expected_hash: crate::ExpectedHash::from_token(
                        engine
                            .get_entity(&target.id)
                            .map(|e| e.content_hash.clone()),
                    ),
                    successors: Vec::new(),
                },
                actor,
                Some(&client),
                None,
            )
            .unwrap_err();
        match err {
            EngineError::HasIncomingRefs { id, referrers, .. } => {
                assert_eq!(id, target.id.to_string());
                assert_eq!(referrers.len(), 1);
                let r = &referrers[0];
                assert_eq!(r.from_id, source.id.to_string());
                assert_eq!(r.rel_types, vec!["USES".to_string()]);
                assert_eq!(r.mem, "specs");
            }
            other => panic!("expected HasIncomingRefs, got {other:?}"),
        }

        // The entity is still in the store and the file still on disk —
        // no partial state from a refused delete.
        assert!(engine.get_entity(&target.id).is_some());
        assert!(tmp.path().join(&target.file_path).exists());
    }

    #[test]
    fn delete_entity_returns_write_id_and_relations_removed() {
        let tmp = TempDir::new().unwrap();
        let (mut engine, target) = engine_with_seed(&tmp, "Target");
        let (actor, client) = cli_actor();

        // Build a small graph: source --USES--> target. Delete `source`
        // (no incoming refs on it) and observe relations_removed
        // counts the one outgoing edge.
        let source = engine
            .create_entity(
                empty_create_args("specs", "Source"),
                actor,
                Some(&client),
                None,
            )
            .unwrap();
        let related = engine
            .relate_entity(
                RelateEntityArgs {
                    source: source.id.clone(),
                    expected_hash: Some(source.content_hash.clone()),
                    rel_type: "USES".to_string(),
                    target: target.id.clone(),
                    remove: false,
                    description: None,
                    dry_run: false,
                },
                actor,
                Some(&client),
                None,
            )
            .unwrap();

        let outcome = engine
            .delete_entity(
                DeleteEntityArgs {
                    id: source.id.clone(),
                    expected_hash: crate::ExpectedHash::Current(related.content_hash.clone()),
                    successors: Vec::new(),
                },
                actor,
                Some(&client),
                None,
            )
            .unwrap();

        // Real write — folder backend produces a synthetic CommitId.
        assert!(
            !outcome.write_id.is_empty(),
            "write_id must be populated on a real delete"
        );
        // Zero incoming + one outgoing edge removed.
        assert_eq!(outcome.relations_removed, 1);
        // No stubs in this graph; orphan_stubs_removed is empty.
        assert!(outcome.orphan_stubs_removed.is_empty());
        // No residual-stub warning — pure clean removal.
        assert!(outcome.warnings.is_empty());
    }

    #[test]
    fn delete_entity_garbage_collects_orphaned_stubs() {
        let tmp = TempDir::new().unwrap();
        let (mut engine, source) = engine_with_seed(&tmp, "Source");
        let (actor, client) = cli_actor();
        let stub_id = crate::EntityId::new("specs", "ghost-stub");

        // Relate source → stub_id; engine creates the stub since the
        // target was absent.
        let related = engine
            .relate_entity(
                RelateEntityArgs {
                    source: source.id.clone(),
                    expected_hash: Some(source.content_hash.clone()),
                    rel_type: "USES".to_string(),
                    target: stub_id.clone(),
                    remove: false,
                    description: None,
                    dry_run: false,
                },
                actor,
                Some(&client),
                None,
            )
            .unwrap();
        assert!(engine.store().contains(&stub_id), "stub must be in store");

        // Delete `source` — its outgoing edge to `stub_id` was the
        // stub's only incoming edge, so the GC sweep drops the stub.
        let outcome = engine
            .delete_entity(
                DeleteEntityArgs {
                    id: source.id.clone(),
                    expected_hash: crate::ExpectedHash::Current(related.content_hash.clone()),
                    successors: Vec::new(),
                },
                actor,
                Some(&client),
                None,
            )
            .unwrap();

        assert_eq!(outcome.orphan_stubs_removed, vec![stub_id.clone()]);
        assert!(
            !engine.store().contains(&stub_id),
            "GC must drop the orphaned stub"
        );
    }

    /// ReadOnly-only referrer path: the entity has no Write-Mem
    /// referrers but is referenced from a ReadOnly archive. Delete
    /// removes the file and demotes the entity in-memory to a stub at
    /// the same id, preserving the incoming edges from the archive
    /// and surfacing a `RESIDUAL_STUB_FOR_READONLY_REFERRERS` warning.
    /// The post-mutation in-memory state matches what a fresh boot
    /// would produce: the parser would re-emit a stub at this id from
    /// the surviving wiki-link in the archive's markdown.
    #[test]
    fn delete_entity_demotes_to_stub_when_only_readonly_referrers_remain() {
        use crate::engine::test_helpers::{archive_mount, build_archive};
        use crate::workspace::{Mount, MountCapability, MountLifecycle, MountStorage};

        let tmp = TempDir::new().unwrap();
        let writable_dir = tmp.path().join("writable");
        std::fs::create_dir_all(&writable_dir).unwrap();
        let writer = FilesystemBackend::new(writable_dir.clone());

        // Build an archive that declares an explicit cross-mem
        // relation into the writable mem. Under the alias model
        // edges originate from `## Relationships` only — the body
        // wiki-link aliases the declared relation.
        let archive_md = "---\ntype: spec\ncreated_date: 2026-01-15\nlast_modified: 2026-04-12\nlevel: M0\n---\n# Archived Source\n\n## Identity\n\nLinks to [[specs:target]].\n\n## Purpose\n\nFixture for residual-stub demotion.\n\n## Relationships\n\n- **REFERENCES**: [[specs:target]]\n";
        let archive_path = build_archive(
            tmp.path(),
            "archive",
            &[("archived-source.md", archive_md.as_bytes())],
        );

        let folder_mount = Mount {
            mem: "specs".to_string(),
            schema: Some(crate::engine::test_helpers::pin("default")),
            storage: MountStorage::Folder {
                path: writable_dir.clone(),
            },
            capability: MountCapability::Write,
            lifecycle: MountLifecycle::Eager,
            cross_linkable: true,
            migration_target: None,
            check: None,
        };
        let archive_reader = crate::storage::ArchiveBackend::new(archive_path.clone());
        let mut engine = Engine::from_mounts(vec![
            (folder_mount, Box::new(writer) as Box<dyn MemBackend>),
            (
                archive_mount("archive", archive_path.clone()),
                Box::new(archive_reader) as Box<dyn MemBackend>,
            ),
        ])
        .unwrap();

        let (actor, client) = cli_actor();
        let target = engine
            .create_entity(
                empty_create_args("specs", "Target"),
                actor,
                Some(&client),
                None,
            )
            .unwrap();

        // Sanity: the archive's wiki-link surfaces as an incoming
        // edge on `specs--target`.
        let archived_source_id = crate::EntityId::new("archive", "archived-source");
        assert!(
            engine.store().contains(&archived_source_id),
            "archive entity must load into the store"
        );
        let incoming_pre: Vec<_> = engine
            .store()
            .incoming(&target.id)
            .iter()
            .map(|e| e.from.clone())
            .collect();
        assert!(
            incoming_pre.contains(&archived_source_id),
            "archive wiki-link must produce an incoming edge on target; got {incoming_pre:?}"
        );

        // Delete: only-ReadOnly referrer → file removed, entity
        // demoted to a stub, warning surfaces, incoming edge survives.
        let outcome = engine
            .delete_entity(
                DeleteEntityArgs {
                    id: target.id.clone(),
                    expected_hash: crate::ExpectedHash::Current(target.content_hash.clone()),
                    successors: Vec::new(),
                },
                actor,
                Some(&client),
                None,
            )
            .unwrap();

        // File is gone from the writable mem.
        assert!(!writable_dir.join(&target.file_path).exists());
        // Entity in the store is now a stub at the same id.
        let demoted = engine
            .get_entity(&target.id)
            .expect("residual stub must remain in store");
        assert!(demoted.stub, "demoted entity must be flagged as stub");
        assert!(demoted.entity_type.is_empty());
        // Typed provenance: the residual stub records its origin so
        // an agent reading via `memstead_entity` later sees the diagnostic
        // context the mutation-time warning carried.
        match &demoted.stub_kind {
            Some(crate::entity::StubKind::Residual {
                since_commit: _,
                readonly_referrers,
            }) => {
                assert_eq!(
                    readonly_referrers,
                    &vec![archived_source_id.clone()],
                    "Residual.readonly_referrers must snapshot the surviving referrers at mutation time"
                );
            }
            other => panic!("demoted stub must be tagged Residual; got {other:?}"),
        }
        // Incoming edge from archive survives.
        let incoming_post: Vec<_> = engine
            .store()
            .incoming(&target.id)
            .iter()
            .map(|e| e.from.clone())
            .collect();
        assert!(
            incoming_post.contains(&archived_source_id),
            "archive incoming edge must survive demotion"
        );
        // Warning carries the surviving referrer.
        let referrers = outcome
            .warnings
            .iter()
            .find_map(|w| match w {
                WarningHint::ResidualStubForReadOnlyReferrers { referrers, .. } => {
                    Some(referrers.clone())
                }
                _ => None,
            })
            .expect("ResidualStubForReadOnlyReferrers warning must surface");
        assert_eq!(referrers, vec![archived_source_id]);
        assert_eq!(outcome.removed_incoming.len(), 1);
    }

    // ---- Engine::relate_entity --------------------------------------
}
