//! `Engine::proposal_merge` and `Engine::proposal_list` on the git-branch
//! backend.
//!
//! The fixture is the proposal-brief tests' six-shape fork, now written
//! under identities (`author-owner` on the source, `proposer-p1` on the fork), with one
//! more fork entity a sibling writer committed under an identity but
//! with a body the gate refuses. The merge is exercised end to end:
//! what lands, under which identities and trailers, the checks it
//! records, the record it keeps, the whole-store validation; every
//! refusal with the refs and the sidecars byte-identical afterwards; and
//! two successive proposals against one target so the record marks a
//! re-proposal, travels into an archive and is read off an archive.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use memstead_base::anchor::AnchorInput;
use memstead_base::backend::MemBackend;
use memstead_base::check::{CheckKind, CheckState, Verdict};
use memstead_base::engine::independence::Independence;
use memstead_base::mem_management::{self, MemForkParams};
use memstead_base::ops::proposal::{PrecheckOutcome, ProposalBrief, ProposalRecord};
use memstead_base::vcs::{Actor, Role};
use memstead_base::{
    CreateEntityArgs, DeleteEntityArgs, EntityId, RenameEntityArgs, UpdateEntityArgs,
};
use memstead_git_branch::ops::agent_notes::agent_notes_since;
use memstead_git_branch::ops::transport::resolve_ref_in_gitdir;
use memstead_git_branch::storage::git_tree::GitTreeBackend;
use memstead_git_branch::test_support::init_real_mem_repo;
use memstead_git_branch::vcs::CommitContext;
use memstead_git_branch::workspace_store::engine_from_workspace_root;
use tempfile::TempDir;

const WORKSPACE_HEAD: &str = "format = \"memstead-git-branch-2\"\n\n\
     [persistence_adapter]\nname = \"file-two-layer\"\n\n";

const OWNER: &str = "author-owner";
const PROPOSER: &str = "proposer-p1";
const MERGER: &str = "owner-o1";
const RECORD: &str = ".memstead/proposals.json";

fn gitdir_of(root: &Path) -> PathBuf {
    root.join("mem-repo").join(".git").canonicalize().unwrap()
}

fn sha_of(gitdir: &Path, ref_name: &str) -> Option<String> {
    resolve_ref_in_gitdir(gitdir, ref_name).unwrap()
}

fn sections(identity: &str, purpose: &str) -> indexmap::IndexMap<String, String> {
    let mut s = indexmap::IndexMap::new();
    s.insert("identity".to_string(), identity.to_string());
    s.insert("purpose".to_string(), purpose.to_string());
    s
}

fn create(
    engine: &mut memstead_base::Engine,
    mem: &str,
    title: &str,
    sections: indexmap::IndexMap<String, String>,
    anchors: Vec<AnchorInput>,
) {
    engine
        .create_entity(
            CreateEntityArgs {
                anchors,
                mem: mem.to_string(),
                title: title.to_string(),
                entity_type: "spec".to_string(),
                sections,
                metadata: Default::default(),
                relations: Vec::new(),
                dry_run: false,
            },
            Actor::Cli,
            None,
            None,
        )
        .unwrap_or_else(|e| panic!("create {title:?} in {mem:?}: {e:?}"));
}

fn update_sections(
    engine: &mut memstead_base::Engine,
    id: (&str, &str),
    sections: &[(&str, &str)],
    metadata: &[(&str, &str)],
) {
    engine
        .update_entity(
            UpdateEntityArgs {
                id: EntityId::new(id.0, id.1),
                expected_hash: memstead_base::ExpectedHash::from_token(
                    engine
                        .get_entity(&EntityId::new(id.0, id.1))
                        .map(|e| e.content_hash.clone()),
                ),
                sections: sections
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                append_sections: Default::default(),
                patch_sections: Default::default(),
                sections_unset: Vec::new(),
                metadata: metadata
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                metadata_unset: Vec::new(),
                dry_run: false,
                declare_relations: Vec::new(),
                anchors: Vec::new(),
                anchors_unset: Vec::new(),
                relations_unset: Vec::new(),
            },
            Actor::Cli,
            None,
            None,
        )
        .unwrap_or_else(|e| panic!("update {id:?}: {e:?}"));
}

fn relate(engine: &mut memstead_base::Engine, from: (&str, &str), to: (&str, &str)) {
    engine
        .relate_entity(
            memstead_base::RelateEntityArgs {
                source: EntityId::new(from.0, from.1),
                expected_hash: None,
                rel_type: "DEPENDS_ON".to_string(),
                target: EntityId::new(to.0, to.1),
                remove: false,
                description: None,
                dry_run: false,
            },
            Actor::Cli,
            None,
            None,
        )
        .unwrap_or_else(|e| panic!("relate {from:?} -> {to:?}: {e:?}"));
}

fn delete(engine: &mut memstead_base::Engine, id: (&str, &str)) {
    engine
        .delete_entity(
            DeleteEntityArgs {
                id: EntityId::new(id.0, id.1),
                expected_hash: memstead_base::ExpectedHash::from_token(
                    engine
                        .get_entity(&EntityId::new(id.0, id.1))
                        .map(|e| e.content_hash.clone()),
                ),
                successors: Vec::new(),
            },
            Actor::Cli,
            None,
            None,
        )
        .unwrap_or_else(|e| panic!("delete {id:?}: {e:?}"));
}

/// Every file under `.memstead/` of the workspace root, path to bytes.
fn workspace_state(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, base: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, base, out);
            } else {
                let rel = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .to_string();
                out.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(&root.join(".memstead"), root, &mut out);
    out
}

/// The refs a merge may move, plus the two sidecars on the target and
/// the fork: the byte-identity a refusal must keep.
fn refs_and_sidecars(gitdir: &Path) -> Vec<(String, Option<Vec<u8>>)> {
    let mut out: Vec<(String, Option<Vec<u8>>)> = ["specs", "specs-fork", "plans", "__MEMSTEAD"]
        .iter()
        .map(|r| {
            (
                r.to_string(),
                sha_of(gitdir, &format!("refs/heads/{r}")).map(String::into_bytes),
            )
        })
        .collect();
    for branch in ["specs", "specs-fork"] {
        let backend = GitTreeBackend::new(gitdir.to_path_buf(), format!("refs/heads/{branch}"));
        for member in [RECORD, ".memstead/anchors.json"] {
            out.push((
                format!("{branch}:{member}"),
                backend.read_entity(Path::new(member)).unwrap(),
            ));
        }
    }
    out
}

/// Whether the tree of commit `sha` holds `path`.
fn tree_has(gitdir: &Path, sha: &str, path: &str) -> bool {
    let repo = gix::open(gitdir).unwrap();
    let commit = repo
        .rev_parse_single(sha)
        .unwrap()
        .object()
        .unwrap()
        .try_into_commit()
        .unwrap();
    commit
        .tree()
        .unwrap()
        .lookup_entry_by_path(path)
        .unwrap()
        .is_some()
}

fn record_on(gitdir: &Path, branch: &str) -> Option<ProposalRecord> {
    GitTreeBackend::new(gitdir.to_path_buf(), format!("refs/heads/{branch}"))
        .read_entity(Path::new(RECORD))
        .unwrap()
        .map(|b| ProposalRecord::from_bytes(&b).expect("the record parses"))
}

/// The staged six-shape fixture under identities, plus `lambda`: a
/// fork entity a sibling writer committed under `proposer-p1` with an
/// engine-shaped subject and a body the gate refuses (`level: M9`).
fn staged() -> (TempDir, memstead_base::Engine) {
    let tmp = TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join(".memstead")).unwrap();
    std::fs::write(
        tmp.path().join(".memstead/workspace.toml"),
        format!("{WORKSPACE_HEAD}[cross_mem_links]\nspecs = [\"plans\"]\nplans = [\"specs\"]\n"),
    )
    .unwrap();
    init_real_mem_repo(
        tmp.path(),
        &[("specs", "default@1.0.0"), ("plans", "default@1.0.0")],
    );
    let gitdir = gitdir_of(tmp.path());
    let mut engine = engine_from_workspace_root(tmp.path()).expect("engine boots");
    engine.set_identity(Some(OWNER.to_string()));

    create(
        &mut engine,
        "plans",
        "Roadmap",
        sections("the roadmap", "seed"),
        Vec::new(),
    );
    create(
        &mut engine,
        "specs",
        "Alpha",
        sections("alpha stands", "seed"),
        Vec::new(),
    );
    create(
        &mut engine,
        "specs",
        "Beta",
        sections("beta as the source has it", "beta's purpose"),
        vec![AnchorInput {
            artifact: Some("https://example.org/page".to_string()),
            grain: Some("url".to_string()),
            class: Some("anchored".to_string()),
            span: Some("the quoted words".to_string()),
            ..Default::default()
        }],
    );
    create(
        &mut engine,
        "specs",
        "Gamma",
        sections("gamma stands", "seed"),
        Vec::new(),
    );
    create(
        &mut engine,
        "specs",
        "Delta",
        sections("delta stands", "seed"),
        Vec::new(),
    );
    let mut epsilon = sections("epsilon as the source has it", "seed");
    epsilon.insert(
        "specifies".to_string(),
        "- rests on [[specs--alpha]] and [[specs:alpha|alpha]]".to_string(),
    );
    create(&mut engine, "specs", "Epsilon", epsilon, Vec::new());
    create(
        &mut engine,
        "specs",
        "Zeta",
        sections("zeta stands", "seed"),
        Vec::new(),
    );
    create(
        &mut engine,
        "specs",
        "Kappa",
        sections("kappa rests on [[specs--alpha]]", "seed"),
        Vec::new(),
    );
    relate(&mut engine, ("specs", "alpha"), ("specs", "beta"));
    relate(&mut engine, ("plans", "roadmap"), ("specs", "beta"));

    mem_management::fork_mem(
        &mut engine,
        MemForkParams {
            source: "specs".to_string(),
            sha: None,
            name: "specs-fork".to_string(),
            remote: None,
            adopt: false,
            note: None,
            operator_mode: true,
            actor: Actor::Cli,
            client: None,
        },
    )
    .expect("fork lands");

    // The proposer's changes, written as an author: the role rides the
    // fork commits and, after the merge, the proposer's merge commit.
    engine.set_identity(Some(PROPOSER.to_string()));
    engine.set_role(Role::Author);
    update_sections(
        &mut engine,
        ("specs-fork", "beta"),
        &[
            ("identity", "beta as the proposer has it"),
            ("purpose", "beta's purpose, sharpened"),
        ],
        &[("level", "M1")],
    );
    delete(&mut engine, ("specs-fork", "gamma"));
    engine
        .rename_entity(
            RenameEntityArgs {
                id: EntityId::new("specs-fork", "delta"),
                expected_hash: memstead_base::ExpectedHash::from_token(
                    engine
                        .get_entity(&EntityId::new("specs-fork", "delta"))
                        .map(|e| e.content_hash.clone()),
                ),
                new_title: "Delta Prime".to_string(),
            },
            Actor::Cli,
            None,
            None,
        )
        .expect("rename lands");
    update_sections(
        &mut engine,
        ("specs-fork", "epsilon"),
        &[("identity", "epsilon as the proposer has it")],
        &[],
    );
    update_sections(
        &mut engine,
        ("specs-fork", "zeta"),
        &[("identity", "zeta as the proposer has it")],
        &[],
    );
    create(
        &mut engine,
        "specs-fork",
        "Eta",
        sections("eta is new", "a new card"),
        Vec::new(),
    );
    create(
        &mut engine,
        "specs-fork",
        "Iota",
        sections("iota from the fork", "seed"),
        Vec::new(),
    );
    // Theta: a sibling writer, no identity, a body the gate refuses.
    let writer = GitTreeBackend::new(gitdir.clone(), "refs/heads/specs-fork".to_string());
    writer
        .write_entity(
            Path::new("theta.md"),
            b"---\ntype: spec\ncreated_date: 2026-01-01\nlast_modified: 2026-01-01\nlevel: M9\n---\n# Theta\n\n## Identity\n\ntheta claims\n\n## Purpose\n\nseed\n",
        )
        .unwrap();
    writer
        .commit("theta by a sibling writer", &CommitContext::internal())
        .unwrap();
    // Lambda: a sibling writer under the proposer's identity with an
    // engine-shaped subject, and a body the gate refuses.
    writer
        .write_entity(
            Path::new("lambda.md"),
            b"---\ntype: spec\ncreated_date: 2026-01-01\nlast_modified: 2026-01-01\nlevel: M9\n---\n# Lambda\n\n## Identity\n\nlambda claims\n\n## Purpose\n\nseed\n",
        )
        .unwrap();
    let mut ctx = CommitContext::internal();
    ctx.identity = Some(PROPOSER.to_string());
    writer
        .commit("memstead: create specs-fork--lambda", &ctx)
        .unwrap();

    // The owner's changes meanwhile, under no role.
    engine.set_identity(Some(OWNER.to_string()));
    engine.set_role(Role::Unspecified);
    update_sections(
        &mut engine,
        ("specs", "epsilon"),
        &[("identity", "epsilon as the owner now has it")],
        &[],
    );
    delete(&mut engine, ("specs", "zeta"));
    create(
        &mut engine,
        "specs",
        "Iota",
        sections("iota from the owner", "seed"),
        Vec::new(),
    );

    // The merger's session.
    engine.set_identity(Some(MERGER.to_string()));
    (tmp, engine)
}

/// The brief as a file with every slot filled: the plan's six shapes,
/// and the three gate-failing or conflicting entries rejected.
fn filled(engine: &mut memstead_base::Engine) -> ProposalBrief {
    let mut file = engine.proposal_brief("specs-fork").unwrap();
    let set = |file: &mut ProposalBrief, slug: &str, disposition: &str, reason: &str| {
        let slot = file.dispositions.get_mut(slug).unwrap();
        slot.disposition = disposition.to_string();
        slot.reason = reason.to_string();
    };
    set(&mut file, "beta", "adopt", "");
    set(&mut file, "eta", "adopt", "");
    set(&mut file, "gamma", "adopt", "");
    set(&mut file, "delta-prime", "adopt", "");
    set(
        &mut file,
        "epsilon",
        "adopt_with_changes",
        "both sentences hold; merged by hand",
    );
    file.dispositions.get_mut("epsilon").unwrap().body = Some(serde_json::json!({
        "sections": {
            "identity": "epsilon as the owner and the proposer have it",
            "purpose": "seed",
            "specifies": "- rests on [[specs--alpha]] and [[specs:alpha|alpha]]"
        },
        "metadata": {}
    }));
    set(&mut file, "theta", "reject", "fails the gate: level M9");
    set(&mut file, "lambda", "reject", "fails the gate: level M9");
    set(
        &mut file,
        "zeta",
        "reject",
        "the owner deleted it on purpose",
    );
    set(&mut file, "iota", "reject", "the owner's card stands");
    file
}

// ---------------------------------------------------------------------
// A filled brief lands under two identities with a check per entity
// ---------------------------------------------------------------------

#[test]
fn merge_lands_the_six_shapes_under_two_identities_with_checks_and_the_record() {
    let (tmp, mut engine) = staged();
    let gitdir = gitdir_of(tmp.path());
    let fork_tip_before = sha_of(&gitdir, "refs/heads/specs-fork");
    let memstead_before = sha_of(&gitdir, "refs/heads/__MEMSTEAD");
    let file = filled(&mut engine);
    let proposal_id = file.proposal_id.clone();
    let beta_hash = file
        .entries
        .iter()
        .find(|e| e.slug == "beta")
        .and_then(|e| e.content_hash.clone())
        .unwrap();

    let outcome = engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands");

    // One proposer, so one merge commit; the amend commit follows.
    assert_eq!(outcome.merge_commits.len(), 1, "{outcome:?}");
    let merge = &outcome.merge_commits[0];
    assert_eq!(merge.identity, PROPOSER);
    assert_eq!(
        merge.entities,
        vec![
            "specs--beta",
            "specs--delta-prime",
            "specs--delta",
            "specs--epsilon",
            "specs--eta",
            "specs--gamma",
        ]
    );
    let amend = outcome.amend_commit.as_ref().expect("the amend commit");
    assert_eq!(amend.identity, MERGER);
    assert_eq!(amend.entities, vec!["specs--epsilon"]);
    assert_eq!(outcome.target_tip_before, file.target_tip);
    assert_eq!(
        Some(outcome.target_tip_after.clone()),
        sha_of(&gitdir, "refs/heads/specs")
    );
    assert_eq!(outcome.target_tip_after, amend.sha);
    assert_eq!(outcome.merged_by, MERGER);
    assert_eq!(outcome.record_path, RECORD);

    // Per entity: the action, the proposer, the check.
    let by_slug: BTreeMap<&str, &memstead_base::ops::proposal::MergedEntity> = outcome
        .entities
        .iter()
        .map(|e| (e.slug.as_str(), e))
        .collect();
    // The proposer is read off the fork commit for every entry it
    // attributes, rejected ones included; theta's sibling writer left
    // no identity, so theta alone has none.
    for (slug, disposition, action, checked, proposer) in [
        ("beta", "adopt", "updated", true, Some(PROPOSER)),
        ("eta", "adopt", "created", true, Some(PROPOSER)),
        ("gamma", "adopt", "deleted", false, Some(PROPOSER)),
        ("delta-prime", "adopt", "created", true, Some(PROPOSER)),
        (
            "epsilon",
            "adopt_with_changes",
            "updated",
            true,
            Some(PROPOSER),
        ),
        ("theta", "reject", "none", false, None),
        ("lambda", "reject", "none", false, Some(PROPOSER)),
        ("zeta", "reject", "none", false, Some(PROPOSER)),
        ("iota", "reject", "none", false, Some(PROPOSER)),
    ] {
        let e = by_slug[slug];
        assert_eq!(e.disposition, disposition, "{slug}");
        assert_eq!(e.action, action, "{slug}");
        assert_eq!(e.check_recorded, checked, "{slug}");
        assert_eq!(e.proposer.as_deref(), proposer, "{slug}");
    }

    // The target as the fork has it: created, updated, deleted, renamed,
    // self-links under the target's name, anchors under the target's id.
    let store = engine.store();
    let beta = store.get(&EntityId::new("specs", "beta")).unwrap();
    assert_eq!(
        beta.sections["identity"], "beta as the proposer has it",
        "{beta:?}"
    );
    assert_eq!(beta.metadata["level"].to_frontmatter_string(), "M1");
    assert_eq!(beta.sections["purpose"], "beta's purpose, sharpened");
    let eta = store.get(&EntityId::new("specs", "eta")).unwrap();
    assert_eq!(eta.sections["identity"], "eta is new");
    assert!(store.get(&EntityId::new("specs", "gamma")).is_none());
    assert!(store.get(&EntityId::new("specs", "delta")).is_none());
    assert_eq!(
        store
            .get(&EntityId::new("specs", "delta-prime"))
            .unwrap()
            .title,
        "Delta Prime"
    );
    let epsilon = store.get(&EntityId::new("specs", "epsilon")).unwrap();
    assert_eq!(
        epsilon.sections["identity"],
        "epsilon as the owner and the proposer have it"
    );
    assert!(
        epsilon.sections["specifies"].contains("[[specs--alpha]]"),
        "{epsilon:?}"
    );
    assert!(
        store.get(&EntityId::new("specs", "iota")).unwrap().sections["identity"]
            .contains("from the owner"),
        "a rejected entity lands nothing"
    );
    assert!(store.get(&EntityId::new("specs", "theta")).is_none());
    assert!(store.get(&EntityId::new("specs", "lambda")).is_none());
    assert!(store.get(&EntityId::new("specs", "zeta")).is_none());
    let rows = engine.entity_anchors(&EntityId::new("specs", "beta"));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].span.as_deref(), Some("the quoted words"));
    let sidecar = GitTreeBackend::new(gitdir.clone(), "refs/heads/specs".to_string())
        .read_anchors_sidecar()
        .unwrap()
        .unwrap();
    let sidecar = memstead_base::anchor::AnchorSidecar::from_bytes(&sidecar).unwrap();
    assert_eq!(sidecar.get("specs--beta").len(), 1);
    assert!(sidecar.get("specs-fork--beta").is_empty());

    // The commits' trailers, read by the note reader.
    let notes = agent_notes_since(
        "specs",
        &gitdir,
        memstead_base::ops::EMPTY_TREE_SHA,
        Some("refs/heads/specs"),
    )
    .unwrap()
    .notes;
    let merge_note = notes.iter().find(|n| n.sha == merge.sha).unwrap();
    assert_eq!(merge_note.tool_verb.as_deref(), Some("proposal-merge"));
    assert_eq!(merge_note.identity.as_deref(), Some(PROPOSER));
    // The proposer's role, off the fork commit, rides the merge commit.
    assert_eq!(merge_note.role.as_deref(), Some("author"));
    assert_eq!(merge_note.merged_by.as_deref(), Some(MERGER));
    assert_eq!(merge_note.proposal.as_deref(), Some(proposal_id.as_str()));
    assert_eq!(merge_note.entity_ids, merge.entities);
    assert_eq!(
        merge_note.created_ids,
        vec!["specs--delta-prime", "specs--eta"]
    );
    let amend_note = notes.iter().find(|n| n.sha == amend.sha).unwrap();
    assert_eq!(amend_note.tool_verb.as_deref(), Some("proposal-amend"));
    assert_eq!(amend_note.identity.as_deref(), Some(MERGER));
    // The amend commit keeps the merger's own role: none declared.
    assert_eq!(amend_note.role, None);
    assert_eq!(amend_note.merged_by.as_deref(), Some(MERGER));
    assert_eq!(amend_note.proposal.as_deref(), Some(proposal_id.as_str()));
    assert!(amend_note.created_ids.is_empty());

    // The provenance read: created_by / last_modified_by name the
    // proposer, with the merger, the proposal and the disposition beside.
    let eta_prov = engine.entity_provenance("specs", "specs--eta").unwrap();
    assert!(!eta_prov.story_truncated);
    let created = eta_prov.created_by.as_ref().unwrap();
    assert_eq!(created.identity.as_deref(), Some(PROPOSER));
    assert_eq!(created.role, "author");
    assert_eq!(created.merged_by.as_deref(), Some(MERGER));
    assert_eq!(created.proposal.as_deref(), Some(proposal_id.as_str()));
    assert_eq!(created.disposition.as_deref(), Some("adopt"));
    assert_eq!(created.verb.as_deref(), Some("proposal-merge"));
    let beta_prov = engine.entity_provenance("specs", "specs--beta").unwrap();
    let last = beta_prov.last_modified_by.as_ref().unwrap();
    assert_eq!(last.identity.as_deref(), Some(PROPOSER));
    assert_eq!(last.role, "author");
    assert_eq!(last.merged_by.as_deref(), Some(MERGER));
    assert_eq!(last.disposition.as_deref(), Some("adopt"));
    assert_eq!(
        beta_prov.created_by.as_ref().unwrap().identity.as_deref(),
        Some(OWNER)
    );
    let eps_prov = engine.entity_provenance("specs", "specs--epsilon").unwrap();
    let last = eps_prov.last_modified_by.as_ref().unwrap();
    assert_eq!(last.identity.as_deref(), Some(MERGER));
    assert_eq!(last.role, "unspecified");
    assert_eq!(last.verb.as_deref(), Some("proposal-amend"));
    assert_eq!(last.disposition.as_deref(), Some("adopt_with_changes"));

    // The merger's verification check per adopted entity, against the
    // landed hash (the amend commit's for epsilon); none for a rejected
    // or deleted one; the checks axis reads them confirmed_independent.
    let touches = engine.mem_touches("specs");
    for slug in ["beta", "eta", "delta-prime", "epsilon"] {
        let id = format!("specs--{slug}");
        let (state, record) = engine.entity_check_state("specs", &id).unwrap();
        assert_eq!(state, CheckState::CheckedOk, "{slug}");
        let record = record.unwrap();
        assert_eq!(record.identity.as_deref(), Some(MERGER), "{slug}");
        assert_eq!(
            record.method.as_deref(),
            Some(format!("proposal {proposal_id}").as_str()),
            "{slug}"
        );
        let entity = engine.store().get(&EntityId(id.clone())).unwrap();
        assert_eq!(record.entity_hash, entity.content_hash, "{slug}");
        let (independence, _) = engine.independence_of(entity, &record, &touches);
        // Epsilon was adopted with changes: the merger wrote its landed
        // content in the amend commit, so the merger's own check of it is
        // a check of its own writing. Independence counts every identity
        // that wrote the checked content, not only the creator.
        let expected = if slug == "epsilon" {
            Independence::SelfChecked
        } else {
            Independence::ConfirmedIndependent
        };
        assert_eq!(independence, expected, "{slug}");
    }
    for slug in ["theta", "lambda", "zeta", "iota"] {
        let id = format!("specs--{slug}");
        if engine.store().get(&EntityId(id.clone())).is_some() {
            let (state, _) = engine.entity_check_state("specs", &id).unwrap();
            assert_eq!(state, CheckState::NeverChecked, "{slug}");
        }
    }
    assert_eq!(eta_prov.check_state, "checked_ok");

    // A check by the proposer on a merged entity still reads
    // self_checked: `Merged-By` is never compared.
    engine.set_identity(Some(PROPOSER.to_string()));
    let proposer_check = engine
        .record_check(
            "specs",
            "specs--eta",
            Verdict::Ok,
            CheckKind::Verification,
            Some("own re-read"),
            Actor::Cli,
            None,
        )
        .unwrap();
    let eta = engine.store().get(&EntityId::new("specs", "eta")).unwrap();
    let (independence, _) = engine.independence_of(eta, &proposer_check, &touches);
    assert_eq!(independence, Independence::SelfChecked);
    engine.set_identity(Some(MERGER.to_string()));

    // The record on the target branch, in the merge commit: the id, the
    // proposer, the shas, the merger, the time, and per entity the
    // disposition, the reason and the proposed hash; never a body.
    let record = record_on(&gitdir, "specs").expect("the record rides the target branch");
    assert_eq!(record.version, 1);
    assert_eq!(record.proposals.len(), 1);
    let p = &record.proposals[0];
    assert_eq!(p.id, proposal_id);
    assert_eq!(p.proposer.as_deref(), Some(PROPOSER));
    assert_eq!(p.ancestor, file.ancestor);
    assert_eq!(p.base, file.base);
    assert_eq!(p.target_tip, file.target_tip);
    assert_eq!(p.merged_by.as_deref(), Some(MERGER));
    assert!(p.at.ends_with('Z') && p.at.len() == 20, "{}", p.at);
    assert_eq!(p.entities.len(), 9);
    assert_eq!(p.entities["beta"].disposition, "adopt");
    assert_eq!(
        p.entities["beta"].content_hash.as_deref(),
        Some(beta_hash.as_str())
    );
    assert_eq!(p.entities["gamma"].content_hash, None);
    assert_eq!(p.entities["theta"].disposition, "reject");
    assert_eq!(
        p.entities["theta"].reason.as_deref(),
        Some("fails the gate: level M9")
    );
    assert_eq!(p.entities["epsilon"].disposition, "adopt_with_changes");
    let record_bytes = GitTreeBackend::new(gitdir.clone(), "refs/heads/specs".to_string())
        .read_entity(Path::new(RECORD))
        .unwrap()
        .unwrap();
    let text = String::from_utf8(record_bytes).unwrap();
    assert!(
        !text.contains("theta claims"),
        "no rejected body in the record"
    );
    assert!(
        !text.contains("beta as the proposer"),
        "no body at all in the record"
    );
    // The record rode the merge commit itself.
    assert!(
        tree_has(&gitdir, &merge.sha, RECORD),
        "the record is in the merge commit"
    );
    assert!(
        record_on(&gitdir, "specs-fork").is_none(),
        "the fork carries no record"
    );
    assert_eq!(engine.proposal_list("specs").unwrap(), record);

    // The whole store validates; the fork and the registry never moved.
    assert!(outcome.validation.is_clean(), "{:?}", outcome.validation);
    // alpha, beta, delta-prime, epsilon, eta, iota, kappa.
    assert_eq!(outcome.validation.entities, 7);
    assert_eq!(sha_of(&gitdir, "refs/heads/specs-fork"), fork_tip_before);
    assert_eq!(sha_of(&gitdir, "refs/heads/__MEMSTEAD"), memstead_before);
    let health = engine.health_scoped(Some("specs")).unwrap();
    assert!(health.load_errors.is_empty(), "{:?}", health.load_errors);
    assert!(
        engine.consistency_findings("specs").unwrap().is_empty(),
        "{:?}",
        engine.consistency_findings("specs").unwrap()
    );
    assert!(
        engine
            .conformance_findings("specs", None)
            .unwrap()
            .is_empty()
    );

    // A second boot reads the same truth off the branch.
    let landed_beta_hash = engine
        .store()
        .get(&EntityId::new("specs", "beta"))
        .unwrap()
        .content_hash
        .clone();
    let engine2 = engine_from_workspace_root(tmp.path()).unwrap();
    assert_eq!(
        engine2
            .store()
            .get(&EntityId::new("specs", "beta"))
            .unwrap()
            .content_hash,
        landed_beta_hash
    );
    assert!(
        engine2
            .store()
            .get(&EntityId::new("specs", "gamma"))
            .is_none()
    );
    // The deletion the merge landed buried gamma in the target, as a
    // delete does: the record names the tip before the proposer's
    // commit and the proposer, its note points at the proposal and
    // repeats none of the merge's words (those live in the proposal
    // record, which an archive publishes), and the last body the
    // TARGET held reads back from history, in the engine that merged
    // and in one booted from storage. The rename is no burial.
    for engine in [&engine, &engine2] {
        let gamma = EntityId::new("specs", "gamma");
        let view = engine.entity_view(&gamma).expect("gamma answers");
        let buried = view.buried.expect("gamma is buried in the target");
        assert_eq!(buried.body, memstead_base::burial::BuriedBody::Read);
        assert_eq!(buried.record.identity.as_deref(), Some(PROPOSER));
        let note = buried.record.note.as_deref().expect("a pointer note");
        assert!(note.contains("the merge of proposal"), "{note}");
        assert_eq!(view.entity.sections["identity"], "gamma stands");
        assert!(engine.burial(&EntityId::new("specs", "delta")).is_none());
    }
    // A create onto the id the merge buried restores gamma, and its
    // story covers the first life, the merge that buried it and the
    // restore. The walk must not look for a delete of its own only and
    // take the merge for no burial: the story would then be cut down to
    // the restoring create.
    let mut engine = engine;
    create(
        &mut engine,
        "specs",
        "Gamma",
        sections("gamma returns", "seed"),
        Vec::new(),
    );
    let story = engine
        .entity_history("specs", "specs--gamma", None, None)
        .unwrap();
    let verbs: Vec<&str> = story
        .touches
        .iter()
        .map(|t| t.verb.as_deref().unwrap_or("-"))
        .collect();
    assert_eq!(verbs.first(), Some(&"create"), "{verbs:?}");
    assert_eq!(verbs.last(), Some(&"create"), "{verbs:?}");
    assert!(
        verbs.len() >= 3 && verbs.contains(&"proposal-merge"),
        "{verbs:?}"
    );
    assert!(matches!(
        story.story_start,
        memstead_base::StoryStart::Recorded
    ));
}

/// A creation a merge lands onto an id the target had buried restores
/// the entity as a direct create does: the burial record leaves storage
/// in the merge's commit, and the merger is told. The second grade of
/// the burial plan found the record still standing after such a merge,
/// so the buried entity came back the moment the restored one was
/// renamed away.
#[test]
fn a_merged_creation_onto_a_buried_id_restores_it_and_says_so() {
    let (tmp, mut engine) = staged();
    // The target buries Nu after the fork was cut; the fork proposes a
    // Nu of its own.
    create(
        &mut engine,
        "specs",
        "Nu",
        sections("nu stood here", "seed"),
        Vec::new(),
    );
    delete(&mut engine, ("specs", "nu"));
    let nu = EntityId::new("specs", "nu");
    assert!(engine.burial(&nu).is_some());
    engine.set_identity(Some(PROPOSER.to_string()));
    create(
        &mut engine,
        "specs-fork",
        "Nu",
        sections("nu as proposed", "seed"),
        Vec::new(),
    );
    engine.set_identity(Some(MERGER.to_string()));
    let mut file = filled(&mut engine);
    file.dispositions.get_mut("nu").unwrap().disposition = "adopt".to_string();
    let outcome = engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands");
    assert!(
        outcome
            .warnings
            .iter()
            .any(|w| w.code == "BURIED_ID_ADOPTED"),
        "{:?}",
        outcome.warnings
    );
    assert!(engine.burial(&nu).is_none());
    assert_eq!(
        engine.get_entity(&nu).unwrap().sections["identity"],
        "nu as proposed"
    );

    // Vacate the id: no record may come back, in this engine or from
    // storage.
    let hash = engine.get_entity(&nu).unwrap().content_hash.clone();
    engine
        .rename_entity(
            RenameEntityArgs {
                id: nu.clone(),
                expected_hash: memstead_base::ExpectedHash::Current(hash),
                new_title: "Nu moved".to_string(),
            },
            Actor::Cli,
            None,
            None,
        )
        .expect("rename lands");
    for engine in [&engine, &engine_from_workspace_root(tmp.path()).unwrap()] {
        assert!(engine.burial(&nu).is_none(), "no record came back");
        assert!(
            engine.entity_view(&nu).is_none(),
            "the old id names nothing"
        );
    }
}

/// The successors a proposer named on a delete in the fork are taken
/// over by the merge where they hold in the target: an entity the merge
/// creates and one that stands there are kept, one the owner rejected
/// is not. A rename the merge lands is followed by the target's burial
/// records that name the renamed entity as a successor.
#[test]
fn a_merged_deletion_keeps_the_successors_that_hold_and_a_merged_rename_is_followed() {
    let (tmp, mut engine) = staged();
    // The target buries Omicron naming Delta, which the fork renames.
    engine.set_identity(Some(OWNER.to_string()));
    create(
        &mut engine,
        "specs",
        "Omicron",
        sections("omicron stood here", "seed"),
        Vec::new(),
    );
    let naming = |engine: &mut memstead_base::Engine, id: (&str, &str), successors: &[&str]| {
        let at = EntityId::new(id.0, id.1);
        let expected_hash = memstead_base::ExpectedHash::from_token(
            engine.get_entity(&at).map(|e| e.content_hash.clone()),
        );
        engine
            .delete_entity(
                DeleteEntityArgs {
                    id: at,
                    expected_hash,
                    successors: successors
                        .iter()
                        .map(|slug| EntityId::new(id.0, slug))
                        .collect(),
                },
                Actor::Cli,
                None,
                Some("condensed"),
            )
            .unwrap_or_else(|e| panic!("delete {id:?}: {e:?}"));
    };
    naming(&mut engine, ("specs", "omicron"), &["delta"]);

    // The proposer deletes Gamma again, this time naming what carries
    // it on: Eta (the fork creates it, the owner adopts it), Alpha (it
    // stands in the target) and Theta (the owner rejects it).
    engine.set_identity(Some(PROPOSER.to_string()));
    create(
        &mut engine,
        "specs-fork",
        "Gamma",
        sections("gamma stands", "seed"),
        Vec::new(),
    );
    naming(
        &mut engine,
        ("specs-fork", "gamma"),
        &["eta", "alpha", "theta"],
    );

    engine.set_identity(Some(MERGER.to_string()));
    let file = filled(&mut engine);
    engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands");
    for engine in [&engine, &engine_from_workspace_root(tmp.path()).unwrap()] {
        assert_eq!(
            engine
                .burial(&EntityId::new("specs", "gamma"))
                .expect("gamma is buried in the target")
                .successors,
            ["eta", "alpha"],
            "kept where they hold in the target; the rejected one is not"
        );
        let omicron = engine
            .entity_view(&EntityId::new("specs", "omicron"))
            .unwrap()
            .buried
            .expect("omicron is buried");
        assert_eq!(
            omicron.live_end,
            [EntityId::new("specs", "delta-prime")],
            "the record followed the rename the merge landed"
        );
    }
}

/// Two proposer identities on one fork: one commit per identity, in
/// slug order, each parent-pinned to the one before; the record names
/// both. Each commit carries its own proposer's role: p1 wrote as an
/// author, p2 declared none, and the provenance of p2's entity reads
/// unspecified.
#[test]
fn merge_commits_once_per_proposer_identity_in_slug_order() {
    let (tmp, mut engine) = staged();
    let gitdir = gitdir_of(tmp.path());
    // A second proposer touches alpha on the fork, under no role.
    engine.set_identity(Some("proposer-p2".to_string()));
    assert_eq!(engine.current_role(), Role::Unspecified);
    update_sections(
        &mut engine,
        ("specs-fork", "alpha"),
        &[("identity", "alpha as the second proposer has it")],
        &[],
    );
    engine.set_identity(Some(MERGER.to_string()));
    let mut file = filled(&mut engine);
    let slot = file.dispositions.get_mut("alpha").unwrap();
    slot.disposition = "adopt".to_string();
    let target_tip = file.target_tip.clone();

    let outcome = engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .unwrap();
    assert_eq!(outcome.merge_commits.len(), 2);
    assert_eq!(outcome.merge_commits[0].identity, "proposer-p2");
    assert_eq!(outcome.merge_commits[0].entities, vec!["specs--alpha"]);
    assert_eq!(outcome.merge_commits[1].identity, PROPOSER);
    let notes = agent_notes_since(
        "specs",
        &gitdir,
        memstead_base::ops::EMPTY_TREE_SHA,
        Some("refs/heads/specs"),
    )
    .unwrap()
    .notes;
    // Newest first: amend, p1's merge, p2's merge, then the pinned tip.
    assert_eq!(notes[0].sha, outcome.amend_commit.as_ref().unwrap().sha);
    assert_eq!(notes[1].sha, outcome.merge_commits[1].sha);
    assert_eq!(notes[2].sha, outcome.merge_commits[0].sha);
    assert_eq!(notes[3].sha, target_tip);
    assert_eq!(notes[1].role.as_deref(), Some("author"));
    assert_eq!(notes[2].role, None);
    let alpha_prov = engine.entity_provenance("specs", "specs--alpha").unwrap();
    let last = alpha_prov.last_modified_by.as_ref().unwrap();
    assert_eq!(last.identity.as_deref(), Some("proposer-p2"));
    assert_eq!(last.role, "unspecified");
    assert_eq!(last.verb.as_deref(), Some("proposal-merge"));
    let record = record_on(&gitdir, "specs").unwrap();
    assert_eq!(
        record.proposals[0].proposer.as_deref(),
        Some("proposer-p2, proposer-p1")
    );
    // The record rode the last merge commit, not the first.
    assert!(!tree_has(&gitdir, &outcome.merge_commits[0].sha, RECORD));
    assert!(tree_has(&gitdir, &outcome.merge_commits[1].sha, RECORD));
    assert!(outcome.validation.is_clean());
}

/// Refusal complement: no merger identity (`INVALID_INPUT`), an
/// adopted entity whose last fork commit carries no identity
/// (`PROPOSAL_UNATTRIBUTED`, named), an adopted body the gate refuses
/// (the gate's own code, with `details.entity` naming the slug and
/// `details.stage` saying whether the fork's version failed to land or
/// the owner's body failed to amend), each landing nothing and never
/// writing the fork.
#[test]
fn merge_refuses_without_identity_unattributed_and_gate_failures_landing_nothing() {
    let (tmp, mut engine) = staged();
    let gitdir = gitdir_of(tmp.path());
    let before = refs_and_sidecars(&gitdir);
    let state_before = workspace_state(tmp.path());
    let file = filled(&mut engine);

    engine.set_identity(None);
    let err = engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .unwrap_err();
    assert_eq!(err.code(), "INVALID_INPUT", "{err}");
    assert!(err.to_string().contains("--identity"), "{err}");
    engine.set_identity(Some(MERGER.to_string()));

    let mut unattributed = file.clone();
    let slot = unattributed.dispositions.get_mut("theta").unwrap();
    slot.disposition = "adopt".to_string();
    slot.reason.clear();
    let err = engine
        .proposal_merge("specs-fork", &unattributed, Actor::Cli, None, None)
        .unwrap_err();
    assert_eq!(err.code(), "PROPOSAL_UNATTRIBUTED", "{err}");
    assert_eq!(err.details()["slug"], "theta");

    let mut gate = file.clone();
    let slot = gate.dispositions.get_mut("lambda").unwrap();
    slot.disposition = "adopt".to_string();
    slot.reason.clear();
    let err = engine
        .proposal_merge("specs-fork", &gate, Actor::Cli, None, None)
        .unwrap_err();
    assert_eq!(err.code(), "INVALID_ENUM_VALUE", "{err}");
    assert_eq!(err.details()["entity"], "lambda", "{}", err.details());
    assert_eq!(err.details()["stage"], "landing", "{}", err.details());
    assert!(
        err.details()["field"].is_string(),
        "the gate's own payload rides along: {}",
        err.details()
    );
    assert!(
        err.to_string().starts_with("lambda (landing): "),
        "the message names the entity and the stage: {err}"
    );
    assert!(
        err.prose_render().starts_with("lambda (landing): "),
        "{}",
        err.prose_render()
    );

    // The owner's body of an `adopt_with_changes` entity that the gate
    // refuses fails while amending, and says so.
    let mut amend = file.clone();
    amend.dispositions.get_mut("epsilon").unwrap().body = Some(serde_json::json!({
        "sections": {"identity": "merged", "purpose": "seed"},
        "metadata": {"level": "M9"}
    }));
    let err = engine
        .proposal_merge("specs-fork", &amend, Actor::Cli, None, None)
        .unwrap_err();
    assert_eq!(err.code(), "INVALID_ENUM_VALUE", "{err}");
    assert_eq!(err.details()["entity"], "epsilon", "{}", err.details());
    assert_eq!(err.details()["stage"], "amend", "{}", err.details());
    assert!(err.to_string().starts_with("epsilon (amend): "), "{err}");

    assert_eq!(
        before,
        refs_and_sidecars(&gitdir),
        "a refusal lands nothing"
    );
    assert_eq!(state_before, workspace_state(tmp.path()));
    assert!(record_on(&gitdir, "specs").is_none());
    assert!(
        engine.store().get(&EntityId::new("specs", "eta")).is_none(),
        "the store is rolled back too"
    );
    assert_eq!(
        engine.entity_check_state("specs", "specs--beta").unwrap().0,
        CheckState::NeverChecked,
        "no check is recorded on a refused merge"
    );
}

// ---------------------------------------------------------------------
// Incomplete, stale or conflicting files refuse and land nothing
// ---------------------------------------------------------------------

#[test]
fn merge_refuses_incomplete_stale_and_conflicting_files_and_lands_nothing() {
    let (tmp, mut engine) = staged();
    let gitdir = gitdir_of(tmp.path());
    let before = refs_and_sidecars(&gitdir);
    let state_before = workspace_state(tmp.path());
    let file = filled(&mut engine);
    let mut refuse = |file: &ProposalBrief, code: &str| -> memstead_base::EngineError {
        let err = engine
            .proposal_merge("specs-fork", file, Actor::Cli, None, None)
            .unwrap_err();
        assert_eq!(err.code(), code, "{err}");
        err
    };

    // Missing a slot, or naming one the brief lacks.
    let mut incomplete = file.clone();
    incomplete.dispositions.remove("beta");
    let err = refuse(&incomplete, "PROPOSAL_DISPOSITIONS_INCOMPLETE");
    assert_eq!(err.details()["missing"], serde_json::json!(["beta"]));
    let mut extra = file.clone();
    extra
        .dispositions
        .insert("ghost".to_string(), file.dispositions["beta"].clone());
    let err = refuse(&extra, "PROPOSAL_DISPOSITIONS_INCOMPLETE");
    assert_eq!(err.details()["unexpected"], serde_json::json!(["ghost"]));

    // Outside the vocabulary.
    let mut vocab = file.clone();
    vocab.dispositions.get_mut("beta").unwrap().disposition = "maybe".to_string();
    let err = refuse(&vocab, "INVALID_INPUT");
    assert!(err.to_string().contains("maybe"), "{err}");

    // A reject or an adopt_with_changes without a reason.
    let mut no_reason = file.clone();
    no_reason
        .dispositions
        .get_mut("theta")
        .unwrap()
        .reason
        .clear();
    let err = refuse(&no_reason, "INVALID_INPUT");
    assert!(err.to_string().contains("reason"), "{err}");
    let mut no_reason = file.clone();
    no_reason.dispositions.get_mut("epsilon").unwrap().reason = "  ".to_string();
    refuse(&no_reason, "INVALID_INPUT");

    // `adopt` on a conflict entity.
    let mut conflict = file.clone();
    let slot = conflict.dispositions.get_mut("epsilon").unwrap();
    slot.disposition = "adopt".to_string();
    slot.body = None;
    let err = refuse(&conflict, "PROPOSAL_CONFLICT");
    assert_eq!(err.details()["slug"], "epsilon");
    assert_eq!(err.details()["kind"], "target_modified");

    // `adopt_with_changes` without a body, and with a body the gate
    // refuses.
    let mut no_body = file.clone();
    no_body.dispositions.get_mut("epsilon").unwrap().body = None;
    let err = refuse(&no_body, "INVALID_INPUT");
    assert!(err.to_string().contains("body"), "{err}");
    let mut bad_body = file.clone();
    bad_body.dispositions.get_mut("epsilon").unwrap().body = Some(serde_json::json!({
        "sections": {"identity": "merged", "purpose": "seed"},
        "metadata": {"level": "M9"}
    }));
    let err = refuse(&bad_body, "INVALID_ENUM_VALUE");
    assert_eq!(err.details()["entity"], "epsilon", "{}", err.details());
    assert_eq!(err.details()["stage"], "amend", "{}", err.details());
    // `adopt_with_changes` on a deletion.
    let mut on_delete = file.clone();
    let slot = on_delete.dispositions.get_mut("gamma").unwrap();
    slot.disposition = "adopt_with_changes".to_string();
    slot.reason = "why".to_string();
    slot.body = Some(serde_json::json!({"sections": {"identity": "x"}}));
    refuse(&on_delete, "INVALID_INPUT");

    // A recorded target tip that differs from the branch's.
    let mut stale = file.clone();
    stale.target_tip = "0".repeat(40);
    let err = refuse(&stale, "PROPOSAL_STALE");
    assert_eq!(err.details()["side"], "target");
    assert_eq!(err.details()["recorded"], "0".repeat(40));
    assert_eq!(err.details()["current"], file.target_tip);
    assert!(err.to_string().contains("proposal brief"), "{err}");
    // A fork tip that moved is stale too.
    let mut stale_fork = file.clone();
    stale_fork.fork_tip = "0".repeat(40);
    let err = refuse(&stale_fork, "PROPOSAL_STALE");
    assert_eq!(err.details()["side"], "fork");

    // A file rendered for another fork.
    let mut other = file.clone();
    other.fork = "specs".to_string();
    refuse(&other, "INVALID_INPUT");

    // A mem with no recorded ancestor, and an unknown mem.
    let mut non_fork = file.clone();
    non_fork.fork = "specs".to_string();
    let err = engine
        .proposal_merge("specs", &non_fork, Actor::Cli, None, None)
        .unwrap_err();
    assert_eq!(err.code(), "INVALID_INPUT", "{err}");
    assert!(err.to_string().contains("forkedFrom"), "{err}");
    let mut unknown = file.clone();
    unknown.fork = "nobody".to_string();
    let err = engine
        .proposal_merge("nobody", &unknown, Actor::Cli, None, None)
        .unwrap_err();
    assert_eq!(err.code(), "UNKNOWN_MEM", "{err}");

    // Nothing moved.
    assert_eq!(
        before,
        refs_and_sidecars(&gitdir),
        "a refusal lands nothing"
    );
    assert_eq!(state_before, workspace_state(tmp.path()));
    assert!(record_on(&gitdir, "specs").is_none());

    // The target moved after the render: stale, naming both shas.
    engine.set_identity(Some(OWNER.to_string()));
    update_sections(
        &mut engine,
        ("specs", "alpha"),
        &[("identity", "alpha, touched after the review")],
        &[],
    );
    engine.set_identity(Some(MERGER.to_string()));
    let moved = sha_of(&gitdir, "refs/heads/specs").unwrap();
    let err = engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .unwrap_err();
    assert_eq!(err.code(), "PROPOSAL_STALE", "{err}");
    assert_eq!(err.details()["recorded"], file.target_tip);
    assert_eq!(err.details()["current"], moved);
}

/// Refusal complement: a complete, valid file whose tips match is
/// never refused; a `reject` of a conflict entity is admitted; the same
/// file merged twice refuses the second time as stale, never applying
/// twice.
/// An adopted entity that links an entity the same file rejects, while
/// the target holds none under that slug, refuses before anything
/// lands: the gate would otherwise auto-stub the missing target and the
/// merge would report success over a dangling edge, which the target
/// then read as `UNRESOLVED_STUB`. Adopting the target too clears it.
#[test]
fn merge_refuses_an_adopted_entity_that_links_a_rejected_one_and_lands_nothing() {
    let (tmp, mut engine) = staged();
    let gitdir = gitdir_of(tmp.path());
    // The proposer adds Mu, resting on Eta (itself new on the fork).
    engine.set_identity(Some(PROPOSER.to_string()));
    engine.set_role(Role::Author);
    create(
        &mut engine,
        "specs-fork",
        "Mu",
        sections("mu rests on eta", "seed"),
        Vec::new(),
    );
    relate(&mut engine, ("specs-fork", "mu"), ("specs-fork", "eta"));
    engine.set_role(Role::Unspecified);
    engine.set_identity(Some(MERGER.to_string()));

    let before = refs_and_sidecars(&gitdir);
    let state_before = workspace_state(tmp.path());
    let mut file = filled(&mut engine);
    {
        let mu = file.dispositions.get_mut("mu").unwrap();
        mu.disposition = "adopt".to_string();
        mu.reason.clear();
        let eta = file.dispositions.get_mut("eta").unwrap();
        eta.disposition = "reject".to_string();
        eta.reason = "not yet".to_string();
    }
    let err = engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .unwrap_err();
    assert_eq!(err.code(), "PROPOSAL_LINKS_REJECTED_ENTITY", "{err}");
    assert_eq!(err.details()["slug"], "mu");
    assert_eq!(err.details()["rel_type"], "DEPENDS_ON");
    assert_eq!(err.details()["target"], "eta");
    assert!(err.to_string().contains("adopt_with_changes"), "{err}");
    assert_eq!(refs_and_sidecars(&gitdir), before, "nothing landed");
    assert_eq!(workspace_state(tmp.path()), state_before);

    // Adopting eta as well: the edge lands on a real entity.
    {
        let eta = file.dispositions.get_mut("eta").unwrap();
        eta.disposition = "adopt".to_string();
        eta.reason.clear();
    }
    engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands once the target is adopted too");
    assert!(engine.get_entity(&EntityId::new("specs", "mu")).is_some());
    assert!(
        engine
            .get_entity(&EntityId::new("specs", "eta"))
            .is_some_and(|e| !e.stub)
    );
}

#[test]
fn a_valid_file_merges_once_and_refuses_the_second_time_as_stale() {
    let (tmp, mut engine) = staged();
    let gitdir = gitdir_of(tmp.path());
    let file = filled(&mut engine);
    let first = engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("a valid file is never refused");
    assert_eq!(
        first
            .entities
            .iter()
            .find(|e| e.slug == "zeta")
            .unwrap()
            .action,
        "none"
    );
    let after_first = refs_and_sidecars(&gitdir);
    let err = engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .unwrap_err();
    assert_eq!(err.code(), "PROPOSAL_STALE", "{err}");
    assert_eq!(err.details()["recorded"], file.target_tip);
    assert_eq!(err.details()["current"], first.target_tip_after);
    assert_eq!(
        after_first,
        refs_and_sidecars(&gitdir),
        "never applied twice"
    );
    assert_eq!(record_on(&gitdir, "specs").unwrap().proposals.len(), 1);
}

// ---------------------------------------------------------------------
// The record rides the target branch and every surface reads it
// ---------------------------------------------------------------------

/// Two successive proposals against one target: the first rejects eta,
/// the second fork re-proposes eta's body verbatim (marked by content
/// hash) beside a different card (never marked); the second merge
/// appends to the record; a third fork rewording eta is marked by id
/// against the first rejection; `proposal list` and the provenance read
/// name each; the member travels into an archive and is read off an
/// archive.
#[test]
fn the_record_marks_re_proposals_travels_into_archives_and_is_read_everywhere() {
    let (tmp, mut engine) = staged();
    let gitdir = gitdir_of(tmp.path());

    // First proposal: eta rejected, the rest as in the first test; the file
    // describes the proposal in the owner's words (untrimmed, so the
    // record shows the trim) and gives beta's adoption a reason. The
    // merge's note is given too: the file's description wins.
    let mut first = filled(&mut engine);
    let slot = first.dispositions.get_mut("eta").unwrap();
    slot.disposition = "reject".to_string();
    slot.reason = "weak sourcing".to_string();
    first.dispositions.get_mut("beta").unwrap().reason = "as proposed".to_string();
    const DESCRIPTION: &str =
        "A staged exercise by the project's own agent, not outside participation.";
    first.description = format!("  {DESCRIPTION}\n");
    let eta_hash = first
        .entries
        .iter()
        .find(|e| e.slug == "eta")
        .and_then(|e| e.content_hash.clone())
        .unwrap();
    let first_outcome = engine
        .proposal_merge(
            "specs-fork",
            &first,
            Actor::Cli,
            None,
            Some("the merge note, which the file's description outranks"),
        )
        .unwrap();
    assert!(engine.store().get(&EntityId::new("specs", "eta")).is_none());
    let after_first = engine.proposal_list("specs").unwrap();
    assert_eq!(
        after_first.proposals[0].description.as_deref(),
        Some(DESCRIPTION),
        "the file's description, trimmed, over the note"
    );
    assert_eq!(
        after_first.proposals[0].entities["beta"].reason.as_deref(),
        Some("as proposed"),
        "an adopt's reason is recorded like the others"
    );
    assert_eq!(
        after_first.proposals[0].entities["beta"].disposition,
        "adopt"
    );

    // Second fork: eta again, verbatim, and the same body as "Eta Two".
    engine.set_identity(Some(OWNER.to_string()));
    mem_management::fork_mem(
        &mut engine,
        MemForkParams {
            source: "specs".to_string(),
            sha: None,
            name: "specs-fork2".to_string(),
            remote: None,
            adopt: false,
            note: None,
            operator_mode: true,
            actor: Actor::Cli,
            client: None,
        },
    )
    .unwrap();
    engine.set_identity(Some("proposer-p2".to_string()));
    create(
        &mut engine,
        "specs-fork2",
        "Eta",
        sections("eta is new", "a new card"),
        Vec::new(),
    );
    create(
        &mut engine,
        "specs-fork2",
        "Eta Two",
        sections("eta is new", "a new card"),
        Vec::new(),
    );
    engine.set_identity(Some(MERGER.to_string()));

    let brief = engine.proposal_brief("specs-fork2").unwrap();
    let marks = |slug: &str| -> Vec<(String, String)> {
        brief
            .entries
            .iter()
            .find(|e| e.slug == slug)
            .unwrap()
            .re_proposal
            .iter()
            .map(|m| (m.matched_by.clone(), m.proposal.clone()))
            .collect()
    };
    assert_eq!(
        marks("eta"),
        vec![("content_hash".to_string(), first.proposal_id.clone())]
    );
    // A different card (another title, so another body) is never a
    // re-proposal.
    assert!(marks("eta-two").is_empty());
    assert_eq!(
        brief
            .entries
            .iter()
            .find(|e| e.slug == "eta")
            .unwrap()
            .content_hash,
        Some(eta_hash.clone()),
        "the same body proposes the same hash, whenever it was written"
    );

    // Second merge: eta adopted after all, eta-two rejected by the mark.
    // The skeleton's description slot is left empty and no note is
    // given: the entry records no description.
    let mut second = brief.clone();
    assert_eq!(second.description, "", "the skeleton emits the slot empty");
    second.dispositions.get_mut("eta").unwrap().disposition = "adopt".to_string();
    let slot = second.dispositions.get_mut("eta-two").unwrap();
    slot.disposition = "reject".to_string();
    slot.reason = "a duplicate of eta".to_string();
    let second_outcome = engine
        .proposal_merge("specs-fork2", &second, Actor::Cli, None, None)
        .unwrap();
    assert_eq!(second_outcome.merge_commits[0].identity, "proposer-p2");

    // The record holds both, in order; `proposal list` renders both,
    // the first's description under its header.
    let record = engine.proposal_list("specs").unwrap();
    assert_eq!(record.proposals.len(), 2);
    assert_eq!(record.proposals[0].id, first.proposal_id);
    assert_eq!(record.proposals[1].id, second.proposal_id);
    assert_eq!(
        record.proposals[0].description.as_deref(),
        Some(DESCRIPTION)
    );
    assert_eq!(record.proposals[1].description, None);
    assert_eq!(record.proposals[1].entities["eta"].disposition, "adopt");
    assert_eq!(record.proposals[1].entities["eta"].reason, None);
    assert_eq!(
        record.proposals[1].entities["eta-two"].disposition,
        "reject"
    );
    let md = memstead_base::ops::render_proposal_record("specs", &record);
    assert!(md.contains(&format!("## `{}`", first.proposal_id)), "{md}");
    assert!(md.contains(&format!("## `{}`", second.proposal_id)), "{md}");
    assert!(
        md.contains(&format!(
            "## `{}`\n\n{DESCRIPTION}\n\n- Proposer:",
            first.proposal_id
        )),
        "{md}"
    );
    assert!(md.contains("- `eta`: reject (weak sourcing)"), "{md}");
    assert!(md.contains("- `beta`: adopt (as proposed)"), "{md}");
    assert!(
        md.contains("- `eta-two`: reject (a duplicate of eta)"),
        "{md}"
    );
    assert!(!md.contains('\u{2014}'));
    assert_eq!(record_on(&gitdir, "specs").unwrap(), record);
    assert!(record_on(&gitdir, "specs-fork").is_none());
    assert!(record_on(&gitdir, "specs-fork2").is_none());
    // On the bytes: the first entry carries the key, the second has
    // none at all (an older reader sees the entry it always saw).
    let bytes = GitTreeBackend::new(gitdir.clone(), "refs/heads/specs".to_string())
        .read_entity(Path::new(RECORD))
        .unwrap()
        .unwrap();
    let raw: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(raw["version"], 1);
    assert_eq!(raw["proposals"][0]["description"], DESCRIPTION);
    assert!(
        raw["proposals"][1].get("description").is_none(),
        "no key when neither the file nor the note described the proposal: {raw}"
    );

    // A third fork rewording eta: marked by id against the first
    // rejection (the second proposal adopted it, and an adoption never
    // marks).
    engine.set_identity(Some(OWNER.to_string()));
    mem_management::fork_mem(
        &mut engine,
        MemForkParams {
            source: "specs".to_string(),
            sha: None,
            name: "specs-fork3".to_string(),
            remote: None,
            adopt: false,
            note: None,
            operator_mode: true,
            actor: Actor::Cli,
            client: None,
        },
    )
    .unwrap();
    engine.set_identity(Some("proposer-p3".to_string()));
    update_sections(
        &mut engine,
        ("specs-fork3", "eta"),
        &[("identity", "eta, reworded")],
        &[],
    );
    engine.set_identity(Some(MERGER.to_string()));
    let third = engine.proposal_brief("specs-fork3").unwrap();
    let eta3 = third.entries.iter().find(|e| e.slug == "eta").unwrap();
    assert_eq!(
        eta3.re_proposal
            .iter()
            .map(|m| (m.matched_by.clone(), m.proposal.clone()))
            .collect::<Vec<_>>(),
        vec![("id".to_string(), first.proposal_id.clone())]
    );

    // The provenance read names the proposal eta came from (one with
    // no description) and, on beta, the first proposal's description.
    let prov = engine.entity_provenance("specs", "specs--eta").unwrap();
    let created = prov.created_by.unwrap();
    assert_eq!(
        created.proposal.as_deref(),
        Some(second.proposal_id.as_str())
    );
    assert_eq!(created.identity.as_deref(), Some("proposer-p2"));
    assert_eq!(created.disposition.as_deref(), Some("adopt"));
    assert_eq!(created.proposal_description, None);
    let prov = engine.entity_provenance("specs", "specs--beta").unwrap();
    let modified = prov.last_modified_by.unwrap();
    assert_eq!(
        modified.proposal.as_deref(),
        Some(first.proposal_id.as_str())
    );
    assert_eq!(modified.disposition.as_deref(), Some("adopt"));
    assert_eq!(modified.proposal_description.as_deref(), Some(DESCRIPTION));
    let prov_json = serde_json::to_value(&modified).unwrap();
    assert_eq!(prov_json["proposal_description"], DESCRIPTION);
    assert!(
        serde_json::to_value(&created)
            .unwrap()
            .get("proposal_description")
            .is_none(),
        "absent from the wire when the record carries none"
    );
    // The record is not part of any entity's content hash: beta's hash
    // after the first merge is its hash after the second, which changed
    // the record and not beta.
    let beta = engine.store().get(&EntityId::new("specs", "beta")).unwrap();
    assert_eq!(
        beta.content_hash,
        first_outcome
            .entities
            .iter()
            .find(|e| e.slug == "beta")
            .unwrap()
            .content_hash
            .clone()
            .unwrap()
    );

    // The member travels into a sealed archive as a recognised meta
    // member, survives the canonical re-pack, and is read off an archive
    // mount's backend; the entities and the record agree.
    for mem in ["specs", "specs-fork2"] {
        engine
            .set_mem_version(mem, semver::Version::new(0, 1, 0), None)
            .unwrap();
    }
    let bytes = engine.export_mem_to_bytes("specs").unwrap();
    let validated = memstead_base::validator::validate_and_normalize_archive(&bytes).unwrap();
    let sealed = validated
        .proposals_bytes
        .expect("the archive carries the record");
    assert_eq!(ProposalRecord::from_bytes(&sealed).unwrap(), record);
    assert_eq!(
        ProposalRecord::from_bytes(&sealed).unwrap().proposals[0]
            .description
            .as_deref(),
        Some(DESCRIPTION),
        "the member carries the description through the strict validation"
    );
    let revalidated =
        memstead_base::validator::validate_and_normalize_archive(&validated.canonical_bytes)
            .unwrap();
    assert_eq!(revalidated.proposals_bytes.as_deref(), Some(&sealed[..]));
    let archive_path = tmp.path().join("specs.mem");
    std::fs::write(&archive_path, &validated.canonical_bytes).unwrap();
    let archive = memstead_base::storage::ArchiveBackend::new(archive_path);
    let off_archive = archive.read_proposal_record().unwrap().unwrap();
    assert_eq!(ProposalRecord::from_bytes(&off_archive).unwrap(), record);
    // A mem with no record seals no member: the second fork was made
    // after the first merge and the fork commit dropped the inherited
    // record (a fork carries none).
    let fork2 = engine.export_mem_to_bytes("specs-fork2").unwrap();
    assert!(
        memstead_base::validator::validate_and_normalize_archive(&fork2)
            .unwrap()
            .proposals_bytes
            .is_none()
    );
}

/// A file whose description slot is blank records the merge's note as
/// the proposal's description; whitespace alone in the slot counts as
/// blank.
#[test]
fn the_note_stands_in_for_an_absent_description() {
    let (_tmp, mut engine) = staged();
    let mut file = filled(&mut engine);
    file.description = "   \n".to_string();
    engine
        .proposal_merge(
            "specs-fork",
            &file,
            Actor::Cli,
            None,
            Some("merged after the weekly review"),
        )
        .unwrap();
    let record = engine.proposal_list("specs").unwrap();
    assert_eq!(record.proposals.len(), 1);
    assert_eq!(
        record.proposals[0].description.as_deref(),
        Some("merged after the weekly review")
    );
}

// ---------------------------------------------------------------------
// Body citations land as synthesised rows; authored rows stay
// ---------------------------------------------------------------------

/// A fork entity whose body cites another entity with a wiki-link
/// carries the schema's alias-emitted relation (`REFERENCES` under the
/// default schema, `manual_authoring: forbidden`) in its parsed row set.
/// The merge never authors that row: the precheck reads clean, the
/// landing re-synthesises it from the body, and a relation the proposer
/// declared by hand (`DEPENDS_ON`) lands beside it. Both a new entity
/// and an existing one gaining a citation.
#[test]
fn merge_lands_body_citations_as_synthesised_references_and_keeps_authored_rows() {
    let (tmp, mut engine) = staged();
    engine.set_identity(Some(PROPOSER.to_string()));
    create(
        &mut engine,
        "specs-fork",
        "Mu",
        sections("mu rests on [[specs-fork--alpha]]", "seed"),
        Vec::new(),
    );
    relate(&mut engine, ("specs-fork", "mu"), ("specs-fork", "beta"));
    update_sections(
        &mut engine,
        ("specs-fork", "beta"),
        &[(
            "identity",
            "beta as the proposer has it, after [[specs-fork--alpha]]",
        )],
        &[],
    );
    engine.set_identity(Some(MERGER.to_string()));

    let mut file = filled(&mut engine);
    file.dispositions.get_mut("mu").unwrap().disposition = "adopt".to_string();
    for slug in ["mu", "beta"] {
        let entry = file.entries.iter().find(|e| e.slug == slug).unwrap();
        assert!(
            matches!(entry.precheck.outcome, PrecheckOutcome::Clean),
            "{slug}: {:?}",
            entry.precheck
        );
    }

    let outcome = engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands");
    assert!(outcome.validation.is_clean(), "{:?}", outcome.validation);
    let by_slug: BTreeMap<&str, &memstead_base::ops::proposal::MergedEntity> = outcome
        .entities
        .iter()
        .map(|e| (e.slug.as_str(), e))
        .collect();
    assert_eq!(by_slug["mu"].action, "created");
    assert_eq!(by_slug["beta"].action, "updated");

    let rows = |engine: &memstead_base::Engine, slug: &str| -> Vec<(String, String)> {
        engine
            .store()
            .get(&EntityId::new("specs", slug))
            .unwrap()
            .relationships
            .iter()
            .map(|r| (r.rel_type.clone(), r.target.to_string()))
            .collect()
    };
    let mu = rows(&engine, "mu");
    assert!(
        mu.contains(&("REFERENCES".to_string(), "specs--alpha".to_string())),
        "the citation is synthesised under the target's id: {mu:?}"
    );
    assert!(
        mu.contains(&("DEPENDS_ON".to_string(), "specs--beta".to_string())),
        "the authored row lands: {mu:?}"
    );
    assert_eq!(mu.len(), 2, "{mu:?}");
    let beta = rows(&engine, "beta");
    assert!(
        beta.contains(&("REFERENCES".to_string(), "specs--alpha".to_string())),
        "an existing entity gains its citation: {beta:?}"
    );
    assert!(
        engine
            .store()
            .get(&EntityId::new("specs", "beta"))
            .unwrap()
            .sections["identity"]
            .contains("[[specs--alpha]]")
    );
    assert!(
        engine
            .conformance_findings("specs", None)
            .unwrap()
            .is_empty()
    );

    // A second boot reads the same rows off the branch.
    let engine2 = engine_from_workspace_root(tmp.path()).unwrap();
    assert_eq!(rows(&engine2, "mu"), mu);
    assert_eq!(rows(&engine2, "beta"), beta);
}

// ---------------------------------------------------------------------
// A check is recorded only for an entity the merge created or updated
// ---------------------------------------------------------------------

/// The owner made beta read exactly as the proposer has it, so the
/// landing is a no-op; `adopt_with_changes` with a body that restates
/// the landed version amends nothing: the action is `noop` and no
/// verification check is written. A body that differs is an update by
/// the amend alone: `updated`, with the check.
#[test]
fn a_noop_landing_records_no_check_and_an_amend_alone_counts_as_an_update() {
    for (purpose, action, checked) in [
        ("beta's purpose, sharpened", "noop", false),
        ("beta's purpose, sharpened by the owner", "updated", true),
    ] {
        let (_tmp, mut engine) = staged();
        engine.set_identity(Some(OWNER.to_string()));
        update_sections(
            &mut engine,
            ("specs", "beta"),
            &[
                ("identity", "beta as the proposer has it"),
                ("purpose", "beta's purpose, sharpened"),
            ],
            &[("level", "M1")],
        );
        engine.set_identity(Some(MERGER.to_string()));
        let mut file = filled(&mut engine);
        let slot = file.dispositions.get_mut("beta").unwrap();
        slot.disposition = "adopt_with_changes".to_string();
        slot.reason = "the same words on both sides".to_string();
        slot.body = Some(serde_json::json!({
            "sections": {"identity": "beta as the proposer has it", "purpose": purpose},
            "metadata": {"level": "M1"}
        }));

        let outcome = engine
            .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
            .expect("the merge lands");
        let beta = outcome.entities.iter().find(|e| e.slug == "beta").unwrap();
        assert_eq!(beta.action, action, "{purpose}: {outcome:?}");
        assert_eq!(beta.check_recorded, checked, "{purpose}");
        let (state, _) = engine.entity_check_state("specs", "specs--beta").unwrap();
        assert_eq!(
            state,
            if checked {
                CheckState::CheckedOk
            } else {
                CheckState::NeverChecked
            },
            "{purpose}"
        );
        let amended: Vec<&str> = outcome
            .amend_commit
            .iter()
            .flat_map(|c| c.entities.iter().map(String::as_str))
            .collect();
        assert_eq!(amended.contains(&"specs--beta"), checked, "{purpose}");
        assert!(
            !outcome.merge_commits[0]
                .entities
                .contains(&"specs--beta".to_string()),
            "a no-op landing is in no merge commit: {outcome:?}"
        );
        assert_eq!(
            engine
                .store()
                .get(&EntityId::new("specs", "beta"))
                .unwrap()
                .sections["purpose"],
            purpose
        );
    }
}

// ---------------------------------------------------------------------
// After the last commit: bookkeeping failures are warnings, not refusals
// ---------------------------------------------------------------------

/// Once the last commit is on the branch the merge has landed, and a
/// failure of the bookkeeping after it must not read as a refusal: with
/// the mem's checks ref unwritable (a ref file sits where the checks
/// namespace's directory goes, so no ref can be created under it), the
/// merge returns an outcome, the commits and the record
/// stand, every created or updated entity carries `check_recorded:
/// false`, and the warnings name each check that was not recorded.
#[test]
fn a_failure_after_the_last_commit_is_a_warning_on_a_landed_merge() {
    let (tmp, mut engine) = staged();
    let gitdir = gitdir_of(tmp.path());
    let target_tip_before = sha_of(&gitdir, "refs/heads/specs").unwrap();
    let file = filled(&mut engine);
    std::fs::create_dir_all(gitdir.join("refs/memstead")).unwrap();
    std::fs::write(
        gitdir.join("refs/memstead/checks"),
        format!("{target_tip_before}\n"),
    )
    .unwrap();

    let outcome = engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge landed before the ledger was touched");

    assert_ne!(outcome.target_tip_after, target_tip_before);
    assert_eq!(
        sha_of(&gitdir, "refs/heads/specs").as_deref(),
        Some(outcome.target_tip_after.as_str()),
        "the commits stand"
    );
    assert!(record_on(&gitdir, "specs").is_some(), "the record stands");
    let unchecked: Vec<&str> = outcome
        .entities
        .iter()
        .filter(|e| matches!(e.action.as_str(), "created" | "updated"))
        .map(|e| e.target_id.as_str())
        .collect();
    assert!(!unchecked.is_empty());
    assert!(
        outcome.entities.iter().all(|e| !e.check_recorded),
        "{:?}",
        outcome.entities
    );
    assert_eq!(
        outcome.warnings.len(),
        unchecked.len(),
        "{:?}",
        outcome.warnings
    );
    for (id, w) in unchecked.iter().zip(&outcome.warnings) {
        // A failed step after the landed commit is the write's own
        // follow-up warning, naming the step.
        assert_eq!(w.code, "WRITE_FOLLOW_UP_FAILED", "{w:?}");
        assert_eq!(w.details["step"], "check_record", "{w:?}");
        let detail = w.details["detail"].as_str().unwrap_or_default();
        assert!(
            detail.starts_with(&format!("{id}: the verification check was not recorded")),
            "{w:?}"
        );
        assert!(detail.contains("memstead check"), "{w:?}");
    }
    assert!(outcome.validation.is_clean(), "{:?}", outcome.validation);
    let rendered = memstead_base::ops::render_proposal_merge(&outcome);
    assert!(rendered.contains("## Warnings"), "{rendered}");
    assert!(
        rendered.contains(&outcome.warnings[0].message),
        "the renderer lists each warning: {rendered}"
    );
    assert!(
        serde_json::to_value(&outcome).unwrap()["warnings"].is_array(),
        "warnings serialise when present"
    );
}

// ---------------------------------------------------------------------
// Several proposers: the merge lands whole or not at all
// ---------------------------------------------------------------------

/// The record entry the merge writes for `file` at `at`, byte for byte:
/// what the test occupies in the object store so the commit that
/// carries it fails.
fn predicted_record(
    file: &ProposalBrief,
    proposer: &str,
    at: &str,
    engine: &memstead_base::Engine,
) -> Vec<u8> {
    let entities = file
        .entries
        .iter()
        .map(|e| {
            let slot = &file.dispositions[&e.slug];
            let reason = slot.reason.trim();
            // The origin marks the merge records for an adopted body: one
            // prepared hash per load-bearing section of the fork's version,
            // which is what lands in the target (normalisation touches
            // self-links, and the stamps are outside the prepared form).
            // Predicting the record's bytes means predicting these too.
            let landed_sections = (slot.disposition == "adopt")
                .then(|| {
                    let id = memstead_base::EntityId::canonical(&e.fork_id);
                    let entity = engine.get_entity(&id)?;
                    let type_def = engine
                        .schemas()
                        .get(id.mem())
                        .and_then(|schema| schema.get_type(&entity.entity_type));
                    let marks = memstead_base::preparation::entity_load_bearing_section_marks(
                        entity,
                        type_def.as_deref(),
                    );
                    (!marks.is_empty()).then_some(marks)
                })
                .flatten();
            (
                e.slug.clone(),
                memstead_base::ops::proposal::RecordedDisposition {
                    disposition: slot.disposition.clone(),
                    reason: (!reason.is_empty()).then(|| reason.to_string()),
                    content_hash: e.content_hash.clone(),
                    landed_sections,
                },
            )
        })
        .collect();
    ProposalRecord {
        proposals: vec![memstead_base::ops::proposal::ProposalRecordEntry {
            id: file.proposal_id.clone(),
            proposer: Some(proposer.to_string()),
            ancestor: file.ancestor.clone(),
            base: file.base.clone(),
            target_tip: file.target_tip.clone(),
            merged_by: Some(MERGER.to_string()),
            at: at.to_string(),
            description: None,
            entities,
        }],
        ..ProposalRecord::default()
    }
    .to_bytes()
}

/// Two proposers, so two commits in slug order: `proposer-p2`'s alpha
/// first, then `proposer-p1`'s entities with the record. The record's
/// blob is made unwritable before the merge (its object path in the
/// mem-repo is occupied by a directory; the bytes are predictable
/// under a pinned clock), so the second commit fails at commit time
/// after the first landed. The landed commit stands: it is on the
/// branch, the store reads alpha as it landed, and the refusal reports
/// per commit (`RENAME_PARTIAL_FAILURE`, the shape every operation that
/// lands in parts reports) that the first landed and the second did not.
#[test]
fn a_failure_after_the_first_proposer_commit_reports_it_landed() {
    let (tmp, mut engine) = staged();
    let gitdir = gitdir_of(tmp.path());
    engine.set_identity(Some("proposer-p2".to_string()));
    update_sections(
        &mut engine,
        ("specs-fork", "alpha"),
        &[("identity", "alpha as the second proposer has it")],
        &[],
    );
    engine.set_identity(Some(MERGER.to_string()));
    let before = refs_and_sidecars(&gitdir);
    let state_before = workspace_state(tmp.path());
    let mut file = filled(&mut engine);
    file.dispositions.get_mut("alpha").unwrap().disposition = "adopt".to_string();

    // The clock pinned, the record's bytes are known before the merge.
    engine.set_mutation_clock(std::sync::Arc::new(|| {
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000)
    }));
    let record = predicted_record(
        &file,
        "proposer-p2, proposer-p1",
        "2027-01-15T08:00:00Z",
        &engine,
    );
    let oid = gix::objs::compute_hash(gix::hash::Kind::Sha1, gix::objs::Kind::Blob, &record)
        .unwrap()
        .to_string();
    let obstacle = gitdir.join("objects").join(&oid[..2]).join(&oid[2..]);
    assert!(!obstacle.exists(), "the record is not yet an object");
    std::fs::create_dir_all(&obstacle).unwrap();

    let err = engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .unwrap_err();
    let _ = (&before, &state_before);
    assert_eq!(err.code(), "RENAME_PARTIAL_FAILURE", "{err}");
    let details = err.details();
    let mems = details["mems"].as_array().expect("per-commit report");
    assert_eq!(mems.len(), 2, "{details}");
    assert_eq!(mems[0]["landed"], true, "{details}");
    assert_eq!(mems[0]["items"][0]["id"], "specs--alpha", "{details}");
    assert_eq!(mems[1]["landed"], false, "{details}");
    assert!(
        mems[1]["error"]
            .as_str()
            .unwrap_or_default()
            .contains("proposals.json"),
        "{details}"
    );

    // The first proposer's commit stands on the branch, one commit past
    // the pinned tip, and the store reads alpha as it landed.
    let tip = sha_of(&gitdir, "refs/heads/specs").unwrap();
    assert_ne!(tip, file.target_tip, "the landed commit was not unwound");
    let repo = gix::open(&gitdir).unwrap();
    let parent = repo
        .find_commit(gix::ObjectId::from_hex(tip.as_bytes()).unwrap())
        .unwrap()
        .parent_ids()
        .next()
        .unwrap()
        .to_string();
    assert_eq!(parent, file.target_tip);
    assert!(
        record_on(&gitdir, "specs").is_none(),
        "the record did not land"
    );
    assert_eq!(
        engine
            .store()
            .get(&EntityId::new("specs", "alpha"))
            .unwrap()
            .sections["identity"],
        "alpha as the second proposer has it"
    );
    std::fs::remove_dir_all(&obstacle).unwrap();
}

// ---------------------------------------------------------------------
// Entity-grain origin: a merged contribution is a stranger's prose
// inside a first-party mem
// ---------------------------------------------------------------------

/// The case the mem grain cannot answer. `specs` is writable, so every
/// read called it first-party; after a merge some of its entities are a
/// contributor's bytes. The adopted ones read third-party, the owner's own
/// stay first-party, and the entity the owner rewrote while adopting
/// (`adopt_with_changes`, whose body the owner typed) is first-party too.
#[test]
fn an_adopted_body_reads_third_party_while_the_owner_has_not_rewritten_it() {
    let (tmp, mut engine) = staged();
    let file = filled(&mut engine);
    engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands");

    let origin = |engine: &memstead_base::Engine, slug: &str| {
        engine.entity_origin_class(&EntityId::new("specs", slug))
    };
    assert_eq!(
        engine.mem_origin_class("specs"),
        memstead_base::render::OriginClass::FirstParty,
        "the mem itself stays first-party: this is the case the mem grain misses"
    );
    assert_eq!(
        origin(&engine, "beta"),
        memstead_base::render::OriginClass::ThirdParty,
        "an adopted body is the proposer's prose"
    );
    assert_eq!(
        origin(&engine, "alpha"),
        memstead_base::render::OriginClass::FirstParty,
        "an entity the owner wrote and no proposal touched is the owner's"
    );
    assert_eq!(
        origin(&engine, "epsilon"),
        memstead_base::render::OriginClass::FirstParty,
        "adopt_with_changes lands the owner's own body, so it is first-party"
    );

    // The text channel says so, and contains the body: this is the channel
    // the reading agent takes as the document's voice.
    let entity = engine
        .get_entity(&EntityId::new("specs", "beta"))
        .cloned()
        .unwrap();
    let md = memstead_base::render::render_entity_markdown_with_signals(
        &entity,
        None,
        None,
        None,
        Some(origin(&engine, "beta")),
    );
    assert!(md.contains("_origin: third-party"), "{md}");
    assert!(md.contains("_quote: memstead-quote-"), "{md}");
    drop(tmp);
}

/// The staleness comparison is the LOAD-BEARING form, not the file hash.
/// A notes-only edit by the owner (here `rationale`, which the `spec`
/// type does not require) leaves the contributor's claim standing, so the
/// mark holds; rewriting a load-bearing section is the owner taking the
/// claim over, and the mark expires. Keyed on the file hash, the first
/// edit would have promoted a stranger's sentences to first-party.
#[test]
fn a_notes_edit_keeps_the_mark_and_a_load_bearing_rewrite_clears_it() {
    let (tmp, mut engine) = staged();
    let file = filled(&mut engine);
    engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands");
    engine.set_identity(Some(MERGER.to_string()));

    let id = EntityId::new("specs", "beta");
    assert_eq!(
        engine.entity_origin_class(&id),
        memstead_base::render::OriginClass::ThirdParty
    );

    update_sections(
        &mut engine,
        ("specs", "beta"),
        &[("rationale", "the owner's own filing note, beside the claim")],
        &[],
    );
    assert_eq!(
        engine.entity_origin_class(&id),
        memstead_base::render::OriginClass::ThirdParty,
        "a notes-only edit is bookkeeping: the contributor's claim still stands"
    );

    update_sections(
        &mut engine,
        ("specs", "beta"),
        &[
            ("identity", "the owner's own account of what beta is"),
            ("purpose", "the owner's own account of what beta is for"),
        ],
        &[],
    );
    assert_eq!(
        engine.entity_origin_class(&id),
        memstead_base::render::OriginClass::FirstParty,
        "rewriting every load-bearing section is the owner taking the claim over"
    );
    drop(tmp);
}

/// The whole-mem document is the surface read whole and believed, so a
/// merged contribution is contained inside it: the header's one provenance
/// line speaks for the mem, and it would be false about the adopted body.
/// The owner's own entities are untouched, so the document a mem with no
/// adopted body exports stays what it was.
#[test]
fn the_llms_document_contains_an_adopted_body_and_leaves_the_owners_alone() {
    let (tmp, mut engine) = staged();
    let file = filled(&mut engine);
    engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands");

    let doc = engine
        .render_llms_txt(
            "specs",
            &memstead_base::engine::export_llms_txt::LlmsTxtContext::default(),
        )
        .expect("the document renders");
    assert!(
        doc.contains("Provenance: first-party"),
        "the header still vouches for the mem: {doc}"
    );
    let markers: Vec<&str> = doc
        .lines()
        .filter(|l| l.starts_with("<<< memstead-quote-"))
        .collect();
    assert_eq!(
        markers.len(),
        engine
            .store()
            .all_entities()
            .filter(|e| e.mem == "specs"
                && !e.stub
                && engine.entity_origin_class(&e.id).is_third_party())
            .count(),
        "one contained block per third-party entity, and no others: {doc}"
    );
    assert!(!markers.is_empty(), "the fixture adopted at least one body");
    for marker in &markers {
        let m = marker.trim_start_matches("<<< ");
        assert_eq!(
            doc.matches(&format!(">>> {m}")).count(),
            1,
            "each block closes exactly once"
        );
    }
    drop(tmp);
}

/// A rejection retires nothing, proved on a MIXED merge: the brief adopts
/// one slug and rejects the marked one, so the merge writes a `reject`
/// entry with no marks beside the standing mark in the same entry that
/// lands a body (an all-reject merge writes its entry in a commit of its
/// own; `an_all_reject_merge_lands_the_record_alone_under_the_merger`).
///
/// Read as a retirement, a contributor could clear a standing mark at will:
/// they choose which slugs a brief covers, and a rejection is the owner
/// declining a change, never evidence that they rewrote the claim.
#[test]
fn a_later_rejected_proposal_does_not_retire_a_standing_mark() {
    let (tmp, mut engine) = staged();
    let file = filled(&mut engine);
    engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the first merge lands");
    let id = EntityId::new("specs", "beta");
    assert_eq!(
        engine.entity_origin_class(&id),
        memstead_base::render::OriginClass::ThirdParty
    );

    // The contributor touches the marked slug and one more; the owner adopts
    // the other and rejects the marked one, so the record gains a `reject`
    // entry for `beta` in a merge that does land.
    engine.set_identity(Some(PROPOSER.to_string()));
    update_sections(
        &mut engine,
        ("specs-fork", "beta"),
        &[("purpose", "the proposer's second attempt at beta")],
        &[],
    );
    create(
        &mut engine,
        "specs-fork",
        "Mu Second Contribution",
        sections("mu as the proposer wrote it", "a second contribution"),
        Vec::new(),
    );
    engine.set_identity(Some(MERGER.to_string()));
    let mut second = engine.proposal_brief("specs-fork").unwrap();
    for (slug, slot) in second.dispositions.iter_mut() {
        if slug == "mu-second-contribution" {
            slot.disposition = "adopt".to_string();
            slot.reason = String::new();
        } else {
            slot.disposition = "reject".to_string();
            slot.reason = "not this time".to_string();
        }
    }
    engine
        .proposal_merge("specs-fork", &second, Actor::Cli, None, None)
        .expect("the mixed merge lands");

    let record = engine.proposal_list("specs").unwrap();
    let rejected_entry = record
        .proposals
        .last()
        .and_then(|p| p.entities.get("beta"))
        .expect("the second merge recorded a disposition for beta");
    assert_eq!(rejected_entry.disposition, "reject");
    assert!(
        rejected_entry.landed_sections.is_none(),
        "a reject carries no marks, which is exactly what must not read as a retirement"
    );
    assert_eq!(
        engine.entity_origin_class(&id),
        memstead_base::render::OriginClass::ThirdParty,
        "the first proposer's bytes are still in beta, so it is still their prose"
    );
    drop(tmp);
}

/// The mark is per load-bearing section, so rewriting one of them does not
/// launder the others. With one hash over the whole load-bearing form, an
/// owner who tightened `purpose` would have had the contributor's
/// `identity` served as the workspace's own claim.
#[test]
fn rewriting_one_load_bearing_section_leaves_the_others_marked() {
    let (tmp, mut engine) = staged();
    let file = filled(&mut engine);
    engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands");
    engine.set_identity(Some(MERGER.to_string()));
    let id = EntityId::new("specs", "beta");

    update_sections(
        &mut engine,
        ("specs", "beta"),
        &[("purpose", "the owner's own account of what beta is for")],
        &[],
    );
    assert_eq!(
        engine.entity_origin_class(&id),
        memstead_base::render::OriginClass::ThirdParty,
        "identity is still the contributor's sentence"
    );

    update_sections(
        &mut engine,
        ("specs", "beta"),
        &[("identity", "the owner's own account of what beta is")],
        &[],
    );
    assert_eq!(
        engine.entity_origin_class(&id),
        memstead_base::render::OriginClass::FirstParty,
        "with every load-bearing section rewritten, the entity is the owner's"
    );
    drop(tmp);
}

/// A rename does not launder an adopted body. The mark is matched by
/// section content and the load-bearing form excludes the title, so the
/// renamed entity still carries the contributor's bytes and still says so.
#[test]
fn renaming_an_adopted_entity_keeps_its_origin() {
    let (tmp, mut engine) = staged();
    let file = filled(&mut engine);
    engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands");
    engine.set_identity(Some(MERGER.to_string()));

    engine
        .rename_entity(
            RenameEntityArgs {
                id: EntityId::new("specs", "beta"),
                expected_hash: memstead_base::ExpectedHash::from_token(
                    engine
                        .get_entity(&EntityId::new("specs", "beta"))
                        .map(|e| e.content_hash.clone()),
                ),
                new_title: "Beta Renamed By The Owner".to_string(),
            },
            Actor::Cli,
            None,
            None,
        )
        .expect("the rename lands");

    let renamed = EntityId::new("specs", "beta-renamed-by-the-owner");
    assert!(engine.get_entity(&renamed).is_some(), "the rename landed");
    assert_eq!(
        engine.entity_origin_class(&renamed),
        memstead_base::render::OriginClass::ThirdParty,
        "a rename moves the id, not the authorship"
    );
    drop(tmp);
}

/// A retype that RE-KEYS sections does not launder a contributor's prose. A
/// `section_map` moves content to another key without changing it, and a
/// mark's hash covers its key, so an unfollowed mark would stop matching
/// while the stranger's sentences sit there byte-identical. The marks follow
/// the re-key in the retype's own commit.
#[test]
fn a_retype_that_rekeys_sections_keeps_the_origin() {
    let (tmp, mut engine) = staged();
    let file = filled(&mut engine);
    engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands");
    engine.set_identity(Some(MERGER.to_string()));
    let id = EntityId::new("specs", "beta");
    assert_eq!(
        engine.entity_origin_class(&id),
        memstead_base::render::OriginClass::ThirdParty
    );

    // `memo` declares `claim`/`context`, so the spec's `identity`/`purpose`
    // must be re-keyed to land at all.
    engine
        .retype_entity(
            memstead_base::RetypeEntityArgs {
                id: id.clone(),
                target_type: "memo".to_string(),
                expected_hash: memstead_base::ExpectedHash::from_token(
                    engine.get_entity(&id).map(|e| e.content_hash.clone()),
                ),
                section_map: indexmap::IndexMap::from_iter([
                    ("identity".to_string(), "claim".to_string()),
                    ("purpose".to_string(), "context".to_string()),
                ]),
                drop_metadata: vec!["level".to_string(), "stability".to_string()],
                dry_run: false,
            },
            Actor::Cli,
            None,
            None,
        )
        .expect("the retype lands");

    assert_eq!(
        engine.entity_origin_class(&id),
        memstead_base::render::OriginClass::ThirdParty,
        "a retype moves the section keys, not the authorship"
    );
    drop(tmp);
}

/// A schema repin does not flip an adopted entity. The read consults no
/// schema and no type, so the marks cannot move under it; this asserts that
/// the independence is real rather than incidental.
#[test]
fn a_schema_repin_keeps_the_origin() {
    let (tmp, mut engine) = staged();
    let file = filled(&mut engine);
    engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands");
    engine.set_identity(Some(MERGER.to_string()));
    let id = EntityId::new("specs", "beta");

    let target: memstead_schema::SchemaRef = "default@1.1.0".parse().expect("a valid pin");
    engine
        .set_mem_schema("specs", &target)
        .expect("the repin lands");
    assert_eq!(
        engine.entity_origin_class(&id),
        memstead_base::render::OriginClass::ThirdParty,
        "the comparison does not depend on the pin, so a repin cannot clear a mark"
    );
    drop(tmp);
}

/// An owner entity that shares one section's bytes with an adopted body is
/// NOT branded a stranger's. The lookup is by slug, so nothing infers a
/// moved body from matching content: a type whose load-bearing set is one
/// section makes that inference a one-line coincidence, and a contributor
/// could aim it by getting a copy of an owner entity adopted.
#[test]
fn an_owner_entity_sharing_a_section_with_an_adopted_body_stays_first_party() {
    let (tmp, mut engine) = staged();
    let file = filled(&mut engine);
    engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands");
    engine.set_identity(Some(MERGER.to_string()));

    let adopted = engine
        .get_entity(&EntityId::new("specs", "beta"))
        .cloned()
        .expect("beta landed");
    let shared: Vec<(&str, &str)> = adopted
        .sections
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    create(
        &mut engine,
        "specs",
        "Owner Twin",
        shared
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        Vec::new(),
    );

    assert_eq!(
        engine.entity_origin_class(&EntityId::new("specs", "owner-twin")),
        memstead_base::render::OriginClass::FirstParty,
        "the owner's own entity is theirs, however much text it shares"
    );
    assert_eq!(
        engine.entity_origin_class(&EntityId::new("specs", "beta")),
        memstead_base::render::OriginClass::ThirdParty,
        "and the adopted body is still the contributor's"
    );
    drop(tmp);
}

/// Renaming an entity that an ADOPTED body links to does not launder that
/// body. The rename retargets the referrer's wiki-link, which moves the
/// marked bytes without being an authorship event (the engine says so itself
/// by not bumping `last_modified`), so the marks are recomputed over the new
/// bytes in the same commit. Unfollowed, ordinary owner housekeeping served a
/// contributor's untouched sentences as the workspace's own, and the
/// contributor plants it for free by writing one wiki-link.
#[test]
fn renaming_a_linked_entity_keeps_the_linking_adopted_body_third_party() {
    let (tmp, mut engine) = staged();
    // The contributor's body points at an entity of the target mem.
    engine.set_identity(Some(PROPOSER.to_string()));
    update_sections(
        &mut engine,
        ("specs-fork", "beta"),
        &[
            ("identity", "beta as the proposer has it, see [[alpha]]"),
            ("purpose", "why beta matters, see [[alpha]] again"),
        ],
        &[],
    );
    engine.set_identity(Some(MERGER.to_string()));
    let file = filled(&mut engine);
    engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands");
    let beta = EntityId::new("specs", "beta");
    assert_eq!(
        engine.entity_origin_class(&beta),
        memstead_base::render::OriginClass::ThirdParty
    );

    engine
        .rename_entity(
            RenameEntityArgs {
                id: EntityId::new("specs", "alpha"),
                expected_hash: memstead_base::ExpectedHash::from_token(
                    engine
                        .get_entity(&EntityId::new("specs", "alpha"))
                        .map(|e| e.content_hash.clone()),
                ),
                new_title: "Alpha Renamed".to_string(),
            },
            Actor::Cli,
            None,
            None,
        )
        .expect("the rename lands");

    let rewritten = engine
        .get_entity(&beta)
        .expect("beta still exists")
        .sections
        .get("identity")
        .cloned()
        .unwrap_or_default();
    assert!(
        rewritten.contains("alpha-renamed"),
        "the rename really did rewrite the adopted body: {rewritten}"
    );
    assert_eq!(
        engine.entity_origin_class(&beta),
        memstead_base::render::OriginClass::ThirdParty,
        "a link retarget is a foreign-key change, not the owner taking the claim over"
    );
    drop(tmp);
}

/// The record stays READABLE after a retype that carries nothing. Writing a
/// structurally empty mark map instead would fail the whole mem closed: every
/// entity served third-party with `PROPOSAL_RECORD_UNREADABLE`, from three
/// ordinary owner actions in a row.
#[test]
fn a_retype_after_a_full_rewrite_leaves_the_record_readable() {
    let (tmp, mut engine) = staged();
    let file = filled(&mut engine);
    engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("the merge lands");
    engine.set_identity(Some(MERGER.to_string()));
    let id = EntityId::new("specs", "beta");

    // The owner takes the claim over in their own words.
    update_sections(
        &mut engine,
        ("specs", "beta"),
        &[
            ("identity", "the owner's own account of what beta is"),
            ("purpose", "the owner's own account of what beta is for"),
        ],
        &[],
    );
    assert_eq!(
        engine.entity_origin_class(&id),
        memstead_base::render::OriginClass::FirstParty
    );

    // And then decides it is really a memo.
    engine
        .retype_entity(
            memstead_base::RetypeEntityArgs {
                id: id.clone(),
                target_type: "memo".to_string(),
                expected_hash: memstead_base::ExpectedHash::from_token(
                    engine.get_entity(&id).map(|e| e.content_hash.clone()),
                ),
                section_map: indexmap::IndexMap::from_iter([
                    ("identity".to_string(), "claim".to_string()),
                    ("purpose".to_string(), "context".to_string()),
                ]),
                drop_metadata: vec!["level".to_string(), "stability".to_string()],
                dry_run: false,
            },
            Actor::Cli,
            None,
            None,
        )
        .expect("the retype lands");

    assert!(
        engine.proposal_record_error("specs").is_none(),
        "the record is still readable: {:?}",
        engine.proposal_record_error("specs")
    );
    assert_eq!(
        engine.entity_origin_class(&EntityId::new("specs", "alpha")),
        memstead_base::render::OriginClass::FirstParty,
        "and a sibling entity is not relabelled by a defect that never happened"
    );
    drop(tmp);
}

// ---------------------------------------------------------------------
// An all-reject merge lands the record alone
// ---------------------------------------------------------------------

/// A merge is a decision record before it is a content change. With
/// every entry rejected there is no proposer to land under, so the
/// merge lands one commit on the target branch under the merger's
/// identity carrying the record alone, parent-pinned like every merge
/// commit: `proposal list` shows the proposal with every rejection and
/// its reason and the proposer the fork's commits name, a second brief
/// of the same fork marks the re-proposal, and the fork is untouched.
#[test]
fn an_all_reject_merge_lands_the_record_alone_under_the_merger() {
    let (tmp, mut engine) = staged();
    let gitdir = gitdir_of(tmp.path());
    let mut file = engine.proposal_brief("specs-fork").unwrap();
    for slot in file.dispositions.values_mut() {
        slot.disposition = "reject".to_string();
        slot.reason = "not this round".to_string();
    }
    file.description = "the whole round declined".to_string();
    let target_before = sha_of(&gitdir, "refs/heads/specs").unwrap();
    let fork_before = sha_of(&gitdir, "refs/heads/specs-fork").unwrap();

    let outcome = engine
        .proposal_merge("specs-fork", &file, Actor::Cli, None, None)
        .expect("an all-reject merge lands");

    // One commit, under the merger, touching no entity.
    assert_eq!(outcome.merge_commits.len(), 1, "{outcome:?}");
    let commit = &outcome.merge_commits[0];
    assert_eq!(commit.identity, MERGER);
    assert!(commit.entities.is_empty());
    assert!(outcome.amend_commit.is_none());
    assert_eq!(outcome.target_tip_before, target_before);
    assert_eq!(outcome.target_tip_after, commit.sha);
    assert_ne!(outcome.target_tip_after, target_before);
    assert_eq!(
        sha_of(&gitdir, "refs/heads/specs").as_deref(),
        Some(commit.sha.as_str())
    );
    assert_eq!(
        sha_of(&gitdir, "refs/heads/specs-fork").unwrap(),
        fork_before,
        "nothing is written to the fork"
    );
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);
    assert!(
        outcome
            .entities
            .iter()
            .all(|e| e.disposition == "reject" && e.action == "none" && !e.check_recorded),
        "{:?}",
        outcome.entities
    );
    // The rejected entries the fork's commits attribute name their
    // proposer on the outcome too.
    assert_eq!(
        outcome
            .entities
            .iter()
            .find(|e| e.slug == "beta")
            .and_then(|e| e.proposer.as_deref()),
        Some(PROPOSER)
    );

    // The commit's trailers: the merger's identity, and the proposal
    // trailers beside it.
    let message = std::process::Command::new("git")
        .args([
            "--git-dir",
            gitdir.to_str().unwrap(),
            "log",
            "-1",
            "--format=%B",
        ])
        .arg(&commit.sha)
        .output()
        .unwrap();
    let message = String::from_utf8(message.stdout).unwrap();
    assert!(
        message.starts_with(&format!("memstead: proposal-merge {}", outcome.proposal_id)),
        "{message}"
    );
    assert!(
        message.contains(&format!("Identity: {MERGER}")),
        "{message}"
    );
    assert!(
        message.contains(&format!("Merged-By: {MERGER}")),
        "{message}"
    );
    assert!(
        message.contains(&format!("Proposal: {}", outcome.proposal_id)),
        "{message}"
    );

    // The record on the target branch: one entry, every disposition a
    // reject with its reason, the proposer named, the description kept.
    let record = record_on(&gitdir, "specs").expect("the record is on the target branch");
    assert_eq!(record.proposals.len(), 1);
    let entry = &record.proposals[0];
    assert_eq!(entry.id, outcome.proposal_id);
    assert_eq!(entry.merged_by.as_deref(), Some(MERGER));
    assert_eq!(
        entry.description.as_deref(),
        Some("the whole round declined")
    );
    assert_eq!(entry.proposer.as_deref(), Some(PROPOSER));
    assert_eq!(entry.entities.len(), file.dispositions.len());
    for (slug, d) in &entry.entities {
        assert_eq!(d.disposition, "reject", "{slug}");
        assert_eq!(d.reason.as_deref(), Some("not this round"), "{slug}");
        assert!(d.landed_sections.is_none(), "{slug}");
    }
    assert_eq!(engine.proposal_list("specs").unwrap(), record);

    // A second brief of the same fork marks every entry a re-proposal
    // against the rejection just recorded.
    let again = engine.proposal_brief("specs-fork").unwrap();
    assert_eq!(again.target_tip, commit.sha);
    let beta = again
        .entries
        .iter()
        .find(|e| e.slug == "beta")
        .expect("beta is still proposed");
    assert!(
        beta.re_proposal
            .iter()
            .any(|m| m.reason.as_deref() == Some("not this round")),
        "{:?}",
        beta.re_proposal
    );
    drop(tmp);
}

// ---------------------------------------------------------------------
// The merge and a second writer
// ---------------------------------------------------------------------

/// The write lock's file of the target mem.
fn target_lock_path(engine: &memstead_base::Engine) -> PathBuf {
    let mount = engine.mount("specs").expect("the target is mounted");
    memstead_git_branch::storage::instantiate_full_backend(mount)
        .expect("backend instantiates")
        .write_lock_path()
        .expect("a git-branch mem has a write lock")
}

/// While another process holds the target mem's write lock, a merge
/// lands nothing and does not return; it lands once the lock is
/// released.
///
/// The other process is an open file on the lock, held by a second
/// thread. That thread releases it when the merge has returned (which
/// is then a merge that did not wait) or after half a second, and notes
/// the target's tip at that moment.
#[test]
fn a_merge_waits_on_the_write_lock_of_the_mem_it_commits_to() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let (tmp, mut engine) = staged();
    let gitdir = gitdir_of(tmp.path());
    let file = filled(&mut engine);
    let tip_before = sha_of(&gitdir, "refs/heads/specs");

    let lock_path = target_lock_path(&engine);
    std::fs::create_dir_all(lock_path.parent().unwrap()).unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .unwrap();
    lock.lock().unwrap();

    let returned = Arc::new(AtomicBool::new(false));
    let holder = {
        let (returned, gitdir) = (Arc::clone(&returned), gitdir.clone());
        std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
            while !returned.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
                std::thread::yield_now();
            }
            let returned_while_held = returned.load(Ordering::SeqCst);
            let tip_while_held = sha_of(&gitdir, "refs/heads/specs");
            lock.unlock().unwrap();
            (returned_while_held, tip_while_held)
        })
    };

    let merged = engine.proposal_merge("specs-fork", &file, Actor::Cli, None, None);
    returned.store(true, Ordering::SeqCst);
    let (returned_while_held, tip_while_held) = holder.join().unwrap();

    assert!(
        !returned_while_held,
        "the merge returned while another process held the target's write lock"
    );
    assert_eq!(
        tip_while_held, tip_before,
        "the merge landed while another process held the target's write lock"
    );
    merged.expect("the merge lands once the lock is released");
    assert_ne!(sha_of(&gitdir, "refs/heads/specs"), tip_before);
}

/// A merge is held at its first commit and a second process updates an
/// entity the merge adopts. The update is never written over: the merge
/// holds the target's write lock, so the update waits and is judged
/// against the entity as the merge left it.
#[test]
fn an_update_to_an_adopted_entity_while_a_merge_is_held_at_its_commit_is_not_lost() {
    use std::sync::{Arc, Mutex};

    use common::{Tap, Tapped, lands, lock_is_free};

    enum Stage {
        Armed,
        /// The second writer ran to its end inside the window.
        Inside(Result<(), String>),
        /// The second writer is behind the merge.
        Behind(std::thread::JoinHandle<Result<(), String>>),
    }

    let (tmp, mut engine) = staged();
    let file = filled(&mut engine);
    let root = tmp.path().to_path_buf();
    let lock_path = target_lock_path(&engine);

    let stage = Arc::new(Mutex::new(Stage::Armed));
    let tap: Tap = {
        let stage = Arc::clone(&stage);
        Arc::new(move |_mem: &str, method: &str| {
            let mut stage = stage.lock().unwrap();
            if !lands(method) || !matches!(*stage, Stage::Armed) {
                return false;
            }
            // Asked before the second writer exists, so a held lock is
            // the merge's own.
            let locked = !lock_is_free(&lock_path);
            let (ready, is_ready) = std::sync::mpsc::channel::<()>();
            let root = root.clone();
            let second = std::thread::spawn(move || {
                let mut second = engine_from_workspace_root(&root).expect("second engine boots");
                let beta = EntityId::new("specs", "beta");
                let args = UpdateEntityArgs {
                    id: beta.clone(),
                    expected_hash: memstead_base::ExpectedHash::from_token(
                        second.get_entity(&beta).map(|e| e.content_hash.clone()),
                    ),
                    sections: [(
                        "purpose".to_string(),
                        "the second process's purpose".to_string(),
                    )]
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
                    anchors_unset: Vec::new(),
                    relations_unset: Vec::new(),
                };
                let _ = ready.send(());
                second
                    .update_entity(args, Actor::Cli, None, None)
                    .map(|_| ())
                    .map_err(|e| e.code().to_string())
            });
            *stage = if locked {
                is_ready
                    .recv()
                    .expect("the second writer reaches its write");
                Stage::Behind(second)
            } else {
                Stage::Inside(second.join().expect("the second writer does not panic"))
            };
            false
        })
    };

    // The target mem again, with its storage calls tapped.
    let mount = engine.mount("specs").unwrap().clone();
    engine.unregister_writable_mem("specs").unwrap();
    let tapped = Tapped {
        inner: memstead_git_branch::storage::instantiate_full_backend(&mount).unwrap(),
        mem: "specs",
        tap,
    };
    engine
        .register_writable_mem(
            mount,
            Box::new(tapped) as Box<dyn MemBackend>,
            memstead_base::MemOrigin::RuntimeCreated {
                at: std::time::SystemTime::now(),
                by_tool: "test",
            },
        )
        .unwrap();

    let merged = engine.proposal_merge("specs-fork", &file, Actor::Cli, None, None);
    let (locked, second) = match std::mem::replace(&mut *stage.lock().unwrap(), Stage::Armed) {
        Stage::Inside(result) => (false, result),
        Stage::Behind(handle) => (true, handle.join().unwrap()),
        Stage::Armed => panic!("the merge never reached a commit: {merged:?}"),
    };
    assert!(
        locked,
        "the merge holds the target's write lock at its first commit"
    );
    merged.expect("the merge lands");

    let fresh = engine_from_workspace_root(tmp.path()).expect("fresh engine boots");
    let purpose = fresh
        .get_entity(&EntityId::new("specs", "beta"))
        .and_then(|e| e.sections.get("purpose").cloned())
        .unwrap_or_default();
    match second {
        Ok(()) => assert!(
            purpose.contains("second process"),
            "the second process's update was acknowledged and is gone: {purpose}"
        ),
        Err(code) => assert_eq!(code, "HASH_MISMATCH"),
    }
}
