//! A relate list is judged on its end state, on both workspace shapes
//! and both surfaces: a list that removes an edge and adds its
//! replacement moves an edge the schema both requires and limits, in
//! either order, and a list that ends short or above the limit is
//! refused whole.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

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
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).to_string()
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

/// One session with the real `memstead-mcp` binary over stdio.
struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    reader: BufReader<ChildStdout>,
    next_id: u64,
}

impl Mcp {
    fn start(ws: &Path) -> Self {
        let mut child = Command::new(assert_cmd::cargo::cargo_bin("memstead-mcp"))
            .arg("--workspace")
            .arg(ws)
            .current_dir(ws)
            .env_remove("MEMSTEAD_OPERATOR_MODE")
            .env_remove("MEMSTEAD_WORKSPACE")
            .env_remove("MEMSTEAD_IDENTITY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("memstead-mcp spawns");
        let stdin = child.stdin.take();
        let reader = BufReader::new(child.stdout.take().unwrap());
        let mut session = Self {
            child,
            stdin,
            reader,
            next_id: 0,
        };
        session.request(
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "relate-list-test", "version": "0" }
            }),
        );
        session.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        session
    }

    fn send(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let mut line = String::new();
            let read = self.reader.read_line(&mut line).unwrap();
            assert!(read > 0, "memstead-mcp exited before answering {method}");
            if let Ok(value) = serde_json::from_str::<Value>(&line)
                && value["id"] == json!(id)
            {
                return value;
            }
        }
    }

    /// The result of one `memstead_relate` call and whether it landed.
    fn relate(&mut self, relations: Value, dry_run: bool) -> (bool, Value) {
        let reply = self.request(
            "tools/call",
            json!({ "name": "memstead_relate", "arguments": {
                "relations": relations, "note": "move", "dry_run": dry_run,
            }}),
        );
        let result = reply["result"].clone();
        assert!(result.is_object(), "no result: {reply}");
        (!result["isError"].as_bool().unwrap_or(false), result)
    }

    /// A refused call's error envelope.
    fn refused(&mut self, relations: Value) -> Value {
        let (landed, result) = self.relate(relations.clone(), false);
        assert!(!landed, "{relations} landed: {result}");
        let text = result["content"][0]["text"].as_str().unwrap_or_default();
        result
            .get("structuredContent")
            .filter(|v| v.get("code").is_some())
            .cloned()
            .or_else(|| {
                text.find("{\"code\"")
                    .and_then(|at| serde_json::from_str(text[at..].trim()).ok())
            })
            .unwrap_or_else(|| panic!("no envelope in: {result}"))
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `note` requires at least one `RELATES_TO` edge (blocking) and allows
/// one at most.
const REQUIRED_AND_LIMITED: &str = "required_outgoing:\n  - relationships: [RELATES_TO]\n    cardinality: at_least_one\n    severity: block\nbounds:\n  - kind: edge_count\n    relationships: [RELATES_TO]\n    direction: out\n    limit: 1\n";

/// The package `widgets`: the scaffold's `note` with the requirement
/// and the limit, and `task`, a copy of it without them.
fn package(ws: &Path) {
    ok(ws, &["schema", "new", "widgets"]);
    let note = ws.join("widgets/types/note.yaml");
    let base = fs::read_to_string(&note).unwrap();
    fs::write(&note, format!("{base}{REQUIRED_AND_LIMITED}")).unwrap();
    fs::write(
        ws.join("widgets/types/task.yaml"),
        base.replace("name: note", "name: task"),
    )
    .unwrap();
    let manifest = ws.join("widgets/schema.yaml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        text.replace("types:\n  - note\n", "types:\n  - note\n  - task\n"),
    )
    .unwrap();
    ok(ws, &["schema", "install", "widgets"]);
}

/// Three tasks `a`, `b`, `c` and the note `n`, whose one required edge
/// points at `a`.
fn seed(ws: &Path) {
    for title in ["A", "B", "C"] {
        ok(
            ws,
            &[
                "create",
                "--mem",
                "kept",
                "--type",
                "task",
                "--title",
                title,
                "--section",
                "summary=One line.",
                "--note",
                "seed",
            ],
        );
    }
    ok(
        ws,
        &[
            "create",
            "--mem",
            "kept",
            "--type",
            "note",
            "--title",
            "N",
            "--section",
            "summary=One line.",
            "--relation",
            "RELATES_TO:kept--a",
            "--note",
            "seed",
        ],
    );
}

/// A mem-repo workspace with the mem `kept` on the package.
fn mem_repo(root: &Path) -> PathBuf {
    let ws = root.join("ws");
    fs::create_dir_all(&ws).unwrap();
    ok(&ws, &["mem-repo", "init", "."]);
    ok(&ws, &["workspace", "allow-create", "--schema", "*", "*"]);
    package(&ws);
    ok(&ws, &["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
    seed(&ws);
    ws
}

/// A folder workspace with the folder mem `kept` on the package.
fn folder(root: &Path) -> PathBuf {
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
    package(&ws);
    ok(&ws, &["mem", "set-schema", "kept", "widgets@0.1.0"]);
    seed(&ws);
    ws
}

type Shape = fn(&Path) -> PathBuf;

/// The targets of the note's `RELATES_TO` edges, sorted.
fn required_edges(ws: &Path) -> Vec<String> {
    let read: Value = serde_json::from_str(&ok(ws, &["relations", "kept--n", "--json"])).unwrap();
    let mut targets: Vec<String> = read["outgoing"]
        .as_array()
        .unwrap_or_else(|| panic!("no outgoing list: {read}"))
        .iter()
        .filter(|edge| edge["rel_type"] == "RELATES_TO")
        .map(|edge| edge["target"].as_str().unwrap().to_string())
        .collect();
    targets.sort();
    targets
}

/// The note as stored: its hash and every edge it holds.
fn standing(ws: &Path) -> (String, String) {
    let entity: Value = serde_json::from_str(&ok(ws, &["entity", "kept--n", "--json"])).unwrap();
    (
        entity["_hash"].as_str().unwrap().to_string(),
        ok(ws, &["relations", "kept--n", "--json"]),
    )
}

/// The cursor a later `changes --since` reads from.
fn cursor(ws: &Path) -> String {
    let first = if ws.join("mem-repo").is_dir() {
        "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
    } else {
        ""
    };
    let read: Value = serde_json::from_str(&ok(
        ws,
        &["changes", "--since", first, "--mem", "kept", "--json"],
    ))
    .unwrap();
    read["head"].as_str().unwrap().to_string()
}

/// What `changes --since <cursor>` lists: one row per changed entity,
/// and on a mem with history one note per commit.
fn changes(ws: &Path, since: &str) -> Value {
    serde_json::from_str(&ok(
        ws,
        &[
            "changes",
            "--since",
            since,
            "--mem",
            "kept",
            "--include-notes",
            "--json",
        ],
    ))
    .unwrap()
}

/// Assert that everything since `since` is one write of the note.
fn one_write_since(ws: &Path, since: &str) {
    let read = changes(ws, since);
    let rows = read["changes"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "one changed entity: {read}");
    assert_eq!(rows[0]["id"], "kept--n", "{read}");
    assert_eq!(rows[0]["action"], "updated", "{read}");
    if ws.join("mem-repo").is_dir() {
        let notes = read["notes"].as_array().unwrap();
        assert_eq!(notes.len(), 1, "one commit: {read}");
        assert_eq!(notes[0]["subject"], "memstead: batch-relate (2 edges)");
    }
}

fn list_file(ws: &Path, name: &str, entries: &Value) -> String {
    let path = ws.join(name);
    fs::write(&path, json!({ "relates": entries }).to_string()).unwrap();
    path.to_string_lossy().to_string()
}

fn entry(to: &str, remove: bool) -> Value {
    json!({ "from": "kept--n", "rel_type": "RELATES_TO", "to": to, "remove": remove })
}

fn moves_in_either_order_on_both_surfaces(shape: Shape) {
    let root = TempDir::new().unwrap();
    let ws = shape(root.path());
    assert_eq!(required_edges(&ws), ["kept--a"]);

    // The single relate that would add the second edge names the list.
    let second = refusal(
        &ws,
        &["relate", "kept--n", "RELATES_TO", "kept--b", "--note", "x"],
    );
    assert_eq!(second["code"], "BOUND_EXCEEDED", "{second}");
    assert_eq!(second["details"]["exits"], json!([]), "{second}");
    let message = second["message"].as_str().unwrap();
    assert!(
        message.contains("one relate list that removes an edge and adds its replacement")
            && message.contains("`memstead batch-relate`")
            && message.contains("`memstead_relate`")
            && !message.contains("on a mem-repo"),
        "{message}"
    );

    // The command line, removal first. A rehearsal lands nothing.
    let before = standing(&ws);
    let first = list_file(
        &ws,
        "first.json",
        &json!([entry("kept--a", true), entry("kept--b", false)]),
    );
    ok(&ws, &["batch-relate", "--from", &first, "--dry-run"]);
    assert_eq!(standing(&ws), before, "a rehearsal writes nothing");
    let since = cursor(&ws);
    ok(&ws, &["batch-relate", "--from", &first]);
    assert_eq!(required_edges(&ws), ["kept--b"]);
    one_write_since(&ws, &since);

    // The command line, addition first.
    let since = cursor(&ws);
    let then = list_file(
        &ws,
        "then.json",
        &json!([entry("kept--c", false), entry("kept--b", true)]),
    );
    ok(&ws, &["batch-relate", "--from", &then]);
    assert_eq!(required_edges(&ws), ["kept--c"]);
    one_write_since(&ws, &since);

    // MCP, removal first, rehearsed and then for real.
    let mut mcp = Mcp::start(&ws);
    let before = standing(&ws);
    let list = json!([entry("kept--c", true), entry("kept--a", false)]);
    let (landed, result) = mcp.relate(list.clone(), true);
    assert!(landed, "{result}");
    assert_eq!(standing(&ws), before, "a rehearsal writes nothing");
    let since = cursor(&ws);
    let (landed, result) = mcp.relate(list, false);
    assert!(landed, "{result}");
    assert_eq!(required_edges(&ws), ["kept--a"]);
    one_write_since(&ws, &since);

    // MCP, addition first.
    let since = cursor(&ws);
    let (landed, result) = mcp.relate(
        json!([entry("kept--b", false), entry("kept--a", true)]),
        false,
    );
    assert!(landed, "{result}");
    assert_eq!(required_edges(&ws), ["kept--b"]);
    one_write_since(&ws, &since);

    // The same refusal over MCP names the list too.
    let second = mcp.refused(json!([entry("kept--c", false)]));
    assert_eq!(second["code"], "BOUND_EXCEEDED", "{second}");
    assert!(
        second["message"]
            .as_str()
            .unwrap()
            .contains("one relate list that removes an edge and adds its replacement"),
        "{second}"
    );
}

#[test]
fn a_relate_list_moves_a_required_and_limited_edge_on_a_mem_with_history() {
    moves_in_either_order_on_both_surfaces(mem_repo);
}

#[test]
fn a_relate_list_moves_a_required_and_limited_edge_on_a_folder_mem() {
    moves_in_either_order_on_both_surfaces(folder);
}

/// A workspace that only mounts a branch of another store has no
/// mem-repo of its own and reads as the folder shape at the gate. The
/// list runs there too, as one commit on the branch.
#[test]
fn a_relate_list_runs_in_a_workspace_that_only_mounts_the_branch() {
    let root = TempDir::new().unwrap();
    let store = mem_repo(root.path());
    let view = root.path().join("view");
    fs::create_dir_all(&view).unwrap();
    let gitdir = store.join("mem-repo/.git").canonicalize().unwrap();
    ok(
        &view,
        &[
            "mem",
            "mount",
            "kept",
            "--branch",
            "kept",
            "--gitdir",
            gitdir.to_str().unwrap(),
            "--capability",
            "write",
            "--new-workspace",
            "--operator-mode",
        ],
    );
    assert!(!view.join("mem-repo").exists(), "a view has no mem-repo");
    let since = cursor(&store);
    let list = list_file(
        &view,
        "move.json",
        &json!([entry("kept--a", true), entry("kept--b", false)]),
    );
    ok(&view, &["batch-relate", "--from", &list]);
    assert_eq!(required_edges(&view), ["kept--b"]);
    assert_eq!(required_edges(&store), ["kept--b"]);
    one_write_since(&store, &since);
}

/// The entry of a refused list at `index`.
fn refused_entry(envelope: &Value, index: u64) -> &Value {
    envelope["details"]["entries"]
        .as_array()
        .unwrap_or_else(|| panic!("no entries: {envelope}"))
        .iter()
        .find(|e| e["index"] == json!(index))
        .unwrap_or_else(|| panic!("no entry {index}: {envelope}"))
}

fn a_list_that_ends_wrong_is_refused_whole(shape: Shape) {
    let root = TempDir::new().unwrap();
    let ws = shape(root.path());
    let before = standing(&ws);
    let since = cursor(&ws);
    let mut mcp = Mcp::start(&ws);
    let part_of = json!({ "from": "kept--n", "rel_type": "PART_OF", "to": "kept--b" });

    // Ends with no edge of the required relation, whichever entry
    // stands first: refused at the removal with the requirement's code.
    for (name, list, at) in [
        (
            "short.json",
            json!([entry("kept--a", true), part_of.clone()]),
            0,
        ),
        (
            "short-late.json",
            json!([part_of.clone(), entry("kept--a", true)]),
            1,
        ),
    ] {
        let path = list_file(&ws, name, &list);
        for envelope in [
            refusal(&ws, &["batch-relate", "--from", &path]),
            mcp.refused(list.clone()),
        ] {
            assert_eq!(envelope["code"], "BATCH_REFUSED", "{envelope}");
            assert_eq!(envelope["details"]["failed"], 1, "{envelope}");
            let failing = refused_entry(&envelope, at);
            assert_eq!(failing["code"], "MISSING_REQUIRED_OUTGOING", "{envelope}");
            assert_eq!(
                failing["details"]["missing"][0]["relationships"],
                json!(["RELATES_TO"]),
                "{envelope}"
            );
            assert_eq!(standing(&ws), before, "nothing landed");
        }
    }

    // Ends above the limit.
    let over = json!([
        entry("kept--b", false),
        entry("kept--c", false),
        entry("kept--a", true)
    ]);
    let path = list_file(&ws, "over.json", &over);
    for envelope in [
        refusal(&ws, &["batch-relate", "--from", &path]),
        mcp.refused(over.clone()),
    ] {
        assert_eq!(envelope["code"], "BOUND_EXCEEDED", "{envelope}");
        assert_eq!(envelope["details"]["kind"], "edge_count", "{envelope}");
        assert_eq!(envelope["details"]["value_after"], 2, "{envelope}");
        assert_eq!(standing(&ws), before, "nothing landed");
    }

    // The removal of the only required edge alone, as a single relate
    // and as a list of one.
    let alone = refusal(
        &ws,
        &[
            "relate",
            "kept--n",
            "RELATES_TO",
            "kept--a",
            "--remove",
            "--note",
            "x",
        ],
    );
    assert_eq!(alone["code"], "MISSING_REQUIRED_OUTGOING", "{alone}");
    let alone = mcp.refused(json!([entry("kept--a", true)]));
    assert_eq!(alone["code"], "MISSING_REQUIRED_OUTGOING", "{alone}");
    let one = list_file(&ws, "one.json", &json!([entry("kept--a", true)]));
    let alone = refusal(&ws, &["batch-relate", "--from", &one]);
    assert_eq!(
        refused_entry(&alone, 0)["code"],
        "MISSING_REQUIRED_OUTGOING",
        "{alone}"
    );
    assert_eq!(standing(&ws), before, "nothing landed");

    // Two invalid entries beside a valid move: the list is refused
    // whole and names both.
    let invalid = json!([
        entry("kept--a", true),
        { "from": "kept--n", "rel_type": "NO_SUCH_RELATION", "to": "kept--b" },
        entry("kept--b", false),
        { "from": "kept--absent", "rel_type": "RELATES_TO", "to": "kept--b" },
    ]);
    let path = list_file(&ws, "invalid.json", &invalid);
    for envelope in [
        refusal(&ws, &["batch-relate", "--from", &path]),
        mcp.refused(invalid.clone()),
    ] {
        assert_eq!(envelope["code"], "BATCH_REFUSED", "{envelope}");
        assert_eq!(envelope["details"]["failed"], 2, "{envelope}");
        assert_eq!(
            refused_entry(&envelope, 1)["code"],
            "INVALID_REL_TYPE",
            "{envelope}"
        );
        assert!(
            refused_entry(&envelope, 3)["code"].is_string(),
            "the entry on an absent source is named with its code: {envelope}"
        );
        for valid in [0, 2] {
            assert!(
                refused_entry(&envelope, valid).get("code").is_none(),
                "a valid entry is not named as failing: {envelope}"
            );
        }
        assert_eq!(standing(&ws), before, "nothing landed");
    }

    // An invalid entry beside a removal nothing replaces: both are
    // named, the removal with the requirement's code.
    let both = json!([
        entry("kept--a", true),
        { "from": "kept--n", "rel_type": "NO_SUCH_RELATION", "to": "kept--b" },
    ]);
    let path = list_file(&ws, "both.json", &both);
    for envelope in [
        refusal(&ws, &["batch-relate", "--from", &path]),
        mcp.refused(both.clone()),
    ] {
        assert_eq!(envelope["code"], "BATCH_REFUSED", "{envelope}");
        assert_eq!(envelope["details"]["failed"], 2, "{envelope}");
        assert_eq!(
            refused_entry(&envelope, 0)["code"],
            "MISSING_REQUIRED_OUTGOING",
            "{envelope}"
        );
        assert_eq!(
            refused_entry(&envelope, 1)["code"],
            "INVALID_REL_TYPE",
            "{envelope}"
        );
        assert_eq!(standing(&ws), before, "nothing landed");
    }

    assert!(
        changes(&ws, &since)["changes"]
            .as_array()
            .unwrap()
            .is_empty(),
        "no refused list left a write"
    );
}

#[test]
fn a_relate_list_that_ends_wrong_is_refused_whole_on_a_mem_with_history() {
    a_list_that_ends_wrong_is_refused_whole(mem_repo);
}

#[test]
fn a_relate_list_that_ends_wrong_is_refused_whole_on_a_folder_mem() {
    a_list_that_ends_wrong_is_refused_whole(folder);
}

/// The relate list is the one batch command a folder workspace runs:
/// the two that span several entity files keep their refusal.
#[test]
fn the_other_batch_commands_still_refuse_on_a_folder_workspace() {
    let root = TempDir::new().unwrap();
    let ws = folder(root.path());
    let creates = ws.join("creates.json");
    fs::write(
        &creates,
        json!({ "creates": [{
            "mem": "kept", "entity_type": "task", "title": "D",
            "sections": { "summary": "One line." }, "note": "seed",
        }]})
        .to_string(),
    )
    .unwrap();
    let updates = ws.join("updates.json");
    fs::write(
        &updates,
        json!({ "updates": [{
            "id": "kept--a", "auto_hash": true,
            "sections": { "summary": "Another line." }, "note": "edit",
        }]})
        .to_string(),
    )
    .unwrap();
    let before = ok(&ws, &["list", "--json"]);
    for (command, path) in [("batch-create", &creates), ("batch-update", &updates)] {
        let envelope = refusal(&ws, &[command, "--from", path.to_str().unwrap()]);
        assert_eq!(
            envelope["code"], "UNSUPPORTED_WORKSPACE_SHAPE",
            "{command}: {envelope}"
        );
    }
    let after: Value = serde_json::from_str(&ok(&ws, &["list", "--json"])).unwrap();
    let before: Value = serde_json::from_str(&before).unwrap();
    assert_eq!(after, before, "neither refused command wrote");
}
