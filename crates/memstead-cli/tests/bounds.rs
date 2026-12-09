//! Declared bounds: a schema says how large the front of a mem may
//! grow, per type and for the whole mem, and the engine measures it.

use std::fs;
use std::path::Path;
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

/// A workspace with the scaffolded package `widgets`, not yet installed.
fn scaffold(root: &Path) -> std::path::PathBuf {
    let ws = root.join("ws");
    fs::create_dir_all(&ws).unwrap();
    ok(&ws, &["mem-repo", "init", "."]);
    ok(&ws, &["workspace", "allow-create", "--schema", "*", "*"]);
    ok(&ws, &["schema", "new", "widgets"]);
    ws
}

fn append(path: &Path, text: &str) {
    let mut body = fs::read_to_string(path).unwrap();
    body.push_str(text);
    fs::write(path, body).unwrap();
}

/// One bound of each kind on the scaffold's type.
const TYPE_BOUNDS: &str = "bounds:
  - kind: entity_count
    thresholds:
      - { at_least: 3, level: notice }
      - { at_least: 5, level: warn }
  - kind: total_tokens
    thresholds:
      - { at_least: 100, level: notice }
      - { at_least: 200, level: warn }
  - kind: entity_tokens
    thresholds:
      - { at_least: 60, level: notice }
      - { at_least: 120, level: warn }
  - kind: section_tokens
    section: summary
    thresholds:
      - { at_least: 40, level: notice }
      - { at_least: 80, level: warn }
  - kind: section_share
    section: summary
    min_entity_tokens: 30
    thresholds:
      - { at_least: 0.8, level: notice }
      - { at_least: 0.9, level: warn }
    lower:
      - { at_most: 0.2, level: notice }
      - { at_most: 0.1, level: warn }
  - kind: edge_count
    relationships: [RELATES_TO]
    direction: out
    thresholds:
      - { at_least: 2, level: notice }
      - { at_least: 4, level: warn }
";

/// The two kinds a schema may declare for the whole mem.
const MEM_BOUNDS: &str = "bounds:
  - kind: entity_count
    thresholds:
      - { at_least: 4, level: notice }
      - { at_least: 8, level: warn }
  - kind: total_tokens
    thresholds:
      - { at_least: 150, level: notice }
";

#[test]
fn a_schema_that_declares_each_kind_validates_and_installs() {
    let root = TempDir::new().unwrap();
    let ws = scaffold(root.path());
    append(&ws.join("widgets/types/note.yaml"), TYPE_BOUNDS);
    append(&ws.join("widgets/schema.yaml"), MEM_BOUNDS);
    ok(&ws, &["schema", "validate", "widgets"]);
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
}

/// The closed list of malformations: each refuses at `schema validate`
/// and at install, naming the declaration and the fault, and no mem can
/// be created on the schema.
#[test]
fn a_malformed_bound_declaration_refuses_at_load() {
    let on_type = |text: &'static str| (true, text);
    let on_mem = |text: &'static str| (false, text);
    for ((on_the_type, declaration), names) in [
        (
            on_type(
                "bounds:\n  - kind: entity_count\n    thresholds:\n      - { at_least: 5, level: notice }\n      - { at_least: 3, level: warn }\n",
            ),
            vec!["type 'note' bound `entity_count`", "must ascend"],
        ),
        (
            on_type(
                "bounds:\n  - kind: entity_count\n    thresholds:\n      - { at_least: 3, level: warn }\n      - { at_least: 5, level: notice }\n",
            ),
            vec!["bound `entity_count`", "must ascend"],
        ),
        (
            on_type(
                "bounds:\n  - kind: section_tokens\n    section: nowhere\n    thresholds:\n      - { at_least: 5, level: notice }\n",
            ),
            vec![
                "bound `section_tokens`",
                "section `nowhere` is not declared",
                "summary",
            ],
        ),
        (
            on_type(
                "bounds:\n  - kind: edge_count\n    relationships: [NOT_THERE]\n    direction: out\n    thresholds:\n      - { at_least: 2, level: notice }\n",
            ),
            vec![
                "bound `edge_count`",
                "relationship `NOT_THERE`",
                "vocabulary",
            ],
        ),
        (
            on_type(
                "bounds:\n  - kind: section_share\n    section: summary\n    min_entity_tokens: 30\n    thresholds:\n      - { at_least: 1.5, level: notice }\n",
            ),
            vec!["bound `section_share`", "1.5", "between 0 and 1"],
        ),
        (
            on_type(
                "bounds:\n  - kind: section_share\n    section: summary\n    min_entity_tokens: 30\n    thresholds:\n      - { at_least: 0.5, level: notice }\n    lower:\n      - { at_most: 0.6, level: notice }\n",
            ),
            vec!["bound `section_share`", "lower end", "upper end"],
        ),
        (
            on_type(
                "bounds:\n  - kind: weight\n    thresholds:\n      - { at_least: 5, level: notice }\n",
            ),
            vec![
                "bound `weight`",
                "unknown kind",
                "entity_count",
                "edge_count",
            ],
        ),
        (
            on_type(
                "bounds:\n  - kind: section_share\n    section: summary\n    thresholds:\n      - { at_least: 0.5, level: notice }\n",
            ),
            vec!["bound `section_share`", "min_entity_tokens"],
        ),
        // The same care for the whole mem's bounds.
        (
            on_mem(
                "bounds:\n  - kind: entity_tokens\n    thresholds:\n      - { at_least: 5, level: notice }\n",
            ),
            vec!["the mem's bound `entity_tokens`", "declared on a type"],
        ),
        (
            on_mem(
                "bounds:\n  - kind: total_tokens\n    thresholds:\n      - { at_least: 9, level: notice }\n      - { at_least: 9, level: warn }\n",
            ),
            vec!["the mem's bound `total_tokens`", "must ascend"],
        ),
    ] {
        let root = TempDir::new().unwrap();
        let ws = scaffold(root.path());
        let file = if on_the_type {
            ws.join("widgets/types/note.yaml")
        } else {
            ws.join("widgets/schema.yaml")
        };
        append(&file, declaration);
        for verb in ["validate", "install"] {
            let out = run(&ws, &["schema", verb, "widgets"]);
            let printed = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stderr),
                String::from_utf8_lossy(&out.stdout)
            );
            assert!(!out.status.success(), "`{declaration}` must not {verb}");
            for name in &names {
                assert!(
                    printed.contains(name),
                    "`schema {verb}` names `{name}` for `{declaration}`: {printed}"
                );
            }
        }
        let out = run(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
        assert!(
            !out.status.success(),
            "no mem is created on the schema with `{declaration}`"
        );
    }
}

fn json(ws: &Path, args: &[&str]) -> Value {
    let mut all = args.to_vec();
    all.push("--json");
    let out = ok(ws, &all);
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"))
}

/// The `BOUND_APPROACHING` warnings of a reply, as `(kind, step, value)`.
fn approaching(reply: &Value) -> Vec<(String, String, String)> {
    reply["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|w| w["code"] == "BOUND_APPROACHING")
        .map(|w| {
            let d = &w["details"];
            for key in ["kind", "scope", "value", "thresholds", "step"] {
                assert!(!d[key].is_null(), "the warning names `{key}`: {w}");
            }
            (
                d["kind"].as_str().unwrap().to_string(),
                d["step"].as_str().unwrap().to_string(),
                d["value"].to_string(),
            )
        })
        .collect()
}

/// A mem on a schema whose one type bounds its count (notice from 2,
/// warn from 4), the size of one entity (notice from 40 tokens) and its
/// outgoing `RELATES_TO` edges (notice from 1).
fn small_bounds(root: &Path) -> std::path::PathBuf {
    let ws = scaffold(root);
    append(
        &ws.join("widgets/types/note.yaml"),
        "bounds:
  - kind: entity_count
    thresholds:
      - { at_least: 2, level: notice }
      - { at_least: 4, level: warn }
  - kind: entity_tokens
    thresholds:
      - { at_least: 40, level: notice }
  - kind: edge_count
    relationships: [RELATES_TO]
    direction: out
    thresholds:
      - { at_least: 1, level: notice }
",
    );
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
    ws
}

fn create(ws: &Path, title: &str) -> Value {
    json(
        ws,
        &[
            "create",
            "--mem",
            "kept",
            "--type",
            "note",
            "--title",
            title,
            "--section",
            "summary=One line.",
            "--note",
            "seed",
        ],
    )
}

const LONG: &str = "summary=A line that says a good deal more than the first one did, so that \
the entity grows past forty tokens in its body and the bound on its size is reached by it.";

/// Each verb of the closed list says so when it leaves a bound it
/// touched at notice or above, and says nothing below.
#[test]
fn a_write_that_leaves_a_bound_at_notice_or_above_says_so() {
    let root = TempDir::new().unwrap();
    let ws = small_bounds(root.path());

    // create: silent below the first step, then the count at notice.
    assert!(approaching(&create(&ws, "A")).is_empty());
    assert_eq!(
        approaching(&create(&ws, "B")),
        vec![("entity_count".into(), "notice".into(), "2".into())]
    );

    // relate: the edge count of the entity that carries the edge.
    let reply = json(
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
    assert!(
        approaching(&reply).contains(&("edge_count".into(), "notice".into(), "1".into())),
        "{reply}"
    );

    // update: the entity's own size.
    let reply = json(
        &ws,
        &[
            "update",
            "kept--b",
            "--section",
            LONG,
            "--auto-hash",
            "--note",
            "grow",
        ],
    );
    let said = approaching(&reply);
    assert!(
        said.iter()
            .any(|(kind, step, _)| kind == "entity_tokens" && step == "notice"),
        "{reply}"
    );
    // The figure is the one a read of the entity reports.
    let text = ok(&ws, &["entity", "kept--b"]);
    let tokens = text
        .lines()
        .find_map(|l| l.strip_prefix("_tokens: "))
        .expect("the read reports its tokens");
    assert!(
        said.contains(&("entity_tokens".into(), "notice".into(), tokens.to_string())),
        "the bound's figure is the read's ({tokens}): {reply}"
    );

    // The batch forms.
    let file = |name: &str, body: &str| {
        let path = ws.join(name);
        fs::write(&path, body).unwrap();
        path.to_str().unwrap().to_string()
    };
    let creates = file(
        "creates.json",
        r#"{"creates":[{"mem":"kept","title":"C","entity_type":"note","sections":{"summary":"One line."},"note":"seed"},{"mem":"kept","title":"D","entity_type":"note","sections":{"summary":"One line."},"note":"seed"}]}"#,
    );
    let reply = json(&ws, &["batch-create", "--from", &creates]);
    assert_eq!(
        approaching(&reply),
        vec![("entity_count".into(), "warn".into(), "4".into())],
        "{reply}"
    );
    let updates = file(
        "updates.json",
        &format!(
            r#"{{"updates":[{{"id":"kept--c","auto_hash":true,"sections":{{"summary":"{}"}},"note":"grow"}}]}}"#,
            LONG.trim_start_matches("summary=")
        ),
    );
    let reply = json(&ws, &["batch-update", "--from", &updates]);
    assert!(
        approaching(&reply)
            .iter()
            .any(|(kind, step, _)| kind == "entity_tokens" && step == "notice"),
        "{reply}"
    );
    let relates = file(
        "relates.json",
        r#"{"relates":[{"from":"kept--d","rel_type":"RELATES_TO","to":"kept--a","note":"cite"}]}"#,
    );
    let reply = json(&ws, &["batch-relate", "--from", &relates]);
    assert!(
        approaching(&reply).contains(&("edge_count".into(), "notice".into(), "1".into())),
        "{reply}"
    );
}

/// On a schema that declares no bound, no reply carries the warning.
#[test]
fn a_schema_without_bounds_announces_nothing() {
    let root = TempDir::new().unwrap();
    let ws = scaffold(root.path());
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
    for title in ["A", "B", "C", "D", "E"] {
        let reply = create(&ws, title);
        assert!(approaching(&reply).is_empty(), "{reply}");
    }
    let reply = json(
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
    assert!(approaching(&reply).is_empty(), "{reply}");
}
