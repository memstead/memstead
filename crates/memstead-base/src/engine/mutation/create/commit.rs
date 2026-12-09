//! Commit phase of a single create: stage the prepared write, land
//! the commit with the canonical `memstead: create <id>` subject,
//! append provenance, record the self-write, and apply the change to
//! the in-memory store by re-parsing the bytes that hit disk. The
//! batch path drives the same steps in [`super::batch`], staging every
//! item first and committing once per mem.

use crate::engine_fallback_type;
use crate::entity::EntityId;
use crate::entity::parser::parse_markdown;
use crate::entity::store_builder::push_entities_into_store;
use crate::ops::project_incoming;
use crate::provenance::ProvenanceKind;

use super::super::make_stub;
use super::{Actor, ClientId, CreateEntityOutcome, Engine, EngineError, PreparedCreate};

impl Engine {
    /// Stage the prepared disk write, commit it, append provenance, and
    /// apply the change to the in-memory store — the single-create tail
    /// of [`Self::create_entity`]. The batch path drives the same
    /// steps but stages every item first and commits once per mem.
    pub(super) fn commit_prepared_create(
        &mut self,
        prepared: PreparedCreate,
        actor: Actor,
        client: Option<&ClientId>,
        note: Option<&str>,
    ) -> Result<CreateEntityOutcome, EngineError> {
        // Aggregate signals: the entities a create can move are the
        // new entity itself (baseline all-`none`) and the targets of
        // its inline relations. Captured before the store mutates,
        // diffed after the push below.
        let signal_snapshot = {
            let mut candidates: Vec<&EntityId> = vec![&prepared.id];
            candidates.extend(prepared.relation_targets.iter());
            crate::ops::signals::snapshot_levels(&self.store, &self.schemas, candidates)
        };

        // 8. Write + commit through the backend. The commit subject
        //    is `memstead: create <id>` so the git-branch backend's
        //    `read_provenance` recovers the kind via the verb.
        self.stage_prepared_create(&prepared)?;
        let PreparedCreate {
            mount_idx,
            id,
            title,
            mem,
            file_path,
            markdown,
            anchors: _,
            mut warnings,
            type_guidance,
            relations_declared,
            relation_targets,
            type_def,
        } = prepared;
        let commit_subject = format!("memstead: create {id}");
        let ctx = self.commit_context(
            Some("create_entity"),
            actor,
            client.cloned(),
            note.map(String::from),
        );
        // 9. The provenance record lands with the commit. Folder writes
        //    a JSONL line; git-branch drops it (the commit object
        //    already carries the data).
        let record = self.provenance_record(ProvenanceKind::Create, &id, actor, client, note);
        let landed = self.commit_staged(mount_idx, &commit_subject, &ctx, &[record])?;
        let write_id = landed.write_id;
        warnings.extend(landed.warnings);

        // Self-write bookkeeping: jump `last_known_head` to the SHA
        // we just produced so the next read doesn't surface
        // `MEM_RELOADED` for our own commit.
        self.record_self_write(mount_idx, &write_id);
        let stamp_warnings = self.stamp_mutation_versions(mount_idx);

        // 10. Update the in-memory store via re-parse so the store
        //     mirrors the on-disk shape (content_hash, heading_spans).
        let applied = self.after_commit(mount_idx, "store_update", &mut warnings, |engine| {
            let parse_result = parse_markdown(&markdown, &file_path, type_def.as_ref(), &mem)
                .map_err(|e| EngineError::ParseAfterWrite(e.to_string()))?;
            let content_hash = parse_result.entity.content_hash.clone();

            // Extract `created_date` from the parsed entity's metadata
            // before pushing into the store (after push, the entity is
            // borrowed by the store and re-fetching costs a lookup).
            // The default schema's auto-timestamp fills `created_date`
            // with today's ISO date; the field is empty for schemas
            // that don't declare it.
            let created_date = created_date_of(&parse_result.entity);

            let fallback = engine_fallback_type();
            push_entities_into_store(
                &mut engine.store,
                vec![parse_result],
                fallback.as_ref(),
                None,
            );
            crate::entity::store_builder::remap_alias_target_edge_sources(
                &mut engine.store,
                &engine.schemas,
            );

            // Materialise stubs for any inline-relation targets that
            // weren't already in the store. Mirrors the relate path's
            // ensure_target — full's create relies on the
            // loader stubbing unresolved targets, but the unified
            // store doesn't auto-stub on push, so the engine does it
            // explicitly. Skipped when no relations were declared
            // (the args.relations vec is empty).
            for target in &relation_targets {
                if !engine.store.contains(target) {
                    let kind = super::super::deferred_verified_stub_kind(engine, target)?;
                    engine.store.upsert(target.clone(), make_stub(target, kind));
                }
            }
            Ok((content_hash, created_date))
        });
        // A failed store update reloaded the mem from storage, where
        // the write is; the receipt reads from that view.
        let (content_hash, created_date) = applied.unwrap_or_else(|| {
            self.store
                .get(&id)
                .map(|e| (e.content_hash.clone(), created_date_of(e)))
                .unwrap_or_default()
        });

        self.invalidate_communities();
        // Incremental: the new entity is the whole
        // touched set — its stub targets are never indexed.
        self.maintain_search_indexes(std::slice::from_ref(&id));

        // Stub-adoption visibility: project the incoming edges that
        // survived the upsert. Empty for a fresh create; populated
        // when a pre-existing stub at this id had referrers.
        let incoming = project_incoming(self.store.incoming(&id));
        let incoming_count = (!incoming.is_empty()).then_some(incoming.len());

        // Signal crossings — out-of-band beside the success payload,
        // never error-shaped.
        warnings.extend(stamp_warnings);
        warnings.extend(crate::ops::signals::crossing_warnings(
            &self.store,
            &self.schemas,
            &signal_snapshot,
        ));
        // How full the mem stands after this write, where its schema
        // declares bounds: the writer learns it before it writes again.
        // An edge the write adds touches both its ends.
        let mut touched = vec![id.clone()];
        touched.extend(
            self.store
                .outgoing(&id)
                .iter()
                .map(|e| e.target.clone())
                .filter(|target| target.mem() == id.mem()),
        );
        warnings.extend(crate::ops::bounds::approaching_warnings(
            &self.store,
            &self.schemas,
            &touched,
        ));

        // `require_notes` provenance nudge — single engine-level
        // enforcement point (see `Engine::note_missing_warning`). Only
        // reached on the real-write path (commit landed); the dry-run
        // early return above never demands a note.
        if let Some(w) = self.note_missing_warning("create_entity", note) {
            warnings.push(w);
        }

        Ok(CreateEntityOutcome {
            id,
            title,
            mem,
            file_path,
            content_hash,
            write_id,
            created_date,
            warnings,
            type_guidance,
            incoming_count,
            incoming,
            relations_declared,
        })
    }
}

/// `created_date` as the frontmatter renders it; empty for a schema
/// that does not declare the field.
fn created_date_of(entity: &crate::entity::Entity) -> String {
    entity
        .metadata
        .get("created_date")
        .map(|v| v.to_frontmatter_string())
        .unwrap_or_default()
}
