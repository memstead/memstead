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
            "body": self.body.as_wire(),
        })
    }

    /// Mark a rendered entity as buried on the text channel: a
    /// `_buried` line in the frontmatter, directly under `_hash`, so a
    /// reader that trusts the frontmatter and nothing else has the fact
    /// before the first sentence of content, and the notice at the end.
    pub fn mark_markdown(&self, md: &mut String, mem: &str) {
        let line = format!(
            "_buried: {}\n_buried_body: {}\n_buried_last_write: {}\n",
            self.record.buried_at,
            self.body.as_wire(),
            self.record.last_write
        );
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
        let successors = if self.successors.is_empty() {
            String::new()
        } else {
            format!(
                " Carried on by: {}.",
                self.successors
                    .iter()
                    .map(|s| format!("`{s}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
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
        Some(EntityView {
            entity,
            buried: Some(BuriedView {
                record: record.clone(),
                body,
                successors: record
                    .successors
                    .iter()
                    .map(|slug| EntityId::new(id.mem(), slug))
                    .collect(),
            }),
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
