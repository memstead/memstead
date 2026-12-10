//! Read workspace-level schemas from the unified `__MEMSTEAD` ref.
//!
//! The schema loader delegates to
//! [`crate::storage_memstead::load_schemas_from_memstead_ref`]. All test
//! fixtures and bootstrap paths seed `__MEMSTEAD`;
//! `engine_from_workspace_root` boot promotion covers any
//! pre-existing legacy workspace by running the idempotent migrator
//! at first read.
//!
//! This module remains the [`LoadOutcome`] type owner and the public
//! entry point so call sites keep their import surface stable; the
//! body is now a thin compatibility wrapper.

use std::path::Path;
use std::sync::Arc;

use memstead_schema::{Schema, loader::SchemaLoadError};

/// Errors raised while reading workspace schemas from
/// `mem-repo-git:__MEMSTEAD:schemas/`.
#[derive(Debug, thiserror::Error)]
pub enum MemRepoSchemasError {
    /// `mem-repo/.git/` exists but cannot be opened (corrupt repo, IO
    /// failure under the object database).
    #[error("could not open mem-repo gitdir: {0}")]
    GixOpen(String),
    /// Generic gix-tree read failure (object missing, corrupt tree, IO
    /// underneath the object database). The wrapped message names the
    /// underlying gix error.
    #[error("git tree read error: {0}")]
    GitTree(String),
    /// A schema blob (`schema.yaml` or a type file) is not valid UTF-8.
    /// The schema name + offending file are folded into the message.
    #[error("schema blob {0} is not valid UTF-8: {1}")]
    NotUtf8(String, String),
    /// Parse / validation failure surfaced from the shared schema
    /// loader pipeline. Wraps `SchemaLoadError` so callers can branch
    /// on the inner kind if needed; the schema name is folded in to
    /// disambiguate when multiple schemas are loaded in one pass.
    #[error("schema '{name}': {source}")]
    Schema {
        name: String,
        #[source]
        source: SchemaLoadError,
    },
}

/// Outcome of [`load_schemas_from_ref`] — three discriminated cases
/// that callers branch on so the engine can decide whether to overlay
/// schemas, fall back to disk, or surface an error.
pub enum LoadOutcome {
    /// `mem-repo/.git/` is missing or carries no `__MEMSTEAD` ref — the
    /// workspace is not a real mem-repo (legacy disk-shaped, empty
    /// stub, or pre-migration). Caller falls back to its disk-based
    /// schema source.
    NoMemRepo,
    /// Real mem-repo exists but the `__MEMSTEAD:schemas/` subtree is
    /// absent (or its tree carries no schema directories). No schemas
    /// to overlay; caller may still load a disk-based source if
    /// configured.
    NoSchemas,
    /// What `__MEMSTEAD:schemas/` holds: the packages that loaded, and
    /// the ones that are present and did not, each with its fault.
    Schemas(memstead_base::engine::boot::SchemaRead),
}

/// Load every workspace-level schema from the mem-repo's unified
/// `__MEMSTEAD:schemas/<name>@<version>/` tree.
///
/// Thin wrapper around
/// [`crate::storage_memstead::load_schemas_from_memstead_ref`].
///
/// `workspace_root` is the directory holding `mem-repo/.git/`.
pub fn load_schemas_from_ref(workspace_root: &Path) -> Result<LoadOutcome, MemRepoSchemasError> {
    crate::storage_memstead::load_schemas_from_memstead_ref(workspace_root)
}

/// The git-branch backend's [`SchemaSource`](memstead_base::schema_source::SchemaSource):
/// schemas live on the `__MEMSTEAD:schemas/<name>@<version>/` ref of one
/// git directory. `read_schemas` reads that ref; `write_schema` wraps
/// [`crate::storage_memstead::write_schema_to_memstead_ref`]. The engine
/// owns mem-repo state, so this type is constructed and used inside the
/// engine layer, never by an external consumer directly.
///
/// A workspace reads more than one such source when its git-branch
/// mounts name a git directory other than its own `mem-repo/.git`:
/// [`read_workspace_ref_schemas`] walks them all.
pub struct GitBranchSchemaSource {
    gitdir: std::path::PathBuf,
}

impl GitBranchSchemaSource {
    /// Build a git-branch source for a workspace's own `mem-repo/.git`.
    pub fn for_workspace(workspace_root: &Path) -> Self {
        Self::for_gitdir(&workspace_root.join("mem-repo").join(".git"))
    }

    /// Build a git-branch source for one git directory, typically the
    /// one a git-branch mount names.
    pub fn for_gitdir(gitdir: &Path) -> Self {
        Self {
            gitdir: gitdir.to_path_buf(),
        }
    }
}

impl memstead_base::schema_source::SchemaSource for GitBranchSchemaSource {
    fn read_schemas(
        &self,
    ) -> Result<Vec<Arc<Schema>>, memstead_base::schema_source::SchemaSourceError> {
        if !self.gitdir.is_dir() {
            return Ok(Vec::new());
        }
        self.read().map(|read| read.schemas)
    }

    fn read(
        &self,
    ) -> Result<
        memstead_base::engine::boot::SchemaRead,
        memstead_base::schema_source::SchemaSourceError,
    > {
        if !self.gitdir.is_dir() {
            return Ok(Default::default());
        }
        match crate::storage_memstead::load_schemas_from_memstead_ref_at_gitdir(&self.gitdir) {
            Ok(LoadOutcome::Schemas(read)) => Ok(read),
            // No `__MEMSTEAD` ref or no `schemas/` subtree → nothing
            // to overlay; the catalogue falls back to built-ins.
            Ok(LoadOutcome::NoMemRepo) | Ok(LoadOutcome::NoSchemas) => Ok(Default::default()),
            Err(e) => Err(memstead_base::schema_source::SchemaSourceError::Read(
                e.to_string(),
            )),
        }
    }

    fn write_schema(
        &self,
        name: &str,
        version: &str,
        files: &[(String, Vec<u8>)],
    ) -> Result<(), memstead_base::schema_source::SchemaSourceError> {
        crate::storage_memstead::write_schema_to_memstead_ref(&self.gitdir, name, version, files)
            .map(|_| ())
            .map_err(|e| memstead_base::schema_source::SchemaSourceError::Write(e.to_string()))
    }
}

/// The schemas a workspace takes from one registry: every schema sealed
/// on the `__MEMSTEAD:schemas/` ref of its own mem-repo, and from any
/// other git directory only those that the mems it mounts from there
/// pin. A mounted mem's pins are the one in its configuration on that
/// directory's registry ref, read here, and the ones its roster row
/// carries. A mem whose configuration cannot be read contributes its
/// roster pins alone.
///
/// The one reader of a registry: boot, the warm refresh, the below-boot
/// repair and the CLI's schema read all come through here, so a schema
/// that no mounted mem pins is absent from every set built from another
/// git directory and no reader of such a set filters for itself.
pub fn read_registry_schemas(
    registry: &memstead_base::SchemaRegistry,
) -> Result<memstead_base::engine::boot::SchemaRead, memstead_base::schema_source::SchemaSourceError>
{
    use memstead_base::schema_source::SchemaSource as _;
    let read = GitBranchSchemaSource::for_gitdir(&registry.gitdir).read()?;
    let Some(mounted) = &registry.mounted else {
        return Ok(read);
    };
    if read.schemas.is_empty() && read.failed.is_empty() {
        return Ok(read);
    }
    let mut pinned: std::collections::HashSet<(String, semver::Version)> =
        std::collections::HashSet::new();
    for mount in mounted {
        for pin in &mount.pins {
            pinned.insert((pin.name.clone(), pin.version.clone()));
        }
        if let Ok(config) =
            crate::mem_repo_config::read_config_at_gitdir(&registry.gitdir, &mount.branch)
            && let Some(pin) = config.schema
        {
            pinned.insert((pin.name, pin.version));
        }
    }
    // A package that failed to load is taken on the same terms: only
    // where a mounted mem pins it.
    let pins_failed = |f: &memstead_base::engine::boot::FailedSchemaPackage| {
        pinned.iter().any(|(name, version)| {
            f.answers(&memstead_schema::SchemaRef::new(
                name.clone(),
                version.clone(),
            ))
        })
    };
    Ok(memstead_base::engine::boot::SchemaRead {
        schemas: read
            .schemas
            .into_iter()
            .filter(|schema| pinned.contains(&schema.id()))
            .collect(),
        failed: read.failed.into_iter().filter(pins_failed).collect(),
    })
}

/// Every schema a workspace resolves from a `__MEMSTEAD:schemas/`
/// registry: the registries of [`memstead_base::schema_registries`]
/// read in order through [`read_registry_schemas`], one schema per name
/// and version (the earlier registry wins a collision).
///
/// Best-effort per registry: a stub or unreadable git directory, or a
/// transient read failure, must not brick the caller. It is skipped
/// with a warning and the remaining registries and the built-ins still
/// resolve. A package that is present and does not load is no such
/// failure: it is returned with its fault, and the packages beside it
/// load.
pub fn read_workspace_ref_schemas<'a>(
    workspace_root: &Path,
    mounts: impl IntoIterator<Item = &'a memstead_base::Mount>,
) -> memstead_base::engine::boot::SchemaRead {
    let mut seen: std::collections::HashSet<(String, semver::Version)> =
        std::collections::HashSet::new();
    let mut out = memstead_base::engine::boot::SchemaRead::default();
    for registry in memstead_base::schema_registries(mounts, Some(workspace_root)) {
        let gitdir = registry.gitdir.clone();
        match read_registry_schemas(&registry) {
            Ok(read) => {
                for schema in read.schemas {
                    if seen.insert(schema.id()) {
                        out.schemas.push(schema);
                    }
                }
                for failed in read.failed {
                    if !out.failed.contains(&failed) {
                        out.failed.push(failed);
                    }
                }
            }
            Err(e) => {
                tracing::warn!(
                    "could not read schemas from `__MEMSTEAD:schemas/` ref at {}: {e}; \
                     resolving against the remaining schema sources",
                    gitdir.display()
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// `(name, version, [(filename, body)])` schema seed tuple.
    type SchemaSeed<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

    /// Seed `<root>/mem-repo/.git/` as a real bare repo carrying both
    /// `__SYSTEM` (empty seed) and `__SCHEMAS:<name>/{schema.yaml,
    /// types/*.yaml}` for each supplied schema. Returns the temp root.
    fn seed_mem_repo_with_schemas(schemas: &[SchemaSeed<'_>]) -> TempDir {
        let tmp = TempDir::new().unwrap();
        let gitdir = tmp.path().join("mem-repo").join(".git");
        std::fs::create_dir_all(&gitdir).unwrap();
        let repo = gix::init_bare(&gitdir).unwrap();

        let actor = gix::actor::Signature {
            name: "test".into(),
            email: "test@example.com".into(),
            time: gix::date::Time {
                seconds: 0,
                offset: 0,
            },
        };

        // Seed `__SYSTEM` with an empty tree so the "is real mem-repo"
        // gate flips to true.
        {
            let mut buf = gix::date::parse::TimeBuf::default();
            let actor_ref = actor.to_ref(&mut buf);
            repo.commit_as(
                actor_ref,
                actor_ref,
                "refs/heads/__SYSTEM",
                "seed __SYSTEM",
                repo.empty_tree().id().detach(),
                Vec::<gix::ObjectId>::new(),
            )
            .unwrap();
        }

        // Seed `__SCHEMAS` with the supplied schemas keyed at the tree
        // root.
        let mut editor = repo.empty_tree().edit().unwrap();
        for (schema_name, manifest_yaml, type_files) in schemas {
            let manifest_blob = repo.write_blob(manifest_yaml.as_bytes()).unwrap().detach();
            editor
                .upsert(
                    format!("{schema_name}/schema.yaml"),
                    gix::objs::tree::EntryKind::Blob,
                    manifest_blob,
                )
                .unwrap();
            for (stem, contents) in *type_files {
                let blob = repo.write_blob(contents.as_bytes()).unwrap().detach();
                editor
                    .upsert(
                        format!("{schema_name}/types/{stem}.yaml"),
                        gix::objs::tree::EntryKind::Blob,
                        blob,
                    )
                    .unwrap();
            }
        }
        let tree_id = editor.write().unwrap().detach();

        let mut buf = gix::date::parse::TimeBuf::default();
        let actor_ref = actor.to_ref(&mut buf);
        repo.commit_as(
            actor_ref,
            actor_ref,
            "refs/heads/__SCHEMAS",
            "seed __SCHEMAS",
            tree_id,
            Vec::<gix::ObjectId>::new(),
        )
        .unwrap();

        // Project the just-written legacy refs onto `__MEMSTEAD` so the
        // schema reader cutover (s139) doesn't break this fixture.
        // The migrator is idempotent and shares the canonical
        // projection logic with the production migration helper.
        crate::storage_memstead::migrate_to_memstead_ref(&gitdir).unwrap();

        tmp
    }

    /// A minimal `software` schema seeded into
    /// The git-branch `SchemaSource` writes a package onto the
    /// `__MEMSTEAD` ref and reads it back — the read/write surface the
    /// engine resolves authored git-branch schemas through.
    #[test]
    fn git_branch_source_round_trips_a_written_package() {
        use memstead_base::schema_source::SchemaSource;

        let tmp = TempDir::new().unwrap();
        let gitdir = tmp.path().join("mem-repo").join(".git");
        std::fs::create_dir_all(&gitdir).unwrap();
        gix::init_bare(&gitdir).unwrap();

        let source = GitBranchSchemaSource::for_workspace(tmp.path());
        // Empty ref → no authored schemas to overlay.
        assert!(source.read_schemas().unwrap().is_empty());

        let manifest = br#"name: refsrc
version: 0.1.0
description: A git-branch SchemaSource round-trip fixture.
when_to_use: tests
types:
  - doc
relationships:
  mode: strict
  definitions:
    - name: _default
      description: fallback
      default_weight: 1.0
community:
  resolution: 1.0
  seed: 42
"#;
        let doc = br#"name: doc
description: t
when_to_use: here
sections:
  - key: body
    heading: Body
    required: true
    search_weight: 10.0
    catch_all: true
    write_rules: []
metadata_fields: []
title_weight: 100.0
text_fields:
  - body
hierarchy_relationship: _default
no_self_loop_relationships: []
updatable_fields:
  - title
  - body
health_required_fields:
  - body
staleness_threshold_days: 90
write_rules: []
"#;
        source
            .write_schema(
                "refsrc",
                "0.1.0",
                &[
                    ("schema.yaml".to_string(), manifest.to_vec()),
                    ("types/doc.yaml".to_string(), doc.to_vec()),
                ],
            )
            .unwrap();

        let schemas = source.read_schemas().unwrap();
        assert_eq!(schemas.len(), 1);
        assert_eq!(schemas[0].manifest.name, "refsrc");
    }

    /// `mem-repo-git:__SCHEMAS:software/` loads as a single
    /// `Schema` whose manifest name + version match the embedded
    /// YAML. Pins the gix-tree-walk path against the smallest valid
    /// schema shape — one type, the required `_default` relationship.
    #[test]
    fn schema_registry_loads_software_schema_from_schemas_ref() {
        let manifest = r#"name: software
version: 1.0.0
description: Minimal software schema for the mem-repo gix-loader test.
when_to_use: In the mem_repo_schemas loader test only.
types:
  - sample
relationships:
  mode: strict
  definitions:
    - name: PART_OF
      description: Hierarchical containment
      default_weight: 3.0
    - name: REFERENCES
      description: Soft reference
      default_weight: 0.5
    - name: _default
      description: Fallback weight for unknown relationships
      default_weight: 1.0
community:
  resolution: 1.0
  seed: 42
"#;
        let sample_type = r#"name: sample
description: Sample type for tests
when_to_use: Whenever a minimal type is needed
sections:
  - key: body
    heading: Body
    required: true
    search_weight: 10.0
    catch_all: true
    write_rules:
      - One sentence describing the body.
metadata_fields:
  - key: status
    description: Lifecycle state
    field_type: string
    default_value: active
    enum_values:
      - active
      - closed
title_weight: 100.0
text_fields:
  - body
hierarchy_relationship: PART_OF
no_self_loop_relationships: []
updatable_fields:
  - title
  - body
  - status
health_required_fields:
  - body
staleness_threshold_days: 90
write_rules:
  - Keep it short.
"#;
        let tmp = seed_mem_repo_with_schemas(&[("software", manifest, &[("sample", sample_type)])]);

        let outcome = load_schemas_from_ref(tmp.path()).expect("loader must succeed");
        let schemas = match outcome {
            LoadOutcome::Schemas(s) => s,
            other => panic!(
                "expected Schemas outcome, got: {}",
                match other {
                    LoadOutcome::NoMemRepo => "NoMemRepo",
                    LoadOutcome::NoSchemas => "NoSchemas",
                    LoadOutcome::Schemas(_) => unreachable!(),
                }
            ),
        };
        let schemas = schemas.schemas;
        assert_eq!(
            schemas.len(),
            1,
            "expected one schema, got {}",
            schemas.len()
        );
        let schema = &schemas[0];
        assert_eq!(schema.manifest.name, "software");
        assert_eq!(schema.version, semver::Version::new(1, 0, 0));
    }

    /// A workspace without `mem-repo/.git/` returns `NoMemRepo` so
    /// the caller can fall back to its disk-based schema source.
    #[test]
    fn no_mem_repo_returns_no_mem_repo() {
        let tmp = TempDir::new().unwrap();
        let outcome = load_schemas_from_ref(tmp.path()).expect("loader must not error");
        assert!(matches!(outcome, LoadOutcome::NoMemRepo));
    }

    /// An empty stub mem-repo (created by `init_mem_repo_stub` —
    /// `gix::init_bare` with no commits) carries no `__SYSTEM` ref and
    /// returns `NoMemRepo`. Pins the legacy-fixture compatibility
    /// also relied on by the engine's "is real mem-repo" gate.
    #[test]
    fn empty_stub_mem_repo_returns_no_mem_repo() {
        let tmp = TempDir::new().unwrap();
        let gitdir = tmp.path().join("mem-repo").join(".git");
        std::fs::create_dir_all(&gitdir).unwrap();
        gix::init_bare(&gitdir).unwrap();
        let outcome = load_schemas_from_ref(tmp.path()).expect("loader must not error");
        assert!(matches!(outcome, LoadOutcome::NoMemRepo));
    }

    /// A real mem-repo whose `__SYSTEM` ref exists but `__SCHEMAS` is
    /// absent returns `NoSchemas` — the caller may still consult its
    /// disk-based source. Pins the LoadOutcome variant the
    /// orchestrator branches on.
    ///
    /// Post-s139 cutover: the loader reads `__MEMSTEAD` only. A mem-repo
    /// with no `__MEMSTEAD` ref surfaces as `NoMemRepo`, not `NoSchemas`
    /// (the latter is reserved for `__MEMSTEAD` exists but its `schemas/`
    /// subtree is empty). The orchestrator branches both variants the
    /// same way (fall back to disk overlay), so the runtime contract
    /// is preserved even though the outcome variant changed.
    #[test]
    fn mem_repo_without_memstead_ref_returns_no_mem_repo() {
        let tmp = TempDir::new().unwrap();
        let gitdir = tmp.path().join("mem-repo").join(".git");
        std::fs::create_dir_all(&gitdir).unwrap();
        let repo = gix::init_bare(&gitdir).unwrap();

        let actor = gix::actor::Signature {
            name: "test".into(),
            email: "test@example.com".into(),
            time: gix::date::Time {
                seconds: 0,
                offset: 0,
            },
        };
        let mut buf = gix::date::parse::TimeBuf::default();
        let actor_ref = actor.to_ref(&mut buf);
        repo.commit_as(
            actor_ref,
            actor_ref,
            "refs/heads/__SYSTEM",
            "seed __SYSTEM",
            repo.empty_tree().id().detach(),
            Vec::<gix::ObjectId>::new(),
        )
        .unwrap();

        let outcome = load_schemas_from_ref(tmp.path()).expect("loader must not error");
        assert!(matches!(outcome, LoadOutcome::NoMemRepo));
    }

    // The earlier `loader_prefers_memstead_when_present` and
    // `loader_falls_back_to_legacy_when_memstead_absent` tests (and their
    // `minimal_manifest` / `minimal_type_yaml` helpers) were retired
    // in s139 alongside the legacy `__SCHEMAS` body — there is no
    // longer a fallback path to verify, and the fixture's migrator
    // call (s139) means every fixture-built workspace serves schemas
    // from `__MEMSTEAD` by construction. The
    // `schema_registry_loads_software_schema_from_schemas_ref` test
    // above already pins that path.

    /// Helper for the missing LoadOutcome::Schemas Debug — we want
    /// pattern matching to print the variant name on failure.
    impl std::fmt::Debug for LoadOutcome {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                LoadOutcome::NoMemRepo => f.write_str("NoMemRepo"),
                LoadOutcome::NoSchemas => f.write_str("NoSchemas"),
                LoadOutcome::Schemas(s) => write!(f, "Schemas({})", s.schemas.len()),
            }
        }
    }
}
