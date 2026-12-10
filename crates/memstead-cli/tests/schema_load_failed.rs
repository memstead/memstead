//! A schema package that is present and does not load is named with
//! its fault on every path that resolves a pin, and it takes no mem out
//! of service except those pinned to it. "Not found" is said only when
//! no source holds the package.
//!
//! The broken package is `gears@0.1.0` with one key in a type file that
//! the loader refuses, placed where an older engine could have left it:
//! in the folder schema directory, and in the registry ref of a
//! mem-repo.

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

/// The pin the broken package answers.
const BROKEN: &str = "gears@0.1.0";
/// What the loader says about it.
const FAULT: &str = "unknown field `retired_key`";

fn memstead() -> Command {
    let mut cmd = Command::cargo_bin("memstead").expect("memstead binary must be built by cargo");
    cmd.env_remove("MEMSTEAD_OPERATOR_MODE")
        .env_remove("MEMSTEAD_WORKSPACE")
        .env_remove("MEMSTEAD_IDENTITY")
        .envs(AUTHOR);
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
                "clientInfo": { "name": "schema-load-failed-test", "version": "0" }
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

    /// The `result` of one `tools/call`.
    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let reply = self.request(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        );
        assert!(
            reply.get("result").is_some(),
            "{tool} answered no result: {reply}"
        );
        reply["result"].clone()
    }

    /// A call that must answer: its structured content.
    fn answered(&mut self, tool: &str, arguments: Value) -> Value {
        let result = self.call(tool, arguments.clone());
        assert!(
            !result["isError"].as_bool().unwrap_or(false),
            "{tool} {arguments} refused: {result}"
        );
        result["structuredContent"].clone()
    }

    /// A call that must refuse: its envelope.
    fn refused(&mut self, tool: &str, arguments: Value) -> Value {
        let result = self.call(tool, arguments.clone());
        assert!(
            result["isError"].as_bool().unwrap_or(false),
            "{tool} {arguments} answered: {result}"
        );
        result["structuredContent"].clone()
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One call against a server started for it.
fn mcp_refused(ws: &Path, tool: &str, arguments: Value) -> Value {
    Mcp::start(ws).refused(tool, arguments)
}

/// The answer names the package and the loader's fault under the typed
/// code, and sends nobody to obtain a package that is there.
fn assert_names_the_fault(envelope: &Value) {
    assert_eq!(envelope["code"], "SCHEMA_LOAD_FAILED", "{envelope}");
    assert_eq!(envelope["details"]["package"], BROKEN, "{envelope}");
    let fault = envelope["details"]["fault"].as_str().unwrap_or_default();
    assert!(fault.contains(FAULT), "{envelope}");
    assert!(
        envelope["details"]["location"]
            .as_str()
            .is_some_and(|l| l.contains(BROKEN)),
        "{envelope}"
    );
    let message = envelope["message"].as_str().unwrap_or_default();
    assert!(
        message.contains(BROKEN) && message.contains(FAULT),
        "{envelope}"
    );
    assert_sends_nobody_to_install(message);
}

/// A present, broken package is never answered with the advice that
/// fits an absent one.
fn assert_sends_nobody_to_install(text: &str) {
    for advice in ["schema install", "not found", "obtain", "No schema"] {
        assert!(
            !text.contains(advice),
            "a present package is answered with `{advice}`: {text}"
        );
    }
}

/// The mem is out of service for the fault: every operation that names
/// it says so.
fn assert_quarantined_for_the_fault(envelope: &Value) {
    assert_eq!(envelope["code"], "MEM_QUARANTINED", "{envelope}");
    assert_eq!(
        envelope["details"]["reason_code"], "SCHEMA_LOAD_FAILED",
        "{envelope}"
    );
    let reason = envelope["details"]["reason_message"]
        .as_str()
        .unwrap_or_default();
    assert!(
        reason.contains(BROKEN) && reason.contains(FAULT),
        "{envelope}"
    );
    assert_sends_nobody_to_install(reason);
}

/// The answer for a package no source holds: "not found", and not a
/// word about a fault.
fn assert_not_found_without_a_fault(envelope: &Value) {
    assert_eq!(envelope["code"], "SCHEMA_NOT_FOUND", "{envelope}");
    let message = envelope["message"].as_str().unwrap_or_default();
    for word in ["failed to load", "fault", "broken"] {
        assert!(!message.contains(word), "{envelope}");
    }
}

fn note(ws: &Path, mem: &str, title: &str) -> std::process::Output {
    run(
        ws,
        &[
            "create",
            "--mem",
            mem,
            "--title",
            title,
            "--type",
            "note",
            "--section",
            "summary=A note.",
        ],
    )
}

/// The reason a quarantined mem carries, read from the roster.
fn quarantine_reason(ws: &Path, mem: &str) -> Option<String> {
    let roster = ok_json(ws, &["mem", "list"]);
    roster["quarantined"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|q| q["mem"] == mem || q["name"] == mem)
        .map(|q| q["reason_code"].as_str().unwrap_or_default().to_string())
}

/// The pin of a mounted mem, read from the roster.
fn mounted_pin(ws: &Path, mem: &str) -> Option<String> {
    let roster = ok_json(ws, &["mem", "list"]);
    roster["mems"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| m["name"] == mem || m["mem"] == mem)
        .map(|m| {
            m["schema"]
                .as_str()
                .or(m["schema_ref"].as_str())
                .unwrap_or_default()
                .to_string()
        })
}

fn gitdir(ws: &Path) -> PathBuf {
    ws.join("mem-repo/.git").canonicalize().unwrap()
}

/// A mem-repo workspace whose registry holds `widgets@0.1.0` and
/// `gears@0.1.0`, with the mem `notes` pinned to the first and `cogs`
/// to the second, one entity each. The two authoring folders stay
/// beside it.
fn repo_workspace(ws: &Path) {
    fs::create_dir_all(ws).unwrap();
    ok(ws, &["mem-repo", "init", "."]);
    ok(ws, &["workspace", "allow-create", "--schema", "*", "*"]);
    for package in ["widgets", "gears"] {
        ok(ws, &["schema", "new", package]);
        ok(ws, &["schema", "install", package]);
    }
    ok(ws, &["mem", "init", "notes", "--schema", "widgets@0.1.0"]);
    ok(ws, &["mem", "init", "cogs", "--schema", BROKEN]);
    assert!(note(ws, "notes", "Held").status.success());
    assert!(note(ws, "cogs", "Wheel").status.success());
}

/// The two files of the `gears` authoring folder, the type file with
/// the key the loader refuses when `broken`.
fn gears_files(authoring: &Path, broken: bool) -> Vec<(String, Vec<u8>)> {
    let manifest = fs::read(authoring.join("schema.yaml")).unwrap();
    let mut note = fs::read(authoring.join("types/note.yaml")).unwrap();
    if broken {
        note.extend_from_slice(b"\nretired_key: 1\n");
    }
    vec![
        ("schema.yaml".to_string(), manifest),
        ("types/note.yaml".to_string(), note),
    ]
}

/// Leave `gears@0.1.0` in the registry ref of `ws` the way an engine
/// with another loader could have: the bytes written as they are, with
/// no validation in front.
fn break_in_registry(ws: &Path) {
    memstead_git_branch::storage_memstead::write_schema_to_memstead_ref(
        &gitdir(ws),
        "gears",
        "0.1.0",
        &gears_files(&ws.join("gears"), true),
    )
    .unwrap();
}

/// A folder workspace whose one mem `ws` is pinned to `gears@0.1.0`,
/// installed in `.memstead/schemas/`, holding one entity.
fn folder_workspace(root: &Path) -> PathBuf {
    let ws = root.join("ws");
    fs::create_dir_all(&ws).unwrap();
    ok(root, &["schema", "new", "gears"]);
    ok(&ws, &["quickstart"]);
    ok(&ws, &["delete", "ws--welcome-to-memstead"]);
    ok(&ws, &["schema", "install", "../gears"]);
    let switched = ok_json(&ws, &["mem", "set-schema", "ws", BROKEN]);
    assert_eq!(switched["outcome"], "switched", "{switched}");
    assert!(note(&ws, "ws", "Wheel").status.success());
    ws
}

fn folder_package(ws: &Path) -> PathBuf {
    ws.join(".memstead/schemas").join(BROKEN)
}

fn break_in_folder(ws: &Path) {
    let type_file = folder_package(ws).join("types/note.yaml");
    let mut note = fs::read(&type_file).unwrap();
    note.extend_from_slice(b"\nretired_key: 1\n");
    fs::write(type_file, note).unwrap();
}

// --- Boot -----------------------------------------------------------

/// Boot of a folder workspace: the mem pinned to the broken package is
/// quarantined with the reason `SCHEMA_LOAD_FAILED`, and every
/// operation that names it carries that reason and the fault.
#[test]
fn a_folder_workspace_boots_with_the_mem_quarantined_for_the_fault() {
    let root = TempDir::new().unwrap();
    let ws = folder_workspace(root.path());
    break_in_folder(&ws);

    assert_quarantined_for_the_fault(&refusal(&ws, &["entity", "ws--wheel"]));
    assert_quarantined_for_the_fault(&refusal(&ws, &["relations", "ws--wheel"]));
    assert_quarantined_for_the_fault(&refusal(&ws, &["health", "--mem", "ws"]));
    assert!(!note(&ws, "ws", "Another").status.success());
    assert_quarantined_for_the_fault(&mcp_refused(
        &ws,
        "memstead_entity",
        json!({ "id": "ws--wheel" }),
    ));
    assert_eq!(
        quarantine_reason(&ws, "ws").as_deref(),
        Some("SCHEMA_LOAD_FAILED")
    );
}

/// Boot of a mem-repo workspace, the package broken in the registry
/// ref: the same answer, and the mem pinned to the well-formed package
/// boots, reads and writes.
#[test]
fn a_mem_repo_workspace_boots_with_only_the_pinned_mem_quarantined() {
    let root = TempDir::new().unwrap();
    let ws = root.path().join("ws");
    repo_workspace(&ws);
    break_in_registry(&ws);

    assert_quarantined_for_the_fault(&refusal(&ws, &["entity", "cogs--wheel"]));
    assert_quarantined_for_the_fault(&mcp_refused(
        &ws,
        "memstead_entity",
        json!({ "id": "cogs--wheel" }),
    ));
    assert_eq!(
        quarantine_reason(&ws, "cogs").as_deref(),
        Some("SCHEMA_LOAD_FAILED")
    );

    // The other package of the same registry serves its mem.
    assert_eq!(mounted_pin(&ws, "notes").as_deref(), Some("widgets@0.1.0"));
    assert_eq!(
        ok_json(&ws, &["entity", "notes--held"])["id"],
        "notes--held"
    );
    assert!(note(&ws, "notes", "Written after").status.success());
    assert_eq!(
        ok_json(&ws, &["entity", "notes--written-after"])["id"],
        "notes--written-after"
    );
}

/// `repo_workspace` with `cogs` taken off the roster before the
/// package breaks: the registry holds the broken package, its branch
/// `cogs` still pins it, and no mem is out of service.
fn repo_workspace_with_cogs_unmounted(ws: &Path) {
    repo_workspace(ws);
    ok(ws, &["workspace", "allow-delete", "*"]);
    ok(ws, &["mem", "unregister", "cogs"]);
}

/// Double the first roster row, so that the boot fails and a repair
/// verb takes its path below boot. Returns the roster as it was.
fn roster_that_fails_to_boot(ws: &Path) -> Vec<u8> {
    let path = ws.join(".memstead/state/mounts.json");
    let original = fs::read(&path).unwrap();
    let mut roster: Value = serde_json::from_slice(&original).unwrap();
    let first = roster["mounts"][0].clone();
    roster["mounts"].as_array_mut().unwrap().push(first);
    fs::write(&path, serde_json::to_string_pretty(&roster).unwrap()).unwrap();
    let out = run(ws, &["mem", "list"]);
    assert!(
        !out.status.success(),
        "the doubled roster must fail the boot"
    );
    original
}

fn names_on_the_roster(ws: &Path) -> String {
    fs::read_to_string(ws.join(".memstead/state/mounts.json")).unwrap_or_default()
}

// --- A server that is running ----------------------------------------

/// A second process mounts a mem while a server runs, and the package
/// the mem pins is broken before the server's next operation: the
/// server quarantines the mem for the fault at that operation.
#[test]
fn a_running_server_quarantines_a_mem_mounted_meanwhile_for_the_fault() {
    let root = TempDir::new().unwrap();
    let ws = root.path().join("ws");
    repo_workspace_with_cogs_unmounted(&ws);

    let mut server = Mcp::start(&ws);
    assert_eq!(
        server.answered("memstead_entity", json!({ "id": "notes--held" }))["id"],
        "notes--held"
    );

    ok(&ws, &["mem", "mount", "cogs", "--branch", "cogs"]);
    break_in_registry(&ws);

    assert_quarantined_for_the_fault(
        &server.refused("memstead_entity", json!({ "id": "cogs--wheel" })),
    );
    assert_eq!(
        server.answered("memstead_entity", json!({ "id": "notes--held" }))["id"],
        "notes--held"
    );
}

/// `reload <mem>` of a mounted mem whose package broke since boot: the
/// mem is quarantined for the fault and the reply says so. Reloaded
/// again it stays quarantined for the same reason, and the reply names
/// the fault. On both sources.
#[test]
fn a_reload_of_a_mem_whose_package_broke_since_boot_quarantines_it_and_says_so() {
    let root = TempDir::new().unwrap();

    let repo = root.path().join("repo");
    repo_workspace(&repo);
    let mut server = Mcp::start(&repo);
    server.answered("memstead_entity", json!({ "id": "cogs--wheel" }));
    break_in_registry(&repo);
    for _ in 0..2 {
        assert_quarantined_for_the_fault(
            &server.refused("memstead_reload", json!({ "mem": "cogs" })),
        );
    }
    assert_quarantined_for_the_fault(
        &server.refused("memstead_entity", json!({ "id": "cogs--wheel" })),
    );
    server.answered("memstead_entity", json!({ "id": "notes--held" }));
    drop(server);
    // A process that boots on the broken package answers the same.
    assert_quarantined_for_the_fault(&refusal(&repo, &["reload", "--mem", "cogs"]));

    let folder = folder_workspace(&root.path().join("folder-root-of"));
    let mut server = Mcp::start(&folder);
    server.answered("memstead_entity", json!({ "id": "ws--wheel" }));
    break_in_folder(&folder);
    for _ in 0..2 {
        assert_quarantined_for_the_fault(
            &server.refused("memstead_reload", json!({ "mem": "ws" })),
        );
    }
    drop(server);
    assert_quarantined_for_the_fault(&refusal(&folder, &["reload", "--mem", "ws"]));
}

/// The one entry a full refresh reports for the broken package.
fn package_failures(refresh: &Value) -> Vec<&Value> {
    refresh["failures"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["item"] == format!("schema-package:{BROKEN}"))
        .collect()
}

/// `reload --full` completes, names the package and its fault in its
/// report, once, and leaves the mem pinned to it quarantined for the
/// fault. In a running server and in a process that boots on it, on
/// both sources.
#[test]
fn a_full_reload_names_the_package_and_leaves_its_mem_quarantined() {
    let root = TempDir::new().unwrap();

    let repo = root.path().join("repo");
    repo_workspace(&repo);
    let mut server = Mcp::start(&repo);
    server.answered("memstead_entity", json!({ "id": "cogs--wheel" }));
    break_in_registry(&repo);
    let reply = server.answered("memstead_reload", json!({ "full": true }));
    let failures = package_failures(&reply["refresh"]);
    assert_eq!(failures.len(), 1, "{reply}");
    assert!(
        failures[0]["error"].as_str().unwrap().contains(FAULT),
        "{reply}"
    );
    assert_eq!(
        reply["refresh"]["mems_quarantined"],
        json!(["cogs"]),
        "{reply}"
    );
    assert_quarantined_for_the_fault(
        &server.refused("memstead_entity", json!({ "id": "cogs--wheel" })),
    );
    server.answered("memstead_entity", json!({ "id": "notes--held" }));
    drop(server);

    for ws in [repo, {
        let folder = folder_workspace(&root.path().join("folder-root-of"));
        break_in_folder(&folder);
        folder
    }] {
        let reply = ok_json(&ws, &["reload", "--full"]);
        let failures = package_failures(&reply["refresh"]);
        assert_eq!(failures.len(), 1, "{reply}");
        assert!(
            failures[0]["error"].as_str().unwrap().contains(FAULT),
            "{reply}"
        );
        // The report a person reads names both as well.
        let text = ok(&ws, &["reload", "--full"]);
        assert!(text.contains(BROKEN) && text.contains(FAULT), "{text}");
        let roster = ok_json(&ws, &["mem", "list"]);
        assert_eq!(
            roster["quarantined"][0]["reason_code"], "SCHEMA_LOAD_FAILED",
            "{roster}"
        );
    }
}

// --- The verbs that take a pin ---------------------------------------

/// `mem set-schema <mem> <the broken ref>` is refused with the fault on
/// a mounted mem, on a quarantined mem and before the engine boots, and
/// the mem's pin does not move.
#[test]
fn set_schema_to_the_broken_ref_is_refused_and_no_pin_moves() {
    let root = TempDir::new().unwrap();

    // A mounted mem.
    let mounted = root.path().join("mounted");
    repo_workspace_with_cogs_unmounted(&mounted);
    break_in_registry(&mounted);
    assert_names_the_fault(&refusal(&mounted, &["mem", "set-schema", "notes", BROKEN]));
    assert_names_the_fault(&mcp_refused(
        &mounted,
        "memstead_mem_set_schema",
        json!({ "mem": "notes", "schema": BROKEN }),
    ));
    assert_eq!(
        mounted_pin(&mounted, "notes").as_deref(),
        Some("widgets@0.1.0")
    );

    // A quarantined mem, in a mem-repo workspace and in a folder one.
    let quarantined = root.path().join("quarantined");
    repo_workspace(&quarantined);
    break_in_registry(&quarantined);
    assert_names_the_fault(&refusal(
        &quarantined,
        &["mem", "set-schema", "cogs", BROKEN],
    ));
    assert_names_the_fault(&mcp_refused(
        &quarantined,
        "memstead_mem_set_schema",
        json!({ "mem": "cogs", "schema": BROKEN }),
    ));
    assert_eq!(
        quarantine_reason(&quarantined, "cogs").as_deref(),
        Some("SCHEMA_LOAD_FAILED")
    );
    // A mounted mem beside the quarantined one: the answer is the
    // fault of the target, not that another mem is out of service.
    assert_names_the_fault(&refusal(
        &quarantined,
        &["mem", "set-schema", "notes", BROKEN],
    ));
    assert_names_the_fault(&mcp_refused(
        &quarantined,
        "memstead_mem_set_schema",
        json!({ "mem": "notes", "schema": BROKEN }),
    ));
    assert_not_found_without_a_fault(&refusal(
        &quarantined,
        &["mem", "set-schema", "notes", "sprockets@0.1.0"],
    ));
    assert_eq!(
        mounted_pin(&quarantined, "notes").as_deref(),
        Some("widgets@0.1.0")
    );
    let folder = folder_workspace(&root.path().join("folder-root-of"));
    break_in_folder(&folder);
    assert_names_the_fault(&refusal(&folder, &["mem", "set-schema", "ws", BROKEN]));
    assert_eq!(
        quarantine_reason(&folder, "ws").as_deref(),
        Some("SCHEMA_LOAD_FAILED")
    );

    // Before the engine boots.
    let roster = names_on_the_roster(&mounted);
    let original = roster_that_fails_to_boot(&mounted);
    assert_names_the_fault(&refusal(&mounted, &["mem", "set-schema", "notes", BROKEN]));
    fs::write(mounted.join(".memstead/state/mounts.json"), original).unwrap();
    assert_eq!(names_on_the_roster(&mounted), roster);
    assert_eq!(
        mounted_pin(&mounted, "notes").as_deref(),
        Some("widgets@0.1.0")
    );
}

/// `mem mount --branch` of a branch pinned to the broken package is
/// refused with `SCHEMA_LOAD_FAILED` as the wire code, in the mem-repo
/// the branch lives in and from another workspace by `--gitdir`, and
/// nothing is mounted.
#[test]
fn a_mount_of_a_branch_pinned_to_the_broken_package_is_refused_by_its_code() {
    let root = TempDir::new().unwrap();
    let holder = root.path().join("holder");
    repo_workspace_with_cogs_unmounted(&holder);

    // Another workspace that reads the holder's mem-repo.
    let view = root.path().join("view");
    fs::create_dir_all(&view).unwrap();
    let holder_gitdir = gitdir(&holder);
    let holder_gitdir = holder_gitdir.to_str().unwrap();
    ok(
        &view,
        &[
            "mem",
            "mount",
            "notes",
            "--branch",
            "notes",
            "--gitdir",
            holder_gitdir,
            "--new-workspace",
            "--operator-mode",
        ],
    );
    break_in_registry(&holder);

    let before = names_on_the_roster(&holder);
    assert_names_the_fault(&refusal(
        &holder,
        &["mem", "mount", "cogs", "--branch", "cogs"],
    ));
    assert_eq!(names_on_the_roster(&holder), before);
    let roster = ok_json(&holder, &["mem", "list"]);
    assert!(!roster.to_string().contains("cogs"), "{roster}");

    let before = names_on_the_roster(&view);
    assert_names_the_fault(&refusal(
        &view,
        &[
            "mem",
            "mount",
            "cogs",
            "--branch",
            "cogs",
            "--gitdir",
            holder_gitdir,
            "--operator-mode",
        ],
    ));
    assert_eq!(names_on_the_roster(&view), before);
    assert_eq!(
        ok_json(&view, &["entity", "notes--held"])["id"],
        "notes--held"
    );
}

/// `mem init <new> --schema <the broken ref>` is refused with the
/// fault and creates nothing. The folder schema directory is a source a
/// mem-repo workspace reads as well: a package broken there answers the
/// same.
#[test]
fn mem_init_under_the_broken_ref_creates_nothing() {
    let root = TempDir::new().unwrap();
    let ws = root.path().join("ws");
    repo_workspace_with_cogs_unmounted(&ws);
    break_in_registry(&ws);

    let before = names_on_the_roster(&ws);
    assert_names_the_fault(&refusal(&ws, &["mem", "init", "fresh", "--schema", BROKEN]));
    assert_names_the_fault(&mcp_refused(
        &ws,
        "memstead_mem_create",
        json!({ "name": "fresh", "location": "fresh", "schema": BROKEN }),
    ));
    assert_eq!(names_on_the_roster(&ws), before);
    assert!(!ws.join("fresh").exists());

    // The same pin, held broken by the folder schema directory only.
    let other = root.path().join("other");
    fs::create_dir_all(&other).unwrap();
    ok(&other, &["mem-repo", "init", "."]);
    ok(&other, &["workspace", "allow-create", "--schema", "*", "*"]);
    let package = folder_package(&other);
    fs::create_dir_all(package.join("types")).unwrap();
    for (name, bytes) in gears_files(&ws.join("gears"), true) {
        fs::write(package.join(name), bytes).unwrap();
    }
    assert_names_the_fault(&refusal(
        &other,
        &["mem", "init", "fresh", "--schema", BROKEN],
    ));
    assert!(!names_on_the_roster(&other).contains("fresh"));
}

// --- The reads that take a ref ---------------------------------------

/// A schema read by ref, and the conformance read that takes a target
/// schema, answer the broken ref with the fault: over MCP and on the
/// command line, on both sources.
#[test]
fn a_read_by_the_broken_ref_names_the_fault() {
    let root = TempDir::new().unwrap();
    let repo = root.path().join("repo");
    repo_workspace_with_cogs_unmounted(&repo);
    break_in_registry(&repo);
    // A folder workspace with a second, loadable package for its mem.
    let folder = folder_workspace(&root.path().join("folder-root-of"));
    ok(
        root.path().join("folder-root-of").as_path(),
        &["schema", "new", "widgets"],
    );
    ok(&folder, &["schema", "install", "../widgets"]);
    ok(&folder, &["mem", "set-schema", "ws", "widgets@0.1.0"]);
    break_in_folder(&folder);

    for ws in [&repo, &folder] {
        assert_names_the_fault(&refusal(ws, &["schema", BROKEN]));
        assert_names_the_fault(&mcp_refused(
            ws,
            "memstead_schema",
            json!({ "name": BROKEN }),
        ));
        assert_names_the_fault(&refusal(
            ws,
            &[
                "health",
                "--include",
                "conformance",
                "--target-schema",
                BROKEN,
            ],
        ));
        assert_names_the_fault(&mcp_refused(
            ws,
            "memstead_health",
            json!({ "include": ["conformance"], "target_schema": BROKEN }),
        ));
    }
}

/// The conformance read resolves its target schema also where no mem
/// is in service to be judged against it: every mem of the workspace
/// is out of service, or the scope is a mem the scan does not cover.
/// The broken ref answers with the fault, an absent one is not found;
/// neither reads as a clean result.
#[test]
fn a_target_schema_is_resolved_where_no_mem_is_in_service() {
    let root = TempDir::new().unwrap();
    // The folder workspace's one mem is pinned to the broken package.
    let folder = folder_workspace(root.path());
    break_in_folder(&folder);
    // The mem-repo workspace keeps only mems pinned to it.
    let repo = root.path().join("repo");
    repo_workspace(&repo);
    ok(&repo, &["workspace", "allow-delete", "*"]);
    ok(&repo, &["mem", "unregister", "notes"]);
    break_in_registry(&repo);

    for ws in [&repo, &folder] {
        assert!(
            ok_json(ws, &["mem", "list"])["mems"]
                .as_array()
                .is_none_or(Vec::is_empty),
            "no mem is in service"
        );
        for include in ["conformance", "integrity"] {
            assert_names_the_fault(&refusal(
                ws,
                &["health", "--include", include, "--target-schema", BROKEN],
            ));
            assert_names_the_fault(&mcp_refused(
                ws,
                "memstead_health",
                json!({ "include": [include], "target_schema": BROKEN }),
            ));
            assert_not_found_without_a_fault(&refusal(
                ws,
                &[
                    "health",
                    "--include",
                    include,
                    "--target-schema",
                    "nothing@0.1.0",
                ],
            ));
            assert_not_found_without_a_fault(&mcp_refused(
                ws,
                "memstead_health",
                json!({ "include": [include], "target_schema": "nothing@0.1.0" }),
            ));
        }
        // Without a target the read still answers.
        ok(ws, &["health", "--include", "conformance"]);
    }

    // The target is no mem's pin: the answer names no mem, and where
    // the name is installed at another version it names that version
    // and no repin of a mem.
    let other_version = refusal(
        &repo,
        &[
            "health",
            "--include",
            "conformance",
            "--target-schema",
            "widgets@0.2.0",
        ],
    );
    assert_not_found_without_a_fault(&other_version);
    let message = other_version["message"].as_str().unwrap();
    assert!(
        message.starts_with("schema pin \"widgets@0.2.0\"")
            && message.contains("the newest installed version is widgets@0.1.0")
            && !message.contains("set-schema"),
        "{other_version}"
    );
    assert!(
        other_version["details"].get("mem").is_none(),
        "{other_version}"
    );
    let broken = refusal(
        &repo,
        &[
            "health",
            "--include",
            "conformance",
            "--target-schema",
            BROKEN,
        ],
    );
    assert!(broken["details"].get("mem").is_none(), "{broken}");
    assert!(
        !broken["message"].as_str().unwrap().starts_with("mem"),
        "{broken}"
    );
}

/// A folder package is matched to the pin whatever valid YAML spelling
/// its manifest uses for name and version; where the manifest does not
/// parse at all, the name of the package directory stands in.
#[test]
fn a_folder_package_is_matched_to_the_pin_in_every_manifest_spelling() {
    let spellings: [(&str, &str); 4] = [
        ("name: gears", "version: 0.1.0"),
        ("name: 'gears'", "version: \"0.1.0\" # sealed"),
        ("name: \"gears\"   # the package", "version: '0.1.0'"),
        ("\"name\": gears", "\"version\": 0.1.0"),
    ];
    for (name, version) in spellings {
        let root = TempDir::new().unwrap();
        let ws = folder_workspace(root.path());
        break_in_folder(&ws);
        let manifest_path = folder_package(&ws).join("schema.yaml");
        let manifest = fs::read_to_string(&manifest_path)
            .unwrap()
            .replace("\nname: gears\n", &format!("\n{name}\n"))
            .replace("\nversion: 0.1.0\n", &format!("\n{version}\n"));
        assert!(manifest.contains(name) && manifest.contains(version));
        fs::write(&manifest_path, manifest).unwrap();

        assert_quarantined_for_the_fault(&refusal(&ws, &["entity", "ws--wheel"]));
        assert_names_the_fault(&refusal(&ws, &["mem", "set-schema", "ws", BROKEN]));
    }

    // A manifest no YAML reader takes: the directory name is the pin.
    let root = TempDir::new().unwrap();
    let ws = folder_workspace(root.path());
    fs::write(folder_package(&ws).join("schema.yaml"), "name: [gears\n").unwrap();
    let envelope = refusal(&ws, &["entity", "ws--wheel"]);
    assert_eq!(envelope["code"], "MEM_QUARANTINED", "{envelope}");
    assert_eq!(
        envelope["details"]["reason_code"], "SCHEMA_LOAD_FAILED",
        "{envelope}"
    );
    let envelope = refusal(&ws, &["mem", "set-schema", "ws", BROKEN]);
    assert_eq!(envelope["code"], "SCHEMA_LOAD_FAILED", "{envelope}");
    assert_eq!(envelope["details"]["package"], BROKEN, "{envelope}");
}

// --- What stays as it was --------------------------------------------

/// With no package of the pinned name in any source, each path gives
/// the answer it gave before, and no message speaks of a fault. With
/// the right name at another version only, the answer names the
/// versions found.
#[test]
fn an_absent_package_is_still_not_found_and_no_fault_is_spoken_of() {
    let root = TempDir::new().unwrap();
    let ws = root.path().join("ws");
    repo_workspace_with_cogs_unmounted(&ws);
    const ABSENT: &str = "sprockets@0.1.0";

    assert_not_found_without_a_fault(&refusal(&ws, &["mem", "set-schema", "notes", ABSENT]));
    assert_not_found_without_a_fault(&mcp_refused(
        &ws,
        "memstead_mem_set_schema",
        json!({ "mem": "notes", "schema": ABSENT }),
    ));
    assert_not_found_without_a_fault(&refusal(&ws, &["mem", "init", "fresh", "--schema", ABSENT]));
    assert_not_found_without_a_fault(&refusal(&ws, &["schema", ABSENT]));
    assert_not_found_without_a_fault(&mcp_refused(
        &ws,
        "memstead_schema",
        json!({ "name": ABSENT }),
    ));
    assert_not_found_without_a_fault(&refusal(
        &ws,
        &[
            "health",
            "--include",
            "conformance",
            "--target-schema",
            ABSENT,
        ],
    ));
    assert_not_found_without_a_fault(&mcp_refused(
        &ws,
        "memstead_health",
        json!({ "include": ["conformance"], "target_schema": ABSENT }),
    ));

    // Another version of a package that is there, loadable or broken.
    for broken in [false, true] {
        if broken {
            break_in_registry(&ws);
        }
        let envelope = refusal(&ws, &["mem", "set-schema", "notes", "gears@0.2.0"]);
        assert_eq!(envelope["code"], "SCHEMA_NOT_FOUND", "{envelope}");
        let local = &envelope["details"]["sources"][0];
        let message = envelope["message"].as_str().unwrap();
        if broken {
            // The version that is there does not load: it is named as
            // that, and nobody is sent to install what is installed.
            assert_eq!(local["versions_found"], json!([]), "{envelope}");
            assert_eq!(
                local["versions_failed_to_load"],
                json!(["0.1.0"]),
                "{envelope}"
            );
            assert!(message.contains("holds 0.1.0 as a package that fails to load"));
            assert!(!message.contains("schema install"), "{envelope}");
        } else {
            assert_not_found_without_a_fault(&envelope);
            assert_eq!(local["versions_found"], json!(["0.1.0"]), "{envelope}");
            assert!(local.get("versions_failed_to_load").is_none(), "{envelope}");
            assert!(message.contains("holds 0.1.0"), "{envelope}");
        }
    }

    // A package that left its source: the mem is quarantined as not
    // found, as before.
    let folder = folder_workspace(&root.path().join("folder-root-of"));
    fs::remove_dir_all(folder_package(&folder)).unwrap();
    let envelope = refusal(&folder, &["entity", "ws--wheel"]);
    assert_eq!(envelope["code"], "MEM_QUARANTINED", "{envelope}");
    assert_eq!(
        envelope["details"]["reason_code"], "SCHEMA_NOT_FOUND",
        "{envelope}"
    );
    let reason = envelope["details"]["reason_message"].as_str().unwrap();
    assert!(!reason.contains("failed to load"), "{envelope}");
}

/// `mem set-schema` of a mem quarantined for the fault to a package
/// that loads passes and brings the mem back.
#[test]
fn set_schema_to_a_package_that_loads_brings_the_quarantined_mem_back() {
    let root = TempDir::new().unwrap();
    let ws = root.path().join("ws");
    repo_workspace(&ws);
    break_in_registry(&ws);
    assert_eq!(
        quarantine_reason(&ws, "cogs").as_deref(),
        Some("SCHEMA_LOAD_FAILED")
    );

    ok(&ws, &["mem", "set-schema", "cogs", "widgets@0.1.0"]);
    assert_eq!(mounted_pin(&ws, "cogs").as_deref(), Some("widgets@0.1.0"));
    assert_eq!(
        ok_json(&ws, &["entity", "cogs--wheel"])["id"],
        "cogs--wheel"
    );
    assert!(note(&ws, "cogs", "Written after").status.success());
}

/// Two mems are out of service for the fault. Each is repaired by its
/// own `mem set-schema`, in either order, on the command line and over
/// MCP: the other mem out of service does not stand in front of the
/// repair, and stays as it was until its own.
#[test]
fn each_of_two_quarantined_mems_is_repaired_by_its_own_set_schema() {
    let root = TempDir::new().unwrap();
    let ws = root.path().join("ws");
    repo_workspace(&ws);
    ok(&ws, &["mem", "init", "held", "--schema", BROKEN]);
    assert!(note(&ws, "held", "Wheel").status.success());
    break_in_registry(&ws);
    for mem in ["cogs", "held"] {
        assert_eq!(
            quarantine_reason(&ws, mem).as_deref(),
            Some("SCHEMA_LOAD_FAILED")
        );
    }

    // The later name first, so the one the lock meets first is the
    // other mem.
    let switched = ok_json(&ws, &["mem", "set-schema", "held", "widgets@0.1.0"]);
    assert_eq!(switched["outcome"], "switched", "{switched}");
    assert_eq!(mounted_pin(&ws, "held").as_deref(), Some("widgets@0.1.0"));
    assert_eq!(
        ok_json(&ws, &["entity", "held--wheel"])["id"],
        "held--wheel"
    );
    // The other mem is still out of service, for its own reason.
    assert_quarantined_for_the_fault(&refusal(&ws, &["entity", "cogs--wheel"]));
    // A broken target is still refused beside it.
    assert_names_the_fault(&refusal(&ws, &["mem", "set-schema", "cogs", BROKEN]));

    let mut server = Mcp::start(&ws);
    let switched = server.answered(
        "memstead_mem_set_schema",
        json!({ "mem": "cogs", "schema": "widgets@0.1.0" }),
    );
    assert_eq!(switched["outcome"], "switched", "{switched}");
    assert_eq!(
        server.answered("memstead_entity", json!({ "id": "cogs--wheel" }))["id"],
        "cogs--wheel"
    );
    drop(server);
    assert!(note(&ws, "cogs", "Written after").status.success());
    assert!(note(&ws, "held", "Written after").status.success());
}

// --- Two clones of one remote ------------------------------------------

fn git(dir: &Path, args: &[&str]) {
    let out = StdCommand::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

struct Pair {
    _root: TempDir,
    remote: PathBuf,
    a: PathBuf,
    b: PathBuf,
}

/// Workspace `a` (`repo_workspace`) pushed to a bare remote, and a
/// second clone `b` of that remote carrying the same roster, pulled and
/// healthy.
fn pair() -> Pair {
    let root = TempDir::new().unwrap();
    let remote = root.path().join("remote.git");
    let a = root.path().join("a");
    let b = root.path().join("b");
    git(root.path(), &["init", "-q", "--bare", "remote.git"]);
    repo_workspace(&a);
    ok(
        &a,
        &["mem-repo", "remote-add", "origin", remote.to_str().unwrap()],
    );
    ok(&a, &["push", "--all"]);

    fs::create_dir_all(&b).unwrap();
    copy_dir(&a.join(".memstead"), &b.join(".memstead"));
    let _ = fs::remove_dir_all(b.join(".memstead/state/checks"));
    git(
        root.path(),
        &["clone", "-q", remote.to_str().unwrap(), "b/mem-repo"],
    );
    ok(&b, &["pull", "--all"]);
    assert_eq!(mounted_pin(&b, "cogs").as_deref(), Some(BROKEN));
    assert_eq!(mounted_pin(&b, "notes").as_deref(), Some("widgets@0.1.0"));
    Pair {
        _root: root,
        remote,
        a,
        b,
    }
}

fn printed(out: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// In a healthy second clone, `pull --all` from a remote whose registry
/// gained the broken package moves the ref, names the package and its
/// fault, and leaves the mem pinned to it quarantined for the fault
/// while the mem pinned to the well-formed package serves. A reload
/// keeps the reason, a strict health run fails naming the mem and the
/// reason, and an install of the broken package is refused as before.
/// A corrected package, installed here or pulled, brings the mem back.
#[test]
fn a_pull_that_brings_the_broken_package_takes_only_its_mem_out_of_service() {
    let fx = pair();
    break_in_registry(&fx.a);
    ok(&fx.a, &["push", "--all"]);

    // The pull completes and its report names the package and the fault.
    let pulled = run(&fx.b, &["pull", "--all"]);
    let text = printed(&pulled);
    eprintln!("PULL TEXT: {text}");
    assert!(text.contains(BROKEN) && text.contains(FAULT), "{text}");
    assert_sends_nobody_to_install(&text);
    let pulled = run(&fx.b, &["pull", "--all", "--json"]);
    let text = printed(&pulled);
    eprintln!("PULL JSON: {text}");
    assert!(text.contains(BROKEN) && text.contains(FAULT), "{text}");

    // The ref moved: this clone holds the broken package now.
    assert_names_the_fault(&refusal(&fx.b, &["schema", BROKEN]));
    assert_eq!(
        quarantine_reason(&fx.b, "cogs").as_deref(),
        Some("SCHEMA_LOAD_FAILED")
    );
    assert_quarantined_for_the_fault(&refusal(&fx.b, &["entity", "cogs--wheel"]));
    // The mem on the well-formed package reads and writes.
    assert_eq!(
        ok_json(&fx.b, &["entity", "notes--held"])["id"],
        "notes--held"
    );
    assert!(note(&fx.b, "notes", "Written after").status.success());

    // A reload while the package still fails keeps the reason.
    assert_quarantined_for_the_fault(&refusal(&fx.b, &["reload", "--mem", "cogs"]));
    let reloaded = run(&fx.b, &["reload", "--full", "--json"]);
    assert!(reloaded.status.success(), "{}", printed(&reloaded));
    assert_eq!(
        quarantine_reason(&fx.b, "cogs").as_deref(),
        Some("SCHEMA_LOAD_FAILED")
    );

    // A strict health run fails, naming the mem and the reason.
    let strict = run(&fx.b, &["health", "--strict"]);
    let text = printed(&strict);
    assert!(!strict.status.success(), "{text}");
    assert!(
        text.contains("cogs") && text.contains("SCHEMA_LOAD_FAILED"),
        "{text}"
    );

    // An install of a package this engine cannot load is refused and
    // installs nothing.
    let unloadable = fx.b.join("unloadable");
    for (name, bytes) in gears_files(&fx.a.join("gears"), true) {
        let path = unloadable.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let envelope = refusal(&fx.b, &["schema", "install", "unloadable"]);
    assert_eq!(envelope["code"], "SCHEMA_VALIDATION_FAILED", "{envelope}");
    assert_eq!(
        quarantine_reason(&fx.b, "cogs").as_deref(),
        Some("SCHEMA_LOAD_FAILED")
    );

    // Repair in this clone: the corrected package is installed, and a
    // pull finds the mem in service again.
    ok(
        &fx.b,
        &["schema", "install", fx.a.join("gears").to_str().unwrap()],
    );
    let pulled = run(&fx.b, &["pull", "--all"]);
    assert!(pulled.status.success(), "{}", printed(&pulled));
    assert_eq!(mounted_pin(&fx.b, "cogs").as_deref(), Some(BROKEN));
    assert_eq!(
        ok_json(&fx.b, &["entity", "cogs--wheel"])["id"],
        "cogs--wheel"
    );
    ok(&fx.b, &["push", "--all"]);

    // Repair by the pull that brings the corrected package: the first
    // clone still boots with the mem quarantined, and the pull itself
    // brings it back.
    assert_eq!(
        quarantine_reason(&fx.a, "cogs").as_deref(),
        Some("SCHEMA_LOAD_FAILED")
    );
    let pulled = run(&fx.a, &["pull", "--all"]);
    let text = printed(&pulled);
    eprintln!("REPAIR PULL: {text}");
    assert!(pulled.status.success(), "{text}");
    assert!(!text.contains(FAULT), "{text}");
    assert_eq!(mounted_pin(&fx.a, "cogs").as_deref(), Some(BROKEN));
    assert_eq!(
        ok_json(&fx.a, &["entity", "cogs--wheel"])["id"],
        "cogs--wheel"
    );
    let _ = &fx.remote;
}

/// A server that booted with the mem quarantined for the fault serves
/// it again after the package is replaced by one that loads and the
/// mem is reloaded. On both sources.
#[test]
fn a_corrected_package_and_a_reload_bring_the_mem_back_in_a_running_server() {
    let root = TempDir::new().unwrap();

    let repo = root.path().join("repo");
    repo_workspace(&repo);
    break_in_registry(&repo);
    let mut server = Mcp::start(&repo);
    assert_quarantined_for_the_fault(
        &server.refused("memstead_entity", json!({ "id": "cogs--wheel" })),
    );
    ok(&repo, &["schema", "install", "gears"]);
    let reply = server.answered("memstead_reload", json!({ "mem": "cogs" }));
    assert_eq!(reply["reports"][0]["mem"], "cogs", "{reply}");
    assert_eq!(
        server.answered("memstead_entity", json!({ "id": "cogs--wheel" }))["id"],
        "cogs--wheel"
    );
    drop(server);

    let folder = folder_workspace(&root.path().join("folder-root-of"));
    let type_file = folder_package(&folder).join("types/note.yaml");
    let loadable = fs::read(&type_file).unwrap();
    break_in_folder(&folder);
    let mut server = Mcp::start(&folder);
    assert_quarantined_for_the_fault(
        &server.refused("memstead_entity", json!({ "id": "ws--wheel" })),
    );
    fs::write(&type_file, loadable).unwrap();
    let reply = server.answered("memstead_reload", json!({ "mem": "ws" }));
    assert_eq!(reply["reports"][0]["mem"], "ws", "{reply}");
    assert_eq!(
        server.answered("memstead_entity", json!({ "id": "ws--wheel" }))["id"],
        "ws--wheel"
    );
}

/// A fork from a remote copies the source's pin and resolves it here.
/// A workspace that holds the pinned package only broken refuses the
/// fork with the fault and creates nothing; one that does not hold it
/// at all is told it is not found, as before.
#[test]
fn a_fork_whose_pin_this_workspace_holds_only_broken_is_refused_with_the_fault() {
    let fx = pair();
    let third = fx.a.parent().unwrap().join("third");
    fs::create_dir_all(&third).unwrap();
    ok(&third, &["mem-repo", "init", "."]);
    ok(&third, &["workspace", "allow-create", "--schema", "*", "*"]);
    ok(
        &third,
        &[
            "mem-repo",
            "remote-add",
            "origin",
            fx.remote.to_str().unwrap(),
        ],
    );

    let fork = ["mem", "fork", "cogs", "cogs-fork", "--remote", "origin"];
    let envelope = refusal(&third, &fork);
    assert_not_found_without_a_fault(&envelope);
    assert!(!names_on_the_roster(&third).contains("cogs-fork"));

    // The package arrives and a mem of this workspace is pinned to it;
    // then it breaks, and that mem is out of service.
    let authoring = fx.a.join("gears");
    ok(&third, &["schema", "install", authoring.to_str().unwrap()]);
    ok(&third, &["mem", "init", "held", "--schema", BROKEN]);
    memstead_git_branch::storage_memstead::write_schema_to_memstead_ref(
        &gitdir(&third),
        "gears",
        "0.1.0",
        &gears_files(&authoring, true),
    )
    .unwrap();
    assert_eq!(
        quarantine_reason(&third, "held").as_deref(),
        Some("SCHEMA_LOAD_FAILED")
    );

    // The fork is answered with the cause of its own pin, beside a mem
    // that is out of service: the fault for the package held broken,
    // "not found" for the one this workspace does not hold.
    assert_names_the_fault(&refusal(&third, &fork));
    assert_not_found_without_a_fault(&refusal(
        &third,
        &["mem", "fork", "notes", "notes-fork", "--remote", "origin"],
    ));
    let roster = names_on_the_roster(&third);
    assert!(!roster.contains("cogs-fork") && !roster.contains("notes-fork"));
    assert!(!third.join("cogs-fork").exists());

    // With the mem off the roster the answers are the same.
    ok(&third, &["workspace", "allow-delete", "*"]);
    ok(&third, &["mem", "unregister", "held"]);
    assert_names_the_fault(&refusal(&third, &fork));
}

// --- Every operation that names the mem ------------------------------

/// The envelope answers for `mem` itself: out of service, with the
/// reason and the fault, whichever other mem is out of service too.
fn quarantine_mismatch(envelope: &Value, mem: &str) -> Option<String> {
    let reason = envelope["details"]["reason_message"]
        .as_str()
        .unwrap_or_default();
    let holds = envelope["code"] == "MEM_QUARANTINED"
        && envelope["details"]["mem"] == mem
        && envelope["details"]["reason_code"] == "SCHEMA_LOAD_FAILED"
        && reason.contains(BROKEN)
        && reason.contains(FAULT);
    (!holds).then(|| envelope.to_string())
}

/// Two mems are out of service for the same broken package. Every
/// operation that takes one of them, or an entity of it, as its subject
/// answers `MEM_QUARANTINED` for that mem with the reason and the
/// fault, on the command line and over MCP, and so does every verb that
/// is given its name for a new mem (`mem init`, `mem mount`, `mem fork`,
/// `mem rename`). The list is the closed roster of such operations (a
/// batch verb refuses `BATCH_REFUSED` and carries this answer per
/// entry); the verbs that repair a mem out of
/// service (`mem set-schema`, `reload`, `pull`, `branch-reset`,
/// `mem unregister`) and the reads of the roster and of the check rows
/// where they live (`mem list`, `status`, `checks`) are not on it.
#[test]
fn every_operation_that_names_a_mem_out_of_service_answers_for_that_mem() {
    let root = TempDir::new().unwrap();
    let ws = root.path().join("ws");
    repo_workspace(&ws);
    ok(&ws, &["mem", "init", "held", "--schema", BROKEN]);
    assert!(note(&ws, "held", "Wheel").status.success());
    assert!(note(&ws, "held", "Other").status.success());
    ok(&ws, &["workspace", "allow-delete", "*"]);
    break_in_registry(&ws);
    assert_eq!(
        quarantine_reason(&ws, "cogs").as_deref(),
        Some("SCHEMA_LOAD_FAILED")
    );

    const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
    let command_line: Vec<Vec<&str>> = vec![
        vec!["entity", "held--wheel"],
        vec!["relations", "held--wheel"],
        vec!["search", "wheel", "--mem", "held"],
        vec!["list", "--mem", "held"],
        vec!["context", "held--wheel"],
        vec!["overview", "--mem", "held"],
        vec!["health", "--mem", "held"],
        vec!["due", "--mem", "held"],
        vec!["gates", "--mem", "held"],
        vec!["export", "--mem", "held", "--format", "json"],
        vec!["verify-anchors", "--mem", "held"],
        vec!["anchors", "held--wheel"],
        vec!["anchors", "--mem", "held"],
        vec![
            "create",
            "--mem",
            "held",
            "--title",
            "New",
            "--type",
            "note",
            "--section",
            "summary=x",
        ],
        vec![
            "update",
            "held--wheel",
            "--auto-hash",
            "--section",
            "summary=y",
        ],
        vec!["relate", "held--wheel", "RELATES_TO", "held--other"],
        vec![
            "relate",
            "held--wheel",
            "RELATES_TO",
            "held--other",
            "--remove",
        ],
        vec!["delete", "held--wheel"],
        vec!["delete", "held--wheel", "--dry-run"],
        vec!["rename", "held--wheel", "Wheel two"],
        vec!["retype", "held--wheel", "--type", "note"],
        vec!["changes", "--mem", "held", "--since", EMPTY_TREE],
        vec!["check", "held--wheel", "--verdict", "ok"],
        vec!["review-mark", "set", "held", EMPTY_TREE],
        vec!["review-mark", "diff", "held"],
        vec!["review-mark", "clear", "held"],
        vec!["fetch", "held", "--remote", "origin"],
        vec!["push", "held", "--remote", "origin"],
        vec!["mem", "fork", "held", "forked"],
        vec![
            "mem", "fork", "held", "forked", "--remote", "origin", "--adopt",
        ],
        vec!["mem", "fork", "notes", "held"],
        vec!["mem", "init", "held", "--schema", "widgets@0.1.0"],
        vec![
            "mem",
            "init",
            "held",
            "--schema",
            "widgets@0.1.0",
            "--reattach",
        ],
        vec!["mem", "mount", "held", "--branch", "held"],
        vec!["mem", "rename", "notes", "held"],
        vec!["mem", "rename", "held", "renamed"],
        vec!["mem", "set-version", "held", "0.2.0"],
        vec!["mem", "set-description", "held", "text"],
        vec!["mem", "set-title", "held", "Title"],
        vec!["mem", "set-subject", "held", "--scope", "s"],
        vec!["mem", "set-sync-state", "held", "k", "t"],
        vec!["mem", "set-internal", "held"],
        vec!["mem", "set-process-mem", "held", "notes"],
        vec!["mem", "delete", "held"],
        vec!["proposal", "brief", "held"],
    ];
    let mut wrong = Vec::new();
    for args in &command_line {
        if let Some(answer) = quarantine_mismatch(&refusal(&ws, args), "held") {
            wrong.push(format!("memstead {}: {answer}", args.join(" ")));
        }
    }

    let over_mcp = [
        ("memstead_entity", json!({ "id": "held--wheel" })),
        ("memstead_search", json!({ "mem": "held", "limit": 5 })),
        ("memstead_overview", json!({ "mem": "held" })),
        ("memstead_health", json!({ "mem": "held" })),
        ("memstead_schema", json!({ "mem": "held" })),
        (
            "memstead_create",
            json!({ "mem": "held", "title": "New", "entity_type": "note",
                    "sections": { "summary": "x" } }),
        ),
        (
            "memstead_update",
            json!({ "id": "held--wheel", "expected_hash": "0",
                    "sections": { "summary": "y" } }),
        ),
        (
            "memstead_relate",
            json!({ "relations": [
                { "from": "held--wheel", "to": "held--other", "rel_type": "RELATES_TO" }
            ] }),
        ),
        (
            "memstead_delete",
            json!({ "id": "held--wheel", "expected_hash": "0" }),
        ),
        (
            "memstead_rename",
            json!({ "id": "held--wheel", "new_title": "Wheel two", "expected_hash": "0" }),
        ),
        (
            "memstead_retype",
            json!({ "id": "held--wheel", "target_type": "note", "expected_hash": "0" }),
        ),
        (
            "memstead_retype",
            json!({ "id": "held--wheel", "target_type": "note", "dry_run": true }),
        ),
        (
            "memstead_check",
            json!({ "entity": "held--wheel", "verdict": "ok" }),
        ),
        (
            "memstead_changes_since",
            json!({ "mem": "held", "since": EMPTY_TREE }),
        ),
        (
            "memstead_diff",
            json!({ "mem": "held", "ref_a": EMPTY_TREE, "ref_b": "HEAD" }),
        ),
        (
            "memstead_mem_set_version",
            json!({ "name": "held", "version": "0.2.0" }),
        ),
        (
            "memstead_mem_configure",
            json!({ "name": "held", "title": "Title" }),
        ),
        ("memstead_mem_delete", json!({ "name": "held" })),
        (
            "memstead_mem_create",
            json!({ "name": "held", "schema": "widgets@0.1.0",
                    "location": ws.join("held").to_string_lossy() }),
        ),
        ("memstead_proposal_brief", json!({ "fork": "held" })),
    ];
    let mut server = Mcp::start(&ws);
    for (tool, arguments) in over_mcp {
        let result = server.call(tool, arguments.clone());
        let envelope = &result["structuredContent"];
        if !result["isError"].as_bool().unwrap_or(false) {
            wrong.push(format!("{tool} {arguments} answered: {result}"));
        } else if let Some(answer) = quarantine_mismatch(envelope, "held") {
            wrong.push(format!("{tool} {arguments}: {answer} {result}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    // The other mem of the workspace still reads and writes.
    assert_eq!(
        ok_json(&ws, &["entity", "notes--held"])["id"],
        "notes--held"
    );
    assert!(note(&ws, "notes", "Written beside").status.success());
}

/// A read by a ref no source holds carries the names a ref could take:
/// the built-ins and the packages installed in the workspace, the same
/// list on the command line as over MCP. The command line listed the
/// built-ins alone.
#[test]
fn a_read_by_an_absent_ref_lists_the_installed_packages_on_both_surfaces() {
    let root = TempDir::new().unwrap();
    let repo = root.path().join("repo");
    repo_workspace(&repo);
    let folder = folder_workspace(&root.path().join("folder-root-of"));

    for (ws, installed) in [(&repo, vec!["gears", "widgets"]), (&folder, vec!["gears"])] {
        let cli = refusal(ws, &["schema", "nowhere@1.0.0"]);
        let mcp = mcp_refused(ws, "memstead_schema", json!({ "name": "nowhere@1.0.0" }));
        assert_not_found_without_a_fault(&cli);
        assert_not_found_without_a_fault(&mcp);
        let names = |envelope: &Value| -> Vec<String> {
            envelope["details"]["available"]
                .as_array()
                .unwrap_or_else(|| panic!("{envelope}"))
                .iter()
                .map(|name| name.as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(names(&cli), names(&mcp), "{cli}\n{mcp}");
        for name in installed.iter().chain(&["default"]) {
            assert!(names(&cli).iter().any(|n| n == name), "{name}: {cli}");
        }
        // Outside the installed packages nothing is invented.
        assert!(!names(&cli).iter().any(|n| n == "nowhere"), "{cli}");
    }
}
