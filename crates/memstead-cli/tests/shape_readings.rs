//! The shape readings of the `vital_signs` health axis on the command
//! line: a reading at a declared `warn` fails the strict run and is
//! named with its figure and its cure, one at `notice` passes and is
//! still listed, no reading refuses a write, and a declaration the
//! engine cannot read (a refusing step among them) fails at load.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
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
        "`memstead {}` failed:\n{}{}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8_lossy(&out.stdout).to_string()
}

/// The scaffolded package with a second type `task` and an `index`,
/// and `readings` appended to its manifest. Not installed.
fn package(ws: &Path, name: &str, readings: &str) {
    ok(ws, &["schema", "new", name]);
    let base = fs::read_to_string(ws.join(format!("{name}/types/note.yaml"))).unwrap();
    for kind in ["task", "index"] {
        fs::write(
            ws.join(format!("{name}/types/{kind}.yaml")),
            base.replace("name: note", &format!("name: {kind}")),
        )
        .unwrap();
    }
    let manifest = ws.join(format!("{name}/schema.yaml"));
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        format!(
            "{}{readings}",
            text.replace(
                "types:\n  - note\n",
                "types:\n  - note\n  - task\n  - index\n"
            )
        ),
    )
    .unwrap();
}

/// A mem-repo workspace with the mem `kept` on the package carrying
/// `readings`, holding an index `Start`, the notes `A` and `B` with
/// `Start` pointing at `A`, and the task `T`, which points at a task
/// that was buried before.
fn workspace(root: &Path, readings: &str) -> PathBuf {
    let ws = root.join("ws");
    fs::create_dir_all(&ws).unwrap();
    ok(&ws, &["mem-repo", "init", "."]);
    ok(&ws, &["workspace", "allow-create", "--schema", "*", "*"]);
    package(&ws, "widgets", readings);
    ok(&ws, &["schema", "install", "widgets"]);
    ok(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
    create(&ws, "index", "Start");
    create(&ws, "note", "A");
    create(&ws, "note", "B");
    create(&ws, "task", "T");
    create(&ws, "task", "Gone");
    ok(&ws, &["delete", "kept--gone", "--note", "fixture"]);
    relate(&ws, "start", "a");
    relate(&ws, "t", "gone");
    ws
}

fn create(ws: &Path, kind: &str, title: &str) {
    ok(
        ws,
        &[
            "create",
            "--mem",
            "kept",
            "--type",
            kind,
            "--title",
            title,
            "--section",
            "summary=One line.",
            "--note",
            "fixture",
        ],
    );
}

fn relate(ws: &Path, from: &str, to: &str) {
    ok(
        ws,
        &[
            "relate",
            &format!("kept--{from}"),
            "RELATES_TO",
            &format!("kept--{to}"),
            "--note",
            "fixture",
        ],
    );
}

fn readings(ws: &Path) -> Value {
    let text = ok(
        ws,
        &[
            "health",
            "--mem",
            "kept",
            "--include",
            "vital_signs",
            "--json",
        ],
    );
    let health: Value = serde_json::from_str(&text).unwrap();
    health["vital_signs"]["kept"]["readings"].clone()
}

/// The steps every reading of the mem stands at, as `reading figure step`.
fn steps(ws: &Path) -> Vec<String> {
    let readings = readings(ws);
    let mut out = Vec::new();
    for (kind, reading) in readings.as_object().unwrap() {
        for s in reading["standing"].as_array().unwrap() {
            out.push(format!(
                "{kind} {} {}",
                s["figure"].as_str().unwrap(),
                s["step"].as_str().unwrap()
            ));
        }
    }
    out
}

/// Steps at `level` on one figure of each reading of the closed list,
/// low enough that the fixture mem reaches every one of them.
fn every_reading_at(level: &str) -> String {
    format!(
        "readings:
  - kind: type_share
    type: note
    thresholds:
      share: [{{ at_least: 0.1, level: {level} }}]
  - kind: uncited_share
    type: note
    thresholds:
      share: [{{ at_least: 0.1, level: {level} }}]
  - kind: hub_degree
    thresholds:
      highest: [{{ at_least: 1, level: {level} }}]
  - kind: depth
    entry_types: [index]
    thresholds:
      unreachable: [{{ at_least: 1, level: {level} }}]
  - kind: clusters
    thresholds:
      count: [{{ at_least: 1, level: {level} }}]
  - kind: components
    thresholds:
      count: [{{ at_least: 2, level: {level} }}]
  - kind: citing_buried
    thresholds:
      count: [{{ at_least: 1, level: {level} }}]
"
    )
}

/// A reading at a declared `warn` fails `health --strict`: the refusal
/// carries `MEM_READING_WARN`, and the report names each reading with
/// its figure, its value, its steps and its cure. The strict axis
/// holds the same rows.
#[test]
fn a_reading_at_warn_fails_the_strict_run_and_is_named_with_its_figure_and_its_cure() {
    let root = TempDir::new().unwrap();
    let ws = workspace(root.path(), &every_reading_at("warn"));
    // Start and A are one part, B, T stand alone: three parts. B and T
    // cannot be reached from the index. A is the one note anything
    // points at. T points at a buried task.
    let out = run(&ws, &["health", "--strict"]);
    assert!(!out.status.success(), "the strict run fails");
    let report = String::from_utf8_lossy(&out.stdout).to_string();
    let refusal = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        refusal.contains("[HEALTH_STRICT_VIOLATIONS]") && refusal.contains("MEM_READING_WARN: 1"),
        "{refusal}"
    );
    assert!(
        report.contains("- [MEM_READING_WARN] configuration — mem `kept`"),
        "{report}"
    );
    // The run says that it read the readings.
    assert!(
        report.contains(
            "Evaluated: integrity, anchors, stale, missing_required_outgoing, constraints, \
             signals, bounds, readings."
        ),
        "{report}"
    );
    for line in [
        "  - type_share of type note, share: 0.5 (warn from 0.1), step warn; cure: the remodel skill",
        "  - uncited_share of type note, share: 0.5 (warn from 0.1), step warn; cure: the tidy skill",
        "  - hub_degree of type index, highest: 1 (warn from 1), step warn; cure: the remodel skill",
        "  - hub_degree of type note, highest: 1 (warn from 1), step warn; cure: the remodel skill",
        "  - depth from index, unreachable: 2 (warn from 1), step warn; cure: relating entities",
        "  - clusters, count: 3 (warn from 1), step warn; cure: the remodel skill",
        "  - components, count: 3 (warn from 2), step warn; cure: relating entities",
        "  - citing_buried, count: 1 (warn from 1), step warn; cure: relating entities",
    ] {
        assert!(
            report.lines().any(|l| l == line),
            "no line `{line}` in:\n{report}"
        );
    }
    // The task's highest degree is 0: its one edge ends at a buried
    // entity. It stands below the step and fails nothing.
    assert!(!report.contains("hub_degree of type task"), "{report}");

    let out = run(&ws, &["health", "--strict", "--json"]);
    // The report, then the refusal: the first document is the report.
    let axis: Value = serde_json::Deserializer::from_str(&String::from_utf8_lossy(&out.stdout))
        .into_iter::<Value>()
        .next()
        .unwrap()
        .unwrap();
    let defect = axis["strict"]["configuration"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["code"] == "MEM_READING_WARN")
        .unwrap_or_else(|| panic!("no defect: {axis}"))
        .clone();
    assert_eq!(defect["mem"], "kept");
    let named: Vec<(String, String, String)> = defect["detail"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["reading"].as_str().unwrap().to_string(),
                row["figure"].as_str().unwrap().to_string(),
                row["cure"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let row = |r: &str, f: &str, c: &str| (r.to_string(), f.to_string(), c.to_string());
    assert_eq!(
        named,
        [
            row("type_share", "share", "remodel"),
            row("uncited_share", "share", "tidy"),
            row("hub_degree", "highest", "remodel"),
            row("hub_degree", "highest", "remodel"),
            row("depth", "unreachable", "relate"),
            row("clusters", "count", "remodel"),
            row("components", "count", "relate"),
            row("citing_buried", "count", "relate"),
        ]
    );
}

/// The same figures against steps at `notice`: the strict run passes,
/// and the axis still lists each reading at `notice`.
#[test]
fn a_reading_at_notice_passes_the_strict_run_and_is_still_listed() {
    let root = TempDir::new().unwrap();
    let ws = workspace(root.path(), &every_reading_at("notice"));
    let out = run(&ws, &["health", "--strict"]);
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        steps(&ws),
        [
            "citing_buried count notice",
            "clusters count notice",
            "components count notice",
            "depth unreachable notice",
            "hub_degree highest notice",
            "hub_degree highest notice",
            "hub_degree highest none",
            "type_share share notice",
            "uncited_share share notice",
        ]
    );
    let text = ok(
        &ws,
        &["health", "--mem", "kept", "--include", "vital_signs"],
    );
    assert!(
        text.contains("    - depth from index, unreachable: 2 (notice from 1), step notice"),
        "{text}"
    );
    // A mem on a schema that declares no step is not read by the strict
    // run, and the run does not say that it was.
    ok(
        &ws,
        &[
            "workspace",
            "allow-create",
            "calm",
            "--schema",
            "default@1.3.0",
        ],
    );
    ok(&ws, &["mem", "init", "calm", "--schema", "default@1.3.0"]);
    ok(
        &ws,
        &[
            "create",
            "--mem",
            "calm",
            "--type",
            "memo",
            "--title",
            "Still",
            "--section",
            "claim=One line.",
            "--section",
            "context=- a bullet",
            "--note",
            "fixture",
        ],
    );
    let scoped = ok(&ws, &["health", "--strict", "--mem", "calm"]);
    assert!(
        scoped.contains("signals, bounds. Violations: 0"),
        "{scoped}"
    );
    let whole = ok(&ws, &["health", "--strict"]);
    assert!(
        whole.contains("signals, bounds, readings. Violations: 0"),
        "{whole}"
    );
}

/// Refusal complement: on a mem whose every reading stands at `warn`,
/// each verb of the closed list lands: create, update, relate, delete,
/// rename, retype. The readings stand at `warn` before and after.
#[test]
fn no_reading_refuses_a_write_on_a_mem_whose_every_reading_stands_at_warn() {
    let root = TempDir::new().unwrap();
    let ws = workspace(root.path(), &every_reading_at("warn"));
    let all_at_warn = |ws: &Path| {
        let steps = steps(ws);
        for kind in memstead_kinds() {
            assert!(
                steps
                    .iter()
                    .any(|s| s.starts_with(&format!("{kind} ")) && s.ends_with(" warn")),
                "{kind} does not stand at warn: {steps:?}"
            );
        }
    };
    all_at_warn(&ws);
    // create
    create(&ws, "note", "C");
    // update
    ok(
        &ws,
        &[
            "update",
            "kept--c",
            "--auto-hash",
            "--section",
            "summary=Another line.",
            "--note",
            "fixture",
        ],
    );
    // relate
    relate(&ws, "c", "b");
    // rename
    ok(
        &ws,
        &[
            "rename",
            "kept--c",
            "C moved",
            "--auto-hash",
            "--note",
            "fixture",
        ],
    );
    // retype
    ok(
        &ws,
        &[
            "retype",
            "kept--c-moved",
            "--type",
            "task",
            "--auto-hash",
            "--note",
            "fixture",
        ],
    );
    // delete (the entity cites and is cited by nothing that holds it)
    ok(
        &ws,
        &[
            "relate",
            "kept--c-moved",
            "RELATES_TO",
            "kept--b",
            "--remove",
            "--note",
            "fixture",
        ],
    );
    ok(&ws, &["delete", "kept--c-moved", "--note", "fixture"]);
    all_at_warn(&ws);
    let gone = run(&ws, &["entity", "kept--c-moved", "--json"]);
    let read: Value = serde_json::from_str(&String::from_utf8_lossy(&gone.stdout)).unwrap();
    assert!(read.get("_buried").is_some(), "the delete landed: {read}");
}

fn memstead_kinds() -> [&'static str; 7] {
    [
        "type_share",
        "uncited_share",
        "hub_degree",
        "depth",
        "clusters",
        "components",
        "citing_buried",
    ]
}

/// A declaration with a refusing step fails to load with the typed
/// `SCHEMA_VALIDATION_FAILED`: a `limit`, and a level beyond `warn`.
/// So does every other declaration the engine cannot read, each named
/// with its kind and its fault.
#[test]
fn a_refusing_step_and_every_unreadable_declaration_fail_to_load() {
    let root = TempDir::new().unwrap();
    let ws = root.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    ok(&ws, &["mem-repo", "init", "."]);
    ok(&ws, &["workspace", "allow-create", "--schema", "*", "*"]);
    let cases: [(&str, &str, &str); 14] = [
        (
            "limit",
            "  - kind: clusters\n    limit: 5\n",
            "reading `clusters` is invalid: a reading refuses no write: `limit` is declarable on a bound",
        ),
        (
            "over",
            "  - kind: components\n    thresholds:\n      count: [{ at_least: 2, level: over }]\n",
            "reading `components` is invalid: figure `count`: level `over` is not declarable; a reading's levels are notice and warn, and it refuses no write",
        ),
        (
            "refuse",
            "  - kind: citing_buried\n    thresholds:\n      count: [{ at_least: 2, level: refuse }]\n",
            "level `refuse` is not declarable",
        ),
        (
            "kind",
            "  - kind: balance\n",
            "reading `balance` is invalid: unknown kind; the kinds are: type_share, uncited_share, hub_degree, depth, clusters, components, citing_buried",
        ),
        (
            "notype",
            "  - kind: type_share\n",
            "reading `type_share` is invalid: needs a `type`",
        ),
        (
            "badtype",
            "  - kind: uncited_share\n    type: memo\n",
            "type `memo` is not declared by the schema",
        ),
        (
            "norel",
            "  - kind: uncited_share\n    type: note\n    relationships: [OWNS]\n",
            "relationship `OWNS` is not in the schema's vocabulary",
        ),
        (
            "noentry",
            "  - kind: depth\n",
            "reading `depth` is invalid: needs `entry_types`",
        ),
        (
            "badentry",
            "  - kind: depth\n    entry_types: [memo]\n",
            "entry type `memo` is not declared by the schema",
        ),
        (
            "figure",
            "  - kind: clusters\n    thresholds:\n      share: [{ at_least: 0.5, level: warn }]\n",
            "reading `clusters` is invalid: has no figure `share`; its figures are: count, largest_share, single_entity",
        ),
        (
            "range",
            "  - kind: clusters\n    thresholds:\n      largest_share: [{ at_least: 1.5, level: warn }]\n",
            "`at_least: 1.5` is out of range: a share lies between 0 and 1",
        ),
        (
            "order",
            "  - kind: components\n    thresholds:\n      count: [{ at_least: 4, level: notice }, { at_least: 2, level: warn }]\n",
            "the steps are not in strictly ascending order",
        ),
        (
            "twice",
            "  - kind: clusters\n  - kind: clusters\n",
            "reading `clusters` is invalid: declared twice for the same thing",
        ),
        (
            "extra",
            "  - kind: clusters\n    type: note\n",
            "reading `clusters` is invalid: reads no `type`",
        ),
    ];
    for (name, declaration, fault) in cases {
        package(&ws, name, &format!("readings:\n{declaration}"));
        for verb in ["validate", "install"] {
            let out = run(&ws, &["schema", verb, name, "--json"]);
            assert!(
                !out.status.success(),
                "{name}: `schema {verb}` should refuse"
            );
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let envelope: Value = serde_json::from_str(text[text.find('{').unwrap()..].trim())
                .unwrap_or_else(|e| panic!("{name}: {e}: {text}"));
            assert_eq!(
                envelope["code"],
                json!("SCHEMA_VALIDATION_FAILED"),
                "{name}"
            );
            assert!(
                envelope["message"].as_str().unwrap().contains(fault),
                "{name}: `{fault}` not in: {}",
                envelope["message"]
            );
        }
    }
    // A declaration the engine reads installs.
    package(&ws, "good", &every_reading_at("warn"));
    ok(&ws, &["schema", "install", "good"]);
}
