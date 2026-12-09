//! Declared bounds: a schema says how large the front of a mem may
//! grow, per type and for the whole mem, and the engine measures it.

use std::fs;
use std::path::Path;
use std::process::Command;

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
