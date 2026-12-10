//! Six reads that answer truthfully, on the command line and over MCP,
//! against the built binaries:
//!
//! - a search told only what to exclude leaves it out;
//! - `changes --since` on a folder mem takes every RFC3339 form of an
//!   instant;
//! - `health --mem` reports a read-only mount;
//! - `context` and `relations` say that a buried id is buried;
//! - an entity read reports one token figure in its text and in its
//!   structured reply;
//! - a body link with no relation behind it whose target is buried
//!   reads `DANGLING_LINK_TARGET_BURIED`.

use std::fs;
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Stdio};

use assert_cmd::Command;
use memstead_git_branch::test_support::init_real_mem_repo_from_disk;
use serde_json::{Value, json};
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

fn cli_json(ws: &Path, args: &[&str]) -> Value {
    let mut all = args.to_vec();
    all.push("--json");
    let text = ok(ws, &all);
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"))
}

/// The envelope of a refused call: `{code, message, details}`.
fn refusal(ws: &Path, args: &[&str]) -> Value {
    let out = memstead()
        .current_dir(ws)
        .args(args)
        .args(["--json", "--quiet"])
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "`memstead {}` should refuse",
        args.join(" ")
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let start = text
        .find("{\"code\"")
        .unwrap_or_else(|| panic!("no envelope: {text}"));
    serde_json::from_str(text[start..].trim()).unwrap_or_else(|e| panic!("{e}: {text}"))
}

/// One MCP tool call against a fresh server in `root`: the `result`
/// object (`structuredContent`, `content`, `isError`).
fn mcp(root: &Path, tool: &str, arguments: Value) -> Value {
    let bin = assert_cmd::cargo::cargo_bin("memstead-mcp");
    let mut child = StdCommand::new(bin)
        .current_dir(root)
        .env_remove("MEMSTEAD_OPERATOR_MODE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("memstead-mcp spawns");
    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut send = |line: &str| {
        stdin.write_all(line.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
        stdin.flush().unwrap();
    };
    let mut recv = |id: u64| -> Value {
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 {
                panic!("mcp exited before answering id {id}");
            }
            if let Ok(v) = serde_json::from_str::<Value>(&line)
                && v["id"] == json!(id)
            {
                return v;
            }
        }
    };
    send(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
    );
    recv(1);
    send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    send(
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": tool, "arguments": arguments },
        })
        .to_string(),
    );
    let reply = recv(2);
    let _ = child.kill();
    let _ = child.wait();
    reply["result"].clone()
}

fn mcp_text(result: &Value) -> String {
    result["content"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|b| b["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn spec<'a>(mem: &'a str, title: &'a str, purpose: &'a str) -> Vec<&'a str> {
    vec![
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
        purpose,
    ]
}

fn hit_ids(reply: &Value) -> Vec<String> {
    let mut ids: Vec<String> = reply["hits"]
        .as_array()
        .unwrap_or_else(|| panic!("no hits array: {reply}"))
        .iter()
        .map(|h| h["id"].as_str().unwrap().to_string())
        .collect();
    ids.sort();
    ids
}

/// A folder workspace with the mem `notes` and three specs, one of them
/// about tokens of the excluded kind. The second and third are written
/// more than a second after the first.
fn folder_workspace() -> TempDir {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    ok(
        ws,
        &["init", ".", "--name", "notes", "--schema", "default@1.3.0"],
    );
    ok(ws, &spec("notes", "First note", "purpose=plain"));
    std::thread::sleep(std::time::Duration::from_millis(1_200));
    ok(ws, &spec("notes", "Second note", "purpose=about oauth"));
    ok(ws, &spec("notes", "Third note", "purpose=plain again"));
    tmp
}

/// (1) An exclusion alone is a search: everything but the matching
/// entities, the same set the MCP query with only `not` returns. A
/// search with neither text nor exclusion still lists by metadata.
#[test]
fn a_search_told_only_what_to_exclude_leaves_it_out() {
    let tmp = folder_workspace();
    let ws = tmp.path();
    let expected = vec![
        "notes--first-note".to_string(),
        "notes--third-note".to_string(),
    ];
    let cli = cli_json(ws, &["search", "--exclude", "oauth"]);
    assert_eq!(hit_ids(&cli), expected, "{cli}");
    let over_mcp = mcp(
        ws,
        "memstead_search",
        json!({ "query": { "not": ["oauth"] } }),
    );
    assert_eq!(
        hit_ids(&over_mcp["structuredContent"]),
        expected,
        "{over_mcp}"
    );
    // The exclusion composes with a metadata filter and with a mem.
    let scoped = cli_json(
        ws,
        &[
            "search",
            "--exclude",
            "oauth",
            "--mem",
            "notes",
            "--type",
            "spec",
        ],
    );
    assert_eq!(hit_ids(&scoped), expected);
    // Refusal complement: no text and no exclusion lists by metadata.
    let all = cli_json(ws, &["search"]);
    assert_eq!(hit_ids(&all).len(), 3, "{all}");
    let typed = cli_json(ws, &["search", "--type", "spec"]);
    assert_eq!(hit_ids(&typed).len(), 3, "{typed}");
}

fn change_ids(report: &Value) -> Vec<String> {
    let mut ids: Vec<String> = report["changes"]
        .as_array()
        .unwrap_or_else(|| panic!("no changes array: {report}"))
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect();
    ids.sort();
    ids
}

/// (2) `changes --since` on a folder mem reads every RFC3339 form of an
/// instant as that instant, on the command line and over MCP, and still
/// refuses text that is no timestamp.
#[test]
fn a_folder_cursor_takes_every_rfc3339_form() {
    let tmp = folder_workspace();
    let ws = tmp.path();
    let since = |cursor: &str| -> Vec<String> {
        let cli = cli_json(ws, &["changes", "--mem", "notes", "--since", cursor]);
        let over_mcp = mcp(
            ws,
            "memstead_changes_since",
            json!({ "mem": "notes", "since": cursor }),
        );
        let ids = change_ids(&cli);
        assert_eq!(
            change_ids(&over_mcp["structuredContent"]),
            ids,
            "{cursor}: {over_mcp}"
        );
        ids
    };
    let all = vec![
        "notes--first-note".to_string(),
        "notes--second-note".to_string(),
        "notes--third-note".to_string(),
    ];
    // An instant before every write, in three spellings, and the same
    // for one after every write.
    for before in [
        "2026-12-09T14:29:43Z",
        "2026-12-09T14:29:43.000Z",
        "2026-12-09T15:29:43+01:00",
        "2026-12-09T09:59:43.000-04:30",
    ] {
        assert_eq!(since(before), all, "{before}");
    }
    for after in [
        "2999-01-01T00:00:00Z",
        "2999-01-01T00:00:00.000Z",
        "2999-01-01T01:00:00+01:00",
    ] {
        assert!(since(after).is_empty(), "{after}");
    }
    // A cursor inside the history: the first write's instant, as the
    // engine emits it, then the whole second that follows it in three
    // spellings. Each leaves the first write out.
    let first = cli_json(ws, &["changes", "--mem", "notes", "--since", ""]);
    let ledger = fs::read_to_string(ws.join(".memstead").join("changes.jsonl"))
        .expect("the folder mem's ledger");
    let first_ts = ledger
        .lines()
        .next()
        .and_then(|line| serde_json::from_str::<Value>(line).ok())
        .and_then(|row| row["ts"].as_str().map(str::to_string))
        .expect("the first ledger row carries its instant");
    assert_eq!(first_ts.len(), 24, "{first_ts}");
    let later = &all[1..];
    assert_eq!(since(&first_ts), later, "{first_ts}");
    // The same instant with an explicit zero offset.
    let zero_offset = format!("{}+00:00", &first_ts[..23]);
    assert_eq!(since(&zero_offset), later, "{zero_offset}");
    // More digits than the ledger writes change nothing.
    let finer = format!("{}999Z", &first_ts[..23]);
    assert_eq!(since(&finer), later, "{finer}");
    // The head a call returns is a cursor in the engine's own form.
    let head = first["head"].as_str().unwrap();
    assert_eq!(head.len(), 24, "{head}");
    assert!(since(head).is_empty(), "{head}");
    let echoed = cli_json(
        ws,
        &[
            "changes",
            "--mem",
            "notes",
            "--since",
            "2999-01-01T01:00:00+01:00",
        ],
    );
    assert_eq!(echoed["head"], "2999-01-01T00:00:00.000Z", "{echoed}");

    // Refusal complement.
    for bad in ["not-a-date", "2026-12-09", "2026-12-09T14:29:43"] {
        let refused = refusal(ws, &["changes", "--mem", "notes", "--since", bad]);
        assert_eq!(refused["code"], "INVALID_CURSOR", "{bad}: {refused}");
        let over_mcp = mcp(
            ws,
            "memstead_changes_since",
            json!({ "mem": "notes", "since": bad }),
        );
        assert_eq!(over_mcp["isError"], true, "{bad}: {over_mcp}");
        assert!(
            over_mcp.to_string().contains("INVALID_CURSOR"),
            "{bad}: {over_mcp}"
        );
        let refused = refusal(ws, &["review-mark", "set", "notes", bad]);
        assert_eq!(refused["code"], "INVALID_CURSOR", "{bad}: {refused}");
    }

    // The review mark takes the cursor `changes --since` takes, as its
    // help says, and keeps it in the engine's form.
    for spelling in [
        "2026-12-09T14:29:43Z",
        "2026-12-09T14:29:43.000Z",
        "2026-12-09T15:29:43+01:00",
    ] {
        let set = cli_json(ws, &["review-mark", "set", "notes", spelling]);
        assert_eq!(set["mark"], "2026-12-09T14:29:43.000Z", "{spelling}: {set}");
        let diff = cli_json(ws, &["review-mark", "diff", "notes"]);
        assert_eq!(change_ids(&diff).len(), 3, "{spelling}: {diff}");
    }
}

/// The store and the view: `facts` mounted read-only and holding two
/// specs, one linking to nothing, and `notes` mounted writable and
/// empty, so that the unscoped report holds content for `facts` alone.
fn view_with_a_read_only_mount(root: &Path) -> PathBuf {
    let store = root.join("store");
    let view = root.join("view");
    fs::create_dir_all(&store).unwrap();
    fs::create_dir_all(&view).unwrap();
    ok(&store, &["mem-repo", "init", "."]);
    ok(&store, &["workspace", "allow-create", "--schema", "*", "*"]);
    for mem in ["notes", "facts"] {
        ok(&store, &["mem", "init", mem, "--schema", "default@1.3.0"]);
    }
    ok(&store, &spec("facts", "A Fact", "purpose=p"));
    ok(
        &store,
        &spec("facts", "Another Fact", "purpose=Rests on [[a-fact]]."),
    );
    let gitdir = store.join("mem-repo/.git").canonicalize().unwrap();
    let gitdir = gitdir.to_str().unwrap();
    ok(
        &view,
        &[
            "mem",
            "mount",
            "facts",
            "--branch",
            "facts",
            "--gitdir",
            gitdir,
            "--capability",
            "read-only",
            "--new-workspace",
            "--operator-mode",
        ],
    );
    ok(
        &view,
        &[
            "mem",
            "mount",
            "notes",
            "--branch",
            "notes",
            "--gitdir",
            gitdir,
            "--capability",
            "write",
            "--operator-mode",
        ],
    );
    view
}

const HEALTH_INCLUDES: &str = "orphans,stubs,most_connected,missing_fields,stale,dangling_links,tags,\
     missing_required_outgoing,constraints,conformance,integrity,anchors,checks,signals,bounds,\
     ledger,vital_signs,open_questions";

/// (3) `health --mem <read-only mount>` reports the mount, with the
/// content the unscoped report holds for it; the MCP read agrees; a
/// name no mount carries still refuses.
#[test]
fn health_scoped_to_a_read_only_mount_reports_it() {
    let tmp = TempDir::new().unwrap();
    let view = view_with_a_read_only_mount(tmp.path());
    let unscoped = cli_json(&view, &["health", "--include", HEALTH_INCLUDES]);
    let scoped = cli_json(
        &view,
        &["health", "--include", HEALTH_INCLUDES, "--mem", "facts"],
    );
    assert_eq!(scoped["mem"], "facts");
    assert_eq!(unscoped["read_mems"], json!(["facts"]), "{unscoped}");
    assert_eq!(scoped["summary"]["total_entities"], 2, "{scoped}");

    // The writable mem is empty, so everything the unscoped report holds
    // it holds for `facts`: section by section the scoped report is the
    // unscoped one. The keys that differ by design say which scope was
    // asked (`mem`, `_mem_schema`) or list per mem and so drop the other
    // mem's empty entry.
    let per_mem_maps = [
        "checks",
        "vital_signs",
        "open_questions",
        "anchors",
        "bounds",
    ];
    let scope_markers = ["mem", "_mem_schema", "mem_schemas"];
    let unscoped_obj = unscoped.as_object().unwrap();
    let scoped_obj = scoped.as_object().unwrap();
    for (key, value) in unscoped_obj {
        if scope_markers.contains(&key.as_str()) {
            continue;
        }
        if key == "warnings" {
            // A warning attributed to another mem is that mem's: the one
            // the empty writable mount raises leaves with the scope.
            let other: Vec<&Value> = value
                .as_array()
                .unwrap()
                .iter()
                .filter(|w| w["details"]["mem"] != "notes")
                .collect();
            assert!(other.is_empty(), "{value}");
            assert!(scoped_obj.get("warnings").is_none(), "{scoped}");
            continue;
        }
        let Some(scoped_value) = scoped_obj.get(key) else {
            panic!("the scoped report lost `{key}`: {scoped}");
        };
        if per_mem_maps.contains(&key.as_str()) && value.is_object() {
            assert_eq!(
                scoped_value.get("facts"),
                value.get("facts"),
                "`{key}` for facts"
            );
            continue;
        }
        if key == "summary" {
            for (k, v) in value.as_object().unwrap() {
                if k == "communities_by_schema" {
                    continue;
                }
                assert_eq!(&scoped_value[k], v, "summary.{k}");
            }
            continue;
        }
        assert_eq!(scoped_value, value, "`{key}`");
    }
    for key in scoped_obj.keys() {
        assert!(
            unscoped_obj.contains_key(key) || scope_markers.contains(&key.as_str()),
            "the scoped report invented `{key}`"
        );
    }
    assert_eq!(
        scoped["mem_schemas"],
        json!([{ "mem": "facts", "schema": "default@1.3.0", "writable": false }]),
    );

    // The MCP read scoped to the mount answers the same.
    let includes: Vec<&str> = HEALTH_INCLUDES
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let over_mcp = mcp(
        &view,
        "memstead_health",
        json!({ "mem": "facts", "include": includes }),
    );
    assert_ne!(over_mcp["isError"], true, "{over_mcp}");
    assert_eq!(over_mcp["structuredContent"], scoped);

    // The text report names the scope and exits 0.
    let text = ok(&view, &["health", "--mem", "facts"]);
    assert!(text.contains("facts"), "{text}");

    // Refusal complement: a name no mount carries.
    let refused = refusal(&view, &["health", "--mem", "nowhere"]);
    assert_eq!(refused["code"], "UNKNOWN_MEM", "{refused}");
    let over_mcp = mcp(&view, "memstead_health", json!({ "mem": "nowhere" }));
    assert_eq!(over_mcp["isError"], true, "{over_mcp}");
    assert!(over_mcp.to_string().contains("UNKNOWN_MEM"), "{over_mcp}");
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

/// (4) A read verb given a buried id says the entity is buried:
/// `context` refuses for a cited and for an uncited one and never
/// answers with some other entity a text search found; `relations`
/// refuses for the uncited one and lists the citing edges of the cited
/// one under a line that names the burial; the entity read returns the
/// buried view. An id that was never written is still not found.
#[test]
fn context_and_relations_say_that_a_buried_id_is_buried() {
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
    // A live entity whose title a text search for the buried ids would
    // find: the fallback the command used to take.
    memo(
        ws,
        "kept",
        "Alpha note revisited",
        "Mentions alpha note and gamma note.",
    );
    ok(ws, &["delete", "kept--alpha-note", "--note", "left"]);
    ok(ws, &["delete", "kept--gamma-note", "--note", "left too"]);
    // An edge to a buried entity lands: gamma is buried and still cited.
    memo(ws, "kept", "Beta note", "Cites [[gamma-note]].");

    for id in ["kept--alpha-note", "kept--gamma-note"] {
        let refused = refusal(ws, &["context", id]);
        assert_eq!(refused["code"], "ENTITY_BURIED", "{id}: {refused}");
        // The engine's message and the command's own sentence are two
        // sentences.
        assert!(
            refused["message"]
                .as_str()
                .unwrap()
                .contains(". A buried entity has no cluster."),
            "{id}: {refused}"
        );
        let view = cli_json(ws, &["entity", id]);
        assert!(view.get("_buried").is_some(), "{id}: {view}");
    }

    let uncited = refusal(ws, &["relations", "kept--alpha-note"]);
    assert_eq!(uncited["code"], "ENTITY_BURIED", "{uncited}");

    let cited = cli_json(ws, &["relations", "kept--gamma-note"]);
    let incoming: Vec<&str> = cited["incoming"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["from"].as_str())
        .collect();
    assert_eq!(incoming, ["kept--beta-note"], "{cited}");
    assert!(cited["_buried"]["buried_at"].is_string(), "{cited}");
    assert_eq!(cited["_buried"]["note"], "left too", "{cited}");
    let text = ok(ws, &["relations", "kept--gamma-note"]);
    assert!(
        text.contains("_Buried: this entity left the front of its mem on "),
        "{text}"
    );
    assert!(text.contains("← [[kept--beta-note]]"), "{text}");

    // A live entity's listing carries no such line.
    let live = cli_json(ws, &["relations", "kept--beta-note"]);
    assert!(live.get("_buried").is_none(), "{live}");
    assert!(!ok(ws, &["relations", "kept--beta-note"]).contains("_Buried:"));

    // Refusal complement: an id that was never written.
    for verb in ["context", "relations"] {
        let refused = refusal(ws, &[verb, "kept--never-written"]);
        assert_eq!(refused["code"], "ENTITY_NOT_FOUND", "{verb}: {refused}");
    }
    // With `--json` the refusal is the one document the call prints.
    let out = memstead()
        .current_dir(ws)
        .args(["context", "kept--never-written", "--json", "--quiet"])
        .output()
        .unwrap();
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let one: Value = serde_json::from_str(printed.trim())
        .unwrap_or_else(|e| panic!("not one JSON document ({e}): {printed}"));
    assert_eq!(one["code"], "ENTITY_NOT_FOUND", "{printed}");
    // A text that matches several entities names them in the envelope.
    let out = memstead()
        .current_dir(ws)
        .args(["context", "note", "--json", "--quiet"])
        .output()
        .unwrap();
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let one: Value = serde_json::from_str(printed.trim())
        .unwrap_or_else(|e| panic!("not one JSON document ({e}): {printed}"));
    assert_eq!(one["code"], "AMBIGUOUS_QUERY", "{printed}");
    assert!(
        one["message"]
            .as_str()
            .is_some_and(|m| m.ends_with(". Pass an exact entity id.") && !m.contains("..")),
        "the command's advice is a sentence of its own: {printed}"
    );
    assert!(
        one["details"]["candidates"]
            .as_array()
            .is_some_and(|c| c.len() > 1),
        "{printed}"
    );
    // A live id still has its cluster or says it cannot compute one,
    // and is never called buried.
    let out = memstead()
        .current_dir(ws)
        .args(["context", "kept--beta-note", "--json", "--quiet"])
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!said.contains("ENTITY_BURIED"), "{said}");
}

/// The value of a frontmatter line of a rendered entity, if present.
fn frontmatter_figure(text: &str, key: &str) -> Option<u64> {
    text.lines()
        .skip(1)
        .take_while(|line| *line != "---")
        .find_map(|line| line.strip_prefix(&format!("{key}: ")))
        .map(|v| v.trim().parse().unwrap_or_else(|_| panic!("{key}: {v}")))
}

/// (5) One token figure: the `_tokens` line of the text and the
/// `_tokens` field of the structured reply are equal, on the command
/// line and over MCP, without a filter, with a filter that drops a
/// section and with one that drops none; `_tokens_unfiltered_body` is
/// in both or in neither.
#[test]
fn an_entity_read_reports_one_token_figure() {
    let tmp = folder_workspace();
    let ws = tmp.path();
    let id = "notes--second-note";
    let cases: [(&str, &[&str], bool); 3] = [
        ("no filter", &[], false),
        ("a filter that drops a section", &["identity"], true),
        ("a filter that drops none", &["identity", "purpose"], false),
    ];
    let mut unfiltered_tokens = None;
    for (name, sections, drops) in cases {
        let mut args = vec!["entity", id];
        for key in sections {
            args.push("--section");
            args.push(key);
        }
        let text = ok(ws, &args);
        let structured = cli_json(ws, &args);
        let text_tokens = frontmatter_figure(&text, "_tokens").expect("a `_tokens` line");
        assert_eq!(structured["_tokens"], text_tokens, "{name}: {structured}");
        let text_full = frontmatter_figure(&text, "_tokens_unfiltered_body");
        assert_eq!(
            structured
                .get("_tokens_unfiltered_body")
                .and_then(|v| v.as_u64()),
            text_full,
            "{name}"
        );
        assert_eq!(text_full.is_some(), drops, "{name}: {text}");

        let mut arguments = json!({ "id": id });
        if !sections.is_empty() {
            arguments["sections"] = json!(sections);
        }
        let over_mcp = mcp(ws, "memstead_entity", arguments);
        let mcp_text = mcp_text(&over_mcp);
        let mcp_structured = &over_mcp["structuredContent"];
        assert_eq!(
            frontmatter_figure(&mcp_text, "_tokens"),
            Some(text_tokens),
            "{name}: {mcp_text}"
        );
        assert_eq!(mcp_structured["_tokens"], text_tokens, "{name}");
        assert_eq!(
            mcp_structured
                .get("_tokens_unfiltered_body")
                .and_then(|v| v.as_u64()),
            text_full,
            "{name}"
        );
        assert_eq!(
            frontmatter_figure(&mcp_text, "_tokens_unfiltered_body"),
            text_full,
            "{name}"
        );
        match (name, text_full) {
            ("no filter", _) => unfiltered_tokens = Some(text_tokens),
            (_, Some(full)) => assert_eq!(Some(full), unfiltered_tokens, "{name}"),
            _ => assert_eq!(Some(text_tokens), unfiltered_tokens, "{name}"),
        }
    }
    // The relationships block is a part of the body the filter keeps
    // only under its own key: a filter that names every section and not
    // the block left a part out, and says so in both channels.
    ok(
        ws,
        &spec("notes", "Fourth note", "purpose=Rests on [[first-note]]."),
    );
    let linked = "notes--fourth-note";
    let whole = cli_json(ws, &["entity", linked]);
    assert!(whole.get("_tokens_unfiltered_body").is_none(), "{whole}");
    let sections_only = [
        "entity",
        linked,
        "--section",
        "identity",
        "--section",
        "purpose",
    ];
    let text = ok(ws, &sections_only);
    let structured = cli_json(ws, &sections_only);
    assert_eq!(
        structured["_tokens_unfiltered_body"], whole["_tokens"],
        "{structured}"
    );
    assert_eq!(
        frontmatter_figure(&text, "_tokens_unfiltered_body"),
        whole["_tokens"].as_u64(),
        "{text}"
    );
    assert!(
        structured["_tokens"].as_u64() < whole["_tokens"].as_u64(),
        "{structured}"
    );
    let over_mcp = mcp(
        ws,
        "memstead_entity",
        json!({ "id": linked, "sections": ["identity", "purpose"] }),
    );
    assert_eq!(
        over_mcp["structuredContent"]["_tokens_unfiltered_body"],
        whole["_tokens"]
    );
    let with_block = cli_json(
        ws,
        &[
            "entity",
            linked,
            "--section",
            "identity",
            "--section",
            "purpose",
            "--section",
            "relationships",
        ],
    );
    assert_eq!(with_block["_tokens"], whole["_tokens"], "{with_block}");
    assert!(
        with_block.get("_tokens_unfiltered_body").is_none(),
        "{with_block}"
    );

    // What a read opts into beside the body does not move the figure.
    let with_relations = cli_json(ws, &["entity", id, "--include-relations"]);
    assert_eq!(
        with_relations["_tokens"].as_u64(),
        unfiltered_tokens,
        "{with_relations}"
    );
    let over_mcp = mcp(
        ws,
        "memstead_entity",
        json!({ "id": id, "include_relations": true, "include_context": true }),
    );
    assert_eq!(
        over_mcp["structuredContent"]["_tokens"].as_u64(),
        unfiltered_tokens
    );
    assert_eq!(
        frontmatter_figure(&mcp_text(&over_mcp), "_tokens"),
        unfiltered_tokens
    );
}

/// A mem written by hand and taken into a mem-repo: `linker` links in
/// its prose to `alpha`, to `citer` and to nothing, with no relation
/// behind any of the three; `citer` relates to nothing yet.
fn hand_written_mem(root: &Path) {
    let dir = root.join("hold-files");
    let store = dir.join(".memstead");
    fs::create_dir_all(&store).unwrap();
    fs::write(
        store.join("config.json"),
        r#"{ "schema": "default@1.0.0" }"#,
    )
    .unwrap();
    let entity = |slug: &str, title: &str, identity: &str| {
        fs::write(
            dir.join(format!("{slug}.md")),
            format!(
                "---\ntype: spec\ncreated_date: 2026-01-01\nlast_modified: 2026-01-01\nlevel: M0\n---\n# {title}\n\n## Identity\n\n{identity}\n\n## Purpose\n\nA fixture.\n"
            ),
        )
        .unwrap();
    };
    entity("alpha", "Alpha", "The target.");
    entity("citer", "Citer", "Stands alone.");
    entity(
        "linker",
        "Linker",
        "Points at [[alpha]], at [[citer]] and at [[nowhere]].",
    );
    init_real_mem_repo_from_disk(root, &[(&dir, "hold")]);
}

/// The dangling rows of `linker`, as `(target, kind)`, from a list of
/// rows that carry `from`, `target_id` and the kind under `kind_key`.
fn linker_rows(rows: &Value, kind_key: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = rows
        .as_array()
        .unwrap_or_else(|| panic!("no rows: {rows}"))
        .iter()
        .filter(|row| {
            let from = row.get("from").or_else(|| row["detail"].get("from"));
            from.and_then(|f| f.as_str()) == Some("hold--linker")
        })
        .filter(|row| {
            row[kind_key]
                .as_str()
                .is_some_and(|k| k.starts_with("DANGLING_"))
        })
        .map(|row| {
            let target = row
                .get("target_id")
                .or_else(|| row["detail"].get("target_id"))
                .and_then(|t| t.as_str())
                .unwrap()
                .to_string();
            (target, row[kind_key].as_str().unwrap().to_string())
        })
        .collect();
    out.sort();
    out
}

/// (6) A body link with no relation behind it whose target is buried
/// reads `DANGLING_LINK_TARGET_BURIED` in the health include, in the
/// overview include and in the strict run, on the command line and over
/// MCP, with the target uncited and with it cited by another entity's
/// edge. The other kinds keep their readings, and an edge with a
/// relation row to the buried entity is no dangling link.
#[test]
fn a_body_link_to_a_buried_target_reads_as_that() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    hand_written_mem(ws);

    let expect = |alpha_kind: &str, state: &str| {
        let expected = vec![
            ("hold--alpha".to_string(), alpha_kind.to_string()),
            (
                "hold--citer".to_string(),
                "DANGLING_LINK_NOT_RELATED".to_string(),
            ),
            (
                "hold--nowhere".to_string(),
                "DANGLING_LINK_TARGET_MISSING".to_string(),
            ),
        ];
        // The health include, both surfaces.
        let health = cli_json(ws, &["health", "--include", "dangling_links,integrity"]);
        assert_eq!(
            linker_rows(&health["dangling_links"], "kind"),
            expected,
            "{state}: health include: {health}"
        );
        // Every dangling row of the mem is the linker's: an edge with a
        // relation row to the buried entity adds none.
        assert_eq!(
            health["dangling_links"].as_array().unwrap().len(),
            3,
            "{state}: {health}"
        );
        assert_eq!(
            linker_rows(&health["findings"], "code"),
            expected,
            "{state}: integrity findings: {health}"
        );
        let over_mcp = mcp(
            ws,
            "memstead_health",
            json!({ "include": ["dangling_links", "integrity"] }),
        );
        assert_eq!(
            linker_rows(&over_mcp["structuredContent"]["dangling_links"], "kind"),
            expected,
            "{state}: MCP health include"
        );
        // The overview include, both surfaces: one line per link in
        // the `## Dangling Links` section, each naming its kind.
        let overview_lines: Vec<String> = expected
            .iter()
            .map(|(target, kind)| format!("- [{kind}] `hold--linker` → `{target}` (in `identity`)"))
            .collect();
        let overview = cli_json(ws, &["overview", "--include", "dangling_links"]);
        let over_mcp = mcp(
            ws,
            "memstead_overview",
            json!({ "include": ["dangling_links"] }),
        );
        let surfaces = [
            (
                "overview --json",
                overview["markdown"].as_str().unwrap().to_string(),
            ),
            (
                "overview",
                ok(ws, &["overview", "--include", "dangling_links"]),
            ),
            ("memstead_overview", mcp_text(&over_mcp)),
        ];
        for (surface, text) in &surfaces {
            let section: Vec<&str> = text
                .split("## Dangling Links")
                .nth(1)
                .unwrap_or_else(|| panic!("{state}: {surface} has no section: {text}"))
                .lines()
                .skip_while(|l| l.is_empty())
                .take_while(|l| l.starts_with("- ["))
                .collect();
            assert_eq!(section, overview_lines, "{state}: {surface}");
        }
        // The strict run: it refuses, and counts the link under its kind.
        let out = memstead()
            .current_dir(ws)
            .args(["--json", "--quiet", "health", "--strict"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{state}");
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let report: Value = serde_json::from_str(
            stdout
                .split("\n{\"code\":\"HEALTH_STRICT_VIOLATIONS\"")
                .next()
                .unwrap(),
        )
        .unwrap_or_else(|e| panic!("{e}: {stdout}"));
        assert_eq!(
            linker_rows(&report["findings"], "code"),
            expected,
            "{state}: strict findings"
        );
        let of_kind = expected.iter().filter(|(_, k)| k == alpha_kind).count();
        let envelope = stdout
            .split("\n{\"code\":\"HEALTH_STRICT_VIOLATIONS\"")
            .nth(1)
            .unwrap_or_else(|| panic!("{state}: no strict envelope: {stdout}"));
        assert!(
            envelope.contains(&format!("{alpha_kind}: {of_kind}")),
            "{state}: the strict envelope counts the kind: {envelope}"
        );
    };

    // Before the burial the link to alpha is a link to a live, unrelated
    // entity.
    expect("DANGLING_LINK_NOT_RELATED", "alpha live");

    // Alpha is buried and nothing cites it.
    ok(ws, &["delete", "hold--alpha", "--note", "left"]);
    assert!(
        cli_json(ws, &["entity", "hold--alpha"])
            .get("_buried")
            .is_some(),
        "the delete buried alpha"
    );
    expect("DANGLING_LINK_TARGET_BURIED", "alpha buried, uncited");

    // Another entity's edge cites the buried alpha: the reading stays.
    ok(
        ws,
        &[
            "relate",
            "hold--citer",
            "DEPENDS_ON",
            "hold--alpha",
            "--note",
            "cites",
        ],
    );
    let citer = cli_json(ws, &["relations", "hold--citer"]);
    assert_eq!(citer["outgoing"][0]["target_buried"], true, "{citer}");
    expect("DANGLING_LINK_TARGET_BURIED", "alpha buried, cited");

    // The finding carries a repair that can be carried out.
    let health = cli_json(ws, &["health", "--include", "integrity"]);
    let repair = health["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["code"] == "DANGLING_LINK_TARGET_BURIED")
        .and_then(|f| f["detail"]["repair"].as_str())
        .expect("a repair")
        .to_string();
    for way in ["restore the target", "successor", "remove the wiki-link"] {
        assert!(repair.contains(way), "{repair}");
    }
}

/// The `_tokens` figure on each hit line of a search's text reply.
fn hit_line_tokens(text: &str) -> Vec<(String, u64)> {
    text.lines()
        .filter_map(|line| line.strip_prefix("### "))
        .map(|line| {
            let id = line.split(' ').next().unwrap().to_string();
            let figure = line
                .split("_tokens: ")
                .nth(1)
                .and_then(|rest| rest.split(',').next())
                .unwrap_or_else(|| panic!("no `_tokens` on the hit line: {line}"));
            (id, figure.trim().parse().unwrap())
        })
        .collect()
}

/// A hit carries the figure the read of that entity reports: a caller
/// sizes the read ahead from the hit, so the two are one number. It
/// holds with and without a text query, for a hit reached by expansion,
/// for an entity with relationships, on the command line and over MCP,
/// and for a mem served as third-party content, whose read counts the
/// containment lines.
#[test]
fn a_search_hit_reports_the_token_figure_of_the_read() {
    let tmp = TempDir::new().unwrap();
    let view = view_with_a_read_only_mount(tmp.path());
    let store = tmp.path().join("store");
    for (ws, origin) in [(&store, "first-party"), (&view, "third-party")] {
        let read_tokens = |id: &str| -> u64 {
            let read = cli_json(ws, &["entity", id]);
            assert_eq!(read["origin"], origin, "{read}");
            read["_tokens"].as_u64().unwrap()
        };
        let searches: [&[&str]; 3] = [
            &["search", "--mem", "facts"],
            &["search", "fact", "--mem", "facts"],
            &[
                "search",
                "another",
                "--mem",
                "facts",
                "--expand-via",
                "REFERENCES",
            ],
        ];
        for args in searches {
            let structured = cli_json(ws, args);
            let hits = structured["hits"].as_array().unwrap();
            assert!(!hits.is_empty(), "{args:?}: {structured}");
            let mut sum = 0;
            for hit in hits {
                let id = hit["id"].as_str().unwrap();
                assert_eq!(hit["tokens"], read_tokens(id), "{args:?} {id}: {hit}");
                sum += hit["tokens"].as_u64().unwrap();
            }
            assert_eq!(structured["_total_tokens"], sum, "{args:?}: {structured}");
            let text = ok(ws, args);
            let lines = hit_line_tokens(&text);
            assert_eq!(lines.len(), hits.len(), "{args:?}: {text}");
            for (id, figure) in lines {
                assert_eq!(figure, read_tokens(&id), "{args:?} {id}: {text}");
            }
        }
        for arguments in [
            json!({ "mem": "facts" }),
            json!({ "mem": "facts", "query": { "any": ["fact"] } }),
        ] {
            let reply = mcp(ws, "memstead_search", arguments.clone());
            let hits = reply["structuredContent"]["hits"].as_array().unwrap();
            assert_eq!(hits.len(), 2, "{arguments}: {reply}");
            for hit in hits {
                let id = hit["id"].as_str().unwrap();
                assert_eq!(hit["tokens"], read_tokens(id), "{arguments} {id}: {hit}");
            }
            for (id, figure) in hit_line_tokens(&mcp_text(&reply)) {
                assert_eq!(figure, read_tokens(&id), "{arguments} {id}");
            }
        }
    }
}

/// A refused cursor names the changes read of the surface the caller
/// is on: the command line's `memstead changes` beside the MCP tool,
/// on a folder mem, on a git-branch mem, and where a review mark is
/// missing.
#[test]
fn a_refused_cursor_names_a_command_the_binary_has() {
    let tmp = folder_workspace();
    let folder = refusal(
        tmp.path(),
        &["changes", "--mem", "notes", "--since", "not-a-timestamp"],
    );
    let root = TempDir::new().unwrap();
    let ws = root.path();
    ok(ws, &["mem-repo", "init", "."]);
    ok(ws, &["workspace", "allow-create", "--schema", "*", "*"]);
    ok(ws, &["mem", "init", "live", "--schema", "default@1.3.0"]);
    let branch = refusal(
        ws,
        &[
            "changes",
            "--mem",
            "live",
            "--since",
            "0123456789abcdef0123456789abcdef01234567",
        ],
    );
    let unmarked = refusal(ws, &["review-mark", "diff", "live"]);

    for envelope in [&folder, &branch] {
        assert_eq!(envelope["code"], "INVALID_CURSOR", "{envelope}");
    }
    for envelope in [&folder, &branch, &unmarked] {
        let message = envelope["message"].as_str().unwrap();
        assert!(
            message.contains("`memstead changes` on the command line")
                && message.contains("`memstead_changes_since` over MCP"),
            "{envelope}"
        );
    }
    // A mark refused on a folder mem speaks of the timestamp a folder
    // cursor is, not of a commit.
    let mark = refusal(
        tmp.path(),
        &["review-mark", "set", "notes", "not-a-timestamp"],
    );
    assert_eq!(mark["code"], "INVALID_CURSOR", "{mark}");
    let message = mark["message"].as_str().unwrap();
    assert!(
        message.contains("is not an RFC3339 timestamp") && !message.contains("commit"),
        "{mark}"
    );
    // It recommends nothing a mark refuses: the changes read's sentence
    // offers the empty string, and a mark set to it is refused alike.
    assert!(
        !message.contains("empty string") && message.contains("`memstead review-mark list`"),
        "{mark}"
    );
    let empty = refusal(tmp.path(), &["review-mark", "set", "notes", ""]);
    assert_eq!(empty["code"], "INVALID_CURSOR", "{empty}");
    // The same sentence reaches an MCP caller.
    let over_mcp = mcp(
        tmp.path(),
        "memstead_changes_since",
        json!({ "mem": "notes", "since": "not-a-timestamp" }),
    );
    assert!(
        over_mcp["structuredContent"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("`memstead_changes_since` over MCP")),
        "{over_mcp}"
    );
}
