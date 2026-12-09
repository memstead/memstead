//! Reads into the buried layer: an entity that left the front, read
//! back from history by the id it had ([`crate::burial`]).

use super::*;

use crate::burial::{BurialRecord, BuriedBody};

/// The buried half of an [`EntityView`]: the record, and how the body
/// came back.
#[derive(Debug, Clone)]
pub struct BuriedView {
    pub record: BurialRecord,
    pub body: BuriedBody,
    /// The record's successors as entity ids of the mem (the record
    /// keeps slugs).
    pub successors: Vec<EntityId>,
    /// The live entities the successors lead to: a live successor
    /// itself, and for one that was buried in turn the live entities
    /// its own successors lead to
    /// ([`crate::burial::BurialSidecar::successor_line`]).
    pub live_end: Vec<EntityId>,
    /// The buried entities the line of successors stops at: named as a
    /// successor, buried, and naming none of their own. With an empty
    /// `live_end` the line ends buried.
    pub ends_buried: Vec<EntityId>,
}

impl BuriedView {
    /// The `_buried` block of an entity read. One shape on every surface.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "buried_at": self.record.buried_at,
            "note": self.record.note,
            "identity": self.record.identity,
            "last_write": self.record.last_write,
            "successors": self.successors,
            "live_end": self.live_end,
            "ends_buried": self.ends_buried,
            "body": self.body.as_wire(),
        })
    }

    /// Mark a rendered entity as buried on the text channel: a
    /// `_buried` line in the frontmatter, directly under `_hash`, so a
    /// reader that trusts the frontmatter and nothing else has the fact
    /// before the first sentence of content, and the notice at the end.
    pub fn mark_markdown(&self, md: &mut String, mem: &str) {
        let mut line = format!(
            "_buried: {}\n_buried_body: {}\n_buried_last_write: {}\n",
            self.record.buried_at,
            self.body.as_wire(),
            self.record.last_write
        );
        // Where the record names successors, where they lead stands
        // beside the fact of the burial: an empty `_buried_live_end`
        // says that none of them is live.
        if !self.successors.is_empty() {
            let ids = |ids: &[EntityId]| {
                ids.iter()
                    .map(|id| id.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            line.push_str(&format!(
                "_buried_successors: [{}]\n_buried_live_end: [{}]\n",
                ids(&self.successors),
                ids(&self.live_end)
            ));
        }
        let at = md
            .find("\n_hash: ")
            .and_then(|start| md[start + 1..].find('\n').map(|end| start + 1 + end + 1));
        match at {
            Some(at) => md.insert_str(at, &line),
            None => md.insert_str(0, &line),
        }
        if !md.ends_with('\n') {
            md.push('\n');
        }
        md.push('\n');
        md.push_str(&self.notice(mem));
    }

    /// One sentence for the text channel, saying what the reader is
    /// looking at and how the entity comes back.
    pub fn notice(&self, mem: &str) -> String {
        let what = match self.body {
            BuriedBody::Read => {
                "What is shown is its last body, read from the mem's history at the write named \
                 in `_buried_last_write`, not a live entity."
            }
            BuriedBody::NotCarried => {
                "This storage carries the record and no history behind it, so the body is not \
                 shown."
            }
            BuriedBody::Unreachable => {
                "The write its record names is no longer in the mem's history, so the body is \
                 not shown."
            }
            BuriedBody::Unparseable => {
                "The bytes its record names do not parse as an entity, so the body is not shown."
            }
        };
        let note = match &self.record.note {
            Some(n) => format!(" Note: \"{n}\"."),
            None => String::new(),
        };
        let successors = self.successors_sentence();
        // The way back is a create onto the id, where the mem can be
        // written. An installed archive cannot, so it is not offered.
        let way_back = match self.body {
            BuriedBody::NotCarried => "",
            _ => {
                " It takes no update, rename, retype or outgoing edge; to bring it back, create \
                 it again under the same title."
            }
        };
        format!(
            "> **BURIED**: this entity left the front of mem `{mem}` on {}.{note}{successors} \
             {what}{way_back}\n",
            self.record.buried_at
        )
    }
}

impl BuriedView {
    /// What the notice says of the successors: who was named, and,
    /// where one of them was buried in turn, where the line leads.
    /// Empty when the record names none.
    fn successors_sentence(&self) -> String {
        if self.successors.is_empty() {
            return String::new();
        }
        let list = |ids: &[EntityId]| {
            ids.iter()
                .map(|s| format!("`{s}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut sentence = format!(" Carried on by: {}.", list(&self.successors));
        // Every named successor is live: it is its own end, and the
        // sentence above has said all there is.
        if self.live_end == self.successors {
            return sentence;
        }
        if self.live_end.is_empty() {
            sentence.push_str(&format!(
                " None of them is live now: the line of successors ends buried, at {}.",
                list(&self.ends_buried)
            ));
        } else {
            sentence.push_str(&format!(
                " The line of successors leads to the live end {}.",
                list(&self.live_end)
            ));
            if !self.ends_buried.is_empty() {
                sentence.push_str(&format!(
                    " One branch of it ends buried, at {}.",
                    list(&self.ends_buried)
                ));
            }
        }
        sentence
    }
}

/// What a read of one entity id returns: the entity, and for a buried
/// one its record and the standing of its body.
#[derive(Debug, Clone)]
pub struct EntityView {
    pub entity: Entity,
    /// `Some` exactly when the id names a buried entity. `entity` is
    /// then rebuilt from history (or, where the body could not be read,
    /// a body-less skeleton from the record) and is no member of the
    /// store.
    pub buried: Option<BuriedView>,
}

impl Engine {
    /// The read behind every entity-read surface: a live entity as the
    /// store holds it, a buried one from history, a stub as a stub, and
    /// `None` for an id that names nothing.
    ///
    /// A buried id is answered from the mem's burial record: the body is
    /// fetched as of the write the record names and parsed under the
    /// mem's current schema. Nothing is validated, since this is a read
    /// of what was, and nothing enters the store. Where the body cannot
    /// be produced the view still answers, with the record's title and
    /// type on an empty body and [`BuriedView::body`] saying why.
    pub fn entity_view(&self, id: &EntityId) -> Option<EntityView> {
        let stored = self.store.get(id);
        if let Some(entity) = stored
            && !entity.stub
        {
            return Some(EntityView {
                entity: entity.clone(),
                buried: None,
            });
        }
        let Some(record) = self.store.burial(id) else {
            return stored.map(|entity| EntityView {
                entity: entity.clone(),
                buried: None,
            });
        };
        let (entity, body) = self.read_buried_body(id, record);
        let ids = |slugs: &[String]| -> Vec<EntityId> {
            slugs
                .iter()
                .map(|slug| EntityId::new(id.mem(), slug))
                .collect()
        };
        let line = self.store.successor_line(id);
        Some(EntityView {
            entity,
            buried: Some(BuriedView {
                record: record.clone(),
                body,
                successors: ids(&record.successors),
                live_end: ids(&line.live_end),
                ends_buried: ids(&line.ends_buried),
            }),
        })
    }

    /// The successors a delete of `id` named, as the slugs its burial
    /// record keeps: each a live entity of the same mem, other than
    /// the entity itself, in the order named and without repeats. A
    /// bare slug is read as a slug of the entity's own mem, and an id
    /// under another name this workspace mounts the same branch under
    /// names the same mem.
    ///
    /// Refuses [`EngineError::InvalidSuccessor`] naming every successor
    /// that cannot be recorded, each with its reason. Where the delete
    /// would bury nothing (the mem's storage keeps one state, or `id`
    /// is a stub) there is no record to stand on, and every named
    /// successor is refused for that. Pure read: the delete and its
    /// preview take the same answer from it.
    pub fn successors_for_burial(
        &self,
        id: &EntityId,
        named: &[EntityId],
    ) -> Result<Vec<String>, EngineError> {
        use crate::burial::successor_reason as reason;
        if named.is_empty() {
            return Ok(Vec::new());
        }
        let buries = self.delete_would_bury(id);
        let names = self.mount_names_of_the_branch(id.mem());
        let mut slugs: Vec<String> = Vec::new();
        let mut refused: Vec<crate::burial::SuccessorRefusal> = Vec::new();
        for successor in named {
            let slug = if successor.mem().is_empty() {
                successor.0.as_str()
            } else {
                successor.path()
            };
            let here = EntityId::new(id.mem(), slug);
            let why = if !buries {
                Some(reason::NOTHING_BURIED)
            } else if !successor.mem().is_empty() && !names.iter().any(|n| n == successor.mem()) {
                Some(reason::OTHER_MEM)
            } else if slug == id.path() {
                Some(reason::SELF)
            } else if self.store.get(&here).is_some_and(|e| !e.stub) {
                None
            } else if self.store.is_buried(&here) {
                Some(reason::BURIED)
            } else {
                Some(reason::NOT_FOUND)
            };
            match why {
                Some(reason) => {
                    if !refused.iter().any(|r| r.successor == successor.0) {
                        refused.push(crate::burial::SuccessorRefusal {
                            successor: successor.0.clone(),
                            reason,
                        });
                    }
                }
                None => {
                    if !slugs.iter().any(|s| s == slug) {
                        slugs.push(slug.to_string());
                    }
                }
            }
        }
        if refused.is_empty() {
            return Ok(slugs);
        }
        let shown = refused
            .iter()
            .map(|r| format!("`{}` ({})", r.successor, r.reason))
            .collect::<Vec<_>>()
            .join(", ");
        Err(EngineError::InvalidSuccessor {
            id: id.to_string(),
            refused,
            shown,
        })
    }

    /// The buried entities `entity` points at, by id, in id order and
    /// without repeats: the targets of its relationships at which a
    /// burial record stands and no live entity does.
    pub fn buried_targets_of(&self, entity: &Entity) -> Vec<String> {
        let mut targets: Vec<String> = entity
            .relationships
            .iter()
            .map(|r| &r.target)
            .filter(|target| self.buried_refusal(target).is_some())
            .map(|target| target.to_string())
            .collect();
        targets.sort();
        targets.dedup();
        targets
    }

    /// Whether a delete of `id` would bury it: the entity is a real one
    /// and its mem's storage keeps history. `false` where the delete
    /// would be final (a mem that holds one state) and for a stub or an
    /// id that names nothing. What a delete preview says beside its
    /// verdict, from the same test the delete itself applies.
    pub fn delete_would_bury(&self, id: &EntityId) -> bool {
        self.store.get(id).is_some_and(|e| !e.stub)
            && self
                .mounts
                .iter()
                .find(|m| m.mount.mem == id.mem())
                .is_some_and(|m| m.backend.keeps_history())
    }

    /// The burial record at `id`, if the entity is buried.
    pub fn burial(&self, id: &EntityId) -> Option<&BurialRecord> {
        self.store.burial(id)
    }

    fn read_buried_body(&self, id: &EntityId, record: &BurialRecord) -> (Entity, BuriedBody) {
        let skeleton = |body: BuriedBody| {
            (
                Entity {
                    id: id.clone(),
                    title: record.title.clone(),
                    entity_type: record.entity_type.clone(),
                    mem: id.mem().to_string(),
                    file_path: record.file_path.clone(),
                    metadata: indexmap::IndexMap::new(),
                    sections: indexmap::IndexMap::new(),
                    relationships: Vec::new(),
                    content_hash: String::new(),
                    stub: false,
                    stub_kind: None,
                    heading_spans: HashMap::new(),
                    raw_section_headings: Vec::new(),
                },
                body,
            )
        };
        let Some(mount) = self.mounts.iter().find(|m| m.mount.mem == id.mem()) else {
            return skeleton(BuriedBody::Unreachable);
        };
        if !mount.backend.keeps_history() {
            return skeleton(BuriedBody::NotCarried);
        }
        let bytes = match mount
            .backend
            .read_entity_at(&record.last_write, Path::new(&record.file_path))
        {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return skeleton(BuriedBody::Unreachable),
            Err(e) => {
                tracing::warn!(id = id.as_ref(), error = %e, "buried body could not be read");
                return skeleton(BuriedBody::Unreachable);
            }
        };
        let (Ok(content), Some(schema)) = (String::from_utf8(bytes), self.schemas.get(id.mem()))
        else {
            return skeleton(BuriedBody::Unparseable);
        };
        let parsed = crate::entity::loader::parse_entries(
            vec![crate::entity::source::SourceEntry {
                relative_path: record.file_path.clone(),
                source_path: PathBuf::from(&record.file_path),
                content,
            }],
            Vec::new(),
            id.mem(),
            schema.as_ref(),
        );
        match parsed.entities.into_iter().next() {
            Some(result) if result.entity.id == *id => {
                let mut entity = result.entity;
                entity.file_path = record.file_path.clone();
                (entity, BuriedBody::Read)
            }
            _ => skeleton(BuriedBody::Unparseable),
        }
    }
}
