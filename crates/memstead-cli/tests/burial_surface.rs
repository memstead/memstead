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
