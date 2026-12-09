//! Burial on a real git-branch workspace: an entity deleted from a mem
//! whose storage keeps history leaves a record and stays readable,
//! findable and restorable through the engine. The fixtures are the
//! engine's own bland ones; every assertion names the behaviour a
//! caller sees.

use memstead_base::ops::{Query, SearchScope, WarningHint};
use memstead_base::vcs::{Actor, CommitContext};
use memstead_base::{
    CreateEntityArgs, DeleteEntityArgs, Engine, EngineError, EntityId, ExpectedHash,
    RelateEntityArgs, RenameEntityArgs, RetypeEntityArgs, UpdateEntityArgs,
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
            successors: Vec::new(),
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
    // A buried record matches the way the front does: whole words,
    // case and diacritics folded.
    let cafe = create(&mut engine, "Café Ångström notes", "accented identity");
    delete(&mut engine, &cafe, "left").expect("delete lands");
    for term in ["cafe", "CAFÉ", "angstrom", "Ångström"] {
        assert_eq!(
            search(&engine, term, true),
            [(cafe.to_string(), Some("buried"))],
            "`{term}` finds the buried title as it would a live one"
        );
    }
    assert!(
        search(&engine, "angstr", true).is_empty(),
        "half a word finds nothing, as on the front"
    );
    // A term of several words is matched inside one field: "notes spec"
    // runs from the title's last word into the type, and is in neither.
    assert_eq!(
        search(&engine, "Ångström notes", true),
        [(cafe.to_string(), Some("buried"))]
    );
    assert!(
        search(&engine, "notes spec", true).is_empty(),
        "words that straddle two fields of the record match nothing"
    );
    assert!(
        search(&engine, "spec accented", true).is_empty(),
        "nor from the type into the summary"
    );
    // An asked search that finds nothing still says the layer was read.
    let none = engine
        .search(&SearchScope {
            query: Some(Query {
                any: vec!["nosuchwordanywhere".to_string()],
                ..Default::default()
            }),
            include_buried: true,
            ..Default::default()
        })
        .unwrap();
    assert!(none.hits.is_empty());
    let facets = none.facets.unwrap();
    assert_eq!(
        (facets.by_layer.get("front"), facets.by_layer.get("buried")),
        (Some(&0), Some(&0))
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
            (cafe.to_string(), Some("buried")),
        ],
        "the front first, then the buried"
    );
    let facets = both.facets.unwrap();
    assert_eq!(facets.by_layer.get("front"), Some(&1));
    assert_eq!(facets.by_layer.get("buried"), Some(&2));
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
    let z = create(&mut engine, "Zed", "zed anothersecretword identity");
    delete(&mut engine, &a, "a private remark").expect("delete lands");
    delete(&mut engine, &z, "another private remark").expect("delete lands");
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
        entries
            .burials_bytes
            .as_deref()
            .expect("the records are sealed"),
    )
    .unwrap();
    // The cited one is sealed, reduced to what its citation already
    // shows; the uncited one is no part of the archive.
    let alpha = sealed
        .get("alpha")
        .expect("the cited record is sealed, keyed by slug");
    assert_eq!(
        (alpha.title.as_str(), alpha.entity_type.as_str()),
        ("Alpha", "spec")
    );
    assert!(
        alpha.summary.is_empty()
            && alpha.note.is_none()
            && alpha.identity.is_none()
            && alpha.last_write.is_empty(),
        "{alpha:?}"
    );
    assert!(
        sealed.get("zed").is_none(),
        "an uncited buried entity is not sealed"
    );
    // Every member that carries prose, the provenance member included:
    // the newest note of a buried id is the note of its delete.
    let members: Vec<(&str, std::borrow::Cow<'_, str>)> = [
        ("burials", entries.burials_bytes.as_deref()),
        ("provenance", entries.provenance_bytes.as_deref()),
        ("checks", entries.checks_bytes.as_deref()),
        ("anchors", entries.anchors_bytes.as_deref()),
        ("proposals", entries.proposals_bytes.as_deref()),
    ]
    .into_iter()
    .filter_map(|(name, bytes)| Some((name, String::from_utf8_lossy(bytes?))))
    .collect();
    for word in ["secretbodyword", "anothersecretword", "private remark"] {
        assert!(
            !entries
                .markdown_files
                .iter()
                .any(|m| m.content.contains(word)),
            "`{word}` left with the archive in an entity"
        );
        for (name, text) in &members {
            assert!(
                !text.contains(word),
                "`{word}` left with the archive in the {name} member"
            );
        }
    }
    let provenance: serde_json::Value =
        serde_json::from_slice(entries.provenance_bytes.as_deref().expect("provenance")).unwrap();
    let named: Vec<&String> = provenance["entities"]
        .as_object()
        .expect("per-entity records")
        .keys()
        .collect();
    assert_eq!(
        named,
        ["beta"],
        "the provenance member names carried entities only"
    );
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

fn relate_args(from: &EntityId, to: &EntityId) -> RelateEntityArgs {
    RelateEntityArgs {
        source: from.clone(),
        expected_hash: None,
        rel_type: "DEPENDS_ON".to_string(),
        target: to.clone(),
        remove: false,
        description: None,
        dry_run: false,
    }
}

/// The routes that write several entries in one call say the same as
/// the single-entry call: an edge to a buried entity warns per entry,
/// a create onto a buried id announces the adoption, and a rehearsal
/// says both in the would-be form. Found by the first grade of the
/// criterion, which landed two such edges through a list without a word.
#[test]
fn the_batch_routes_carry_the_burial_notices() {
    let (_tmp, mut engine) = workspace();
    let a = create(&mut engine, "Alpha", "alpha identity");
    let b = create(&mut engine, "Beta", "beta identity");
    let c = create(&mut engine, "Gamma", "gamma identity");
    delete(&mut engine, &a, "left").expect("delete lands");

    let notices = |result: &memstead_base::ops::BatchResult| -> Vec<(String, bool)> {
        result
            .warnings
            .iter()
            .filter_map(|w| match w {
                WarningHint::EdgeTargetBuried { from, pending, .. } => {
                    Some((format!("edge from {from}"), *pending))
                }
                WarningHint::BuriedIdAdopted { id, pending, .. } => {
                    Some((format!("adopted {id}"), *pending))
                }
                _ => None,
            })
            .collect()
    };
    let two_edges = |engine: &Engine| {
        let _ = engine;
        vec![(relate_args(&b, &a), None), (relate_args(&c, &a), None)]
    };

    // batch relate: rehearsed, then real. Two entries, two notices.
    let rehearsed = engine
        .batch_relate(two_edges(&engine), Actor::Cli, None, true)
        .unwrap();
    assert!(rehearsed.applied);
    assert_eq!(
        notices(&rehearsed),
        [
            ("edge from specs--beta".to_string(), true),
            ("edge from specs--gamma".to_string(), true)
        ]
    );
    assert!(
        engine.store().outgoing(&b).is_empty(),
        "a rehearsal lands nothing"
    );
    let landed = engine
        .batch_relate(two_edges(&engine), Actor::Cli, None, false)
        .unwrap();
    assert_eq!(
        notices(&landed),
        [
            ("edge from specs--beta".to_string(), false),
            ("edge from specs--gamma".to_string(), false)
        ]
    );

    // batch create: a body link to the buried entity, and a create onto
    // the buried id itself.
    let mut linking = create_args("Delta", "delta identity");
    linking
        .sections
        .insert("purpose".to_string(), "see [[alpha]]".to_string());
    let rehearsed = engine
        .batch_create(vec![(linking.clone(), None)], Actor::Cli, None, true)
        .unwrap();
    assert!(rehearsed.applied, "{rehearsed:?}");
    assert_eq!(
        notices(&rehearsed),
        [("edge from specs--delta".to_string(), true)],
        "a link to the buried entity, rehearsed"
    );
    // Together with the restore of that very entity, the link points at
    // an entity the same batch brings back: only the adoption is news.
    let rehearsed = engine
        .batch_create(
            vec![
                (linking.clone(), None),
                (create_args("Alpha", "alpha again"), None),
            ],
            Actor::Cli,
            None,
            true,
        )
        .unwrap();
    assert!(rehearsed.applied, "{rehearsed:?}");
    assert_eq!(
        notices(&rehearsed),
        [("adopted specs--alpha".to_string(), true)]
    );
    assert!(engine.burial(&a).is_some(), "a rehearsal restores nothing");

    // batch update: an update that adds a body link to the buried
    // entity, on an entity that held no edge to it before (an edge it
    // already has is not announced a second time).
    let e = create(&mut engine, "Epsilon", "epsilon identity");
    let hash = engine.get_entity(&e).unwrap().content_hash.clone();
    let mut adds_link = update_args(&e, &hash);
    adds_link.sections = [("purpose".to_string(), "now see [[alpha]]".to_string())]
        .into_iter()
        .collect();
    let landed = engine
        .batch_update(vec![(adds_link, None)], Actor::Cli, None, false)
        .unwrap();
    assert!(landed.applied, "{landed:?}");
    assert_eq!(
        notices(&landed),
        [("edge from specs--epsilon".to_string(), false)],
        "{:?}",
        landed.warnings
    );

    // A second edge to a buried entity the updated entity already
    // relates to is a new edge, and is announced like the first: Beta
    // holds DEPENDS_ON to Alpha and now gains a body link.
    let hash = engine.get_entity(&b).unwrap().content_hash.clone();
    let mut second_edge = update_args(&b, &hash);
    second_edge.sections = [("purpose".to_string(), "past: [[alpha]]".to_string())]
        .into_iter()
        .collect();
    let landed = engine
        .update_entity(second_edge, Actor::Cli, None, Some("cites it too"))
        .unwrap();
    assert!(
        landed
            .warnings
            .iter()
            .any(|w| w.code() == "EDGE_TARGET_BURIED"),
        "{:?}",
        landed.warnings
    );

    // The real batch create: the link warns, the adoption restores.
    let landed = engine
        .batch_create(
            vec![(linking, None), (create_args("Alpha", "alpha again"), None)],
            Actor::Cli,
            None,
            false,
        )
        .unwrap();
    assert!(landed.applied, "{landed:?}");
    assert!(
        notices(&landed).contains(&("adopted specs--alpha".to_string(), false)),
        "{:?}",
        landed.warnings
    );
    assert!(engine.burial(&a).is_none(), "the batch create restored it");
    assert!(engine.get_entity(&a).is_some_and(|e| !e.stub));
}

/// A batch create onto a buried id removes the record in the commit
/// that writes the file, as the single create does. Found by the first
/// grade: the batch's placeholder for the id dropped the record from
/// the view before the write was staged, so storage kept it, and it
/// came back the moment the restored entity was renamed away.
#[test]
fn a_batch_restore_removes_the_record_from_storage() {
    let (tmp, mut engine) = workspace();
    let a = create(&mut engine, "Alpha", "alpha identity");
    delete(&mut engine, &a, "left").expect("delete lands");
    let landed = engine
        .batch_create(
            vec![(create_args("Alpha", "alpha again"), None)],
            Actor::Cli,
            None,
            false,
        )
        .unwrap();
    assert!(landed.applied, "{landed:?}");
    assert!(
        landed
            .warnings
            .iter()
            .any(|w| w.code() == "BURIED_ID_ADOPTED"),
        "{:?}",
        landed.warnings
    );

    // Vacate the id: nothing may stand behind it.
    let hash = engine.get_entity(&a).unwrap().content_hash.clone();
    engine
        .rename_entity(
            RenameEntityArgs {
                id: a.clone(),
                new_title: "Alpha moved".to_string(),
                expected_hash: ExpectedHash::Current(hash),
            },
            Actor::Cli,
            None,
            Some("moved"),
        )
        .expect("rename lands");
    for engine in [&engine, &engine_from_workspace_root(tmp.path()).unwrap()] {
        assert!(engine.burial(&a).is_none(), "no record came back");
        assert!(engine.entity_view(&a).is_none(), "the old id names nothing");
        assert!(
            search(engine, "Alpha", true)
                .iter()
                .all(|(_, layer)| *layer == Some("front"))
        );
    }
}

/// A rename onto the id of a buried entity is refused: it would put a
/// different entity where the buried one is addressed. Found by the
/// first grade, where such a rename landed and the mem could no longer
/// be exported.
#[test]
fn a_rename_onto_a_buried_id_is_refused() {
    let (tmp, mut engine) = workspace();
    let a = create(&mut engine, "Alpha", "alpha identity");
    let b = create(&mut engine, "Beta", "beta identity");
    delete(&mut engine, &a, "left").expect("delete lands");
    let hash = engine.get_entity(&b).unwrap().content_hash.clone();
    let err = engine
        .rename_entity(
            RenameEntityArgs {
                id: b.clone(),
                new_title: "Alpha".to_string(),
                expected_hash: ExpectedHash::Current(hash),
            },
            Actor::Cli,
            None,
            Some("takes the old title"),
        )
        .unwrap_err();
    assert_eq!(err.code(), "ENTITY_BURIED", "{err}");
    assert!(engine.get_entity(&b).is_some(), "Beta stands where it was");
    assert!(engine.burial(&a).is_some(), "the record stands");

    // The mem still exports, and the archive carries the record.
    engine
        .set_mem_version("specs", semver::Version::new(1, 0, 0), None)
        .expect("version set");
    let out = tmp.path().join("specs.mem");
    engine.export_mem("specs", &out).expect("export");
}

/// The text channel of a buried read names the write that last held
/// the body, and the provenance read answers for a buried id.
#[test]
fn the_text_of_a_buried_read_names_the_write_and_provenance_answers() {
    let (_tmp, mut engine) = workspace();
    let a = create(&mut engine, "Alpha", "alpha identity");
    delete(&mut engine, &a, "left").expect("delete lands");
    let view = engine.entity_view(&a).unwrap();
    let buried = view.buried.unwrap();
    let mut md = String::from("---\n_hash: abc\n---\n\n# Alpha\n");
    buried.mark_markdown(&mut md, "specs");
    assert!(
        md.contains(&format!("_buried_last_write: {}", buried.record.last_write)),
        "{md}"
    );
    assert!(md.starts_with("---\n_hash: abc\n_buried: "), "{md}");

    let provenance = engine
        .entity_provenance("specs", a.as_ref())
        .expect("the provenance of a buried entity reads");
    let json = serde_json::to_value(&provenance).unwrap();
    assert_eq!(json["created_by"]["verb"], "create", "{json}");
    assert_eq!(json["last_modified_by"]["verb"], "delete", "{json}");
}

/// A buried entity joins no two live entities: several that cite it are
/// not neighbours of each other for that, at any depth. A walk that
/// starts AT the buried id still finds who cites it. And a bare slug
/// that only a buried entity carries resolves to it.
#[test]
fn a_buried_entity_is_no_waypoint_and_a_bare_slug_finds_it() {
    let (_tmp, mut engine) = workspace();
    let a = create(&mut engine, "Alpha", "alpha identity");
    let b = create(&mut engine, "Beta", "beta identity");
    let c = create(&mut engine, "Gamma", "gamma identity");
    delete(&mut engine, &a, "left").expect("delete lands");
    for from in [&b, &c] {
        engine
            .relate(from, &a, "DEPENDS_ON", false, &CommitContext::internal())
            .expect("an edge to the buried entity lands");
    }

    let around = |engine: &Engine, anchor: &EntityId, depth: usize| -> Vec<String> {
        let mut ids: Vec<String> = engine
            .search(&SearchScope {
                related_to: Some(anchor.clone()),
                depth: Some(depth),
                ..Default::default()
            })
            .unwrap()
            .hits
            .into_iter()
            .map(|h| h.id.to_string())
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(
        around(&engine, &b, 3),
        ["specs--beta"],
        "Gamma is reachable from Beta only through the buried Alpha"
    );
    assert_eq!(
        around(&engine, &a, 1),
        ["specs--beta", "specs--gamma"],
        "a walk that starts at the buried id finds who cites it"
    );
    let expanded: Vec<String> = engine
        .search(&SearchScope {
            query: Some(Query {
                any: vec!["Beta".to_string()],
                ..Default::default()
            }),
            expand_via: Some(vec!["DEPENDS_ON".to_string()]),
            expand_depth: Some(3),
            ..Default::default()
        })
        .unwrap()
        .hits
        .into_iter()
        .map(|h| h.id.to_string())
        .collect();
    assert_eq!(
        expanded,
        ["specs--beta"],
        "no expansion through the buried entity"
    );

    // The bare slug: a read resolves it, a write refuses by name.
    let (resolved, hint) = engine
        .resolve_entity_id(&EntityId("alpha".to_string()))
        .expect("the one mem that buried the slug resolves it");
    assert_eq!(resolved, a);
    assert!(hint.is_some());
    let err = engine
        .relate(
            &EntityId("alpha".to_string()),
            &b,
            "DEPENDS_ON",
            false,
            &CommitContext::internal(),
        )
        .unwrap_err();
    assert_eq!(err.code(), "ENTITY_BURIED", "{err}");
}

fn delete_naming(
    engine: &mut Engine,
    id: &EntityId,
    note: &str,
    successors: &[&EntityId],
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
            successors: successors.iter().map(|s| (*s).clone()).collect(),
        },
        Actor::Cli,
        None,
        Some(note),
    )
}

/// What a read of the buried `id` says of its successors: those the
/// record names, the live end of their line, and where it ends buried.
fn line(engine: &Engine, id: &EntityId) -> (Vec<String>, Vec<String>, Vec<String>) {
    let buried = engine
        .entity_view(id)
        .expect("the id answers")
        .buried
        .expect("as buried");
    let ids = |ids: &[EntityId]| ids.iter().map(|i| i.to_string()).collect::<Vec<_>>();
    (
        ids(&buried.successors),
        ids(&buried.live_end),
        ids(&buried.ends_buried),
    )
}

/// Criterion: a delete of A naming the live S records S; the buried
/// read and a buried search hit show it. After S is buried naming T the
/// read of A names T as the live end; after T is buried with no
/// successor it says the line ends buried. Each standing holds in the
/// engine that wrote it and in one that loads the mem afresh.
#[test]
fn a_burial_records_its_successors_and_the_read_follows_them_to_the_live_end() {
    let (tmp, mut engine) = workspace();
    let a = create(&mut engine, "Alpha", "alpha identity");
    let s = create(&mut engine, "Sigma", "sigma identity");
    let t = create(&mut engine, "Tau", "tau identity");
    let both = |engine: &Engine, check: &dyn Fn(&Engine)| {
        check(engine);
        check(&engine_from_workspace_root(tmp.path()).unwrap());
    };

    let outcome = delete_naming(&mut engine, &a, "carried by sigma", &[&s]).expect("lands");
    assert!(outcome.buried);
    assert_eq!(outcome.successors.as_slice(), std::slice::from_ref(&s));
    both(&engine, &|engine| {
        assert_eq!(engine.burial(&a).unwrap().successors, ["sigma"]);
        assert_eq!(
            line(engine, &a),
            (vec![s.to_string()], vec![s.to_string()], vec![])
        );
        let notice = engine
            .entity_view(&a)
            .unwrap()
            .buried
            .unwrap()
            .notice("specs");
        assert!(
            notice.contains("Carried on by: `specs--sigma`."),
            "{notice}"
        );
        assert!(!notice.contains("line of successors"), "{notice}");
        let hit = engine
            .search(&SearchScope {
                query: Some(Query {
                    any: vec!["Alpha".to_string()],
                    ..Default::default()
                }),
                include_buried: true,
                ..Default::default()
            })
            .unwrap()
            .hits
            .into_iter()
            .find(|hit| hit.id == a)
            .expect("the buried layer holds it");
        assert_eq!(hit.successors, Some(vec![s.clone()]));
        assert!(
            hit.summary
                .as_ref()
                .unwrap()
                .value
                .contains("carried on by `specs--sigma`"),
            "{:?}",
            hit.summary
        );
    });

    delete_naming(&mut engine, &s, "carried by tau", &[&t]).expect("lands");
    both(&engine, &|engine| {
        assert_eq!(
            line(engine, &a),
            (vec![s.to_string()], vec![t.to_string()], vec![])
        );
        let notice = engine
            .entity_view(&a)
            .unwrap()
            .buried
            .unwrap()
            .notice("specs");
        assert!(
            notice.contains("The line of successors leads to the live end `specs--tau`."),
            "{notice}"
        );
    });

    delete(&mut engine, &t, "nothing carries it").expect("lands");
    both(&engine, &|engine| {
        assert_eq!(
            line(engine, &a),
            (vec![s.to_string()], vec![], vec![t.to_string()])
        );
        let view = engine.entity_view(&a).unwrap().buried.unwrap();
        let notice = view.notice("specs");
        assert!(
            notice.contains("the line of successors ends buried, at `specs--tau`."),
            "{notice}"
        );
        let wire = view.to_json();
        assert_eq!(wire["successors"], serde_json::json!(["specs--sigma"]));
        assert_eq!(wire["live_end"], serde_json::json!([]));
        assert_eq!(wire["ends_buried"], serde_json::json!(["specs--tau"]));
    });

    // Tau comes back by a create under its title: it is live again, and
    // the line of Alpha ends at it once more.
    create(&mut engine, "Tau", "tau identity, again");
    both(&engine, &|engine| {
        assert_eq!(
            line(engine, &a),
            (vec![s.to_string()], vec![t.to_string()], vec![])
        );
    });
}

/// Refusal complement: a successor that does not exist, is buried, lies
/// in another mem or is the entity itself refuses with the typed code,
/// each named with its reason, and nothing is buried: the entity
/// stands, no record is written and the branch does not move.
#[test]
fn a_successor_that_cannot_stand_refuses_the_delete_and_nothing_is_buried() {
    let tmp = TempDir::new().unwrap();
    init_real_mem_repo(
        tmp.path(),
        &[("specs", "default@1.0.0"), ("other", "default@1.0.0")],
    );
    let mut engine = engine_from_workspace_root(tmp.path()).expect("engine boots");
    let a = create(&mut engine, "Alpha", "alpha identity");
    let s = create(&mut engine, "Sigma", "sigma identity");
    let gone = create(&mut engine, "Gone", "gone identity");
    delete(&mut engine, &gone, "left").expect("lands");
    let mut elsewhere = create_args("Elsewhere", "another mem");
    elsewhere.mem = "other".to_string();
    let elsewhere = engine
        .create_entity(elsewhere, Actor::Cli, None, Some("made"))
        .unwrap()
        .id;
    // A stub: Sigma points at an id nothing is written at.
    let stub = EntityId::new("specs", "never-written");
    engine
        .relate(&s, &stub, "DEPENDS_ON", false, &CommitContext::internal())
        .expect("a forward reference lands as a stub");
    let tip = || {
        let out = std::process::Command::new("git")
            .arg("--git-dir")
            .arg(tmp.path().join("mem-repo/.git"))
            .args(["rev-parse", "refs/heads/specs"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let tip_before = tip();

    let nowhere = EntityId::new("specs", "nowhere");
    let cases: [(&EntityId, &str); 5] = [
        (&nowhere, "not_found"),
        (&stub, "not_found"),
        (&gone, "buried"),
        (&elsewhere, "other_mem"),
        (&a, "self"),
    ];
    let before = engine.get_entity(&a).unwrap().content_hash.clone();
    for (successor, reason) in cases {
        let err = delete_naming(&mut engine, &a, "must not land", &[successor]).unwrap_err();
        assert_eq!(err.code(), "INVALID_SUCCESSOR", "{successor}: {err}");
        assert_eq!(
            err.details(),
            serde_json::json!({
                "id": "specs--alpha",
                "refused": [{ "successor": successor.to_string(), "reason": reason }],
            }),
            "{successor}"
        );
        assert!(err.to_string().contains("nothing was deleted"), "{err}");
    }
    // One good successor beside a bad one: the whole delete refuses,
    // and every bad one is named.
    let err = delete_naming(&mut engine, &a, "must not land", &[&s, &gone, &nowhere]).unwrap_err();
    assert_eq!(
        err.details()["refused"],
        serde_json::json!([
            { "successor": "specs--gone", "reason": "buried" },
            { "successor": "specs--nowhere", "reason": "not_found" },
        ])
    );
    assert_eq!(tip(), tip_before, "no refused delete moved the branch");
    for engine in [&engine, &engine_from_workspace_root(tmp.path()).unwrap()] {
        let alpha = engine.get_entity(&a).expect("Alpha stands");
        assert!(!alpha.stub);
        assert_eq!(alpha.content_hash, before);
        assert!(engine.burial(&a).is_none(), "no record was written");
    }

    // The same call with the live successor alone lands; a bare slug is
    // read as one of the entity's mem, and a repeat is kept once.
    let bare = EntityId("sigma".to_string());
    let outcome = delete_naming(&mut engine, &a, "carried by sigma", &[&s, &bare]).unwrap();
    assert_eq!(outcome.successors.as_slice(), std::slice::from_ref(&s));
    assert_eq!(engine.burial(&a).unwrap().successors, ["sigma"]);
}

/// A delete that buries nothing has no record a successor could stand
/// on: a stub's delete refuses a named successor and says why.
#[test]
fn a_successor_on_a_delete_that_buries_nothing_is_refused() {
    let (_tmp, mut engine) = workspace();
    let s = create(&mut engine, "Sigma", "sigma identity");
    let stub = EntityId::new("specs", "never-written");
    engine
        .relate(&s, &stub, "DEPENDS_ON", false, &CommitContext::internal())
        .expect("a forward reference lands as a stub");
    let err = engine
        .delete_entity(
            DeleteEntityArgs {
                id: stub.clone(),
                expected_hash: ExpectedHash::from_token(Some(String::new())),
                successors: vec![s.clone()],
            },
            Actor::Cli,
            None,
            Some("must not land"),
        )
        .unwrap_err();
    assert_eq!(err.code(), "INVALID_SUCCESSOR", "{err}");
    assert_eq!(
        err.details()["refused"],
        serde_json::json!([{ "successor": "specs--sigma", "reason": "nothing_buried" }])
    );
    assert!(engine.get_entity(&stub).is_some(), "the stub stands");
}

/// A rename of a successor is followed by the records that name it, in
/// the commit that moves it: the read of the buried entity names the
/// new id, in this engine and in one that loads afresh.
#[test]
fn a_rename_of_a_successor_is_followed_by_the_record_that_names_it() {
    let (tmp, mut engine) = workspace();
    let a = create(&mut engine, "Alpha", "alpha identity");
    let b = create(&mut engine, "Beta", "beta identity");
    let s = create(&mut engine, "Sigma", "sigma identity");
    delete_naming(&mut engine, &a, "carried by sigma", &[&s]).expect("lands");
    delete_naming(&mut engine, &b, "carried by sigma too", &[&s]).expect("lands");
    let hash = engine.get_entity(&s).unwrap().content_hash.clone();
    let renamed = engine
        .rename_entity(
            RenameEntityArgs {
                id: s.clone(),
                new_title: "Sigma moved".to_string(),
                expected_hash: ExpectedHash::Current(hash),
            },
            Actor::Cli,
            None,
            Some("moved"),
        )
        .expect("rename lands");
    let moved = EntityId::new("specs", "sigma-moved");
    assert_eq!(renamed.new_id, moved);
    for engine in [&engine, &engine_from_workspace_root(tmp.path()).unwrap()] {
        for buried in [&a, &b] {
            assert_eq!(
                line(engine, buried),
                (vec![moved.to_string()], vec![moved.to_string()], vec![]),
                "{buried}"
            );
        }
    }
}

/// An archive seals, for a cited buried entity, the live entities its
/// successors lead to: entities the archive carries. The buried one on
/// the way is not named, and the installed mem's read names the live
/// end as what carries the entity on.
#[test]
fn an_archive_seals_the_live_end_of_a_cited_buried_entitys_successors() {
    let (tmp, mut engine) = workspace();
    let a = create(&mut engine, "Alpha", "alpha identity");
    let b = create(&mut engine, "Beta", "beta identity");
    let s = create(&mut engine, "Sigma", "sigma identity");
    let t = create(&mut engine, "Tau", "tau identity");
    delete_naming(&mut engine, &a, "carried by sigma", &[&s]).expect("lands");
    delete_naming(&mut engine, &s, "carried by tau", &[&t]).expect("lands");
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
        entries.burials_bytes.as_deref().expect("sealed records"),
    )
    .unwrap();
    assert_eq!(sealed.get("alpha").unwrap().successors, ["tau"]);
    assert!(sealed.get("sigma").is_none(), "uncited: not sealed");

    let installed = Engine::from_archive_bytes(bytes).expect("the archive mounts");
    let mem = installed.mounts()[0].mem.clone();
    let tau = EntityId::new(&mem, "tau").to_string();
    assert_eq!(
        line(&installed, &EntityId::new(&mem, "alpha")),
        (vec![tau.clone()], vec![tau], vec![])
    );
}
