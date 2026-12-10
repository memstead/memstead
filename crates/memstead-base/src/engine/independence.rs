//! The author≠checker independence reading, derived from provenance.
//!
//! A check record confirms an acceptance criterion only when the party
//! that did the work did not record it. Until 2026-09-02 the reading
//! compared a check's identity with the identity that CREATED the
//! criterion entity — and the planning session authors criteria while the
//! executing session checks them, so the executor's own checks read
//! `confirmed_independent` (found twice by the evidence-engine bundle,
//! once on a wrong check). The comparator now (decision basket line 9,
//! option a): a check on a criterion reads `confirmed_independent` only
//! when its identity differs from **every identity that mutated the
//! verified plan, its criteria, or its session-log notes since the
//! criterion was written**; a check under one of those identities reads
//! `self_checked`; a check or a record without an identity stays
//! `unconfirmable`. Identities are the only comparator; roles and the
//! transport pair are recorded context. Two identities are one party when
//! they are equal, or, under the workspace policy `[checks] independence
//! = "owner"`, when their parts before the first `/` are equal
//! ([`crate::workspace::ChecksSection::same_party`]). Nothing is stamped: the reading
//! is computed at read time from the append-only provenance record, so
//! every existing ledger keeps parsing and derives under the new rule.
//!
//! The `transition_requires_checks` gate consumes the same reading: a
//! plan cannot complete on the executor's own checks. The gate adds one
//! orthogonal condition the reading never carries (2026-09-27): the
//! confirming record must be declared in a checking capacity, role
//! `checker` or `verifier`. A record in role `author` is the caller
//! saying they act as the author, and a record with no role is
//! cannot-confirm (the 2026-08-09 role decision); neither closes a
//! gate, and each is reported under its own label
//! ([`LABEL_ROLE_AUTHOR`], [`LABEL_ROLE_UNSPECIFIED`]) beside the
//! readings, which stay a closed vocabulary.
//!
//! An archive mount records no history at the engine seam, so nothing
//! on the mount can derive the reading; the export derives it once per
//! sealed record from the source mem's provenance and seals it beside
//! the record (`independence` on [`crate::check::SealedCheck`]), and the
//! mount serves the sealed reading. The archive is immutable, so the
//! reading at export time is the reading, not a stamp that could go
//! stale. A member sealed by an older writer carries none and reads
//! `unconfirmable`, as before.

use std::collections::{BTreeSet, HashMap};

use serde::Serialize;

use super::Engine;
use crate::check::{CheckLedger, CheckRecord, CheckState};

/// The independence half of a check's standing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Independence {
    /// The check's identity mutated nothing in the verified plan's set
    /// since the criterion was written.
    ConfirmedIndependent,
    /// The check's identity is one of the executors (one party with one
    /// of them, under the workspace policy `[checks] independence =
    /// "owner"`).
    SelfChecked,
    /// The check, or every relevant provenance record, carries no
    /// identity — absence is never promoted.
    Unconfirmable,
}

impl Independence {
    /// Every reading, in wire order.
    pub const ALL: [Self; 3] = [
        Self::ConfirmedIndependent,
        Self::SelfChecked,
        Self::Unconfirmable,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ConfirmedIndependent => "confirmed_independent",
            Self::SelfChecked => "self_checked",
            Self::Unconfirmable => "unconfirmable",
        }
    }

    /// Parse the wire form (the string [`Self::as_str`] renders, as the
    /// sealed member carries it). Closed: anything else is `None`.
    pub fn from_wire(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == s)
    }

    /// The vocabulary, for an error message.
    pub fn vocabulary_hint() -> String {
        Self::ALL
            .iter()
            .map(|r| r.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The gate's label for a confirming record declared in the author's
/// role: the caller said they acted as the author, and an author's
/// record does not close a gate on someone else's check.
pub const LABEL_ROLE_AUTHOR: &str = "role_author";
/// The gate's label for a confirming record that declares no role:
/// absence is cannot-confirm, never a guessed capacity.
pub const LABEL_ROLE_UNSPECIFIED: &str = "role_unspecified";

/// One entity's standing before the gate: its derived check state, for
/// an ok-checked entity the independence of that check, and the role
/// the record was declared in.
///
/// Three orthogonal conditions close a gate, and each is reported on
/// its own: the state is `checked_ok` (fresh against the entity's
/// bytes), the reading is `confirmed_independent` (the identity is none
/// of the executors, compared as one party under the workspace's
/// independence policy), and the role is a checking capacity, `checker` or
/// `verifier`. A record in role `author` reads [`LABEL_ROLE_AUTHOR`],
/// one with no role [`LABEL_ROLE_UNSPECIFIED`]; neither confirms. The
/// role never enters the independence reading, which compares
/// identities and nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckStanding {
    pub state: CheckState,
    /// `Some` only for `CheckedOk`.
    pub independence: Option<Independence>,
    /// The role the newest record was declared in; `Unspecified` when
    /// it carries none, and for every state but `CheckedOk`.
    pub role: crate::vcs::Role,
}

impl CheckStanding {
    /// A standing that confirms when the state is `checked_ok` — the
    /// form store-only callers (and tests) build when no provenance is
    /// in play: independent, and declared in the checker's role.
    pub fn assumed_independent(state: CheckState) -> Self {
        Self {
            state,
            independence: (state == CheckState::CheckedOk)
                .then_some(Independence::ConfirmedIndependent),
            role: crate::vcs::Role::Checker,
        }
    }

    /// Whether the declared role is a checking capacity.
    pub fn role_confirms(&self) -> bool {
        matches!(
            self.role,
            crate::vcs::Role::Checker | crate::vcs::Role::Verifier
        )
    }

    /// Whether this standing satisfies the transition gate.
    pub fn confirms(&self) -> bool {
        self.state == CheckState::CheckedOk
            && self.independence == Some(Independence::ConfirmedIndependent)
            && self.role_confirms()
    }

    /// The label the gate reports for an entity that does not confirm:
    /// the check state; the independence reading when the state is
    /// `checked_ok` but not independent; the role label when the record
    /// is independent but not declared in a checking capacity.
    pub fn label(&self) -> &'static str {
        match (self.state, self.independence) {
            (CheckState::CheckedOk, Some(Independence::ConfirmedIndependent)) => match self.role {
                crate::vcs::Role::Checker | crate::vcs::Role::Verifier => {
                    Independence::ConfirmedIndependent.as_str()
                }
                crate::vcs::Role::Author => LABEL_ROLE_AUTHOR,
                crate::vcs::Role::Unspecified => LABEL_ROLE_UNSPECIFIED,
            },
            (CheckState::CheckedOk, Some(i)) => i.as_str(),
            (CheckState::CheckedOk, None) => Independence::Unconfirmable.as_str(),
            (s, _) => s.as_str(),
        }
    }
}

/// One recorded write of an entity: when, by whom, the backend-native
/// reference of the write (a commit sha on a git-branch mem, the ledger
/// line's timestamp token on a folder mem), and its place in the mem's
/// write order (`seq`, oldest first), which orders writes inside one
/// second without a clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touch {
    pub ts: i64,
    pub identity: Option<String>,
    pub reference: String,
    pub seq: usize,
}

/// One mem's mutation touches by entity, from the mem's provenance record
/// (the git-branch note trailers, or the folder ledger). Built once per
/// mem and shared by every derivation in one pass.
#[derive(Debug, Default, Clone)]
pub struct MemTouches {
    by_entity: HashMap<String, Vec<Touch>>,
    /// Rename notes seen, as `(seq, old, new)`, for [`Self::follow_renames`].
    renames: Vec<(usize, String, String)>,
    /// The mem these touches are read for. Every note of a mem's own
    /// record speaks of an entity of that mem, whatever name the mem
    /// had when the note was written: a fork starts on its source's
    /// history and a renamed mem keeps its own, and both carry notes
    /// under the earlier name. Each id is read under the mem's name as
    /// it stands, so an entity's story does not begin at the fork or
    /// the rename. `None` keeps ids as written.
    mem: Option<String>,
    /// Every write of the mem's record by its id, whether or not its
    /// note names an entity: who made it, when, and where it stands in
    /// the write order. What a reader needs for a write it found by
    /// another way than the notes
    /// ([`crate::backend::MemBackend::file_history`]).
    writes: HashMap<String, WriteFacts>,
    /// Which writes changed which file, as the storage's own history
    /// holds it; read the first time a reading asks
    /// ([`Engine::entity_writes`]).
    files: std::cell::OnceCell<FileWrites>,
}

/// One write of a mem's record: the identity it was made under, its
/// time, and its place in the write order.
#[derive(Debug, Clone, PartialEq, Eq)]
struct WriteFacts {
    identity: Option<String>,
    ts: i64,
    seq: usize,
}

/// What a mem's storage says about which writes changed which file.
#[derive(Debug, Clone)]
enum FileWrites {
    /// The storage keeps no history (a folder, an in-memory mem, an
    /// archive): the notes are the record there is.
    NoHistory,
    /// The storage keeps a history and it could not be read.
    Unreadable,
    /// Each file's writes, newest first, by its mem-relative path.
    Read(HashMap<String, Vec<String>>),
}

/// Whether an entity's writes were read from a history the storage
/// keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HistoryRead {
    /// The storage keeps none.
    None,
    /// It keeps one and it could not be read.
    Unreadable,
    /// It was read.
    Read,
}

/// Every write of one entity, in write order: the writes whose notes
/// name it and the writes that changed its file without naming it (the
/// link rewrite of a mem rename or of a fork, a commit made by hand),
/// each under the identity it was made under.
#[derive(Debug, Clone)]
pub(crate) struct EntityWrites {
    pub(crate) writes: Vec<Touch>,
    pub(crate) history: HistoryRead,
    /// How many of `writes` the notes do not name: found in the
    /// storage's history alone.
    unnamed: Vec<String>,
}

impl EntityWrites {
    /// Whether `row` is a check of this entity. A check is a statement
    /// about one write: the row names the write whose result the
    /// checker saw, and it is a check of this entity when that write is
    /// one of the entity's own in this mem's history. The name a row is
    /// filed under places nothing: a name passes from one mem to
    /// another (a rename, a fork, a mount under another name, a mem
    /// made anew under a name given up), and rows reach a name's rows
    /// by that name (a workspace's ledger file, its move into the
    /// store, a fetch).
    ///
    /// A row that names no write (one an engine older than the field
    /// recorded) is placed by nothing and keeps the reading its content
    /// hash gives it; only a burial asks more of it
    /// ([`Self::names_a_write_of_the_entity`]). Where the storage keeps
    /// no history (a folder mem) the entity's writes are the ones its
    /// ledger records, and a row is placed by those: a folder made anew
    /// under a name another folder mem gave up starts a ledger of its
    /// own, which holds none of the earlier mem's writes. Where a
    /// history could not be read, nothing can be placed.
    pub(crate) fn places(&self, row: &CheckRecord) -> bool {
        match self.history {
            HistoryRead::Unreadable => false,
            HistoryRead::None | HistoryRead::Read => row
                .checked_write
                .as_deref()
                .is_none_or(|seen| self.holds(seen).is_some()),
        }
    }

    /// Where among this entity's writes the one named `seen` stands.
    ///
    /// A commit is named by its id. A ledger line is named by its time
    /// and its position in the ledger, and the position is not stable:
    /// a folder mem's ledger lives in the user's repository, and a
    /// merge of two branches of it interleaves their lines. Where the
    /// storage keeps no history a write is therefore found by its time
    /// when no line stands at the position named, so a check stays the
    /// check of the write it saw.
    fn holds(&self, seen: &str) -> Option<usize> {
        let exact = self.writes.iter().rposition(|t| t.reference == seen);
        if exact.is_some() || self.history != HistoryRead::None {
            return exact;
        }
        let time = |reference: &str| reference.split_once('#').map(|(time, _)| time.to_string());
        let at = time(seen)?;
        self.writes
            .iter()
            .rposition(|t| time(&t.reference).as_deref() == Some(at.as_str()))
    }

    /// Whether `row` names a write and that write is one of this
    /// entity's: the stricter placement a burial asks.
    pub(crate) fn names_a_write_of_the_entity(&self, row: &CheckRecord) -> bool {
        row.checked_write
            .as_deref()
            .is_some_and(|seen| self.holds(seen).is_some())
    }

    /// The writes `check` saw: every write up to and including the one
    /// the record names, in write order. A record without the field, or
    /// one naming a write the entity does not hold, is read against
    /// every write at or before its `ts`.
    fn seen_by(&self, check: &CheckRecord) -> Vec<&Touch> {
        if let Some(r) = check.checked_write.as_deref()
            && let Some(at) = self.holds(r)
        {
            return self.writes[..=at].iter().collect();
        }
        self.writes
            .iter()
            .filter(|t| t.ts <= check.ts as i64)
            .collect()
    }

    /// Whether a write the notes do not name was made under no
    /// identity: a writer nothing can be compared with.
    fn has_an_unnamed_write_without_identity(&self) -> bool {
        self.writes
            .iter()
            .any(|t| t.identity.is_none() && self.unnamed.contains(&t.reference))
    }
}

impl MemTouches {
    /// Record one note's touch. A rename note's entity field reads
    /// `old → new` (the engine's own subject shape, the pair
    /// [`super::history::parse_rename_pair`] splits); the touch lands
    /// under both ids and the pair is kept so [`Self::follow_renames`]
    /// can join the two halves of the story. Anything else is one id.
    fn absorb(&mut self, entity_field: &str, touch: Touch) {
        let here = |id: String| match self.mem.as_deref() {
            Some(mem) => crate::entity::EntityId::new(mem, crate::entity::EntityId(id).path()).0,
            None => id,
        };
        match super::history::parse_rename_pair(entity_field) {
            Some((old, new)) => {
                let (old, new) = (here(old), here(new));
                self.by_entity
                    .entry(old.clone())
                    .or_default()
                    .push(touch.clone());
                let seq = touch.seq;
                self.by_entity.entry(new.clone()).or_default().push(touch);
                self.renames.push((seq, old, new));
            }
            None => {
                let id = here(entity_field.to_string());
                self.by_entity.entry(id).or_default().push(touch)
            }
        }
    }

    /// Join each renamed entity's story: the touches recorded under the
    /// old id (its creation among them) become touches of the new id,
    /// oldest rename first so a chain `a → b → c` carries `a`'s story
    /// through `b` into `c`, and every story is left in write order.
    /// Without this the renamed entity's oldest touch is the rename itself
    /// and the renamer reads as its author.
    fn follow_renames(&mut self) {
        let mut renames = std::mem::take(&mut self.renames);
        renames.sort_by_key(|r| r.0);
        for (_, old, new) in &renames {
            let inherited = self.by_entity.get(old).cloned().unwrap_or_default();
            let target = self.by_entity.entry(new.clone()).or_default();
            for touch in inherited {
                if !target.contains(&touch) {
                    target.push(touch);
                }
            }
        }
        for touches in self.by_entity.values_mut() {
            touches.sort_by_key(|t| t.seq);
        }
        self.renames = renames;
    }

    /// Every id `entity` had before, through the renames the record
    /// holds (a chain `a → b → c` gives `a` and `b` for `c`).
    fn earlier_ids(&self, entity: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        let mut frontier = vec![entity.to_string()];
        while let Some(id) = frontier.pop() {
            for (_, old, new) in &self.renames {
                if *new == id && *old != entity && !found.contains(old) {
                    found.push(old.clone());
                    frontier.push(old.clone());
                }
            }
        }
        found
    }

    /// The touches of `entity` in write order, oldest first.
    pub fn story(&self, entity: &str) -> &[Touch] {
        self.by_entity.get(entity).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The identity of the write that created `entity`: the first touch in
    /// write order, whatever order the backend fed them in.
    pub fn first_author(&self, entity: &str) -> Option<&str> {
        self.story(entity)
            .first()
            .and_then(|t| t.identity.as_deref())
    }

    /// The reference of `entity`'s last write, the one a check recorded
    /// now sees.
    pub fn last_write(&self, entity: &str) -> Option<&str> {
        self.story(entity).last().map(|t| t.reference.as_str())
    }

    /// The oldest touch timestamp of `entity`, if any is recorded.
    fn written_at(&self, entity: &str) -> Option<i64> {
        self.by_entity
            .get(entity)
            .and_then(|t| t.iter().map(|t| t.ts).min())
    }

    /// Identities that touched `entity` at or after `since`.
    fn identities_since(&self, entity: &str, since: i64, into: &mut BTreeSet<String>) {
        if let Some(touches) = self.by_entity.get(entity) {
            for t in touches {
                if t.ts >= since
                    && let Some(id) = &t.identity
                {
                    into.insert(id.clone());
                }
            }
        }
    }

    /// Whether `write` is a write of this mem's own record, whether or
    /// not its note names an entity.
    pub(crate) fn knows_write(&self, write: &str) -> bool {
        self.writes.contains_key(write)
    }

    /// Whether any touch of `entity` carries an identity.
    fn any_identity(&self, entity: &str) -> bool {
        self.by_entity
            .get(entity)
            .is_some_and(|t| t.iter().any(|t| t.identity.is_some()))
    }
}

/// The executors of one criterion: the identities the reading compares
/// against, and the plans the set was drawn from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Executors {
    pub identities: Vec<String>,
    pub plans: Vec<String>,
}

impl Engine {
    /// Gather one mem's touches from its provenance record. Git-branch
    /// mems walk the branch's commit notes once; folder and in-memory
    /// mems read their ledger; an archive records no history at the
    /// engine seam and yields no touches ([`Self::independence_of`]
    /// serves the reading the export sealed instead).
    pub fn mem_touches(&self, mem: &str) -> MemTouches {
        let mut out = MemTouches {
            mem: Some(mem.to_string()),
            ..Default::default()
        };
        let Some(m) = self.mounts.iter().find(|m| m.mount.mem == mem) else {
            return out;
        };
        match &m.mount.storage {
            crate::workspace::MountStorage::GitBranch { gitdir, branch } => {
                if let Some(hook) = self.git_branch_ops.as_ref()
                    && let Ok(changes) = (hook.changes_since)(
                        gitdir,
                        branch,
                        mem,
                        crate::ops::EMPTY_TREE_SHA,
                        crate::ops::RENAME_SIMILARITY_DEFAULT,
                    )
                {
                    // The notes arrive newest first: the write order is
                    // their reverse.
                    let count = changes.notes.len();
                    for (i, n) in changes.notes.iter().enumerate() {
                        let touch = Touch {
                            ts: n.timestamp,
                            identity: n.identity.clone(),
                            reference: n.sha.clone(),
                            seq: count - i,
                        };
                        out.writes.insert(
                            n.sha.clone(),
                            WriteFacts {
                                identity: n.identity.clone(),
                                ts: n.timestamp,
                                seq: count - i,
                            },
                        );
                        if let Some(entity) = n.entity_id.as_deref() {
                            out.absorb(entity, touch.clone());
                        }
                        // A multi-entity commit (a batch, a proposal merge)
                        // names its entities in the `Entities:` trailer and
                        // a count in its subject; the identity touches
                        // every one of them.
                        for entity in &n.entity_ids {
                            out.absorb(entity, touch.clone());
                        }
                        // A proposal merge names every fork identity that
                        // wrote a landed entity beside its proposer.
                        for (entity, identity) in &n.co_writers {
                            out.absorb(
                                entity,
                                Touch {
                                    identity: Some(identity.clone()),
                                    ..touch.clone()
                                },
                            );
                        }
                        // A merge that landed a fork rename joins the new
                        // id's story to the old id's, as a rename does.
                        for pair in &n.merge_renames {
                            out.absorb(pair, touch.clone());
                        }
                        for entity in &n.unattributed_writes {
                            out.absorb(
                                entity,
                                Touch {
                                    identity: None,
                                    ..touch.clone()
                                },
                            );
                        }
                    }
                    out.follow_renames();
                }
            }
            crate::workspace::MountStorage::Folder { .. }
            | crate::workspace::MountStorage::InMemory => {
                // The ledger is append-only: its line order is the write
                // order.
                if let Ok(records) = m.backend.read_provenance(None) {
                    for (seq, r) in records.into_iter().enumerate() {
                        let Some(entity) = r.entity.as_deref() else {
                            continue;
                        };
                        let ts = r
                            .timestamp
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0);
                        // The line's timestamp token plus its ledger position:
                        // two writes in one millisecond stay two references.
                        let touch = Touch {
                            ts,
                            identity: r.identity.clone(),
                            reference: format!(
                                "{}#{seq}",
                                crate::filesystem::changelog::format_rfc3339_utc(r.timestamp)
                            ),
                            seq,
                        };
                        // A rename line names the new id and the old one; the
                        // story is joined as the git-branch notes join it.
                        match r.renamed_from.as_deref() {
                            Some(old) => out.absorb(&format!("{old} → {entity}"), touch),
                            None => out.absorb(entity, touch),
                        }
                    }
                    out.follow_renames();
                }
            }
            crate::workspace::MountStorage::Archive { .. } => {}
        }
        out
    }

    /// Every write of `entity` in `touches`' mem: the writes its notes
    /// name, and the writes that changed the bytes at its path (or at a
    /// path it had before a rename) in the storage's own history, each
    /// under the identity that write was made under. The notes name the
    /// entities a write was about; the storage knows which writes
    /// changed the file, and a mem rename or a fork rewrites the links
    /// in an entity's body and names no entity. The file history is
    /// read once per `touches`, on the first call.
    pub(crate) fn entity_writes(&self, entity: &str, touches: &MemTouches) -> EntityWrites {
        let files = touches.files.get_or_init(|| {
            let backend = touches
                .mem
                .as_deref()
                .and_then(|mem| self.mounts.iter().find(|m| m.mount.mem == mem))
                .map(|m| m.backend.file_history());
            match backend {
                Some(Ok(Some(by_path))) => FileWrites::Read(by_path),
                Some(Ok(None)) | None => FileWrites::NoHistory,
                Some(Err(_)) => FileWrites::Unreadable,
            }
        });
        let mut writes: Vec<Touch> = touches.story(entity).to_vec();
        let mut unnamed: Vec<String> = Vec::new();
        let history = match files {
            FileWrites::NoHistory => HistoryRead::None,
            FileWrites::Unreadable => HistoryRead::Unreadable,
            FileWrites::Read(by_path) => {
                let path_of =
                    |id: &str| format!("{}.md", crate::entity::EntityId(id.to_string()).path());
                let mut paths = vec![path_of(entity)];
                for earlier in touches.earlier_ids(entity) {
                    paths.push(path_of(&earlier));
                }
                for path in &paths {
                    for write in by_path.get(path).into_iter().flatten() {
                        if writes.iter().any(|t| t.reference == *write) {
                            continue;
                        }
                        // A write the record does not hold cannot be
                        // attributed or ordered: it counts as the
                        // oldest, under no identity.
                        let facts = touches.writes.get(write);
                        unnamed.push(write.clone());
                        writes.push(Touch {
                            ts: facts.map_or(0, |f| f.ts),
                            identity: facts.and_then(|f| f.identity.clone()),
                            reference: write.clone(),
                            seq: facts.map_or(0, |f| f.seq),
                        });
                    }
                }
                writes.sort_by_key(|t| t.seq);
                HistoryRead::Read
            }
        };
        EntityWrites {
            writes,
            history,
            unnamed,
        }
    }

    /// The executors of `entity` (a criterion): every identity that
    /// mutated the plan(s) it VERIFIES, those plans' other criteria, or the
    /// notes PART_OF those plans, at or after the criterion's first touch,
    /// by a write whose note names the member or by one that changed
    /// its file.
    /// `None` when the entity verifies no plan — the reading then compares
    /// every identity that wrote the entity up to the write the check saw.
    pub fn executors_of(
        &self,
        entity: &crate::entity::Entity,
        touches: &MemTouches,
    ) -> Option<Executors> {
        let plans: Vec<crate::entity::EntityId> = entity
            .relationships
            .iter()
            .filter(|r| r.rel_type == "VERIFIES")
            .map(|r| r.target.clone())
            .collect();
        if plans.is_empty() {
            return None;
        }
        let since = touches.written_at(&entity.id.0).unwrap_or(0);
        let mut set: BTreeSet<String> = BTreeSet::new();
        let mut members: BTreeSet<String> = BTreeSet::new();
        for plan in &plans {
            members.insert(plan.0.clone());
            for other in self.store.all_entities().filter(|o| o.mem == entity.mem) {
                if other.relationships.iter().any(|r| {
                    &r.target == plan && (r.rel_type == "VERIFIES" || r.rel_type == "PART_OF")
                }) {
                    members.insert(other.id.0.clone());
                }
            }
        }
        for member in &members {
            touches.identities_since(member, since, &mut set);
            // A write that changed a member's file without naming it (a
            // mem rename's or a fork's link rewrite) is a write of the
            // plan's set as much as one whose note names the member.
            for write in self.entity_writes(member, touches).writes {
                if write.ts >= since
                    && let Some(identity) = write.identity
                {
                    set.insert(identity);
                }
            }
        }
        Some(Executors {
            identities: set.into_iter().collect(),
            plans: plans.into_iter().map(|p| p.0).collect(),
        })
    }

    /// The independence reading of one ok check on `entity`: the one
    /// reading every reader serves (the transition gates, the health
    /// `constraints` include, the gates brief, the due reading, the
    /// health checks axis, the export's sealed check file). A row that
    /// names a write which is none of the entity's own in the mem's
    /// history is no check of the entity and reads `unconfirmable`
    /// ([`EntityWrites::places`]); the writers the checker is compared
    /// with are read from the notes and from the storage's history
    /// ([`Self::entity_writes`]). On an archive mount the reading is the
    /// one the export sealed beside the record
    /// ([`Self::sealed_independence_of`]): the mount has no touches to
    /// derive from, and a member sealed without the reading stays
    /// `unconfirmable`.
    pub fn independence_of(
        &self,
        entity: &crate::entity::Entity,
        check: &CheckRecord,
        touches: &MemTouches,
    ) -> (Independence, Option<Executors>) {
        if self.is_archive_mount(&entity.mem) {
            return (
                self.sealed_independence_of(&entity.mem, check)
                    .unwrap_or(Independence::Unconfirmable),
                None,
            );
        }
        let Some(checker) = check.identity.as_deref() else {
            return (Independence::Unconfirmable, None);
        };
        // A row that is no check of a write of this entity confirms
        // nothing, whoever recorded it.
        let own = self.entity_writes(&entity.id.0, touches);
        if !own.places(check) {
            return (Independence::Unconfirmable, None);
        }
        match self.executors_of(entity, touches) {
            Some(executors) => {
                let policy = &self.settings.checks;
                let reading = if executors
                    .identities
                    .iter()
                    .any(|i| policy.same_party(i, checker))
                {
                    Independence::SelfChecked
                } else if own.has_an_unnamed_write_without_identity() {
                    // The criterion's own file was changed by a write
                    // made under no identity: its content has a writer
                    // nothing can be compared with.
                    Independence::Unconfirmable
                } else if executors.identities.is_empty()
                    && !executors.plans.iter().any(|p| touches.any_identity(p))
                    && !touches.any_identity(&entity.id.0)
                {
                    // Nothing in the plan's set carries an identity: no
                    // comparator exists, the reading cannot be promoted.
                    Independence::Unconfirmable
                } else {
                    Independence::ConfirmedIndependent
                };
                (reading, Some(executors))
            }
            None => (
                // Not a criterion: every identity that wrote the entity up
                // to the write the check saw.
                self.independence_over(&own.seen_by(check), checker),
                None,
            ),
        }
    }

    /// The reading of a checker against a list of writes. A writer among
    /// them is the checker checking its own content; a write without an
    /// identity leaves nothing to compare; no write at all is no story
    /// to compare with.
    fn independence_over(&self, writes: &[&Touch], checker: &str) -> Independence {
        let policy = &self.settings.checks;
        if writes.iter().any(|t| {
            t.identity
                .as_deref()
                .is_some_and(|i| policy.same_party(i, checker))
        }) {
            Independence::SelfChecked
        } else if writes.is_empty() || writes.iter().any(|t| t.identity.is_none()) {
            Independence::Unconfirmable
        } else {
            Independence::ConfirmedIndependent
        }
    }

    /// The standing a burial reads for `entity` under check kind `kind`
    /// (`burial.cited: check`), from the rows this workspace holds for
    /// the mem (its store and the workspace's ledger file). It
    /// differs from the self-check
    /// transition gate's reading in four ways, each because a burial
    /// asks "may this entry leave the front on this check", which is
    /// about the entry as it stands:
    ///
    /// - A row that names no write
    ///   ([`CheckRecord::checked_write`]: one an engine older than the
    ///   field recorded) confirms nothing here. At a gate such a row
    ///   keeps the reading its content hash gives it; a burial is not
    ///   undone by a later check, so it asks for a row that can be
    ///   placed. A row that names a write of another history is no
    ///   check of this entry for any reader. The newest row under the
    ///   entity's id still decides: one that cannot be placed refuses.
    /// - The checker is compared with the entity's own writers and with
    ///   no one else. The gate compares the checker of an entity that
    ///   verifies a plan with the plan's executors, which answers "was
    ///   the work checked by another party".
    /// - Every write of the entity counts, up to the tip, not only the
    ///   writes the check saw. Whoever wrote any of it cannot be the one
    ///   whose check buries it, and a write of it without an identity
    ///   leaves nothing to compare.
    /// - A record the engine carried across a gated transition
    ///   ([`CheckRecord::carried_from`]) is no check of the current
    ///   content: the checker saw the entity before the transition, and
    ///   the standing reads `check_stale`.
    pub(crate) fn burial_check_standing(
        &self,
        entity: &crate::entity::Entity,
        kind: &str,
    ) -> CheckStanding {
        let never_checked = CheckStanding {
            state: CheckState::NeverChecked,
            independence: None,
            role: crate::vcs::Role::Unspecified,
        };
        // A burial exists only on a mem whose storage keeps history.
        if self.checks_store_gitdir(&entity.mem).is_none() {
            return never_checked;
        }
        // Every write that changed the entity counts, the ones its notes
        // name and the ones the storage's history holds for its file
        // ([`Self::entity_writes`]).
        let touches = self.mem_touches(&entity.mem);
        let own = self.entity_writes(&entity.id.0, &touches);
        let history_unreadable = own.history == HistoryRead::Unreadable;
        let writes: Vec<&Touch> = own.writes.iter().collect();
        // A row is a check of this entity when the write it names is one
        // of the entity's own in this mem's history, and of nothing here
        // otherwise ([`EntityWrites::places`]). A burial asks more than
        // the gates do: a row that names no write (one an engine older
        // than the field recorded) cannot be placed.
        let placed = |row: &CheckRecord| own.names_a_write_of_the_entity(row);
        // Every row this workspace holds under the entity's id is read,
        // from the mem's store and from the workspace's ledger file, and
        // the newest decides, as at every gate. Only a placed row can
        // confirm. A newest row that cannot be placed never does: it
        // keeps its own refusing state, or reads `unconfirmable` where
        // it would have confirmed. So a row filed here by name can stand
        // in the way of a burial until the entity is checked again, and
        // can never open one; and a refusing row whose write has left
        // the history (a branch reset) still refuses. With no placed row
        // at all the entity was never checked.
        let all = self.check_ledger_for_mem(&entity.mem);
        let any_placed = CheckLedger::composed(
            None,
            all.rows_for_mem(&entity.mem)
                .into_iter()
                .filter(|row| placed(row))
                .collect(),
        )
        .latest_for_wire_kind(&entity.id.0, kind)
        .is_some();
        if !any_placed {
            return never_checked;
        }
        let latest = all.latest_for_wire_kind(&entity.id.0, kind);
        let latest_is_placed = latest.as_ref().is_some_and(placed);
        let current_pin = self.schema_pin(&entity.mem).map(|s| s.as_display());
        let state = crate::check::derive_state_pinned(
            latest.as_ref(),
            &entity.content_hash,
            current_pin.as_deref(),
        );
        let Some(check) = latest.filter(|_| state == CheckState::CheckedOk) else {
            return CheckStanding {
                state,
                ..never_checked
            };
        };
        let standing = CheckStanding {
            state,
            independence: None,
            role: crate::vcs::Role::from_wire(&check.role).unwrap_or_default(),
        };
        if check.carried_from.is_some() {
            return CheckStanding {
                state: CheckState::CheckStale,
                independence: None,
                role: crate::vcs::Role::Unspecified,
            };
        }
        let Some(checker) = check.identity.as_deref() else {
            return CheckStanding {
                independence: Some(Independence::Unconfirmable),
                ..standing
            };
        };
        // The newest row is no check of a write of this entity, or the
        // history could not be read: nothing can be compared.
        if !latest_is_placed || history_unreadable {
            return CheckStanding {
                independence: Some(Independence::Unconfirmable),
                ..standing
            };
        }
        CheckStanding {
            independence: Some(self.independence_over(&writes, checker)),
            ..standing
        }
    }

    /// The reading an archive mount's sealed member carries for `check`
    /// (the record [`Self::latest_check_record`] served from it): the
    /// sealed record under the same entity path and wire kind, at the
    /// same timestamp and hash. `None` off an archive mount, for a record
    /// the member does not hold, or for one sealed by a writer that
    /// carried no reading.
    pub fn sealed_independence_of(&self, mem: &str, check: &CheckRecord) -> Option<Independence> {
        let sealed = self.archive_checks_for(mem)?;
        let id = crate::EntityId(check.entity.clone());
        let kind = crate::check::sealed_kind_of(check);
        sealed
            .latest(id.path(), &kind)
            .filter(|sc| sc.ts == check.ts && sc.entity_hash == check.entity_hash)
            .and_then(crate::check::SealedCheck::sealed_independence)
    }

    /// The export's reader of the independence reading to seal beside
    /// each check record of `mem`: the same derivation
    /// [`Self::independence_of`] serves live (the entity as loaded, the
    /// ledger record, the mem's touches gathered once), so the archive
    /// carries exactly what the source engine would have answered at
    /// export time. `None` for a record whose entity the engine does
    /// not hold (the export does not seal those either).
    pub fn sealed_independence_reader(
        &self,
        mem: &str,
    ) -> impl Fn(&CheckRecord) -> Option<Independence> + '_ {
        let touches = self.mem_touches(mem);
        move |rec: &CheckRecord| {
            let entity = self.store.get(&crate::EntityId(rec.entity.clone()))?;
            Some(self.independence_of(entity, rec, &touches).0)
        }
    }

    /// Everything the export seals beside one ledger record, derived over
    /// the live mem so the archive carries exactly what the source engine
    /// would have answered at export time: the independence reading
    /// ([`Self::sealed_independence_reader`]) and the trust class of the
    /// row's own prose ([`Self::check_row_origin_class`]) — who wrote the
    /// `method` note and the finding message, which in a workspace that
    /// points a foreign model or a transcribed outside finding at its
    /// ledger is not the workspace itself.
    ///
    /// The class is `None` for every record while the deployment declares
    /// no owner identities, so an export stays byte-identical until it
    /// does.
    pub fn sealed_row_reader(
        &self,
        mem: &str,
    ) -> impl Fn(&CheckRecord) -> crate::ops::export::SealedRowFacts + '_ {
        let independence = self.sealed_independence_reader(mem);
        let mem = mem.to_string();
        move |rec: &CheckRecord| crate::ops::export::SealedRowFacts {
            independence: independence(rec),
            origin: self
                .declares_owner_identities()
                .then(|| self.check_row_origin_class(&mem, rec.identity.as_deref())),
        }
    }

    /// The gate's window into the ledger: derived state plus, for an
    /// ok-checked entity, the independence of that check — with each
    /// mem's touches gathered once per provider.
    pub(crate) fn check_standing_provider(
        &self,
    ) -> impl Fn(&crate::entity::Entity, &str) -> CheckStanding + '_ {
        let touches: std::cell::RefCell<HashMap<String, MemTouches>> =
            std::cell::RefCell::new(HashMap::new());
        move |entity: &crate::entity::Entity, kind: &str| {
            // One source per mount (the sealed member on an archive, the
            // workspace ledger elsewhere), the same the entity read derives from.
            let latest = self.latest_check_record(&entity.mem, &entity.id.0, kind);
            // Pin-aware, as the entity read derives: a `conformance`
            // record carries the schema pin it judged against and is
            // fresh only under that pin; a record without one (every
            // `verification` and `x-` record) ignores the argument.
            // Hash-only derivation read every conformance record as
            // `check_stale`, so a gate on that kind never closed.
            let current_pin = self.schema_pin(&entity.mem).map(|s| s.as_display());
            let state = crate::check::derive_state_pinned(
                latest.as_ref(),
                &entity.content_hash,
                current_pin.as_deref(),
            );
            if state != CheckState::CheckedOk {
                return CheckStanding {
                    state,
                    independence: None,
                    role: crate::vcs::Role::Unspecified,
                };
            }
            let check = latest.expect("checked_ok implies a record");
            let mut cache = touches.borrow_mut();
            let mem_touches = cache
                .entry(entity.mem.clone())
                .or_insert_with(|| self.mem_touches(&entity.mem));
            let (independence, _) = self.independence_of(entity, &check, mem_touches);
            CheckStanding {
                state,
                independence: Some(independence),
                role: crate::vcs::Role::from_wire(&check.role).unwrap_or_default(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::MemTouches;

    /// A git-branch rename note carries `old → new` in its entity field.
    /// Absorbing it lands the touch under both ids, and following the
    /// renames joins the old id's story to the new one — the creator
    /// stays the oldest touch, the renamer does not become the author.
    /// Before this, the field was split on an ASCII `->` the engine never
    /// writes, so the renamed entity had no story at all and every check
    /// on it read `unconfirmable`.
    #[test]
    fn rename_notes_join_the_story_under_the_new_id() {
        let mut t = MemTouches::default();
        let touch = |ts: i64, id: Option<&str>, seq: usize| super::Touch {
            ts,
            identity: id.map(str::to_string),
            reference: format!("r{seq}"),
            seq,
        };
        t.absorb("m--a", touch(10, Some("alice"), 1));
        t.absorb("m--a → m--b", touch(20, Some("renamer"), 2));
        t.absorb("m--b", touch(30, Some("bob"), 3));
        t.absorb("m--b → m--c", touch(40, None, 4));
        t.follow_renames();

        assert_eq!(t.written_at("m--c"), Some(10));
        assert_eq!(t.first_author("m--c"), Some("alice"));
        let mut ids = std::collections::BTreeSet::new();
        t.identities_since("m--c", 0, &mut ids);
        assert_eq!(
            ids.into_iter().collect::<Vec<_>>(),
            vec!["alice", "bob", "renamer"]
        );
        // A cross-mem rewrite qualifier is not a pair and stays one key.
        let mut u = MemTouches::default();
        u.absorb("m--x → m--y (cross-mem rewrite in peer)", touch(1, None, 5));
        u.follow_renames();
        assert!(
            u.by_entity
                .contains_key("m--x → m--y (cross-mem rewrite in peer)")
        );
        assert!(!u.by_entity.contains_key("m--y"));
    }
}
