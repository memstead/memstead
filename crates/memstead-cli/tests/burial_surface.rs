//! What the command line says about burial.
//!
//! `memstead delete --dry-run` says what the delete would leave, and
//! names the right reason: a burial record on a storage with history,
//! nothing on a storage that holds one state, nothing for a stub on
//! either, because a stub has no body, and the entity as it is where the
//! delete would refuse. And every reader that prints an
//! entity's outgoing edges marks the one whose target is buried.

use std::path::Path;

use assert_cmd::Command;
use tempfile::TempDir;

fn memstead() -> Command {
    let mut cmd = Command::cargo_bin("memstead").expect("memstead binary must be built by cargo");
    cmd.env_remove("MEMSTEAD_OPERATOR_MODE");
    cmd
}

fn ok(ws: &Path, args: &[&str]) -> String {
    let out = memstead()
        .current_dir(ws)
        .args(args)
        .arg("--quiet")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "`memstead {}` failed:\n{}{}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn memo(ws: &Path, mem: &str, title: &str, claim: &str) {
    ok(
        ws,
        &[
            "create",
            "--mem",
            mem,
            "--type",
            "memo",
            "--title",
            title,
            "--section",
            &format!("claim={claim}"),
            "--section",
            "context=- a bullet",
            "--note",
            "seed",
        ],
    );
}

fn would_bury(ws: &Path, id: &str) -> bool {
    let json: serde_json::Value =
        serde_json::from_str(&ok(ws, &["delete", id, "--dry-run", "--json"])).unwrap();
    json["would_bury"].as_bool().expect("would_bury is a bool")
}

#[test]
fn the_preview_on_a_storage_with_history_names_the_record_and_a_refusal_leaves_things_as_they_are()
{
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    ok(ws, &["mem-repo", "init", "."]);
    ok(
        ws,
        &[
            "workspace",
            "allow-create",
            "kept*",
            "--schema",
            "default@1.3.0",
        ],
    );
    ok(ws, &["mem", "init", "kept", "--schema", "default@1.3.0"]);
    memo(ws, "kept", "Alpha note", "One line.");
    memo(ws, "kept", "Beta note", "Cites [[ghost-note]].");

    let real = ok(ws, &["delete", "kept--alpha-note", "--dry-run"]);
    assert!(real.contains("- Leaves: a burial record."), "{real}");
    assert!(would_bury(ws, "kept--alpha-note"));

    // The stub is cited from a writable mem, so its delete would refuse:
    // the preview says that the entity stays as it is, and names neither
    // a burial nor the storage as what the delete would leave.
    let stub = ok(ws, &["delete", "kept--ghost-note", "--dry-run"]);
    assert!(stub.contains("would REFUSE"), "{stub}");
    assert!(stub.contains("- Leaves: the entity as it is."), "{stub}");
    assert!(!stub.contains("keeps no history"), "{stub}");
    assert!(!stub.contains("a burial record"), "{stub}");
    assert!(!would_bury(ws, "kept--ghost-note"));
}

#[test]
fn the_preview_on_a_storage_without_history_says_final() {
    // A folder mem takes its name from its folder.
    let tmp = TempDir::new().unwrap();
    let ws = &tmp.path().join("notes");
    std::fs::create_dir(ws).unwrap();
    ok(ws, &["quickstart"]);
    memo(ws, "notes", "Folder one", "One line.");

    let real = ok(ws, &["delete", "notes--folder-one", "--dry-run"]);
    assert!(
        real.contains("- Leaves: nothing. This mem's storage keeps no history"),
        "{real}"
    );
    assert!(!would_bury(ws, "notes--folder-one"));
}

#[test]
fn every_listing_of_an_edge_to_a_buried_entity_marks_its_target() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    ok(ws, &["mem-repo", "init", "."]);
    ok(
        ws,
        &[
            "workspace",
            "allow-create",
            "kept*",
            "--schema",
            "default@1.3.0",
        ],
    );
    ok(ws, &["mem", "init", "kept", "--schema", "default@1.3.0"]);
    memo(ws, "kept", "Alpha note", "One line.");
    memo(ws, "kept", "Gamma note", "Another line.");
    ok(ws, &["delete", "kept--alpha-note", "--note", "left"]);
    memo(
        ws,
        "kept",
        "Beta note",
        "Cites [[alpha-note]] and [[gamma-note]].",
    );

    let marks = |rows: &serde_json::Value, target_key: &str| -> Vec<(String, bool)> {
        let mut out: Vec<(String, bool)> = rows
            .as_array()
            .expect("rows")
            .iter()
            .filter(|row| row.get("direction").is_none_or(|d| d == "out"))
            .map(|row| {
                (
                    row[target_key].as_str().unwrap().to_string(),
                    row.get("target_buried").and_then(|b| b.as_bool()) == Some(true),
                )
            })
            .collect();
        out.sort();
        out
    };
    let expected = [
        ("kept--alpha-note".to_string(), true),
        ("kept--gamma-note".to_string(), false),
    ];

    let entity: serde_json::Value =
        serde_json::from_str(&ok(ws, &["entity", "kept--beta-note", "--json"])).unwrap();
    assert_eq!(marks(&entity["relationships"], "target"), expected);

    let relations: serde_json::Value =
        serde_json::from_str(&ok(ws, &["relations", "kept--beta-note", "--json"])).unwrap();
    assert_eq!(marks(&relations["outgoing"], "target"), expected);

    // The markdown read with its relations block carries the same mark.
    let text = ok(ws, &["entity", "kept--beta-note", "--include-relations"]);
    let block = text
        .split("## Relations (JSON)")
        .nth(1)
        .expect("the relations block")
        .split("```json")
        .nth(1)
        .and_then(|rest| rest.split("```").next())
        .expect("a fenced JSON block");
    let listing: serde_json::Value = serde_json::from_str(block).unwrap();
    assert_eq!(marks(&listing["outgoing"], "target"), expected);
}

/// A mem-repo workspace with the mem `kept` and the four memos Alpha,
/// Sigma, Tau and Other.
fn kept_with_four(ws: &Path) {
    ok(ws, &["mem-repo", "init", "."]);
    ok(
        ws,
        &[
            "workspace",
            "allow-create",
            "kept*",
            "--schema",
            "default@1.3.0",
        ],
    );
    ok(ws, &["mem", "init", "kept", "--schema", "default@1.3.0"]);
    for title in ["Alpha note", "Sigma note", "Tau note", "Other note"] {
        memo(ws, "kept", title, "One line.");
    }
}

fn json(ws: &Path, args: &[&str]) -> serde_json::Value {
    let mut all = args.to_vec();
    all.push("--json");
    serde_json::from_str(&ok(ws, &all)).unwrap()
}

/// The envelope of a refused call: `{code, message, details}`.
fn refusal(ws: &Path, args: &[&str]) -> serde_json::Value {
    let out = memstead()
        .current_dir(ws)
        .args(args)
        .args(["--json", "--quiet"])
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "`memstead {}` should refuse",
        args.join(" ")
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let start = text
        .find('{')
        .unwrap_or_else(|| panic!("no envelope: {text}"));
    serde_json::from_str(text[start..].trim()).unwrap_or_else(|e| panic!("{e}: {text}"))
}

/// `delete --successor` on the command line: the delete says what it
/// recorded, the buried read shows the successors in the frontmatter,
/// the notice and the JSON block, a buried search hit shows them, and
/// the read follows a successor that was buried in turn to the live
/// end, or says that the line ends buried.
#[test]
fn a_delete_naming_successors_is_shown_on_the_read_and_on_a_buried_search_hit() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    kept_with_four(ws);

    // The preview names what the record would hold and lands nothing.
    let preview = json(
        ws,
        &[
            "delete",
            "kept--alpha-note",
            "--successor",
            "kept--sigma-note",
            "--dry-run",
        ],
    );
    assert_eq!(
        preview["successors"],
        serde_json::json!(["kept--sigma-note"])
    );
    let preview = ok(
        ws,
        &[
            "delete",
            "kept--alpha-note",
            "--successor",
            "sigma-note",
            "--dry-run",
        ],
    );
    assert!(
        preview.contains("- Successors: `kept--sigma-note`"),
        "{preview}"
    );

    let deleted = json(
        ws,
        &[
            "delete",
            "kept--alpha-note",
            "--successor",
            "kept--sigma-note",
            "--note",
            "sigma carries it",
        ],
    );
    assert_eq!(deleted["buried"], true);
    assert_eq!(
        deleted["successors"],
        serde_json::json!(["kept--sigma-note"])
    );

    let read = json(ws, &["entity", "kept--alpha-note"]);
    assert_eq!(
        read["_buried"]["successors"],
        serde_json::json!(["kept--sigma-note"])
    );
    assert_eq!(
        read["_buried"]["live_end"],
        serde_json::json!(["kept--sigma-note"])
    );
    assert_eq!(read["_buried"]["ends_buried"], serde_json::json!([]));
    let text = ok(ws, &["entity", "kept--alpha-note"]);
    assert!(
        text.contains("_buried_successors: [kept--sigma-note]\n")
            && text.contains("_buried_live_end: [kept--sigma-note]\n")
            && text.contains("Carried on by: `kept--sigma-note`."),
        "{text}"
    );

    let found = json(ws, &["search", "alpha", "--include-buried"]);
    let hit = found["hits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|hit| hit["id"] == "kept--alpha-note")
        .unwrap_or_else(|| panic!("no buried hit: {found}"));
    assert_eq!(hit["layer"], "buried");
    assert_eq!(hit["successors"], serde_json::json!(["kept--sigma-note"]));
    let found = ok(ws, &["search", "alpha", "--include-buried"]);
    assert!(
        found.contains("carried on by `kept--sigma-note`"),
        "{found}"
    );
    // A hit from the front carries no such key.
    let front = json(ws, &["search", "sigma", "--include-buried"]);
    let hit = &front["hits"][0];
    assert_eq!(hit["layer"], "front");
    assert!(hit.get("successors").is_none(), "{hit}");

    // Sigma is buried naming Tau: the read of Alpha names Tau as the
    // live end.
    ok(
        ws,
        &[
            "delete",
            "kept--sigma-note",
            "--successor",
            "kept--tau-note",
            "--note",
            "tau carries it",
        ],
    );
    let read = json(ws, &["entity", "kept--alpha-note"]);
    assert_eq!(
        read["_buried"]["successors"],
        serde_json::json!(["kept--sigma-note"])
    );
    assert_eq!(
        read["_buried"]["live_end"],
        serde_json::json!(["kept--tau-note"])
    );
    let text = ok(ws, &["entity", "kept--alpha-note"]);
    assert!(
        text.contains("The line of successors leads to the live end `kept--tau-note`."),
        "{text}"
    );

    // Tau is buried with no successor: the line ends buried.
    ok(
        ws,
        &["delete", "kept--tau-note", "--note", "nothing carries it"],
    );
    let read = json(ws, &["entity", "kept--alpha-note"]);
    assert_eq!(read["_buried"]["live_end"], serde_json::json!([]));
    assert_eq!(
        read["_buried"]["ends_buried"],
        serde_json::json!(["kept--tau-note"])
    );
    let text = ok(ws, &["entity", "kept--alpha-note"]);
    assert!(
        text.contains("_buried_live_end: []\n")
            && text.contains("the line of successors ends buried, at `kept--tau-note`."),
        "{text}"
    );
}

/// The refusals on the command line: each successor that cannot stand
/// is named with its reason under `INVALID_SUCCESSOR`, the preview
/// refuses as the delete does, and the entity stands afterwards.
#[test]
fn a_successor_that_cannot_stand_refuses_on_the_command_line() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    kept_with_four(ws);
    ok(ws, &["delete", "kept--other-note", "--note", "left"]);
    let before = json(ws, &["entity", "kept--alpha-note"])["_hash"].clone();

    for dry_run in [false, true] {
        let mut args = vec![
            "delete",
            "kept--alpha-note",
            "--successor",
            "kept--nowhere",
            "--successor",
            "kept--other-note",
            "--successor",
            "elsewhere--thing",
            "--successor",
            "kept--alpha-note",
            "--note",
            "must not land",
        ];
        if dry_run {
            args.push("--dry-run");
        }
        let envelope = refusal(ws, &args);
        assert_eq!(envelope["code"], "INVALID_SUCCESSOR", "{envelope}");
        assert_eq!(
            envelope["details"],
            serde_json::json!({
                "id": "kept--alpha-note",
                "refused": [
                    { "successor": "kept--nowhere", "reason": "not_found" },
                    { "successor": "kept--other-note", "reason": "buried" },
                    { "successor": "elsewhere--thing", "reason": "other_mem" },
                    { "successor": "kept--alpha-note", "reason": "self" },
                ],
            }),
            "dry_run {dry_run}"
        );
    }
    let after = json(ws, &["entity", "kept--alpha-note"]);
    assert_eq!(after["_hash"], before);
    assert!(after.get("_buried").is_none(), "Alpha stands: {after}");
}

/// On a folder mem a delete is final and writes no record, so a named
/// successor has nothing to stand on: the delete refuses, says so, and
/// the entity stays.
#[test]
fn a_successor_on_a_final_delete_refuses_and_the_entity_stays() {
    let tmp = TempDir::new().unwrap();
    let ws = &tmp.path().join("notes");
    std::fs::create_dir(ws).unwrap();
    ok(ws, &["quickstart"]);
    memo(ws, "notes", "Folder one", "One line.");
    memo(ws, "notes", "Folder two", "One line.");
    for dry_run in [false, true] {
        let mut args = vec![
            "delete",
            "notes--folder-one",
            "--successor",
            "notes--folder-two",
        ];
        if dry_run {
            args.push("--dry-run");
        }
        let envelope = refusal(ws, &args);
        assert_eq!(envelope["code"], "INVALID_SUCCESSOR", "{envelope}");
        assert_eq!(
            envelope["details"]["refused"],
            serde_json::json!([{ "successor": "notes--folder-two", "reason": "nothing_buried" }])
        );
    }
    assert!(ws.join("folder-one.md").exists(), "the entity stays");
    // Without a successor the delete is what it always was: final.
    let deleted = json(ws, &["delete", "notes--folder-one"]);
    assert_eq!(deleted["buried"], false);
    assert!(deleted.get("successors").is_none(), "{deleted}");
}

/// A successor named under another name the workspace mounts the same
/// branch under names the same mem, and the record keeps it.
#[test]
fn a_successor_under_a_second_mount_name_of_the_branch_is_of_the_same_mem() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    kept_with_four(ws);
    ok(
        ws,
        &[
            "mem",
            "mount",
            "twin",
            "--branch",
            "kept",
            "--capability",
            "write",
            "--operator-mode",
        ],
    );
    let deleted = json(
        ws,
        &[
            "delete",
            "kept--alpha-note",
            "--successor",
            "twin--sigma-note",
            "--note",
            "sigma carries it",
        ],
    );
    assert_eq!(
        deleted["successors"],
        serde_json::json!(["kept--sigma-note"])
    );
    // Under either name the read names the successor under that name.
    for mem in ["kept", "twin"] {
        let read = json(ws, &["entity", &format!("{mem}--alpha-note")]);
        assert_eq!(
            read["_buried"]["live_end"],
            serde_json::json!([format!("{mem}--sigma-note")]),
            "{mem}"
        );
    }
}
