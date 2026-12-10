//! `MemBackend` — uniform trait surface over folder, git-branch,
//! and archive storage.
//!
//! Bytes-level: list / read / write / delete / move / commit /
//! append-provenance / read-provenance. The one-engine architecture
//! that the workspace-store rebuild produces sits above this trait;
//! entity-mutation logic, validation, the in-memory store, and the
//! search index live in one place regardless of which backend serves
//! a given mount.
//!
//! This is the one write-side abstraction: the earlier writer
//! trait (four write methods, its own error type) was folded into it on
//! 2026-09-11, so a backend implements one trait and raises one error
//! type, [`BackendError`].
//!
//! ## Per-backend write semantics
//!
//! - **Folder** — writes buffer in memory; commit lands them in the
//!   mem's directory behind one commit point (contents synced beside
//!   their targets, then a durable commit record, then the moves into
//!   place) and returns a synthetic id (no history). A commit that is
//!   cut off after its commit point is completed by the next load.
//! - **Git-branch** — writes buffer in memory, commit produces a real
//!   git commit on the per-mem branch with the trailer block.
//! - **Archive** — writes return [`BackendError::Sealed`] without
//!   touching disk. Read methods return live content from inside the
//!   sealed `.mem` zip.

use std::path::{Path, PathBuf};

use crate::provenance::Provenance;
use crate::storage::CommitId;
use crate::vcs::CommitContext;

/// One row of [`MemBackend::read_all_entities`]: the mem-relative
/// path and either its bytes or the failure reading them.
pub type EntityRead = (PathBuf, Result<Vec<u8>, BackendError>);

/// The per-path form of [`MemBackend::read_all_entities`]: list, then
/// read each path through the backend's own `read_entity`, so the
/// pending-buffer precedence and snapshot rules of that method hold
/// row by row. The trait default, and the route a one-walk backend
/// falls back to while a transaction is staged.
pub fn read_entities_one_by_one<B: MemBackend + ?Sized>(
    backend: &B,
) -> Result<Vec<EntityRead>, BackendError> {
    let paths = backend.list_entities()?;
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        match backend.read_entity(&path) {
            Ok(Some(bytes)) => out.push((path, Ok(bytes))),
            // Listed-but-absent: list/read race. Skip silently.
            Ok(None) => {}
            Err(e) => out.push((path, Err(e))),
        }
    }
    Ok(out)
}

/// Mem-backend trait. Implementations live next to the backend's
/// other code (folder under `crate::storage::filesystem`; git-branch
/// in the renamed-from-`memstead-git-branch` crate; archive under the
/// archive read-paths in `crate::entity` once that wiring lands).
///
/// Methods are not split into `Read` / `Write` sub-traits because
/// the engine's mutation paths frequently need both surfaces on the
/// same backend handle (read current bytes, validate, write new
/// bytes). Backends that cannot write return [`BackendError::Sealed`]
/// from the write methods — typed and stable so callers branch on
/// the discriminant rather than parsing a message string.
pub trait MemBackend: Send + Sync {
    /// Mem-relative paths of every entity-bearing file the backend
    /// holds. Order is not specified; callers that need stable
    /// ordering sort.
    fn list_entities(&self) -> Result<Vec<PathBuf>, BackendError>;

    /// Read raw bytes at `rel_path`. `Ok(None)` for a missing path
    /// (idempotent reads); `Err` for IO or backend-specific failures.
    fn read_entity(&self, rel_path: &Path) -> Result<Option<Vec<u8>>, BackendError>;

    /// Does storage hold an entity at `rel_path`? A pure existence
    /// probe — the write-time cross-mem target check's primitive:
    /// callers verifying a reference into a mem that
    /// is not loaded ask storage directly instead of forcing the mem's
    /// full load. The answer observes the same pending-buffer
    /// precedence as [`Self::read_entity`] (a staged upsert exists, a
    /// staged delete does not).
    ///
    /// The default reads the bytes and drops them — correct
    /// everywhere, cheap nowhere. Backends with a cheaper metadata
    /// answer override it: the folder backend asks the filesystem
    /// (`symlink_metadata`, no open), the git-branch backend stops at
    /// the tree entry (`lookup_entry_by_path`, never the blob read —
    /// the public listing walk reads every blob and is the wrong
    /// primitive for this question).
    fn entity_exists(&self, rel_path: &Path) -> Result<bool, BackendError> {
        Ok(self.read_entity(rel_path)?.is_some())
    }

    /// Every entity-bearing file with its bytes, in one pass — the
    /// primitive a whole-mem load (boot, reload) asks for. One row per
    /// listed path: `Ok(bytes)` or the per-path read failure, so a
    /// caller can carry on past one unreadable entity; a path listed
    /// but gone by read time is dropped (list/read race). The outer
    /// `Err` is a listing failure. Order is not specified.
    ///
    /// The default walks `list_entities` and reads each path — correct
    /// everywhere, and on a backend whose per-path read re-resolves
    /// its snapshot it is quadratic: the git-branch backend's
    /// `read_entity` opens the repository, peels the ref and inflates
    /// the root tree on every call, so a 7,500-entity boot inflated a
    /// 7,500-entry tree 7,500 times (96 % of the measured boot,
    /// 2026-09-10). Backends with a one-walk answer override it.
    fn read_all_entities(&self) -> Result<Vec<EntityRead>, BackendError> {
        read_entities_one_by_one(self)
    }

    /// Does the storage location this backend names exist at all: the
    /// branch ref, the folder, the archive file? Distinct from "holds
    /// no entities": a mount whose branch was never created and a mount
    /// whose branch is empty both list zero entities, and only this
    /// probe tells them apart. Boot asks it to raise `MOUNT_UNBACKED`
    /// with the right reason (`missing_ref` / `missing_path` versus
    /// `empty`); before it existed, a mount pointing at a branch that
    /// did not exist sat in the writable roster with zero entities and
    /// no warning. The default says `true` (in-memory and test
    /// backends have nothing to be missing).
    fn storage_present(&self) -> Result<bool, BackendError> {
        Ok(true)
    }

    /// Upsert `content` at `rel_path`. Pending until [`Self::commit`].
    fn write_entity(&self, rel_path: &Path, content: &[u8]) -> Result<(), BackendError>;

    /// Remove `rel_path`. Idempotent: no-op when the path is already
    /// absent. Pending until [`Self::commit`].
    fn delete_entity(&self, rel_path: &Path) -> Result<(), BackendError>;

    /// Rename `from` to `to`. Pending until [`Self::commit`]. Errors
    /// when `to` already exists.
    fn move_entity(&self, from: &Path, to: &Path) -> Result<(), BackendError>;

    /// Discard every pending (uncommitted) mutation, returning the
    /// staging buffer to empty *without* producing a commit. The
    /// transactional escape hatch for stage-then-commit callers:
    /// the atomic `batch_update` stages each item's write into the
    /// pending set, and when a later item fails validation it calls
    /// this to drop the already-staged writes rather than commit a
    /// half-applied batch. Idempotent — discarding an empty buffer
    /// is a no-op.
    ///
    /// Default impl is a no-op: backends that never stage writes
    /// (archive / any sealed backend) have no buffer to clear. The
    /// folder and git-branch backends override to clear their
    /// pending buffer (the git-branch backend also drops the
    /// captured parent snapshot, symmetric with what `commit` does
    /// on success).
    fn discard_pending(&self) -> Result<(), BackendError> {
        Ok(())
    }

    /// Flush pending mutations into a single commit. Returns the
    /// resulting opaque [`CommitId`]; backends without history
    /// return a synthetic id (UNIX-nanos + counter, hex) so callers
    /// always get a non-empty cursor.
    fn commit(&self, message: &str, ctx: &CommitContext<'_>) -> Result<CommitId, BackendError>;

    /// Commit pending mutations with a parent-ref pinning guard.
    /// When `expected_parent` is `Some`, the backend MUST refuse the
    /// commit (`Err(BackendError::ParentMismatch { ... })`) if its
    /// current head no longer matches the supplied ref — a sibling
    /// writer advanced the on-disk state between the snapshot the
    /// caller pinned and now. When `expected_parent` is `None`, the
    /// call is equivalent to [`Self::commit`].
    ///
    /// Used by atomic multi-file mutations (notably the planned
    /// referrer-rewriting rename) to surface drift mid-operation
    /// rather than between operations. Backends without history
    /// (folder, archive) inherit the default impl: they ignore
    /// `expected_parent` because there's no concept of a parent to
    /// pin against — drift detection on those mounts is a no-op
    /// today and stays a no-op here. The git-branch backend
    /// overrides to check the per-mem branch tip and surfaces
    /// the mismatch with a typed error the engine layer can map to
    /// `MEM_RELOADED` / `RENAME_PARTIAL_FAILURE`.
    ///
    /// Default impl: ignore `expected_parent` and delegate to
    /// [`Self::commit`]. Bisect-safe — existing callers using
    /// `Self::commit` directly are unaffected.
    fn commit_with_expected_parent(
        &self,
        message: &str,
        ctx: &CommitContext<'_>,
        _expected_parent: Option<&str>,
    ) -> Result<CommitId, BackendError> {
        self.commit(message, ctx)
    }

    /// Stage a [`Provenance`] record so it lands with the next
    /// [`Self::commit`] and never without it: the record of a write
    /// belongs to that write. Pending like the entity writes, and
    /// dropped by [`Self::discard_pending`] and by a failed commit.
    ///
    /// Required, with no default, so a wrapping backend cannot forward
    /// the entity writes and silently keep the record to itself.
    /// Persistence form differs per backend: the folder backend lands
    /// the ledger line inside the commit, the git-branch backend
    /// accepts and drops the record because its commit object already
    /// carries the same data.
    fn stage_provenance(&self, record: &Provenance) -> Result<(), BackendError>;

    /// Append a [`Provenance`] record to the backend's mutation log at
    /// once, outside any commit: the form for an event that writes no
    /// file (dropping a stub, a review mark). A record that describes a
    /// commit goes through [`Self::stage_provenance`] instead.
    /// Persistence form differs per backend — JSONL line, commit
    /// trailer, etc. — but the in-memory shape is identical.
    fn append_provenance(&self, record: &Provenance) -> Result<(), BackendError>;

    /// Bring storage to a whole state before it is read: finish a
    /// commit that was decided and then cut off before every file was
    /// in place, and remove what an attempt that never reached its
    /// commit point left behind. Every load calls it first, so loading
    /// a mem is the recovery and no half-applied commit is ever served.
    ///
    /// `Ok(Some(_))` names the commit that was completed; `Ok(None)`
    /// means storage was whole already. The default is `Ok(None)`: a
    /// backend whose commit is one indivisible step (the git-branch
    /// ref update, the in-memory swap) has nothing to finish.
    fn complete_interrupted_commit(&self) -> Result<Option<CompletedCommit>, BackendError> {
        Ok(None)
    }

    /// How long a load or a direct read of this backend waits for the
    /// mem's write lock while a decided commit is unapplied in storage:
    /// the workspace's write-lock deadline, `None` to wait without
    /// bound. The engine hands it to every backend it serves, before
    /// the first load and whenever the setting changes. The default
    /// ignores it: a backend whose commit is one indivisible step never
    /// waits there.
    fn set_lock_wait(&self, _limit: Option<std::time::Duration>) {}

    /// The wait [`Self::set_lock_wait`] governs, as it stands: `None`
    /// for a backend that never waits there, `Some(None)` for a wait
    /// without bound, `Some(Some(limit))` otherwise.
    fn lock_wait(&self) -> Option<Option<std::time::Duration>> {
        None
    }

    /// Read provenance entries since `cursor` (opaque,
    /// backend-defined: a commit SHA for git-branch, an RFC-3339
    /// timestamp for folder, ignored for archive). `None` cursor
    /// means "from the beginning".
    fn read_provenance(&self, cursor: Option<&str>) -> Result<Vec<Provenance>, BackendError>;

    /// Opaque cursor pointing at the backend's current state. The
    /// engine compares against a per-mount cached cursor to detect
    /// drift — a sibling writer (another `Engine` instance, an
    /// out-of-band `git pull`, etc.) advancing the on-disk state past
    /// what the engine last read. Backends without history (folder,
    /// archive) inherit the default impl returning `Ok(None)`; the
    /// engine treats `None` as "no drift signal available" and skips
    /// drift detection for that mount. The git-branch backend
    /// overrides to return the per-mem branch tip's commit SHA hex;
    /// the filesystem backend overrides to return the changelog's
    /// last-line timestamp cursor (folder mems with no changelog yet
    /// keep `None`). Archive and in-memory backends stay on the
    /// default.
    ///
    /// Returning `Err` is reserved for backend-internal failures
    /// (refdb hiccup, archive read failure, etc.). A failed probe never
    /// fails the read it accompanies, and it is never taken for "no
    /// drift" either: the engine reloads the mem, and a write waits
    /// until a reload has succeeded.
    fn current_head(&self) -> Result<Option<String>, BackendError> {
        Ok(None)
    }

    /// The file whose exclusive OS lock serialises writers to this mem
    /// across processes. The engine holds it from the drift reload
    /// through the hash compare to the commit, so a sibling process can
    /// never land a write between this process's check and its own
    /// write. Without it, two processes holding the same stale hash
    /// could both pass the compare and the later commit would silently
    /// overwrite the earlier one. `None` means the backend has no
    /// shared on-disk state to protect (archive, in-memory); the
    /// default.
    fn write_lock_path(&self) -> Option<std::path::PathBuf> {
        None
    }

    /// Read the per-mem `.memstead/config.json` payload, if any.
    ///
    /// Returns the raw bytes the backend has for the mem's
    /// config. The engine parses via
    /// [`memstead_schema::config::parse_mem_config`] and stores the
    /// result on the [`crate::Engine::mem_config_for`] accessor.
    ///
    /// Default impl returns `Ok(None)` — backends that don't
    /// surface a config (or haven't yet implemented this primitive)
    /// inherit and signal "no config available". The engine
    /// treats `None` the same as a parse failure: `mem_config_for`
    /// returns `None` for the affected mem, and consumers
    /// (`memstead_health { include_config: true }`) emit empty
    /// `writeGuidance` + `extra` blocks for that mem.
    ///
    /// Mirrors the pattern of [`Self::current_head`] —
    /// backend-internal capability with a sensible no-op default.
    ///
    /// Implementations:
    /// - Folder backend reads `<root>/.memstead/config.json`.
    /// - Archive backend reads `.memstead/config.json` from inside the
    ///   zip.
    /// - Git-branch backend reads `__MEMSTEAD:mems/<mem>/config.json`.
    fn read_mem_config(&self) -> Result<Option<Vec<u8>>, BackendError> {
        Ok(None)
    }

    /// Opaque cursor over what [`Self::read_mem_config`] would return:
    /// it differs from an earlier answer whenever the mem's
    /// configuration may have changed since, and answers "nothing moved"
    /// without reading the configuration where storage allows. The
    /// engine keeps the last answer per mount and reads the
    /// configuration only when this one differs, to follow a schema pin
    /// another workspace moved where the mem lives.
    ///
    /// `Ok(None)` (the default) means the backend has no such signal:
    /// nobody but the mounting engine changes the configuration (archive,
    /// in-memory), and the engine asks no further.
    ///
    /// Implementations:
    /// - Git-branch backend: the tip of the git directory's
    ///   schema-and-config ref, which every configuration write of every
    ///   mem in that directory moves.
    /// - Folder backend: a hash of `<root>/.memstead/config.json`.
    fn config_head(&self) -> Result<Option<String>, BackendError> {
        Ok(None)
    }

    /// Read the optional authoring-provenance payload
    /// (`.memstead/provenance.json`) the archive carries, if any.
    ///
    /// Returns the raw bytes the engine parses into a
    /// [`memstead_schema::ArchiveProvenance`] and surfaces via
    /// [`crate::Engine::archive_provenance_for`]. Default impl returns
    /// `Ok(None)` — a backend with no provenance member (a pre-provenance
    /// archive, the folder/git-branch backends until their read paths
    /// lift) inherits and signals "provenance absent". Mirrors
    /// [`Self::read_mem_config`].
    fn read_archive_provenance(&self) -> Result<Option<Vec<u8>>, BackendError> {
        Ok(None)
    }

    /// Read the optional sealed check-records member
    /// (`.memstead/checks.json`) the archive carries, if any.
    ///
    /// Returns the raw bytes the engine parses into a
    /// [`crate::check::SealedChecks`] and derives check state from on an
    /// archive mount ([`crate::Engine::archive_checks_for`]). Default
    /// impl returns `Ok(None)`: a writable backend never carries the
    /// member (its check rows live in its store's checks ref or the
    /// workspace's ledger file), and an
    /// archive sealed without records signals "no records sealed".
    fn read_archive_checks(&self) -> Result<Option<Vec<u8>>, BackendError> {
        Ok(None)
    }

    /// Read the engine-owned proposal record
    /// ([`crate::ops::proposal::PROPOSAL_RECORD_PATH`]) bytes, if any:
    /// the sidecar a proposal merge writes on the target branch, keyed
    /// by proposal id with every disposition. The default reads the
    /// path through [`Self::read_entity`], which is the git-branch
    /// backend's tree read; the archive backend overrides to read the
    /// sealed member. `Ok(None)` for a mem no proposal was ever merged
    /// into.
    fn read_proposal_record(&self) -> Result<Option<Vec<u8>>, BackendError> {
        self.read_entity(Path::new(crate::ops::proposal::PROPOSAL_RECORD_PATH))
    }

    /// Write the per-mem `.memstead/config.json` payload. Symmetric
    /// counterpart to [`Self::read_mem_config`].
    ///
    /// Backends that cannot persist a config (today: archive)
    /// inherit the default and return [`BackendError::Sealed`]. The
    /// engine's create / migrate paths branch on the discriminant
    /// before calling.
    ///
    /// Implementations:
    /// - Folder backend writes `<root>/.memstead/config.json` to disk.
    /// - Git-branch backend writes
    ///   `__MEMSTEAD:mems/<mem>/config.json` (workspace-level ref) —
    ///   its own commit, separate from any per-mem-branch
    ///   mutation.
    /// - Archive backend returns [`BackendError::Sealed`] — sealed
    ///   archives never re-write configs.
    ///
    /// Mirrors the symmetry pattern of
    /// [`Self::read_entity`] / [`Self::write_entity`]: the trait
    /// surface stays balanced so the engine doesn't branch on
    /// backend type for write paths.
    fn write_mem_config(
        &self,
        _bytes: &[u8],
        _ctx: &crate::vcs::CommitContext<'_>,
    ) -> Result<(), BackendError> {
        Err(BackendError::Sealed)
    }

    /// Compare-and-set the mem config: write `bytes` only if the stored
    /// config is still byte-identical to `expected`. Returns `false` without
    /// writing when it is not, so the caller can re-read, re-apply, and retry.
    ///
    /// WHY the trait carries this rather than the engine doing read-then-write
    /// itself: on the git-branch backend the ref update already lands under a
    /// compare-and-set against the observed tip, so a sibling's commit
    /// survives. The folder backend had no such protection, and a plain
    /// `fs::write` between another writer's read and its write is silent loss
    /// with no history to recover from.
    /// Closing that needs the check and the write to be one indivisible step,
    /// which only the backend can arrange.
    ///
    /// `expected` of `None` means "write unconditionally" (a mem that has no
    /// stored config yet). The default compares against
    /// [`Self::read_mem_config`] and then writes, which honours `expected`
    /// but is one step only for a backend with a single writer; every
    /// shipped writable backend overrides it with a compare and a write that
    /// are indivisible.
    fn write_mem_config_cas(
        &self,
        expected: Option<&[u8]>,
        bytes: &[u8],
        ctx: &crate::vcs::CommitContext<'_>,
    ) -> Result<bool, BackendError> {
        if let Some(expected) = expected
            && self.read_mem_config()?.as_deref() != Some(expected)
        {
            return Ok(false);
        }
        self.write_mem_config(bytes, ctx)?;
        Ok(true)
    }

    /// Record provenance for a pipeline-config edit (mediums / facets /
    /// projections / ingests). The canonical pipeline config is a plain
    /// JSON file under `.memstead/` on the workspace root — it has no
    /// commit of its own — so backends with a commit timeline mirror the
    /// edit into their provenance record; the commit is the audit trail,
    /// the disk file stays the read path.
    ///
    /// `edits`: `(config_name, Some(bytes))` upserts the mirrored blob,
    /// `(config_name, None)` removes it (a rename passes both). `kind`
    /// is the primitive's plural (`mediums`, `facets`, `projections`,
    /// `ingests`); `verb` names the operation for the commit subject.
    ///
    /// The default is a successful no-op: folder and archive backends
    /// have no commit timeline, so the note is accepted and dropped —
    /// the same posture as [`Self::write_mem_config_with_note`]. The
    /// git-branch backend overrides this to commit the mirror under
    /// `__MEMSTEAD:pipeline/<kind>/<mem>/<name>.json` with `note` on
    /// the commit body.
    fn record_pipeline_edit(
        &self,
        _kind: &str,
        _edits: &[(String, Option<Vec<u8>>)],
        _ctx: &crate::vcs::CommitContext<'_>,
        _verb: &str,
    ) -> Result<(), BackendError> {
        Ok(())
    }

    /// Read the engine-owned anchors sidecar
    /// ([`crate::anchor::ANCHOR_SIDECAR_PATH`]) bytes, if any.
    ///
    /// The sidecar lives on the mem branch under the `.memstead/`
    /// umbrella every external reader already filters, so it never
    /// surfaces as an entity. Returns the raw bytes the engine parses via
    /// [`crate::anchor::AnchorSidecar::from_bytes`]; `Ok(None)` for a mem
    /// that has never written anchors.
    ///
    /// Default impl returns `Ok(None)` — a backend that does not persist
    /// anchors (a pre-anchor archive, any read-only mount) inherits and
    /// signals "no anchors". Mirrors [`Self::read_mem_config`]. The
    /// git-branch and in-memory backends override to read the sidecar
    /// from their store (pending-buffer precedence, so a staged sidecar
    /// write is visible before its commit).
    fn read_anchors_sidecar(&self) -> Result<Option<Vec<u8>>, BackendError> {
        Ok(None)
    }

    /// Stage a write of the engine-owned anchors sidecar so it rides the
    /// **same commit** as the entity mutation that produced it — the
    /// atomicity guarantee anchors depend on (rename's referrer-rewrite,
    /// delete's anchor removal, and branch_reset's rewind all move
    /// entity + anchor state together).
    ///
    /// Pending until the next [`Self::commit`] — callers stage the entity
    /// write, then the sidecar write, then commit once. Backends that
    /// cannot persist anchors (archive / any sealed backend) inherit the
    /// default returning [`BackendError::Sealed`]; the engine's write
    /// path branches on mount capability before calling. The git-branch
    /// and in-memory backends override to buffer the sidecar under
    /// [`crate::anchor::ANCHOR_SIDECAR_PATH`] in the same pending set the
    /// entity write used.
    fn write_anchors_sidecar(&self, _bytes: &[u8]) -> Result<(), BackendError> {
        Err(BackendError::Sealed)
    }

    /// Every burial-record document the storage holds for this mem
    /// ([`crate::burial`]), each with the mem-relative path it was read
    /// from: the shards under [`crate::burial::BURIAL_SHARD_DIR`] on a
    /// backend that keeps history, the one sealed member on an archive.
    /// What a load reads to know which ids are buried.
    ///
    /// The default is empty: a backend without history writes no record
    /// (its delete is final), so it has none to read. Committed state
    /// only; a write in flight reads its own shard through
    /// [`Self::read_entity`].
    fn read_burial_documents(&self) -> Result<Vec<(String, Vec<u8>)>, BackendError> {
        Ok(Vec::new())
    }

    /// Whether this storage keeps the states a mem went through, so
    /// that what a delete removes from the tip can still be read
    /// ([`Self::read_entity_at`]). `true` only where history is part of
    /// the storage: the git-branch backend. A folder, an in-memory
    /// store and a sealed archive hold one state and nothing behind it;
    /// a delete there is final, and the engine writes no burial record
    /// ([`crate::burial`]).
    fn keeps_history(&self) -> bool {
        false
    }

    /// The bytes `rel_path` held as of the write `at` (a write id this
    /// backend minted: the branch tip a burial record names), or
    /// `Ok(None)` when the storage keeps no history, `at` is not a write
    /// of THIS mem's history, or that state holds no file at the path.
    ///
    /// The second case is a boundary, not a convenience: a record is
    /// data that travels with the mem (a pull, a merge), so the write it
    /// names is checked against the mem's own history before anything
    /// is read. A record cannot be aimed at another mem's commits in the
    /// same store.
    fn read_entity_at(&self, at: &str, rel_path: &Path) -> Result<Option<Vec<u8>>, BackendError> {
        let _ = (at, rel_path);
        Ok(None)
    }

    /// The writes of this mem's own history that changed the bytes at
    /// any of `rel_paths`, newest first, as the write ids this backend
    /// minted: every commit after which a file at one of the paths is
    /// another file than before (created, changed, removed). `Ok(None)`
    /// where the storage keeps no history to read it from.
    ///
    /// This is the storage's own answer to "who wrote this file", and
    /// it depends on no record a writer chose to leave: a write that
    /// rewrote the file is in it whether or not its note names the
    /// entity. Several paths are given for a file that moved (an
    /// entity rename changes its path).
    fn path_history(
        &self,
        rel_paths: &[std::path::PathBuf],
    ) -> Result<Option<Vec<String>>, BackendError> {
        let _ = rel_paths;
        Ok(None)
    }

    /// Every file of this mem with the writes of the mem's own history
    /// that changed its bytes, newest first, keyed by the file's
    /// mem-relative path with forward slashes: for each path, what
    /// [`Self::path_history`] answers for it alone, read in one pass
    /// over the history. A write that joined two lines of history
    /// counts for a path only where it left the file other than every
    /// line it joined had it. `Ok(None)` where the storage keeps no
    /// history to read it from.
    ///
    /// A reader that asks for many entities of one mem (a health pass,
    /// a gates brief) takes this once and not one walk per entity.
    fn file_history(
        &self,
    ) -> Result<Option<std::collections::HashMap<String, Vec<String>>>, BackendError> {
        Ok(None)
    }

    /// Drop every backend-side artifact for this mem — the
    /// symmetric counterpart to the writes performed by
    /// `memstead_mem_create` (entity-seed commit on the per-mem
    /// branch + [`Self::write_mem_config`] on `__MEMSTEAD`). Called by
    /// `memstead_mem_delete` orchestration when `delete_files=true` and
    /// the delete rule matched, to give the backend a chance to
    /// prune ref-store state the engine alone has the git authority
    /// to touch.
    ///
    /// Idempotent: safe to call on a backend whose artifacts already
    /// went away (a sibling engine pruned them, the branch was
    /// deleted manually, etc.). The default impl returns `Ok(())` —
    /// backends whose on-disk state is fully captured by the mem
    /// directory (folder, archive) inherit the no-op. The
    /// orchestrator handles its `remove_dir_all` separately at the
    /// outer layer.
    ///
    /// `ctx` is the deletion's commit context — actor, client, tool,
    /// the agent-authored note, role and identity — so the one commit
    /// a deletion produces carries the same provenance every other
    /// mutation's commit carries. A backend that produces no commit
    /// ignores it.
    ///
    /// Implementations:
    /// - Folder backend keeps the default — its disk state is the
    ///   mem directory, which the orchestrator rmdirs.
    /// - Archive backend keeps the default — sealed archives have
    ///   nothing additional to prune.
    /// - Git-branch backend deletes `refs/heads/<branch_leaf>` and
    ///   commits a tree edit on `refs/heads/__MEMSTEAD` that removes
    ///   `mems/<branch_leaf>/config.json`, with `ctx` formatted into
    ///   the prune commit's message. `<branch_leaf>` is the mem's
    ///   full hierarchical path (e.g. `planning/plan-q4-revamp` or
    ///   the bare `<name>` for flat layouts).
    fn delete_artifacts(&self, ctx: &crate::vcs::CommitContext<'_>) -> Result<(), BackendError> {
        let _ = ctx;
        Ok(())
    }
}

/// A commit [`MemBackend::complete_interrupted_commit`] finished: the
/// mem-relative paths it brought into place, in the commit's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedCommit {
    pub files: Vec<String>,
}

/// Errors surfaced by [`MemBackend`].
///
/// The `Sealed` variant is the typed read-only signal — backends
/// that physically cannot write (archive) return it from every
/// mutating method. Callers (the engine's mutation pipeline) branch
/// on the discriminant before reaching the backend; a `Sealed`
/// reaching this layer is a programming error in the upstream
/// capability check.
#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    /// Backend physically rejects writes. Returned by the archive
    /// backend and any future read-only backend (e.g. registry pin).
    #[error("backend is sealed (writes rejected)")]
    Sealed,
    /// Filesystem IO failure.
    #[error("backend io error: {0}")]
    Io(#[from] std::io::Error),
    /// Commit-time CAS conflict: the backend snapshotted parent commit
    /// `X` at write time, but by commit time the underlying store has
    /// advanced to `current`. Raised by backends that perform
    /// commit-tip CAS (the git-tree backend); the engine maps it onto
    /// its `HashMismatch` envelope so agents see one `HASH_MISMATCH`
    /// code whether the conflict was detected at the entity-hash level
    /// or at the commit level.
    #[error("backend cas conflict: current commit is now {current}")]
    HashMismatch {
        /// New commit identifier observed when the CAS check failed.
        /// Opaque to base callers; the git-tree backend populates it
        /// with a hex commit object id.
        current: CommitId,
    },
    /// Path-related rejection that does not map onto the IO case:
    /// an empty relative path, a path that escapes the mem root, a
    /// move whose source is missing or whose target is already pending.
    #[error("backend path error: {0}")]
    Path(String),
    /// Backend-specific failure not modelled by the variants above.
    /// Carries an agent-readable message; structured backend errors
    /// add their own variant.
    #[error("backend error: {0}")]
    Other(String),
    /// Parent-ref pinning guard tripped on
    /// [`MemBackend::commit_with_expected_parent`] — the backend's
    /// current head no longer matches the caller's `expected_parent`.
    /// A sibling writer (another `Engine` instance, an out-of-band
    /// `git pull`, a manual git operation) advanced the on-disk state
    /// between the snapshot the caller pinned and now. The engine
    /// layer maps this into `MEM_RELOADED` /
    /// `RENAME_PARTIAL_FAILURE` depending on whether other mems
    /// already committed in the same logical operation. Today only
    /// the git-branch backend (planned override) produces this
    /// variant; folder and archive backends inherit the default impl
    /// of `commit_with_expected_parent` which delegates to `commit`
    /// without parent checking.
    #[error(
        "parent-ref mismatch: expected {expected}, found {actual} — sibling writer advanced the mem"
    )]
    ParentMismatch { expected: String, actual: String },
    /// The commit is decided and not yet applied: its record is durable,
    /// and moving its files into place was cut off. Neither a failed
    /// write (resending it would write twice) nor a finished one. The
    /// next load of the mem completes it
    /// ([`MemBackend::complete_interrupted_commit`]).
    #[error(
        "commit is decided and not yet applied; the next load of the mem completes it: {detail}"
    )]
    CommitNotApplied { detail: String },
    /// The commit is in storage and a step the backend runs after it
    /// failed (the git-branch backend's worktree refresh). The caller
    /// reports the write as done and names the step.
    #[error("commit {commit} landed; follow-up step {step} failed: {detail}")]
    FollowUpFailed {
        commit: CommitId,
        step: &'static str,
        detail: String,
    },
}
