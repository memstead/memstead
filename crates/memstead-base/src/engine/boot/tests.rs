#![cfg(test)]

use std::path::Path;

use memstead_schema::SchemaRef;
use tempfile::TempDir;

use crate::backend::MemBackend;
use crate::engine::test_helpers::*;
use crate::engine::{Engine, EngineError};
use crate::ops::WarningHint;
use crate::storage::{ArchiveBackend, FilesystemBackend};
use crate::vcs::CommitContext;
use crate::workspace::{Mount, MountCapability, MountLifecycle, MountStorage};

/// The stored unbacked-mount probe on the folder backend: a path that
/// does not exist is `missing_path`, and an existing directory is
/// silent whatever it holds (an empty mem is derived from the live
/// store when read, never stored).
#[test]
fn unbacked_mount_probe_classes_missing_path_empty_and_present() {
    use crate::engine::boot::unbacked_mount_warning;
    use crate::ops::MountUnbackedReason;
    let tmp = TempDir::new().unwrap();
    let mount = |path: std::path::PathBuf| Mount {
        mem: "probe".into(),
        schema: None,
        storage: MountStorage::Folder { path },
        capability: MountCapability::Write,
        lifecycle: MountLifecycle::Eager,
        cross_linkable: true,
        migration_target: None,
        check: None,
    };

    let gone = tmp.path().join("gone");
    let backend = FilesystemBackend::new(gone.clone());
    let w = unbacked_mount_warning(&mount(gone.clone()), &backend)
        .expect("a missing folder is unbacked");
    match &w {
        WarningHint::MountUnbacked {
            mem,
            reason,
            location,
        } => {
            assert_eq!(mem, "probe");
            assert_eq!(*reason, MountUnbackedReason::MissingPath);
            assert_eq!(location, &gone.display().to_string());
        }
        other => panic!("unexpected variant: {other:?}"),
    }
    assert_eq!(w.code(), "MOUNT_UNBACKED");
    let json = serde_json::to_value(&w).unwrap();
    assert_eq!(json["details"]["reason"], "missing_path");

    let hollow = tmp.path().join("hollow");
    std::fs::create_dir_all(&hollow).unwrap();
    let backend = FilesystemBackend::new(hollow.clone());
    assert!(unbacked_mount_warning(&mount(hollow), &backend).is_none());
}

/// The `SchemaResolver` resolves a pin against the catalogue and, on
/// a miss, yields the fixed-order (`local_storage` → `builtin` →
/// `remote`) source diagnostics the `SCHEMA_NOT_FOUND` envelope carries.
#[test]
fn schema_resolver_resolves_builtin_and_yields_ordered_diagnostics_on_miss() {
    let catalogue = memstead_schema::builtins::load_builtin_schemas().unwrap();
    let resolver = super::SchemaResolver::new(&catalogue);

    let ok: SchemaRef = "default@1.0.0".parse().unwrap();
    assert!(resolver.resolve(&ok).is_ok(), "shipped built-in resolves");

    let miss: SchemaRef = "nope@9.9.9".parse().unwrap();
    let sources = resolver.resolve(&miss).unwrap_err();
    let labels: Vec<&str> = sources.iter().map(|s| s.source).collect();
    assert_eq!(labels, ["local_storage", "builtin", "remote"]);
    assert!(sources.iter().all(|s| !s.pinned_version_match));
}

#[test]
fn empty_mount_list_constructs_and_errors_unknown_mem_on_read() {
    let engine = Engine::from_mounts(Vec::new()).unwrap();
    assert!(engine.mem_names().is_empty());
    match engine.list_entities("missing") {
        Err(EngineError::UnknownMem { name: v, .. }) => assert_eq!(v, "missing"),
        other => panic!("expected UnknownMem, got {other:?}"),
    }
}

#[test]
fn duplicate_mem_names_rejected_at_construction() {
    let tmp = TempDir::new().unwrap();
    let writer1: Box<dyn MemBackend> = Box::new(FilesystemBackend::new(tmp.path().to_path_buf()));
    let writer2: Box<dyn MemBackend> = Box::new(FilesystemBackend::new(tmp.path().to_path_buf()));
    let err = Engine::from_mounts(vec![
        (folder_mount("specs", tmp.path().to_path_buf()), writer1),
        (folder_mount("specs", tmp.path().to_path_buf()), writer2),
    ])
    .unwrap_err();
    assert!(matches!(err, EngineError::DuplicateMem(v) if v == "specs"));
}

#[test]
fn from_mounts_populates_load_warnings_from_duplicate_section_heading() {
    // A markdown file with the same `## Identity` heading twice
    // should cause the parser to emit a typed
    // `DuplicateSectionHeading` warning. With the
    // LoadCollector wiring, that warning lands on
    // `engine.load_warnings()`.
    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().to_path_buf();
    let body = "---\ntype: spec\n---\n# Dup\n\n## Identity\n\nfirst.\n\n## Identity\n\nsecond.\n";
    std::fs::write(mem_dir.join("dup.md"), body).unwrap();

    let writer = FilesystemBackend::new(mem_dir.clone());
    let engine = Engine::from_mounts(vec![(
        folder_mount("specs", mem_dir),
        Box::new(writer) as Box<dyn MemBackend>,
    )])
    .unwrap();

    let warnings = engine.load_warnings();
    assert!(
        warnings
            .iter()
            .any(|w| matches!(w, WarningHint::DuplicateSectionHeading { .. })),
        "load_warnings must surface DuplicateSectionHeading: {warnings:?}",
    );
}

/// Generation-behind hint: a mem pinning an OLD built-in
/// generation (`default@1.0.0`; the catalogue retains up to
/// 1.2.0) boots with the warn-tier `SCHEMA_GENERATIONS_BEHIND`
/// naming the pinned ref and the newest version — and the hint
/// never blocks: the boot serves and mutations succeed. A mem
/// pinning the NEWEST generation stays silent, so its health
/// output is unchanged.
#[test]
fn generation_behind_hint_fires_for_old_builtin_pin_only() {
    // Old pin → hint, non-blocking.
    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().to_path_buf();
    let writer = FilesystemBackend::new(mem_dir.clone());
    let mut engine = Engine::from_mounts(vec![(
        folder_mount("specs", mem_dir),
        Box::new(writer) as Box<dyn MemBackend>,
    )])
    .unwrap();
    let behind: Vec<_> = engine
        .load_warnings()
        .iter()
        .filter_map(|w| match w {
            WarningHint::SchemaGenerationsBehind {
                mem,
                pinned,
                newest,
            } => Some((mem.clone(), pinned.clone(), newest.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        behind,
        vec![(
            "specs".to_string(),
            "default@1.0.0".to_string(),
            "1.3.0".to_string()
        )],
        "old built-in pin must surface the generation-behind hint"
    );
    assert!(
        engine
            .health()
            .warnings
            .iter()
            .any(|w| w.code() == "SCHEMA_GENERATIONS_BEHIND"),
        "the hint rides health without an include gate"
    );
    // Never blocking: the warned mem still mutates.
    engine
        .create_entity_with_ctx(
            crate::engine::CreateEntityArgs {
                anchors: Vec::new(),
                mem: "specs".to_string(),
                title: "Still writable".to_string(),
                entity_type: "spec".to_string(),
                sections: indexmap::IndexMap::from_iter([
                    ("identity".to_string(), "i".to_string()),
                    ("purpose".to_string(), "p".to_string()),
                ]),
                metadata: indexmap::IndexMap::new(),
                relations: Vec::new(),
                dry_run: false,
            },
            &crate::vcs::CommitContext::internal(),
        )
        .expect("generation-behind hint must never block mutations");

    // Newest pin → silent (health output unchanged).
    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().to_path_buf();
    let writer = FilesystemBackend::new(mem_dir.clone());
    let mut mount = folder_mount("specs", mem_dir);
    mount.schema = Some("default@1.3.0".parse().unwrap());
    let engine =
        Engine::from_mounts(vec![(mount, Box::new(writer) as Box<dyn MemBackend>)]).unwrap();
    assert!(
        !engine
            .load_warnings()
            .iter()
            .any(|w| w.code() == "SCHEMA_GENERATIONS_BEHIND"),
        "newest built-in pin must stay silent: {:?}",
        engine.load_warnings()
    );
    let health_json = serde_json::to_string(&engine.health().warnings).unwrap();
    assert!(
        !health_json.contains("SCHEMA_GENERATIONS_BEHIND"),
        "newest pin: health output carries no generation hint"
    );
}

/// The newest-generation lookup uses real semver ordering — a
/// two-digit minor beats a one-digit one (string ordering would
/// invert them).
#[test]
fn newest_builtin_version_orders_by_semver_not_string() {
    let manifest = |version: &str| {
        format!(
            r#"name: gen-test
version: {version}
description: test
when_to_use: test
types:
  - note
relationships:
  mode: strict
  definitions:
    - name: _default
      description: default
      default_weight: 1.0
    - name: PART_OF
      description: hier
      default_weight: 3.0
community:
  resolution: 1.0
  seed: 42
"#
        )
    };
    let type_yaml = r#"name: note
description: test
when_to_use: test
sections:
  - key: body
    heading: Body
    required: true
    search_weight: 10.0
    catch_all: true
metadata_fields: []
title_weight: 1.0
text_fields: [body]
hierarchy_relationship: PART_OF
no_self_loop_relationships: []
updatable_fields: [title, body]
health_required_fields: [body]
staleness_threshold_days: 30
write_rules: []
"#;
    let types = vec![("note".to_string(), type_yaml.to_string())];
    let catalogue: Vec<std::sync::Arc<memstead_schema::Schema>> = ["0.9.0", "0.10.0", "0.2.0"]
        .iter()
        .map(|v| {
            std::sync::Arc::new(
                memstead_schema::load_schema_from_memory(&manifest(v), &types)
                    .expect("fixture schema loads"),
            )
        })
        .collect();
    let newest =
        super::newest_builtin_version("gen-test", &catalogue).expect("name present in catalogue");
    assert_eq!(newest.to_string(), "0.10.0", "semver, not string, ordering");
    assert!(super::newest_builtin_version("absent", &catalogue).is_none());
}

/// Parse-time relation validation drops relations whose `rel_type`
/// is not declared in the source mem's strict-mode schema and
/// emits `PARSED_RELATION_INVALID { reason: "unknown_rel_type" }`.
/// The entity itself loads normally; only the bad relation goes
/// missing from the in-memory store.
#[test]
fn from_mounts_drops_unknown_rel_type_from_hand_edit_with_warning() {
    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().to_path_buf();
    // Hand-authored markdown with a `## Relationships` entry whose
    // type isn't declared in the default schema (strict mode).
    let target = "---\ntype: spec\n---\n# Target\n\n## Identity\n\nThe target.\n";
    let source = "---\ntype: spec\n---\n# Source\n\n## Identity\n\nThe source.\n\n## Relationships\n\n- **MADE_UP_TYPE**: [[specs--target]]\n";
    std::fs::write(mem_dir.join("target.md"), target).unwrap();
    std::fs::write(mem_dir.join("source.md"), source).unwrap();

    let writer = FilesystemBackend::new(mem_dir.clone());
    let engine = Engine::from_mounts(vec![(
        folder_mount("specs", mem_dir),
        Box::new(writer) as Box<dyn MemBackend>,
    )])
    .unwrap();

    let source_id = crate::entity::EntityId::new("specs", "source");
    let target_id = crate::entity::EntityId::new("specs", "target");
    let source_entity = engine.get_entity(&source_id).expect("source loaded");
    // The offending relation does not survive into the entity's
    // in-memory relationships list.
    assert!(
        source_entity.relationships.is_empty(),
        "MADE_UP_TYPE relation must be dropped from entity.relationships, got: {:?}",
        source_entity.relationships,
    );
    // Nor into the store's edge index.
    let outgoing: Vec<_> = engine
        .store()
        .outgoing(&source_id)
        .iter()
        .filter(|e| e.rel_type == "MADE_UP_TYPE")
        .collect();
    assert!(
        outgoing.is_empty(),
        "MADE_UP_TYPE edge must be dropped from the store"
    );
    // The warning surfaces with the correct payload.
    let parsed_invalid: Vec<_> = engine
        .load_warnings()
        .iter()
        .filter_map(|w| match w {
            WarningHint::ParsedRelationInvalid {
                entity_id,
                rel_type,
                target,
                reason,
                origin,
                recovery,
            } => Some((
                entity_id.clone(),
                rel_type.clone(),
                target.clone(),
                reason.clone(),
                origin.clone(),
                recovery.clone(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        parsed_invalid.len(),
        1,
        "expected one warning, got {parsed_invalid:?}"
    );
    assert_eq!(parsed_invalid[0].0, source_id);
    assert_eq!(parsed_invalid[0].1, "MADE_UP_TYPE");
    assert_eq!(parsed_invalid[0].2, target_id);
    assert_eq!(parsed_invalid[0].3, "unknown_rel_type");
    assert_eq!(parsed_invalid[0].4, "writable");
    // Writable-origin warnings carry the abstract recovery action.
    let recovery = parsed_invalid[0]
        .5
        .as_ref()
        .expect("writable-origin warning must carry recovery");
    assert_eq!(
        recovery.kind,
        crate::ops::ParsedRelationRecovery::KIND_REMOVE_EXPLICIT_RELATION
    );
    assert_eq!(recovery.source_id, parsed_invalid[0].0);
    assert_eq!(recovery.target_id, parsed_invalid[0].2);
    assert_eq!(recovery.rel_type, parsed_invalid[0].1);
}

/// Hand-edited markdown can inject a cycle in an `acyclic: true`
/// rel-type's subgraph — the mutation surface's `would_cycle`
/// guard never fires for that path. The boot validator's
/// second pass finds the back-edge and drops it with
/// `reason: "cycle"`. The entity itself loads normally; one of
/// the two cycle-closing edges goes missing from the in-memory
/// store; the other survives.
#[test]
fn from_mounts_drops_cycle_closing_edge_in_acyclic_subgraph() {
    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().to_path_buf();
    // Mutual PART_OF — acyclic in the default schema. The
    // wiki-link grammar admits both as well-formed cross-
    // references, so only the cycle pass can catch this.
    let alpha = "---\ntype: spec\n---\n# Alpha\n\n## Identity\n\nfirst.\n\n## Relationships\n\n- **PART_OF**: [[specs--beta]]\n";
    let beta = "---\ntype: spec\n---\n# Beta\n\n## Identity\n\nsecond.\n\n## Relationships\n\n- **PART_OF**: [[specs--alpha]]\n";
    std::fs::write(mem_dir.join("alpha.md"), alpha).unwrap();
    std::fs::write(mem_dir.join("beta.md"), beta).unwrap();

    let writer = FilesystemBackend::new(mem_dir.clone());
    let engine = Engine::from_mounts(vec![(
        folder_mount("specs", mem_dir),
        Box::new(writer) as Box<dyn MemBackend>,
    )])
    .unwrap();

    let alpha_id = crate::entity::EntityId::new("specs", "alpha");
    let beta_id = crate::entity::EntityId::new("specs", "beta");

    // Both entities are real — only the relation in the cycle
    // gets dropped.
    assert!(engine.get_entity(&alpha_id).is_some_and(|e| !e.stub));
    assert!(engine.get_entity(&beta_id).is_some_and(|e| !e.stub));

    // Exactly one of the two PART_OF edges survives — the cycle
    // is broken by dropping a single back-edge.
    let surviving: Vec<_> = engine
        .store()
        .all_entities()
        .flat_map(|e| {
            engine
                .store()
                .outgoing(&e.id)
                .iter()
                .filter(|edge| edge.rel_type == "PART_OF")
                .map(|edge| (e.id.clone(), edge.target.clone()))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(
        surviving.len(),
        1,
        "exactly one PART_OF edge must survive the cycle break, got {surviving:?}",
    );

    // The warning surfaces with `reason: "cycle"` and names the
    // dropped pair.
    let cycle_drops: Vec<_> = engine
        .load_warnings()
        .iter()
        .filter_map(|w| match w {
            WarningHint::ParsedRelationInvalid {
                entity_id,
                rel_type,
                target,
                reason,
                ..
            } if reason == "cycle" => Some((entity_id.clone(), rel_type.clone(), target.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        cycle_drops.len(),
        1,
        "exactly one cycle warning must fire, got {cycle_drops:?}",
    );
    // The dropped edge is one of the two PART_OF entries.
    let (dropped_from, dropped_rel_type, dropped_to) = &cycle_drops[0];
    assert_eq!(dropped_rel_type, "PART_OF");
    let is_alpha_to_beta = dropped_from == &alpha_id && dropped_to == &beta_id;
    let is_beta_to_alpha = dropped_from == &beta_id && dropped_to == &alpha_id;
    assert!(
        is_alpha_to_beta || is_beta_to_alpha,
        "dropped edge must be one of the mutual PART_OF pair, got ({dropped_from} -> {dropped_to})",
    );
    // And the surviving edge isn't the same as the dropped one.
    assert_ne!(
        (&surviving[0].0, &surviving[0].1),
        (dropped_from, dropped_to),
        "surviving edge must differ from the dropped one",
    );
}

/// The per-mount nested-prefix drift scan probes an incomplete
/// store: a cross-mem link into a mem loaded LATER in the mount
/// order can't see the real target yet and would false-positive on
/// a perfectly valid id whose slug repeats its mem name (the
/// `registry--registry-service` case). The post-load sweep must
/// drop that hit — while a genuine drift link (target never
/// materialises as a real entity) keeps its warning.
#[test]
fn nested_prefix_warning_exempts_real_cross_mem_target_loaded_later() {
    let tmp = TempDir::new().unwrap();
    let project_dir = tmp.path().join("project");
    let registry_dir = tmp.path().join("registry");
    std::fs::create_dir_all(&project_dir).unwrap();
    std::fs::create_dir_all(&registry_dir).unwrap();

    // Mount 1 (loads first) links both a real later-loaded entity
    // and a genuinely missing one.
    let source = "---\ntype: spec\n---\n# Source\n\n## Identity\n\nReal: [[registry--registry-service]]. Drifted: [[registry--never-created]].\n";
    std::fs::write(project_dir.join("source.md"), source).unwrap();

    // Mount 2 (loads second) carries the real target whose slug
    // repeats its mem name — the shape the heuristic suspects.
    let service = "---\ntype: spec\n---\n# Registry Service\n\n## Identity\n\nA real entity.\n";
    std::fs::write(registry_dir.join("registry-service.md"), service).unwrap();

    let engine = Engine::from_mounts(vec![
        (
            folder_mount("project", project_dir.clone()),
            Box::new(FilesystemBackend::new(project_dir)) as Box<dyn MemBackend>,
        ),
        (
            folder_mount("registry", registry_dir.clone()),
            Box::new(FilesystemBackend::new(registry_dir)) as Box<dyn MemBackend>,
        ),
    ])
    .unwrap();

    let nested: Vec<_> = engine
        .load_warnings()
        .iter()
        .filter_map(|w| match w {
            WarningHint::SuspiciousNestedPrefix { resolved_id, .. } => {
                Some(resolved_id.to_string())
            }
            _ => None,
        })
        .collect();
    assert!(
        !nested.contains(&"registry--registry-service".to_string()),
        "a valid cross-mem id resolving to a real entity must not warn, got {nested:?}",
    );
    assert!(
        nested.contains(&"registry--never-created".to_string()),
        "a genuinely unresolved nested-prefix link must keep its warning, got {nested:?}",
    );
}

/// Shape-invalid relations on a writable-origin mount get dropped
/// with `reason: "shape"`; the warning carries a
/// `remove_explicit_relation` recovery hint whose ids and rel-type
/// mirror the warning's top-level fields. Same envelope shape as
/// the `unknown_rel_type` reason — `reason` discriminates the
/// cause; `recovery.kind` discriminates the action. Uses a
/// synthetic schema with `source_types` / `target_types`
/// constraints because the default schema's rel-types are
/// unconstrained.
#[test]
fn from_mounts_emits_recovery_hint_for_writable_shape_drop() {
    use crate::engine::test_helpers::write_schema_files_with_default_type;

    let tmp = TempDir::new().unwrap();
    let schemas_dir = tmp.path().join("schemas");
    std::fs::create_dir_all(&schemas_dir).unwrap();
    // A schema declaring a single rel-type whose shape only
    // admits `actor -> doc`. The source markdown below uses
    // `doc -> doc`, which trips the shape validator.
    let manifest = r#"name: shape-test
version: 0.1.0
description: shape-constraint schema
when_to_use: tests
types:
  - doc
  - actor
relationships:
  mode: strict
  definitions:
    - name: OWNS
      description: actor owns doc
      default_weight: 1.0
      source_types: [actor]
      target_types: [doc]
    - name: _default
      description: fallback
      default_weight: 1.0
community:
  resolution: 1.0
  seed: 42
"#;
    write_schema_files_with_default_type(&schemas_dir, "shape-test", manifest, &["doc", "actor"]);

    let mem_dir = tmp.path().join("mem");
    std::fs::create_dir_all(&mem_dir).unwrap();
    // Source is type `doc`; target is also type `doc`. The
    // declared `OWNS` rel-type expects `actor -> doc`, so the
    // shape check rejects this pair at load.
    let target = "---\ntype: doc\n---\n# Target\n\n## Body\n\nthe target\n";
    let source = "---\ntype: doc\n---\n# Source\n\n## Body\n\nthe source\n\n## Relationships\n\n- **OWNS**: [[specs--target]]\n";
    std::fs::write(mem_dir.join("target.md"), target).unwrap();
    std::fs::write(mem_dir.join("source.md"), source).unwrap();

    let writer = FilesystemBackend::new(mem_dir.clone());
    let pin = SchemaRef::new("shape-test", semver::Version::new(0, 1, 0));
    let mount = Mount {
        mem: "specs".to_string(),
        schema: Some(pin),
        storage: MountStorage::Folder { path: mem_dir },
        capability: MountCapability::Write,
        lifecycle: MountLifecycle::Eager,
        cross_linkable: true,
        migration_target: None,
        check: None,
    };
    let engine = Engine::from_mounts_with_schemas_dir(
        vec![(mount, Box::new(writer) as Box<dyn MemBackend>)],
        Some(&schemas_dir),
    )
    .unwrap();

    let source_id = crate::entity::EntityId::new("specs", "source");
    let target_id = crate::entity::EntityId::new("specs", "target");

    let shape_drops: Vec<_> = engine
        .load_warnings()
        .iter()
        .filter_map(|w| match w {
            WarningHint::ParsedRelationInvalid {
                entity_id,
                rel_type,
                target,
                reason,
                origin,
                recovery,
            } if reason == "shape" => Some((
                entity_id.clone(),
                rel_type.clone(),
                target.clone(),
                origin.clone(),
                recovery.clone(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        shape_drops.len(),
        1,
        "expected one shape-reason warning, got {shape_drops:?}; all warnings = {:?}",
        engine.load_warnings(),
    );
    let (drop_from, drop_type, drop_to, drop_origin, drop_recovery) =
        shape_drops.into_iter().next().unwrap();
    assert_eq!(drop_from, source_id);
    assert_eq!(drop_type, "OWNS");
    assert_eq!(drop_to, target_id);
    assert_eq!(drop_origin, "writable");
    // Recovery mirrors the warning's top-level fields and names
    // the abstract `remove_explicit_relation` action.
    let recovery = drop_recovery.expect("writable origin must carry recovery");
    assert_eq!(
        recovery.kind,
        crate::ops::ParsedRelationRecovery::KIND_REMOVE_EXPLICIT_RELATION
    );
    assert_eq!(recovery.source_id, source_id);
    assert_eq!(recovery.target_id, target_id);
    assert_eq!(recovery.rel_type, "OWNS");
}

/// Read-only-origin warnings omit the recovery hint — the engine
/// cannot rewrite a read-only mount's markdown, so no abstract
/// action is available. The message field still names the
/// operator-level path (uninstall the archive or accept the
/// drift); structured consumers branch on `recovery.is_none()`.
#[test]
fn from_mounts_emits_no_recovery_hint_for_readonly_origin() {
    let tmp = TempDir::new().unwrap();
    // Archive content with a `MADE_UP_TYPE` row that the schema
    // does not declare — parses to a `PARSED_RELATION_INVALID`
    // with `reason: "unknown_rel_type"` on a read-only mount.
    let target = "---\ntype: spec\n---\n# Target\n\n## Identity\n\nThe target.\n";
    let source = "---\ntype: spec\n---\n# Source\n\n## Identity\n\nThe source.\n\n## Relationships\n\n- **MADE_UP_TYPE**: [[external--target]]\n";
    let archive_path = build_archive(
        tmp.path(),
        "ext",
        &[
            ("target.md", target.as_bytes()),
            ("source.md", source.as_bytes()),
        ],
    );

    let engine = Engine::from_mounts(vec![(
        archive_mount("external", archive_path.clone()),
        Box::new(ArchiveBackend::new(archive_path)),
    )])
    .unwrap();

    let invalid: Vec<_> = engine
        .load_warnings()
        .iter()
        .filter_map(|w| match w {
            WarningHint::ParsedRelationInvalid {
                rel_type,
                reason,
                origin,
                recovery,
                ..
            } => Some((
                rel_type.clone(),
                reason.clone(),
                origin.clone(),
                recovery.clone(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        invalid.len(),
        1,
        "expected one parse-time drop on the readonly mount, got {invalid:?}",
    );
    assert_eq!(invalid[0].0, "MADE_UP_TYPE");
    assert_eq!(invalid[0].1, "unknown_rel_type");
    assert_eq!(invalid[0].2, "readonly");
    assert!(
        invalid[0].3.is_none(),
        "readonly-origin warning must omit the recovery hint, got {:?}",
        invalid[0].3,
    );
}

#[test]
fn load_on_init_populates_store_from_folder_mount() {
    // Real markdown content: minimal but parses cleanly against
    // the builtin default schema.
    let body = "---\ntype: spec\n---\n# Hello\n\n## Identity\n\nA test entity.\n";

    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().to_path_buf();
    let writer = FilesystemBackend::new(mem_dir.clone());
    <FilesystemBackend as MemBackend>::write_entity(
        &writer,
        Path::new("hello.md"),
        body.as_bytes(),
    )
    .unwrap();
    <FilesystemBackend as MemBackend>::commit(&writer, "seed", &CommitContext::internal()).unwrap();

    let engine = Engine::from_mounts(vec![(
        folder_mount("specs", mem_dir),
        Box::new(writer) as Box<dyn MemBackend>,
    )])
    .unwrap();

    // Store is populated.
    assert_eq!(engine.store().len(), 1, "expected one entity in the store");
    let id = crate::EntityId::new("specs", "hello");
    let entity = engine.get_entity(&id).expect("entity must be present");
    assert_eq!(entity.title, "Hello");
    assert_eq!(entity.entity_type, "spec");
    assert!(engine.load_errors().is_empty());
    // Schema map carries one entry per mount.
    assert_eq!(engine.schemas().len(), 1);
    assert!(engine.schemas().contains_key("specs"));
}

#[test]
fn load_on_init_populates_store_from_archive_mount() {
    let body = "---\ntype: spec\n---\n# From Archive\n\n## Identity\n\nLives in a .memstead zip.\n";

    let tmp = TempDir::new().unwrap();
    let archive_path = build_archive(tmp.path(), "ext", &[("from-archive.md", body.as_bytes())]);

    let engine = Engine::from_mounts(vec![(
        archive_mount("external", archive_path.clone()),
        Box::new(ArchiveBackend::new(archive_path)),
    )])
    .unwrap();

    let id = crate::EntityId::new("external", "from-archive");
    let entity = engine.get_entity(&id).expect("entity must be present");
    assert_eq!(entity.title, "From Archive");
    assert!(engine.load_errors().is_empty());
}

#[test]
fn load_on_init_populates_store_from_heterogeneous_mounts() {
    let folder_body = "---\ntype: spec\n---\n# Local\n\n## Identity\n\nLocal entity.\n";
    let archive_body = "---\ntype: spec\n---\n# External\n\n## Identity\n\nArchive entity.\n";

    let tmp = TempDir::new().unwrap();

    let folder_dir = tmp.path().join("folder-mem");
    std::fs::create_dir_all(&folder_dir).unwrap();
    let folder_writer = FilesystemBackend::new(folder_dir.clone());
    <FilesystemBackend as MemBackend>::write_entity(
        &folder_writer,
        Path::new("local.md"),
        folder_body.as_bytes(),
    )
    .unwrap();
    <FilesystemBackend as MemBackend>::commit(&folder_writer, "seed", &CommitContext::internal())
        .unwrap();

    let archive_path = build_archive(
        tmp.path(),
        "external",
        &[("external.md", archive_body.as_bytes())],
    );

    let engine = Engine::from_mounts(vec![
        (
            folder_mount("local", folder_dir),
            Box::new(folder_writer) as Box<dyn MemBackend>,
        ),
        (
            archive_mount("external", archive_path.clone()),
            Box::new(ArchiveBackend::new(archive_path)),
        ),
    ])
    .unwrap();

    // Both mems' entities live in one shared store.
    assert_eq!(engine.store().len(), 2);
    assert!(
        engine
            .get_entity(&crate::EntityId::new("local", "local"))
            .is_some()
    );
    assert!(
        engine
            .get_entity(&crate::EntityId::new("external", "external"))
            .is_some()
    );
}

#[test]
fn load_on_init_collects_per_file_parse_errors_without_failing() {
    // One good file + one with malformed frontmatter — the parser
    // produces an error for the malformed file but the good one
    // still loads.
    let good = "---\ntype: spec\n---\n# Good\n\n## Identity\n\nFine.\n";
    let bad = "---\nthis is not valid yaml: : :\n---\n# Bad\n";

    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().to_path_buf();
    let writer = FilesystemBackend::new(mem_dir.clone());
    <FilesystemBackend as MemBackend>::write_entity(&writer, Path::new("good.md"), good.as_bytes())
        .unwrap();
    <FilesystemBackend as MemBackend>::write_entity(&writer, Path::new("bad.md"), bad.as_bytes())
        .unwrap();
    <FilesystemBackend as MemBackend>::commit(&writer, "seed", &CommitContext::internal()).unwrap();

    let engine = Engine::from_mounts(vec![(
        folder_mount("specs", mem_dir),
        Box::new(writer) as Box<dyn MemBackend>,
    )])
    .unwrap();

    // The good entity is in the store; construction did not fail.
    assert!(
        engine
            .get_entity(&crate::EntityId::new("specs", "good"))
            .is_some(),
        "good.md must parse and reach the store"
    );
    // Either bad.md surfaces as a load error, or it parses
    // permissively — both are acceptable outcomes here. The
    // contract under test is "construction does not fail on a
    // single bad file".
    let bad_known_to_engine = engine
        .get_entity(&crate::EntityId::new("specs", "bad"))
        .is_some()
        || !engine.load_errors().is_empty();
    assert!(
        bad_known_to_engine,
        "bad.md must either parse or surface in load_errors"
    );
}

#[test]
fn empty_mount_list_yields_empty_store() {
    let engine = Engine::from_mounts(Vec::new()).unwrap();
    assert!(engine.store().is_empty());
    assert!(engine.schemas().is_empty());
    assert!(engine.load_errors().is_empty());
}

// ---- Engine::create_entity --------------------------------------

#[test]
fn from_workspace_root_errors_for_empty_layout() {
    let tmp = TempDir::new().unwrap();
    let err = Engine::from_workspace_root(tmp.path()).unwrap_err();
    match err {
        crate::BootError::NotInitialised(p) => {
            assert_eq!(p, tmp.path());
        }
        other => panic!("expected NotInitialised, got {other:?}"),
    }
}

#[test]
fn from_workspace_root_loads_new_two_layer_layout() {
    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().join("mem");
    std::fs::create_dir_all(&mem_dir).unwrap();
    std::fs::write(
        mem_dir.join("hello.md"),
        "---\ntype: spec\n---\n# Hello\n\n## Identity\n\nA.\n",
    )
    .unwrap();

    let memstead = tmp.path().join(".memstead");
    std::fs::create_dir_all(&memstead).unwrap();
    std::fs::write(
        memstead.join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    // Save the mount via the file adapter so the JSON shape matches
    // the wire format the loader expects.
    use crate::workspace_store::WorkspaceStoreAdapter;
    let store = crate::FileWorkspaceStore::new();
    store
        .save_state(
            tmp.path(),
            &crate::workspace::Workspace {
                mounts: vec![folder_mount("specs", mem_dir)],
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();

    let engine = Engine::from_workspace_root(tmp.path()).unwrap();
    assert_eq!(engine.mem_names(), vec!["specs"]);
    let entity = engine
        .get_entity(&crate::EntityId::new("specs", "hello"))
        .expect("seeded entity must load through from_workspace_root");
    assert_eq!(entity.title, "Hello");
}

/// The engine-side pipeline loader: with a workspace store carrying one
/// v2 binding, the engine on boot enumerates it through its read-only
/// queryable surface; a retired-format file quarantines its binding
/// with the typed reason (the loader never reads a prior generation).
#[test]
fn from_workspace_root_loads_pipeline_configs_into_queryable_surface() {
    use crate::pipeline::MediumType;
    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().join("mem");
    std::fs::create_dir_all(&mem_dir).unwrap();

    let memstead = tmp.path().join(".memstead");
    std::fs::create_dir_all(&memstead).unwrap();
    std::fs::write(
        memstead.join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    use crate::workspace_store::WorkspaceStoreAdapter;
    crate::FileWorkspaceStore::new()
        .save_state(
            tmp.path(),
            &crate::workspace::Workspace {
                mounts: vec![folder_mount("specs", mem_dir)],
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();

    // One v2 binding in the store.
    crate::pipeline_store::write_binding(tmp.path(), "specs", "graph", &sample_v2_binding("specs"))
        .unwrap();

    let engine = Engine::from_workspace_root(tmp.path()).unwrap();
    let pc = engine.pipeline_configs();
    assert_eq!(pc.bindings.len(), 1, "one binding enumerated");
    assert_eq!(pc.bindings[0].mem, "specs");
    assert_eq!(pc.bindings[0].name, "graph");
    assert_eq!(pc.bindings[0].config.destination_mem, "specs");
    assert_eq!(
        pc.bindings[0].config.sources[0].medium_type,
        MediumType::Codebase
    );

    // QUARANTINE: a pre-v2 (version-less gen-2) projection
    // file no longer fails the boot — the affected binding
    // quarantines with the retired-format reason, still never
    // read, still never tolerated; the workspace and the healthy
    // binding keep serving. Written raw: the engine has no type
    // for the retired shape.
    std::fs::write(
        tmp.path().join(".memstead/projections/specs/legacy.json"),
        br#"{"source_facets": ["view"], "reference_mems": [], "destination_mem": "specs"}"#,
    )
    .unwrap();
    let engine = Engine::from_workspace_root(tmp.path()).unwrap();
    let pc = engine.pipeline_configs();
    assert_eq!(pc.bindings.len(), 1, "the healthy binding still serves");
    assert_eq!(pc.quarantined.len(), 1, "the legacy one quarantines");
    assert_eq!(pc.quarantined[0].name, "legacy");
    assert_eq!(pc.quarantined[0].reason_code, "PROJECTION_STORE_LEGACY");
    assert!(
        pc.quarantined[0]
            .reason_message
            .contains("retired binding format"),
        "quarantine reason names the retired format, got: {}",
        pc.quarantined[0].reason_message
    );
    assert!(
        pc.quarantined[0]
            .reason_message
            .contains("memstead projection init"),
        "quarantine reason names the way back, got: {}",
        pc.quarantined[0].reason_message
    );
}

/// One v2 binding with a single codebase source under `pointer` — the
/// shared fixture of the boot tests.
fn sample_v2_binding(dest: &str) -> crate::binding::Binding {
    v2_binding_with_pointer(dest, "..")
}

fn v2_binding_with_pointer(dest: &str, pointer: &str) -> crate::binding::Binding {
    use crate::binding::{BINDING_VERSION, Binding, BuildMode, BuildOperation, Operations};
    use crate::pipeline::{IngestTrigger, MediumType, Source};
    Binding {
        version: BINDING_VERSION,
        intent: None,
        sources: vec![Source {
            name: "src".to_string(),
            medium_type: MediumType::Codebase,
            pointer: pointer.to_string(),
            change_detection: None,
            scope: Vec::new(),
            engagement: None,
            preparation: None,
        }],
        reference_mems: Vec::new(),
        destination_mem: dest.to_string(),
        deny_paths: Vec::new(),
        coverage_semantics: None,
        rules: None,
        prune: None,
        operations: Operations {
            build: Some(BuildOperation {
                mode: BuildMode::Discovery,
                trigger: IngestTrigger::Loop,
                batch_size: 10,
                post_actions: None,
            }),
            sync: None,
            verify: None,
        },
    }
}

/// Url anchors adjudicate from SUPPLIED observations through the one
/// funnel (plan: url anchors observable): equal hash resolves, a
/// differing hash drifts under `stable` and rechecks under `unstable`,
/// `absent` rechecks; a url row without an observation stays unobserved,
/// never scored. Recording the observations makes the states visible on
/// the per-entity read and dates the rows so they age; the sidecar
/// carries version 2 afterwards. A url anchor is legal beside a mem
/// whose single binding source is path-shaped.
#[test]
fn url_anchors_adjudicate_from_supplied_observations_and_age() {
    use crate::anchor::{
        AnchorInput, AnchorState, SuppliedObservationInput, validate_supplied_observations,
    };
    use crate::vcs::Actor;
    use crate::workspace_store::WorkspaceStoreAdapter;
    use indexmap::IndexMap;

    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().join("mem");
    std::fs::create_dir_all(&mem_dir).unwrap();
    std::fs::write(
        mem_dir.join("hello.md"),
        "---\ntype: spec\n---\n# Hello\n\n## Identity\n\nA.\n",
    )
    .unwrap();

    let memstead = tmp.path().join(".memstead");
    std::fs::create_dir_all(&memstead).unwrap();
    std::fs::write(
        memstead.join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    crate::FileWorkspaceStore::new()
        .save_state(
            tmp.path(),
            &crate::workspace::Workspace {
                mounts: vec![folder_mount("specs", mem_dir.clone())],
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();
    // Exactly one path-shaped binding source: the shape that used to
    // refuse url anchors with the namespace rule.
    crate::pipeline_store::write_binding(
        tmp.path(),
        "specs",
        "graph",
        &v2_binding_with_pointer("specs", "src"),
    )
    .unwrap();
    std::fs::create_dir_all(tmp.path().join("src")).unwrap();

    let mut engine = Engine::from_workspace_root(tmp.path()).unwrap();
    let clock_now = "2026-09-02T12:00:00Z";
    let pinned = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_788_350_400);
    engine.set_mutation_clock(std::sync::Arc::new(move || pinned));
    assert_eq!(
        engine.now_iso(),
        clock_now,
        "clock pin is the date the ages count from"
    );

    let url = |artifact: &str, stability: &str, content: &str| AnchorInput {
        artifact: Some(artifact.to_string()),
        grain: Some("url".to_string()),
        class: Some("anchored".to_string()),
        content: Some(content.to_string()),
        hash_stability: Some(stability.to_string()),
        ..Default::default()
    };
    let mut sections = IndexMap::new();
    sections.insert("identity".to_string(), "Cites the web.".to_string());
    sections.insert("purpose".to_string(), "Four url anchors.".to_string());
    let created = engine
        .create_entity(
            crate::CreateEntityArgs {
                mem: "specs".to_string(),
                title: "Cites".to_string(),
                entity_type: "spec".to_string(),
                sections,
                metadata: IndexMap::new(),
                relations: Vec::new(),
                anchors: vec![
                    url("https://w.test/stable", "stable", "immutable text"),
                    url("https://w.test/living", "unstable", "page v1"),
                    url("https://w.test/gone", "unstable", "was here"),
                    url("https://w.test/never", "unstable", "never observed again"),
                ],
                dry_run: false,
            },
            Actor::Agent,
            None,
            None,
        )
        .expect("url anchors beside a single path source are legal");
    let before = engine.entity_anchors_resolved(&created.id);
    assert_eq!(before.len(), 4);
    assert!(
        before
            .iter()
            .all(|r| r.state.is_none() && r.observed_at.is_none()),
        "no observation yet: every url row unobserved"
    );
    assert!(
        before
            .iter()
            .all(|r| r.anchor.hash_source == Some(crate::anchor::AnchorHashSource::Author)),
        "content supplied at write: author baseline"
    );

    // Supplied observations: equal hash, changed content, absent; the
    // fourth row gets none.
    let rows = vec![
        SuppliedObservationInput {
            artifact: Some("https://w.test/stable".into()),
            hash: Some(crate::anchor::prepared_content_hash(b"immutable text")),
            ..Default::default()
        },
        SuppliedObservationInput {
            artifact: Some("https://w.test/living".into()),
            content: Some("page v2".into()),
            observed_at: Some("2026-08-03T09:00:00Z".into()),
            ..Default::default()
        },
        SuppliedObservationInput {
            artifact: Some("https://w.test/gone".into()),
            absent: Some(true),
            ..Default::default()
        },
        SuppliedObservationInput {
            artifact: Some("https://elsewhere.test/unrelated".into()),
            hash: Some("zz".into()),
            ..Default::default()
        },
    ];
    let supplied = validate_supplied_observations(&rows, clock_now).unwrap();
    let report = engine.verify_mem_anchors_with("specs", &supplied).unwrap();
    let state_of = |artifact: &str| {
        report
            .anchors
            .iter()
            .find(|a| a.artifact == artifact)
            .map(|a| {
                (
                    a.state.clone(),
                    a.unobserved_for_days,
                    a.observation_supplied,
                )
            })
            .unwrap()
    };
    assert_eq!(
        state_of("https://w.test/stable"),
        ("resolves".into(), Some(0), true)
    );
    assert_eq!(
        state_of("https://w.test/living"),
        ("recheck".into(), Some(30), true)
    );
    assert_eq!(
        state_of("https://w.test/gone"),
        ("recheck".into(), Some(0), true)
    );
    assert_eq!(
        state_of("https://w.test/never"),
        ("unobserved".into(), None, false)
    );
    assert_eq!(
        report.unmatched_observations,
        vec!["https://elsewhere.test/unrelated"]
    );
    assert_eq!(report.recordable_observations.len(), 3);
    assert_eq!(
        (
            report.figure.count_for_assertions(),
            report.recheck,
            report.unobserved
        ),
        (1, 2, 1)
    );

    // Nothing was written by the verification itself.
    assert!(
        engine
            .entity_anchors_resolved(&created.id)
            .iter()
            .all(|r| r.state.is_none()),
        "verify writes nothing"
    );

    // Record: the states land on the rows, the read shows them dated,
    // and the sidecar is version 2.
    let written = engine
        .record_anchor_observations("specs", &report.recordable_observations, None)
        .unwrap();
    assert_eq!(written, 3);
    let after = engine.entity_anchors_resolved(&created.id);
    let row = |artifact: &str| {
        after
            .iter()
            .find(|r| r.anchor.artifact == artifact)
            .unwrap()
    };
    assert_eq!(
        row("https://w.test/stable").state,
        Some(AnchorState::Resolves)
    );
    assert_eq!(
        row("https://w.test/living").state,
        Some(AnchorState::Recheck)
    );
    assert_eq!(
        row("https://w.test/living").observed_at.as_deref(),
        Some("2026-08-03T09:00:00Z")
    );
    assert_eq!(row("https://w.test/gone").state, Some(AnchorState::Recheck));
    assert_eq!(row("https://w.test/never").state, None, "still unobserved");
    let sidecar_bytes = std::fs::read(mem_dir.join(".memstead").join("anchors.json")).unwrap();
    let sidecar: serde_json::Value = serde_json::from_slice(&sidecar_bytes).unwrap();
    assert_eq!(sidecar["version"], 2);
    // A second identical recording stages nothing.
    assert_eq!(
        engine
            .record_anchor_observations("specs", &report.recordable_observations, None)
            .unwrap(),
        0
    );

    // The next verify, with no observations supplied, rests on the
    // recorded ones and ages them: the living page's observation is
    // 30 days old; the stable row re-adjudicates DRIFTED when a later
    // observation brings a different hash.
    let report2 = engine.verify_mem_anchors("specs").unwrap();
    let aged = report2
        .anchors
        .iter()
        .find(|a| a.artifact == "https://w.test/living")
        .unwrap();
    assert_eq!(aged.unobserved_for_days, Some(30));
    assert!(!aged.observation_supplied);
    let axis = crate::ops::health::health_anchors_axis(&engine, None);
    let aging = axis["specs"]["aging"].as_array().unwrap();
    assert!(
        aging
            .iter()
            .any(|a| a["artifact"] == "https://w.test/living"
                && a["note"] == "unobserved for 30 days"),
        "{axis}"
    );
    let open = crate::ops::health::health_open_questions_axis(&engine, Some("specs"));
    assert!(
        open["specs"]["anchors_aging"]["items"]
            .as_array()
            .is_some_and(|items| items.iter().any(|i| i["note"] == "unobserved for 30 days")),
        "{open}"
    );

    let drift_rows = vec![SuppliedObservationInput {
        artifact: Some("https://w.test/stable".into()),
        content: Some("immutable text, edited after all".into()),
        ..Default::default()
    }];
    let supplied = validate_supplied_observations(&drift_rows, clock_now).unwrap();
    let report3 = engine.verify_mem_anchors_with("specs", &supplied).unwrap();
    assert_eq!(
        state_of_report(&report3, "https://w.test/stable"),
        "drifted"
    );
    assert_eq!(report3.drifted, 1);
}

/// A version-1 anchors sidecar from a fixture loads unchanged (its rows
/// have no `last_observed`, the file is not touched by reading) and is
/// rewritten as version 2 by the next anchor write; a sidecar declaring a
/// version this engine does not read refuses at the write seam with the
/// existing typed parse error.
#[test]
fn sidecar_v1_fixture_loads_and_next_anchor_write_rewrites_v2_while_v4_refuses() {
    use crate::anchor::AnchorInput;
    use crate::vcs::Actor;
    use crate::workspace_store::WorkspaceStoreAdapter;
    use indexmap::IndexMap;

    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().join("mem");
    std::fs::create_dir_all(mem_dir.join(".memstead")).unwrap();
    std::fs::write(
        mem_dir.join("hello.md"),
        "---\ntype: spec\n---\n# Hello\n\n## Identity\n\nA.\n",
    )
    .unwrap();
    let v1 = r#"{"version":1,"entities":{"specs--hello":[{"artifact":"https://fixture.test/doc","grain":"url","class":"anchored","hash":"author-pinned","hash_stability":"stable","hash_source":"author"}]}}"#;
    std::fs::write(mem_dir.join(".memstead").join("anchors.json"), v1).unwrap();
    let memstead = tmp.path().join(".memstead");
    std::fs::create_dir_all(&memstead).unwrap();
    std::fs::write(
        memstead.join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    crate::FileWorkspaceStore::new()
        .save_state(
            tmp.path(),
            &crate::workspace::Workspace {
                mounts: vec![folder_mount("specs", mem_dir.clone())],
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();
    let mut engine = Engine::from_workspace_root(tmp.path()).unwrap();

    let rows = engine.entity_anchors_resolved(&crate::EntityId::canonical("specs--hello"));
    assert_eq!(rows.len(), 1, "the version-1 row loads");
    assert_eq!(rows[0].anchor.hash.as_deref(), Some("author-pinned"));
    assert!(rows[0].anchor.last_observed.is_none());
    assert!(rows[0].state.is_none(), "never observed: unobserved");
    let on_disk = std::fs::read_to_string(mem_dir.join(".memstead").join("anchors.json")).unwrap();
    assert_eq!(on_disk, v1, "reading rewrites nothing");

    // The next anchor write persists version 2 and keeps the v1 row's
    // author hash exactly as it was.
    let mut sections = IndexMap::new();
    sections.insert("identity".to_string(), "Second.".to_string());
    sections.insert("purpose".to_string(), "Second.".to_string());
    engine
        .create_entity(
            crate::CreateEntityArgs {
                mem: "specs".to_string(),
                title: "Second".to_string(),
                entity_type: "spec".to_string(),
                sections,
                metadata: IndexMap::new(),
                relations: Vec::new(),
                anchors: vec![AnchorInput {
                    artifact: Some("https://fixture.test/other".to_string()),
                    grain: Some("url".to_string()),
                    class: Some("informed-by".to_string()),
                    ..Default::default()
                }],
                dry_run: false,
            },
            Actor::Agent,
            None,
            None,
        )
        .unwrap();
    let after: serde_json::Value = serde_json::from_slice(
        &std::fs::read(mem_dir.join(".memstead").join("anchors.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(after["version"], 2);
    assert_eq!(
        after["entities"]["specs--hello"][0]["hash"],
        "author-pinned"
    );
    assert!(
        after["entities"]["specs--hello"][0]
            .get("last_observed")
            .is_none()
    );

    // A version this engine does not read refuses at the write seam.
    std::fs::write(
        mem_dir.join(".memstead").join("anchors.json"),
        r#"{"version":4,"entities":{}}"#,
    )
    .unwrap();
    let mut sections = IndexMap::new();
    sections.insert("identity".to_string(), "Third.".to_string());
    sections.insert("purpose".to_string(), "Third.".to_string());
    let err = engine
        .create_entity(
            crate::CreateEntityArgs {
                mem: "specs".to_string(),
                title: "Third".to_string(),
                entity_type: "spec".to_string(),
                sections,
                metadata: IndexMap::new(),
                relations: Vec::new(),
                anchors: vec![AnchorInput {
                    artifact: Some("https://fixture.test/third".to_string()),
                    grain: Some("url".to_string()),
                    class: Some("informed-by".to_string()),
                    ..Default::default()
                }],
                dry_run: false,
            },
            Actor::Agent,
            None,
            None,
        )
        .expect_err("a version-4 sidecar refuses");
    assert!(
        err.to_string()
            .contains("unsupported anchors sidecar version 4"),
        "{err}"
    );
}

fn state_of_report(report: &crate::engine::query::MemAnchorVerification, artifact: &str) -> String {
    report
        .anchors
        .iter()
        .find(|a| a.artifact == artifact)
        .map(|a| a.state.clone())
        .unwrap()
}

/// Live per-anchor state (path-medium subset): a
/// single-medium `path` mem observes working-tree existence at the current
/// HEAD. Absent artifact ⇒ `orphaned`; present + non-hash class ⇒
/// `resolves`; present + hash-bearing class ⇒ the prepared-content hash
/// comparison adjudicates deterministically — a recorded hash matching
/// the observed prepared form `resolves`, a stable-medium mismatch is
/// `drifted` (a real content drift, no longer deferred to `recheck`).
#[test]
fn entity_anchors_resolve_live_state_for_path_medium() {
    use crate::anchor::{AnchorInput, AnchorState};
    use crate::vcs::Actor;
    use crate::workspace_store::WorkspaceStoreAdapter;
    use indexmap::IndexMap;

    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().join("mem");
    std::fs::create_dir_all(mem_dir.join(".memstead")).unwrap();
    std::fs::write(
        mem_dir.join(".memstead").join("config.json"),
        r#"{"format":1,"schema":"default@1.0.0","version":"1.0.0"}"#,
    )
    .unwrap();

    let memstead = tmp.path().join(".memstead");
    std::fs::create_dir_all(&memstead).unwrap();
    std::fs::write(
        memstead.join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    crate::FileWorkspaceStore::new()
        .save_state(
            tmp.path(),
            &crate::workspace::Workspace {
                mounts: vec![folder_mount("specs", mem_dir.clone())],
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();

    // A single `path` source rooted at `<workspace>/src` (medium context
    // now derives from the mem's binding sources). Anchor artifact ids
    // are workspace-relative (pointer-prefixed) — the dialect
    // enumeration / coverage / advance share — so `src/present.rs`
    // observes present and `src/gone.rs` observes absent.
    crate::pipeline_store::write_binding(
        tmp.path(),
        "specs",
        "graph",
        &v2_binding_with_pointer("specs", "src"),
    )
    .unwrap();
    std::fs::create_dir_all(tmp.path().join("src")).unwrap();
    std::fs::write(tmp.path().join("src").join("present.rs"), "fn main() {}").unwrap();
    // Exists at write time (the write gate refuses dead references);
    // deleted after the write to produce the orphaned READ state.
    std::fs::write(tmp.path().join("src").join("gone.rs"), "fn gone() {}").unwrap();

    let mut engine = Engine::from_workspace_root(tmp.path()).unwrap();

    let anchor = |artifact: &str, class: &str, hash: Option<&str>| AnchorInput {
        artifact: Some(artifact.to_string()),
        grain: Some("file".to_string()),
        class: Some(class.to_string()),
        hash: hash.map(str::to_string),
        hash_stability: Some("stable".to_string()),
        ..Default::default()
    };
    let mut sections = IndexMap::new();
    sections.insert("identity".to_string(), "Covers src.".to_string());
    sections.insert("purpose".to_string(), "Track sources.".to_string());
    // The prepared-form hash of the present artifact, as the observation
    // computes it — an anchor recording it must resolve clean.
    let present_hash = crate::anchor::prepared_content_hash(
        &std::fs::read(tmp.path().join("src").join("present.rs")).unwrap(),
    );
    let created = engine
        .create_entity(
            crate::CreateEntityArgs {
                mem: "specs".to_string(),
                title: "Covers".to_string(),
                entity_type: "spec".to_string(),
                sections,
                metadata: IndexMap::new(),
                relations: Vec::new(),
                anchors: vec![
                    anchor("src/present.rs", "anchored", Some(&present_hash)), // hash matches → resolves
                    anchor("src/present.rs", "informed-by", None), // present + non-hash → resolves
                    anchor("src/gone.rs", "anchored", Some("h2")), // absent → orphaned
                    anchor("src/present.rs", "derived", Some("stale")), // hash mismatch, stable → drifted
                ],
                dry_run: false,
            },
            Actor::Agent,
            None,
            None,
        )
        .unwrap();

    std::fs::remove_file(tmp.path().join("src").join("gone.rs")).unwrap();
    let resolved = engine.entity_anchors_resolved(&created.id);
    assert_eq!(resolved.len(), 4);
    let state_of = |artifact: &str, class: crate::anchor::AnchorProvenanceClass| {
        resolved
            .iter()
            .find(|r| r.anchor.artifact == artifact && r.anchor.class == class)
            .and_then(|r| r.state)
    };
    assert_eq!(
        state_of(
            "src/present.rs",
            crate::anchor::AnchorProvenanceClass::Anchored
        ),
        Some(AnchorState::Resolves),
        "recorded hash matches the observed prepared form → resolves"
    );
    assert_eq!(
        state_of(
            "src/present.rs",
            crate::anchor::AnchorProvenanceClass::Derived
        ),
        Some(AnchorState::Drifted),
        "recorded hash mismatches the observed prepared form on a stable medium → drifted"
    );
    assert_eq!(
        state_of(
            "src/present.rs",
            crate::anchor::AnchorProvenanceClass::InformedBy
        ),
        Some(AnchorState::Resolves),
        "present non-hash anchor resolves on existence"
    );
    assert_eq!(
        state_of(
            "src/gone.rs",
            crate::anchor::AnchorProvenanceClass::Anchored
        ),
        Some(AnchorState::Orphaned),
        "absent artifact is orphaned"
    );
}

/// The engine edit surface: a wrapper edit (`add_projection_json`)
/// routes through the pipeline-edit layer, writes the store, and
/// refreshes the in-memory snapshot in place (no `reload()`); the JSON
/// read counterpart reflects the collapsed `{bindings}`-only shape.
#[test]
fn engine_pipeline_edit_methods_mutate_and_refresh_the_snapshot() {
    use crate::workspace_store::WorkspaceStoreAdapter;

    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().join("mem");
    std::fs::create_dir_all(&mem_dir).unwrap();
    let memstead = tmp.path().join(".memstead");
    std::fs::create_dir_all(&memstead).unwrap();
    std::fs::write(
        memstead.join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    crate::FileWorkspaceStore::new()
        .save_state(
            tmp.path(),
            &crate::workspace::Workspace {
                mounts: vec![folder_mount("specs", mem_dir)],
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();

    let mut engine = Engine::from_workspace_root(tmp.path()).unwrap();
    assert!(engine.pipeline_configs().bindings.is_empty());

    // The JSON entry point (the FFI-facing shape) deserializes and lands.
    engine
        .add_projection_json(
            "specs",
            "graph",
            r#"{
                    "sources": [{ "name": "src", "type": "codebase", "pointer": "..",
                                  "scope": [{ "path": "**/*.rs", "mode": "allow" }] }],
                    "destination_mem": "specs"
                }"#,
            None,
        )
        .unwrap();
    // Snapshot refreshed in place.
    assert_eq!(engine.pipeline_configs().bindings.len(), 1);
    assert_eq!(engine.pipeline_configs().bindings[0].name, "graph");
    assert_eq!(
        engine.pipeline_configs().bindings[0].config.sources[0].name,
        "src"
    );

    // A malformed payload is refused without touching the store.
    let err = engine
        .add_projection_json("specs", "bad", "{ not json", None)
        .unwrap_err();
    assert!(
        matches!(
            err,
            crate::pipeline_edit::PipelineEditError::InvalidJson { .. }
        ),
        "got {err:?}"
    );

    // Update patches over the stored record; delete removes and refreshes.
    engine
        .update_projection_json("specs", "graph", r#"{"intent":"i2"}"#, None)
        .unwrap();
    assert_eq!(
        engine.pipeline_configs().bindings[0]
            .config
            .intent
            .as_deref(),
        Some("i2")
    );

    // Rename moves the record and refreshes the snapshot.
    engine
        .rename_projection("specs", "graph", "graph2", None)
        .unwrap();
    assert_eq!(engine.pipeline_configs().bindings[0].name, "graph2");

    // The JSON read counterpart reflects the live store in the
    // `{bindings}`-only shape — no `mediums` / `facets` keys.
    let json = engine.pipeline_configs_json();
    let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(parsed.get("mediums").is_none(), "no mediums key: {json}");
    assert!(parsed.get("facets").is_none(), "no facets key: {json}");
    let bindings = parsed["bindings"].as_array().unwrap();
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0]["name"], "graph2");
    assert_eq!(bindings[0]["config"]["sources"][0]["type"], "codebase");

    engine.delete_projection("specs", "graph2", None).unwrap();
    assert!(engine.pipeline_configs().bindings.is_empty());
}

/// The folder authoring path: a schema package authored at the
/// fixed `<workspace>/.memstead/schemas/<name>@<version>/` location
/// is resolved at boot, so a folder mem can pin a non-built-in
/// schema. Before this wiring `from_workspace_root` loaded only
/// built-ins, so the pin would refuse with `SCHEMA_NOT_FOUND`.
#[test]
fn from_workspace_root_resolves_authored_schema_from_dot_memstead_schemas() {
    use crate::engine::test_helpers::write_schema_files_with_default_type;

    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().join("mem");
    std::fs::create_dir_all(&mem_dir).unwrap();

    // Author a schema package at the fixed folder location.
    let authored_dir = tmp.path().join(".memstead").join("schemas");
    let manifest = r#"name: authored
version: 0.1.0
description: an authored-in-workspace test schema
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
    write_schema_files_with_default_type(&authored_dir, "authored@0.1.0", manifest, &["doc"]);

    // A folder mem pinning the authored (non-built-in) schema.
    let memstead = tmp.path().join(".memstead");
    std::fs::create_dir_all(&memstead).unwrap();
    std::fs::write(
        memstead.join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    let mount = Mount {
        mem: "specs".to_string(),
        schema: Some(SchemaRef::new("authored", semver::Version::new(0, 1, 0))),
        storage: MountStorage::Folder { path: mem_dir },
        capability: MountCapability::Write,
        lifecycle: MountLifecycle::Eager,
        cross_linkable: true,
        migration_target: None,
        check: None,
    };
    use crate::workspace_store::WorkspaceStoreAdapter;
    crate::FileWorkspaceStore::new()
        .save_state(
            tmp.path(),
            &crate::workspace::Workspace {
                mounts: vec![mount],
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();

    // Boots cleanly — the authored pin resolved against the fixed
    // location rather than refusing as an unknown built-in.
    let engine = Engine::from_workspace_root(tmp.path())
        .expect("authored schema at .memstead/schemas/ must resolve at boot");
    assert_eq!(engine.mem_names(), vec!["specs"]);
}

/// Authoring-drift health axis: a STAMPED sealed schema
/// reports a missing authoring package and (separately) a diverged
/// one; an unmodified package, a cosmetic-only difference (editor
/// header comment lines), and an unstamped seal produce NO
/// finding; and the checks alter neither copy.
#[test]
fn health_reports_authoring_drift_for_stamped_schemas_only() {
    use crate::engine::test_helpers::write_schema_files_with_default_type;

    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().join("mem");
    std::fs::create_dir_all(&mem_dir).unwrap();
    let manifest = r#"name: authored
version: 0.1.0
description: an authored-in-workspace test schema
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
    // Sealed copy at the fixed install location; authoring copy in
    // the working tree.
    let sealed_root = tmp.path().join(".memstead").join("schemas");
    write_schema_files_with_default_type(&sealed_root, "authored@0.1.0", manifest, &["doc"]);
    let author_root = tmp.path().join("author");
    write_schema_files_with_default_type(&author_root, "authored@0.1.0", manifest, &["doc"]);
    let authoring_dir = author_root.join("authored@0.1.0");
    let sealed_dir = sealed_root.join("authored@0.1.0");
    // The install-time stamp: the seal records where it came from.
    let stamp_path = sealed_dir.join(memstead_schema::INSTALL_PROVENANCE_FILE);
    std::fs::write(
        &stamp_path,
        serde_json::to_vec_pretty(&serde_json::json!({
            "authoring_path": authoring_dir.display().to_string(),
        }))
        .unwrap(),
    )
    .unwrap();

    let memstead = tmp.path().join(".memstead");
    std::fs::write(
        memstead.join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    let mount = Mount {
        mem: "specs".to_string(),
        schema: Some(SchemaRef::new("authored", semver::Version::new(0, 1, 0))),
        storage: MountStorage::Folder { path: mem_dir },
        capability: MountCapability::Write,
        lifecycle: MountLifecycle::Eager,
        cross_linkable: true,
        migration_target: None,
        check: None,
    };
    use crate::workspace_store::WorkspaceStoreAdapter;
    crate::FileWorkspaceStore::new()
        .save_state(
            tmp.path(),
            &crate::workspace::Workspace {
                mounts: vec![mount],
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();
    let engine = Engine::from_workspace_root(tmp.path()).expect("workspace boots");
    let drift_codes = |e: &Engine| -> Vec<String> {
        e.health()
            .warnings
            .iter()
            .filter(|w| w.code().starts_with("SCHEMA_AUTHORING_SOURCE_"))
            .map(|w| w.code().to_string())
            .collect()
    };

    // Unmodified authoring package: no finding, and the check
    // touched neither copy.
    let sealed_before = std::fs::read(sealed_dir.join("schema.yaml")).unwrap();
    let author_before = std::fs::read(authoring_dir.join("schema.yaml")).unwrap();
    assert_eq!(drift_codes(&engine), Vec::<String>::new());
    assert_eq!(
        std::fs::read(sealed_dir.join("schema.yaml")).unwrap(),
        sealed_before,
        "health must not touch the sealed copy"
    );
    assert_eq!(
        std::fs::read(authoring_dir.join("schema.yaml")).unwrap(),
        author_before,
        "health must not touch the authoring copy"
    );

    // Cosmetic-only difference (the CLI-injected editor-header
    // line + a comment): still no finding — parsed equivalence,
    // never raw bytes.
    std::fs::write(
            authoring_dir.join("schema.yaml"),
            format!(
                "# yaml-language-server: $schema=../../.memstead/meta-schemas/schema-manifest.json\n# cosmetic comment\n{manifest}"
            ),
        )
        .unwrap();
    assert_eq!(drift_codes(&engine), Vec::<String>::new());

    // Semantic change: DIVERGED, naming schema, version, and the
    // pinning mems.
    std::fs::write(
        authoring_dir.join("schema.yaml"),
        manifest.replace(
            "an authored-in-workspace test schema",
            "a semantically different description",
        ),
    )
    .unwrap();
    let warnings = engine.health().warnings;
    let diverged = warnings
        .iter()
        .find(|w| w.code() == "SCHEMA_AUTHORING_SOURCE_DIVERGED")
        .expect("semantic change must surface as DIVERGED");
    let d = serde_json::to_value(diverged).unwrap();
    assert_eq!(d["details"]["schema_ref"], "authored@0.1.0");
    assert_eq!(d["details"]["mems"], serde_json::json!(["specs"]));

    // Authoring package gone: the DIFFERENT finding — MISSING.
    std::fs::remove_dir_all(&authoring_dir).unwrap();
    let warnings = engine.health().warnings;
    let missing = warnings
        .iter()
        .find(|w| w.code() == "SCHEMA_AUTHORING_SOURCE_MISSING")
        .expect("vanished authoring package must surface as MISSING");
    let m = serde_json::to_value(missing).unwrap();
    assert_eq!(m["details"]["schema_ref"], "authored@0.1.0");
    assert_eq!(m["details"]["mems"], serde_json::json!(["specs"]));
    assert_eq!(
        m["details"]["stamped_path"],
        authoring_dir.display().to_string()
    );
    assert!(
        !warnings
            .iter()
            .any(|w| w.code() == "SCHEMA_AUTHORING_SOURCE_DIVERGED"),
        "missing and diverged are distinct findings"
    );

    // No stamp → no finding, even with the package still gone.
    std::fs::remove_file(&stamp_path).unwrap();
    assert_eq!(drift_codes(&engine), Vec::<String>::new());
}

/// `full_refresh` makes an out-of-band schema install and
/// an out-of-band mem registration usable warm — additively.
/// Removals are skipped and reported; a failed mount is reported
/// per-item and does not abort the rest.
#[test]
fn full_refresh_is_additive_and_reports_skipped_removals() {
    use crate::engine::test_helpers::write_schema_files_with_default_type;
    use crate::workspace_store::WorkspaceStoreAdapter;

    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let mem_a = root.join("mem-a");
    std::fs::create_dir_all(&mem_a).unwrap();
    std::fs::create_dir_all(root.join(".memstead")).unwrap();
    std::fs::write(
        root.join(".memstead").join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    let mount = |mem: &str, dir: &Path, schema: &str, version: semver::Version| Mount {
        mem: mem.to_string(),
        schema: Some(SchemaRef::new(schema, version)),
        storage: MountStorage::Folder {
            path: dir.to_path_buf(),
        },
        capability: MountCapability::Write,
        lifecycle: MountLifecycle::Eager,
        cross_linkable: true,
        migration_target: None,
        check: None,
    };
    let save = |mounts: Vec<Mount>| {
        crate::FileWorkspaceStore::new()
            .save_state(
                root,
                &crate::workspace::Workspace {
                    mounts,
                    settings: crate::workspace::WorkspaceSettings::default(),
                },
            )
            .unwrap();
    };
    save(vec![mount(
        "specs",
        &mem_a,
        "default",
        semver::Version::new(1, 0, 0),
    )]);
    let mut engine = Engine::from_workspace_root(root).expect("workspace boots");
    assert_eq!(engine.mem_names(), vec!["specs"]);

    // --- Out of band, while the "server" runs: install a schema
    // and register a mem pinned to it. ---
    let manifest = r#"name: authored
version: 0.1.0
description: an out-of-band installed schema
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
    write_schema_files_with_default_type(
        &root.join(".memstead").join("schemas"),
        "authored@0.1.0",
        manifest,
        &["doc"],
    );
    let mem_b = root.join("mem-b");
    std::fs::create_dir_all(&mem_b).unwrap();
    save(vec![
        mount("specs", &mem_a, "default", semver::Version::new(1, 0, 0)),
        mount("notes", &mem_b, "authored", semver::Version::new(0, 1, 0)),
    ]);

    // Since 2026-09-02 membership follows reload-before-operation: the
    // first operation would reconcile the roster on its own. The refresh
    // verb runs the same reconciliation, forced, and reports it.
    let (actor, client) = cli_actor();
    let mut pre = crate::engine::test_helpers::empty_create_args("notes", "Too Early");
    pre.entity_type = "doc".to_string();
    pre.sections = indexmap::IndexMap::from_iter([("body".to_string(), "body".to_string())]);

    // --- Full refresh: both become usable, warm. ---
    let report = engine.full_refresh();
    assert_eq!(report.schemas_added, vec!["authored@0.1.0".to_string()]);
    assert_eq!(report.mems_mounted, vec!["notes".to_string()]);
    assert!(report.schema_removals_skipped.is_empty(), "{report:?}");
    assert!(report.mems_unmounted.is_empty(), "{report:?}");
    assert!(report.failures.is_empty(), "{report:?}");
    engine
        .create_entity(pre, actor, Some(&client), None)
        .expect("newly mounted mem accepts writes after the refresh");

    // --- Removals do NOT take effect: drop `specs` from the
    // manifest and delete the schema package from its source. ---
    std::fs::remove_dir_all(
        root.join(".memstead")
            .join("schemas")
            .join("authored@0.1.0"),
    )
    .unwrap();
    save(vec![mount(
        "notes",
        &mem_b,
        "authored",
        semver::Version::new(0, 1, 0),
    )]);
    let report = engine.full_refresh();
    // Removals APPLY since 2026-09-02: the mem leaves the roster and is
    // no longer served; the schema removal stays skipped.
    assert_eq!(report.mems_unmounted, vec!["specs".to_string()]);
    assert_eq!(engine.mem_names(), vec!["notes"]);
    assert_eq!(
        report.schema_removals_skipped,
        vec!["authored@0.1.0".to_string()]
    );
    assert!(report.schemas_added.is_empty());
    assert!(report.mems_mounted.is_empty());
    // The unregistered mem is gone: a write naming it refuses with the
    // typed code; the removed schema version still resolves for its mem.
    let gone = engine
        .create_entity(
            crate::engine::test_helpers::empty_create_args("specs", "Still Here"),
            actor,
            Some(&client),
            None,
        )
        .expect_err("an unmounted mem refuses writes");
    assert_eq!(gone.code(), "MEM_UNMOUNTED", "{gone:?}");
    let mut into_notes =
        crate::engine::test_helpers::empty_create_args("notes", "Still Resolvable");
    into_notes.entity_type = "doc".to_string();
    into_notes.sections = indexmap::IndexMap::from_iter([("body".to_string(), "body".to_string())]);
    engine
        .create_entity(into_notes, actor, Some(&client), None)
        .expect("removed-from-source schema stays resolvable");

    // --- Per-item failure: a manifest mount whose path is a FILE
    // fails alone; the rest of the refresh proceeds. ---
    let broken = root.join("broken-mem");
    std::fs::write(&broken, b"not a directory").unwrap();
    save(vec![
        mount("notes", &mem_b, "authored", semver::Version::new(0, 1, 0)),
        mount("broken", &broken, "default", semver::Version::new(1, 0, 0)),
    ]);
    let report = engine.full_refresh();
    assert!(
        report.mems_quarantined.contains(&"broken".to_string()),
        "a mount that cannot attach is quarantined per-item, as boot would: {report:?}"
    );
    assert!(engine.quarantine_reason("broken").is_some());
    assert!(
        !report.mems_mounted.contains(&"broken".to_string()),
        "a failed mount never surfaces as newly available"
    );
    assert!(
        engine
            .get_entity(&crate::EntityId::new("broken", "anything"))
            .is_none()
            && engine.mem_names().contains(&"notes"),
        "other mounts unaffected"
    );
}

#[test]
fn from_workspace_root_propagates_mem_management_settings() {
    // workspace.toml carries [mem_management] rules; the file
    // adapter parses them into Workspace.settings; from_workspace_root
    // calls Engine::set_settings so the engine surface reflects them.
    // End-to-end check that the carriers, parser, and plumbing connect.
    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().join("mem");
    std::fs::create_dir_all(&mem_dir).unwrap();

    let memstead = tmp.path().join(".memstead");
    std::fs::create_dir_all(&memstead).unwrap();
    std::fs::write(
        memstead.join("workspace.toml"),
        r#"format = "memstead-git-branch-2"

[persistence_adapter]
name = "file-two-layer"

[[mem_management.create]]
pattern = "exec-*"
schemas = ["default@1.0.0"]

[[mem_management.delete]]
pattern = "exec-*"
"#,
    )
    .unwrap();
    use crate::workspace_store::WorkspaceStoreAdapter;
    let store = crate::FileWorkspaceStore::new();
    store
        .save_state(
            tmp.path(),
            &crate::workspace::Workspace {
                mounts: vec![folder_mount("specs", mem_dir)],
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();

    let engine = Engine::from_workspace_root(tmp.path()).unwrap();
    let s = engine.settings();
    assert_eq!(s.mem_create_rules.len(), 1);
    assert_eq!(s.mem_create_rules[0].pattern, "exec-*");
    assert_eq!(
        s.mem_create_rules[0].schemas,
        vec!["default@1.0.0".to_string()]
    );
    assert_eq!(s.mem_delete_rules.len(), 1);
    assert_eq!(s.mem_delete_rules[0].pattern, "exec-*");
}

/// Deliberate replacement of the historical wholesale-abort test
/// (`from_mounts_rejects_unknown_schema_pin_with_typed_error`):
/// an unresolvable pin no longer fails the
/// workspace — the mem is QUARANTINED with the same typed
/// `SCHEMA_NOT_FOUND` reason (nothing is weakened, the blast
/// radius shrinks), operations naming it refuse `MEM_QUARANTINED`,
/// and the roster surfaces on health.
#[test]
fn from_mounts_quarantines_unknown_schema_pin() {
    let tmp = TempDir::new().unwrap();
    let writer = FilesystemBackend::new(tmp.path().to_path_buf());
    let mount = Mount {
        mem: "specs".to_string(),
        schema: Some(SchemaRef::new(
            "totally-not-a-schema",
            semver::Version::new(1, 0, 0),
        )),
        storage: MountStorage::Folder {
            path: tmp.path().to_path_buf(),
        },
        capability: MountCapability::Write,
        lifecycle: MountLifecycle::Eager,
        cross_linkable: true,
        migration_target: None,
        check: None,
    };
    let engine = Engine::from_mounts(vec![(mount, Box::new(writer) as Box<dyn MemBackend>)])
        .expect("a broken mem quarantines, never fails the workspace");

    let roster = engine.quarantined_mems();
    assert_eq!(roster.len(), 1);
    assert_eq!(roster[0].mount.mem, "specs");
    assert_eq!(roster[0].reason_code, "SCHEMA_NOT_FOUND");
    assert!(
        roster[0].reason_message.contains("totally-not-a-schema"),
        "reason carries the failing pin: {}",
        roster[0].reason_message
    );
    // The mem serves nothing: it is not on the mount roster …
    assert!(engine.mounts().iter().all(|m| m.mem != "specs"));
    // … and lookups refuse with the typed quarantine code, not
    // UNKNOWN_MEM.
    let err = engine.unknown_mem_error("specs");
    assert_eq!(err.code(), "MEM_QUARANTINED");
    assert!(
        err.to_string().contains("SCHEMA_NOT_FOUND"),
        "quarantine refusal carries the underlying reason: {err}"
    );
    // Health carries the roster without an include gate.
    let health = engine.health();
    assert_eq!(health.quarantined.len(), 1);
    assert_eq!(health.quarantined[0].reason_code, "SCHEMA_NOT_FOUND");
}

/// Quarantine → repair →
/// reload returns the mem to service in the same engine instance;
/// the roster entry disappears. The repair here is the same
/// value-level config-pin rewrite `memstead mem set-schema`
/// performs below boot.
#[test]
fn reload_returns_repaired_mem_from_quarantine() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().to_path_buf();
    std::fs::create_dir_all(dir.join(".memstead")).unwrap();
    let config_path = dir.join(".memstead").join("config.json");
    std::fs::write(&config_path, r#"{ "schema": "ghost@1.0.0" }"#).unwrap();
    let writer = FilesystemBackend::new(dir.clone());
    let mount = Mount {
        mem: "specs".to_string(),
        schema: None,
        storage: MountStorage::Folder { path: dir },
        capability: MountCapability::Write,
        lifecycle: MountLifecycle::Eager,
        cross_linkable: true,
        migration_target: None,
        check: None,
    };
    let mut engine =
        Engine::from_mounts(vec![(mount, Box::new(writer) as Box<dyn MemBackend>)]).unwrap();
    assert_eq!(engine.quarantined_mems().len(), 1);
    // Un-repaired reload keeps the quarantine (refreshed reason,
    // typed refusal).
    let err = engine.reload_one_mem("specs").unwrap_err();
    assert_eq!(err.code(), "MEM_QUARANTINED");
    assert_eq!(engine.quarantined_mems().len(), 1);

    // Repair: repin the config to a resolvable schema (what
    // `mem set-schema` does below boot), then reload.
    std::fs::write(&config_path, r#"{ "schema": "default@1.0.0" }"#).unwrap();
    engine
        .reload_one_mem("specs")
        .expect("repaired mem re-attaches on reload");
    assert!(
        engine.quarantined_mems().is_empty(),
        "roster entry disappears after re-attach"
    );
    // …and the mem serves again in the same process.
    let mut sections = indexmap::IndexMap::new();
    sections.insert("identity".to_string(), "back".to_string());
    sections.insert("purpose".to_string(), "post-repair service".to_string());
    engine
        .create_entity_with_ctx(
            crate::engine::CreateEntityArgs {
                anchors: Vec::new(),
                mem: "specs".to_string(),
                title: "Back".to_string(),
                entity_type: "spec".to_string(),
                sections,
                metadata: indexmap::IndexMap::new(),
                relations: Vec::new(),
                dry_run: false,
            },
            &crate::vcs::CommitContext::internal(),
        )
        .expect("reattached mem serves writes");
}

/// Complement: a healthy mem
/// whose entity body wiki-links INTO a quarantined mem loads
/// normally — the link degrades like any dangling cross-mem link
/// (stub target), no cascade failure.
#[test]
fn cross_mem_link_into_quarantined_mem_degrades_without_cascade() {
    let tmp = TempDir::new().unwrap();
    let healthy_dir = tmp.path().join("healthy");
    std::fs::create_dir_all(&healthy_dir).unwrap();
    std::fs::write(
        healthy_dir.join("linker.md"),
        "---\ntype: spec\ncreated_date: 2026-01-01\nlast_modified: 2026-01-01\n---\n\
             # Linker\n\n## Identity\n\nsee [[badpin:target]] for detail.\n",
    )
    .unwrap();
    let badpin_dir = tmp.path().join("badpin");
    std::fs::create_dir_all(&badpin_dir).unwrap();
    let mount = |mem: &str, dir: std::path::PathBuf, pin: &str| {
        (
            Mount {
                mem: mem.to_string(),
                schema: Some(SchemaRef::new(pin, semver::Version::new(1, 0, 0))),
                storage: MountStorage::Folder { path: dir.clone() },
                capability: MountCapability::Write,
                lifecycle: MountLifecycle::Eager,
                cross_linkable: true,
                migration_target: None,
                check: None,
            },
            Box::new(FilesystemBackend::new(dir)) as Box<dyn MemBackend>,
        )
    };
    let engine = Engine::from_mounts(vec![
        mount("healthy", healthy_dir, "default"),
        mount("badpin", badpin_dir, "ghost"),
    ])
    .expect("boot survives the cross-mem link into the quarantined mem");
    assert_eq!(engine.quarantined_mems().len(), 1);
    // The linking entity loaded; its target degrades to a stub /
    // dangling link — no cascade, no partial-truth serving of the
    // quarantined mem.
    let linker = engine
        .get_entity(&crate::EntityId::new("healthy", "linker"))
        .expect("linking entity loads");
    assert_eq!(linker.entity_type, "spec");
    assert!(
        engine
            .get_entity(&crate::EntityId::new("badpin", "target"))
            .is_none_or(|e| e.stub),
        "the quarantined-side target is at most a stub, never real data"
    );
}

/// Complement: a workspace where
/// one mem pins an authored schema still on the retired
/// `propagating_relationships` key boots — that mem quarantines
/// with the rename error as its reason (never workspace-fatal),
/// while healthy mems load and serve.
#[test]
fn old_key_authored_schema_quarantines_pinning_mem_never_workspace() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    // Workspace marker + two folder mems.
    std::fs::create_dir_all(root.join(".memstead").join("state")).unwrap();
    std::fs::write(
        root.join(".memstead").join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    for m in ["healthy", "oldkey"] {
        std::fs::create_dir_all(root.join(m)).unwrap();
    }
    std::fs::write(
            root.join(".memstead").join("state").join("mounts.json"),
            r#"{ "format": "memstead-mounts-3", "mounts": [
                { "mem": "healthy", "schema": "default@1.1.0", "storage": { "type": "folder", "path": "healthy" }, "capability": "write", "lifecycle": "eager", "cross_linkable": true },
                { "mem": "oldkey", "schema": "fieldschema@0.1.0", "storage": { "type": "folder", "path": "oldkey" }, "capability": "write", "lifecycle": "eager", "cross_linkable": true }
            ] }"#,
        )
        .unwrap();
    // The authored package, still on the retired key.
    let pkg = root
        .join(".memstead")
        .join("schemas")
        .join("fieldschema@0.1.0");
    std::fs::create_dir_all(pkg.join("types")).unwrap();
    std::fs::write(
            pkg.join("schema.yaml"),
            "name: fieldschema\nversion: 0.1.0\ndescription: field schema\nwhen_to_use: tests\ntypes:\n  - thing\nrelationships:\n  mode: strict\n  definitions:\n    - name: PART_OF\n      description: h\n      default_weight: 1.0\n      acyclic: true\n    - name: _default\n      description: f\n      default_weight: 1.0\ncommunity:\n  resolution: 1.0\n  seed: 42\n",
        )
        .unwrap();
    std::fs::write(
            pkg.join("types").join("thing.yaml"),
            "name: thing\ndescription: t\nwhen_to_use: h\nsections:\n  - key: body\n    heading: Body\n    required: true\n    search_weight: 10.0\n    catch_all: true\n    write_rules: []\nmetadata_fields: []\ntitle_weight: 100.0\ntext_fields:\n  - body\nhierarchy_relationship: PART_OF\npropagating_relationships: []\nupdatable_fields:\n  - title\nhealth_required_fields: []\nstaleness_threshold_days: 90\nwrite_rules: []\n",
        )
        .unwrap();

    let engine = Engine::from_workspace_root(root)
        .expect("the old-key schema quarantines its mem, never the workspace");
    assert!(engine.mounts().iter().any(|m| m.mem == "healthy"));
    let q = engine
        .quarantine_reason("oldkey")
        .expect("oldkey mem is quarantined");
    assert_eq!(q.reason_code, "SCHEMA_LOAD_FAILED");
    assert!(
        q.reason_message.contains("no_self_loop_relationships"),
        "quarantine reason is the rename error naming the new key: {}",
        q.reason_message
    );
}

/// A mem pinned to the new
/// ingest@0.3.0 reports its edge-less entry entities as leaf
/// population, zero false orphans; the prior version (0.2.0) is
/// unchanged — the same entity still counts as an orphan there.
#[test]
fn ingest_0_3_entries_are_leaves_prior_version_unchanged() {
    let entry_md = "---\ntype: coverage_gap\ncreated_date: 2026-01-01\nlast_modified: 2026-01-01\nstatus: open\n---\n# Gap\n\n## Area\n\nan uncovered area.\n";
    let boot = |pin: &str| {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().to_path_buf();
        std::fs::create_dir_all(dir.join(".memstead")).unwrap();
        std::fs::write(
            dir.join(".memstead").join("config.json"),
            format!("{{ \"schema\": \"{pin}\" }}"),
        )
        .unwrap();
        std::fs::write(dir.join("gap.md"), entry_md).unwrap();
        let writer = FilesystemBackend::new(dir.clone());
        let mount = Mount {
            mem: "proc".to_string(),
            schema: None,
            storage: MountStorage::Folder { path: dir },
            capability: MountCapability::Write,
            lifecycle: MountLifecycle::Eager,
            cross_linkable: true,
            migration_target: None,
            check: None,
        };
        let engine =
            Engine::from_mounts(vec![(mount, Box::new(writer) as Box<dyn MemBackend>)]).unwrap();
        (engine.health(), tmp)
    };

    let (health_new, _t1) = boot("ingest@0.3.0");
    assert_eq!(
        health_new.orphan_count, 0,
        "0.3.0 entry types are leaves — zero false orphans"
    );
    assert_eq!(
        health_new
            .leaf_entities_by_type
            .get("ingest@0.3.0:coverage_gap"),
        Some(&1),
        "the population stays visible: {:?}",
        health_new.leaf_entities_by_type
    );

    let (health_old, _t2) = boot("ingest@0.2.0");
    assert_eq!(
        health_old.orphan_count, 1,
        "the prior version's behaviour is unchanged"
    );
    assert!(health_old.leaf_entities_by_type.is_empty());
}

/// A workspace mixing one broken mem with healthy siblings boots,
/// serves the healthy mems fully, and refuses typed on the
/// quarantined one, so one bad pin can no longer hold every
/// healthy sibling hostage. Drives the pin-failure
/// and missing-pin variants in one fixture.
#[test]
fn broken_mem_quarantines_while_healthy_siblings_serve() {
    let tmp = TempDir::new().unwrap();
    let make_mount = |mem: &str, pin: Option<SchemaRef>| {
        let dir = tmp.path().join(mem);
        std::fs::create_dir_all(&dir).unwrap();
        let writer = FilesystemBackend::new(dir.clone());
        (
            Mount {
                mem: mem.to_string(),
                schema: pin,
                storage: MountStorage::Folder { path: dir },
                capability: MountCapability::Write,
                lifecycle: MountLifecycle::Eager,
                cross_linkable: true,
                migration_target: None,
                check: None,
            },
            Box::new(writer) as Box<dyn MemBackend>,
        )
    };
    let healthy = make_mount(
        "healthy",
        Some(SchemaRef::new("default", semver::Version::new(1, 0, 0))),
    );
    let bad_pin = make_mount(
        "badpin",
        Some(SchemaRef::new("ghost", semver::Version::new(1, 0, 0))),
    );
    let missing_pin = make_mount("nopin", None);
    // Backend-failure variant: the mount's storage path is a FILE,
    // so the backend's entity walk fails at read time.
    let bad_io_path = tmp.path().join("badio");
    std::fs::write(&bad_io_path, "not a directory").unwrap();
    let bad_io = (
        Mount {
            mem: "badio".to_string(),
            schema: Some(SchemaRef::new("default", semver::Version::new(1, 0, 0))),
            storage: MountStorage::Folder {
                path: bad_io_path.clone(),
            },
            capability: MountCapability::Write,
            lifecycle: MountLifecycle::Eager,
            cross_linkable: true,
            migration_target: None,
            check: None,
        },
        Box::new(FilesystemBackend::new(bad_io_path)) as Box<dyn MemBackend>,
    );
    let mut engine = Engine::from_mounts(vec![healthy, bad_pin, missing_pin, bad_io])
        .expect("mixed workspace boots");

    // Roster: both broken mems, each with its own typed reason.
    let codes: std::collections::HashMap<String, String> = engine
        .quarantined_mems()
        .iter()
        .map(|q| (q.mount.mem.clone(), q.reason_code.clone()))
        .collect();
    assert_eq!(
        codes.get("badpin").map(String::as_str),
        Some("SCHEMA_NOT_FOUND")
    );
    assert_eq!(
        codes.get("nopin").map(String::as_str),
        Some("MEM_CONFIG_INCOMPLETE")
    );
    assert!(
        codes.contains_key("badio"),
        "backend read failure quarantines too: {codes:?}"
    );

    // The healthy mem is fully writable.
    let mut sections = indexmap::IndexMap::new();
    sections.insert("identity".to_string(), "alive".to_string());
    sections.insert("purpose".to_string(), "proof of service".to_string());
    let created = engine
        .create_entity_with_ctx(
            crate::engine::CreateEntityArgs {
                anchors: Vec::new(),
                mem: "healthy".to_string(),
                title: "Alive".to_string(),
                entity_type: "spec".to_string(),
                sections,
                metadata: indexmap::IndexMap::new(),
                relations: Vec::new(),
                dry_run: false,
            },
            &crate::vcs::CommitContext::internal(),
        )
        .expect("healthy mem serves writes");
    assert_eq!(created.id.to_string(), "healthy--alive");

    // Writes against a quarantined mem refuse with the typed code.
    let mut sections = indexmap::IndexMap::new();
    sections.insert("identity".to_string(), "x".to_string());
    let err = engine
        .create_entity_with_ctx(
            crate::engine::CreateEntityArgs {
                anchors: Vec::new(),
                mem: "badpin".to_string(),
                title: "Nope".to_string(),
                entity_type: "spec".to_string(),
                sections,
                metadata: indexmap::IndexMap::new(),
                relations: Vec::new(),
                dry_run: false,
            },
            &crate::vcs::CommitContext::internal(),
        )
        .unwrap_err();
    assert_eq!(err.code(), "MEM_QUARANTINED");
}

/// Schema-pin authority: the mem's own per-mem config is the
/// authoritative settled pin. Here the config pins a resolvable
/// schema (`software@0.1.0`) while the workspace mount expects an
/// unresolvable one — boot succeeds (proving the config pin won,
/// not the mount's) and surfaces a `SchemaPinMismatch` warning
/// naming both pins.
#[test]
fn mem_config_schema_is_authoritative_over_mount_pin() {
    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().to_path_buf();
    std::fs::create_dir_all(mem_dir.join(".memstead")).unwrap();
    std::fs::write(
        mem_dir.join(".memstead").join("config.json"),
        r#"{"schema":"software@0.1.0"}"#,
    )
    .unwrap();
    let writer = FilesystemBackend::new(mem_dir.clone());
    let mount = Mount {
        mem: "specs".to_string(),
        schema: Some(SchemaRef::new(
            "totally-not-a-schema",
            semver::Version::new(9, 9, 9),
        )),
        storage: MountStorage::Folder { path: mem_dir },
        capability: MountCapability::Write,
        lifecycle: MountLifecycle::Eager,
        cross_linkable: true,
        migration_target: None,
        check: None,
    };
    let engine = Engine::from_mounts(vec![(
            mount,
            Box::new(writer) as Box<dyn MemBackend>,
        )])
        .expect("config pin software@0.1.0 is authoritative — boot must resolve it despite the unresolvable mount pin");

    let mismatch = engine
        .load_warnings()
        .iter()
        .find_map(|w| match w {
            WarningHint::SchemaPinMismatch {
                mem,
                config_pin,
                mount_pin,
            } => Some((mem.clone(), config_pin.clone(), mount_pin.clone())),
            _ => None,
        })
        .expect("SchemaPinMismatch warning must surface naming both pins");
    assert_eq!(mismatch.0, "specs");
    assert_eq!(mismatch.1, "software@0.1.0");
    assert_eq!(mismatch.2, "totally-not-a-schema@9.9.9");
}

#[test]
fn from_workspace_root_quarantines_git_branch_mount_without_factory() {
    let tmp = TempDir::new().unwrap();
    let memstead = tmp.path().join(".memstead");
    std::fs::create_dir_all(&memstead).unwrap();
    std::fs::write(
        memstead.join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    // Hand-craft a state/mounts.json carrying a git-branch mount —
    // the folder boot path can't instantiate that backend.
    let state_dir = memstead.join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::write(
            state_dir.join("mounts.json"),
            r#"{
                "format": "memstead-mounts-3",
                "mounts": [
                    {
                        "mem": "specs",
                        "schema": "default@1.0.0",
                        "storage": { "type": "git-branch", "gitdir": "/tmp/x.git", "branch": "specs" },
                        "capability": "write",
                        "lifecycle": "eager",
                        "cross_linkable": true
                    }
                ]
            }"#,
        )
        .unwrap();
    // Deliberate replacement of the historical wholesale-abort
    // assertion: an engine without the git-branch factory meeting a
    // git-branch mount QUARANTINES that mem (typed
    // UNSUPPORTED_WORKSPACE_SHAPE reason) instead of refusing the
    // whole workspace — the judgment is unchanged, the blast
    // radius shrinks to the one mount the folder boot path cannot
    // serve.
    let engine = Engine::from_workspace_root(tmp.path())
        .expect("folder boot quarantines the git-branch mount, never fails the workspace");
    let roster = engine.quarantined_mems();
    assert_eq!(roster.len(), 1);
    assert_eq!(roster[0].mount.mem, "specs");
    assert_eq!(roster[0].reason_code, "UNSUPPORTED_WORKSPACE_SHAPE");
    assert_eq!(engine.unknown_mem_error("specs").code(), "MEM_QUARANTINED");
}

#[test]
fn from_workspace_root_roots_standalone_folder_mem() {
    // Standalone collapse: a bare folder mem — `.memstead/config.json`
    // pinning a schema, no `workspace.toml` — boots as a one-mount
    // workspace instead of refusing with NotInitialised.
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join(".memstead")).unwrap();
    std::fs::write(
        root.join(".memstead").join("config.json"),
        r#"{"schema":"default@1.0.0"}"#,
    )
    .unwrap();
    // A collapsed single-mem folder keeps its `.md` files at the root.
    std::fs::write(
        root.join("hello.md"),
        "---\ntype: spec\n---\n# Hello\n\n## Identity\n\nStandalone body.\n",
    )
    .unwrap();

    let engine = Engine::from_workspace_root(root)
        .expect("a bare folder mem must root as a one-mount workspace");
    assert_eq!(engine.status().mem_count, 1, "exactly one mount");
    assert!(
        engine.status().entity_count >= 1,
        "the standalone mem's entity must load"
    );
}

#[test]
fn booting_a_workspace_writes_nothing_into_it() {
    // A read is a read. Booting an engine over a workspace must not
    // touch a single byte of it: not the config, not the mount state,
    // and not the authoring meta-schemas, which used to be republished
    // on every boot and so stamped a newer binary's copy over whatever
    // was on disk. That made a read-only mount, an installed
    // third-party mem, and a sealed corpus impossible to read without
    // modifying. The meta-schemas now publish from the schema-authoring
    // commands instead. This test fails if any boot-time write returns.
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join(".memstead").join("meta-schemas")).unwrap();
    std::fs::write(
        root.join(".memstead").join("config.json"),
        r#"{"schema":"default@1.0.0"}"#,
    )
    .unwrap();
    // A deliberately stale meta-schema: byte-different from the embedded
    // one, so a returning republish overwrites it and the test sees it.
    let stale = root
        .join(".memstead")
        .join("meta-schemas")
        .join("type-definition.schema.json");
    std::fs::write(&stale, "{\"title\":\"stale, from an older binary\"}").unwrap();
    std::fs::write(
        root.join("hello.md"),
        "---\ntype: spec\n---\n# Hello\n\n## Identity\n\nStandalone body.\n",
    )
    .unwrap();

    fn snapshot(dir: &Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
        let mut out = std::collections::BTreeMap::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else if let Ok(bytes) = std::fs::read(&p) {
                    out.insert(p, bytes);
                }
            }
        }
        out
    }

    let before = snapshot(root);
    let engine = Engine::from_workspace_root(root).expect("the fixture must boot");
    assert_eq!(engine.status().mem_count, 1, "fixture sanity: one mount");
    let after = snapshot(root);

    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>(),
        "boot created or removed a file in the workspace it read"
    );
    for (path, bytes) in &before {
        assert_eq!(
            bytes,
            after.get(path).unwrap(),
            "boot rewrote {} in the workspace it read",
            path.display()
        );
    }
}

#[test]
fn from_workspace_root_still_rejects_truly_empty_dir() {
    // Refusal complement: a directory with neither `workspace.toml` nor a
    // `.memstead/config.json` is not a mem — it still refuses, so the
    // standalone path never masks a genuinely uninitialised directory.
    let tmp = TempDir::new().unwrap();
    let err = Engine::from_workspace_root(tmp.path()).unwrap_err();
    assert!(
        matches!(err, crate::BootError::NotInitialised(_)),
        "got {err:?}"
    );
}

/// A workspace whose installed schema violates the heading
/// round-trip rule still boots and serves reads; the violation
/// surfaces as a `SCHEMA_HEADING_ROUNDTRIP_VIOLATION` load warning
/// (merged into health), never as a boot failure — refusing at
/// boot would brick every workspace that installed such a schema
/// before the install gate existed.
#[test]
fn boot_keeps_loading_violating_schema_and_surfaces_health_finding() {
    let tmp = TempDir::new().unwrap();
    let schemas_dir = tmp.path().join("schemas");
    let pkg = schemas_dir.join("debate");
    std::fs::create_dir_all(pkg.join("types")).unwrap();
    std::fs::write(
        pkg.join("schema.yaml"),
        r#"name: debate
version: 0.1.0
description: sealed-violator fixture
when_to_use: tests
types:
  - question
relationships:
  mode: strict
  definitions:
    - name: PART_OF
      description: hier
      default_weight: 3.0
    - name: _default
      description: fallback
      default_weight: 1.0
community:
  resolution: 1.0
  seed: 42
"#,
    )
    .unwrap();
    std::fs::write(
        pkg.join("types").join("question.yaml"),
        r#"name: question
description: t
when_to_use: tests
sections:
  - key: answers
    heading: Answers argued
    required: true
    search_weight: 10.0
    write_rules: []
  - key: notes
    heading: Notes
    required: false
    search_weight: 3.0
    catch_all: true
    write_rules: []
metadata_fields: []
title_weight: 100.0
text_fields:
  - answers
  - notes
hierarchy_relationship: PART_OF
no_self_loop_relationships: []
updatable_fields:
  - title
  - answers
  - notes
health_required_fields:
  - answers
staleness_threshold_days: 90
write_rules: []
"#,
    )
    .unwrap();

    let mem_dir = tmp.path().join("mem");
    std::fs::create_dir_all(&mem_dir).unwrap();
    std::fs::write(
        mem_dir.join("q.md"),
        "---\ntype: question\n---\n# Q\n\n## Answers argued\n\nTwo answers.\n",
    )
    .unwrap();

    let writer = FilesystemBackend::new(mem_dir.clone());
    let mount = Mount {
        mem: "debate-mem".to_string(),
        schema: Some(SchemaRef::new("debate", semver::Version::new(0, 1, 0))),
        storage: MountStorage::Folder { path: mem_dir },
        capability: MountCapability::Write,
        lifecycle: MountLifecycle::Eager,
        cross_linkable: true,
        migration_target: None,
        check: None,
    };
    let engine = Engine::from_mounts_with_schemas_dir(
        vec![(mount, Box::new(writer) as Box<dyn MemBackend>)],
        Some(&schemas_dir),
    )
    .expect("a violating sealed schema must keep loading, never refuse boot");

    // Reads still serve.
    assert!(
        engine.status().entity_count >= 1,
        "entities load despite the schema violation"
    );

    // The violation is a health finding with the full tuple.
    let hits: Vec<_> = engine
        .load_warnings()
        .iter()
        .filter_map(|w| match w {
            WarningHint::SchemaHeadingRoundtripViolation {
                mem,
                schema_ref,
                violations,
            } => Some((mem.clone(), schema_ref.clone(), violations.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "exactly one schema-level finding; all warnings = {:?}",
        engine.load_warnings()
    );
    let (mem, schema_ref, violations) = &hits[0];
    assert_eq!(mem, "debate-mem");
    assert_eq!(schema_ref, "debate@0.1.0");
    assert_eq!(violations.len(), 1);
    assert_eq!(violations[0].type_name, "question");
    assert_eq!(violations[0].key, "answers");
    assert_eq!(violations[0].heading, "Answers argued");
    assert_eq!(violations[0].derived_key, "answers_argued");
}

/// The other half of "still serves reads AND writes": a mem pinned
/// to a sealed heading-round-trip-violating schema accepts writes.
/// The update commits (refusal complement: it is NOT refused), the
/// schema-level health finding persists after the write, and the
/// write-path `SECTION_HEADING_DIVERGENCE` warning fires where its
/// condition holds (the file carries a heading that derives to the
/// written key while the schema declares a different heading text).
#[test]
fn sealed_violator_mem_still_serves_writes() {
    // Same fixture as the read test above.
    let tmp = TempDir::new().unwrap();
    let schemas_dir = tmp.path().join("schemas");
    let pkg = schemas_dir.join("debate");
    std::fs::create_dir_all(pkg.join("types")).unwrap();
    std::fs::write(
        pkg.join("schema.yaml"),
        r#"name: debate
version: 0.1.0
description: sealed-violator fixture
when_to_use: tests
types:
  - question
relationships:
  mode: strict
  definitions:
    - name: PART_OF
      description: hier
      default_weight: 3.0
    - name: _default
      description: fallback
      default_weight: 1.0
community:
  resolution: 1.0
  seed: 42
"#,
    )
    .unwrap();
    std::fs::write(
        pkg.join("types").join("question.yaml"),
        r#"name: question
description: t
when_to_use: tests
sections:
  - key: answers
    heading: Answers argued
    required: true
    search_weight: 10.0
    write_rules: []
  - key: notes
    heading: Notes
    required: false
    search_weight: 3.0
    catch_all: true
    write_rules: []
metadata_fields: []
title_weight: 100.0
text_fields:
  - answers
  - notes
hierarchy_relationship: PART_OF
no_self_loop_relationships: []
updatable_fields:
  - title
  - answers
  - notes
health_required_fields:
  - answers
staleness_threshold_days: 90
write_rules: []
"#,
    )
    .unwrap();

    let mem_dir = tmp.path().join("mem");
    std::fs::create_dir_all(&mem_dir).unwrap();
    // The file's own heading "Answers" derives to the key
    // `answers`, differing from the schema's declared
    // "Answers argued" — the divergence-warning condition.
    std::fs::write(
        mem_dir.join("q.md"),
        "---\ntype: question\n---\n# Q\n\n## Answers\n\nTwo answers.\n",
    )
    .unwrap();

    let writer = FilesystemBackend::new(mem_dir.clone());
    let mount = Mount {
        mem: "debate-mem".to_string(),
        schema: Some(SchemaRef::new("debate", semver::Version::new(0, 1, 0))),
        storage: MountStorage::Folder { path: mem_dir },
        capability: MountCapability::Write,
        lifecycle: MountLifecycle::Eager,
        cross_linkable: true,
        migration_target: None,
        check: None,
    };
    let mut engine = Engine::from_mounts_with_schemas_dir(
        vec![(mount, Box::new(writer) as Box<dyn MemBackend>)],
        Some(&schemas_dir),
    )
    .expect("a violating sealed schema must keep loading");

    let id = crate::EntityId::new("debate-mem", "q");
    let hash = engine.get_entity(&id).unwrap().content_hash.clone();
    let mut sections = indexmap::IndexMap::new();
    sections.insert("answers".to_string(), "Updated answers body.".to_string());
    let outcome = engine
        .update_entity(
            crate::engine::UpdateEntityArgs {
                anchors: Vec::new(),
                anchors_unset: Vec::new(),
                id: id.clone(),
                expected_hash: crate::ExpectedHash::Current(hash),
                sections,
                append_sections: indexmap::IndexMap::new(),
                patch_sections: indexmap::IndexMap::new(),
                sections_unset: Vec::new(),
                metadata: indexmap::IndexMap::new(),
                metadata_unset: Vec::new(),
                declare_relations: Vec::new(),
                dry_run: false,
                relations_unset: Vec::new(),
            },
            crate::vcs::Actor::Cli,
            None,
            None,
        )
        .expect("a write against a sealed-violator mem must NOT be refused");
    assert!(!outcome.write_id.is_empty(), "the write commits");
    assert!(
        outcome
            .warnings
            .iter()
            .any(|w| w.code() == "SECTION_HEADING_DIVERGENCE"),
        "the write-path divergence warning fires where its condition holds: {:?}",
        outcome.warnings
    );

    // The schema-level finding persists after the write.
    assert!(
        engine.load_warnings().iter().any(|w| matches!(
            w,
            WarningHint::SchemaHeadingRoundtripViolation { mem, .. } if mem == "debate-mem"
        )),
        "the health finding persists across writes"
    );
    // The written content is durably on disk and survives the
    // reparse — under the catch-all, because the violating schema's
    // declared heading cannot round-trip to the written key. That
    // fork is exactly what the divergence warning announced (and
    // what the persisting health finding tells the operator to fix
    // at the schema); the "serves writes" guarantee is that the
    // write lands and nothing refuses, not that a broken schema
    // routes content correctly.
    let entity = engine.get_entity(&id).unwrap();
    assert!(
        entity
            .sections
            .values()
            .any(|s| s.contains("Updated answers body.")),
        "written content survives the round-trip (in the catch-all): {:?}",
        entity.sections
    );
}

/// A search `mem` filter naming no visible mem refuses typed
/// `UNKNOWN_MEM` — matching every other mem-naming surface — while a
/// quarantined mem keeps its established typed refusal and a VALID
/// mem with no matches still returns success with 0 hits. Absence of
/// mem and absence of matches are never the same answer.
#[test]
fn search_mem_filter_gates_against_visible_roster() {
    use crate::vcs::Actor;
    use crate::workspace_store::WorkspaceStoreAdapter;
    use indexmap::IndexMap;

    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().join("mem");
    std::fs::create_dir_all(mem_dir.join(".memstead")).unwrap();
    std::fs::write(
        mem_dir.join(".memstead").join("config.json"),
        r#"{"format":1,"schema":"default@1.0.0","version":"1.0.0"}"#,
    )
    .unwrap();
    let memstead = tmp.path().join(".memstead");
    std::fs::create_dir_all(&memstead).unwrap();
    std::fs::write(
        memstead.join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    crate::FileWorkspaceStore::new()
        .save_state(
            tmp.path(),
            &crate::workspace::Workspace {
                mounts: vec![folder_mount("specs", mem_dir.clone())],
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();
    let mut engine = Engine::from_workspace_root(tmp.path()).unwrap();
    let mut sections = IndexMap::new();
    sections.insert(
        "identity".to_string(),
        "Zebra searching fixture.".to_string(),
    );
    sections.insert("purpose".to_string(), "Search gate test.".to_string());
    engine
        .create_entity(
            crate::CreateEntityArgs {
                mem: "specs".to_string(),
                title: "Zebra".to_string(),
                entity_type: "spec".to_string(),
                sections,
                metadata: IndexMap::new(),
                relations: Vec::new(),
                anchors: Vec::new(),
                dry_run: false,
            },
            Actor::Agent,
            None,
            None,
        )
        .unwrap();

    let scope = |mem: Option<&str>, term: &str| crate::ops::SearchScope {
        query: Some(crate::ops::Query {
            any: vec![term.to_string()],
            ..Default::default()
        }),
        mem: mem.map(str::to_string),
        ..Default::default()
    };

    // Nonexistent mem → typed UNKNOWN_MEM, never success-with-0-hits.
    let err = engine
        .search(&scope(Some("no-such-mem"), "zebra"))
        .expect_err("a nonexistent mem filter must refuse");
    assert_eq!(err.code(), "UNKNOWN_MEM", "got {err:?}");

    // Valid mem, matching query → hits.
    let hit = engine.search(&scope(Some("specs"), "zebra")).unwrap();
    assert!(hit.total >= 1, "the fixture entity matches: {hit:?}");

    // Valid mem, no matches → success with 0 hits (the gate
    // distinguishes absence of mem from absence of matches).
    let none = engine
        .search(&scope(Some("specs"), "quixotic-nonword"))
        .unwrap();
    assert_eq!(none.total, 0, "{none:?}");
}

// ---- Engine::reload_one_mem -----------------------------------

// ---- lazy mounts ---------------------------------------------

fn lazy_folder_mount(mem: &str, path: std::path::PathBuf) -> Mount {
    Mount {
        lifecycle: MountLifecycle::Lazy,
        ..folder_mount(mem, path)
    }
}

fn write_spec(dir: &Path, slug: &str, title: &str, extra: &str) {
    std::fs::write(
        dir.join(format!("{slug}.md")),
        format!("---\ntype: spec\n---\n# {title}\n\n## Identity\n\nBody.\n{extra}"),
    )
    .unwrap();
}

fn two_mem_dirs(tmp: &TempDir) -> (std::path::PathBuf, std::path::PathBuf) {
    let eager_dir = tmp.path().join("eag");
    let lazy_dir = tmp.path().join("laz");
    std::fs::create_dir_all(&eager_dir).unwrap();
    std::fs::create_dir_all(&lazy_dir).unwrap();
    write_spec(&eager_dir, "alpha", "Alpha", "");
    write_spec(&lazy_dir, "omega", "Omega", "");
    (eager_dir, lazy_dir)
}

fn mixed_engine(eager_dir: &Path, lazy_dir: &Path) -> Engine {
    Engine::from_mounts(vec![
        (
            folder_mount("eag", eager_dir.to_path_buf()),
            Box::new(FilesystemBackend::new(eager_dir.to_path_buf())) as Box<dyn MemBackend>,
        ),
        (
            lazy_folder_mount("laz", lazy_dir.to_path_buf()),
            Box::new(FilesystemBackend::new(lazy_dir.to_path_buf())) as Box<dyn MemBackend>,
        ),
    ])
    .unwrap()
}

/// The lazy lifecycle defers exactly the entity load: boot carries
/// the mem on the roster with its schema resolved but no entities;
/// the first operation touching it (the `reload_if_stale` funnel)
/// triggers the load; afterwards the mem behaves identically to an
/// eager mount and the deferred state is gone for good.
#[test]
fn lazy_mount_defers_and_first_read_loads() {
    let tmp = TempDir::new().unwrap();
    let (eager_dir, lazy_dir) = two_mem_dirs(&tmp);
    let mut engine = mixed_engine(&eager_dir, &lazy_dir);

    // Boot: eager loaded, lazy on the roster but deferred.
    assert!(
        engine
            .get_entity(&crate::EntityId::new("eag", "alpha"))
            .is_some()
    );
    assert_eq!(engine.deferred_mems(), vec!["laz"]);
    assert!(engine.mem_is_deferred("laz"));
    assert!(
        engine
            .get_entity(&crate::EntityId::new("laz", "omega"))
            .is_none(),
        "deferred mem's entities are not in the store yet"
    );
    // Never absent: the mount roster and schema map both carry it.
    assert!(engine.schema_for("laz").is_some());

    // First read triggers the load through the operation funnel.
    engine.reload_if_stale(Some("laz"));
    assert!(engine.deferred_mems().is_empty());
    let omega = engine
        .get_entity(&crate::EntityId::new("laz", "omega"))
        .expect("first read loads the mem");
    assert_eq!(omega.title, "Omega");

    // Identical to eager from here on: a write round-trips.
    let (actor, client) = cli_actor();
    engine
        .create_entity(
            empty_create_args("laz", "Later"),
            actor,
            Some(&client),
            None,
        )
        .unwrap();
    assert!(
        engine
            .get_entity(&crate::EntityId::new("laz", "later"))
            .is_some()
    );
}

/// An operation scoped to an eager mem never loads a lazy sibling
/// as a side effect; a workspace-scoped funnel pass loads every
/// deferred mem so no answer computes over a partial store.
#[test]
fn scoped_operation_never_loads_lazy_sibling() {
    let tmp = TempDir::new().unwrap();
    let (eager_dir, lazy_dir) = two_mem_dirs(&tmp);
    let mut engine = mixed_engine(&eager_dir, &lazy_dir);

    engine.reload_if_stale(Some("eag"));
    assert_eq!(
        engine.deferred_mems(),
        vec!["laz"],
        "an eager-scoped operation must not load the lazy sibling"
    );

    engine.reload_if_stale(None);
    assert!(
        engine.deferred_mems().is_empty(),
        "a workspace-scoped pass loads every deferred mem"
    );
}

/// A deferred load that fails quarantines the mem at the moment of
/// first read, with the same typed reporting an eager boot failure
/// produces — never an empty-mem impression.
#[test]
fn lazy_load_failure_quarantines_typed() {
    let tmp = TempDir::new().unwrap();
    let (eager_dir, lazy_dir) = two_mem_dirs(&tmp);
    let mut engine = mixed_engine(&eager_dir, &lazy_dir);

    // The backend's tree is destroyed between boot and first read —
    // a plain file now sits where the mem directory was, so the
    // entity walk errors rather than reading an empty directory.
    std::fs::remove_dir_all(&lazy_dir).unwrap();
    std::fs::write(&lazy_dir, b"not a directory").unwrap();
    engine.reload_if_stale(Some("laz"));

    let q = engine
        .quarantine_reason("laz")
        .expect("failed deferred load quarantines, never serves empty");
    assert!(!q.reason_code.is_empty());
    assert!(
        !engine.mem_names().contains(&"laz"),
        "a quarantined mem leaves the serving roster"
    );
    assert!(engine.deferred_mems().is_empty());
}

/// Quarantine-ENTRY invalidation pin: entering quarantine from a
/// failed deferred load removes the mem's schema (epoch bump) — a
/// search memo filled beforehand is then stale-keyed and MUST clear,
/// or the next search trips the memo-key debug_assert. Same rule pinned for the reattach-failure branch by
/// re-failing the reattach.
#[test]
fn quarantine_entry_invalidates_both_memos() {
    let tmp = TempDir::new().unwrap();
    let (eager_dir, lazy_dir) = two_mem_dirs(&tmp);
    let mut engine = mixed_engine(&eager_dir, &lazy_dir);

    // Fill both memos while the lazy mem is still deferred.
    let _ = engine.communities();
    let _ = engine.search_indexes();
    assert!(engine.search_indexes_memo.get().is_some());

    // Destroy the backend; the first read quarantines the mem.
    std::fs::remove_dir_all(&lazy_dir).unwrap();
    std::fs::write(&lazy_dir, b"not a directory").unwrap();
    engine.reload_if_stale(Some("laz"));
    assert!(engine.quarantine_reason("laz").is_some());
    assert!(
        engine.search_indexes_memo.get().is_none(),
        "quarantine entry bumps the schemas epoch — the search memo must clear"
    );
    assert!(
        engine.community_memo.get().is_none(),
        "quarantine entry must clear the community memo too"
    );
    // The next search must not trip the memo-key assert.
    let _ = engine.search_indexes();

    // Reattach FAILURE (backend still broken): same rule.
    let _ = engine.communities();
    let _ = engine.search_indexes();
    let _ = engine.reload_one_mem("laz");
    assert!(engine.quarantine_reason("laz").is_some());
    assert!(
        engine.search_indexes_memo.get().is_none(),
        "a failed reattach bumps the epoch — the search memo must clear"
    );
    let _ = engine.search_indexes();
}

/// Quarantine-reattach regression pin (complement): the reattach path routes through the one-mem
/// reload, which invalidates BOTH derived memos — pinned so
/// incremental maintenance can never silently degrade it.
#[test]
fn quarantine_reattach_invalidates_both_memos() {
    let tmp = TempDir::new().unwrap();
    let (eager_dir, lazy_dir) = two_mem_dirs(&tmp);
    let mut engine = mixed_engine(&eager_dir, &lazy_dir);

    // Quarantine the lazy mem: destroy its backend, trigger load.
    std::fs::remove_dir_all(&lazy_dir).unwrap();
    std::fs::write(&lazy_dir, b"not a directory").unwrap();
    engine.reload_if_stale(Some("laz"));
    assert!(engine.quarantine_reason("laz").is_some());

    // Fill both memos while the mem sits quarantined.
    let _ = engine.communities();
    let _ = engine.search_indexes();
    assert!(engine.community_memo.get().is_some());
    assert!(engine.search_indexes_memo.get().is_some());

    // Restore the backend and reattach via the reload path.
    std::fs::remove_file(&lazy_dir).unwrap();
    std::fs::create_dir_all(&lazy_dir).unwrap();
    write_spec(&lazy_dir, "omega", "Omega", "");
    engine
        .reload_one_mem("laz")
        .expect("reattach succeeds once the backend is back");
    assert!(engine.quarantine_reason("laz").is_none());

    // Both memos cleared — the reattached mem's entities must be
    // visible to the next partition and the next search.
    assert!(
        engine.community_memo.get().is_none(),
        "reattach must invalidate the community memo"
    );
    assert!(
        engine.search_indexes_memo.get().is_none(),
        "reattach must invalidate the search memo"
    );
}

/// The lazy load runs the same validation gauntlet an eager boot
/// runs: content an eager boot warns about produces the SAME
/// warning when its mem loads lazily — deferral changes when, not
/// whether.
#[test]
fn lazy_load_runs_the_same_validation_gauntlet() {
    let tmp = TempDir::new().unwrap();
    let (eager_dir, lazy_dir) = two_mem_dirs(&tmp);
    // Hand-authored invalid relation in the LAZY mem.
    std::fs::write(
            lazy_dir.join("bad.md"),
            "---\ntype: spec\n---\n# Bad\n\n## Identity\n\nx.\n\n## Relationships\n\n- **MADE_UP_TYPE**: [[laz--omega]]\n",
        )
        .unwrap();

    let mut engine = mixed_engine(&eager_dir, &lazy_dir);
    let warned_before = engine
        .load_warnings()
        .iter()
        .any(|w| matches!(w, WarningHint::ParsedRelationInvalid { .. }));
    engine.reload_if_stale(Some("laz"));
    let warned_after = engine
        .load_warnings()
        .iter()
        .any(|w| matches!(w, WarningHint::ParsedRelationInvalid { .. }));
    assert!(
        !warned_before && warned_after,
        "the gauntlet fires at load time: before={warned_before} after={warned_after}, \
             warnings: {:?}",
        engine.load_warnings()
    );
    // And the offending relation was dropped, as an eager boot drops it.
    let bad = engine
        .get_entity(&crate::EntityId::new("laz", "bad"))
        .unwrap();
    assert!(bad.relationships.is_empty());
}

/// The destructive guard sees referrers living in DEFERRED mems:
/// deleting an entity whose incoming references originate in a lazy,
/// not-yet-loaded mem refuses `HAS_INCOMING_REFS` exactly as an
/// eager boot refuses it. Without the full load the scoped reload
/// leaves the referrer's mem unloaded and the delete destroys the
/// entity an eager boot protects, so the guard takes the full load
/// first.
#[test]
fn delete_guard_sees_referrers_in_deferred_mems() {
    use crate::engine::{DeleteEntityArgs, RelateEntityArgs};

    let tmp = TempDir::new().unwrap();
    let (eager_dir, lazy_dir) = two_mem_dirs(&tmp);
    let (actor, client) = cli_actor();

    // Author the cross-mem referrer through the mutation surface
    // while both mems are eager (with the cross-link grant), so the
    // persisted relation is exactly what a real workspace carries.
    {
        let mut authoring = Engine::from_mounts(vec![
            (
                folder_mount("eag", eager_dir.to_path_buf()),
                Box::new(FilesystemBackend::new(eager_dir.to_path_buf())) as Box<dyn MemBackend>,
            ),
            (
                folder_mount("laz", lazy_dir.to_path_buf()),
                Box::new(FilesystemBackend::new(lazy_dir.to_path_buf())) as Box<dyn MemBackend>,
            ),
        ])
        .unwrap();
        let mut settings = crate::workspace::WorkspaceSettings::default();
        settings.cross_mem_links.insert(
            "laz".to_string(),
            memstead_schema::workspace_config::CrossLinkValue::List(vec!["eag".to_string()]),
        );
        authoring.set_settings(settings);
        authoring
            .relate_entity(
                RelateEntityArgs {
                    source: crate::EntityId::new("laz", "omega"),
                    expected_hash: None,
                    rel_type: "USES".to_string(),
                    target: crate::EntityId::new("eag", "alpha"),
                    remove: false,
                    description: None,
                    dry_run: false,
                },
                actor,
                Some(&client),
                None,
            )
            .expect("cross-mem relate lands under the grant");
    }

    // Fresh boot with the REFERRER's mem lazy: the incoming edge
    // into `eag--alpha` lives in an unloaded mem. The guard must
    // still see it — full load before destructive adjudication.
    let mut engine = mixed_engine(&eager_dir, &lazy_dir);
    assert!(engine.mem_is_deferred("laz"));
    let err = engine
        .delete_entity(
            DeleteEntityArgs {
                id: crate::EntityId::new("eag", "alpha"),
                expected_hash: crate::ExpectedHash::from_token(
                    engine
                        .get_entity(&crate::EntityId::new("eag", "alpha"))
                        .map(|e| e.content_hash.clone()),
                ),
                successors: Vec::new(),
            },
            actor,
            Some(&client),
            None,
        )
        .expect_err("a referenced entity must refuse deletion, lazy referrer or not");
    assert!(
        matches!(err, EngineError::HasIncomingRefs { .. }),
        "expected HAS_INCOMING_REFS, got {err:?}"
    );
    assert!(
        engine
            .get_entity(&crate::EntityId::new("eag", "alpha"))
            .is_some(),
        "the entity survives"
    );
}

/// The write-time acyclicity guard sees edges living in DEFERRED
/// mems: an add that closes a cycle THROUGH a lazy, not-yet-loaded
/// mem refuses `RELATIONSHIP_CYCLE` exactly as an eager boot
/// refuses it. The counterexample is a three-mem chain: the
/// mid-path edge lives on the lazy mem's entity, a walk over the
/// endpoint mems alone misses it, the cycle lands, and the next eager
/// boot drops an INNOCENT pre-existing edge to break it. A two-mem fixture would
/// pass vacuously (relate loads both endpoint mems); three mems
/// with the middle one lazy is the discriminating shape.
#[test]
fn acyclicity_guard_sees_edges_in_deferred_mems() {
    use crate::engine::RelateEntityArgs;
    use memstead_schema::workspace_config::CrossLinkValue;

    let tmp = TempDir::new().unwrap();
    let dirs: Vec<std::path::PathBuf> = ["ma", "mb", "mc"]
        .iter()
        .map(|m| {
            let d = tmp.path().join(m);
            std::fs::create_dir_all(&d).unwrap();
            d
        })
        .collect();
    write_spec(&dirs[0], "node", "Node A", "");
    write_spec(&dirs[1], "node", "Node B", "");
    write_spec(&dirs[2], "node", "Node C", "");

    let mounts = |lazy_mid: bool| -> Vec<(Mount, Box<dyn MemBackend>)> {
        ["ma", "mb", "mc"]
            .iter()
            .zip(dirs.iter())
            .map(|(m, d)| {
                let mut mount = folder_mount(m, d.clone());
                if lazy_mid && *m == "ma" {
                    mount.lifecycle = MountLifecycle::Lazy;
                }
                (
                    mount,
                    Box::new(FilesystemBackend::new(d.clone())) as Box<dyn MemBackend>,
                )
            })
            .collect()
    };
    let grants = || {
        let mut settings = crate::workspace::WorkspaceSettings::default();
        for (from, to) in [("mb", "ma"), ("ma", "mc"), ("mc", "mb")] {
            settings
                .cross_mem_links
                .insert(from.to_string(), CrossLinkValue::List(vec![to.to_string()]));
        }
        settings
    };
    let relate = |engine: &mut Engine, from: &str, to: &str| {
        let (actor, client) = cli_actor();
        engine.relate_entity(
            RelateEntityArgs {
                source: crate::EntityId::new(from, "node"),
                expected_hash: None,
                rel_type: "DEPENDS_ON".to_string(),
                target: crate::EntityId::new(to, "node"),
                remove: false,
                description: None,
                dry_run: false,
            },
            actor,
            Some(&client),
            None,
        )
    };

    // Author the chain mb→ma→mc while everything is eager.
    {
        let mut authoring = Engine::from_mounts(mounts(false)).unwrap();
        authoring.set_settings(grants());
        relate(&mut authoring, "mb", "ma").expect("mb→ma lands");
        relate(&mut authoring, "ma", "mc").expect("ma→mc lands");
    }

    // Fresh boot with the MID-PATH mem lazy: closing mc→mb would
    // complete the cycle mb→ma→mc→mb through the unloaded mem.
    let mut engine = Engine::from_mounts(mounts(true)).unwrap();
    engine.set_settings(grants());
    assert!(engine.mem_is_deferred("ma"), "the mid-path mem is deferred");
    let err = relate(&mut engine, "mc", "mb")
        .expect_err("a cycle through a deferred mem must refuse, as eager refuses");
    assert!(
        matches!(err, EngineError::RelationshipCycle { .. }),
        "expected RELATIONSHIP_CYCLE, got {err:?}"
    );
}

/// The BATCH relate path runs the same acyclicity guard over the
/// same full store: a two-entry batch (the shape MCP routes to
/// `batch_relate`) whose first entry closes a cycle through a
/// deferred mid-path mem is refused whole, exactly as an eager
/// boot refuses it. Without the batch-path full load the cycle
/// commits silently.
#[test]
fn batch_acyclicity_guard_sees_edges_in_deferred_mems() {
    use crate::engine::RelateEntityArgs;
    use memstead_schema::workspace_config::CrossLinkValue;

    let tmp = TempDir::new().unwrap();
    let dirs: Vec<std::path::PathBuf> = ["ma", "mb", "mc"]
        .iter()
        .map(|m| {
            let d = tmp.path().join(m);
            std::fs::create_dir_all(&d).unwrap();
            d
        })
        .collect();
    write_spec(&dirs[0], "node", "Node A", "");
    write_spec(&dirs[1], "node", "Node B", "");
    write_spec(&dirs[2], "node", "Node C", "");
    // A second entity in mc so the batch's second entry can be an
    // intra-mem edge that touches ONLY mc — a target in any other
    // mem would put that mem on the batch's touched-mems reload
    // list and load it by that route, masking the guard under test.
    write_spec(&dirs[2], "node2", "Node C2", "");

    let mounts = |lazy_mid: bool| -> Vec<(Mount, Box<dyn MemBackend>)> {
        ["ma", "mb", "mc"]
            .iter()
            .zip(dirs.iter())
            .map(|(m, d)| {
                let mut mount = folder_mount(m, d.clone());
                if lazy_mid && *m == "ma" {
                    mount.lifecycle = MountLifecycle::Lazy;
                }
                (
                    mount,
                    Box::new(FilesystemBackend::new(d.clone())) as Box<dyn MemBackend>,
                )
            })
            .collect()
    };
    let grants = || {
        let mut settings = crate::workspace::WorkspaceSettings::default();
        for (from, to) in [("mb", "ma"), ("ma", "mc"), ("mc", "mb")] {
            settings
                .cross_mem_links
                .insert(from.to_string(), CrossLinkValue::List(vec![to.to_string()]));
        }
        settings
    };
    let relate_args = |from: &str, to: &str| RelateEntityArgs {
        source: crate::EntityId::new(from, "node"),
        expected_hash: None,
        rel_type: "DEPENDS_ON".to_string(),
        target: crate::EntityId::new(to, "node"),
        remove: false,
        description: None,
        dry_run: false,
    };

    // Author the chain mb→ma→mc while everything is eager.
    {
        let (actor, client) = cli_actor();
        let mut authoring = Engine::from_mounts(mounts(false)).unwrap();
        authoring.set_settings(grants());
        authoring
            .relate_entity(relate_args("mb", "ma"), actor, Some(&client), None)
            .expect("mb→ma lands");
        let (actor2, client2) = cli_actor();
        authoring
            .relate_entity(relate_args("ma", "mc"), actor2, Some(&client2), None)
            .expect("ma→mc lands");
    }

    // Fresh boot with the MID-PATH mem lazy; a two-entry batch
    // whose first edge mc→mb completes the cycle mb→ma→mc→mb
    // through the unloaded mem must refuse whole.
    let mut engine = Engine::from_mounts(mounts(true)).unwrap();
    engine.set_settings(grants());
    assert!(engine.mem_is_deferred("ma"), "the mid-path mem is deferred");
    let (actor, client) = cli_actor();
    let result = engine
        .batch_relate(
            vec![
                (relate_args("mc", "mb"), None),
                // The second entry makes the batch two entries —
                // the shape MCP routes to `batch_relate` — and is
                // an intra-mem edge inside mc: it touches no other
                // mem (so it cannot load ma via the touched-mems
                // reload) and closes no cycle of its own.
                (
                    RelateEntityArgs {
                        source: crate::EntityId::new("mc", "node2"),
                        expected_hash: None,
                        rel_type: "DEPENDS_ON".to_string(),
                        target: crate::EntityId::new("mc", "node"),
                        remove: false,
                        description: None,
                        dry_run: false,
                    },
                    None,
                ),
            ],
            actor,
            Some(&client),
            false,
        )
        .expect("the batch call itself returns a report-all envelope");
    assert!(
        !result.applied,
        "a batch closing a cycle through a deferred mem must refuse, as eager refuses; got applied with {} succeeded",
        result.succeeded
    );
}

/// Write-time cross-mem target verification: a
/// relate into a DEFERRED Write mem verifies the target against
/// storage without loading the mem. A storage-verified target is
/// admitted with a LoadTime stub and NO auto-stub warning (the
/// entity exists — it resolves when the mem loads); a genuinely
/// absent target keeps today's forward-reference mechanic, warning
/// included. Either way the target mem stays deferred.
#[test]
fn relate_into_deferred_mem_verifies_against_storage_without_load() {
    use crate::engine::RelateEntityArgs;
    use memstead_schema::workspace_config::CrossLinkValue;

    let tmp = TempDir::new().unwrap();
    let (eager_dir, lazy_dir) = two_mem_dirs(&tmp);
    let mut engine = mixed_engine(&eager_dir, &lazy_dir);
    let mut settings = crate::workspace::WorkspaceSettings::default();
    settings.cross_mem_links.insert(
        "eag".to_string(),
        CrossLinkValue::List(vec!["laz".to_string()]),
    );
    engine.set_settings(settings);

    let relate = |engine: &mut Engine, to: &str| {
        let (actor, client) = cli_actor();
        engine.relate_entity(
            RelateEntityArgs {
                source: crate::EntityId::new("eag", "alpha"),
                expected_hash: None,
                rel_type: "SUPPORTS".to_string(),
                target: crate::EntityId::new("laz", to),
                remove: false,
                description: None,
                dry_run: false,
            },
            actor,
            Some(&client),
            None,
        )
    };

    // Storage-verified target: laz--omega exists on disk.
    let outcome = relate(&mut engine, "omega").expect("verified target admits");
    assert!(
        engine.mem_is_deferred("laz"),
        "verification never loads the mem"
    );
    assert!(
        !outcome
            .warnings
            .iter()
            .any(|w| matches!(w, WarningHint::AutoStubCreated { .. })),
        "a storage-verified target is not an auto-stub case: {:?}",
        outcome.warnings
    );
    let stub = engine
        .store()
        .get(&crate::EntityId::new("laz", "omega"))
        .expect("until-load stub present");
    assert!(stub.stub);
    assert_eq!(
        stub.stub_kind,
        Some(crate::entity::StubKind::LoadTime),
        "verified-in-storage stub carries the load-time kind"
    );

    // Genuinely absent target: forward-reference mechanic intact.
    let outcome = relate(&mut engine, "missing").expect("absent Write-mem target auto-stubs");
    assert!(engine.mem_is_deferred("laz"), "still no load");
    assert!(
        outcome
            .warnings
            .iter()
            .any(|w| matches!(w, WarningHint::AutoStubCreated { .. })),
        "absent target keeps the auto-stub warning: {:?}",
        outcome.warnings
    );
    let stub = engine
        .store()
        .get(&crate::EntityId::new("laz", "missing"))
        .expect("forward-reference stub present");
    assert_eq!(
        stub.stub_kind,
        Some(crate::entity::StubKind::ForwardReference)
    );
}

/// The read-only contract, answerable without load: an entity PRESENT in a deferred read-only mem's storage
/// is admitted — the refusal never fires merely because the mem is
/// unloaded — and an ABSENT one refuses with the existing typed
/// error. The mem stays deferred through both.
#[test]
fn readonly_deferred_target_answers_from_storage() {
    use crate::engine::RelateEntityArgs;
    use memstead_schema::workspace_config::CrossLinkValue;

    let tmp = TempDir::new().unwrap();
    let (eager_dir, lazy_dir) = two_mem_dirs(&tmp);
    let mut ro_mount = lazy_folder_mount("laz", lazy_dir.to_path_buf());
    ro_mount.capability = crate::workspace::MountCapability::ReadOnly;
    let mut engine = Engine::from_mounts(vec![
        (
            folder_mount("eag", eager_dir.to_path_buf()),
            Box::new(FilesystemBackend::new(eager_dir.to_path_buf())) as Box<dyn MemBackend>,
        ),
        (
            ro_mount,
            Box::new(FilesystemBackend::new(lazy_dir.to_path_buf())) as Box<dyn MemBackend>,
        ),
    ])
    .unwrap();
    let mut settings = crate::workspace::WorkspaceSettings::default();
    settings.cross_mem_links.insert(
        "eag".to_string(),
        CrossLinkValue::List(vec!["laz".to_string()]),
    );
    engine.set_settings(settings);

    let relate = |engine: &mut Engine, to: &str| {
        let (actor, client) = cli_actor();
        engine.relate_entity(
            RelateEntityArgs {
                source: crate::EntityId::new("eag", "alpha"),
                expected_hash: None,
                rel_type: "SUPPORTS".to_string(),
                target: crate::EntityId::new("laz", to),
                remove: false,
                description: None,
                dry_run: false,
            },
            actor,
            Some(&client),
            None,
        )
    };

    relate(&mut engine, "omega").expect("present-in-storage RO target admits");
    assert!(
        engine.mem_is_deferred("laz"),
        "the admit never loads the mem"
    );

    let err = relate(&mut engine, "missing").expect_err("absent RO target keeps the typed refusal");
    assert!(
        matches!(err, EngineError::CrossMemTargetNotFound { .. }),
        "expected CROSS_MEM_TARGET_NOT_FOUND, got {err:?}"
    );
    assert!(
        engine.mem_is_deferred("laz"),
        "the refusal never loads the mem either"
    );
}

/// A cross-mem body link from an eager mem into a lazy one is a
/// stub until the target mem loads, and resolves to the real entity
/// afterwards — never silently dropped, never a spurious permanent
/// warning.
#[test]
fn cross_mem_link_into_lazy_mem_resolves_on_load() {
    let tmp = TempDir::new().unwrap();
    let (eager_dir, lazy_dir) = two_mem_dirs(&tmp);
    write_spec(
        &eager_dir,
        "linker",
        "Linker",
        "\nSee [[laz--omega]] for detail.\n",
    );

    let mut engine = mixed_engine(&eager_dir, &lazy_dir);
    let target = crate::EntityId::new("laz", "omega");
    assert!(
        engine.get_entity(&target).is_none_or(|e| e.stub),
        "before the lazy load the cross-mem target is at most a stub, never real"
    );

    engine.reload_if_stale(Some("laz"));
    let resolved = engine.get_entity(&target).expect("target loaded");
    assert!(!resolved.stub, "after the load the target is real");
    assert!(
            !engine.load_warnings().iter().any(
                |w| matches!(w, WarningHint::SuspiciousNestedPrefix { resolved_id, .. } if resolved_id.as_ref() == target.as_ref())
            ),
            "no lingering nested-prefix warning for a resolved cross-mem link: {:?}",
            engine.load_warnings()
        );
}

/// Shared fixture for the roster tests: a workspace with folder mems
/// `alpha` (one entity) and `beta` (one entity linking into alpha), the
/// roster saved through the workspace store, the engine booted.
fn roster_change(warnings: &[WarningHint]) -> Option<(Vec<String>, Vec<String>)> {
    warnings.iter().find_map(|w| match w {
        WarningHint::MemRosterChanged { added, removed, .. } => {
            Some((added.clone(), removed.clone()))
        }
        _ => None,
    })
}

fn search_scope(mem: Option<&str>, term: &str) -> crate::ops::SearchScope {
    crate::ops::SearchScope {
        query: Some(crate::ops::Query {
            any: vec![term.to_string()],
            ..Default::default()
        }),
        mem: mem.map(str::to_string),
        ..Default::default()
    }
}

fn roster_fixture() -> (TempDir, Engine) {
    use crate::workspace_store::WorkspaceStoreAdapter;
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join(".memstead")).unwrap();
    std::fs::write(
        root.join(".memstead").join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    for mem in ["alpha", "beta"] {
        let dir = root.join(mem);
        std::fs::create_dir_all(dir.join(".memstead")).unwrap();
        std::fs::write(
            dir.join(".memstead").join("config.json"),
            br#"{"format":1,"schema":"default@1.0.0"}"#,
        )
        .unwrap();
    }
    std::fs::write(
            root.join("alpha").join("one.md"),
            "---\ntype: spec\ncreated_date: 2026-01-01\nlast_modified: 2026-01-01\nlevel: M0\n---\n# One\n\n## Identity\n\nalpha one\n\n## Purpose\n\nseed\n",
        )
        .unwrap();
    std::fs::write(
            root.join("beta").join("two.md"),
            "---\ntype: spec\ncreated_date: 2026-01-01\nlast_modified: 2026-01-01\nlevel: M0\n---\n# Two\n\n## Identity\n\nbeta two\n\n## Purpose\n\nseed\n\n## Relationships\n\n- **DEPENDS_ON**: [[alpha--one]]\n",
        )
        .unwrap();
    let mount = |mem: &str| Mount {
        mem: mem.to_string(),
        schema: Some(SchemaRef::new("default", semver::Version::new(1, 0, 0))),
        storage: MountStorage::Folder {
            path: root.join(mem),
        },
        capability: MountCapability::Write,
        lifecycle: MountLifecycle::Eager,
        cross_linkable: true,
        migration_target: None,
        check: None,
    };
    crate::FileWorkspaceStore::new()
        .save_state(
            root,
            &crate::workspace::Workspace {
                mounts: vec![mount("alpha"), mount("beta")],
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();
    let engine = Engine::from_workspace_root(root).expect("workspace boots");
    (tmp, engine)
}

fn save_roster(root: &Path, mems: &[(&str, &Path)]) {
    let with_schema: Vec<(&str, &Path, &str)> =
        mems.iter().map(|(m, d)| (*m, *d, "default")).collect();
    save_roster_pinned(root, &with_schema);
}

fn save_roster_pinned(root: &Path, mems: &[(&str, &Path, &str)]) {
    use crate::workspace_store::WorkspaceStoreAdapter;
    let mounts = mems
        .iter()
        .map(|(mem, dir, schema)| Mount {
            mem: mem.to_string(),
            schema: Some(SchemaRef::new(*schema, semver::Version::new(1, 0, 0))),
            storage: MountStorage::Folder {
                path: dir.to_path_buf(),
            },
            capability: MountCapability::Write,
            lifecycle: MountLifecycle::Eager,
            cross_linkable: true,
            migration_target: None,
            check: None,
        })
        .collect();
    // A roster write inside the same mtime tick as the previous one is
    // told apart by its hash, so no sleep is needed here.
    crate::FileWorkspaceStore::new()
        .save_state(
            root,
            &crate::workspace::Workspace {
                mounts,
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();
}

/// A workspace whose roster file does not exist at boot (the first mem
/// is created by another process after this engine started) mounts
/// that mem on the next operation, with `MEM_ROSTER_CHANGED` naming it,
/// and never needs a restart; the same file unchanged afterwards is
/// quiet.
#[test]
fn roster_file_that_appears_after_boot_mounts_its_mems() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join(".memstead")).unwrap();
    std::fs::write(
        root.join(".memstead").join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    let mut engine = Engine::from_workspace_root(root).expect("an empty workspace boots");
    assert!(engine.mem_names().is_empty(), "nothing is mounted at boot");
    assert!(
        !root
            .join(".memstead")
            .join("state")
            .join("mounts.json")
            .exists(),
        "the fixture has no roster file yet"
    );
    assert!(
        engine.reload_if_stale(None).is_empty(),
        "no roster, no warning"
    );

    // Another process creates the first mem: folder plus roster entry.
    let dir = root.join("alpha");
    std::fs::create_dir_all(dir.join(".memstead")).unwrap();
    std::fs::write(
        dir.join(".memstead").join("config.json"),
        br#"{"format":1,"schema":"default@1.0.0"}"#,
    )
    .unwrap();
    std::fs::write(
            dir.join("one.md"),
            "---\ntype: spec\ncreated_date: 2026-01-01\nlast_modified: 2026-01-01\nlevel: M0\n---\n# One\n\n## Identity\n\nalpha one\n\n## Purpose\n\nseed\n",
        )
        .unwrap();
    save_roster(root, &[("alpha", &dir)]);

    let warnings = engine.reload_if_stale(None);
    let (added, removed) = roster_change(&warnings).expect("the first roster is a change");
    assert_eq!(added, vec!["alpha".to_string()]);
    assert!(removed.is_empty());
    assert_eq!(engine.mem_names(), vec!["alpha"]);
    assert!(
        engine
            .get_entity(&crate::EntityId("alpha--one".into()))
            .is_some(),
        "the mem's entity is served without a restart"
    );
    assert!(
        engine.reload_if_stale(None).is_empty(),
        "the unchanged roster is quiet"
    );
}

/// Engine half: a mem that leaves the roster is gone on the
/// next operation with `MEM_ROSTER_CHANGED` naming it, its entities are
/// not searchable, an operation naming it refuses `MEM_UNMOUNTED`; a mem
/// that returns is served again with its entities.
#[test]
fn roster_membership_follows_reload_before_operation() {
    let (tmp, mut engine) = roster_fixture();
    let root = tmp.path();
    assert_eq!(engine.mem_names(), vec!["alpha", "beta"]);
    assert!(
        engine.reload_if_stale(None).is_empty(),
        "no change, no warning"
    );

    // beta leaves the roster.
    save_roster(root, &[("alpha", &root.join("alpha"))]);
    let warnings = engine.reload_if_stale(None);
    let (added, removed) = roster_change(&warnings).expect("the roster change is reported");
    assert_eq!(removed, vec!["beta".to_string()]);
    assert!(added.is_empty());
    assert_eq!(engine.mem_names(), vec!["alpha"]);
    assert!(
        engine
            .get_entity(&crate::EntityId("beta--two".into()))
            .is_none()
    );
    let unscoped = engine.search(&search_scope(None, "beta two")).unwrap();
    assert_eq!(
        unscoped.total, 0,
        "no hit from the removed mem: {unscoped:?}"
    );
    let scoped = engine
        .search(&search_scope(Some("beta"), "beta two"))
        .expect_err("a search scoped to the removed mem refuses");
    assert_eq!(scoped.code(), "MEM_UNMOUNTED", "{scoped}");
    let err = engine.unknown_mem_error("beta");
    assert_eq!(err.code(), "MEM_UNMOUNTED", "{err}");
    assert!(
        engine.reload_if_stale(None).is_empty(),
        "reconciled once, quiet after"
    );

    // beta returns: mounted cold with its entity.
    save_roster(
        root,
        &[("alpha", &root.join("alpha")), ("beta", &root.join("beta"))],
    );
    let warnings = engine.reload_if_stale(None);
    let (added, _) = roster_change(&warnings).expect("the return is reported");
    assert_eq!(added, vec!["beta".to_string()]);
    assert_eq!(engine.mem_names(), vec!["alpha", "beta"]);
    assert!(
        engine
            .get_entity(&crate::EntityId("beta--two".into()))
            .is_some()
    );
    assert_eq!(
        engine.unknown_mem_error("beta").code(),
        "UNKNOWN_MEM",
        "the memory clears"
    );
}

/// Refusal complement: a roster entry whose storage does not
/// exist quarantines on reconciliation exactly as boot would, with the
/// boot's reason code, and the other mems keep serving.
#[test]
fn roster_entry_with_missing_storage_quarantines_like_boot() {
    let (tmp, mut engine) = roster_fixture();
    let root = tmp.path();
    // `ghost` pins a schema no source holds (boot's SCHEMA_NOT_FOUND
    // quarantine); `hollow` names a folder that does not exist (boot's
    // MOUNT_UNBACKED quarantine). The reconcile must do exactly the same
    // for both, and the other mems keep serving.
    std::fs::create_dir_all(root.join("ghost").join(".memstead")).unwrap();
    std::fs::write(
        root.join("ghost").join(".memstead").join("config.json"),
        br#"{"format":1,"schema":"nope@1.0.0"}"#,
    )
    .unwrap();
    save_roster_pinned(
        root,
        &[
            ("alpha", &root.join("alpha"), "default"),
            ("beta", &root.join("beta"), "default"),
            ("ghost", &root.join("ghost"), "nope"),
            ("hollow", &root.join("does-not-exist"), "default"),
        ],
    );
    let warnings = engine.reload_if_stale(None);
    let quarantined = warnings
        .iter()
        .find_map(|w| match w {
            WarningHint::MemRosterChanged { quarantined, .. } => Some(quarantined.clone()),
            _ => None,
        })
        .expect("reported");
    assert_eq!(quarantined, vec!["ghost".to_string(), "hollow".to_string()]);
    let q = engine
        .quarantine_reason("ghost")
        .expect("on the quarantine roster");
    // Boot quarantines the same entry under the same code.
    let booted = Engine::from_workspace_root(root).unwrap();
    let at_boot = booted
        .quarantine_reason("ghost")
        .expect("boot quarantines it too");
    assert_eq!(q.reason_code, at_boot.reason_code);
    assert_eq!(q.reason_code, "SCHEMA_NOT_FOUND");
    // The hollow mount: whatever boot does with it (quarantine or an
    // empty mount), the reconcile does the same.
    for name in ["ghost", "hollow"] {
        assert_eq!(
            engine
                .quarantine_reason(name)
                .map(|q| q.reason_code.clone()),
            booted
                .quarantine_reason(name)
                .map(|q| q.reason_code.clone()),
            "{name}: quarantine parity with boot"
        );
        assert_eq!(
            engine.mem_names().contains(&name),
            booted.mem_names().contains(&name),
            "{name}: membership parity with boot (reconciled {:?}, boot {:?})",
            engine.mem_names(),
            booted.mem_names()
        );
    }
    assert!(engine.mem_names().contains(&"alpha") && engine.mem_names().contains(&"beta"));
    assert!(
        engine
            .get_entity(&crate::EntityId("alpha--one".into()))
            .is_some()
    );
    assert_eq!(engine.unknown_mem_error("ghost").code(), "MEM_QUARANTINED");
}

/// After the unmount, the cross-mem edge from beta into alpha
/// reads dangling on the integrity axis, search has no hit from the
/// removed mem, and the community partition and search indexes carry no
/// reference to it; the probe cost over one hundred operations stays in
/// the branch-tip probe's band (printed as a benchmark line).
#[test]
fn unmount_is_atomic_and_cross_mem_edges_go_dangling() {
    let (tmp, mut engine) = roster_fixture();
    let root = tmp.path();
    // beta depends on alpha; alpha leaves.
    save_roster(root, &[("beta", &root.join("beta"))]);
    let _ = engine.reload_if_stale(None);
    assert_eq!(engine.mem_names(), vec!["beta"]);
    let findings = engine.consistency_findings("beta").unwrap();
    assert!(
        findings
            .iter()
            .any(|f| f.code == "DANGLING_RELATION_TARGET_MISSING" && f.id == "beta--two"),
        "the edge into the unmounted mem is dangling: {findings:?}"
    );
    let hits = engine.search(&search_scope(None, "alpha one")).unwrap();
    assert_eq!(hits.total, 0, "{hits:?}");
    // Derived structures: no community member and no index for alpha.
    let communities = engine.communities();
    assert!(
        communities
            .entity_cluster_map
            .keys()
            .all(|id| !id.starts_with("alpha--")),
        "the community partition carries no entity of the removed mem"
    );
    assert!(
        communities
            .clusters
            .values()
            .all(|c| c.entities.iter().all(|e| !e.starts_with("alpha--")))
    );
    // What stays of alpha is the stub at the edge's target, as in a
    // fresh load of beta alone: no entity of the removed mem.
    assert!(
        engine
            .store()
            .all_entities()
            .all(|e| e.mem != "alpha" || e.stub)
    );

    // Benchmark: one hundred reload probes with no change, roster
    // probe included, against one hundred branch-tip-only probes.
    let start = std::time::Instant::now();
    for _ in 0..100 {
        let _ = engine.reload_if_stale(None);
    }
    let with_roster = start.elapsed();
    let start = std::time::Instant::now();
    for _ in 0..100 {
        let _ = engine.reload_if_stale_content_only(None);
    }
    let content_only = start.elapsed();
    eprintln!(
        "BENCH roster probe: 100 ops with roster {with_roster:?}, content-only {content_only:?}"
    );
    assert!(
        with_roster < content_only * 4 + std::time::Duration::from_millis(50),
        "roster probe left the branch-tip band: {with_roster:?} vs {content_only:?}"
    );
}

/// Refusal complement: an unmount that fails mid-way leaves the
/// roster unapplied and the mem fully served, and the response names
/// the failure.
#[test]
fn failed_unmount_leaves_the_roster_unapplied_and_the_mem_served() {
    let (tmp, mut engine) = roster_fixture();
    let root = tmp.path();
    engine.inject_unmount_failure = Some("beta".to_string());
    save_roster(root, &[("alpha", &root.join("alpha"))]);
    let warnings = engine.reload_if_stale(None);
    let (removed, failures) = warnings
        .iter()
        .find_map(|w| match w {
            WarningHint::MemRosterChanged {
                removed, failures, ..
            } => Some((removed.clone(), failures.clone())),
            _ => None,
        })
        .expect("reported");
    assert!(removed.is_empty());
    assert!(
        failures
            .iter()
            .any(|f| f.contains("unmount:beta") && f.contains("injected")),
        "{failures:?}"
    );
    assert_eq!(
        engine.mem_names(),
        vec!["alpha", "beta"],
        "beta still served"
    );
    assert!(
        engine
            .get_entity(&crate::EntityId("beta--two".into()))
            .is_some()
    );
    assert_eq!(
        engine.unknown_mem_error("beta").code(),
        "UNKNOWN_MEM",
        "not remembered as unmounted"
    );
    // The baseline was kept: lifting the injection, the next operation
    // applies the pending change.
    engine.inject_unmount_failure = None;
    let warnings = engine.reload_if_stale(None);
    let (_, removed) = roster_change(&warnings).expect("retried");
    assert_eq!(removed, vec!["beta".to_string()]);
    assert_eq!(engine.mem_names(), vec!["alpha"]);
}

// --- quoted-span anchors ---

/// A folder workspace with one `specs` mem and one path-shaped binding
/// source (`src`), the shape the url tests use; the engine's clock pinned.
fn span_workspace() -> (TempDir, std::path::PathBuf, Engine) {
    use crate::workspace_store::WorkspaceStoreAdapter;
    let tmp = TempDir::new().unwrap();
    let mem_dir = tmp.path().join("mem");
    std::fs::create_dir_all(&mem_dir).unwrap();
    std::fs::write(
        mem_dir.join("hello.md"),
        "---\ntype: spec\n---\n# Hello\n\n## Identity\n\nA.\n",
    )
    .unwrap();
    let memstead = tmp.path().join(".memstead");
    std::fs::create_dir_all(&memstead).unwrap();
    std::fs::write(
        memstead.join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    crate::FileWorkspaceStore::new()
        .save_state(
            tmp.path(),
            &crate::workspace::Workspace {
                mounts: vec![folder_mount("specs", mem_dir.clone())],
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();
    crate::pipeline_store::write_binding(
        tmp.path(),
        "specs",
        "graph",
        &v2_binding_with_pointer("specs", "src"),
    )
    .unwrap();
    std::fs::create_dir_all(tmp.path().join("src")).unwrap();
    let mut engine = Engine::from_workspace_root(tmp.path()).unwrap();
    let pinned = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_788_350_400);
    engine.set_mutation_clock(std::sync::Arc::new(move || pinned));
    (tmp, mem_dir, engine)
}

fn spec_with_anchors(
    engine: &mut Engine,
    title: &str,
    anchors: Vec<crate::anchor::AnchorInput>,
) -> crate::EntityId {
    use crate::vcs::Actor;
    use indexmap::IndexMap;
    let mut sections = IndexMap::new();
    sections.insert("identity".to_string(), format!("{title}."));
    sections.insert("purpose".to_string(), "Quotes a source.".to_string());
    engine
        .create_entity(
            crate::CreateEntityArgs {
                mem: "specs".to_string(),
                title: title.to_string(),
                entity_type: "spec".to_string(),
                sections,
                metadata: IndexMap::new(),
                relations: Vec::new(),
                anchors,
                dry_run: false,
            },
            Actor::Agent,
            None,
            None,
        )
        .unwrap_or_else(|e| panic!("{title}: {e}"))
        .id
}

/// `verify-anchors --observations` resolves a url span row while its
/// span occurs in the supplied text, whatever else on the page changed
/// (the document hash differs from the one recorded at write, and the new
/// one is recorded as the row's last observation); a row whose span is gone
/// reads `span_absent`, never `drifted`; two entities pinning one document
/// with different extracted texts resolve from one observation; an
/// `absent` observation reads `recheck`; a hash-only observation cannot
/// adjudicate a span row and leaves it as it was. The health anchors axis,
/// the open-questions axis and the per-entity read show the state.
#[test]
fn url_span_rows_adjudicate_on_the_spans_presence_through_every_read_surface() {
    use crate::anchor::{
        AnchorInput, AnchorState, SuppliedObservationInput, validate_supplied_observations,
    };
    let (_tmp, mem_dir, mut engine) = span_workspace();
    let clock_now = "2026-09-02T12:00:00Z";
    let report_url = "https://w.test/report.pdf";
    let span = |artifact: &str, span: &str, content: Option<&str>| AnchorInput {
        artifact: Some(artifact.to_string()),
        grain: Some("url".to_string()),
        class: Some("anchored".to_string()),
        span: Some(span.to_string()),
        content: content.map(str::to_string),
        ..Default::default()
    };
    // Two agents extracted the same PDF differently.
    let extraction_a = "REPORT 2026\nThe shipping fee rose to 12,5 % in\nMarch 2026. Footer a.";
    let extraction_b = "Report 2026 - The shipping fee rose to 12,5 % in March 2026.\nThe committee did not approve it.\nFooter b.";
    let first = spec_with_anchors(
        &mut engine,
        "Fee claim",
        vec![span(
            report_url,
            "rose to 12,5 % in March 2026",
            Some(extraction_a),
        )],
    );
    let second = spec_with_anchors(
        &mut engine,
        "Committee claim",
        vec![
            span(
                report_url,
                "committee did not approve it",
                Some(extraction_b),
            ),
            span(
                "https://w.test/gone",
                "some words",
                Some("page with some words"),
            ),
            span("https://w.test/later", "checked later", None),
        ],
    );
    let doc_hash_a = crate::anchor::prepared_content_hash(extraction_a.as_bytes());
    let doc_hash_b = crate::anchor::prepared_content_hash(extraction_b.as_bytes());
    let row_of = |rows: &[crate::engine::query::ResolvedAnchor], artifact: &str| {
        rows.iter()
            .find(|r| r.anchor.artifact == artifact)
            .cloned()
            .unwrap()
    };
    let before_first = engine.entity_anchors_resolved(&first);
    assert_eq!(
        row_of(&before_first, report_url).anchor.hash.as_deref(),
        Some(doc_hash_a.as_str()),
        "the document hash at write is extraction A's prepared hash"
    );
    assert_eq!(
        row_of(&before_first, report_url)
            .anchor
            .span_hash
            .as_deref(),
        Some(crate::preparation::span_hash("rose to 12,5 % in March 2026").as_str())
    );
    assert!(before_first.iter().all(|r| r.state.is_none()), "unobserved");
    let before_second = engine.entity_anchors_resolved(&second);
    assert_eq!(
        row_of(&before_second, report_url).anchor.hash.as_deref(),
        Some(doc_hash_b.as_str())
    );
    let later = row_of(&before_second, "https://w.test/later");
    assert!(later.anchor.span_unvalidated && later.anchor.hash.is_none());
    let sidecar: serde_json::Value =
        serde_json::from_slice(&std::fs::read(mem_dir.join(".memstead/anchors.json")).unwrap())
            .unwrap();
    assert_eq!(
        sidecar["version"], 3,
        "span rows move the sidecar to version 3"
    );

    // One observation, a third extraction with both spans and a document
    // hash neither row recorded; the gone page absent; the later page as a
    // hash only.
    let extraction_c = "Report 2026\n\nThe shipping fee rose to\n12,5 % in March 2026. The committee\ndid not approve it.\n\nFooter c.";
    let doc_hash_c = crate::anchor::prepared_content_hash(extraction_c.as_bytes());
    let rows = vec![
        SuppliedObservationInput {
            artifact: Some(report_url.into()),
            content: Some(extraction_c.into()),
            ..Default::default()
        },
        SuppliedObservationInput {
            artifact: Some("https://w.test/gone".into()),
            absent: Some(true),
            ..Default::default()
        },
        SuppliedObservationInput {
            artifact: Some("https://w.test/later".into()),
            hash: Some("some-hash".into()),
            ..Default::default()
        },
    ];
    let supplied = validate_supplied_observations(&rows, clock_now).unwrap();
    let report = engine.verify_mem_anchors_with("specs", &supplied).unwrap();
    let verified = |report: &crate::engine::query::MemAnchorVerification,
                    entity: &crate::EntityId,
                    artifact: &str| {
        report
            .anchors
            .iter()
            .find(|a| a.entity_id == entity.to_string() && a.artifact == artifact)
            .cloned()
            .unwrap()
    };
    let a = verified(&report, &first, report_url);
    assert_eq!(a.state, "resolves", "{a:?}");
    assert_eq!(a.observed_hash.as_deref(), Some(doc_hash_c.as_str()));
    assert_eq!(a.span.as_deref(), Some("rose to 12,5 % in March 2026"));
    assert!(a.observation_supplied);
    let b = verified(&report, &second, report_url);
    assert_eq!(b.state, "resolves", "{b:?}");
    assert_eq!(
        verified(&report, &second, "https://w.test/gone").state,
        "recheck"
    );
    let l = verified(&report, &second, "https://w.test/later");
    assert_eq!(l.state, "unobserved", "a hash carries no text to look in");
    assert!(!l.observation_supplied);
    assert_eq!(
        report.unmatched_observations,
        vec!["https://w.test/later"],
        "the hash-only observation was applied to nothing"
    );
    assert_eq!(
        report.drifted, 0,
        "a changed document never drifts a span row"
    );
    assert_eq!(report.recordable_observations.len(), 3);
    let written = engine
        .record_anchor_observations("specs", &report.recordable_observations, None)
        .unwrap();
    assert_eq!(written, 3);
    let after = engine.entity_anchors_resolved(&first);
    let recorded = row_of(&after, report_url);
    assert_eq!(recorded.state, Some(AnchorState::Resolves));
    assert_eq!(
        recorded
            .anchor
            .last_observed
            .as_ref()
            .and_then(|o| o.hash.clone()),
        Some(doc_hash_c.clone()),
        "the new document hash is the row's last observation"
    );
    assert_eq!(
        recorded.anchor.hash.as_deref(),
        Some(doc_hash_a.as_str()),
        "the write-time document hash is kept as the author's baseline"
    );

    // The later page observed with text: adjudicated, and no longer
    // unverified once recorded.
    let rows = vec![SuppliedObservationInput {
        artifact: Some("https://w.test/later".into()),
        content: Some("now checked later, in text".into()),
        ..Default::default()
    }];
    let supplied = validate_supplied_observations(&rows, clock_now).unwrap();
    let report = engine.verify_mem_anchors_with("specs", &supplied).unwrap();
    assert_eq!(state_of_report(&report, "https://w.test/later"), "resolves");
    engine
        .record_anchor_observations("specs", &report.recordable_observations, None)
        .unwrap();
    let later = row_of(
        &engine.entity_anchors_resolved(&second),
        "https://w.test/later",
    );
    assert!(!later.anchor.span_unvalidated, "checked in observed text");
    assert_eq!(
        later.anchor.hash_source,
        Some(crate::anchor::AnchorHashSource::Backfill),
        "the document hash of a span row written without content is backfilled"
    );

    // The words of the first claim leave the page; the second's stay.
    let rows = vec![SuppliedObservationInput {
        artifact: Some(report_url.into()),
        content: Some("Report 2026, corrected: the shipping fee rose to 12,6 % in March 2026. The committee did not approve it.".into()),
        ..Default::default()
    }];
    let supplied = validate_supplied_observations(&rows, clock_now).unwrap();
    let report = engine.verify_mem_anchors_with("specs", &supplied).unwrap();
    assert_eq!(verified(&report, &first, report_url).state, "span_absent");
    assert_eq!(verified(&report, &second, report_url).state, "resolves");
    assert_eq!((report.span_absent, report.drifted), (1, 0));
    assert!(report.figure.population().contains("adjudicated"));
    engine
        .record_anchor_observations("specs", &report.recordable_observations, None)
        .unwrap();
    assert_eq!(
        row_of(&engine.entity_anchors_resolved(&first), report_url).state,
        Some(AnchorState::SpanAbsent),
        "the per-entity read shows the recorded state"
    );
    let axis = crate::ops::health::health_anchors_axis(&engine, None);
    assert_eq!(axis["specs"]["span_absent"], 1, "{axis}");
    assert_eq!(axis["specs"]["drifted"], 0);
    let open = crate::ops::health::health_open_questions_axis(&engine, Some("specs"));
    assert_eq!(open["specs"]["anchors_span_absent"]["count"], 1, "{open}");
    assert_eq!(
        open["specs"]["anchors_span_absent"]["items"][0]["kind"],
        "anchor_span_absent"
    );
    // The mem roster carries the state too.
    let roster = engine.mem_anchors_resolved("specs");
    assert!(
        roster
            .iter()
            .any(|(eid, r)| *eid == first && r.state == Some(AnchorState::SpanAbsent))
    );
}

/// On the path grains: a span row on a file is observed live; the file
/// rewritten around the words keeps resolving, the words removed reads
/// `span_absent`, the file gone reads `orphaned` (counted unresolvable).
/// The whole-file row beside it drifts on the rewrite, as before.
#[test]
fn file_span_rows_resolve_live_while_the_words_stand() {
    use crate::anchor::AnchorInput;
    let (tmp, _mem_dir, mut engine) = span_workspace();
    let doc = tmp.path().join("src").join("doc.txt");
    let text = "# Doc\n\nA nonconforming write is refused\nwith a typed hint.\n";
    std::fs::write(&doc, text).unwrap();
    let mk = |grain: &str, span: Option<&str>| AnchorInput {
        artifact: Some("src/doc.txt".to_string()),
        grain: Some(grain.to_string()),
        class: Some("anchored".to_string()),
        span: span.map(str::to_string),
        content: Some(text.to_string()),
        ..Default::default()
    };
    let id = spec_with_anchors(
        &mut engine,
        "Refusal claim",
        vec![
            mk("file", Some("refused with a typed hint")),
            mk("span", Some("nonconforming write")),
            mk("file", None),
        ],
    );
    let states = |engine: &Engine| -> Vec<(String, Option<String>, String)> {
        let report = engine.verify_mem_anchors("specs").unwrap();
        report
            .anchors
            .iter()
            .map(|a| (a.grain.clone(), a.span.clone(), a.state.clone()))
            .collect()
    };
    let state = |rows: &[(String, Option<String>, String)], grain: &str, span: Option<&str>| {
        rows.iter()
            .find(|(g, s, _)| g == grain && s.as_deref() == span)
            .map(|(_, _, st)| st.clone())
            .unwrap()
    };
    let rows = states(&engine);
    assert_eq!(
        state(&rows, "file", Some("refused with a typed hint")),
        "resolves"
    );
    assert_eq!(
        state(&rows, "span", Some("nonconforming write")),
        "resolves"
    );
    assert_eq!(state(&rows, "file", None), "resolves");

    // Rewritten around the words: the span rows keep resolving, the
    // whole-file row drifts.
    std::fs::write(
        &doc,
        "Preface.\n\nEvery nonconforming write is refused with a typed hint, we promise.\n",
    )
    .unwrap();
    let rows = states(&engine);
    assert_eq!(
        state(&rows, "file", Some("refused with a typed hint")),
        "resolves"
    );
    assert_eq!(
        state(&rows, "span", Some("nonconforming write")),
        "resolves"
    );
    assert_eq!(state(&rows, "file", None), "drifted");

    // The words gone: span absent, never drifted.
    std::fs::write(
        &doc,
        "Preface.\n\nA nonconforming write is coerced silently.\n",
    )
    .unwrap();
    let rows = states(&engine);
    assert_eq!(
        state(&rows, "file", Some("refused with a typed hint")),
        "span_absent"
    );
    assert_eq!(
        state(&rows, "span", Some("nonconforming write")),
        "resolves"
    );
    let report = engine.verify_mem_anchors("specs").unwrap();
    assert_eq!((report.span_absent, report.drifted), (1, 1));
    let resolved = engine.entity_anchors_resolved(&id);
    assert!(resolved.iter().any(|r| {
        r.anchor.span.as_deref() == Some("refused with a typed hint")
            && r.state == Some(crate::anchor::AnchorState::SpanAbsent)
            && r.observed_hash.is_some()
    }));

    // The file gone: orphaned for every row.
    std::fs::remove_file(&doc).unwrap();
    let rows = states(&engine);
    assert!(rows.iter().all(|(_, _, st)| st == "orphaned"), "{rows:?}");
    assert_eq!(engine.verify_mem_anchors("specs").unwrap().unresolvable, 3);
}

/// A `derived` (or `anchored`) entity-grain anchor written without a
/// hash while its target is loaded is pinned to the target's prepared hash
/// at write (`hash_source: pinned`), so the next verify reads it against
/// the target as it was: resolves until the target changes, then drifted,
/// never backfilled from the later state. A target the engine cannot
/// resolve at write (unknown id, unmounted mem) leaves the row hash-less,
/// reported unresolvable or unobserved; a supplied hash is kept.
#[test]
fn a_derived_entity_anchor_is_pinned_to_its_target_at_write() {
    use crate::anchor::{AnchorHashSource, AnchorInput};
    use crate::vcs::Actor;
    use crate::workspace_store::WorkspaceStoreAdapter;
    use indexmap::IndexMap;
    let tmp = TempDir::new().unwrap();
    let specs_dir = tmp.path().join("specs");
    let src_dir = tmp.path().join("src");
    for dir in [&specs_dir, &src_dir] {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(
            dir.join("hello.md"),
            "---\ntype: spec\n---\n# Hello\n\n## Identity\n\nA.\n",
        )
        .unwrap();
    }
    let memstead = tmp.path().join(".memstead");
    std::fs::create_dir_all(&memstead).unwrap();
    std::fs::write(
        memstead.join("workspace.toml"),
        "format = \"memstead-git-branch-2\"\n\n[persistence_adapter]\nname = \"file-two-layer\"\n",
    )
    .unwrap();
    crate::FileWorkspaceStore::new()
        .save_state(
            tmp.path(),
            &crate::workspace::Workspace {
                mounts: vec![
                    folder_mount("specs", specs_dir.clone()),
                    folder_mount("src", src_dir.clone()),
                ],
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();
    let mut engine = Engine::from_workspace_root(tmp.path()).unwrap();
    let mut sections = IndexMap::new();
    sections.insert("identity".to_string(), "The source entity.".to_string());
    sections.insert("purpose".to_string(), "Gets derived from.".to_string());
    let target = engine
        .create_entity(
            crate::CreateEntityArgs {
                mem: "src".to_string(),
                title: "Thing".to_string(),
                entity_type: "spec".to_string(),
                sections,
                metadata: IndexMap::new(),
                relations: Vec::new(),
                anchors: Vec::new(),
                dry_run: false,
            },
            Actor::Agent,
            None,
            None,
        )
        .unwrap();
    let target_hash_at_write = {
        let e = engine.get_entity(&target.id).unwrap();
        crate::anchor::prepared_content_hash(
            crate::render::render_entity_markdown(e, None).as_bytes(),
        )
    };
    let entity = |artifact: &str, class: &str, hash: Option<&str>| AnchorInput {
        artifact: Some(artifact.to_string()),
        grain: Some("entity".to_string()),
        class: Some(class.to_string()),
        hash: hash.map(str::to_string),
        derived_from: (class == "derived").then(|| vec![artifact.to_string()]),
        ..Default::default()
    };
    let id = spec_with_anchors(
        &mut engine,
        "Derived claim",
        vec![
            entity(target.id.as_ref(), "derived", None),
            entity(target.id.as_ref(), "anchored", Some("author-h")),
            entity("src--nope", "derived", None),
            entity("nowhere--x", "derived", None),
        ],
    );
    let rows = engine.entity_anchors_resolved(&id);
    let row = |artifact: &str, class: &str| {
        rows.iter()
            .find(|r| r.anchor.artifact == artifact && r.anchor.class.as_wire() == class)
            .cloned()
            .unwrap()
    };
    let pinned = row(target.id.as_ref(), "derived");
    assert_eq!(
        pinned.anchor.hash.as_deref(),
        Some(target_hash_at_write.as_str())
    );
    assert_eq!(pinned.anchor.hash_source, Some(AnchorHashSource::Pinned));
    assert_eq!(pinned.state, Some(crate::anchor::AnchorState::Resolves));
    let kept = row(target.id.as_ref(), "anchored");
    assert_eq!(
        kept.anchor.hash.as_deref(),
        Some("author-h"),
        "a supplied hash is kept"
    );
    assert_eq!(kept.anchor.hash_source, Some(AnchorHashSource::Author));
    assert_eq!(kept.state, Some(crate::anchor::AnchorState::Drifted));
    let unknown = row("src--nope", "derived");
    assert_eq!(
        unknown.anchor.hash, None,
        "an unknown target gets no guessed hash"
    );
    assert_eq!(unknown.anchor.hash_source, None);
    assert_eq!(unknown.state, Some(crate::anchor::AnchorState::Orphaned));
    let unmounted = row("nowhere--x", "derived");
    assert_eq!(unmounted.anchor.hash, None);
    assert_eq!(
        unmounted.state, None,
        "an unmounted mem: unobserved, never orphaned"
    );
    let report = engine.verify_mem_anchors("specs").unwrap();
    assert_eq!(state_of_report(&report, "src--nope"), "orphaned");
    assert_eq!(report.unresolvable, 1);
    let sidecar: serde_json::Value =
        serde_json::from_slice(&std::fs::read(specs_dir.join(".memstead/anchors.json")).unwrap())
            .unwrap();
    assert_eq!(
        sidecar["version"], 3,
        "a pinned row moves the sidecar to version 3"
    );

    // The target moves: the pinned row reads drifted against the target as
    // it was, and the pin never follows the later state.
    let current = engine.get_entity(&target.id).unwrap().content_hash.clone();
    let mut new_sections = IndexMap::new();
    new_sections.insert(
        "identity".to_string(),
        "The source entity, rewritten.".to_string(),
    );
    engine
        .update_entity(
            crate::UpdateEntityArgs {
                id: target.id.clone(),
                expected_hash: crate::ExpectedHash::Current(current),
                sections: new_sections,
                append_sections: IndexMap::new(),
                patch_sections: IndexMap::new(),
                sections_unset: Vec::new(),
                metadata: IndexMap::new(),
                metadata_unset: Vec::new(),
                dry_run: false,
                declare_relations: Vec::new(),
                relations_unset: Vec::new(),
                anchors: Vec::new(),
                anchors_unset: Vec::new(),
            },
            Actor::Agent,
            None,
            None,
        )
        .unwrap();
    let rows = engine.entity_anchors_resolved(&id);
    let moved = rows
        .iter()
        .find(|r| {
            r.anchor.artifact == target.id.to_string() && r.anchor.class.as_wire() == "derived"
        })
        .unwrap();
    assert_eq!(moved.state, Some(crate::anchor::AnchorState::Drifted));
    assert_eq!(
        moved.anchor.hash.as_deref(),
        Some(target_hash_at_write.as_str())
    );
    assert_eq!(moved.anchor.hash_source, Some(AnchorHashSource::Pinned));
    // The same pin for the anchored class written without a hash.
    let id2 = spec_with_anchors(
        &mut engine,
        "Anchored claim",
        vec![entity(target.id.as_ref(), "anchored", None)],
    );
    let r = engine.entity_anchors_resolved(&id2);
    assert_eq!(r[0].anchor.hash_source, Some(AnchorHashSource::Pinned));
    assert_eq!(r[0].state, Some(crate::anchor::AnchorState::Resolves));
}

/// At the record seam: one entity, two span rows and one
/// span-less row on one url artifact. A mixed content observation lands
/// on each row by its identity (A resolves, B span_absent, the span-less
/// row by the whole-document rule), and a hash-only observation updates
/// the span-less row alone, leaving the span rows byte for byte as they
/// were. The roster and both health axes count exactly what the report
/// counted.
#[test]
fn a_recorded_observation_lands_on_the_one_row_the_verify_adjudicated() {
    use crate::anchor::{
        AnchorInput, AnchorState, SuppliedObservationInput, validate_supplied_observations,
    };
    let (_tmp, _mem_dir, mut engine) = span_workspace();
    let clock_now = "2026-09-02T12:00:00Z";
    let page = "https://w.test/page";
    let text = "Alpha words here. Beta words there.";
    let mk = |span: Option<&str>, stability: &str| AnchorInput {
        artifact: Some(page.to_string()),
        grain: Some("url".to_string()),
        class: Some("anchored".to_string()),
        span: span.map(str::to_string),
        content: Some(text.to_string()),
        hash_stability: Some(stability.to_string()),
        ..Default::default()
    };
    let id = spec_with_anchors(
        &mut engine,
        "Three rows",
        vec![
            mk(Some("Alpha words"), "stable"),
            mk(Some("Beta words"), "stable"),
            mk(None, "stable"),
        ],
    );
    let doc_hash = crate::anchor::prepared_content_hash(text.as_bytes());
    let rows = |engine: &Engine| engine.entity_anchors_resolved(&id);
    let row = |rows: &[crate::engine::query::ResolvedAnchor], span: Option<&str>| {
        rows.iter()
            .find(|r| r.anchor.span.as_deref() == span)
            .cloned()
            .unwrap()
    };
    let counts = |engine: &Engine| -> (usize, usize, usize, u64, u64) {
        let report = engine.verify_mem_anchors("specs").unwrap();
        let roster = engine
            .mem_anchors_resolved("specs")
            .iter()
            .filter(|(_, r)| r.state == Some(AnchorState::SpanAbsent))
            .count();
        let axis = crate::ops::health::health_anchors_axis(engine, None);
        let open = crate::ops::health::health_open_questions_axis(engine, Some("specs"));
        (
            report.span_absent,
            report.figure.count_for_assertions(),
            roster,
            axis["specs"]["span_absent"].as_u64().unwrap(),
            open["specs"]["anchors_span_absent"]["count"]
                .as_u64()
                .unwrap(),
        )
    };

    // Mixed observation: A present, B gone, the whole document changed.
    let changed = "Alpha words here. Gamma words there.";
    let changed_hash = crate::anchor::prepared_content_hash(changed.as_bytes());
    let supplied = validate_supplied_observations(
        &[SuppliedObservationInput {
            artifact: Some(page.into()),
            content: Some(changed.into()),
            ..Default::default()
        }],
        clock_now,
    )
    .unwrap();
    let report = engine.verify_mem_anchors_with("specs", &supplied).unwrap();
    assert_eq!(
        (
            report.span_absent,
            report.drifted,
            report.figure.count_for_assertions()
        ),
        (1, 1, 1),
        "A resolves, B span_absent, the whole-document row drifts: {:?}",
        report.anchors
    );
    assert_eq!(report.recordable_observations.len(), 3);
    assert_eq!(
        engine
            .record_anchor_observations("specs", &report.recordable_observations, None)
            .unwrap(),
        3
    );
    let after = rows(&engine);
    let obs = |span: Option<&str>| row(&after, span).anchor.last_observed.clone().unwrap();
    assert_eq!(obs(Some("Alpha words")).state, AnchorState::Resolves);
    assert_eq!(obs(Some("Beta words")).state, AnchorState::SpanAbsent);
    assert_eq!(obs(None).state, AnchorState::Drifted);
    for span in [Some("Alpha words"), Some("Beta words"), None] {
        assert_eq!(obs(span).hash.as_deref(), Some(changed_hash.as_str()));
        assert_eq!(
            row(&after, span).anchor.hash.as_deref(),
            Some(doc_hash.as_str()),
            "the author baseline stays"
        );
    }
    assert_eq!(
        counts(&engine),
        (1, 1, 1, 1, 1),
        "one span_absent everywhere"
    );

    // Hash-only observation: the span rows stay byte for byte, the
    // span-less row takes the record.
    let supplied = validate_supplied_observations(
        &[SuppliedObservationInput {
            artifact: Some(page.into()),
            hash: Some(doc_hash.clone()),
            observed_at: Some("2026-09-02T13:00:00Z".into()),
            ..Default::default()
        }],
        clock_now,
    )
    .unwrap();
    let report = engine.verify_mem_anchors_with("specs", &supplied).unwrap();
    assert_eq!(report.recordable_observations.len(), 1);
    assert_eq!(report.recordable_observations[0].span, None);
    let state_of = |span: Option<&str>| {
        report
            .anchors
            .iter()
            .find(|a| a.span.as_deref() == span)
            .map(|a| (a.state.clone(), a.observation_supplied))
            .unwrap()
    };
    assert_eq!(state_of(Some("Alpha words")), ("resolves".into(), false));
    assert_eq!(state_of(Some("Beta words")), ("span_absent".into(), false));
    assert_eq!(state_of(None), ("resolves".into(), true));
    assert_eq!(
        engine
            .record_anchor_observations("specs", &report.recordable_observations, None)
            .unwrap(),
        1
    );
    let later = rows(&engine);
    assert_eq!(
        row(&later, Some("Alpha words")).anchor,
        row(&after, Some("Alpha words")).anchor,
        "span row A untouched"
    );
    assert_eq!(
        row(&later, Some("Beta words")).anchor,
        row(&after, Some("Beta words")).anchor,
        "span row B untouched"
    );
    let plain = row(&later, None).anchor.last_observed.unwrap();
    assert_eq!(plain.state, AnchorState::Resolves);
    assert_eq!(plain.at, "2026-09-02T13:00:00Z");
    assert_eq!(counts(&engine), (1, 2, 1, 1, 1));
}

fn roster_mount(mem: &str, storage: MountStorage, capability: MountCapability) -> Mount {
    Mount {
        mem: mem.to_string(),
        schema: Some(SchemaRef::new("default", semver::Version::new(1, 0, 0))),
        storage,
        capability,
        lifecycle: MountLifecycle::Eager,
        cross_linkable: true,
        migration_target: None,
        check: None,
    }
}

fn roster_folder_mount(root: &Path, mem: &str, capability: MountCapability) -> Mount {
    roster_mount(
        mem,
        MountStorage::Folder {
            path: root.join(mem),
        },
        capability,
    )
}

fn save_roster_mounts(root: &Path, mounts: Vec<Mount>) {
    use crate::workspace_store::WorkspaceStoreAdapter;
    crate::FileWorkspaceStore::new()
        .save_state(
            root,
            &crate::workspace::Workspace {
                mounts,
                settings: crate::workspace::WorkspaceSettings::default(),
            },
        )
        .unwrap();
}

fn try_create(engine: &mut Engine, mem: &str, title: &str) -> Result<(), String> {
    engine
        .create_entity_with_ctx(
            crate::engine::CreateEntityArgs {
                anchors: Vec::new(),
                mem: mem.to_string(),
                title: title.to_string(),
                entity_type: "spec".to_string(),
                sections: indexmap::IndexMap::from_iter([
                    ("identity".to_string(), "i".to_string()),
                    ("purpose".to_string(), "p".to_string()),
                ]),
                metadata: indexmap::IndexMap::new(),
                relations: Vec::new(),
                dry_run: false,
            },
            &crate::vcs::CommitContext::internal(),
        )
        .map(|_| ())
        .map_err(|e| e.code().to_string())
}

/// A read-only mount another process adds to the roster is served by
/// the next operation, reads and refuses writes, and stops being served
/// once its row is withdrawn: a read that was taken back is not served
/// until a restart.
#[test]
fn a_read_only_roster_row_is_followed_without_a_restart() {
    let (tmp, mut engine) = roster_fixture();
    let root = tmp.path();
    let dir = root.join("gamma");
    std::fs::create_dir_all(dir.join(".memstead")).unwrap();
    std::fs::write(
        dir.join(".memstead").join("config.json"),
        br#"{"format":1,"schema":"default@1.0.0"}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("three.md"),
        "---\ntype: spec\ncreated_date: 2026-01-01\nlast_modified: 2026-01-01\nlevel: M0\n---\n# Three\n\n## Identity\n\ngamma three\n\n## Purpose\n\nseed\n",
    )
    .unwrap();

    save_roster_mounts(
        root,
        vec![
            roster_folder_mount(root, "alpha", MountCapability::Write),
            roster_folder_mount(root, "beta", MountCapability::Write),
            roster_folder_mount(root, "gamma", MountCapability::ReadOnly),
        ],
    );
    let warnings = engine.reload_if_stale(None);
    let (added, removed) = roster_change(&warnings).expect("the new row is a change");
    assert_eq!(added, vec!["gamma".to_string()]);
    assert!(removed.is_empty());
    assert!(
        engine
            .get_entity(&crate::EntityId("gamma--three".into()))
            .is_some(),
        "the read-only mem's entity is served without a restart"
    );
    assert!(
        !engine.writable_mem_set().contains("gamma") && !engine.mem_router().is_writable("gamma"),
        "a read-only row never reads as writable"
    );
    assert!(engine.mem_router().is_visible("gamma"));
    assert_eq!(
        try_create(&mut engine, "gamma", "Refused"),
        Err("READ_ONLY_MOUNT".to_string())
    );

    // The read is withdrawn.
    save_roster_mounts(
        root,
        vec![
            roster_folder_mount(root, "alpha", MountCapability::Write),
            roster_folder_mount(root, "beta", MountCapability::Write),
        ],
    );
    let warnings = engine.reload_if_stale(None);
    let (added, removed) = roster_change(&warnings).expect("the withdrawal is a change");
    assert_eq!(removed, vec!["gamma".to_string()]);
    assert!(added.is_empty());
    assert!(
        engine
            .get_entity(&crate::EntityId("gamma--three".into()))
            .is_none(),
        "a withdrawn read is not served"
    );
    assert!(!engine.mem_router().is_visible("gamma"));
    assert_eq!(engine.unknown_mem_error("gamma").code(), "MEM_UNMOUNTED");
    assert!(
        engine.reload_if_stale(None).is_empty(),
        "reconciled once, quiet after"
    );
}

/// A row whose capability changes takes effect at the next operation,
/// in both directions, is reported, and never leaves the mem unserved.
#[test]
fn a_capability_change_remounts_and_never_unserves_the_mem() {
    let (tmp, mut engine) = roster_fixture();
    let root = tmp.path();
    assert_eq!(try_create(&mut engine, "beta", "Before"), Ok(()));

    // write -> read-only
    save_roster_mounts(
        root,
        vec![
            roster_folder_mount(root, "alpha", MountCapability::Write),
            roster_folder_mount(root, "beta", MountCapability::ReadOnly),
        ],
    );
    let warnings = engine.reload_if_stale(None);
    let (added, removed) = roster_change(&warnings).expect("the downgrade is reported");
    assert_eq!(removed, vec!["beta".to_string()]);
    assert_eq!(added, vec!["beta".to_string()]);
    assert_eq!(engine.mem_names(), vec!["alpha", "beta"], "never absent");
    assert!(
        engine
            .get_entity(&crate::EntityId("beta--two".into()))
            .is_some(),
        "reads are served under the new capability"
    );
    assert!(!engine.mem_router().is_writable("beta"));
    assert_eq!(
        try_create(&mut engine, "beta", "Refused"),
        Err("READ_ONLY_MOUNT".to_string())
    );
    assert_eq!(
        engine.unknown_mem_error("beta").code(),
        "UNKNOWN_MEM",
        "a remounted mem is not remembered as unmounted"
    );

    // read-only -> write
    save_roster_mounts(
        root,
        vec![
            roster_folder_mount(root, "alpha", MountCapability::Write),
            roster_folder_mount(root, "beta", MountCapability::Write),
        ],
    );
    let warnings = engine.reload_if_stale(None);
    let (added, removed) = roster_change(&warnings).expect("the upgrade is reported");
    assert_eq!(removed, vec!["beta".to_string()]);
    assert_eq!(added, vec!["beta".to_string()]);
    assert!(engine.mem_router().is_writable("beta"));
    assert_eq!(try_create(&mut engine, "beta", "After"), Ok(()));
}

/// Quarantine follows the roster for every capability: a read-only
/// archive row whose file is missing quarantines with boot's reason and
/// stays quarantined across later reconciliations, and a quarantined
/// mount takes its row's capability, so a later attach cannot restore an
/// access the roster withdrew.
#[test]
fn quarantined_rows_follow_the_roster_for_every_capability() {
    let (tmp, mut engine) = roster_fixture();
    let root = tmp.path();
    let cellar = roster_mount(
        "cellar",
        MountStorage::Archive {
            path: root.join("not-installed").join("cellar-0.1.0.mem"),
        },
        MountCapability::ReadOnly,
    );
    save_roster_mounts(
        root,
        vec![
            roster_folder_mount(root, "alpha", MountCapability::Write),
            roster_folder_mount(root, "beta", MountCapability::Write),
            cellar.clone(),
            roster_mount(
                "hollow",
                MountStorage::Folder {
                    path: root.join("does-not-exist"),
                },
                MountCapability::Write,
            ),
        ],
    );
    engine.reload_if_stale(None);
    let booted = Engine::from_workspace_root(root).unwrap();
    for name in ["cellar", "hollow"] {
        let reconciled = engine
            .quarantine_reason(name)
            .unwrap_or_else(|| panic!("{name} is quarantined, not mounted empty and not dropped"));
        let at_boot = booted
            .quarantine_reason(name)
            .unwrap_or_else(|| panic!("boot quarantines {name} too"));
        assert_eq!(reconciled.reason_code, at_boot.reason_code, "{name}");
        assert_eq!(reconciled.reason_message, at_boot.reason_message, "{name}");
        assert!(!engine.mem_names().contains(&name));
    }

    // A later change elsewhere in the roster: the read-only quarantined
    // row stands, and the writable one that turned read-only follows.
    save_roster_mounts(
        root,
        vec![
            roster_folder_mount(root, "alpha", MountCapability::Write),
            cellar,
            roster_mount(
                "hollow",
                MountStorage::Folder {
                    path: root.join("does-not-exist"),
                },
                MountCapability::ReadOnly,
            ),
        ],
    );
    let warnings = engine.reload_if_stale(None);
    let (_, removed) = roster_change(&warnings).expect("beta leaving is a change");
    assert_eq!(removed, vec!["beta".to_string()]);
    assert!(
        engine.quarantine_reason("cellar").is_some(),
        "a quarantined read-only row is not dropped while its row stands"
    );
    let hollow = engine
        .quarantined_mems()
        .iter()
        .find(|q| q.mount.mem == "hollow")
        .expect("still quarantined");
    assert_eq!(hollow.mount.capability, MountCapability::ReadOnly);
}

/// A mem-settings write that is itself the first operation after a
/// capability change judges writability on the roster as it stands: it
/// refuses once the roster says read-only and lands once the roster
/// says write, with no other operation in between to reconcile first.
#[test]
fn a_settings_write_right_after_a_capability_change_sees_the_new_capability() {
    let (tmp, mut engine) = roster_fixture();
    let root = tmp.path();
    let read_only = |root: &Path| {
        save_roster_mounts(
            root,
            vec![
                roster_folder_mount(root, "alpha", MountCapability::Write),
                roster_folder_mount(root, "beta", MountCapability::ReadOnly),
            ],
        )
    };
    let writable = |root: &Path| {
        save_roster_mounts(
            root,
            vec![
                roster_folder_mount(root, "alpha", MountCapability::Write),
                roster_folder_mount(root, "beta", MountCapability::Write),
            ],
        )
    };

    // Each verb in turn: downgraded, it refuses as the first operation;
    // upgraded again, it lands as the first operation.
    read_only(root);
    let err = engine
        .set_mem_version("beta", semver::Version::new(0, 2, 0), None)
        .expect_err("read-only on the roster");
    assert_eq!(err.code(), "READ_ONLY_MOUNT", "{err}");
    writable(root);
    engine
        .set_mem_version("beta", semver::Version::new(0, 2, 0), None)
        .expect("writable on the roster again: the version write lands at once");

    read_only(root);
    let err = engine
        .set_mem_description("beta", Some("a description".to_string()), None)
        .expect_err("read-only on the roster");
    assert_eq!(err.code(), "READ_ONLY_MOUNT", "{err}");
    writable(root);
    engine
        .set_mem_description("beta", Some("a description".to_string()), None)
        .expect("writable on the roster again: the description write lands at once");

    read_only(root);
    let err = engine
        .set_review_mark("beta", None, None)
        .expect_err("read-only on the roster");
    assert_eq!(err.code(), "READ_ONLY_MOUNT", "{err}");
    writable(root);
    engine
        .set_review_mark("beta", None, None)
        .expect("writable on the roster again: the review mark write lands at once");
}

/// A quarantined mem that comes back into service through its own
/// reload attaches under the capability the roster gives it now, also
/// when no reconciliation ran between the roster change and the reload.
#[test]
fn a_quarantined_mem_reattaches_under_the_rosters_current_capability() {
    let (tmp, mut engine) = roster_fixture();
    let root = tmp.path();
    let hollow = |capability| {
        roster_mount(
            "hollow",
            MountStorage::Folder {
                path: root.join("hollow"),
            },
            capability,
        )
    };
    save_roster_mounts(
        root,
        vec![
            roster_folder_mount(root, "alpha", MountCapability::Write),
            roster_folder_mount(root, "beta", MountCapability::Write),
            hollow(MountCapability::Write),
        ],
    );
    engine.reload_if_stale(None);
    assert!(
        engine.quarantine_reason("hollow").is_some(),
        "no storage yet: quarantined"
    );

    // The roster withdraws the write, the storage appears, and the mem's
    // own reload is the very next call.
    save_roster_mounts(
        root,
        vec![
            roster_folder_mount(root, "alpha", MountCapability::Write),
            roster_folder_mount(root, "beta", MountCapability::Write),
            hollow(MountCapability::ReadOnly),
        ],
    );
    std::fs::create_dir_all(root.join("hollow").join(".memstead")).unwrap();
    std::fs::write(
        root.join("hollow").join(".memstead").join("config.json"),
        br#"{"format":1,"schema":"default@1.0.0"}"#,
    )
    .unwrap();
    engine
        .reload_one_mem("hollow")
        .expect("the storage is there: the mem attaches");
    assert!(engine.quarantine_reason("hollow").is_none());
    assert!(
        !engine.mem_router().is_writable("hollow"),
        "attached under the roster's capability, not the one it was quarantined with"
    );
    assert_eq!(
        try_create(&mut engine, "hollow", "Refused"),
        Err("READ_ONLY_MOUNT".to_string())
    );
}

/// A schema-pin change is a write a read-only mount refuses, also when
/// the mount sits in quarantine: the repair path never writes a pin into
/// storage the roster lets this workspace only read.
#[test]
fn a_pin_change_on_a_quarantined_read_only_mount_is_refused() {
    let (tmp, mut engine) = roster_fixture();
    let root = tmp.path();
    // The roster withdraws the write and, in the same moment, the mem's
    // own pin becomes unresolvable: the remount ends in quarantine.
    save_roster_mounts(
        root,
        vec![
            roster_folder_mount(root, "alpha", MountCapability::Write),
            roster_folder_mount(root, "beta", MountCapability::ReadOnly),
        ],
    );
    let config = root.join("beta").join(".memstead").join("config.json");
    std::fs::write(&config, br#"{"format":1,"schema":"nosuch@9.9.9"}"#).unwrap();

    let err = engine
        .set_mem_schema(
            "beta",
            &SchemaRef::new("default", semver::Version::new(1, 1, 0)),
        )
        .expect_err("the first call after the change is the pin write, and it is refused");
    assert_eq!(err.code(), "READ_ONLY_MOUNT", "{err}");
    assert_eq!(
        std::fs::read(&config).unwrap(),
        br#"{"format":1,"schema":"nosuch@9.9.9"}"#,
        "nothing was written into the read-only mem"
    );
    assert!(
        engine.quarantine_reason("beta").is_some(),
        "the mem stays quarantined with its reason, never absent"
    );

    // A quarantined mount the roster turns read-only without a
    // reconciliation in between refuses just the same.
    save_roster_mounts(
        root,
        vec![
            roster_folder_mount(root, "alpha", MountCapability::Write),
            roster_folder_mount(root, "beta", MountCapability::Write),
        ],
    );
    engine.reload_if_stale(None);
    assert!(engine.quarantine_reason("beta").is_some());
    save_roster_mounts(
        root,
        vec![
            roster_folder_mount(root, "alpha", MountCapability::Write),
            roster_folder_mount(root, "beta", MountCapability::ReadOnly),
        ],
    );
    let err = engine
        .set_mem_schema(
            "beta",
            &SchemaRef::new("default", semver::Version::new(1, 1, 0)),
        )
        .expect_err("read-only on the roster");
    assert_eq!(err.code(), "READ_ONLY_MOUNT", "{err}");
    assert_eq!(
        std::fs::read(&config).unwrap(),
        br#"{"format":1,"schema":"nosuch@9.9.9"}"#
    );

    // Writable on the roster again, the repair path works as before.
    save_roster_mounts(
        root,
        vec![
            roster_folder_mount(root, "alpha", MountCapability::Write),
            roster_folder_mount(root, "beta", MountCapability::Write),
        ],
    );
    engine
        .set_mem_schema(
            "beta",
            &SchemaRef::new("default", semver::Version::new(1, 0, 0)),
        )
        .expect("a writable quarantined mem is repinned");
    assert!(engine.quarantine_reason("beta").is_none());
}

/// The roster fixture's workspace with a `[mutations]` table added, and
/// a fresh engine booted over it.
fn lock_timeout_fixture(mutations: &str) -> (TempDir, Engine) {
    let (tmp, _) = roster_fixture();
    let toml = tmp.path().join(".memstead").join("workspace.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str("\n[mutations]\n");
    text.push_str(mutations);
    text.push('\n');
    std::fs::write(&toml, text).unwrap();
    let engine = Engine::from_workspace_root(tmp.path()).expect("the workspace boots");
    (tmp, engine)
}

/// Another writer: its own engine on its own thread takes the write
/// lock of the named mems, says so, and lets go when told to.
fn hold_write_lock(
    root: &Path,
    mems: &'static [&'static str],
) -> (std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>) {
    let (held_tx, held_rx) = std::sync::mpsc::channel();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let root = root.to_path_buf();
    let handle = std::thread::spawn(move || {
        let mut other = Engine::from_workspace_root(&root).unwrap();
        let guard = other.lock_mems_for_write(mems).unwrap();
        held_tx.send(()).unwrap();
        let _ = go_rx.recv();
        drop(guard);
    });
    held_rx.recv().unwrap();
    (go_tx, handle)
}

/// While another writer holds a mem's write lock, a write under a
/// deadline refuses `WRITE_LOCK_TIMEOUT` after about that long, names
/// the mem and the wait, and writes nothing; once the holder lets go
/// the write lands. A write over two mems that times out on the second
/// holds neither afterwards.
#[test]
fn a_held_write_lock_refuses_the_waiting_write_after_the_deadline() {
    let (tmp, mut engine) = lock_timeout_fixture("write_lock_timeout_secs = 1");
    let root = tmp.path();
    let (go, holder) = hold_write_lock(root, &["beta"]);

    let started = std::time::Instant::now();
    let err = engine
        .create_entity_with_ctx(
            crate::engine::CreateEntityArgs {
                anchors: Vec::new(),
                mem: "beta".to_string(),
                title: "Blocked".to_string(),
                entity_type: "spec".to_string(),
                sections: indexmap::IndexMap::from_iter([
                    ("identity".to_string(), "i".to_string()),
                    ("purpose".to_string(), "p".to_string()),
                ]),
                metadata: indexmap::IndexMap::new(),
                relations: Vec::new(),
                dry_run: false,
            },
            &crate::vcs::CommitContext::internal(),
        )
        .expect_err("the lock is held elsewhere");
    let waited = started.elapsed();
    assert_eq!(err.code(), "WRITE_LOCK_TIMEOUT", "{err}");
    match &err {
        EngineError::WriteLockTimeout { mem, waited_ms } => {
            assert_eq!(mem, "beta");
            assert!(*waited_ms >= 1000, "waited_ms {waited_ms}");
        }
        other => panic!("expected WriteLockTimeout, got {other:?}"),
    }
    assert_eq!(err.details()["mem"], "beta");
    assert!(err.details()["waited_ms"].as_u64().unwrap() >= 1000);
    assert!(
        waited >= std::time::Duration::from_secs(1) && waited < std::time::Duration::from_secs(10),
        "waited {waited:?}"
    );
    assert!(
        !root.join("beta").join("blocked.md").exists(),
        "a refused write leaves the mem as it was"
    );

    // Two mems, the second one held: the write refuses naming it, and
    // the first mem's lock is free again, which another writer proves.
    let err = engine
        .lock_mems_for_write(&["alpha", "beta"])
        .map(|_| ())
        .expect_err("beta is held elsewhere");
    assert_eq!(err.code(), "WRITE_LOCK_TIMEOUT", "{err}");
    let third_root = root.to_path_buf();
    let third = std::thread::spawn(move || {
        let mut other = Engine::from_workspace_root(&third_root).unwrap();
        let started = std::time::Instant::now();
        let result = other.lock_mems_for_write(&["alpha"]).map(|_| ());
        (result.map_err(|e| e.code().to_string()), started.elapsed())
    });
    let (result, took) = third.join().unwrap();
    assert_eq!(result, Ok(()), "alpha's lock was given back");
    assert!(
        took < std::time::Duration::from_millis(900),
        "took {took:?}"
    );

    // The holder lets go: the same write lands.
    go.send(()).unwrap();
    holder.join().unwrap();
    assert_eq!(try_create(&mut engine, "beta", "Blocked"), Ok(()));
    assert!(root.join("beta").join("blocked.md").exists());
}

/// With the setting at `0` a write waits for the holder as long as it
/// takes and does not refuse.
#[test]
fn a_write_lock_timeout_of_zero_waits_without_bound() {
    let (tmp, mut engine) = lock_timeout_fixture("write_lock_timeout_secs = 0");
    assert_eq!(engine.settings().mutations.write_lock_timeout(), None);
    let (go, holder) = hold_write_lock(tmp.path(), &["beta"]);
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        go.send(()).unwrap();
    });
    let started = std::time::Instant::now();
    assert_eq!(try_create(&mut engine, "beta", "Patient"), Ok(()));
    assert!(started.elapsed() >= std::time::Duration::from_millis(1200));
    releaser.join().unwrap();
    holder.join().unwrap();
}

/// The deadline is read from `[mutations] write_lock_timeout_secs`, is
/// 30 seconds when the key is absent, and a value that is not a
/// non-negative whole number refuses when the configuration is loaded,
/// naming the key.
#[test]
fn the_write_lock_timeout_is_a_workspace_setting_and_refuses_a_bad_value() {
    let (_tmp, engine) = roster_fixture();
    assert_eq!(
        engine.settings().mutations.write_lock_timeout(),
        Some(std::time::Duration::from_secs(30)),
        "absent: thirty seconds"
    );
    let (_tmp, engine) = lock_timeout_fixture("write_lock_timeout_secs = 7");
    assert_eq!(
        engine.settings().mutations.write_lock_timeout(),
        Some(std::time::Duration::from_secs(7))
    );

    for bad in [
        "write_lock_timeout_secs = -1",
        "write_lock_timeout_secs = \"soon\"",
        "write_lock_timeout_secs = 1.5",
        "write_lock_timeout_secs = true",
    ] {
        let (tmp, _) = roster_fixture();
        let toml = tmp.path().join(".memstead").join("workspace.toml");
        let mut text = std::fs::read_to_string(&toml).unwrap();
        text.push_str("\n[mutations]\n");
        text.push_str(bad);
        text.push('\n');
        std::fs::write(&toml, text).unwrap();
        let err = match Engine::from_workspace_root(tmp.path()) {
            Ok(_) => panic!("`{bad}` must refuse at load, not fall back to a default"),
            Err(e) => e,
        };
        let message = err.to_string();
        assert!(
            message.contains("write_lock_timeout_secs"),
            "`{bad}`: the refusal names the key: {message}"
        );
    }
}

/// One operation of `caller` on the roster fixture's engine: a reload,
/// optionally a create, and the notices the operation hands out.
fn caller_operation(
    engine: &mut Engine,
    caller: &str,
    create: Option<(&str, &str)>,
) -> Vec<crate::ops::MemChangedNotice> {
    let mut op =
        crate::OperationScope::begin_as(engine, crate::engine::callers::CallerKey::new(caller));
    op.reload_if_stale(None);
    if let Some((mem, title)) = create {
        assert_eq!(try_create(&mut op, mem, title), Ok(()));
    }
    let (_, notices) = op.finish();
    notices
}

/// The engine's memory of callers is bounded: past the cap the least
/// recently used caller is forgotten, and when it returns it reads as a
/// first contact. Its operation succeeds, it is told nothing about what
/// happened while it was away, and no stale delta reaches it later.
#[test]
fn the_callers_the_engine_remembers_are_capped_and_a_forgotten_one_starts_over() {
    use crate::engine::callers::MAX_TRACKED_CALLERS;
    let (_tmp, mut engine) = roster_fixture();

    assert!(caller_operation(&mut engine, "first", None).is_empty());
    // Something `first` has not seen yet, written by another caller.
    assert!(caller_operation(&mut engine, "writer", Some(("beta", "While Away"))).is_empty());

    // Enough further callers to push `first` out.
    for n in 0..MAX_TRACKED_CALLERS {
        assert!(caller_operation(&mut engine, &format!("crowd-{n}"), None).is_empty());
    }
    assert!(
        engine.callers.tracked() <= MAX_TRACKED_CALLERS + 1,
        "the cap holds, the default caller aside: {}",
        engine.callers.tracked()
    );

    // `first` returns: a first contact again, so nothing about the write
    // it missed, and its operation is an ordinary success.
    assert!(
        caller_operation(&mut engine, "first", None).is_empty(),
        "a forgotten caller is told nothing on its return"
    );
    assert!(caller_operation(&mut engine, "first", None).is_empty());

    // From here on it is told like anyone else, and only about what is new.
    assert!(caller_operation(&mut engine, "writer", Some(("beta", "After Return"))).is_empty());
    let notices = caller_operation(&mut engine, "first", None);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].mem, "beta");
    let listed = serde_json::to_value(&notices[0]).unwrap().to_string();
    assert!(listed.contains("beta--after-return"), "{listed}");
    assert!(
        !listed.contains("beta--while-away"),
        "nothing from before its return: {listed}"
    );
}

/// The workspace's write-lock deadline reaches every backend the engine
/// serves, for the wait of a load and of a direct read: the configured
/// seconds, the default when the key is absent, no bound for `0`, and
/// the new value when the settings change.
#[test]
fn the_write_lock_deadline_reaches_every_backend_the_engine_serves() {
    let waits = |engine: &Engine| -> Vec<Option<Option<std::time::Duration>>> {
        engine
            .mounts
            .iter()
            .map(|m| m.backend.lock_wait())
            .collect()
    };
    let secs = |n: u64| Some(Some(std::time::Duration::from_secs(n)));

    let (_tmp, mut engine) = lock_timeout_fixture("write_lock_timeout_secs = 7");
    assert_eq!(waits(&engine), vec![secs(7), secs(7)]);
    // Every backend the engine builds after boot comes from one place,
    // and carries the deadline from there.
    let mount = engine.mounts[0].mount.clone();
    assert_eq!(
        engine.instantiate_backend(&mount).unwrap().lock_wait(),
        secs(7)
    );
    let mut settings = engine.settings().clone();
    settings.mutations.write_lock_timeout_secs = Some(3);
    engine.set_settings(settings);
    assert_eq!(waits(&engine), vec![secs(3), secs(3)]);
    assert_eq!(
        engine.instantiate_backend(&mount).unwrap().lock_wait(),
        secs(3)
    );

    let (_tmp, engine) = lock_timeout_fixture("");
    assert_eq!(
        waits(&engine),
        vec![secs(crate::workspace::MutationsSection::DEFAULT_WRITE_LOCK_TIMEOUT_SECS); 2]
    );
    let (_tmp, engine) = lock_timeout_fixture("write_lock_timeout_secs = 0");
    assert_eq!(waits(&engine), vec![Some(None), Some(None)]);
}

/// A backend a caller built itself and hands to a mount registration
/// is told the workspace's deadline like one the engine builds.
#[test]
fn a_backend_handed_to_a_mount_registration_is_told_the_deadline() {
    let (tmp, mut engine) = lock_timeout_fixture("write_lock_timeout_secs = 7");
    let wait_of = |engine: &Engine, mem: &str| {
        engine
            .mounts
            .iter()
            .find(|m| m.mount.mem == mem)
            .map(|m| m.backend.lock_wait())
    };
    let mount = engine
        .mounts
        .iter()
        .find(|m| m.mount.mem == "beta")
        .unwrap()
        .mount
        .clone();
    engine.unregister_writable_mem("beta").unwrap();
    let backend = Box::new(crate::storage::filesystem::FilesystemBackend::new(
        tmp.path().join("beta"),
    ));
    assert_eq!(
        backend.lock_wait(),
        Some(Some(std::time::Duration::from_secs(
            crate::workspace::MutationsSection::DEFAULT_WRITE_LOCK_TIMEOUT_SECS
        ))),
        "nobody told it yet"
    );
    engine
        .register_writable_mem(mount, backend, crate::mem::MemOrigin::ExplicitToml)
        .unwrap();
    assert_eq!(
        wait_of(&engine, "beta"),
        Some(Some(Some(std::time::Duration::from_secs(7))))
    );
}

/// A mem is out of service because another process holds its write
/// lock over a commit it has not applied. A schema pin switch is the
/// repair verb of a quarantined mem and writes the mem's config: it
/// takes the mem's write lock first, and while that lock is held
/// elsewhere it refuses `WRITE_LOCK_TIMEOUT` with nothing changed, in
/// the mem's files or on the roster. Once the lock is free the same
/// call repairs the mem.
#[test]
fn a_pin_switch_on_a_quarantined_mem_does_not_write_beside_the_lock_holder() {
    let (tmp, first) = lock_timeout_fixture("write_lock_timeout_secs = 1");
    drop(first);
    let root = tmp.path();
    let mem = root.join("alpha");
    let staged = std::fs::read_to_string(mem.join("one.md"))
        .unwrap()
        .replace("# One", "# Late");
    std::fs::write(mem.join("late.md.tmp"), staged).unwrap();
    let (go, holder) = hold_write_lock(root, &["alpha"]);
    std::fs::write(
        mem.join(".memstead").join("commit.json"),
        r#"{"v":1,"ops":[{"op":"upsert","path":"late.md","tmp":"late.md.tmp"}],"ledger":[]}"#,
    )
    .unwrap();
    let mut engine = Engine::from_workspace_root(root).expect("the workspace boots");
    assert_eq!(engine.quarantined[0].reason_code, "COMMIT_NOT_APPLIED");

    let files = |dir: &Path| -> Vec<(std::path::PathBuf, Vec<u8>)> {
        let mut found = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    found.push((path.clone(), std::fs::read(&path).unwrap()));
                }
            }
        }
        found.sort();
        found
    };
    let before = files(&mem);
    let roster = std::fs::read(root.join(".memstead").join("state").join("mounts.json")).ok();
    let pin = SchemaRef::new("default", semver::Version::new(1, 0, 0));
    let started = std::time::Instant::now();
    let refused = engine
        .set_mem_schema("alpha", &pin)
        .expect_err("the mem's lock is held elsewhere");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(4),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(refused.code(), "WRITE_LOCK_TIMEOUT", "{refused}");
    assert_eq!(files(&mem), before, "nothing of the mem was written");
    assert_eq!(
        std::fs::read(root.join(".memstead").join("state").join("mounts.json")).ok(),
        roster,
        "the roster is as it was"
    );
    assert_eq!(engine.quarantined[0].reason_code, "COMMIT_NOT_APPLIED");

    go.send(()).unwrap();
    holder.join().unwrap();
    engine
        .set_mem_schema("alpha", &pin)
        .expect("with the lock free the repair brings the mem back");
    assert!(engine.quarantined.is_empty());
    assert!(
        engine
            .get_entity(&crate::EntityId("alpha--late".into()))
            .is_some()
    );
}

/// An engine that already serves a folder mem meets a commit another
/// process decided and did not apply, with that process still holding
/// the mem's write lock. The reload before the next operation waits no
/// longer than the deadline, the operation is refused, and the engine
/// keeps serving the state it had. Once the lock is free the next
/// operation completes the commit and serves it.
#[test]
fn a_running_engine_waits_for_a_held_lock_no_longer_than_the_deadline() {
    let (tmp, mut engine) = lock_timeout_fixture("write_lock_timeout_secs = 1");
    let root = tmp.path();
    let mem = root.join("alpha");
    let staged = std::fs::read_to_string(mem.join("one.md"))
        .unwrap()
        .replace("# One", "# Late");
    std::fs::write(mem.join("late.md.tmp"), staged).unwrap();
    let (go, holder) = hold_write_lock(root, &["alpha"]);
    std::fs::write(
        mem.join(".memstead").join("commit.json"),
        r#"{"v":1,"ops":[{"op":"upsert","path":"late.md","tmp":"late.md.tmp"}],"ledger":[]}"#,
    )
    .unwrap();

    let started = std::time::Instant::now();
    let warnings = engine.reload_if_stale(Some("alpha"));
    let waited = started.elapsed();
    assert!(waited < std::time::Duration::from_secs(4), "{waited:?}");
    let codes: Vec<&str> = warnings.iter().map(|w| w.code()).collect();
    assert!(
        engine
            .get_entity(&crate::EntityId("alpha--late".into()))
            .is_none(),
        "the unapplied commit is not served: {codes:?}"
    );
    assert!(
        engine
            .get_entity(&crate::EntityId("alpha--one".into()))
            .is_some(),
        "the state the engine had is"
    );
    assert!(mem.join(".memstead").join("commit.json").exists());

    // The readers that go to the mem's files beside the view: the change
    // feed refuses with the mem's typed condition under the workspace's
    // deadline, and the export refuses a mem that is whole only in part.
    let started = std::time::Instant::now();
    let feed = engine
        .changes_since("alpha", "", None)
        .expect_err("the feed is not read over an unapplied commit");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(4),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(feed.code(), "COMMIT_NOT_APPLIED", "{feed}");
    assert!(feed.to_string().contains("alpha"), "{feed}");
    assert!(feed.to_string().contains("wait of 1 s"), "{feed}");
    assert!(
        engine.export_mem_to_bytes("alpha").is_err(),
        "a mem with part of a commit in place is not exported"
    );

    go.send(()).unwrap();
    holder.join().unwrap();
    engine.reload_if_stale(Some("alpha"));
    assert!(
        engine
            .get_entity(&crate::EntityId("alpha--late".into()))
            .is_some(),
        "the next reload completes the commit"
    );
    assert!(!mem.join(".memstead").join("commit.json").exists());
}

/// A mem that a boot put out of service behind a held lock comes back
/// with a reload. The backend that reload builds waits the workspace's
/// deadline like the one the boot built, also for the reload's own load,
/// and holds that deadline afterwards.
#[test]
fn a_mem_that_comes_back_by_reload_waits_and_holds_the_workspace_deadline() {
    let (tmp, first) = lock_timeout_fixture("write_lock_timeout_secs = 1");
    drop(first);
    let root = tmp.path();
    let mem = root.join("alpha");
    let staged = std::fs::read_to_string(mem.join("one.md"))
        .unwrap()
        .replace("# One", "# Late");
    std::fs::write(mem.join("late.md.tmp"), staged).unwrap();
    let (go, holder) = hold_write_lock(root, &["alpha"]);
    std::fs::write(
        mem.join(".memstead").join("commit.json"),
        r#"{"v":1,"ops":[{"op":"upsert","path":"late.md","tmp":"late.md.tmp"}],"ledger":[]}"#,
    )
    .unwrap();

    // The boot waits the deadline once and puts the mem out of service.
    let started = std::time::Instant::now();
    let mut engine = Engine::from_workspace_root(root).expect("the workspace boots");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(4),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(engine.quarantined.len(), 1);
    assert_eq!(engine.quarantined[0].reason_code, "COMMIT_NOT_APPLIED");
    assert!(
        engine.quarantined[0].reason_message.contains("wait of 1 s"),
        "{}",
        engine.quarantined[0].reason_message
    );

    // The reload under the lock that is still held waits the same
    // deadline, not the default.
    let started = std::time::Instant::now();
    let refused = engine
        .reload_one_mem("alpha")
        .expect_err("the lock is still held");
    let waited = started.elapsed();
    assert!(
        waited < std::time::Duration::from_secs(4),
        "the reload waited {waited:?}"
    );
    assert!(refused.to_string().contains("wait of 1 s"), "{refused}");

    go.send(()).unwrap();
    holder.join().unwrap();
    engine
        .reload_one_mem("alpha")
        .expect("the reload completes the commit and brings the mem back");
    assert!(engine.quarantined.is_empty());
    assert!(
        engine
            .get_entity(&crate::EntityId("alpha--late".into()))
            .is_some()
    );
    for m in &engine.mounts {
        assert_eq!(
            m.backend.lock_wait(),
            Some(Some(std::time::Duration::from_secs(1))),
            "{}",
            m.mount.mem
        );
    }
}
