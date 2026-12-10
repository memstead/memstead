//! The limit of a declared bound: a write that would leave the value
//! above the limit and higher than it stood before is refused with
//! `BOUND_EXCEEDED`, and a write that lowers a value or keeps it passes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

fn memstead() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_memstead"));
    cmd.env_remove("MEMSTEAD_IDENTITY");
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
        "`memstead {}` failed:\n{}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).to_string()
}

/// A mem-repo workspace whose package `widgets` has two types, `note`
/// and `task` (a copy of the scaffold's one), with `type_bounds` on
/// `note`, `task_bounds` on `task` and `mem_bounds` on the mem, and a
/// mem `kept` pinned to it. Cited entities may be buried, so a test can
/// make room whatever points at what.
fn workspace(root: &Path, type_bounds: &str, task_bounds: &str, mem_bounds: &str) -> PathBuf {
    let ws = root.join("ws");
    fs::create_dir_all(&ws).unwrap();
    ok(&ws, &["mem-repo", "init", "."]);
    ok(&ws, &["workspace", "allow-create", "--schema", "*", "*"]);
    ok(&ws, &["schema", "new", "widgets"]);
    package(&ws, type_bounds, task_bounds, mem_bounds);
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
    ws
}

/// Write the two type files and the manifest's bounds into the
/// scaffolded package folder.
fn package(ws: &Path, type_bounds: &str, task_bounds: &str, mem_bounds: &str) {
    let note = ws.join("widgets/types/note.yaml");
    let pristine = ws.join("widgets/types/note.pristine");
    if !pristine.exists() {
        fs::copy(&note, &pristine).unwrap();
        let manifest = ws.join("widgets/schema.yaml");
        let text = fs::read_to_string(&manifest).unwrap();
        fs::write(
            &manifest,
            text.replace("types:\n  - note\n", "types:\n  - note\n  - task\n"),
        )
        .unwrap();
        fs::copy(&manifest, ws.join("widgets/schema.pristine")).unwrap();
    }
    let base = fs::read_to_string(&pristine).unwrap();
    let burial = "burial:\n  cited: allow\n";
    fs::write(&note, format!("{base}{burial}{type_bounds}")).unwrap();
    fs::write(
        ws.join("widgets/types/task.yaml"),
        format!(
            "{}{burial}{task_bounds}",
            base.replace("name: note", "name: task")
        ),
    )
    .unwrap();
    let manifest = fs::read_to_string(ws.join("widgets/schema.pristine")).unwrap();
    fs::write(
        ws.join("widgets/schema.yaml"),
        format!("{manifest}{mem_bounds}"),
    )
    .unwrap();
}

const SHORT: &str = "summary=One line.";
const LONG: &str = "summary=A line that says a good deal more than the first one did, so that \
the entity grows past forty tokens in its body and the bound on its size is reached by it.";

fn create_args<'a>(kind: &'a str, title: &'a str, section: &'a str) -> Vec<&'a str> {
    vec![
        "create",
        "--mem",
        "kept",
        "--type",
        kind,
        "--title",
        title,
        "--section",
        section,
        "--note",
        "seed",
    ]
}

fn create(ws: &Path, kind: &str, title: &str, section: &str) -> String {
    ok(ws, &create_args(kind, title, section))
}

/// The refusal a command ends with, as its JSON envelope.
fn refusal(ws: &Path, args: &[&str]) -> Value {
    let mut all = args.to_vec();
    all.push("--json");
    let out = run(ws, &all);
    assert!(
        !out.status.success(),
        "`memstead {}` landed and should have been refused:\n{}",
        args.join(" "),
        String::from_utf8_lossy(&out.stdout)
    );
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    let start = text
        .find("{\"code\"")
        .unwrap_or_else(|| panic!("no envelope in: {text}"));
    serde_json::Deserializer::from_str(&text[start..])
        .into_iter::<Value>()
        .next()
        .unwrap()
        .unwrap_or_else(|e| panic!("{e}: {text}"))
}

/// Assert that `envelope` is `BOUND_EXCEEDED` for `kind` with every
/// detail the refusal carries, and return its details.
fn exceeded(envelope: &Value, kind: &str) -> Value {
    assert_eq!(envelope["code"], "BOUND_EXCEEDED", "{envelope}");
    let d = &envelope["details"];
    assert_eq!(d["kind"], kind, "{envelope}");
    for key in ["scope", "limit", "value_after", "exits"] {
        assert!(!d[key].is_null(), "the refusal names `{key}`: {envelope}");
    }
    assert!(
        d.as_object().unwrap().contains_key("value_before"),
        "the refusal names the value before: {envelope}"
    );
    assert_eq!(d["scope"]["mem"], "kept", "{envelope}");
    let (limit, after) = (
        d["limit"].as_f64().unwrap(),
        d["value_after"].as_f64().unwrap(),
    );
    assert!(
        after > limit,
        "the value would lie above the limit: {envelope}"
    );
    if let Some(before) = d["value_before"].as_f64() {
        assert!(after > before, "the value would have grown: {envelope}");
    }
    let exits: Vec<&str> = d["exits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.as_str().unwrap())
        .collect();
    assert!(!exits.is_empty(), "{envelope}");
    for exit in exits {
        assert!(
            [
                "remove_entities",
                "shrink_content",
                "split_entity",
                "remove_edges"
            ]
            .contains(&exit),
            "`{exit}` is of the closed vocabulary: {envelope}"
        );
    }
    d.clone()
}

/// What a refused write must leave as it was: the tip of the mem's
/// branch, the roster with every hash, the burial records and every
/// bound's value.
fn state(ws: &Path) -> String {
    let tip = Command::new("git")
        .arg("--git-dir")
        .arg(ws.join("mem-repo/.git"))
        .args(["rev-parse", "refs/heads/kept"])
        .output()
        .unwrap();
    format!(
        "{}\n{}\n{}\n{}",
        String::from_utf8_lossy(&tip.stdout),
        ok(ws, &["list", "--mem", "kept", "--json"]),
        layers(ws),
        ok(ws, &["overview"])
            .lines()
            .filter(|l| l.contains("**Bound:**"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// Every hit of a search over both layers as `id layer`, sorted: the
/// front and the burial records. (The reply's facet maps are served in
/// no fixed key order, so the reply is not compared as text.)
fn layers(ws: &Path) -> String {
    let reply: Value =
        serde_json::from_str(&ok(ws, &["search", "line", "--include-buried", "--json"])).unwrap();
    let mut rows: Vec<String> = reply["hits"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|h| format!("{} {}", h["id"], h["layer"]))
        .collect();
    rows.sort();
    rows.join("\n")
}

/// Run `args`, expect `BOUND_EXCEEDED` for `kind`, and check that the
/// refused write left nothing behind. Returns the details.
fn refused(ws: &Path, args: &[&str], kind: &str) -> Value {
    let before = state(ws);
    let details = exceeded(&refusal(ws, args), kind);
    assert_eq!(before, state(ws), "a refused write lands nothing");
    details
}

fn file(ws: &Path, name: &str, body: &str) -> String {
    let path = ws.join(name);
    fs::write(&path, body).unwrap();
    path.to_str().unwrap().to_string()
}

/// A limit is declared beside the steps or alone; one that lies below a
/// step, or outside the kind's range, refuses at load.
#[test]
fn a_limit_is_declared_beside_the_steps_and_a_malformed_one_refuses_at_load() {
    let root = TempDir::new().unwrap();
    let ws = root.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    ok(&ws, &["mem-repo", "init", "."]);
    ok(&ws, &["workspace", "allow-create", "--schema", "*", "*"]);
    ok(&ws, &["schema", "new", "widgets"]);
    let note = ws.join("widgets/types/note.yaml");
    let pristine = fs::read_to_string(&note).unwrap();
    for (bounds, fault) in [
        (
            "bounds:\n  - kind: entity_count\n    thresholds:\n      - { at_least: 5, level: warn }\n    limit: 4\n",
            "lies below a step",
        ),
        (
            "bounds:\n  - kind: entity_count\n    limit: 2.5\n",
            "`limit: 2.5` is out of range",
        ),
        (
            "bounds:\n  - kind: section_share\n    section: summary\n    min_entity_tokens: 30\n    limit: 1.5\n",
            "`limit: 1.5` is out of range",
        ),
        (
            "bounds:\n  - kind: section_share\n    section: summary\n    min_entity_tokens: 30\n    lower:\n      - { at_most: 0.2, level: notice }\n    limit: 0.2\n",
            "at or below the lower end",
        ),
    ] {
        fs::write(&note, format!("{pristine}{bounds}")).unwrap();
        let out = run(&ws, &["schema", "validate", "widgets"]);
        let text = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(
            !out.status.success()
                && text.contains("SCHEMA_VALIDATION_FAILED")
                && text.contains("type 'note' bound")
                && text.contains(fault),
            "`{bounds}` refuses naming `{fault}`: {text}"
        );
    }
    // A limit alone, and one at the last step, are well formed.
    fs::write(
        &note,
        format!(
            "{pristine}bounds:\n  - kind: entity_count\n    thresholds:\n      - {{ at_least: 3, level: warn }}\n    limit: 3\n  - kind: entity_tokens\n    limit: 400\n"
        ),
    )
    .unwrap();
    ok(&ws, &["schema", "validate", "widgets"]);
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
    let words = ok(&ws, &["type", "note", "--mem", "kept"]);
    assert!(
        words.contains("- entity_count: warn from 3, limit 3")
            && words.contains("- entity_tokens: limit 400"),
        "the type's words state the limits: {words}"
    );
}

/// The count of a type and of the mem: a create, a batch create, a
/// retype into the type and a create onto a buried id refuse past the
/// limit, a value at the limit is within it, and the exit works.
#[test]
fn the_entity_count_refuses_growth_past_its_limit_on_every_route() {
    let root = TempDir::new().unwrap();
    let ws = workspace(
        root.path(),
        "bounds:\n  - kind: entity_count\n    thresholds:\n      - { at_least: 2, level: notice }\n    limit: 3\n",
        "bounds:\n  - kind: entity_count\n    limit: 1\n",
        "",
    );
    for title in ["A", "B", "C"] {
        create(&ws, "note", title, SHORT);
    }
    // The standing and the limit are read before any write.
    let overview = ok(&ws, &["overview"]);
    assert!(
        overview.contains(
            "**Bound:** entity_count of type note in kept: 3 (notice from 2, limit 3), step notice"
        ),
        "{overview}"
    );
    // create, and its rehearsal with the same envelope.
    let d = refused(&ws, &create_args("note", "D", SHORT), "entity_count");
    assert_eq!(d["scope"]["type"], "note");
    assert_eq!(
        (
            d["limit"].as_u64(),
            d["value_before"].as_u64(),
            d["value_after"].as_u64()
        ),
        (Some(3), Some(3), Some(4))
    );
    assert_eq!(d["exits"], serde_json::json!(["remove_entities"]));
    let mut rehearsal = create_args("note", "D", SHORT);
    rehearsal.push("--dry-run");
    assert_eq!(
        refusal(&ws, &rehearsal),
        refusal(&ws, &create_args("note", "D", SHORT)),
        "the rehearsal answers with the real call's envelope"
    );
    // batch create: judged whole, nothing of it lands.
    let creates = file(
        &ws,
        "creates.json",
        r#"{"creates":[{"mem":"kept","title":"T1","entity_type":"task","sections":{"summary":"One line."},"note":"seed"},{"mem":"kept","title":"D","entity_type":"note","sections":{"summary":"One line."},"note":"seed"}]}"#,
    );
    refused(&ws, &["batch-create", "--from", &creates], "entity_count");
    let mut rehearsal = vec!["batch-create", "--from", creates.as_str(), "--dry-run"];
    exceeded(&refusal(&ws, &rehearsal), "entity_count");
    rehearsal.pop();
    // The other type has room for one; the mem for two more.
    create(&ws, "task", "T1", SHORT);
    let d = refused(&ws, &create_args("task", "T2", SHORT), "entity_count");
    assert_eq!(d["scope"]["type"], "task");
    // retype: a note that becomes a task joins the task count.
    let d = refused(
        &ws,
        &[
            "retype",
            "kept--a",
            "--type",
            "task",
            "--auto-hash",
            "--note",
            "move",
        ],
        "entity_count",
    );
    assert_eq!(d["scope"]["type"], "task");
    exceeded(
        &refusal(
            &ws,
            &[
                "retype",
                "kept--a",
                "--type",
                "task",
                "--auto-hash",
                "--note",
                "move",
                "--dry-run",
            ],
        ),
        "entity_count",
    );
    // The exit the refusal names: remove an entity, and the same write lands.
    ok(&ws, &["delete", "kept--c", "--note", "room"]);
    create(&ws, "note", "D", SHORT);
    // A create onto the buried id would bring the fourth note back.
    let d = refused(&ws, &create_args("note", "C", SHORT), "entity_count");
    assert_eq!(d["value_after"].as_u64(), Some(4));
    ok(&ws, &["delete", "kept--d", "--note", "room"]);
    create(&ws, "note", "C", SHORT);
}

/// The bounds declared for the whole mem refuse as a type's do, and
/// name the mem alone.
#[test]
fn the_mems_own_count_and_total_refuse_growth_past_their_limits() {
    let root = TempDir::new().unwrap();
    let ws = workspace(
        root.path(),
        "",
        "",
        "bounds:\n  - kind: entity_count\n    limit: 2\n",
    );
    create(&ws, "note", "A", SHORT);
    create(&ws, "task", "T", SHORT);
    let d = refused(&ws, &create_args("note", "B", SHORT), "entity_count");
    assert!(
        d["scope"]["type"].is_null(),
        "the mem's bound names no type: {d}"
    );
    assert_eq!(d["exits"], serde_json::json!(["remove_entities"]));
    // A retype moves an entity between types and leaves the mem's count.
    ok(
        &ws,
        &[
            "retype",
            "kept--a",
            "--type",
            "task",
            "--auto-hash",
            "--note",
            "move",
        ],
    );

    let second = TempDir::new().unwrap();
    let ws = workspace(
        second.path(),
        "",
        "",
        "bounds:\n  - kind: total_tokens\n    limit: 40\n",
    );
    create(&ws, "note", "A", SHORT);
    create(&ws, "task", "T", SHORT);
    let d = refused(&ws, &create_args("task", "U", LONG), "total_tokens");
    assert!(d["scope"]["type"].is_null(), "{d}");
    // The exit: shrink or remove, and the same write lands.
    ok(&ws, &["delete", "kept--a", "--note", "room"]);
    ok(&ws, &["delete", "kept--t", "--note", "room"]);
    create(&ws, "task", "U", SHORT);
}

/// The token kinds: the total of a type, the size of one entity, the
/// size of a section and a section's share refuse growth past their
/// limits on create, update and the batch forms; a share is judged only
/// from the declared entity size upward.
#[test]
fn the_token_kinds_refuse_growth_past_their_limits_on_every_route() {
    let root = TempDir::new().unwrap();
    // total_tokens of a type.
    let ws = workspace(
        root.path(),
        "bounds:\n  - kind: total_tokens\n    limit: 40\n",
        "",
        "",
    );
    create(&ws, "note", "A", SHORT);
    create(&ws, "note", "B", SHORT);
    let d = refused(&ws, &create_args("note", "C", LONG), "total_tokens");
    assert_eq!(
        d["exits"],
        serde_json::json!(["remove_entities", "shrink_content"])
    );
    let grow = [
        "update",
        "kept--b",
        "--section",
        LONG,
        "--auto-hash",
        "--note",
        "grow",
    ];
    refused(&ws, &grow, "total_tokens");
    let mut rehearsal = grow.to_vec();
    rehearsal.push("--dry-run");
    assert_eq!(refusal(&ws, &rehearsal), refusal(&ws, &grow));
    let updates = file(
        &ws,
        "updates.json",
        &format!(
            r#"{{"updates":[{{"id":"kept--a","auto_hash":true,"sections":{{"summary":"{}"}},"note":"grow"}}]}}"#,
            LONG.trim_start_matches("summary=")
        ),
    );
    refused(&ws, &["batch-update", "--from", &updates], "total_tokens");
    exceeded(
        &refusal(&ws, &["batch-update", "--from", &updates, "--dry-run"]),
        "total_tokens",
    );
    // A task is of another type and takes no part in the note total.
    create(&ws, "task", "T", LONG);

    // entity_tokens and section_tokens.
    let second = TempDir::new().unwrap();
    let ws = workspace(
        second.path(),
        "bounds:\n  - kind: entity_tokens\n    limit: 30\n",
        "bounds:\n  - kind: section_tokens\n    section: summary\n    limit: 20\n",
        "",
    );
    create(&ws, "note", "A", SHORT);
    let d = refused(&ws, &create_args("note", "B", LONG), "entity_tokens");
    assert_eq!(d["scope"]["entity"], "kept--b");
    assert!(
        d["value_before"].is_null(),
        "a new entity stood at nothing: {d}"
    );
    assert_eq!(
        d["exits"],
        serde_json::json!(["shrink_content", "split_entity"])
    );
    let grow = [
        "update",
        "kept--a",
        "--section",
        LONG,
        "--auto-hash",
        "--note",
        "grow",
    ];
    let d = refused(&ws, &grow, "entity_tokens");
    assert_eq!(d["scope"]["entity"], "kept--a");
    assert!(d["value_before"].as_u64().is_some(), "{d}");
    create(&ws, "task", "T", SHORT);
    let d = refused(
        &ws,
        &[
            "update",
            "kept--t",
            "--section",
            LONG,
            "--auto-hash",
            "--note",
            "grow",
        ],
        "section_tokens",
    );
    assert_eq!(d["scope"]["section"], "summary");
    // The other section is not bounded: the same words land there.
    let details = LONG.replacen("summary=", "details=", 1);
    ok(
        &ws,
        &[
            "update",
            "kept--t",
            "--section",
            &details,
            "--auto-hash",
            "--note",
            "grow",
        ],
    );

    // section_share, from the declared entity size upward.
    let third = TempDir::new().unwrap();
    let ws = workspace(
        third.path(),
        "bounds:\n  - kind: section_share\n    section: summary\n    min_entity_tokens: 30\n    limit: 0.6\n",
        "",
        "",
    );
    // A small entity's share is not read: it is all summary and lands.
    create(&ws, "note", "A", SHORT);
    let d = refused(&ws, &create_args("note", "B", LONG), "section_share");
    assert_eq!(d["scope"]["section"], "summary");
    assert_eq!(
        d["exits"],
        serde_json::json!(["shrink_content", "split_entity"])
    );
    refused(
        &ws,
        &[
            "update",
            "kept--a",
            "--section",
            LONG,
            "--auto-hash",
            "--note",
            "grow",
        ],
        "section_share",
    );
}

/// The edge count: the write that adds the edge refuses and names the
/// entity, at either end, by every verb that adds an edge; removing an
/// edge lets the same write land.
#[test]
fn the_edge_count_refuses_the_write_that_adds_the_edge_at_either_end() {
    let root = TempDir::new().unwrap();
    let ws = workspace(
        root.path(),
        "bounds:\n  - kind: edge_count\n    relationships: [RELATES_TO]\n    direction: out\n    limit: 1\n",
        "bounds:\n  - kind: edge_count\n    relationships: [RELATES_TO]\n    direction: in\n    limit: 1\n",
        "",
    );
    for title in ["A", "B", "C"] {
        create(&ws, "note", title, SHORT);
    }
    create(&ws, "task", "T", SHORT);
    ok(
        &ws,
        &[
            "relate",
            "kept--a",
            "RELATES_TO",
            "kept--b",
            "--note",
            "cite",
        ],
    );
    // relate, at the source.
    let second = [
        "relate",
        "kept--a",
        "RELATES_TO",
        "kept--c",
        "--note",
        "cite",
    ];
    let d = refused(&ws, &second, "edge_count");
    assert_eq!(d["scope"]["entity"], "kept--a");
    assert_eq!(d["scope"]["direction"], "out");
    assert_eq!(
        d["scope"]["relationships"],
        serde_json::json!(["RELATES_TO"])
    );
    assert_eq!(d["exits"], serde_json::json!(["remove_edges"]));
    let mut rehearsal = second.to_vec();
    rehearsal.push("--dry-run");
    assert_eq!(refusal(&ws, &rehearsal), refusal(&ws, &second));
    // batch relate.
    let relates = file(
        &ws,
        "relates.json",
        r#"{"relates":[{"from":"kept--a","rel_type":"RELATES_TO","to":"kept--c","note":"cite"}]}"#,
    );
    refused(&ws, &["batch-relate", "--from", &relates], "edge_count");
    exceeded(
        &refusal(&ws, &["batch-relate", "--from", &relates, "--dry-run"]),
        "edge_count",
    );
    // update with a declared relation.
    refused(
        &ws,
        &[
            "update",
            "kept--a",
            "--declare-relations",
            "RELATES_TO:kept--c",
            "--auto-hash",
            "--note",
            "cite",
        ],
        "edge_count",
    );
    // At the far end: the task takes one incoming edge.
    ok(
        &ws,
        &[
            "relate",
            "kept--b",
            "RELATES_TO",
            "kept--t",
            "--note",
            "cite",
        ],
    );
    let d = refused(
        &ws,
        &[
            "relate",
            "kept--c",
            "RELATES_TO",
            "kept--t",
            "--note",
            "cite",
        ],
        "edge_count",
    );
    assert_eq!(d["scope"]["entity"], "kept--t");
    assert_eq!(d["scope"]["direction"], "in");
    // create with a relation onto the full far end.
    let mut with_edge = create_args("note", "D", SHORT);
    with_edge.extend(["--relation", "RELATES_TO:kept--t"]);
    let d = refused(&ws, &with_edge, "edge_count");
    assert_eq!(d["scope"]["entity"], "kept--t");
    // The exit: remove an edge, and the same relate lands.
    ok(
        &ws,
        &[
            "relate",
            "kept--a",
            "RELATES_TO",
            "kept--b",
            "--remove",
            "--note",
            "room",
        ],
    );
    ok(&ws, &second);
}

/// A mem above a limit (here by a schema switch to lower limits) loads
/// and reads, every surface says so, the strict run fails, and it can be
/// worked on and worked down: only growth is refused.
#[test]
fn a_write_that_does_not_grow_passes_above_the_limit_and_no_read_refuses() {
    let root = TempDir::new().unwrap();
    let ws = workspace(
        root.path(),
        "bounds:\n  - kind: entity_count\n    limit: 10\n  - kind: entity_tokens\n    limit: 400\n",
        "",
        "",
    );
    create(&ws, "note", "A", LONG);
    for title in ["B", "C", "D"] {
        create(&ws, "note", title, SHORT);
    }
    // The switch: the same package one version on, with lower limits.
    package(
        &ws,
        "bounds:\n  - kind: entity_count\n    thresholds:\n      - { at_least: 2, level: warn }\n    limit: 2\n  - kind: entity_tokens\n    limit: 30\n",
        "",
        "",
    );
    let manifest = ws.join("widgets/schema.yaml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, text.replace("version: 0.1.0", "version: 0.2.0")).unwrap();
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "set-schema", "kept", "widgets@0.2.0"]);

    // It loads, and the surfaces report it as over its limit.
    let overview = ok(&ws, &["overview"]);
    assert!(
        overview.contains(
            "**Bound:** entity_count of type note in kept: 4 (warn from 2, limit 2), step over"
        ),
        "{overview}"
    );
    let axis: Value =
        serde_json::from_str(&ok(&ws, &["health", "--include", "bounds", "--json"])).unwrap();
    assert_eq!(axis["bounds"]["counts"]["over"], 2, "{axis}");
    let steps: Vec<&str> = axis["bounds"]["bounds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["step"].as_str().unwrap())
        .collect();
    assert_eq!(
        steps,
        vec!["over", "over"],
        "the count and the long entity: {axis}"
    );
    let health = ok(&ws, &["health", "--include", "bounds"]);
    assert!(
        health.contains("## Bounds (notice 0, warn 0, over 2)"),
        "{health}"
    );
    let read = ok(&ws, &["entity", "kept--a"]);
    assert!(read.contains("limit 30), step over"), "{read}");
    let strict = run(&ws, &["health", "--strict", "--json"]);
    let report = String::from_utf8_lossy(&strict.stdout).to_string();
    assert!(
        !strict.status.success()
            && report.contains("MEM_BOUND_WARN")
            && report.contains("BOUND_WARN"),
        "the strict run fails on a bound over its limit: {report}"
    );

    // No reader refuses or degrades.
    for args in [
        vec!["entity", "kept--a"],
        vec!["entity", "kept--a", "--provenance"],
        vec!["search", "line"],
        vec!["list", "--mem", "kept"],
        vec!["overview"],
        vec!["health"],
        vec!["type", "note", "--mem", "kept"],
        vec!["relations", "kept--a"],
        vec!["context", "kept--a"],
        vec![
            "changes",
            "--mem",
            "kept",
            "--since",
            "4b825dc642cb6eb9a060e54bf8d69288fbee4904",
        ],
    ] {
        ok(&ws, &args);
    }

    // Growth is refused, at the count and on the long entity.
    refused(&ws, &create_args("note", "E", SHORT), "entity_count");
    let longer = format!("{LONG} And one sentence more, so that it grows.");
    refused(
        &ws,
        &[
            "update",
            "kept--a",
            "--section",
            &longer,
            "--auto-hash",
            "--note",
            "grow",
        ],
        "entity_tokens",
    );
    // A write that keeps the value lands: the long entity gets a field.
    ok(
        &ws,
        &[
            "update",
            "kept--a",
            "--metadata",
            "status=archived",
            "--auto-hash",
            "--note",
            "keep",
        ],
    );
    // A write that shrinks lands, though the entity stays above its limit.
    let shorter = LONG.trim_end_matches(" is reached by it.").to_string();
    ok(
        &ws,
        &[
            "update",
            "kept--a",
            "--section",
            &shorter,
            "--auto-hash",
            "--note",
            "shrink",
        ],
    );
    assert!(ok(&ws, &["entity", "kept--a"]).contains("step over"));
    // A delete lands; while the count stays at or above the limit a
    // create is still refused, and below it a create lands.
    ok(&ws, &["delete", "kept--d", "--note", "room"]);
    refused(&ws, &create_args("note", "E", SHORT), "entity_count");
    ok(&ws, &["delete", "kept--c", "--note", "room"]);
    refused(&ws, &create_args("note", "E", SHORT), "entity_count");
    ok(&ws, &["delete", "kept--b", "--note", "room"]);
    create(&ws, "note", "E", SHORT);
}

/// A batch is judged on its net effect: one that shrinks one entity by
/// more than it grows another lands though the total stands above its
/// limit, and one that grows on balance lands nothing.
#[test]
fn a_batch_is_judged_on_its_net_effect_and_lands_whole_or_not_at_all() {
    let root = TempDir::new().unwrap();
    let ws = workspace(
        root.path(),
        "bounds:\n  - kind: total_tokens\n    limit: 400\n",
        "",
        "",
    );
    create(&ws, "note", "A", LONG);
    create(&ws, "note", "B", SHORT);
    package(
        &ws,
        "bounds:\n  - kind: total_tokens\n    limit: 20\n",
        "",
        "",
    );
    let manifest = ws.join("widgets/schema.yaml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, text.replace("version: 0.1.0", "version: 0.2.0")).unwrap();
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "set-schema", "kept", "widgets@0.2.0"]);

    let batch = |a: &str, b: &str| {
        format!(
            r#"{{"updates":[{{"id":"kept--a","auto_hash":true,"sections":{{"summary":"{a}"}},"note":"move"}},{{"id":"kept--b","auto_hash":true,"sections":{{"summary":"{b}"}},"note":"move"}}]}}"#
        )
    };
    // B grows by a few words, A grows as well: refused, and neither moved.
    let grows = file(
        &ws,
        "grows.json",
        &batch(
            &format!("{} And more.", LONG.trim_start_matches("summary=")),
            "One line and a second one.",
        ),
    );
    refused(&ws, &["batch-update", "--from", &grows], "total_tokens");
    // B grows by a few words while A shrinks to one line: the total falls.
    let moves = file(
        &ws,
        "moves.json",
        &batch("One line.", "One line and a second one."),
    );
    ok(&ws, &["batch-update", "--from", &moves]);
    assert!(ok(&ws, &["entity", "kept--b"]).contains("a second one"));
}

/// Eight processes against a mem one below its count limit: exactly one
/// create lands, seven are refused, the count never stands above the
/// limit and nothing is left behind.
#[test]
fn concurrent_writers_at_the_limit_land_exactly_as_many_as_fit() {
    let root = TempDir::new().unwrap();
    let ws = workspace(
        root.path(),
        "bounds:\n  - kind: entity_count\n    limit: 3\n",
        "",
        "",
    );
    create(&ws, "note", "A", SHORT);
    create(&ws, "note", "B", SHORT);
    let gitdir = ws.join("mem-repo/.git");
    let mut tip_count: u64 = String::from_utf8_lossy(
        &Command::new("git")
            .arg("--git-dir")
            .arg(&gitdir)
            .args(["rev-list", "--count", "refs/heads/kept"])
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .parse()
    .unwrap();
    for round in 0..5 {
        let children: Vec<_> = (0..8)
            .map(|i| {
                memstead()
                    .current_dir(&ws)
                    .args([
                        "create",
                        "--mem",
                        "kept",
                        "--type",
                        "note",
                        "--title",
                        &format!("Racer {round} {i}"),
                        "--section",
                        SHORT,
                        "--note",
                        "race",
                        "--json",
                        "--quiet",
                    ])
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped())
                    .spawn()
                    .unwrap()
            })
            .collect();
        let mut landed = 0;
        let mut refusals = 0;
        for child in children {
            let out = child.wait_with_output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string()
                + &String::from_utf8_lossy(&out.stderr);
            if out.status.success() {
                landed += 1;
            } else {
                assert!(
                    text.contains("\"code\":\"BOUND_EXCEEDED\""),
                    "round {round}: a loser is refused at the limit: {text}"
                );
                refusals += 1;
            }
        }
        assert_eq!((landed, refusals), (1, 7), "round {round}");
        // Exactly one commit more on the branch: no loser wrote one.
        let commits = |rev: &str| -> u64 {
            String::from_utf8_lossy(
                &Command::new("git")
                    .arg("--git-dir")
                    .arg(&gitdir)
                    .args(["rev-list", "--count", rev])
                    .output()
                    .unwrap()
                    .stdout,
            )
            .trim()
            .parse()
            .unwrap()
        };
        let now = commits("refs/heads/kept");
        assert_eq!(now, tip_count + 1, "round {round}: one commit landed");
        tip_count = now + 1; // the delete that makes room below
        let roster: Value =
            serde_json::from_str(&ok(&ws, &["list", "--mem", "kept", "--json"])).unwrap();
        let entities = roster["hits"]
            .as_array()
            .unwrap_or_else(|| panic!("{roster}"));
        assert_eq!(
            entities.len(),
            3,
            "round {round}: the count stands at the limit"
        );
        // Nothing left behind: no file in the working area, no lock.
        let status = Command::new("git")
            .arg("--git-dir")
            .arg(&gitdir)
            .args(["fsck", "--unreachable", "--no-reflogs"])
            .output()
            .unwrap();
        // Clean, and no object that nothing reaches: a loser wrote none.
        assert!(
            status.status.success() && status.stderr.is_empty() && status.stdout.is_empty(),
            "round {round}: fsck: {}{}",
            String::from_utf8_lossy(&status.stdout),
            String::from_utf8_lossy(&status.stderr)
        );
        // Nothing left behind: the working area holds no stray entity
        // file, and the mem's write lock is free, which the delete below
        // shows by landing at once (the lock file itself is permanent;
        // what a process holds is the lock on it). The one file a
        // refusal does write is the engine's own log of refusals under
        // `.memstead/state/friction/`, one line each.
        let strays: Vec<_> = walk(&ws)
            .into_iter()
            .filter(|p| !p.starts_with(ws.join("mem-repo")) && !p.starts_with(ws.join(".memstead")))
            .filter(|p| !p.starts_with(ws.join("widgets")))
            .collect();
        assert!(strays.is_empty(), "round {round}: files left: {strays:?}");
        // Make room for the next round: the racer that landed leaves.
        let racer = entities
            .iter()
            .filter_map(|e| e["id"].as_str())
            .find(|id| id.contains("racer"))
            .unwrap()
            .to_string();
        ok(&ws, &["delete", &racer, "--note", "room"]);
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

/// The other workspace shape: a folder mem named `kept` (no history, a
/// delete is final) on the same two-type package.
fn folder_workspace(
    root: &Path,
    type_bounds: &str,
    task_bounds: &str,
    mem_bounds: &str,
) -> PathBuf {
    let ws = root.join("kept");
    let out = memstead()
        .args(["quickstart", "--agent", "claude-code"])
        .arg(&ws)
        .arg("--quiet")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    ok(
        &ws,
        &["delete", "kept--welcome-to-memstead", "--note", "clear"],
    );
    ok(&ws, &["schema", "new", "widgets"]);
    package(&ws, type_bounds, task_bounds, mem_bounds);
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "set-schema", "kept", "widgets@0.1.0"]);
    ws
}

type Shape = fn(&Path, &str, &str, &str) -> PathBuf;

/// For each kind: the refusal names its exits, and taking each lets the
/// same write land. No exit is named that the engine would refuse.
fn every_named_exit_works(shape: Shape) {
    let exits = |d: &Value| -> Vec<String> {
        d["exits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e.as_str().unwrap().to_string())
            .collect()
    };
    let update = |ws: &Path, id: &str, flag: &str, value: &str| {
        ok(
            ws,
            &["update", id, flag, value, "--auto-hash", "--note", "exit"],
        );
    };
    let double = format!(
        "{} {}",
        &LONG["summary=".len()..],
        &LONG["summary=".len()..]
    );

    // entity_count: remove an entity.
    let root = TempDir::new().unwrap();
    let ws = shape(
        root.path(),
        "bounds:\n  - kind: entity_count\n    limit: 2\n",
        "",
        "",
    );
    create(&ws, "note", "A", SHORT);
    create(&ws, "note", "B", SHORT);
    let write = create_args("note", "C", SHORT);
    assert_eq!(
        exits(&refused(&ws, &write, "entity_count")),
        ["remove_entities"]
    );
    ok(&ws, &["delete", "kept--b", "--note", "exit"]);
    ok(&ws, &write);

    // total_tokens: remove an entity, or shrink content.
    for exit in ["remove_entities", "shrink_content"] {
        let root = TempDir::new().unwrap();
        let ws = shape(
            root.path(),
            "bounds:\n  - kind: total_tokens\n    limit: 80\n",
            "",
            "",
        );
        create(&ws, "note", "A", LONG);
        create(&ws, "note", "B", SHORT);
        let write = [
            "update",
            "kept--b",
            "--section",
            LONG,
            "--auto-hash",
            "--note",
            "grow",
        ];
        assert_eq!(
            exits(&refused(&ws, &write, "total_tokens")),
            ["remove_entities", "shrink_content"]
        );
        match exit {
            "remove_entities" => {
                ok(&ws, &["delete", "kept--a", "--note", "exit"]);
            }
            _ => update(&ws, "kept--a", "--section", SHORT),
        }
        ok(&ws, &write);
    }

    // entity_tokens: shrink content, or split the entity.
    for exit in ["shrink_content", "split_entity"] {
        let root = TempDir::new().unwrap();
        let ws = shape(
            root.path(),
            "bounds:\n  - kind: entity_tokens\n    limit: 60\n",
            "",
            "",
        );
        create(&ws, "note", "X", LONG);
        let details = LONG.replacen("summary=", "details=", 1);
        let write = [
            "update",
            "kept--x",
            "--section",
            &details,
            "--auto-hash",
            "--note",
            "grow",
        ];
        assert_eq!(
            exits(&refused(&ws, &write, "entity_tokens")),
            ["shrink_content", "split_entity"]
        );
        if exit == "split_entity" {
            // The part that leaves becomes an entity of its own.
            create(&ws, "note", "Y", LONG);
        }
        update(&ws, "kept--x", "--section", SHORT);
        ok(&ws, &write);
    }
    // Where no further entity fits, the split is not named.
    let root = TempDir::new().unwrap();
    let ws = shape(
        root.path(),
        "bounds:\n  - kind: entity_tokens\n    limit: 60\n  - kind: entity_count\n    limit: 1\n",
        "",
        "",
    );
    create(&ws, "note", "X", LONG);
    let details = LONG.replacen("summary=", "details=", 1);
    let write = [
        "update",
        "kept--x",
        "--section",
        &details,
        "--auto-hash",
        "--note",
        "grow",
    ];
    assert_eq!(
        exits(&refused(&ws, &write, "entity_tokens")),
        ["shrink_content"]
    );
    refused(&ws, &create_args("note", "Y", SHORT), "entity_count");
    update(&ws, "kept--x", "--section", SHORT);
    ok(&ws, &write);

    // section_tokens: shrink the section.
    let root = TempDir::new().unwrap();
    let ws = shape(
        root.path(),
        "bounds:\n  - kind: section_tokens\n    section: summary\n    limit: 50\n",
        "",
        "",
    );
    create(&ws, "note", "X", LONG);
    let more = format!("summary= {}", &LONG["summary=".len()..]);
    let write = [
        "update",
        "kept--x",
        "--append",
        &more,
        "--auto-hash",
        "--note",
        "grow",
    ];
    let named = exits(&refused(&ws, &write, "section_tokens"));
    assert!(named.contains(&"shrink_content".to_string()), "{named:?}");
    update(&ws, "kept--x", "--section", SHORT);
    ok(&ws, &write);

    // section_share: shrink the section.
    let root = TempDir::new().unwrap();
    let ws = shape(
        root.path(),
        "bounds:\n  - kind: section_share\n    section: summary\n    min_entity_tokens: 30\n    limit: 0.72\n",
        "",
        "",
    );
    // Both sections from the start: an entity that is all summary
    // would itself stand above the share.
    let mut both = create_args("note", "X", LONG);
    let details = LONG.replacen("summary=", "details=", 1);
    both.extend(["--section", &details]);
    ok(&ws, &both);
    let more = format!("summary= {double}");
    let write = [
        "update",
        "kept--x",
        "--append",
        &more,
        "--auto-hash",
        "--note",
        "grow",
    ];
    let named = exits(&refused(&ws, &write, "section_share"));
    assert!(named.contains(&"shrink_content".to_string()), "{named:?}");
    update(&ws, "kept--x", "--section", SHORT);
    ok(&ws, &write);

    // edge_count: remove an edge.
    let root = TempDir::new().unwrap();
    let ws = shape(
        root.path(),
        "bounds:\n  - kind: edge_count\n    relationships: [RELATES_TO]\n    direction: out\n    limit: 1\n",
        "",
        "",
    );
    for title in ["A", "B", "C"] {
        create(&ws, "note", title, SHORT);
    }
    ok(
        &ws,
        &[
            "relate",
            "kept--a",
            "RELATES_TO",
            "kept--b",
            "--note",
            "cite",
        ],
    );
    let write = [
        "relate",
        "kept--a",
        "RELATES_TO",
        "kept--c",
        "--note",
        "cite",
    ];
    assert_eq!(exits(&refused(&ws, &write, "edge_count")), ["remove_edges"]);
    ok(
        &ws,
        &[
            "relate",
            "kept--a",
            "RELATES_TO",
            "kept--b",
            "--remove",
            "--note",
            "exit",
        ],
    );
    ok(&ws, &write);
}

#[test]
fn every_named_exit_lets_the_same_write_land_on_a_mem_with_history() {
    every_named_exit_works(workspace);
}

#[test]
fn every_named_exit_lets_the_same_write_land_on_a_folder_mem() {
    every_named_exit_works(folder_workspace);
}

/// The conflict resolution writes an entity that was not on the front:
/// at a count limit it is refused like a create, and lands once room is
/// made. The other side stays resolvable.
#[test]
fn the_conflict_resolution_refuses_at_a_limit_and_lands_after_room_is_made() {
    let root = TempDir::new().unwrap();
    let ws = folder_workspace(
        root.path(),
        "bounds:\n  - kind: entity_count\n    limit: 1\n",
        "",
        "",
    );
    create(&ws, "note", "A", SHORT);
    fs::write(
        ws.join("torn.md"),
        "---\ntype: note\n---\n# Torn\n\n## Summary\n\n<<<<<<< HEAD\nours line\n=======\n\
         theirs line\n>>>>>>> feature\n",
    )
    .unwrap();
    let resolve = [
        "conflicts",
        "resolve",
        "kept--torn",
        "--side",
        "ours",
        "--note",
        "pick",
    ];
    let envelope = refusal(&ws, &resolve);
    let d = exceeded(&envelope, "entity_count");
    assert_eq!(d["exits"], serde_json::json!(["remove_entities"]));
    assert!(
        fs::read_to_string(ws.join("torn.md"))
            .unwrap()
            .contains("<<<<<<<"),
        "the refused resolution left the file in conflict"
    );
    ok(&ws, &["delete", "kept--a", "--note", "room"]);
    ok(&ws, &resolve);
    assert!(ok(&ws, &["entity", "kept--torn"]).contains("ours line"));
}

/// A proposal merge is judged on its net effect in the target: an
/// adopted create that would take the target past its limit refuses the
/// merge whole, and lands once the target has room.
#[test]
fn a_proposal_merge_past_a_limit_is_refused_whole_and_lands_after_room_is_made() {
    let root = TempDir::new().unwrap();
    let ws = workspace(
        root.path(),
        "bounds:\n  - kind: entity_count\n    limit: 2\n",
        "",
        "",
    );
    create(&ws, "note", "A", SHORT);
    ok(
        &ws,
        &["mem", "fork", "kept", "kept-fork", "--operator-mode"],
    );
    ok(
        &ws,
        &[
            "create",
            "--mem",
            "kept-fork",
            "--type",
            "note",
            "--title",
            "Eta",
            "--section",
            SHORT,
            "--identity",
            "proposer-p1",
            "--role",
            "author",
        ],
    );
    // The target fills up after the fork was taken.
    create(&ws, "note", "B", SHORT);
    let brief = |name: &str| -> String {
        let path = ws.join(name);
        ok(
            &ws,
            &[
                "proposal",
                "brief",
                "kept-fork",
                "--out",
                path.to_str().unwrap(),
            ],
        );
        let mut brief: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        brief["description"] = Value::String("One entity more.".into());
        brief["dispositions"]["eta"]["disposition"] = Value::String("adopt".into());
        brief["dispositions"]["eta"]["reason"] = Value::String("adopted as proposed".into());
        fs::write(&path, serde_json::to_string_pretty(&brief).unwrap()).unwrap();
        path.to_str().unwrap().to_string()
    };
    let first = brief("brief-1.json");
    let merge = |file: &str| -> Vec<String> {
        [
            "proposal",
            "merge",
            "kept-fork",
            "--dispositions",
            file,
            "--identity",
            "owner-o1",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    };
    let args = merge(&first);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let d = refused(&ws, &args, "entity_count");
    assert_eq!(d["value_after"].as_u64(), Some(3));
    assert_eq!(d["exits"], serde_json::json!(["remove_entities"]));
    // Room in the target, a brief of the state as it stands, and it lands.
    ok(&ws, &["delete", "kept--b", "--note", "room"]);
    let second = brief("brief-2.json");
    let args = merge(&second);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    ok(&ws, &args);
    assert!(ok(&ws, &["entity", "kept--eta"]).contains("One line."));
}

/// One branch under two names: a token figure counts the ids a mount
/// renders under its own name, so the same entity reads smaller under a
/// shorter name. A write through either name is judged under both, and
/// the limit holds for the mem whichever name addresses it.
#[test]
fn a_write_through_a_second_mount_name_is_judged_under_every_name_of_the_branch() {
    let root = TempDir::new().unwrap();
    let ws = root.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    ok(&ws, &["mem-repo", "init", "."]);
    ok(&ws, &["workspace", "allow-create", "--schema", "*", "*"]);
    ok(&ws, &["schema", "new", "widgets"]);
    let note = ws.join("widgets/types/note.yaml");
    let base = fs::read_to_string(&note).unwrap();
    fs::write(
        &note,
        format!("{base}bounds:\n  - kind: entity_tokens\n    limit: 50\n"),
    )
    .unwrap();
    ok(&ws, &["schema", "install", "widgets"]);
    let long = "a-mem-with-a-rather-long-name";
    ok(&ws, &["mem", "init", long, "--schema", "widgets@0.1.0"]);
    for title in ["X", "W", "V", "U"] {
        ok(
            &ws,
            &[
                "create",
                "--mem",
                long,
                "--type",
                "note",
                "--title",
                title,
                "--section",
                SHORT,
                "--note",
                "seed",
            ],
        );
    }
    ok(
        &ws,
        &[
            "mem",
            "mount",
            "q",
            "--branch",
            long,
            "--capability",
            "write",
            "--operator-mode",
        ],
    );
    let id = |mem: &str, slug: &str| format!("{mem}--{slug}");
    let tokens = |entity: &str| -> u64 {
        ok(&ws, &["entity", entity])
            .lines()
            .find_map(|l| l.strip_prefix("_tokens: "))
            .unwrap()
            .parse()
            .unwrap()
    };
    // Edges through the short name until the long name's figure is one
    // edge short of the limit.
    let mut landed = 0;
    for target in ["w", "v", "u"] {
        let out = run(
            &ws,
            &[
                "relate",
                &id("q", "x"),
                "RELATES_TO",
                &id("q", target),
                "--note",
                "cite",
                "--json",
            ],
        );
        if out.status.success() {
            landed += 1;
            continue;
        }
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        let envelope: Value =
            serde_json::from_str(text.trim()).unwrap_or_else(|e| panic!("{e}: {text}"));
        assert_eq!(envelope["code"], "BOUND_EXCEEDED", "{envelope}");
        assert_eq!(
            envelope["details"]["scope"]["mem"], long,
            "the refusal names the name under which the limit would be passed: {envelope}"
        );
        assert_eq!(
            envelope["details"]["scope"]["entity"],
            id(long, "x"),
            "{envelope}"
        );
    }
    assert!(
        (1..3).contains(&landed),
        "some edge lands and a later one is refused through the short name ({landed} landed)"
    );
    assert!(
        tokens(&id(long, "x")) <= 50,
        "the mem stands within its limit under its own name"
    );
    assert!(
        tokens(&id("q", "x")) < tokens(&id(long, "x")),
        "the short name reads smaller"
    );
}

/// A refusal names only exits the engine would itself take: no split
/// where a second entity of that size would pass a token total, and no
/// removal of an edge that a blocking `required_outgoing` holds in place.
fn only_exits_the_engine_would_take(shape: Shape) {
    // The split under a token total that is nearly full.
    let root = TempDir::new().unwrap();
    let ws = shape(
        root.path(),
        "bounds:\n  - kind: entity_tokens\n    limit: 60\n  - kind: total_tokens\n    limit: 90\n",
        "",
        "",
    );
    create(&ws, "note", "X", LONG);
    let details = LONG.replacen("summary=", "details=", 1);
    let grow = [
        "update",
        "kept--x",
        "--section",
        &details,
        "--auto-hash",
        "--note",
        "grow",
    ];
    let d = refused(&ws, &grow, "entity_tokens");
    assert_eq!(
        d["exits"],
        serde_json::json!(["shrink_content"]),
        "a second entity of that size would pass the total: {d}"
    );
    // With room for a second entity of that size the split is named.
    let root = TempDir::new().unwrap();
    let ws = shape(
        root.path(),
        "bounds:\n  - kind: entity_tokens\n    limit: 60\n  - kind: total_tokens\n    limit: 400\n",
        "",
        "",
    );
    create(&ws, "note", "X", LONG);
    let d = refused(&ws, &grow, "entity_tokens");
    assert_eq!(
        d["exits"],
        serde_json::json!(["shrink_content", "split_entity"]),
        "{d}"
    );

    // An edge that the schema requires and limits at once.
    let root = TempDir::new().unwrap();
    let ws = shape(
        root.path(),
        "required_outgoing:\n  - relationships: [RELATES_TO]\n    cardinality: at_least_one\n    severity: block\nbounds:\n  - kind: edge_count\n    relationships: [RELATES_TO]\n    direction: out\n    limit: 1\n",
        "",
        "",
    );
    for title in ["A", "B"] {
        create(&ws, "task", title, SHORT);
    }
    let mut n = create_args("note", "N", SHORT);
    n.extend(["--relation", "RELATES_TO:kept--a"]);
    ok(&ws, &n);
    let second = [
        "relate",
        "kept--n",
        "RELATES_TO",
        "kept--b",
        "--note",
        "move",
    ];
    let envelope = refusal(&ws, &second);
    assert_eq!(envelope["code"], "BOUND_EXCEEDED", "{envelope}");
    assert_eq!(
        envelope["details"]["exits"],
        serde_json::json!([]),
        "the one edge cannot leave, so its removal is not named: {envelope}"
    );
    assert!(
        envelope["message"]
            .as_str()
            .unwrap()
            .contains("none by a single relate"),
        "{envelope}"
    );
    // The removal is indeed refused, for its own reason.
    let removal = refusal(
        &ws,
        &[
            "relate",
            "kept--n",
            "RELATES_TO",
            "kept--a",
            "--remove",
            "--note",
            "exit",
        ],
    );
    assert_eq!(removal["code"], "MISSING_REQUIRED_OUTGOING", "{removal}");
}

#[test]
fn a_refusal_names_only_exits_the_engine_would_take_on_a_mem_with_history() {
    only_exits_the_engine_would_take(workspace);
    // One relate list that adds the other edge and removes this one
    // moves it: the list is judged on its end state (both orders and
    // both workspace shapes in `relate_list.rs`).
    let root = TempDir::new().unwrap();
    let ws = workspace(
        root.path(),
        "required_outgoing:\n  - relationships: [RELATES_TO]\n    cardinality: at_least_one\n    severity: block\nbounds:\n  - kind: edge_count\n    relationships: [RELATES_TO]\n    direction: out\n    limit: 1\n",
        "",
        "",
    );
    for title in ["A", "B"] {
        create(&ws, "task", title, SHORT);
    }
    let mut n = create_args("note", "N", SHORT);
    n.extend(["--relation", "RELATES_TO:kept--a"]);
    ok(&ws, &n);
    let moves = file(
        &ws,
        "moves.json",
        r#"{"relates":[{"from":"kept--n","rel_type":"RELATES_TO","to":"kept--b","note":"move"},{"from":"kept--n","rel_type":"RELATES_TO","to":"kept--a","remove":true,"note":"move"}]}"#,
    );
    ok(&ws, &["batch-relate", "--from", &moves]);
    let read = ok(&ws, &["entity", "kept--n"]);
    assert!(
        read.contains("[[kept--b]]") && !read.contains("[[kept--a]]"),
        "{read}"
    );
}

#[test]
fn a_refusal_names_only_exits_the_engine_would_take_on_a_folder_mem() {
    only_exits_the_engine_would_take(folder_workspace);
}

/// The standing is read before the write: an entity read shows every
/// bound of the entity that declares a limit, also below the first step
/// and where the bound declares no step at all.
#[test]
fn an_entity_read_shows_every_bound_with_a_limit_whatever_its_step() {
    let root = TempDir::new().unwrap();
    let ws = workspace(
        root.path(),
        "bounds:\n  - kind: entity_tokens\n    thresholds:\n      - { at_least: 40, level: notice }\n    limit: 60\n  - kind: edge_count\n    relationships: [RELATES_TO]\n    direction: out\n    limit: 1\n  - kind: section_tokens\n    section: summary\n    thresholds:\n      - { at_least: 30, level: notice }\n",
        "",
        "",
    );
    create(&ws, "note", "A", SHORT);
    let text = ok(&ws, &["entity", "kept--a"]);
    assert!(
        text.contains("Bounds at notice or above, and bounds with a limit:")
            && text.contains("entity_tokens on kept--a:")
            && text.contains("(notice from 40, limit 60), step none")
            && text.contains("edge_count of RELATES_TO out on kept--a: 0 (limit 1), step none"),
        "{text}"
    );
    assert!(
        !text.contains("section_tokens"),
        "a bound without a limit is shown from notice on: {text}"
    );
    let envelope: Value = serde_json::from_str(&ok(&ws, &["entity", "kept--a", "--json"])).unwrap();
    let kinds: Vec<&str> = envelope["_bounds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["entity_tokens", "edge_count"], "{envelope}");
    // The health axis lists what stands at notice or above, as before.
    let axis: Value =
        serde_json::from_str(&ok(&ws, &["health", "--include", "bounds", "--json"])).unwrap();
    assert_eq!(axis["bounds"]["bounds"], serde_json::json!([]), "{axis}");
}

/// The exits hold under every name of the branch as the judgement does:
/// a split is not named where the other mount name's token total has no
/// room for it, whichever name the write addresses.
#[test]
fn a_split_is_named_only_with_room_under_every_mount_name_of_the_branch() {
    let root = TempDir::new().unwrap();
    let ws = workspace(
        root.path(),
        "bounds:\n  - kind: entity_tokens\n    limit: 60\n  - kind: total_tokens\n    limit: 4000\n",
        "",
        "",
    );
    create(&ws, "note", "X", LONG);
    create(&ws, "note", "F", SHORT);
    for n in 1..=6 {
        let title = format!("T{n}");
        let mut args = create_args("note", &title, SHORT);
        args.extend(["--relation", "RELATES_TO:kept--f"]);
        ok(&ws, &args);
        let from = format!("kept--t{n}");
        ok(
            &ws,
            &["relate", "kept--f", "RELATES_TO", &from, "--note", "cite"],
        );
    }
    let long = "kept-under-a-second-and-much-longer-mount-name-than-its-first-one";
    ok(
        &ws,
        &[
            "mem",
            "mount",
            long,
            "--branch",
            "kept",
            "--capability",
            "write",
            "--operator-mode",
        ],
    );
    // The totals under the two names, and a limit between what a second
    // entity of X's size would need under each.
    let total = |mem: &str| -> u64 {
        let line = ok(&ws, &["overview", "--mem", mem]);
        let line = line
            .lines()
            .find(|l| l.contains("total_tokens of type note in"))
            .unwrap_or_else(|| panic!("{line}"))
            .to_string();
        line.split(": ")
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let (short_total, long_total) = (total("kept"), total(long));
    assert!(
        long_total > short_total + 100,
        "the long name reads larger ({short_total} / {long_total})"
    );
    // X after the refused write is about twice its size: a limit that
    // leaves the long name room for the write alone and no more.
    let limit = long_total + 50;
    package(
        &ws,
        &format!(
            "bounds:\n  - kind: entity_tokens\n    limit: 60\n  - kind: total_tokens\n    limit: {limit}\n"
        ),
        "",
        "",
    );
    let manifest = ws.join("widgets/schema.yaml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, text.replace("version: 0.1.0", "version: 0.2.0")).unwrap();
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "set-schema", "kept", "widgets@0.2.0"]);
    let details = LONG.replacen("summary=", "details=", 1);
    for (mem, x) in [
        ("kept", "kept--x".to_string()),
        (long, format!("{long}--x")),
    ] {
        let grow = [
            "update",
            x.as_str(),
            "--section",
            &details,
            "--auto-hash",
            "--note",
            "grow",
        ];
        let envelope = refusal(&ws, &grow);
        assert_eq!(envelope["code"], "BOUND_EXCEEDED", "{envelope}");
        assert_eq!(envelope["details"]["kind"], "entity_tokens", "{envelope}");
        assert_eq!(
            envelope["details"]["exits"],
            serde_json::json!(["shrink_content"]),
            "through `{mem}`: the long name has no room for a second entity: {envelope}"
        );
    }
}

/// `remove_entities` is named where an entity the bound counts can leave
/// by a write of its own. Where every one is cited and the burial
/// policy holds a cited entity, the refusal names no exit and says what
/// opens one.
fn the_removal_of_entities_is_named_only_where_one_can_leave(shape: Shape) {
    let root = TempDir::new().unwrap();
    let ws = shape(root.path(), "", "", "");
    // The default burial policy: a cited entity does not leave.
    let note = ws.join("widgets/types/note.yaml");
    let text = fs::read_to_string(&note).unwrap();
    fs::write(
        &note,
        format!(
            "{}bounds:\n  - kind: entity_count\n    limit: 2\n",
            text.replace("burial:\n  cited: allow\n", "")
        ),
    )
    .unwrap();
    let manifest = ws.join("widgets/schema.yaml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, text.replace("version: 0.1.0", "version: 0.2.0")).unwrap();
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "set-schema", "kept", "widgets@0.2.0"]);
    create(&ws, "note", "A", SHORT);
    let mut b = create_args("note", "B", SHORT);
    b.extend(["--relation", "RELATES_TO:kept--a"]);
    ok(&ws, &b);
    ok(
        &ws,
        &[
            "relate",
            "kept--a",
            "RELATES_TO",
            "kept--b",
            "--note",
            "cite",
        ],
    );
    let write = create_args("note", "C", SHORT);
    let envelope = refusal(&ws, &write);
    assert_eq!(envelope["code"], "BOUND_EXCEEDED", "{envelope}");
    assert_eq!(
        envelope["details"]["exits"],
        serde_json::json!([]),
        "both notes are cited and neither can leave: {envelope}"
    );
    assert!(
        envelope["message"]
            .as_str()
            .unwrap()
            .contains("remove a citation first"),
        "{envelope}"
    );
    assert_eq!(
        refusal(&ws, &["delete", "kept--a", "--note", "room"])["code"],
        "HAS_INCOMING_REFS"
    );
    // One citation less and an entity can leave: the exit is named, and
    // taking it lets the same write land.
    ok(
        &ws,
        &[
            "relate",
            "kept--b",
            "RELATES_TO",
            "kept--a",
            "--remove",
            "--note",
            "uncite",
        ],
    );
    assert_eq!(
        refusal(&ws, &write)["details"]["exits"],
        serde_json::json!(["remove_entities"])
    );
    ok(
        &ws,
        &[
            "relate",
            "kept--a",
            "RELATES_TO",
            "kept--b",
            "--remove",
            "--note",
            "uncite",
        ],
    );
    ok(&ws, &["delete", "kept--a", "--note", "room"]);
    ok(&ws, &write);
}

#[test]
fn the_removal_of_entities_is_named_only_where_one_can_leave_on_a_mem_with_history() {
    the_removal_of_entities_is_named_only_where_one_can_leave(workspace);
}

#[test]
fn the_removal_of_entities_is_named_only_where_one_can_leave_on_a_folder_mem() {
    the_removal_of_entities_is_named_only_where_one_can_leave(folder_workspace);
}

/// A batch that writes through two names of one branch is refused
/// whole before anything is planned: it would commit the branch twice,
/// land in part, and the part that landed could pass a limit. The same
/// batch through one name is judged as every batch is.
#[test]
fn a_batch_through_two_names_of_one_branch_is_refused_whole() {
    let root = TempDir::new().unwrap();
    let ws = workspace(
        root.path(),
        "bounds:\n  - kind: entity_tokens\n    limit: 60\n",
        "",
        "",
    );
    let mut x = create_args("note", "X", LONG);
    x.extend(["--relation", "RELATES_TO:kept--y"]);
    create(&ws, "note", "Y", SHORT);
    create(&ws, "note", "Z", SHORT);
    ok(&ws, &x);
    ok(
        &ws,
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
    let big = &LONG["summary=".len()..];
    let batches = [
        (
            "batch-update",
            format!(
                r#"{{"updates":[{{"id":"kept--x","auto_hash":true,"append_sections":{{"details":" {big}"}},"note":"big"}},{{"id":"twin--x","auto_hash":true,"append_sections":{{"details":" More."}},"note":"small"}}]}}"#
            ),
        ),
        (
            "batch-relate",
            r#"{"relates":[{"from":"kept--x","rel_type":"RELATES_TO","to":"kept--z","note":"add"},{"from":"twin--x","rel_type":"RELATES_TO","to":"twin--y","remove":true,"note":"cut"}]}"#.to_string(),
        ),
        (
            "batch-create",
            format!(
                r#"{{"creates":[{{"mem":"kept","title":"Fresh","entity_type":"note","sections":{{"summary":"{big} {big}"}},"note":"big"}},{{"mem":"twin","title":"Fresh","entity_type":"note","sections":{{"summary":"One line."}},"note":"small"}}]}}"#
            ),
        ),
    ];
    for (verb, body) in batches {
        let path = file(&ws, "batch.json", &body);
        for rehearsal in [true, false] {
            let before = state(&ws);
            let mut args = vec![verb, "--from", path.as_str()];
            if rehearsal {
                args.push("--dry-run");
            }
            let envelope = refusal(&ws, &args);
            assert_eq!(envelope["code"], "INVALID_INPUT", "{verb}: {envelope}");
            assert!(
                envelope["message"]
                    .as_str()
                    .unwrap()
                    .contains("two names this workspace mounts one branch under"),
                "{verb}: {envelope}"
            );
            assert_eq!(before, state(&ws), "{verb} lands nothing");
        }
    }
    // Through one name the big entry is refused at the limit, and the
    // small one alone lands.
    let big_one = file(
        &ws,
        "one.json",
        &format!(
            r#"{{"updates":[{{"id":"twin--x","auto_hash":true,"append_sections":{{"details":" {big}"}},"note":"big"}}]}}"#
        ),
    );
    refused_under(
        &ws,
        &["batch-update", "--from", &big_one],
        "entity_tokens",
        "twin",
    );
    let small = file(
        &ws,
        "small.json",
        r#"{"updates":[{"id":"twin--x","auto_hash":true,"append_sections":{"details":" More."},"note":"small"}]}"#,
    );
    ok(&ws, &["batch-update", "--from", &small]);
}

/// A refusal at a limit that names `mem` (or another name of its
/// branch) in its scope, with nothing landed.
fn refused_under(ws: &Path, args: &[&str], kind: &str, mem: &str) {
    let before = state(ws);
    let envelope = refusal(ws, args);
    assert_eq!(envelope["code"], "BOUND_EXCEEDED", "{envelope}");
    assert_eq!(envelope["details"]["kind"], kind, "{envelope}");
    let named = envelope["details"]["scope"]["mem"].as_str().unwrap();
    assert!(named == mem || named == "kept", "{envelope}");
    assert_eq!(before, state(ws), "a refused write lands nothing");
}

/// The entity a refused write itself writes is not one that can leave
/// for it: where it is the only uncited one, a token total names the
/// shrinking of content alone.
fn the_writes_own_target_is_not_an_entity_that_can_leave(shape: Shape) {
    let root = TempDir::new().unwrap();
    let ws = shape(root.path(), "", "", "");
    let note = ws.join("widgets/types/note.yaml");
    let text = fs::read_to_string(&note).unwrap();
    fs::write(
        &note,
        format!(
            "{}bounds:\n  - kind: total_tokens\n    limit: 70\n",
            text.replace("burial:\n  cited: allow\n", "")
        ),
    )
    .unwrap();
    let manifest = ws.join("widgets/schema.yaml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, text.replace("version: 0.1.0", "version: 0.2.0")).unwrap();
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "set-schema", "kept", "widgets@0.2.0"]);
    create(&ws, "note", "A", SHORT);
    let mut b = create_args("note", "B", SHORT);
    b.extend(["--relation", "RELATES_TO:kept--a"]);
    ok(&ws, &b);
    ok(
        &ws,
        &[
            "relate",
            "kept--a",
            "RELATES_TO",
            "kept--b",
            "--note",
            "cite",
        ],
    );
    create(&ws, "note", "C", SHORT);
    let grow = [
        "update",
        "kept--c",
        "--section",
        LONG,
        "--auto-hash",
        "--note",
        "grow",
    ];
    let d = refused(&ws, &grow, "total_tokens");
    assert_eq!(
        d["exits"],
        serde_json::json!(["shrink_content"]),
        "A and B are cited, and C is the write's own target: {d}"
    );
    // An uncited entity beside them can leave, and the exit is named.
    create(&ws, "note", "D", SHORT);
    let d = refused(&ws, &grow, "total_tokens");
    assert_eq!(
        d["exits"],
        serde_json::json!(["remove_entities", "shrink_content"]),
        "{d}"
    );
}

#[test]
fn the_writes_own_target_is_not_an_entity_that_can_leave_on_a_mem_with_history() {
    the_writes_own_target_is_not_an_entity_that_can_leave(workspace);
}

#[test]
fn the_writes_own_target_is_not_an_entity_that_can_leave_on_a_folder_mem() {
    the_writes_own_target_is_not_an_entity_that_can_leave(folder_workspace);
}

/// A write that would pass two limits is told of both. The refusal's
/// own details name the first, the bound over the mem; `also` names the
/// entity's own with its ways out, and the message says that there is
/// one more. A writer who made room for the first alone would send the
/// write again and be refused for the second, which no removal helps.
/// A write that passes one limit carries no `also`.
#[test]
fn a_write_that_passes_two_limits_is_told_of_both() {
    let root = TempDir::new().unwrap();
    let ws = workspace(
        root.path(),
        "bounds:\n  - kind: entity_tokens\n    limit: 40\n",
        "",
        "bounds:\n  - kind: entity_count\n    limit: 2\n",
    );
    create(&ws, "note", "One", SHORT);
    create(&ws, "note", "Two", SHORT);

    // A third note, and a long one: over the count and over its size.
    let envelope = refusal(&ws, &create_args("note", "Three", LONG));
    let details = exceeded(&envelope, "entity_count");
    assert_eq!(details["exits"], serde_json::json!(["remove_entities"]));
    let also = details["also"]
        .as_array()
        .unwrap_or_else(|| panic!("no `also`: {envelope}"));
    assert_eq!(also.len(), 1, "{envelope}");
    assert_eq!(also[0]["kind"], "entity_tokens", "{envelope}");
    assert_eq!(also[0]["scope"]["entity"], "kept--three", "{envelope}");
    assert_eq!(also[0]["limit"], 40, "{envelope}");
    assert!(also[0]["value_before"].is_null(), "{envelope}");
    assert!(also[0]["value_after"].as_u64().unwrap() > 40, "{envelope}");
    // No removal makes the entity smaller, and with the count at its
    // limit a second entity does not fit either: shrinking is the way.
    assert_eq!(also[0]["exits"], serde_json::json!(["shrink_content"]));
    let message = envelope["message"].as_str().unwrap();
    assert!(
        message.contains(
            "The write would pass one limit more as well (entity_tokens on kept--three): \
             `details.also` lists each with its own ways out, so read them together before \
             making room"
        ),
        "{message}"
    );

    // One limit in the way: the refusal is what it was, with no `also`.
    let envelope = refusal(&ws, &create_args("note", "Three", SHORT));
    let details = exceeded(&envelope, "entity_count");
    assert!(details.get("also").is_none(), "{envelope}");
    assert!(
        !envelope["message"].as_str().unwrap().contains("as well"),
        "{envelope}"
    );
    // The rehearsal says the same as the real call.
    let mut dry = create_args("note", "Three", LONG);
    dry.push("--dry-run");
    let rehearsed = refusal(&ws, &dry);
    assert_eq!(rehearsed["details"]["also"][0]["kind"], "entity_tokens");
}
