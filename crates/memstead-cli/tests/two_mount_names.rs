//! One branch mounted under two names is one mem with two names.
//!
//! The fixture mounts the branch of `kept` a second time as `twin`
//! (writable) and, where a case reads through it, a third time as
//! `view` (read-only). A link or a relation target spelled with any of
//! the names is a target within the mem, an export through any name
//! holds the branch's entities, a schema switch through one name moves
//! the pin of every name, and every read answers alike through each.

use std::fs;
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command as StdCommand, Stdio};

use assert_cmd::Command;
use serde_json::{Value, json};
use tempfile::TempDir;

const AUTHOR: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "test"),
    ("GIT_AUTHOR_EMAIL", "test@example.invalid"),
    ("GIT_COMMITTER_NAME", "test"),
    ("GIT_COMMITTER_EMAIL", "test@example.invalid"),
];

/// The canonical empty tree: the cursor a first sync passes, so a
/// `changes` read covers the whole history.
const WHOLE_HISTORY: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

fn memstead() -> Command {
    let mut cmd = Command::cargo_bin("memstead").expect("memstead binary must be built by cargo");
    cmd.env_remove("MEMSTEAD_OPERATOR_MODE")
        .env_remove("MEMSTEAD_WORKSPACE")
        .env_remove("MEMSTEAD_IDENTITY")
        .envs(AUTHOR);
    cmd
}

fn run(ws: &Path, args: &[&str]) -> std::process::Output {
    // An install keeps its archive in a cache; the test's own, beside
    // the workspace, never the one of whoever runs the suite.
    let cache = ws.parent().unwrap_or(ws).join("mem-cache");
    memstead()
        .current_dir(ws)
        .env("MEMSTEAD_MEM_CACHE", cache)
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

fn ok_json(ws: &Path, args: &[&str]) -> Value {
    let mut all = args.to_vec();
    all.push("--json");
    let text = ok(ws, &all);
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"))
}

/// The envelope of a call that must refuse: `{code, message, details}`.
fn refusal(ws: &Path, args: &[&str]) -> Value {
    let mut all = args.to_vec();
    all.push("--json");
    let out = run(ws, &all);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !out.status.success(),
        "`memstead {}` should refuse: {text}",
        args.join(" ")
    );
    let start = text
        .find("{\"code\"")
        .unwrap_or_else(|| panic!("no envelope: {text}"));
    serde_json::from_str(text[start..].trim()).unwrap_or_else(|e| panic!("{e}: {text}"))
}

/// One session with the real `memstead-mcp` binary over stdio: a
/// server that stays up while other processes change the workspace.
struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    reader: BufReader<ChildStdout>,
    next_id: u64,
}

impl Mcp {
    fn start(ws: &Path) -> Self {
        let mut child = StdCommand::new(assert_cmd::cargo::cargo_bin("memstead-mcp"))
            .arg("--workspace")
            .arg(ws)
            .current_dir(ws)
            .envs(AUTHOR)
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
                "clientInfo": { "name": "two-mount-names-test", "version": "0" }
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

    /// A call that must answer: its whole result, as text.
    fn answered(&mut self, tool: &str, arguments: Value) -> String {
        let reply = self.request(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        );
        let result = &reply["result"];
        assert!(
            result.is_object() && !result["isError"].as_bool().unwrap_or(false),
            "{tool} {arguments} refused: {reply}"
        );
        result.to_string()
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A workspace whose mem `kept` is mounted a second time, writable, as
/// `twin`.
fn two_names(root: &Path) -> PathBuf {
    let ws = root.join("ws");
    fs::create_dir_all(&ws).unwrap();
    ok(&ws, &["mem-repo", "init", "."]);
    ok(&ws, &["workspace", "allow-create", "--schema", "*", "*"]);
    ok(&ws, &["workspace", "allow-delete", "*"]);
    ok(&ws, &["mem", "init", "kept", "--schema", "default@1.3.0"]);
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
    ws
}

/// The same branch a third time, read-only, as `view`.
fn mount_view(ws: &Path) {
    ok(
        ws,
        &[
            "mem",
            "mount",
            "view",
            "--branch",
            "kept",
            "--operator-mode",
        ],
    );
}

fn spec(ws: &Path, mem: &str, title: &str, purpose: &str) {
    let purpose = format!("purpose={purpose}");
    ok(
        ws,
        &[
            "create",
            "--mem",
            mem,
            "--title",
            title,
            "--type",
            "spec",
            "--metadata",
            "level=M0",
            "--section",
            "identity=i",
            "--section",
            &purpose,
        ],
    );
}

fn set_purpose(ws: &Path, id: &str, purpose: &str) {
    let purpose = format!("purpose={purpose}");
    ok(ws, &["update", id, "--auto-hash", "--section", &purpose]);
}

/// The outgoing relations of an entity as `(rel_type, target)` pairs.
fn relations(ws: &Path, id: &str) -> Vec<(String, String)> {
    let entity = ok_json(ws, &["entity", id]);
    let mut rows: Vec<(String, String)> = entity["relationships"]
        .as_array()
        .unwrap_or_else(|| panic!("no relationships: {entity}"))
        .iter()
        .map(|r| {
            (
                r["rel_type"].as_str().unwrap().to_string(),
                r["target"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    rows.sort();
    rows
}

fn violations(ws: &Path) -> String {
    let out = run(ws, &["health", "--strict", "--json"]);
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// A link in each spelling, written through one name and removed
/// through the other, takes its relation with it: nothing is left under
/// either name, in both directions. A link that stays keeps its
/// relation through an update that does not touch it.
#[test]
fn a_link_written_through_one_name_and_removed_through_the_other_leaves_no_relation() {
    let root = TempDir::new().unwrap();
    let ws = two_names(root.path());
    spec(&ws, "kept", "Target", "the target");
    let mut case = 0;
    for link in ["[[target]]", "[[kept--target]]", "[[twin--target]]"] {
        for (writer, remover) in [("kept", "twin"), ("twin", "kept")] {
            case += 1;
            let title = format!("Case {case}");
            let slug = format!("case-{case}");
            spec(&ws, writer, &title, &format!("see {link} here"));
            for name in ["kept", "twin"] {
                assert_eq!(
                    relations(&ws, &format!("{name}--{slug}")),
                    vec![("REFERENCES".to_string(), format!("{name}--target"))],
                    "{link} written through {writer}, read through {name}"
                );
            }
            // The link stays through an update of another section, made
            // through the other name: so does its relation.
            ok(
                &ws,
                &[
                    "update",
                    &format!("{remover}--{slug}"),
                    "--auto-hash",
                    "--section",
                    "identity=still linked",
                ],
            );
            assert_eq!(
                relations(&ws, &format!("{writer}--{slug}")),
                vec![("REFERENCES".to_string(), format!("{writer}--target"))],
                "{link} kept through an update through {remover}"
            );
            set_purpose(&ws, &format!("{remover}--{slug}"), "no link now");
            for name in ["kept", "twin"] {
                assert!(
                    relations(&ws, &format!("{name}--{slug}")).is_empty(),
                    "{link} written through {writer}, removed through {remover}, read through \
                     {name}: {:?}",
                    relations(&ws, &format!("{name}--{slug}"))
                );
            }
        }
    }
    let report = violations(&ws);
    assert!(!report.contains("HEALTH_STRICT_VIOLATIONS"), "{report}");
}

/// A relation target spelled with the other name is a relation within
/// the mem on every write that takes one: `relate` adds and removes it,
/// a create declares it, an update declares it. The stored
/// row is the mem's own, so each name reads it under itself.
#[test]
fn a_relation_target_spelled_with_the_other_name_is_a_target_within_the_mem() {
    let root = TempDir::new().unwrap();
    let ws = two_names(root.path());
    spec(&ws, "kept", "Target", "the target");
    spec(&ws, "kept", "Source", "a source");
    let depends = |name: &str| vec![("DEPENDS_ON".to_string(), format!("{name}--target"))];

    ok(
        &ws,
        &["relate", "kept--source", "DEPENDS_ON", "twin--target"],
    );
    assert_eq!(relations(&ws, "kept--source"), depends("kept"));
    assert_eq!(relations(&ws, "twin--source"), depends("twin"));
    ok(
        &ws,
        &[
            "relate",
            "twin--source",
            "DEPENDS_ON",
            "kept--target",
            "--remove",
        ],
    );
    assert!(relations(&ws, "kept--source").is_empty());

    ok(
        &ws,
        &[
            "create",
            "--mem",
            "twin",
            "--title",
            "Declared",
            "--type",
            "spec",
            "--metadata",
            "level=M0",
            "--section",
            "identity=i",
            "--section",
            "purpose=p",
            "--relation",
            "DEPENDS_ON:kept--target",
        ],
    );
    assert_eq!(relations(&ws, "kept--declared"), depends("kept"));
    assert_eq!(relations(&ws, "twin--declared"), depends("twin"));

    let declare = root.path().join("declare.json");
    fs::write(
        &declare,
        r#"{"updates":[{"id":"kept--source","auto_hash":true,"declare_relations":[{"rel_type":"DEPENDS_ON","target":"twin--target"}],"note":"declare"}]}"#,
    )
    .unwrap();
    ok(&ws, &["batch-update", "--from", declare.to_str().unwrap()]);
    assert_eq!(relations(&ws, "twin--source"), depends("twin"));
    ok(
        &ws,
        &[
            "relate",
            "twin--source",
            "DEPENDS_ON",
            "kept--target",
            "--remove",
        ],
    );
    assert!(relations(&ws, "kept--source").is_empty());

    let report = violations(&ws);
    assert!(!report.contains("HEALTH_STRICT_VIOLATIONS"), "{report}");
}

/// A rename through either name retargets every spelling of a link to
/// the renamed entity, in the branch's own entities and in a peer mem
/// that cites it under the other name, and each link keeps the name it
/// was spelled with.
#[test]
fn a_rename_through_either_name_retargets_every_spelling() {
    let root = TempDir::new().unwrap();
    let ws = two_names(root.path());
    ok(&ws, &["mem", "init", "peer", "--schema", "default@1.3.0"]);
    ok(&ws, &["workspace", "grant-cross-link", "peer", "twin"]);
    spec(&ws, "kept", "Target", "the target");
    spec(&ws, "kept", "Bare", "see [[target]] here");
    spec(&ws, "kept", "First", "see [[kept--target]] here");
    spec(&ws, "kept", "Second", "see [[twin--target]] here");
    spec(&ws, "peer", "Outside", "see [[twin--target]] here");

    // Through the first name, while the peer cites the second.
    ok(&ws, &["rename", "kept--target", "Goal", "--auto-hash"]);
    let purpose = |id: &str| {
        ok_json(&ws, &["entity", id])["sections"]["purpose"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(purpose("twin--bare"), "see [[goal]] here");
    assert_eq!(purpose("twin--first"), "see [[kept--goal]] here");
    assert_eq!(purpose("kept--second"), "see [[twin--goal]] here");
    assert_eq!(purpose("peer--outside"), "see [[twin--goal]] here");
    for name in ["kept", "twin"] {
        for slug in ["bare", "first", "second"] {
            assert_eq!(
                relations(&ws, &format!("{name}--{slug}")),
                vec![("REFERENCES".to_string(), format!("{name}--goal"))],
            );
        }
    }
    assert_eq!(
        relations(&ws, "peer--outside"),
        vec![("REFERENCES".to_string(), "twin--goal".to_string())],
    );

    // And back through the second name.
    ok(&ws, &["rename", "twin--goal", "Aim", "--auto-hash"]);
    assert_eq!(purpose("kept--first"), "see [[kept--aim]] here");
    assert_eq!(purpose("twin--second"), "see [[twin--aim]] here");
    assert_eq!(purpose("peer--outside"), "see [[twin--aim]] here");

    let report = violations(&ws);
    assert!(!report.contains("HEALTH_STRICT_VIOLATIONS"), "{report}");
}

/// The entity files of a `.mem` archive, by path, with their text.
fn archive_entities(path: &Path) -> Vec<(String, String)> {
    let out = StdCommand::new("unzip")
        .arg("-Z1")
        .arg(path)
        .output()
        .expect("unzip lists the archive");
    assert!(out.status.success(), "unzip -Z1 {}", path.display());
    let mut entities = Vec::new();
    for name in String::from_utf8_lossy(&out.stdout).lines() {
        if name.starts_with(".memstead/") || !name.ends_with(".md") {
            continue;
        }
        let text = StdCommand::new("unzip")
            .arg("-p")
            .arg(path)
            .arg(name)
            .output()
            .expect("unzip prints a member");
        entities.push((
            name.to_string(),
            String::from_utf8_lossy(&text.stdout).into_owned(),
        ));
    }
    entities.sort();
    entities
}

/// An export through the second name holds the branch's entities in
/// every format, the archive keeps the name it was asked for and reads
/// where it is installed, and a link spelled with the other name
/// follows the archive's name.
#[test]
fn an_export_through_the_second_name_holds_every_entity() {
    let root = TempDir::new().unwrap();
    let ws = two_names(root.path());
    spec(&ws, "kept", "Target", "the target");
    spec(&ws, "kept", "First", "see [[kept--target]] here");
    spec(
        &ws,
        "twin",
        "Second",
        "see [[twin--target]] and [[target]] here",
    );

    // The archive.
    let mut archives = Vec::new();
    for name in ["kept", "twin"] {
        let path = root.path().join(format!("{name}.mem"));
        let report = ok_json(
            &ws,
            &[
                "export",
                "--format",
                "mem",
                "--mem",
                name,
                "-o",
                path.to_str().unwrap(),
            ],
        );
        assert_eq!(report["name"], name, "{report}");
        assert_eq!(report["entity_count"], 3, "{report}");
        assert_eq!(
            report["warnings"],
            json!([]),
            "a link spelled with the other name is no edge into another mem: {report}"
        );
        archives.push(archive_entities(&path));
    }
    let as_one = |entities: &[(String, String)]| -> Vec<(String, String)> {
        entities
            .iter()
            .map(|(path, text)| {
                (
                    path.clone(),
                    text.replace("kept--", "NAME--").replace("twin--", "NAME--"),
                )
            })
            .collect()
    };
    assert_eq!(archives[0].len(), 3);
    assert_eq!(as_one(&archives[0]), as_one(&archives[1]));
    assert!(
        archives[1].iter().all(|(_, text)| !text.contains("kept--")),
        "the archive asked of `twin` spells no link with `kept`: {:?}",
        archives[1]
    );

    // The documents.
    let document = |format: &str, name: &str| -> String {
        let text = match format {
            "html" => {
                let path = root.path().join(format!("{name}.html"));
                ok(
                    &ws,
                    &[
                        "export",
                        "--format",
                        "html",
                        "--mem",
                        name,
                        "-o",
                        path.to_str().unwrap(),
                    ],
                );
                fs::read_to_string(&path).unwrap()
            }
            _ => ok(&ws, &["export", "--format", format, "--mem", name]),
        };
        text.replace("kept", "NAME").replace("twin", "NAME")
    };
    for format in ["json", "llms-txt", "html"] {
        let first = document(format, "kept");
        for title in ["Target", "First", "Second"] {
            assert!(first.contains(title), "{format}: {first}");
        }
        assert_eq!(first, document(format, "twin"), "--format {format}");
    }
    // The agent-readable document links every entity of the mem to a
    // page it holds: a link spelled with the other name is no link to a
    // page of that name.
    let pages = ok(&ws, &["export", "--format", "llms-txt", "--mem", "twin"]);
    assert!(pages.contains("(entity/twin--target)"), "{pages}");
    assert!(!pages.contains("entity/kept--"), "{pages}");

    // Installed elsewhere, the archive asked of `twin` is a mem `twin`
    // that reads, with every link resolved inside it.
    let other = root.path().join("elsewhere");
    fs::create_dir_all(&other).unwrap();
    ok(&other, &["mem-repo", "init", "."]);
    let twin_archive = root.path().join("twin.mem");
    ok(&other, &["install", twin_archive.to_str().unwrap()]);
    let listed = ok_json(&other, &["list", "--mem", "twin"]);
    assert_eq!(listed["_total"], 3, "{listed}");
    assert_eq!(
        relations(&other, "twin--first"),
        vec![("REFERENCES".to_string(), "twin--target".to_string())],
    );
    assert_eq!(
        relations(&other, "twin--second"),
        vec![("REFERENCES".to_string(), "twin--target".to_string())],
    );
    let health = ok_json(
        &other,
        &["health", "--mem", "twin", "--include", "dangling_links"],
    );
    assert_eq!(health["dangling_links"], json!([]), "{health}");
}

/// An export of a mount whose branch does not exist refuses with the
/// mount's own code in every format and writes no file. A mem whose
/// branch exists and holds no entity exports as the empty mem it is.
#[test]
fn an_export_of_a_mount_whose_branch_is_gone_refuses_and_writes_nothing() {
    let root = TempDir::new().unwrap();
    let ws = two_names(root.path());
    // A mem whose branch is removed under it, mounted under two names.
    ok(&ws, &["mem", "init", "apart", "--schema", "default@1.3.0"]);
    spec(&ws, "apart", "Elsewhere", "another branch");
    ok(
        &ws,
        &[
            "mem",
            "mount",
            "ghost",
            "--branch",
            "apart",
            "--capability",
            "write",
            "--operator-mode",
        ],
    );
    let removed = StdCommand::new("git")
        .arg("-C")
        .arg(ws.join("mem-repo"))
        .args(["update-ref", "-d", "refs/heads/apart"])
        .output()
        .expect("git removes the fixture's branch");
    assert!(removed.status.success(), "{removed:?}");
    let archive = root.path().join("ghost.mem");
    let page = root.path().join("ghost.html");
    let calls: [Vec<&str>; 4] = [
        vec![
            "export",
            "--format",
            "mem",
            "--mem",
            "ghost",
            "-o",
            archive.to_str().unwrap(),
        ],
        vec!["export", "--format", "json", "--mem", "ghost"],
        vec!["export", "--format", "llms-txt", "--mem", "ghost"],
        vec![
            "export",
            "--format",
            "html",
            "--mem",
            "ghost",
            "-o",
            page.to_str().unwrap(),
        ],
    ];
    for call in &calls {
        let envelope = refusal(&ws, call);
        assert_eq!(envelope["code"], "MOUNT_UNBACKED", "{call:?}: {envelope}");
        assert_eq!(envelope["details"]["mem"], "ghost", "{envelope}");
        assert_eq!(envelope["details"]["reason"], "missing_ref", "{envelope}");
        assert_eq!(
            envelope["details"]["location"], "refs/heads/apart",
            "{envelope}"
        );
    }
    assert!(!archive.exists(), "no archive is written from nothing");
    assert!(!page.exists(), "no page is written from nothing");

    // The complement: an existing, empty branch exports, through either
    // name.
    for name in ["kept", "twin"] {
        let path = root.path().join(format!("empty-{name}.mem"));
        let report = ok_json(
            &ws,
            &[
                "export",
                "--format",
                "mem",
                "--mem",
                name,
                "-o",
                path.to_str().unwrap(),
            ],
        );
        assert_eq!(report["entity_count"], 0, "{report}");
        assert!(path.exists());
    }
}

/// The pin each name serves, as `mem list` reads it.
fn pins(ws: &Path) -> Vec<(String, String)> {
    let listed = ok_json(ws, &["mem", "list"]);
    let mut pins: Vec<(String, String)> = listed["mems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["name"].as_str().unwrap().to_string(),
                m["schema_ref"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    pins.sort();
    pins
}

/// A schema switch through one name moves the pin of every name the
/// branch is mounted under, the read-only one included: no stale pin is
/// left for the strict run, and each name answers the new pin in the
/// process that switched, in a fresh one and in a server that was
/// running before. A mem on another branch keeps its pin.
#[test]
fn a_schema_switch_through_one_name_moves_the_pin_of_every_name() {
    let root = TempDir::new().unwrap();
    let ws = two_names(root.path());
    mount_view(&ws);
    ok(&ws, &["mem", "init", "apart", "--schema", "default@1.3.0"]);
    spec(&ws, "kept", "Target", "the target");
    spec(&ws, "apart", "Elsewhere", "another branch");
    let pinned = |pin: &str| -> Vec<(String, String)> {
        let mut rows = vec![
            ("apart".to_string(), "default@1.3.0".to_string()),
            ("kept".to_string(), pin.to_string()),
            ("twin".to_string(), pin.to_string()),
            ("view".to_string(), pin.to_string()),
        ];
        rows.sort();
        rows
    };
    assert_eq!(pins(&ws), pinned("default@1.3.0"));

    // A server that is up before the switch.
    let mut server = Mcp::start(&ws);
    for name in ["kept", "twin", "view"] {
        let overview = server.answered("memstead_overview", json!({ "mem": name }));
        assert!(overview.contains("default@1.3.0"), "{name}: {overview}");
    }

    // The switch, through the second name, by another process.
    let switched = ok_json(&ws, &["mem", "set-schema", "twin", "default@1.2.0"]);
    assert_eq!(switched["outcome"], "switched", "{switched}");
    assert_eq!(pins(&ws), pinned("default@1.2.0"));
    let report = violations(&ws);
    assert!(!report.contains("SCHEMA_PIN_MISMATCH"), "{report}");
    assert!(!report.contains("HEALTH_STRICT_VIOLATIONS"), "{report}");

    // The server that was running answers the new pin under each name.
    for name in ["kept", "twin", "view"] {
        let overview = server.answered("memstead_overview", json!({ "mem": name }));
        assert!(
            overview.contains("default@1.2.0") && !overview.contains("default@1.3.0"),
            "{name}: {overview}"
        );
        let hits = server.answered("memstead_search", json!({ "mem": name, "limit": 5 }));
        assert!(hits.contains(&format!("{name}--target")), "{name}: {hits}");
    }

    // The process that switches answers it too: the running server
    // switches back through the first name and reads each name at once.
    let back = server.answered(
        "memstead_mem_set_schema",
        json!({ "mem": "kept", "schema": "default@1.3.0" }),
    );
    assert!(back.contains("switched"), "{back}");
    for name in ["kept", "twin", "view"] {
        let overview = server.answered("memstead_overview", json!({ "mem": name }));
        assert!(
            overview.contains("default@1.3.0") && !overview.contains("default@1.2.0"),
            "{name}: {overview}"
        );
    }
    drop(server);
    assert_eq!(pins(&ws), pinned("default@1.3.0"));
    let report = violations(&ws);
    assert!(!report.contains("HEALTH_STRICT_VIOLATIONS"), "{report}");

    // A switch to the pin the names already serve changes nothing.
    let again = ok_json(&ws, &["mem", "set-schema", "twin", "default@1.3.0"]);
    assert_eq!(again["outcome"], "noop", "{again}");
}

/// One read as a value: the mount names read as one name, a cluster id
/// as the opaque label of the workspace-wide partition it is (its
/// digits are not compared; the member and neighbour lists are), and a
/// JSON document by value. Three rows state the capability of the mount
/// and are the mount's own, never content of the mem: the `writable`
/// flag, the roster list that names the mem, and the overview's access
/// and origin lines. Those two lines add a token to the overview's
/// budget count, so `with_mount_lines` leaves that one figure out; two
/// writable names are compared with it.
fn as_one_mem(text: &str, with_mount_lines: bool) -> Value {
    let mut out = text.to_string();
    for name in ["kept", "twin", "view"] {
        out = replace_word(&out, name, "NAME");
    }
    for line in [
        "- **Access:** read-only\\n",
        "- **Origin:** first-party (this workspace writes the same branch under another mount name)\\n",
        "- **Access:** read-only\n",
        "- **Origin:** first-party (this workspace writes the same branch under another mount name)\n",
    ] {
        out = out.replace(line, "");
    }
    out = out
        .replace("\"writable\": true", "\"writable\": CAP")
        .replace("\"writable\": false", "\"writable\": CAP")
        .replace("\"writable\":true", "\"writable\":CAP")
        .replace("\"writable\":false", "\"writable\":CAP")
        .replace("\"read_mems\"", "\"roster\"")
        .replace("\"writable_mems\"", "\"roster\"");
    out = relabel(&out, "\"cluster_id\": \"");
    out = relabel(&out, "\"cluster_id\":\"");
    out = relabel(&out, "_cluster_id: ");
    out = relabel(&out, "## Cluster ");
    out = relabel(&out, "### Cluster ");
    if with_mount_lines {
        out = relabel(&out, "_budget_used: ");
    }
    serde_json::from_str(
        &out.replace(":CAP", ":\"CAP\"")
            .replace(": CAP", ": \"CAP\""),
    )
    .unwrap_or(Value::String(out))
}

/// Replace `word` where it stands as a whole word.
fn replace_word(text: &str, word: &str, with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(word) {
        let before = rest[..at].chars().next_back();
        let after = rest[at + word.len()..].chars().next();
        let inside = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        out.push_str(&rest[..at]);
        out.push_str(if inside(before) || inside(after) {
            word
        } else {
            with
        });
        rest = &rest[at + word.len()..];
    }
    out.push_str(rest);
    out
}

/// Replace the digits that follow each `prefix` by a fixed label.
fn relabel(text: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(prefix) {
        let from = at + prefix.len();
        let digits = rest[from..]
            .chars()
            .take_while(char::is_ascii_digit)
            .count();
        out.push_str(&rest[..from]);
        if digits > 0 {
            out.push('N');
        }
        rest = &rest[from + digits..];
    }
    out.push_str(rest);
    out
}

/// Every read of the closed list, through one name.
fn reads(ws: &Path, name: &str, ids: &[&str], with_mount_lines: bool) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    let mut read = |label: String, args: Vec<String>| {
        let mut all: Vec<&str> = args.iter().map(String::as_str).collect();
        all.push("--json");
        let done = run(ws, &all);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&done.stdout),
            String::from_utf8_lossy(&done.stderr)
        );
        out.push((
            label,
            json!({ "exit": done.status.code(), "answer": as_one_mem(&text, with_mount_lines) }),
        ));
    };
    let s = |parts: &[&str]| parts.iter().map(|p| p.to_string()).collect::<Vec<_>>();
    read("list".into(), s(&["list", "--mem", name]));
    read("search".into(), s(&["search", "target", "--mem", name]));
    read(
        "search, buried included".into(),
        s(&["search", "deleted", "--mem", name, "--include-buried"]),
    );
    for slug in ids {
        let id = format!("{name}--{slug}");
        read(format!("entity {slug}"), s(&["entity", &id]));
        read(
            format!("entity {slug} with its provenance"),
            s(&["entity", &id, "--provenance"]),
        );
        read(format!("anchors {slug}"), s(&["anchors", &id]));
        read(format!("relations {slug}"), s(&["relations", &id]));
        read(format!("context {slug}"), s(&["context", &id]));
    }
    // An id that names no entity falls back to a search of its path
    // within the mem; the mem's name is no search word.
    read(
        "context of an id that names no entity".into(),
        s(&["context", &format!("{name}--gamma")]),
    );
    read("overview".into(), s(&["overview", "--mem", name]));
    read(
        "health --mem".into(),
        s(&[
            "health",
            "--mem",
            name,
            "--include",
            "dangling_links",
            "--include",
            "checks",
            "--include",
            "bounds",
        ]),
    );
    read(
        "changes over the whole history".into(),
        s(&["changes", "--mem", name, "--since", WHOLE_HISTORY]),
    );
    read("anchors --mem".into(), s(&["anchors", "--mem", name]));
    read("checks".into(), s(&["checks", "--mem", name]));
    read("gates".into(), s(&["gates", "--mem", name]));
    read(
        "due".into(),
        s(&["due", "--mem", name, "--today", "2030-01-01"]),
    );
    out
}

/// The slice of the unscoped health report that speaks of one name:
/// every list element that names it, with the place it stands.
fn unscoped_health_slice(ws: &Path, name: &str) -> Vec<String> {
    let report = ok_json(
        ws,
        &[
            "health",
            "--include",
            "dangling_links",
            "--include",
            "checks",
            "--include",
            "bounds",
        ],
    );
    fn walk(value: &Value, place: &str, name: &str, out: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, inner) in map {
                    // The entry of another name is that name's slice.
                    if ["kept", "twin", "view"].contains(&key.as_str()) && key != name {
                        continue;
                    }
                    // The entry of this name is in the slice whole,
                    // its figures included.
                    if key == name {
                        out.push(format!(
                            "{}/NAME: {}",
                            as_one_mem(place, false),
                            as_one_mem(&inner.to_string(), false)
                        ));
                        continue;
                    }
                    walk(inner, &format!("{place}/{key}"), name, out);
                }
            }
            Value::Array(items) => {
                for item in items {
                    let text = item.to_string();
                    let names_it = replace_word(&text, name, "\u{1}") != text;
                    if names_it && !item.is_array() {
                        // Which roster list names the mem is the
                        // mount's capability, not the mem's content.
                        let place = place
                            .replace("/read_mems", "/roster")
                            .replace("/writable_mems", "/roster");
                        out.push(format!(
                            "{}: {}",
                            as_one_mem(&place, false),
                            as_one_mem(&text, false)
                        ));
                    } else {
                        walk(item, place, name, out);
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(&report, "", name, &mut out);
    out.sort();
    out
}

/// The reads of `first` (through `kept`) against the same reads
/// through the second writable name, figure for figure, and through
/// the read-only name, where the two lines the overview adds for such
/// a mount and the token they cost are left out on both sides.
fn compare_with_the_other_names(ws: &Path, ids: &[&str], first: &[(String, Value)]) {
    let second = reads(ws, "twin", ids, false);
    for ((label, a), (_, b)) in first.iter().zip(second.iter()) {
        assert_eq!(a, b, "`{label}` through kept and through twin");
    }
    let loose = reads(ws, "kept", ids, true);
    let third = reads(ws, "view", ids, true);
    assert_eq!(first.len(), second.len());
    assert_eq!(loose.len(), third.len());
    for ((label, a), (_, b)) in loose.iter().zip(third.iter()) {
        assert_eq!(a, b, "`{label}` through kept and through view");
    }
}

/// Add one url anchor to an entity, through the name its id carries.
fn anchor(ws: &Path, id: &str, url: &str) {
    let row = json!({ "artifact": url, "grain": "url", "class": "informed-by" }).to_string();
    ok(ws, &["update", id, "--auto-hash", "--anchor", &row]);
}

/// The three names on a schema that declares a due axis and a gated
/// transition, which no schema of the other fixture does: a `plan`
/// falls due by its `due_date` while it is a draft, and completes only
/// on confirmed checks of what verifies it.
fn names_on_a_gated_schema(root: &Path) -> PathBuf {
    let ws = two_names(root);
    mount_view(&ws);
    let dir = ws.join(".memstead").join("schemas").join("gated@0.1.0");
    fs::create_dir_all(dir.join("types")).unwrap();
    fs::write(
        dir.join("schema.yaml"),
        "name: gated\nversion: 0.1.0\ndescription: a due axis and a gate\nwhen_to_use: tests\ntypes:\n  - plan\n  - criterion\nrelationships:\n  mode: strict\n  definitions:\n    - name: VERIFIES\n      description: v\n      default_weight: 3.0\n      acyclic: true\n    - name: PART_OF\n      description: hier\n      default_weight: 1.0\n      acyclic: true\n    - name: _default\n      description: fallback\n      default_weight: 1.0\ncommunity:\n  resolution: 1.0\n  seed: 42\n",
    )
    .unwrap();
    let body = |name: &str, fields: &str, rest: &str| {
        format!(
            "name: {name}\ndescription: t\nwhen_to_use: Here\nsections:\n  - key: body\n    heading: Body\n    required: true\n    search_weight: 10.0\n    catch_all: true\n    write_rules: []\nmetadata_fields:{fields}\ntitle_weight: 100.0\ntext_fields:\n  - body\nhierarchy_relationship: PART_OF\nno_self_loop_relationships: []\nupdatable_fields:\n  - title\n  - body\nhealth_required_fields:\n  - body\nstaleness_threshold_days: 90\nwrite_rules: []\n{rest}"
        )
    };
    fs::write(
        dir.join("types").join("plan.yaml"),
        body(
            "plan",
            "\n  - key: status\n    description: s\n    field_type: string\n    default_value: draft\n    enum_values: [draft, complete]\n  - key: due_date\n    description: d\n    field_type: date",
            "due:\n  date_field: due_date\n  status_field: status\n  open_values: [draft]\nconstraints:\n  - kind: transition_requires_checks\n    field: status\n    to_value: complete\n    relationships: [VERIFIES]\n    direction: in\n    severity: block\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.join("types").join("criterion.yaml"),
        body("criterion", " []", ""),
    )
    .unwrap();
    ok(&ws, &["mem", "set-schema", "kept", "gated@0.1.0"]);
    ws
}

/// The due axis and the gates brief answer alike through each name
/// where the schema declares them and the mem holds what they list: a
/// plan that is overdue, a criterion that verifies it, a check on the
/// criterion, each written through another name than the one before.
/// The read-only name lists the plan as the workspace's own, as the
/// entity read labels it.
#[test]
fn the_due_axis_and_the_gates_answer_alike_through_each_name() {
    let root = TempDir::new().unwrap();
    let ws = names_on_a_gated_schema(root.path());
    ok(
        &ws,
        &[
            "create",
            "--mem",
            "kept",
            "--type",
            "plan",
            "--title",
            "Launch",
            "--section",
            "body=the plan",
            "--metadata",
            "due_date=2029-03-01",
            "--metadata",
            "status=draft",
        ],
    );
    ok(
        &ws,
        &[
            "create",
            "--mem",
            "twin",
            "--type",
            "criterion",
            "--title",
            "Holds",
            "--section",
            "body=it holds",
            "--relation",
            "VERIFIES:kept--launch",
        ],
    );
    ok(
        &ws,
        &[
            "check",
            "kept--holds",
            "--verdict",
            "ok",
            "--method",
            "read",
            "--identity",
            "checker-a",
            "--role",
            "checker",
        ],
    );
    anchor(&ws, "twin--launch", "https://example.invalid/plan");
    ok(
        &ws,
        &[
            "update",
            "twin--launch",
            "--auto-hash",
            "--section",
            "body=the plan, revised",
        ],
    );

    let ids = ["launch", "holds"];
    let first = reads(&ws, "kept", &ids, false);
    // Both reads are populated: the comparison is not one of two
    // empty answers.
    let answer = |label: &str| {
        let (_, value) = first.iter().find(|(l, _)| l == label).unwrap();
        value.to_string()
    };
    assert!(answer("due").contains("2029-03-01"), "{}", answer("due"));
    assert!(
        answer("gates").contains("NAME--holds"),
        "{}",
        answer("gates")
    );
    compare_with_the_other_names(&ws, &ids, &first);

    // The read-only name lists the workspace's own plan as its own.
    let due = ok_json(&ws, &["due", "--mem", "view", "--today", "2030-01-01"]);
    assert!(!due.to_string().contains("\"third_party\":true"), "{due}");
    // A read-only mount of a branch no name writes stays a third party's.
    ok(&ws, &["mem", "init", "apart", "--schema", "gated@0.1.0"]);
    ok(
        &ws,
        &[
            "create",
            "--mem",
            "apart",
            "--type",
            "plan",
            "--title",
            "Elsewhere",
            "--section",
            "body=another branch",
            "--metadata",
            "due_date=2029-03-01",
            "--metadata",
            "status=draft",
        ],
    );
    ok(
        &ws,
        &[
            "mem",
            "mount",
            "quoted",
            "--branch",
            "apart",
            "--operator-mode",
        ],
    );
    ok(&ws, &["mem", "unregister", "apart"]);
    let quoted = ok_json(&ws, &["due", "--mem", "quoted", "--today", "2030-01-01"]);
    assert!(
        quoted.to_string().contains("\"third_party\":true"),
        "{quoted}"
    );
}

/// The reverse lookup of an anchor lists the entity once under each
/// name the branch is mounted as, never one name's id three times.
#[test]
fn an_anchor_is_found_under_each_name_of_its_entity() {
    let root = TempDir::new().unwrap();
    let ws = two_names(root.path());
    mount_view(&ws);
    spec(&ws, "kept", "Alpha", "the target");
    anchor(&ws, "twin--alpha", "https://example.invalid/y");
    let found = ok(&ws, &["anchors", "--artifact", "https://example.invalid/y"]);
    for name in ["kept", "twin", "view"] {
        assert_eq!(
            found.matches(&format!("`{name}--alpha`")).count(),
            1,
            "{name}: {found}"
        );
    }
    // The archive asked of the name that did not write the row carries
    // it under its own name, and reads it where it is installed.
    let archive = root.path().join("kept.mem");
    ok(
        &ws,
        &[
            "export",
            "--format",
            "mem",
            "--mem",
            "kept",
            "-o",
            archive.to_str().unwrap(),
        ],
    );
    let other = root.path().join("elsewhere");
    fs::create_dir_all(&other).unwrap();
    ok(&other, &["mem-repo", "init", "."]);
    ok(&other, &["install", archive.to_str().unwrap()]);
    let installed = ok(&other, &["anchors", "kept--alpha"]);
    assert!(
        installed.contains("https://example.invalid/y"),
        "{installed}"
    );
    // A write through the other name finds the row and removes it with
    // the entity: no row is left behind under the name that wrote it.
    ok(&ws, &["delete", "kept--alpha"]);
    let gone = ok(&ws, &["anchors", "--artifact", "https://example.invalid/y"]);
    assert!(!gone.contains("--alpha"), "{gone}");
}

/// After writes through both names in turn (create, update, relate,
/// rename, delete with a successor, check), every read of the closed
/// list answers alike through the first name, the second and a third
/// read-only one, and the read-only name refuses a write.
#[test]
fn every_read_answers_alike_through_each_name() {
    let root = TempDir::new().unwrap();
    let ws = two_names(root.path());
    mount_view(&ws);
    spec(&ws, "kept", "Alpha", "the target");
    spec(&ws, "twin", "Beta", "see [[kept--alpha]] and [[alpha]]");
    spec(&ws, "kept", "Gamma", "see [[twin--beta]] here");
    spec(&ws, "twin", "Delta", "to be renamed, cites [[gamma]]");
    spec(&ws, "kept", "Epsilon", "to be deleted");
    spec(&ws, "twin", "Zeta", "to be deleted too");
    set_purpose(&ws, "twin--alpha", "the target, now citing [[kept--gamma]]");
    set_purpose(&ws, "kept--beta", "see [[twin--alpha]] only");
    ok(&ws, &["relate", "kept--alpha", "DEPENDS_ON", "twin--beta"]);
    ok(&ws, &["relate", "twin--gamma", "DEPENDS_ON", "kept--alpha"]);
    ok(
        &ws,
        &[
            "relate",
            "twin--gamma",
            "DEPENDS_ON",
            "kept--alpha",
            "--remove",
        ],
    );
    ok(&ws, &["rename", "kept--delta", "Delta Two", "--auto-hash"]);
    ok(&ws, &["rename", "twin--gamma", "Gamma Two", "--auto-hash"]);
    ok(
        &ws,
        &["delete", "kept--epsilon", "--successor", "twin--alpha"],
    );
    ok(&ws, &["delete", "twin--zeta", "--successor", "beta"]);
    for (id, who) in [("kept--alpha", "checker-a"), ("twin--beta", "checker-b")] {
        ok(
            &ws,
            &[
                "check",
                id,
                "--verdict",
                "ok",
                "--method",
                "read",
                "--identity",
                who,
                "--role",
                "checker",
            ],
        );
    }

    // An anchor on each of two entities, written through the name the
    // entity was not created through.
    anchor(&ws, "twin--alpha", "https://example.invalid/y");
    anchor(&ws, "kept--beta", "https://example.invalid/z");

    let ids = ["alpha", "beta", "gamma-two", "delta-two", "epsilon", "zeta"];
    let first = reads(&ws, "kept", &ids, false);
    let first_slice = unscoped_health_slice(&ws, "kept");
    assert!(first.len() >= 40, "the closed list is read in full");
    // The reads carry the writes: the fixture is not compared empty.
    let all = serde_json::to_string(&first).unwrap();
    for expected in [
        "NAME--gamma-two",
        "NAME--delta-two",
        "DEPENDS_ON",
        "checker-a",
        "example.invalid/y",
    ] {
        assert!(all.contains(expected), "{expected} is read: {all}");
    }
    compare_with_the_other_names(&ws, &ids, &first);
    for other in ["twin", "view"] {
        assert_eq!(
            first_slice,
            unscoped_health_slice(&ws, other),
            "the unscoped health slice of kept and of {other}"
        );
    }

    let refused = refusal(
        &ws,
        &[
            "update",
            "view--alpha",
            "--auto-hash",
            "--section",
            "purpose=through the read-only name",
        ],
    );
    assert_eq!(refused["code"], "READ_ONLY_MOUNT", "{refused}");
}

/// A read-only name of a branch this workspace writes under another
/// name serves that content as the workspace's own. A read-only mount
/// of a branch no name writes stays quoted as a third party's.
#[test]
fn a_read_only_name_of_a_branch_written_here_is_first_party() {
    let root = TempDir::new().unwrap();
    let ws = two_names(root.path());
    mount_view(&ws);
    spec(&ws, "kept", "Alpha", "the target");
    for name in ["kept", "twin", "view"] {
        let entity = ok(&ws, &["entity", &format!("{name}--alpha")]);
        assert!(entity.contains("_origin: first-party"), "{name}: {entity}");
        assert!(!entity.contains("memstead-quote-"), "{name}: {entity}");
    }
    let overview = ok(&ws, &["overview", "--mem", "view"]);
    assert!(
        overview.contains(
            "first-party (this workspace writes the same branch under another mount name)"
        ),
        "{overview}"
    );

    // The complement: a branch mounted read-only and by no writable
    // name.
    ok(&ws, &["mem", "init", "apart", "--schema", "default@1.3.0"]);
    spec(&ws, "apart", "Elsewhere", "another branch");
    ok(
        &ws,
        &[
            "mem",
            "mount",
            "peek",
            "--branch",
            "apart",
            "--operator-mode",
        ],
    );
    ok(&ws, &["mem", "unregister", "apart"]);
    let entity = ok(&ws, &["entity", "peek--elsewhere"]);
    assert!(entity.contains("_origin: third-party"), "{entity}");
    assert!(entity.contains("memstead-quote-"), "{entity}");
    // ... and the names of the other branch are not moved by it.
    let entity = ok(&ws, &["entity", "view--alpha"]);
    assert!(entity.contains("_origin: first-party"), "{entity}");
}
