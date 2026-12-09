//! Burial records: what an entity leaves behind when it leaves the front.
//!
//! A mem has a front (the entities its branch tip holds, which every read,
//! search and count works on) and a depth (what its history holds). On a
//! mem whose storage keeps history, deleting an entity does not destroy
//! it: the body stays in the commit before the delete. What was missing
//! was an address. The burial record is that address: one row per buried
//! entity, written in the SAME commit as the delete, naming the commit
//! that last held the body.
//!
//! Records are engine-owned sidecar state under [`BURIAL_SHARD_DIR`]
//! (`.memstead/burials/`), the anchors-sidecar precedent: staged
//! through the backend's normal entity-path write so the row rides the
//! commit that removes the file, filtered from entity listings by the
//! `.memstead/` rule, and outside every entity's `_hash` by construction.
//!
//! The records are spread over up to 256 small documents, one per
//! shard of the slug's hash ([`shard_path`]), because they only ever
//! accumulate: a mem that is kept within a bound buries as long as it
//! lives. One document for all of them would be rewritten whole by
//! every delete, and the store would keep every one of those rewrites.
//! With shards a delete rewrites one small document. A sealed archive,
//! which is written once, carries them as the single member
//! [`BURIAL_SIDECAR_PATH`].
//!
//! A record never holds a body. Loading a mem reads the sidecar (ids,
//! titles, one-line summaries) and nothing of what the records point at;
//! the body is fetched on demand, from history, by the read that asks
//! for it ([`crate::Engine::entity_view`]).
//!
//! A mem without history (a folder mem, an in-memory mem) writes no
//! record: its delete is final, and says so. An archive seals a reduced
//! record (title, type, when it was buried) for each buried entity a
//! live one still cites and nothing of the others, so an installed mem
//! still resolves an edge to a buried entity and says that the body is
//! not carried.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The single member a sealed archive carries the records as, beside
/// the anchors member under the `.memstead/` prefix. A live mem keeps
/// them in shards instead ([`BURIAL_SHARD_DIR`]).
pub const BURIAL_SIDECAR_PATH: &str = ".memstead/burials.json";

/// The folder a live mem keeps its burial shards in, under the
/// `.memstead/` prefix every backend filters from entity listings.
pub const BURIAL_SHARD_DIR: &str = ".memstead/burials";

/// The mem-relative path of the shard that holds `slug`'s record: the
/// first byte of the slug's SHA-256, as two hex digits. A function of
/// the slug alone, so a record is found without reading any other
/// shard, and stable across engines and platforms.
pub fn shard_path(slug: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(slug.as_bytes());
    format!("{BURIAL_SHARD_DIR}/{:02x}.json", digest[0])
}

/// Longest one-line summary a record keeps, in characters.
pub const BURIAL_SUMMARY_MAX_CHARS: usize = 240;

/// One buried entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BurialRecord {
    /// The display title the entity carried.
    pub title: String,
    /// Its entity type at burial.
    pub entity_type: String,
    /// One line of its lead section, capped at
    /// [`BURIAL_SUMMARY_MAX_CHARS`]. What a search over the buried layer
    /// matches beside title and type; never the body.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    /// The mem-relative path the body lived at.
    pub file_path: String,
    /// The write that last held the body: the branch tip before the
    /// delete commit. The buried read fetches `file_path` as of this
    /// write.
    pub last_write: String,
    /// When the entity was buried (second-granularity ISO, the engine's
    /// mutation clock).
    pub buried_at: String,
    /// The caller's note on the delete, verbatim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The caller-declared identity on the delete, when one was declared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// Entities named as carrying this one's substance on, by slug:
    /// entities of the same mem. Empty when none was named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub successors: Vec<String>,
}

/// The sidecar document: records keyed by the entity's slug, the part
/// of its id after the mem. The mem is the sidecar's own, so the key
/// needs no prefix, and a mem that is renamed or published under
/// another name carries its records unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BurialSidecar {
    #[serde(default = "default_version")]
    pub version: u32,
    /// entity slug → its burial record.
    #[serde(default)]
    pub buried: BTreeMap<String, BurialRecord>,
}

fn default_version() -> u32 {
    1
}

impl Default for BurialSidecar {
    fn default() -> Self {
        Self {
            version: default_version(),
            buried: BTreeMap::new(),
        }
    }
}

impl BurialRecord {
    /// The record as a sealed archive carries it: the title, the type,
    /// when the entity was buried and `live_end`, the live entities its
    /// successors lead to, and nothing else.
    ///
    /// An archive leaves its author's hands. The summary is text of the
    /// body the author removed, the note and the identity are the
    /// author's own words and name, and the write and the path point
    /// into a history the archive does not carry. What stays is what a
    /// reader of the archive already sees from the live entity that
    /// cites this one: that it existed, under which title and type.
    /// The live end is kept because it names entities the archive
    /// carries anyway, and on an installed mem, which shows no body of
    /// a buried entity, it is the one way on from an edge that ends at
    /// one. A successor that was buried in turn is not named: only the
    /// live entities its line leads to are.
    pub fn sealed(&self, live_end: Vec<String>) -> Self {
        Self {
            title: self.title.clone(),
            entity_type: self.entity_type.clone(),
            summary: String::new(),
            file_path: String::new(),
            last_write: String::new(),
            buried_at: self.buried_at.clone(),
            note: None,
            identity: None,
            successors: live_end,
        }
    }
}

/// Where the successors named on a burial record lead: the live
/// entities at the end of the line, and the buried ones it stops at.
/// Slugs of one mem, in the order the line reaches them, without
/// repeats.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SuccessorLine {
    /// The live entities the line ends at. A successor that is live is
    /// its own end; one that was buried in turn is followed through the
    /// successors its own record names.
    pub live_end: Vec<String>,
    /// The buried entities the line stops at: each was named as a
    /// successor (of the entity read or further down the line), is
    /// buried itself and names no successor of its own.
    pub ends_buried: Vec<String>,
}

/// Why a successor named on a delete cannot stand on the burial
/// record. The closed vocabulary of `details.refused[].reason` on
/// `INVALID_SUCCESSOR`.
pub mod successor_reason {
    /// No entity is written at the id (nothing, or a stub).
    pub const NOT_FOUND: &str = "not_found";
    /// The id names a buried entity.
    pub const BURIED: &str = "buried";
    /// The id lies in another mem than the entity being deleted.
    pub const OTHER_MEM: &str = "other_mem";
    /// The id is the entity being deleted.
    pub const SELF: &str = "self";
    /// The delete buries nothing (a mem whose storage keeps one state,
    /// or a stub), so there is no record a successor could stand on.
    pub const NOTHING_BURIED: &str = "nothing_buried";
}

/// One successor a delete named and the engine refused, with the
/// reason ([`successor_reason`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SuccessorRefusal {
    pub successor: String,
    pub reason: &'static str,
}

impl BurialSidecar {
    /// The document a sealed archive carries of these records: one
    /// reduced record ([`BurialRecord::sealed`]) for each buried entity
    /// that `is_cited` (a live entity of the mem still points at it),
    /// and none for the rest. A buried entity nothing cites is no part
    /// of what the archive publishes: deleting an entity and then
    /// publishing the mem publishes nothing of it.
    pub fn sealed_for_archive(
        &self,
        is_cited: impl Fn(&str) -> bool,
        is_live: impl Fn(&str) -> bool,
    ) -> Self {
        Self {
            version: self.version,
            buried: self
                .buried
                .iter()
                .filter(|(slug, _)| is_cited(slug))
                .map(|(slug, record)| {
                    (
                        slug.clone(),
                        record.sealed(self.successor_line(slug, &is_live).live_end),
                    )
                })
                .collect(),
        }
    }

    /// Follow the successors named on `slug`'s record to where they
    /// lead ([`SuccessorLine`]). `is_live` says whether a slug names a
    /// live entity of the mem. A slug is visited once, so a line that
    /// came back on itself would end; the engine writes none (a
    /// successor is live when it is named, and a restore drops the
    /// record of the entity it brings back).
    pub fn successor_line(&self, slug: &str, is_live: impl Fn(&str) -> bool) -> SuccessorLine {
        let mut line = SuccessorLine::default();
        let Some(record) = self.buried.get(slug) else {
            return line;
        };
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::from([slug]);
        let mut queue: std::collections::VecDeque<&str> =
            record.successors.iter().map(String::as_str).collect();
        while let Some(next) = queue.pop_front() {
            if !seen.insert(next) {
                continue;
            }
            if is_live(next) {
                line.live_end.push(next.to_string());
                continue;
            }
            match self.buried.get(next) {
                Some(buried) if !buried.successors.is_empty() => {
                    queue.extend(buried.successors.iter().map(String::as_str));
                }
                _ => line.ends_buried.push(next.to_string()),
            }
        }
        line
    }

    /// The slugs of the records that name `slug` as a successor, in
    /// slug order: what a rename of that entity has to rewrite.
    pub fn naming_as_successor(&self, slug: &str) -> Vec<String> {
        self.buried
            .iter()
            .filter(|(_, record)| record.successors.iter().any(|s| s == slug))
            .map(|(buried, _)| buried.clone())
            .collect()
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        serde_json::from_slice(bytes)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).expect("burial sidecar serialises")
    }

    pub fn is_empty(&self) -> bool {
        self.buried.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&BurialRecord> {
        self.buried.get(id)
    }

    /// Record a burial. A second burial of the same id (the entity was
    /// restored and buried again) replaces the row: the newest burial is
    /// the one a read answers with, and the older life stays in history.
    pub fn set(&mut self, id: &str, record: BurialRecord) {
        self.buried.insert(id.to_string(), record);
    }

    /// Drop the record for `id` (a restore). Returns the removed row.
    pub fn remove(&mut self, id: &str) -> Option<BurialRecord> {
        self.buried.remove(id)
    }

    /// Take in every record of `other` (another shard of the same mem).
    /// Shards are disjoint by construction; where two documents do name
    /// one slug, the later burial is the one a read answers with.
    pub fn absorb(&mut self, other: BurialSidecar) {
        for (slug, record) in other.buried {
            match self.buried.get(&slug) {
                Some(held) if held.buried_at >= record.buried_at => {}
                _ => {
                    self.buried.insert(slug, record);
                }
            }
        }
    }
}

/// Read all of a mem's burial records through `backend`: every
/// document its storage holds (the shards of a live mem, the one
/// member of an archive), merged, or the empty document when the mem
/// has buried nothing.
///
/// A document that cannot be read, or that does not parse, is an error
/// and never an empty one. Reading it as empty would turn every buried
/// entity it names into one that never existed and every edge to it
/// into a dangling one, without a word; and a storage failure on this
/// read is a storage failure like any other, which a load has to hear.
pub fn read_burials(
    backend: &dyn crate::backend::MemBackend,
    mem: &str,
) -> Result<BurialSidecar, crate::backend::BackendError> {
    let mut all = BurialSidecar::default();
    for (path, bytes) in backend.read_burial_documents()? {
        all.absorb(parse_document(&bytes, mem, &path)?);
    }
    Ok(all)
}

/// Read the one shard that holds `slug`'s record, as the branch tip or
/// a staged write holds it: what a delete or a restore reads before it
/// writes that shard back. The empty document when the shard does not
/// exist yet.
pub fn read_shard(
    backend: &dyn crate::backend::MemBackend,
    mem: &str,
    slug: &str,
) -> Result<BurialSidecar, crate::backend::BackendError> {
    let path = shard_path(slug);
    match backend.read_entity(std::path::Path::new(&path))? {
        Some(bytes) => parse_document(&bytes, mem, &path),
        None => Ok(BurialSidecar::default()),
    }
}

fn parse_document(
    bytes: &[u8],
    mem: &str,
    path: &str,
) -> Result<BurialSidecar, crate::backend::BackendError> {
    BurialSidecar::from_bytes(bytes).map_err(|e| {
        crate::backend::BackendError::Other(format!(
            "the burial records of mem `{mem}` ({path}) do not parse: {e}"
        ))
    })
}

/// Mark, on an entity-read envelope, every outgoing relationship whose
/// target is buried: `target_buried: true` on the row, present on such
/// a row and on no other. `targets` is what
/// [`crate::Engine::buried_targets_of`] returned for the entity.
pub fn mark_envelope_targets(envelope: &mut serde_json::Value, targets: &[String]) {
    if targets.is_empty() {
        return;
    }
    let Some(rows) = envelope
        .get_mut("relationships")
        .and_then(|r| r.as_array_mut())
    else {
        return;
    };
    for row in rows {
        let is_buried_target = row.get("direction").and_then(|d| d.as_str()) == Some("out")
            && row
                .get("target")
                .and_then(|t| t.as_str())
                .is_some_and(|t| targets.iter().any(|b| b == t));
        if is_buried_target && let Some(obj) = row.as_object_mut() {
            obj.insert("target_buried".into(), serde_json::Value::Bool(true));
        }
    }
}

/// The same mark on a relations listing (`{ outgoing: [...], incoming:
/// [...] }`, what [`crate::render::render_relations_json`] builds): every
/// outgoing row whose target `is_buried` names carries `target_buried:
/// true`. One marker for every reader that prints that listing.
pub fn mark_relation_rows(listing: &mut serde_json::Value, is_buried: impl Fn(&str) -> bool) {
    let Some(rows) = listing.get_mut("outgoing").and_then(|r| r.as_array_mut()) else {
        return;
    };
    for row in rows {
        let buried = row
            .get("target")
            .and_then(|t| t.as_str())
            .is_some_and(&is_buried);
        if buried && let Some(obj) = row.as_object_mut() {
            obj.insert("target_buried".into(), serde_json::Value::Bool(true));
        }
    }
}

/// The text channel's counterpart of [`mark_envelope_targets`]: one
/// closing line naming the buried entities this one points at, or
/// `None` when it points at none.
pub fn buried_targets_notice(targets: &[String]) -> Option<String> {
    if targets.is_empty() {
        return None;
    }
    Some(format!(
        "> **Buried targets**: {} left the front of the mem. The edge resolves; the entity read \
         of each id says what the mem still keeps of it.\n",
        targets
            .iter()
            .map(|t| format!("`{t}`"))
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

/// One line a delete's text output says about what became of the
/// entity: buried (readable, restorable) or gone for good. `None` for a
/// stub, which had no body either way (`landed` false: nothing was
/// written).
pub fn delete_standing_line(id: &str, buried: bool, landed: bool) -> Option<String> {
    if buried {
        Some(format!(
            "- Buried: `{id}` left the front and its last body stays readable from the mem's \
             history (the entity read, and search with the buried layer included); a create \
             under the same title brings it back"
        ))
    } else if landed {
        Some(format!(
            "- Final: this mem's storage keeps no history, so `{id}` cannot be read or brought \
             back through the engine"
        ))
    } else {
        None
    }
}

/// Collapse `text` to one line and cap it at
/// [`BURIAL_SUMMARY_MAX_CHARS`] characters, on a character boundary,
/// marking a cut with an ellipsis.
pub fn one_line_summary(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= BURIAL_SUMMARY_MAX_CHARS {
        return line;
    }
    let mut cut: String = line.chars().take(BURIAL_SUMMARY_MAX_CHARS - 1).collect();
    cut.push('…');
    cut
}

/// How the body of a buried entity came back on a read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BuriedBody {
    /// Read from history at the recorded write and parsed.
    Read,
    /// The storage holds the record and no history behind it (an
    /// installed archive): the record is all there is.
    NotCarried,
    /// The recorded write is no longer in the mem's history (a history
    /// rewrite dropped it), or it holds no file at the recorded path.
    Unreachable,
    /// The bytes came back and do not parse as an entity.
    Unparseable,
}

impl BuriedBody {
    pub fn as_wire(&self) -> &'static str {
        match self {
            BuriedBody::Read => "read",
            BuriedBody::NotCarried => "not_carried",
            BuriedBody::Unreachable => "unreachable",
            BuriedBody::Unparseable => "unparseable",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(title: &str) -> BurialRecord {
        BurialRecord {
            title: title.to_string(),
            entity_type: "memo".to_string(),
            summary: "a line".to_string(),
            file_path: "a.md".to_string(),
            last_write: "abc".to_string(),
            buried_at: "2026-01-01T00:00:00Z".to_string(),
            note: None,
            identity: None,
            successors: Vec::new(),
        }
    }

    #[test]
    fn set_get_remove_round_trip_through_bytes() {
        let mut s = BurialSidecar::default();
        assert!(s.is_empty());
        s.set("a", record("A"));
        let back = BurialSidecar::from_bytes(&s.to_bytes()).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.get("a").unwrap().title, "A");
        assert_eq!(s.remove("a").unwrap().title, "A");
        assert!(s.is_empty());
    }

    #[test]
    fn a_second_burial_replaces_the_row() {
        let mut s = BurialSidecar::default();
        s.set("a", record("first"));
        s.set("a", record("second"));
        assert_eq!(s.buried.len(), 1);
        assert_eq!(s.get("a").unwrap().title, "second");
    }

    #[test]
    fn a_file_without_the_optional_fields_reads() {
        let bytes = br#"{"buried":{"a":{"title":"A","entity_type":"memo","file_path":"a.md","last_write":"abc","buried_at":"2026-01-01T00:00:00Z"}}}"#;
        let s = BurialSidecar::from_bytes(bytes).unwrap();
        assert_eq!(s.version, 1);
        let r = s.get("a").unwrap();
        assert!(r.summary.is_empty() && r.note.is_none() && r.successors.is_empty());
    }

    #[test]
    fn the_sealed_form_keeps_title_type_and_date_of_cited_records_only() {
        let mut s = BurialSidecar::default();
        let mut cited = record("Cited");
        cited.note = Some("a private remark".to_string());
        cited.identity = Some("someone".to_string());
        cited.successors = vec!["other".to_string()];
        s.set("cited", cited);
        s.set("uncited", record("Uncited"));
        // `other` is no live entity and has no record: the line ends
        // there, and nothing of it is sealed.
        let sealed = s.sealed_for_archive(|slug| slug == "cited", |_| false);
        assert_eq!(sealed.buried.len(), 1, "an uncited record is not sealed");
        let r = sealed.get("cited").unwrap();
        assert_eq!(
            (r.title.as_str(), r.entity_type.as_str()),
            ("Cited", "memo")
        );
        assert_eq!(r.buried_at, "2026-01-01T00:00:00Z");
        assert!(
            r.summary.is_empty()
                && r.note.is_none()
                && r.identity.is_none()
                && r.last_write.is_empty()
                && r.file_path.is_empty()
                && r.successors.is_empty(),
            "{r:?}"
        );
    }

    /// A → S → T: the line of A is followed through the buried S to
    /// the live T; once T is buried with no successor the line ends
    /// buried there. A branch that ends buried stands beside one that
    /// ends live.
    #[test]
    fn a_successor_line_is_followed_to_its_live_end_or_to_where_it_ends_buried() {
        let naming = |title: &str, successors: &[&str]| {
            let mut r = record(title);
            r.successors = successors.iter().map(|s| s.to_string()).collect();
            r
        };
        let mut s = BurialSidecar::default();
        s.set("a", naming("A", &["s"]));
        let line = s.successor_line("a", |slug| slug == "s");
        assert_eq!(
            (line.live_end, line.ends_buried),
            (vec!["s".to_string()], vec![])
        );

        s.set("s", naming("S", &["t"]));
        let line = s.successor_line("a", |slug| slug == "t");
        assert_eq!(
            (line.live_end, line.ends_buried),
            (vec!["t".to_string()], vec![])
        );

        s.set("t", naming("T", &[]));
        let line = s.successor_line("a", |_| false);
        assert_eq!(
            (line.live_end, line.ends_buried),
            (vec![], vec!["t".to_string()])
        );

        s.set("b", naming("B", &["live", "t", "s"]));
        let line = s.successor_line("b", |slug| slug == "live");
        assert_eq!(
            (line.live_end, line.ends_buried),
            (vec!["live".to_string()], vec!["t".to_string()]),
            "each slug once, however many ways lead to it"
        );
        assert_eq!(
            s.successor_line("nothing", |_| true),
            SuccessorLine::default()
        );
        assert_eq!(
            s.naming_as_successor("t"),
            vec!["b".to_string(), "s".to_string()]
        );
    }

    /// A sealed record names the live entities its successors lead to
    /// and none of the buried ones on the way.
    #[test]
    fn the_sealed_form_names_the_live_end_of_the_successors() {
        let mut s = BurialSidecar::default();
        let mut a = record("A");
        a.successors = vec!["s".to_string()];
        s.set("a", a);
        let mut mid = record("S");
        mid.successors = vec!["t".to_string()];
        s.set("s", mid);
        let sealed = s.sealed_for_archive(|slug| slug == "a", |slug| slug == "t");
        assert_eq!(sealed.buried.len(), 1);
        assert_eq!(sealed.get("a").unwrap().successors, vec!["t".to_string()]);
    }

    #[test]
    fn a_shard_is_a_function_of_the_slug_alone() {
        assert_eq!(shard_path("alpha"), shard_path("alpha"));
        let path = shard_path("alpha");
        assert!(path.starts_with(".memstead/burials/") && path.ends_with(".json"));
        assert_eq!(path.len(), ".memstead/burials/".len() + 2 + ".json".len());
        // Slugs spread: a few hundred distinct ones reach many shards.
        let shards: std::collections::BTreeSet<String> = (0..400)
            .map(|i| shard_path(&format!("topic-{i}")))
            .collect();
        assert!(shards.len() > 100, "{} shards", shards.len());
    }

    #[test]
    fn absorbing_keeps_the_later_burial_of_one_slug() {
        let mut a = BurialSidecar::default();
        let mut early = record("early");
        early.buried_at = "2026-01-01T00:00:00Z".to_string();
        a.set("x", early);
        let mut b = BurialSidecar::default();
        let mut late = record("late");
        late.buried_at = "2026-02-01T00:00:00Z".to_string();
        b.set("x", late);
        b.set("y", record("other"));
        a.absorb(b);
        assert_eq!(a.get("x").unwrap().title, "late");
        assert_eq!(a.buried.len(), 2);
    }

    #[test]
    fn summary_is_one_line_and_capped_on_a_character_boundary() {
        assert_eq!(one_line_summary("a\n  b\tc"), "a b c");
        let long = "ä".repeat(BURIAL_SUMMARY_MAX_CHARS + 50);
        let cut = one_line_summary(&long);
        assert_eq!(cut.chars().count(), BURIAL_SUMMARY_MAX_CHARS);
        assert!(cut.ends_with('…'));
    }
}
