//! The refusal at a declared limit.
//!
//! A schema may give a bound a `limit`. A write that would leave the
//! measured value above the limit, and higher than it stood before, is
//! refused with `BOUND_EXCEEDED` before anything is staged. A write that
//! lowers a value or keeps it passes however far above the limit the mem
//! stands: a full mem can be worked on and worked down, and a schema
//! switch to a lower limit locks nobody out.
//!
//! The judgement reads two stores: the one the write found and the one
//! it would leave. The second is the first with the write's files parsed
//! and pushed in exactly as the commit's store update does it, so the
//! value a refusal names is the value the surfaces would have shown
//! after the write. Every route that writes entity content asks here
//! once, with all it would write: a batch and a merge are judged on
//! their net effect. A verb takes its mem's write lock and reloads the
//! mem before it prepares, so the value is judged on current truth.
//!
//! Loading, pulling, fetching, installing and a schema switch never ask:
//! a mem that stands above a limit loads and reads, and the surfaces
//! report it as over its limit.

use crate::engine_fallback_type;
use crate::entity::EntityId;
use crate::entity::parser::parse_markdown;
use crate::entity::store_builder::{push_entities_into_store, remap_alias_target_edge_sources};
use crate::ops::bounds::{Exceeded, declares_a_limit, growth_past_a_limit};
use crate::store::Store;

use crate::engine::{Engine, EngineError};

/// One entity file a write would leave: the bytes about to be staged.
pub(in crate::engine) struct Prospective<'a> {
    pub(in crate::engine) mem: &'a str,
    pub(in crate::engine) file_path: &'a str,
    pub(in crate::engine) markdown: &'a str,
    pub(in crate::engine) type_def: &'a memstead_schema::TypeDefinition,
}

impl Engine {
    /// Refuse `writes` (and the removal of `removed`) when together they
    /// would push a bound of a mem they touch past its limit. `before` is
    /// the store as the write found it: `None` for a single write, which
    /// found the engine's own; the snapshot taken at the start for a
    /// batch or a merge. A mem whose schema declares no limit is not
    /// looked at.
    ///
    /// A refusal names its exits from what the engine knows of every
    /// mem: before it does, the mems not loaded yet are loaded, since an
    /// entity cited from one of them cannot leave and a delete would
    /// load them to find that out.
    pub(in crate::engine) fn refuse_growth_past_a_limit(
        &mut self,
        before: Option<&Store>,
        writes: &[Prospective<'_>],
        removed: &[EntityId],
    ) -> Result<(), EngineError> {
        let judged = self.judge_growth(before.unwrap_or(&self.store), writes, removed)?;
        let Some((mut passed, names, after, written)) = judged else {
            return Ok(());
        };
        self.ensure_mems_loaded(None);
        // Every limit the write would pass is named, the first as the
        // refusal's own and the others beside it: a writer who is told
        // of one alone makes room for it, sends the write again and is
        // refused for the next, which that room may not help.
        for exceeded in &mut passed {
            self.keep_the_exits_the_engine_takes(
                before.unwrap_or(&self.store),
                &after,
                exceeded,
                &names,
                &written,
            );
        }
        let first = passed.remove(0);
        Err(bound_exceeded(first, passed))
    }

    /// The bounds the write would push past their limits (never empty:
    /// the bounds over the mem and its types before an entity's own),
    /// with the names of the mem's branch, the store the write would
    /// leave and the entities it writes; `None` where it pushes none.
    #[allow(clippy::type_complexity)]
    fn judge_growth(
        &self,
        before: &Store,
        writes: &[Prospective<'_>],
        removed: &[EntityId],
    ) -> Result<Option<(Vec<Exceeded>, Vec<String>, Store, Vec<EntityId>)>, EngineError> {
        // One branch may be mounted under more than one name, and a
        // token figure counts the ids a mount renders under its own
        // name. A write through one name is therefore judged under every
        // writable name of its branch: the limit holds for the mem,
        // whichever name addresses it.
        let names_of = |mem: &str| -> Vec<String> {
            self.mount_names_of_the_branch(mem)
                .into_iter()
                .filter(|name| {
                    name == mem
                        || self.mounts.iter().any(|m| {
                            m.mount.mem == *name
                                && !m.deferred
                                && m.mount.capability == crate::workspace::MountCapability::Write
                        })
                })
                .collect()
        };
        let mut mems: Vec<String> = Vec::new();
        for mem in writes
            .iter()
            .map(|w| w.mem)
            .chain(removed.iter().map(|id| id.mem()))
        {
            for name in names_of(mem) {
                if !mems.contains(&name)
                    && self
                        .schemas
                        .get(name.as_str())
                        .is_some_and(|schema| declares_a_limit(schema))
                {
                    mems.push(name);
                }
            }
        }
        if mems.is_empty() {
            return Ok(None);
        }

        let mut after = before.clone();
        let mut gone: Vec<EntityId> = Vec::new();
        for id in removed {
            for name in names_of(id.mem()) {
                let under = EntityId::new(&name, id.path());
                after.remove(&under);
                gone.push(under);
            }
        }
        let fallback = engine_fallback_type();
        let mut written: Vec<EntityId> = Vec::new();
        for write in writes {
            // The file as each name of the branch reads it.
            for name in names_of(write.mem) {
                let parsed = parse_markdown(write.markdown, write.file_path, write.type_def, &name)
                    .map_err(|e| EngineError::ParseAfterWrite(e.to_string()))?;
                written.push(parsed.entity.id.clone());
                push_entities_into_store(&mut after, vec![parsed], fallback.as_ref(), None);
            }
        }
        remap_alias_target_edge_sources(&mut after, &self.schemas);

        for mem in &mems {
            let Some(schema) = self.schemas.get(mem.as_str()) else {
                continue;
            };
            // The entities whose own bounds the write can have moved:
            // each one written, and the other end of every edge it has
            // or had, since an edge counts on both its ends.
            let mut touched: Vec<EntityId> = Vec::new();
            let mut touch = |id: &EntityId| {
                if id.mem() == mem && !touched.contains(id) {
                    touched.push(id.clone());
                }
            };
            for id in written.iter().chain(gone.iter()) {
                touch(id);
                for store in [before, &after] {
                    for edge in store.outgoing(id) {
                        touch(&edge.target);
                    }
                    for edge in store.incoming(id) {
                        touch(&edge.from);
                    }
                }
            }
            let passed = growth_past_a_limit(before, &after, schema, mem, &touched);
            if !passed.is_empty() {
                let names = names_of(mem);
                return Ok(Some((passed, names, after, written)));
            }
        }
        Ok(None)
    }
}

impl Engine {
    /// Narrow the exits of a refusal to those the engine would itself
    /// take, where that takes more than the one mem's readings: the
    /// split of an entity needs room under every name the branch is
    /// mounted under, since each is judged; and the removal of entities
    /// needs one entity of the bound's scope that can leave by a write
    /// of its own, which a cited entity cannot unless its type's burial
    /// policy lets it.
    fn keep_the_exits_the_engine_takes(
        &self,
        before: &Store,
        after: &Store,
        exceeded: &mut Exceeded,
        names: &[String],
        written: &[EntityId],
    ) {
        use crate::ops::bounds::{EXIT_REMOVE_ENTITIES, EXIT_SPLIT_ENTITY, a_second_entity_fits};
        if exceeded.exits.contains(&EXIT_SPLIT_ENTITY)
            && let Some(entity) = exceeded.reading.entity.clone()
        {
            let fits_everywhere = names.iter().all(|name| {
                let under = EntityId::new(name, entity.path());
                let (Some(schema), Some(there)) =
                    (self.schemas.get(name.as_str()), after.get(&under))
                else {
                    return true;
                };
                a_second_entity_fits(after, schema, name, there)
            });
            if !fits_everywhere {
                exceeded.exits.retain(|exit| *exit != EXIT_SPLIT_ENTITY);
            }
        }
        if exceeded.exits.contains(&EXIT_REMOVE_ENTITIES) {
            let mem = exceeded.reading.mem.as_str();
            let of_type = exceeded.reading.entity_type.as_deref();
            let one_can_leave = before
                .all_entities()
                .filter(|e| !e.stub && e.mem == mem && of_type.is_none_or(|t| e.entity_type == t))
                // Not the entities the refused write itself writes: one
                // that left could not take the write any more.
                .filter(|e| !written.contains(&e.id))
                .any(|e| {
                    !self.classify_delete_referrers(&e.id).is_cited()
                        || self.cited_burial_verdict(e).buries()
                });
            if !one_can_leave {
                exceeded.exits.retain(|exit| *exit != EXIT_REMOVE_ENTITIES);
            }
        }
    }
}

/// What a refusal says where it can name no exit: why, and what opens
/// one.
fn no_exit_by_a_single_write(kind: &str) -> &'static str {
    match kind {
        "edge_count" => {
            "none by a single relate: the schema requires as many of these edges as it allows; \
             one relate list that removes an edge and adds its replacement moves it in one \
             write (`memstead batch-relate`, or `memstead_relate` with both entries)"
        }
        _ => {
            "none by a single write: every entity the bound counts is cited by another, and \
             a cited entity does not leave; remove a citation first, then the entity"
        }
    }
}

/// The refusal for one bound a write would push past its limit. The
/// details are built once and the message is worded from them, so the
/// two cannot name different values.
fn bound_exceeded(exceeded: Exceeded, others: Vec<Exceeded>) -> EngineError {
    let mut details = exceeded.to_json();
    // The further limits the same write would pass, each in the shape
    // of the refusal's own details. Absent where there is none, so a
    // refusal at one limit reads as it always did.
    let also = if others.is_empty() {
        String::new()
    } else {
        details["also"] = serde_json::Value::Array(others.iter().map(Exceeded::to_json).collect());
        format!(
            " The write would pass {} more as well ({}): `details.also` lists each with its \
             own ways out, so read them together before making room",
            match others.len() {
                1 => "one limit".to_string(),
                n => format!("{n} limits"),
            },
            others
                .iter()
                .map(Exceeded::about)
                .collect::<Vec<_>>()
                .join("; ")
        )
    };
    let shown = |key: &str| -> Option<String> {
        details
            .get(key)
            .filter(|v| !v.is_null())
            .map(|v| v.to_string())
    };
    let exits: Vec<&str> = details["exits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e.as_str())
        .collect();
    EngineError::BoundExceeded {
        about: exceeded.about(),
        limit: shown("limit").unwrap_or_default(),
        value_after: shown("value_after").unwrap_or_default(),
        was: shown("value_before")
            .map(|before| format!(" (it stands at {before})"))
            .unwrap_or_default(),
        exits: if exits.is_empty() {
            // The engine names no exit it would itself refuse.
            no_exit_by_a_single_write(&exceeded.reading.kind).to_string()
        } else {
            exits.join(", ")
        },
        also,
        details,
    }
}

impl crate::engine::mutation::create::PreparedCreate {
    /// The file this create would leave.
    pub(in crate::engine) fn prospective(&self) -> Prospective<'_> {
        Prospective {
            mem: &self.mem,
            file_path: &self.file_path,
            markdown: &self.markdown,
            type_def: self.type_def.as_ref(),
        }
    }
}

impl crate::engine::mutation::update::PreparedUpdate {
    /// The file this update would leave.
    pub(in crate::engine) fn prospective(&self) -> Prospective<'_> {
        Prospective {
            mem: &self.mem,
            file_path: &self.file_path,
            markdown: &self.markdown,
            type_def: self.type_def.as_ref(),
        }
    }
}
