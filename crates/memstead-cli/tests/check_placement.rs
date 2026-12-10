//! A check row is a check of the write it names. Every reader of a
//! check's standing places a row by that write, and reads an entity's
//! writers from the storage's history as well as from the notes writes
//! leave: the transition gates on each writing verb, the health
//! `constraints` include, the gates brief, the due reading, the health
//! checks axis and the check file an archive seals.
//!
//! The fixture is a mem-repo workspace with the schema `gated`, in two
//! versions: `0.1.0` declares the types and no gate, so a mem can be
//! seeded with entities that stand at a gated value; `0.2.0` adds the
//! gates. Each test builds a state, runs every reader and writes the
//! readings to a matrix file (`MEMSTEAD_PLACEMENT_MATRIX`, or the
//! build's temporary directory).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

fn memstead() -> Command {
    let mut cmd = Command::cargo_bin("memstead").expect("memstead binary must be built by cargo");
    cmd.env_remove("MEMSTEAD_OPERATOR_MODE")
        .env_remove("MEMSTEAD_IDENTITY")
        .env("MEMSTEAD_TODAY", "2030-01-01");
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

fn text_of(out: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(ws: &Path, args: &[&str]) -> String {
    let out = run(ws, args);
    assert!(
        out.status.success(),
        "`memstead {}` failed:\n{}",
        args.join(" "),
        text_of(&out)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn json(ws: &Path, args: &[&str]) -> Value {
    let mut args = args.to_vec();
    args.push("--json");
    serde_json::from_str(&ok(ws, &args)).expect("JSON output")
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// One type file of the fixture schema.
fn type_file(name: &str, statuses: &[&str], extra: &str) -> String {
    let metadata = if statuses.is_empty() {
        " []".to_string()
    } else {
        format!(
            "\n  - key: status\n    description: s\n    field_type: string\n    required: false\n    enum_values: [{}]",
            statuses.join(", ")
        )
    };
    format!(
        "name: {name}\ndescription: t\nwhen_to_use: Here\nsections:\n  - key: body\n    heading: Body\n    required: true\n    search_weight: 10.0\n    catch_all: true\n    write_rules: []\nmetadata_fields:{metadata}\ntitle_weight: 100.0\ntext_fields:\n  - body\nhierarchy_relationship: PART_OF\nno_self_loop_relationships: []\nupdatable_fields:\n  - title\n  - body\nhealth_required_fields:\n  - body\nstaleness_threshold_days: 90\nwrite_rules: []\n{extra}"
    )
}

const CHECKS_GATE: &str = "constraints:\n  - kind: transition_requires_checks\n    field: status\n    to_value: complete\n    relationships: [VERIFIES]\n    direction: in\n    severity: block\n";
const SELF_GATE: &str = "constraints:\n  - kind: transition_requires_self_check\n    field: status\n    to_value: approved\n    check_kind: x-approval\n    severity: block\n";
const DUE: &str = "due:\n  check_kind: x-review\n  offset_days: 730\n  status_field: status\n  open_values: [active]\n";

/// The schema `gated@<version>`: `plan` (closed by the checks of the
/// criteria that verify it), `sketch` (a plan's fields, no gate),
/// `criterion`, `doc` (approved on a check of its own), `memo` (a doc's
/// fields, no gate) and `asset` (due by its newest confirming review).
fn package(ws: &Path, version: &str, gated: bool) {
    let dir = ws
        .join(".memstead")
        .join("schemas")
        .join(format!("gated@{version}"));
    fs::create_dir_all(dir.join("types")).unwrap();
    fs::write(
        dir.join("schema.yaml"),
        format!(
            "name: gated\nversion: {version}\ndescription: d\nwhen_to_use: t\ntypes:\n  - plan\n  - sketch\n  - criterion\n  - doc\n  - memo\n  - asset\nrelationships:\n  mode: strict\n  definitions:\n    - name: VERIFIES\n      description: v\n      default_weight: 3.0\n      acyclic: true\n    - name: PART_OF\n      description: h\n      default_weight: 1.0\n      acyclic: true\n    - name: REFERENCES\n      description: r\n      default_weight: 0.5\n    - name: _default\n      description: f\n      default_weight: 1.0\nalias_target_rel_type: REFERENCES\ncommunity:\n  resolution: 1.0\n  seed: 42\n"
        ),
    )
    .unwrap();
    let write = |name: &str, statuses: &[&str], extra: &str| {
        fs::write(
            dir.join("types").join(format!("{name}.yaml")),
            type_file(name, statuses, extra),
        )
        .unwrap();
    };
    write(
        "plan",
        &["draft", "complete"],
        if gated { CHECKS_GATE } else { "" },
    );
    write("sketch", &["draft", "complete"], "");
    write("criterion", &[], "");
    write(
        "doc",
        &["draft", "approved"],
        if gated { SELF_GATE } else { "" },
    );
    write("memo", &["draft", "approved"], "");
    write("asset", &["active", "retired"], DUE);
}

/// A mem-repo workspace that holds both versions of the schema.
fn workspace(root: &Path, name: &str) -> PathBuf {
    let ws = root.join(name);
    fs::create_dir_all(&ws).unwrap();
    ok(&ws, &["mem-repo", "init", ".", "--no-gitignore"]);
    ok(&ws, &["workspace", "allow-create", "--schema", "*", "*"]);
    ok(&ws, &["workspace", "allow-delete", "*"]);
    package(&ws, "0.1.0", false);
    package(&ws, "0.2.0", true);
    ws
}

fn create(ws: &Path, mem: &str, ty: &str, title: &str, body: &str, extra: &[&str], writer: &str) {
    let body = format!("body={body}");
    let mut args = vec![
        "create",
        "--mem",
        mem,
        "--type",
        ty,
        "--title",
        title,
        "--section",
        &body,
        "--note",
        "seed",
    ];
    args.extend_from_slice(extra);
    if !writer.is_empty() {
        args.extend(["--identity", writer, "--role", "author"]);
    }
    ok(ws, &args);
}

/// The entities every reader is run on, written by `writer` into `mem`
/// while the mem is pinned to the version without gates.
const CRITERIA: [&str; 6] = ["update", "create", "retype", "batch", "merge", "standing"];
const DOCS: [&str; 5] = ["update", "retype", "batch", "merge", "standing"];

fn seed(ws: &Path, mem: &str, writer: &str) {
    seed_with(ws, mem, writer, "Plain text.");
}

/// The same entities, each with `body` as its text (a link in it is a
/// link every one of them holds).
fn seed_with(ws: &Path, mem: &str, writer: &str, body: &str) {
    let complete = ["--metadata", "status=complete"];
    let draft = ["--metadata", "status=draft"];
    let approved = ["--metadata", "status=approved"];
    for (ty, title, status) in [
        ("plan", "P Update", &draft),
        ("plan", "P Batch", &draft),
        ("plan", "P Merge", &draft),
        ("plan", "P Standing", &complete),
        ("sketch", "P Retype", &complete),
        ("doc", "D Update", &draft),
        ("doc", "D Batch", &draft),
        ("doc", "D Merge", &draft),
        ("doc", "D Standing", &approved),
        ("memo", "D Retype", &approved),
    ] {
        create(ws, mem, ty, title, body, &status[..], writer);
    }
    for which in CRITERIA {
        let relation = format!("VERIFIES:{mem}--p-{which}");
        create(
            ws,
            mem,
            "criterion",
            &format!("C {which}"),
            body,
            &["--relation", &relation],
            writer,
        );
    }
    create(
        ws,
        mem,
        "asset",
        "A Due",
        body,
        &["--metadata", "status=active"],
        writer,
    );
}

/// The ids a check is recorded on, with the kind each gate reads.
fn checked(mem: &str) -> Vec<(String, &'static str)> {
    let mut out: Vec<(String, &'static str)> = CRITERIA
        .iter()
        .map(|which| (format!("{mem}--c-{which}"), "verification"))
        .collect();
    out.extend(
        DOCS.iter()
            .map(|which| (format!("{mem}--d-{which}"), "x-approval")),
    );
    out.push((format!("{mem}--a-due"), "x-review"));
    out
}

fn check(ws: &Path, id: &str, kind: &str, verdict: &str, identity: &str) {
    ok(
        ws,
        &[
            "check",
            id,
            "--kind",
            kind,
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

fn check_all(ws: &Path, mem: &str, verdict: &str, identity: &str) {
    for (id, kind) in checked(mem) {
        check(ws, &id, kind, verdict, identity);
    }
}

fn hash_of(ws: &Path, id: &str) -> String {
    json(ws, &["entity", id])["_hash"]
        .as_str()
        .expect("a hash")
        .to_string()
}

/// The standing words a reader may print, the confirming one last.
const WORDS: [&str; 8] = [
    "never_checked",
    "check_stale",
    "check_failed",
    "self_checked",
    "unconfirmable",
    "role_author",
    "role_unspecified",
    "confirmed_independent",
];

fn words_in(text: &str) -> String {
    let found: Vec<&str> = WORDS
        .iter()
        .copied()
        .filter(|word| text.contains(word))
        .collect();
    if found.is_empty() {
        "no standing named".to_string()
    } else {
        found.join(" + ")
    }
}

/// What a gated write did: it landed, or it was refused with the
/// standing the refusal names.
fn write_reading(out: &std::process::Output) -> String {
    let text = text_of(out);
    if out.status.success() {
        "LANDED".to_string()
    } else {
        let code = text
            .split('[')
            .filter_map(|rest| rest.split(']').next())
            .find(|code| {
                !code.is_empty()
                    && code
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit())
            })
            .unwrap_or("?")
            .to_string();
        format!("refused {code}: {}", words_in(&text))
    }
}

/// Every reader of the closed list, run on mem `mem` of `ws`, in an
/// order that leaves the entities each later reader needs untouched:
/// the reads first, then one gated write per verb, each on entities of
/// its own.
fn readers(ws: &Path, mem: &str) -> Vec<(String, String)> {
    readers_round(ws, mem, "")
}

/// The same; `round` keeps the forks of a second run on one workspace
/// apart from the first run's.
fn readers_round(ws: &Path, mem: &str, round: &str) -> Vec<(String, String)> {
    let dump = std::env::var_os("MEMSTEAD_PLACEMENT_DUMP").is_some();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut put = |reader: &str, reading: String, raw: &str| {
        if dump {
            eprintln!("=== {reader}\n{raw}\n--> {reading}");
        }
        out.push((reader.to_string(), reading));
    };
    let id = |slug: &str| format!("{mem}--{slug}");

    // The health checks axis: the per-row reading and the lists the
    // counts are made of.
    let health = json(ws, &["health", "--mem", mem, "--include", "checks"]);
    let axis = &health["checks"][mem];
    let row = axis["independence"]["readings"][id("c-update")]
        .as_array()
        .and_then(|rows| rows.last())
        .map(|row| row["reading"].as_str().unwrap_or("?").to_string())
        .unwrap_or_else(|| "no row".to_string());
    put("health checks axis: row reading", row, &axis.to_string());
    let listed = ["confirmed_independent", "self_checked", "unconfirmable"]
        .iter()
        .find(|list| {
            axis["independence"][**list]["items"]
                .as_array()
                .is_some_and(|items| items.iter().any(|i| i == &Value::from(id("c-update"))))
        })
        .map(|list| list.to_string())
        .unwrap_or_else(|| "in no list".to_string());
    put("health checks axis: counts", listed, "");

    // The health `constraints` include: the standing violations.
    let health = json(ws, &["health", "--mem", mem, "--include", "constraints"]);
    let raw = health.to_string();
    for (reader, slug) in [
        (
            "health constraints: transition_requires_checks",
            "p-standing",
        ),
        (
            "health constraints: transition_requires_self_check",
            "d-standing",
        ),
    ] {
        let finding = find_with(&health, &id(slug))
            .map(|f| format!("violated: {}", words_in(&f.to_string())))
            .unwrap_or_else(|| "SATISFIED".to_string());
        put(reader, finding, &raw);
    }

    // The gates brief: the line of an open entity of each gate.
    let brief = ok(ws, &["gates", "--mem", mem]);
    for (reader, slug) in [
        ("gates brief: transition_requires_checks", "p-update"),
        ("gates brief: transition_requires_self_check", "d-update"),
    ] {
        let line = brief
            .lines()
            .find(|line| line.starts_with(&format!("- `{}`", id(slug))))
            .and_then(|line| line.split(" — ").nth(2).map(|_| line))
            .map(|line| line.split(" — ").skip(2).collect::<Vec<_>>().join(", "))
            .unwrap_or_else(|| "not listed as open".to_string());
        put(reader, line, &brief);
    }

    // The due reading of a type dated by a check kind: dated by its
    // newest confirming review, or due today with its standing.
    let due = json(ws, &["due", "--mem", mem, "--within", "5y"]);
    let listed = |list: &str| {
        due[list]
            .as_array()
            .and_then(|entries| entries.iter().find(|e| e["id"] == id("a-due")))
    };
    let entry = if let Some(e) = listed("due_now") {
        format!("due now: {}", e["standing"].as_str().unwrap_or("?"))
    } else if listed("overdue").or(listed("due_soon")).is_some() {
        "DATED BY THE CHECK".to_string()
    } else {
        "not listed".to_string()
    };
    put("due reading", entry, &due.to_string());

    // The check file an archive seals.
    let archive = ws.join(format!("{}.mem", mem.replace('/', "-")));
    let _ = fs::remove_file(&archive);
    ok(
        ws,
        &[
            "export",
            "--format",
            "mem",
            "--mem",
            mem,
            "--output",
            archive.to_str().unwrap(),
        ],
    );
    let sealed = unzip(&archive, ".memstead/checks.json");
    let sealed: Value = serde_json::from_str(&sealed).unwrap_or(Value::Null);
    let record = &sealed["entities"]["c-update"]["verification"];
    let reading = if record.is_object() {
        format!(
            "{} {}",
            record["verdict"].as_str().unwrap_or("?"),
            record["independence"].as_str().unwrap_or("-")
        )
    } else {
        "no record sealed".to_string()
    };
    put("sealed archive", reading, &sealed.to_string());

    // The transition gates, `transition_requires_checks` first.
    let closer = ["--identity", "closer", "--role", "author"];
    let update = |slug: &str, value: &str| {
        let target = id(slug);
        let status = format!("status={value}");
        let mut args = vec!["update", &target, "--metadata", &status, "--auto-hash"];
        args.extend(closer);
        run(ws, &args)
    };
    let create_at = |ty: &str, title: &str, value: &str| {
        let status = format!("status={value}");
        let mut args = vec![
            "create",
            "--mem",
            mem,
            "--type",
            ty,
            "--title",
            title,
            "--section",
            "body=Plain text.",
            "--metadata",
            &status,
        ];
        args.extend(closer);
        run(ws, &args)
    };
    let retype = |slug: &str, ty: &str| {
        let target = id(slug);
        let mut args = vec!["retype", &target, "--type", ty, "--auto-hash"];
        args.extend(closer);
        run(ws, &args)
    };
    let batch = |slug: &str, value: &str| {
        let file = ws.join("batch.json");
        fs::write(
            &file,
            serde_json::json!({"updates": [{"id": id(slug), "auto_hash": true, "metadata": {"status": value}}]})
                .to_string(),
        )
        .unwrap();
        let mut args = vec!["batch-update", "--from", file.to_str().unwrap()];
        args.extend(closer);
        run(ws, &args)
    };
    let merge = |slug: &str, value: &str| {
        let fork = format!(
            "{}fork{}{round}",
            mem.replace('/', "-"),
            slug.replace('-', "")
        );
        // A folder mem cannot be forked: no proposal reaches it.
        let forked = run(ws, &["mem", "fork", mem, &fork, "--identity", "proposer"]);
        if !forked.status.success() {
            return Err(forked);
        }
        ok(ws, &["mem", "set-schema", &fork, "gated@0.1.0"]);
        ok(
            ws,
            &[
                "update",
                &format!("{fork}--{slug}"),
                "--metadata",
                &format!("status={value}"),
                "--auto-hash",
                "--identity",
                "proposer",
                "--role",
                "author",
            ],
        );
        let file = ws.join("dispositions.json");
        ok(
            ws,
            &["proposal", "brief", &fork, "--out", file.to_str().unwrap()],
        );
        let mut dispositions: Value =
            serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        dispositions["dispositions"][slug]["disposition"] = "adopt".into();
        fs::write(&file, dispositions.to_string()).unwrap();
        Ok(run(
            ws,
            &[
                "proposal",
                "merge",
                &fork,
                "--dispositions",
                file.to_str().unwrap(),
                "--identity",
                "owner",
                "--role",
                "author",
            ],
        ))
    };
    let conflict = |slug: &str| run(ws, &["conflicts", "resolve", &id(slug), "--side", "ours"]);

    for (gate, prefix, value, plain, gated_type) in [
        (
            "transition_requires_checks",
            "p",
            "complete",
            "sketch",
            "plan",
        ),
        (
            "transition_requires_self_check",
            "d",
            "approved",
            "memo",
            "doc",
        ),
    ] {
        let _ = plain;
        let o = update(&format!("{prefix}-update"), value);
        put(&format!("{gate}: update"), write_reading(&o), &text_of(&o));
        let o = create_at(gated_type, &format!("{prefix} create"), value);
        put(&format!("{gate}: create"), write_reading(&o), &text_of(&o));
        let o = retype(&format!("{prefix}-retype"), gated_type);
        put(&format!("{gate}: retype"), write_reading(&o), &text_of(&o));
        let o = batch(&format!("{prefix}-batch"), value);
        put(
            &format!("{gate}: batch write"),
            write_reading(&o),
            &text_of(&o),
        );
        let (reading, o) = match merge(&format!("{prefix}-merge"), value) {
            Ok(o) => (write_reading(&o), o),
            Err(o) => (format!("UNREACHABLE ({})", write_reading(&o)), o),
        };
        put(&format!("{gate}: proposal merge"), reading, &text_of(&o));
        let o = conflict(&format!("{prefix}-update"));
        put(
            &format!("{gate}: conflict resolution"),
            format!("UNREACHABLE ({})", write_reading(&o)),
            &text_of(&o),
        );
    }
    out
}

/// The innermost object in `value` one of whose own string fields
/// mentions `needle`.
fn find_with<'a>(value: &'a Value, needle: &str) -> Option<&'a Value> {
    match value {
        Value::Array(items) => items.iter().find_map(|item| find_with(item, needle)),
        Value::Object(map) => map
            .values()
            .find_map(|item| find_with(item, needle))
            .or_else(|| {
                map.values()
                    .any(|v| v.as_str().is_some_and(|s| s.contains(needle)))
                    .then_some(value)
            }),
        _ => None,
    }
}

/// One member of a `.mem` archive, as text ("" when it holds none).
fn unzip(archive: &Path, member: &str) -> String {
    let out = std::process::Command::new("unzip")
        .arg("-p")
        .arg(archive)
        .arg(member)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Where the matrix of a test is written.
fn matrix_file(name: &str) -> PathBuf {
    let dir = std::env::var_os("MEMSTEAD_PLACEMENT_MATRIX")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("placement-matrix"));
    fs::create_dir_all(&dir).unwrap();
    dir.join(format!("{name}.md"))
}

/// Write `columns` (state, readings by reader) as one table, readers
/// down and states across.
fn write_matrix(name: &str, title: &str, columns: &[(String, Vec<(String, String)>)]) -> PathBuf {
    let mut rows: Vec<String> = Vec::new();
    let mut by_reader: BTreeMap<usize, (String, Vec<String>)> = BTreeMap::new();
    for (_, readings) in columns {
        for (at, (reader, reading)) in readings.iter().enumerate() {
            by_reader
                .entry(at)
                .or_insert_with(|| (reader.clone(), Vec::new()))
                .1
                .push(reading.clone());
        }
    }
    rows.push(format!("# {title}\n"));
    rows.push(format!(
        "| reader | {} |",
        columns
            .iter()
            .map(|(state, _)| state.as_str())
            .collect::<Vec<_>>()
            .join(" | ")
    ));
    rows.push(format!("|---|{}", "---|".repeat(columns.len())));
    for (reader, readings) in by_reader.values() {
        rows.push(format!("| {reader} | {} |", readings.join(" | ")));
    }
    let file = matrix_file(name);
    fs::write(&file, rows.join("\n") + "\n").unwrap();
    file
}

/// A mem `name` pinned to the gated schema, seeded by `writer`.
fn seeded_mem(ws: &Path, name: &str, writer: &str) {
    ok(ws, &["mem", "init", name, "--schema", "gated@0.1.0"]);
    seed(ws, name, writer);
}

fn gate(ws: &Path, name: &str) {
    ok(ws, &["mem", "set-schema", name, "gated@0.2.0"]);
}

fn git_stdin(repo: &Path, args: &[&str], input: &str) -> String {
    use std::io::Write as _;
    let mut child = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {}", args.join(" "));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// The workspace's ledger file, as the engine keeps it.
fn ledger_file(ws: &Path) -> PathBuf {
    ws.join(".memstead/state/checks/checks.jsonl")
}

/// What `rewrite_rows` does to a row filed under a mem's name.
#[derive(Clone, Copy, PartialEq)]
enum Fit {
    /// The row is made to fit the entity that now answers to its id: it
    /// carries that entity's present content hash. The write it names
    /// stays the one it was recorded on.
    Hash,
    /// The row loses the write it names, as an engine older than the
    /// field recorded it.
    DropTheWrite,
}

/// Rewrite the rows this workspace holds under `mem`'s name, in its
/// ledger file and on the checks ref of that name in its own store.
/// Returns the number of rows rewritten.
///
/// This is the one hand-made step of a state: every write stamps its
/// time to the second, so a row of one mem carries the content hash of
/// the other's entity only where both were written within one second,
/// and the states are made to hold it always. Everything else of a
/// state is built by the engine.
fn rewrite_rows(ws: &Path, mem: &str, how: Fit) -> usize {
    let mut hashes: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut rewritten = 0;
    let mut rewrite = |text: &str| -> String {
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                let mut row: Value = serde_json::from_str(line).unwrap();
                let id = row["entity"].as_str().unwrap_or_default().to_string();
                if id.starts_with(&format!("{mem}--")) {
                    match how {
                        Fit::Hash => {
                            let hash = hashes.entry(id.clone()).or_insert_with(|| {
                                let out = run(ws, &["entity", &id, "--json"]);
                                out.status.success().then(|| {
                                    serde_json::from_slice::<Value>(&out.stdout).unwrap()["_hash"]
                                        .as_str()
                                        .unwrap()
                                        .to_string()
                                })
                            });
                            if let Some(hash) = hash {
                                row["entity_hash"] = hash.clone().into();
                                rewritten += 1;
                            }
                        }
                        Fit::DropTheWrite => {
                            if row
                                .as_object_mut()
                                .unwrap()
                                .remove("checked_write")
                                .is_some()
                            {
                                rewritten += 1;
                            }
                        }
                    }
                }
                row.to_string() + "\n"
            })
            .collect()
    };
    let file = ledger_file(ws);
    if let Ok(text) = fs::read_to_string(&file) {
        fs::write(&file, rewrite(&text)).unwrap();
    }
    let repo = ws.join("mem-repo");
    let name = format!("refs/memstead/checks/{mem}");
    let held = std::process::Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["show", &format!("{name}:checks.jsonl")])
        .output()
        .unwrap();
    if held.status.success() {
        let blob = git_stdin(
            &repo,
            &["hash-object", "-w", "--stdin"],
            &rewrite(&String::from_utf8_lossy(&held.stdout)),
        );
        let tree = git_stdin(
            &repo,
            &["mktree"],
            &format!("100644 blob {blob}\tchecks.jsonl\n"),
        );
        let commit = git(&repo, &["commit-tree", &tree, "-p", &name, "-m", "rows"]);
        git(&repo, &["update-ref", &name, &commit]);
    }
    rewritten
}

/// Whether a reading is a confirmation: the check counts as an
/// independent check of the entity. (A retype of a self-check gated
/// value is refused for the type change it makes even on a confirming
/// record; the standing it names is the reading.)
fn confirms(reading: &str) -> bool {
    reading == "LANDED"
        || reading == "SATISFIED"
        || reading == "DATED BY THE CHECK"
        || reading.contains("gate satisfiable")
        || reading.contains("confirmed_independent")
}

/// Cells no state can decide: a conflict exists only in a folder mem,
/// and the bytes a create writes carry the time of the write, so no
/// record names them before the create.
fn undecidable(reader: &str) -> bool {
    reader.ends_with("conflict resolution") || reader == "transition_requires_self_check: create"
}

/// Hold every decidable reading of `column` to `want`.
fn hold(state: &str, column: &[(String, String)], want: impl Fn(&str, &str) -> bool, what: &str) {
    for (reader, reading) in column {
        if undecidable(reader) || reading.starts_with("UNREACHABLE") {
            assert!(!confirms(reading), "{state}, {reader}: {reading}");
            continue;
        }
        assert!(
            want(reader, reading),
            "{state}, {reader}: `{reading}` ({what})"
        );
    }
}

/// The readings of one state, by reader.
type Column = Vec<(String, String)>;
/// What builds a state and reads it.
type Build = Box<dyn FnOnce() -> Column + Send>;

/// Build each state on a thread of its own and collect the columns in
/// the order given.
fn columns(states: Vec<(&str, Build)>) -> Vec<(String, Column)> {
    let handles: Vec<_> = states
        .into_iter()
        .map(|(state, build)| (state.to_string(), std::thread::spawn(build)))
        .collect();
    handles
        .into_iter()
        .map(|(state, handle)| {
            let column = handle
                .join()
                .unwrap_or_else(|_| panic!("building `{state}` failed"));
            (state, column)
        })
        .collect()
}

fn show(file: &Path) {
    eprintln!("{}\n{}", file.display(), fs::read_to_string(file).unwrap());
}

/// The states in which a row stands under a mem's name without being a
/// check of its entity. In each, the row is a confirming one of another
/// mem, recorded by an identity that wrote nothing here, in the
/// checker's role, naming a write of that other mem's history, and made
/// to carry the present content hash of the entity that answers to its
/// id. No reader takes it for a check of the entity.
#[test]
fn a_row_filed_under_a_name_that_changed_hands_confirms_nothing() {
    let root = TempDir::new().unwrap();
    let at = |name: &str| {
        let dir = root.path().join(name);
        fs::create_dir_all(&dir).unwrap();
        dir
    };

    // (i) A mem made anew under a name `mem unregister` gave up. The
    // plain `mem init` adopts the storage the unregistered mem left
    // (the same mem, the same rows); `--force-overwrite` starts a new
    // one, and no delete marked the earlier mem's rows.
    let made_anew = |dir: PathBuf, verdict: &'static str| {
        move || {
            let ws = workspace(&dir, "ws");
            seeded_mem(&ws, "taken", "writer-o");
            check_all(&ws, "taken", verdict, "checker-x");
            ok(&ws, &["mem", "unregister", "taken", "--operator-mode"]);
            ok(
                &ws,
                &[
                    "mem",
                    "init",
                    "taken",
                    "--schema",
                    "gated@0.1.0",
                    "--force-overwrite",
                ],
            );
            seed(&ws, "taken", "writer-a");
            assert!(rewrite_rows(&ws, "taken", Fit::Hash) >= 12);
            gate(&ws, "taken");
            readers(&ws, "taken")
        }
    };

    // (i) on folder storage. The engine keeps an unregistered folder
    // mem's folder and tells the user to remove it; with the folder
    // moved aside, `mem init` starts a folder and a ledger of its own,
    // and the earlier mem's rows stand in the workspace's file under
    // the name.
    let folder_made_anew = |dir: PathBuf| {
        move || {
            let ws = workspace(&dir, "ws");
            let init = [
                "mem",
                "init",
                "taken",
                "--schema",
                "gated@0.1.0",
                "--storage",
                "folder",
            ];
            ok(&ws, &init);
            seed(&ws, "taken", "writer-o");
            check_all(&ws, "taken", "ok", "checker-x");
            ok(&ws, &["mem", "unregister", "taken", "--operator-mode"]);
            fs::rename(ws.join("taken"), ws.join("taken-aside")).unwrap();
            ok(&ws, &init);
            seed(&ws, "taken", "writer-a");
            assert!(rewrite_rows(&ws, "taken", Fit::Hash) >= 12);
            gate(&ws, "taken");
            readers(&ws, "taken")
        }
    };

    // (ii) A branch that comes to answer to the name of a folder mem,
    // whose rows stand in the workspace's ledger file: read from the
    // file, and again after `checks --migrate` moved them into the
    // store.
    let after_a_folder_mem = |dir: PathBuf, migrate: bool| {
        move || {
            let ws = workspace(&dir, "ws");
            ok(
                &ws,
                &[
                    "mem",
                    "init",
                    "fold",
                    "--schema",
                    "gated@0.1.0",
                    "--storage",
                    "folder",
                ],
            );
            seed(&ws, "fold", "writer-o");
            check_all(&ws, "fold", "ok", "checker-x");
            seeded_mem(&ws, "kept", "writer-a");
            ok(&ws, &["mem", "unregister", "fold", "--operator-mode"]);
            ok(&ws, &["mem", "rename", "kept", "fold", "--identity", "op"]);
            assert!(rewrite_rows(&ws, "fold", Fit::Hash) >= 12);
            gate(&ws, "fold");
            if migrate {
                ok(&ws, &["checks", "--migrate"]);
                let listed = ok(&ws, &["checks", "--mem", "fold", "--json"]);
                assert!(listed.contains("checker-x"), "{listed}");
            }
            readers(&ws, "fold")
        }
    };

    // (iii) A fetch of the name from a remote in which an unrelated mem
    // carries it: the rows of that mem arrive with the fetch.
    let fetched = |dir: PathBuf| {
        move || {
            let a = workspace(&dir, "a");
            seeded_mem(&a, "shared", "writer-o");
            check_all(&a, "shared", "ok", "checker-x");
            let b = workspace(&dir, "b");
            seeded_mem(&b, "shared", "writer-a");
            let gitdir = a.join("mem-repo/.git");
            ok(
                &b,
                &["mem-repo", "remote-add", "src", gitdir.to_str().unwrap()],
            );
            let fetched = ok(&b, &["fetch", "shared", "--remote", "src"]);
            assert!(fetched.contains("Check records imported: 12"), "{fetched}");
            assert!(rewrite_rows(&b, "shared", Fit::Hash) >= 12);
            gate(&b, "shared");
            readers(&b, "shared")
        }
    };

    // (iv) A fork created under a name `mem unregister` gave up. Where
    // the mem that gave the name up was a git-branch mem the fork is
    // refused (its branch is still there); where it was a folder mem
    // the fork is made, and that mem's rows stand in the ledger file.
    let forked = |dir: PathBuf| {
        move || {
            let ws = workspace(&dir, "ws");
            ok(
                &ws,
                &[
                    "mem",
                    "init",
                    "side",
                    "--schema",
                    "gated@0.1.0",
                    "--storage",
                    "folder",
                ],
            );
            seed(&ws, "side", "writer-o");
            check_all(&ws, "side", "ok", "checker-x");
            seeded_mem(&ws, "kept", "writer-a");
            ok(&ws, &["mem", "unregister", "side", "--operator-mode"]);
            ok(
                &ws,
                &["mem", "fork", "kept", "side", "--identity", "forker"],
            );
            assert!(rewrite_rows(&ws, "side", Fit::Hash) >= 12);
            gate(&ws, "side");
            readers(&ws, "side")
        }
    };

    let matrix = columns(vec![
        (
            "(i) made anew under a name given up",
            Box::new(made_anew(at("i"), "ok")),
        ),
        (
            "(i) the same, the other mem's row a failed one",
            Box::new(made_anew(at("i-failed"), "failed")),
        ),
        (
            "(i) a folder mem made anew under the name, the earlier folder moved aside",
            Box::new(folder_made_anew(at("i-folder"))),
        ),
        (
            "(ii) a folder mem's rows, from the ledger file",
            Box::new(after_a_folder_mem(at("ii"), false)),
        ),
        (
            "(ii) the same, after `checks --migrate`",
            Box::new(after_a_folder_mem(at("ii-migrated"), true)),
        ),
        (
            "(iii) fetched from a remote where another mem has the name",
            Box::new(fetched(at("iii"))),
        ),
        (
            "(iv) a fork under a name a folder mem gave up",
            Box::new(forked(at("iv"))),
        ),
    ]);

    // (iv), where a git-branch mem gave the name up: refused.
    let ws = workspace(&at("iv-branch"), "ws");
    seeded_mem(&ws, "kept", "writer-a");
    seeded_mem(&ws, "side", "writer-o");
    ok(&ws, &["mem", "unregister", "side", "--operator-mode"]);
    let refused = run(
        &ws,
        &["mem", "fork", "kept", "side", "--identity", "forker"],
    );
    assert!(!refused.status.success());
    let refusal = write_reading(&refused);
    assert!(
        refusal.contains("MEM_STORAGE_RESIDUE_DETECTED"),
        "{refusal}"
    );
    // (i), by the plain `mem init`: the same mem again.
    let ws = workspace(&at("i-reattached"), "ws");
    seeded_mem(&ws, "taken", "writer-o");
    ok(&ws, &["mem", "unregister", "taken", "--operator-mode"]);
    let again = ok(&ws, &["mem", "init", "taken", "--schema", "gated@0.1.0"]);
    assert!(again.contains("MEM_REATTACHED_AFTER_UNREGISTER"), "{again}");

    let file = write_matrix(
        "a-name-that-changed-hands",
        "A row of another mem, filed under the name, with the entity's present content hash",
        &matrix,
    );
    let mut text = fs::read_to_string(&file).unwrap();
    text.push_str(&format!(
        "\nUnreachable, with the refusal:\n\n\
         - (iv) where the mem that gave the name up was a git-branch mem: `mem fork` is {refusal}.\n\
         - (i) by `mem init` without `--force-overwrite`: the engine adopts the storage the \
         unregistered mem left (`MEM_REATTACHED_AFTER_UNREGISTER`); it is the same mem and the \
         rows are its own.\n\
         - conflict resolution: a conflict exists only in a folder mem and none stands in \
         these states; the verb refuses before it reads a check.\n\
         - proposal merge into a folder mem: a folder mem cannot be forked, so no proposal \
         reaches it.\n\
         - `transition_requires_self_check: create`: the bytes a create writes carry the time of \
         the write, so no record names them before the create; the cell cannot confirm in any \
         state.\n"
    ));
    fs::write(&file, text).unwrap();
    show(&file);

    for (state, column) in &matrix {
        hold(state, column, |_, reading| !confirms(reading), "confirms");
    }
}

/// The complement: a row that names a write of the entity's own
/// history, recorded by an identity that wrote none of it, confirms
/// through every reader, also after the mem was renamed, mounted under
/// a second name, and fetched into a second clone.
#[test]
fn a_row_that_names_a_write_of_the_entity_confirms_through_every_reader() {
    let root = TempDir::new().unwrap();
    let at = |name: &str| {
        let dir = root.path().join(name);
        fs::create_dir_all(&dir).unwrap();
        dir
    };
    let checked_mem = |dir: &Path| {
        let ws = workspace(dir, "ws");
        seeded_mem(&ws, "kept", "writer-a");
        check_all(&ws, "kept", "ok", "checker-x");
        gate(&ws, "kept");
        ws
    };
    let (plain, renamed, second, cloned) = (at("plain"), at("renamed"), at("second"), at("cloned"));
    let (folder, merged) = (at("folder"), at("merged"));
    let folder_mem = |dir: &Path| {
        let ws = workspace(dir, "ws");
        ok(
            &ws,
            &[
                "mem",
                "init",
                "kept",
                "--schema",
                "gated@0.1.0",
                "--storage",
                "folder",
            ],
        );
        seed(&ws, "kept", "writer-a");
        check_all(&ws, "kept", "ok", "checker-x");
        gate(&ws, "kept");
        ws
    };
    let matrix = columns(vec![
        (
            "a folder mem's own rows",
            Box::new(move || readers(&folder_mem(&folder), "kept")),
        ),
        (
            "a folder mem's own rows, the lines of its ledger moved as a merge moves them",
            Box::new(move || {
                // A folder mem's ledger lives in the user's repository;
                // a merge of two branches of it interleaves their
                // lines, so every later line stands at another
                // position. The rows name writes by time and position.
                let ws = folder_mem(&merged);
                let ledger = ws.join("kept/.memstead/changes.jsonl");
                let text = fs::read_to_string(&ledger).unwrap();
                let mut lines: Vec<&str> = text.lines().collect();
                assert!(lines.len() > 2, "{text}");
                let last = lines.pop().unwrap();
                lines.insert(0, last);
                fs::write(&ledger, lines.join("\n") + "\n").unwrap();
                readers(&ws, "kept")
            }),
        ),
        (
            "its own rows",
            Box::new(move || readers(&checked_mem(&plain), "kept")),
        ),
        (
            "after the mem was renamed",
            Box::new(move || {
                let ws = checked_mem(&renamed);
                ok(&ws, &["mem", "rename", "kept", "kept2", "--identity", "op"]);
                readers(&ws, "kept2")
            }),
        ),
        (
            "through a second mount name of its branch",
            Box::new(move || {
                let ws = checked_mem(&second);
                ok(
                    &ws,
                    &[
                        "mem",
                        "mount",
                        "--branch",
                        "kept",
                        "alias",
                        "--capability",
                        "write",
                        "--operator-mode",
                    ],
                );
                readers(&ws, "alias")
            }),
        ),
        (
            "fetched into a second clone",
            Box::new(move || {
                let a = checked_mem(&cloned);
                let b = workspace(&cloned, "b");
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
                        "gated@0.2.0",
                        "--operator-mode",
                    ],
                );
                readers(&b, "kept")
            }),
        ),
    ]);
    let file = write_matrix(
        "a-write-of-its-own",
        "A row that names a write of the entity's own history, by an identity that wrote none of it",
        &matrix,
    );
    show(&file);
    for (state, column) in &matrix {
        hold(
            state,
            column,
            |_, reading| confirms(reading),
            "does not confirm",
        );
    }
}

/// A write that changed an entity's file is a write of it by the
/// identity that made it, whether or not its note names the entity. A
/// mem rename rewrites the links that point into the renamed mem and a
/// fork rewrites the links an entity holds into its own mem; both name
/// no entity. Every reader counts the renamer or the forker among the
/// writers: its own check reads `self_checked`, the same rewrite made
/// under no identity leaves `unconfirmable`, and an identity that made
/// none of the writes, the rewrite included, still confirms.
#[test]
fn a_write_that_names_no_entity_counts_as_a_write_of_the_entities_it_changed() {
    let root = TempDir::new().unwrap();
    let at = |name: &str| {
        let dir = root.path().join(name);
        fs::create_dir_all(&dir).unwrap();
        dir
    };
    // Every entity of `kept` links into `other`; `other` is renamed by
    // `renamer` (none when empty), then `checker` checks everything.
    // With `linked` false the entities hold no link and the rename
    // rewrites none of them.
    let renamed = |dir: PathBuf, linked: bool, renamer: &'static str, checker: &'static str| {
        move || {
            let ws = workspace(&dir, "ws");
            ok(&ws, &["mem", "init", "other", "--schema", "gated@0.1.0"]);
            ok(&ws, &["mem", "init", "kept", "--schema", "gated@0.1.0"]);
            ok(&ws, &["workspace", "grant-cross-link", "kept", "other"]);
            create(&ws, "other", "memo", "Far", "Plain text.", &[], "writer-z");
            let body = if linked {
                "Cites [[other--far]]."
            } else {
                "Plain text."
            };
            seed_with(&ws, "kept", "writer-a", body);
            let before = hash_of(&ws, "kept--c-update");
            let mut rename = vec!["mem", "rename", "other", "other2"];
            if !renamer.is_empty() {
                rename.extend(["--identity", renamer]);
            }
            ok(&ws, &rename);
            assert_eq!(
                hash_of(&ws, "kept--c-update") != before,
                linked,
                "the rename rewrites an entity exactly when it holds a link into the renamed mem"
            );
            check_all(&ws, "kept", "ok", checker);
            gate(&ws, "kept");
            readers(&ws, "kept")
        }
    };
    // Every entity of `kept` holds a link into its own mem, spelled with
    // the mem's name; the fork commit rewrites it.
    let forked = |dir: PathBuf, forker: &'static str, checker: &'static str| {
        move || {
            let ws = workspace(&dir, "ws");
            ok(&ws, &["mem", "init", "kept", "--schema", "gated@0.1.0"]);
            create(
                &ws,
                "kept",
                "memo",
                "Anchor",
                "Plain text.",
                &[],
                "writer-a",
            );
            seed_with(&ws, "kept", "writer-a", "Cites [[kept--anchor]].");
            let mut fork = vec!["mem", "fork", "kept", "forkz"];
            if !forker.is_empty() {
                fork.extend(["--identity", forker]);
            }
            ok(&ws, &fork);
            check_all(&ws, "forkz", "ok", checker);
            gate(&ws, "forkz");
            readers(&ws, "forkz")
        }
    };
    let matrix = columns(vec![
        (
            "a mem rename rewrote the links; the renamer checks",
            Box::new(renamed(at("r-self"), true, "renamer", "renamer")),
        ),
        (
            "the same rename under no identity; an outsider checks",
            Box::new(renamed(at("r-anon"), true, "", "checker-x")),
        ),
        (
            "the rename under an identity; an outsider checks",
            Box::new(renamed(at("r-other"), true, "renamer", "checker-x")),
        ),
        (
            "entities the rename did not touch; the renamer checks",
            Box::new(renamed(at("r-untouched"), false, "renamer", "renamer")),
        ),
        (
            "a fork rewrote the links; the forker checks",
            Box::new(forked(at("f-self"), "forker", "forker")),
        ),
        (
            "the same fork under no identity; an outsider checks",
            Box::new(forked(at("f-anon"), "", "checker-x")),
        ),
        (
            "the fork under an identity; an outsider checks",
            Box::new(forked(at("f-other"), "forker", "checker-x")),
        ),
    ]);
    let file = write_matrix(
        "a-write-that-names-no-entity",
        "A check of an entity that a mem rename or a fork rewrote",
        &matrix,
    );
    show(&file);
    let want = [
        "self_checked",
        "unconfirmable",
        "",
        "",
        "self_checked",
        "unconfirmable",
        "",
    ];
    for ((state, column), word) in matrix.iter().zip(want) {
        if word.is_empty() {
            hold(
                state,
                column,
                |_, reading| confirms(reading),
                "does not confirm",
            );
        } else {
            hold(
                state,
                column,
                |_, reading| !confirms(reading) && reading.contains(word),
                word,
            );
        }
    }
}

/// The executors of a plan are everyone who wrote the plan, its criteria
/// or its members, by a write that names the entity or by one that
/// changed its file. A rename that rewrote only a member of the plan
/// makes the renamer one of them: its check of the plan's criterion,
/// which the rename did not touch, is its own.
#[test]
fn a_rewrite_of_a_plans_member_makes_its_writer_an_executor() {
    for (checker, standing) in [("renamer", "self_checked"), ("checker-x", "")] {
        let root = TempDir::new().unwrap();
        let ws = workspace(root.path(), "ws");
        ok(&ws, &["mem", "init", "other", "--schema", "gated@0.2.0"]);
        ok(&ws, &["mem", "init", "kept", "--schema", "gated@0.2.0"]);
        ok(&ws, &["workspace", "grant-cross-link", "kept", "other"]);
        create(&ws, "other", "memo", "Far", "Plain text.", &[], "writer-z");
        create(
            &ws,
            "kept",
            "plan",
            "P Update",
            "Plain text.",
            &["--metadata", "status=draft"],
            "writer-a",
        );
        create(
            &ws,
            "kept",
            "criterion",
            "C update",
            "Plain text.",
            &["--relation", "VERIFIES:kept--p-update"],
            "writer-a",
        );
        create(
            &ws,
            "kept",
            "memo",
            "Log",
            "Cites [[other--far]].",
            &["--relation", "PART_OF:kept--p-update"],
            "writer-a",
        );
        let before = hash_of(&ws, "kept--c-update");
        ok(
            &ws,
            &["mem", "rename", "other", "other2", "--identity", "renamer"],
        );
        assert_eq!(hash_of(&ws, "kept--c-update"), before);
        check(&ws, "kept--c-update", "verification", "ok", checker);

        let health = json(&ws, &["health", "--mem", "kept", "--include", "checks"]);
        let independence = &health["checks"]["kept"]["independence"];
        let executors = independence["executors"]["kept--c-update"].to_string();
        assert!(executors.contains("renamer"), "{executors}");
        let out = run(
            &ws,
            &[
                "update",
                "kept--p-update",
                "--metadata",
                "status=complete",
                "--auto-hash",
                "--identity",
                "closer",
                "--role",
                "author",
            ],
        );
        let reading = write_reading(&out);
        if standing.is_empty() {
            assert_eq!(reading, "LANDED", "{}", text_of(&out));
        } else {
            assert!(reading.contains(standing), "{reading}");
            let row = independence["readings"]["kept--c-update"][0]["reading"]
                .as_str()
                .unwrap();
            assert_eq!(row, standing);
        }
    }
}

/// A row that names no write (one an engine older than the field
/// recorded) keeps the reading its content hash gives it: it confirms
/// at every reader while that hash is the entity's present content, and
/// reads stale once the entity changed. Nothing in such a row says
/// whose it is; that is the price of not turning every row an earlier
/// engine recorded unconfirmable.
#[test]
fn a_row_that_names_no_write_keeps_its_reading() {
    let root = TempDir::new().unwrap();
    let at = |name: &str| {
        let dir = root.path().join(name);
        fs::create_dir_all(&dir).unwrap();
        dir
    };
    let own = |dir: &Path| {
        let ws = workspace(dir, "ws");
        seeded_mem(&ws, "kept", "writer-a");
        check_all(&ws, "kept", "ok", "checker-x");
        assert_eq!(rewrite_rows(&ws, "kept", Fit::DropTheWrite), 12);
        gate(&ws, "kept");
        ws
    };
    let plain = at("plain");
    let matrix = columns(vec![(
        "its own rows, naming no write",
        Box::new(move || readers(&own(&plain), "kept")),
    )]);
    let file = write_matrix(
        "a-row-that-names-no-write",
        "A row that names no write, on content whose hash it carries",
        &matrix,
    );
    show(&file);
    for (state, column) in &matrix {
        hold(
            state,
            column,
            |_, reading| confirms(reading),
            "does not confirm",
        );
    }

    // The same row after the entity changed: stale, as before.
    let ws = own(&at("stale"));
    for slug in ["c-update", "d-update"] {
        ok(
            &ws,
            &[
                "update",
                &format!("kept--{slug}"),
                "--section",
                "body=Changed after the check.",
                "--auto-hash",
                "--identity",
                "writer-a",
                "--role",
                "author",
            ],
        );
    }
    for (slug, value) in [("p-update", "complete"), ("d-update", "approved")] {
        let out = run(
            &ws,
            &[
                "update",
                &format!("kept--{slug}"),
                "--metadata",
                &format!("status={value}"),
                "--auto-hash",
                "--identity",
                "closer",
                "--role",
                "author",
            ],
        );
        let reading = write_reading(&out);
        assert!(reading.contains("check_stale"), "{slug}: {reading}");
    }
}

/// The refs of the workspace's own store, as text.
fn refs(ws: &Path) -> String {
    git(&ws.join("mem-repo"), &["for-each-ref"])
}

/// A checks ref no branch answers to (an engine before 0.30.0 left one
/// behind when a mem was renamed; here it is written by hand): opening
/// the workspace moves nothing, the health checks axis names the ref
/// and the command, and `checks --migrate` places each row that names a
/// write exactly one mounted branch's history holds. Every other row
/// stays where it is, and a second run places nothing.
#[test]
fn orphaned_rows_are_placed_once_by_the_write_they_name() {
    let root = TempDir::new().unwrap();
    let ws = workspace(root.path(), "ws");
    seeded_mem(&ws, "kept", "writer-a");
    check_all(&ws, "kept", "ok", "checker-x");
    // Two branches that share a history: a mem and its fork.
    ok(&ws, &["mem", "init", "src", "--schema", "gated@0.1.0"]);
    create(&ws, "src", "memo", "Twin", "Plain text.", &[], "writer-s");
    check(&ws, "src--twin", "verification", "ok", "checker-x");
    ok(
        &ws,
        &["mem", "fork", "src", "srcfork", "--identity", "forker"],
    );

    // The rows of `kept` come to stand on a ref named after no branch,
    // beside three rows that belong nowhere: one that names no write,
    // one that names a write no branch holds, and one that names a
    // write two mounted branches hold.
    let repo = ws.join("mem-repo");
    let own = git(&repo, &["show", "refs/memstead/checks/kept:checks.jsonl"]);
    let twin: Value = serde_json::from_str(
        git(&repo, &["show", "refs/memstead/checks/src:checks.jsonl"])
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    let stray = |identity: &str, write: Option<&str>| {
        let mut row = twin.clone();
        row["entity"] = "gone--twin".into();
        row["identity"] = identity.into();
        match write {
            Some(write) => row["checked_write"] = write.into(),
            None => {
                row.as_object_mut().unwrap().remove("checked_write");
            }
        }
        row.to_string() + "\n"
    };
    let shared_write = twin["checked_write"].as_str().unwrap().to_string();
    let rows = format!(
        "{own}\n{}{}{}",
        stray("left-no-write", None),
        stray("left-no-holder", Some(&"0".repeat(40))),
        stray("left-two-holders", Some(&shared_write)),
    );
    let blob = git_stdin(&repo, &["hash-object", "-w", "--stdin"], &rows);
    let tree = git_stdin(
        &repo,
        &["mktree"],
        &format!("100644 blob {blob}\tchecks.jsonl\n"),
    );
    let commit = git(&repo, &["commit-tree", &tree, "-m", "rows"]);
    git(&repo, &["update-ref", "refs/memstead/checks/gone", &commit]);
    git(&repo, &["update-ref", "-d", "refs/memstead/checks/kept"]);
    gate(&ws, "kept");

    // Opening the workspace moves nothing, and no reading sees the rows.
    let before = refs(&ws);
    let health = json(&ws, &["health", "--mem", "kept", "--include", "checks"]);
    assert_eq!(refs(&ws), before, "a read moved a ref");
    let axis = &health["checks"]["kept"];
    assert_eq!(axis["checked_ok"], 0, "{axis}");
    assert_eq!(
        axis["unplaced_rows"],
        serde_json::json!({
            "refs": [{"ref": "refs/memstead/checks/gone", "rows": 12}],
            "command": "memstead checks --migrate",
        })
    );
    let rendered = ok(&ws, &["health", "--mem", "kept", "--include", "checks"]);
    assert!(
        rendered.contains("refs/memstead/checks/gone")
            && rendered.contains("`memstead checks --migrate`"),
        "{rendered}"
    );
    let out = run(
        &ws,
        &[
            "update",
            "kept--p-update",
            "--metadata",
            "status=complete",
            "--auto-hash",
            "--identity",
            "closer",
            "--role",
            "author",
        ],
    );
    assert!(
        write_reading(&out).contains("never_checked"),
        "{}",
        text_of(&out)
    );
    assert_eq!(refs(&ws), before, "a refused write moved a ref");

    // The command places the twelve and leaves the three.
    let report = json(&ws, &["checks", "--migrate"]);
    assert_eq!(report["orphaned"]["placed"], 12, "{report}");
    assert_eq!(report["orphaned"]["left"], 3, "{report}");
    assert_eq!(
        report["orphaned"]["refs"][0],
        serde_json::json!({
            "ref": "refs/memstead/checks/gone",
            "placed": {"kept": 12},
            "held": 0,
            "left": 3,
        })
    );
    let placed = refs(&ws);
    assert_ne!(placed, before);

    // A second run places nothing and writes nothing.
    let report = json(&ws, &["checks", "--migrate"]);
    assert_eq!(report["orphaned"]["placed"], 0, "{report}");
    assert_eq!(report["orphaned"]["left"], 3, "{report}");
    assert_eq!(report["orphaned"]["refs"][0]["held"], 12, "{report}");
    assert_eq!(refs(&ws), placed, "the second run wrote");
    let text = ok(&ws, &["checks", "--migrate"]);
    assert!(text.contains("0 row(s) placed, 3 left"), "{text}");

    // The rows that were left are no mem's rows.
    for mem in ["kept", "src", "srcfork"] {
        let listed = ok(&ws, &["checks", "--mem", mem, "--json"]);
        assert!(!listed.contains("left-"), "{mem}: {listed}");
    }
    // The axis has nothing left to name, and the gates read the rows.
    let health = json(&ws, &["health", "--mem", "kept", "--include", "checks"]);
    assert!(health["checks"]["kept"]["unplaced_rows"].is_null());
    let column = readers(&ws, "kept");
    let file = write_matrix(
        "orphaned-rows-placed",
        "The rows of a checks ref no branch answered to, after `checks --migrate`",
        &[("placed by the write they name".to_string(), column.clone())],
    );
    show(&file);
    hold(
        "placed",
        &column,
        |_, reading| confirms(reading),
        "does not confirm",
    );

    // A store with no orphaned ref and nothing to migrate: untouched.
    let ws = workspace(&root.path().join("clean"), "ws");
    seeded_mem(&ws, "kept", "writer-a");
    check_all(&ws, "kept", "ok", "checker-x");
    let before = refs(&ws);
    let report = json(&ws, &["checks", "--migrate"]);
    assert_eq!(
        report["orphaned"]["refs"],
        serde_json::json!([]),
        "{report}"
    );
    assert_eq!(refs(&ws), before);
}

/// A checks ref no branch answers to that holds what a mounted mem's
/// own ref holds already (a copy an earlier engine kept under the mount
/// name): its rows are seen by the readers of that mem, so the report
/// counts them as held and not as left, whether or not they name a
/// write, and the run writes nothing.
#[test]
fn rows_the_named_mem_already_holds_are_counted_as_held() {
    let root = TempDir::new().unwrap();
    let ws = workspace(root.path(), "ws");
    seeded_mem(&ws, "kept", "writer-a");
    check_all(&ws, "kept", "ok", "checker-x");
    seeded_mem(&ws, "old", "writer-a");
    check_all(&ws, "old", "ok", "checker-x");
    assert!(rewrite_rows(&ws, "old", Fit::DropTheWrite) > 0);
    let repo = ws.join("mem-repo");
    for mem in ["kept", "old"] {
        let at = git(
            &repo,
            &["rev-parse", &format!("refs/memstead/checks/{mem}")],
        );
        git(
            &repo,
            &[
                "update-ref",
                &format!("refs/memstead/checks/copies/{mem}"),
                at.trim(),
            ],
        );
    }
    let before = refs(&ws);
    let health = json(&ws, &["health", "--include", "checks"]);
    for mem in ["kept", "old"] {
        assert!(
            health["checks"][mem]["unplaced_rows"].is_null(),
            "{}",
            health["checks"][mem]
        );
    }
    let report = json(&ws, &["checks", "--migrate"]);
    assert_eq!(report["orphaned"]["placed"], 0, "{report}");
    assert_eq!(report["orphaned"]["left"], 0, "{report}");
    for (at, name) in ["kept", "old"].iter().enumerate() {
        assert_eq!(
            report["orphaned"]["refs"][at],
            serde_json::json!({
                "ref": format!("refs/memstead/checks/copies/{name}"),
                "placed": {},
                "held": 12,
                "left": 0,
            })
        );
    }
    assert_eq!(refs(&ws), before, "a run that placed nothing wrote");
}
