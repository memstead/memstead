//! Mem-lifecycle orchestrator: the multi-mem create and delete
//! pipelines. The matcher primitives
//! ([`crate::CreateRuleSet`], [`crate::DeleteRuleSet`],
//! [`crate::MatcherSet`]) stay in the base engine because its
//! `cross_mem_link_allowed` synthesises a [`crate::CreateRuleSet`]
//! on multi-folder workspaces. Only the lifecycle orchestrators —
//! `create_mem`, `delete_mem`, their param/response types, the
//! shared `NOTE_MAX_LEN` cap, and the `validate_mem_path` helper —
//! live here.
//!
//! Functions take `&mut crate::Engine` directly rather than going
//! through a `FullEngine` wrapper struct: the base engine is a single
//! polymorphic `Engine` parameterised by `Box<dyn MemBackend>` and
//! already carries every state field the orchestrators need
//! (`mem_router`, `settings`, `backend_factory`, `workspace_root`,
//! `git_branch_ops`). Full contributes lifecycle as free functions over
//! that engine; no separate engine type, no policy-provider trait.
//!
//! Return type is `Result<_, crate::FullEngineError>`. Base-engine
//! failures (`InvalidInput`, `UnknownMem`, `SchemaResolverInit`,
//! `SchemaNotFound`, `MemNameCollision`, `Mem(_)`, `Backend(_)`)
//! propagate verbatim through `FullEngineError::Engine(_)` via the
//! `#[from] crate::EngineError` conversion — the `?` operator on
//! `engine.persist_state()?` and similar base-engine calls does the wrap
//! automatically. The four lifecycle-only variants
//! (`MemPathNotAllowed`, `MemReferencedByPolicy`, `MemSchemaNotAllowed`,
//! `ConfigAlreadyExists`) are constructed as `FullEngineError::*`
//! directly; they no longer live in `crate::EngineError`.

use super::{CreateRuleSet, DeleteRuleSet};

use crate::FullEngineError;

/// Note-length cap shared with `memstead_create` / `memstead_update` / full's
/// lifecycle orchestrators. Mirrors `memstead_git_branch::NOTE_MAX_LEN`.
pub const NOTE_MAX_LEN: usize = 280;

/// Compose an ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`) for the
/// current wall clock. Used to stamp the `unregistered_at` tombstone
/// on `memstead mem unregister`. Hand-rolled to avoid a
/// chrono / time dependency — the codebase already calculates the
/// date portion in `crate::entity::generator` via the same
/// epoch-day algorithm; this adds the time-of-day suffix.
fn now_iso_utc() -> String {
    let dur = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let total_secs = dur.as_secs();
    let days = total_secs / 86_400;
    let rem = total_secs - days * 86_400;
    let hours = rem / 3_600;
    let mins = (rem % 3_600) / 60;
    let secs = rem % 60;
    let (year, month, day) = days_to_ymd(days);
    format!("{year:04}-{month:02}-{day:02}T{hours:02}:{mins:02}:{secs:02}Z")
}

/// Result shape of the storage-residue probe
/// `residue_probe_for_workspace` performs at Step 2b of
/// `create_mem`. `Present` carries the diagnostic payload the
/// `MEM_STORAGE_RESIDUE_DETECTED` error envelope renders, plus the
/// parsed existing config (for tombstone + reattach branches).
pub(super) enum ResidueProbe {
    None,
    Present {
        branch_ref: String,
        config_blob: Option<String>,
        existing_config: Option<Box<memstead_schema::config::MemConfig>>,
        /// Entities the leftover branch still holds.
        entity_count: usize,
    },
}

/// Whether a folder mem's folder is something a delete must not remove,
/// or a create must not start in. Two cases, both read off the path:
/// the folder holds this workspace; or, walking up from the folder,
/// some directory is a workspace root (this workspace's or another's)
/// and the folder is that root itself or lies in its `mem-repo/` or its
/// `.memstead/`. A folder that lies above another workspace without
/// being one is not seen: that would take a walk down the tree.
fn folder_is_not_the_mems_to_remove(
    dir: &std::path::Path,
    workspace_root: &std::path::Path,
) -> bool {
    let resolved = |p: &std::path::Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let dir = resolved(dir);
    let own = resolved(workspace_root);
    if own.starts_with(&dir) {
        return true;
    }
    dir.ancestors().any(|above| {
        (above == own || crate::is_workspace_root(above))
            // The reserved folders are resolved like the folder itself:
            // on a filesystem that ignores case their spelling on disk
            // may differ from the name the engine knows them by.
            && (above == dir
                || dir.starts_with(resolved(&above.join("mem-repo")))
                || dir.starts_with(resolved(&above.join(crate::WORKSPACE_STORE_DIR))))
    })
}

/// The other mounts the roster names (in a view or out of service)
/// whose storage lies inside `dir`, by name and sorted.
fn mounts_stored_inside(engine: &crate::Engine, name: &str, dir: &std::path::Path) -> Vec<String> {
    use crate::workspace::MountStorage;
    let resolved = |p: &std::path::Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let dir = resolved(dir);
    let quarantined = engine.quarantined_mems();
    let mut held: Vec<String> = engine
        .mounts()
        .into_iter()
        .chain(quarantined.iter().map(|q| &q.mount))
        .filter(|m| m.mem != name)
        .filter(|m| {
            let at = match &m.storage {
                MountStorage::Folder { path } | MountStorage::Archive { path } => path,
                MountStorage::GitBranch { gitdir, .. } => gitdir,
                _ => return false,
            };
            resolved(at).starts_with(&dir)
        })
        .map(|m| m.mem.clone())
        .collect();
    held.sort();
    held.dedup();
    held
}

/// The storage a create lands in: the explicit override wins, and
/// without one a workspace with a mem-repo hosts a git branch.
fn effective_storage_kind(
    explicit: Option<StorageKind>,
    workspace_has_mem_repo: bool,
) -> StorageKind {
    match explicit {
        Some(kind) => kind,
        None if workspace_has_mem_repo => StorageKind::GitBranch,
        None => StorageKind::Folder,
    }
}

/// The schema pin of the leftover a create is about to reattach, when
/// there is one and the create's recovery routes to a reattach: named
/// explicitly, or defaulted by the tombstone a `mem unregister` left.
/// `None` for a fresh create, for a leftover that is to be overwritten
/// or refused, and for a leftover whose config carries no pin.
fn leftover_pin_for_reattach(
    engine: &crate::Engine,
    params: &MemCreateParams,
    workspace_root: Option<&std::path::Path>,
    canonical: &std::path::Path,
    requested: &memstead_schema::SchemaRef,
) -> Option<memstead_schema::SchemaRef> {
    let workspace_has_mem_repo =
        workspace_root.is_some_and(|root| root.join("mem-repo").join(".git").is_dir());
    let config = match effective_storage_kind(params.storage, workspace_has_mem_repo) {
        StorageKind::Folder => {
            let bytes =
                std::fs::read(canonical.join(crate::MEM_META_DIR).join("config.json")).ok()?;
            serde_json::from_slice::<memstead_schema::config::MemConfig>(&bytes).ok()?
        }
        StorageKind::GitBranch => {
            match residue_probe_for_workspace(
                engine,
                workspace_root,
                &params.name,
                &params.name,
                requested,
            ) {
                ResidueProbe::Present {
                    existing_config: Some(config),
                    ..
                } => *config,
                _ => return None,
            }
        }
    };
    let reattaches = match params.recovery {
        Some(crate::RecoveryAction::Reattach) => true,
        Some(_) => false,
        None => config.unregistered_at.is_some(),
    };
    if reattaches { config.schema } else { None }
}

/// Probe the workspace's mem-repo for pre-existing storage at the
/// composed `branch_full_path`. Returns `None` when the workspace
/// lacks a mem-repo (folder-only) or when nothing exists at the
/// path; otherwise returns the residue payload the create-side
/// orchestrator routes against `(recovery, tombstone)` to pick a
/// path.
///
/// Implementation routes through the engine's installed backend
/// factory rather than calling `memstead-git-branch` directly — that
/// keeps this crate decoupled from the git-branch crate (the
/// layer-above-backend posture matches the rest of `mem_management`,
/// which delegates backend instantiation through the same factory).
/// `backend.read_mem_config()` for a git-branch mount lifts
/// `__MEMSTEAD:mems/<branch_full_path>/config.json`'s bytes — present
/// iff residue exists at this exact path. Folder backends return
/// `None` here (their residue is `<location>/.memstead/config.json`
/// which Step 4 below catches separately via `ConfigAlreadyExists`).
/// Failures from the probe collapse to `None` so the create flow
/// falls through to its prior behaviour (the seed-commit step's
/// existing `HashMismatch` is the fallback safety net).
pub(super) fn residue_probe_for_workspace(
    engine: &crate::Engine,
    workspace_root: Option<&std::path::Path>,
    branch_full_path: &str,
    mem_name: &str,
    canonical_schema_ref: &memstead_schema::SchemaRef,
) -> ResidueProbe {
    let Some(root) = workspace_root else {
        return ResidueProbe::None;
    };
    let gitdir = root.join("mem-repo").join(".git");
    if !gitdir.is_dir() {
        return ResidueProbe::None;
    }
    let canonical_gitdir = gitdir.canonicalize().unwrap_or(gitdir);
    let probe_mount = crate::workspace::Mount {
        migration_target: None,
        check: None,
        mem: mem_name.to_string(),
        schema: Some(canonical_schema_ref.clone()),
        storage: crate::workspace::MountStorage::GitBranch {
            gitdir: canonical_gitdir,
            branch: format!("refs/heads/{branch_full_path}"),
        },
        capability: crate::workspace::MountCapability::Write,
        lifecycle: crate::workspace::MountLifecycle::Eager,
        cross_linkable: true,
    };
    let backend = match engine.instantiate_backend(&probe_mount) {
        Ok(b) => b,
        Err(_) => return ResidueProbe::None,
    };
    let bytes = match backend.read_mem_config() {
        Ok(Some(b)) => b,
        Ok(None) | Err(_) => return ResidueProbe::None,
    };
    let existing_config = serde_json::from_slice::<memstead_schema::config::MemConfig>(&bytes)
        .ok()
        .map(Box::new);
    // The count rides the refusal: it is what the operator weighs before
    // choosing to reattach or destroy. A branch that cannot be listed
    // holds nothing this engine could adopt.
    let entity_count = backend.list_entities().map(|e| e.len()).unwrap_or(0);
    ResidueProbe::Present {
        branch_ref: format!("refs/heads/{branch_full_path}"),
        config_blob: Some(format!("__MEMSTEAD:mems/{branch_full_path}/config.json")),
        existing_config,
        entity_count,
    }
}

/// Days-since-epoch → (Y, M, D). Algorithm from
/// http://howardhinnant.github.io/date_algorithms.html — same one
/// `crate::entity::generator::days_to_ymd` uses; replicated here
/// to keep the function private to the orchestrator without
/// re-exporting it from the entity generator.
fn days_to_ymd(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

// ---------------------------------------------------------------------------
// `memstead_mem_delete` orchestration
// ---------------------------------------------------------------------------

/// Parameters for [`delete_mem`]. Mirrors the `memstead_mem_delete`
/// MCP tool's wire shape 1:1, plus a transport-side `operator_mode`
/// flag the wire shape does not expose.
#[derive(Debug, Clone)]
pub struct MemDeleteParams {
    /// Name of the mem to unregister. Must resolve in the current
    /// snapshot — unknown names surface as `UnknownMem`.
    pub name: String,
    /// When `true`, remove the mem's on-disk directory (folder
    /// backends only) after unregistering. Default `false` —
    /// unregister-only.
    pub delete_files: bool,
    /// Agent-authored provenance note (≤[`NOTE_MAX_LEN`] chars). On a
    /// mem-repo workspace it rides the `__MEMSTEAD` prune commit, the
    /// one commit a deletion produces, beside the role and identity
    /// trailers; a folder-mem deletion produces no commit to carry it.
    pub note: Option<String>,
    /// Who performs the deletion: `Actor::Agent` for MCP-sourced calls,
    /// `Actor::Cli` for CLI-direct ones. Recorded on the prune commit.
    pub actor: crate::vcs::Actor,
    /// The MCP client id the transport established, when any.
    pub client: Option<crate::vcs::ClientId>,
    /// Process-scoped operator-mode posture. When `true`, the
    /// orchestrator skips the `[[mem_management.delete]]` allowlist
    /// gate. Every other check (input validation, name resolution,
    /// `MEM_REFERENCED_BY_POLICY`, backend cleanup) runs
    /// identically — the policy safeguard is now gated by
    /// `delete_files: true` instead of `!operator_mode`, so the
    /// CLI's `mem delete` (operator-mode) still hits the refusal
    /// when cross-mem grants point at the target. Set only by
    /// transports that established operator intent at boot
    /// (`memstead-mcp --operator-mode`); never accepted as a wire-shape
    /// input from agents. Defaults to `false` — agent-mode.
    pub operator_mode: bool,
    /// Mem-replacement affordance. When `true`, incoming cross-mem
    /// edges from surviving Write-Mems do not refuse the delete
    /// (`MEM_HAS_INCOMING_REFS` is skipped): the referrers' files
    /// stay untouched, their edges degrade to unresolved stub
    /// targets in the in-memory index, and a later same-name
    /// re-creation re-adopts them — the intended flow when a mem is
    /// re-homed (backend or location change) under a stable name.
    /// The detached referrers are reported on
    /// [`MemDeleteResponse::detached_referrers`] so the caller can
    /// verify re-adoption after the successor mem mounts. Default
    /// `false` — the refusal stands.
    pub detach_incoming: bool,
}

/// Response shape from [`delete_mem`].
#[derive(Debug, Clone)]
pub struct MemDeleteResponse {
    pub name: String,
    /// Always `true` on successful return — the snapshot swap
    /// happened.
    pub deleted_from_router: bool,
    /// `true` when `delete_files` was `true` AND the directory was
    /// removed cleanly; `false` otherwise (delete_files false, or
    /// removal errored, or backend has no on-disk directory).
    pub files_deleted: bool,
    /// Non-fatal findings emitted during the disk-cleanup step.
    /// Populated when `delete_files: true` was requested but
    /// [`Self::files_deleted`] ended `false` — distinguishes the
    /// mem-db-no-op case from the rmdir-failure case so an agent
    /// reading `files_deleted: false` doesn't trigger redundant
    /// cleanup attempts. Empty when nothing surprised the operation
    /// (e.g. `delete_files: false`, or `delete_files: true` and rmdir
    /// succeeded).
    pub warnings: Vec<crate::ops::WarningHint>,
    /// Dangling `[cross_mem_links]` grants scrubbed from
    /// `.memstead/workspace.toml` on a destructive delete. Surfacing
    /// the scrub here gives the agent a one-round-trip view of every
    /// policy side effect. Only dangling cross-link grants are scrubbed
    /// (and reported here); the `[[mem_management.*]]` allowlist rules
    /// are preserved, so a later re-create of the same name needs no
    /// fresh `allow-create`. Empty `[]` when no cross-link grant named
    /// the deleted mem.
    pub allowlist_entries_removed: Vec<AllowlistEntryRemoved>,
    /// Write-Mem referrers whose cross-mem edges into the deleted mem
    /// were deliberately left dangling under
    /// [`MemDeleteParams::detach_incoming`] — one entry per source
    /// entity, `rel_types` aggregating every detached edge type. The
    /// referrers' files are untouched; their edges resolve to stubs
    /// until a same-name re-creation re-adopts them. For a mount in
    /// service the list is empty when `detach_incoming` was `false`
    /// (the refusal fires instead). The unregister of a quarantined
    /// mount fills it without the flag: what points into a mem that is
    /// out of service points at nothing already, so those entities are
    /// reported and never a reason to refuse.
    pub detached_referrers: Vec<crate::ReferrerInfo>,
    /// The `__MEMSTEAD:mems/<name>/config.json` blob an operator-mode
    /// delete pruned for a name that was NOT registered and had no
    /// content branch: a config a failed create left behind. On that
    /// path `deleted_from_router` is `false` (there was nothing to
    /// unregister) and `files_deleted` is `true`. `None` on every
    /// ordinary delete.
    pub pruned_orphan_config: Option<String>,
}

/// One scrubbed `.memstead/workspace.toml` entry surfaced on
/// [`MemDeleteResponse::allowlist_entries_removed`]. Only dangling
/// `[cross_mem_links]` grants are scrubbed, so `table` is always
/// `"cross_mem_links"` and `from` / `to` name the directionality the
/// grant established (`from` is the table key, `to` is the array
/// element or wildcard). The `pattern` field is retained on the stable
/// response shape but is no longer populated — the
/// `[[mem_management.*]]` allowlist rules are preserved across a
/// delete and therefore never reported here.
#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct AllowlistEntryRemoved {
    /// Section in `.memstead/workspace.toml` the scrubbed entry came
    /// from. Always `"cross_mem_links"` — the only class scrubbed on
    /// delete.
    pub table: String,
    /// Retained on the response shape for stability but never
    /// populated since the `[[mem_management.*]]` allowlist rules
    /// are preserved across a delete. Always `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// Cross-link source mem — the grant's table key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Cross-link target — the deleted mem when scrubbed from a
    /// peer's list, or `"*"` when a wildcard grant got dropped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// Unregister a writable mem at runtime. The unified-engine
/// counterpart to full's `memstead_git_branch::mem_management::delete_mem`.
///
/// Ordering guarantees mirror full's:
/// 1. Pre-mutation checks (input validation, name resolution,
///    allowlist match). Any failure here leaves the engine untouched
///    and performs zero filesystem writes.
/// 2. Router unregister (snapshot swap via
///    [`crate::Engine::unregister_writable_mem`]). After this the
///    mem is no longer visible to readers. The unregister hands
///    back the backend handle so step 3 can drive backend-side
///    cleanup without re-resolving the mount.
/// 3. Optional disk delete. A failure here is non-fatal: the mem
///    is already unregistered, the leftover artifacts are a
///    follow-up concern, and the response reports `files_deleted: false`
///    with a typed `MEM_FILES_NOT_DELETED` warning naming what
///    survived.
///    - Folder mount: `remove_dir_all(location)` removes the mem
///      directory. `backend.delete_artifacts()` is a no-op (folder
///      backends keep the default impl).
///    - Mem-db-backed (git-branch) mount: `backend.delete_artifacts()`
///      drops `refs/heads/<branch_leaf>` and prunes
///      `__MEMSTEAD:mems/<branch_leaf>/config.json`. There is no
///      on-disk directory to rmdir.
///
///    `files_deleted: true` reflects "every backend-visible artifact
///    for this mem has been removed" — the wire shape is unchanged
///    but the semantic now covers both backends symmetrically.
///
/// Operator-mode bypass. When [`MemDeleteParams::operator_mode`] is
/// `true`, Step 2 (`[[mem_management.delete]]` allowlist match) is
/// skipped. All other steps run identically — including input
/// validation, name resolution, the policy safeguard, router
/// unregister, backend cleanup, and persistence. The flag is set by
/// the transport that established operator intent at boot (today,
/// `memstead-mcp --operator-mode`) and is not exposed as a wire-shape
/// input.
///
/// Policy safeguard. Step 3 (`MEM_REFERENCED_BY_POLICY`) fires when
/// `delete_files: true` AND another writable mem has a
/// `cross_mem_links` grant pointing into the target. The gating is
/// independent of `operator_mode`: storage destruction would orphan
/// the grant, so the refusal is a hard stop until the grant is
/// revoked. When `delete_files: false` (router-only unregister), the
/// storage survives and the grant remains valid against it — the
/// check is skipped. This matches the verb split exposed at the CLI
/// layer (`mem unregister` is the verb that produces `delete_files:
/// false`; `mem delete` is the verb that produces `delete_files:
/// true`).
///
/// Hierarchical candidate composition is symmetric with
/// `create_mem`: the router records the create-time `path` on
/// each writable entry, and Step 2 below reads it back via
/// [`crate::MemRouterSnapshot::mem_path_for_mem`] to assemble
/// the same `<mem_path>/<name>` (or bare `<name>`) string the
/// create-side composer matched against.
pub fn delete_mem(
    engine: &mut crate::Engine,
    params: MemDeleteParams,
) -> Result<MemDeleteResponse, FullEngineError> {
    // ---- Step 0: input validation ----
    if let Some(note) = params.note.as_deref()
        && note.chars().count() > NOTE_MAX_LEN
    {
        return Err(crate::EngineError::InvalidInput(format!(
            "note exceeds {NOTE_MAX_LEN} characters"
        ))
        .into());
    }
    // The deletion's provenance: the same context every other
    // mutation's commit carries, so the tombstone write and the prune
    // commit name the actor, the note, the role and the identity a
    // reader of the mem-repo's history expects.
    let delete_ctx = engine.commit_context(
        Some("memstead_mem_delete"),
        params.actor,
        params.client.clone(),
        params.note.clone(),
    );

    // Populated only under `detach_incoming: true` — see Step 3a.
    let mut detached_referrers: Vec<crate::ReferrerInfo> = Vec::new();

    // The `MEM_HAS_INCOMING_REFS` guard (Step 3a) walks incoming edges
    // that can originate in ANY mem — a deferred (lazy, unloaded)
    // sibling's referrers would be invisible over a partial store, and
    // the delete would destroy a mem an eager boot refuses to. Full load
    // before any destructive adjudication.
    // So it holds every mem's write lock and reads every mem under
    // it, as an entity delete does: a reference a second process added
    // is in the view the guard reads, and no write lands in the mem
    // while it is being removed. The mem itself may be unreadable;
    // that is often why it is deleted.
    // A read-only mount that only leaves the roster is the exception:
    // nothing is written to its storage, so its own lock is not taken
    // and no lock file is laid where it lives. The question is asked on
    // the reconciled roster and again under the locks; a mount that
    // became writable in between gets the full lock.
    // A quarantined mount that only leaves the roster is the other
    // exception. It is in no view and has no lock to take, and every
    // other mem that is out of service is tolerated beside it: what
    // such a mem holds is unread either way, the removal judges nothing
    // by it, and refusing would leave two quarantined mounts each
    // barring the other's removal.
    let _ = engine.settle_roster_before_locking();
    // Destroying the storage of a mount that is out of service needs
    // content nobody can read. It is refused the way every operation is
    // that names a quarantined mem (`MEM_QUARANTINED`, which names the
    // unregister as the way to remove it), and before any lock: the
    // answer does not depend on what else is out of service, and the
    // refusal lays nothing anywhere.
    if params.delete_files
        && engine.mount(&params.name).is_none()
        && engine.quarantine_reason(&params.name).is_some()
    {
        return Err(engine.unknown_mem_error(&params.name).into());
    }
    let leaves_roster_only = |engine: &crate::Engine| {
        !params.delete_files && engine.is_removable_read_mount(&params.name)
    };
    let out_of_service_beside = |engine: &crate::Engine| -> Option<Vec<String>> {
        (!params.delete_files && removable_quarantined(engine, &params.name).is_some()).then(|| {
            engine
                .quarantined_mems()
                .iter()
                .map(|q| q.mount.mem.clone())
                .collect()
        })
    };
    let beside = leaves_roster_only(engine);
    let tolerated = out_of_service_beside(engine);
    let mut held = if beside {
        engine.lock_workspace_beside_read_mount(&params.name)
    } else if let Some(names) = tolerated.as_ref() {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        engine.lock_workspace_for_mems_operation(&names)
    } else {
        engine.lock_workspace_for_mem_operation(&params.name)
    }
    .map_err(FullEngineError::from)?;
    if (beside && !leaves_roster_only(engine))
        || (tolerated.is_some() && removable_quarantined(engine, &params.name).is_none())
    {
        drop(held);
        held = engine
            .lock_workspace_for_mem_operation(&params.name)
            .map_err(FullEngineError::from)?;
    }
    let (_write_lock, _reloaded) = held;

    // ---- Step 1: resolve name ----
    // A read-only mount of a branch or a folder is removed by the
    // router-only form too: the roster row goes and nothing is written
    // to the storage it named, which this workspace only ever read. (An
    // installed archive is `memstead uninstall`'s to remove.)
    let read_only_mount = !params.delete_files && engine.is_removable_read_mount(&params.name);
    // A mount the roster names and no view holds. Its row leaves the
    // roster like any other. Destroying its storage was refused above;
    // a mount that went out of service while this call waited for the
    // locks gets the same answer here.
    let out_of_service = removable_quarantined(engine, &params.name);
    if params.delete_files
        && engine.mount(&params.name).is_none()
        && engine.quarantine_reason(&params.name).is_some()
    {
        return Err(engine.unknown_mem_error(&params.name).into());
    }
    if !read_only_mount
        && out_of_service.is_none()
        && !engine.mem_router().is_writable(&params.name)
    {
        // A config on `__MEMSTEAD` with no content branch and no mount
        // is what a create that failed inside its seed commit used to
        // leave behind (before the rollback existed). Nothing outside
        // the engine may touch the mem-repo, so the operator's delete
        // is the way to remove it: destructive, operator-mode only,
        // and only for that exact shape. A name with a branch is
        // residue of the reattachable kind and stays `mem init`'s
        // business (`--reattach` / `--force-overwrite`).
        if params.operator_mode
            && params.delete_files
            && let Some(pruned) = prune_orphan_config(engine, &params.name, &delete_ctx)?
        {
            return Ok(MemDeleteResponse {
                name: params.name,
                deleted_from_router: false,
                files_deleted: true,
                warnings: Vec::new(),
                allowlist_entries_removed: Vec::new(),
                detached_referrers: Vec::new(),
                pruned_orphan_config: Some(pruned),
            });
        }
        return Err(engine.unknown_mem_error(&params.name.clone()).into());
    }

    // ---- Step 2: allowlist match ----
    // Snapshot the on-disk dir (folder mounts only) and the
    // create-time hierarchical `mem_path`. The lifecycle candidate
    // composes as `<mem_path>/<name>` when a path was recorded at
    // registration, falling back to the bare `<name>` for flat-layout
    // mems — the same shape `create_mem` matched against the rule
    // list. Symmetric on the engine side; closes the asymmetry that
    // previously left hierarchical runtime mems un-deletable.
    //
    // Operator-mode skips the allowlist match entirely. The mem_dir
    // is still resolved because Step 5 needs it for the rmdir step.
    let mem_dir: Option<std::path::PathBuf> = engine
        .mem_router()
        .dir_for_mem(&params.name)
        .map(|p| p.to_path_buf());

    if !params.operator_mode {
        // Hierarchical paths are first-class mem identifiers.
        // `params.name` is already the full path (e.g.
        // `team/sub-mem`) — no separate `mem_path` composition
        // step needed. The delete-side lifecycle candidate IS the
        // mem name.
        let attempted = mem_dir
            .clone()
            .unwrap_or_else(|| std::path::PathBuf::from(format!("(mem: {})", params.name)));
        let candidate: String = params.name.clone();

        let delete_rule_set = DeleteRuleSet::new(engine.settings().mem_delete_rules.clone())
            .map_err(|e| crate::EngineError::InvalidInput(format!("mem_delete_rules: {e}")))?;
        let patterns_for_errors: Vec<String> = delete_rule_set.patterns();

        if delete_rule_set.is_empty() {
            return Err(FullEngineError::MemPathNotAllowed {
                attempted,
                candidate,
                patterns: patterns_for_errors,
                reason: "no_allowlist_configured",
                policy_table: "mem_management.delete",
            });
        }
        if delete_rule_set
            .first_match(std::path::Path::new(&candidate))
            .is_none()
        {
            return Err(FullEngineError::MemPathNotAllowed {
                attempted,
                candidate,
                patterns: patterns_for_errors,
                reason: "no_match",
                policy_table: "mem_management.delete",
            });
        }
    }

    // A delete removes the mem's folder whole. A folder that is a
    // workspace (this one or another), that holds this workspace, or
    // that lies in or over this workspace's git directory or its state,
    // is not the mem's to take along: the delete would remove a
    // workspace, every branch in it, or its roster. Refused before
    // anything changes, whatever surface asked. (After the allowlist: a
    // caller the workspace does not let delete learns that first.)
    if params.delete_files
        && let (Some(dir), Some(root)) = (mem_dir.as_deref(), engine.workspace_root())
        && folder_is_not_the_mems_to_remove(dir, root)
    {
        return Err(crate::EngineError::InvalidInput(format!(
            "mem `{}` lives in a folder that is not its own to remove ({}): a workspace's \
             directory, or one in or over the workspace's git directory or its state. Deleting it \
             would remove a workspace or every mem in it. Remove the mem's files yourself, if \
             that is meant",
            params.name,
            dir.display()
        ))
        .into());
    }

    // A branch mounted out of another workspace's git directory is that
    // workspace's to delete: its roster still names the mem and serves
    // it. Destroying storage is for the workspace's own mem-repo only;
    // this workspace stops mounting such a mem by unregister.
    if params.delete_files
        && let Some(root) = engine.workspace_root()
        && let Some(mount) = engine.mount(&params.name)
        && let Some(gitdir) = crate::workspace::lives_in_another_git_directory(mount, Some(root))
    {
        return Err(crate::EngineError::InvalidInput(format!(
            "mem `{}` is a branch of another git directory ({}), not of this workspace's own \
             mem-repo: the workspace that holds it deletes it. Stop mounting it here with \
             `mem unregister {}`",
            params.name,
            gitdir.display(),
            params.name,
        ))
        .into());
    }

    // A folder that holds the storage of another mount the roster names
    // (a nested folder mem, an archive, a git directory) is not this
    // mem's to take along either: the delete would destroy that mem
    // while the roster still names it. Refused before anything changes;
    // the other mem leaves first, or this one leaves by unregister.
    if params.delete_files
        && let Some(dir) = mem_dir.as_deref()
    {
        let held = mounts_stored_inside(engine, &params.name, dir);
        if !held.is_empty() {
            return Err(crate::EngineError::InvalidInput(format!(
                "mem `{}` lives in a folder that holds the storage of {} ({}): deleting it \
                 would destroy {} while the roster still names {}. Delete or unregister {} \
                 first, or remove `{}` from the roster with `mem unregister`",
                params.name,
                if held.len() == 1 {
                    "another mounted mem"
                } else {
                    "other mounted mems"
                },
                held.join(", "),
                if held.len() == 1 { "it" } else { "them" },
                if held.len() == 1 { "it" } else { "them" },
                if held.len() == 1 { "it" } else { "them" },
                params.name,
            ))
            .into());
        }
    }

    // ---- Step 3: MEM_REFERENCED_BY_POLICY check ----
    // Walk the workspace's `cross_mem_links` setting and refuse to
    // delete a mem that any other visible writable mem is
    // permitted to link into. Reads the workspace-level policy
    // directly rather than per-mem `effective_cross_links` (the
    // per-mem projection that composes workspace policy with
    // create-rule defaults) — for workspaces that only configure
    // links via the workspace-level `[cross_mem_links]` section
    // (the common case), the two are equivalent.
    //
    // The check gates on `delete_files: true` rather than
    // `!operator_mode`. The
    // safeguard protects against orphaning a grant by destroying the
    // storage it relies on; when `delete_files: false` (router-only
    // unregister), the storage survives so grants remain valid and
    // re-activate on re-init. The new CLI verb `memstead mem
    // unregister` maps to this branch unconditionally; the CLI verb
    // `memstead mem delete` maps to the storage-destruction branch
    // where the check fires regardless of `operator_mode` (the
    // operator is presumed to have surveyed the link graph, but a
    // hard stop forces an explicit revoke-first flow).
    if params.delete_files {
        use memstead_schema::workspace_config::CrossLinkValue;
        let mut referring_mems: Vec<String> = engine
            .settings()
            .cross_mem_links
            .iter()
            .filter_map(|(referring, policy)| {
                if referring == &params.name {
                    return None;
                }
                match policy {
                    CrossLinkValue::List(targets) => {
                        if targets.iter().any(|t| t == &params.name) {
                            Some(referring.clone())
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            })
            .collect();
        referring_mems.sort();
        referring_mems.dedup();
        if !referring_mems.is_empty() {
            return Err(FullEngineError::MemReferencedByPolicy {
                name: params.name,
                referring_mems,
            });
        }
    }

    // ---- Step 3a: MEM_HAS_INCOMING_REFS check ----
    // The policy check above closes the workspace-policy axis ("is this
    // mem still grant-pointed-at?") but not the edge-graph axis
    // ("does any actual entity still point at this mem's entities?").
    // Revoking a grant is independent of removing the edges. Without
    // this step, a mem whose grant was revoked but whose surviving
    // Write-Mem peers still carry `DEPENDS_ON → target_mem--*`
    // edges deletes cleanly, leaving dangling cross-mem edges that
    // resolve to nothing.
    //
    // The scan walks every entity in the doomed mem, collects each
    // entity's incoming edges, partitions out same-mem and ReadOnly-
    // mount referrers, and groups the remaining Write-Mem referrers
    // by source-entity id (one [`crate::ReferrerInfo`] per source,
    // `rel_types` aggregating every offending edge type). Same shape
    // as entity-level `HasIncomingRefs` — see [`crate::EngineError::MemHasIncomingRefs`]
    // for the refusal-with-recovery contract. Fires regardless of
    // `delete_files` because a router-only unregister with stale edges
    // is just as broken as a storage-destruction with stale edges —
    // either way, surviving entities point at a mem the engine no
    // longer routes to.
    //
    // A quarantined mem is not judged by it: what points into it points
    // at stubs since it went out of service, and its removal reports
    // those entities instead (Step 4 for a quarantined mount).
    if out_of_service.is_none() {
        use std::collections::BTreeSet;

        // Source-id is grouped via a `Vec` of `(EntityId, BTreeSet<rel_type>)`
        // pairs keyed by the id's string form — EntityId itself isn't
        // `Ord` (no full lexical ordering defined), but its string
        // form sorts deterministically and is what the wire envelope
        // serialises anyway.
        let store = engine.store();
        let mut by_source: std::collections::BTreeMap<String, (crate::EntityId, BTreeSet<String>)> =
            std::collections::BTreeMap::new();
        let doomed_mem = params.name.as_str();
        for entity in store.all_entities() {
            if entity.mem != doomed_mem {
                continue;
            }
            for in_edge in store.incoming(&entity.id) {
                if in_edge.from.mem() == doomed_mem {
                    continue;
                }
                // ReadOnly-mount referrers are partitioned out — they
                // route through the residual-stub demotion path on
                // the destructive mutation, same as entity-level
                // HasIncomingRefs. Use the router's capability lookup
                // to decide; mounts the router doesn't know about
                // (shouldn't happen post-construction) are treated as
                // Write to be conservative.
                let is_writable = engine.mem_router().is_writable(in_edge.from.mem());
                if !is_writable {
                    continue;
                }
                by_source
                    .entry(in_edge.from.to_string())
                    .or_insert_with(|| (in_edge.from.clone(), BTreeSet::new()))
                    .1
                    .insert(in_edge.rel_type.clone());
            }
        }

        if !by_source.is_empty() {
            let referrers: Vec<crate::ReferrerInfo> = by_source
                .into_values()
                .map(|(from, rel_types)| crate::ReferrerInfo {
                    from_id: from.to_string(),
                    rel_types: rel_types.into_iter().collect(),
                    mem: from.mem().to_string(),
                })
                .collect();
            if params.detach_incoming {
                // Mem-replacement affordance: the caller intends a
                // same-name re-creation, so the referrers' edges stay
                // in their files and degrade to stubs until the
                // successor mem re-adopts them. Report the detached
                // set so the caller can verify re-adoption.
                detached_referrers = referrers;
            } else {
                return Err(crate::EngineError::MemHasIncomingRefs {
                    mem: params.name,
                    referrers,
                }
                .into());
            }
        }
    }

    // ---- Step 4 for a quarantined mount: the roster row ----
    // Nothing of the mem's content is needed: no lock of the mem, no
    // entity read. Entities of other mems that point into it point at
    // nothing since it went out of service; they are reported, never a
    // reason to refuse, because with the storage gone no caller could
    // ever satisfy that refusal.
    if out_of_service.is_some() {
        detached_referrers = referrers_into(engine, &params.name);
        let Some(taken) = engine.unregister_quarantined_mount(&params.name) else {
            return Err(engine.unknown_mem_error(&params.name.clone()).into());
        };
        if let Err(e) = engine.persist_state() {
            engine.restore_quarantined_mount(taken);
            return Err(e.into());
        }
        // The marker rule of a mount in service: a write mount whose
        // registry entry is this workspace's to keep gets it, when the
        // storage is there to read and write. Storage that is missing
        // gets nothing written, and a mount of another git directory
        // gets no marker.
        if taken.mount.capability == crate::workspace::MountCapability::Write
            && !is_foreign_storage(engine, &taken.mount)
            && storage_is_present(&taken.mount)
        {
            match engine.instantiate_backend(&taken.mount) {
                Ok(backend) => stamp_unregistered(backend.as_ref(), &params.name, &delete_ctx),
                Err(e) => tracing::warn!(
                    mem = %params.name,
                    error = %e,
                    "delete_mem: unregister succeeded but the storage could not be \
                     opened for the tombstone write; re-init will require an \
                     explicit --reattach flag"
                ),
            }
        }
        let mut warnings: Vec<crate::ops::WarningHint> = Vec::new();
        if engine.settings().mutations.require_notes.unwrap_or(false)
            && params.note.as_deref().is_none_or(|n| n.trim().is_empty())
        {
            warnings.push(crate::ops::WarningHint::NoteMissing {
                tool: "memstead_mem_delete".to_string(),
            });
        }
        return Ok(MemDeleteResponse {
            name: params.name,
            deleted_from_router: true,
            files_deleted: false,
            warnings,
            allowlist_entries_removed: Vec::new(),
            detached_referrers,
            pruned_orphan_config: None,
        });
    }

    // ---- Step 4 for a read-only mount: the roster row, nothing else ----
    if read_only_mount {
        let mount_record = engine.mount(&params.name).cloned();
        engine.unregister_read_mount(&params.name)?;
        if let Err(e) = engine.persist_state() {
            if let Some(mount) = mount_record
                && let Ok(restored) = engine.instantiate_backend(&mount)
            {
                let _ = engine.register_read_mount(
                    mount,
                    restored,
                    crate::mem::MemOrigin::ExplicitToml,
                );
            }
            return Err(e.into());
        }
        let mut warnings: Vec<crate::ops::WarningHint> = Vec::new();
        if engine.settings().mutations.require_notes.unwrap_or(false)
            && params.note.as_deref().is_none_or(|n| n.trim().is_empty())
        {
            warnings.push(crate::ops::WarningHint::NoteMissing {
                tool: "memstead_mem_delete".to_string(),
            });
        }
        return Ok(MemDeleteResponse {
            name: params.name,
            deleted_from_router: true,
            files_deleted: false,
            warnings,
            allowlist_entries_removed: Vec::new(),
            detached_referrers,
            pruned_orphan_config: None,
        });
    }

    // ---- Step 4: router unregister ----
    // Returns the backend handle so step 5 can drive backend-side
    // cleanup without re-resolving the mount through the router
    // (which has already lost the entry by the time we get here).
    let mount_record = engine.mount(&params.name).cloned();
    let removed_backend = engine.unregister_writable_mem(&params.name)?;
    let backend =
        removed_backend.expect("mem_router().is_writable check above guarantees a present mount");

    // The roster first, before any storage is touched: a delete whose
    // roster write fails has deleted nothing, and the mem is registered
    // again so this engine keeps serving what the roster still names.
    // In the other order a failure left storage gone under a roster
    // entry that still named it.
    if let Err(e) = engine.persist_state() {
        if let Some(mount) = mount_record.clone()
            && let Ok(restored) = engine.instantiate_backend(&mount)
        {
            let _ =
                engine.register_writable_mem(mount, restored, crate::mem::MemOrigin::ExplicitToml);
        }
        return Err(e.into());
    }

    // ---- Step 4b: tombstone write (unregister-only path) ----
    // When the operator asked for
    // router-only removal (`delete_files: false`), stamp the surviving
    // config blob with an `unregistered_at` ISO-8601 marker so a
    // subsequent `memstead mem init <same-name>` can recognize the
    // residue as deliberate operator state (zero-friction reattach
    // path) versus crash residue (refuse with
    // `MEM_STORAGE_RESIDUE_DETECTED`).
    //
    // Failures here are non-fatal — the unregister has already
    // committed, and a missing tombstone only downgrades the
    // re-init flow (operator must pass `--reattach` explicitly).
    // The warning surfaces the missed write so the operator can
    // intervene if needed.
    //
    // A mem mounted from a git directory that is not this workspace's
    // own mem-repo is not retired by this workspace ceasing to mount
    // it: its registry entry belongs to the workspace that holds it,
    // which still serves it, and gets no tombstone.
    let foreign_storage = mount_record
        .as_ref()
        .is_some_and(|m| is_foreign_storage(engine, m));
    if !params.delete_files && !foreign_storage {
        stamp_unregistered(backend.as_ref(), &params.name, &delete_ctx);
    }

    // ---- Step 5: optional disk delete ----
    // `delete_files: true` runs BOTH halves of the symmetric cleanup:
    //   1. Backend-side `delete_artifacts()`. Folder + archive
    //      backends keep the default no-op. The git-branch backend
    //      drops `refs/heads/<branch_leaf>` and prunes
    //      `__MEMSTEAD:mems/<branch_leaf>/config.json` in a single
    //      ref-edit transaction.
    //   2. Folder-direct `remove_dir_all(location)` when the mount
    //      registered an on-disk directory (folder backends only).
    //      Git-branch backends register `dir: None` so this branch
    //      is skipped — the backend step above handled their state.
    // Any sub-step failing leaves the operation in a documented
    // partial state: the mem is already unregistered, `files_deleted`
    // ends `false`, and per-failure `MEM_FILES_NOT_DELETED` warnings
    // name the surviving artifact(s). `delete_files: false` returns
    // `files_deleted: false` silently (the archive-workflow contract).
    let mut warnings: Vec<crate::ops::WarningHint> = Vec::new();
    let files_deleted = if params.delete_files {
        // The deletion's provenance: the same context every other
        // mutation's commit carries, so the prune commit on
        // `__MEMSTEAD` names the actor, the note, the role and the
        // identity a reader of the mem-repo's history expects.
        let backend_ok = match backend.delete_artifacts(&delete_ctx) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(
                    mem = %params.name,
                    error = %e,
                    "delete_mem: unregister succeeded but backend artifact \
                     cleanup failed — leaving leftover refs / tree entries \
                     for explicit cleanup"
                );
                warnings.push(crate::ops::WarningHint::MemFilesNotDeleted {
                    mem: params.name.clone(),
                    reason: "backend_prune_failed".into(),
                    path: None,
                    error: Some(e.to_string()),
                });
                false
            }
        };
        let dir_ok = match mem_dir.as_ref() {
            Some(dir) => match std::fs::remove_dir_all(dir) {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!(
                        mem = %params.name,
                        path = %dir.display(),
                        error = %e,
                        "delete_mem: unregister succeeded but rmdir failed — \
                         leaving leftover files for explicit cleanup"
                    );
                    warnings.push(crate::ops::WarningHint::MemFilesNotDeleted {
                        mem: params.name.clone(),
                        reason: "rmdir_failed".into(),
                        path: Some(dir.display().to_string()),
                        error: Some(e.to_string()),
                    });
                    false
                }
            },
            // No on-disk directory to rmdir — mem-db-backed mount.
            // The backend step above carried the cleanup; no warning
            // here since the absence of a directory is the documented
            // shape, not a partial-state signal.
            None => true,
        };
        // The mem's binding records and their per-binding state go
        // with it: a record whose destination no longer exists is a
        // row pointing at nothing. (The mirror rows on the
        // schema-and-config ref went with the backend prune above.)
        let store_ok = match engine.workspace_root().map(|r| r.to_path_buf()) {
            Some(root) => match crate::pipeline_store::remove_mem_store(&root, &params.name) {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!(
                        mem = %params.name,
                        error = %e,
                        "delete_mem: unregister succeeded but the mem's store \
                         cleanup failed — leaving its records for explicit cleanup"
                    );
                    warnings.push(crate::ops::WarningHint::MemFilesNotDeleted {
                        mem: params.name.clone(),
                        reason: "store_cleanup_failed".into(),
                        path: None,
                        error: Some(e.to_string()),
                    });
                    false
                }
            },
            None => true,
        };
        backend_ok && dir_ok && store_ok
    } else {
        false
    };

    // ---- Step 6: policy scrub on destructive delete ----
    // When both refusal gates admitted and the destructive delete
    // committed, scrub
    // `.memstead/workspace.toml` of the now-dangling `[cross_mem_links]`
    // grants naming the deleted mem — its own key plus every peer's
    // allowlist value. The `[[mem_management.create|delete]]`
    // allowlist rules are deliberately preserved (forward-looking
    // permissions for the name, not references to the gone instance),
    // so a later `mem init <same name>` needs no fresh allow-create.
    // Refresh the engine's in-memory settings from the freshly-edited
    // workspace.toml so a follow-up `memstead_mem_create` against the
    // same name doesn't trip a stale grant, and `workspace show`
    // agrees with the on-disk file. Skipped for router-only unregister
    // (`delete_files: false`): the storage and grants survive
    // together, set to re-activate on a future reattach.
    let mut allowlist_entries_removed: Vec<AllowlistEntryRemoved> = Vec::new();
    if params.delete_files
        && let Some(root) = engine.workspace_root().map(|p| p.to_path_buf())
    {
        // Scrub failures are non-fatal but surfaced as warnings —
        // the delete itself committed, and dangling policy entries
        // would only cost reload-time `UNKNOWN_MEM` checks. Wrap
        // the typed enum in a warning code the agent can branch on.
        match crate::workspace_config_edit::scrub_policy_for_deleted_mem(&root, &params.name) {
            Err(e) => {
                tracing::warn!(
                    mem = %params.name,
                    error = %e,
                    "delete_mem: destructive delete committed but policy \
                     scrub failed — `.memstead/workspace.toml` may still \
                     reference the deleted mem"
                );
                // The caller hears it too: the grants naming the deleted
                // mem are still in the workspace config.
                warnings.push(crate::ops::WarningHint::WriteFollowUpFailed {
                    mem: params.name.clone(),
                    step: "policy_scrub".to_string(),
                    detail: format!(
                        "the delete landed, and the grants naming '{}' stay in \
                         .memstead/workspace.toml: {e}",
                        params.name
                    ),
                });
            }
            Ok(scrubbed) => {
                // Lift scrubbed entries into the response envelope
                // so the agent doesn't have to re-read
                // `workspace show` to learn the side effects of
                // the delete.
                allowlist_entries_removed = scrubbed
                    .into_iter()
                    .map(|e| match e {
                        crate::workspace_config_edit::ScrubbedEntry::CrossLink { from, to } => {
                            AllowlistEntryRemoved {
                                table: "cross_mem_links".to_string(),
                                pattern: None,
                                from: Some(from),
                                to: Some(to),
                            }
                        }
                    })
                    .collect();
                // Refresh the in-memory settings so the scrub takes
                // effect without a full reload. Best-effort: missing or
                // unparseable file leaves the existing in-memory
                // settings untouched (the scrub already succeeded; the
                // pre-scrub settings were strictly more permissive).
                let store = crate::workspace_store::FileWorkspaceStore::new();
                if let Ok(ws) = <crate::workspace_store::FileWorkspaceStore as crate::workspace_store::WorkspaceStoreAdapter>::load(
                        &store,
                        &root,
                    ) {
                        engine.set_settings(ws.settings);
                    }
            }
        }
    }

    // `require_notes` provenance nudge — inherited from the engine's
    // single enforcement point (see `create_mem`).
    if let Some(w) = engine.note_missing_warning("delete_mem", params.note.as_deref()) {
        warnings.push(w);
    }

    Ok(MemDeleteResponse {
        name: params.name,
        deleted_from_router: true,
        files_deleted,
        warnings,
        allowlist_entries_removed,
        detached_referrers,
        pruned_orphan_config: None,
    })
}

/// The quarantined mount `name`, when `memstead mem unregister` takes
/// it off the roster: a mount of a branch or a folder, of either
/// capability, that the roster names and no view holds. (An installed
/// archive is `memstead uninstall`'s to remove.)
fn removable_quarantined(
    engine: &crate::Engine,
    name: &str,
) -> Option<crate::engine::QuarantinedMem> {
    if engine.mount(name).is_some() {
        return None;
    }
    engine
        .quarantine_reason(name)
        .filter(|q| {
            matches!(
                q.mount.storage,
                crate::workspace::MountStorage::GitBranch { .. }
                    | crate::workspace::MountStorage::Folder { .. }
            )
        })
        .cloned()
}

/// Whether `mount` names a git directory that is not this workspace's
/// own mem-repo. Its registry entry belongs to the workspace that
/// holds it, which still serves it, so this workspace ceasing to mount
/// it writes no tombstone there.
fn is_foreign_storage(engine: &crate::Engine, mount: &crate::workspace::Mount) -> bool {
    crate::workspace::lives_in_another_git_directory(mount, engine.workspace_root()).is_some()
}

/// Whether the place `mount` names is on disk. A quarantined mount
/// whose storage is gone gets nothing written where it was.
fn storage_is_present(mount: &crate::workspace::Mount) -> bool {
    match &mount.storage {
        crate::workspace::MountStorage::GitBranch { gitdir, .. } => gitdir.is_dir(),
        crate::workspace::MountStorage::Folder { path } => path.is_dir(),
        _ => false,
    }
}

/// The entities of writable mems that hold an edge into `mem`, one
/// [`crate::ReferrerInfo`] per source entity, read from the sources'
/// own edges: for a mem that is out of service, whose entities are in
/// no store to walk from.
fn referrers_into(engine: &crate::Engine, mem: &str) -> Vec<crate::ReferrerInfo> {
    use std::collections::{BTreeMap, BTreeSet};
    let store = engine.store();
    let mut by_source: BTreeMap<String, (String, BTreeSet<String>)> = BTreeMap::new();
    for entity in store.all_entities() {
        if entity.mem == mem || !engine.mem_router().is_writable(&entity.mem) {
            continue;
        }
        for edge in store.outgoing(&entity.id) {
            if edge.target.mem() == mem {
                by_source
                    .entry(entity.id.to_string())
                    .or_insert_with(|| (entity.mem.clone(), BTreeSet::new()))
                    .1
                    .insert(edge.rel_type.clone());
            }
        }
    }
    by_source
        .into_iter()
        .map(|(from_id, (from_mem, rel_types))| crate::ReferrerInfo {
            from_id,
            rel_types: rel_types.into_iter().collect(),
            mem: from_mem,
        })
        .collect()
}

/// Stamp a mem's surviving config with the `unregistered_at` marker, so
/// a later `memstead mem init <same-name>` recognises the residue as
/// deliberate operator state (the reattach path) and not as crash
/// residue (`MEM_STORAGE_RESIDUE_DETECTED`).
///
/// Failures are not fatal: the unregister has landed, and a missing
/// marker only means the re-init needs an explicit `--reattach`.
fn stamp_unregistered(
    backend: &dyn crate::MemBackend,
    mem: &str,
    ctx: &crate::vcs::CommitContext<'_>,
) {
    match backend.read_mem_config() {
        Ok(Some(bytes)) => {
            match serde_json::from_slice::<memstead_schema::config::MemConfig>(&bytes) {
                Ok(mut cfg) => {
                    cfg.unregistered_at = Some(now_iso_utc());
                    match serde_json::to_vec_pretty(&cfg) {
                        Ok(mut new_bytes) => {
                            new_bytes.push(b'\n');
                            if let Err(e) = backend.write_mem_config(&new_bytes, ctx) {
                                tracing::warn!(
                                    mem = %mem,
                                    error = %e,
                                    "delete_mem: unregister succeeded but tombstone \
                                     write failed — re-init will require an explicit \
                                     --reattach flag"
                                );
                            }
                        }
                        Err(e) => tracing::warn!(
                            mem = %mem,
                            error = %e,
                            "delete_mem: tombstone serialize failed",
                        ),
                    }
                }
                Err(e) => tracing::warn!(
                    mem = %mem,
                    error = %e,
                    "delete_mem: tombstone-write skipped — config blob did not \
                     parse as MemConfig",
                ),
            }
        }
        Ok(None) => {
            // No on-disk config blob (folder backend with no
            // `.memstead/config.json`, or git-branch mount whose
            // `__MEMSTEAD:mems/.../config.json` was never written).
            // Nothing to stamp.
        }
        Err(e) => tracing::warn!(
            mem = %mem,
            error = %e,
            "delete_mem: tombstone-read skipped — backend read_mem_config errored",
        ),
    }
}

/// Prune the config blob of `name` on `__MEMSTEAD` when, and only when,
/// the name has a config there and no content branch: the leftover of
/// a create whose seed commit failed. Returns the pruned blob's path.
/// `None` when the workspace has no mem-repo, the name has no config,
/// or a branch exists (that is residue, not an orphan).
fn prune_orphan_config(
    engine: &crate::Engine,
    name: &str,
    ctx: &crate::vcs::CommitContext<'_>,
) -> Result<Option<String>, FullEngineError> {
    let Some(root) = engine.workspace_root().map(|r| r.to_path_buf()) else {
        return Ok(None);
    };
    let gitdir = root.join("mem-repo").join(".git");
    if !gitdir.is_dir() {
        return Ok(None);
    }
    let gitdir = gitdir.canonicalize().unwrap_or(gitdir);
    let Some(ops) = engine.git_branch_ops() else {
        return Ok(None);
    };
    let branch_ref = format!("refs/heads/{name}");
    let branch_exists = (ops.resolve_ref)(&gitdir, &branch_ref)
        .map_err(|e| crate::EngineError::Mem(format!("resolve {branch_ref}: {e}")))?
        .is_some();
    if branch_exists {
        return Ok(None);
    }
    // The backend reads the config by the branch's path on `__MEMSTEAD`;
    // the branch itself need not exist, and the schema plays no part.
    let probe_mount = crate::workspace::Mount {
        migration_target: None,
        check: None,
        mem: name.to_string(),
        schema: None,
        storage: crate::workspace::MountStorage::GitBranch {
            gitdir: gitdir.clone(),
            branch: branch_ref,
        },
        capability: crate::workspace::MountCapability::Write,
        lifecycle: crate::workspace::MountLifecycle::Eager,
        cross_linkable: true,
    };
    let Ok(backend) = engine.instantiate_backend(&probe_mount) else {
        return Ok(None);
    };
    if !matches!(backend.read_mem_config(), Ok(Some(_))) {
        return Ok(None);
    }
    (ops.prune_config_blob)(&gitdir, name, ctx)
        .map_err(|e| crate::EngineError::Mem(format!("orphan config prune: {e}")))?;
    Ok(Some(format!("__MEMSTEAD:mems/{name}/config.json")))
}

// ---------------------------------------------------------------------------
// `memstead_mem_create` orchestration
// ---------------------------------------------------------------------------

/// Explicit storage-backend override for [`create_mem`]. The default
/// (`MemCreateParams.storage: None`) keeps the workspace-shape
/// heuristic: git-branch when `<workspace_root>/mem-repo/.git/`
/// exists, folder otherwise. Passing `Some(_)` pins the backend
/// regardless of workspace shape — the mount loader and runtime
/// already handle mixed-backend workspaces (per-mount backend
/// dispatch), so a folder mem can live beside git-branch mems.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageKind {
    /// Plain-markdown folder mount — the mem's files live at
    /// `location`, visible in the outer tree.
    Folder,
    /// Per-mem branch in the workspace's `mem-repo/.git/`. Requires
    /// a mem-repo workspace; refused with `InvalidInput` otherwise.
    GitBranch,
}

/// Parameters for [`create_mem`]. Mirrors the `memstead_mem_create`
/// MCP tool's wire shape 1:1.
///
/// Hierarchical paths are first-class mem identifiers — there is no
/// separate `path` field; `name` carries the full path
/// (e.g. `"team/sub-mem"`) directly, validated via
/// [`crate::entity::id::validate_mem_name_grammar`]. The
/// branch ref composes as `refs/heads/<name>` and the `__MEMSTEAD`
/// config blob as `__MEMSTEAD:mems/<name>/config.json` with no extra
/// composition step.
#[derive(Debug, Clone)]
pub struct MemCreateParams {
    /// Name of the new mem — the full hierarchical identifier
    /// (e.g. `"sub-mem"` for flat layouts or `"team/sub-mem"`
    /// for hierarchical layouts). Must be unique across every
    /// visible mem in the current snapshot, match the basename of
    /// `location` (folder backend identity invariant on the
    /// trailing path segment), and satisfy the mem-name grammar
    /// (`[a-z0-9-]+(/[a-z0-9-]+)*`).
    pub name: String,
    /// Target location. Absolute or workspace-relative.
    /// Canonicalized inside the orchestrator before the allowlist
    /// check.
    pub location: std::path::PathBuf,
    /// Schema pin for the new mem (`name@x.y.z`).
    pub schema_ref: memstead_schema::SchemaRef,
    /// Optional vcs config override (signing keys, identity hints).
    /// Persisted into the per-mem config blob alongside `schema`
    /// and `name`. Most callers pass `None` — defaults come from
    /// the workspace's `.memstead/workspace.toml`. Mirrors full's
    /// `memstead_git_branch::MemCreateParams.vcs`.
    pub vcs: Option<memstead_schema::VcsConfig>,
    /// Agent-authored provenance note (≤[`NOTE_MAX_LEN`] chars).
    pub note: Option<String>,
    /// Process-scoped operator-mode posture. When `true`, the
    /// orchestrator skips the `[[mem_management.create]]` allowlist
    /// gate and the matched-rule schema gate it derives — every other
    /// check (input validation, schema canonicalisation, basename
    /// invariant, name collision, backend instantiation) runs
    /// identically. Set only by transports that established operator
    /// intent at boot (`memstead-mcp --operator-mode`); never accepted as
    /// a wire-shape input from agents. Defaults to `false` —
    /// agent-mode.
    pub operator_mode: bool,
    /// Explicit recovery action for
    /// the case where the storage already carries residue for the
    /// composed branch path. `None` is the default — the engine
    /// then routes by tombstone presence: residue with an
    /// `unregistered_at` tombstone (deliberate operator state from
    /// `memstead mem unregister`) defaults to [`RecoveryAction::Reattach`],
    /// residue without a tombstone refuses with
    /// `MEM_STORAGE_RESIDUE_DETECTED`. Setting an explicit value
    /// overrides the tombstone-driven default. A bare `mem init`
    /// against a name with no residue at all ignores this field
    /// (the happy path is unchanged).
    pub recovery: Option<crate::RecoveryAction>,
    /// Optional opaque per-instance writing guidance, persisted
    /// verbatim into the new mem's config (`writeGuidance`) in the
    /// seed commit. The engine never inspects the map's contents
    /// (`writeGuidance` is client-owned
    /// vocabulary); a client that read a schema package's
    /// `mem-template.json` fills the instance keys and passes them
    /// here. Empty map (the default) seeds no guidance, identical to
    /// pre-parameter behaviour.
    pub write_guidance: std::collections::HashMap<String, serde_json::Value>,
    /// Explicit storage-backend override. `None` (default) keeps the
    /// workspace-shape heuristic — git-branch when
    /// `<workspace_root>/mem-repo/.git/` exists, folder otherwise.
    /// `Some(StorageKind::Folder)` forces a folder mount even in a
    /// mem-repo workspace: the mem's markdown files live at
    /// `location`, visible in the outer tree.
    /// `Some(StorageKind::GitBranch)` in a workspace WITHOUT
    /// `mem-repo/.git/` refuses with `EngineError::InvalidInput` —
    /// there is no gitdir to host the branch.
    pub storage: Option<StorageKind>,
    /// Caller category for the seed commit's provenance trailer.
    /// Transports pass their own: MCP `Actor::Agent`, the CLI
    /// `Actor::Cli`, application embedders (HTTP) `Actor::App`.
    /// Pre-parameter behaviour hardcoded `Agent` for every transport —
    /// app-embedder mem creations were misattributed as agent
    /// writes.
    pub actor: crate::vcs::Actor,
    /// Client identity paired with `actor` — renders `name@version`
    /// in the seed commit's `Client:` trailer and derives its author,
    /// exactly as entity mutations do.
    pub client: Option<crate::vcs::ClientId>,
}

/// Response shape from [`create_mem`].
#[derive(Debug, Clone)]
pub struct MemCreateResponse {
    pub name: String,
    pub location: std::path::PathBuf,
    pub schema_ref: memstead_schema::SchemaRef,
    /// Write identifier of the seed write. git-branch backends
    /// produce the seed commit's 40-char hex sha; folder backends
    /// produce a synthetic id (UNIX-nanos + counter, hex per the
    /// trait's contract). Not a change cursor: poll
    /// `memstead_changes_since` from the `head` it reports, never
    /// from this value. Non-empty on every fresh create; the empty
    /// string (`""`) signals the reattach branch was taken — pair
    /// with the `MEM_REATTACHED_AFTER_UNREGISTER` warning surfaced
    /// via [`Self::warnings`] for full context.
    pub seed_write_id: String,
    /// Non-fatal findings emitted during the create / reattach
    /// pipeline. Today populated only by the reattach branch with a
    /// `MEM_REATTACHED_AFTER_UNREGISTER` warning carrying
    /// `{mem, unregistered_at}`. Fresh-create
    /// (residue absent or force-overwrite branch taken) leaves this
    /// empty.
    pub warnings: Vec<crate::ops::WarningHint>,
}

/// Classify a structurally-invalid mem name into the typed
/// `FullEngineError::InvalidMemName.reason` discriminator. Returns
/// `None` when the name passes the structural check and the caller
/// should proceed to the regex-level grammar check + allowlist gate.
///
/// Discriminator vocabulary:
/// - `empty` — `params.name == ""`.
/// - `whitespace` — input contains any ASCII whitespace, or is non-
///   empty but trims to empty.
/// - `reserved_prefix` — any path segment starts with `__` (the
///   reserved prefix the engine uses for `__MEMSTEAD` registry refs and
///   similar). Caught early so the operator sees the intent rather
///   than a regex no-match.
/// - `invalid_char` — fallback for anything else the grammar rejects
///   (non-printable, non-ASCII letters, reserved characters).
pub(crate) fn classify_invalid_mem_name(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return Some("empty");
    }
    if name.chars().any(char::is_whitespace) {
        return Some("whitespace");
    }
    if name.split('/').any(|seg| seg.starts_with("__")) {
        return Some("reserved_prefix");
    }
    None
}

/// Create a new writable mem at runtime. Unified counterpart to
/// full's `memstead_git_branch::mem_management::create_mem`. Routes
/// through the engine's installed [`crate::BackendFactory`] so the
/// same call site materialises folder, archive, or git-branch
/// backends transparently — production full consumers install
/// `memstead_git_branch::storage::instantiate_full_backend` at boot via
/// `engine_from_workspace_root`.
///
/// Pipeline:
/// 0. Input validation (note length, optional `path` segments).
///    - 0b. Schema canonicalization against the built-in catalogue.
///      Workspace-authored schemas are resolved by the workspace's
///      schemas_dir, not yet here.
/// 1. Canonicalize location against `engine.workspace_root()`
///    (relative paths) or take absolute paths as-is.
///    - 1a. Allowlist match against the composed candidate
///      (`<path>/<name>` when `path` is `Some`, else `<name>`).
///    - 1b. Schema gate against matched rule's `schemas` list. `["*"]`
///      wildcard admits any schema.
///    - 1c. Basename invariant: `params.name` MUST equal the canonical
///      location's basename.
/// 2. Name collision probe against the current mem_router
///    snapshot. The rich tree-walk collision detector (with
///    `colliding_paths` envelope payload) belongs to the git-branch
///    ops; this path surfaces collisions through the snapshot probe with the
///    same `EngineError::MemNameCollision` discriminant.
/// 3. Build [`memstead_schema::config::MemConfig`] bytes.
///    - 3b. Pick the storage variant: `params.storage` when set
///      (explicit [`StorageKind`] override — folder mems beside
///      git-branch mems in one workspace), else by workspace shape
///      (git-branch when `<workspace_root>/mem-repo/.git/` exists,
///      folder otherwise). The branch leaf composes as
///      `<path>/<name>`.
/// 4. Write `<location>/.memstead/config.json` for folder mounts
///    only. Git-branch mounts skip the on-disk write — the
///    per-mem config travels in the workspace's `__MEMSTEAD` registry
///    ref.
/// 5. Materialise the backend via the engine's
///    [`crate::BackendFactory`], commit the seed (real sha for
///    git-branch, synthetic id for folder), and register via
///    [`crate::Engine::register_writable_mem`] with
///    [`crate::MemOrigin::RuntimeCreated`].
pub fn create_mem(
    engine: &mut crate::Engine,
    mut params: MemCreateParams,
) -> Result<MemCreateResponse, FullEngineError> {
    // ---- Step 0: input validation ----
    if let Some(note) = params.note.as_deref()
        && note.chars().count() > NOTE_MAX_LEN
    {
        return Err(crate::EngineError::InvalidInput(format!(
            "note exceeds {NOTE_MAX_LEN} characters"
        ))
        .into());
    }
    // The create's provenance, built once: the seed commit, the config
    // blob on the schema-and-config ref, a tombstone clear on reattach
    // and a force-overwrite prune all carry it.
    let seed_ctx = engine.commit_context(
        Some("memstead_mem_create"),
        params.actor,
        params.client.clone(),
        params.note.clone(),
    );
    // Hierarchical paths are first-class. `params.name` carries the
    // full path (e.g. `"team/sub-mem"`); the grammar validator
    // accepts both flat and hierarchical forms and refuses
    // malformations (leading / trailing / double slashes, segments
    // outside `[a-z0-9-]+`).
    //
    // Structural-failure modes get typed reasons before the allowlist
    // check fires, so the four distinct shapes (empty / whitespace /
    // invalid-char / reserved-prefix) stay distinguishable from a
    // legitimate authorisation refusal rather than collapsing into the
    // post-allowlist `MEM_PATH_NOT_ALLOWED (no_match)` envelope.
    if let Some(reason) = classify_invalid_mem_name(&params.name) {
        return Err(FullEngineError::InvalidMemName {
            name: params.name.clone(),
            reason,
        });
    }
    // Grammar check (regex-level shape) for anything the structural
    // classifier did not catch. The grammar refusals shouldn't fire
    // here in practice — `classify_invalid_mem_name` already covers
    // every concrete malformation. But keep the call as a defense in
    // depth in case the grammar tightens later; route through the
    // typed `invalid_char` reason so the wire shape stays consistent.
    if crate::entity::id::validate_mem_name_grammar(&params.name).is_err() {
        return Err(FullEngineError::InvalidMemName {
            name: params.name.clone(),
            reason: "invalid_char",
        });
    }
    // A name a mem out of service holds is answered with that mem's
    // state and reason, before anything else is resolved: its storage
    // is no residue of an earlier session, and the repair is the mem's
    // own.
    if engine.quarantine_reason(&params.name).is_some() {
        return Err(engine.unknown_mem_error(&params.name).into());
    }

    // ---- Step 0b: schema canonicalization ----
    // Resolve the agent-supplied schema pin against the engine's full
    // loaded catalogue: workspace-authored schemas from the backend's
    // local storage (folder `.memstead/schemas/` or the git-branch
    // `__MEMSTEAD:schemas/` ref) layered over the built-ins. A mem can
    // therefore pin a schema installed onto the backend via
    // `memstead schema install`, not just a built-in.
    let mut builtin_schemas: Vec<std::sync::Arc<memstead_schema::Schema>> =
        engine.workspace_schemas().to_vec();
    builtin_schemas.extend_from_slice(engine.builtin_schemas());
    let resolved_schema = crate::engine::SchemaResolver::new(&builtin_schemas)
        .resolve(&params.schema_ref)
        .map_err(|sources| {
            engine.unresolved_pin(Some(&params.name), &params.schema_ref, sources)
        })?;
    let canonical_schema_ref = memstead_schema::SchemaRef::new(
        resolved_schema.manifest.name.clone(),
        resolved_schema.version.clone(),
    );
    params.schema_ref = canonical_schema_ref.clone();

    // ---- Step 1: canonicalize location ----
    let workspace_root = engine.workspace_root().map(|p| p.to_path_buf());
    let absolute = if params.location.is_absolute() {
        params.location.clone()
    } else if let Some(root) = workspace_root.as_ref() {
        root.join(&params.location)
    } else {
        // No workspace_root set (tests, ad-hoc consumers). Treat
        // relative as relative-to-CWD by canonicalising directly;
        // the basename invariant + allowlist still apply.
        params.location.clone()
    };
    let canonical = canonicalize_maybe_missing(&absolute);
    // The mount record keeps the caller's *expressed* anchoring: a
    // relative `location` stays the lexical workspace-root join (no
    // `..` resolution, no symlink normalisation), so
    // `relativize_mount_path`'s lexical strip_prefix recovers the
    // same relative form at serialisation time — an out-of-root
    // location like `../public/engineering` lands in `mounts.json`
    // as that relative path and survives cloning the tree to a
    // different absolute prefix. An absolute `location` stays
    // absolute — machine-pinned by expression. Every validation
    // below (basename invariant, outside-workspace check, residue
    // probes) still runs on `canonical`. Without a workspace_root
    // there is nothing to anchor portability against, so the
    // canonical form is the honest record.
    let mount_path = if workspace_root.is_some() {
        absolute.clone()
    } else {
        canonical.clone()
    };

    // ---- Step 1.9: a view hosts no mem of its own ----
    // A workspace that mounts git branches out of another workspace's
    // git directory and carries no `mem-repo/` has no store to host a
    // new branch. A mem created here would be a folder mem in the
    // view's directory, and once the view's git mounts are taken off
    // the workspace would read as the folder shape around that mem,
    // with no verb left that removes it. The create refuses, as it did
    // before such a workspace counted as git-backed.
    if let Some(root) = workspace_root.as_deref()
        && !root.join("mem-repo").join(".git").is_dir()
        && crate::is_mem_repo_shaped(root)
    {
        return Err(crate::EngineError::InvalidInput(format!(
            "this workspace mounts mems out of another workspace's git directory and has no \
             mem-repo of its own to host mem `{}`: create the mem in the workspace that holds \
             the git directory, then mount it here with `memstead mem mount`",
            params.name
        ))
        .into());
    }

    // ---- Step 1a0: a reattach adopts the leftover's own schema pin ----
    // A reattach takes the leftover as it is, its pin included. The
    // schema the caller named says nothing about a mem that already
    // exists (the CLI names its default when none is given): recorded
    // as the mount's pin it contradicted the mem's own, the reply
    // repeated it, and the allowlist judged a schema the mem does not
    // carry. A pin that does not resolve refuses here, before anything
    // is written: the attach refused it too, but only after the
    // tombstone of an unregister was cleared, and with advice to repin
    // a mem that is off the roster and out of that command's reach. A
    // reattach keeps the pin it finds, so the remedy is the schema.
    let canonical_schema_ref = match leftover_pin_for_reattach(
        engine,
        &params,
        workspace_root.as_deref(),
        &canonical,
        &canonical_schema_ref,
    ) {
        None => canonical_schema_ref,
        Some(pin) => {
            let schema = crate::engine::SchemaResolver::new(&builtin_schemas)
                .resolve(&pin)
                .map_err(|sources| {
                    crate::EngineError::unresolved_schema_pin(
                        engine.failed_schema_packages(),
                        Some(&params.name),
                        &pin,
                        sources,
                    )
                    .with_install_hint(|| {
                        workspace_root
                            .as_deref()
                            .and_then(|root| {
                                crate::engine::error::probe_authoring_package(root, &pin.name)
                            })
                            .unwrap_or_else(|| {
                                crate::engine::error::SCHEMA_INSTALL_PACKAGE_UNKNOWN.to_string()
                            })
                    })
                })?;
            memstead_schema::SchemaRef::new(schema.manifest.name.clone(), schema.version.clone())
        }
    };
    params.schema_ref = canonical_schema_ref.clone();

    // ---- Step 1a: allowlist match ----
    // Compose the allowlist candidate from the optional `<path>`
    // plus `<name>`. Flat layout (path = None) candidate is just
    // `<name>`; hierarchical layout candidate is `<path>/<name>`
    // (used by the rule lookup and surfaced in the
    // `MEM_PATH_NOT_ALLOWED` envelope's `details.candidate` field).
    //
    // Operator-mode bypasses Step 1a and Step 1b entirely. The
    // outside-workspace check below also folds in — operators
    // typically rebuild from scratch and may place a mem outside
    // any allowlist'd region. Every safety-shaped check (schema
    // canonicalisation, basename invariant, name collision) stays
    // unconditional.
    if !params.operator_mode {
        admit_by_create_rules(
            engine,
            &params.name,
            &canonical,
            &canonical_schema_ref,
            &builtin_schemas,
        )?;
    }

    // ---- Step 1c: basename invariant ----
    // Enforced for folder creates only, because the equivalent
    // invariant is implicit on the git-branch path: `params.name` IS
    // the branch identifier, and `params.location` is ignored at
    // runtime (the mem has no on-disk identity beyond the gitdir).
    //
    // Mem names accept hierarchical paths (`team/sub-mem`). The
    // on-disk basename matches the LAST segment of the path —
    // folder-backed
    // hierarchical mems register under `<location>/sub-mem`
    // even when their identity is `team/sub-mem`.
    let workspace_has_mem_repo = workspace_root
        .as_ref()
        .map(|root| root.join("mem-repo").join(".git").is_dir())
        .unwrap_or(false);
    // Resolve the effective storage kind once: the explicit override
    // wins; `None` keeps the workspace-shape heuristic (behaviour-
    // preserving for existing callers). An explicit git-branch
    // request without a mem-repo has no gitdir to host the branch —
    // typed refusal rather than a downstream instantiate failure.
    let storage_kind = effective_storage_kind(params.storage, workspace_has_mem_repo);
    if storage_kind == StorageKind::GitBranch && !workspace_has_mem_repo {
        return Err(crate::EngineError::InvalidInput(
            "storage: git-branch requires a mem-repo workspace \
             (<workspace_root>/mem-repo/.git/ not found) — omit the \
             override or pass storage: folder"
                .to_string(),
        )
        .into());
    }
    if storage_kind == StorageKind::Folder
        && let Some(root) = workspace_root.as_deref()
        && !(canonical == canonicalize_maybe_missing(root) && !crate::has_own_mem_repo(root))
        && folder_is_not_the_mems_to_remove(&canonical, root)
    {
        // A folder mem does not start in the workspace's git directory
        // or its state, nor in another workspace's directory: nothing
        // there is a mem's to own, and a later delete would take it
        // along. (The root of a workspace without a mem-repo is where a
        // folder workspace keeps its one mem; that stays.)
        return Err(crate::EngineError::InvalidInput(format!(
            "a folder mem cannot live at {}: that is a workspace's directory, or lies in or over \
             this workspace's git directory or its state",
            canonical.display()
        ))
        .into());
    }
    if storage_kind == StorageKind::Folder {
        let target_basename = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let name_leaf = params
            .name
            .rsplit('/')
            .next()
            .unwrap_or(params.name.as_str());
        if target_basename != name_leaf {
            return Err(crate::EngineError::InvalidInput(format!(
                "mem name '{}' (leaf '{}') does not match the basename '{}' of the canonical location '{}' \
                 — rename either side so the registered identity's leaf matches the on-disk basename",
                params.name,
                name_leaf,
                target_basename,
                canonical.display()
            ))
            .into());
        }
    }

    // ---- Step 2: name collision probe (snapshot only) ----
    if let Some(existing) = engine.mem_router().origin_for_mem(&params.name) {
        return Err(crate::EngineError::MemNameCollision {
            name: params.name,
            source_origin: existing.render_source(),
        }
        .into());
    }
    if engine
        .mem_router()
        .archive_path_for_mem(&params.name)
        .is_some()
    {
        return Err(crate::EngineError::MemNameCollision {
            name: params.name,
            source_origin: "attached read mem".to_string(),
        }
        .into());
    }

    // ---- Step 2a: ref-namespace probe (git-branch only, before any write) ----
    // Git keeps refs as files in directories, so `refs/heads/library/sample`
    // and `refs/heads/library/sample/notes` can never coexist. Without
    // this probe the second create failed inside its seed commit, with a
    // low-level ref-edit error, after the config had already landed on
    // `__MEMSTEAD`. Asked here, with nothing written yet, the refusal is
    // typed and names both sides. The exact name is not a conflict (that
    // is the residue probe's case, next).
    if storage_kind == StorageKind::GitBranch
        && let Some(root) = workspace_root.as_deref()
        && let Some(ops) = engine.git_branch_ops()
    {
        let gitdir = root.join("mem-repo").join(".git");
        let gitdir = gitdir.canonicalize().unwrap_or(gitdir);
        let conflicting = (ops.branch_namespace_conflicts)(&gitdir, &params.name)
            .map_err(|e| crate::EngineError::Mem(format!("ref namespace probe: {e}")))?;
        if !conflicting.is_empty() {
            let suggestion = sibling_name_suggestion(&params.name, &conflicting);
            return Err(FullEngineError::MemNameRefConflict {
                branch_ref: format!("refs/heads/{}", params.name),
                name: params.name,
                conflicting_branches: conflicting,
                suggestion,
            });
        }
    }

    // ---- Step 2b: storage residue probe (mem-repo only) ----
    // A name absent from the in-memory router can still have storage
    // residue — a per-mem content branch +
    // `__MEMSTEAD:mems/<branch_leaf>/config.json` blob surviving a
    // `memstead mem unregister` (deliberate operator state), a crash
    // mid-create, or a partially-failed delete. Without this probe the
    // seed-commit step would silently re-attach (resurrecting deleted
    // entities) or fail with a low-level `HashMismatch` carrying no
    // useful recovery context. The probe here is path-aware: the
    // composed `branch_leaf`
    // (`<mem_path>/<name>` for hierarchical, bare `<name>` for
    // flat) is the exact branch ref to inspect — `find_branches_by_leaf`
    // is too permissive (would match `other-team/<name>` for
    // `team/<name>`).
    //
    // Folder creates don't have a branch-residue concept (even in a
    // mem-repo workspace where the explicit override forces folder);
    // their analogous probe is "does `<location>/.memstead/config.json`
    // already exist?" — which Step 4 below already enforces via
    // `ConfigAlreadyExists`. The residue refusal is git-branch-only.
    // Hierarchical paths are first-class: the composed branch path IS
    // the mem name
    // (`params.name` carries the full `team/sub-mem` form
    // directly). Bound to a local for readability and to match the
    // reattach + force-overwrite arm shapes that still need a
    // `&str` reference.
    let composed_branch_leaf = params.name.clone();
    let residue_probe = if storage_kind == StorageKind::Folder {
        ResidueProbe::None
    } else {
        residue_probe_for_workspace(
            engine,
            workspace_root.as_deref(),
            &composed_branch_leaf,
            &params.name,
            &canonical_schema_ref,
        )
    };
    // The match discriminates the residue routes: `None` / fresh-create
    // and `ForceOverwrite` fall through to Step 3 below; `Reattach`
    // early-returns with the warning surfaced via the response's
    // `warnings` field. The match value itself is unused once those
    // branches have taken effect — the warning emission lives on the
    // response, not the discarded binding.
    let _: Option<crate::ops::WarningHint> = match residue_probe {
        ResidueProbe::None => None,
        ResidueProbe::Present {
            branch_ref,
            config_blob,
            existing_config,
            entity_count,
        } => {
            let tombstone = existing_config
                .as_ref()
                .and_then(|c| c.unregistered_at.clone());
            let effective_action = params
                .recovery
                .or_else(|| tombstone.as_ref().map(|_| crate::RecoveryAction::Reattach));
            match effective_action {
                None => {
                    return Err(FullEngineError::MemStorageResidueDetected {
                        branch_ref,
                        config_blob,
                        entity_count,
                    });
                }
                Some(crate::RecoveryAction::HardCleanupFirst) => {
                    return Err(FullEngineError::MemStorageResidueDetected {
                        branch_ref,
                        config_blob,
                        entity_count,
                    });
                }
                Some(crate::RecoveryAction::ForceOverwrite) => {
                    // Force-overwrite — prune the residual branch and
                    // `__MEMSTEAD` config blob in one ref-edit
                    // transaction, then fall through to Steps 3-5
                    // (normal create path). The match arm yields
                    // `None` so no warning rides on the response;
                    // the prior entities are gone by design.
                    let workspace_root_ref = workspace_root.as_ref().ok_or_else(|| {
                        crate::EngineError::InvalidInput(
                            "force_overwrite requires a workspace_root \
                                 to locate mem-repo/.git/"
                                .to_string(),
                        )
                    })?;
                    let gitdir = workspace_root_ref.join("mem-repo").join(".git");
                    let canonical_gitdir = gitdir.canonicalize().unwrap_or(gitdir);
                    let ops = engine.git_branch_ops().ok_or_else(|| {
                        crate::EngineError::InvalidInput(
                            "force_overwrite requires the git-branch ops \
                             bundle (full boot only) — folder workspaces \
                             have no branch residue to prune"
                                .to_string(),
                        )
                    })?;
                    (ops.prune_residue)(&canonical_gitdir, &composed_branch_leaf, &seed_ctx)
                        .map_err(|e| {
                            crate::EngineError::Mem(format!("force_overwrite prune: {e}"))
                        })?;
                    // Fall through to Step 3 — the residue is gone,
                    // create proceeds normally and the fresh seed
                    // commit is the new branch tip.
                    None
                }
                Some(crate::RecoveryAction::Reattach) => {
                    // Reattach path — register the existing branch
                    // as a fresh writable mount, skip the seed
                    // commit (the branch already carries history),
                    // clear the tombstone if present, surface the
                    // audit warning. Falls out below via early
                    // return so steps 3-5 stay aligned with the
                    // fresh-create path.
                    let workspace_root_ref = workspace_root.as_ref().ok_or_else(|| {
                        crate::EngineError::InvalidInput(
                            "reattach requires a workspace_root \
                                 to locate mem-repo/.git/"
                                .to_string(),
                        )
                    })?;
                    let gitdir = workspace_root_ref.join("mem-repo").join(".git");
                    let canonical_gitdir = gitdir.canonicalize().unwrap_or(gitdir);
                    let mount = crate::workspace::Mount {
                        migration_target: None,
                        check: None,
                        mem: params.name.clone(),
                        schema: Some(canonical_schema_ref.clone()),
                        storage: crate::workspace::MountStorage::GitBranch {
                            gitdir: canonical_gitdir,
                            branch: format!("refs/heads/{composed_branch_leaf}"),
                        },
                        capability: crate::workspace::MountCapability::Write,
                        lifecycle: crate::workspace::MountLifecycle::Eager,
                        cross_linkable: true,
                    };
                    let backend = engine.instantiate_backend(&mount).map_err(|e| {
                        crate::EngineError::Mem(format!("reattach backend instantiate: {e}"))
                    })?;
                    // Clear the tombstone if one was present, so a
                    // future drift probe doesn't re-trigger the
                    // reattach branch.
                    if let Some(cfg) = existing_config.as_ref()
                        && cfg.unregistered_at.is_some()
                    {
                        let mut updated = cfg.clone();
                        updated.unregistered_at = None;
                        if let Ok(mut bytes) = serde_json::to_vec_pretty(&updated) {
                            bytes.push(b'\n');
                            if let Err(e) = backend.write_mem_config(&bytes, &seed_ctx) {
                                tracing::warn!(
                                    mem = %params.name,
                                    error = %e,
                                    "reattach: tombstone clear failed — \
                                     the marker survives; a re-unregister will \
                                     overwrite it",
                                );
                            }
                        }
                    }
                    let origin = crate::MemOrigin::RuntimeCreated {
                        at: std::time::SystemTime::now(),
                        by_tool: "memstead_mem_create (reattach)",
                    };
                    engine.register_writable_mem(mount, backend, origin)?;
                    seed_binding_mirror(engine, &params.name, params.note.as_deref());
                    engine.persist_state()?;
                    // Re-derive every writable mem's incoming-edge slice
                    // so other mems' relationships pointing at the
                    // reattaching mem land in the in-memory edge index.
                    // Rebuilding only from the reattaching mem's own
                    // outgoing edges would leave `memstead_health`
                    // undercounting cross-mem edges visible via
                    // `memstead_entity` on the on-disk markdown.
                    // Reuses the existing workspace-wide reload path
                    // (`memstead_reload` no-arg) — schema rebuild + per-mem
                    // bodies + read-mem re-attach + workspace.toml
                    // re-read. Reports are dropped; the side effect is
                    // the edge index re-derivation.
                    let _ = engine.reload_each_writable_mem_reports()?;
                    let mut warnings: Vec<crate::ops::WarningHint> = Vec::new();
                    if let Some(ts) = tombstone {
                        warnings.push(crate::ops::WarningHint::MemReattachedAfterUnregister {
                            mem: params.name.clone(),
                            unregistered_at: ts,
                        });
                    }
                    // Early return — the reattach path has no seed
                    // commit, no .memstead/config.json write. The branch
                    // tip stays as the prior session left it.
                    return Ok(MemCreateResponse {
                        name: params.name,
                        location: canonical,
                        schema_ref: canonical_schema_ref,
                        seed_write_id: String::new(),
                        warnings,
                    });
                }
            }
        }
    };
    // ---- Step 3: build MemConfig bytes ----
    // Every mem carries a populated `version` from creation
    // onward — `0.1.0` is the engine default; operators bump via
    // `memstead mem set-version` before publishing. Without this seed,
    // the export path hits the residual `MEM_CONFIG_INCOMPLETE` /
    // pre-fix `INTERNAL` collapse on the first archive attempt.
    let mem_config = memstead_schema::config::MemConfig {
        format: None,
        review_mark: None,
        mutation_stamp: None,
        forked_from: None,
        name: None,
        title: None,
        subject: None,
        version: Some(semver::Version::new(0, 1, 0)),
        description: None,
        authors: None,
        schema: Some(canonical_schema_ref.clone()),
        write_guidance: params.write_guidance.clone(),
        process_mem: None,
        rules: None,
        publish: None,
        language: None,
        read_mems: Default::default(),
        community: None,
        vcs: params.vcs.clone(),
        unregistered_at: None,
        renaming_from: None,
        sync_state: Default::default(),
        extra: Default::default(),
    };
    let config_bytes = serde_json::to_vec_pretty(&mem_config).map_err(|e| {
        crate::EngineError::InvalidInput(format!("could not serialize mem config: {e}"))
    })?;

    // ---- Step 3b: pick storage variant ----
    // `storage_kind` was resolved at Step 1c: the explicit
    // `params.storage` override when set, else the workspace-shape
    // heuristic (git-branch when `<workspace_root>/mem-repo/.git/`
    // exists, folder otherwise — gix-free, so the heuristic works in
    // an engine without the git-branch crate, which never has a mem-repo).
    //
    // The git-branch storage requires the engine to have the full
    // backend factory installed (`engine_from_workspace_root` does
    // this at boot). When the factory is the default local one, the
    // factory call below returns
    // [`crate::workspace_store::InstantiateError::GitBranchBackendUnavailable`]
    // — wrapped as `EngineError::Mem` in the seed-commit step.
    // The branch leaf IS `params.name` — no separate composition step.
    // Hierarchical identity lives directly in the mem name.
    let branch_leaf = params.name.clone();
    let storage = match storage_kind {
        StorageKind::GitBranch => {
            // Step 1c refused git-branch without a mem-repo, and the
            // mem-repo probe requires a workspace_root — this arm
            // always has one. The `ok_or_else` is defence in depth.
            let root = workspace_root.as_ref().ok_or_else(|| {
                crate::EngineError::InvalidInput(
                    "storage: git-branch requires a workspace_root \
                     to locate mem-repo/.git/"
                        .to_string(),
                )
            })?;
            let probe = root.join("mem-repo").join(".git");
            let gitdir = probe.canonicalize().unwrap_or(probe);
            crate::workspace::MountStorage::GitBranch {
                gitdir,
                branch: format!("refs/heads/{branch_leaf}"),
            }
        }
        StorageKind::Folder => crate::workspace::MountStorage::Folder {
            path: mount_path.clone(),
        },
    };
    let is_git_branch = matches!(storage, crate::workspace::MountStorage::GitBranch { .. });

    // ---- Step 4: write .memstead/config.json ----
    // Folder path: write the config blob to disk before instantiating
    // the backend so the post-register `read_mem_config()` sees it.
    // Git-branch path: skip the on-disk write — the per-mem config
    // travels in the workspace's `__MEMSTEAD` registry ref, not on disk.
    // The seed commit on the per-mem branch may also include a
    // `.memstead/config.json` blob for parity with folder backends; this
    // can be added later as an additive piece without changing the
    // wire shape.
    if !is_git_branch {
        std::fs::create_dir_all(&canonical).map_err(|e| {
            crate::EngineError::Mem(format!("create_dir_all {}: {e}", canonical.display()))
        })?;
        let memstead_dir = canonical.join(crate::MEM_META_DIR);
        std::fs::create_dir_all(&memstead_dir).map_err(|e| {
            crate::EngineError::Mem(format!("create_dir_all {}: {e}", memstead_dir.display()))
        })?;
        let config_path = memstead_dir.join("config.json");
        if config_path.exists() {
            // Folder-mem residue routing — the folder analogue of the
            // git-branch residue match above, honouring the same
            // `recovery` contract. Before this arm existed, a folder
            // mem whose mount was lost (or deliberately unregistered)
            // could never be re-attached: create refused with
            // `ConfigAlreadyExists` regardless of `recovery`, breaking
            // `mem unregister`'s documented re-init promise for
            // folder-backed mems.
            let existing_config = std::fs::read(&config_path).ok().and_then(|b| {
                serde_json::from_slice::<memstead_schema::config::MemConfig>(&b).ok()
            });
            let tombstone = existing_config
                .as_ref()
                .and_then(|c| c.unregistered_at.clone());
            let effective_action = params
                .recovery
                .or_else(|| tombstone.as_ref().map(|_| crate::RecoveryAction::Reattach));
            match effective_action {
                Some(crate::RecoveryAction::Reattach) => {
                    // Adopt the existing folder as-is: its config
                    // (version, description, syncState) and entity
                    // files stay untouched; only the mount is
                    // registered. No seed commit, no config write.
                    let mount = crate::workspace::Mount {
                        migration_target: None,
                        check: None,
                        mem: params.name.clone(),
                        schema: Some(canonical_schema_ref.clone()),
                        storage,
                        capability: crate::workspace::MountCapability::Write,
                        lifecycle: crate::workspace::MountLifecycle::Eager,
                        cross_linkable: true,
                    };
                    let backend = engine.instantiate_backend(&mount).map_err(|e| {
                        crate::EngineError::Mem(format!("reattach backend instantiate: {e}"))
                    })?;
                    // Clear the tombstone if one was present, so a
                    // future probe doesn't re-trigger this branch.
                    if let Some(cfg) = existing_config.as_ref()
                        && cfg.unregistered_at.is_some()
                    {
                        let mut updated = cfg.clone();
                        updated.unregistered_at = None;
                        if let Ok(mut bytes) = serde_json::to_vec_pretty(&updated) {
                            bytes.push(b'\n');
                            if let Err(e) = backend.write_mem_config(&bytes, &seed_ctx) {
                                tracing::warn!(
                                    mem = %params.name,
                                    error = %e,
                                    "reattach: tombstone clear failed — \
                                     the marker survives; a re-unregister will \
                                     overwrite it",
                                );
                            }
                        }
                    }
                    let origin = crate::MemOrigin::RuntimeCreated {
                        at: std::time::SystemTime::now(),
                        by_tool: "memstead_mem_create (reattach)",
                    };
                    engine.register_writable_mem(mount, backend, origin)?;
                    seed_binding_mirror(engine, &params.name, params.note.as_deref());
                    engine.persist_state()?;
                    // Same rationale as the git-branch reattach: re-derive
                    // every writable mem's incoming-edge slice so
                    // cross-mem edges pointing at the reattached mem land
                    // in the in-memory edge index.
                    let _ = engine.reload_each_writable_mem_reports()?;
                    let mut warnings: Vec<crate::ops::WarningHint> = Vec::new();
                    if let Some(ts) = tombstone {
                        warnings.push(crate::ops::WarningHint::MemReattachedAfterUnregister {
                            mem: params.name.clone(),
                            unregistered_at: ts,
                        });
                    }
                    return Ok(MemCreateResponse {
                        name: params.name,
                        location: canonical,
                        schema_ref: canonical_schema_ref,
                        seed_write_id: String::new(),
                        warnings,
                    });
                }
                Some(crate::RecoveryAction::ForceOverwrite) => {
                    // A folder mem's files sit visibly in the outer
                    // tree — often a directory the operator also owns
                    // for other purposes. Create never destroys such
                    // content; deletion stays a separate, named act.
                    return Err(crate::EngineError::InvalidInput(
                        "force_overwrite is not supported for folder residue — \
                         a folder mem's files live in the outer tree and are \
                         never destroyed by create. Remove the folder contents \
                         yourself, or re-attach them with recovery `reattach`"
                            .to_string(),
                    )
                    .into());
                }
                Some(crate::RecoveryAction::HardCleanupFirst) | None => {
                    return Err(FullEngineError::ConfigAlreadyExists { path: config_path });
                }
            }
        }
        std::fs::write(&config_path, &config_bytes).map_err(|e| {
            crate::EngineError::Mem(format!("write {}: {e}", config_path.display()))
        })?;
    }

    // ---- Step 5: instantiate backend + seed commit + register ----
    // Backend instantiation routes through `engine.instantiate_backend()`.
    // Full consumers install
    // `memstead_git_branch::storage::instantiate_full_backend` at boot so
    // the same call site produces git-branch backends when the mount
    // declares one (Step 3b above picks the variant by workspace
    // shape).
    //
    // Produce a real seed commit via the backend's commit method
    // before registering. Folder backends emit a synthetic id
    // (UNIX-nanos + counter, hex per the trait's contract);
    // git-branch backends produce real 40-char shas. Either way the
    // response carries a non-empty cursor.
    let mount = crate::workspace::Mount {
        mem: params.name.clone(),
        schema: Some(canonical_schema_ref.clone()),
        storage,
        capability: crate::workspace::MountCapability::Write,
        lifecycle: crate::workspace::MountLifecycle::Eager,
        cross_linkable: true,
        migration_target: None,
        check: None,
    };
    let backend = engine
        .instantiate_backend(&mount)
        .map_err(|e| crate::EngineError::Mem(format!("instantiate backend: {e}")))?;
    // For git-branch mounts, write the per-mem config blob to the
    // workspace's `__MEMSTEAD` ref before sealing the per-mem branch.
    // Folder mounts already wrote the config to disk in Step 4;
    // calling `write_mem_config` again would be redundant for
    // folder.
    if is_git_branch {
        backend
            .write_mem_config(&config_bytes, &seed_ctx)
            .map_err(|e| crate::EngineError::Mem(format!("write mem config: {e}")))?;
    }
    let seed_write_id =
        match backend.commit(&format!("memstead: create mem {}", params.name), &seed_ctx) {
            Ok(id) => id,
            Err(e) => {
                // A failed seed leaves no config behind: the blob written
                // above would otherwise sit on `__MEMSTEAD` naming a mem that
                // never came to exist, invisible to the router and to an
                // ordinary `mem delete`. The rollback touches the config
                // only, never a branch (whatever refused the seed may own
                // one).
                if let crate::workspace::MountStorage::GitBranch { gitdir, .. } = &mount.storage
                    && let Some(ops) = engine.git_branch_ops()
                    && let Err(rollback) = (ops.prune_config_blob)(gitdir, &params.name, &seed_ctx)
                {
                    tracing::warn!(
                        mem = %params.name,
                        error = %rollback,
                        "create_mem: seed commit failed and the config rollback failed too; \
                         `memstead mem delete <name> --operator-mode` removes the leftover"
                    );
                }
                return Err(crate::EngineError::Mem(format!("seed commit: {e}")).into());
            }
        };
    let origin = crate::MemOrigin::RuntimeCreated {
        at: std::time::SystemTime::now(),
        by_tool: "memstead_mem_create",
    };
    // Hierarchical identity lives in `mount.mem` directly — there is
    // exactly one identifier (the full path), with no separate
    // `params.path` plumbed into the router.
    engine.register_writable_mem(mount, backend, origin)?;
    seed_binding_mirror(engine, &params.name, params.note.as_deref());

    // Persist the updated mount list to the workspace store. Without
    // this, the per-mem branch + `__MEMSTEAD` config (or folder +
    // `.memstead/config.json`) lives on disk but the next CLI / MCP
    // process boots with an empty mount manifest — `unknown mem`
    // on every follow-up call. Engine-side rather than orchestrator-
    // side so every caller (MCP, CLI, in-process embedding)
    // inherits persistence by construction.
    //
    // A failed roster write takes the registration back: the engine then
    // serves no mem the roster does not name, and the seeded storage is
    // residue the next create of this name reports
    // (MEM_STORAGE_RESIDUE_DETECTED, with its recovery choices).
    if let Err(e) = engine.persist_state() {
        let _ = engine.unregister_writable_mem(&params.name);
        return Err(e.into());
    }

    // `require_notes` provenance nudge — inherited from the engine's
    // single enforcement point so mem lifecycle matches entity
    // mutations (no second, drift-prone implementation on the MCP
    // transport). The seed commit landed above; a noteless create
    // surfaces the warning without blocking.
    let note_warning = engine.note_missing_warning("create_mem", params.note.as_deref());
    let mut warnings: Vec<crate::ops::WarningHint> = note_warning.into_iter().collect();
    // Folder storage has no version control: say at creation what
    // provenance means there (changelog ledger, placeholder SHAs,
    // durability tied to the surrounding repo). A warning, never a
    // refusal — folder mems are a supported storage class. Git-branch
    // mounts carry real commits and get no notice.
    if storage_kind == StorageKind::Folder {
        warnings.push(crate::ops::WarningHint::FolderMemProvenance {
            mem: params.name.clone(),
        });
    }
    Ok(MemCreateResponse {
        name: params.name,
        location: canonical,
        schema_ref: canonical_schema_ref,
        seed_write_id,
        warnings,
    })
}

/// The create rules' verdict on a name a mem is about to take, shared by
/// `create_mem` and `fork_mem` (a fork obeys the same
/// `[[mem_management.create]]` table as any created mem). Runs the
/// allowlist match on the candidate (the full mem name), the
/// outside-workspace check on `canonical`, and the matched rule's
/// schema gate against `canonical_schema_ref`; returns the matched
/// rule. Operator mode skips the call entirely at both call sites.
pub(super) fn admit_by_create_rules(
    engine: &crate::Engine,
    name: &str,
    canonical: &std::path::Path,
    canonical_schema_ref: &memstead_schema::SchemaRef,
    catalogue: &[std::sync::Arc<memstead_schema::Schema>],
) -> Result<crate::workspace::CreateRuleSetting, FullEngineError> {
    use std::path::Path;
    // Hierarchical paths are first-class. The allowlist candidate IS
    // the mem name (no `<path>/<name>` composition step: the name
    // already carries the full path).
    let candidate: String = name.to_string();
    let workspace_root = engine.workspace_root();
    let create_rule_set = CreateRuleSet::new(engine.settings().mem_create_rules.clone())
        .map_err(|e| crate::EngineError::InvalidInput(format!("mem_create_rules: {e}")))?;
    let patterns_for_errors: Vec<String> = create_rule_set.patterns();

    if create_rule_set.is_empty() {
        return Err(FullEngineError::MemPathNotAllowed {
            attempted: canonical.to_path_buf(),
            candidate,
            patterns: patterns_for_errors,
            reason: "no_allowlist_configured",
            policy_table: "mem_management.create",
        });
    }
    let matched_rule = match create_rule_set.first_match(Path::new(&candidate)) {
        Some(r) => r.clone(),
        None => {
            return Err(FullEngineError::MemPathNotAllowed {
                attempted: canonical.to_path_buf(),
                candidate,
                patterns: patterns_for_errors,
                reason: "no_match",
                policy_table: "mem_management.create",
            });
        }
    };

    // Outside-workspace check (skipped when no workspace_root is
    // set — tests / ad-hoc).
    if let Some(root) = workspace_root
        && canonical.strip_prefix(root).is_err()
    {
        return Err(FullEngineError::MemPathNotAllowed {
            attempted: canonical.to_path_buf(),
            candidate,
            patterns: patterns_for_errors,
            reason: "outside_workspace",
            policy_table: "mem_management.create",
        });
    }

    // Schema gate against the matched rule's `schemas` list; `["*"]`
    // admits any schema.
    let schema_wildcard = matched_rule
        .schemas
        .iter()
        .any(|s| s == crate::SCHEMA_WILDCARD);
    if !schema_wildcard {
        let requested_canonical = canonical_schema_ref.to_string();
        let mut allowed_canonical: Vec<String> = Vec::with_capacity(matched_rule.schemas.len());
        let mut allowed = false;
        for raw in &matched_rule.schemas {
            let parsed: memstead_schema::SchemaRef = match raw.parse() {
                Ok(r) => r,
                Err(_) => {
                    return Err(crate::EngineError::InvalidInput(format!(
                        "[mem_management] rule {:?}: schema entry {:?} is not a valid `name@version` pin",
                        matched_rule.pattern, raw,
                    ))
                    .into());
                }
            };
            let resolved = crate::engine::SchemaResolver::new(catalogue)
                .resolve(&parsed)
                .map_err(|sources| engine.unresolved_pin(Some(name), &parsed, sources))?;
            let canon_str = memstead_schema::SchemaRef::new(
                resolved.manifest.name.clone(),
                resolved.version.clone(),
            )
            .to_string();
            if canon_str == requested_canonical {
                allowed = true;
            }
            allowed_canonical.push(canon_str);
        }
        if !allowed {
            return Err(FullEngineError::MemSchemaNotAllowed {
                candidate,
                matched_pattern: matched_rule.pattern.clone(),
                requested_schema: requested_canonical,
                allowed_schemas: allowed_canonical,
            });
        }
    }
    Ok(matched_rule)
}

/// A sibling spelling git can hold for a name that sits below an
/// existing mem branch: the parent's path and the rest of the name
/// joined by a hyphen (`library/sample/notes` beside
/// `library/sample` becomes `library/sample-notes`). `None`
/// when the name is the parent of existing branches instead: no
/// single spelling follows from that shape.
pub(super) fn sibling_name_suggestion(name: &str, conflicting: &[String]) -> Option<String> {
    conflicting
        .iter()
        .filter_map(|parent| {
            name.strip_prefix(parent.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
                .map(|rest| format!("{parent}-{}", rest.replace('/', "-")))
        })
        .max_by_key(|s| s.len())
}

/// Canonicalize a path that may or may not yet exist. Walks up
/// until the first existing ancestor, canonicalizes that, and
/// appends the tail — preserving the original segment order. Falls
/// back to the input when every ancestor is unavailable.
///
/// Mirrors full's `canonicalize_maybe_missing` in
/// `memstead_git_branch::mem_management::create`. Lifted into memstead-engine
/// so the unified create orchestrator doesn't reach back to
/// memstead-git-branch.
fn canonicalize_maybe_missing(path: &std::path::Path) -> std::path::PathBuf {
    if let Ok(c) = path.canonicalize() {
        return c;
    }
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cursor: &std::path::Path = path;
    loop {
        if let Ok(c) = cursor.canonicalize() {
            let mut out = c;
            for seg in tail.iter().rev() {
                out.push(seg);
            }
            return out;
        }
        match cursor.file_name() {
            Some(name) => {
                tail.push(name.to_os_string());
                match cursor.parent() {
                    Some(parent) => cursor = parent,
                    None => return path.to_path_buf(),
                }
            }
            None => return path.to_path_buf(),
        }
    }
}

// ---------------------------------------------------------------------------
// Mem rename
// ---------------------------------------------------------------------------

/// Parameters for [`rename_mem`].
#[derive(Debug, Clone)]
pub struct MemRenameParams {
    /// Current mem name (full hierarchical identifier).
    pub old: String,
    /// Target mem name. Must satisfy the mem-name grammar and not be
    /// registered.
    pub new: String,
    /// When `true`, both allowlist gates (delete for `old`, create for
    /// `new`) are skipped — same posture as `create_mem` / `delete_mem`.
    pub operator_mode: bool,
    /// Agent-authored provenance note (≤[`NOTE_MAX_LEN`] chars),
    /// carried on every commit the rename produces.
    pub note: Option<String>,
}

/// Response of [`rename_mem`].
#[derive(Debug, Clone)]
pub struct MemRenameResponse {
    pub old: String,
    pub new: String,
    /// Mems whose entity files were rewritten by the reference sweep,
    /// in commit order.
    pub rewritten_mems: Vec<String>,
    /// `true` when the call completed a previously interrupted rename
    /// (the old name was already gone, the new mount present): only
    /// the idempotent halves ran (reference sweep, grants, binding /
    /// findings relocation).
    pub resumed: bool,
    pub warnings: Vec<crate::ops::WarningHint>,
}

/// Record `records` (binding name, bytes) under `mem` on the
/// schema-and-config ref, so the mirror there equals the disk store.
/// A workspace without a commit timeline records nothing.
fn mirror_binding_records(
    engine: &mut crate::Engine,
    mem: &str,
    records: Vec<(String, Vec<u8>)>,
    note: Option<&str>,
    verb: &str,
) -> Result<(), crate::backend::BackendError> {
    if records.is_empty() {
        return Ok(());
    }
    let edits: Vec<(String, Option<Vec<u8>>)> =
        records.into_iter().map(|(n, b)| (n, Some(b))).collect();
    engine.record_pipeline_edit_provenance(mem, "projections", &edits, note, verb)
}

/// Seed the mirror of a newly registered mem from the binding records
/// already on disk for its name: a binding may be declared before its
/// destination exists, and a force-overwrite create prunes the previous
/// life's rows. A failure here leaves the mem created and is logged;
/// the next edit of any record re-records it.
fn seed_binding_mirror(engine: &mut crate::Engine, mem: &str, note: Option<&str>) {
    let Some(root) = engine.workspace_root().map(|r| r.to_path_buf()) else {
        return;
    };
    let records = match crate::pipeline_store::mem_binding_records(&root, mem) {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!(mem, error = %e, "create_mem: could not read the binding records to mirror");
            return;
        }
    };
    if let Err(e) = mirror_binding_records(engine, mem, records, note, "adopt") {
        tracing::warn!(mem, error = %e, "create_mem: could not mirror the binding records");
    }
}

/// Which mode a mem rename runs in, from the mounts as they are: the
/// old mount (normal mode) or the fact that the identity flip already
/// happened (resumption). Asked twice: before the gates, so a refusal
/// writes nothing, and again under the rename's lock, because the
/// mounts a second process changed in between are the ones that count.
fn rename_mode(
    engine: &crate::Engine,
    params: &MemRenameParams,
) -> Result<(Option<crate::Mount>, bool), FullEngineError> {
    let old_mount = engine.mount(&params.old).cloned();
    let new_mount_present = engine.mount(&params.new).is_some();
    let resumed = match (&old_mount, new_mount_present) {
        (Some(_), true) => {
            return Err(crate::EngineError::MemNameCollision {
                name: params.new.clone(),
                source_origin: "registered mount".to_string(),
            }
            .into());
        }
        (Some(m), false) => {
            if m.capability != crate::MountCapability::Write {
                return Err(crate::EngineError::ReadOnlyMount(params.old.clone()).into());
            }
            false
        }
        (None, true) => {
            // The identity flip already happened — resumption mode, but
            // only for the mem this rename flipped: it is writable (a
            // rename never produces a read-only mount) and carries this
            // rename's old name as its resumption marker. Any other mem
            // under the new name is unrelated, and the old name is
            // simply unknown.
            let flipped_by_this_rename = engine.mem_router().is_writable(&params.new)
                && engine.mount(&params.new).is_some_and(|m| {
                    engine
                        .instantiate_backend(m)
                        .ok()
                        .and_then(|b| b.read_mem_config().ok().flatten())
                        .and_then(|bytes| {
                            serde_json::from_slice::<memstead_schema::config::MemConfig>(&bytes)
                                .ok()
                        })
                        .is_some_and(|c| c.renaming_from.as_deref() == Some(params.old.as_str()))
                });
            if !flipped_by_this_rename {
                return Err(engine.unknown_mem_error(&params.old.clone()).into());
            }
            true
        }
        (None, false) => {
            return Err(engine.unknown_mem_error(&params.old.clone()).into());
        }
    };
    Ok((old_mount, resumed))
}

/// Rename a mem: `old` → `new`, complete across every surface that
/// carries the name.
///
/// Entity ids are derived from `(mount name, file path)`, so the mem's
/// own entities re-id automatically once the mount is renamed; the
/// orchestrator's job is everything textual and structural around
/// that:
///
/// 1. **Reference sweep** ([`crate::Engine::rewrite_mem_references`]):
///    every `<old>--<slug>` / `<old>:<slug>` wiki-link and
///    Relationships entry in every writable mem (peers and the renamed
///    mem's own full-id self-references), plus the anchors-sidecar
///    keys — one commit per affected mem, all tagged with one
///    `logical_operation_id`.
/// 2. **Sync-state keys** in the mem's config
///    (`<old>/<binding>/<source>#…` → `<new>/…`), written to the
///    backend before the identity flip so the updated blob travels
///    with it.
/// 3. **Storage identity flip**: git-branch mounts move
///    `refs/heads/<old>` to `refs/heads/<new>` at the same tip
///    (history preserved) and relocate the `__MEMSTEAD:mems/` config
///    blob in one ref transaction; folder mounts keep their directory
///    (the mount name, not the path, is the identity).
/// 4. **Router / mounts**: the mount re-registers under the new name
///    and `mounts.json` is persisted.
/// 5. **Workspace grants**: `[cross_mem_links]` keys and named values
///    carrying `old` are rewritten to `new` in `workspace.toml`.
/// 6. **Binding + findings stores**:
///    `.memstead/projections/<old>/` and
///    `.memstead/state/findings/<old>/` move to `<new>/`, and each
///    relocated binding's `destination_mem` field is rewritten.
///
/// **Refusal atomicity:** every refusal (unknown mem, read-only mount,
/// grammar, collision, allowlists) fires before the first write — a
/// refused call leaves the workspace byte-identical.
///
/// **Locking:** the rename holds the write lock of every writable mem
/// from its first write to its last.
///
/// **Interruption:** the sweep commits per-mem, peers first and the
/// renamed mem last, and the identity flip follows it. A sweep that
/// fails after a mem committed returns `RENAME_PARTIAL_FAILURE`, which
/// states what landed; the mount still carries the old name, so
/// re-issuing the same `rename_mem` completes the operation. When
/// the identity flip has already happened (old gone, new present) the
/// call runs in *resumption mode*: only the idempotent halves execute.
///
/// **Grants:** the rewritten grants are read back into this engine's
/// settings at once, and another running engine adopts them with the
/// roster change the rename makes.
pub fn rename_mem(
    engine: &mut crate::Engine,
    params: MemRenameParams,
) -> Result<MemRenameResponse, FullEngineError> {
    // ---- Step 0: input validation (no writes past this block) ----
    if let Some(note) = params.note.as_deref()
        && note.chars().count() > NOTE_MAX_LEN
    {
        return Err(crate::EngineError::InvalidInput(format!(
            "note exceeds {NOTE_MAX_LEN} characters"
        ))
        .into());
    }
    // The rename's provenance for the commits it causes as the session:
    // the storage move and the sync-state rewrite.
    let rename_ctx = engine.session_commit_context(Some("rename_mem"), params.note.clone());
    if params.old == params.new {
        return Err(crate::EngineError::InvalidInput(
            "rename source and target are the same name".to_string(),
        )
        .into());
    }
    if let Some(reason) = classify_invalid_mem_name(&params.new) {
        return Err(FullEngineError::InvalidMemName {
            name: params.new.clone(),
            reason,
        });
    }
    if crate::entity::id::validate_mem_name_grammar(&params.new).is_err() {
        return Err(FullEngineError::InvalidMemName {
            name: params.new.clone(),
            reason: "invalid_char",
        });
    }

    // A new name a mem out of service holds is answered with that mem's
    // state and reason. The whole-workspace lock further down would
    // refuse as well, naming whichever mem out of service it met first.
    if engine.mount(&params.old).is_some() && engine.quarantine_reason(&params.new).is_some() {
        return Err(engine.unknown_mem_error(&params.new).into());
    }

    // ---- Step 1: mode resolution ----
    let (_, resumed) = rename_mode(engine, &params)?;

    // ---- Step 2: allowlist gates (normal mode, agent posture) ----
    // Resumption mode skips them: the flip that created the current
    // state already passed both gates, and the old name can no longer
    // match anything.
    if !resumed && !params.operator_mode {
        let attempted = std::path::PathBuf::from(format!("(mem: {})", params.old));

        let delete_rule_set = DeleteRuleSet::new(engine.settings().mem_delete_rules.clone())
            .map_err(|e| crate::EngineError::InvalidInput(format!("mem_delete_rules: {e}")))?;
        let delete_patterns: Vec<String> = delete_rule_set.patterns();
        if delete_rule_set.is_empty()
            || delete_rule_set
                .first_match(std::path::Path::new(&params.old))
                .is_none()
        {
            let reason = if delete_rule_set.is_empty() {
                "no_allowlist_configured"
            } else {
                "no_match"
            };
            return Err(FullEngineError::MemPathNotAllowed {
                attempted,
                candidate: params.old.clone(),
                patterns: delete_patterns,
                reason,
                policy_table: "mem_management.delete",
            });
        }

        let create_rule_set = CreateRuleSet::new(engine.settings().mem_create_rules.clone())
            .map_err(|e| crate::EngineError::InvalidInput(format!("mem_create_rules: {e}")))?;
        let create_patterns: Vec<String> = create_rule_set.patterns();
        let matched_rule = if create_rule_set.is_empty() {
            None
        } else {
            create_rule_set
                .first_match(std::path::Path::new(&params.new))
                .cloned()
        };
        let Some(matched_rule) = matched_rule else {
            let reason = if create_rule_set.is_empty() {
                "no_allowlist_configured"
            } else {
                "no_match"
            };
            return Err(FullEngineError::MemPathNotAllowed {
                attempted: std::path::PathBuf::from(format!("(mem: {})", params.new)),
                candidate: params.new.clone(),
                patterns: create_patterns,
                reason,
                policy_table: "mem_management.create",
            });
        };

        // Schema gate: the pin is unchanged by a rename, so the
        // matched create rule's schema list is checked against the
        // mem's EXISTING pin (config pin first, mount assertion as
        // fallback). A mem with no discoverable pin passes only a
        // wildcard rule — refusing there would make unpinned mems
        // unrenamable for a reason the operator can't see.
        let schema_wildcard = matched_rule
            .schemas
            .iter()
            .any(|s| s == crate::SCHEMA_WILDCARD);
        if !schema_wildcard {
            let existing_pin: Option<String> =
                engine.schema_pin(&params.old).map(|s| s.to_string());
            let allowed = existing_pin
                .as_deref()
                .is_some_and(|pin| matched_rule.schemas.iter().any(|s| s == pin));
            if !allowed {
                return Err(FullEngineError::MemSchemaNotAllowed {
                    candidate: params.new.clone(),
                    matched_pattern: matched_rule.pattern.clone(),
                    requested_schema: existing_pin.unwrap_or_else(|| "(no pin)".to_string()),
                    allowed_schemas: matched_rule.schemas.clone(),
                });
            }
        }
    }

    // Every write from here on, the sweep's commits, the config write
    // and the storage flip, is made under the write lock of every
    // writable mem: the rename writes whichever mem holds a reference,
    // and no step of it may land while another process holds a lock.
    // The sweep takes the same locks again and nests.
    let (_write_lock, _reloaded) = engine
        .lock_workspace_for_write_if(true)
        .map_err(FullEngineError::from)?;
    // The mode again, from the mounts as they are under the lock.
    let (old_mount, resumed) = rename_mode(engine, &params)?;

    // ---- Step 3: reference sweep (idempotent; both modes) ----
    let sweep = engine
        .rewrite_mem_references(&params.old, &params.new, params.note.as_deref())
        .map_err(FullEngineError::from)?;

    // ---- Steps 4-6: identity flip (normal mode only) ----
    if !resumed {
        let mount = old_mount.expect("normal mode implies the old mount is present");

        // Step 4: sync-state keys embed the mem name
        // (`<mem>/<binding>/<source>#…`) — rewrite them on the old
        // backend so the updated config blob travels with the flip.
        {
            // No public live-backend accessor exists; a throwaway
            // backend handle from the factory reads and writes the
            // same storage the mounted one does (git-branch handles
            // are cheap ref wrappers, folder handles are paths).
            let backend_ref = engine
                .instantiate_backend(&mount)
                .map_err(|e| crate::EngineError::Mem(format!("instantiate backend: {e}")))?;
            let config_bytes = backend_ref
                .read_mem_config()
                .map_err(|e| crate::EngineError::Mem(format!("read mem config: {e}")))?;
            if let Some(bytes) = config_bytes
                && let Ok(mut cfg) =
                    serde_json::from_slice::<memstead_schema::config::MemConfig>(&bytes)
            {
                let old_prefix = format!("{}/", params.old);
                let new_prefix = format!("{}/", params.new);
                let mut changed = false;
                let rewritten: std::collections::BTreeMap<String, String> = cfg
                    .sync_state
                    .into_iter()
                    .map(|(k, v)| match k.strip_prefix(&old_prefix) {
                        Some(rest) => {
                            changed = true;
                            (format!("{new_prefix}{rest}"), v)
                        }
                        None => (k, v),
                    })
                    .collect();
                cfg.sync_state = rewritten;
                // The marker that lets a cut-off rename be resumed, and
                // nothing else: it names this rename's old name on the
                // mem itself, so it travels with the storage flip.
                cfg.renaming_from = Some(params.old.clone());
                let _ = changed;
                {
                    let mut out = serde_json::to_vec_pretty(&cfg).map_err(|e| {
                        crate::EngineError::Mem(format!("serialise mem config: {e}"))
                    })?;
                    out.push(b'\n');
                    backend_ref
                        .write_mem_config(&out, &rename_ctx)
                        .map_err(|e| crate::EngineError::Mem(format!("write mem config: {e}")))?;
                }
            }
        }

        // Step 5: storage identity flip.
        let new_storage = match &mount.storage {
            crate::MountStorage::GitBranch { gitdir, branch } => {
                let ops = engine.git_branch_ops().ok_or_else(|| {
                    crate::EngineError::InvalidInput(
                        "mem rename on a git-branch mount requires the git-branch ops \
                         bundle (full boot only)"
                            .to_string(),
                    )
                })?;
                let canonical_gitdir = gitdir.canonicalize().unwrap_or_else(|_| gitdir.clone());
                // Mount records may carry the branch as a bare leaf or
                // as the full `refs/heads/<leaf>` form — the backend
                // instantiation tolerates both. Normalise to the leaf
                // for the storage call and write the new record in the
                // same form the old one used.
                let had_prefix = branch.starts_with("refs/heads/");
                let old_leaf = branch.strip_prefix("refs/heads/").unwrap_or(branch);
                // Rows an earlier engine kept under the mount's name are
                // united into the branch-named ref first, so they move
                // with the branch: after the rename the mem is mounted
                // under its branch's name and that ref is the only one read.
                let under_mount_name = engine.rows_under_the_mount_name(gitdir, &params.old);
                engine.append_store_check_rows(gitdir, &params.old, &under_mount_name)?;
                (ops.rename_mem_storage)(&canonical_gitdir, old_leaf, &params.new, &rename_ctx)
                    .map_err(|e| crate::EngineError::Mem(format!("storage rename: {e}")))?;
                let new_branch = if had_prefix {
                    format!("refs/heads/{}", params.new)
                } else {
                    params.new.clone()
                };
                crate::MountStorage::GitBranch {
                    gitdir: gitdir.clone(),
                    branch: new_branch,
                }
            }
            other => other.clone(),
        };

        // Step 6: re-register under the new name and persist.
        engine
            .unregister_writable_mem(&params.old)
            .map_err(FullEngineError::from)?;
        let new_mount = crate::Mount {
            mem: params.new.clone(),
            schema: mount.schema.clone(),
            storage: new_storage,
            capability: mount.capability,
            lifecycle: mount.lifecycle,
            cross_linkable: mount.cross_linkable,
            migration_target: mount.migration_target.clone(),
            check: None,
        };
        let backend = engine
            .instantiate_backend(&new_mount)
            .map_err(|e| crate::EngineError::Mem(format!("instantiate backend: {e}")))?;
        let origin = crate::MemOrigin::RuntimeCreated {
            at: std::time::SystemTime::now(),
            by_tool: "memstead mem rename",
        };
        engine
            .register_writable_mem(new_mount, backend, origin)
            .map_err(FullEngineError::from)?;
        engine.persist_state().map_err(FullEngineError::from)?;
    }

    // ---- Step 7: workspace grants (idempotent; both modes) ----
    if let Some(root) = engine.workspace_root().map(|p| p.to_path_buf()) {
        crate::workspace_config_edit::rename_mem_in_cross_links(&root, &params.old, &params.new)
            .map_err(|e| crate::EngineError::Mem(format!("grants rewrite: {e}")))?;
        // The grants just rewritten govern this engine's next write too.
        engine.refresh_workspace_settings_if_possible();

        // ---- Step 8: the mem's store and its mirror (idempotent) ----
        // The binding records and the per-binding state move with the
        // mem and every id inside reads the new name; the records are
        // then re-recorded under the new leaf on the schema-and-config
        // ref, whose rows the storage flip above already moved, so the
        // mirror equals the disk store again.
        let records = crate::pipeline_store::relocate_mem_store(&root, &params.old, &params.new)
            .map_err(|e| crate::EngineError::Mem(format!("relocate mem store: {e}")))?;
        mirror_binding_records(
            engine,
            &params.new,
            records,
            params.note.as_deref(),
            "relocate",
        )
        .map_err(|e| crate::EngineError::Mem(format!("mirror relocated records: {e}")))?;
    }

    // ---- Step 9: the rename is complete; its resumption marker goes ----
    if let Some(idx) = engine.mounts_index_of(&params.new) {
        engine
            .write_mem_config_merged(
                idx,
                &params.new,
                "rename_mem",
                params.note.as_deref(),
                &|c| {
                    c.renaming_from = None;
                },
            )
            .map_err(|e| crate::EngineError::Mem(format!("clear the rename marker: {e}")))?;
    }

    let note_warning = engine.note_missing_warning("rename_mem", params.note.as_deref());
    Ok(MemRenameResponse {
        old: params.old,
        new: params.new,
        rewritten_mems: sweep.rewritten_mems,
        resumed,
        warnings: sweep.warnings.into_iter().chain(note_warning).collect(),
    })
}
