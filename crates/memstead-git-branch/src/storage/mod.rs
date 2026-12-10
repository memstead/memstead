//! The git-tree backend and the commit-id type it shares with the
//! folder backend. [`git_tree::GitTreeBackend`] buffers mutations and
//! applies them via `gix::object::tree::Editor` against a multi-root
//! `mem-repo-git` repository, one branch per mem; it implements
//! [`memstead_base::backend::MemBackend`], the one write-side trait.

pub mod git_tree;

pub use memstead_base::storage::CommitId;

/// Git-branch counterpart of [`memstead_base::instantiate_local_backend`]:
/// turns any [`memstead_base::Mount`] into a `Box<dyn MemBackend>`, including
/// the git-branch variant that the local factory cannot construct.
///
/// Folder and Archive variants delegate to the local function so the
/// instantiation paths share one implementation. The git-branch
/// variant constructs a [`git_tree::GitTreeBackend`] using the
/// mount's `gitdir` + `branch`, fully-qualifying the ref-name as
/// `refs/heads/<branch>` so the per-branch mutex inside the writer
/// keys consistently with what `agent_notes_since` and
/// `read_branch_blobs` expect.
pub fn instantiate_full_backend(
    mount: &memstead_base::Mount,
) -> Result<Box<dyn memstead_base::MemBackend>, memstead_base::InstantiateError> {
    use memstead_base::MountStorage;
    match &mount.storage {
        MountStorage::Folder { .. } | MountStorage::Archive { .. } | MountStorage::InMemory => {
            memstead_base::instantiate_local_backend(mount)
        }
        // A gitdir that is not there is a missing mem-repo, named as such
        // with its restore, not a git error from the first read.
        MountStorage::GitBranch { gitdir, .. } if !gitdir.is_dir() => {
            Err(memstead_base::InstantiateError::MemRepoMissing {
                mem: mount.mem.clone(),
                gitdir: gitdir.display().to_string(),
            })
        }
        MountStorage::GitBranch { gitdir, branch } => Ok(Box::new(git_tree::GitTreeBackend::new(
            gitdir.clone(),
            memstead_base::branch_full_ref(branch),
        ))),
    }
}

/// The git-branch ops bundle installed on `memstead_base::Engine` by full
/// boot. Wraps `crate::ops::changes::changes_since` and
/// `crate::ops::export::export_mem_from_branch` so the engine can
/// dispatch from a [`MountStorage::GitBranch`] mount without an extra
/// trait or downcast.
pub const FULL_GIT_BRANCH_OPS: memstead_base::GitBranchOps = memstead_base::GitBranchOps {
    changes_since: changes_since_dispatch,
    diff: diff_dispatch,
    branch_reset: branch_reset_dispatch,
    fetch: fetch_dispatch,
    pull: pull_dispatch,
    push: push_dispatch,
    push_ref: crate::ops::transport::push_ref_in_gitdir,
    ls_remote: ls_remote_dispatch,
    resolve_ref: resolve_ref_dispatch,
    list_refs: crate::ops::transport::list_refs_in_gitdir,
    is_ancestor: is_ancestor_dispatch,
    is_empty_root: is_empty_root_dispatch,
    merge_base: merge_base_dispatch,
    merge_disjoint: crate::ops::transport::merge_disjoint_in_gitdir,
    update_ref: update_ref_dispatch,
    remote_add: remote_add_dispatch,
    read_tree: read_tree_dispatch,
    export: export_dispatch,
    export_to_bytes: export_to_bytes_dispatch,
    prune_residue: prune_residue_dispatch,
    prune_config_blob: prune_config_blob_dispatch,
    branch_namespace_conflicts: branch_namespace_conflicts_dispatch,
    create_branch_at: create_branch_at_dispatch,
    read_config_at_ref: read_config_at_ref_dispatch,
    rename_mem_storage: rename_mem_storage_dispatch,
    write_schema: write_schema_dispatch,
    read_schema_file: read_schema_file_dispatch,
    read_ref_schemas: read_ref_schemas_dispatch,
    collect_ref_schema_source: collect_ref_schema_source_dispatch,
};

/// Dispatcher for the folder-mount export path: collect one pinned
/// schema's raw source files from the workspace's
/// `__MEMSTEAD:schemas/<name>@<version>/` tree, so a folder mem whose
/// schema `memstead schema install` sealed on the ref can export the
/// same package the loader resolved. `Ok(None)` when the workspace has
/// no mem-repo or the ref/package is absent — the caller falls through
/// to the disk/builtin chain.
fn collect_ref_schema_source_dispatch(
    gitdir: &std::path::Path,
    schema_ref: &memstead_schema::SchemaRef,
) -> Result<Option<Vec<memstead_schema::SchemaSourceFile>>, memstead_base::backend::BackendError> {
    if !gitdir.is_dir() {
        return Ok(None);
    }
    Ok(crate::ops::export::schema_files_from_memstead_ref(
        gitdir, schema_ref,
    ))
}

/// Dispatcher for `Engine::install_schema` on git-branch workspaces.
/// Writes the schema package onto the unified `__MEMSTEAD:schemas/` ref
/// and returns the resulting commit sha.
fn write_schema_dispatch(
    gitdir: &std::path::Path,
    name: &str,
    version: &str,
    files: &[(String, Vec<u8>)],
) -> Result<String, memstead_base::backend::BackendError> {
    crate::storage_memstead::write_schema_to_memstead_ref(gitdir, name, version, files)
        .map(|outcome| outcome.commit_sha)
        .map_err(|e| {
            memstead_base::backend::BackendError::Other(format!(
                "schema install onto __MEMSTEAD ref at {}: {e}",
                gitdir.display(),
            ))
        })
}

/// Dispatcher for `Engine::full_refresh`: re-read the schemas the
/// workspace takes from one registry so an out-of-band install becomes
/// resolvable warm. Absent ref/subtree resolves to empty.
fn read_ref_schemas_dispatch(
    registry: &memstead_base::SchemaRegistry,
) -> Result<memstead_base::engine::boot::SchemaRead, memstead_base::backend::BackendError> {
    crate::mem_repo_schemas::read_registry_schemas(registry).map_err(|e| {
        memstead_base::backend::BackendError::Other(format!(
            "schema re-read from __MEMSTEAD ref at {}: {e}",
            registry.gitdir.display(),
        ))
    })
}

/// Dispatcher for the authoring-drift health axis: read one file from
/// a sealed package on the `__MEMSTEAD:schemas/` ref. Absence is
/// `Ok(None)`, never an error.
fn read_schema_file_dispatch(
    gitdir: &std::path::Path,
    name: &str,
    version: &str,
    rel: &str,
) -> Result<Option<Vec<u8>>, memstead_base::backend::BackendError> {
    crate::storage_memstead::read_schema_file_from_memstead_ref(gitdir, name, version, rel).map_err(
        |e| {
            memstead_base::backend::BackendError::Other(format!(
                "schema file read from __MEMSTEAD ref at {}: {e}",
                gitdir.display(),
            ))
        },
    )
}

/// Dispatcher for
/// `RecoveryAction::ForceOverwrite` in `create_mem`. Drops the
/// per-mem branch + `__MEMSTEAD` config blob in one ref-edit
/// transaction by delegating to `delete_mem_artifacts_at_gitdir`
/// (the same helper `MemBackend::delete_artifacts` already wraps
/// for delete-files flows). Operates on an unmounted gitdir —
/// callers don't need an instantiated backend, which is why the
/// orchestrator reaches for this through `Engine::git_branch_ops()`
/// rather than constructing a backend just to call `delete_artifacts`.
fn prune_residue_dispatch(
    gitdir: &std::path::Path,
    branch_full_path: &str,
    ctx: &memstead_base::vcs::CommitContext<'_>,
) -> Result<(), memstead_base::backend::BackendError> {
    crate::storage_memstead::delete_mem_artifacts_at_gitdir(gitdir, branch_full_path, ctx).map_err(
        |e| {
            memstead_base::backend::BackendError::Other(format!(
                "force_overwrite prune at {}: {e}",
                branch_full_path,
            ))
        },
    )
}

/// Dispatcher for the config-only prune: the mem's blobs on
/// `__MEMSTEAD` go, every content branch stays. `create_mem` rolls a
/// failed seed back through it, `delete_mem` removes a config such a
/// failure left behind through it.
fn prune_config_blob_dispatch(
    gitdir: &std::path::Path,
    branch_full_path: &str,
    ctx: &memstead_base::vcs::CommitContext<'_>,
) -> Result<(), memstead_base::backend::BackendError> {
    crate::storage_memstead::prune_mem_config_at_gitdir(gitdir, branch_full_path, ctx).map_err(
        |e| {
            memstead_base::backend::BackendError::Other(format!(
                "config prune at {}: {e}",
                branch_full_path,
            ))
        },
    )
}

/// Dispatcher for the ref-namespace probe `create_mem` runs before it
/// writes anything: the local branches a new `refs/heads/<path>` could
/// not coexist with.
fn branch_namespace_conflicts_dispatch(
    gitdir: &std::path::Path,
    branch_full_path: &str,
) -> Result<Vec<String>, memstead_base::backend::BackendError> {
    crate::mem_repo_config::branch_namespace_conflicts_at_gitdir(gitdir, branch_full_path)
        .map_err(|e| memstead_base::backend::BackendError::Other(e.to_string()))
}

/// Dispatcher for `fork_mem`: the fork's branch, created at the
/// source's commit in one ref-edit that refuses an existing ref. The
/// object must be a commit already in the store (a local branch's
/// history, or one a fetch just brought in); a sha naming anything
/// else refuses before the ref is touched.
fn create_branch_at_dispatch(
    gitdir: &std::path::Path,
    branch_full_path: &str,
    sha: &str,
) -> Result<(), memstead_base::backend::BackendError> {
    use memstead_base::backend::BackendError;
    let oid = gix::ObjectId::from_hex(sha.as_bytes())
        .map_err(|e| BackendError::Other(format!("fork: {sha:?} is not a full object id: {e}")))?;
    let repo = gix::open(gitdir)
        .map_err(|e| BackendError::Other(format!("gix open {}: {e}", gitdir.display())))?;
    repo.find_commit(oid).map_err(|e| {
        BackendError::Other(format!("fork: {sha} is not a commit in the mem-repo: {e}"))
    })?;
    let ref_name = format!("refs/heads/{branch_full_path}");
    // A fork starts with no check rows: rows a mem that is gone left
    // under this name are set aside before the branch takes the name.
    crate::storage_memstead::retire_orphan_checks_ref(gitdir, branch_full_path)
        .map_err(|e| BackendError::Other(format!("set aside check rows under {ref_name}: {e}")))?;
    crate::mem_repo_config::commit_refs_at_gitdir(
        gitdir,
        &[crate::mem_repo_config::RefSpec {
            ref_name: ref_name.clone(),
            new_oid: oid,
            expected: gix::refs::transaction::PreviousValue::MustNotExist,
            log_message: format!("memstead: fork branch at {sha}"),
        }],
    )
    .map_err(|e| BackendError::Other(format!("create {ref_name} at {sha}: {e}")))
}

/// Dispatcher for the remote fork's config read: one mem's config blob
/// from the `__MEMSTEAD` tree at a remote-tracking ref. The local
/// `refs/heads/__MEMSTEAD` is never consulted here and never moved.
fn read_config_at_ref_dispatch(
    gitdir: &std::path::Path,
    ref_name: &str,
    mem: &str,
) -> Result<Option<Vec<u8>>, memstead_base::backend::BackendError> {
    crate::storage::git_tree::read_blob_from_ref(
        gitdir,
        ref_name,
        &format!("mems/{mem}/config.json"),
    )
}

/// Dispatcher for `memstead_base::mem_management::rename_mem` on git-branch
/// workspaces: branch move + `__MEMSTEAD:mems/` config relocation in
/// one ref-edit transaction, history preserved.
fn rename_mem_storage_dispatch(
    gitdir: &std::path::Path,
    old_leaf: &str,
    new_leaf: &str,
    ctx: &memstead_base::vcs::CommitContext<'_>,
) -> Result<(), memstead_base::backend::BackendError> {
    crate::storage_memstead::rename_mem_artifacts_at_gitdir(gitdir, old_leaf, new_leaf, ctx)
        .map_err(|e| {
            memstead_base::backend::BackendError::Other(format!(
                "mem rename {old_leaf} -> {new_leaf}: {e}",
            ))
        })
}

fn changes_since_dispatch(
    gitdir: &std::path::Path,
    branch: &str,
    mem: &str,
    since: &str,
    rename_similarity: f32,
) -> Result<memstead_base::ops::BackendChanges, memstead_base::backend::BackendError> {
    let ref_name = memstead_base::branch_full_ref(branch);
    let empty_store = memstead_base::Store::new();
    let report = crate::ops::changes::changes_since(
        &empty_store,
        mem,
        gitdir,
        since,
        rename_similarity,
        Some(&ref_name),
    )
    .map_err(|e| {
        // A bad `since`
        // SHA (malformed or absent) is a recoverable caller-argument
        // fault, not a backend fault. Encode it as a typed prefix the
        // engine lifts to `COMMIT_NOT_FOUND` (carrying the untruncated
        // SHA), reserving the `MEM_ERROR` catch-all for genuine faults.
        match e {
            crate::vcs::VcsError::ObjectNotFound(_) => {
                memstead_base::backend::BackendError::Other(format!("COMMIT_NOT_FOUND:{since}"))
            }
            other => memstead_base::backend::BackendError::Other(format!(
                "git-branch changes_since: {other}"
            )),
        }
    })?;
    Ok(memstead_base::ops::BackendChanges {
        since: report.since,
        head: report.head,
        changes: report.changes,
        notes: report.notes.unwrap_or_default(),
        memstead_ref: report.memstead_ref,
    })
}

// Signature (arity included) is pinned by the `GitBranchOps.export`
// fn-pointer contract declared in memstead-base.
#[allow(clippy::too_many_arguments)]
fn export_dispatch(
    gitdir: &std::path::Path,
    branch: &str,
    also_named: &[String],
    mem: &str,
    config: &memstead_schema::MemConfig,
    output_path: &std::path::Path,
    workspace_root: Option<&std::path::Path>,
    workspace_schemas_dir: Option<&std::path::Path>,
    provenance_bytes: Option<&[u8]>,
    anchors_bytes: Option<&[u8]>,
    checks_bytes: Option<&[u8]>,
) -> Result<memstead_base::ops::MemExportResult, memstead_base::backend::BackendError> {
    crate::ops::export::export_mem_of_branch(
        gitdir,
        crate::ops::export::BranchSource {
            branch: Some(branch),
            also_named,
        },
        mem,
        config,
        output_path,
        workspace_root,
        workspace_schemas_dir,
        provenance_bytes,
        anchors_bytes,
        checks_bytes,
    )
    .map_err(|e| {
        memstead_base::backend::BackendError::Other(format!("export_mem_from_branch: {e}"))
    })
}

fn read_tree_dispatch(
    gitdir: &std::path::Path,
    ref_name: &str,
) -> Result<Vec<(String, String)>, memstead_base::backend::BackendError> {
    crate::ops::transport::read_md_blobs_at_ref(gitdir, ref_name)
}

fn fetch_dispatch(
    gitdir: &std::path::Path,
    remote: &str,
    refspecs: &[String],
) -> Result<memstead_base::ops::FetchOutcome, memstead_base::backend::BackendError> {
    crate::ops::transport::fetch_in_gitdir(gitdir, remote, refspecs)
}

fn pull_dispatch(
    gitdir: &std::path::Path,
    remote: &str,
    branch: &str,
    mem: &str,
) -> Result<memstead_base::ops::PullOutcome, memstead_base::backend::BackendError> {
    crate::ops::transport::pull_in_gitdir(gitdir, remote, branch, mem)
}

fn push_dispatch(
    gitdir: &std::path::Path,
    remote: &str,
    branch: &str,
    mem: &str,
    force: bool,
) -> Result<memstead_base::ops::PushOutcome, memstead_base::backend::BackendError> {
    crate::ops::transport::push_in_gitdir(gitdir, remote, branch, mem, force)
}

fn ls_remote_dispatch(
    gitdir: &std::path::Path,
    remote: &str,
) -> Result<Vec<(String, String)>, memstead_base::backend::BackendError> {
    crate::ops::transport::ls_remote_in_gitdir(gitdir, remote)
}

fn resolve_ref_dispatch(
    gitdir: &std::path::Path,
    ref_name: &str,
) -> Result<Option<String>, memstead_base::backend::BackendError> {
    crate::ops::transport::resolve_ref_in_gitdir(gitdir, ref_name)
}

fn is_ancestor_dispatch(
    gitdir: &std::path::Path,
    ancestor: &str,
    descendant: &str,
) -> Result<bool, memstead_base::backend::BackendError> {
    crate::ops::transport::is_ancestor_in_gitdir(gitdir, ancestor, descendant)
}

fn is_empty_root_dispatch(
    gitdir: &std::path::Path,
    sha: &str,
) -> Result<bool, memstead_base::backend::BackendError> {
    crate::ops::transport::is_empty_root_in_gitdir(gitdir, sha)
}

fn merge_base_dispatch(
    gitdir: &std::path::Path,
    a: &str,
    b: &str,
) -> Result<Option<String>, memstead_base::backend::BackendError> {
    crate::ops::transport::merge_base_in_gitdir(gitdir, a, b)
}

/// Point a ref at a commit under the caller's precondition: a pinned
/// move fails when the ref no longer points where the caller observed it.
fn update_ref_dispatch(
    gitdir: &std::path::Path,
    ref_name: &str,
    sha: &str,
    previous: memstead_base::engine::RefPrevious<'_>,
) -> Result<(), memstead_base::backend::BackendError> {
    use gix::refs::transaction::PreviousValue;
    use memstead_base::backend::BackendError;
    use memstead_base::engine::RefPrevious;
    let parse = |hex: &str| {
        gix::ObjectId::from_hex(hex.as_bytes())
            .map_err(|e| BackendError::Other(format!("{hex:?} is not a full object id: {e}")))
    };
    let oid = parse(sha)?;
    let expected = match previous {
        RefPrevious::Any => PreviousValue::Any,
        RefPrevious::Absent => PreviousValue::MustNotExist,
        RefPrevious::At(old) => {
            PreviousValue::MustExistAndMatch(gix::refs::Target::Object(parse(old)?))
        }
    };
    crate::mem_repo_config::commit_refs_at_gitdir(
        gitdir,
        &[crate::mem_repo_config::RefSpec {
            ref_name: ref_name.to_string(),
            new_oid: oid,
            expected,
            log_message: format!("memstead: point {ref_name} at {sha}"),
        }],
    )
    .map_err(|e| BackendError::Other(format!("update {ref_name} to {sha}: {e}")))
}

fn remote_add_dispatch(
    gitdir: &std::path::Path,
    name: &str,
    url: &str,
) -> Result<memstead_base::ops::RemoteAddOutcome, memstead_base::backend::BackendError> {
    crate::ops::transport::remote_add_in_gitdir(gitdir, name, url)
}

fn branch_reset_dispatch(
    gitdir: &std::path::Path,
    branch: &str,
    target_sha: &str,
    expected_head: Option<&str>,
) -> Result<memstead_base::ops::BranchResetOutcome, memstead_base::backend::BackendError> {
    crate::ops::branch_reset::branch_reset_in_gitdir(gitdir, branch, target_sha, expected_head)
}

// Signature (arity included) is pinned by the `GitBranchOps.diff`
// fn-pointer contract declared in memstead-base.
#[allow(clippy::too_many_arguments)]
fn diff_dispatch(
    gitdir: &std::path::Path,
    branch: &str,
    readable: &[String],
    mem: &str,
    ref_a: &str,
    ref_b: &str,
    config: &memstead_base::ops::DiffConfig,
) -> Result<memstead_base::ops::Diff, memstead_base::backend::BackendError> {
    crate::ops::diff::diff_two_refs(gitdir, branch, readable, mem, ref_a, ref_b, config)
}

#[allow(clippy::too_many_arguments)]
fn export_to_bytes_dispatch(
    gitdir: &std::path::Path,
    branch: &str,
    also_named: &[String],
    mem: &str,
    config: &memstead_schema::MemConfig,
    workspace_root: Option<&std::path::Path>,
    workspace_schemas_dir: Option<&std::path::Path>,
    provenance_bytes: Option<&[u8]>,
    anchors_bytes: Option<&[u8]>,
    checks_bytes: Option<&[u8]>,
) -> Result<memstead_base::ops::MemExportBytes, memstead_base::backend::BackendError> {
    crate::ops::export::export_mem_of_branch_to_bytes(
        gitdir,
        crate::ops::export::BranchSource {
            branch: Some(branch),
            also_named,
        },
        mem,
        config,
        workspace_root,
        workspace_schemas_dir,
        provenance_bytes,
        anchors_bytes,
        checks_bytes,
    )
    .map_err(|e| {
        memstead_base::backend::BackendError::Other(format!("export_mem_from_branch_to_bytes: {e}"))
    })
}
