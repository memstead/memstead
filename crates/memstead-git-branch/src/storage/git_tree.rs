//! Git-tree-backed [`MemBackend`](memstead_base::backend::MemBackend) — the second
//! storage adapter. Buffers mutations
//! in memory and applies them to a tree built via
//! `gix::object::tree::Editor`, then advances the target ref via
//! [`gix::Repository::commit_as`].
//!
//! No working tree is written: the mem's content lives only in the
//! multi-root `mem-repo-git` object store, one branch per mem. Each
//! commit rebuilds the tree from the buffered op log against the
//! snapshotted parent tree.
//!
//! ## Snapshot + CAS
//!
//! On the first mutation of a "session" (the period between two
//! successful commits, or between construction and the first commit),
//! the writer snapshots the current ref tip's [`gix::ObjectId`]. That
//! snapshot is the `parents` argument to
//! [`gix::Repository::commit_as`]; gix's underlying ref-edit transaction
//! enforces `PreviousValue::ExistingMustMatch(previous)` for non-`HEAD`
//! refs, which is the exact CAS guard we want. If a concurrent writer
//! advanced the ref between snapshot and commit, the gix call returns an
//! error whose cause is the ref transaction's
//! [`gix::refs::file::transaction::prepare::ReferenceOutOfDate`] (or
//! `MustNotExist` for a ref that appeared); we re-resolve the live tip and
//! surface [`super::BackendError::HashMismatch`] with the new tip's
//! hex OID. That maps into
//! [`crate::EngineError::HashMismatch`] so MCP agents see a stable
//! `_hash` to retry with.
//!
//! No internal retry loop: every CAS conflict bubbles up. The ref CAS
//! alone does not stop a lost update across processes: a writer that
//! stages after a sibling's commit snapshots the sibling's tip as its
//! parent and lands on top of it, although its entity-hash compare ran
//! against the older content. The engine closes that window by holding
//! the per-branch file lock named by `write_lock_path` from its reload
//! to this commit (`memstead_base::engine::write_lock`).

use crate::vcs::RefRead;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use gix::objs::tree::EntryKind;

use super::CommitId;
use crate::vcs::{
    CommitContext, OBJECT_WRITE_ATTEMPTS, acquire_branch_mutex, again_when_lost_to_a_pack,
    author_identity, format_commit_message, lost_to_a_pack,
};
use memstead_base::backend::{BackendError, MemBackend};

/// Per-path final state for the buffered op log. Move operations
/// resolve at call time into a `Delete(from)` + `Upsert(to, bytes)`
/// pair so commit-time replay only ever sees these two terminal states.
#[derive(Clone)]
enum PendingState {
    Upsert(Vec<u8>),
    Delete,
}

/// In-flight mutation buffer. Snapshotted parent SHA + the per-path
/// final-state map. Both reset to `(None, empty)` after a successful
/// `commit()`.
struct Pending {
    /// Parent ref tip captured on the first mutation of this session.
    /// `None` either when the ref does not yet exist (commit creates
    /// it) or before the first mutation. The same `parent` value is
    /// passed verbatim to `commit_as`'s `parents` argument; gix uses
    /// it as the CAS guard.
    parent: Option<gix::ObjectId>,
    /// Per-path final state. Values are stored mem-relative as
    /// forward-slash strings — git tree entries are slash-separated
    /// regardless of host OS, and the editor APIs take string keys.
    ops: HashMap<String, PendingState>,
}

impl Pending {
    fn new() -> Self {
        Self {
            parent: None,
            ops: HashMap::new(),
        }
    }

    fn clear(&mut self) {
        self.parent = None;
        self.ops.clear();
    }
}

/// Git-tree-backed implementation of [`MemBackend`]. Holds the
/// gitdir path and target ref name; opens the [`gix::Repository`]
/// per call (matches the [`crate::vcs::GixVcs`] pattern, since
/// `gix::Repository` is `Send` but not `Sync` — its object-database
/// cache uses interior mutability via `RefCell`).
///
/// Mutations buffer in memory until [`Self::commit`].
pub struct GitTreeBackend {
    gitdir: PathBuf,
    ref_name: String,
    pending: Mutex<Pending>,
}

impl GitTreeBackend {
    /// Build a writer against the repository at `gitdir` targeting
    /// `ref_name`. The ref need not exist yet — the first commit
    /// creates it. `ref_name` is the per-branch mutex key; pass the
    /// fully-qualified form (e.g. `refs/heads/main`) so writers
    /// targeting the same branch under one gitdir share the same key.
    pub fn new(gitdir: PathBuf, ref_name: String) -> Self {
        Self {
            gitdir,
            ref_name,
            pending: Mutex::new(Pending::new()),
        }
    }

    /// Move the staged set out of the backend, leaving it empty. The
    /// one way a commit takes its ops, so no exit of the commit path
    /// can leave them staged.
    fn take_pending(&self) -> Result<Pending, BackendError> {
        let mut pending = self.pending.lock().map_err(|_| {
            BackendError::Path("git-tree writer pending state poisoned".to_string())
        })?;
        Ok(std::mem::replace(&mut *pending, Pending::new()))
    }

    fn open_repo(&self) -> Result<gix::Repository, BackendError> {
        gix::open(&self.gitdir).map_err(|e| {
            BackendError::Path(format!(
                "git-tree writer: open repo at {}: {e}",
                self.gitdir.display()
            ))
        })
    }

    /// Capture the current tip of `ref_name` if no snapshot has been
    /// taken in this session. Idempotent: subsequent mutations reuse
    /// the same snapshot. A missing ref leaves `parent = None`.
    fn ensure_snapshot(&self, pending: &mut Pending) -> Result<(), BackendError> {
        if pending.parent.is_some() || !pending.ops.is_empty() {
            return Ok(());
        }
        // Peeling looks the tip object up; a pack that is moving that
        // object in the same instant makes the lookup miss once, and a
        // newly opened repository finds it.
        let tip = again_when_lost_to_a_pack(|| self.live_tip())?;
        let Some(id) = tip else {
            return Ok(());
        };
        pending.parent = Some(id);
        Ok(())
    }

    /// Peel the live `ref_name` tip to its commit id, or `None` when the
    /// ref does not exist yet. Unlike [`Self::ensure_snapshot`] this
    /// does *not* pin anything onto `pending` — it is the fresh-read
    /// path used between write transactions, so a sibling engine's
    /// commit is visible on the next read rather than frozen at the
    /// snapshot captured by the first read of the session.
    fn live_tip(&self) -> Result<Option<gix::ObjectId>, BackendError> {
        let repo = self.open_repo()?;
        let mut reference = match repo.fresh_ref(&self.ref_name).map_err(|e| {
            BackendError::Path(format!(
                "git-tree writer: resolve ref {}: {e}",
                self.ref_name
            ))
        })? {
            Some(r) => r,
            None => return Ok(None),
        };
        let id = reference.peel_to_id().map_err(|e| {
            BackendError::Path(format!(
                "git-tree writer: peel ref {} to id: {e}",
                self.ref_name
            ))
        })?;
        Ok(Some(id.detach()))
    }

    /// Read a blob at `path` from the snapshotted parent tree. Used by
    /// `move_entity` to fetch the source bytes when the path has no
    /// pending upsert.
    fn read_blob_from_parent(
        &self,
        parent: gix::ObjectId,
        path: &str,
    ) -> Result<Option<Vec<u8>>, BackendError> {
        let repo = self.open_repo()?;
        let commit = repo
            .find_object(parent)
            .map_err(|e| BackendError::Path(format!("git-tree writer: open parent commit: {e}")))?
            .into_commit();
        let tree = commit.tree().map_err(|e| {
            BackendError::Path(format!("git-tree writer: peel commit to tree: {e}"))
        })?;
        let entry = match tree.lookup_entry_by_path(path).map_err(|e| {
            BackendError::Path(format!(
                "git-tree writer: lookup {path} in parent tree: {e}"
            ))
        })? {
            Some(e) => e,
            None => return Ok(None),
        };
        if !entry.mode().is_blob() {
            return Ok(None);
        }
        let object = repo
            .find_object(entry.id())
            .map_err(|e| BackendError::Path(format!("git-tree writer: read blob {path}: {e}")))?;
        Ok(Some(object.data.clone()))
    }

    /// Tree-lookup-class existence probe: ref → commit → tree →
    /// `lookup_entry_by_path`, stopping at the entry — the blob's
    /// bytes are never read (the write-time cross-mem target check's
    /// primitive; the listing walk reads every blob and
    /// is the wrong tool for one path's existence).
    fn path_exists_from_parent(
        &self,
        parent: gix::ObjectId,
        path: &str,
    ) -> Result<bool, BackendError> {
        let repo = self.open_repo()?;
        let commit = repo
            .find_object(parent)
            .map_err(|e| BackendError::Path(format!("git-tree writer: open parent commit: {e}")))?
            .into_commit();
        let tree = commit.tree().map_err(|e| {
            BackendError::Path(format!("git-tree writer: peel commit to tree: {e}"))
        })?;
        let entry = tree.lookup_entry_by_path(path).map_err(|e| {
            BackendError::Path(format!(
                "git-tree writer: lookup {path} in parent tree: {e}"
            ))
        })?;
        Ok(entry.is_some_and(|e| e.mode().is_blob()))
    }
}

use memstead_base::storage::filesystem::normalise_rel_path;

impl memstead_base::backend::MemBackend for GitTreeBackend {
    /// The per-mem branch ref exists. `list_entities` folds a missing
    /// branch into an empty list (a fresh mem has no commits yet), so
    /// this is the only way boot can tell "never created" from "empty"
    /// and say `missing_ref` instead of `empty`.
    fn storage_present(&self) -> Result<bool, memstead_base::backend::BackendError> {
        let repo = gix::open(&self.gitdir).map_err(|e| {
            memstead_base::backend::BackendError::Other(format!(
                "git-tree backend storage_present: open {}: {e}",
                self.gitdir.display()
            ))
        })?;
        repo.fresh_ref(&self.ref_name)
            .map(|r| r.is_some())
            .map_err(|e| {
                memstead_base::backend::BackendError::Other(format!(
                    "git-tree backend storage_present: resolve {}: {e}",
                    self.ref_name
                ))
            })
    }

    fn list_entities(&self) -> Result<Vec<PathBuf>, memstead_base::backend::BackendError> {
        // Walk the per-mem branch tree, return only `.md` paths
        // outside the `.memstead/` umbrella (config / schemas / changelog
        // live there and don't surface as entities at this layer).
        // Branch-missing → empty list (a fresh mem has no commits yet).
        let blobs = match read_branch_blobs(&self.gitdir, &self.ref_name) {
            Ok(b) => b,
            Err(BranchReadError::BranchMissing { .. }) => return Ok(Vec::new()),
            Err(e) => {
                return Err(memstead_base::backend::BackendError::Other(format!(
                    "git-tree backend list_entities: {e}"
                )));
            }
        };
        Ok(blobs
            .into_iter()
            .filter_map(|b| {
                if b.path.ends_with(".md") && !b.path.starts_with(".memstead/") {
                    Some(PathBuf::from(b.path))
                } else {
                    None
                }
            })
            .collect())
    }

    fn read_entity(
        &self,
        rel_path: &Path,
    ) -> Result<Option<Vec<u8>>, memstead_base::backend::BackendError> {
        let key = normalise_rel_path(rel_path)?;
        // Pending ops win over the branch tip — same precedence as the
        // folder backend.
        let pending = self.pending.lock().map_err(|_| {
            memstead_base::backend::BackendError::Other(
                "git-tree backend pending state poisoned".to_string(),
            )
        })?;
        if let Some(state) = pending.ops.get(&key) {
            return Ok(match state {
                PendingState::Upsert(b) => Some(b.clone()),
                PendingState::Delete => None,
            });
        }
        // Mid-transaction (one or more writes already staged): reads
        // must see the same snapshotted parent the buffered ops will be
        // composed onto, for a consistent commit. Between transactions
        // (no pending ops — boot loads, `reload_one_mem` re-reads, any
        // read before the first write of an op), read the *live* ref tip
        // so a sibling engine's commit is visible. The previous code
        // pinned the parent on the first read of the session and froze
        // every later read at that snapshot, which defeated
        // reload-before-operation for entities that already existed at
        // boot (a sibling's modification came back stale).
        let snapshot_parent = if pending.ops.is_empty() {
            None
        } else {
            pending.parent
        };
        drop(pending);

        let source = match snapshot_parent {
            Some(p) => Some(p),
            None => self.live_tip()?,
        };
        match source {
            Some(p) => self.read_blob_from_parent(p, &key),
            None => Ok(None),
        }
    }

    /// The whole mem in one walk: open the repository, peel the ref
    /// and inflate each tree exactly once, then read every blob. The
    /// per-path route (`list_entities`, which already reads every
    /// blob and drops the bytes, then `read_entity` per path, which
    /// re-opens the repository and re-inflates the root tree each
    /// time) made a boot quadratic in the mem size. Source selection is
    /// `read_entity`'s: the snapshotted parent while writes are staged,
    /// the live tip between transactions; the pending buffer is then
    /// composed over the rows (a staged delete hides its row, a staged
    /// upsert replaces or adds one), so the answer is what per-path
    /// reads would have given, in one walk.
    fn read_all_entities(
        &self,
    ) -> Result<Vec<memstead_base::backend::EntityRead>, memstead_base::backend::BackendError> {
        let is_entity = |path: &str| path.ends_with(".md") && !path.starts_with(".memstead/");
        let (snapshot_parent, ops) = {
            let pending = self.pending.lock().map_err(|_| {
                memstead_base::backend::BackendError::Other(
                    "git-tree backend pending state poisoned".to_string(),
                )
            })?;
            let parent = if pending.ops.is_empty() {
                None
            } else {
                pending.parent
            };
            (parent, pending.ops.clone())
        };
        let source = match snapshot_parent {
            Some(p) => Some(p),
            None => self.live_tip()?,
        };
        let mut rows: Vec<memstead_base::backend::EntityRead> = match source {
            None => Vec::new(),
            Some(id) => read_commit_entries(&self.gitdir, id)
                .map_err(|e| {
                    memstead_base::backend::BackendError::Other(format!(
                        "git-tree backend read_all_entities: {e}"
                    ))
                })?
                .into_iter()
                .filter(|(path, _)| is_entity(path) && !ops.contains_key(path))
                .map(|(path, bytes)| {
                    (
                        PathBuf::from(path),
                        bytes.map_err(memstead_base::backend::BackendError::Other),
                    )
                })
                .collect(),
        };
        for (path, state) in ops {
            if let PendingState::Upsert(bytes) = state
                && is_entity(path.as_str())
            {
                rows.push((PathBuf::from(path), Ok(bytes)));
            }
        }
        Ok(rows)
    }

    /// Existence probe with `read_entity`'s exact source-selection
    /// semantics (pending buffer first, snapshotted parent
    /// mid-transaction, live tip between transactions) — but stopping
    /// at the tree entry, never reading the blob.
    fn entity_exists(&self, rel_path: &Path) -> Result<bool, memstead_base::backend::BackendError> {
        let key = normalise_rel_path(rel_path)?;
        let pending = self.pending.lock().map_err(|_| {
            memstead_base::backend::BackendError::Other(
                "git-tree backend pending state poisoned".to_string(),
            )
        })?;
        if let Some(state) = pending.ops.get(&key) {
            return Ok(matches!(state, PendingState::Upsert(_)));
        }
        let snapshot_parent = if pending.ops.is_empty() {
            None
        } else {
            pending.parent
        };
        drop(pending);

        let source = match snapshot_parent {
            Some(p) => Some(p),
            None => self.live_tip()?,
        };
        match source {
            Some(p) => self.path_exists_from_parent(p, &key),
            None => Ok(false),
        }
    }

    fn write_entity(&self, rel_path: &Path, content: &[u8]) -> Result<(), BackendError> {
        let key = normalise_rel_path(rel_path)?;
        let mut pending = self.pending.lock().map_err(|_| {
            BackendError::Path("git-tree writer pending state poisoned".to_string())
        })?;
        self.ensure_snapshot(&mut pending)?;
        pending
            .ops
            .insert(key, PendingState::Upsert(content.to_vec()));
        Ok(())
    }

    fn delete_entity(&self, rel_path: &Path) -> Result<(), BackendError> {
        let key = normalise_rel_path(rel_path)?;
        let mut pending = self.pending.lock().map_err(|_| {
            BackendError::Path("git-tree writer pending state poisoned".to_string())
        })?;
        self.ensure_snapshot(&mut pending)?;
        pending.ops.insert(key, PendingState::Delete);
        Ok(())
    }

    fn move_entity(&self, from: &Path, to: &Path) -> Result<(), BackendError> {
        let from_key = normalise_rel_path(from)?;
        let to_key = normalise_rel_path(to)?;
        let mut pending = self.pending.lock().map_err(|_| {
            BackendError::Path("git-tree writer pending state poisoned".to_string())
        })?;
        self.ensure_snapshot(&mut pending)?;

        // The target is checked before the source is touched, so a
        // refused move leaves the staged state exactly as it was.
        match pending.ops.get(&to_key) {
            Some(PendingState::Upsert(_)) => {
                return Err(BackendError::Path(format!(
                    "move target {} already has a pending write",
                    to.display()
                )));
            }
            Some(PendingState::Delete) => {}
            None => {
                let committed = match pending.parent {
                    Some(p) => self.read_blob_from_parent(p, &to_key)?.is_some(),
                    None => false,
                };
                if committed {
                    return Err(BackendError::Path(format!(
                        "move target {} already exists",
                        to.display()
                    )));
                }
            }
        }

        // Resolve the from-content. If a pending upsert exists, take
        // its bytes; otherwise look up the blob in the snapshotted
        // parent tree. Absent from both: nothing to move.
        let bytes = match pending.ops.remove(&from_key) {
            Some(PendingState::Upsert(b)) => b,
            Some(PendingState::Delete) => {
                pending.ops.insert(from_key, PendingState::Delete);
                return Err(BackendError::Path(format!(
                    "move source {} is already pending deletion",
                    from.display()
                )));
            }
            None => {
                let parent = pending.parent;
                let blob = match parent {
                    Some(p) => self.read_blob_from_parent(p, &from_key)?,
                    None => None,
                };
                match blob {
                    Some(b) => b,
                    None => {
                        return Err(BackendError::Path(format!(
                            "move source {} does not exist",
                            from.display()
                        )));
                    }
                }
            }
        };

        pending.ops.insert(from_key, PendingState::Delete);
        pending.ops.insert(to_key, PendingState::Upsert(bytes));
        Ok(())
    }

    fn discard_pending(&self) -> Result<(), memstead_base::backend::BackendError> {
        // Drop the staged tree edits and the captured parent snapshot
        // without committing — symmetric with the `pending.clear()`
        // that `commit` runs on success. The atomic batch path calls
        // this to roll back staged writes when a later item refuses
        // the whole batch.
        let mut pending = self.pending.lock().map_err(|_| {
            memstead_base::backend::BackendError::Other(
                "git-tree writer pending state poisoned".to_string(),
            )
        })?;
        pending.clear();
        Ok(())
    }

    fn commit(&self, message: &str, ctx: &CommitContext<'_>) -> Result<CommitId, BackendError> {
        // The staged set leaves the backend before anything fallible
        // runs, so every exit below ends the transaction: success, a
        // CAS conflict, or a failure opening the repository, writing a
        // blob or writing the tree. `read_entity` prefers pending over
        // the committed tip, so a staged op that outlived a failed
        // commit would be served as content that never landed (and
        // pulled into the in-memory store by a later reload).
        let mut pending = self.take_pending()?;

        // Serialise commits against the same target ref at process
        // scope. Different refs under the same gitdir proceed in
        // parallel — that is the whole point of the per-branch key.
        let mutex = acquire_branch_mutex(&self.ref_name);
        let _guard = mutex.lock().map_err(|_| {
            BackendError::Path(format!(
                "git-tree writer mutex poisoned for ref {} (gitdir {})",
                self.ref_name,
                self.gitdir.display()
            ))
        })?;
        let repo = self.open_repo()?;

        // Make sure we have a parent snapshot even if the caller went
        // straight to commit() without any mutations — exercises the
        // `no-op commit` edge case sensibly.
        self.ensure_snapshot(&mut pending)?;
        let parent_snapshot = pending.parent;

        // Blobs, trees and the commit are stored as loose objects. A
        // pack that runs beside this write (git's own maintenance, a
        // user's `git gc`) removes an object directory it has just
        // emptied, and an object that was about to be moved into that
        // directory then fails to land. Nothing is lost by it: objects
        // are named by their content and the ref has not moved, so the
        // whole step is done again.
        let mut attempt = 0;
        let commit_id = 'attempt: loop {
            attempt += 1;
            // A later attempt looks through a newly opened repository:
            // an object a pack has just moved is found in its pack.
            let reopened;
            let repo = if attempt == 1 {
                &repo
            } else {
                reopened = self.open_repo()?;
                &reopened
            };
            // Build the editor on top of the snapshotted tree.
            let mut editor = match parent_snapshot {
                Some(parent_id) => {
                    let commit = match repo.find_object(parent_id) {
                        Ok(object) => object.into_commit(),
                        Err(e) if attempt < OBJECT_WRITE_ATTEMPTS && lost_to_a_pack(&e) => {
                            continue 'attempt;
                        }
                        Err(e) => {
                            return Err(BackendError::Path(format!(
                                "git-tree writer: open parent {parent_id}: {e}"
                            )));
                        }
                    };
                    let tree = commit.tree().map_err(|e| {
                        BackendError::Path(format!("git-tree writer: peel parent tree: {e}"))
                    })?;
                    tree.edit().map_err(|e| {
                        BackendError::Path(format!("git-tree writer: editor init: {e}"))
                    })?
                }
                None => repo.empty_tree().edit().map_err(|e| {
                    BackendError::Path(format!("git-tree writer: empty editor init: {e}"))
                })?,
            };

            // Replay ops. Order is irrelevant since map keys are unique
            // and final-state semantics already collapsed any duplicates.
            for (path, state) in pending.ops.iter() {
                match state {
                    PendingState::Upsert(bytes) => {
                        let blob_id = repo.write_blob(bytes.as_slice());
                        let blob_id = match blob_id {
                            Ok(id) => id.detach(),
                            Err(e) if attempt < OBJECT_WRITE_ATTEMPTS && lost_to_a_pack(&e) => {
                                continue 'attempt;
                            }
                            Err(e) => {
                                return Err(BackendError::Path(format!(
                                    "git-tree writer: write blob for {path}: {e}"
                                )));
                            }
                        };
                        editor
                            .upsert(path.as_str(), EntryKind::Blob, blob_id)
                            .map_err(|e| {
                                BackendError::Path(format!(
                                    "git-tree writer: tree upsert {path}: {e}"
                                ))
                            })?;
                    }
                    PendingState::Delete => {
                        editor.remove(path.as_str()).map_err(|e| {
                            BackendError::Path(format!("git-tree writer: tree remove {path}: {e}"))
                        })?;
                    }
                }
            }

            let tree_id = match editor.write() {
                Ok(id) => id.detach(),
                Err(e) if attempt < OBJECT_WRITE_ATTEMPTS && lost_to_a_pack(&e) => {
                    continue 'attempt;
                }
                Err(e) => {
                    return Err(BackendError::Path(format!(
                        "git-tree writer: tree write: {e}"
                    )));
                }
            };

            // Build signatures via the same convention the disk adapter
            // uses (see vcs::format_commit_message + author_identity).
            let time = gix::date::Time::now_local_or_utc();
            let committer_sig = gix::actor::Signature {
                name: COMMITTER_NAME.into(),
                email: COMMITTER_EMAIL.into(),
                time,
            };
            let author_sig = match author_identity(ctx) {
                Some((name, email)) => gix::actor::Signature {
                    name: name.into(),
                    email: email.into(),
                    time,
                },
                None => committer_sig.clone(),
            };
            let mut author_buf = gix::date::parse::TimeBuf::default();
            let mut committer_buf = gix::date::parse::TimeBuf::default();
            let author_ref = author_sig.to_ref(&mut author_buf);
            let committer_ref = committer_sig.to_ref(&mut committer_buf);

            let full_message = format_commit_message(message, ctx);

            let parents: Vec<gix::ObjectId> = match parent_snapshot {
                Some(p) => vec![p],
                None => Vec::new(),
            };
            let commit_result = repo.commit_as(
                committer_ref,
                author_ref,
                self.ref_name.as_str(),
                full_message,
                tree_id,
                parents,
            );
            break match commit_result {
                Ok(id) => id.detach(),
                // The commit object is stored before the ref moves, so
                // a commit that lost that race has changed nothing. The
                // same holds when the ref could not be locked for the
                // edit: a pack that packs the refs holds that lock for
                // a moment. A ref that moved is neither, and is the
                // conflict handled below.
                Err(e)
                    if attempt < OBJECT_WRITE_ATTEMPTS
                        && !is_ref_cas_conflict(&e)
                        && (lost_to_a_pack(&e) || ref_edit_was_blocked(&e)) =>
                {
                    continue 'attempt;
                }
                Err(e) if is_ref_cas_conflict(&e) => {
                    // The library says the ref is not where this commit
                    // expected it. Look where it is, by the lookup that
                    // stays current beside a pack of the refs.
                    let live = match repo.fresh_ref(&self.ref_name).map_err(|e| {
                        BackendError::Path(format!(
                            "git-tree writer: re-resolve ref after CAS: {e}"
                        ))
                    })? {
                        Some(mut reference) => Some(
                            reference
                                .peel_to_id()
                                .map_err(|e| {
                                    BackendError::Path(format!(
                                        "git-tree writer: peel live tip after CAS: {e}"
                                    ))
                                })?
                                .detach(),
                        ),
                        None => None,
                    };
                    // Still on the parent this commit was built on: the
                    // ref did not move. The library compared against a
                    // `packed-refs` it had loaded before a pack rewrote
                    // it and deleted the ref's file. Nothing has changed,
                    // so the step is done again.
                    if live == parent_snapshot && attempt < OBJECT_WRITE_ATTEMPTS {
                        continue 'attempt;
                    }
                    // A real conflict: surface the new sha so the caller
                    // can retry with a fresh `_hash`.
                    let live_id = live.ok_or_else(|| {
                        BackendError::Path(format!(
                            "git-tree writer: ref {} vanished during CAS recovery",
                            self.ref_name
                        ))
                    })?;
                    return Err(BackendError::HashMismatch {
                        current: live_id.to_hex().to_string(),
                    });
                }
                Err(e) => {
                    return Err(BackendError::Path(format!(
                        "git-tree writer: commit_as failed: {e}"
                    )));
                }
            };
        };

        let sha_hex = commit_id.to_hex().to_string();

        // Refresh index + working tree if the just-written ref is what
        // HEAD currently points at. Keeps `git status` clean for human
        // visualizers (GitHub Desktop and friends) which would
        // otherwise misread the engine's tree-editor commits as a
        // pending "delete" diff. No-op for bare repos and for writes
        // to a ref that is not the checked-out branch.
        //
        // The ref has moved by now: a failure here is a failed follow-up
        // of a commit that landed, and reporting it as a failed write
        // would have the caller resend a write that is in storage.
        if let Err(e) = sync_index_and_worktree(&repo, &self.ref_name) {
            return Err(BackendError::FollowUpFailed {
                commit: sha_hex,
                step: "worktree_sync",
                detail: e.to_string(),
            });
        }

        // The commit has landed. Every write leaves loose objects, and
        // nothing but git's own maintenance packs them; start it when
        // enough have gathered. Whatever happens there is not this
        // write's failure.
        pack_if_due(&repo);

        Ok(sha_hex)
    }

    fn commit_with_expected_parent(
        &self,
        message: &str,
        ctx: &CommitContext<'_>,
        expected_parent: Option<&str>,
    ) -> Result<CommitId, memstead_base::backend::BackendError> {
        // No pin requested → identical to commit().
        let Some(expected) = expected_parent else {
            return <Self as MemBackend>::commit(self, message, ctx);
        };

        // Acquire the same per-ref mutex `commit` uses so the parent
        // check and the subsequent commit are sequenced w.r.t. other
        // in-process writers on this ref. The mutex must be released
        // before delegating to `commit` (std `Mutex` is not reentrant);
        // any in-process writer that slips in between the drop and
        // `commit`'s re-acquire would advance the ref past the
        // already-captured `pending.parent`, and gix's CAS inside
        // `commit_as` would surface that as `HashMismatch` — semantically
        // equivalent to `ParentMismatch` for the engine layer above.
        let mutex = acquire_branch_mutex(&self.ref_name);
        let guard = mutex.lock().map_err(|_| {
            memstead_base::backend::BackendError::Other(format!(
                "git-tree writer mutex poisoned for ref {} (gitdir {})",
                self.ref_name,
                self.gitdir.display()
            ))
        })?;

        // A refusal here ends the transaction like a failed commit
        // does: the staged set is dropped, never left to be read back.
        let actual = match gix::open(&self.gitdir) {
            Ok(repo) => match repo.fresh_ref(&self.ref_name) {
                Ok(Some(mut r)) => r
                    .peel_to_id()
                    .ok()
                    .map(|id| id.detach().to_hex().to_string()),
                Ok(None) => None,
                Err(e) => {
                    let _ = self.take_pending();
                    return Err(memstead_base::backend::BackendError::Other(format!(
                        "git-tree writer: resolve ref {} for parent check: {e}",
                        self.ref_name
                    )));
                }
            },
            Err(e) => {
                let _ = self.take_pending();
                return Err(memstead_base::backend::BackendError::Other(format!(
                    "git-tree writer: open repo at {} for parent check: {e}",
                    self.gitdir.display()
                )));
            }
        };
        let actual_str = actual.unwrap_or_default();
        if actual_str != expected {
            let _ = self.take_pending();
            return Err(memstead_base::backend::BackendError::ParentMismatch {
                expected: expected.to_string(),
                actual: actual_str,
            });
        }

        drop(guard);
        <Self as MemBackend>::commit(self, message, ctx)
    }

    fn stage_provenance(
        &self,
        _record: &memstead_base::Provenance,
    ) -> Result<(), memstead_base::backend::BackendError> {
        // Accepted and dropped: the commit object carries the record
        // (see `append_provenance` below).
        Ok(())
    }

    fn append_provenance(
        &self,
        _record: &memstead_base::Provenance,
    ) -> Result<(), memstead_base::backend::BackendError> {
        // No-op. The git-branch backend encodes provenance directly in
        // the commit object: subject (`memstead: <verb> <entity>`) carries
        // the kind + entity, the trailer block carries actor / client /
        // tool, and the body paragraph carries the agent note. The next
        // `commit()` call writes all of it via `format_commit_message`.
        // `read_provenance` reconstructs `Provenance` records by walking
        // commits and re-parsing the bodies — symmetric round-trip
        // without a side-channel log. Folder backend writes a separate
        // JSONL line because it has no commit object to carry the data.
        Ok(())
    }

    fn read_provenance(
        &self,
        cursor: Option<&str>,
    ) -> Result<Vec<memstead_base::Provenance>, memstead_base::backend::BackendError> {
        let since = cursor.unwrap_or(crate::ops::changes::EMPTY_TREE_SHA);
        let report = match crate::ops::agent_notes::agent_notes_since(
            "",
            &self.gitdir,
            since,
            Some(&self.ref_name),
        ) {
            Ok(r) => r,
            Err(e) => {
                return Err(memstead_base::backend::BackendError::Other(format!(
                    "git-tree backend read_provenance: {e}"
                )));
            }
        };
        // `agent_notes_since` returns newest-first (`git log` default).
        // The folder backend's `read_provenance` returns oldest-first
        // (insertion order in the JSONL). Reverse here so consumers
        // observe a single ordering convention regardless of backend.
        let mut out: Vec<memstead_base::Provenance> = report
            .notes
            .into_iter()
            .flat_map(commit_note_to_provenance)
            .collect();
        out.reverse();
        Ok(out)
    }

    /// One lock file per branch inside the gitdir (never part of any
    /// tree), so every engine process on this mem-repo contends on it.
    fn write_lock_path(&self) -> Option<PathBuf> {
        let file: String = self
            .ref_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '%'
                }
            })
            .collect();
        // The canonical path: two processes that spell the repository
        // differently must sort their locks alike.
        let gitdir = std::fs::canonicalize(&self.gitdir).unwrap_or_else(|_| self.gitdir.clone());
        Some(gitdir.join("memstead-locks").join(format!("{file}.lock")))
    }

    fn current_head(&self) -> Result<Option<String>, memstead_base::backend::BackendError> {
        // The per-mem branch tip's commit id. A missing branch is the one
        // absence (`Ok(None)`); a repository that does not open, a lookup
        // that fails or a ref that does not peel is a storage failure the
        // engine must hear as one, so it reloads and a write waits.
        use memstead_base::backend::BackendError;
        let repo = gix::open(&self.gitdir)
            .map_err(|e| BackendError::Other(format!("open {}: {e}", self.gitdir.display())))?;
        let Some(mut reference) = repo
            .fresh_ref(&self.ref_name)
            .map_err(|e| BackendError::Other(format!("find ref {}: {e}", self.ref_name)))?
        else {
            return Ok(None);
        };
        let id = reference
            .peel_to_id()
            .map_err(|e| BackendError::Other(format!("peel {}: {e}", self.ref_name)))?;
        // A ref naming an object the repository does not hold peels to
        // that id all the same; reading the commit is what proves the tip.
        id.object()
            .map_err(|e| BackendError::Other(format!("read tip of {}: {e}", self.ref_name)))?
            .try_into_commit()
            .map_err(|e| BackendError::Other(format!("tip of {}: {e}", self.ref_name)))?;
        Ok(Some(id.detach().to_hex().to_string()))
    }

    fn read_mem_config(&self) -> Result<Option<Vec<u8>>, memstead_base::backend::BackendError> {
        // Resolve the mem leaf from `self.ref_name`. V1 unified
        // mounts are flat (`refs/heads/<leaf>`); hierarchical
        // layouts are not yet supported on the unified path.
        let leaf = self
            .ref_name
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.ref_name);

        // `__MEMSTEAD:mems/<leaf>/config.json` is the only read path.
        // Every workspace the engine touches has `__MEMSTEAD` populated
        // by boot — the legacy registry-class refs are no longer
        // read at runtime.
        read_blob_from_ref(
            &self.gitdir,
            "refs/heads/__MEMSTEAD",
            &format!("mems/{leaf}/config.json"),
        )
    }

    fn config_head(&self) -> Result<Option<String>, memstead_base::backend::BackendError> {
        // The tip of the ref [`Self::read_mem_config`] reads from. Every
        // configuration write of every mem in this git directory, and
        // every schema install, commits to it, so an unchanged tip says
        // this mem's configuration is what it was, without reading a
        // tree. A missing ref is the one absence.
        use memstead_base::backend::BackendError;
        let repo = gix::open(&self.gitdir)
            .map_err(|e| BackendError::Other(format!("open {}: {e}", self.gitdir.display())))?;
        let Some(mut reference) = repo
            .fresh_ref("refs/heads/__MEMSTEAD")
            .map_err(|e| BackendError::Other(format!("find ref refs/heads/__MEMSTEAD: {e}")))?
        else {
            return Ok(None);
        };
        let id = reference
            .peel_to_id()
            .map_err(|e| BackendError::Other(format!("peel refs/heads/__MEMSTEAD: {e}")))?;
        Ok(Some(id.detach().to_hex().to_string()))
    }

    fn read_anchors_sidecar(
        &self,
    ) -> Result<Option<Vec<u8>>, memstead_base::backend::BackendError> {
        // Read via the MemBackend entity path so pending-buffer
        // precedence applies (a staged sidecar write is visible before
        // its commit) and a sibling engine's committed sidecar is seen on
        // a between-transaction read — identical semantics to entity reads.
        <Self as memstead_base::backend::MemBackend>::read_entity(
            self,
            Path::new(memstead_base::anchor::ANCHOR_SIDECAR_PATH),
        )
    }

    fn keeps_history(&self) -> bool {
        true
    }

    fn read_burial_documents(
        &self,
    ) -> Result<Vec<(String, Vec<u8>)>, memstead_base::backend::BackendError> {
        use memstead_base::backend::BackendError;
        // The shards as the branch tip holds them: one subtree lookup
        // and one blob read per shard that exists, never a walk of the
        // mem's whole tree.
        let Some(tip) = self.live_tip()? else {
            return Ok(Vec::new());
        };
        let repo = self.open_repo()?;
        let commit = repo
            .find_object(tip)
            .map_err(|e| BackendError::Other(format!("read tip {tip}: {e}")))?
            .try_into_commit()
            .map_err(|e| BackendError::Other(format!("tip {tip} is not a commit: {e}")))?;
        let tree = commit
            .tree()
            .map_err(|e| BackendError::Other(format!("read tree {tip}: {e}")))?;
        let dir = memstead_base::burial::BURIAL_SHARD_DIR;
        let Some(entry) = tree
            .lookup_entry_by_path(dir)
            .map_err(|e| BackendError::Other(format!("lookup {dir}: {e}")))?
        else {
            return Ok(Vec::new());
        };
        let Ok(shards) = entry
            .object()
            .map_err(|e| BackendError::Other(format!("read {dir}: {e}")))?
            .try_into_tree()
        else {
            // A file where the shard folder belongs: nothing the engine
            // wrote, so it names no record.
            return Ok(Vec::new());
        };
        let mut documents = Vec::new();
        for shard in shards.iter() {
            let shard = shard.map_err(|e| BackendError::Other(format!("walk {dir}: {e}")))?;
            let name = shard.filename().to_string();
            if !shard.mode().is_blob() || !name.ends_with(".json") {
                continue;
            }
            let blob = shard
                .object()
                .map_err(|e| BackendError::Other(format!("read {dir}/{name}: {e}")))?;
            documents.push((format!("{dir}/{name}"), blob.data.clone()));
        }
        Ok(documents)
    }

    fn read_entity_at(
        &self,
        at: &str,
        rel_path: &Path,
    ) -> Result<Option<Vec<u8>>, memstead_base::backend::BackendError> {
        use memstead_base::backend::BackendError;
        let key = normalise_rel_path(rel_path)?;
        // A write id is a full commit id and nothing else: no ref name,
        // no revision syntax. Anything else names no write of this mem.
        if at.len() != 40 || !at.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(None);
        }
        let repo = self.open_repo()?;
        let Ok(oid) = gix::ObjectId::from_hex(at.as_bytes()) else {
            return Ok(None);
        };
        let Ok(object) = repo.find_object(oid) else {
            // The commit is gone from the store (a history rewrite
            // followed by a prune): nothing to read.
            return Ok(None);
        };
        let Ok(commit) = object.try_into_commit() else {
            return Ok(None);
        };
        // Only this mem's own history is read. The branch tip must
        // descend from (or be) the named write.
        if self.live_tip()?.is_none()
            || !crate::ops::transport::is_ancestor_in_gitdir(&self.gitdir, at, &self.ref_name)?
        {
            return Ok(None);
        }
        let tree = commit
            .tree()
            .map_err(|e| BackendError::Other(format!("read tree {at}: {e}")))?;
        let entry = match tree.lookup_entry_by_path(&key) {
            Ok(Some(e)) => e,
            Ok(None) => return Ok(None),
            Err(e) => {
                return Err(BackendError::Other(format!("lookup {at}:{key}: {e}")));
            }
        };
        let blob = entry
            .object()
            .map_err(|e| BackendError::Other(format!("read blob {at}:{key}: {e}")))?;
        Ok(Some(blob.data.clone()))
    }

    fn path_history(
        &self,
        rel_paths: &[PathBuf],
    ) -> Result<Option<Vec<String>>, memstead_base::backend::BackendError> {
        use memstead_base::backend::BackendError;
        if rel_paths.is_empty() || self.live_tip()?.is_none() {
            return Ok(Some(Vec::new()));
        }
        let mut keys = Vec::with_capacity(rel_paths.len());
        for path in rel_paths {
            keys.push(normalise_rel_path(path)?);
        }
        // Git's own path-limited walk over this branch: the commits
        // after which one of the paths holds another file than in the
        // history it came from. A read; it moves no ref and writes no
        // object. `--` ends the options, and every key is a normalised
        // mem-relative path, so none can be read as one. The literal
        // pathspec magic keeps a `*` or `[` in a slug from globbing.
        let mut command = std::process::Command::new("git");
        command
            .arg("-C")
            .arg(&self.gitdir)
            .args(["log", "--format=%H", &self.ref_name, "--"])
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_LITERAL_PATHSPECS", "1")
            .stdin(std::process::Stdio::null());
        for key in &keys {
            command.arg(key);
        }
        let output = command
            .output()
            .map_err(|e| BackendError::Other(format!("git log failed to start: {e}")))?;
        if !output.status.success() {
            return Err(BackendError::Other(format!(
                "git log over {} failed: {}",
                self.ref_name,
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Ok(Some(
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::trim)
                .filter(|line| line.len() == 40)
                .map(str::to_string)
                .collect(),
        ))
    }

    fn file_history(
        &self,
    ) -> Result<
        Option<std::collections::HashMap<String, Vec<String>>>,
        memstead_base::backend::BackendError,
    > {
        use memstead_base::backend::BackendError;
        let mut by_path: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        if self.live_tip()?.is_none() {
            return Ok(Some(by_path));
        }
        // One walk over this branch, newest first: each commit with the
        // paths it left other than its parent had them (`-m`: once per
        // parent for a commit with several). A read; it moves no ref
        // and writes no object. `-z` keeps every path as its bytes, and
        // the record mark is a byte no path and no commit id holds.
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(&self.gitdir)
            .args([
                "-c",
                "log.showRoot=true",
                "log",
                "-z",
                "--format=%x01%H %P",
                "--name-only",
                "--no-renames",
                "-m",
                &self.ref_name,
                "--",
            ])
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| BackendError::Other(format!("git log failed to start: {e}")))?;
        if !output.status.success() {
            return Err(BackendError::Other(format!(
                "git log over {} failed: {}",
                self.ref_name,
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        let text = String::from_utf8_lossy(&output.stdout);
        // A commit with several parents arrives as one record per
        // parent, one after the other. It changed a path when the path
        // stands in every one of them: other than each line it joined.
        let mut pending: Option<(String, usize, std::collections::HashMap<String, usize>)> = None;
        let settle =
            |done: Option<(String, usize, std::collections::HashMap<String, usize>)>,
             by_path: &mut std::collections::HashMap<String, Vec<String>>| {
                if let Some((commit, parents, seen)) = done {
                    let mut paths: Vec<String> = seen
                        .into_iter()
                        .filter(|(_, records)| *records >= parents.max(1))
                        .map(|(path, _)| path)
                        .collect();
                    paths.sort();
                    for path in paths {
                        by_path.entry(path).or_default().push(commit.clone());
                    }
                }
            };
        for record in text.split('\u{1}').filter(|r| !r.is_empty()) {
            let mut fields = record.split('\0');
            let mut header = fields.next().unwrap_or_default().split_whitespace();
            let Some(commit) = header.next().filter(|c| c.len() == 40) else {
                continue;
            };
            let parents = header.count();
            if pending.as_ref().is_none_or(|(held, _, _)| held != commit) {
                settle(pending.take(), &mut by_path);
                pending = Some((
                    commit.to_string(),
                    parents,
                    std::collections::HashMap::new(),
                ));
            }
            let seen = &mut pending.as_mut().expect("set above").2;
            for path in fields {
                let path = path.trim_start_matches('\n');
                if !path.is_empty() {
                    *seen.entry(path.to_string()).or_insert(0) += 1;
                }
            }
        }
        settle(pending.take(), &mut by_path);
        Ok(Some(by_path))
    }

    fn write_anchors_sidecar(
        &self,
        bytes: &[u8],
    ) -> Result<(), memstead_base::backend::BackendError> {
        // Stage into the same pending op buffer entity writes use, under
        // the `.memstead/anchors.json` path, so the next commit() carries
        // entity + sidecar atomically. `list_entities` filters `.memstead/`,
        // so the sidecar never surfaces as an entity.
        <Self as MemBackend>::write_entity(
            self,
            Path::new(memstead_base::anchor::ANCHOR_SIDECAR_PATH),
            bytes,
        )
    }

    fn delete_artifacts(
        &self,
        ctx: &CommitContext<'_>,
    ) -> Result<(), memstead_base::backend::BackendError> {
        // The branch leaf is the per-mem ref minus the
        // `refs/heads/` prefix — symmetric with the resolution done
        // by `read_mem_config` / `write_mem_config` above.
        // Hierarchical layouts (e.g. `refs/heads/planning/plan-q4`)
        // strip to `planning/plan-q4`; flat layouts to the bare leaf.
        let branch_leaf = self
            .ref_name
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.ref_name);
        crate::storage_memstead::delete_mem_artifacts_at_gitdir(&self.gitdir, branch_leaf, ctx)
            .map_err(|e| memstead_base::backend::BackendError::Other(e.to_string()))
    }

    fn write_mem_config(
        &self,
        bytes: &[u8],
        ctx: &CommitContext<'_>,
    ) -> Result<(), memstead_base::backend::BackendError> {
        // Write `__MEMSTEAD:mems/<mem>/config.json` only. The legacy
        // `mem_repo_config::read_config` consumer chain reads
        // through `__MEMSTEAD`, so a dual-write to any retired ref would
        // be wasted work.
        //
        // Mem leaf comes from `self.ref_name` (the per-mem
        // branch); for hierarchical mounts (refs/heads/<path>/<leaf>)
        // the helper's `resolve_full_path_at_gitdir` walks the
        // branch list to find the matching full path. For a fresh
        // mem not yet present in the branch list, the helper
        // falls back to the flat `<leaf>/config.json` shape —
        // unified `create_mem` writes the per-mem branch commit
        // AFTER this call, so during the very first
        // write_mem_config the branch isn't yet present.
        // Hierarchical-path semantics for fresh mems need a
        // small lift in a follow-up (pass full path explicitly).
        //
        // The caller's context rides the commit, so a version bump or
        // a sync-state stamp carries the same provenance every other
        // commit-producing operation does.
        let leaf = self
            .ref_name
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.ref_name);
        crate::storage_memstead::commit_config_to_memstead_at_gitdir(
            &self.gitdir,
            leaf,
            bytes,
            ctx,
            &format!("memstead: commit __MEMSTEAD:mems/{leaf}/config.json"),
        )
        .map_err(|e| memstead_base::backend::BackendError::Other(e.to_string()))
    }

    /// The compare runs against the config blob at the `__MEMSTEAD` tip the
    /// new commit is built on, and the ref advance is pinned to that tip,
    /// so a sibling's config commit in between makes this call report a
    /// mismatch instead of being overwritten.
    fn write_mem_config_cas(
        &self,
        expected: Option<&[u8]>,
        bytes: &[u8],
        ctx: &CommitContext<'_>,
    ) -> Result<bool, memstead_base::backend::BackendError> {
        let leaf = self
            .ref_name
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.ref_name);
        crate::storage_memstead::commit_config_to_memstead_at_gitdir_cas(
            &self.gitdir,
            leaf,
            expected,
            bytes,
            ctx,
            &format!("memstead: commit __MEMSTEAD:mems/{leaf}/config.json"),
        )
        .map_err(|e| memstead_base::backend::BackendError::Other(e.to_string()))
    }

    fn record_pipeline_edit(
        &self,
        kind: &str,
        edits: &[(String, Option<Vec<u8>>)],
        ctx: &CommitContext<'_>,
        verb: &str,
    ) -> Result<(), memstead_base::backend::BackendError> {
        // Mirror the pipeline-config edit under
        // `__MEMSTEAD:pipeline/<kind>/<leaf>/<name>.json` — the commit
        // (subject + Note trailer) is the provenance record for a disk
        // write that has no commit of its own.
        let leaf = self
            .ref_name
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.ref_name);
        let tree_edits: Vec<(String, Option<Vec<u8>>)> = edits
            .iter()
            .map(|(name, bytes)| (format!("pipeline/{kind}/{leaf}/{name}.json"), bytes.clone()))
            .collect();
        let names: Vec<&str> = edits.iter().map(|(n, _)| n.as_str()).collect();
        crate::storage_memstead::commit_paths_to_memstead_at_gitdir(
            &self.gitdir,
            &tree_edits,
            ctx,
            &format!("memstead: {verb} {kind} {leaf}/{}", names.join(", ")),
        )
        .map_err(|e| memstead_base::backend::BackendError::Other(e.to_string()))
    }
}

/// Read a blob from `ref_name:path` in the gitdir. Returns
/// `Ok(None)` when the ref is missing or the path doesn't exist
/// in the tree. Errors propagate as `BackendError::Other`.
///
/// Used by `read_mem_config` to read per-mem configs from
/// `__MEMSTEAD` without needing a full full `MemConfig` parser path —
/// the engine parses bytes uniformly across backends.
pub(crate) fn read_blob_from_ref(
    gitdir: &Path,
    ref_name: &str,
    path: &str,
) -> Result<Option<Vec<u8>>, memstead_base::backend::BackendError> {
    let repo = gix::open(gitdir).map_err(|e| {
        memstead_base::backend::BackendError::Other(format!("open {}: {e}", gitdir.display()))
    })?;
    let reference = match repo.fresh_ref(ref_name) {
        Ok(Some(r)) => r,
        Ok(None) => return Ok(None),
        Err(e) => {
            return Err(memstead_base::backend::BackendError::Other(format!(
                "find ref {ref_name}: {e}"
            )));
        }
    };
    let id = reference.into_fully_peeled_id().map_err(|e| {
        memstead_base::backend::BackendError::Other(format!("peel {ref_name}: {e}"))
    })?;
    let object = id.object().map_err(|e| {
        memstead_base::backend::BackendError::Other(format!("read obj {ref_name}: {e}"))
    })?;
    let commit = object.try_into_commit().map_err(|e| {
        memstead_base::backend::BackendError::Other(format!("{ref_name} is not a commit: {e}"))
    })?;
    let tree = commit.tree().map_err(|e| {
        memstead_base::backend::BackendError::Other(format!("read tree {ref_name}: {e}"))
    })?;
    let entry = match tree.lookup_entry_by_path(path) {
        Ok(Some(e)) => e,
        Ok(None) => return Ok(None),
        Err(e) => {
            return Err(memstead_base::backend::BackendError::Other(format!(
                "lookup {ref_name}:{path}: {e}"
            )));
        }
    };
    let blob = entry.object().map_err(|e| {
        memstead_base::backend::BackendError::Other(format!("read blob {ref_name}:{path}: {e}"))
    })?;
    Ok(Some(blob.data.clone()))
}

/// Build the [`memstead_base::Provenance`] records of a parsed commit
/// note. Best-effort: unrecognised verbs map to `Update`, missing actors
/// to `Unknown`, malformed client trailers drop the field. Matches the
/// folder backend's tolerant-reader stance.
///
/// A commit that names its entities in an `Entities:` trailer (a batch)
/// gives one record per id: each under its own id, with the note of its
/// `<id>: ` line, and with the kind of the batch's verb (`batch-create`
/// is `Create`, `batch-update` `Update`, `batch-relate` `Relate`). The
/// subject's remainder (`(2 entities)`) is no entity id, so no record is
/// keyed by it. Any other commit gives the one record of its subject.
fn commit_note_to_provenance(
    n: crate::ops::agent_notes::CommitNote,
) -> Vec<memstead_base::Provenance> {
    let verb = n
        .tool_verb
        .as_deref()
        .map(|v| v.strip_prefix("batch-").unwrap_or(v));
    let kind = verb
        .and_then(memstead_base::ProvenanceKind::parse)
        .unwrap_or(memstead_base::ProvenanceKind::Update);
    let actor = n
        .actor
        .as_deref()
        .and_then(memstead_base::vcs::Actor::from_trailer)
        .unwrap_or(memstead_base::vcs::Actor::Unknown);
    let client = n
        .client
        .as_deref()
        .and_then(memstead_base::vcs::parse_client_id);
    let timestamp = if n.timestamp >= 0 {
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(n.timestamp as u64)
    } else {
        std::time::UNIX_EPOCH
    };
    let record = |entity: Option<String>, note: Option<String>| {
        let mut record =
            memstead_base::Provenance::new(timestamp, kind, entity, actor, client.clone(), note);
        if let Some(id) = &n.logical_operation_id {
            record = record.with_logical_operation_id(id.clone());
        }
        if let Some(role) = n
            .role
            .as_deref()
            .and_then(memstead_base::vcs::Role::from_wire)
        {
            record = record.with_role(role);
        }
        record.with_identity(n.identity.clone())
    };
    if n.entity_ids.is_empty() {
        return vec![record(n.entity_id.clone(), n.note.clone())];
    }
    n.entity_ids
        .iter()
        .map(|id| {
            let prefix = format!("{id}: ");
            let note = n.note.as_deref().and_then(|note| {
                note.lines()
                    .find_map(|l| l.strip_prefix(&prefix))
                    .map(str::to_string)
            });
            record(Some(id.clone()), note)
        })
        .collect()
}

/// Refresh the working tree and index from `HEAD` when the just-
/// written `ref_name` matches the symbolic ref `HEAD` resolves to.
///
/// Engine writes go through `gix::Repository::commit_as`, which
/// advances the target ref in the object store but never touches the
/// index or the working tree. On a non-bare repo (the shape humans
/// open in GitHub Desktop) that drift surfaces as a spurious "deleted"
/// diff against every file the engine just wrote — and clicking
/// "commit" on that diff silently undoes the engine's work. Running
/// `git read-tree --reset -u HEAD` after each on-checked-out-branch
/// commit closes the drift. The `--reset -u` combination updates
/// tracked-file state to match HEAD and removes tracked files HEAD
/// no longer knows about; truly-untracked files in the working tree
/// are left alone.
///
/// Short-circuits as `Ok(())` when:
/// - the repo is bare (no working tree to sync);
/// - HEAD is detached, absent, or unreadable (no symbolic ref to
///   compare — a corrupted `.git/HEAD` is its own problem and should
///   not conflate with a write failure when the commit landed
///   durably);
/// - HEAD's full ref name does not match `ref_name` (we wrote to a
///   branch other than the checked-out one — syncing would clobber
///   the user's checked-out tree with content from a different
///   branch).
///
/// Spawn failure or non-zero exit maps to
/// [`BackendError::Io`] with the workdir and the captured stderr
/// in the message, plus an actionable hint pointing the caller at
/// `git -C <workdir> reset --hard HEAD` for manual recovery (the
/// commit itself already landed successfully — a sync failure leaves
/// the object store correct but the working tree stale).
///
/// Cross-process coordination is out of scope: when two engine
/// processes write the same ref concurrently, the worktree converges
/// to whoever's `read-tree` ran last; intermediate readers may see a
/// mix. Single-process engines today; the open seam is documented in
/// `mem-repo-write-cutover`'s "Open seams" section.
/// Whether a failed commit failed on the ref transaction's
/// compare-and-swap: the ref moved since the snapshot
/// (`ReferenceOutOfDate`), or a ref the writer expected absent now
/// exists (`MustNotExist`). gix 0.89 carries the cause inside its one
/// error type; any other cause is not a CAS conflict.
/// Whether a commit failed because its ref could not be prepared for
/// the edit: the lock on the ref, or on `packed-refs`, was held by
/// another process past the library's short wait. Call it only for a
/// failure that is no compare-and-swap conflict, which the library
/// reports under the same heading.
fn ref_edit_was_blocked<E: std::fmt::Display + std::fmt::Debug>(e: &E) -> bool {
    const CAUSES: [&str; 2] = [
        "Could not prepare reference edit",
        "Could not lock packed refs",
    ];
    let said = format!("{e} {e:?}");
    CAUSES.iter().any(|cause| said.contains(cause))
}

fn is_ref_cas_conflict(e: &gix::Error) -> bool {
    use gix::refs::file::transaction::prepare::{MustNotExist, ReferenceOutOfDate};
    e.downcast_any_ref::<ReferenceOutOfDate>().is_some()
        || e.downcast_any_ref::<MustNotExist>().is_some()
}

/// git's default for `gc.auto`: the number of loose objects past which
/// `git gc --auto` packs.
const GIT_GC_AUTO_DEFAULT: i64 = 6700;

/// How long a write waits for the `git gc --auto` process it started.
/// git detaches the pack itself unless its configuration says
/// otherwise, so the process usually ends at once; where it does not,
/// the write stops waiting here and the pack runs on.
const PACK_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// How often one process asks git to pack one git directory. A pack
/// that is under way, or one git declines for now, would otherwise be
/// asked for again by every write past the threshold.
const PACK_PAUSE: std::time::Duration = std::time::Duration::from_secs(5);

/// When this process last asked git to pack each git directory.
static LAST_PACK: Mutex<Option<HashMap<PathBuf, std::time::Instant>>> = Mutex::new(None);

/// Start git's automatic maintenance for the git directory of `repo`
/// once enough loose objects have gathered there.
///
/// The engine writes with the git library, and git packs a repository
/// only from its own commands, so a mem-repo that is only ever written
/// by the engine would keep every object loose. The pack itself is
/// `git gc --auto`, run by the `git` binary: git's configuration of
/// that directory decides whether and how (`gc.auto`, with `0` to
/// switch it off; `gc.autoDetach`; `gc.pruneExpire`). An object a write
/// has stored and not yet referenced is protected by git's prune grace,
/// which is why no expiry is given here.
///
/// The engine passes no setting of its own. A pack may pack the refs
/// too; the engine's ref lookups stay current while it does
/// ([`crate::vcs::RefRead`]).
///
/// The decision to start a process at all is cheap and is git's own
/// estimate: the loose objects whose hash begins with `17` stand for
/// one in 256. No process is started below the threshold. Whether a
/// pack is already under way, or was tried and is not to be tried again
/// yet, is git's to judge; this process only does not ask more often
/// than every few seconds.
///
/// Nothing here is a write's failure: no `git` on the path, a `git`
/// that fails, a pack that takes long. The commit has landed.
fn pack_if_due(repo: &gix::Repository) {
    let auto = repo
        .config_snapshot()
        .integer("gc.auto")
        .unwrap_or(GIT_GC_AUTO_DEFAULT);
    if auto <= 0 {
        return;
    }
    let threshold = (auto as u64).div_ceil(256);
    let gitdir = repo.common_dir();
    let Ok(bucket) = std::fs::read_dir(gitdir.join("objects").join("17")) else {
        return;
    };
    let loose = bucket
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            name.len() == 38
                && name
                    .to_string_lossy()
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit())
        })
        .count() as u64;
    if loose <= threshold {
        return;
    }
    if let Ok(mut last) = LAST_PACK.lock() {
        let last = last.get_or_insert_with(HashMap::new);
        if last.get(gitdir).is_some_and(|at| at.elapsed() < PACK_PAUSE) {
            return;
        }
        last.insert(gitdir.to_path_buf(), std::time::Instant::now());
    }
    let child = std::process::Command::new("git")
        .arg("--git-dir")
        .arg(gitdir)
        .args(["gc", "--auto", "--quiet"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return;
    };
    let started = std::time::Instant::now();
    while started.elapsed() < PACK_WAIT {
        match child.try_wait() {
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
            _ => return,
        }
    }
}

fn sync_index_and_worktree(repo: &gix::Repository, ref_name: &str) -> Result<(), BackendError> {
    let Some(workdir) = repo.workdir() else {
        return Ok(());
    };
    // `BStr: PartialEq<str>` is byte-exact, which matches the
    // engine's `refs/heads/<branch>` naming convention — non-ASCII
    // drift here is a real bug worth catching, not something to
    // normalise away. A `head_name()` failure (corrupted `.git/HEAD`,
    // permissions error) short-circuits the sync rather than
    // surfacing as a write failure: the commit already landed
    // durably, and a malformed HEAD will be diagnosed via the next
    // `git status` the operator runs.
    let head_matches = matches!(repo.head_name(), Ok(Some(name)) if name.as_bstr() == ref_name);
    if !head_matches {
        return Ok(());
    }

    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(workdir)
        .args(["read-tree", "--reset", "-u", "HEAD"])
        // Never prompt: a misconfigured `core.askpass` or
        // `credential.helper` could otherwise stall the sync forever
        // on a misrouted code path.
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| {
            std::io::Error::other(format!(
                "worktree sync: spawn `git -C {} read-tree --reset -u HEAD`: {e}; \
                 commit already landed in the object store, recover with \
                 `git -C {} reset --hard HEAD`",
                workdir.display(),
                workdir.display()
            ))
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(BackendError::Io(std::io::Error::other(format!(
            "worktree sync: `git -C {} read-tree --reset -u HEAD` failed (status {}): {}; \
             commit already landed in the object store, recover with \
             `git -C {} reset --hard HEAD` (or remove a stale \
             `<workdir>/.git/index.lock` if one exists)",
            workdir.display(),
            output.status,
            stderr.trim(),
            workdir.display()
        ))));
    }
    Ok(())
}

/// Deterministic committer identity — must stay byte-for-byte aligned
/// with [`crate::vcs::COMMITTER_NAME`] / `COMMITTER_EMAIL`. Re-declared
/// here as private constants to keep the `vcs` module's public surface
/// minimal; the alignment is locked by the
/// `git_tree_writer_blob_oid_matches_disk_oid` test below, which only
/// passes when both adapters produce byte-identical commit objects.
const COMMITTER_NAME: &str = "engine";
const COMMITTER_EMAIL: &str = "noreply@memstead.com";

/// One blob entry returned by [`read_branch_blobs`] — the
/// mem-relative forward-slash path and the blob bytes. The list is
/// sorted by `path` so callers (e.g. archive emitters) get
/// deterministic ordering without a re-sort.
#[derive(Debug, Clone)]
pub struct BranchBlob {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// Errors surfaced by [`read_branch_blobs`]. Wraps the gix repo /
/// reference / object operations so callers can map a missing branch
/// or a malformed object to a structured error without re-importing
/// gix's error types.
#[derive(Debug, thiserror::Error)]
pub enum BranchReadError {
    #[error("git-tree reader: open repo at {path}: {source}")]
    Open {
        path: String,
        #[source]
        source: gix::Error,
    },
    #[error("git-tree reader: branch {ref_name} not found")]
    BranchMissing { ref_name: String },
    #[error("git-tree reader: resolve branch {ref_name}: {message}")]
    Resolve { ref_name: String, message: String },
    #[error("git-tree reader: read object: {message}")]
    Read { message: String },
}

/// Walk every blob in the tree pointed at by `<gitdir>:<ref_name>`'s
/// commit and return their (path, bytes) pairs sorted by path. The
/// branch tip's commit is peeled to a tree, then the tree is recursed
/// breadth-first. Subtrees are descended; symlinks and non-blob entries
/// are skipped (mem content is regular files only).
///
/// `ref_name` is the fully-qualified ref form, e.g.
/// `refs/heads/<mem>` for mem-content reads or `refs/heads/main`
/// for schema/config reads against the `mem-repo-git` repo.
///
/// A missing ref returns [`BranchReadError::BranchMissing`] so callers
/// can distinguish "branch never created" from "branch exists but is
/// empty" — the latter returns `Ok(vec![])`.
pub fn read_branch_blobs(
    gitdir: &Path,
    ref_name: &str,
) -> Result<Vec<BranchBlob>, BranchReadError> {
    let repo = gix::open(gitdir).map_err(|e| BranchReadError::Open {
        path: gitdir.display().to_string(),
        source: e,
    })?;
    let mut reference = match repo
        .fresh_ref(ref_name)
        .map_err(|e| BranchReadError::Resolve {
            ref_name: ref_name.to_string(),
            message: e.to_string(),
        })? {
        Some(r) => r,
        None => {
            return Err(BranchReadError::BranchMissing {
                ref_name: ref_name.to_string(),
            });
        }
    };
    let id = reference
        .peel_to_id()
        .map_err(|e| BranchReadError::Resolve {
            ref_name: ref_name.to_string(),
            message: e.to_string(),
        })?;
    read_commit_blobs_in(&repo, id.detach())
}

/// Every blob under one commit's tree, by commit id rather than by
/// ref: the form a reader holding a snapshotted parent uses so that
/// its rows come from the same commit its staged writes compose onto.
pub fn read_commit_blobs(
    gitdir: &Path,
    commit: gix::ObjectId,
) -> Result<Vec<BranchBlob>, BranchReadError> {
    let repo = gix::open(gitdir).map_err(|e| BranchReadError::Open {
        path: gitdir.display().to_string(),
        source: e,
    })?;
    read_commit_blobs_in(&repo, commit)
}

fn read_commit_blobs_in(
    repo: &gix::Repository,
    id: gix::ObjectId,
) -> Result<Vec<BranchBlob>, BranchReadError> {
    let commit = repo
        .find_object(id)
        .map_err(|e| BranchReadError::Read {
            message: format!("open commit {id}: {e}"),
        })?
        .into_commit();
    let tree = commit.tree().map_err(|e| BranchReadError::Read {
        message: format!("peel commit to tree: {e}"),
    })?;

    let mut rows: Vec<TreeEntry> = Vec::new();
    walk_tree(repo, &tree, "", &mut rows)?;
    let mut out: Vec<BranchBlob> = Vec::with_capacity(rows.len());
    for (path, bytes) in rows {
        let bytes = bytes.map_err(|message| BranchReadError::Read { message })?;
        out.push(BranchBlob { path, bytes });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// One blob of a commit's tree: its path and its bytes, or why they could
/// not be read.
pub type TreeEntry = (String, Result<Vec<u8>, String>);

/// Every blob under one commit's tree with its own outcome: a blob that
/// cannot be read is that path's error, never the whole read's. A tree
/// that cannot be read stays the outer error, as nothing under it can be
/// listed.
pub fn read_commit_entries(
    gitdir: &Path,
    id: gix::ObjectId,
) -> Result<Vec<TreeEntry>, BranchReadError> {
    let repo = gix::open(gitdir).map_err(|e| BranchReadError::Open {
        path: gitdir.display().to_string(),
        source: e,
    })?;
    let commit = repo
        .find_object(id)
        .map_err(|e| BranchReadError::Read {
            message: format!("open commit {id}: {e}"),
        })?
        .into_commit();
    let tree = commit.tree().map_err(|e| BranchReadError::Read {
        message: format!("peel commit to tree: {e}"),
    })?;
    let mut rows = Vec::new();
    walk_tree(&repo, &tree, "", &mut rows)?;
    Ok(rows)
}

fn walk_tree(
    repo: &gix::Repository,
    tree: &gix::Tree<'_>,
    prefix: &str,
    out: &mut Vec<TreeEntry>,
) -> Result<(), BranchReadError> {
    use gix::objs::tree::EntryKind;
    let iter = tree.iter();
    for entry_res in iter {
        let entry = entry_res.map_err(|e| BranchReadError::Read {
            message: format!("decode tree entry: {e}"),
        })?;
        let name = entry.filename().to_string();
        let full = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        match entry.mode().kind() {
            EntryKind::Blob | EntryKind::BlobExecutable => {
                let bytes = repo
                    .find_object(entry.oid())
                    .map(|object| object.data.clone())
                    .map_err(|e| format!("read blob {full}: {e}"));
                out.push((full, bytes));
            }
            EntryKind::Tree => {
                let subtree = repo
                    .find_object(entry.oid())
                    .map_err(|e| BranchReadError::Read {
                        message: format!("read subtree {full}: {e}"),
                    })?
                    .into_tree();
                walk_tree(repo, &subtree, &full, out)?;
            }
            // Symlinks and commits (submodules) — mem content is
            // regular files only; ignore.
            EntryKind::Link | EntryKind::Commit => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
