//! Burial on a real git-branch workspace: an entity deleted from a mem
//! whose storage keeps history leaves a record and stays readable,
//! findable and restorable through the engine. The fixtures are the
//! engine's own bland ones; every assertion names the behaviour a
//! caller sees.

use memstead_base::ops::{Query, SearchScope, WarningHint};
use memstead_base::vcs::{Actor, CommitContext};
use memstead_base::{
    CreateEntityArgs, DeleteEntityArgs, Engine, EngineError, EntityId, ExpectedHash,
    RenameEntityArgs, RetypeEntityArgs, UpdateEntityArgs,
};
use memstead_git_branch::test_support::init_real_mem_repo;
use memstead_git_branch::workspace_store::engine_from_workspace_root;
use tempfile::TempDir;

fn sections(identity: &str) -> indexmap::IndexMap<String, String> {
    let mut sections = indexmap::IndexMap::new();
    sections.insert("identity".to_string(), identity.to_string());
    sections.insert("purpose".to_string(), "seed purpose".to_string());
    sections
}

fn create_args(title: &str, identity: &str) -> CreateEntityArgs {
    CreateEntityArgs {
        anchors: Vec::new(),
        mem: "specs".to_string(),
        title: title.to_string(),
        entity_type: "spec".to_string(),
        sections: sections(identity),
        metadata: Default::default(),
        relations: Vec::new(),
        dry_run: false,
    }
}

fn create(engine: &mut Engine, title: &str, identity: &str) -> EntityId {
    engine
        .create_entity(create_args(title, identity), Actor::Cli, None, Some("made"))
        .expect("create lands")
        .id
}

fn delete(
    engine: &mut Engine,
    id: &EntityId,
    note: &str,
) -> Result<memstead_base::DeleteEntityOutcome, EngineError> {
    let expected_hash = ExpectedHash::from_token(
        engine
            .get_entity(id)
            .map(|entity| entity.content_hash.clone()),
    );
    engine.delete_entity(
        DeleteEntityArgs {
            id: id.clone(),
            expected_hash,
        },
        Actor::Cli,
        None,
        Some(note),
    )
}

fn update_args(id: &EntityId, hash: &str) -> UpdateEntityArgs {
    UpdateEntityArgs {
        id: id.clone(),
        expected_hash: ExpectedHash::Current(hash.to_string()),
        sections: [("identity".to_string(), "changed".to_string())]
            .into_iter()
            .collect(),
        append_sections: Default::default(),
        patch_sections: Default::default(),
        sections_unset: Vec::new(),
        metadata: Default::default(),
        metadata_unset: Vec::new(),
        dry_run: false,
        declare_relations: Vec::new(),
        anchors: Vec::new(),
        relations_unset: Vec::new(),
        anchors_unset: Vec::new(),
    }
}

fn search(
    engine: &Engine,
    term: &str,
    include_buried: bool,
) -> Vec<(String, Option<&'static str>)> {
    let scope = SearchScope {
        query: Some(Query {
            any: vec![term.to_string()],
            ..Default::default()
        }),
        include_buried,
        ..Default::default()
    };
    engine
        .search(&scope)
        .expect("search answers")
        .hits
        .into_iter()
        .map(|hit| (hit.id.to_string(), hit.layer))
        .collect()
}

fn workspace() -> (TempDir, Engine) {
    let tmp = TempDir::new().unwrap();
    init_real_mem_repo(tmp.path(), &[("specs", "default@1.0.0")]);
    let engine = engine_from_workspace_root(tmp.path()).expect("engine boots");
    (tmp, engine)
}

fn codes(warnings: &[WarningHint]) -> Vec<&'static str> {
    warnings.iter().map(|w| w.code()).collect()
}

/// Criterion: a delete on a mem with history leaves a record, the read
/// returns the sections it had, the history lists the burial and
/// reaches the creation.
#[test]
fn a_delete_buries_and_the_entity_reads_back_from_history() {
    let (tmp, mut engine) = workspace();
    let a = create(&mut engine, "Alpha", "alpha identity, worth one line");
    let before = engine.get_entity(&a).unwrap().sections.clone();

    let outcome = delete(&mut engine, &a, "left the front").expect("delete lands");
    assert!(outcome.buried, "a mem with history buries");

    let check = |engine: &Engine| {
        let view = engine.entity_view(&a).expect("a buried id answers");
        let buried = view.buried.expect("the view says it is buried");
        assert_eq!(
            view.entity.sections, before,
            "the last body, section by section"
        );
        assert_eq!(buried.body, memstead_base::burial::BuriedBody::Read);
        assert_eq!(buried.record.note.as_deref(), Some("left the front"));
        assert_eq!(buried.record.title, "Alpha");
        assert_eq!(buried.record.entity_type, "spec");
        assert_eq!(buried.record.summary, "alpha identity, worth one line");
        assert_ne!(
            buried.record.last_write, outcome.write_id,
            "the record names the write BEFORE the delete, the one that holds the body"
        );
        assert!(
            engine.get_entity(&a).is_none(),
            "nothing stands at the front"
        );

        let history = engine
            .entity_history("specs", a.as_ref(), None, None)
            .expect("the story of a buried entity reads on");
        let verbs: Vec<Option<&str>> = history.touches.iter().map(|t| t.verb.as_deref()).collect();
        assert_eq!(verbs, [Some("delete"), Some("create")], "newest first");
        assert!(matches!(
            history.story_start,
            memstead_base::StoryStart::Recorded
        ));
    };
    check(&engine);
    // The same from storage alone: a fresh engine over the workspace.
    drop(engine);
    let engine = engine_from_workspace_root(tmp.path()).expect("engine boots again");
    check(&engine);

    // An id that never existed is still not found.
    let err = engine.not_found("specs--never-was");
    assert_eq!(err.code(), "ENTITY_NOT_FOUND");
    assert!(
        engine
            .entity_view(&EntityId::new("specs", "never-was"))
            .is_none()
    );
}

/// Refusal complement: a buried entity is in no count and takes none of
/// the writes a live entity takes.
#[test]
fn a_buried_entity_is_in_no_count_and_takes_no_write() {
    let (_tmp, mut engine) = workspace();
    let a = create(&mut engine, "Alpha", "alpha identity");
    let b = create(&mut engine, "Beta", "beta identity");
    let hash = engine.get_entity(&a).unwrap().content_hash.clone();
    delete(&mut engine, &a, "left").expect("delete lands");

    assert_eq!(engine.status().entity_count, 1, "only Beta counts");
    assert!(
        search(&engine, "Alpha", false).is_empty(),
        "default search sees the front"
    );
    assert!(engine.stubs().is_empty(), "no stub stands for it");

    let (actor, note) = (Actor::Cli, Some("try"));
    let err = engine
        .update_entity(update_args(&a, &hash), actor, None, note)
        .unwrap_err();
    assert_eq!(err.code(), "ENTITY_BURIED", "update: {err}");
    let err = engine
        .rename_entity(
            RenameEntityArgs {
                id: a.clone(),
                new_title: "Alpha again".to_string(),
                expected_hash: ExpectedHash::Current(hash.clone()),
            },
            actor,
            None,
            note,
        )
        .unwrap_err();
    assert_eq!(err.code(), "ENTITY_BURIED", "rename: {err}");
    let err = engine
        .retype_entity(
            RetypeEntityArgs {
                id: a.clone(),
                target_type: "memo".to_string(),
                expected_hash: ExpectedHash::Current(hash.clone()),
                section_map: Default::default(),
                drop_metadata: Vec::new(),
                dry_run: false,
            },
            actor,
            None,
            note,
        )
        .unwrap_err();
    assert_eq!(err.code(), "ENTITY_BURIED", "retype: {err}");
    let err = engine
        .relate(&a, &b, "DEPENDS_ON", false, &CommitContext::internal())
        .unwrap_err();
    assert_eq!(
        err.code(),
        "ENTITY_BURIED",
        "an edge from a buried entity: {err}"
    );
    let err = delete(&mut engine, &a, "again").unwrap_err();
    assert_eq!(err.code(), "ENTITY_BURIED", "a second delete: {err}");
}

/// Criterion: search reaches the buried layer only when asked, and only
/// through what the record keeps.
#[test]
fn search_reaches_the_buried_layer_only_when_asked() {
    let (_tmp, mut engine) = workspace();
    let a = create(&mut engine, "Alpha", "lead line of alpha");
    create(&mut engine, "Beta", "beta identity");
    // A second section's word is in the body and not in the record.
    let hash = engine.get_entity(&a).unwrap().content_hash.clone();
    let mut args = update_args(&a, &hash);
    args.sections = [("purpose".to_string(), "bodyonlyword here".to_string())]
        .into_iter()
        .collect();
    engine
        .update_entity(args, Actor::Cli, None, Some("body word"))
        .expect("update lands");
    assert_eq!(
        search(&engine, "bodyonlyword", false).len(),
        1,
        "live, the body is indexed"
    );
    delete(&mut engine, &a, "left").expect("delete lands");

    assert!(search(&engine, "Alpha", false).is_empty());
    assert_eq!(
        search(&engine, "Alpha", true),
        [(a.to_string(), Some("buried"))],
        "found by title, marked with its layer"
    );
    assert_eq!(
        search(&engine, "lead", true),
        [(a.to_string(), Some("buried"))],
        "found by the one-line summary"
    );
    assert!(
        search(&engine, "bodyonlyword", true).is_empty(),
        "a word only the body holds finds nothing: the body is not read"
    );
    // Every hit names its layer once the layer is asked for.
    let both = engine
        .search(&SearchScope {
            include_buried: true,
            ..Default::default()
        })
        .unwrap();
    let layers: Vec<(String, Option<&str>)> = both
        .hits
        .iter()
        .map(|h| (h.id.to_string(), h.layer))
        .collect();
    assert_eq!(
        layers,
        [
            ("specs--beta".to_string(), Some("front")),
            ("specs--alpha".to_string(), Some("buried")),
        ]
    );
    let facets = both.facets.unwrap();
    assert_eq!(facets.by_layer.get("front"), Some(&1));
    assert_eq!(facets.by_layer.get("buried"), Some(&1));
    // And none without it: no layer on a hit, no facet.
    let front = engine.search(&SearchScope::default()).unwrap();
    assert!(front.hits.iter().all(|h| h.layer.is_none()));
    assert!(front.facets.unwrap().by_layer.is_empty());
}

/// Criterion: a create onto a buried id restores through the write gate.
#[test]
fn a_create_onto_a_buried_id_restores_it() {
    let (tmp, mut engine) = workspace();
    let a = create(&mut engine, "Alpha", "alpha identity");
    delete(&mut engine, &a, "left the front").expect("delete lands");

    // A rehearsal announces the adoption and changes nothing.
    let mut rehearsal = create_args("Alpha", "alpha identity");
    rehearsal.dry_run = true;
    let rehearsed = engine
        .create_entity(rehearsal, Actor::Cli, None, Some("back"))
        .expect("rehearsal answers");
    assert_eq!(codes(&rehearsed.warnings), ["BURIED_ID_ADOPTED"]);
    assert!(
        engine.burial(&a).is_some(),
        "the record stands after a rehearsal"
    );

    // Content the schema refuses does not restore.
    let mut bad = create_args("Alpha", "alpha identity");
    bad.sections
        .insert("no_such_section".to_string(), "x".to_string());
    let err = engine
        .create_entity(bad, Actor::Cli, None, Some("back"))
        .unwrap_err();
    assert_eq!(err.code(), "UNKNOWN_SECTION");
    assert!(
        engine.burial(&a).is_some(),
        "the record stands after a refused create"
    );

    let restored = engine
        .create_entity(
            create_args("Alpha", "alpha identity"),
            Actor::Cli,
            None,
            Some("back"),
        )
        .expect("restore lands");
    assert_eq!(restored.id, a);
    assert!(
        restored.warnings.iter().any(|w| matches!(
            w,
            WarningHint::BuriedIdAdopted { note: Some(n), pending: false, .. } if n == "left the front"
        )),
        "the adoption carries the record's note: {:?}",
        restored.warnings
    );
    let check = |engine: &Engine| {
        assert!(engine.burial(&a).is_none(), "the record is gone");
        let view = engine.entity_view(&a).unwrap();
        assert!(
            view.buried.is_none() && !view.entity.stub,
            "a live entity again"
        );
        let history = engine
            .entity_history("specs", a.as_ref(), None, None)
            .unwrap();
        let verbs: Vec<Option<&str>> = history.touches.iter().map(|t| t.verb.as_deref()).collect();
        assert_eq!(
            verbs,
            [Some("create"), Some("delete"), Some("create")],
            "both lives and the burial between them"
        );
    };
    check(&engine);
    drop(engine);
    check(&engine_from_workspace_root(tmp.path()).unwrap());
}

/// Criterion: an edge to a buried entity lands with a warning, resolves
/// and is no dangling link; the edges the buried entity held are gone.
#[test]
fn an_edge_to_a_buried_entity_lands_and_resolves() {
    let (tmp, mut engine) = workspace();
    let a = create(&mut engine, "Alpha", "alpha identity");
    let b = create(&mut engine, "Beta", "beta identity");
    let t = create(&mut engine, "Target", "target identity");
    engine
        .relate(&a, &t, "DEPENDS_ON", false, &CommitContext::internal())
        .expect("alpha depends on target while live");
    assert_eq!(engine.store().incoming(&t).len(), 1);
    delete(&mut engine, &a, "left").expect("delete lands");
    assert!(
        engine.store().incoming(&t).is_empty(),
        "the buried entity's outgoing edge left the live graph"
    );

    let related = engine
        .relate(&b, &a, "DEPENDS_ON", false, &CommitContext::internal())
        .expect("an edge to a buried entity lands");
    assert_eq!(codes(&related.warnings), ["EDGE_TARGET_BURIED"]);

    // A body wiki-link to it lands the same way.
    let mut c = create_args("Gamma", "gamma identity");
    c.sections.insert(
        "purpose".to_string(),
        "see [[alpha]] for the past".to_string(),
    );
    let made = engine
        .create_entity(c, Actor::Cli, None, Some("links"))
        .expect("a body link to a buried entity lands");
    assert_eq!(codes(&made.warnings), ["EDGE_TARGET_BURIED"]);

    let check = |engine: &Engine| {
        let beta = engine.get_entity(&b).unwrap();
        assert_eq!(engine.buried_targets_of(beta), [a.to_string()]);
        let stub = engine
            .get_entity(&a)
            .expect("a stub stands at the buried id");
        assert_eq!(
            stub.stub_kind,
            Some(memstead_base::entity::StubKind::Buried),
            "tagged as buried, also after a load"
        );
        assert!(!stub.is_open_stub());
        assert!(engine.stubs().is_empty(), "no unresolved reference");
        let dangling =
            memstead_base::ops::health::collect_dangling_links(engine.store(), Some("specs"));
        assert!(dangling.is_empty(), "nothing dangles: {dangling:?}");
        // The read of the id still answers with the body, not the stub.
        let view = engine.entity_view(&a).unwrap();
        assert!(view.buried.is_some());
        assert_eq!(view.entity.sections["identity"], "alpha identity");
        // No search of the front returns it, whatever the filter.
        for scope in [
            SearchScope::default(),
            SearchScope {
                stub: Some(true),
                ..Default::default()
            },
            SearchScope {
                query: Some(Query {
                    any: vec!["Beta".to_string()],
                    ..Default::default()
                }),
                expand_via: Some(vec!["DEPENDS_ON".to_string()]),
                ..Default::default()
            },
            SearchScope {
                related_to: Some(b.clone()),
                ..Default::default()
            },
        ] {
            let hits = engine.search(&scope).unwrap().hits;
            assert!(
                hits.iter().all(|h| h.id != a),
                "a front search returned the buried entity under {scope:?}"
            );
        }
    };
    check(&engine);
    drop(engine);
    check(&engine_from_workspace_root(tmp.path()).unwrap());
}

/// Criterion: an archive seals the records without bodies, installs,
/// resolves an edge to a buried entity and says the body is not carried.
#[test]
fn an_archive_seals_the_records_without_bodies() {
    let (tmp, mut engine) = workspace();
    let a = create(&mut engine, "Alpha", "alpha secretbodyword identity");
    let b = create(&mut engine, "Beta", "beta identity");
    delete(&mut engine, &a, "left").expect("delete lands");
    engine
        .relate(&b, &a, "DEPENDS_ON", false, &CommitContext::internal())
        .expect("beta cites the buried alpha");

    engine
        .set_mem_version("specs", semver::Version::new(1, 0, 0), None)
        .expect("version set");
    let out = tmp.path().join("specs.mem");
    engine.export_mem("specs", &out).expect("export");
    let bytes = std::fs::read(&out).unwrap();
    let entries = memstead_base::validator::archive::extract_entries(
        &bytes,
        &memstead_base::validator::ValidatorLimits::DEFAULT,
    )
    .expect("the archive validates");
    let sealed = memstead_base::burial::BurialSidecar::from_bytes(
        &entries.burials_bytes.expect("the records are sealed"),
    )
    .unwrap();
    assert!(sealed.get("alpha").is_some(), "keyed by slug");
    assert!(
        entries.markdown_files.iter().all(|m| m.path != "alpha.md"),
        "no body of the buried entity is a member"
    );

    let installed = Engine::from_archive_bytes(bytes).expect("the archive mounts");
    let mem = installed.mounts()[0].mem.clone();
    let alpha = EntityId::new(&mem, "alpha");
    let view = installed
        .entity_view(&alpha)
        .expect("the buried id answers");
    let buried = view.buried.expect("as buried");
    assert_eq!(buried.body, memstead_base::burial::BuriedBody::NotCarried);
    assert!(view.entity.sections.is_empty(), "no body is shown");
    assert_eq!(view.entity.title, "Alpha");
    let beta = installed.get_entity(&EntityId::new(&mem, "beta")).unwrap();
    assert_eq!(installed.buried_targets_of(beta), [alpha.to_string()]);
    assert!(
        memstead_base::ops::health::collect_dangling_links(installed.store(), Some(&mem))
            .is_empty()
    );
}
