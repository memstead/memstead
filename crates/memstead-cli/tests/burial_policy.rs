//! Whether an entity that others still cite may be buried is declared
//! per type in the schema (`burial.cited`): refused, allowed, or allowed
//! on a fresh confirming check by an identity that wrote none of it.
//!
//! The fixture is a mem-repo workspace with the scaffolded schema
//! `widgets@0.1.0`, whose one type `note` gets the declaration under
//! test appended before the install. The mem `kept` is pinned to it.

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

fn memstead() -> Command {
    let mut cmd = Command::cargo_bin("memstead").expect("memstead binary must be built by cargo");
    cmd.env_remove("MEMSTEAD_OPERATOR_MODE");
    cmd
}

fn run(ws: &Path, args: &[&str]) -> std::process::Output {
    memstead()
        .current_dir(ws)
        .args(args)
        .arg("--quiet")
        .output()
        .unwrap()
}

fn ok(ws: &Path, args: &[&str]) -> String {
    let out = run(ws, args);
    assert!(
        out.status.success(),
        "`memstead {}` failed:\n{}{}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn json(ws: &Path, args: &[&str]) -> Value {
    let mut args = args.to_vec();
    args.push("--json");
    serde_json::from_str(&ok(ws, &args)).expect("JSON output")
}

/// Run a command that must refuse `code`; hand back its stderr.
fn refused(ws: &Path, args: &[&str], code: &str) -> String {
    let out = run(ws, args);
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        !out.status.success(),
        "`memstead {}` should refuse",
        args.join(" ")
    );
    assert!(
        stderr.contains(&format!("[{code}]")),
        "`memstead {}` should refuse {code}: {stderr}",
        args.join(" ")
    );
    stderr
}

/// The scaffolded package with `declaration` appended to its one type.
fn package(ws: &Path, declaration: &str) {
    ok(ws, &["schema", "new", "widgets"]);
    let type_file = ws.join("widgets/types/note.yaml");
    let mut text = fs::read_to_string(&type_file).unwrap();
    text.push_str(declaration);
    fs::write(&type_file, text).unwrap();
}

/// A workspace whose mem `kept` is pinned to `widgets@0.1.0` carrying
/// `declaration` on its type.
fn store(root: &Path, declaration: &str) -> PathBuf {
    store_with(root, declaration, &[])
}

/// The same, with further relationship names declared in the schema.
fn store_with(root: &Path, declaration: &str, relationships: &[&str]) -> PathBuf {
    let ws = root.join("ws");
    fs::create_dir_all(&ws).unwrap();
    ok(&ws, &["mem-repo", "init", "."]);
    ok(&ws, &["workspace", "allow-create", "--schema", "*", "*"]);
    package(&ws, declaration);
    if !relationships.is_empty() {
        let manifest = ws.join("widgets/schema.yaml");
        let text = fs::read_to_string(&manifest).unwrap();
        let anchor = "  definitions:\n";
        assert_eq!(text.matches(anchor).count(), 1, "{text}");
        let added: String = relationships
            .iter()
            .map(|name| {
                format!("    - name: {name}\n      description: d\n      default_weight: 1.0\n")
            })
            .collect();
        fs::write(&manifest, text.replace(anchor, &format!("{anchor}{added}"))).unwrap();
    }
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
    ws
}

/// A note written under `identity` (none when empty).
fn note(ws: &Path, mem: &str, title: &str, summary: &str, identity: &str) {
    let summary = format!("summary={summary}");
    let mut args = vec![
        "create",
        "--mem",
        mem,
        "--title",
        title,
        "--type",
        "note",
        "--section",
        &summary,
        "--note",
        "seed",
    ];
    if !identity.is_empty() {
        args.extend(["--identity", identity, "--role", "author"]);
    }
    ok(ws, &args);
}

fn hash_of(ws: &Path, id: &str) -> String {
    json(ws, &["entity", id])["_hash"]
        .as_str()
        .expect("a hash")
        .to_string()
}

/// A cited by B through an explicit edge and by C through a body link.
fn cited_trio(ws: &Path) {
    note(ws, "kept", "Alpha", "The cited one.", "writer-a");
    note(ws, "kept", "Beta", "Cites by an edge.", "writer-b");
    note(
        ws,
        "kept",
        "Gamma",
        "Cites [[alpha]] in its body.",
        "writer-b",
    );
    ok(
        ws,
        &[
            "relate",
            "kept--beta",
            "RELATES_TO",
            "kept--alpha",
            "--note",
            "cite",
        ],
    );
}

fn check(ws: &Path, id: &str, verdict: &str, identity: &str) {
    ok(
        ws,
        &[
            "check",
            id,
            "--kind",
            "x-burial",
            "--verdict",
            verdict,
            "--method",
            "read it",
            "--identity",
            identity,
            "--role",
            "checker",
        ],
    );
}

#[test]
fn a_schema_that_declares_nothing_keeps_the_referrer_refusal() {
    let root = TempDir::new().unwrap();
    let ws = store(root.path(), "");
    cited_trio(&ws);
    // A second writable mem that cites into the first.
    ok(&ws, &["mem", "init", "other", "--schema", "widgets@0.1.0"]);
    ok(&ws, &["workspace", "grant-cross-link", "other", "kept"]);
    note(&ws, "kept", "Delta", "Cited from another mem.", "writer-a");
    note(&ws, "other", "Far", "Cites [[kept--delta]].", "writer-b");

    for id in ["kept--alpha", "kept--delta"] {
        let before = json(&ws, &["entity", id]);
        let stderr = refused(&ws, &["delete", id, "--note", "try"], "HAS_INCOMING_REFS");
        assert!(!stderr.contains("burial_check"), "{stderr}");
        let after = json(&ws, &["entity", id]);
        assert_eq!(before, after, "a refused delete changes nothing");
        assert!(after.get("_buried").is_none(), "no burial record");
        let preview = json(&ws, &["delete", id, "--dry-run"]);
        assert_eq!(preview["would_refuse"], true);
        assert_eq!(preview["cited_burial"]["policy"], "refuse");
    }
    // An explicit `refuse` is the same declaration.
    let root = TempDir::new().unwrap();
    let ws = store(root.path(), "burial:\n  cited: refuse\n");
    cited_trio(&ws);
    refused(&ws, &["delete", "kept--alpha"], "HAS_INCOMING_REFS");
}

#[test]
fn a_cited_entity_of_an_allowing_type_is_buried_and_its_citations_resolve() {
    let root = TempDir::new().unwrap();
    let ws = store(root.path(), "burial:\n  cited: allow\n");
    cited_trio(&ws);
    let (beta, gamma) = (hash_of(&ws, "kept--beta"), hash_of(&ws, "kept--gamma"));

    let preview = json(&ws, &["delete", "kept--alpha", "--dry-run"]);
    assert_eq!(preview["would_refuse"], false);
    assert_eq!(preview["would_bury"], true);
    assert_eq!(preview["cited_burial"]["policy"], "allow");

    let deleted = json(&ws, &["delete", "kept--alpha", "--note", "condensed"]);
    assert_eq!(deleted["buried"], true);
    assert_eq!(
        deleted["cited_by"],
        serde_json::json!(["kept--beta", "kept--gamma"])
    );
    let text = ok(&ws, &["entity", "kept--alpha"]);
    assert!(text.contains("_buried:"), "{text}");

    // The citing entities are the bytes they were.
    assert_eq!(hash_of(&ws, "kept--beta"), beta);
    assert_eq!(hash_of(&ws, "kept--gamma"), gamma);
    // Their edges resolve, marked buried.
    for citer in ["kept--beta", "kept--gamma"] {
        let relations = json(&ws, &["relations", citer]);
        let row = &relations["outgoing"][0];
        assert_eq!(row["target"], "kept--alpha", "{relations}");
        assert_eq!(row["target_buried"], true, "{relations}");
    }
    // Nothing dangles and no open stub stands at the id.
    let health = json(
        &ws,
        &[
            "health",
            "--include",
            "integrity,dangling_links,stubs,vital_signs",
        ],
    );
    assert_eq!(health["stubs"], serde_json::json!([]), "{health}");
    assert_eq!(health["dangling_links"], serde_json::json!([]), "{health}");
    let stub = json(&ws, &["entity", "kept--alpha"]);
    assert!(stub.get("_stub_kind").is_none(), "{stub}");
    // The reading of the front that cites the buried layer counts both.
    let citing = &health["vital_signs"]["kept"]["citing_buried_entities"];
    assert_eq!(citing["count"], 2, "{health}");
    let ids: Vec<&str> = citing["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["kept--beta", "kept--gamma"]);
    assert_eq!(
        citing["items"][0]["buried_targets"],
        serde_json::json!(["kept--alpha"])
    );
    // A fresh process reads the same from storage.
    let relations = json(&ws, &["relations", "kept--beta"]);
    assert_eq!(relations["outgoing"][0]["target_buried"], true);
}

#[test]
fn a_check_gated_type_buries_a_cited_entity_only_on_an_independent_fresh_check() {
    let root = TempDir::new().unwrap();
    let ws = store(
        root.path(),
        "burial:\n  cited: check\n  check_kind: x-burial\n",
    );
    cited_trio(&ws);

    let standing = |expected: &str| {
        let stderr = refused(
            &ws,
            &["delete", "kept--alpha", "--note", "try"],
            "HAS_INCOMING_REFS",
        );
        assert!(
            stderr.contains("`x-burial`") && stderr.contains(&format!("`{expected}`")),
            "the refusal names the kind and the standing `{expected}`: {stderr}"
        );
        let out = run(&ws, &["delete", "kept--alpha", "--json"]);
        let details: Value = serde_json::from_slice(&out.stderr)
            .or_else(|_| serde_json::from_slice(&out.stdout))
            .expect("a JSON refusal");
        let check = details
            .pointer("/details/burial_check")
            .or_else(|| details.pointer("/error/details/burial_check"))
            .unwrap_or_else(|| panic!("burial_check in {details}"));
        assert_eq!(check["check_kind"], "x-burial");
        assert_eq!(check["standing"], expected);
        let preview = json(&ws, &["delete", "kept--alpha", "--dry-run"]);
        assert_eq!(preview["would_refuse"], true);
        assert_eq!(preview["cited_burial"]["standing"], expected);
        assert!(
            json(&ws, &["entity", "kept--alpha"])
                .get("_buried")
                .is_none(),
            "a refused delete buries nothing"
        );
    };

    standing("never_checked");
    // The writer's own check is no second look.
    check(&ws, "kept--alpha", "ok", "writer-a");
    standing("self_checked");
    check(&ws, "kept--alpha", "failed", "checker-c");
    standing("check_failed");
    check(&ws, "kept--alpha", "ok", "checker-c");
    // Edited after the check: the check speaks of other bytes.
    ok(
        &ws,
        &[
            "update",
            "kept--alpha",
            "--section",
            "summary=The cited one, edited.",
            "--auto-hash",
            "--identity",
            "writer-a",
            "--role",
            "author",
            "--note",
            "edit",
        ],
    );
    standing("check_stale");

    // A fresh confirming check by an identity that wrote none of it.
    check(&ws, "kept--alpha", "ok", "checker-c");
    let preview = json(&ws, &["delete", "kept--alpha", "--dry-run"]);
    assert_eq!(preview["would_refuse"], false);
    let deleted = json(&ws, &["delete", "kept--alpha", "--note", "checked"]);
    assert_eq!(deleted["buried"], true);
    assert_eq!(
        deleted["cited_by"],
        serde_json::json!(["kept--beta", "kept--gamma"])
    );

    // An uncited entity of the same type is buried with no check at all.
    note(&ws, "kept", "Lone", "Nobody cites this.", "writer-a");
    let deleted = json(&ws, &["delete", "kept--lone", "--note", "uncited"]);
    assert_eq!(deleted["buried"], true);
    assert!(
        deleted
            .get("cited_by")
            .is_none_or(|c| c == &serde_json::json!([]))
    );
}

#[test]
fn a_cited_entity_whose_writes_carry_no_identity_is_unconfirmable() {
    let root = TempDir::new().unwrap();
    let ws = store(
        root.path(),
        "burial:\n  cited: check\n  check_kind: x-burial\n",
    );
    note(&ws, "kept", "Alpha", "Written by nobody in particular.", "");
    note(&ws, "kept", "Beta", "Cites [[alpha]].", "writer-b");
    check(&ws, "kept--alpha", "ok", "checker-c");
    let stderr = refused(&ws, &["delete", "kept--alpha"], "HAS_INCOMING_REFS");
    assert!(
        stderr.contains("`x-burial`") && stderr.contains("`unconfirmable`"),
        "{stderr}"
    );
}

/// The check that buries is held to the entity's own writers, whatever
/// else the entity is. An entity that verifies a plan is compared with
/// the plan's executors by the transition gate; a burial also asks who
/// wrote the entry itself.
#[test]
fn the_burial_check_is_held_to_the_entitys_own_writers() {
    let root = TempDir::new().unwrap();
    let ws = store_with(
        root.path(),
        "burial:\n  cited: check\n  check_kind: x-burial\n",
        &["VERIFIES"],
    );
    let refuses = |id: &str, standing: &str| {
        let stderr = refused(&ws, &["delete", id], "HAS_INCOMING_REFS");
        assert!(
            stderr.contains(&format!("`{standing}`")),
            "`{id}` reads `{standing}`: {stderr}"
        );
    };
    let verifier = |title: &str, identity: &str| {
        let mut args = vec![
            "create",
            "--mem",
            "kept",
            "--title",
            title,
            "--type",
            "note",
            "--section",
            "summary=Verifies the plan.",
            "--relation",
            "VERIFIES:kept--plan",
            "--note",
            "seed",
        ];
        if !identity.is_empty() {
            args.extend(["--identity", identity, "--role", "author"]);
        }
        ok(&ws, &args);
    };
    note(&ws, "kept", "Plan", "A plan.", "writer-z");

    // Written without an identity: nothing to compare the checker with.
    verifier("Anon", "");
    note(&ws, "kept", "Cites anon", "Cites [[anon]].", "writer-b");
    check(&ws, "kept--anon", "ok", "checker-c");
    refuses("kept--anon", "unconfirmable");

    // Checked by its own writer.
    verifier("Own", "writer-a");
    note(&ws, "kept", "Cites own", "Cites [[own]].", "writer-b");
    check(&ws, "kept--own", "ok", "writer-a");
    refuses("kept--own", "self_checked");

    // An independent identity's check counts only in a checking role.
    ok(
        &ws,
        &[
            "check",
            "kept--own",
            "--kind",
            "x-burial",
            "--verdict",
            "ok",
            "--method",
            "read it",
            "--identity",
            "checker-c",
            "--role",
            "author",
        ],
    );
    let stderr = refused(&ws, &["delete", "kept--own"], "HAS_INCOMING_REFS");
    assert!(
        stderr.contains("`role_author`") && stderr.contains("`checker` or `verifier`"),
        "{stderr}"
    );

    // Written by one identity, checked by another in a checking role.
    check(&ws, "kept--own", "ok", "checker-c");
    let deleted = json(&ws, &["delete", "kept--own", "--note", "checked"]);
    assert_eq!(deleted["buried"], true);

    // The plan's own writer wrote none of this entry, so its check
    // confirms: the comparison is with the entry's writers and no one
    // else's.
    verifier("Third", "writer-a");
    note(&ws, "kept", "Cites third", "Cites [[third]].", "writer-b");
    check(&ws, "kept--third", "ok", "writer-z");
    let deleted = json(&ws, &["delete", "kept--third", "--note", "checked"]);
    assert_eq!(deleted["buried"], true);
}

/// A type that gates a status on the same check kind: the write that
/// reaches the gated value carries the licensing record to the new
/// content, so the transition gate keeps reading satisfied. For a burial
/// that carried record is no check of what stands now, and whoever made
/// the transition write is a writer of the entry like any other.
#[test]
fn a_check_carried_across_a_gated_transition_buries_nothing() {
    let root = TempDir::new().unwrap();
    let ws = store(
        root.path(),
        "burial:\n  cited: check\n  check_kind: x-burial\nconstraints:\n  - kind: transition_requires_self_check\n    field: status\n    to_value: archived\n    check_kind: x-burial\n    severity: block\n",
    );
    cited_trio(&ws);
    let refuses = |standing: &str| {
        let stderr = refused(&ws, &["delete", "kept--alpha"], "HAS_INCOMING_REFS");
        assert!(stderr.contains(&format!("`{standing}`")), "{stderr}");
    };
    check(&ws, "kept--alpha", "ok", "checker-c");
    // The checker itself makes the gated transition on its own check.
    ok(
        &ws,
        &[
            "update",
            "kept--alpha",
            "--metadata",
            "status=archived",
            "--auto-hash",
            "--identity",
            "checker-c",
            "--role",
            "author",
            "--note",
            "flip",
        ],
    );
    // The gate carried the record; the burial does not take it.
    refuses("check_stale");
    // A new check by the identity that made the transition write is a
    // check by one of the entry's writers.
    check(&ws, "kept--alpha", "ok", "checker-c");
    refuses("self_checked");
    // An identity that wrote none of it checks what stands now.
    check(&ws, "kept--alpha", "ok", "checker-d");
    let deleted = json(&ws, &["delete", "kept--alpha", "--note", "checked"]);
    assert_eq!(deleted["buried"], true);
}

/// An entity's writers are its writers under whatever name its mem had
/// when they wrote. A fork starts on its source's history and a renamed
/// mem keeps its own, both with notes under the earlier name; read by
/// that name the story of an entity began at the fork or the rename,
/// and one later write by a third identity made its creator's check
/// look independent.
#[test]
fn a_fork_or_a_mem_rename_does_not_cut_the_writers_off() {
    let seed = |ws: &Path| {
        note(
            ws,
            "kept",
            "Alpha",
            "Written under an identity.",
            "writer-a",
        );
        note(ws, "kept", "Beta", "Cites [[alpha]].", "writer-b");
        note(ws, "kept", "Anon", "Written with no identity.", "");
        note(ws, "kept", "Gamma", "Cites [[anon]].", "writer-b");
    };
    // In the mem as it is named after the fork or the rename: a third
    // identity edits both, the creator checks its own entry and an
    // outsider checks the entry nobody signed.
    let reads = |ws: &Path, mem: &str| {
        for slug in ["alpha", "anon"] {
            ok(
                ws,
                &[
                    "update",
                    &format!("{mem}--{slug}"),
                    "--append",
                    "details=- a later bullet",
                    "--auto-hash",
                    "--identity",
                    "writer-e",
                    "--role",
                    "author",
                    "--note",
                    "edit",
                ],
            );
        }
        check(ws, &format!("{mem}--alpha"), "ok", "writer-a");
        check(ws, &format!("{mem}--anon"), "ok", "checker-c");
        for (slug, standing) in [("alpha", "self_checked"), ("anon", "unconfirmable")] {
            let stderr = refused(
                ws,
                &["delete", &format!("{mem}--{slug}")],
                "HAS_INCOMING_REFS",
            );
            assert!(
                stderr.contains(&format!("`{standing}`")),
                "`{mem}--{slug}` reads `{standing}`: {stderr}"
            );
        }
        // An identity that wrote none of it, before or after: buried.
        check(ws, &format!("{mem}--alpha"), "ok", "checker-c");
        let deleted = json(
            ws,
            &["delete", &format!("{mem}--alpha"), "--note", "checked"],
        );
        assert_eq!(deleted["buried"], true);
    };
    let declaration = "burial:\n  cited: check\n  check_kind: x-burial\n";

    let root = TempDir::new().unwrap();
    let ws = store(root.path(), declaration);
    seed(&ws);
    ok(
        &ws,
        &["mem", "fork", "kept", "forkz", "--identity", "proposer-p"],
    );
    reads(&ws, "forkz");

    let root = TempDir::new().unwrap();
    let ws = store(root.path(), declaration);
    seed(&ws);
    ok(&ws, &["workspace", "allow-delete", "*"]);
    ok(&ws, &["mem", "rename", "kept", "kept2", "--identity", "op"]);
    reads(&ws, "kept2");
}

/// A write that changed the entry's file is a write of the entry,
/// whether or not its note names the entry. A mem rename rewrites the
/// links that point into the renamed mem, and a fork rewrites the links
/// an entity holds into its own mem: both change the file and name no
/// entity. The storage's own history says which writes changed a file,
/// and the burial check counts every one of them.
#[test]
fn a_write_that_rewrote_the_entrys_links_counts_as_a_write_of_it() {
    let declaration = "burial:\n  cited: check\n  check_kind: x-burial\n";
    let reads = |ws: &Path, id: &str, checker: &str, standing: &str| {
        check(ws, id, "ok", checker);
        let stderr = refused(ws, &["delete", id], "HAS_INCOMING_REFS");
        assert!(
            stderr.contains(&format!("`{standing}`")),
            "`{id}` checked by `{checker}` reads `{standing}`: {stderr}"
        );
    };

    // A rename of the mem an entry links into.
    let root = TempDir::new().unwrap();
    let ws = store(root.path(), declaration);
    ok(&ws, &["mem", "init", "other", "--schema", "widgets@0.1.0"]);
    ok(&ws, &["workspace", "grant-cross-link", "kept", "other"]);
    ok(&ws, &["workspace", "allow-delete", "*"]);
    note(&ws, "other", "Far", "A note in the other mem.", "writer-z");
    note(&ws, "kept", "Alpha", "Cites [[other--far]].", "writer-a");
    note(&ws, "kept", "Beta", "Cites [[alpha]].", "writer-b");
    note(&ws, "kept", "Anon", "Cites [[other--far]] too.", "writer-a");
    note(&ws, "kept", "Gamma", "Cites [[anon]].", "writer-b");
    let before = hash_of(&ws, "kept--alpha");
    ok(
        &ws,
        &[
            "mem",
            "rename",
            "other",
            "other2",
            "--identity",
            "checker-c",
        ],
    );
    assert_ne!(
        hash_of(&ws, "kept--alpha"),
        before,
        "the rename rewrote the link in the entry's body"
    );
    // The renamer's commit changed the entry: its check is its own.
    reads(&ws, "kept--alpha", "checker-c", "self_checked");
    // The same rewrite made without an identity leaves nothing to
    // compare, whoever checks afterwards.
    ok(&ws, &["mem", "rename", "other2", "other3"]);
    reads(&ws, "kept--anon", "checker-d", "unconfirmable");
    // The identity-less rename rewrote the first entry too: from then
    // on nothing can be compared for it either.
    reads(&ws, "kept--alpha", "checker-d", "unconfirmable");

    // A fork rewrites the links an entity holds into its own mem.
    let root = TempDir::new().unwrap();
    let ws = store(root.path(), declaration);
    note(&ws, "kept", "Plain", "No links.", "writer-a");
    note(&ws, "kept", "Linked", "Cites [[kept--plain]].", "writer-a");
    note(
        &ws,
        "kept",
        "Citer",
        "Cites [[linked]] and [[plain]].",
        "writer-b",
    );
    ok(
        &ws,
        &["mem", "fork", "kept", "forkz", "--identity", "checker-c"],
    );
    reads(&ws, "forkz--linked", "checker-c", "self_checked");
    // The fork commit did not touch the entry without a link, so the
    // forker wrote none of it and its check confirms.
    check(&ws, "forkz--plain", "ok", "checker-c");
    // `plain` is cited by `linked` and `citer` in the fork.
    let deleted = json(&ws, &["delete", "forkz--plain", "--note", "checked"]);
    assert_eq!(deleted["buried"], true);
}

/// A mem's check rows are the mem's under whatever name it has. They
/// move with a mem rename, so the newest record of a kind stays the
/// newest when the mem is renamed away and back, and a mem that takes
/// a name another one had inherits none of that one's rows.
#[test]
fn the_check_rows_follow_a_mem_through_its_renames() {
    let declaration = "burial:\n  cited: check\n  check_kind: x-burial\n";
    let seed = |ws: &Path| {
        note(ws, "kept", "Alpha", "No links.", "writer-a");
        note(ws, "kept", "Beta", "Cites [[alpha]].", "writer-a");
        ok(ws, &["workspace", "allow-delete", "*"]);
        check(ws, "kept--alpha", "ok", "checker-c");
        ok(ws, &["mem", "rename", "kept", "kept2", "--identity", "op"]);
        // The later record is made under the other name.
        check(ws, "kept2--alpha", "failed", "checker-d");
        let stderr = refused(ws, &["delete", "kept2--alpha"], "HAS_INCOMING_REFS");
        assert!(stderr.contains("`check_failed`"), "{stderr}");
    };

    // Renamed away and back: the failed record is still the newest.
    let root = TempDir::new().unwrap();
    let ws = store(root.path(), declaration);
    seed(&ws);
    ok(&ws, &["mem", "rename", "kept2", "kept", "--identity", "op"]);
    let stderr = refused(&ws, &["delete", "kept--alpha"], "HAS_INCOMING_REFS");
    assert!(
        stderr.contains("`check_failed`"),
        "the newest record decides after the rename back: {stderr}"
    );

    // A fork under the name the mem had: it starts with no check rows.
    let root = TempDir::new().unwrap();
    let ws = store(root.path(), declaration);
    seed(&ws);
    ok(
        &ws,
        &["mem", "fork", "kept2", "kept", "--identity", "proposer-p"],
    );
    let stderr = refused(&ws, &["delete", "kept--alpha"], "HAS_INCOMING_REFS");
    assert!(
        stderr.contains("`never_checked`"),
        "a fork inherits no rows through a reused name: {stderr}"
    );

    // One branch mounted under another name: the rows are the branch's,
    // so a record made through one name is read through the other.
    let root = TempDir::new().unwrap();
    let ws = store(root.path(), declaration);
    note(&ws, "kept", "Alpha", "No links.", "writer-a");
    note(&ws, "kept", "Beta", "Cites [[alpha]].", "writer-a");
    check(&ws, "kept--alpha", "ok", "checker-c");
    let remount = |from: &str, to: &str| {
        ok(&ws, &["mem", "unregister", from, "--operator-mode"]);
        ok(
            &ws,
            &[
                "mem",
                "mount",
                "--branch",
                "kept",
                to,
                "--capability",
                "write",
                "--operator-mode",
            ],
        );
    };
    remount("kept", "alias");
    check(&ws, "alias--alpha", "failed", "checker-d");
    let stderr = refused(&ws, &["delete", "alias--alpha"], "HAS_INCOMING_REFS");
    assert!(stderr.contains("`check_failed`"), "{stderr}");
    remount("alias", "kept");
    let stderr = refused(&ws, &["delete", "kept--alpha"], "HAS_INCOMING_REFS");
    assert!(
        stderr.contains("`check_failed`"),
        "the record made through the other mount name is read: {stderr}"
    );

    // A deleted mem's rows stay its record and are no other mem's: a
    // fork under its name starts with none.
    let root = TempDir::new().unwrap();
    let ws = store(root.path(), declaration);
    note(&ws, "kept", "Alpha", "No links.", "writer-a");
    note(&ws, "kept", "Beta", "Cites [[alpha]].", "writer-a");
    let fork = |ws: &Path| {
        ok(
            ws,
            &["mem", "fork", "kept", "side", "--identity", "proposer-p"],
        )
    };
    fork(&ws);
    check(&ws, "side--alpha", "ok", "checker-c");
    ok(&ws, &["mem", "delete", "side", "--operator-mode"]);
    fork(&ws);
    let stderr = refused(&ws, &["delete", "side--alpha"], "HAS_INCOMING_REFS");
    assert!(
        stderr.contains("`never_checked`"),
        "a fork under a deleted mem's name starts with no rows: {stderr}"
    );

    // Nor does another branch mounted under a deleted mem's name read
    // that mem's rows.
    let root = TempDir::new().unwrap();
    let ws = store(root.path(), declaration);
    note(&ws, "kept", "Alpha", "No links.", "writer-a");
    note(&ws, "kept", "Beta", "Cites [[alpha]].", "writer-a");
    fork(&ws);
    check(&ws, "side--alpha", "ok", "checker-c");
    ok(&ws, &["mem", "delete", "side", "--operator-mode"]);
    ok(&ws, &["mem", "unregister", "kept", "--operator-mode"]);
    ok(
        &ws,
        &[
            "mem",
            "mount",
            "--branch",
            "kept",
            "side",
            "--capability",
            "write",
            "--operator-mode",
        ],
    );
    let stderr = refused(&ws, &["delete", "side--alpha"], "HAS_INCOMING_REFS");
    assert!(
        stderr.contains("`never_checked`"),
        "a mount under a deleted mem's name reads none of its rows: {stderr}"
    );
}

/// A burial reads the rows the mem's store holds and no others. The
/// rows of a folder mem live in the workspace's own ledger file, keyed
/// by the folder mem's name; a git-branch mem that comes to answer to
/// that name must not read them as its own.
#[test]
fn a_burial_reads_no_rows_of_a_folder_mem_whose_name_the_mem_took() {
    let root = TempDir::new().unwrap();
    let ws = store(
        root.path(),
        "burial:\n  cited: check\n  check_kind: x-burial\n",
    );
    ok(
        &ws,
        &[
            "mem",
            "init",
            "fold",
            "--schema",
            "widgets@0.1.0",
            "--storage",
            "folder",
        ],
    );
    note(&ws, "kept", "Alpha", "No links.", "writer-a");
    note(&ws, "kept", "Beta", "Cites [[alpha]].", "writer-a");
    note(&ws, "fold", "Alpha", "No links.", "writer-z");
    check(&ws, "fold--alpha", "ok", "checker-c");
    ok(&ws, &["workspace", "allow-delete", "*"]);
    ok(&ws, &["mem", "unregister", "fold", "--operator-mode"]);
    ok(&ws, &["mem", "rename", "kept", "fold", "--identity", "op"]);
    // Whatever the folder mem's entity looked like: its rows are in the
    // workspace's file under the name, and the burial does not read it.
    let preview = json(&ws, &["delete", "fold--alpha", "--dry-run"]);
    assert_eq!(
        preview["cited_burial"]["standing"], "never_checked",
        "{preview}"
    );
    let stderr = refused(&ws, &["delete", "fold--alpha"], "HAS_INCOMING_REFS");
    assert!(stderr.contains("`never_checked`"), "{stderr}");
}

/// The workspace's ledger file, as the engine keeps it.
fn ledger_file(ws: &Path) -> PathBuf {
    ws.join(".memstead/state/checks/checks.jsonl")
}

/// A check is a check of the write it names. A row that reached a mem's
/// store by the mem's name, and names no write of the entity in this
/// mem's history, is in the store and buries nothing, even when it
/// carries the entity's id and its current content hash.
#[test]
fn a_burial_reads_only_checks_of_the_entitys_own_writes() {
    // `with_the_write`: the row as a folder mem's engine wrote it, naming
    // the folder's write. Without: as an engine older than the field
    // wrote it, naming none.
    for with_the_write in [true, false] {
        let root = TempDir::new().unwrap();
        let ws = store(
            root.path(),
            "burial:\n  cited: check\n  check_kind: x-burial\n",
        );
        ok(
            &ws,
            &[
                "mem",
                "init",
                "fold",
                "--schema",
                "widgets@0.1.0",
                "--storage",
                "folder",
            ],
        );
        note(&ws, "kept", "Alpha", "No links.", "writer-a");
        note(&ws, "kept", "Beta", "Cites [[alpha]].", "writer-a");
        note(&ws, "fold", "Alpha", "No links.", "writer-z");
        check(&ws, "fold--alpha", "ok", "checker-c");
        ok(&ws, &["workspace", "allow-delete", "*"]);
        ok(&ws, &["mem", "unregister", "fold", "--operator-mode"]);
        ok(&ws, &["mem", "rename", "kept", "fold", "--identity", "op"]);

        // The folder mem's row, made to fit the entity that now answers
        // to its id: the same content hash.
        let current = hash_of(&ws, "fold--alpha");
        let file = ledger_file(&ws);
        let rows: Vec<String> = fs::read_to_string(&file)
            .unwrap()
            .lines()
            .map(|line| {
                let mut row: Value = serde_json::from_str(line).unwrap();
                if row["entity"] == "fold--alpha" {
                    assert!(row["checked_write"].is_string(), "{row}");
                    row["entity_hash"] = current.clone().into();
                    if !with_the_write {
                        row.as_object_mut().unwrap().remove("checked_write");
                    }
                }
                row.to_string()
            })
            .collect();
        fs::write(&file, rows.join("\n") + "\n").unwrap();
        ok(&ws, &["checks", "--migrate"]);
        let listed = ok(&ws, &["checks", "--mem", "fold", "--json"]);
        assert!(
            listed.contains("checker-c") && listed.contains(&current),
            "the row stands among the mem's rows: {listed}"
        );

        let preview = json(&ws, &["delete", "fold--alpha", "--dry-run"]);
        assert_eq!(
            preview["cited_burial"]["standing"], "never_checked",
            "with the write named: {with_the_write}: {preview}"
        );
        let stderr = refused(&ws, &["delete", "fold--alpha"], "HAS_INCOMING_REFS");
        assert!(stderr.contains("`never_checked`"), "{stderr}");

        // A check made on the entity itself is read as before.
        check(&ws, "fold--alpha", "ok", "checker-c");
        ok(&ws, &["delete", "fold--alpha", "--note", "checked"]);
    }
}

/// A mem made anew under the name of a deleted one reads none of the
/// deleted mem's rows: they name writes of another history.
#[test]
fn a_mem_made_anew_under_a_deleted_mems_name_starts_unchecked() {
    let root = TempDir::new().unwrap();
    let ws = store(
        root.path(),
        "burial:\n  cited: check\n  check_kind: x-burial\n",
    );
    note(&ws, "kept", "Alpha", "No links.", "writer-a");
    check(&ws, "kept--alpha", "ok", "checker-c");
    ok(&ws, &["workspace", "allow-delete", "*"]);
    ok(&ws, &["mem", "delete", "kept", "--operator-mode"]);
    ok(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
    note(&ws, "kept", "Alpha", "No links.", "writer-a");
    note(&ws, "kept", "Beta", "Cites [[alpha]].", "writer-a");
    let preview = json(&ws, &["delete", "kept--alpha", "--dry-run"]);
    assert_eq!(
        preview["cited_burial"]["standing"], "never_checked",
        "{preview}"
    );
    refused(&ws, &["delete", "kept--alpha"], "HAS_INCOMING_REFS");
    // The deleted mem's row is no row of the mem made anew.
    let listed = ok(&ws, &["checks", "--mem", "kept", "--json"]);
    assert!(!listed.contains("checker-c"), "{listed}");
}

/// The newest record under the entity's id decides, also when it can no
/// longer be placed: a failed check of a write that a branch reset took
/// out of the history still refuses, and the older confirming record
/// does not come back to decide.
#[test]
fn a_failed_check_whose_write_left_the_history_still_refuses() {
    let root = TempDir::new().unwrap();
    let ws = store(
        root.path(),
        "burial:\n  cited: check\n  check_kind: x-burial\n",
    );
    note(&ws, "kept", "Alpha", "The cited one.", "writer-a");
    note(&ws, "kept", "Beta", "Cites by an edge.", "writer-a");
    let cite = json(
        &ws,
        &[
            "relate",
            "kept--beta",
            "RELATES_TO",
            "kept--alpha",
            "--note",
            "cite",
        ],
    );
    let before = cite["write_id"].as_str().expect("a write id").to_string();
    check(&ws, "kept--alpha", "ok", "checker-b");
    // A write of Alpha that leaves its content hash as it was.
    ok(
        &ws,
        &[
            "update",
            "kept--alpha",
            "--anchor",
            r#"{"artifact":"widgets/schema.yaml","grain":"file","class":"informed-by"}"#,
            "--identity",
            "writer-d",
            "--role",
            "author",
        ],
    );
    check(&ws, "kept--alpha", "failed", "checker-c");
    let stderr = refused(&ws, &["delete", "kept--alpha"], "HAS_INCOMING_REFS");
    assert!(stderr.contains("`check_failed`"), "{stderr}");

    ok(&ws, &["branch-reset", "kept", &before]);
    let preview = json(&ws, &["delete", "kept--alpha", "--dry-run"]);
    assert_eq!(
        preview["cited_burial"]["standing"], "check_failed",
        "{preview}"
    );
    let stderr = refused(&ws, &["delete", "kept--alpha"], "HAS_INCOMING_REFS");
    assert!(stderr.contains("`check_failed`"), "{stderr}");
}

/// A row recorded while the mem carried another name is the mem's row in
/// every workspace that fetches the mem's rows, as it is where it was
/// recorded.
#[test]
fn a_fetch_brings_the_rows_recorded_under_an_earlier_name() {
    let declaration = "burial:\n  cited: check\n  check_kind: x-burial\n";
    let root = TempDir::new().unwrap();
    let a = store(root.path(), declaration);
    note(&a, "kept", "Alpha", "No links.", "writer-a");
    note(&a, "kept", "Beta", "Cites [[alpha]].", "writer-a");
    check(&a, "kept--alpha", "ok", "checker-b");
    ok(&a, &["workspace", "allow-delete", "*"]);
    ok(&a, &["mem", "rename", "kept", "tmp", "--identity", "op"]);
    check(&a, "tmp--alpha", "failed", "checker-c");
    ok(&a, &["mem", "rename", "tmp", "kept", "--identity", "op"]);
    let stderr = refused(&a, &["delete", "kept--alpha"], "HAS_INCOMING_REFS");
    assert!(stderr.contains("`check_failed`"), "{stderr}");

    let b = root.path().join("b");
    fs::create_dir_all(&b).unwrap();
    ok(&b, &["mem-repo", "init", "."]);
    ok(&b, &["workspace", "allow-create", "--schema", "*", "*"]);
    ok(&b, &["workspace", "allow-delete", "*"]);
    package(&b, declaration);
    ok(&b, &["schema", "install", "widgets"]);
    let gitdir = a.join("mem-repo/.git");
    ok(
        &b,
        &["mem-repo", "remote-add", "src", gitdir.to_str().unwrap()],
    );
    ok(
        &b,
        &[
            "mem",
            "mount",
            "kept",
            "--remote",
            "src",
            "--capability",
            "write",
            "--schema",
            "widgets@0.1.0",
            "--operator-mode",
        ],
    );
    let listed = ok(&b, &["checks", "--mem", "kept", "--json"]);
    assert!(
        listed.contains("checker-b") && listed.contains("checker-c"),
        "both rows arrived: {listed}"
    );
    let stderr = refused(&b, &["delete", "kept--alpha"], "HAS_INCOMING_REFS");
    assert!(stderr.contains("`check_failed`"), "{stderr}");
}

/// A citation from another mem keeps resolving after the burial,
/// whatever the order the two mems were mounted in and however the
/// target's mem is loaded: health raises no warning about the link, and
/// the plain entity read marks the buried target also when the
/// target's mem is loaded on first use.
#[test]
fn a_citation_from_another_mem_resolves_whatever_the_mount_order_and_lifecycle() {
    let root = TempDir::new().unwrap();
    let ws = root.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    ok(&ws, &["mem-repo", "init", "."]);
    ok(&ws, &["workspace", "allow-create", "--schema", "*", "*"]);
    package(&ws, "burial:\n  cited: allow\n");
    ok(&ws, &["schema", "install", "widgets"]);
    // The citing mem is mounted before the mem it cites into.
    ok(&ws, &["mem", "init", "citing", "--schema", "widgets@0.1.0"]);
    ok(&ws, &["mem", "init", "target", "--schema", "widgets@0.1.0"]);
    let policy = ws.join(".memstead/workspace.toml");
    let mut toml = fs::read_to_string(&policy).unwrap();
    toml.push_str("\n[cross_mem_links]\nciting = [\"target\"]\n");
    fs::write(&policy, toml).unwrap();

    note(&ws, "target", "A", "The cited one.", "writer-a");
    note(&ws, "target", "Stays", "Another.", "writer-a");
    note(&ws, "citing", "B", "Cites by an edge.", "writer-b");
    note(
        &ws,
        "citing",
        "C",
        "Cites [[target--a]] in its body.",
        "writer-b",
    );
    ok(
        &ws,
        &[
            "relate",
            "citing--b",
            "RELATES_TO",
            "target--a",
            "--note",
            "cite",
        ],
    );
    let quiet = ok(&ws, &["health", "--json"]);
    assert!(!quiet.contains("SUSPICIOUS_NESTED_PREFIX"), "{quiet}");
    ok(&ws, &["delete", "target--a", "--note", "gone"]);

    let health = ok(&ws, &["health", "--json"]);
    assert!(
        !health.contains("SUSPICIOUS_NESTED_PREFIX") && !health.contains("target missing"),
        "a link to a buried entity resolves: {health}"
    );

    let mounts = ws.join(".memstead/state/mounts.json");
    let mut roster: Value = serde_json::from_str(&fs::read_to_string(&mounts).unwrap()).unwrap();
    for mount in roster["mounts"].as_array_mut().unwrap() {
        if mount["mem"] == "target" {
            mount["lifecycle"] = "lazy".into();
        }
    }
    fs::write(&mounts, roster.to_string()).unwrap();
    for citer in ["citing--b", "citing--c"] {
        let read = json(&ws, &["entity", citer]);
        let edge = read["relationships"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["target"] == "target--a")
            .unwrap_or_else(|| panic!("{read}"));
        assert_eq!(edge["target_buried"], true, "{citer}: {read}");
    }
}

fn git_in(repo: &Path, index: Option<&Path>, args: &[&str]) -> String {
    let mut cmd = std::process::Command::new("git");
    cmd.arg("-C").arg(repo).args(args);
    if let Some(index) = index {
        cmd.env("GIT_INDEX_FILE", index);
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "git {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// An entity whose file was committed by hand has no write a note
/// names. A check of it names the file's last write in the storage's
/// history, so the check is placed, and the burial answers what is
/// true of it: a write without an identity, `unconfirmable`.
#[test]
fn a_check_of_an_entity_committed_by_hand_is_placed_and_unconfirmable() {
    let root = TempDir::new().unwrap();
    let ws = store(
        root.path(),
        "burial:\n  cited: check\n  check_kind: x-burial\n",
    );
    note(&ws, "kept", "Alpha", "No links.", "writer-a");
    note(&ws, "kept", "Beta", "No links.", "writer-a");
    let repo = ws.join("mem-repo");
    let tip = git_in(&repo, None, &["rev-parse", "refs/heads/kept"]);
    let alpha = git_in(&repo, None, &["show", &format!("{tip}:alpha.md")]);
    let by_hand = root.path().join("gamma.md");
    fs::write(&by_hand, alpha.replace("# Alpha", "# Gamma") + "\n").unwrap();
    let blob = git_in(
        &repo,
        None,
        &["hash-object", "-w", by_hand.to_str().unwrap()],
    );
    let index = root.path().join("index");
    git_in(&repo, Some(&index), &["read-tree", &tip]);
    git_in(
        &repo,
        Some(&index),
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("100644,{blob},gamma.md"),
        ],
    );
    let tree = git_in(&repo, Some(&index), &["write-tree"]);
    let commit = git_in(
        &repo,
        None,
        &[
            "-c",
            "user.name=someone",
            "-c",
            "user.email=someone@example.invalid",
            "commit-tree",
            &tree,
            "-p",
            &tip,
            "-m",
            "a file laid by hand",
        ],
    );
    git_in(&repo, None, &["update-ref", "refs/heads/kept", &commit]);

    ok(
        &ws,
        &[
            "relate",
            "kept--beta",
            "RELATES_TO",
            "kept--gamma",
            "--note",
            "cite",
        ],
    );
    check(&ws, "kept--gamma", "ok", "checker-c");
    let listed = ok(&ws, &["checks", "--mem", "kept", "--json"]);
    assert!(
        listed.contains(&commit),
        "the row names the write: {listed}"
    );
    let preview = json(&ws, &["delete", "kept--gamma", "--dry-run"]);
    assert_eq!(
        preview["cited_burial"]["standing"], "unconfirmable",
        "{preview}"
    );
    let stderr = refused(&ws, &["delete", "kept--gamma"], "HAS_INCOMING_REFS");
    assert!(stderr.contains("`unconfirmable`"), "{stderr}");
}

/// One branch mounted under two names. An engine before the
/// branch-named checks ref kept the rows per mount name, so a failed
/// check made through one mount stands on a ref of its own. It is the
/// entity's newest check through either mount.
#[test]
fn a_check_made_through_another_mount_of_the_branch_is_read_through_each() {
    rows_on_a_ref_named_after_another_mount(false);
}

/// The same while a branch of the mount's name stands in the store (a
/// mem of that name that is not mounted): the ref may then hold that
/// branch's rows too, and the rows that name a write of this mem are
/// still this mem's.
#[test]
fn a_check_made_through_another_mount_is_read_beside_a_branch_of_that_name() {
    rows_on_a_ref_named_after_another_mount(true);
}

fn rows_on_a_ref_named_after_another_mount(a_branch_of_the_name: bool) {
    let root = TempDir::new().unwrap();
    let ws = store(
        root.path(),
        "burial:\n  cited: check\n  check_kind: x-burial\n",
    );
    note(&ws, "kept", "Alpha", "No links.", "writer-a");
    note(&ws, "kept", "Beta", "Cites [[alpha]].", "writer-a");
    if a_branch_of_the_name {
        ok(&ws, &["mem", "init", "alias", "--schema", "widgets@0.1.0"]);
        note(&ws, "alias", "Other", "Its own.", "writer-z");
        ok(&ws, &["mem", "unregister", "alias", "--operator-mode"]);
    }
    ok(
        &ws,
        &[
            "mem",
            "mount",
            "alias",
            "--branch",
            "kept",
            "--capability",
            "write",
            "--operator-mode",
        ],
    );
    check(&ws, "kept--alpha", "ok", "checker-b");
    check(&ws, "alias--alpha", "failed", "checker-c");

    // Lay the rows out as the earlier engine left them: the confirming
    // row on the ref of the mount `kept`, the failed one on a ref named
    // after the mount `alias`.
    let repo = ws.join("mem-repo");
    let both = git_in(&repo, None, &["rev-parse", "refs/memstead/checks/kept"]);
    let first = git_in(&repo, None, &["rev-parse", "refs/memstead/checks/kept~1"]);
    let file = git_in(&repo, None, &["ls-tree", "--name-only", &both]);
    let rows = git_in(&repo, None, &["show", &format!("{both}:{file}")]);
    let failed: Vec<&str> = rows
        .lines()
        .filter(|line| line.contains("checker-c"))
        .collect();
    assert_eq!(failed.len(), 1, "{rows}");
    let line = root.path().join("row");
    fs::write(&line, format!("{}\n", failed[0])).unwrap();
    let blob = git_in(&repo, None, &["hash-object", "-w", line.to_str().unwrap()]);
    let index = root.path().join("index");
    git_in(
        &repo,
        Some(&index),
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("100644,{blob},{file}"),
        ],
    );
    let tree = git_in(&repo, Some(&index), &["write-tree"]);
    let commit = git_in(
        &repo,
        None,
        &[
            "-c",
            "user.name=earlier",
            "-c",
            "user.email=earlier@example.invalid",
            "commit-tree",
            &tree,
            "-m",
            "rows under the mount's name",
        ],
    );
    git_in(
        &repo,
        None,
        &["update-ref", "refs/memstead/checks/alias", &commit],
    );
    git_in(
        &repo,
        None,
        &["update-ref", "refs/memstead/checks/kept", &first],
    );

    for id in ["kept--alpha", "alias--alpha"] {
        let preview = json(&ws, &["delete", id, "--dry-run"]);
        assert_eq!(
            preview["cited_burial"]["standing"], "check_failed",
            "{id}: {preview}"
        );
        let stderr = refused(&ws, &["delete", id], "HAS_INCOMING_REFS");
        assert!(stderr.contains("`check_failed`"), "{id}: {stderr}");
    }
}

/// The same for a row the workspace's ledger file holds under the other
/// mount's name, where an earlier engine left it and the mount takes no
/// checks, so the row never moves into the store.
#[test]
fn a_ledger_file_row_under_another_mount_name_of_the_branch_is_read() {
    let root = TempDir::new().unwrap();
    let ws = store(
        root.path(),
        "burial:\n  cited: check\n  check_kind: x-burial\n",
    );
    note(&ws, "kept", "Alpha", "No links.", "writer-a");
    note(&ws, "kept", "Beta", "Cites [[alpha]].", "writer-a");
    check(&ws, "kept--alpha", "ok", "checker-b");
    let repo = ws.join("mem-repo");
    let tip = git_in(&repo, None, &["rev-parse", "refs/memstead/checks/kept"]);
    let name = git_in(&repo, None, &["ls-tree", "--name-only", &tip]);
    let stored = git_in(&repo, None, &["show", &format!("{tip}:{name}")]);
    let mut row: Value = serde_json::from_str(stored.lines().next().unwrap()).unwrap();
    ok(
        &ws,
        &[
            "mem",
            "mount",
            "alias",
            "--branch",
            "kept",
            "--capability",
            "read-only",
            "--operator-mode",
        ],
    );
    // A later failed check, as the file of an earlier engine holds it.
    row["entity"] = "alias--alpha".into();
    row["verdict"] = "failed".into();
    row["identity"] = "checker-c".into();
    row["ts"] = (row["ts"].as_u64().unwrap() + 5).into();
    let file = ledger_file(&ws);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, format!("{row}\n")).unwrap();

    let preview = json(&ws, &["delete", "kept--alpha", "--dry-run"]);
    assert_eq!(
        preview["cited_burial"]["standing"], "check_failed",
        "{preview}"
    );
    refused(&ws, &["delete", "kept--alpha"], "HAS_INCOMING_REFS");
}

/// One branch mounted under two names serves one entity under two ids.
/// A citation of either id cites the entity, and the delete guard
/// counts it whichever name the delete comes through: under a type
/// that declares nothing, and under one that asks for a check.
#[test]
fn a_citation_through_another_mount_name_of_the_branch_counts() {
    for (declaration, standing) in [
        ("", None),
        (
            "burial:\n  cited: check\n  check_kind: x-burial\n",
            Some("never_checked"),
        ),
    ] {
        let root = TempDir::new().unwrap();
        let ws = store(root.path(), declaration);
        ok(&ws, &["mem", "init", "other", "--schema", "widgets@0.1.0"]);
        let policy = ws.join(".memstead/workspace.toml");
        let mut toml = fs::read_to_string(&policy).unwrap();
        toml.push_str(
            "\n[cross_mem_links]\nother = [\"kept\", \"alias\"]\nkept = [\"alias\"]\nalias = [\"kept\"]\n",
        );
        fs::write(&policy, toml).unwrap();
        note(&ws, "kept", "Alpha", "No links.", "writer-a");
        note(&ws, "kept", "Stays", "No links.", "writer-a");
        note(&ws, "kept", "Lone", "No links.", "writer-a");
        note(&ws, "other", "Gamma", "Cites [[kept--alpha]].", "writer-a");
        ok(
            &ws,
            &[
                "mem",
                "mount",
                "alias",
                "--branch",
                "kept",
                "--capability",
                "write",
                "--operator-mode",
            ],
        );
        note(&ws, "other", "Delta", "Cites [[alias--stays]].", "writer-a");
        // A citer on the branch itself that names the entity under the
        // other mount's id: counted once, through either name.
        note(&ws, "kept", "Near", "Cites [[alias--lone]].", "writer-a");
        // An entity that names itself under its other id cites nothing.
        note(
            &ws,
            "kept",
            "Selfish",
            "Names [[alias--selfish]].",
            "writer-a",
        );
        for id in ["kept--selfish", "alias--selfish"] {
            let preview = json(&ws, &["delete", id, "--dry-run"]);
            assert_eq!(preview["blocking_referrers"], 0, "{id}: {preview}");
        }
        for (id, citer) in [
            ("kept--alpha", "other--gamma"),
            ("alias--alpha", "other--gamma"),
            ("alias--stays", "other--delta"),
            ("kept--stays", "other--delta"),
            ("kept--lone", "kept--near"),
            ("alias--lone", "alias--near"),
        ] {
            let stderr = refused(&ws, &["delete", id], "HAS_INCOMING_REFS");
            assert!(stderr.contains(citer), "{id}: {stderr}");
            if let Some(standing) = standing {
                assert!(stderr.contains(&format!("`{standing}`")), "{id}: {stderr}");
            }
            let preview = json(&ws, &["delete", id, "--dry-run"]);
            assert_eq!(preview["would_refuse"], true, "{id}: {preview}");
            assert_eq!(preview["blocking_referrers"], 1, "{id}: {preview}");
        }
    }
}

#[test]
fn a_malformed_burial_declaration_fails_to_load_naming_the_allowed_values() {
    for (declaration, names) in [
        ("burial:\n  cited: maybe\n", "maybe"),
        // No scalar at all: still the declaration's own refusal.
        ("burial:\n  cited: [allow]\n", "- allow"),
        ("burial:\n  cited:\n    allow: true\n", "allow: true"),
        ("burial:\n  cited: check\n", "check_kind"),
        (
            "burial:\n  cited: allow\n  check_kind: x-burial\n",
            "x-burial",
        ),
        ("burial:\n  cited: check\n  check_kind: Burial\n", "Burial"),
        // A value on the key itself, and a block without `cited`.
        ("burial: allow\n", "allow"),
        ("burial: [allow]\n", "- allow"),
        ("burial:\n  check_kind: x-burial\n", "offending value: ''"),
        // A kind that is no scalar: the declaration's refusal as well.
        (
            "burial:\n  cited: check\n  check_kind: [x-burial]\n",
            "- x-burial",
        ),
    ] {
        let root = TempDir::new().unwrap();
        let ws = root.path().join("ws");
        fs::create_dir_all(&ws).unwrap();
        ok(&ws, &["mem-repo", "init", "."]);
        package(&ws, declaration);
        for verb in ["validate", "install"] {
            let out = run(&ws, &["schema", verb, "widgets"]);
            let printed = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stderr),
                String::from_utf8_lossy(&out.stdout)
            );
            assert!(!out.status.success(), "`{declaration}` must not {verb}");
            assert!(
                printed.contains("burial declaration is invalid") && printed.contains(names),
                "`schema {verb}` names the defect of `{declaration}`: {printed}"
            );
            if !declaration.contains("Burial") && !declaration.contains("[x-burial]") {
                assert!(
                    printed.contains("refuse, allow, check"),
                    "`schema {verb}` names the allowed values: {printed}"
                );
            }
        }
    }
}

/// Fork `kept` as `forkb` under the proposer's identity. Returns the
/// path the disposition file will be written to.
fn proposed_deletion(ws: &Path) -> String {
    ok(
        ws,
        &["mem", "fork", "kept", "forkb", "--identity", "proposer-p"],
    );
    ws.join("disp.json").to_str().unwrap().to_string()
}

fn adopt_alpha(ws: &Path, disp: &str) {
    ok(ws, &["proposal", "brief", "forkb", "--out", disp]);
    let mut d: Value = serde_json::from_str(&fs::read_to_string(disp).unwrap()).unwrap();
    d["dispositions"]["alpha"]["disposition"] = "adopt".into();
    fs::write(disp, d.to_string()).unwrap();
}

/// A deletion that a proposal merge lands follows the same declaration
/// as a direct delete.
#[test]
fn a_merged_deletion_of_a_cited_entity_follows_the_policy() {
    // Allowed: the merge buries the cited entity and rewrites no citer.
    let root = TempDir::new().unwrap();
    let ws = store(root.path(), "burial:\n  cited: allow\n");
    cited_trio(&ws);
    let (beta, gamma) = (hash_of(&ws, "kept--beta"), hash_of(&ws, "kept--gamma"));
    let disp = proposed_deletion(&ws);
    ok(
        &ws,
        &[
            "delete",
            "forkb--alpha",
            "--note",
            "gone in the fork",
            "--identity",
            "proposer-p",
        ],
    );
    adopt_alpha(&ws, &disp);
    ok(
        &ws,
        &[
            "proposal",
            "merge",
            "forkb",
            "--dispositions",
            &disp,
            "--identity",
            "owner-o",
        ],
    );
    assert!(
        json(&ws, &["entity", "kept--alpha"])
            .get("_buried")
            .is_some()
    );
    assert_eq!(hash_of(&ws, "kept--beta"), beta);
    assert_eq!(hash_of(&ws, "kept--gamma"), gamma);
    for citer in ["kept--beta", "kept--gamma"] {
        let relations = json(&ws, &["relations", citer]);
        assert_eq!(
            relations["outgoing"][0]["target_buried"], true,
            "{relations}"
        );
    }
    let health = json(
        &ws,
        &[
            "health",
            "--mem",
            "kept",
            "--include",
            "dangling_links,stubs",
        ],
    );
    assert_eq!(health["stubs"], serde_json::json!([]), "{health}");
    assert_eq!(health["dangling_links"], serde_json::json!([]), "{health}");

    // On a check: the merge refuses until the TARGET's entity carries
    // the check. The fork cut its own citations and deleted its copy;
    // the owner adopts the deletion alone, so the target's citers stand.
    let root = TempDir::new().unwrap();
    let ws = store(
        root.path(),
        "burial:\n  cited: check\n  check_kind: x-burial\n",
    );
    cited_trio(&ws);
    let disp = proposed_deletion(&ws);
    ok(
        &ws,
        &[
            "relate",
            "forkb--beta",
            "RELATES_TO",
            "forkb--alpha",
            "--remove",
            "--identity",
            "proposer-p",
        ],
    );
    ok(
        &ws,
        &[
            "update",
            "forkb--gamma",
            "--section",
            "summary=Cites nothing now.",
            "--auto-hash",
            "--identity",
            "proposer-p",
        ],
    );
    ok(
        &ws,
        &[
            "delete",
            "forkb--alpha",
            "--note",
            "gone in the fork",
            "--identity",
            "proposer-p",
        ],
    );
    adopt_alpha(&ws, &disp);
    let mut d: Value = serde_json::from_str(&fs::read_to_string(&disp).unwrap()).unwrap();
    for slug in ["beta", "gamma"] {
        d["dispositions"][slug]["disposition"] = "reject".into();
        d["dispositions"][slug]["reason"] = "the citation stays".into();
    }
    fs::write(&disp, d.to_string()).unwrap();
    let merge = [
        "proposal",
        "merge",
        "forkb",
        "--dispositions",
        disp.as_str(),
        "--identity",
        "owner-o",
    ];
    let stderr = refused(&ws, &merge, "HAS_INCOMING_REFS");
    assert!(
        stderr.contains("`x-burial`") && stderr.contains("`never_checked`"),
        "{stderr}"
    );
    assert!(
        json(&ws, &["entity", "kept--alpha"])
            .get("_buried")
            .is_none()
    );
    check(&ws, "kept--alpha", "ok", "checker-c");
    ok(&ws, &merge);
    assert!(
        json(&ws, &["entity", "kept--alpha"])
            .get("_buried")
            .is_some()
    );
}
