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
    /// the store as the write found it: the engine's own for a single
    /// write, the snapshot taken at the start for a batch or a merge.
    /// A mem whose schema declares no limit is not looked at.
    pub(in crate::engine) fn refuse_growth_past_a_limit(
        &self,
        before: &Store,
        writes: &[Prospective<'_>],
        removed: &[EntityId],
    ) -> Result<(), EngineError> {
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
            return Ok(());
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
            if let Some(first) = growth_past_a_limit(before, &after, schema, mem, &touched)
                .into_iter()
                .next()
            {
                return Err(bound_exceeded(first));
            }
        }
        Ok(())
    }
}

/// The refusal for one bound a write would push past its limit.
fn bound_exceeded(exceeded: Exceeded) -> EngineError {
    EngineError::BoundExceeded {
        about: exceeded.about(),
        limit: exceeded
            .reading
            .limit
            .map(Exceeded::shown)
            .unwrap_or_default(),
        value_after: Exceeded::shown(exceeded.reading.value),
        was: exceeded
            .before
            .map(|before| format!(" (it stands at {})", Exceeded::shown(before)))
            .unwrap_or_default(),
        exits: if exceeded.exits.is_empty() {
            // Reached where a blocking `required_outgoing` holds every
            // counted edge in place: the engine names no exit it would
            // itself refuse.
            "none by a single write: the schema requires as many of these edges as it allows; \
             on a mem-repo one batch that removes an edge and adds one lands"
                .to_string()
        } else {
            exceeded.exits.join(", ")
        },
        details: exceeded.to_json(),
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
