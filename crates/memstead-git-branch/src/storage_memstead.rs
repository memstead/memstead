//! Unified `__MEMSTEAD` ref — schemas + per-mem configs in one tree.
//!
//! The post-rebuild target collapses today's two registry-class refs
//! (`__SCHEMAS` for YAMLs, `__SYSTEM` for per-mem configs) onto a
//! single `__MEMSTEAD` ref with the layout:
//!
//! - `__MEMSTEAD:schemas/<name>@<version>/schema.yaml`
//! - `__MEMSTEAD:schemas/<name>@<version>/types/<type>.yaml`
//! - `__MEMSTEAD:mems/<mem>/config.json` (and any other per-mem
//!   blobs that today live under `__SYSTEM:<mem>/`)
//!
//! The `repo.json` blob from `__SYSTEM:` does NOT migrate — its
//! `canonical_name` field projects into the mount record in
//! `state/mounts.json` (the workspace store carries that today). Old
//! `__SCHEMAS` and `__SYSTEM` refs are left in place for one release
//! cycle so operators with an older binary can still read the
//! workspace.
//!
//! ## What this module ships
//!
//! - [`migrate_to_memstead_ref`] — read `__SCHEMAS` + `__SYSTEM`, write
//!   the unified `__MEMSTEAD` ref. Idempotent: re-running against a
//!   workspace whose `__MEMSTEAD` tree already matches the projection
//!   produces no new commit.
//! - [`load_schemas_from_memstead_ref`] — additive reader for the new
//!   layout. Returns the same [`crate::mem_repo_schemas::LoadOutcome`]
//!   shape so a future cutover session can drop in the new function
//!   without touching call sites.
//! - [`read_mem_config_from_memstead_ref`] — additive reader for the
//!   per-mem config under the new layout. Returns the same
//!   [`memstead_schema::MemConfig`] shape the legacy `read_config_at_gitdir`
//!   produces.
//!
//! Existing readers (`mem_repo_schemas::load_schemas_from_ref`,
//! `mem_repo_config::read_config_at_gitdir`) are NOT touched by this
//! module. The cutover (replace legacy reads with `__MEMSTEAD` reads + drop
//! the old refs) is deliberately a separate session — landing the
//! migration helpers first lets operators upgrade their workspaces
//! without coupling to the runtime read-path retire.

use crate::vcs::RefRead;
use std::path::Path;
use std::sync::Arc;

use memstead_schema::{MemConfig, Schema, loader::SchemaLoadError};

use crate::mem_repo_config::{
    MemRepoWriteError, RefSpec, commit_refs_at_gitdir, error_chain, reflog_committer,
    resolve_full_path_at_gitdir,
};
use crate::mem_repo_schemas::{LoadOutcome, MemRepoSchemasError};
use crate::vcs::{CommitContext, author_identity, format_commit_message};

const COMMITTER_NAME: &str = "engine";
const COMMITTER_EMAIL: &str = "noreply@memstead.com";

/// Errors raised while migrating to or reading from the unified
/// `__MEMSTEAD` ref.
#[derive(Debug, thiserror::Error)]
pub enum MemsteadRefError {
    #[error("could not open mem-repo gitdir: {0}")]
    GixOpen(String),
    #[error("git tree read error: {0}")]
    GitTree(String),
    #[error("git commit error: {0}")]
    GitCommit(String),
    #[error("schema blob {0} is not valid UTF-8: {1}")]
    NotUtf8(String, String),
    #[error("schema '{name}': {source}")]
    Schema {
        name: String,
        #[source]
        source: SchemaLoadError,
    },
    #[error("config json error at {path}: {message}")]
    Config { path: String, message: String },
}

/// Outcome of [`migrate_to_memstead_ref`].
#[derive(Debug, Clone)]
pub struct MemsteadMigrationOutcome {
    /// Hex commit id of the new `__MEMSTEAD` ref tip after migration.
    /// Equal to the prior tip when the migration was a no-op (the
    /// projection matched what `__MEMSTEAD` already carried).
    pub commit_sha: String,
    /// `true` when `__MEMSTEAD` already carried the projection — no new
    /// commit was written.
    pub already_current: bool,
    /// Number of schema entries projected from `__SCHEMAS`.
    pub schemas_migrated: usize,
    /// Number of per-mem entries projected from `__SYSTEM` (one
    /// per top-level entry under `__SYSTEM` minus `repo.json`).
    pub mems_migrated: usize,
}

/// Read `refs/heads/__SCHEMAS` and `refs/heads/__SYSTEM` from
/// `gitdir`, build a unified tree under the layout described in this
/// module's header docs, and write it as `refs/heads/__MEMSTEAD`.
///
/// Idempotent: re-running against a workspace whose `__MEMSTEAD` tree
/// already matches the projection produces no new commit (the
/// outcome carries `already_current: true` and the existing tip's
/// SHA).
///
/// Empty workspaces (no `__SYSTEM`, no `__SCHEMAS`) write an empty
/// tree under `__MEMSTEAD`. The runtime treats an empty `__MEMSTEAD` the
/// same way it treats absent `__SCHEMAS` / `__SYSTEM` — fall through
/// to legacy fallbacks while the cutover lands.
pub fn migrate_to_memstead_ref(
    gitdir: &Path,
) -> Result<MemsteadMigrationOutcome, MemsteadRefError> {
    let repo = gix::open(gitdir).map_err(|e| MemsteadRefError::GixOpen(e.to_string()))?;
    // 1. Read __SCHEMAS — for each schema directory, parse the
    //    manifest YAML to extract the version, then plan a write at
    //    `schemas/<name>@<version>/...` using the original subtree's
    //    object id (the entire schema directory copies as a tree
    //    object, byte-identical).
    let mut schema_entries: Vec<(String, gix::ObjectId)> = Vec::new();
    if let Some(reference) = repo
        .fresh_ref("refs/heads/__SCHEMAS")
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
    {
        let id = reference
            .into_fully_peeled_id()
            .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
        let commit = id
            .object()
            .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
            .try_into_commit()
            .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
        let tree = commit
            .tree()
            .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
        for entry_res in tree.iter() {
            let entry = entry_res.map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
            if !matches!(entry.mode().kind(), gix::object::tree::EntryKind::Tree) {
                continue;
            }
            let dir_name = match std::str::from_utf8(entry.filename()) {
                Ok(s) => s.to_string(),
                Err(_) => continue,
            };
            // Parse `<dir_name>/schema.yaml` to extract the version.
            let subtree = repo
                .find_object(entry.oid().to_owned())
                .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
                .try_into_tree()
                .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
            let manifest_entry = subtree
                .lookup_entry_by_path("schema.yaml")
                .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
            let version = match manifest_entry {
                Some(me) => {
                    let manifest_obj = me
                        .object()
                        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
                    let yaml = std::str::from_utf8(&manifest_obj.data)
                        .map_err(|e| {
                            MemsteadRefError::NotUtf8(
                                format!("{dir_name}/schema.yaml"),
                                e.to_string(),
                            )
                        })?
                        .to_string();
                    extract_manifest_version(&yaml).unwrap_or_else(|| "0.0.0".to_string())
                }
                None => "0.0.0".to_string(),
            };
            schema_entries.push((format!("{dir_name}@{version}"), entry.oid().to_owned()));
        }
    }

    // 2. Read __SYSTEM — copy every top-level entry except
    //    `repo.json` into `mems/<entry-name>/...`. Hierarchical
    //    structures (`<seg>/<seg>/<mem>/config.json`) are
    //    preserved by copying the subtree's object id verbatim.
    let mut mem_entries: Vec<(String, gix::ObjectId, gix::object::tree::EntryKind)> = Vec::new();
    if let Some(reference) = repo
        .fresh_ref("refs/heads/__SYSTEM")
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
    {
        let id = reference
            .into_fully_peeled_id()
            .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
        let commit = id
            .object()
            .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
            .try_into_commit()
            .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
        let tree = commit
            .tree()
            .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
        for entry_res in tree.iter() {
            let entry = entry_res.map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
            let name = match std::str::from_utf8(entry.filename()) {
                Ok(s) => s.to_string(),
                Err(_) => continue,
            };
            if name == "repo.json" {
                // Workspace-level metadata — projects into mounts.json,
                // not into __MEMSTEAD.
                continue;
            }
            mem_entries.push((name, entry.oid().to_owned(), entry.mode().kind()));
        }
    }

    // 3. Build the unified tree. Use the empty tree as the base and
    //    upsert each entry at its target path.
    let mut editor = repo
        .empty_tree()
        .edit()
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
    for (path_segment, oid) in &schema_entries {
        editor
            .upsert(
                format!("schemas/{path_segment}").as_str(),
                gix::object::tree::EntryKind::Tree,
                *oid,
            )
            .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
    }
    for (name, oid, kind) in &mem_entries {
        editor
            .upsert(format!("mems/{name}").as_str(), *kind, *oid)
            .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
    }
    let new_tree_id = editor
        .write()
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
        .detach();

    // 4. Idempotency check — if __MEMSTEAD already exists with the same
    //    tree id, no commit needed.
    let existing_tip: Option<(gix::ObjectId, gix::ObjectId)> = repo
        .fresh_ref("refs/heads/__MEMSTEAD")
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
        .and_then(|r| {
            let id = r.into_fully_peeled_id().ok()?;
            let commit = id.object().ok()?.try_into_commit().ok()?;
            let tree_id = commit.tree().ok()?.id;
            Some((id.detach(), tree_id))
        });
    if let Some((tip_id, tree_id)) = existing_tip
        && tree_id == new_tree_id
    {
        return Ok(MemsteadMigrationOutcome {
            commit_sha: tip_id.to_hex().to_string(),
            already_current: true,
            schemas_migrated: schema_entries.len(),
            mems_migrated: mem_entries.len(),
        });
    }

    // 5. Commit the new tree. Reuse the engine's deterministic
    //    committer identity (matches every other engine-produced
    //    commit; humans recognise the "engine" author).
    let time = gix::date::Time::now_local_or_utc();
    let signature = gix::actor::Signature {
        name: "engine".into(),
        email: "noreply@memstead.com".into(),
        time,
    };
    let mut buf = gix::date::parse::TimeBuf::default();
    let sig_ref = signature.to_ref(&mut buf);
    let parents: Vec<gix::ObjectId> = match existing_tip {
        Some((tip, _)) => vec![tip],
        None => Vec::new(),
    };
    let commit_id = repo
        .commit_as(
            sig_ref,
            sig_ref,
            "refs/heads/__MEMSTEAD",
            "memstead: storage migration to unified __MEMSTEAD ref",
            new_tree_id,
            parents,
        )
        .map_err(|e| MemsteadRefError::GitCommit(e.to_string()))?;

    Ok(MemsteadMigrationOutcome {
        commit_sha: commit_id.to_hex().to_string(),
        already_current: false,
        schemas_migrated: schema_entries.len(),
        mems_migrated: mem_entries.len(),
    })
}

/// Outcome of [`write_schema_to_memstead_ref`].
#[derive(Debug, Clone)]
pub struct SchemaWriteOutcome {
    /// Hex sha of the resulting `__MEMSTEAD` tip commit.
    pub commit_sha: String,
    /// `true` when the package was already present byte-for-byte, so no
    /// new commit was produced (the existing tip is returned).
    pub already_current: bool,
}

/// [`write_schema_to_memstead_ref_once`], done again when a pack running beside the engine
/// took an object directory away under it (the ref has not moved by then).
pub fn write_schema_to_memstead_ref(
    gitdir: &Path,
    name: &str,
    version: &str,
    files: &[(String, Vec<u8>)],
) -> Result<SchemaWriteOutcome, MemsteadRefError> {
    crate::vcs::again_when_lost_to_a_pack(|| {
        write_schema_to_memstead_ref_once(gitdir, name, version, files)
    })
}

/// Write a schema package onto the unified `__MEMSTEAD` ref under
/// `schemas/<name>@<version>/`, committing on top of the current ref tip
/// (or an empty tree when the ref is absent). `files` are
/// `(relative-path, bytes)` pairs — e.g. `("schema.yaml", …)`,
/// `("types/decision.yaml", …)`, `("mem-template.json", …)`. Existing
/// `schemas/` and `mems/` entries on the ref are preserved (the new
/// package is upserted into the current tree). Idempotent: re-writing
/// identical bytes yields the same tree and produces no commit.
///
/// This is the git-branch backend's authoring write path — the engine
/// owns mem-repo state, so this lib function is invoked through the
/// engine, never by an external consumer directly. Mirrors the
/// committer identity and idempotency check of [`migrate_to_memstead_ref`].
fn write_schema_to_memstead_ref_once(
    gitdir: &Path,
    name: &str,
    version: &str,
    files: &[(String, Vec<u8>)],
) -> Result<SchemaWriteOutcome, MemsteadRefError> {
    let repo = gix::open(gitdir).map_err(|e| MemsteadRefError::GixOpen(e.to_string()))?;

    // Current `__MEMSTEAD` tip (commit id + tree id), if the ref exists.
    let existing_tip: Option<(gix::ObjectId, gix::ObjectId)> = repo
        .fresh_ref("refs/heads/__MEMSTEAD")
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
        .and_then(|r| {
            let id = r.into_fully_peeled_id().ok()?;
            let commit = id.object().ok()?.try_into_commit().ok()?;
            let tree_id = commit.tree().ok()?.id;
            Some((id.detach(), tree_id))
        });

    // Edit from the current tree so existing schemas/mems survive; an
    // empty tree when the ref does not exist yet.
    let base_tree = match existing_tip {
        Some((_, tree_id)) => repo
            .find_object(tree_id)
            .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
            .try_into_tree()
            .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?,
        None => repo.empty_tree(),
    };
    let mut editor = base_tree
        .edit()
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
    let prefix = format!("schemas/{name}@{version}");
    for (rel, bytes) in files {
        let blob_id = repo
            .write_blob(bytes)
            .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
            .detach();
        editor
            .upsert(
                format!("{prefix}/{rel}").as_str(),
                gix::object::tree::EntryKind::Blob,
                blob_id,
            )
            .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
    }
    let new_tree_id = editor
        .write()
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
        .detach();

    // Idempotency — identical resulting tree, no commit.
    if let Some((tip_id, tree_id)) = existing_tip
        && tree_id == new_tree_id
    {
        return Ok(SchemaWriteOutcome {
            commit_sha: tip_id.to_hex().to_string(),
            already_current: true,
        });
    }

    let time = gix::date::Time::now_local_or_utc();
    let signature = gix::actor::Signature {
        name: "engine".into(),
        email: "noreply@memstead.com".into(),
        time,
    };
    let mut buf = gix::date::parse::TimeBuf::default();
    let sig_ref = signature.to_ref(&mut buf);
    let parents: Vec<gix::ObjectId> = match existing_tip {
        Some((tip, _)) => vec![tip],
        None => Vec::new(),
    };
    let commit_id = repo
        .commit_as(
            sig_ref,
            sig_ref,
            "refs/heads/__MEMSTEAD",
            format!("memstead: install schema {name}@{version}"),
            new_tree_id,
            parents,
        )
        .map_err(|e| MemsteadRefError::GitCommit(e.to_string()))?;

    Ok(SchemaWriteOutcome {
        commit_sha: commit_id.to_hex().to_string(),
        already_current: false,
    })
}

/// Cheap hand-roll YAML scan: find the top-level `version: <value>`
/// line and return the value (stripped of quotes / whitespace). Used
/// only by the migration to label `schemas/<name>@<version>/`; the
/// canonical schema parse pipeline runs against the original blob
/// bytes after migration.
///
/// Returns `None` when no `version:` field is found at the top level.
/// Schemas without a manifest version are migrated under `name@0.0.0`
/// — operators see the placeholder and can re-publish with an
/// explicit version.
fn extract_manifest_version(yaml: &str) -> Option<String> {
    for line in yaml.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("version:") {
            let value = rest.trim().trim_matches(|c: char| c == '"' || c == '\'');
            if value.is_empty() {
                return None;
            }
            return Some(value.to_string());
        }
    }
    None
}

/// Read schemas from the unified `__MEMSTEAD:schemas/` tree.
///
/// Mirrors [`crate::mem_repo_schemas::load_schemas_from_ref`]'s
/// `LoadOutcome` shape so a future cutover session can drop in the
/// new function without touching call sites. The shape is the same;
/// the read source is `refs/heads/__MEMSTEAD` instead of
/// `refs/heads/__SCHEMAS`.
pub fn load_schemas_from_memstead_ref(
    workspace_root: &Path,
) -> Result<LoadOutcome, MemRepoSchemasError> {
    let gitdir = workspace_root.join("mem-repo").join(".git");
    if !gitdir.is_dir() {
        return Ok(LoadOutcome::NoMemRepo);
    }
    load_schemas_from_memstead_ref_at_gitdir(&gitdir)
}

/// Gitdir-rooted variant of [`load_schemas_from_memstead_ref`].
pub fn load_schemas_from_memstead_ref_at_gitdir(
    gitdir: &Path,
) -> Result<LoadOutcome, MemRepoSchemasError> {
    let repo = gix::open(gitdir).map_err(|e| MemRepoSchemasError::GixOpen(e.to_string()))?;
    let memstead_ref = match repo
        .fresh_ref("refs/heads/__MEMSTEAD")
        .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?
    {
        Some(r) => r,
        None => return Ok(LoadOutcome::NoMemRepo),
    };
    let id = memstead_ref
        .into_fully_peeled_id()
        .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?;
    let commit = id
        .object()
        .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?
        .try_into_commit()
        .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?;
    let tree = commit
        .tree()
        .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?;

    let schemas_entry = match tree
        .lookup_entry_by_path("schemas")
        .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?
    {
        Some(e) if e.mode().is_tree() => e,
        _ => return Ok(LoadOutcome::NoSchemas),
    };
    let schemas_tree = schemas_entry
        .object()
        .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?
        .try_into_tree()
        .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?;

    let mut entries: Vec<(String, gix::ObjectId, gix::object::tree::EntryKind)> = Vec::new();
    for entry_res in schemas_tree.iter() {
        let entry = entry_res.map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?;
        let name = match std::str::from_utf8(entry.filename()) {
            Ok(s) => s.to_string(),
            Err(_) => continue,
        };
        entries.push((name, entry.oid().to_owned(), entry.mode().kind()));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = memstead_base::engine::boot::SchemaRead::default();
    for (versioned_name, oid, kind) in entries {
        if !matches!(kind, gix::object::tree::EntryKind::Tree) {
            continue;
        }
        // Package by package: one that does not load is kept with its
        // fault, and the others load. Only a failure to read the
        // registry itself (above) fails the whole read.
        let mut manifest_seen: Option<String> = None;
        match load_registry_package(&repo, oid, &versioned_name, &mut manifest_seen) {
            Ok(schema) => out.schemas.push(Arc::new(schema)),
            Err(e) => out
                .failed
                .push(memstead_base::engine::boot::FailedSchemaPackage::new(
                    format!(
                        "{}:refs/heads/__MEMSTEAD:schemas/{versioned_name}",
                        gitdir.display()
                    ),
                    manifest_seen.as_deref(),
                    &versioned_name,
                    e.to_string(),
                )),
        }
    }

    if out.schemas.is_empty() && out.failed.is_empty() {
        Ok(LoadOutcome::NoSchemas)
    } else {
        Ok(LoadOutcome::Schemas(out))
    }
}

/// Load the package under one `<name>@<version>` tree of the registry.
/// `manifest_seen` receives the manifest text as soon as it is read, so
/// a package whose load refuses later is still named from its manifest.
fn load_registry_package(
    repo: &gix::Repository,
    oid: gix::ObjectId,
    versioned_name: &str,
    manifest_seen: &mut Option<String>,
) -> Result<Schema, MemRepoSchemasError> {
    let schema_obj = repo
        .find_object(oid)
        .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?;
    let schema_tree = schema_obj
        .try_into_tree()
        .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?;

    let manifest_yaml =
        read_blob_string_for_schemas(repo, &schema_tree, "schema.yaml", versioned_name)?;
    *manifest_seen = Some(manifest_yaml.clone());
    let mut types_yamls: Vec<(String, String)> = Vec::new();
    if let Some(types_entry) = schema_tree
        .lookup_entry_by_path("types")
        .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?
        && types_entry.mode().is_tree()
    {
        let types_obj = types_entry
            .object()
            .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?;
        let types_tree = types_obj
            .try_into_tree()
            .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?;
        for entry_res in types_tree.iter() {
            let entry = entry_res.map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?;
            if !entry.mode().is_blob() {
                continue;
            }
            let filename = match std::str::from_utf8(entry.filename()) {
                Ok(s) => s,
                Err(_) => continue,
            };
            let stem = match filename.strip_suffix(".yaml") {
                Some(s) => s.to_string(),
                None => continue,
            };
            let blob = repo
                .find_object(entry.oid().to_owned())
                .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?;
            let bytes = blob.data.clone();
            let contents = String::from_utf8(bytes).map_err(|e| {
                MemRepoSchemasError::NotUtf8(
                    format!("{versioned_name}/types/{filename}"),
                    e.to_string(),
                )
            })?;
            types_yamls.push((stem, contents));
        }
        types_yamls.sort_by(|a, b| a.0.cmp(&b.0));
    }

    // Format generation from the sealed marker's presence —
    // unmarked packages read with legacy semantics (absent
    // required/optional key = required), marked ones with the
    // current rule (absence = optional).
    let format = match schema_tree
        .lookup_entry_by_path(memstead_schema::loader::SCHEMA_FORMAT_MARKER_FILE)
        .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?
    {
        Some(e) if e.mode().is_blob() => {
            memstead_schema::loader::MetadataPolarityFormat::RequiredOptIn
        }
        _ => memstead_schema::loader::MetadataPolarityFormat::Legacy,
    };
    memstead_schema::loader::load_schema_from_memory_with_format(
        &manifest_yaml,
        &types_yamls,
        format,
    )
    .map_err(|source| MemRepoSchemasError::Schema {
        name: versioned_name.to_string(),
        source,
    })
}

fn read_blob_string_for_schemas(
    _repo: &gix::Repository,
    schema_tree: &gix::Tree<'_>,
    filename: &str,
    schema_name: &str,
) -> Result<String, MemRepoSchemasError> {
    let entry = schema_tree
        .lookup_entry_by_path(filename)
        .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?
        .ok_or_else(|| {
            MemRepoSchemasError::GitTree(format!(
                "schema '{schema_name}': missing {filename} in __MEMSTEAD"
            ))
        })?;
    let object = entry
        .object()
        .map_err(|e| MemRepoSchemasError::GitTree(e.to_string()))?;
    let bytes = object.data.clone();
    String::from_utf8(bytes).map_err(|e| {
        MemRepoSchemasError::NotUtf8(format!("{schema_name}/{filename}"), e.to_string())
    })
}

/// Read one file from a sealed schema package on the `__MEMSTEAD`
/// ref: the blob at `schemas/<name>@<version>/<rel>`. Returns
/// `Ok(None)` when the ref, the package subtree, or the file is
/// absent — absence is a normal state (e.g. the install-provenance
/// stamp only exists for path-sourced installs), never an error.
/// Read-only.
pub fn read_schema_file_from_memstead_ref(
    gitdir: &Path,
    name: &str,
    version: &str,
    rel: &str,
) -> Result<Option<Vec<u8>>, MemsteadRefError> {
    let repo = gix::open(gitdir).map_err(|e| MemsteadRefError::GixOpen(e.to_string()))?;
    let memstead_ref = match repo
        .fresh_ref("refs/heads/__MEMSTEAD")
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
    {
        Some(r) => r,
        None => return Ok(None),
    };
    let id = memstead_ref
        .into_fully_peeled_id()
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
    let commit = id
        .object()
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
        .try_into_commit()
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
    let tree = commit
        .tree()
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
    let path = format!("schemas/{name}@{version}/{rel}");
    let entry = match tree
        .lookup_entry_by_path(path.as_str())
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
    {
        Some(e) if e.mode().is_blob() => e,
        _ => return Ok(None),
    };
    let object = entry
        .object()
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
    Ok(Some(object.data.clone()))
}

/// Read a per-mem config from `__MEMSTEAD:mems/<mem>/config.json`.
///
/// Mirrors [`crate::mem_repo_config::read_config_at_gitdir`]'s
/// return shape so callers can swap signatures without touching the
/// consumer code. Hierarchical mem paths
/// (`mems/<seg>/<seg>/<mem>/config.json`) resolve via the same
/// `resolve_full_path_at_gitdir` walker the legacy reader uses — but
/// rooted under `mems/` rather than the legacy `__SYSTEM:` tree.
/// When the leaf has no matching content branch yet (the
/// `mem_management::create_mem` flow before the per-mem commit
/// lands), the resolver returns `None` and the read falls back to the
/// flat `mems/<leaf>/config.json` layout — same fallback the write
/// side uses, so reads observe the just-written blob in either layout.
pub fn read_mem_config_from_memstead_ref(
    gitdir: &Path,
    mem_name: &str,
) -> Result<MemConfig, MemsteadRefError> {
    // Resolve the leaf to its full hierarchical tree path. Mirrors
    // commit_config_to_memstead_at_gitdir on the write side — the write
    // and read paths use identical resolution so a hierarchical-leaf
    // read of just-written content lands at the same tree position.
    let full_tree_path = match resolve_full_path_at_gitdir(gitdir, mem_name) {
        Ok(Some(p)) => p,
        Ok(None) => mem_name.to_string(),
        Err(e) => {
            return Err(MemsteadRefError::GitTree(e.to_string()));
        }
    };

    let repo = gix::open(gitdir).map_err(|e| MemsteadRefError::GixOpen(e.to_string()))?;
    let memstead_ref = repo
        .fresh_ref("refs/heads/__MEMSTEAD")
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
        .ok_or_else(|| MemsteadRefError::Config {
            path: "refs/heads/__MEMSTEAD".to_string(),
            message: "ref not found".to_string(),
        })?;
    let id = memstead_ref
        .into_fully_peeled_id()
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
    let commit = id
        .object()
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
        .try_into_commit()
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
    let tree = commit
        .tree()
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;

    let path = format!("mems/{full_tree_path}/config.json");
    let entry = tree
        .lookup_entry_by_path(&path)
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?
        .ok_or_else(|| MemsteadRefError::Config {
            path: path.clone(),
            message: "config not found in __MEMSTEAD tree".to_string(),
        })?;
    let object = entry
        .object()
        .map_err(|e| MemsteadRefError::GitTree(e.to_string()))?;
    let bytes = object.data.clone();
    let raw = String::from_utf8(bytes).map_err(|e| MemsteadRefError::Config {
        path: path.clone(),
        message: format!("not utf-8: {e}"),
    })?;
    let value: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| MemsteadRefError::Config {
            path: path.clone(),
            message: format!("invalid json: {e}"),
        })?;
    memstead_schema::parse_mem_config(&value).map_err(|e| MemsteadRefError::Config {
        path,
        message: e.to_string(),
    })
}

/// Commit `mems/<mem_name>/config.json` to
/// `mem-repo-git:refs/heads/__MEMSTEAD`.
///
/// Mirrors [`crate::mem_repo_config::commit_config_at_gitdir`]'s
/// shape (read-modify-write against the snapshot, atomic ref
/// advance via [`commit_refs_at_gitdir`]) but targets the unified
/// `__MEMSTEAD` ref under `mems/<full_tree_path>/config.json` rather
/// than the legacy `__SYSTEM:<full_tree_path>/config.json`.
///
/// Hierarchical paths are resolved with the same
/// `resolve_full_path_at_gitdir` walker the legacy helper uses; for
/// callers writing the very first config blob before any per-mem
/// branch exists (the unified `mem_management::create_mem`
/// flow), the resolver returns `None` and the function falls back
/// to the flat `<mem_name>/config.json` shape.
///
/// When `__MEMSTEAD` does not yet exist (workspace was never migrated),
/// the function creates the ref atomically with a `MustNotExist`
/// precondition — this is race-safe against a sibling writer that
/// might be performing the migration concurrently.
pub fn commit_config_to_memstead_at_gitdir(
    gitdir: &Path,
    mem_name: &str,
    config_bytes: &[u8],
    ctx: &CommitContext<'_>,
    message: &str,
) -> Result<(), MemRepoWriteError> {
    commit_config_to_memstead_at_gitdir_cas(gitdir, mem_name, None, config_bytes, ctx, message)
        .map(|_| ())
}

/// [`commit_config_to_memstead_at_gitdir_cas_once`], done again when a pack running beside the engine
/// took an object directory away under it (the ref has not moved by then).
pub fn commit_config_to_memstead_at_gitdir_cas(
    gitdir: &Path,
    mem_name: &str,
    expected: Option<&[u8]>,
    config_bytes: &[u8],
    ctx: &CommitContext<'_>,
    message: &str,
) -> Result<bool, MemRepoWriteError> {
    crate::vcs::again_when_lost_to_a_pack(|| {
        commit_config_to_memstead_at_gitdir_cas_once(
            gitdir,
            mem_name,
            expected,
            config_bytes,
            ctx,
            message,
        )
    })
}

/// [`commit_config_to_memstead_at_gitdir`] as a compare-and-set: with
/// `expected` of `Some`, the write lands only when the stored config blob
/// equals `expected` at the tip the new commit is built on, and the ref
/// advance is pinned to that tip. `Ok(false)` means the blob differed, or
/// another writer advanced `__MEMSTEAD` first; the caller re-reads and
/// retries. `expected` of `None` writes unconditionally.
fn commit_config_to_memstead_at_gitdir_cas_once(
    gitdir: &Path,
    mem_name: &str,
    expected: Option<&[u8]>,
    config_bytes: &[u8],
    ctx: &CommitContext<'_>,
    message: &str,
) -> Result<bool, MemRepoWriteError> {
    let full_tree_path = match resolve_full_path_at_gitdir(gitdir, mem_name) {
        Ok(Some(p)) => p,
        Ok(None) => mem_name.to_string(),
        Err(crate::mem_repo_config::MemRepoConfigError::GitdirNotFound(p)) => {
            return Err(MemRepoWriteError::GixOpen {
                path: p,
                message: "mem-repo gitdir not found".to_string(),
            });
        }
        Err(e) => {
            return Err(MemRepoWriteError::GitTree(e.to_string()));
        }
    };

    let repo = gix::open(gitdir).map_err(|e| MemRepoWriteError::GixOpen {
        path: gitdir.display().to_string(),
        message: e.to_string(),
    })?;
    // Snapshot the existing __MEMSTEAD tip (or absence thereof) so the
    // ref-edit batch can use the matching precondition.
    let existing_tip: Option<gix::ObjectId> = repo
        .fresh_ref("refs/heads/__MEMSTEAD")
        .map_err(|e| MemRepoWriteError::GitTree(e.to_string()))?
        .map(|r| {
            r.into_fully_peeled_id()
                .map(|id| id.detach())
                .map_err(|e| MemRepoWriteError::GitTree(format!("peel __MEMSTEAD: {e}")))
        })
        .transpose()?;

    let tree_path = format!("mems/{full_tree_path}/config.json");
    if let Some(expected) = expected {
        let current: Option<Vec<u8>> = match existing_tip {
            Some(tip) => {
                let tree = repo
                    .find_object(tip)
                    .map_err(|e| {
                        MemRepoWriteError::GitTree(format!("read __MEMSTEAD commit: {e}"))
                    })?
                    .into_commit()
                    .tree()
                    .map_err(|e| {
                        MemRepoWriteError::GitTree(format!("peel __MEMSTEAD tree: {e}"))
                    })?;
                match tree
                    .lookup_entry_by_path(&tree_path)
                    .map_err(|e| MemRepoWriteError::GitTree(format!("look up {tree_path}: {e}")))?
                {
                    Some(entry) => Some(
                        entry
                            .object()
                            .map_err(|e| {
                                MemRepoWriteError::GitTree(format!("read {tree_path}: {e}"))
                            })?
                            .data
                            .clone(),
                    ),
                    None => None,
                }
            }
            None => None,
        };
        if current.as_deref() != Some(expected) {
            return Ok(false);
        }
    }

    // Base tree: existing __MEMSTEAD tree, or the empty tree when the ref
    // does not yet exist. Either way, upsert the per-mem config blob
    // and write the resulting tree.
    let mut editor = match existing_tip {
        Some(tip) => {
            let commit = repo
                .find_object(tip)
                .map_err(|e| MemRepoWriteError::GitTree(format!("read __MEMSTEAD commit: {e}")))?
                .into_commit();
            let tree = commit
                .tree()
                .map_err(|e| MemRepoWriteError::GitTree(format!("peel __MEMSTEAD tree: {e}")))?;
            tree.edit().map_err(|e| {
                MemRepoWriteError::GitTree(format!("editor init for __MEMSTEAD: {e}"))
            })?
        }
        None => repo.empty_tree().edit().map_err(|e| {
            MemRepoWriteError::GitTree(format!("editor init (empty) for __MEMSTEAD: {e}"))
        })?,
    };
    let blob_id = repo
        .write_blob(config_bytes)
        .map_err(|e| MemRepoWriteError::GitTree(format!("write config blob: {e}")))?
        .detach();
    editor
        .upsert(
            tree_path.as_str(),
            gix::objs::tree::EntryKind::Blob,
            blob_id,
        )
        .map_err(|e| MemRepoWriteError::GitTree(format!("tree upsert {tree_path}: {e}")))?;
    let new_tree_id = editor
        .write()
        .map_err(|e| MemRepoWriteError::GitTree(format!("tree write for __MEMSTEAD: {e}")))?
        .detach();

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

    let full_message = format_commit_message(message, ctx);

    let parents: Vec<gix::ObjectId> = match existing_tip {
        Some(tip) => vec![tip],
        None => Vec::new(),
    };
    let commit = gix::objs::Commit {
        message: full_message.into(),
        tree: new_tree_id,
        author: author_sig,
        committer: committer_sig,
        encoding: None,
        parents: parents.into_iter().collect(),
        extra_headers: Default::default(),
    };
    let new_commit_id = repo
        .write_object(&commit)
        .map_err(|e| MemRepoWriteError::GitTree(format!("write {tree_path} commit: {e}")))?
        .detach();

    let previous = match existing_tip {
        Some(tip) => {
            gix::refs::transaction::PreviousValue::MustExistAndMatch(gix::refs::Target::Object(tip))
        }
        None => gix::refs::transaction::PreviousValue::MustNotExist,
    };
    let advanced = commit_refs_at_gitdir(
        gitdir,
        &[RefSpec {
            ref_name: "refs/heads/__MEMSTEAD".to_string(),
            new_oid: new_commit_id,
            expected: previous,
            log_message: format!("memstead: commit __MEMSTEAD:{tree_path}"),
        }],
    );
    match advanced {
        Ok(()) => Ok(true),
        // A compare-and-set that lost the ref race reports it as a
        // mismatch, so the caller re-reads the config the winner wrote.
        Err(_) if expected.is_some() && memstead_tip(gitdir)? != existing_tip => Ok(false),
        Err(e) => Err(e),
    }
}

/// The current `__MEMSTEAD` tip, read from a freshly opened repository so
/// no cached ref state hides another writer's advance.
fn memstead_tip(gitdir: &Path) -> Result<Option<gix::ObjectId>, MemRepoWriteError> {
    gix::open(gitdir)
        .map_err(|e| MemRepoWriteError::GixOpen {
            path: gitdir.display().to_string(),
            message: e.to_string(),
        })?
        .fresh_ref("refs/heads/__MEMSTEAD")
        .map_err(|e| MemRepoWriteError::GitTree(e.to_string()))?
        .map(|r| {
            r.into_fully_peeled_id()
                .map(|id| id.detach())
                .map_err(|e| MemRepoWriteError::GitTree(format!("peel __MEMSTEAD: {e}")))
        })
        .transpose()
}

/// [`commit_paths_to_memstead_at_gitdir_once`], done again when a pack running beside the engine
/// took an object directory away under it (the ref has not moved by then).
pub fn commit_paths_to_memstead_at_gitdir(
    gitdir: &Path,
    edits: &[(String, Option<Vec<u8>>)],
    ctx: &CommitContext<'_>,
    message: &str,
) -> Result<(), MemRepoWriteError> {
    crate::vcs::again_when_lost_to_a_pack(|| {
        commit_paths_to_memstead_at_gitdir_once(gitdir, edits, ctx, message)
    })
}

/// Commit a batch of tree edits (upsert or remove) to arbitrary paths
/// on the unified `__MEMSTEAD` ref in one commit. The pipeline-edit
/// provenance path: `.memstead/` pipeline configs are plain disk JSON
/// with no commit of their own, so each edit mirrors its config bytes
/// under `__MEMSTEAD:pipeline/<kind>/<mem>/<name>.json` — the commit
/// (subject + `Note:` trailer from `ctx`) IS the provenance record;
/// the disk file stays the read path. Same read-modify-write shape and
/// atomic ref advance as [`commit_config_to_memstead_at_gitdir`],
/// generalized to N paths so a rename (remove old + upsert new) lands
/// as one commit.
///
/// `edits`: `(tree_path, Some(bytes))` upserts, `(tree_path, None)`
/// removes. Missing-`__MEMSTEAD` bootstrap follows the config helper's
/// race-safe `MustNotExist` creation.
fn commit_paths_to_memstead_at_gitdir_once(
    gitdir: &Path,
    edits: &[(String, Option<Vec<u8>>)],
    ctx: &CommitContext<'_>,
    message: &str,
) -> Result<(), MemRepoWriteError> {
    let repo = gix::open(gitdir).map_err(|e| MemRepoWriteError::GixOpen {
        path: gitdir.display().to_string(),
        message: e.to_string(),
    })?;
    let existing_tip: Option<gix::ObjectId> = repo
        .fresh_ref("refs/heads/__MEMSTEAD")
        .map_err(|e| MemRepoWriteError::GitTree(e.to_string()))?
        .map(|r| {
            r.into_fully_peeled_id()
                .map(|id| id.detach())
                .map_err(|e| MemRepoWriteError::GitTree(format!("peel __MEMSTEAD: {e}")))
        })
        .transpose()?;

    let mut editor = match existing_tip {
        Some(tip) => {
            let commit = repo
                .find_object(tip)
                .map_err(|e| MemRepoWriteError::GitTree(format!("read __MEMSTEAD commit: {e}")))?
                .into_commit();
            let tree = commit
                .tree()
                .map_err(|e| MemRepoWriteError::GitTree(format!("peel __MEMSTEAD tree: {e}")))?;
            tree.edit().map_err(|e| {
                MemRepoWriteError::GitTree(format!("editor init for __MEMSTEAD: {e}"))
            })?
        }
        None => repo.empty_tree().edit().map_err(|e| {
            MemRepoWriteError::GitTree(format!("editor init (empty) for __MEMSTEAD: {e}"))
        })?,
    };
    for (tree_path, bytes) in edits {
        match bytes {
            Some(bytes) => {
                let blob_id = repo
                    .write_blob(bytes.as_slice())
                    .map_err(|e| MemRepoWriteError::GitTree(format!("write blob: {e}")))?
                    .detach();
                editor
                    .upsert(
                        tree_path.as_str(),
                        gix::objs::tree::EntryKind::Blob,
                        blob_id,
                    )
                    .map_err(|e| {
                        MemRepoWriteError::GitTree(format!("tree upsert {tree_path}: {e}"))
                    })?;
            }
            None => {
                editor.remove(tree_path.as_str()).map_err(|e| {
                    MemRepoWriteError::GitTree(format!("tree remove {tree_path}: {e}"))
                })?;
            }
        }
    }
    let new_tree_id = editor
        .write()
        .map_err(|e| MemRepoWriteError::GitTree(format!("tree write for __MEMSTEAD: {e}")))?
        .detach();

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
    let full_message = format_commit_message(message, ctx);
    let parents: Vec<gix::ObjectId> = match existing_tip {
        Some(tip) => vec![tip],
        None => Vec::new(),
    };
    let commit = gix::objs::Commit {
        message: full_message.into(),
        tree: new_tree_id,
        author: author_sig,
        committer: committer_sig,
        encoding: None,
        parents: parents.into_iter().collect(),
        extra_headers: Default::default(),
    };
    let new_commit_id = repo
        .write_object(&commit)
        .map_err(|e| MemRepoWriteError::GitTree(format!("write __MEMSTEAD commit: {e}")))?
        .detach();

    let expected = match existing_tip {
        Some(tip) => {
            gix::refs::transaction::PreviousValue::MustExistAndMatch(gix::refs::Target::Object(tip))
        }
        None => gix::refs::transaction::PreviousValue::MustNotExist,
    };
    commit_refs_at_gitdir(
        gitdir,
        &[RefSpec {
            ref_name: "refs/heads/__MEMSTEAD".to_string(),
            new_oid: new_commit_id,
            expected,
            log_message: message.to_string(),
        }],
    )?;
    Ok(())
}

/// Drop every git-branch artifact the engine wrote for one mem:
/// the per-mem content branch (`refs/heads/<branch_leaf>`) and the
/// `__MEMSTEAD:mems/<branch_leaf>/config.json` blob (collapsing any
/// empty `mems/…` ancestor directories along the way). Symmetric
/// counterpart to [`commit_config_to_memstead_at_gitdir`] +
/// [`crate::storage::git_tree::GitTreeBackend::commit`]'s seed
/// commit pair — `memstead_mem_create` writes those two, this helper
/// undoes them when `memstead_mem_delete delete_files=true`.
///
/// `branch_leaf` is the hierarchical branch name (e.g.
/// `planning/plan-q4-revamp` or the bare leaf for flat layouts).
/// The function does NOT walk the repo to resolve it — the caller
/// (the git-branch backend's [`memstead_base::backend::MemBackend::delete_artifacts`]
/// impl) has it directly in `self.ref_name` minus the `refs/heads/`
/// prefix.
///
/// Idempotent in both halves:
/// - Branch ref delete uses `PreviousValue::Any` so a missing branch
///   (sibling engine pruned it, manual surgery) is not an error.
/// - `__MEMSTEAD` rewrite is skipped entirely when the ref doesn't exist;
///   when it exists but doesn't carry the per-mem entry, the
///   helper still writes a no-op commit only if the tree changed
///   (the editor's `remove` on a missing path is a no-op there).
///
/// Both edits land in a single `edit_references` transaction — either
/// the branch + `__MEMSTEAD` advance both succeed, or the whole call is
/// rejected and no state changed.
/// Every blob on `__MEMSTEAD` that belongs to the mem at `leaf`: its
/// config blob under `mems/<leaf>/` and every mirrored pipeline record
/// under `pipeline/<kind>/<leaf>/`. The one enumeration a delete prunes
/// and a rename moves, so a record kind added later joins both.
fn leaf_blobs(
    repo: &gix::Repository,
    tree: &gix::Tree<'_>,
    leaf: &str,
) -> Result<Vec<(String, gix::ObjectId)>, MemRepoWriteError> {
    let mut out: Vec<(String, gix::ObjectId)> = Vec::new();
    let config_path = format!("mems/{leaf}/config.json");
    if let Some(entry) = tree
        .lookup_entry_by_path(&config_path)
        .map_err(|e| MemRepoWriteError::GitTree(format!("lookup {config_path}: {e}")))?
    {
        out.push((config_path, entry.object_id()));
    }
    let Some(pipeline) = tree
        .lookup_entry_by_path("pipeline")
        .map_err(|e| MemRepoWriteError::GitTree(format!("lookup pipeline: {e}")))?
    else {
        return Ok(out);
    };
    if !pipeline.mode().is_tree() {
        return Ok(out);
    }
    let pipeline_tree = repo
        .find_object(pipeline.object_id())
        .map_err(|e| MemRepoWriteError::GitTree(format!("read pipeline tree: {e}")))?
        .into_tree();
    for kind_entry in pipeline_tree.iter() {
        let kind_entry =
            kind_entry.map_err(|e| MemRepoWriteError::GitTree(format!("pipeline entry: {e}")))?;
        if !kind_entry.mode().is_tree() {
            continue;
        }
        let kind = String::from_utf8_lossy(kind_entry.filename()).to_string();
        let leaf_path = format!("pipeline/{kind}/{leaf}");
        let Some(leaf_entry) = tree
            .lookup_entry_by_path(&leaf_path)
            .map_err(|e| MemRepoWriteError::GitTree(format!("lookup {leaf_path}: {e}")))?
        else {
            continue;
        };
        if !leaf_entry.mode().is_tree() {
            continue;
        }
        let leaf_tree = repo
            .find_object(leaf_entry.object_id())
            .map_err(|e| MemRepoWriteError::GitTree(format!("read {leaf_path}: {e}")))?
            .into_tree();
        for record in leaf_tree.iter() {
            let record = record
                .map_err(|e| MemRepoWriteError::GitTree(format!("{leaf_path} entry: {e}")))?;
            if record.mode().is_tree() {
                continue;
            }
            let name = String::from_utf8_lossy(record.filename()).to_string();
            out.push((format!("{leaf_path}/{name}"), record.object_id()));
        }
    }
    Ok(out)
}

/// The ref a mem delete leaves beside the deleted mem's check rows:
/// `refs/memstead/checks-vanished/<name>`, pointing at the rows as they
/// stood. The rows stay listed under the name as the mem's record; the
/// marker says that no mem that answers to the name later is theirs.
pub const VANISHED_CHECKS_REF_PREFIX: &str = "refs/memstead/checks-vanished/";

/// Where the check rows of a mem that is gone are kept once another
/// mem takes its name: `refs/memstead/checks-retired/<name>/<tip>`,
/// one ref per set of rows, by the tip the rows stood at. Nothing reads
/// them as a mem's rows; they stay in the store as the record they are.
pub fn retired_checks_ref(branch_leaf: &str, tip: &gix::ObjectId) -> String {
    format!("refs/memstead/checks-retired/{branch_leaf}/{tip}")
}

/// Set aside check rows that stand under `branch_leaf` while no branch
/// of that name exists: rows of a mem that is gone. A delete keeps a
/// mem's rows as its record, readable under the name while no mem
/// carries it. A branch about to be created under the name must not
/// take them over, so its creation moves them to
/// [`retired_checks_ref`] first. Nothing there, or a branch that
/// exists, is no error and changes nothing.
pub fn retire_orphan_checks_ref(gitdir: &Path, branch_leaf: &str) -> Result<(), MemRepoWriteError> {
    use gix::refs::transaction::{Change, LogChange, PreviousValue, RefEdit, RefLog};
    use gix::refs::{FullName, Target};

    let repo = gix::open(gitdir).map_err(|e| MemRepoWriteError::GixOpen {
        path: gitdir.display().to_string(),
        message: e.to_string(),
    })?;
    if repo
        .fresh_ref(format!("refs/heads/{branch_leaf}").as_str())
        .map_err(|e| MemRepoWriteError::GitTree(e.to_string()))?
        .is_some()
    {
        return Ok(());
    }
    let checks_ref = format!("refs/memstead/checks/{branch_leaf}");
    let Some(reference) = repo
        .fresh_ref(&checks_ref)
        .map_err(|e| MemRepoWriteError::GitTree(e.to_string()))?
    else {
        return Ok(());
    };
    let tip = reference
        .into_fully_peeled_id()
        .map_err(|e| MemRepoWriteError::GitTree(format!("peel {checks_ref}: {e}")))?
        .detach();
    let name: FullName = checks_ref.as_str().try_into().map_err(|e| {
        MemRepoWriteError::RefTransaction(format!("invalid checks ref {checks_ref:?}: {e}"))
    })?;
    let retired = retired_checks_ref(branch_leaf, &tip);
    let retired_name: FullName = retired.as_str().try_into().map_err(|e| {
        MemRepoWriteError::RefTransaction(format!("invalid checks ref {retired:?}: {e}"))
    })?;
    repo.edit_references_as(
        [
            RefEdit {
                change: Change::Update {
                    log: LogChange {
                        mode: RefLog::AndReference,
                        force_create_reflog: false,
                        message: "memstead: check rows of a mem that is gone".into(),
                    },
                    expected: PreviousValue::Any,
                    new: Target::Object(tip),
                },
                name: retired_name,
                deref: false,
            },
            RefEdit {
                change: Change::Delete {
                    expected: PreviousValue::MustExistAndMatch(Target::Object(tip)),
                    log: RefLog::AndReference,
                },
                name,
                deref: false,
            },
        ],
        Some(reflog_committer().to_ref(&mut Default::default())),
    )
    .map_err(|e| MemRepoWriteError::RefTransaction(error_chain(&e)))?;
    Ok(())
}

pub fn delete_mem_artifacts_at_gitdir(
    gitdir: &Path,
    branch_leaf: &str,
    ctx: &CommitContext<'_>,
) -> Result<(), MemRepoWriteError> {
    // One commit on the registry ref and the branch's deletion, in one
    // ref transaction: an attempt that a lock or a pack stopped has
    // moved no ref, so the step is done again.
    crate::vcs::again_when_disturbed(|| prune_mem_storage_at_gitdir(gitdir, branch_leaf, ctx, true))
}

/// Drop only the mem's blobs on `__MEMSTEAD` (its config and its mirrored
/// pipeline records) and leave every content branch alone. The rollback
/// for a create whose seed commit failed after the config had landed,
/// and the cleanup for a config that was left behind that way: in both
/// cases the branch the config names is not the mem's to delete (it
/// never came to exist, or it belongs to whatever refused the seed).
/// Idempotent: nothing to prune is not an error.
pub fn prune_mem_config_at_gitdir(
    gitdir: &Path,
    branch_leaf: &str,
    ctx: &CommitContext<'_>,
) -> Result<(), MemRepoWriteError> {
    prune_mem_storage_at_gitdir(gitdir, branch_leaf, ctx, false)
}

/// The shared prune: one `__MEMSTEAD` commit dropping the mem's blobs,
/// plus (when `delete_branch`) the content branch's deletion, in a
/// single ref-edit transaction.
fn prune_mem_storage_at_gitdir(
    gitdir: &Path,
    branch_leaf: &str,
    ctx: &CommitContext<'_>,
    delete_branch: bool,
) -> Result<(), MemRepoWriteError> {
    // The branch is deleted at the tip seen here, so a commit that lands
    // while the prune runs fails the transaction instead of vanishing.
    let branch_tip = if delete_branch {
        let repo = gix::open(gitdir).map_err(|e| MemRepoWriteError::GixOpen {
            path: gitdir.display().to_string(),
            message: e.to_string(),
        })?;
        repo.fresh_ref(format!("refs/heads/{branch_leaf}").as_str())
            .map_err(|e| MemRepoWriteError::GitTree(e.to_string()))?
            .map(|r| {
                r.into_fully_peeled_id()
                    .map(|id| id.detach())
                    .map_err(|e| MemRepoWriteError::GitTree(format!("peel {branch_leaf}: {e}")))
            })
            .transpose()?
    } else {
        None
    };
    prune_mem_storage_pinned(gitdir, branch_leaf, ctx, delete_branch, branch_tip)
}

/// The prune with the branch delete pinned to `branch_tip`: the tip the
/// caller decided on. A branch that has moved since refuses the whole
/// transaction; an absent branch (`None`) is not deleted, which keeps the
/// prune idempotent.
pub(crate) fn prune_mem_storage_pinned(
    gitdir: &Path,
    branch_leaf: &str,
    ctx: &CommitContext<'_>,
    delete_branch: bool,
    branch_tip: Option<gix::ObjectId>,
) -> Result<(), MemRepoWriteError> {
    use gix::refs::transaction::{Change, LogChange, PreviousValue, RefEdit, RefLog};
    use gix::refs::{FullName, Target};

    let repo = gix::open(gitdir).map_err(|e| MemRepoWriteError::GixOpen {
        path: gitdir.display().to_string(),
        message: e.to_string(),
    })?;
    // ---- Step 1: drop the per-mem entry from __MEMSTEAD (if present) ----
    let existing_memstead_tip: Option<gix::ObjectId> = repo
        .fresh_ref("refs/heads/__MEMSTEAD")
        .map_err(|e| MemRepoWriteError::GitTree(e.to_string()))?
        .map(|r| {
            r.into_fully_peeled_id()
                .map(|id| id.detach())
                .map_err(|e| MemRepoWriteError::GitTree(format!("peel __MEMSTEAD: {e}")))
        })
        .transpose()?;

    let mut new_memstead_commit: Option<gix::ObjectId> = None;
    if let Some(tip) = existing_memstead_tip {
        let commit = repo
            .find_object(tip)
            .map_err(|e| MemRepoWriteError::GitTree(format!("read __MEMSTEAD commit: {e}")))?
            .into_commit();
        let tree = commit
            .tree()
            .map_err(|e| MemRepoWriteError::GitTree(format!("peel __MEMSTEAD tree: {e}")))?;

        // Every blob the mem owns on the ref: its config and its
        // mirrored pipeline records. Skip the commit entirely when
        // there is nothing (e.g. a parallel run already pruned it).
        let owned = leaf_blobs(&repo, &tree, branch_leaf)?;

        if !owned.is_empty() {
            let mut editor = tree.edit().map_err(|e| {
                MemRepoWriteError::GitTree(format!("editor init for __MEMSTEAD: {e}"))
            })?;
            for (tree_path, _) in &owned {
                editor.remove(tree_path.as_str()).map_err(|e| {
                    MemRepoWriteError::GitTree(format!("tree remove {tree_path}: {e}"))
                })?;
            }
            // gix's tree writer prunes empty subtrees on write, so
            // removing `mems/<path>/<name>/config.json` collapses
            // the now-empty `<path>/<name>/` and any `<path>/`
            // ancestors automatically. No manual walk needed.
            let new_tree_id = editor
                .write()
                .map_err(|e| MemRepoWriteError::GitTree(format!("tree write for __MEMSTEAD: {e}")))?
                .detach();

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
            let full_message = format_commit_message(
                &format!("memstead: prune __MEMSTEAD:mems/{branch_leaf}/config.json"),
                ctx,
            );
            let commit_obj = gix::objs::Commit {
                message: full_message.into(),
                tree: new_tree_id,
                author: author_sig,
                committer: committer_sig,
                encoding: None,
                parents: vec![tip].into_iter().collect(),
                extra_headers: Default::default(),
            };
            let new_commit_id = repo
                .write_object(&commit_obj)
                .map_err(|e| {
                    MemRepoWriteError::GitTree(format!("write __MEMSTEAD prune commit: {e}"))
                })?
                .detach();
            new_memstead_commit = Some(new_commit_id);
        }
    }

    // ---- Step 2: ref-edit batch (branch delete + __MEMSTEAD advance) ----
    let mut edits: Vec<RefEdit> = Vec::with_capacity(2);

    // The rows a deleted mem leaves stay its record under its name. A
    // marker beside them says that the mem they belong to is gone, so a
    // reader never takes them for the rows of a mem that later answers
    // to the name ([`VANISHED_CHECKS_REF_PREFIX`]).
    if delete_branch {
        let checks_ref = format!("refs/memstead/checks/{branch_leaf}");
        if let Some(checks_tip) = repo
            .fresh_ref(&checks_ref)
            .map_err(|e| MemRepoWriteError::GitTree(e.to_string()))?
            .map(|r| {
                r.into_fully_peeled_id()
                    .map(|id| id.detach())
                    .map_err(|e| MemRepoWriteError::GitTree(format!("peel {checks_ref}: {e}")))
            })
            .transpose()?
        {
            let marker = format!("{VANISHED_CHECKS_REF_PREFIX}{branch_leaf}");
            let marker_full: FullName = marker.as_str().try_into().map_err(|e| {
                MemRepoWriteError::RefTransaction(format!("invalid marker ref {marker:?}: {e}"))
            })?;
            edits.push(RefEdit {
                change: Change::Update {
                    log: LogChange {
                        mode: RefLog::AndReference,
                        force_create_reflog: false,
                        message: "memstead: the mem these check rows belong to is gone".into(),
                    },
                    expected: PreviousValue::Any,
                    new: Target::Object(checks_tip),
                },
                name: marker_full,
                deref: false,
            });
        }
    }

    if delete_branch && let Some(tip) = branch_tip {
        let branch_ref = format!("refs/heads/{branch_leaf}");
        let branch_full: FullName = branch_ref.as_str().try_into().map_err(|e| {
            MemRepoWriteError::RefTransaction(format!("invalid branch ref {branch_ref:?}: {e}"))
        })?;
        edits.push(RefEdit {
            change: Change::Delete {
                expected: PreviousValue::MustExistAndMatch(Target::Object(tip)),
                log: RefLog::AndReference,
            },
            name: branch_full,
            deref: false,
        });
    }

    if let (Some(prior_tip), Some(new_commit)) = (existing_memstead_tip, new_memstead_commit) {
        let memstead_full: FullName = "refs/heads/__MEMSTEAD".try_into().map_err(|e| {
            MemRepoWriteError::RefTransaction(format!("invalid __MEMSTEAD ref: {e}"))
        })?;
        edits.push(RefEdit {
            change: Change::Update {
                log: LogChange {
                    mode: RefLog::AndReference,
                    force_create_reflog: false,
                    message: format!("memstead: prune __MEMSTEAD:mems/{branch_leaf}/config.json")
                        .as_str()
                        .into(),
                },
                expected: PreviousValue::MustExistAndMatch(Target::Object(prior_tip)),
                new: Target::Object(new_commit),
            },
            name: memstead_full,
            deref: false,
        });
    }
    if edits.is_empty() {
        // A config-only prune with nothing on the ref: nothing to do.
        return Ok(());
    }

    repo.edit_references_as(
        edits,
        Some(reflog_committer().to_ref(&mut Default::default())),
    )
    .map_err(|e| MemRepoWriteError::RefTransaction(error_chain(&e)))?;

    Ok(())
}

/// Rename a mem's storage identity in one logical operation: the
/// content branch `refs/heads/<old_leaf>` moves to
/// `refs/heads/<new_leaf>` **at the same tip** (history preserved — a
/// ref move, never a fresh seed), and the per-mem config blob moves
/// from `__MEMSTEAD:mems/<old_leaf>/config.json` to
/// `mems/<new_leaf>/config.json` in a single `__MEMSTEAD` commit. All
/// three ref changes (create new branch, delete old branch, advance
/// `__MEMSTEAD`) land in one ref-edit transaction, so a crash cannot
/// leave the branch half-moved.
///
/// The mem's check rows move with it: its checks ref
/// (`refs/memstead/checks/<old_leaf>`) becomes
/// `refs/memstead/checks/<new_leaf>` in the same transaction. Left
/// behind, the rows would be lost to the renamed mem and would attach to
/// whatever mem carries the old name next.
///
/// Rows that stand under the new name while no branch of that name
/// exists are rows of a mem that is gone: the renamed mem does not
/// take them over. They are set aside ([`retired_checks_ref`]) and the
/// name carries the renamed mem's own rows, or none.
///
/// Refusals (no mutation on any): `refs/heads/<old_leaf>` missing,
/// `refs/heads/<new_leaf>` already present.
/// The path a mem-owned blob takes after a rename: the leaf segment
/// swapped, the rest of the path kept (`mems/<leaf>/config.json`,
/// `pipeline/<kind>/<leaf>/<name>.json`).
fn relocate_leaf_path(path: &str, old_leaf: &str, new_leaf: &str) -> String {
    if let Some(rest) = path.strip_prefix(&format!("mems/{old_leaf}/")) {
        return format!("mems/{new_leaf}/{rest}");
    }
    if let Some(rest) = path.strip_prefix("pipeline/")
        && let Some((kind, tail)) = rest.split_once('/')
        && let Some(name) = tail.strip_prefix(&format!("{old_leaf}/"))
    {
        return format!("pipeline/{kind}/{new_leaf}/{name}");
    }
    path.to_string()
}

pub fn rename_mem_artifacts_at_gitdir(
    gitdir: &Path,
    old_leaf: &str,
    new_leaf: &str,
    ctx: &CommitContext<'_>,
) -> Result<(), MemRepoWriteError> {
    use gix::refs::transaction::{Change, LogChange, PreviousValue, RefEdit, RefLog};
    use gix::refs::{FullName, Target};

    let repo = gix::open(gitdir).map_err(|e| MemRepoWriteError::GixOpen {
        path: gitdir.display().to_string(),
        message: e.to_string(),
    })?;

    // ---- Step 0: resolve both branch refs; refuse before any write ----
    let old_ref = format!("refs/heads/{old_leaf}");
    let new_ref = format!("refs/heads/{new_leaf}");
    let old_tip: gix::ObjectId = repo
        .fresh_ref(&old_ref)
        .map_err(|e| MemRepoWriteError::GitTree(e.to_string()))?
        .ok_or_else(|| {
            MemRepoWriteError::GitTree(format!("rename source branch {old_ref} not found"))
        })?
        .into_fully_peeled_id()
        .map_err(|e| MemRepoWriteError::GitTree(format!("peel {old_ref}: {e}")))?
        .detach();
    if repo
        .fresh_ref(&new_ref)
        .map_err(|e| MemRepoWriteError::GitTree(e.to_string()))?
        .is_some()
    {
        return Err(MemRepoWriteError::GitTree(format!(
            "rename target branch {new_ref} already exists"
        )));
    }

    // ---- Step 0b: the mem's checks ref, which moves with it ----
    let old_checks = format!("refs/memstead/checks/{old_leaf}");
    let new_checks = format!("refs/memstead/checks/{new_leaf}");
    let checks_tip: Option<gix::ObjectId> = repo
        .fresh_ref(&old_checks)
        .map_err(|e| MemRepoWriteError::GitTree(e.to_string()))?
        .map(|r| {
            r.into_fully_peeled_id()
                .map(|id| id.detach())
                .map_err(|e| MemRepoWriteError::GitTree(format!("peel {old_checks}: {e}")))
        })
        .transpose()?;
    // Rows under the new name with no branch behind them (the new
    // branch must not exist, checked above): a vanished mem's.
    let orphan_tip: Option<gix::ObjectId> = repo
        .fresh_ref(&new_checks)
        .map_err(|e| MemRepoWriteError::GitTree(e.to_string()))?
        .map(|r| {
            r.into_fully_peeled_id()
                .map(|id| id.detach())
                .map_err(|e| MemRepoWriteError::GitTree(format!("peel {new_checks}: {e}")))
        })
        .transpose()?;

    // ---- Step 1: move the config blob on __MEMSTEAD (if present) ----
    let existing_memstead_tip: Option<gix::ObjectId> = repo
        .fresh_ref("refs/heads/__MEMSTEAD")
        .map_err(|e| MemRepoWriteError::GitTree(e.to_string()))?
        .map(|r| {
            r.into_fully_peeled_id()
                .map(|id| id.detach())
                .map_err(|e| MemRepoWriteError::GitTree(format!("peel __MEMSTEAD: {e}")))
        })
        .transpose()?;

    let mut new_memstead_commit: Option<gix::ObjectId> = None;
    if let Some(tip) = existing_memstead_tip {
        let commit = repo
            .find_object(tip)
            .map_err(|e| MemRepoWriteError::GitTree(format!("read __MEMSTEAD commit: {e}")))?
            .into_commit();
        let tree = commit
            .tree()
            .map_err(|e| MemRepoWriteError::GitTree(format!("peel __MEMSTEAD tree: {e}")))?;

        // Every blob the mem owns on the ref moves under the new leaf:
        // its config and its mirrored pipeline records (whose bytes
        // the engine re-records afterwards where the record names
        // the mem).
        let owned = leaf_blobs(&repo, &tree, old_leaf)?;

        if !owned.is_empty() {
            let mut editor = tree.edit().map_err(|e| {
                MemRepoWriteError::GitTree(format!("editor init for __MEMSTEAD: {e}"))
            })?;
            for (old_path, blob_id) in &owned {
                let new_path = relocate_leaf_path(old_path, old_leaf, new_leaf);
                editor.remove(old_path.as_str()).map_err(|e| {
                    MemRepoWriteError::GitTree(format!("tree remove {old_path}: {e}"))
                })?;
                editor
                    .upsert(
                        new_path.as_str(),
                        gix::objs::tree::EntryKind::Blob,
                        *blob_id,
                    )
                    .map_err(|e| {
                        MemRepoWriteError::GitTree(format!("tree upsert {new_path}: {e}"))
                    })?;
            }
            let new_tree_id = editor
                .write()
                .map_err(|e| MemRepoWriteError::GitTree(format!("tree write for __MEMSTEAD: {e}")))?
                .detach();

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
            let full_message = format_commit_message(
                &format!("memstead: rename mem `{old_leaf}` → `{new_leaf}`"),
                ctx,
            );
            let commit_obj = gix::objs::Commit {
                message: full_message.into(),
                tree: new_tree_id,
                author: author_sig,
                committer: committer_sig,
                encoding: None,
                parents: vec![tip].into_iter().collect(),
                extra_headers: Default::default(),
            };
            new_memstead_commit = Some(
                repo.write_object(&commit_obj)
                    .map_err(|e| {
                        MemRepoWriteError::GitTree(format!("write __MEMSTEAD rename commit: {e}"))
                    })?
                    .detach(),
            );
        }
    }

    // ---- Step 2: one ref-edit transaction for all three changes ----
    let mut edits: Vec<RefEdit> = Vec::with_capacity(6);

    let new_full: FullName = new_ref.as_str().try_into().map_err(|e| {
        MemRepoWriteError::RefTransaction(format!("invalid branch ref {new_ref:?}: {e}"))
    })?;
    edits.push(RefEdit {
        change: Change::Update {
            log: LogChange {
                mode: RefLog::AndReference,
                force_create_reflog: false,
                message: format!("memstead: rename mem `{old_leaf}` → `{new_leaf}`")
                    .as_str()
                    .into(),
            },
            expected: PreviousValue::MustNotExist,
            new: Target::Object(old_tip),
        },
        name: new_full,
        deref: false,
    });

    let old_full: FullName = old_ref.as_str().try_into().map_err(|e| {
        MemRepoWriteError::RefTransaction(format!("invalid branch ref {old_ref:?}: {e}"))
    })?;
    edits.push(RefEdit {
        change: Change::Delete {
            expected: PreviousValue::MustExistAndMatch(Target::Object(old_tip)),
            log: RefLog::AndReference,
        },
        name: old_full,
        deref: false,
    });

    if let (Some(prior_tip), Some(new_commit)) = (existing_memstead_tip, new_memstead_commit) {
        let memstead_full: FullName = "refs/heads/__MEMSTEAD".try_into().map_err(|e| {
            MemRepoWriteError::RefTransaction(format!("invalid __MEMSTEAD ref: {e}"))
        })?;
        edits.push(RefEdit {
            change: Change::Update {
                log: LogChange {
                    mode: RefLog::AndReference,
                    force_create_reflog: false,
                    message: format!("memstead: rename mem `{old_leaf}` → `{new_leaf}`")
                        .as_str()
                        .into(),
                },
                expected: PreviousValue::MustExistAndMatch(Target::Object(prior_tip)),
                new: Target::Object(new_commit),
            },
            name: memstead_full,
            deref: false,
        });
    }

    let new_checks_full: FullName = new_checks.as_str().try_into().map_err(|e| {
        MemRepoWriteError::RefTransaction(format!("invalid checks ref {new_checks:?}: {e}"))
    })?;
    if let Some(orphan_tip) = orphan_tip {
        let retired = retired_checks_ref(new_leaf, &orphan_tip);
        let retired_full: FullName = retired.as_str().try_into().map_err(|e| {
            MemRepoWriteError::RefTransaction(format!("invalid checks ref {retired:?}: {e}"))
        })?;
        edits.push(RefEdit {
            change: Change::Update {
                log: LogChange {
                    mode: RefLog::AndReference,
                    force_create_reflog: false,
                    message: "memstead: check rows of a mem that is gone".into(),
                },
                expected: PreviousValue::Any,
                new: Target::Object(orphan_tip),
            },
            name: retired_full,
            deref: false,
        });
    }
    if checks_tip.is_none()
        && let Some(orphan_tip) = orphan_tip
    {
        edits.push(RefEdit {
            change: Change::Delete {
                expected: PreviousValue::MustExistAndMatch(Target::Object(orphan_tip)),
                log: RefLog::AndReference,
            },
            name: new_checks_full.clone(),
            deref: false,
        });
    }
    if let Some(checks_tip) = checks_tip {
        let message = format!("memstead: rename mem `{old_leaf}` → `{new_leaf}` (check rows)");
        edits.push(RefEdit {
            change: Change::Update {
                log: LogChange {
                    mode: RefLog::AndReference,
                    force_create_reflog: false,
                    message: message.as_str().into(),
                },
                expected: match orphan_tip {
                    Some(orphan_tip) => {
                        PreviousValue::MustExistAndMatch(Target::Object(orphan_tip))
                    }
                    None => PreviousValue::MustNotExist,
                },
                new: Target::Object(checks_tip),
            },
            name: new_checks_full,
            deref: false,
        });
        let old_checks_full: FullName = old_checks.as_str().try_into().map_err(|e| {
            MemRepoWriteError::RefTransaction(format!("invalid checks ref {old_checks:?}: {e}"))
        })?;
        edits.push(RefEdit {
            change: Change::Delete {
                expected: PreviousValue::MustExistAndMatch(Target::Object(checks_tip)),
                log: RefLog::AndReference,
            },
            name: old_checks_full,
            deref: false,
        });
    }

    repo.edit_references_as(
        edits,
        Some(reflog_committer().to_ref(&mut Default::default())),
    )
    .map_err(|e| MemRepoWriteError::RefTransaction(error_chain(&e)))?;

    Ok(())
}

#[cfg(test)]
mod tests;
