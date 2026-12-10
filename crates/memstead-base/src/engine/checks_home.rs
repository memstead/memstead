//! Where check rows live.
//!
//! A git-branch mem keeps its check rows in the store that holds it, on
//! one ref beside its branch and named after it
//! ([`Engine::checks_ref_of`], a tree with one file of transport lines).
//! The rows are the branch's: every workspace that mounts the branch,
//! under whatever name, reads the same rows from there, a rename of the
//! mem moves them with the branch, the rows a deleted mem leaves as its
//! record are set aside when another mem takes its name, a copy of the
//! mem-repo carries them, and adopting the mem into another store
//! brings them along. Each row is read under the name the mem has in
//! the workspace that reads it. A
//! check still writes nothing on the mem's branch: the ref is not a mem,
//! moves no tip a reader or a proposal pins, and touches no content hash.
//!
//! Every other row lives in the workspace's ledger file: a folder mem's,
//! a row recorded through a mount that may not write into its store, and
//! rows a workspace held before the store was the home. A reading folds
//! both ([`crate::check::CheckLedger::composed`]); a row present in both is
//! one row, because a row is its bytes.
//!
//! An append to a store reads the ref's rows, unites the new ones and
//! commits on the tip it read; a commit that lost the race to another
//! process reads again and retries, so concurrent recorders in several
//! engines and several workspaces never lose a row.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::backend::{BackendError, MemBackend};
use crate::check::{CheckLedger, CheckRecord};
use crate::engine::{Engine, EngineError};
use crate::workspace::{MountCapability, MountLifecycle, MountStorage};

/// One store's rows of one mem, and what they were read from: every ref
/// the reading looked at, with the tip it stood at (`None`: the ref did
/// not exist). The rows are read again when any of it differs, a ref
/// that came to be looked at or ceased to be among it.
pub(crate) type CachedRows = (Vec<(String, Option<String>)>, Arc<Vec<CheckRecord>>);

/// The rows each store's checks ref held at the tip they were read at,
/// keyed by (git directory, mem).
#[derive(Debug, Default)]
pub struct ChecksCache {
    pub(crate) rows: HashMap<(PathBuf, String), CachedRows>,
}

/// Where a new check row of a mem is appended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckHome {
    /// The workspace's ledger file.
    File,
    /// The checks ref of the mem in the store at `gitdir`.
    Store { gitdir: PathBuf },
}

/// How often an append to a store retries after another writer moved the
/// ref between the read and the commit.
const STORE_APPEND_ATTEMPTS: u32 = 64;

/// The name of the file a workspace keeps the ledger length in at which
/// it last moved its rows into the stores.
const MIGRATION_MARKER: &str = "store-migrated";

/// What a migration of a workspace's file rows into the stores did, per
/// mem.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MigratedChecks {
    pub mem: String,
    /// Rows the mem's store did not hold before and holds now.
    pub moved: usize,
    /// The file's rows of the mem the store holds after the run, moved
    /// now or before (an earlier run, the automatic one at opening).
    pub held: usize,
}

impl Engine {
    /// A backend over `ref_name` in `gitdir`, for reading and writing a
    /// checks tree. Never mounted, never registered.
    pub(crate) fn checks_ref_backend(
        &self,
        gitdir: &Path,
        ref_name: &str,
    ) -> Result<Box<dyn MemBackend>, EngineError> {
        let mount = crate::workspace::Mount {
            mem: ref_name.to_string(),
            schema: None,
            storage: MountStorage::GitBranch {
                gitdir: gitdir.to_path_buf(),
                branch: ref_name.to_string(),
            },
            capability: MountCapability::Write,
            lifecycle: MountLifecycle::Eager,
            cross_linkable: false,
            migration_target: None,
            check: None,
        };
        self.instantiate_backend(&mount)
            .map_err(|e| EngineError::Mem(format!("checks ref backend: {e}")))
    }

    /// The git directory whose checks ref holds `mem`'s rows: the mount's
    /// for a mounted git-branch mem, the workspace's own mem-repo for a mem
    /// that is not mounted (its rows outlive the mount), none for a folder,
    /// archive or in-memory mount, or where the engine has no git-branch
    /// operations.
    pub(crate) fn checks_store_gitdir(&self, mem: &str) -> Option<PathBuf> {
        let gitdir = match self.mounts.iter().find(|m| m.mount.mem == mem) {
            Some(m) => match &m.mount.storage {
                MountStorage::GitBranch { gitdir, .. } => Some(gitdir.clone()),
                _ => None,
            },
            None => self
                .workspace_root()
                .map(|root| root.join("mem-repo").join(".git"))
                .filter(|g| g.is_dir()),
        }?;
        self.can_hold_store_checks(&gitdir).then_some(gitdir)
    }

    /// The name a mem's check rows are kept under in its store: the
    /// name of the branch the mem lives on, whatever name this
    /// workspace mounts it under. The rows belong to the mem's storage,
    /// so two mounts of one branch read and write one set of rows, and
    /// a mount under another name does not start a second one. For a
    /// mem this workspace does not mount, the name itself.
    pub(crate) fn checks_name_for(&self, mem: &str) -> String {
        self.mounts
            .iter()
            .find(|m| m.mount.mem == mem)
            .and_then(|m| match &m.mount.storage {
                MountStorage::GitBranch { branch, .. } => Some(
                    branch
                        .strip_prefix("refs/heads/")
                        .unwrap_or(branch)
                        .to_string(),
                ),
                _ => None,
            })
            .unwrap_or_else(|| mem.to_string())
    }

    /// The checks ref of `mem` in its store ([`Self::checks_name_for`]).
    pub(crate) fn checks_ref_of(&self, mem: &str) -> String {
        crate::workspace::checks_ref_for_mem(&self.checks_name_for(mem))
    }

    /// Whether this engine can read and write checks refs in `gitdir`: it
    /// has git-branch operations and a backend factory that builds a
    /// git-branch backend (an engine built from the base crate alone
    /// keeps every row in the workspace file).
    fn can_hold_store_checks(&self, gitdir: &Path) -> bool {
        self.git_branch_ops.is_some()
            && self
                .checks_ref_backend(gitdir, &crate::workspace::checks_ref_for_mem("_"))
                .is_ok()
    }

    /// Where a new check row of `mem` is appended: the mem's store when
    /// the mem is a mounted git-branch mem this workspace may write into,
    /// the workspace file otherwise.
    pub(crate) fn check_home(&self, mem: &str) -> CheckHome {
        if self.git_branch_ops.is_none() {
            return CheckHome::File;
        }
        match self.mounts.iter().find(|m| m.mount.mem == mem) {
            Some(m) => match &m.mount.storage {
                MountStorage::GitBranch { gitdir, .. }
                    if m.mount.may_check() && self.can_hold_store_checks(gitdir) =>
                {
                    CheckHome::Store {
                        gitdir: gitdir.clone(),
                    }
                }
                _ => CheckHome::File,
            },
            None => CheckHome::File,
        }
    }

    /// The rows the store at `gitdir` holds for `mem`, read again only
    /// when the ref's tip moved since the last read. A ref that does not
    /// exist holds none; a store that cannot be read is read as holding
    /// none, so a reading degrades to the workspace file's rows.
    pub(crate) fn store_check_rows(&self, gitdir: &Path, mem: &str) -> Arc<Vec<CheckRecord>> {
        let ref_name = self.checks_ref_of(mem);
        let Ok(backend) = self.checks_ref_backend(gitdir, &ref_name) else {
            return Arc::new(Vec::new());
        };
        let Ok(tip) = backend.current_head() else {
            return Arc::new(Vec::new());
        };
        // Everything the rows are read from: the branch-named ref, the
        // refs an earlier engine named after each name this workspace
        // mounts the branch under (with what decides whether such a ref
        // is the mem's: a branch of that name, a delete's marker), and
        // the marker a delete left under the branch's own name.
        let names = self.mount_names_of_the_branch(mem);
        let tip_of = |name: &str| -> Option<String> {
            let hook = self.git_branch_ops.as_ref()?;
            (hook.resolve_ref)(gitdir, name).ok().flatten()
        };
        let vanished = |name: &str| {
            format!(
                "{}{name}",
                crate::workspace::MEMSTEAD_VANISHED_CHECKS_REF_PREFIX
            )
        };
        let own_marker = vanished(&self.checks_name_for(mem));
        let mut read_at = vec![
            (ref_name.clone(), tip.clone()),
            (own_marker.clone(), tip_of(&own_marker)),
        ];
        for name in &names {
            for looked_at in [
                crate::workspace::checks_ref_for_mem(name),
                format!("refs/heads/{name}"),
                vanished(name),
            ] {
                if !read_at.iter().any(|(seen, _)| *seen == looked_at) {
                    let at = tip_of(&looked_at);
                    read_at.push((looked_at, at));
                }
            }
        }
        let key = (gitdir.to_path_buf(), mem.to_string());
        if let Ok(cache) = self.checks_cache.lock()
            && let Some((cached_at, rows)) = cache.rows.get(&key)
            && *cached_at == read_at
        {
            return rows.clone();
        }
        let mut rows = match tip {
            None => Vec::new(),
            Some(_) => backend
                .read_entity(Path::new(crate::workspace::CHECKS_REF_FILE))
                .ok()
                .flatten()
                .map(|bytes| CheckLedger::parse_lines(&bytes))
                .unwrap_or_default(),
        };
        // Rows that stood on the ref when a mem of this name was deleted
        // are that mem's record (the delete marked them). A mem made
        // anew under the name appends to the same ref and reads none of
        // them. The name itself, while no mem answers to it, keeps
        // listing them.
        let mounted = self.mounts.iter().any(|m| m.mount.mem == mem);
        if mounted
            && read_at[1].1.is_some()
            && let Ok(Some(bytes)) =
                self.read_checks_file_at(gitdir, &own_marker, crate::workspace::CHECKS_REF_FILE)
        {
            let of_the_deleted: std::collections::HashSet<String> =
                CheckLedger::parse_lines(&bytes)
                    .iter()
                    .filter_map(|row| serde_json::to_string(row).ok())
                    .collect();
            rows.retain(|row| {
                serde_json::to_string(row).is_ok_and(|line| !of_the_deleted.contains(&line))
            });
        }
        // Rows an earlier engine kept under a mount's name stay the
        // mem's rows: they are read beside the branch's own, whichever
        // of the names this workspace mounts the branch under they were
        // recorded through. A check made through one mount of a branch
        // is a check of the entity for every mount of it.
        for name in self.mount_names_of_the_branch(mem) {
            rows.extend(self.rows_under_the_mount_name(gitdir, &name));
        }
        // Every row of a mem's own checks ref speaks of an entity of that
        // mem, whatever name the mem had when the row was recorded: the
        // ref moves with a mem rename and keeps the rows as they were
        // written. Each is read under the mem's name as it stands, so a
        // check recorded before a rename is still the entity's check.
        for row in &mut rows {
            let id = crate::EntityId(std::mem::take(&mut row.entity));
            row.entity = if id.mem() == mem || id.mem().is_empty() {
                id.0
            } else {
                crate::EntityId::new(mem, id.path()).0
            };
        }
        // A row both refs hold is one row.
        let mut seen = std::collections::HashSet::new();
        rows.retain(|row| serde_json::to_string(row).is_ok_and(|bytes| seen.insert(bytes)));
        let rows = Arc::new(rows);
        if let Ok(mut cache) = self.checks_cache.lock() {
            cache.rows.insert(key, (read_at, rows.clone()));
        }
        rows
    }

    /// The rows an engine before the branch-named ref recorded for a mem
    /// that is mounted under another name than its branch's: they stand
    /// on the ref named after the mount (`checks_ref_for_mem(mem)`), and
    /// they are this mem's rows. Empty where the mem is mounted under its
    /// branch's name (there is one ref) and where a mem delete marked
    /// the rows under the name as a deleted mem's. Where a branch
    /// carries the mount's name and keeps its rows on the same ref,
    /// only the rows that name a write of this mem.
    pub(crate) fn rows_under_the_mount_name(&self, gitdir: &Path, mem: &str) -> Vec<CheckRecord> {
        if self.checks_name_for(mem) == mem {
            return Vec::new();
        }
        let Some(hook) = self.git_branch_ops.as_ref() else {
            return Vec::new();
        };
        // Rows a deleted mem left under the name are that mem's record
        // and no one else's: the delete marked every row that stood
        // there.
        if !matches!(
            (hook.resolve_ref)(
                gitdir,
                &format!(
                    "{}{mem}",
                    crate::workspace::MEMSTEAD_VANISHED_CHECKS_REF_PREFIX
                )
            ),
            Ok(None)
        ) {
            return Vec::new();
        }
        // A branch that carries the mount's name keeps its own rows on
        // the same ref. Then the name says nothing about whose a row
        // is, and the write it names does: a row is this mem's when
        // that write is one of this mem's own record.
        let shared = !matches!(
            (hook.resolve_ref)(gitdir, &format!("refs/heads/{mem}")),
            Ok(None)
        );
        let Ok(backend) =
            self.checks_ref_backend(gitdir, &crate::workspace::checks_ref_for_mem(mem))
        else {
            return Vec::new();
        };
        if !matches!(backend.current_head(), Ok(Some(_))) {
            return Vec::new();
        }
        let mut rows = backend
            .read_entity(Path::new(crate::workspace::CHECKS_REF_FILE))
            .ok()
            .flatten()
            .map(|bytes| CheckLedger::parse_lines(&bytes))
            .unwrap_or_default();
        if shared && !rows.is_empty() {
            let touches = self.mem_touches(mem);
            rows.retain(|row| {
                row.checked_write
                    .as_deref()
                    .is_some_and(|write| touches.knows_write(write))
            });
        }
        rows
    }

    /// Every name this workspace mounts `mem`'s branch under, `mem`
    /// itself first: one branch may be mounted more than once. Only
    /// `mem` for a mem that is no git-branch mem or is not mounted.
    pub(crate) fn mount_names_of_the_branch(&self, mem: &str) -> Vec<String> {
        let mut names = vec![mem.to_string()];
        let Some(MountStorage::GitBranch { gitdir, branch }) = self
            .mounts
            .iter()
            .find(|m| m.mount.mem == mem)
            .map(|m| &m.mount.storage)
        else {
            return names;
        };
        for other in &self.mounts {
            if other.mount.mem != mem
                && matches!(
                    &other.mount.storage,
                    MountStorage::GitBranch { gitdir: g, branch: b } if g == gitdir && b == branch
                )
            {
                names.push(other.mount.mem.clone());
            }
        }
        names
    }

    /// Whether `other` is a name this workspace mounts `mem`'s branch
    /// under: `mem` itself, or a second mount of the same branch.
    pub(crate) fn names_the_branch_of(&self, mem: &str, other: &str) -> bool {
        if mem == other {
            return true;
        }
        let branch_of = |name: &str| {
            self.mounts
                .iter()
                .find(|m| m.mount.mem == name)
                .and_then(|m| match &m.mount.storage {
                    MountStorage::GitBranch { gitdir, branch } => Some((gitdir, branch)),
                    _ => None,
                })
        };
        match (branch_of(mem), branch_of(other)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }

    /// The id a link or relation target has within `mem`. One branch
    /// may be mounted under more than one name, and an entity may spell
    /// a target of its own branch with any of them: such a target is a
    /// target within the mem, read under the name the entity is read
    /// under. Every other target is returned as given.
    pub(crate) fn target_within_the_branch(
        &self,
        mem: &str,
        target: crate::EntityId,
    ) -> crate::EntityId {
        if target.mem() != mem
            && !target.mem().is_empty()
            && self.names_the_branch_of(mem, target.mem())
        {
            crate::EntityId::new(mem, target.path())
        } else {
            target
        }
    }

    /// The rows this workspace sees for `mem`: its ledger file beside the
    /// rows the mem's store holds. Rows the ledger file holds under
    /// another name this workspace mounts the same branch under are the
    /// mem's rows too, read under its name.
    pub fn check_ledger_for_mem(&self, mem: &str) -> CheckLedger {
        let mut store_rows = self
            .checks_store_gitdir(mem)
            .map(|gitdir| self.store_check_rows(&gitdir, mem).as_ref().clone())
            .unwrap_or_default();
        if let Some(root) = self.workspace_root() {
            let file = CheckLedger::for_workspace(root);
            for other in self.mount_names_of_the_branch(mem).iter().skip(1) {
                for mut row in file.file_rows_for_mem(other) {
                    let id = crate::EntityId(std::mem::take(&mut row.entity));
                    row.entity = crate::EntityId::new(mem, id.path()).0;
                    store_rows.push(row);
                }
            }
        }
        CheckLedger::composed(self.workspace_root(), store_rows)
    }

    /// Every row this workspace sees: its ledger file beside the rows the
    /// stores of its mounted git-branch mems hold.
    pub fn check_ledger_all(&self) -> CheckLedger {
        let mut store_rows = Vec::new();
        if self.git_branch_ops.is_some() {
            for m in &self.mounts {
                if let MountStorage::GitBranch { gitdir, .. } = &m.mount.storage
                    && self.can_hold_store_checks(gitdir)
                {
                    store_rows.extend(self.store_check_rows(gitdir, &m.mount.mem).iter().cloned());
                }
            }
        }
        CheckLedger::composed(self.workspace_root(), store_rows)
    }

    /// Unite `rows` into the checks ref of `mem` in the store at `gitdir`:
    /// read the ref's rows, add those it does not hold, commit on the tip
    /// that was read. A commit that lost the race to another writer reads
    /// again and retries. Returns the number of rows the store did not
    /// hold before; zero writes nothing.
    pub(crate) fn append_store_check_rows(
        &self,
        gitdir: &Path,
        mem: &str,
        rows: &[CheckRecord],
    ) -> Result<usize, EngineError> {
        if rows.is_empty() {
            return Ok(0);
        }
        let ref_name = self.checks_ref_of(mem);
        let file = Path::new(crate::workspace::CHECKS_REF_FILE);
        let mut last: Option<BackendError> = None;
        for attempt in 0..STORE_APPEND_ATTEMPTS {
            if attempt > 0 {
                // Spread the retries of writers that collided.
                let jitter = u64::from(attempt.min(10)) * 3
                    + u64::from(std::process::id() % 7)
                    + u64::from(attempt % 5);
                std::thread::sleep(std::time::Duration::from_millis(jitter));
            }
            let backend = self.checks_ref_backend(gitdir, &ref_name)?;
            let tip = backend.current_head().map_err(EngineError::Backend)?;
            let bytes = backend.read_entity(file).map_err(EngineError::Backend)?;
            if backend.current_head().map_err(EngineError::Backend)? != tip {
                continue;
            }
            let held = bytes
                .as_deref()
                .map(CheckLedger::parse_lines)
                .unwrap_or_default();
            let present: std::collections::HashSet<String> = held
                .iter()
                .filter_map(|r| serde_json::to_string(r).ok())
                .collect();
            let mut seen = present.clone();
            let fresh: Vec<CheckRecord> = rows
                .iter()
                .filter(|r| {
                    serde_json::to_string(r)
                        .map(|c| seen.insert(c))
                        .unwrap_or(false)
                })
                .cloned()
                .collect();
            if fresh.is_empty() {
                return Ok(0);
            }
            let mut all = held;
            all.extend(fresh.iter().cloned());
            backend
                .write_entity(file, &CheckLedger::transport_lines(&all))
                .map_err(EngineError::Backend)?;
            let ctx = crate::vcs::CommitContext::new(
                Some("memstead_check"),
                crate::vcs::Actor::Cli,
                None,
                None,
                self.current_role(),
                self.current_identity().map(str::to_string),
            );
            let subject = format!("memstead: checks {mem}");
            // The tip that was read is the pin, absence included: an empty
            // pin asks that the ref still not exist, so a writer that read
            // no ref never overwrites the first row another writer created.
            match backend.commit_with_expected_parent(
                &subject,
                &ctx,
                Some(tip.as_deref().unwrap_or("")),
            ) {
                Ok(_) => {
                    if let Ok(mut cache) = self.checks_cache.lock() {
                        cache.rows.remove(&(gitdir.to_path_buf(), mem.to_string()));
                    }
                    return Ok(fresh.len());
                }
                Err(
                    e @ (BackendError::HashMismatch { .. } | BackendError::ParentMismatch { .. }),
                ) => {
                    last = Some(e);
                    continue;
                }
                Err(e) => return Err(EngineError::Backend(e)),
            }
        }
        Err(EngineError::CheckNotRecorded {
            reason: format!(
                "the checks ref of mem `{mem}` moved under {STORE_APPEND_ATTEMPTS} consecutive \
                 attempts to append ({})",
                last.map(|e| e.to_string()).unwrap_or_default()
            ),
        })
    }

    /// Append `rows` of `mem` where the mem's rows live
    /// ([`Self::check_home`]). A failure refuses typed
    /// (`CHECK_NOT_RECORDED`): a row the caller believes recorded must be.
    pub(crate) fn append_check_rows(
        &self,
        mem: &str,
        rows: &[CheckRecord],
    ) -> Result<(), EngineError> {
        if rows.is_empty() {
            return Ok(());
        }
        match self.check_home(mem) {
            CheckHome::Store { gitdir } => {
                self.append_store_check_rows(&gitdir, mem, rows)
                    .map_err(|e| match e {
                        e @ EngineError::CheckNotRecorded { .. } => e,
                        other => EngineError::CheckNotRecorded {
                            reason: format!(
                                "append to the checks ref of mem `{mem}` failed: {}",
                                other.prose_render()
                            ),
                        },
                    })?;
                Ok(())
            }
            CheckHome::File => {
                let Some(root) = self.workspace_root() else {
                    return Err(EngineError::CheckNotRecorded {
                        reason: "engine has no workspace root — no durable check store".to_string(),
                    });
                };
                for rec in rows {
                    CheckLedger::for_workspace(root).record(rec).map_err(|e| {
                        EngineError::CheckNotRecorded {
                            reason: format!("ledger append failed: {e}"),
                        }
                    })?;
                }
                Ok(())
            }
        }
    }

    /// Move the rows this workspace's ledger file holds for its git-branch
    /// mems that may check (a writable mount without a denial, a mount
    /// granted `check`) into those mems' stores. Idempotent: a row a store
    /// already holds is not added again, and the file keeps its lines
    /// (the reading counts a row present in both once). Rows of folder
    /// mems, of mounts that may not check and of mems the workspace does
    /// not mount stay in the file and nowhere else. Returns what moved,
    /// per mem.
    pub fn migrate_checks_to_stores(&self) -> Result<Vec<MigratedChecks>, EngineError> {
        let Some(root) = self.workspace_root() else {
            return Ok(Vec::new());
        };
        let file = CheckLedger::for_workspace(root);
        let len_before = file.file_len();
        let mut out = Vec::new();
        let mems: Vec<String> = self.mounts.iter().map(|m| m.mount.mem.clone()).collect();
        for mem in mems {
            let CheckHome::Store { gitdir } = self.check_home(&mem) else {
                continue;
            };
            let rows = file.file_rows_for_mem(&mem);
            if rows.is_empty() {
                continue;
            }
            let moved =
                self.append_store_check_rows(&gitdir, &mem, &rows)
                    .map_err(|e| match e {
                        e @ EngineError::CheckNotRecorded { .. } => e,
                        other => EngineError::CheckNotRecorded {
                            reason: format!(
                                "moving the ledger file's rows of mem `{mem}` into its checks ref \
                             failed: {}; the rows stay in the file, where this workspace \
                             still reads them",
                                other.prose_render()
                            ),
                        },
                    })?;
            out.push(MigratedChecks {
                held: rows.len(),
                mem,
                moved,
            });
        }
        write_marker(root, len_before);
        Ok(out)
    }

    /// [`Self::migrate_checks_to_stores`] when the ledger file changed
    /// since the workspace last moved its rows, so an engine of this
    /// version moves a workspace's rows when it first opens it, and again
    /// after an older engine appended to the file. Best effort: a failure
    /// leaves the rows in the file, where every reading of this
    /// workspace still finds them, and the next opening tries again.
    pub fn migrate_checks_if_ledger_changed(&self) {
        let Some(root) = self.workspace_root() else {
            return;
        };
        let len = CheckLedger::for_workspace(root).file_len();
        if len == 0 || read_marker(root) == Some(len) {
            return;
        }
        let _ = self.migrate_checks_to_stores();
    }
}

fn marker_path(root: &Path) -> PathBuf {
    root.join(crate::workspace_store::WORKSPACE_STORE_DIR)
        .join("state")
        .join("checks")
        .join(MIGRATION_MARKER)
}

fn read_marker(root: &Path) -> Option<u64> {
    std::fs::read_to_string(marker_path(root))
        .ok()
        .and_then(|s| s.trim().parse().ok())
}

fn write_marker(root: &Path, len: u64) {
    let path = marker_path(root);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, format!("{len}\n"));
}
