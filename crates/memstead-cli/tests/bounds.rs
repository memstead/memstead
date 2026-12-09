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
      - { at_least: 50, level: notice }
      - { at_least: 200, level: warn }
  - kind: entity_tokens
    thresholds:
      - { at_least: 30, level: notice }
      - { at_least: 120, level: warn }
  - kind: section_tokens
    section: summary
    thresholds:
      - { at_least: 20, level: notice }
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
      - { at_least: 60, level: notice }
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
        // The definitions block's fallback weight is no relationship.
        (
            on_type(
                "bounds:\n  - kind: edge_count\n    relationships: [_default]\n    direction: out\n    thresholds:\n      - { at_least: 2, level: notice }\n",
            ),
            vec![
                "bound `edge_count`",
                "relationship `_default`",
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

/// A bound at warn fails the strict health run and is named with its
/// value and thresholds; the same bound at notice passes and is still
/// listed. No write is refused on a bound.
#[test]
fn a_bound_at_warn_fails_the_strict_health_run_and_one_at_notice_does_not() {
    let root = TempDir::new().unwrap();
    let ws = small_bounds(root.path());
    create(&ws, "A");
    create(&ws, "B");

    // Two entities: the count stands at notice.
    let health = json(&ws, &["health", "--include", "bounds"]);
    let listed = health["bounds"]["bounds"].as_array().unwrap();
    assert_eq!(listed.len(), 1, "{health}");
    assert_eq!(listed[0]["kind"], "entity_count");
    assert_eq!(listed[0]["step"], "notice");
    assert_eq!(listed[0]["value"], 2);
    assert_eq!(health["bounds"]["counts"]["notice"], 1);
    let out = run(&ws, &["health", "--strict"]);
    assert!(
        out.status.success(),
        "a bound at notice passes the strict run: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        text.contains("## Bounds (notice 1, warn 0)")
            && text.contains("entity_count of type note in kept: 2"),
        "{text}"
    );

    // Four: at warn. Every write still lands.
    create(&ws, "C");
    let reply = create(&ws, "D");
    assert_eq!(
        approaching(&reply),
        vec![("entity_count".into(), "warn".into(), "4".into())]
    );
    let reply = create(&ws, "E");
    assert!(reply["id"].is_string(), "a write above warn lands: {reply}");
    let out = run(&ws, &["health", "--strict"]);
    assert!(
        !out.status.success(),
        "a bound at warn fails the strict run"
    );
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        printed.contains("MEM_BOUND_WARN")
            && printed.contains("entity_count of type note in kept: 5")
            && printed.contains("warn from 4"),
        "the strict run names the bound, its value and its thresholds: {printed}"
    );
}

/// The `_tokens` line of a read's text: the figure a bound uses.
fn read_tokens(ws: &Path, id: &str, section: Option<&str>) -> u64 {
    let mut args = vec!["entity", id];
    if let Some(section) = section {
        args.extend(["--section", section]);
    }
    ok(ws, &args)
        .lines()
        .find_map(|l| l.strip_prefix("_tokens: "))
        .expect("the read reports its tokens")
        .parse()
        .unwrap()
}

/// The readings of the `bounds` health axis.
fn standing(ws: &Path) -> Vec<Value> {
    json(ws, &["health", "--include", "bounds"])["bounds"]["bounds"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn of_kind<'a>(readings: &'a [Value], kind: &str, entity: Option<&str>) -> Option<&'a Value> {
    readings.iter().find(|r| {
        r["kind"] == kind
            && match entity {
                Some(id) => r["scope"]["entity"] == id,
                None => r["scope"]["entity"].is_null(),
            }
    })
}

/// One bound of each kind, each at a value the reads confirm, and the
/// same value on every surface. A buried entity takes part in none.
#[test]
fn each_bound_kind_is_measured_and_reads_the_same_on_every_surface() {
    let root = TempDir::new().unwrap();
    let ws = scaffold(root.path());
    append(
        &ws.join("widgets/types/note.yaml"),
        &format!("burial:\n  cited: allow\n{TYPE_BOUNDS}"),
    );
    append(&ws.join("widgets/schema.yaml"), MEM_BOUNDS);
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
    for title in ["A", "B", "C", "D"] {
        create(&ws, title);
    }
    ok(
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
    for to in ["kept--b", "kept--c", "kept--d"] {
        ok(
            &ws,
            &["relate", "kept--a", "RELATES_TO", to, "--note", "cite"],
        );
    }

    let ids = ["kept--a", "kept--b", "kept--c", "kept--d"];
    let total: u64 = ids.iter().map(|id| read_tokens(&ws, id, None)).sum();
    let readings = standing(&ws);

    // The sets: the type's count and total, the mem's count and total.
    let type_count = readings
        .iter()
        .find(|r| r["kind"] == "entity_count" && r["scope"]["type"] == "note")
        .expect("the type's count stands at notice");
    assert_eq!(type_count["value"], 4);
    assert_eq!(type_count["step"], "notice");
    let mem_count = readings
        .iter()
        .find(|r| r["kind"] == "entity_count" && r["scope"]["type"].is_null())
        .expect("the mem's count stands at notice");
    assert_eq!(mem_count["value"], 4);
    for scope_has_type in [true, false] {
        let reading = readings
            .iter()
            .find(|r| r["kind"] == "total_tokens" && r["scope"]["type"].is_null() != scope_has_type)
            .unwrap_or_else(|| panic!("a total over {total} tokens stands: {readings:?}"));
        assert_eq!(reading["value"], total, "{reading}");
    }

    // One entity: its tokens, a section's tokens and share, its edges.
    let b_tokens = read_tokens(&ws, "kept--b", None);
    let b_summary = read_tokens(&ws, "kept--b", Some("summary"));
    let b = json(&ws, &["entity", "kept--b"]);
    let own = b["_bounds"].as_array().expect("B carries its own bounds");
    assert_eq!(
        of_kind(own, "entity_tokens", Some("kept--b")).unwrap()["value"],
        b_tokens
    );
    assert_eq!(
        of_kind(own, "section_tokens", Some("kept--b")).unwrap()["value"],
        b_summary
    );
    let share = of_kind(own, "section_share", Some("kept--b")).unwrap()["value"]
        .as_f64()
        .unwrap();
    assert!(
        (share - b_summary as f64 / b_tokens as f64).abs() < 0.0001,
        "{share} is {b_summary} of {b_tokens}"
    );
    let a = json(&ws, &["entity", "kept--a"]);
    let edges = of_kind(
        a["_bounds"].as_array().unwrap(),
        "edge_count",
        Some("kept--a"),
    )
    .unwrap()
    .clone();
    assert_eq!(edges["value"], 3);
    assert_eq!(edges["step"], "notice");

    // The same readings on the health axis, and in words on the text
    // surfaces: the entity read, the overview and the type's text.
    for reading in own.iter().chain(std::iter::once(&edges)) {
        assert!(readings.contains(reading), "health lists {reading}");
    }
    let text = ok(&ws, &["entity", "kept--b"]);
    assert!(
        text.contains("Bounds at notice or above:")
            && text.contains(&format!("entity_tokens on kept--b: {b_tokens} ")),
        "{text}"
    );
    let overview = ok(&ws, &["overview"]);
    for line in [
        "- **Bound:** entity_count of kept: 4 (notice from 4, warn from 8), step notice".to_string(),
        format!("- **Bound:** total_tokens of kept: {total} (notice from 60), step notice"),
        "- **Bound:** entity_count of type note in kept: 4 (notice from 3, warn from 5), step notice"
            .to_string(),
        format!(
            "- **Bound:** total_tokens of type note in kept: {total} (notice from 50, warn from 200), step notice"
        ),
    ] {
        assert!(
            overview.contains(&line),
            "the overview says `{line}`: {overview}"
        );
    }
    let declared = ok(&ws, &["type", "note", "--mem", "kept"]);
    for line in [
        "- entity_count: notice from 3, warn from 5",
        "- section_share of section summary: notice from 0.8, warn from 0.9, notice down to 0.2, warn down to 0.1 (read on an entity of 30 tokens or more)",
        "- edge_count of RELATES_TO out: notice from 2, warn from 4",
    ] {
        assert!(
            declared.contains(line),
            "the type says `{line}`: {declared}"
        );
    }

    // Burying D takes it out of every count and total, and the edge to
    // it out of A's edge count.
    let d_tokens = read_tokens(&ws, "kept--d", None);
    ok(&ws, &["delete", "kept--d", "--note", "gone"]);
    let after = standing(&ws);
    let count_after = after
        .iter()
        .find(|r| r["kind"] == "entity_count" && r["scope"]["type"] == "note")
        .unwrap();
    assert_eq!(count_after["value"], 3);
    let total_after: u64 = ["kept--a", "kept--b", "kept--c"]
        .iter()
        .map(|id| read_tokens(&ws, id, None))
        .sum();
    let total_reading = after
        .iter()
        .find(|r| r["kind"] == "total_tokens" && r["scope"]["type"] == "note")
        .unwrap();
    assert_eq!(total_reading["value"], total_after);
    assert!(total_after + d_tokens >= total, "D's share left the total");
    let a = json(&ws, &["entity", "kept--a"]);
    assert_eq!(
        of_kind(
            a["_bounds"].as_array().unwrap(),
            "edge_count",
            Some("kept--a")
        )
        .unwrap()["value"],
        2,
        "an edge to a buried entity is counted by no bound"
    );
    assert!(
        of_kind(&after, "entity_count", None).is_none()
            || of_kind(&after, "entity_count", None).unwrap()["value"] == 3
    );
}

/// The guide's worked example declares each kind, on a type and for the
/// mem, and validates as written.
#[test]
fn the_guides_worked_example_declares_each_kind_and_validates() {
    let guide = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs-site/src/content/docs/guides/author-a-schema.md"),
    )
    .unwrap();
    let block = |marker: &str| -> String {
        let start = guide
            .find(marker)
            .unwrap_or_else(|| panic!("the guide carries `{marker}`"));
        let rest = &guide[start + marker.len()..];
        rest[..rest.find("```").expect("the block closes")].to_string()
    };
    let on_type = block("# bounds: a type\n");
    let on_mem = block("# bounds: the mem\n");
    for kind in [
        "entity_count",
        "total_tokens",
        "entity_tokens",
        "section_tokens",
        "section_share",
        "edge_count",
    ] {
        assert!(
            on_type.contains(&format!("kind: {kind}")),
            "the example declares `{kind}`"
        );
    }
    let root = TempDir::new().unwrap();
    let ws = scaffold(root.path());
    append(&ws.join("widgets/types/note.yaml"), &on_type);
    append(&ws.join("widgets/schema.yaml"), &on_mem);
    ok(&ws, &["schema", "validate", "widgets"]);
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
}

/// An edge a create or an update adds touches both its ends: the bound
/// on the incoming edges of the entity it points at is announced as a
/// relate announces it.
#[test]
fn an_edge_a_create_or_an_update_adds_announces_the_bound_at_its_other_end() {
    let root = TempDir::new().unwrap();
    let ws = scaffold(root.path());
    append(
        &ws.join("widgets/types/note.yaml"),
        "bounds:
  - kind: edge_count
    relationships: [RELATES_TO]
    direction: in
    thresholds:
      - { at_least: 1, level: notice }
      - { at_least: 2, level: warn }
",
    );
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
    assert!(approaching(&create(&ws, "A")).is_empty());
    assert!(approaching(&create(&ws, "B")).is_empty());
    let at_the_target = |reply: &Value, step: &str, value: u64| {
        let hit = reply["warnings"].as_array().into_iter().flatten().any(|w| {
            w["code"] == "BOUND_APPROACHING"
                && w["details"]["kind"] == "edge_count"
                && w["details"]["scope"]["entity"] == "kept--a"
                && w["details"]["step"] == step
                && w["details"]["value"] == value
        });
        assert!(hit, "A's incoming edges at {step} ({value}): {reply}");
    };
    let reply = json(
        &ws,
        &[
            "create",
            "--mem",
            "kept",
            "--type",
            "note",
            "--title",
            "C",
            "--section",
            "summary=One line.",
            "--relation",
            "RELATES_TO:kept--a",
            "--note",
            "seed",
        ],
    );
    at_the_target(&reply, "notice", 1);
    let reply = json(
        &ws,
        &[
            "update",
            "kept--b",
            "--declare-relations",
            "RELATES_TO:kept--a",
            "--auto-hash",
            "--note",
            "cite",
        ],
    );
    at_the_target(&reply, "warn", 2);
    // An update that changes no edge says nothing about the other end.
    let reply = json(
        &ws,
        &[
            "update",
            "kept--b",
            "--section",
            "summary=Another line.",
            "--auto-hash",
            "--note",
            "edit",
        ],
    );
    assert!(approaching(&reply).is_empty(), "{reply}");
}

/// A bound on one entity at warn fails the strict run as `BOUND_WARN`,
/// and no acknowledgement waves a bound through: the check that would
/// carry one refuses.
#[test]
fn a_bound_at_warn_on_one_entity_fails_the_strict_run_and_cannot_be_acknowledged() {
    let root = TempDir::new().unwrap();
    let ws = scaffold(root.path());
    append(
        &ws.join("widgets/types/note.yaml"),
        "bounds:
  - kind: entity_tokens
    thresholds:
      - { at_least: 30, level: warn }
",
    );
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
    create(&ws, "A");
    create(&ws, "B");
    assert!(run(&ws, &["health", "--strict"]).status.success());
    ok(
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
    );
    let out = run(&ws, &["health", "--strict"]);
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !out.status.success()
            && printed.contains("BOUND_WARN")
            && printed.contains("entity_tokens on kept--a: "),
        "{printed}"
    );
    for code in ["BOUND_WARN", "MEM_BOUND_WARN"] {
        let finding = format!(r#"{{"code":"{code}","message":"accepted"}}"#);
        let out = run(
            &ws,
            &[
                "check",
                "kept--a",
                "--verdict",
                "failed",
                "--finding",
                &finding,
                "--method",
                "looked",
                "--identity",
                "checker-c",
                "--role",
                "checker",
            ],
        );
        assert!(
            !out.status.success(),
            "`{code}` names no finding a check may acknowledge"
        );
    }
    assert!(!run(&ws, &["health", "--strict"]).status.success());
}

/// A write reports on the mem it went into. With one branch mounted
/// under two names, a relate through the one name to an id of the other
/// says nothing about the other mount, whose view this write did not
/// bring up to date.
#[test]
fn a_write_reports_on_the_mem_it_went_into_and_on_no_other_mount() {
    let root = TempDir::new().unwrap();
    let ws = small_bounds(root.path());
    create(&ws, "A");
    create(&ws, "B");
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
    let policy = ws.join(".memstead/workspace.toml");
    let mut toml = fs::read_to_string(&policy).unwrap();
    toml.push_str("\n[cross_mem_links]\ntwin = [\"kept\"]\nkept = [\"twin\"]\n");
    fs::write(&policy, toml).unwrap();
    let reply = json(
        &ws,
        &[
            "relate",
            "twin--a",
            "RELATES_TO",
            "kept--b",
            "--note",
            "cite",
        ],
    );
    let scopes: Vec<String> = reply["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|w| w["code"] == "BOUND_APPROACHING")
        .map(|w| w["details"]["scope"]["mem"].as_str().unwrap().to_string())
        .collect();
    assert!(
        !scopes.is_empty() && scopes.iter().all(|mem| mem == "twin"),
        "the write speaks of `twin` alone: {reply}"
    );
}

/// The arrival of an entity touches every end of its edges: the target
/// of a body link in a batch, and the entity that already pointed at an
/// id which only now comes to hold a live entity.
#[test]
fn a_new_entity_touches_every_end_of_its_edges() {
    let root = TempDir::new().unwrap();
    let ws = scaffold(root.path());
    append(
        &ws.join("widgets/types/note.yaml"),
        "bounds:
  - kind: edge_count
    relationships: [REFERENCES]
    direction: in
    thresholds:
      - { at_least: 1, level: notice }
  - kind: edge_count
    relationships: [RELATES_TO]
    direction: out
    thresholds:
      - { at_least: 1, level: notice }
",
    );
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
    let about = |reply: &Value, entity: &str, relationship: &str| -> bool {
        reply["warnings"].as_array().into_iter().flatten().any(|w| {
            w["code"] == "BOUND_APPROACHING"
                && w["details"]["kind"] == "edge_count"
                && w["details"]["scope"]["entity"] == entity
                && w["details"]["scope"]["relationships"][0] == relationship
        })
    };
    assert!(approaching(&create(&ws, "A")).is_empty());

    // A batch-created entity cites A by a body link.
    let creates = ws.join("creates.json");
    fs::write(
        &creates,
        r#"{"creates":[{"mem":"kept","title":"B","entity_type":"note","sections":{"summary":"See [[kept--a]] here."},"note":"seed"}]}"#,
    )
    .unwrap();
    let reply = json(&ws, &["batch-create", "--from", creates.to_str().unwrap()]);
    assert!(
        about(&reply, "kept--a", "REFERENCES"),
        "A's incoming links: {reply}"
    );

    // A points at an id that holds nothing yet: the edge counts for no
    // bound, and the relate says nothing of it.
    let reply = json(
        &ws,
        &[
            "relate",
            "kept--a",
            "RELATES_TO",
            "kept--later",
            "--note",
            "cite",
        ],
    );
    assert!(!about(&reply, "kept--a", "RELATES_TO"), "{reply}");
    // The create that makes the id a live entity makes A's edge count.
    let reply = create(&ws, "Later");
    assert!(
        about(&reply, "kept--a", "RELATES_TO"),
        "A's outgoing edges: {reply}"
    );
}

/// A bound is measured where it can be acted on. A mem the workspace
/// serves read-only (here: the branch under a second, read-only name)
/// shows no value on any surface and fails no strict run, while the
/// writable name of the same branch shows them all.
#[test]
fn a_mem_served_read_only_reports_no_bound() {
    let root = TempDir::new().unwrap();
    let ws = small_bounds(root.path());
    json(
        &ws,
        &[
            "create",
            "--mem",
            "kept",
            "--type",
            "note",
            "--title",
            "A",
            "--section",
            LONG,
            "--note",
            "seed",
        ],
    );
    for title in ["B", "C", "D"] {
        create(&ws, title);
    }
    ok(
        &ws,
        &[
            "mem",
            "mount",
            "quoted",
            "--branch",
            "kept",
            "--capability",
            "read-only",
            "--operator-mode",
        ],
    );

    let overview = ok(&ws, &["overview"]);
    assert!(
        overview.contains("**Bound:** entity_count of type note in kept: 4"),
        "the writable name shows its count: {overview}"
    );
    assert!(
        !overview
            .lines()
            .any(|l| l.contains("**Bound:**") && l.contains("quoted")),
        "the read-only name shows no bound: {overview}"
    );

    let own = ok(&ws, &["entity", "kept--a"]);
    assert!(
        own.contains("entity_tokens on kept--a"),
        "the writable read closes with its bound: {own}"
    );
    let quoted = ok(&ws, &["entity", "quoted--a"]);
    assert!(
        !quoted.contains("entity_tokens on"),
        "the quoted read names no bound: {quoted}"
    );
    assert!(
        json(&ws, &["entity", "quoted--a"])["_bounds"].is_null(),
        "nor does its structured reply"
    );

    let readings = standing(&ws);
    assert!(
        readings.iter().any(|r| r["scope"]["mem"] == "kept"),
        "the axis lists the writable name: {readings:?}"
    );
    assert!(
        readings.iter().all(|r| r["scope"]["mem"] != "quoted"),
        "and not the read-only one: {readings:?}"
    );

    let strict = run(&ws, &["health", "--strict", "--json"]);
    assert!(!strict.status.success(), "the count at warn fails the run");
    let report = String::from_utf8_lossy(&strict.stdout).to_string()
        + &String::from_utf8_lossy(&strict.stderr);
    assert!(
        report.contains("\"violations_by_code\":{\"MEM_BOUND_WARN\":1}"),
        "one row, for `kept`; the read-only name of the branch adds none: {report}"
    );
}
