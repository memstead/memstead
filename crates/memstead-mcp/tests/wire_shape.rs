//! Wire-shape characterization for the MCP tool surface.
//!
//! This suite pins the bytes the server emits in `result.content[]` and
//! `result.structured_content` for representative tool calls against
//! `McpServer`, the one server this crate ships.
//!
//! Harness drives the real `memstead-mcp` binary over stdio — same path agents
//! exercise — so the bytes captured here are the agent-visible contract.
//! Per-test spawn cost is acceptable (boot is <500ms); the harness sends
//! the full MCP handshake then multiple `tools/call` requests down one
//! pipe before tearing the child down.
//!
//! Adding a new pin:
//!   1. Pick a tool + path (success or specific error variant).
//!   2. Seed the workspace with enough state to reach that path (or
//!      reuse the empty-mounts fixture below for pure error paths).
//!   3. Call `harness.call_tool(...)`, assert on `code`, `message`
//!      contents, and `structured_content` shape.
//!   4. If the path needs git-branch mems, seed them with `seed_full_workspace`.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;

const WORKSPACE_TOML_BODY: &str = "format = \"memstead-git-branch-2\"\n\n\
[persistence_adapter]\nname = \"file-two-layer\"\n";

const MOUNTS_JSON_BODY_EMPTY: &str = r#"{ "format": "memstead-mounts-3", "mounts": [] }"#;

fn memstead_mcp_bin() -> &'static str {
    env!("CARGO_BIN_EXE_memstead-mcp")
}

/// Seed a minimal workspace at `root`. No mounts — sufficient for any
/// pure-error path that doesn't depend on graph state.
fn seed_empty_workspace(root: &Path) {
    let memstead = root.join(".memstead");
    std::fs::create_dir_all(memstead.join("state")).unwrap();
    std::fs::write(memstead.join("workspace.toml"), WORKSPACE_TOML_BODY).unwrap();
    std::fs::write(
        memstead.join("state").join("mounts.json"),
        MOUNTS_JSON_BODY_EMPTY,
    )
    .unwrap();
}

/// Seed a mem-repo workspace at `root` with git-branch backed mems.
/// Each `(mem_name, schema_pin)` produces:
/// - a branch `refs/heads/<name>` and a config blob on `__SYSTEM` (via
///   `init_real_mem_repo`)
/// - a corresponding `MountStorage::GitBranch` entry in `mounts.json`
///   so the full boot path's persistence adapter sees the mem as a
///   writable mount.
///
/// Without the mounts.json entries the engine boots with zero mounts
/// even when git-branch refs exist on disk — boot doesn't auto-discover
/// mem branches; the materialisation runs out-of-band via
/// `memstead mem-repo init`. The seed shortcuts that by writing the
/// state file directly.
fn seed_full_workspace(root: &Path, mems: &[(&str, &str)]) {
    seed_full_workspace_with_toml(root, mems, WORKSPACE_TOML_BODY);
}

/// Variant of [`seed_full_workspace`] that accepts a custom
/// `workspace.toml` body. Used by tests that need `[[mem_management.*]]`
/// rules (those rules live in workspace.toml and are not state-managed).
fn seed_full_workspace_with_toml(root: &Path, mems: &[(&str, &str)], workspace_toml: &str) {
    use memstead_base::WorkspaceStoreAdapter;
    use memstead_schema::SchemaRef;

    memstead_git_branch::test_support::init_real_mem_repo(root, mems);

    let memstead = root.join(".memstead");
    std::fs::create_dir_all(memstead.join("state")).unwrap();
    std::fs::write(memstead.join("workspace.toml"), workspace_toml).unwrap();

    let gitdir = root.join("mem-repo").join(".git");
    let mounts: Vec<memstead_base::Mount> = mems
        .iter()
        .map(|(name, schema)| {
            let pin: SchemaRef = schema.parse().unwrap();
            memstead_base::Mount {
                mem: (*name).to_string(),
                schema: Some(pin),
                storage: memstead_base::MountStorage::GitBranch {
                    gitdir: gitdir.clone(),
                    branch: (*name).to_string(),
                },
                capability: memstead_base::MountCapability::Write,
                lifecycle: memstead_base::MountLifecycle::Eager,
                cross_linkable: true,
                migration_target: None,
                check: None,
            }
        })
        .collect();

    let workspace = memstead_base::Workspace {
        mounts,
        settings: memstead_base::WorkspaceSettings::default(),
    };
    memstead_base::FileWorkspaceStore::new()
        .save_state(root, &workspace)
        .unwrap();
}

/// JSON-RPC harness over a spawned `memstead-mcp` child. Construct with
/// [`WireHarness::start`], drive with [`WireHarness::call_tool`], drop
/// to tear the child down.
struct WireHarness {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    reader: BufReader<ChildStdout>,
    next_id: i64,
}

impl WireHarness {
    /// Spawn the binary in `cwd`, send `initialize` + `notifications/initialized`.
    /// Panics on any handshake failure — these tests assume the binary
    /// boots; a regression there belongs in [`boot.rs`], not here.
    fn start(cwd: &Path) -> Self {
        Self::start_with_args(cwd, &[])
    }

    /// Spawn `memstead-mcp` with caller-supplied CLI args (e.g.
    /// `--operator-mode`) before the standard handshake.
    fn start_with_args(cwd: &Path, args: &[&str]) -> Self {
        let mut cmd = Command::new(memstead_mcp_bin());
        cmd.current_dir(cwd)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .expect("spawn memstead-mcp — confirm the binary built before running tests");
        let stdin = child.stdin.take().expect("child stdin");
        let stdout = child.stdout.take().expect("child stdout");
        let mut harness = Self {
            child: Some(child),
            stdin: Some(stdin),
            reader: BufReader::new(stdout),
            next_id: 0,
        };
        harness.handshake();
        harness
    }

    fn handshake(&mut self) {
        let id = self.send_request(
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "wire-shape-test", "version": "0" }
            }),
        );
        let _ = self.read_response(id, Duration::from_secs(10));
        // Spec: the client signals it's ready with this notification.
        // The server's tool surface is only legally callable after.
        self.send_notification("notifications/initialized", json!({}));
    }

    fn send_request(&mut self, method: &str, params: Value) -> i64 {
        self.next_id += 1;
        let id = self.next_id;
        let body = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let line = serde_json::to_string(&body).unwrap();
        let stdin = self.stdin.as_mut().expect("stdin open");
        writeln!(stdin, "{line}").expect("write request");
        stdin.flush().expect("flush");
        id
    }

    fn send_notification(&mut self, method: &str, params: Value) {
        let body = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        let line = serde_json::to_string(&body).unwrap();
        let stdin = self.stdin.as_mut().expect("stdin open");
        writeln!(stdin, "{line}").expect("write notification");
        stdin.flush().expect("flush");
    }

    fn read_response(&mut self, want_id: i64, timeout: Duration) -> Value {
        let deadline = Instant::now() + timeout;
        let mut line = String::new();
        loop {
            if Instant::now() >= deadline {
                panic!("no JSON-RPC response with id={want_id} within {timeout:?}");
            }
            line.clear();
            match self.reader.read_line(&mut line) {
                Ok(0) => panic!("stdout EOF before id={want_id} reply"),
                Ok(_) => {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let value: Value = match serde_json::from_str(trimmed) {
                        Ok(v) => v,
                        Err(_) => continue, // skip non-JSON lines (server logs leaking, etc.)
                    };
                    if value.get("id").and_then(|v| v.as_i64()) == Some(want_id) {
                        return value;
                    }
                    // Different id (e.g. server-initiated notification or
                    // out-of-order reply) — keep reading.
                }
                Err(_) => panic!("stdout read error before id={want_id} reply"),
            }
        }
    }

    /// Send `tools/call` and return the JSON-RPC `result` value (the
    /// `CallToolResult` envelope from rmcp). On JSON-RPC error replies
    /// the `error` field is returned wrapped under `_jsonrpc_error` so
    /// the caller can branch.
    fn call_tool(&mut self, name: &str, arguments: Value) -> Value {
        let id = self.send_request(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        );
        let response = self.read_response(id, Duration::from_secs(15));
        if let Some(err) = response.get("error") {
            return json!({ "_jsonrpc_error": err });
        }
        response
            .get("result")
            .cloned()
            .expect("tools/call response must carry `result`")
    }
}

impl Drop for WireHarness {
    fn drop(&mut self) {
        drop(self.stdin.take());
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Shared assertion shape: every error envelope must carry `isError=true`,
/// the expected typed `code`, and a `message` matching the pinned text.
fn assert_error_envelope(result: &Value, expected_code: &str, expected_message: &str) {
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    assert!(is_error, "expected isError=true on error path: {result}");

    let structured = result
        .get("structuredContent")
        .expect("structuredContent missing — wire envelope drifted");
    let code = structured
        .get("code")
        .and_then(Value::as_str)
        .expect("structured.code missing");
    assert_eq!(
        code, expected_code,
        "code drifted; structured payload = {structured}"
    );
    let msg = structured
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    assert_eq!(
        msg, expected_message,
        "message bytes drifted from pinned shape"
    );
}

// ---------------------------------------------------------------------------
// Pins (McpServer)
// ---------------------------------------------------------------------------

/// Pin: the mapper (`engine_err_unified` in `server.rs`) emits its own
/// message string for `ENTITY_NOT_FOUND`, distinct from the engine's
/// `Display` casing; the snapshot suite captures today's truth until
/// the casing is reconciled.
#[test]
fn full_memstead_entity_emits_typed_envelope_for_missing_id() {
    let tmp = TempDir::new().unwrap();
    seed_empty_workspace(tmp.path());
    // Full boot checks `<workspace>/mem-repo/.git` shape on startup —
    // seed a real bare repo with `main` + `__MEMSTEAD` refs.
    memstead_git_branch::test_support::init_real_mem_repo(tmp.path(), &[]);

    let mut harness = WireHarness::start(tmp.path());
    let result = harness.call_tool("memstead_entity", json!({ "id": "specs--does-not-exist" }));
    // The message is the engine's, the same on MCP and the CLI.
    assert_error_envelope(
        &result,
        "ENTITY_NOT_FOUND",
        "entity not found: specs--does-not-exist",
    );
}

// ---------------------------------------------------------------------------
// Success-path pins — pin envelope SHAPE, not exact content
// ---------------------------------------------------------------------------
//
// Success responses carry markdown content (often dependent on dynamic
// state like mem counts or schema version names). Pinning every byte
// would couple the suite to schema metadata. Instead these pins fix the
// envelope shape — `isError` absent or false, `content[0].type == text`,
// `text` carries the expected anchor sections — so a contract-shape
// regression (wrong content type, missing isError flag, structured_content
// in the wrong place) trips loudly; cosmetic prose changes do not.

fn assert_success_envelope(result: &Value) -> String {
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    assert!(!is_error, "expected success but got isError=true: {result}");
    let content = result
        .get("content")
        .and_then(Value::as_array)
        .expect("content[] missing — wire envelope drifted");
    assert!(
        !content.is_empty(),
        "content[] empty — wire envelope drifted"
    );
    let first = &content[0];
    let kind = first
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    assert_eq!(kind, "text", "content[0].type drifted: {first}");
    first
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Full pin: same input through the full server. Full discovers mems
/// via the git-branch refs in `mem-repo/.git/`, so the seed seeds a
/// `demo` branch with the default schema pinned in `__SYSTEM`.
#[test]
fn full_memstead_search_succeeds_on_empty_seeded_workspace() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let result = harness.call_tool("memstead_search", json!({}));
    let text = assert_success_envelope(&result);
    for marker in ["_total: 0", "_returned: 0", "_offset: 0"] {
        assert!(
            text.contains(marker),
            "search response missing {marker:?}: {text:?}"
        );
    }
}

/// Full pin: `memstead_overview` against the proper mem-repo seed
/// (git-branch refs + matching `mounts.json` entries) emits the
/// canonical anchors AND lists the seeded mem. Adding the
/// `## Lifecycle Namespaces` anchor (suppressed on surfaces without
/// lifecycle tools) is part of the pin so
/// the test trips if the server accidentally drops that section.
#[test]
fn full_memstead_overview_succeeds_on_empty_seeded_workspace() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let result = harness.call_tool("memstead_overview", json!({}));
    let text = assert_success_envelope(&result);
    for anchor in [
        "## Mems",
        "## Schemas",
        "## Communities",
        "## Lifecycle Namespaces",
    ] {
        assert!(
            text.contains(anchor),
            "full overview missing {anchor:?}: {text:?}"
        );
    }
    assert!(
        text.contains("demo"),
        "full overview missing mem name: {text:?}"
    );
}

// ---------------------------------------------------------------------------
// `memstead_schema` error pin: an unknown schema name is the engine's
// `SCHEMA_NOT_FOUND` (it was `ENTITY_NOT_FOUND` until the error-payload
// convergence), the code the CLI reports for the same state.
// ---------------------------------------------------------------------------

/// Full pin: an unknown name on a mem-repo-seeded single-mem workspace.
/// The message is `"schema not found: \"<name>\""`.
#[test]
fn full_memstead_schema_unknown_name_emits_schema_not_found() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let result = harness.call_tool("memstead_schema", json!({ "name": "not-a-schema" }));
    assert_error_envelope(
        &result,
        "SCHEMA_NOT_FOUND",
        "schema not found: \"not-a-schema\"",
    );
}

/// A full-verbosity request scoped to a small
/// type selection on the measured large schema (`software@0.4.0` — the
/// 60.2 KB field spill, 2026-08-18 field ingest) returns the named
/// types' complete prose in one under-budget reply, with every
/// unserved type named in `types_omitted`. Complement: an unknown type
/// name in the selection refuses `UNKNOWN_ENTITY_TYPE` naming the
/// valid types — never a silent empty section.
#[test]
fn full_schema_type_selection_serves_named_prose_under_budget() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);
    let mut harness = WireHarness::start(tmp.path());

    let result = harness.call_tool(
        "memstead_schema",
        json!({
            "name": "software@0.4.0",
            "verbosity": "full",
            "types": ["actor", "incident"],
        }),
    );
    assert_success_envelope(&result);
    let body = result
        .get("structuredContent")
        .expect("structuredContent missing");
    let types = body["types"].as_array().expect("scoped full carries types");
    let names: Vec<&str> = types.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(names, vec!["actor", "incident"], "exactly the selection");
    for t in types {
        assert!(
            t.get("writing_guidance").is_some() && t.get("system_context").is_some(),
            "selected types carry the complete prose: {t}"
        );
    }
    let omitted = body["types_omitted"]
        .as_array()
        .expect("unserved types are named, never silently dropped");
    assert_eq!(omitted.len(), 9 - 2, "the other seven types are listed");
    assert!(
        body.get("_schema_mode").is_none(),
        "a scoped reply is the steered-to shape — never re-degraded"
    );
    // The whole point: the scoped reply fits the pipe.
    let estimated = serde_json::to_string(body).unwrap().len() / 4;
    assert!(
        estimated < 15_000,
        "scoped reply must sit under the schema budget, got ~{estimated} tokens"
    );

    // Complement: unknown type name refuses typed with the roster.
    let result = harness.call_tool(
        "memstead_schema",
        json!({
            "name": "software@0.4.0",
            "verbosity": "full",
            "types": ["galaxy-brain"],
        }),
    );
    assert!(
        result["isError"].as_bool().unwrap_or(false),
        "unknown type must refuse: {result}"
    );
    let structured = &result["structuredContent"];
    assert_eq!(structured["code"], "UNKNOWN_ENTITY_TYPE");
    assert_eq!(structured["details"]["unknown"], json!(["galaxy-brain"]));
    assert!(
        structured["details"]["declared"]
            .as_array()
            .is_some_and(|k| k.iter().any(|v| v == "actor")),
        "refusal names the valid types: {structured}"
    );
}

/// The unscoped full reply on the measured large
/// schema degrades VISIBLY per the budget pattern — reduced mode
/// stamped, hint steering to per-type retrieval, full roster in
/// `types_omitted` — no silent truncation and no reliance on harness
/// file-spill. Complements: an unscoped full on a schema that fits
/// (`default@1.0.0`, ~52 KB — today's working size) still serves the
/// whole prose untouched, and the default lite reply carries none of
/// the new keys (byte-compatible for existing consumers).
#[test]
fn full_schema_unscoped_over_budget_degrades_visibly() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);
    let mut harness = WireHarness::start(tmp.path());

    let result = harness.call_tool(
        "memstead_schema",
        json!({ "name": "software@0.4.0", "verbosity": "full" }),
    );
    assert_success_envelope(&result);
    let body = result
        .get("structuredContent")
        .expect("structuredContent missing");
    assert_eq!(body["_schema_mode"], "reduced", "degrade is stamped");
    assert!(
        body["_hint"].as_str().is_some_and(|h| h.contains("types")),
        "hint steers to per-type retrieval: {}",
        body["_hint"]
    );
    assert!(body.get("types").is_none(), "over-budget prose not shipped");
    assert!(
        body["types_summary"]
            .as_array()
            .is_some_and(|t| t.len() == 9),
        "the lite skeleton still covers the whole roster"
    );
    assert_eq!(
        body["types_omitted"].as_array().map(|v| v.len()),
        Some(9),
        "everything unserved is named"
    );

    // Complement 1: a fitting schema's unscoped full is untouched.
    let result = harness.call_tool(
        "memstead_schema",
        json!({ "name": "default@1.0.0", "verbosity": "full" }),
    );
    assert_success_envelope(&result);
    let body = &result["structuredContent"];
    assert!(body["types"].is_array(), "fitting full stays full");
    assert!(body.get("_schema_mode").is_none());
    assert!(body.get("types_omitted").is_none());

    // Complement 2: the default lite reply carries none of the new keys.
    let result = harness.call_tool("memstead_schema", json!({ "name": "default@1.0.0" }));
    assert_success_envelope(&result);
    let body = &result["structuredContent"];
    assert!(body["types_summary"].is_array());
    for k in ["types", "types_omitted", "_schema_mode", "_hint"] {
        assert!(
            body.get(k).is_none(),
            "lite reply must stay byte-compatible — unexpected key {k:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Mutation pins — `memstead_create` success + UNKNOWN_ENTITY_TYPE error
// ---------------------------------------------------------------------------
//
// Success path: the create response carries a JSON body on
// `structured_content` whose `id` field is the slugified id, plus
// `title`, `mem`, `content_hash`, `write_id`, and `warnings`. The
// pins assert on field PRESENCE + the deterministic `id` slug; the
// hashes / commit shas are content-derived and pinning them would
// couple the suite to the markdown render exactly.

fn assert_create_success_shape(result: &Value, expected_id: &str, expected_mem: &str) {
    let _text = assert_success_envelope(result);
    let body = result
        .get("structuredContent")
        .expect("structuredContent missing on create success");
    for field in ["id", "title", "mem", "_hash", "warnings"] {
        assert!(
            body.get(field).is_some(),
            "create response missing {field:?}: {body}"
        );
    }
    assert_eq!(
        body.get("id").and_then(Value::as_str),
        Some(expected_id),
        "create id drifted from slug rule: {body}"
    );
    assert_eq!(
        body.get("mem").and_then(Value::as_str),
        Some(expected_mem),
        "create response mem drifted: {body}"
    );
}

/// Full pin: the slug rule (`<mem>--<lower-kebab>`) is
/// engine-internal so the expected id is fixed.
#[test]
fn full_memstead_create_returns_typed_success_envelope() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let result = harness.call_tool(
        "memstead_create",
        json!({
            "title": "First",
            "entity_type": "spec",
            "sections": { "identity": "the identity", "purpose": "the purpose" },
        }),
    );
    assert_create_success_shape(&result, "demo--first", "demo");
}

/// Full pin: same input. Pre-extraction the full mapper
/// (`engine_err_unified`) also wraps `UNKNOWN_ENTITY_TYPE`; this pin
/// trips if full drops the recovery payload during the lift.
#[test]
fn full_memstead_create_unknown_type_emits_typed_envelope() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let result = harness.call_tool(
        "memstead_create",
        json!({ "title": "X", "entity_type": "totally-not-a-type" }),
    );

    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    assert!(is_error, "expected isError on unknown type: {result}");
    let structured = result
        .get("structuredContent")
        .expect("structuredContent missing");
    assert_eq!(
        structured.get("code").and_then(Value::as_str),
        Some("UNKNOWN_ENTITY_TYPE"),
        "code drifted: {structured}"
    );
    let msg = structured
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    assert!(
        msg.contains("totally-not-a-type"),
        "message missing rejected type name: {msg:?}"
    );
    assert!(
        msg.contains("Declared types:") || msg.contains("declared types:"),
        "message missing declared-types prefix: {msg:?}"
    );
}

// ---------------------------------------------------------------------------
// `memstead_health` success pins
// ---------------------------------------------------------------------------

/// Full pin: full `memstead_health` returns a richer envelope with
/// `writable_mems` populated when the engine sees writable mounts.
#[test]
fn full_memstead_health_succeeds_on_seeded_workspace() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let result = harness.call_tool("memstead_health", json!({}));
    let _ = assert_success_envelope(&result);
    let body = result
        .get("structuredContent")
        .expect("structuredContent missing on health success");
    assert!(
        body.get("writable_mems").is_some(),
        "full health response missing writable_mems: {body}"
    );
}

/// A bad
/// `since` cursor on `memstead_changes_since` returns the typed `INVALID_CURSOR`
/// — not the `MEM_ERROR` catch-all — with the offending SHA untruncated
/// in `details.since`, so a sync loop branches cleanly (typed → re-seed).
#[test]
fn full_memstead_changes_since_bad_cursor_returns_invalid_cursor() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);
    let mut harness = WireHarness::start(tmp.path());

    let bad = "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef";
    let result = harness.call_tool(
        "memstead_changes_since",
        json!({ "mem": "demo", "since": bad }),
    );
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    assert!(is_error, "a bad since cursor must error: {result}");
    let sc = result
        .get("structuredContent")
        .expect("structuredContent missing on error envelope");
    assert_eq!(
        sc.get("code").and_then(Value::as_str),
        Some("INVALID_CURSOR"),
        "bad since must carry the typed INVALID_CURSOR code, not MEM_ERROR: {sc}",
    );
    assert_eq!(
        sc.get("details")
            .and_then(|d| d.get("since"))
            .and_then(Value::as_str),
        Some(bad),
        "the offending SHA must ride untruncated in details.since: {sc}",
    );
}

/// The default writable
/// mem is stable. After the seed mem `demo`, creating a second
/// writable mem `aaa` (which sorts ahead alphabetically) must NOT
/// retarget omitted-`mem` writes — a subsequent `memstead_create` with
/// `mem` omitted still lands in `demo`. The default is discoverable
/// on `memstead_health.default_writable_mem`, and an explicit `mem`
/// always wins. Pre-fix the resolver read `writable_mems().iter().next()`
/// off an unordered `HashSet`, so the second mem silently retargeted
/// the default.
#[test]
fn full_default_writable_mem_is_stable_after_second_mem() {
    const TOML: &str = "\
format = \"memstead-git-branch-2\"\n\
\n\
[persistence_adapter]\n\
name = \"file-two-layer\"\n\
\n\
[[mem_management.create]]\n\
pattern = \"*\"\n\
schemas = [\"default@1.0.0\"]\n\
";
    let tmp = TempDir::new().unwrap();
    seed_full_workspace_with_toml(tmp.path(), &[("demo", "default@1.0.0")], TOML);
    let mut harness = WireHarness::start(tmp.path());

    let sections = json!({ "identity": "the identity", "purpose": "the purpose" });

    // Baseline: an omitted-`mem` create lands in the seed `demo`.
    let c1 = harness.call_tool(
        "memstead_create",
        json!({ "title": "First", "entity_type": "spec", "sections": sections }),
    );
    assert_create_success_shape(&c1, "demo--first", "demo");

    // Bring up a second writable mem whose name sorts ahead of `demo`.
    let cv = harness.call_tool(
        "memstead_mem_create",
        json!({ "name": "aaa", "location": "mems/aaa", "schema": "default@1.0.0" }),
    );
    let _ = assert_success_envelope(&cv);

    // The omitted-`mem` create STILL lands in `demo`, not `aaa` —
    // adding a mem did not move the default.
    let c2 = harness.call_tool(
        "memstead_create",
        json!({ "title": "Second", "entity_type": "spec", "sections": sections }),
    );
    assert_create_success_shape(&c2, "demo--second", "demo");

    // The default is discoverable on the read surface.
    let health = harness.call_tool("memstead_health", json!({}));
    let hbody = health
        .get("structuredContent")
        .expect("structuredContent missing on health success");
    assert_eq!(
        hbody.get("default_writable_mem").and_then(Value::as_str),
        Some("demo"),
        "memstead_health must name the stable default: {hbody}",
    );

    // Explicit `mem` always wins, regardless of the default.
    let c3 = harness.call_tool(
        "memstead_create",
        json!({ "mem": "aaa", "title": "Third", "entity_type": "spec", "sections": sections }),
    );
    assert_create_success_shape(&c3, "aaa--third", "aaa");
}

// ---------------------------------------------------------------------------
// Multi-step mutation pins — exercise the read-then-write contract
// ---------------------------------------------------------------------------
//
// The optimistic-locking contract is central to safe mutations: every
// `memstead_update` / `memstead_delete` / `memstead_rename` requires `expected_hash`
// from a prior read, and a stale hash trips `HASH_MISMATCH` with the
// current on-disk hash on `details.current`. These pins exercise the
// full read-then-write loop through the wire.

/// Issue an `memstead_create` call and return `(id, content_hash)` so a
/// subsequent mutation can target it with the right `expected_hash`.
/// Panics on any create failure — used as a fixture by mutation tests.
///
/// The engine
/// refuses on missing required sections, so the helper seeds the
/// `spec` type's required `identity` + `purpose` sections.
fn create_and_get_id_hash(harness: &mut WireHarness, title: &str) -> (String, String) {
    let result = harness.call_tool(
        "memstead_create",
        json!({
            "title": title,
            "entity_type": "spec",
            "sections": {
                "identity": "seed identity",
                "purpose": "seed purpose",
            },
        }),
    );
    let body = result
        .get("structuredContent")
        .expect("create response missing structuredContent");
    let id = body
        .get("id")
        .and_then(Value::as_str)
        .expect("create response missing id")
        .to_string();
    let hash = body
        .get("_hash")
        .and_then(Value::as_str)
        .expect("create response missing content_hash")
        .to_string();
    (id, hash)
}

/// Shared assertion for HASH_MISMATCH envelopes. `details.current` must
/// carry the actual on-disk hash; `details.id` must echo the rejected id.
/// `details.is_stub` indicates whether the entity is a stub (no body) —
/// pinned so callers know to branch on it for stub-aware recovery.
fn assert_hash_mismatch_envelope(result: &Value, expected_id: &str, expected_current: &str) {
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    assert!(is_error, "expected isError=true on stale hash: {result}");
    let structured = result
        .get("structuredContent")
        .expect("structuredContent missing");
    assert_eq!(
        structured.get("code").and_then(Value::as_str),
        Some("HASH_MISMATCH"),
        "code drifted: {structured}"
    );
    let details = structured
        .get("details")
        .expect("HASH_MISMATCH must carry details");
    assert_eq!(
        details.get("id").and_then(Value::as_str),
        Some(expected_id),
        "details.id drifted: {details}"
    );
    assert_eq!(
        details.get("current").and_then(Value::as_str),
        Some(expected_current),
        "details.current drifted: {details}"
    );
    assert!(
        details.get("is_stub").is_some(),
        "details.is_stub missing — recovery payload contract drifted: {details}"
    );
}

/// Full pin: same multi-step flow exercises full's mapper.
#[test]
fn full_memstead_update_stale_hash_emits_typed_envelope() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (id, real_hash) = create_and_get_id_hash(&mut harness, "Locked");

    let stale_hash = "0".repeat(64);
    let result = harness.call_tool(
        "memstead_update",
        json!({
            "id": id,
            "expected_hash": stale_hash,
            "sections": { "identity": "new body" },
        }),
    );
    assert_hash_mismatch_envelope(&result, &id, &real_hash);
}

/// Full pin: same. Full response shape may differ subtly (extra fields
/// like write_id) — the pin only requires the rotated hash.
#[test]
fn full_memstead_update_succeeds_and_rotates_hash() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (id, original_hash) = create_and_get_id_hash(&mut harness, "Updatable");

    let result = harness.call_tool(
        "memstead_update",
        json!({
            "id": id,
            "expected_hash": original_hash,
            "sections": { "identity": "rewritten body" },
        }),
    );
    let _ = assert_success_envelope(&result);
    let body = result
        .get("structuredContent")
        .expect("structuredContent missing on update success");
    let new_hash = body
        .get("_hash")
        .and_then(Value::as_str)
        .expect("update response missing content_hash");
    assert_ne!(
        new_hash, original_hash,
        "content_hash did not rotate after section rewrite: {body}"
    );
}

/// Full pin: the ENTITY_NOT_FOUND message text uses
/// capital "Entity" (the mapper's spelling, recorded above).
#[test]
fn full_memstead_delete_buries_and_the_entity_reads_back_as_buried() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (id, hash) = create_and_get_id_hash(&mut harness, "Doomed");

    let del = harness.call_tool(
        "memstead_delete",
        json!({ "id": id, "expected_hash": hash }),
    );
    let _ = assert_success_envelope(&del);
    assert_eq!(
        del["structuredContent"]["buried"],
        json!(true),
        "a mem with history buries: {del}"
    );

    // The id still answers: the last body from history, marked buried
    // on both channels. A live read carries no such block.
    let read = harness.call_tool("memstead_entity", json!({ "id": id }));
    let _ = assert_success_envelope(&read);
    let body = &read["structuredContent"];
    assert_eq!(body["_buried"]["body"], json!("read"), "{read}");
    assert_eq!(body["title"], json!("Doomed"), "{read}");
    assert!(
        body["sections"].as_object().is_some_and(|s| !s.is_empty()),
        "the last body is served: {read}"
    );
    let text = read["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        text.contains("_buried: ") && text.contains("**BURIED**"),
        "the text channel says so before and after the body: {text}"
    );

    // It is no live entity: a write refuses by name, and an id that
    // never existed is still not found.
    let update = harness.call_tool(
        "memstead_update",
        json!({ "id": id, "expected_hash": hash, "sections": { "purpose": "x" } }),
    );
    let refused = update["structuredContent"]["code"]
        .as_str()
        .unwrap_or_default();
    assert_eq!(refused, "ENTITY_BURIED", "{update}");
    let missing = harness.call_tool("memstead_entity", json!({ "id": "demo--never-was" }));
    assert_error_envelope(
        &missing,
        "ENTITY_NOT_FOUND",
        "entity not found: demo--never-was",
    );
}

/// `memstead_delete` with `successors` over the wire: the reply names
/// what the record holds, the buried read carries the successors with
/// the live end of their line on both channels, a buried search hit
/// carries them, and a successor that cannot stand refuses the delete
/// with the typed envelope while the entity stays.
#[test]
fn full_memstead_delete_names_successors_and_the_read_follows_them() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);
    let mut harness = WireHarness::start(tmp.path());
    let (alpha, alpha_hash) = create_and_get_id_hash(&mut harness, "Alpha");
    let (sigma, sigma_hash) = create_and_get_id_hash(&mut harness, "Sigma");
    let (tau, _) = create_and_get_id_hash(&mut harness, "Tau");
    let (gone, gone_hash) = create_and_get_id_hash(&mut harness, "Gone");
    let del = harness.call_tool(
        "memstead_delete",
        json!({ "id": gone, "expected_hash": gone_hash }),
    );
    let _ = assert_success_envelope(&del);
    assert!(
        del["structuredContent"].get("successors").is_none(),
        "no successor was named: {del}"
    );

    // Each successor that cannot stand is named with its reason, and
    // nothing is deleted.
    let refused = harness.call_tool(
        "memstead_delete",
        json!({
            "id": alpha,
            "expected_hash": alpha_hash,
            "successors": ["demo--nowhere", gone, "elsewhere--thing", alpha],
        }),
    );
    assert_eq!(refused["isError"], json!(true), "{refused}");
    assert_eq!(
        refused["structuredContent"]["code"],
        json!("INVALID_SUCCESSOR"),
        "{refused}"
    );
    assert_eq!(
        refused["structuredContent"]["details"],
        json!({
            "id": alpha,
            "refused": [
                { "successor": "demo--nowhere", "reason": "not_found" },
                { "successor": gone, "reason": "buried" },
                { "successor": "elsewhere--thing", "reason": "other_mem" },
                { "successor": alpha, "reason": "self" },
            ],
        }),
        "{refused}"
    );
    let still = harness.call_tool("memstead_entity", json!({ "id": alpha }));
    assert!(
        still["structuredContent"].get("_buried").is_none(),
        "Alpha stands: {still}"
    );

    let del = harness.call_tool(
        "memstead_delete",
        json!({
            "id": alpha,
            "expected_hash": alpha_hash,
            "successors": [sigma],
            "note": "sigma carries it",
        }),
    );
    let _ = assert_success_envelope(&del);
    assert_eq!(del["structuredContent"]["successors"], json!([sigma]));

    let found = harness.call_tool(
        "memstead_search",
        json!({ "query": { "any": ["Alpha"] }, "include_buried": true }),
    );
    let hit = found["structuredContent"]["hits"]
        .as_array()
        .and_then(|hits| hits.iter().find(|hit| hit["id"] == json!(alpha)))
        .unwrap_or_else(|| panic!("no buried hit: {found}"))
        .clone();
    assert_eq!(hit["layer"], json!("buried"), "{hit}");
    assert_eq!(hit["successors"], json!([sigma]), "{hit}");

    // Sigma is buried naming Tau: the read of Alpha names Tau as the
    // live end, on both channels.
    let del = harness.call_tool(
        "memstead_delete",
        json!({ "id": sigma, "expected_hash": sigma_hash, "successors": [tau] }),
    );
    let _ = assert_success_envelope(&del);
    let read = harness.call_tool("memstead_entity", json!({ "id": alpha }));
    let buried = &read["structuredContent"]["_buried"];
    assert_eq!(buried["successors"], json!([sigma]), "{read}");
    assert_eq!(buried["live_end"], json!([tau]), "{read}");
    assert_eq!(buried["ends_buried"], json!([]), "{read}");
    let text = read["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        text.contains(&format!("_buried_live_end: [{tau}]"))
            && text.contains(&format!(
                "The line of successors leads to the live end `{tau}`."
            )),
        "{text}"
    );
}

/// A relate list that adds two edges to a buried entity says so twice,
/// real and rehearsed, and calls neither target an auto-stub: the list
/// route carries the engine's notice as the single-relation route does.
/// The first grade of the burial plan landed such a list without a word.
#[test]
fn full_memstead_relate_list_to_a_buried_entity_warns_per_entry() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (gone, hash) = create_and_get_id_hash(&mut harness, "Gone");
    let (one, _) = create_and_get_id_hash(&mut harness, "One");
    let (two, _) = create_and_get_id_hash(&mut harness, "Two");
    let del = harness.call_tool(
        "memstead_delete",
        json!({ "id": gone, "expected_hash": hash }),
    );
    let _ = assert_success_envelope(&del);

    let list = json!([
        { "from": one, "to": gone, "rel_type": "USES" },
        { "from": two, "to": gone, "rel_type": "USES" },
    ]);
    for dry_run in [true, false] {
        let result = harness.call_tool(
            "memstead_relate",
            json!({ "relations": list, "dry_run": dry_run }),
        );
        let _ = assert_success_envelope(&result);
        let codes: Vec<&str> = result["structuredContent"]["warnings"]
            .as_array()
            .expect("warnings is an array")
            .iter()
            .filter_map(|w| w["code"].as_str())
            .collect();
        assert_eq!(
            codes,
            ["EDGE_TARGET_BURIED", "EDGE_TARGET_BURIED"],
            "dry_run={dry_run}: {result}"
        );
    }
}

// ---------------------------------------------------------------------------
// `memstead_relate` success pins
// ---------------------------------------------------------------------------

/// Full pin: the edge names are
/// `from`, `to`, `rel_type` inside `results[]`, and the envelope
/// carries `source: "explicit"`, `_mem_schema` and `write_id`. The
/// divergence this comment used to record (a `type` spelling, an
/// omitted `action`) is closed on both counts.
#[test]
fn full_memstead_relate_returns_typed_success_envelope() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (from, _) = create_and_get_id_hash(&mut harness, "Source");
    let (to, _) = create_and_get_id_hash(&mut harness, "Target");

    let result = harness.call_tool(
        "memstead_relate",
        json!({ "relations": [{ "from": from, "to": to, "rel_type": "USES" }] }),
    );
    let _ = assert_success_envelope(&result);
    let body = result
        .get("structuredContent")
        .expect("structuredContent missing on relate success");
    let entry = body
        .get("results")
        .and_then(|r| r.get(0))
        .expect("plural envelope carries results[0]");
    assert_eq!(
        entry.get("from").and_then(Value::as_str),
        Some(from.as_str()),
        "relate `from` drifted: {body}"
    );
    assert_eq!(
        entry.get("to").and_then(Value::as_str),
        Some(to.as_str()),
        "relate `to` drifted: {body}"
    );
    // `rel_type` is the ONE spelling now — inputs and outputs, every
    // surface. The bare
    // `type` this once tolerated on the input side is gone; nothing
    // accepts or emits it, and no alias bridges the two. USES (not
    // REFERENCES) — explicit author of REFERENCES is refused under the
    // default schema's `alias_target_rel_type` pointer; this test pins
    // the envelope shape, not the rel-type specifically.
    assert_eq!(
        entry.get("rel_type").and_then(Value::as_str),
        Some("USES"),
        "full relate `rel_type` drifted: {body}"
    );
    assert!(
        body.get("type").is_none(),
        "no surface carries the bare `type` spelling any more: {body}"
    );
    // `action` rides the per-entry result, not the top level. (This
    // assertion once recorded a divergence between two server builds;
    // that drift closed with the plural relate envelope.)
    assert_eq!(
        entry.get("action").and_then(Value::as_str),
        Some("added"),
        "full relate `action` drifted: {body}"
    );
    assert!(
        body.get("action").is_none(),
        "`action` belongs inside results[], never at the top level: {body}"
    );
}

// ---------------------------------------------------------------------------
// `memstead_rename` pins — success + RENAME_NO_OP
// ---------------------------------------------------------------------------

/// Full pin: same flow.
#[test]
fn full_memstead_rename_returns_typed_success_envelope() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (id, hash) = create_and_get_id_hash(&mut harness, "Old Title");

    let result = harness.call_tool(
        "memstead_rename",
        json!({ "id": id, "new_title": "New Title", "expected_hash": hash }),
    );
    let _ = assert_success_envelope(&result);
    let body = result
        .get("structuredContent")
        .expect("structuredContent missing on rename success");
    assert_eq!(
        body.get("old_id").and_then(Value::as_str),
        Some(id.as_str()),
        "old_id drifted: {body}"
    );
    assert_eq!(
        body.get("new_id").and_then(Value::as_str),
        Some("demo--new-title"),
        "new_id drifted from slug rule: {body}"
    );
}

/// Full pin: full renames-to-same-slug succeed but ride a typed
/// `TITLE_NORMALIZED_TO_SLUG_NOOP` warning on the response so an agent
/// can detect the degenerate case from `details.warnings[]`.
#[test]
fn full_memstead_rename_same_slug_emits_typed_warning() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (id, hash) = create_and_get_id_hash(&mut harness, "First");

    let result = harness.call_tool(
        "memstead_rename",
        json!({ "id": id, "new_title": "First", "expected_hash": hash }),
    );
    let _ = assert_success_envelope(&result);
    let body = result
        .get("structuredContent")
        .expect("structuredContent missing");
    assert_eq!(
        body.get("old_id").and_then(Value::as_str),
        Some(id.as_str()),
    );
    assert_eq!(
        body.get("new_id").and_then(Value::as_str),
        Some(id.as_str()),
    );
    let warnings = body
        .get("warnings")
        .and_then(Value::as_array)
        .expect("full rename success must carry warnings[]");
    let codes: Vec<&str> = warnings
        .iter()
        .filter_map(|w| w.get("code").and_then(Value::as_str))
        .collect();
    assert!(
        codes.contains(&"TITLE_NORMALIZED_TO_SLUG_NOOP"),
        "expected TITLE_NORMALIZED_TO_SLUG_NOOP warning, got codes={codes:?}: {body}"
    );
}

// ---------------------------------------------------------------------------
// `memstead_reload` (mem-repo) success pin
// ---------------------------------------------------------------------------
//
// Drift-reload is a mem-repo concept (sibling writer commits a new
// HEAD; engine re-derives memo state), so the pins seed a mem-repo.

/// Full pin: `memstead_reload` on a quiescent workspace returns a success
/// envelope. The detailed report shape (changes count, etc.) is
/// engine-state-dependent; the pin is on the envelope's success flag
/// and presence of the report on `structured_content`.
#[test]
fn full_memstead_reload_returns_typed_success_envelope() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let result = harness.call_tool("memstead_reload", json!({}));
    let _ = assert_success_envelope(&result);
    assert!(
        result.get("structuredContent").is_some(),
        "reload response missing structuredContent: {result}"
    );
}

// ---------------------------------------------------------------------------
// `memstead_delete` HAS_INCOMING_REFS pin — multi-step (create×2 → relate → delete)
// ---------------------------------------------------------------------------
//
// The recovery payload contract: `details.referrers[]` carries
// `{from_id, rel_type, mem, capability: "write"}` for each Write-Mem
// referrer so the agent can rewrite the offending references without a
// follow-up `memstead_entity` call.

fn assert_has_incoming_refs_envelope(result: &Value, expected_target: &str, expected_source: &str) {
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    assert!(
        is_error,
        "expected isError on delete with referrers: {result}"
    );
    let structured = result
        .get("structuredContent")
        .expect("structuredContent missing");
    assert_eq!(
        structured.get("code").and_then(Value::as_str),
        Some("HAS_INCOMING_REFS"),
        "code drifted: {structured}"
    );
    let details = structured
        .get("details")
        .expect("details missing on HAS_INCOMING_REFS");
    assert_eq!(
        details.get("id").and_then(Value::as_str),
        Some(expected_target),
        "details.id drifted: {details}"
    );
    let referrers = details
        .get("referrers")
        .and_then(Value::as_array)
        .expect("details.referrers[] missing");
    assert!(
        !referrers.is_empty(),
        "details.referrers[] is empty: {details}"
    );
    let first = &referrers[0];
    assert_eq!(
        first.get("from_id").and_then(Value::as_str),
        Some(expected_source),
        "referrer.from_id drifted: {first}"
    );
    assert_eq!(
        first.get("capability").and_then(Value::as_str),
        Some("write"),
        "referrer.capability drifted: {first}"
    );
    let rel_types = first
        .get("rel_types")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("referrer.rel_types missing: {first}"));
    assert!(
        !rel_types.is_empty(),
        "referrer.rel_types must carry ≥1 entry: {first}"
    );
    assert!(
        first.get("mem").and_then(Value::as_str).is_some(),
        "referrer.mem missing: {first}"
    );
}

/// Full pin: same multi-step flow.
#[test]
fn full_memstead_delete_with_incoming_refs_emits_typed_envelope() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (source, _) = create_and_get_id_hash(&mut harness, "Referrer");
    let (target, target_hash) = create_and_get_id_hash(&mut harness, "Referenced");

    let relate = harness.call_tool(
        "memstead_relate",
        json!({ "relations": [{ "from": source, "to": target, "rel_type": "USES" }] }),
    );
    let _ = assert_success_envelope(&relate);

    let del = harness.call_tool(
        "memstead_delete",
        json!({ "id": target, "expected_hash": target_hash }),
    );
    assert_has_incoming_refs_envelope(&del, &target, &source);
}

// ---------------------------------------------------------------------------
// `memstead_changes_since` success pins
// ---------------------------------------------------------------------------
//
// Folder and git-branch mems use STRUCTURALLY different change-feeds: a
// folder mem reads timestamp-keyed entries from `.memstead/changes.jsonl`;
// a git-branch mem reads git commits between `since` and HEAD. The two
// response envelopes diverge; this pin records the git-branch shape.

/// Full pin: `memstead_changes_since` reads git history. Passing the
/// canonical empty-tree SHA returns every entity as `added`. The
/// response carries a richer envelope (`changes[]`, head_sha,
/// changed_files counts) compared to the folder feed's flat `{since, count,
/// entries}` shape. **Drift recorded** — neither shape is canonical
/// yet.
#[test]
fn full_memstead_changes_since_returns_typed_success_envelope() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let _ = create_and_get_id_hash(&mut harness, "First");

    // Canonical git empty-tree SHA → "give me every entity as added".
    let empty_tree = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
    let result = harness.call_tool(
        "memstead_changes_since",
        json!({ "mem": "demo", "since": empty_tree }),
    );
    let _ = assert_success_envelope(&result);
    let body = result
        .get("structuredContent")
        .expect("structuredContent missing on changes_since success");
    // The git-branch response shape is distinct from the folder one: pin
    // presence of `changes` (the per-entity event list) rather than the
    // folder feed's `entries`. The exact richer fields (head_sha, etc.) are not
    // pinned here so the envelope can evolve under non-extraction
    // plans without tripping this test; the lift cannot drop
    // `changes[]` though.
    assert!(
        body.get("changes").is_some(),
        "full changes_since response missing `changes[]`: {body}"
    );
    // Folder-style `entries[]` must NOT appear on a git-branch mem: these
    // are distinct envelopes today.
    assert!(
        body.get("entries").is_none(),
        "git-branch response unexpectedly carries the folder feed's `entries[]`: {body}"
    );
}

/// Engine-tier rename
/// detection via commit notes. Relying on
/// gix's content-similarity scorer alone, over wide cursor
/// windows, pairs unrelated entities X↔Y if their content happens to
/// be more similar than the actual rename pair X↔Z — a memo rename
/// followed by adjacent unrelated commits reproduces this.
///
/// Instead the engine walks `agent_notes_since` first and uses
/// the authoritative `memstead: rename A → B` map to override gix's
/// pairing. Reproducer: rename one entity, make several unrelated
/// commits, poll `changes_since` over the wide cursor window
/// (empty-tree → HEAD). Exactly one `renamed` event with the
/// correct from/to pair must surface, regardless of any
/// content-similarity coincidences across the other commits.
#[test]
fn full_memstead_changes_since_wide_window_uses_authoritative_rename_map() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());

    // Step 1: seed the workspace with all the entities that exist
    // BEFORE the cursor — pre-rename adjacent entities and the
    // rename target. Then capture the cursor SHA. Anything that
    // happens after this is "inside the polling window".
    let (rename_id, _) = create_and_get_id_hash(&mut harness, "Leading And Trailing Whitespace");
    // Adjacent unrelated entities — bodies share enough lexical
    // mass with the rename target that gix's similarity scorer can
    // mispair them over the wide window.
    let (other_a, _) = create_and_get_id_hash(&mut harness, "Adjacent Memo Alpha");
    let (other_b, _) = create_and_get_id_hash(&mut harness, "Adjacent Memo Beta");

    // Re-read the rename target so we have a fresh hash for the
    // rename call (the post-create hash, which is still current
    // because nothing has touched the target since).
    let entity_read = harness.call_tool("memstead_entity", json!({ "id": rename_id }));
    let entity_text = assert_success_envelope(&entity_read);
    // Extract `_hash` from the markdown frontmatter — wire-shape
    // helper isn't worth threading; a substring sniff is enough.
    let pre_hash = entity_text
        .lines()
        .find_map(|l| l.strip_prefix("_hash: "))
        .map(|s| s.trim_matches('"').to_string())
        .expect("entity text must carry _hash");

    // Step 2: capture cursor SHA by recording the most recent
    // create's write_id — that's the workspace head right after
    // the last seed entity landed, so it's the boundary between
    // "pre-window" and "in-window" commits. The agent contract
    // is to keep `write_id` from every mutation response and pass
    // it back as `since` for the next poll.
    let last_seed_create = harness.call_tool("memstead_entity", json!({ "id": other_b }));
    let _ = assert_success_envelope(&last_seed_create);
    // Use memstead_changes_since with empty-tree to find the latest
    // commit's SHA at the current HEAD — the response carries `head`.
    let cursor_capture = harness.call_tool(
        "memstead_changes_since",
        json!({
            "mem": "demo",
            "since": "4b825dc642cb6eb9a060e54bf8d69288fbee4904",
        }),
    );
    let _ = assert_success_envelope(&cursor_capture);
    let head_sha = cursor_capture
        .get("structuredContent")
        .and_then(|c| c.get("head"))
        .and_then(Value::as_str)
        .expect("changes_since must echo head for cursor capture")
        .to_string();

    // Step 3: inside the polling window — touch unrelated entities
    // (so the diff has Update events) and rename the target.
    let entity_a_read = harness.call_tool("memstead_entity", json!({ "id": other_a }));
    let a_text = assert_success_envelope(&entity_a_read);
    let other_a_hash = a_text
        .lines()
        .find_map(|l| l.strip_prefix("_hash: "))
        .map(|s| s.trim_matches('"').to_string())
        .expect("entity_a missing _hash");
    let update_a = harness.call_tool(
        "memstead_update",
        json!({
            "id": other_a,
            "expected_hash": other_a_hash,
            "sections": {
                "identity": "Some adjacent content overlapping with the rename target.",
            },
        }),
    );
    let _ = assert_success_envelope(&update_a);

    // Now rename the target.
    let renamed = harness.call_tool(
        "memstead_rename",
        json!({
            "id": rename_id,
            "new_title": "Whitespace Memo Renamed",
            "expected_hash": pre_hash,
        }),
    );
    let renamed_body = renamed
        .get("structuredContent")
        .expect("rename response missing body");
    let new_id = renamed_body
        .get("new_id")
        .and_then(Value::as_str)
        .expect("rename response missing new_id")
        .to_string();

    // Step 4: changes_since from the captured cursor.
    let feed = harness.call_tool(
        "memstead_changes_since",
        json!({ "mem": "demo", "since": head_sha }),
    );
    let _ = assert_success_envelope(&feed);
    let body = feed
        .get("structuredContent")
        .expect("changes_since missing structuredContent");
    let changes = body
        .get("changes")
        .and_then(Value::as_array)
        .expect("changes_since missing changes[]");

    // Exactly one Renamed event with the right pair. Other actions
    // (`updated` on adjacents) may also surface — the pin is "no
    // false-positive renames coming from gix-similarity scoring".
    let renames: Vec<&Value> = changes
        .iter()
        .filter(|ev| ev.get("action").and_then(Value::as_str) == Some("renamed"))
        .collect();
    assert_eq!(
        renames.len(),
        1,
        "wide-window changes_since must surface exactly one renamed event; \
         got {}. changes={:#?}",
        renames.len(),
        changes,
    );
    let only_rename = renames[0];
    assert_eq!(
        only_rename.get("from_id").and_then(Value::as_str),
        Some(rename_id.as_str()),
        "renamed.from_id drifted: {only_rename}",
    );
    assert_eq!(
        only_rename.get("to_id").and_then(Value::as_str),
        Some(new_id.as_str()),
        "renamed.to_id drifted: {only_rename}",
    );

    // Unrelated entities must NOT surface as `renamed` (the
    // class of false-positive). Their action should be `updated`
    // (other_a was updated, other_b was untouched and so doesn't
    // appear at all).
    for ev in changes {
        let action = ev.get("action").and_then(Value::as_str).unwrap_or_default();
        if action == "renamed" {
            continue;
        }
        let id = ev.get("id").and_then(Value::as_str).unwrap_or_default();
        let from_id = ev
            .get("from_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let to_id = ev.get("to_id").and_then(Value::as_str).unwrap_or_default();
        assert_ne!(id, other_b.as_str(), "other_b mispaired: {ev}");
        assert_ne!(from_id, other_b.as_str(), "other_b as rename source: {ev}");
        assert_ne!(to_id, other_b.as_str(), "other_b as rename target: {ev}");
    }
}

/// `include_notes: false` strips notes + memstead_ref from the
/// wire response even though the engine populates them
/// unconditionally — the parameter is renderer-side filtering, not
/// an engine-side trigger.
#[test]
fn full_memstead_changes_since_include_notes_false_strips_notes_and_memstead_ref() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let _ = create_and_get_id_hash(&mut harness, "Noteless");

    let empty_tree = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
    let result = harness.call_tool(
        "memstead_changes_since",
        json!({ "mem": "demo", "since": empty_tree, "include_notes": false }),
    );
    let _ = assert_success_envelope(&result);
    let body = result
        .get("structuredContent")
        .expect("structuredContent missing");
    assert!(
        body.get("notes").is_none(),
        "include_notes: false must strip notes[] from the wire: {body}",
    );
    assert!(
        body.get("memstead_ref").is_none(),
        "include_notes: false must strip memstead_ref from the wire: {body}",
    );
}

/// `memstead_entity` ships
/// rendered markdown on the text channel and the structured
/// envelope on `structured_content`. With an empty structured
/// channel, agents wanting `_hash`, sections, or
/// relations would parse the text-channel markdown by string-scraping.
#[test]
fn full_memstead_entity_returns_structured_envelope_alongside_markdown() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (id, hash) = create_and_get_id_hash(&mut harness, "Structured Subject");

    let result = harness.call_tool("memstead_entity", json!({ "id": id }));
    let _ = assert_success_envelope(&result);

    // Text channel: rendered markdown — preserved for terminal /
    // prose consumers.
    let text = result
        .get("content")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)
        .expect("entity response missing text-channel markdown");
    assert!(
        text.contains("# Structured Subject"),
        "text channel must carry rendered markdown: {text}",
    );

    // Structured channel: typed envelope — agents branch on fields
    // without parsing the text channel.
    let body = result
        .get("structuredContent")
        .expect("memstead_entity must populate structured_content");
    assert_eq!(
        body.get("_hash").and_then(Value::as_str),
        Some(hash.as_str()),
        "structured._hash must match the create response's content_hash: {body}",
    );
    assert_eq!(body.get("id").and_then(Value::as_str), Some(id.as_str()),);
    assert_eq!(body.get("mem").and_then(Value::as_str), Some("demo"),);
    assert_eq!(
        body.get("entity_type").and_then(Value::as_str),
        Some("spec"),
        "structured.entity_type drifted: {body}",
    );
    assert!(
        body.get("type").is_none(),
        "the retired `type` wire key must not survive on the entity envelope: {body}",
    );
    assert!(
        body.get("sections").and_then(Value::as_object).is_some(),
        "structured.sections must be a JSON object: {body}",
    );
    assert!(
        body.get("relationships")
            .and_then(Value::as_array)
            .is_some(),
        "structured.relationships must be a JSON array: {body}",
    );
    assert!(
        body.get("_tokens").and_then(Value::as_u64).is_some(),
        "structured._tokens must be a non-negative integer: {body}",
    );
}

/// `memstead_search` ships
/// rendered markdown on the text channel and the structured
/// `SearchResultEnvelope` on `structured_content`. Without it,
/// agents would have to parse the markdown prose to recover scores,
/// score breakdowns, or facet counts.
#[test]
fn full_memstead_search_returns_structured_envelope_alongside_markdown() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let _ = create_and_get_id_hash(&mut harness, "Authorization Flow");
    let _ = create_and_get_id_hash(&mut harness, "Anchor Memo");

    let result = harness.call_tool("memstead_search", json!({ "query": { "any": ["Anchor"] } }));
    let _ = assert_success_envelope(&result);

    // Text channel — rendered markdown (rendered prose with scores,
    // headings, etc.).
    let text = result
        .get("content")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)
        .expect("search response missing text-channel markdown");
    assert!(
        text.contains("_total:"),
        "text channel must carry rendered markdown frontmatter: {text}",
    );

    // Structured channel — _-prefixed counters at the top level,
    // hits[] with the per-hit shape (score and friends).
    let body = result
        .get("structuredContent")
        .expect("memstead_search must populate structured_content");
    assert!(
        body.get("_total").and_then(Value::as_u64).is_some(),
        "structured._total must be present: {body}",
    );
    assert!(
        body.get("_returned").and_then(Value::as_u64).is_some(),
        "structured._returned must be present: {body}",
    );
    assert!(
        body.get("_offset").and_then(Value::as_u64).is_some(),
        "structured._offset must be present: {body}",
    );
    assert!(
        body.get("_total_tokens").and_then(Value::as_u64).is_some(),
        "structured._total_tokens must be present: {body}",
    );
    let hits = body
        .get("hits")
        .and_then(Value::as_array)
        .expect("structured.hits must be an array");
    assert!(!hits.is_empty(), "expected ≥1 hit: {body}");
    let hit = &hits[0];
    assert!(
        hit.get("id").and_then(Value::as_str).is_some(),
        "hit.id missing: {hit}",
    );
    assert!(
        hit.get("score").and_then(Value::as_f64).is_some(),
        "hit.score must be a float (no precision loss vs engine f32): {hit}",
    );
}

/// `relationships` carry typed shape — `rel_type`, `target`,
/// `source: explicit`, plus optional `description` per posture.
#[test]
fn full_memstead_entity_structured_relationships_carry_typed_shape() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (from, _) = create_and_get_id_hash(&mut harness, "Rel Source");
    let (to, _) = create_and_get_id_hash(&mut harness, "Rel Target");
    let _ = harness.call_tool(
        "memstead_relate",
        json!({ "relations": [{ "from": from, "to": to, "rel_type": "PART_OF" }] }),
    );

    let result = harness.call_tool("memstead_entity", json!({ "id": from }));
    let body = result
        .get("structuredContent")
        .expect("missing structured_content");
    let relationships = body
        .get("relationships")
        .and_then(Value::as_array)
        .expect("structured.relationships must be an array");
    assert!(
        !relationships.is_empty(),
        "expected ≥1 relationship after relate: {body}",
    );
    let rel = &relationships[0];
    assert_eq!(rel.get("rel_type").and_then(Value::as_str), Some("PART_OF"),);
    assert_eq!(rel.get("target").and_then(Value::as_str), Some(to.as_str()),);
    assert_eq!(
        rel.get("source").and_then(Value::as_str),
        Some("explicit"),
        "structured.relationships[].source pinned to `explicit`: {rel}",
    );
}

/// `include_notes: true` carries the per-commit feed. The
/// rename note must surface alongside the renamed change event,
/// proving the engine populates both from the same walk.
#[test]
fn full_memstead_changes_since_include_notes_true_carries_notes_and_rename_note() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (id, hash) = create_and_get_id_hash(&mut harness, "Renaming Subject");
    let renamed = harness.call_tool(
        "memstead_rename",
        json!({
            "id": id,
            "new_title": "After Rename",
            "expected_hash": hash,
        }),
    );
    let _ = assert_success_envelope(&renamed);

    let empty_tree = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
    let feed = harness.call_tool(
        "memstead_changes_since",
        json!({ "mem": "demo", "since": empty_tree, "include_notes": true }),
    );
    let _ = assert_success_envelope(&feed);
    let body = feed
        .get("structuredContent")
        .expect("structuredContent missing");
    let notes = body
        .get("notes")
        .and_then(Value::as_array)
        .expect("include_notes: true must surface notes[]");
    assert!(
        notes
            .iter()
            .any(|n| { n.get("tool_verb").and_then(Value::as_str) == Some("rename") }),
        "rename note missing from notes[]: {body}",
    );
}

// ---------------------------------------------------------------------------
// Stub-family pins — auto-stub create + STUB_NOT_UPDATABLE / STUB_NOT_RENAMABLE
// ---------------------------------------------------------------------------
//
// Stubs are entities present in the store but with no body/type — they
// surface when `memstead_relate` targets an absent id (auto-stub) or when
// a delete demotes an entity with read-only referrers. The typed-stub
// error variants (`STUB_NOT_UPDATABLE`, `STUB_NOT_RENAMABLE`,
// `STUB_CANNOT_RELATE`) tell the agent to promote the stub via
// `memstead_create` before mutating. The auto-stub side rides a
// `AUTO_STUB_CREATED` warning on the relate response.

/// Full pin: same multi-step flow.
#[test]
fn full_auto_stub_then_update_emits_typed_envelope() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (source, _) = create_and_get_id_hash(&mut harness, "Source");
    let stub_id = "demo--ghost";

    let relate = harness.call_tool(
        "memstead_relate",
        json!({ "relations": [{ "from": source, "to": stub_id, "rel_type": "USES" }] }),
    );
    let _ = assert_success_envelope(&relate);
    let body = relate
        .get("structuredContent")
        .expect("structuredContent missing on relate");
    let warnings = body
        .get("warnings")
        .and_then(Value::as_array)
        .expect("relate-to-absent-target must carry warnings[]");
    let codes: Vec<&str> = warnings
        .iter()
        .filter_map(|w| w.get("code").and_then(Value::as_str))
        .collect();
    assert!(
        codes.contains(&"AUTO_STUB_CREATED"),
        "expected AUTO_STUB_CREATED warning, got codes={codes:?}: {body}"
    );

    let update = harness.call_tool(
        "memstead_update",
        json!({
            "id": stub_id,
            "expected_hash": "",
            "sections": { "identity": "promotion-attempt" },
        }),
    );
    let is_error = update
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    assert!(is_error, "expected isError on stub update: {update}");
    let structured = update
        .get("structuredContent")
        .expect("structuredContent missing");
    assert_eq!(
        structured.get("code").and_then(Value::as_str),
        Some("STUB_NOT_UPDATABLE"),
        "code drifted: {structured}"
    );
}

/// Full pin: same.
#[test]
fn full_rename_stub_emits_typed_envelope() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (source, _) = create_and_get_id_hash(&mut harness, "Source");
    let stub_id = "demo--ghost";

    let _ = harness.call_tool(
        "memstead_relate",
        json!({ "relations": [{ "from": source, "to": stub_id, "rel_type": "USES" }] }),
    );

    let rename = harness.call_tool(
        "memstead_rename",
        json!({ "id": stub_id, "new_title": "Promoted", "expected_hash": "" }),
    );
    let is_error = rename
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    assert!(is_error, "expected isError on stub rename: {rename}");
    let structured = rename
        .get("structuredContent")
        .expect("structuredContent missing");
    assert_eq!(
        structured.get("code").and_then(Value::as_str),
        Some("STUB_NOT_RENAMABLE"),
        "code drifted: {structured}"
    );
}

// ---------------------------------------------------------------------------
// `memstead_relate` STUB_CANNOT_RELATE — relate FROM an auto-stub source
// ---------------------------------------------------------------------------
//
// Stubs have no entity_type and cannot author edges. Bootstrap: relate
// to an absent target → engine auto-stubs that target. Then try to
// relate FROM the stub → STUB_CANNOT_RELATE. The agent's recovery is
// `memstead_create` to promote the stub.

/// Full pin.
#[test]
fn full_relate_from_stub_emits_typed_envelope() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (source, _) = create_and_get_id_hash(&mut harness, "Real");
    let stub_id = "demo--ghost";

    let _ = harness.call_tool(
        "memstead_relate",
        json!({ "relations": [{ "from": source, "to": stub_id, "rel_type": "USES" }] }),
    );

    let result = harness.call_tool(
        "memstead_relate",
        json!({ "relations": [{ "from": stub_id, "to": source, "rel_type": "USES" }] }),
    );
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    assert!(is_error, "expected isError on relate-from-stub: {result}");
    let structured = result
        .get("structuredContent")
        .expect("structuredContent missing");
    assert_eq!(
        structured.get("code").and_then(Value::as_str),
        Some("STUB_CANNOT_RELATE"),
        "code drifted: {structured}"
    );
}

// ---------------------------------------------------------------------------
// Full-only mem-lifecycle pin — `memstead_mem_create` success
// ---------------------------------------------------------------------------

/// Full pin: with a permissive `[[mem_management.create]]` rule in
/// `workspace.toml`, `memstead_mem_create` succeeds and registers a new
/// mem. Response shape carries the new mem's identity so the agent
/// can chain follow-up mutations.
#[test]
fn full_memstead_mem_create_returns_typed_success_envelope() {
    // The mem-management matcher tests the candidate against the
    // pattern. The candidate is the mem NAME (not the location
    // path) so a wildcard pattern admits any name. The location lives
    // on disk at the operator's discretion.
    const WORKSPACE_TOML_WITH_CREATE_RULE: &str = "\
format = \"memstead-git-branch-2\"\n\
\n\
[persistence_adapter]\n\
name = \"file-two-layer\"\n\
\n\
[[mem_management.create]]\n\
pattern = \"*\"\n\
schemas = [\"default@1.0.0\"]\n\
";

    let tmp = TempDir::new().unwrap();
    seed_full_workspace_with_toml(
        tmp.path(),
        &[("demo", "default@1.0.0")],
        WORKSPACE_TOML_WITH_CREATE_RULE,
    );

    let mut harness = WireHarness::start(tmp.path());
    let result = harness.call_tool(
        "memstead_mem_create",
        json!({
            "name": "fresh",
            "location": "mems/fresh",
            "schema": "default@1.0.0",
        }),
    );
    let _ = assert_success_envelope(&result);
    let body = result
        .get("structuredContent")
        .expect("structuredContent missing on mem_create success");
    // The exact response field set is engine-derived; the pin
    // checks the bare minimum: the new mem's name is echoed back so
    // the agent can chain follow-up mutations against it.
    assert!(
        body.get("name").is_some() || body.get("mem").is_some(),
        "mem_create response missing name/mem: {body}"
    );
}

/// Full pin: with permissive `[[mem_management.create]]` and `.delete]]`
/// rules, `memstead_mem_delete` against an existing mem returns a success
/// envelope. The pin checks the success flag and presence of
/// `structured_content` — exact response fields are engine-derived.
#[test]
fn full_memstead_mem_delete_returns_typed_success_envelope() {
    const WORKSPACE_TOML_WITH_LIFECYCLE_RULES: &str = "\
format = \"memstead-git-branch-2\"\n\
\n\
[persistence_adapter]\n\
name = \"file-two-layer\"\n\
\n\
[[mem_management.create]]\n\
pattern = \"*\"\n\
schemas = [\"default@1.0.0\"]\n\
\n\
[[mem_management.delete]]\n\
pattern = \"*\"\n\
";

    let tmp = TempDir::new().unwrap();
    seed_full_workspace_with_toml(
        tmp.path(),
        &[("demo", "default@1.0.0")],
        WORKSPACE_TOML_WITH_LIFECYCLE_RULES,
    );

    let mut harness = WireHarness::start(tmp.path());

    // Create a fresh mem first so we have something to delete that
    // is not the seeded `demo` (which has a real git-branch ref).
    let create = harness.call_tool(
        "memstead_mem_create",
        json!({
            "name": "ephemeral",
            "location": "mems/ephemeral",
            "schema": "default@1.0.0",
        }),
    );
    let _ = assert_success_envelope(&create);

    // Now delete it. The MCP wrapper hardcodes `delete_files: true`,
    // so this is always destructive.
    let del = harness.call_tool("memstead_mem_delete", json!({ "name": "ephemeral" }));
    let _ = assert_success_envelope(&del);
    assert!(
        del.get("structuredContent").is_some(),
        "mem_delete response missing structuredContent: {del}"
    );
}

/// MCP parity for the CLI
/// regression test. `memstead_mem_delete` (always destructive) scrubs the
/// deleted mem's dangling `[cross_mem_links]` grant but PRESERVES
/// the exact-name `[[mem_management.create]]` /
/// `[[mem_management.delete]]` allowlist rules — they are
/// forward-looking permissions for the name. So a follow-up
/// `memstead_mem_create` of the same name succeeds without re-granting.
/// The cross-link grant points OUT of the deleted mem
/// (`ephemeral → demo`) so the delete's own `MEM_REFERENCED_BY_POLICY`
/// gate (which fires only when another mem grants the target) stays
/// clear.
#[test]
fn full_mem_delete_preserves_allowlist_rules_so_recreate_succeeds() {
    const WORKSPACE_TOML: &str = "\
format = \"memstead-git-branch-2\"\n\
\n\
[persistence_adapter]\n\
name = \"file-two-layer\"\n\
\n\
[cross_mem_links]\n\
ephemeral = [\"demo\"]\n\
\n\
[[mem_management.create]]\n\
pattern = \"ephemeral\"\n\
schemas = [\"default@1.0.0\"]\n\
\n\
[[mem_management.delete]]\n\
pattern = \"ephemeral\"\n\
";

    let tmp = TempDir::new().unwrap();
    seed_full_workspace_with_toml(tmp.path(), &[("demo", "default@1.0.0")], WORKSPACE_TOML);

    let mut harness = WireHarness::start(tmp.path());

    // Create `ephemeral` — admitted by the exact-name create rule.
    let create = harness.call_tool(
        "memstead_mem_create",
        json!({
            "name": "ephemeral",
            "location": "mems/ephemeral",
            "schema": "default@1.0.0",
        }),
    );
    let _ = assert_success_envelope(&create);

    // Destructive delete — admitted by the exact-name delete rule.
    let del = harness.call_tool("memstead_mem_delete", json!({ "name": "ephemeral" }));
    let _ = assert_success_envelope(&del);

    // The exact-name create + delete allowlist rules survive the delete.
    let after =
        std::fs::read_to_string(tmp.path().join(".memstead").join("workspace.toml")).unwrap();
    assert_eq!(
        after.matches("pattern = \"ephemeral\"").count(),
        2,
        "delete must preserve the create+delete allowlist rules; got:\n{after}",
    );
    // The deleted mem's own dangling cross-link grant is scrubbed.
    assert!(
        !after.contains("ephemeral = [\"demo\"]"),
        "delete must scrub the deleted mem's dangling cross-link grant; got:\n{after}",
    );

    // Re-create the same name — succeeds with no fresh allow-create.
    let recreate = harness.call_tool(
        "memstead_mem_create",
        json!({
            "name": "ephemeral",
            "location": "mems/ephemeral",
            "schema": "default@1.0.0",
        }),
    );
    let _ = assert_success_envelope(&recreate);
}

/// `memstead-mcp --operator-mode` plumbs the bypass through
/// the MCP boundary. With zero `[[mem_management.create]]` /
/// `[[mem_management.delete]]` rules, an operator-mode server can
/// still `memstead_mem_create` and `memstead_mem_delete` a fresh mem;
/// a server booted without the flag against the same workspace
/// returns `MEM_PATH_NOT_ALLOWED` reason=`no_allowlist_configured`.
#[test]
fn full_operator_mode_bypasses_empty_allowlist_via_mcp() {
    // Workspace.toml carries no `[mem_management]` section at all —
    // every agent-mode lifecycle call rejects with the
    // `no_allowlist_configured` envelope. Operator-mode admits the
    // call regardless.
    const WORKSPACE_TOML_NO_RULES: &str = "\
format = \"memstead-git-branch-2\"\n\
\n\
[persistence_adapter]\n\
name = \"file-two-layer\"\n\
";

    let tmp = TempDir::new().unwrap();
    seed_full_workspace_with_toml(
        tmp.path(),
        &[("demo", "default@1.0.0")],
        WORKSPACE_TOML_NO_RULES,
    );

    // Agent-mode: rejected.
    {
        let mut harness = WireHarness::start(tmp.path());
        let agent_attempt = harness.call_tool(
            "memstead_mem_create",
            json!({
                "name": "fresh",
                "location": "mems/fresh",
                "schema": "default@1.0.0",
            }),
        );
        let is_error = agent_attempt
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        assert!(
            is_error,
            "agent-mode create against empty allowlist must error: {agent_attempt}"
        );
        let structured = agent_attempt
            .get("structuredContent")
            .expect("structuredContent missing on agent-mode envelope");
        assert_eq!(
            structured.get("code").and_then(Value::as_str),
            Some("MEM_PATH_NOT_ALLOWED"),
            "agent-mode rejection must carry MEM_PATH_NOT_ALLOWED: {structured}"
        );
        assert_eq!(
            structured
                .get("details")
                .and_then(|d| d.get("reason"))
                .and_then(Value::as_str),
            Some("no_allowlist_configured"),
            "details.reason drifted: {structured}"
        );
    }

    // Operator-mode: same call succeeds.
    {
        let mut harness = WireHarness::start_with_args(tmp.path(), &["--operator-mode"]);
        let create = harness.call_tool(
            "memstead_mem_create",
            json!({
                "name": "fresh",
                "location": "mems/fresh",
                "schema": "default@1.0.0",
            }),
        );
        let _ = assert_success_envelope(&create);

        // And the matching delete also succeeds — both gates are bypassed.
        let del = harness.call_tool("memstead_mem_delete", json!({ "name": "fresh" }));
        let _ = assert_success_envelope(&del);
    }
}

/// `memstead_overview` surfaces the operator-mode posture so
/// anyone reading the engine's output can confirm the bypass is in
/// force. The disclosure lives under `## Lifecycle Namespaces`, where
/// the allowlist policy itself is rendered — colocating the policy
/// and its bypass posture keeps the surface coherent.
#[test]
fn full_memstead_overview_surfaces_operator_mode_bypass() {
    const WORKSPACE_TOML: &str = "\
format = \"memstead-git-branch-2\"\n\
\n\
[persistence_adapter]\n\
name = \"file-two-layer\"\n\
";

    let tmp = TempDir::new().unwrap();
    seed_full_workspace_with_toml(tmp.path(), &[("demo", "default@1.0.0")], WORKSPACE_TOML);

    // Agent-mode overview omits the bypass disclosure.
    {
        let mut harness = WireHarness::start(tmp.path());
        let overview = harness.call_tool("memstead_overview", json!({}));
        let text = assert_success_envelope(&overview);
        assert!(
            !text.contains("--operator-mode"),
            "agent-mode overview must NOT mention operator-mode: {text}"
        );
    }

    // Operator-mode overview names the bypass and the gates it
    // shorts.
    {
        let mut harness = WireHarness::start_with_args(tmp.path(), &["--operator-mode"]);
        let overview = harness.call_tool("memstead_overview", json!({}));
        let text = assert_success_envelope(&overview);
        assert!(
            text.contains("--operator-mode"),
            "operator-mode overview must mention the flag: {text}"
        );
        assert!(
            text.contains("MEM_REFERENCED_BY_POLICY"),
            "operator-mode overview must name the bypassed safeguard: {text}"
        );
    }
}

/// the pinned shape: `memstead_mem_create` against a mem-repo workspace
/// produces a `mounts.json` whose new git-branch entry carries the
/// fully-qualified `refs/heads/<leaf>` form for the `branch` field.
/// Pre-fix the writer already produced the long form; this pin guards
/// against a regression that re-introduces the short-form drift the
/// older committed `mounts.json` files used to carry (and which made
/// every fresh-workspace rebuild produce noise-only diffs against the
/// legacy shape).
#[test]
fn full_memstead_mem_create_writes_refs_heads_branch_in_mounts_json() {
    const WORKSPACE_TOML_WITH_CREATE_RULE: &str = "\
format = \"memstead-git-branch-2\"\n\
\n\
[persistence_adapter]\n\
name = \"file-two-layer\"\n\
\n\
[[mem_management.create]]\n\
pattern = \"*\"\n\
schemas = [\"default@1.0.0\"]\n\
\n\
[[mem_management.create]]\n\
pattern = \"namespace/*\"\n\
schemas = [\"default@1.0.0\"]\n\
";

    let tmp = TempDir::new().unwrap();
    seed_full_workspace_with_toml(
        tmp.path(),
        &[("demo", "default@1.0.0")],
        WORKSPACE_TOML_WITH_CREATE_RULE,
    );

    let mut harness = WireHarness::start(tmp.path());

    // Flat-layout create — branch_leaf is the bare name.
    let flat = harness.call_tool(
        "memstead_mem_create",
        json!({
            "name": "fresh",
            "location": "mems/fresh",
            "schema": "default@1.0.0",
        }),
    );
    let _ = assert_success_envelope(&flat);

    // Hierarchical paths are first-class. `name = "namespace/scoped"`
    // IS the full identifier — there is no separate `path` wire field.
    let hier = harness.call_tool(
        "memstead_mem_create",
        json!({
            "name": "namespace/scoped",
            "location": "mems/scoped",
            "schema": "default@1.0.0",
        }),
    );
    let _ = assert_success_envelope(&hier);

    let mounts_json_path = tmp
        .path()
        .join(".memstead")
        .join("state")
        .join("mounts.json");
    let on_disk = std::fs::read_to_string(&mounts_json_path)
        .expect("mounts.json must exist after mem_create");
    assert!(
        on_disk.contains("\"branch\": \"refs/heads/fresh\""),
        "flat-layout mem must persist refs/heads/<name>, got: {on_disk}"
    );
    assert!(
        on_disk.contains("\"branch\": \"refs/heads/namespace/scoped\""),
        "hierarchical mem must persist refs/heads/<full-name>, got: {on_disk}"
    );
    // `mounts.json` carries the full hierarchical name as the mem
    // identifier (not the bare leaf).
    assert!(
        on_disk.contains("\"mem\": \"namespace/scoped\""),
        "hierarchical mem identity is the full path in mounts.json, got: {on_disk}"
    );
}

// ---------------------------------------------------------------------------
// Typed envelope coverage for description-posture + wikilink-without-
// relation errors. Both used to fall through to the wildcard
// `_ => INTERNAL` arm in `engine_err_unified`; the match is now
// exhaustive, and these reproducers pin the typed wire shape.
// ---------------------------------------------------------------------------

/// `memstead_relate` on a rel-type whose schema declares
/// `per_edge_description: forbidden` (REFERENCES in default@1.0.0) with a
/// description ships `code: DESCRIPTION_NOT_PERMITTED` + structured
/// `details.{rel_type,from_id,to_id}` — not a bare `INTERNAL`.
#[test]
fn full_memstead_relate_with_forbidden_description_emits_typed_envelope() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (from, _) = create_and_get_id_hash(&mut harness, "Forbid Source");
    let (to, _) = create_and_get_id_hash(&mut harness, "Forbid Target");

    let result = harness.call_tool(
        "memstead_relate",
        json!({ "relations": [{ "from": from,
            "to": to,
            "rel_type": "REFERENCES",
            "description": "should be refused" }] }),
    );
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    assert!(
        is_error,
        "expected isError=true on description-forbidden relate: {result}",
    );
    let structured = result
        .get("structuredContent")
        .expect("structuredContent missing on description-forbidden relate");
    assert_eq!(
        structured.get("code").and_then(Value::as_str),
        Some("DESCRIPTION_NOT_PERMITTED"),
        "wire code regressed to non-typed: {structured}",
    );
    let details = structured
        .get("details")
        .expect("DESCRIPTION_NOT_PERMITTED must carry details");
    assert_eq!(
        details.get("rel_type").and_then(Value::as_str),
        Some("REFERENCES"),
        "details.rel_type drifted: {details}",
    );
    assert_eq!(
        details.get("from_id").and_then(Value::as_str),
        Some(from.as_str()),
        "details.from_id drifted: {details}",
    );
    assert_eq!(
        details.get("to_id").and_then(Value::as_str),
        Some(to.as_str()),
        "details.to_id drifted: {details}",
    );
}

/// `memstead_update` that introduces a body wiki-link without a backing relation
/// ships `code: WIKILINK_WITHOUT_RELATION` + structured `details.{from_id,
/// missing[]}` listing each unbacked link's `section_key` and `target_id`.
/// A bare `INTERNAL` here would train agents to treat the
/// recoverable input error as an engine bug.
#[test]
fn full_memstead_update_body_wikilink_auto_synthesises_alias_relation() {
    // Under the default schema's `alias_target_rel_type: REFERENCES`
    // pointer, a body wiki-link no longer trips `WIKILINK_WITHOUT_RELATION`:
    // the alias-synthesis pass emits the REFERENCES relation first,
    // the mutation succeeds, and the relation is observable on the
    // entity afterward. Schemas without the pointer continue to surface
    // the typed `WIKILINK_WITHOUT_RELATION` envelope — that path is
    // covered by a fixture-schema test in the engine crate.
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (source, source_hash) = create_and_get_id_hash(&mut harness, "WikiSource");
    let (target, _) = create_and_get_id_hash(&mut harness, "WikiTarget");

    let result = harness.call_tool(
        "memstead_update",
        json!({
            "id": source,
            "expected_hash": source_hash,
            "sections": {
                "identity": format!("see [[{target}]] for context"),
            },
        }),
    );
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    assert!(
        !is_error,
        "alias-synthesis must satisfy the validator and let the body land: {result}",
    );

    // The entity now carries the auto-emitted REFERENCES relation.
    let entity = harness.call_tool("memstead_entity", json!({ "id": source }));
    let relationships = entity
        .get("structuredContent")
        .and_then(|sc| sc.get("relationships"))
        .and_then(Value::as_array)
        .expect("relationships[] missing from structured envelope");
    let has_ref = relationships.iter().any(|r| {
        r.get("rel_type").and_then(Value::as_str) == Some("REFERENCES")
            && r.get("target").and_then(Value::as_str) == Some(target.as_str())
    });
    assert!(
        has_ref,
        "REFERENCES → target must surface in relationships[]; got {relationships:?}",
    );
}

// ---------------------------------------------------------------------------
// Friction ledger — the dual-surface fixture.
// ---------------------------------------------------------------------------

/// One fixture drives both surfaces: a refused MCP call (through the
/// REAL dispatch seam — the spawned binary's `call_tool`) and a
/// refused CLI call each append one ledger entry (values from closed
/// engine-defined vocabularies only — the module's privacy rule);
/// successful calls on both surfaces append nothing; the wire-served
/// `include: ["friction"]` axis reports the combined counts.
///
/// The CLI binary is resolved from the mcp binary's target directory —
/// both are built by the canonical workspace test surface
/// (`run-tests.sh`, workspace-wide nextest).
#[test]
fn friction_ledger_records_both_surfaces_and_serves_the_axis() {
    let tmp = TempDir::new().unwrap();
    seed_empty_workspace(tmp.path());
    let ledger_path = tmp
        .path()
        .join(".memstead")
        .join("state")
        .join("friction")
        .join("refusals.jsonl");
    let entries = |path: &Path| -> Vec<Value> {
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).expect("every ledger line parses"))
            .collect()
    };

    let cli_bin = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    assert!(
        cli_bin.exists(),
        "memstead CLI binary not built — run the workspace test surface (run-tests.sh)"
    );

    // Refused MCP call through the real wire: unknown mem.
    let mut harness = WireHarness::start(tmp.path());
    let refused = harness.call_tool(
        "memstead_entity",
        json!({ "id": "ghost--entity", "sections": [] }),
    );
    assert_eq!(refused["isError"], true, "{refused}");
    let after_mcp = entries(&ledger_path);
    assert_eq!(after_mcp.len(), 1, "one entry per refused MCP call");
    assert_eq!(after_mcp[0]["surface"], "mcp");
    assert_eq!(after_mcp[0]["verb"], "memstead_entity");
    assert_eq!(
        after_mcp[0]["code"], refused["structuredContent"]["code"],
        "ledger code matches the served refusal"
    );
    assert!(after_mcp[0]["ts"].as_u64().unwrap() > 0);

    // Refused CLI call against the SAME workspace/ledger.
    let out = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .args(["--json", "entity", "ghost--entity"])
        .output()
        .expect("run memstead CLI");
    assert!(!out.status.success(), "CLI fixture call must refuse");
    let after_cli = entries(&ledger_path);
    assert_eq!(after_cli.len(), 2, "one entry per refused CLI call");
    assert_eq!(after_cli[1]["surface"], "cli");
    assert_eq!(after_cli[1]["verb"], "entity");

    // Successful calls on both surfaces append nothing.
    let ok = harness.call_tool("memstead_health", json!({}));
    assert!(ok["isError"] != true, "{ok}");
    let ok_cli = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .args(["--json", "health"])
        .output()
        .expect("run memstead CLI");
    assert!(ok_cli.status.success());
    assert_eq!(
        entries(&ledger_path).len(),
        2,
        "successful calls append nothing"
    );

    // The wire-served include axis reports the combined counts.
    let served = harness.call_tool("memstead_health", json!({ "include": ["friction"] }));
    assert!(served["isError"] != true, "{served}");
    let axis = &served["structuredContent"]["friction"];
    assert_eq!(axis["total"], 2, "{served}");
    assert_eq!(axis["by_verb"]["mcp:memstead_entity"], 1);
    assert_eq!(axis["by_verb"]["cli:entity"], 1);
    assert_eq!(axis["recent_24h"]["total"], 2);
}

// ---------------------------------------------------------------------------
// Negative findings — the fourth ingest type.
// ---------------------------------------------------------------------------

/// ingest@0.5.0's `negative_finding`: a conformant entity writes via
/// MCP and via the CLI against the same process mem; malformed
/// variants refuse with the standard typed conformance errors; and
/// the type's leaf declaration keeps edge-less findings out of the
/// orphan axis (they surface as a leaf population instead).
#[test]
fn negative_finding_writes_on_both_surfaces_and_is_leaf_exempt() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("proc", "ingest@0.5.0")]);
    let mut harness = WireHarness::start(tmp.path());

    // Legal via MCP: all three required sections.
    let ok = harness.call_tool(
        "memstead_create",
        json!({
            "title": "No rollback runbook in the source tree",
            "entity_type": "negative_finding",
            "mem": "proc",
            "sections": {
                "sought": "A rollback runbook for failed deploys.",
                "search_path": "Full read of docs/ops; grep for rollback and revert across docs/.",
                "finding": "Nothing — deploys are documented forward-only."
            }
        }),
    );
    assert!(
        ok["isError"] != true,
        "legal negative_finding must land: {ok}"
    );
    assert_eq!(
        ok["structuredContent"]["id"], "proc--no-rollback-runbook-in-the-source-tree",
        "{ok}"
    );

    // Illegal via MCP: missing required sections → typed refusal.
    let missing = harness.call_tool(
        "memstead_create",
        json!({
            "title": "Half a finding",
            "entity_type": "negative_finding",
            "mem": "proc",
            "sections": { "sought": "Something." }
        }),
    );
    assert_eq!(missing["isError"], true, "{missing}");
    assert_eq!(
        missing["structuredContent"]["code"], "MISSING_REQUIRED_SECTION",
        "{missing}"
    );

    // CLI against the SAME workspace: legal write.
    let cli_bin = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    assert!(cli_bin.exists(), "memstead CLI binary not built");
    let out = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .args([
            "--json",
            "create",
            "--mem",
            "proc",
            "--title",
            "No SLA stated for the batch queue",
            "--type",
            "negative_finding",
            "--section",
            "sought=A latency or delivery SLA for the batch queue.",
            "--section",
            "search_path=Skim of the queue chapter; grep for SLA and latency across docs/.",
            "--section",
            "finding=Nothing — the queue is documented without service guarantees.",
        ])
        .output()
        .expect("run memstead CLI");
    assert!(
        out.status.success(),
        "legal CLI negative_finding must land: {}",
        String::from_utf8_lossy(&out.stdout)
    );

    // CLI illegal variant: unknown section → typed refusal.
    let bad = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .args([
            "--json",
            "create",
            "--mem",
            "proc",
            "--title",
            "Bad finding",
            "--type",
            "negative_finding",
            "--section",
            "sought=X.",
            "--section",
            "search_path=Y.",
            "--section",
            "finding=Z.",
            "--section",
            "bogus_section=nope",
        ])
        .output()
        .expect("run memstead CLI");
    assert!(!bad.status.success());
    let body: Value = serde_json::from_slice(&bad.stdout).expect("CLI --json refusal parses");
    assert_eq!(body["code"], "UNKNOWN_SECTION", "{body}");

    // Leaf exemption: both findings are edge-less, yet the orphan
    // axis lists neither — they surface as the leaf population.
    let health = harness.call_tool("memstead_health", json!({ "include": ["orphans"] }));
    assert!(health["isError"] != true, "{health}");
    let orphans = serde_json::to_string(&health["structuredContent"]["orphans"]).unwrap();
    assert!(
        !orphans.contains("no-rollback-runbook") && !orphans.contains("no-sla-stated"),
        "leaf-typed negative findings must not appear as orphans: {orphans}"
    );
    let leaf = &health["structuredContent"]["leaf_entities_by_type"];
    assert_eq!(leaf["ingest@0.5.0:negative_finding"], 2, "{health}");
}

/// The `open_questions` axis over the wire:
/// include-gated (absent without the include), an empty workspace
/// serves an empty axis rather than an error, no leaf is `INTERNAL`,
/// and an unknown `mem` scope refuses typed.
#[test]
fn open_questions_axis_is_include_gated_and_refuses_unknown_mem_typed() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("specs", "default@1.3.0")]);
    let mut harness = WireHarness::start(tmp.path());

    // Without the include: no axis key.
    let plain = harness.call_tool("memstead_health", json!({}));
    assert!(plain["isError"] != true, "{plain}");
    assert!(
        plain["structuredContent"].get("open_questions").is_none(),
        "axis must be include-gated: {plain}"
    );

    // With the include on a hole-free mem: an empty axis, not an error.
    let served = harness.call_tool("memstead_health", json!({ "include": ["open_questions"] }));
    assert!(served["isError"] != true, "{served}");
    let axis = &served["structuredContent"]["open_questions"];
    assert_eq!(axis["_item_cap"], 20, "{served}");
    assert_eq!(axis["specs"]["total_open"], 0, "{served}");
    assert_eq!(axis["specs"]["stubs"]["count"], 0);
    assert!(
        !serde_json::to_string(&served)
            .unwrap()
            .contains("\"INTERNAL\""),
        "no leaf of the axis is INTERNAL: {served}"
    );

    // Unknown mem scope refuses typed.
    let ghost = harness.call_tool(
        "memstead_health",
        json!({ "include": ["open_questions"], "mem": "ghost" }),
    );
    assert_eq!(ghost["isError"], true, "{ghost}");
    assert_eq!(ghost["structuredContent"]["code"], "UNKNOWN_MEM", "{ghost}");
}

/// The `stale_derivations` axis over the wire:
/// include-gated (absent without the include), a mem with no declared
/// derivation rel-types serves an empty list rather than an error, no
/// leaf is `INTERNAL`, and an unknown `mem` scope refuses typed.
#[test]
fn stale_derivations_axis_is_include_gated_and_refuses_unknown_mem_typed() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("specs", "default@1.3.0")]);
    let mut harness = WireHarness::start(tmp.path());

    let plain = harness.call_tool("memstead_health", json!({}));
    assert!(plain["isError"] != true, "{plain}");
    assert!(
        plain["structuredContent"]
            .get("stale_derivations")
            .is_none(),
        "axis must be include-gated: {plain}"
    );

    let served = harness.call_tool(
        "memstead_health",
        json!({ "include": ["stale_derivations"] }),
    );
    assert!(served["isError"] != true, "{served}");
    let axis = &served["structuredContent"]["stale_derivations"];
    assert_eq!(
        axis["specs"],
        json!([]),
        "undeclared schema → empty list: {served}"
    );
    assert!(
        !serde_json::to_string(&served)
            .unwrap()
            .contains("\"INTERNAL\""),
        "no leaf is INTERNAL: {served}"
    );

    let ghost = harness.call_tool(
        "memstead_health",
        json!({ "include": ["stale_derivations"], "mem": "ghost" }),
    );
    assert_eq!(ghost["isError"], true, "{ghost}");
    assert_eq!(ghost["structuredContent"]["code"], "UNKNOWN_MEM", "{ghost}");
}

// ---------------------------------------------------------------------------
// Provenance at mutation — the record half.
// ---------------------------------------------------------------------------

/// The checks axis serves the four derived states, and the
/// independence gate refuses to manufacture identity from transport:
/// the recorded `(actor, client)` pair names the surface a record
/// arrived through, not who acted, so until a caller-declared
/// identity exists (caller-identity follow-up) every ok-checked
/// entity is `unconfirmable` — same-surface author+check is never
/// `self_checked`, cross-surface author/check is never
/// `confirmed_independent`. Both categories stay in the wire shape
/// as explicit empties.
#[test]
fn checks_health_axis_serves_unconfirmable_without_caller_identity() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("specs", "default@1.3.0")]);
    let mut harness = WireHarness::start(tmp.path());
    let cli_bin = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");

    // Four entities, all authored via MCP (same recorded author
    // identity: agent + the harness client).
    for title in [
        "Alpha Claim",
        "Beta Claim",
        "Gamma Claim",
        "Delta Claim",
        "Epsilon Claim",
        "Zeta Claim",
    ] {
        let created = harness.call_tool(
            "memstead_create",
            json!({
                "title": title,
                "entity_type": "spec",
                "mem": "specs",
                "sections": { "identity": "I.", "purpose": "P." },
                "role": "author"
            }),
        );
        assert!(created["isError"] != true, "{created}");
    }

    // Alpha: ok-checked via MCP as checker — same transport as the
    // author, but transport is not identity: without a
    // caller-declared identity (caller-identity follow-up) the gate
    // cannot establish sameness → unconfirmable.
    let r = harness.call_tool(
        "memstead_check",
        json!({ "entity": "specs--alpha-claim", "verdict": "ok", "role": "checker" }),
    );
    assert!(r["isError"] != true, "{r}");

    // Beta: ok-checked via the CLI as checker — a different recorded
    // transport pair (cli + memstead-cli client), which does NOT
    // establish a different actor → unconfirmable, never a false
    // acquittal via transport.
    let out = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .args([
            "--json",
            "--role",
            "checker",
            "check",
            "specs--beta-claim",
            "--verdict",
            "ok",
        ])
        .output()
        .expect("run memstead CLI check");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );

    // Gamma: ok-checked with NO role — records honestly, but an
    // unspecified-role check cannot confirm independence.
    let r = harness.call_tool(
        "memstead_check",
        json!({ "entity": "specs--gamma-claim", "verdict": "ok" }),
    );
    assert!(r["isError"] != true, "{r}");

    // Epsilon: ok-checked, then edited — the axis serves check_stale.
    let r = harness.call_tool(
        "memstead_check",
        json!({ "entity": "specs--epsilon-claim", "verdict": "ok", "role": "checker" }),
    );
    assert!(r["isError"] != true, "{r}");
    let read = harness.call_tool("memstead_entity", json!({ "id": "specs--epsilon-claim" }));
    let eps_hash = read["structuredContent"]["_hash"]
        .as_str()
        .unwrap()
        .to_string();
    let r = harness.call_tool(
        "memstead_update",
        json!({
            "id": "specs--epsilon-claim",
            "expected_hash": eps_hash,
            "sections": { "purpose": "P2." },
            "role": "author"
        }),
    );
    assert!(r["isError"] != true, "{r}");

    // Zeta: failed check — the axis serves check_failed.
    let r = harness.call_tool(
        "memstead_check",
        json!({ "entity": "specs--zeta-claim", "verdict": "failed", "role": "checker" }),
    );
    assert!(r["isError"] != true, "{r}");

    // Delta stays never-checked.
    let health = harness.call_tool("memstead_health", json!({ "include": ["checks"] }));
    assert!(health["isError"] != true, "{health}");
    let axis = &health["structuredContent"]["checks"]["specs"];
    assert_eq!(axis["checked_ok"], 3, "{axis}");
    assert_eq!(axis["check_stale"], 1, "{axis}");
    assert_eq!(axis["check_failed"], 1, "{axis}");
    assert!(axis["never_checked"].as_u64().unwrap() >= 1, "{axis}");
    let gate = &axis["independence"];
    // Transport is not identity: until a caller-declared identity
    // exists (caller-identity follow-up) every ok-checked entity is
    // unconfirmable; self_checked / confirmed_independent stay as
    // categories whose empty lists are a statement.
    assert_eq!(gate["self_checked"]["items"], json!([]), "{gate}");
    assert_eq!(gate["confirmed_independent"]["items"], json!([]), "{gate}");
    assert_eq!(
        gate["unconfirmable"]["items"],
        json!([
            "specs--alpha-claim",
            "specs--beta-claim",
            "specs--gamma-claim"
        ]),
        "{gate}"
    );

    // CLI parity: the same axis through `memstead health`.
    let out = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .args(["--json", "health", "--include", "checks"])
        .output()
        .expect("run memstead CLI health");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        v["checks"]["specs"]["independence"]["unconfirmable"]["items"],
        json!([
            "specs--alpha-claim",
            "specs--beta-claim",
            "specs--gamma-claim"
        ]),
        "{v}"
    );
}

#[test]
fn check_operation_records_derives_state_and_mutates_nothing() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("specs", "default@1.3.0")]);
    let mut harness = WireHarness::start(tmp.path());
    let cli_bin = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    assert!(cli_bin.exists(), "memstead CLI binary not built");

    // Author an entity. It starts never-checked.
    let created = harness.call_tool(
        "memstead_create",
        json!({
            "title": "Checked Claim",
            "entity_type": "spec",
            "mem": "specs",
            "sections": { "identity": "I.", "purpose": "P." },
            "role": "author"
        }),
    );
    assert!(created["isError"] != true, "{created}");
    let hash = created["structuredContent"]["_hash"]
        .as_str()
        .unwrap()
        .to_string();
    let commit_before = created["structuredContent"]["write_id"]
        .as_str()
        .unwrap()
        .to_string();

    let read = harness.call_tool(
        "memstead_entity",
        json!({ "id": "specs--checked-claim", "include_provenance": true }),
    );
    assert_eq!(
        read["structuredContent"]["mutation_provenance"]["check_state"], "never_checked",
        "{read}"
    );

    // Refusal complements before any check lands: illegal verdict
    // (vocabulary named), unknown entity.
    let bad = harness.call_tool(
        "memstead_check",
        json!({ "entity": "specs--checked-claim", "verdict": "passed" }),
    );
    assert_eq!(bad["isError"], true, "{bad}");
    assert_eq!(bad["structuredContent"]["code"], "INVALID_VERDICT", "{bad}");
    assert!(
        serde_json::to_string(&bad["structuredContent"]["details"]["allowed"])
            .unwrap()
            .contains("failed"),
        "vocabulary named: {bad}"
    );
    let missing = harness.call_tool(
        "memstead_check",
        json!({ "entity": "specs--no-such-entity", "verdict": "ok" }),
    );
    assert_eq!(missing["isError"], true, "{missing}");
    assert_eq!(
        missing["structuredContent"]["code"], "ENTITY_NOT_FOUND",
        "{missing}"
    );

    // Check as checker, verdict ok → checked_ok.
    let checked = harness.call_tool(
        "memstead_check",
        json!({
            "entity": "specs--checked-claim",
            "verdict": "ok",
            "method": "diffed against source spec",
            "role": "checker"
        }),
    );
    assert!(checked["isError"] != true, "{checked}");
    assert_eq!(checked["structuredContent"]["check_state"], "checked_ok");
    assert_eq!(checked["structuredContent"]["role"], "checker");

    // Checking mutates nothing: entity `_hash` unchanged, mem history
    // gained no commit (the create's commit is still HEAD), markdown
    // untouched.
    let read = harness.call_tool(
        "memstead_entity",
        json!({ "id": "specs--checked-claim", "include_provenance": true }),
    );
    let sc = &read["structuredContent"];
    assert_eq!(
        sc["_hash"].as_str().unwrap(),
        hash,
        "check must not touch _hash"
    );
    assert_eq!(
        sc["mutation_provenance"]["check_state"], "checked_ok",
        "{sc}"
    );
    let last = &sc["mutation_provenance"]["last_check"];
    assert_eq!(last["verdict"], "ok");
    assert_eq!(last["role"], "checker");
    assert_eq!(last["method"], "diffed against source spec");
    let gitdir = tmp.path().join("mem-repo").join(".git");
    let head = Command::new("git")
        .args([
            "--git-dir",
            gitdir.to_str().unwrap(),
            "rev-parse",
            "refs/heads/specs",
        ])
        .output()
        .expect("git rev-parse");
    assert_eq!(
        String::from_utf8_lossy(&head.stdout).trim(),
        commit_before,
        "a check must not produce a mem commit"
    );

    // Entity edit → check_stale (computed by hash comparison, never
    // stamped).
    let updated = harness.call_tool(
        "memstead_update",
        json!({
            "id": "specs--checked-claim",
            "expected_hash": hash,
            "sections": { "purpose": "P2." },
            "role": "author"
        }),
    );
    assert!(updated["isError"] != true, "{updated}");
    let read = harness.call_tool(
        "memstead_entity",
        json!({ "id": "specs--checked-claim", "include_provenance": true }),
    );
    assert_eq!(
        read["structuredContent"]["mutation_provenance"]["check_state"], "check_stale",
        "{read}"
    );

    // Re-check via the CLI (verb parity, session --role) → checked_ok.
    let out = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .args([
            "--json",
            "--role",
            "verifier",
            "check",
            "specs--checked-claim",
            "--verdict",
            "ok",
        ])
        .output()
        .expect("run memstead CLI check");
    assert!(
        out.status.success(),
        "CLI check must land: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["check_state"], "checked_ok", "{v}");
    assert_eq!(v["role"], "verifier");
    let read = harness.call_tool(
        "memstead_entity",
        json!({ "id": "specs--checked-claim", "include_provenance": true }),
    );
    assert_eq!(
        read["structuredContent"]["mutation_provenance"]["check_state"], "checked_ok",
        "{read}"
    );

    // A failed verdict serves check_failed — and supersession never
    // erases: the ledger keeps every record.
    let failed = harness.call_tool(
        "memstead_check",
        json!({ "entity": "specs--checked-claim", "verdict": "failed", "role": "checker" }),
    );
    assert!(failed["isError"] != true, "{failed}");
    assert_eq!(failed["structuredContent"]["check_state"], "check_failed");
    let ledger = ledger_text(tmp.path(), "specs").expect("check ledger exists");
    assert_eq!(
        ledger.lines().count(),
        3,
        "append-only: every check kept: {ledger}"
    );

    // CLI illegal-verdict refusal parity.
    let out = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .args([
            "--json",
            "check",
            "specs--checked-claim",
            "--verdict",
            "maybe",
        ])
        .output()
        .expect("run memstead CLI check");
    assert!(!out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["code"], "INVALID_VERDICT", "{v}");
}

#[test]
fn declared_roles_are_recorded_in_append_only_history_on_both_backends() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("specs", "default@1.3.0")]);
    let mut harness = WireHarness::start(tmp.path());

    // MCP create-as-author.
    let created = harness.call_tool(
        "memstead_create",
        json!({
            "title": "Derived Conclusion",
            "entity_type": "spec",
            "mem": "specs",
            "sections": { "identity": "I.", "purpose": "P." },
            "role": "author"
        }),
    );
    assert!(created["isError"] != true, "{created}");
    let hash = created["structuredContent"]["_hash"]
        .as_str()
        .unwrap()
        .to_string();

    // MCP illegal role → typed refusal naming the vocabulary.
    let bad = harness.call_tool(
        "memstead_create",
        json!({
            "title": "Nope",
            "entity_type": "spec",
            "mem": "specs",
            "sections": { "identity": "I.", "purpose": "P." },
            "role": "reviewer"
        }),
    );
    assert_eq!(bad["isError"], true, "{bad}");
    assert_eq!(bad["structuredContent"]["code"], "INVALID_ROLE", "{bad}");
    assert!(
        serde_json::to_string(&bad["structuredContent"]["details"]["allowed"])
            .unwrap()
            .contains("checker"),
        "vocabulary named: {bad}"
    );

    // CLI update-as-checker against the SAME workspace.
    let cli_bin = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    assert!(cli_bin.exists(), "memstead CLI binary not built");
    let out = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .args([
            "--json",
            "--role",
            "checker",
            "update",
            "specs--derived-conclusion",
            "--expected-hash",
            &hash,
            "--append",
            "purpose= Checked.",
        ])
        .output()
        .expect("run memstead CLI");
    assert!(
        out.status.success(),
        "checker update must land: {}",
        String::from_utf8_lossy(&out.stdout)
    );

    // A mutation WITHOUT a role — no trailer, never defaulted.
    let plain = harness.call_tool(
        "memstead_create",
        json!({
            "title": "Plain Entity",
            "entity_type": "spec",
            "mem": "specs",
            "sections": { "identity": "I.", "purpose": "P." }
        }),
    );
    assert!(plain["isError"] != true, "{plain}");

    // CLI illegal role → typed refusal.
    let bad_cli = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .args(["--json", "--role", "boss", "entity", "specs--plain-entity"])
        .output()
        .expect("run memstead CLI");
    assert!(!bad_cli.status.success());
    let v: Value = serde_json::from_slice(&bad_cli.stdout).unwrap();
    assert_eq!(v["code"], "INVALID_ROLE", "{v}");
    assert!(
        v["message"]
            .as_str()
            .unwrap()
            .contains("author, checker, verifier"),
        "vocabulary named: {v}"
    );

    // The append-only record: commit trailers carry exactly the
    // declared roles, and the role-less commit carries none.
    let log = Command::new("git")
        .arg("--git-dir")
        .arg(tmp.path().join("mem-repo").join(".git"))
        .args(["log", "--format=%H%n%B%n@@@", "refs/heads/specs"])
        .output()
        .expect("git log");
    let log = String::from_utf8_lossy(&log.stdout).to_string();
    let commits: Vec<&str> = log.split("\n@@@").collect();
    let author_commit = commits
        .iter()
        .find(|c| c.contains("create specs--derived-conclusion"))
        .expect("create commit present");
    assert!(
        author_commit.contains("Role: author"),
        "author role recorded: {author_commit}"
    );
    let checker_commit = commits
        .iter()
        .find(|c| c.contains("update specs--derived-conclusion"))
        .expect("update commit present");
    assert!(
        checker_commit.contains("Role: checker"),
        "checker role recorded: {checker_commit}"
    );
    let plain_commit = commits
        .iter()
        .find(|c| c.contains("create specs--plain-entity"))
        .expect("plain create commit present");
    assert!(
        !plain_commit.contains("Role:"),
        "unspecified role records NO trailer: {plain_commit}"
    );

    // Folder-backend parity: a quickstart (folder) workspace's JSONL
    // ledger records the same shape for the same operations.
    let folder = TempDir::new().unwrap();
    let ws = folder.path().join("plainws");
    std::fs::create_dir_all(&ws).unwrap();
    let ok = Command::new(&cli_bin)
        .current_dir(&ws)
        .args(["quickstart"])
        .output()
        .expect("quickstart");
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let ok = Command::new(&cli_bin)
        .current_dir(&ws)
        .args([
            "--role",
            "verifier",
            "create",
            "--title",
            "Ledger Roled",
            "--type",
            "memo",
            "--section",
            "claim=Recorded.",
            "--section",
            "context=Role test.",
        ])
        .output()
        .expect("folder create");
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stdout)
    );
    let ok = Command::new(&cli_bin)
        .current_dir(&ws)
        .args([
            "--role",
            "checker",
            "update",
            "plainws--ledger-roled",
            "--force",
            "--section",
            "claim=Checked.",
        ])
        .output()
        .expect("folder update");
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stdout)
    );
    let ledger =
        std::fs::read_to_string(ws.join("plainws").join(".memstead").join("changes.jsonl"))
            .or_else(|_| std::fs::read_to_string(ws.join(".memstead").join("changes.jsonl")));
    let ledger = match ledger {
        Ok(l) => l,
        Err(_) => {
            // Quickstart mem dir name derives from the folder; find it.
            let mut found = String::new();
            for entry in std::fs::read_dir(&ws).unwrap().flatten() {
                let p = entry.path().join(".memstead").join("changes.jsonl");
                if p.exists() {
                    found = std::fs::read_to_string(p).unwrap();
                    break;
                }
            }
            found
        }
    };
    assert!(
        ledger.contains("\"role\":\"verifier\""),
        "folder ledger records the create role: {ledger}"
    );
    assert!(
        ledger.contains("\"role\":\"checker\""),
        "folder ledger records the update role: {ledger}"
    );

    // ---- Serve half: the entity read's opt-in provenance block. ----

    // Default read: byte-unchanged — no mutation_provenance key.
    let plain_read = harness.call_tool(
        "memstead_entity",
        json!({ "id": "specs--derived-conclusion" }),
    );
    assert!(plain_read["isError"] != true, "{plain_read}");
    assert!(
        plain_read["structuredContent"]
            .get("mutation_provenance")
            .is_none(),
        "default entity reads carry no provenance block: {plain_read}"
    );

    // Opt-in read: created-by author, last-modified-by checker — the
    // fixture retrieved end to end.
    let read = harness.call_tool(
        "memstead_entity",
        json!({ "id": "specs--derived-conclusion", "include_provenance": true }),
    );
    assert!(read["isError"] != true, "{read}");
    let prov = &read["structuredContent"]["mutation_provenance"];
    assert_eq!(prov["created_by"]["role"], "author", "{prov}");
    assert_eq!(prov["last_modified_by"]["role"], "checker", "{prov}");
    assert!(
        prov["created_by"]["client"].as_str().is_some(),
        "identity recorded: {prov}"
    );
    assert!(prov["created_by"]["timestamp"].as_i64().unwrap() > 0);
    // Identities compared across operations — the gate primitive:
    // both records carry actor identity, distinct roles.
    assert_ne!(
        prov["created_by"]["role"], prov["last_modified_by"]["role"],
        "author≠checker distinguishable from records"
    );

    // The role-less entity serves `unspecified` — recorded absence,
    // never defaulted to a real role.
    let read = harness.call_tool(
        "memstead_entity",
        json!({ "id": "specs--plain-entity", "include_provenance": true }),
    );
    let prov = &read["structuredContent"]["mutation_provenance"];
    assert_eq!(prov["created_by"]["role"], "unspecified", "{prov}");

    // Immutability complement: reading provenance changes nothing —
    // `_hash` identical before/after, and the checker update did not
    // rewrite the creation record (append-only history is the
    // storage; no verb edits past provenance).
    let hash_now = read_hash_of(&mut harness, "specs--derived-conclusion");
    let reread = harness.call_tool(
        "memstead_entity",
        json!({ "id": "specs--derived-conclusion", "include_provenance": true }),
    );
    assert_eq!(
        reread["structuredContent"]["_hash"], hash_now,
        "provenance reads are pure"
    );
    assert_eq!(
        reread["structuredContent"]["mutation_provenance"]["created_by"]["role"], "author",
        "the later checker update never altered the creation record"
    );

    // CLI parity on the SAME mem-repo workspace…
    let out = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .args([
            "--json",
            "entity",
            "specs--derived-conclusion",
            "--provenance",
        ])
        .output()
        .expect("run memstead CLI");
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        v["mutation_provenance"]["created_by"]["role"], "author",
        "{v}"
    );
    assert_eq!(
        v["mutation_provenance"]["last_modified_by"]["role"],
        "checker"
    );

    // …and on the FOLDER workspace (backend parity: same shape for
    // the same operation sequence).
    let out = Command::new(&cli_bin)
        .current_dir(&ws)
        .args(["--json", "entity", "plainws--ledger-roled", "--provenance"])
        .output()
        .expect("run memstead CLI");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let p = &v["mutation_provenance"];
    assert_eq!(p["created_by"]["role"], "verifier", "folder parity: {v}");
    assert_eq!(
        p["last_modified_by"]["role"], "checker",
        "folder parity: {v}"
    );
    assert!(p["created_by"]["timestamp"].as_i64().unwrap() > 0);
}

/// Across the live surfaces: a declared
/// identity records immutably on mutations and checks (per-call wins
/// over the session default), serves through the provenance block and
/// the raw trailer/ledger on BOTH backends, over-length refuses typed
/// on both surfaces, and the independence gate compares identities and
/// nothing else — cross-transport equal identities read self_checked,
/// author-defaulted vs checker-declared differing identities read
/// confirmed_independent.
#[test]
fn declared_identity_records_serves_and_gates_on_both_backends() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("specs", "default@1.3.0")]);
    // The server boots with a session-level default identity.
    let mut harness = WireHarness::start_with_args(tmp.path(), &["--identity", "session-agent"]);

    // Per-call identity wins over the session default.
    let created = harness.call_tool(
        "memstead_create",
        json!({
            "title": "Identity Probe",
            "entity_type": "spec",
            "mem": "specs",
            "sections": { "identity": "I.", "purpose": "P." },
            "role": "author",
            "identity": "agent-a"
        }),
    );
    assert!(created["isError"] != true, "{created}");

    // A call WITHOUT the param records the session default.
    let defaulted = harness.call_tool(
        "memstead_create",
        json!({
            "title": "Defaulted Identity",
            "entity_type": "spec",
            "mem": "specs",
            "sections": { "identity": "I.", "purpose": "P." }
        }),
    );
    assert!(defaulted["isError"] != true, "{defaulted}");

    // Over-length refuses typed, naming the cap; nothing lands.
    let bad = harness.call_tool(
        "memstead_create",
        json!({
            "title": "Nope",
            "entity_type": "spec",
            "mem": "specs",
            "sections": { "identity": "I.", "purpose": "P." },
            "identity": "x".repeat(200)
        }),
    );
    assert_eq!(bad["isError"], true, "{bad}");
    assert_eq!(
        bad["structuredContent"]["code"], "INVALID_IDENTITY",
        "{bad}"
    );
    assert_eq!(bad["structuredContent"]["details"]["max"], 128, "{bad}");

    // Raw trailer check: the append-only commit record carries exactly
    // the resolved identities.
    let log = Command::new("git")
        .arg("--git-dir")
        .arg(tmp.path().join("mem-repo").join(".git"))
        .args(["log", "--format=%H%n%B%n@@@", "refs/heads/specs"])
        .output()
        .expect("git log");
    let log = String::from_utf8_lossy(&log.stdout).to_string();
    let commits: Vec<&str> = log.split("\n@@@").collect();
    let probe_commit = commits
        .iter()
        .find(|c| c.contains("create specs--identity-probe"))
        .expect("probe create commit present");
    assert!(
        probe_commit.contains("Identity: agent-a"),
        "per-call identity recorded: {probe_commit}"
    );
    let defaulted_commit = commits
        .iter()
        .find(|c| c.contains("create specs--defaulted-identity"))
        .expect("defaulted create commit present");
    assert!(
        defaulted_commit.contains("Identity: session-agent"),
        "session default recorded when the call omits the param: {defaulted_commit}"
    );

    // CLI check on the SAME workspace, identity from the ENVIRONMENT
    // (the CLI's session default), equal to the author's — differing
    // (actor, client) transport pairs, equal identities.
    let cli_bin = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    assert!(cli_bin.exists(), "memstead CLI binary not built");
    let out = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .env("MEMSTEAD_IDENTITY", "agent-a")
        .args([
            "--json",
            "--role",
            "checker",
            "check",
            "specs--identity-probe",
            "--verdict",
            "ok",
        ])
        .output()
        .expect("run memstead CLI check");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );

    // CLI flag wins over the env default: check the defaulted entity
    // as a DIFFERENT identity.
    let out = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .env("MEMSTEAD_IDENTITY", "must-not-record")
        .args([
            "--json",
            "--identity",
            "agent-b",
            "--role",
            "checker",
            "check",
            "specs--defaulted-identity",
            "--verdict",
            "ok",
        ])
        .output()
        .expect("run memstead CLI check");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        v["identity"], "agent-b",
        "the flag wins over MEMSTEAD_IDENTITY: {v}"
    );

    // CLI over-length refuses typed before anything lands.
    let out = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .args([
            "--json",
            "--identity",
            &"x".repeat(200),
            "check",
            "specs--identity-probe",
            "--verdict",
            "ok",
        ])
        .output()
        .expect("run memstead CLI");
    assert!(!out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["code"], "INVALID_IDENTITY", "{v}");

    // The gate: identity-only comparison across transports.
    let out = Command::new(&cli_bin)
        .current_dir(tmp.path())
        .args(["--json", "health", "--include", "checks"])
        .output()
        .expect("run memstead CLI health");
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let gate = &v["checks"]["specs"]["independence"];
    let items = |k: &str| serde_json::to_string(&gate[k]["items"]).unwrap();
    assert!(
        items("self_checked").contains("specs--identity-probe"),
        "equal identities across differing transports read self_checked: {v}"
    );
    assert!(
        items("confirmed_independent").contains("specs--defaulted-identity"),
        "differing identities read confirmed_independent: {v}"
    );

    // The provenance block serves the identity on the read side.
    let read = harness.call_tool(
        "memstead_entity",
        json!({ "id": "specs--identity-probe", "include_provenance": true }),
    );
    let prov = &read["structuredContent"]["mutation_provenance"];
    assert_eq!(prov["created_by"]["identity"], "agent-a", "{prov}");
    assert_eq!(prov["last_check"]["identity"], "agent-a", "{prov}");

    // Folder-backend parity: the JSONL ledger records the same shape,
    // and the check ledger + gate work identically.
    let folder = TempDir::new().unwrap();
    let ws = folder.path().join("idws");
    std::fs::create_dir_all(&ws).unwrap();
    let ok = Command::new(&cli_bin)
        .current_dir(&ws)
        .args(["quickstart"])
        .output()
        .expect("quickstart");
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let ok = Command::new(&cli_bin)
        .current_dir(&ws)
        .args([
            "--identity",
            "folder-author",
            "create",
            "--title",
            "Ledger Identity",
            "--type",
            "memo",
            "--section",
            "claim=Recorded.",
            "--section",
            "context=Identity test.",
        ])
        .output()
        .expect("folder create");
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stdout)
    );
    let mut ledger =
        std::fs::read_to_string(ws.join(".memstead").join("changes.jsonl")).unwrap_or_default();
    if ledger.is_empty() {
        for entry in std::fs::read_dir(&ws).unwrap().flatten() {
            let p = entry.path().join(".memstead").join("changes.jsonl");
            if p.exists() {
                ledger = std::fs::read_to_string(p).unwrap();
                break;
            }
        }
    }
    assert!(
        ledger.contains("\"identity\":\"folder-author\""),
        "folder ledger records the identity: {ledger}"
    );
    let ok = Command::new(&cli_bin)
        .current_dir(&ws)
        .args([
            "--identity",
            "folder-checker",
            "check",
            "idws--ledger-identity",
            "--verdict",
            "ok",
        ])
        .output()
        .expect("folder check");
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stdout)
    );
    let out = Command::new(&cli_bin)
        .current_dir(&ws)
        .args(["--json", "health", "--include", "checks"])
        .output()
        .expect("folder health");
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let gate = &v["checks"]["idws"]["independence"];
    assert!(
        serde_json::to_string(&gate["confirmed_independent"]["items"])
            .unwrap()
            .contains("idws--ledger-identity"),
        "folder parity — the gate fires on recorded identities: {v}"
    );
    let out = Command::new(&cli_bin)
        .current_dir(&ws)
        .args(["--json", "entity", "idws--ledger-identity", "--provenance"])
        .output()
        .expect("folder provenance read");
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        v["mutation_provenance"]["created_by"]["identity"], "folder-author",
        "folder parity — the provenance block serves the identity: {v}"
    );
}

/// Current `_hash` of an entity via a plain read.
fn read_hash_of(harness: &mut WireHarness, id: &str) -> Value {
    let r = harness.call_tool("memstead_entity", json!({ "id": id }));
    r["structuredContent"]["_hash"].clone()
}

/// Lazy-mount regression: `memstead_entity`
/// with `include_relations: true` renders INCOMING edges, which can
/// originate in any mem — so that form must take the full lazy-mount
/// load. A reload scoped to the target's mem silently drops incoming
/// edges from unloaded lazy mems. This pins the fix: an incoming cross-mem edge
/// from a LAZY, not-yet-loaded mem appears in the answer.
#[test]
fn full_entity_include_relations_sees_incoming_edges_from_lazy_mems() {
    use memstead_base::WorkspaceStoreAdapter;

    let tmp = TempDir::new().unwrap();
    // Cross-mem edges are default-deny; grant linker → target so the
    // fixture edge can land.
    let toml = format!("{WORKSPACE_TOML_BODY}\n[cross_mem_links]\nlinker = [\"target\"]\n");
    seed_full_workspace_with_toml(
        tmp.path(),
        &[("linker", "default@1.0.0"), ("target", "default@1.0.0")],
        &toml,
    );

    // Author the cross-mem edges while both mems are eager: an explicit
    // relation (the incoming-edge pin) AND a body wiki-link (the
    // dangling-links pin — dangling adjudication reads body links).
    let (from, to) = {
        let mut harness = WireHarness::start(tmp.path());
        let create = |h: &mut WireHarness, mem: &str, title: &str, identity: &str| -> String {
            let r = h.call_tool(
                "memstead_create",
                json!({
                    "mem": mem,
                    "title": title,
                    "entity_type": "spec",
                    "sections": { "identity": identity, "purpose": "seed" },
                }),
            );
            r["structuredContent"]["id"]
                .as_str()
                .expect("create returns id")
                .to_string()
        };
        let to = create(&mut harness, "target", "Destination", "seed");
        let from = create(
            &mut harness,
            "linker",
            "Source",
            "See [[target--destination]] for detail.",
        );
        let rel = harness.call_tool(
            "memstead_relate",
            json!({ "relations": [{ "from": from, "to": to, "rel_type": "USES" }] }),
        );
        assert!(
            rel["structuredContent"]["results"][0]["to"].is_string(),
            "cross-mem relate must land for this pin to mean anything: {rel}"
        );
        (from, to)
    };

    // Flip BOTH mems to lazy: the incoming edge's origin is a deferred
    // mount on the next boot (the entity pin), and the edge's TARGET is
    // deferred for a fresh-boot health call (the dangling pin).
    let mut workspace = memstead_base::FileWorkspaceStore::new()
        .load(tmp.path())
        .unwrap();
    for mount in &mut workspace.mounts {
        mount.lifecycle = memstead_base::MountLifecycle::Lazy;
    }
    memstead_base::FileWorkspaceStore::new()
        .save_state(tmp.path(), &workspace)
        .unwrap();

    // Fresh boot: linker is deferred; the include_relations read of the
    // TARGET must still surface the incoming edge from linker.
    let mut harness = WireHarness::start(tmp.path());
    let r = harness.call_tool(
        "memstead_entity",
        json!({ "id": to, "include_relations": true }),
    );
    let rendered = r["content"][0]["text"].as_str().unwrap_or_default();
    let structured = serde_json::to_string(&r["structuredContent"]).unwrap_or_default();
    assert!(
        rendered.contains(&from) || structured.contains(&from),
        "the incoming cross-mem edge from the lazy mem must appear — a partial-store \
         answer is the refuted defect. rendered:\n{rendered}\nstructured:\n{structured}"
    );

    // Second refuted surface (same grade cycle, one surface over), on
    // its own FRESH boot so the earlier call's loads cannot mask it:
    // mem-scoped health adjudicates dangling links over the whole
    // graph — the cross-mem edge must NOT be reported dangling just
    // because its target's mem is lazy and unloaded. Health takes the
    // full load, mirroring overview.
    drop(harness);
    let mut harness = WireHarness::start(tmp.path());
    let h = harness.call_tool(
        "memstead_health",
        json!({ "mem": "linker", "include": ["dangling_links"] }),
    );
    let h_text = h["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        !h_text.contains(&to),
        "a resolvable cross-mem link must not read as dangling because its target's \
         mem loaded lazily:\n{h_text}"
    );
}

// ---------------------------------------------------------------------------
// Kinded checks (semantic conformance) — the wire contract.
// ---------------------------------------------------------------------------

/// The kinded check contract on the wire: an omitted kind behaves as
/// `verification` exactly as before; `conformance` records carry the
/// engine-stamped schema pin (never caller-supplied — no parameter
/// exists to supply one); state derives per (entity, kind), so a
/// later check of the other kind supersedes nothing; an unknown kind
/// refuses `INVALID_CHECK_KIND` naming the vocabulary; the health
/// checks axis serves per-kind counts additively, with a
/// no-conformance-records workspace reporting all `never_checked`;
/// and the provenance block serves both kinds' states.
#[test]
fn kinded_checks_wire_contract() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("specs", "default@1.3.0")]);
    let mut harness = WireHarness::start(tmp.path());

    let created = harness.call_tool(
        "memstead_create",
        json!({
            "title": "Kinded Claim",
            "entity_type": "spec",
            "mem": "specs",
            "sections": { "identity": "I.", "purpose": "P." },
            "role": "author"
        }),
    );
    assert!(created["isError"] != true, "{created}");

    // Unknown kind refuses typed, naming the vocabulary.
    let bad = harness.call_tool(
        "memstead_check",
        json!({ "entity": "specs--kinded-claim", "verdict": "ok", "kind": "semantic" }),
    );
    assert_eq!(bad["isError"], true, "{bad}");
    assert_eq!(
        bad["structuredContent"]["code"], "INVALID_CHECK_KIND",
        "{bad}"
    );
    let allowed = bad["structuredContent"]["details"]["allowed"].to_string();
    assert!(
        allowed.contains("verification") && allowed.contains("conformance"),
        "{bad}"
    );

    // Kind omitted: today's behaviour, and the record carries no
    // schema binding.
    let v = harness.call_tool(
        "memstead_check",
        json!({ "entity": "specs--kinded-claim", "verdict": "ok", "role": "checker" }),
    );
    assert!(v["isError"] != true, "{v}");
    assert_eq!(v["structuredContent"]["kind"], "verification", "{v}");
    assert_eq!(v["structuredContent"]["check_state"], "checked_ok", "{v}");
    assert!(v["structuredContent"]["schema_ref"].is_null(), "{v}");

    // Before any conformance record: the axis serves the kind's
    // counts honestly as never_checked, and provenance says so too.
    let h0 = harness.call_tool("memstead_health", json!({ "include": ["checks"] }));
    let axis0 = &h0["structuredContent"]["checks"]["specs"];
    assert_eq!(axis0["conformance"]["never_checked"], 1, "{h0}");
    assert_eq!(axis0["checked_ok"], 1, "{h0}");

    // Conformance: failed verdict, engine stamps the pin.
    let c = harness.call_tool(
        "memstead_check",
        json!({
            "entity": "specs--kinded-claim",
            "verdict": "failed",
            "kind": "conformance",
            "method": "judged against write_rules by test-model",
            "role": "checker"
        }),
    );
    assert!(c["isError"] != true, "{c}");
    assert_eq!(c["structuredContent"]["kind"], "conformance", "{c}");
    assert_eq!(c["structuredContent"]["schema_ref"], "default@1.3.0", "{c}");
    assert_eq!(c["structuredContent"]["check_state"], "check_failed", "{c}");

    // Per-kind derivation: the conformance record did not supersede
    // the verification state, and the axis now counts both kinds.
    let ent = harness.call_tool(
        "memstead_entity",
        json!({ "id": "specs--kinded-claim", "include_provenance": true }),
    );
    let prov = &ent["structuredContent"]["mutation_provenance"];
    assert_eq!(prov["check_state"], "checked_ok", "{ent}");
    assert_eq!(prov["conformance_state"], "check_failed", "{ent}");
    assert_eq!(
        prov["last_conformance_check"]["schema_ref"], "default@1.3.0",
        "{ent}"
    );

    let h1 = harness.call_tool("memstead_health", json!({ "include": ["checks"] }));
    let axis1 = &h1["structuredContent"]["checks"]["specs"];
    assert_eq!(axis1["checked_ok"], 1, "{h1}");
    assert_eq!(axis1["conformance"]["check_failed"], 1, "{h1}");
    assert_eq!(axis1["conformance"]["never_checked"], 0, "{h1}");

    // A content edit stales BOTH kinds' verdicts (hash moved).
    let hash = ent["structuredContent"]["_hash"]
        .as_str()
        .expect("entity serves _hash")
        .to_string();
    let upd = harness.call_tool(
        "memstead_update",
        json!({
            "id": "specs--kinded-claim",
            "sections": { "purpose": "P, revised." },
            "expected_hash": hash,
            "role": "author"
        }),
    );
    assert!(upd["isError"] != true, "{upd}");
    let ent2 = harness.call_tool(
        "memstead_entity",
        json!({ "id": "specs--kinded-claim", "include_provenance": true }),
    );
    let prov2 = &ent2["structuredContent"]["mutation_provenance"];
    assert_eq!(prov2["check_state"], "check_stale", "{ent2}");
    assert_eq!(prov2["conformance_state"], "check_stale", "{ent2}");
}

/// Pin: the retired
/// spellings are REFUSED, not accepted as synonyms.
///
/// An alias is the cheapest migration and it makes the defect permanent:
/// both spellings then live on in examples, transcripts and agent
/// memory forever. So every input that once said `type` (and, where the
/// near end is implied, `to`) must now refuse it — `deny_unknown_fields`
/// on the param structs is what does the refusing, and this test is what
/// notices if someone re-adds a `#[serde(alias = ...)]` to be helpful.
#[test]
fn retired_edge_spellings_are_refused_not_aliased() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("demo", "default@1.0.0")]);

    let mut harness = WireHarness::start(tmp.path());
    let (from, _) = create_and_get_id_hash(&mut harness, "Alias Source");
    let (to, _) = create_and_get_id_hash(&mut harness, "Alias Target");

    // relate: the pair keeps `from`/`to`, but `type` is retired.
    let result = harness.call_tool(
        "memstead_relate",
        json!({ "relations": [{ "from": from, "to": to, "type": "USES" }] }),
    );
    assert_eq!(
        result.get("isError").and_then(Value::as_bool),
        Some(true),
        "`type` must be refused on memstead_relate, never aliased: {result}"
    );

    // create: the near end is implied, so BOTH `to` and `type` are retired.
    let result = harness.call_tool(
        "memstead_create",
        json!({
            "title": "Alias Create",
            "entity_type": "spec",
            "mem": "demo",
            "sections": { "identity": "i", "purpose": "p" },
            "relations": [{ "to": to, "type": "USES" }],
        }),
    );
    assert_eq!(
        result.get("isError").and_then(Value::as_bool),
        Some(true),
        "`to`/`type` must be refused on memstead_create relations: {result}"
    );
}

/// Write one commit holding `first.md` to `refs/heads/<branch>` in the
/// workspace's mem-repo: the branch appearing with an entity, as a
/// `memstead push` / `pull` from another process lands it.
fn push_branch_with_one_entity(root: &Path, branch: &str) {
    let gitdir = root.join("mem-repo").join(".git");
    let repo = gix::open(&gitdir).expect("open mem-repo");
    let body = "---\ntype: spec\n---\n# First\n\n## Identity\n\nfirst.\n\n## Purpose\n\nexists.\n";
    let blob = repo.write_blob(body.as_bytes()).unwrap().detach();
    let mut editor = repo.empty_tree().edit().unwrap();
    editor
        .upsert("first.md", gix::objs::tree::EntryKind::Blob, blob)
        .unwrap();
    let tree = editor.write().unwrap().detach();
    let actor = gix::actor::Signature {
        name: "other-process".into(),
        email: "other@example.com".into(),
        time: gix::date::Time {
            seconds: 0,
            offset: 0,
        },
    };
    let mut buf = gix::date::parse::TimeBuf::default();
    let actor_ref = actor.to_ref(&mut buf);
    repo.commit_as(
        actor_ref,
        actor_ref,
        format!("refs/heads/{branch}").as_str(),
        "first entity",
        tree,
        Vec::<gix::ObjectId>::new(),
    )
    .unwrap();
}

fn unbacked_mems(body: &Value) -> Vec<(String, String)> {
    body.get("warnings")
        .and_then(Value::as_array)
        .map(|ws| {
            ws.iter()
                .filter(|w| w["code"] == "MOUNT_UNBACKED")
                .map(|w| {
                    (
                        w["details"]["mem"].as_str().unwrap_or("").to_string(),
                        w["details"]["reason"].as_str().unwrap_or("").to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The unbacked-mount probe reads the state the store serves from, on a
/// long-running server: a mem-branch mount whose branch is missing at
/// boot warns `MOUNT_UNBACKED` (`missing_ref`); when the branch arrives
/// with an entity from another process, the next `memstead_health` no
/// longer lists it, without a restart, and `memstead_search` on the mem
/// returns the entity. A branch that truly holds nothing keeps warning
/// (`empty`) in the same call.
#[test]
fn full_health_stops_reporting_a_branch_mount_unbacked_once_its_branch_appears() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(
        tmp.path(),
        &[("alpha", "default@1.0.0"), ("beta", "default@1.0.0")],
    );
    // The mount is declared, its branch has not arrived yet.
    {
        let repo = gix::open(tmp.path().join("mem-repo").join(".git")).unwrap();
        repo.find_reference("refs/heads/alpha")
            .expect("seeded alpha branch")
            .delete()
            .expect("drop the alpha branch before boot");
    }

    let mut harness = WireHarness::start(tmp.path());
    let before = harness.call_tool("memstead_health", json!({}));
    let _ = assert_success_envelope(&before);
    let before_body = before.get("structuredContent").expect("structuredContent");
    let before_unbacked = unbacked_mems(before_body);
    assert!(
        before_unbacked.contains(&("alpha".to_string(), "missing_ref".to_string())),
        "a missing branch warns at boot: {before_unbacked:?}"
    );
    assert!(
        before_unbacked.contains(&("beta".to_string(), "empty".to_string())),
        "an entity-less branch warns as empty: {before_unbacked:?}"
    );

    push_branch_with_one_entity(tmp.path(), "alpha");

    let after = harness.call_tool("memstead_health", json!({}));
    let _ = assert_success_envelope(&after);
    let after_body = after.get("structuredContent").expect("structuredContent");
    let after_unbacked = unbacked_mems(after_body);
    assert!(
        !after_unbacked.iter().any(|(mem, _)| mem == "alpha"),
        "a branch that appeared with an entity is not unbacked: {after_unbacked:?}"
    );
    assert!(
        after_unbacked.contains(&("beta".to_string(), "empty".to_string())),
        "the truly empty branch still warns: {after_unbacked:?}"
    );
    let reloaded = after_body["warnings"]
        .as_array()
        .map(|ws| {
            ws.iter()
                .any(|w| w["code"] == "MEM_RELOADED" && w["details"]["mem"] == "alpha")
        })
        .unwrap_or(false);
    assert!(reloaded, "the probe read the pushed ref: {after_body}");

    let search = harness.call_tool("memstead_search", json!({ "mem": "alpha" }));
    let _ = assert_success_envelope(&search);
    let hits: Vec<&str> = search["structuredContent"]["hits"]
        .as_array()
        .map(|h| h.iter().filter_map(|x| x["id"].as_str()).collect())
        .unwrap_or_default();
    assert_eq!(
        hits,
        vec!["alpha--first"],
        "the appeared branch's entity is served"
    );
}

// ---------------------------------------------------------------------------
// memstead_proposal_brief: the review brief of a fork over the wire
// ---------------------------------------------------------------------------

/// The success shape: markdown on the text channel, the JSON with the
/// four shas, the entries and the disposition skeleton as
/// `structuredContent`; and the two typed refusals the CLI shares,
/// `INVALID_INPUT` for a mem with no recorded origin and `UNKNOWN_MEM`
/// for a mem that is not mounted.
#[test]
fn full_memstead_proposal_brief_serves_markdown_and_the_json_skeleton() {
    let tmp = TempDir::new().unwrap();
    seed_full_workspace(tmp.path(), &[("alpha", "default@1.0.0")]);
    // The fork and its one added entity, through the engine before the
    // server boots: the fork is a lineage act the CLI owns.
    {
        let mut engine =
            memstead_git_branch::workspace_store::engine_from_workspace_root(tmp.path())
                .expect("engine boots");
        engine
            .create_entity(
                memstead_base::CreateEntityArgs {
                    anchors: Vec::new(),
                    mem: "alpha".to_string(),
                    title: "Alpha".to_string(),
                    entity_type: "spec".to_string(),
                    sections: [
                        ("identity".to_string(), "alpha stands".to_string()),
                        ("purpose".to_string(), "seed".to_string()),
                    ]
                    .into_iter()
                    .collect(),
                    metadata: Default::default(),
                    relations: Vec::new(),
                    dry_run: false,
                },
                memstead_base::vcs::Actor::Cli,
                None,
                None,
            )
            .expect("alpha lands");
        memstead_base::mem_management::fork_mem(
            &mut engine,
            memstead_base::mem_management::MemForkParams {
                source: "alpha".to_string(),
                sha: None,
                name: "alpha-fork".to_string(),
                remote: None,
                adopt: false,
                note: None,
                operator_mode: true,
                actor: memstead_base::vcs::Actor::Cli,
                client: None,
            },
        )
        .expect("fork lands");
        engine
            .create_entity(
                memstead_base::CreateEntityArgs {
                    anchors: Vec::new(),
                    mem: "alpha-fork".to_string(),
                    title: "Eta".to_string(),
                    entity_type: "spec".to_string(),
                    sections: [
                        ("identity".to_string(), "eta is new".to_string()),
                        ("purpose".to_string(), "a new card".to_string()),
                    ]
                    .into_iter()
                    .collect(),
                    metadata: Default::default(),
                    relations: Vec::new(),
                    dry_run: false,
                },
                memstead_base::vcs::Actor::Cli,
                None,
                None,
            )
            .expect("eta lands");
    }

    let mut harness = WireHarness::start(tmp.path());
    let result = harness.call_tool("memstead_proposal_brief", json!({ "fork": "alpha-fork" }));
    let text = assert_success_envelope(&result);
    assert!(
        text.starts_with("# Proposal brief: `alpha-fork` against `alpha`"),
        "{text}"
    );
    assert!(text.contains("## `eta`: added (Eta)"), "{text}");
    let structured = result
        .get("structuredContent")
        .expect("structuredContent carries the JSON brief");
    assert_eq!(structured["fork"], "alpha-fork");
    assert_eq!(structured["target"], "alpha");
    for key in ["ancestor", "base", "fork_tip", "target_tip"] {
        assert_eq!(
            structured[key].as_str().map(str::len),
            Some(40),
            "{key}: {structured}"
        );
    }
    assert_eq!(structured["entries"][0]["slug"], "eta");
    assert_eq!(structured["entries"][0]["status"], "added");
    assert_eq!(structured["entries"][0]["precheck"]["outcome"], "clean");
    assert_eq!(
        structured["dispositions"]["eta"]["accepts"],
        json!(["adopt", "adopt_with_changes", "reject"])
    );
    assert_eq!(structured["dispositions"]["eta"]["disposition"], "");

    // The refusals: the typed code, and a message naming the cause.
    let refusal = |result: &Value, code: &str, names: &str| {
        assert_eq!(
            result.get("isError").and_then(Value::as_bool),
            Some(true),
            "{result}"
        );
        let structured = result
            .get("structuredContent")
            .expect("structuredContent on the refusal");
        assert_eq!(structured["code"], code, "{structured}");
        let message = structured["message"].as_str().unwrap_or_default();
        assert!(message.contains(names), "{structured}");
    };
    let result = harness.call_tool("memstead_proposal_brief", json!({ "fork": "alpha" }));
    refusal(&result, "INVALID_INPUT", "forkedFrom");
    let result = harness.call_tool("memstead_proposal_brief", json!({ "fork": "nobody" }));
    refusal(&result, "UNKNOWN_MEM", "nobody");
}

/// Two things a mem delete never removes. In a folder workspace the
/// one mem's folder is the workspace's own directory, and the tool
/// used to remove it whole, with every unrelated file in it: the
/// engine refuses that. In a workspace that only mounts a branch of
/// another workspace's git directory the tool removed the branch
/// there: it refuses as CLI `mem delete` does. Operator mode included;
/// nothing changes. (A folder mem in a subfolder is still deleted with
/// its folder; the server's unit tests hold that.)
#[test]
fn mem_delete_removes_neither_the_workspace_directory_nor_another_stores_branch() {
    let tmp = TempDir::new().unwrap();

    // A folder workspace: one folder mem at the workspace's root.
    let solo = tmp.path().join("solo");
    std::fs::create_dir_all(solo.join(".memstead/state")).unwrap();
    std::fs::write(solo.join(".memstead/workspace.toml"), WORKSPACE_TOML_BODY).unwrap();
    std::fs::write(
        solo.join(".memstead/config.json"),
        "{\n  \"format\": 1,\n  \"schema\": \"default@1.3.0\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .unwrap();
    std::fs::write(
        solo.join(".memstead/state/mounts.json"),
        r#"{ "format": "memstead-mounts-3", "mounts": [ { "mem": "solo", "schema": "default@1.3.0", "storage": { "type": "folder", "path": "" }, "capability": "write", "lifecycle": "eager", "cross_linkable": true } ] }"#,
    )
    .unwrap();
    std::fs::write(solo.join("keep.txt"), "kept").unwrap();
    {
        let mut harness = WireHarness::start_with_args(&solo, &["--operator-mode"]);
        let del = harness.call_tool("memstead_mem_delete", json!({ "name": "solo" }));
        let printed = del.to_string();
        assert!(printed.contains("INVALID_INPUT"), "{del}");
        assert!(printed.contains("not its own to remove"), "{del}");
    }
    assert_eq!(
        std::fs::read_to_string(solo.join("keep.txt")).unwrap(),
        "kept"
    );
    assert!(solo.join(".memstead/config.json").exists());

    // A view: a workspace that mounts a branch of a store's git directory.
    let store = tmp.path().join("store");
    std::fs::create_dir_all(&store).unwrap();
    seed_full_workspace(&store, &[("demo", "default@1.0.0")]);
    let gitdir = store.join("mem-repo/.git").canonicalize().unwrap();
    let view = tmp.path().join("view");
    std::fs::create_dir_all(view.join(".memstead/state")).unwrap();
    std::fs::write(view.join(".memstead/workspace.toml"), WORKSPACE_TOML_BODY).unwrap();
    std::fs::write(
        view.join(".memstead/state/mounts.json"),
        json!({
            "format": "memstead-mounts-3",
            "mounts": [{
                "mem": "demo",
                "schema": "default@1.0.0",
                "storage": { "type": "git-branch", "gitdir": gitdir, "branch": "refs/heads/demo" },
                "capability": "write",
                "lifecycle": "eager",
                "cross_linkable": true
            }]
        })
        .to_string(),
    )
    .unwrap();
    let branch_tip = || {
        let out = Command::new("git")
            .arg("--git-dir")
            .arg(&gitdir)
            .args(["rev-parse", "--verify", "refs/heads/demo"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let before = branch_tip();
    assert!(!before.is_empty(), "the store carries the branch");
    {
        let mut harness = WireHarness::start_with_args(&view, &["--operator-mode"]);
        let del = harness.call_tool("memstead_mem_delete", json!({ "name": "demo" }));
        assert!(
            del.to_string().contains("UNSUPPORTED_WORKSPACE_SHAPE"),
            "{del}"
        );
        assert!(
            del.to_string().contains("no mem-repo of its own")
                && !del.to_string().contains("filesystem"),
            "the refusal names what is missing and no shape: {del}"
        );
    }
    assert_eq!(branch_tip(), before, "the store's branch stays");
}

/// The check rows a workspace holds for `mem`, in the transport form: the
/// lines of its ledger file, then the lines of the mem's checks ref in
/// the workspace's own mem-repo. `Err` when neither exists.
#[allow(dead_code)]
fn ledger_text(root: &std::path::Path, mem: &str) -> std::io::Result<String> {
    let file = std::fs::read_to_string(root.join(".memstead/state/checks/checks.jsonl"));
    let gitdir = root.join("mem-repo").join(".git");
    let from_ref = std::process::Command::new("git")
        .arg("--git-dir")
        .arg(&gitdir)
        .args(["show", &format!("refs/memstead/checks/{mem}:checks.jsonl")])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    match (file, from_ref) {
        (Err(e), None) => Err(e),
        (file, from_ref) => Ok(format!(
            "{}{}",
            file.unwrap_or_default(),
            from_ref.unwrap_or_default()
        )),
    }
}

/// A read says things about its targets in other mems, and those are
/// facts of the target's mem: a server that was running while another
/// process buried a target must not serve the citing entity as if
/// nothing had happened. The entity read probes the mems its edges
/// point into, and a mem-scoped health probes every mem, before
/// either answers. Before, both read the target's mem from the view
/// taken at boot: the edge carried no buried mark and the count of
/// entities citing the buried layer read zero.
#[test]
fn full_reads_see_a_target_another_process_buried_in_another_mem() {
    let tmp = TempDir::new().unwrap();
    let toml = format!("{WORKSPACE_TOML_BODY}\n[cross_mem_links]\nlinker = [\"target\"]\n");
    seed_full_workspace_with_toml(
        tmp.path(),
        &[("linker", "default@1.0.0"), ("target", "default@1.0.0")],
        &toml,
    );
    let create = |h: &mut WireHarness, mem: &str, title: &str| -> (String, String) {
        let r = h.call_tool(
            "memstead_create",
            json!({
                "mem": mem,
                "title": title,
                "entity_type": "spec",
                "sections": { "identity": "seed", "purpose": "seed" },
            }),
        );
        let body = &r["structuredContent"];
        (
            body["id"].as_str().expect("create returns id").to_string(),
            body["_hash"].as_str().expect("a hash").to_string(),
        )
    };
    // The writer buries a target and then cites it from the other mem.
    let bury_and_cite = |writer: &mut WireHarness, from: &str, to: &(String, String)| {
        let del = writer.call_tool(
            "memstead_delete",
            json!({ "id": to.0, "expected_hash": to.1 }),
        );
        assert_eq!(del["structuredContent"]["buried"], json!(true), "{del}");
        let rel = writer.call_tool(
            "memstead_relate",
            json!({ "relations": [{ "from": from, "to": to.0, "rel_type": "USES" }] }),
        );
        assert!(
            rel["structuredContent"]["results"][0]["to"].is_string(),
            "the edge to the buried entity lands: {rel}"
        );
    };

    let mut reader = WireHarness::start(tmp.path());
    let mut writer = WireHarness::start(tmp.path());
    let first = create(&mut writer, "target", "First goal");
    let second = create(&mut writer, "target", "Second goal");
    let (citer_one, _) = create(&mut writer, "linker", "Citer one");
    let (citer_two, _) = create(&mut writer, "linker", "Citer two");

    // The reader holds a view of both mems with every entity live.
    for id in [&first.0, &second.0, &citer_one, &citer_two] {
        let r = reader.call_tool("memstead_entity", json!({ "id": id }));
        let _ = assert_success_envelope(&r);
    }

    // The entity read.
    bury_and_cite(&mut writer, &citer_one, &first);
    let read = reader.call_tool("memstead_entity", json!({ "id": citer_one }));
    let _ = assert_success_envelope(&read);
    let row = read["structuredContent"]["relationships"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["target"] == json!(first.0)))
        .unwrap_or_else(|| panic!("the edge is listed: {read}"));
    assert_eq!(
        row["target_buried"],
        json!(true),
        "the reader marks a target a sibling process buried in another mem: {read}"
    );

    // The mem-scoped health reading.
    bury_and_cite(&mut writer, &citer_two, &second);
    let health = reader.call_tool(
        "memstead_health",
        json!({ "mem": "linker", "include": ["vital_signs", "dangling_links", "stubs"] }),
    );
    let _ = assert_success_envelope(&health);
    let body = &health["structuredContent"];
    assert_eq!(
        body["vital_signs"]["linker"]["citing_buried_entities"]["count"],
        json!(2),
        "both citers lean on the buried layer: {health}"
    );
    assert_eq!(body["dangling_links"], json!([]), "{health}");
    assert_eq!(body["stubs"], json!([]), "{health}");
}

/// Declared bounds over the wire: the schema reply carries the
/// declarations at both verbosities, the overview lists the count
/// bounds with their values, a write that leaves a bound at notice says
/// so, the entity read shows the entity's own, and the health axis
/// lists what stands. The same figures the CLI prints.
#[test]
fn declared_bounds_read_the_same_over_the_wire() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    let cli = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    assert!(
        cli.exists(),
        "memstead CLI binary not built — run the workspace test surface (run-tests.sh)"
    );
    let run = |args: &[&str]| {
        let out = Command::new(&cli)
            .current_dir(ws)
            .args(args)
            .arg("--quiet")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "memstead {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    run(&["mem-repo", "init", "."]);
    run(&["workspace", "allow-create", "--schema", "*", "*"]);
    run(&["schema", "new", "widgets"]);
    let append = |file: &str, text: &str| {
        let path = ws.join(file);
        let mut body = std::fs::read_to_string(&path).unwrap();
        body.push_str(text);
        std::fs::write(&path, body).unwrap();
    };
    append(
        "widgets/types/note.yaml",
        "bounds:
  - kind: entity_count
    thresholds:
      - { at_least: 2, level: notice }
      - { at_least: 4, level: warn }
  - kind: entity_tokens
    thresholds:
      - { at_least: 30, level: notice }
  - kind: edge_count
    relationships: [RELATES_TO]
    direction: out
    thresholds:
      - { at_least: 1, level: notice }
",
    );
    append(
        "widgets/schema.yaml",
        "bounds:
  - kind: entity_count
    thresholds:
      - { at_least: 3, level: notice }
",
    );
    run(&["schema", "install", "widgets"]);
    run(&["mem", "init", "kept", "--schema", "widgets@0.1.0"]);

    let mut server = WireHarness::start(ws);
    let approaching = |reply: &Value| -> Vec<(String, String, String)> {
        reply["structuredContent"]["warnings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|w| w["code"] == json!("BOUND_APPROACHING"))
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
    };
    let create = |server: &mut WireHarness, title: &str, summary: &str| -> Value {
        let reply = server.call_tool(
            "memstead_create",
            json!({
                "mem": "kept",
                "title": title,
                "entity_type": "note",
                "sections": { "summary": summary },
                "note": "seed",
            }),
        );
        let _ = assert_success_envelope(&reply);
        reply
    };

    // The schema reply, lite and full.
    for verbosity in ["lite", "full"] {
        let reply = server.call_tool(
            "memstead_schema",
            json!({ "name": "widgets@0.1.0", "verbosity": verbosity }),
        );
        let body = &reply["structuredContent"];
        assert_eq!(
            body["bounds"][0]["kind"],
            json!("entity_count"),
            "{verbosity}: the mem's bounds ride the reply: {reply}"
        );
        assert_eq!(
            body["bounds"][0]["thresholds"][0]["at_least"].to_string(),
            "3",
            "{verbosity}: a whole threshold is spelled as the value surfaces spell it: {reply}"
        );
        let types = if body["types"].is_null() {
            &body["types_summary"]
        } else {
            &body["types"]
        };
        let note = types
            .as_array()
            .and_then(|t| t.iter().find(|t| t["name"] == json!("note")))
            .unwrap_or_else(|| panic!("{reply}"));
        assert_eq!(
            note["bounds"].as_array().map(Vec::len),
            Some(3),
            "{verbosity}: the type's bounds ride the reply: {reply}"
        );
    }

    // Writes: silent below the first step, then each says what it left.
    assert!(approaching(&create(&mut server, "A", "One line.")).is_empty());
    let second = create(&mut server, "B", "One line.");
    assert_eq!(
        approaching(&second),
        vec![(
            "entity_count".to_string(),
            "notice".to_string(),
            "2".to_string()
        )],
        "{second}"
    );
    let related = server.call_tool(
        "memstead_relate",
        json!({ "relations": [{ "from": "kept--a", "to": "kept--b", "rel_type": "RELATES_TO" }], "note": "cite" }),
    );
    assert!(
        approaching(&related).contains(&(
            "edge_count".to_string(),
            "notice".to_string(),
            "1".to_string()
        )),
        "{related}"
    );
    // The list form of a relate, with more than one entry.
    let _ = create(&mut server, "C", "One line.");
    let listed = server.call_tool(
        "memstead_relate",
        json!({ "relations": [
            { "from": "kept--b", "to": "kept--a", "rel_type": "RELATES_TO" },
            { "from": "kept--b", "to": "kept--c", "rel_type": "RELATES_TO" },
        ], "note": "cite" }),
    );
    assert!(
        approaching(&listed).contains(&(
            "edge_count".to_string(),
            "notice".to_string(),
            "2".to_string()
        )),
        "a relate of several edges says what it left: {listed}"
    );
    let hash = server.call_tool("memstead_entity", json!({ "id": "kept--b" }))["structuredContent"]
        ["_hash"]
        .as_str()
        .unwrap()
        .to_string();
    let grown = server.call_tool(
        "memstead_update",
        json!({
            "id": "kept--b",
            "expected_hash": hash,
            "sections": { "summary": "A line that says a good deal more than the first one did, so that the entity grows past thirty tokens in its body and the bound on its size is reached by it." },
            "note": "grow",
        }),
    );
    let said = approaching(&grown);
    let tokens = said
        .iter()
        .find(|(kind, _, _)| kind == "entity_tokens")
        .map(|(_, _, value)| value.clone())
        .unwrap_or_else(|| panic!("the update says the entity's size: {grown}"));

    // The entity read: the same figure, on both channels, and it is the
    // figure the CLI's read states.
    let read = server.call_tool("memstead_entity", json!({ "id": "kept--b" }));
    let own = read["structuredContent"]["_bounds"]
        .as_array()
        .unwrap_or_else(|| panic!("{read}"));
    assert_eq!(own[0]["kind"], json!("entity_tokens"));
    assert_eq!(own[0]["value"].to_string(), tokens);
    let text = read["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        text.contains(&format!("_tokens: {tokens}"))
            && text.contains(&format!("entity_tokens on kept--b: {tokens} ")),
        "{text}"
    );
    assert!(
        run(&["entity", "kept--b"]).contains(&format!("_tokens: {tokens}")),
        "the CLI's read states the same figure"
    );

    // The overview and the health axis, against the CLI's.
    let overview = server.call_tool("memstead_overview", json!({}));
    let text = overview["content"][0]["text"].as_str().unwrap_or_default();
    for line in [
        "- **Bound:** entity_count of kept: 3 (notice from 3), step notice",
        "- **Bound:** entity_count of type note in kept: 3 (notice from 2, warn from 4), step notice",
    ] {
        assert!(text.contains(line), "the overview says `{line}`: {text}");
        assert!(run(&["overview"]).contains(line), "and so does the CLI's");
    }
    let health = server.call_tool("memstead_health", json!({ "include": ["bounds"] }));
    let axis = &health["structuredContent"]["bounds"];
    assert_eq!(axis["counts"]["notice"], json!(5), "{health}");
    let from_cli: Value =
        serde_json::from_str(&run(&["health", "--include", "bounds", "--json"])).unwrap();
    assert_eq!(axis, &from_cli["bounds"], "one axis on both surfaces");

    // The text channel carries the axis too, also where the reply goes
    // to markdown (a chunked read).
    let chunked = server.call_tool(
        "memstead_health",
        json!({ "include": ["bounds"], "chunk": 1 }),
    );
    let text = chunked["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        text.contains("## Bounds (notice 5, warn 0)")
            && text.contains(
                "- entity_count of type note in kept: 3 (notice from 2, warn from 4), step notice"
            ),
        "the health text lists the bounds: {text}"
    );
}

/// A running server reads a mem's check rows again when anything they
/// are read from changed, not only the branch-named ref: an earlier
/// engine kept rows on a ref named after a mount, and a mount of that
/// name added while the server runs brings those rows into the mem's
/// record.
#[test]
fn a_running_server_reads_the_rows_of_a_mount_name_added_while_it_runs() {
    use memstead_base::WorkspaceStoreAdapter;

    let tmp = TempDir::new().unwrap();
    seed_full_workspace_with_toml(
        tmp.path(),
        &[("target", "default@1.0.0")],
        WORKSPACE_TOML_BODY,
    );
    let repo = tmp.path().join("mem-repo");
    let git = |args: &[&str], index: Option<&Path>| -> String {
        let mut cmd = std::process::Command::new("git");
        cmd.arg("-C").arg(&repo).args(args);
        if let Some(index) = index {
            cmd.env("GIT_INDEX_FILE", index);
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let state_of = |reader: &mut WireHarness, id: &str| -> Value {
        let read = reader.call_tool(
            "memstead_entity",
            json!({ "id": id, "include_provenance": true }),
        );
        let _ = assert_success_envelope(&read);
        read["structuredContent"]["mutation_provenance"]["check_state"].clone()
    };

    let mut reader = WireHarness::start(tmp.path());
    let mut writer = WireHarness::start(tmp.path());
    let created = writer.call_tool(
        "memstead_create",
        json!({
            "mem": "target",
            "title": "Goal",
            "entity_type": "spec",
            "sections": { "identity": "seed", "purpose": "seed" },
            "identity": "writer-w",
            "role": "author",
        }),
    );
    let id = created["structuredContent"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{created}"))
        .to_string();
    let checked = writer.call_tool(
        "memstead_check",
        json!({ "entity": id, "verdict": "ok", "method": "read", "identity": "checker-b", "role": "checker" }),
    );
    let _ = assert_success_envelope(&checked);
    // The reader has read the mem's rows.
    assert_eq!(state_of(&mut reader, &id), json!("checked_ok"));

    // A later failed check on a ref named after the mount `alias`, as an
    // engine before the branch-named ref left it.
    let tip = git(&["rev-parse", "refs/memstead/checks/target"], None);
    let file = git(&["ls-tree", "--name-only", &tip], None);
    let stored = git(&["show", &format!("{tip}:{file}")], None);
    let mut row: Value = serde_json::from_str(stored.lines().next().unwrap()).unwrap();
    row["entity"] = json!(id.replace("target--", "alias--"));
    row["verdict"] = json!("failed");
    row["identity"] = json!("checker-c");
    row["ts"] = json!(row["ts"].as_u64().unwrap() + 5);
    let line = tmp.path().join("row");
    std::fs::write(&line, format!("{row}\n")).unwrap();
    let blob = git(&["hash-object", "-w", line.to_str().unwrap()], None);
    let index = tmp.path().join("index");
    git(
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("100644,{blob},{file}"),
        ],
        Some(&index),
    );
    let tree = git(&["write-tree"], Some(&index));
    let commit = git(
        &[
            "-c",
            "user.name=earlier",
            "-c",
            "user.email=earlier@example.invalid",
            "commit-tree",
            &tree,
            "-m",
            "rows under the mount's name",
        ],
        None,
    );
    git(&["update-ref", "refs/memstead/checks/alias", &commit], None);

    // The branch is mounted under the second name while the reader runs.
    let store = memstead_base::FileWorkspaceStore::new();
    let mut workspace = store.load(tmp.path()).unwrap();
    let mut alias = workspace.mounts[0].clone();
    alias.mem = "alias".to_string();
    workspace.mounts.push(alias);
    store.save_state(tmp.path(), &workspace).unwrap();

    assert_eq!(
        state_of(&mut reader, &id),
        json!("check_failed"),
        "the reader reads the rows the new mount name brings"
    );
}

/// A running server reloads one mem at a time. A citing mem that is
/// parsed before the server has caught up with the target's mem scans
/// its body links against a view that does not hold the target yet,
/// and the warning that the target "is missing" must not outlive the
/// reload that brings the target in, live or buried.
#[test]
fn a_running_server_drops_the_missing_target_warning_once_the_target_is_known() {
    let tmp = TempDir::new().unwrap();
    let toml = format!("{WORKSPACE_TOML_BODY}\n[cross_mem_links]\nlinker = [\"target\"]\n");
    // The citing mem is mounted before the mem it cites into.
    seed_full_workspace_with_toml(
        tmp.path(),
        &[("linker", "default@1.0.0"), ("target", "default@1.0.0")],
        &toml,
    );
    let create = |h: &mut WireHarness, mem: &str, title: &str, purpose: &str| -> (String, String) {
        let r = h.call_tool(
            "memstead_create",
            json!({
                "mem": mem,
                "title": title,
                "entity_type": "spec",
                "sections": { "identity": "seed", "purpose": purpose },
            }),
        );
        let body = &r["structuredContent"];
        (
            body["id"]
                .as_str()
                .unwrap_or_else(|| panic!("create returns id: {r}"))
                .to_string(),
            body["_hash"].as_str().expect("a hash").to_string(),
        )
    };
    let health_of_linker = |reader: &mut WireHarness| -> Value {
        let health = reader.call_tool(
            "memstead_health",
            json!({ "mem": "linker", "include": ["vital_signs", "dangling_links"] }),
        );
        let _ = assert_success_envelope(&health);
        health
    };

    let mut reader = WireHarness::start(tmp.path());
    let mut writer = WireHarness::start(tmp.path());
    let _ = health_of_linker(&mut reader);

    // A live target the reader has not seen, cited from the other mem.
    let live = create(&mut writer, "target", "Live goal", "seed");
    let _ = create(
        &mut writer,
        "linker",
        "Citer of the live one",
        &format!("Cites [[{}]].", live.0),
    );
    let health = health_of_linker(&mut reader);
    assert!(
        !health.to_string().contains("SUSPICIOUS_NESTED_PREFIX"),
        "the target is there: {health}"
    );

    // A target created and buried between two looks of the reader, and
    // cited from the other mem after the burial.
    let gone = create(&mut writer, "target", "Gone goal", "seed");
    let del = writer.call_tool(
        "memstead_delete",
        json!({ "id": gone.0, "expected_hash": gone.1 }),
    );
    assert_eq!(del["structuredContent"]["buried"], json!(true), "{del}");
    let _ = create(
        &mut writer,
        "linker",
        "Citer of the buried one",
        &format!("Cites [[{}]].", gone.0),
    );
    let health = health_of_linker(&mut reader);
    assert!(
        !health.to_string().contains("SUSPICIOUS_NESTED_PREFIX"),
        "a link to a buried entity resolves: {health}"
    );
    assert_eq!(
        health["structuredContent"]["vital_signs"]["linker"]["citing_buried_entities"]["count"],
        json!(1),
        "{health}"
    );
    assert_eq!(
        health["structuredContent"]["dangling_links"],
        json!([]),
        "{health}"
    );
}

/// The limit of a declared bound over the wire: each write tool refuses
/// growth past it with `BOUND_EXCEEDED` and the details the CLI prints,
/// its rehearsal answers with the same envelope, nothing lands, and a
/// long-running server judges on what a sibling process wrote.
#[test]
fn a_write_past_a_declared_limit_is_refused_over_the_wire() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    let cli = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    assert!(
        cli.exists(),
        "memstead CLI binary not built — run the workspace test surface (run-tests.sh)"
    );
    let run = |args: &[&str]| {
        let out = Command::new(&cli)
            .current_dir(ws)
            .args(args)
            .arg("--quiet")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "memstead {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    run(&["mem-repo", "init", "."]);
    run(&["workspace", "allow-create", "--schema", "*", "*"]);
    run(&["schema", "new", "widgets"]);
    let note = ws.join("widgets/types/note.yaml");
    let mut body = std::fs::read_to_string(&note).unwrap();
    body.push_str(
        "bounds:
  - kind: entity_count
    thresholds:
      - { at_least: 3, level: warn }
    limit: 3
  - kind: entity_tokens
    limit: 30
  - kind: edge_count
    relationships: [RELATES_TO]
    direction: out
    limit: 1
",
    );
    std::fs::write(&note, body).unwrap();
    run(&["schema", "install", "widgets"]);
    run(&["mem", "init", "kept", "--schema", "widgets@0.1.0"]);

    let mut server = WireHarness::start(ws);
    let create_args = |title: &str| {
        json!({
            "mem": "kept",
            "title": title,
            "entity_type": "note",
            "sections": { "summary": "One line." },
            "note": "seed",
        })
    };
    for title in ["A", "B", "C"] {
        let reply = server.call_tool("memstead_create", create_args(title));
        let _ = assert_success_envelope(&reply);
    }
    // The limit rides the schema reply and the overview before any write.
    let schema = server.call_tool(
        "memstead_schema",
        json!({ "name": "widgets@0.1.0", "verbosity": "lite" }),
    );
    assert!(
        schema["structuredContent"]
            .to_string()
            .contains("\"limit\":3"),
        "the schema reply carries the limit: {schema}"
    );
    let overview = server.call_tool("memstead_overview", json!({}));
    assert!(
        overview["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("entity_count of type note in kept: 3 (warn from 3, limit 3), step warn"),
        "{overview}"
    );

    // What a refusal is: the code, the details, and an error envelope.
    let exceeded = |reply: &Value, kind: &str| -> Value {
        assert_eq!(reply["isError"], json!(true), "{reply}");
        let body = &reply["structuredContent"];
        assert_eq!(body["code"], json!("BOUND_EXCEEDED"), "{reply}");
        let d = &body["details"];
        assert_eq!(d["kind"], json!(kind), "{reply}");
        for key in ["scope", "limit", "value_after", "exits"] {
            assert!(!d[key].is_null(), "the refusal names `{key}`: {reply}");
        }
        assert!(
            d.as_object().unwrap().contains_key("value_before"),
            "{reply}"
        );
        body.clone()
    };
    let hash_of = |server: &mut WireHarness, id: &str| -> String {
        server.call_tool("memstead_entity", json!({ "id": id }))["structuredContent"]["_hash"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let before = hash_of(&mut server, "kept--a");

    // memstead_create, and its rehearsal.
    let real = server.call_tool("memstead_create", create_args("D"));
    let body = exceeded(&real, "entity_count");
    assert_eq!(body["details"]["exits"], json!(["remove_entities"]));
    let mut rehearsal = create_args("D");
    rehearsal["dry_run"] = json!(true);
    assert_eq!(
        server.call_tool("memstead_create", rehearsal)["structuredContent"],
        body,
        "the rehearsal answers with the real call's envelope"
    );

    // memstead_update.
    let long = "A line that says a good deal more than the first one did, so that the entity \
                grows past thirty tokens in its body and the limit on its size is passed by it.";
    let update = |server: &mut WireHarness, dry_run: bool| {
        let hash = server.call_tool("memstead_entity", json!({ "id": "kept--a" }))
            ["structuredContent"]["_hash"]
            .as_str()
            .unwrap()
            .to_string();
        server.call_tool(
            "memstead_update",
            json!({
                "id": "kept--a",
                "expected_hash": hash,
                "sections": { "summary": long },
                "note": "grow",
                "dry_run": dry_run,
            }),
        )
    };
    let real = update(&mut server, false);
    let body = exceeded(&real, "entity_tokens");
    assert_eq!(body["details"]["scope"]["entity"], json!("kept--a"));
    assert_eq!(update(&mut server, true)["structuredContent"], body);

    // memstead_relate, one entry and the list form.
    let relate = |server: &mut WireHarness, pairs: &[(&str, &str)], dry_run: bool| {
        let relations: Vec<Value> = pairs
            .iter()
            .map(|(from, to)| json!({ "from": from, "to": to, "rel_type": "RELATES_TO" }))
            .collect();
        server.call_tool(
            "memstead_relate",
            json!({ "relations": relations, "note": "cite", "dry_run": dry_run }),
        )
    };
    let first = relate(&mut server, &[("kept--b", "kept--a")], false);
    let _ = assert_success_envelope(&first);
    let real = relate(&mut server, &[("kept--b", "kept--c")], false);
    let body = exceeded(&real, "edge_count");
    assert_eq!(body["details"]["scope"]["entity"], json!("kept--b"));
    assert_eq!(body["details"]["exits"], json!(["remove_edges"]));
    assert_eq!(
        relate(&mut server, &[("kept--b", "kept--c")], true)["structuredContent"],
        body
    );
    let listed = relate(
        &mut server,
        &[("kept--c", "kept--a"), ("kept--c", "kept--b")],
        false,
    );
    exceeded(&listed, "edge_count");
    assert!(
        hash_of(&mut server, "kept--c") == {
            // The list was refused whole: its first entry did not land.
            let read = server.call_tool(
                "memstead_entity",
                json!({ "id": "kept--c", "include_relations": true }),
            );
            assert!(
                !read["structuredContent"]["relationships"]
                    .to_string()
                    .contains("kept--a"),
                "{read}"
            );
            read["structuredContent"]["_hash"]
                .as_str()
                .unwrap()
                .to_string()
        }
    );

    // Nothing landed on the refusals of the create and the update.
    assert_eq!(hash_of(&mut server, "kept--a"), before);

    // A sibling process makes room; the running server's next create
    // is judged on what stands now and lands.
    run(&[
        "relate",
        "kept--b",
        "RELATES_TO",
        "kept--a",
        "--remove",
        "--note",
        "room",
    ]);
    run(&["delete", "kept--c", "--note", "room"]);
    let landed = server.call_tool("memstead_create", create_args("D"));
    let _ = assert_success_envelope(&landed);
    // And a sibling's create fills the mem again for the server.
    run(&["delete", "kept--d", "--note", "room"]);
    run(&[
        "create",
        "--mem",
        "kept",
        "--type",
        "note",
        "--title",
        "E",
        "--section",
        "summary=One line.",
        "--note",
        "seed",
    ]);
    exceeded(
        &server.call_tool("memstead_create", create_args("F")),
        "entity_count",
    );

    // A switch to lower limits leaves the mem above them. No reader
    // refuses or degrades on that, and the surfaces say `over`.
    let lowered = std::fs::read_to_string(&note)
        .unwrap()
        .replace("at_least: 3", "at_least: 1")
        .replace("limit: 3", "limit: 1");
    std::fs::write(&note, lowered).unwrap();
    let manifest = ws.join("widgets/schema.yaml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, text.replace("version: 0.1.0", "version: 0.2.0")).unwrap();
    run(&["schema", "install", "widgets"]);
    run(&["mem", "set-schema", "kept", "widgets@0.2.0"]);
    let head = server.call_tool(
        "memstead_changes_since",
        json!({ "mem": "kept", "since": "4b825dc642cb6eb9a060e54bf8d69288fbee4904" }),
    );
    let _ = assert_success_envelope(&head);
    let head = head["structuredContent"]["head"]
        .as_str()
        .unwrap()
        .to_string();
    for (tool, args) in [
        (
            "memstead_entity",
            json!({ "id": "kept--a", "include_provenance": true, "include_relations": true }),
        ),
        (
            "memstead_search",
            json!({ "query": { "any": ["line"] }, "include_buried": true }),
        ),
        ("memstead_overview", json!({})),
        ("memstead_health", json!({ "include": ["bounds"] })),
        ("memstead_schema", json!({ "name": "widgets@0.2.0" })),
        (
            "memstead_changes_since",
            json!({ "mem": "kept", "since": head }),
        ),
        (
            "memstead_diff",
            json!({ "mem": "kept", "ref_a": head, "ref_b": head }),
        ),
    ] {
        let reply = server.call_tool(tool, args);
        let _ = assert_success_envelope(&reply);
        if tool == "memstead_overview" {
            assert!(
                reply["content"][0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("(warn from 1, limit 1), step over"),
                "{reply}"
            );
        }
        if tool == "memstead_health" {
            assert!(
                reply["structuredContent"]["bounds"]["counts"]["over"]
                    .as_u64()
                    .is_some_and(|n| n >= 1),
                "{reply}"
            );
        }
    }
}

/// The generator of the run at real size: one batch-create payload of
/// `count` entities of `kind`, numbered from `first`, each with one
/// plain sentence and, where `target` names one, a `RELATES_TO` edge.
/// The tree holds this function and no generated entity file.
fn generated_batch(
    kind: &str,
    first: usize,
    count: usize,
    target: impl Fn(usize) -> Option<String>,
) -> String {
    let creates: Vec<Value> = (first..first + count)
        .map(|n| {
            let mut entity = json!({
                "mem": "big",
                "title": format!("{}{} {n:04}", kind[..1].to_uppercase(), &kind[1..]),
                "entity_type": kind,
                "sections": {
                    "summary": format!(
                        "Entry {n} of the generated fixture. It holds one plain sentence."
                    )
                },
                "note": "generated",
            });
            if let Some(target) = target(n) {
                entity["relations"] = json!([{ "target": target, "rel_type": "RELATES_TO" }]);
            }
            entity
        })
        .collect();
    json!({ "creates": creates }).to_string()
}

/// One CLI call in `ws` that must land: its stdout and stderr.
fn cli_lands(cli: &Path, ws: &Path, args: &[&str]) -> String {
    let out = Command::new(cli)
        .current_dir(ws)
        .args(args)
        .arg("--quiet")
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "memstead {}: {text}", args.join(" "));
    text
}

/// The package of the run at real size, scaffolded into `ws/widgets`
/// and installed: `note` with a check gated burial policy, a section
/// limit and an edge-count limit, `task` with an entity-size limit and
/// `log`, both free to be buried while cited, and a count bound on the
/// mem at `count` (notice, warn, limit).
fn generated_package(cli: &Path, ws: &Path, count: (u64, u64, u64)) {
    let (notice, warn, limit) = count;
    cli_lands(cli, ws, &["schema", "new", "widgets"]);
    let note = ws.join("widgets/types/note.yaml");
    let base = std::fs::read_to_string(&note).unwrap();
    std::fs::write(
        &note,
        format!(
            "{base}burial:\n  cited: check\n  check_kind: x-burial\nbounds:\n  - kind: section_tokens\n    section: summary\n    limit: 60\n  - kind: edge_count\n    relationships: [RELATES_TO]\n    direction: out\n    thresholds:\n      - {{ at_least: 2, level: notice }}\n      - {{ at_least: 3, level: warn }}\n    limit: 4\n"
        ),
    )
    .unwrap();
    std::fs::write(
        ws.join("widgets/types/task.yaml"),
        format!(
            "{}burial:\n  cited: allow\nbounds:\n  - kind: entity_tokens\n    thresholds:\n      - {{ at_least: 40, level: notice }}\n      - {{ at_least: 55, level: warn }}\n    limit: 70\n",
            base.replace("name: note", "name: task")
        ),
    )
    .unwrap();
    std::fs::write(
        ws.join("widgets/types/log.yaml"),
        format!(
            "{}burial:\n  cited: allow\n",
            base.replace("name: note", "name: log")
        ),
    )
    .unwrap();
    let manifest = ws.join("widgets/schema.yaml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        format!(
            "{}bounds:\n  - kind: entity_count\n    thresholds:\n      - {{ at_least: {notice}, level: notice }}\n      - {{ at_least: {warn}, level: warn }}\n    limit: {limit}\n",
            text.replace("types:\n  - note\n", "types:\n  - note\n  - task\n  - log\n")
        ),
    )
    .unwrap();
    cli_lands(cli, ws, &["schema", "install", "widgets"]);
}

/// Land one batch-create payload under the identity `author-a1`.
fn land_generated(cli: &Path, ws: &Path, body: String) {
    let path = ws.join("generated.json");
    std::fs::write(&path, body).unwrap();
    cli_lands(
        cli,
        ws,
        &[
            "batch-create",
            "--from",
            path.to_str().unwrap(),
            "--identity",
            "author-a1",
            "--role",
            "author",
        ],
    );
    std::fs::remove_file(&path).unwrap();
}

/// The generated mem of the run at real size, in the empty folder
/// `ws`: a mem-repo, the package with its count bound at 3010, 3020
/// and 3030, and the mem `big` of 2,000 notes, 700 tasks and 300 logs.
/// Every tenth note points at the next one, and each task and each log
/// points at the note of its number.
fn generated_mem(cli: &Path, ws: &Path) {
    let note_id = |n: usize| format!("big--note-{n:04}");
    cli_lands(cli, ws, &["mem-repo", "init", "."]);
    cli_lands(
        cli,
        ws,
        &["workspace", "allow-create", "--schema", "*", "*"],
    );
    generated_package(cli, ws, (3010, 3020, 3030));
    cli_lands(
        cli,
        ws,
        &["mem", "init", "big", "--schema", "widgets@0.1.0"],
    );
    for part in 0..4 {
        land_generated(
            cli,
            ws,
            generated_batch("note", part * 500 + 1, 500, |n| {
                (n % 10 == 0 && n < 2000).then(|| note_id(n + 1))
            }),
        );
    }
    land_generated(
        cli,
        ws,
        generated_batch("task", 1, 500, |n| Some(note_id(n))),
    );
    land_generated(
        cli,
        ws,
        generated_batch("task", 501, 200, |n| Some(note_id(n))),
    );
    land_generated(
        cli,
        ws,
        generated_batch("log", 1, 300, |n| Some(note_id(n))),
    );
}

/// The run at real size: a generated git-branch mem of 3,000 entities
/// of three types joined by edges, on a schema with a count limit, a
/// token limit, a section limit, an edge-count limit and a check gated
/// burial policy. One scripted run through the built binaries, over the
/// CLI and over MCP, fills it to notice, to warn and to the limit, is
/// refused there, makes room by burying and writes again. The run's
/// transcript goes to stdout, and to the file `MEMSTEAD_REAL_SIZE_TRANSCRIPT`
/// names when it is set.
#[test]
fn the_run_at_real_size_passes_on_a_generated_fixture() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    let cli = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    assert!(
        cli.exists(),
        "memstead CLI binary not built — run the workspace test surface (run-tests.sh)"
    );
    let transcript = std::cell::RefCell::new(Vec::<String>::new());
    let say = |line: String| transcript.borrow_mut().push(line);
    // One CLI call: whether it landed, and its output.
    let call = |args: &[&str]| -> (bool, String) {
        let out = Command::new(&cli)
            .current_dir(ws)
            .args(args)
            .arg("--quiet")
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).to_string()
                + &String::from_utf8_lossy(&out.stderr),
        )
    };
    let run = |args: &[&str]| -> String {
        let (landed, text) = call(args);
        assert!(landed, "memstead {}: {text}", args.join(" "));
        text
    };
    // The first JSON document a `--json` call printed.
    let reply = |args: &[&str]| -> (bool, Value) {
        let mut all = args.to_vec();
        all.push("--json");
        let (landed, text) = call(&all);
        let start = text
            .find('{')
            .unwrap_or_else(|| panic!("no JSON from memstead {}: {text}", args.join(" ")));
        let value = serde_json::Deserializer::from_str(&text[start..])
            .into_iter::<Value>()
            .next()
            .unwrap()
            .unwrap_or_else(|e| panic!("{e}: {text}"));
        (landed, value)
    };
    // The bound warnings of a reply, as `kind value step`.
    // One reading in the words every text surface uses, built from its
    // wire form: kind, scope, value, steps, limit and step.
    let line_of = |b: &Value| -> String {
        let scope = &b["scope"];
        let mut about = b["kind"].as_str().unwrap().to_string();
        if let Some(section) = scope["section"].as_str() {
            about.push_str(&format!(" of section {section}"));
        }
        if let Some(rels) = scope["relationships"].as_array() {
            let names: Vec<&str> = rels.iter().filter_map(|r| r.as_str()).collect();
            about.push_str(&format!(
                " of {} {}",
                names.join("/"),
                scope["direction"].as_str().unwrap_or("out")
            ));
        }
        let of = match (scope["entity"].as_str(), scope["type"].as_str()) {
            (Some(entity), _) => format!("on {entity}"),
            (None, Some(kind)) => format!("of type {kind} in {}", scope["mem"].as_str().unwrap()),
            (None, None) => format!("of {}", scope["mem"].as_str().unwrap()),
        };
        let mut steps: Vec<String> = b["thresholds"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| format!("{} from {}", t["level"].as_str().unwrap(), t["at_least"]))
            .collect();
        if !b["limit"].is_null() {
            steps.push(format!("limit {}", b["limit"]));
        }
        format!(
            "{about} {of}: {} ({}), step {}",
            b["value"],
            steps.join(", "),
            b["step"].as_str().unwrap()
        )
    };
    // The bound warnings of a reply, each as the line its details make.
    let announced = |body: &Value| -> Vec<String> {
        body["warnings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|w| w["code"] == json!("BOUND_APPROACHING"))
            .map(|w| line_of(&w["details"]))
            .collect()
    };
    // What each bound of the run reads when it stands at a value and a
    // step: the whole line, with the declared steps and the limit.
    let count_line = |value: u64, step: &str| {
        format!(
            "entity_count of big: {value} (notice from 3010, warn from 3020, limit 3030), step {step}"
        )
    };
    let task_line = |value: u64, step: &str| {
        format!(
            "entity_tokens on big--task-0001: {value} (notice from 40, warn from 55, limit 70), step {step}"
        )
    };
    let edges_line = |value: u64, step: &str| {
        format!(
            "edge_count of RELATES_TO out on big--note-0002: {value} (notice from 2, warn from 3, limit 4), step {step}"
        )
    };
    // A refusal at a limit, held whole: its code, its details as one
    // object (kind, scope, limit, the value the bound stood at, the
    // value the write would have left, the exits) and its message as
    // one sentence. Nothing of it is compared in part.
    let refused = |body: &Value,
                   about: &str,
                   scope: Value,
                   held: (u64, u64, u64),
                   exits: &[&str]|
     -> String {
        let kind = about.split(' ').next().unwrap();
        let (before, after, limit) = held;
        assert_eq!(body["code"], json!("BOUND_EXCEEDED"), "{body}");
        assert_eq!(
            body["details"],
            json!({
                "kind": kind,
                "scope": scope,
                "limit": limit,
                "value_before": before,
                "value_after": after,
                "exits": exits,
            }),
            "the refusal's details, whole: {body}"
        );
        assert_eq!(
            body["message"].as_str().unwrap_or_default(),
            format!(
                "this write would take {about} to {after}, above its limit of {limit} (it stands \
                 at {before}); nothing was written. Ways out: {}. The standing is read \
                 beforehand: counts and totals in the overview's entry for the mem, an entity's \
                 own measured bounds on its read, every declared limit in the schema reply",
                exits.join(", ")
            ),
            "the refusal's message, whole"
        );
        format!(
            "BOUND_EXCEEDED {kind}: {before} -> {after}, limit {limit}, exits {}",
            json!(exits)
        )
    };

    // What a refusal says, on either surface. (A running server adds
    // its notice of a sibling's write beside it; that is not part of it.)
    let envelope = |body: &Value| {
        (
            body["code"].clone(),
            body["details"].clone(),
            body["message"].clone(),
        )
    };

    // ---- The schema (three types, the limits, the burial policy) and
    // the generated mem: 2,000 notes, 700 tasks, 300 logs ----
    generated_mem(&cli, ws);
    let note_id = |n: usize| format!("big--note-{n:04}");
    let batch = |name: &str, body: String| {
        let path = ws.join(name);
        std::fs::write(&path, body).unwrap();
        let (landed, body) = reply(&[
            "batch-create",
            "--from",
            path.to_str().unwrap(),
            "--identity",
            "author-a1",
            "--role",
            "author",
        ]);
        std::fs::remove_file(&path).unwrap();
        assert!(landed, "{body}");
        body
    };
    let total = |r: &Value| r["_total"].as_u64().unwrap();
    let count_of =
        |kind: &str| total(&reply(&["list", "--mem", "big", "--type", kind, "--limit", "1"]).1);
    assert_eq!(
        (count_of("note"), count_of("task"), count_of("log")),
        (2000, 700, 300)
    );
    let status = reply(&["status"]).1;
    assert_eq!(
        (
            status["total_nodes"].as_u64(),
            status["total_edges"].as_u64()
        ),
        (Some(3000), Some(1199)),
        "{status}"
    );
    say("generated: 3000 entities (2000 note, 700 task, 300 log), 1199 edges, one mem `big` on a git branch".into());

    let mut server = WireHarness::start(ws);
    let tool = |server: &mut WireHarness, name: &str, args: Value| -> Value {
        server.call_tool(name, args)
    };
    let bound_line = |text: &str, about: &str| -> String {
        text.lines()
            .find(|l| l.contains(about))
            .unwrap_or_else(|| panic!("no line about `{about}` in: {text}"))
            .trim()
            .trim_start_matches("- ")
            .to_string()
    };
    // A line a surface shows, held whole against what the mem stands
    // at: value, steps, limit and step. A line that is there and says
    // something else is no announcement found.
    let exact = |line: String, expected: String| -> String {
        assert_eq!(
            line.trim_start_matches("**Bound:** "),
            expected,
            "the surface shows the reading as it stands"
        );
        line
    };
    // The value a write reply announced for a kind.
    let value_said = |said: &[String], kind: &str| -> u64 {
        said.iter()
            .find(|s| s.starts_with(kind))
            .and_then(|s| s.split(": ").nth(1))
            .and_then(|s| s.split(' ').next())
            .unwrap_or_else(|| panic!("no {kind} in {said:?}"))
            .parse()
            .unwrap()
    };
    let overview_line = |server: &mut WireHarness| -> String {
        let cli_line = bound_line(&run(&["overview", "--mem", "big"]), "entity_count of big");
        let wire = tool(server, "memstead_overview", json!({ "mem": "big" }));
        let wire_line = bound_line(
            wire["content"][0]["text"].as_str().unwrap_or_default(),
            "entity_count of big",
        );
        assert_eq!(
            cli_line, wire_line,
            "the overview reads the same on both surfaces"
        );
        cli_line
    };
    let axis_line = |server: &mut WireHarness, about: &str| -> String {
        let cli_line = bound_line(
            &run(&["health", "--include", "bounds", "--mem", "big"]),
            about,
        );
        let wire = tool(
            server,
            "memstead_health",
            json!({ "include": ["bounds"], "mem": "big" }),
        );
        // The same reading over MCP: the line its wire form makes is
        // the CLI's line, steps and limit included.
        let listed = wire["structuredContent"]["bounds"]["bounds"]
            .as_array()
            .unwrap_or_else(|| panic!("{wire}"))
            .iter()
            .any(|b| line_of(b) == cli_line);
        assert!(
            listed,
            "the axis over MCP lists the reading `{cli_line}`: {wire}"
        );
        cli_line
    };

    // ---- Before any write: the standing and the limit ----
    say(format!(
        "overview (CLI = MCP): {}",
        exact(overview_line(&mut server), count_line(3000, "none"))
    ));
    let schema = tool(
        &mut server,
        "memstead_schema",
        json!({ "name": "widgets@0.1.0", "verbosity": "lite" }),
    );
    let declared = schema["structuredContent"]["bounds"][0].clone();
    assert_eq!(
        schema["structuredContent"]["bounds"],
        json!([{
            "kind": "entity_count",
            "thresholds": [
                { "at_least": 3010, "level": "notice" },
                { "at_least": 3020, "level": "warn" },
            ],
            "limit": 3030,
        }]),
        "{schema}"
    );
    say(format!("memstead_schema: the mem's bounds {declared}"));
    let declared_on = |kind: &str| -> Value {
        schema["structuredContent"]["types_summary"]
            .as_array()
            .unwrap_or_else(|| panic!("{schema}"))
            .iter()
            .find(|t| t["name"] == json!(kind))
            .map(|t| t["bounds"].clone())
            .unwrap_or_default()
    };
    assert_eq!(
        declared_on("note"),
        json!([
            { "kind": "section_tokens", "section": "summary", "limit": 60 },
            { "kind": "edge_count", "relationships": ["RELATES_TO"], "direction": "out",
              "thresholds": [{ "at_least": 2, "level": "notice" }, { "at_least": 3, "level": "warn" }],
              "limit": 4 },
        ]),
        "{schema}"
    );
    assert_eq!(
        declared_on("task"),
        json!([{
            "kind": "entity_tokens",
            "thresholds": [
                { "at_least": 40, "level": "notice" },
                { "at_least": 55, "level": "warn" },
            ],
            "limit": 70,
        }]),
        "{schema}"
    );
    say(format!(
        "memstead_schema: the note's bounds {}",
        declared_on("note")
    ));
    say(format!(
        "memstead_schema: the task's bounds {}",
        declared_on("task")
    ));
    let full = tool(
        &mut server,
        "memstead_schema",
        json!({ "name": "widgets@0.1.0", "verbosity": "full" }),
    );
    assert_eq!(
        full["structuredContent"]["bounds"], schema["structuredContent"]["bounds"],
        "{full}"
    );
    for kind in ["note", "task"] {
        let at_full = full["structuredContent"]["types"]
            .as_array()
            .unwrap_or_else(|| panic!("{full}"))
            .iter()
            .find(|t| t["name"] == json!(kind))
            .map(|t| t["bounds"].clone())
            .unwrap_or_default();
        assert_eq!(at_full, declared_on(kind), "{kind} at full verbosity");
    }
    say("memstead_schema at full verbosity: the same declarations".into());
    let note_words = run(&["type", "note", "--mem", "big"]);
    let (section_words, edge_words) = (
        bound_line(&note_words, "section_tokens of section summary"),
        bound_line(&note_words, "edge_count of RELATES_TO out"),
    );
    assert_eq!(section_words, "section_tokens of section summary: limit 60");
    assert_eq!(
        edge_words,
        "edge_count of RELATES_TO out: notice from 2, warn from 3, limit 4"
    );
    say(format!("memstead type note: {section_words}; {edge_words}"));
    let task_words = bound_line(&run(&["type", "task", "--mem", "big"]), "entity_tokens");
    assert_eq!(
        task_words,
        "entity_tokens: notice from 40, warn from 55, limit 70"
    );
    say(format!("memstead type task: {task_words}"));

    // ---- The count: to notice (CLI), to warn (MCP), to the limit (CLI) ----
    let body = batch("more.json", generated_batch("log", 301, 10, |_| None));
    assert_eq!(announced(&body), [count_line(3010, "notice")], "{body}");
    say(format!("CLI batch-create of 10: {:?}", announced(&body)));
    say(format!(
        "overview: {}",
        exact(overview_line(&mut server), count_line(3010, "notice"))
    ));
    say(format!(
        "health axis: {}",
        exact(
            axis_line(&mut server, "entity_count of big"),
            count_line(3010, "notice")
        )
    ));
    let mut last = Value::Null;
    for n in 311..=320 {
        last = tool(
            &mut server,
            "memstead_create",
            json!({
                "mem": "big",
                "title": format!("Log {n:04}"),
                "entity_type": "log",
                "sections": { "summary": format!("Entry {n} of the generated fixture. It holds one plain sentence.") },
                "note": "generated",
                "identity": "author-a1",
            }),
        );
        let _ = assert_success_envelope(&last);
    }
    assert_eq!(
        announced(&last["structuredContent"]),
        [count_line(3020, "warn")],
        "{last}"
    );
    say(format!(
        "MCP memstead_create, the tenth of 10: {:?}",
        announced(&last["structuredContent"])
    ));
    say(format!(
        "overview: {}",
        exact(overview_line(&mut server), count_line(3020, "warn"))
    ));
    say(format!(
        "health axis: {}",
        exact(
            axis_line(&mut server, "entity_count of big"),
            count_line(3020, "warn")
        )
    ));
    let body = batch("more.json", generated_batch("log", 321, 10, |_| None));
    assert_eq!(announced(&body), [count_line(3030, "warn")], "{body}");
    say(format!(
        "CLI batch-create of 10, to the limit: {:?}",
        announced(&body)
    ));
    say(format!(
        "overview: {}",
        exact(overview_line(&mut server), count_line(3030, "warn"))
    ));
    say(format!(
        "health axis: {}",
        exact(
            axis_line(&mut server, "entity_count of big"),
            count_line(3030, "warn")
        )
    ));

    // ---- Refused at the limit, on both surfaces, rehearsed and real ----
    let one_more = [
        "create",
        "--mem",
        "big",
        "--type",
        "log",
        "--title",
        "Log 0331",
        "--section",
        "summary=One line.",
        "--note",
        "one more",
    ];
    let (landed, body) = reply(&one_more);
    assert!(!landed);
    say(format!(
        "CLI create at the limit: {}",
        refused(
            &body,
            "entity_count of big",
            json!({ "mem": "big" }),
            (3030, 3031, 3030),
            &["remove_entities"]
        )
    ));
    let mut rehearsal = one_more.to_vec();
    rehearsal.push("--dry-run");
    assert_eq!(reply(&rehearsal).1, body, "the rehearsal answers alike");
    let (landed, text) = call(&one_more);
    assert!(
        !landed
            && text.contains(
                "ERROR [BOUND_EXCEEDED]: this write would take entity_count of big to 3031, \
                 above its limit of 3030 (it stands at 3030); nothing was written. Ways out: \
                 remove_entities."
            ),
        "the CLI's text form of the refusal: {text}"
    );
    let wire_args = json!({
        "mem": "big", "title": "Log 0331", "entity_type": "log",
        "sections": { "summary": "One line." }, "note": "one more",
    });
    let wire = tool(&mut server, "memstead_create", wire_args.clone());
    assert_eq!(
        envelope(&wire["structuredContent"]),
        envelope(&body),
        "the wire refuses with the CLI's envelope"
    );
    let mut wire_rehearsal = wire_args;
    wire_rehearsal["dry_run"] = json!(true);
    assert_eq!(
        envelope(&tool(&mut server, "memstead_create", wire_rehearsal)["structuredContent"]),
        envelope(&body)
    );
    say("MCP memstead_create at the limit, real and dry_run: the same envelope".into());
    let (landed, body) = reply(&["batch-create", "--from", {
        std::fs::write(
            ws.join("over.json"),
            generated_batch("log", 331, 2, |_| None),
        )
        .unwrap();
        "over.json"
    }]);
    assert!(!landed);
    say(format!(
        "CLI batch-create of 2 at the limit: {}",
        refused(
            &body,
            "entity_count of big",
            json!({ "mem": "big" }),
            (3030, 3032, 3030),
            &["remove_entities"]
        )
    ));
    std::fs::remove_file(ws.join("over.json")).unwrap();
    assert_eq!(count_of("log"), 330, "nothing of the refused writes landed");

    // ---- The token limit on one task: notice (MCP), warn (CLI), refused ----
    let sentence = "Entry 1 of the generated fixture. It holds one plain sentence.";
    let grown = [
        format!("{sentence} It was looked at once more."),
        format!(
            "{sentence} It was looked at once more. Nothing else was found on that pass, and \
             the entry stays as it was."
        ),
        format!(
            "{sentence} It was looked at once more. Nothing else was found on that pass, and \
             the entry stays as it was. A third pass a week later came to the same plain \
             result and added no word to it."
        ),
    ];
    let hash = tool(
        &mut server,
        "memstead_entity",
        json!({ "id": "big--task-0001" }),
    )["structuredContent"]["_hash"]
        .as_str()
        .unwrap()
        .to_string();
    let wire = tool(
        &mut server,
        "memstead_update",
        json!({
            "id": "big--task-0001", "expected_hash": hash,
            "sections": { "summary": grown[0] }, "note": "grow",
        }),
    );
    let said = announced(&wire["structuredContent"]);
    assert!(
        said.iter()
            .any(|s| s.starts_with("entity_tokens") && s.ends_with("notice")),
        "{wire}"
    );
    let tokens = value_said(&said, "entity_tokens");
    assert!(said.contains(&task_line(tokens, "notice")), "{wire}");
    assert!(
        run(&["entity", "big--task-0001"]).contains(&format!("_tokens: {tokens}\n")),
        "the bound's figure is the figure the read states"
    );
    say(format!("MCP memstead_update of a task: {said:?}"));
    say(format!(
        "health axis: {}",
        exact(
            axis_line(&mut server, "entity_tokens on big--task-0001"),
            task_line(value_said(&said, "entity_tokens"), "notice")
        )
    ));
    let read = tool(
        &mut server,
        "memstead_entity",
        json!({ "id": "big--task-0001" }),
    );
    assert_eq!(
        read["structuredContent"]["_bounds"][0]["step"],
        json!("notice"),
        "{read}"
    );
    assert_eq!(
        read["structuredContent"]["_bounds"][0]["value"],
        json!(value_said(&said, "entity_tokens")),
        "{read}"
    );
    assert_eq!(
        line_of(&read["structuredContent"]["_bounds"][0]),
        task_line(tokens, "notice"),
        "{read}"
    );
    say(format!(
        "MCP memstead_entity `_bounds`: {}",
        read["structuredContent"]["_bounds"]
    ));
    say(format!(
        "CLI entity read, closing line: {}",
        exact(
            bound_line(
                &run(&["entity", "big--task-0001"]),
                "entity_tokens on big--task-0001"
            ),
            task_line(value_said(&said, "entity_tokens"), "notice")
        )
    ));
    let (landed, body) = reply(&[
        "update",
        "big--task-0001",
        "--section",
        &format!("summary={}", grown[1]),
        "--auto-hash",
        "--note",
        "grow",
    ]);
    assert!(landed, "{body}");
    let said = announced(&body);
    assert!(
        said.iter()
            .any(|s| s.starts_with("entity_tokens") && s.ends_with("warn")),
        "{body}"
    );
    let tokens = value_said(&said, "entity_tokens");
    assert!(said.contains(&task_line(tokens, "warn")), "{body}");
    assert!(
        run(&["entity", "big--task-0001"]).contains(&format!("_tokens: {tokens}\n")),
        "the bound's figure is the figure the read states"
    );
    say(format!("CLI update of the task: {said:?}"));
    say(format!(
        "CLI entity read, closing line: {}",
        exact(
            bound_line(
                &run(&["entity", "big--task-0001"]),
                "entity_tokens on big--task-0001"
            ),
            task_line(value_said(&said, "entity_tokens"), "warn")
        )
    ));
    let read = tool(
        &mut server,
        "memstead_entity",
        json!({ "id": "big--task-0001" }),
    );
    assert_eq!(
        (
            &read["structuredContent"]["_bounds"][0]["step"],
            &read["structuredContent"]["_bounds"][0]["value"]
        ),
        (&json!("warn"), &json!(value_said(&said, "entity_tokens"))),
        "{read}"
    );
    assert_eq!(
        line_of(&read["structuredContent"]["_bounds"][0]),
        task_line(tokens, "warn"),
        "{read}"
    );
    say("MCP memstead_entity `_bounds`: the same reading at step warn".into());
    say(format!(
        "health axis: {}",
        exact(
            axis_line(&mut server, "entity_tokens on big--task-0001"),
            task_line(value_said(&said, "entity_tokens"), "warn")
        )
    ));
    let (landed, body) = reply(&[
        "update",
        "big--task-0001",
        "--section",
        &format!("summary={}", grown[2]),
        "--auto-hash",
        "--note",
        "grow",
    ]);
    assert!(!landed);
    say(format!(
        "CLI update past the limit: {}",
        refused(
            &body,
            "entity_tokens on big--task-0001",
            json!({ "entity": "big--task-0001", "mem": "big", "type": "task" }),
            (tokens, 80, 70),
            &["shrink_content"]
        )
    ));

    // ---- The section limit on one note ----
    let summary_tokens: u64 = run(&["entity", "big--note-0001", "--section", "summary"])
        .lines()
        .find_map(|l| l.strip_prefix("_tokens: "))
        .expect("the narrowed read reports its tokens")
        .parse()
        .unwrap();
    let (landed, body) = reply(&[
        "update",
        "big--note-0001",
        "--section",
        &format!("summary={}", grown[2]),
        "--auto-hash",
        "--note",
        "grow",
    ]);
    assert!(!landed);
    say(format!(
        "CLI update of a note's summary: {}",
        refused(
            &body,
            "section_tokens of section summary on big--note-0001",
            json!({ "entity": "big--note-0001", "mem": "big", "section": "summary", "type": "note" }),
            (summary_tokens, 66, 60),
            &["shrink_content"]
        )
    ));

    // ---- The edge-count limit on one note: notice, warn, limit, refused ----
    let relate = |from: &str, to: usize| {
        reply(&["relate", from, "RELATES_TO", &note_id(to), "--note", "cite"])
    };
    let (_, body) = relate("big--note-0002", 3);
    assert!(
        !announced(&body).iter().any(|s| s.starts_with("edge_count")),
        "one edge is below notice: {body}"
    );
    let (_, body) = relate("big--note-0002", 4);
    say(format!(
        "CLI relate, the second edge: {:?}",
        announced(&body)
    ));
    assert!(
        announced(&body).contains(&edges_line(2, "notice")),
        "{body}"
    );
    // The entity's own bound on its read, on both surfaces, and on the
    // axis: at each step the run reaches.
    let edges_read = |server: &mut WireHarness, value: u64, step: &str| -> String {
        let line = bound_line(
            &run(&["entity", "big--note-0002"]),
            "edge_count of RELATES_TO out on big--note-0002",
        );
        assert_eq!(line, edges_line(value, step), "the CLI's entity read");
        let wire = tool(server, "memstead_entity", json!({ "id": "big--note-0002" }));
        let own = wire["structuredContent"]["_bounds"]
            .as_array()
            .unwrap_or_else(|| panic!("{wire}"))
            .iter()
            .find(|b| b["kind"] == json!("edge_count"))
            .cloned()
            .unwrap_or_else(|| panic!("{wire}"));
        assert_eq!(line_of(&own), line, "the entity read over MCP: {wire}");
        line
    };
    say(format!(
        "entity read (CLI = MCP): {}",
        edges_read(&mut server, 2, "notice")
    ));
    say(format!(
        "health axis: {}",
        exact(
            axis_line(
                &mut server,
                "edge_count of RELATES_TO out on big--note-0002"
            ),
            edges_line(2, "notice")
        )
    ));
    let wire = tool(
        &mut server,
        "memstead_relate",
        json!({ "relations": [{ "from": "big--note-0002", "to": note_id(5), "rel_type": "RELATES_TO" }], "note": "cite" }),
    );
    let said = announced(&wire["structuredContent"]);
    assert!(said.contains(&edges_line(3, "warn")), "{wire}");
    say(format!("MCP memstead_relate, the third edge: {said:?}"));
    say(format!(
        "entity read (CLI = MCP): {}",
        edges_read(&mut server, 3, "warn")
    ));
    say(format!(
        "health axis: {}",
        exact(
            axis_line(
                &mut server,
                "edge_count of RELATES_TO out on big--note-0002"
            ),
            edges_line(3, "warn")
        )
    ));
    let (landed, body) = relate("big--note-0002", 6);
    assert!(landed, "the fourth edge stands at the limit");
    assert!(announced(&body).contains(&edges_line(4, "warn")), "{body}");
    say(format!(
        "CLI relate, the fourth edge, to the limit: {:?}",
        announced(&body)
    ));
    say(format!(
        "entity read (CLI = MCP): {}",
        edges_read(&mut server, 4, "warn")
    ));
    say(format!(
        "health axis: {}",
        exact(
            axis_line(
                &mut server,
                "edge_count of RELATES_TO out on big--note-0002"
            ),
            edges_line(4, "warn")
        )
    ));
    let (landed, body) = relate("big--note-0002", 7);
    assert!(!landed);
    say(format!(
        "CLI relate, the fifth edge: {}",
        refused(
            &body,
            "edge_count of RELATES_TO out on big--note-0002",
            json!({ "direction": "out", "entity": "big--note-0002", "mem": "big", "relationships": ["RELATES_TO"], "type": "note" }),
            (4, 5, 4),
            &["remove_edges"]
        )
    ));
    let wire = tool(
        &mut server,
        "memstead_relate",
        json!({ "relations": [{ "from": "big--note-0002", "to": note_id(7), "rel_type": "RELATES_TO" }], "note": "cite" }),
    );
    assert_eq!(
        envelope(&wire["structuredContent"]),
        envelope(&body),
        "the wire refuses alike"
    );

    // ---- Room: two uncited entities are buried, and two writes land ----
    for id in ["big--log-0329", "big--log-0330"] {
        run(&["delete", id, "--note", "room"]);
    }
    say(format!(
        "buried 2 uncited logs; overview: {}",
        exact(overview_line(&mut server), count_line(3028, "warn"))
    ));
    let (landed, body) = reply(&one_more);
    assert!(landed, "{body}");
    let wire = tool(
        &mut server,
        "memstead_create",
        json!({
            "mem": "big", "title": "Log 0332", "entity_type": "log",
            "sections": { "summary": "One line." }, "note": "one more",
        }),
    );
    let _ = assert_success_envelope(&wire);
    say(format!(
        "one create over the CLI and one over MCP land; overview: {}",
        exact(overview_line(&mut server), count_line(3030, "warn"))
    ));

    // ---- A cited note under the check policy ----
    let (landed, body) = reply(&["delete", "big--note-0011", "--note", "retire"]);
    assert!(!landed);
    assert_eq!(body["code"], json!("HAS_INCOMING_REFS"), "{body}");
    say(format!(
        "delete of a cited note: HAS_INCOMING_REFS, burial_check {}",
        body["details"]["burial_check"]
    ));
    let citing = ["big--log-0011", "big--note-0010", "big--task-0011"];
    let hashes = |ids: &[&str]| -> Vec<String> {
        ids.iter()
            .map(|id| {
                reply(&["entity", id]).1["_hash"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect()
    };
    let before_burial = hashes(&citing);
    // The author's own check is no independent one.
    run(&[
        "check",
        "big--note-0011",
        "--kind",
        "x-burial",
        "--verdict",
        "ok",
        "--method",
        "Read it.",
        "--identity",
        "author-a1",
        "--role",
        "checker",
    ]);
    let (landed, body) = reply(&["delete", "big--note-0011", "--note", "retire"]);
    assert!(!landed, "{body}");
    say(format!(
        "after a check by the identity that wrote it: still refused, burial_check {}",
        body["details"]["burial_check"]
    ));
    run(&[
        "check",
        "big--note-0011",
        "--kind",
        "x-burial",
        "--verdict",
        "ok",
        "--method",
        "Read it: nothing in it is needed on the front.",
        "--identity",
        "reviewer-r1",
        "--role",
        "checker",
    ]);
    let buried = run(&[
        "delete",
        "big--note-0011",
        "--note",
        "retire",
        "--identity",
        "reviewer-r1",
    ]);
    assert!(buried.contains("Still cited by"), "{buried}");
    assert_eq!(
        hashes(&citing),
        before_burial,
        "the three citing entities are not rewritten"
    );
    say("after a confirming `x-burial` check by an identity that wrote none of it: buried, its three citing entities not rewritten".into());

    // ---- The buried entity reads, on both surfaces ----
    let read = run(&["entity", "big--note-0011"]);
    assert!(
        read.contains("_buried:") && read.contains("Entry 11 of the generated fixture"),
        "{read}"
    );
    let wire = tool(
        &mut server,
        "memstead_entity",
        json!({ "id": "big--note-0011" }),
    );
    assert!(
        wire["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("Entry 11 of the generated fixture"),
        "{wire}"
    );
    say("the buried note reads with its last body over the CLI and over MCP".into());

    // ---- A restore at the limit is refused, and lands after room is made ----
    let filler = [
        "create",
        "--mem",
        "big",
        "--type",
        "log",
        "--title",
        "Log 0333",
        "--section",
        "summary=One line.",
        "--note",
        "fill",
    ];
    run(&filler);
    let restore = [
        "create",
        "--mem",
        "big",
        "--type",
        "note",
        "--title",
        "Note 0011",
        "--section",
        "summary=Entry 11 of the generated fixture, brought back.",
        "--note",
        "restore",
    ];
    let (landed, body) = reply(&restore);
    assert!(!landed);
    say(format!(
        "restore of the buried note at the limit: {}",
        refused(
            &body,
            "entity_count of big",
            json!({ "mem": "big" }),
            (3030, 3031, 3030),
            &["remove_entities"]
        )
    ));
    run(&["delete", "big--log-0333", "--note", "room"]);
    let (landed, body) = reply(&restore);
    assert!(landed, "{body}");
    say(format!(
        "after one uncited log is buried the restore lands; overview: {}",
        exact(overview_line(&mut server), count_line(3030, "warn"))
    ));
    assert!(run(&["entity", "big--note-0011"]).contains("brought back"));

    let lines = transcript.borrow().join("\n");
    println!("{lines}");
    if let Ok(path) = std::env::var("MEMSTEAD_REAL_SIZE_TRANSCRIPT") {
        std::fs::write(path, format!("{lines}\n")).unwrap();
    }
}

/// The kinds a bound has and the routes that write entity content: the
/// two closed lists of the refusal at a limit.
const LIMIT_KINDS: [&str; 6] = [
    "entity_count",
    "total_tokens",
    "entity_tokens",
    "section_tokens",
    "section_share",
    "edge_count",
];
const LIMIT_ROUTES: [&str; 10] = [
    "create",
    "update",
    "relate",
    "retype",
    "batch-create",
    "batch-update",
    "batch-relate",
    "create-onto-a-buried-id",
    "proposal-merge",
    "conflict-resolution",
];

/// Whether a route can grow a kind. A count grows where an entity
/// arrives on the front or changes type. A token total grows on every
/// route, since even an edge adds a line to its source. An entity's own
/// size and its edge count grow where its content or its edges are
/// written, and a retype brings the entity under the target type's
/// bounds, which read nothing of it before. A section's size grows
/// where section content is written or the entity changes type. A
/// section's share grows there as well, and where an edge is removed:
/// a share is a quotient, and an edge that leaves shrinks the entity.
fn route_can_grow(kind: &str, route: &str) -> bool {
    let arrives = matches!(
        route,
        "create"
            | "batch-create"
            | "create-onto-a-buried-id"
            | "proposal-merge"
            | "conflict-resolution"
    );
    let writes_sections = arrives || matches!(route, "update" | "batch-update" | "retype");
    let writes_edges = writes_sections || matches!(route, "relate" | "batch-relate");
    match kind {
        "entity_count" => arrives || route == "retype",
        "total_tokens" => true,
        "entity_tokens" | "edge_count" | "section_share" => writes_edges,
        _ => writes_sections,
    }
}

/// The routes that exist over MCP as well: the three write tools (a
/// create onto a buried id is a create), the list form of the relate
/// tool, and the retype tool.
fn route_is_on_the_wire(route: &str) -> bool {
    matches!(
        route,
        "create" | "update" | "relate" | "retype" | "batch-relate" | "create-onto-a-buried-id"
    )
}

/// The matrix of the refusal at a limit, generated from the two closed
/// lists: one row per kind and route that can grow it, with the surfaces
/// the route exists on.
fn limit_matrix() -> Vec<(&'static str, &'static str, &'static str)> {
    let mut rows = Vec::new();
    for kind in LIMIT_KINDS {
        for route in LIMIT_ROUTES {
            if route_can_grow(kind, route) {
                rows.push((
                    kind,
                    route,
                    if route_is_on_the_wire(route) {
                        "CLI, MCP"
                    } else {
                        "CLI"
                    },
                ));
            }
        }
    }
    rows
}

/// Every cell of the matrix: on a mem that stands exactly at the limit
/// of one kind, the route's growing write is refused with
/// `BOUND_EXCEEDED` for that kind and lands nothing, through the CLI and
/// through MCP where the route exists on both. The matrix goes to
/// stdout, and to the file `MEMSTEAD_LIMIT_MATRIX` names when it is set.
#[test]
fn each_bound_kind_refuses_growth_past_its_limit_on_every_writing_route() {
    let cli = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    assert!(
        cli.exists(),
        "memstead CLI binary not built — run the workspace test surface (run-tests.sh)"
    );
    let matrix = limit_matrix();
    assert_eq!(matrix.len(), 54, "the matrix as the two lists give it");

    let sentence = "A plain sentence of the fixture that says one thing and nothing else at all.";
    let big = format!("{sentence} {sentence} {sentence} {sentence}");
    let mut covered: Vec<String> = Vec::new();

    for kind in LIMIT_KINDS {
        for folder in [false, true] {
            let tmp = TempDir::new().unwrap();
            let ws = if folder {
                tmp.path().join("kept")
            } else {
                tmp.path().to_path_buf()
            };
            let call = |args: &[&str]| -> (bool, String) {
                let out = Command::new(&cli)
                    .current_dir(&ws)
                    .args(args)
                    .arg("--quiet")
                    .output()
                    .unwrap();
                (
                    out.status.success(),
                    String::from_utf8_lossy(&out.stdout).to_string()
                        + &String::from_utf8_lossy(&out.stderr),
                )
            };
            let run = |args: &[&str]| -> String {
                let (landed, text) = call(args);
                assert!(landed, "memstead {}: {text}", args.join(" "));
                text
            };
            let reply = |args: &[&str]| -> (bool, Value) {
                let mut all = args.to_vec();
                all.push("--json");
                let (landed, text) = call(&all);
                let start = text
                    .find('{')
                    .unwrap_or_else(|| panic!("no JSON from memstead {}: {text}", args.join(" ")));
                let value = serde_json::Deserializer::from_str(&text[start..])
                    .into_iter::<Value>()
                    .next()
                    .unwrap()
                    .unwrap_or_else(|e| panic!("{e}: {text}"));
                (landed, value)
            };

            // ---- The workspace and the two-type package ----
            if folder {
                let out = Command::new(&cli)
                    .args(["quickstart", "--agent", "claude-code"])
                    .arg(&ws)
                    .arg("--quiet")
                    .output()
                    .unwrap();
                assert!(out.status.success());
                run(&["delete", "kept--welcome-to-memstead", "--note", "clear"]);
            } else {
                run(&["mem-repo", "init", "."]);
                run(&["workspace", "allow-create", "--schema", "*", "*"]);
            }
            run(&["schema", "new", "widgets"]);
            let note = ws.join("widgets/types/note.yaml");
            let base = std::fs::read_to_string(&note).unwrap();
            let manifest_path = ws.join("widgets/schema.yaml");
            let manifest = std::fs::read_to_string(&manifest_path)
                .unwrap()
                .replace("types:\n  - note\n", "types:\n  - note\n  - task\n");
            let about = match kind {
                "section_tokens" => "    section: summary\n",
                "section_share" => "    section: summary\n    min_entity_tokens: 30\n",
                "edge_count" => "    relationships: [RELATES_TO]\n    direction: out\n",
                _ => "",
            };
            // The package at `version`, with `steps` under the kind's bound.
            let package = |version: &str, steps: &str| {
                std::fs::write(
                    &note,
                    format!(
                        "{base}burial:\n  cited: allow\nbounds:\n  - kind: {kind}\n{about}{steps}"
                    ),
                )
                .unwrap();
                std::fs::write(
                    ws.join("widgets/types/task.yaml"),
                    format!(
                        "{}burial:\n  cited: allow\n",
                        base.replace("name: note", "name: task")
                    ),
                )
                .unwrap();
                std::fs::write(
                    &manifest_path,
                    manifest.replace("version: 0.1.0", &format!("version: {version}")),
                )
                .unwrap();
                run(&["schema", "install", "widgets"]);
            };
            // First with one low step and no limit, so that every value
            // is served and the fixture can be built.
            let low = if kind == "section_share" { "0.01" } else { "1" };
            package(
                "0.1.0",
                &format!("    thresholds:\n      - {{ at_least: {low}, level: notice }}\n"),
            );
            if folder {
                run(&["mem", "set-schema", "kept", "widgets@0.1.0"]);
            } else {
                run(&["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
            }

            // ---- The fixture: X is the largest note, with one edge out ----
            let create = |kind: &str, title: &str, sections: &[(&str, &str)], to: &[&str]| {
                let mut args: Vec<String> = [
                    "create", "--mem", "kept", "--type", kind, "--title", title, "--note", "seed",
                ]
                .iter()
                .map(|s| s.to_string())
                .collect();
                for (key, value) in sections {
                    args.extend(["--section".to_string(), format!("{key}={value}")]);
                }
                for target in to {
                    args.extend(["--relation".to_string(), format!("RELATES_TO:{target}")]);
                }
                args
            };
            let land = |args: Vec<String>| {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                run(&args);
            };
            land(create("note", "Y", &[("summary", "One line.")], &[]));
            land(create("note", "Z", &[("summary", "One line.")], &[]));
            land(create(
                "note",
                "X",
                &[("summary", sentence), ("details", sentence)],
                &["kept--y"],
            ));
            land(create("task", "T", &[("summary", "One line.")], &[]));
            // A task that is larger than X in every respect, with two
            // edges out: what a retype brings under the note's bounds.
            land(create(
                "task",
                "Big",
                &[("summary", &big)],
                &["kept--x", "kept--y"],
            ));
            if !folder {
                // A buried note, and a fork in which a proposer wrote
                // before the limit was declared.
                land(create("note", "Gone", &[("summary", "One line.")], &[]));
                run(&["delete", "kept--gone", "--note", "bury"]);
                run(&["mem", "fork", "kept", "kept-fork", "--operator-mode"]);
                let mut eta = create(
                    "note",
                    "Eta",
                    &[("summary", &big)],
                    &["kept-fork--x", "kept-fork--y"],
                );
                eta[2] = "kept-fork".to_string();
                eta.extend(["--identity", "proposer-p1", "--role", "author"].map(String::from));
                land(eta);
            }

            // ---- The limit: exactly where the kind stands ----
            let axis: Value = reply(&["health", "--include", "bounds", "--mem", "kept"]).1;
            let standing = axis["bounds"]["bounds"]
                .as_array()
                .unwrap_or_else(|| panic!("{axis}"))
                .iter()
                .filter(|b| b["kind"] == json!(kind) && b["scope"]["mem"] == json!("kept"))
                .map(|b| b["value"].as_f64().unwrap())
                .fold(0.0_f64, f64::max);
            assert!(
                standing > 0.0,
                "{kind}: the fixture stands at a value: {axis}"
            );
            // A share is served to four places: the limit lies one step
            // of that above, so the fixture stands within it.
            let limit = if kind == "section_share" {
                format!("{:.4}", standing + 0.0001)
            } else {
                format!("{standing}")
            };
            package("0.2.0", &format!("    limit: {limit}\n"));
            run(&["mem", "set-schema", "kept", "widgets@0.2.0"]);
            if !folder {
                run(&["mem", "set-schema", "kept-fork", "widgets@0.2.0"]);
            }

            // What a refused cell leaves as it was.
            let state = || -> String {
                let roster = reply(&["list", "--mem", "kept"]).1;
                let mut rows: Vec<String> = roster["hits"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|h| format!("{} {} {}", h["id"], h["entity_type"], h["last_modified"]))
                    .collect();
                rows.sort();
                let tip = if folder {
                    String::new()
                } else {
                    String::from_utf8_lossy(
                        &Command::new("git")
                            .arg("--git-dir")
                            .arg(ws.join("mem-repo/.git"))
                            .args(["rev-parse", "refs/heads/kept"])
                            .output()
                            .unwrap()
                            .stdout,
                    )
                    .to_string()
                };
                format!("{tip}{}", rows.join("\n"))
            };
            let before = state();
            let mut cell = |route: &str, surface: &str, landed: bool, body: &Value| {
                assert!(
                    route_can_grow(kind, route),
                    "{kind} x {route} is not in the matrix and was run"
                );
                assert!(!landed, "{kind} x {route} over {surface} landed: {body}");
                assert_eq!(
                    body["code"],
                    json!("BOUND_EXCEEDED"),
                    "{kind} x {route} over {surface}: {body}"
                );
                let d = &body["details"];
                assert_eq!(
                    d["kind"],
                    json!(kind),
                    "{kind} x {route} over {surface}: {body}"
                );
                assert_eq!(d["scope"]["mem"], json!("kept"), "{body}");
                assert_eq!(d["scope"]["type"], json!("note"), "{body}");
                for key in ["limit", "value_after", "exits"] {
                    assert!(!d[key].is_null(), "{kind} x {route}: `{key}`: {body}");
                }
                assert!(
                    d.as_object().unwrap().contains_key("value_before"),
                    "{body}"
                );
                assert!(
                    d["value_after"].as_f64().unwrap() > d["limit"].as_f64().unwrap(),
                    "{body}"
                );
                if matches!(kind, "section_tokens" | "section_share") {
                    assert_eq!(d["scope"]["section"], json!("summary"), "{body}");
                }
                if kind == "edge_count" {
                    assert_eq!(d["scope"]["direction"], json!("out"), "{body}");
                    assert_eq!(d["scope"]["relationships"], json!(["RELATES_TO"]), "{body}");
                }
                if !matches!(kind, "entity_count" | "total_tokens") {
                    assert!(
                        d["scope"]["entity"].is_string(),
                        "the entity is named: {body}"
                    );
                }
                assert_eq!(
                    before,
                    state(),
                    "{kind} x {route} over {surface} landed nothing"
                );
                covered.push(format!("{kind} x {route} over {surface}"));
            };
            let file = |name: &str, body: Value| -> String {
                let path = ws.join(name);
                std::fs::write(&path, body.to_string()).unwrap();
                path.to_str().unwrap().to_string()
            };

            if folder {
                // ---- The one route of a folder mem: a conflict resolved ----
                if route_can_grow(kind, "conflict-resolution") {
                    std::fs::write(
                        ws.join("torn.md"),
                        format!(
                            "---\ntype: note\n---\n# Torn\n\n## Summary\n\n<<<<<<< HEAD\n{big}\n=======\n\
                             {big} And the other side.\n>>>>>>> feature\n\n## Relationships\n\n\
                             - **RELATES_TO**: [[kept--x]]\n- **RELATES_TO**: [[kept--y]]\n"
                        ),
                    )
                    .unwrap();
                    let (landed, body) = reply(&[
                        "conflicts",
                        "resolve",
                        "kept--torn",
                        "--side",
                        "ours",
                        "--note",
                        "pick",
                    ]);
                    cell("conflict-resolution", "CLI", landed, &body);
                }
                continue;
            }

            // ---- The routes of a mem with history, over the CLI ----
            let fresh =
                |title: &str| create("note", title, &[("summary", &big)], &["kept--x", "kept--y"]);
            let try_args = |args: Vec<String>| -> (bool, Value) {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                reply(&args)
            };
            if route_can_grow(kind, "create") {
                let (landed, body) = try_args(fresh("Fresh"));
                cell("create", "CLI", landed, &body);
            }
            if route_can_grow(kind, "create-onto-a-buried-id") {
                let (landed, body) = try_args(fresh("Gone"));
                cell("create-onto-a-buried-id", "CLI", landed, &body);
            }
            if route_can_grow(kind, "update") {
                let more = format!("summary= {big}");
                let (landed, body) = reply(&[
                    "update",
                    "kept--x",
                    "--append",
                    &more,
                    "--declare-relations",
                    "RELATES_TO:kept--z",
                    "--auto-hash",
                    "--note",
                    "grow",
                ]);
                cell("update", "CLI", landed, &body);
            }
            // A share grows on a relate that removes an edge (the
            // entity shrinks); every other kind on one that adds an edge.
            let removes = kind == "section_share";
            if route_can_grow(kind, "relate") {
                let (landed, body) = if removes {
                    reply(&[
                        "relate",
                        "kept--x",
                        "RELATES_TO",
                        "kept--y",
                        "--remove",
                        "--note",
                        "cut",
                    ])
                } else {
                    reply(&[
                        "relate",
                        "kept--x",
                        "RELATES_TO",
                        "kept--z",
                        "--note",
                        "cite",
                    ])
                };
                cell("relate", "CLI", landed, &body);
            }
            if route_can_grow(kind, "retype") {
                let (landed, body) = reply(&[
                    "retype",
                    "kept--big",
                    "--type",
                    "note",
                    "--auto-hash",
                    "--note",
                    "move",
                ]);
                cell("retype", "CLI", landed, &body);
            }
            if route_can_grow(kind, "batch-create") {
                let creates = file(
                    "creates.json",
                    json!({ "creates": [{
                        "mem": "kept", "title": "Fresh", "entity_type": "note",
                        "sections": { "summary": big },
                        "relations": [
                            { "target": "kept--x", "rel_type": "RELATES_TO" },
                            { "target": "kept--y", "rel_type": "RELATES_TO" },
                        ],
                        "note": "seed",
                    }]}),
                );
                let (landed, body) = reply(&["batch-create", "--from", &creates]);
                cell("batch-create", "CLI", landed, &body);
            }
            if route_can_grow(kind, "batch-update") {
                let updates = file(
                    "updates.json",
                    json!({ "updates": [{
                        "id": "kept--x", "auto_hash": true,
                        "append_sections": { "summary": format!(" {big}") },
                        "declare_relations": [{ "target": "kept--z", "rel_type": "RELATES_TO" }],
                        "note": "grow",
                    }]}),
                );
                let (landed, body) = reply(&["batch-update", "--from", &updates]);
                cell("batch-update", "CLI", landed, &body);
            }
            if route_can_grow(kind, "batch-relate") {
                let relates = file(
                    "relates.json",
                    if removes {
                        json!({ "relates": [
                            { "from": "kept--x", "rel_type": "RELATES_TO", "to": "kept--y", "remove": true, "note": "cut" },
                        ]})
                    } else {
                        json!({ "relates": [
                            { "from": "kept--x", "rel_type": "RELATES_TO", "to": "kept--z", "note": "cite" },
                        ]})
                    },
                );
                let (landed, body) = reply(&["batch-relate", "--from", &relates]);
                cell("batch-relate", "CLI", landed, &body);
            }
            if route_can_grow(kind, "proposal-merge") {
                let path = ws.join("brief.json");
                run(&[
                    "proposal",
                    "brief",
                    "kept-fork",
                    "--out",
                    path.to_str().unwrap(),
                ]);
                let mut brief: Value =
                    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
                brief["description"] = json!("One entity more.");
                brief["dispositions"]["eta"]["disposition"] = json!("adopt");
                brief["dispositions"]["eta"]["reason"] = json!("adopted as proposed");
                std::fs::write(&path, brief.to_string()).unwrap();
                let (landed, body) = reply(&[
                    "proposal",
                    "merge",
                    "kept-fork",
                    "--dispositions",
                    path.to_str().unwrap(),
                    "--identity",
                    "owner-o1",
                ]);
                cell("proposal-merge", "CLI", landed, &body);
            }

            // ---- The same routes over MCP, where they exist there ----
            let mut server = WireHarness::start(&ws);
            let mut wire = |route: &str, tool: &str, args: Value| {
                if !route_can_grow(kind, route) {
                    return;
                }
                for dry_run in [false, true] {
                    let mut args = args.clone();
                    if dry_run {
                        args["dry_run"] = json!(true);
                    }
                    let result = server.call_tool(tool, args);
                    let landed = result["isError"] != json!(true);
                    cell(
                        route,
                        if dry_run { "MCP (dry_run)" } else { "MCP" },
                        landed,
                        &result["structuredContent"],
                    );
                }
            };
            let hash_of = |id: &str| -> String {
                reply(&["entity", id]).1["_hash"]
                    .as_str()
                    .unwrap()
                    .to_string()
            };
            let edge = |to: &str| {
                let mut entry = json!({ "from": "kept--x", "to": to, "rel_type": "RELATES_TO" });
                if removes {
                    entry["remove"] = json!(true);
                }
                entry
            };
            wire(
                "create",
                "memstead_create",
                json!({
                    "mem": "kept", "title": "Fresh", "entity_type": "note",
                    "sections": { "summary": big },
                    "relations": [
                        { "target": "kept--x", "rel_type": "RELATES_TO" },
                        { "target": "kept--y", "rel_type": "RELATES_TO" },
                    ],
                    "note": "seed",
                }),
            );
            wire(
                "create-onto-a-buried-id",
                "memstead_create",
                json!({
                    "mem": "kept", "title": "Gone", "entity_type": "note",
                    "sections": { "summary": big },
                    "relations": [
                        { "target": "kept--x", "rel_type": "RELATES_TO" },
                        { "target": "kept--y", "rel_type": "RELATES_TO" },
                    ],
                    "note": "seed",
                }),
            );
            wire(
                "update",
                "memstead_update",
                json!({
                    "id": "kept--x", "expected_hash": hash_of("kept--x"),
                    "append_sections": { "summary": format!(" {big}") },
                    "declare_relations": [{ "target": "kept--z", "rel_type": "RELATES_TO" }],
                    "note": "grow",
                }),
            );
            wire(
                "relate",
                "memstead_relate",
                json!({ "relations": [edge(if removes { "kept--y" } else { "kept--z" })], "note": "cite" }),
            );
            wire(
                "batch-relate",
                "memstead_relate",
                if removes {
                    // One removal that counts and one that names no edge.
                    json!({ "relations": [edge("kept--y"), edge("kept--t")], "note": "cut" })
                } else {
                    json!({ "relations": [edge("kept--z"), edge("kept--t")], "note": "cite" })
                },
            );
            wire(
                "retype",
                "memstead_retype",
                json!({
                    "id": "kept--big", "target_type": "note",
                    "expected_hash": hash_of("kept--big"), "note": "move",
                }),
            );
        }
    }

    // Every row of the matrix was run on every surface it names.
    let mut lines = vec!["kind | route | surfaces".to_string()];
    for (kind, route, surfaces) in &matrix {
        let ran = |surface: &str| covered.contains(&format!("{kind} x {route} over {surface}"));
        assert!(ran("CLI"), "{kind} x {route} was not run over the CLI");
        if *surfaces == "CLI, MCP" {
            assert!(
                ran("MCP") && ran("MCP (dry_run)"),
                "{kind} x {route} was not run over MCP"
            );
        }
        lines.push(format!("{kind} | {route} | {surfaces}"));
    }
    let text = lines.join("\n");
    println!("{text}");
    if let Ok(path) = std::env::var("MEMSTEAD_LIMIT_MATRIX") {
        std::fs::write(path, format!("{text}\n")).unwrap();
    }
}

/// A refusal names its exits from what the engine knows of every mem.
/// A long-running server that has not loaded a mem yet loads it before
/// it names them: an entity cited from that mem cannot leave, and the
/// refusal says so on its first call as a fresh process would.
#[test]
fn a_refusal_names_its_exits_with_every_mem_loaded() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    let cli = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    assert!(
        cli.exists(),
        "memstead CLI binary not built — run the workspace test surface (run-tests.sh)"
    );
    let run = |args: &[&str]| {
        let out = Command::new(&cli)
            .current_dir(ws)
            .args(args)
            .arg("--quiet")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "memstead {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    run(&["mem-repo", "init", "."]);
    run(&["workspace", "allow-create", "--schema", "*", "*"]);
    run(&["schema", "new", "widgets"]);
    let note = ws.join("widgets/types/note.yaml");
    let mut body = std::fs::read_to_string(&note).unwrap();
    body.push_str("bounds:\n  - kind: entity_count\n    limit: 2\n");
    std::fs::write(&note, body).unwrap();
    run(&["schema", "install", "widgets"]);
    run(&["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
    run(&["mem", "init", "other", "--schema", "widgets@0.1.0"]);
    run(&["workspace", "grant-cross-link", "other", "kept"]);
    for title in ["A", "B"] {
        run(&[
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
        ]);
    }
    // One entity of the other mem cites both.
    run(&[
        "create",
        "--mem",
        "other",
        "--type",
        "note",
        "--title",
        "R",
        "--section",
        "summary=One line.",
        "--relation",
        "RELATES_TO:kept--a",
        "--relation",
        "RELATES_TO:kept--b",
        "--note",
        "seed",
    ]);
    // The other mem is loaded on first use.
    let mounts = ws.join(".memstead/state/mounts.json");
    let mut roster: Value =
        serde_json::from_str(&std::fs::read_to_string(&mounts).unwrap()).unwrap();
    fn make_lazy(value: &mut Value) {
        match value {
            Value::Object(map) => {
                if map.get("mem") == Some(&json!("other")) {
                    map.insert("lifecycle".into(), json!("lazy"));
                }
                map.values_mut().for_each(make_lazy);
            }
            Value::Array(items) => items.iter_mut().for_each(make_lazy),
            _ => {}
        }
    }
    make_lazy(&mut roster);
    assert!(roster.to_string().contains("\"lazy\""), "{roster}");
    std::fs::write(&mounts, roster.to_string()).unwrap();

    let mut server = WireHarness::start(ws);
    let create = |dry_run: bool| {
        json!({
            "mem": "kept", "title": "C", "entity_type": "note",
            "sections": { "summary": "One line." }, "note": "seed", "dry_run": dry_run,
        })
    };
    // The server's first call: the refusal already knows the citations.
    for dry_run in [true, false] {
        let reply = server.call_tool("memstead_create", create(dry_run));
        let body = &reply["structuredContent"];
        assert_eq!(body["code"], json!("BOUND_EXCEEDED"), "{reply}");
        assert_eq!(
            body["details"]["exits"],
            json!([]),
            "both notes are cited from the mem not loaded yet: {reply}"
        );
    }
    // And the delete it would have pointed at is indeed refused.
    let hash = server.call_tool("memstead_entity", json!({ "id": "kept--a" }))["structuredContent"]
        ["_hash"]
        .as_str()
        .unwrap()
        .to_string();
    let delete = server.call_tool(
        "memstead_delete",
        json!({ "id": "kept--a", "expected_hash": hash, "note": "room" }),
    );
    assert_eq!(
        delete["structuredContent"]["code"],
        json!("HAS_INCOMING_REFS"),
        "{delete}"
    );
}

/// A rehearsal judges as the real call does when the branch's other
/// mount name is loaded on first use: the name is loaded for both, so
/// both refuse under it and name the same exits. A fresh server's first
/// call is the rehearsal.
#[test]
fn a_rehearsal_judges_under_a_lazy_second_mount_name_as_the_real_call_does() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    let cli = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    assert!(
        cli.exists(),
        "memstead CLI binary not built — run the workspace test surface (run-tests.sh)"
    );
    let run = |args: &[&str]| {
        let out = Command::new(&cli)
            .current_dir(ws)
            .args(args)
            .arg("--quiet")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "memstead {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    let sentence = "A line that says a good deal more than the first one did, so that the \
                    entity grows past forty tokens in its body and the bound on its size is \
                    reached by it.";
    run(&["mem-repo", "init", "."]);
    run(&["workspace", "allow-create", "--schema", "*", "*"]);
    run(&["schema", "new", "widgets"]);
    let note = ws.join("widgets/types/note.yaml");
    let base = std::fs::read_to_string(&note).unwrap();
    let with_limits = |total: u64| {
        format!(
            "{base}bounds:\n  - kind: entity_tokens\n    limit: 60\n  - kind: total_tokens\n    limit: {total}\n"
        )
    };
    std::fs::write(&note, with_limits(100_000)).unwrap();
    run(&["schema", "install", "widgets"]);
    run(&["mem", "init", "kept", "--schema", "widgets@0.1.0"]);
    let create = |title: &str, summary: &str, to: Option<&str>| {
        let section = format!("summary={summary}");
        let mut args = vec![
            "create",
            "--mem",
            "kept",
            "--type",
            "note",
            "--title",
            title,
            "--section",
            section.as_str(),
            "--note",
            "seed",
        ];
        let relation;
        if let Some(target) = to {
            relation = format!("RELATES_TO:{target}");
            args.extend(["--relation", relation.as_str()]);
        }
        run(&args);
    };
    create("X", sentence, None);
    create("F", "One line.", None);
    for n in 1..=6 {
        create(&format!("T{n}"), "One line.", Some("kept--f"));
        run(&[
            "relate",
            "kept--f",
            "RELATES_TO",
            &format!("kept--t{n}"),
            "--note",
            "cite",
        ]);
    }
    let long = "kept-under-a-second-and-much-longer-mount-name-than-its-first-one";
    run(&[
        "mem",
        "mount",
        long,
        "--branch",
        "kept",
        "--capability",
        "write",
        "--operator-mode",
    ]);
    // A token total that leaves the long name room for the write alone
    // and none for a second entity of that size.
    let overview = run(&["overview", "--mem", long]);
    let total: u64 = overview
        .lines()
        .find(|l| l.contains("total_tokens of type note in"))
        .and_then(|l| l.split(": ").nth(1))
        .and_then(|l| l.split(' ').next())
        .unwrap_or_else(|| panic!("{overview}"))
        .parse()
        .unwrap();
    std::fs::write(&note, with_limits(total + 50)).unwrap();
    let manifest = ws.join("widgets/schema.yaml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, text.replace("version: 0.1.0", "version: 0.2.0")).unwrap();
    run(&["schema", "install", "widgets"]);
    run(&["mem", "set-schema", "kept", "widgets@0.2.0"]);
    // The long name is loaded on first use.
    let mounts = ws.join(".memstead/state/mounts.json");
    let mut roster: Value =
        serde_json::from_str(&std::fs::read_to_string(&mounts).unwrap()).unwrap();
    fn make_lazy(value: &mut Value, mem: &str) {
        match value {
            Value::Object(map) => {
                if map.get("mem") == Some(&json!(mem)) {
                    map.insert("lifecycle".into(), json!("lazy"));
                }
                map.values_mut().for_each(|v| make_lazy(v, mem));
            }
            Value::Array(items) => items.iter_mut().for_each(|v| make_lazy(v, mem)),
            _ => {}
        }
    }
    make_lazy(&mut roster, long);
    assert!(roster.to_string().contains("\"lazy\""), "{roster}");
    std::fs::write(&mounts, roster.to_string()).unwrap();

    let hash: Value = serde_json::from_str(&run(&["entity", "kept--x", "--json"])).unwrap();
    let hash = hash["_hash"].as_str().unwrap().to_string();
    let update = |dry_run: bool| {
        json!({
            "id": "kept--x", "expected_hash": hash,
            "sections": { "details": sentence }, "note": "grow", "dry_run": dry_run,
        })
    };
    let envelope = |reply: &Value| {
        let body = &reply["structuredContent"];
        (
            body["code"].clone(),
            body["details"].clone(),
            body["message"].clone(),
        )
    };
    // A fresh server whose first call is the rehearsal, and one whose
    // first call is the real one.
    let mut rehearsing = WireHarness::start(ws);
    let rehearsed = rehearsing.call_tool("memstead_update", update(true));
    let mut writing = WireHarness::start(ws);
    let real = writing.call_tool("memstead_update", update(false));
    assert_eq!(
        real["structuredContent"]["code"],
        json!("BOUND_EXCEEDED"),
        "{real}"
    );
    assert_eq!(
        real["structuredContent"]["details"]["exits"],
        json!(["shrink_content"]),
        "the long name has no room for a second entity: {real}"
    );
    assert_eq!(
        envelope(&rehearsed),
        envelope(&real),
        "the rehearsal answers with the real call's refusal"
    );
    // And the rehearsal of a write that only the long name refuses is
    // a refusal as well.
    let fits_the_short_name = json!({
        "mem": "kept", "title": "One more", "entity_type": "note",
        "sections": { "summary": format!("{sentence} {sentence}") },
        "note": "seed", "dry_run": true,
    });
    let mut third = WireHarness::start(ws);
    let reply = third.call_tool("memstead_create", fits_the_short_name);
    assert_eq!(
        reply["structuredContent"]["code"],
        json!("BOUND_EXCEEDED"),
        "{reply}"
    );
}

/// Where the mem's own count bound stands on the health axis `bounds`
/// of mem `big`: its value and step, or `None` below `notice`.
fn count_bound_standing(cli: &Path, ws: &Path) -> Option<(u64, String)> {
    let text = cli_lands(
        cli,
        ws,
        &["health", "--mem", "big", "--include", "bounds", "--json"],
    );
    let health: Value = serde_json::Deserializer::from_str(&text[text.find('{').unwrap()..])
        .into_iter::<Value>()
        .next()
        .unwrap()
        .unwrap();
    health["bounds"]["bounds"]
        .as_array()
        .unwrap_or_else(|| panic!("no bounds axis: {health}"))
        .iter()
        .find(|b| {
            b["kind"] == json!("entity_count")
                && b["scope"]["type"].is_null()
                && b["scope"]["entity"].is_null()
        })
        .map(|b| {
            (
                b["value"].as_u64().unwrap(),
                b["step"].as_str().unwrap().to_string(),
            )
        })
}

/// A hand-written entry of a small fixture: type, title, one sentence.
type Entry = (&'static str, &'static str, &'static str);

/// The id the engine gives an entry of mem `big` titled `title`.
fn big_id(title: &str) -> String {
    format!("big--{}", title.to_lowercase().replace(' ', "-"))
}

/// One batch-create payload of `entries`, each pointing at `target(i)`
/// where that names an entity.
fn entries_batch(entries: &[Entry], target: impl Fn(usize) -> Option<String>) -> String {
    let creates: Vec<Value> = entries
        .iter()
        .enumerate()
        .map(|(i, (kind, title, sentence))| {
            let mut entity = json!({
                "mem": "big",
                "title": title,
                "entity_type": kind,
                "sections": { "summary": sentence },
                "note": "generated",
            });
            if let Some(target) = target(i) {
                entity["relations"] = json!([{ "target": target, "rel_type": "RELATES_TO" }]);
            }
            entity
        })
        .collect();
    json!({ "creates": creates }).to_string()
}

/// A mem in which room cannot be made from uncited entities alone: 44
/// entities on the package of the run at real size, with the count
/// bound at 36, 40 and 46, so it stands at `warn`. Notes, tasks and
/// logs each form a ring, every member cited by the one before it, and
/// one log stands outside, cited by nothing. Among the cited ones are
/// an older task and an older note whose sentence a newer entity
/// repeats and extends (the note with a confirming `x-burial` check by
/// an identity that wrote none of it), a second such note without a
/// check, and three tasks that each state one part of one rule.
fn dense_mem(cli: &Path, ws: &Path) {
    const GENERATED: &str = "It holds one plain sentence.";
    let numbered = |kind: &'static str, count: usize| -> Vec<(String, String)> {
        (1..=count)
            .map(|n| {
                (
                    format!("{}{} {n:04}", kind[..1].to_uppercase(), &kind[1..]),
                    format!("Entry {n} of the generated fixture. {GENERATED}"),
                )
            })
            .collect()
    };
    let ring = |kind: &'static str, generated: usize, by_hand: &[(&str, &str)]| {
        let mut members = numbered(kind, generated);
        members.extend(by_hand.iter().map(|(t, s)| (t.to_string(), s.to_string())));
        let ids: Vec<String> = members.iter().map(|(title, _)| big_id(title)).collect();
        let creates: Vec<Value> = members
            .iter()
            .enumerate()
            .map(|(i, (title, sentence))| {
                json!({
                    "mem": "big",
                    "title": title,
                    "entity_type": kind,
                    "sections": { "summary": sentence },
                    "relations": [{ "target": ids[(i + 1) % ids.len()], "rel_type": "RELATES_TO" }],
                    "note": "generated",
                })
            })
            .collect();
        creates
    };
    cli_lands(cli, ws, &["mem-repo", "init", "."]);
    cli_lands(
        cli,
        ws,
        &["workspace", "allow-create", "--schema", "*", "*"],
    );
    generated_package(cli, ws, (36, 40, 46));
    cli_lands(
        cli,
        ws,
        &["mem", "init", "big", "--schema", "widgets@0.1.0"],
    );

    let mut creates = ring(
        "note",
        18,
        &[
            (
                "Log format",
                "A log line starts with the time and the level.",
            ),
            ("Port number", "The service listens on port 8080."),
        ],
    );
    creates.extend(ring(
        "task",
        8,
        &[
            ("Cache rotation", "The build cache is rotated every week."),
            (
                "Retry on timeout",
                "A request that times out is sent again.",
            ),
            (
                "Retry count",
                "A request is sent again at most three times.",
            ),
            (
                "Retry pause",
                "Between two sends of a request lies a pause of two seconds.",
            ),
        ],
    ));
    creates.extend(ring("log", 8, &[]));
    land_generated(cli, ws, json!({ "creates": creates }).to_string());
    // The log outside the ring: it points at a note, nothing points at it.
    land_generated(
        cli,
        ws,
        entries_batch(
            &[(
                "log",
                "Log 0009",
                "Entry 9 of the generated fixture. It holds one plain sentence.",
            )],
            |_| Some(big_id("Note 0001")),
        ),
    );
    // The newer entities, written a moment later: each repeats the
    // sentence of an older one and says more.
    std::thread::sleep(Duration::from_millis(1100));
    let newer: [Entry; 3] = [
        (
            "note",
            "Log format in full",
            "A log line starts with the time and the level, then names the component and ends \
             with the message.",
        ),
        (
            "note",
            "Port number and host",
            "The service listens on port 8080, on every address of the host.",
        ),
        (
            "task",
            "Cache rotation schedule",
            "The build cache is rotated every week, on Monday morning, and once more after each \
             toolchain update.",
        ),
    ];
    land_generated(
        cli,
        ws,
        entries_batch(&newer, |_| Some(big_id("Note 0001"))),
    );
    for (from, to) in [
        ("Task 0001", "Log format in full"),
        ("Task 0002", "Port number and host"),
        ("Task 0003", "Cache rotation schedule"),
    ] {
        cli_lands(
            cli,
            ws,
            &[
                "relate",
                &big_id(from),
                "RELATES_TO",
                &big_id(to),
                "--identity",
                "author-a1",
                "--role",
                "author",
                "--note",
                "generated",
            ],
        );
    }
    cli_lands(
        cli,
        ws,
        &[
            "check",
            &big_id("Log format"),
            "--kind",
            "x-burial",
            "--verdict",
            "ok",
            "--method",
            "read beside its newer entity: every word of it is carried there",
            "--identity",
            "checker-c1",
            "--role",
            "checker",
        ],
    );
}

/// A folder mem `big` (no history, a delete is final) on the same
/// package with its count bound at 10, 12 and 15, holding 13 entities:
/// the three tasks that each state one part of one rule, the older and
/// the newer task about the cache, six notes and two logs.
fn folder_mem(cli: &Path, parent: &Path) -> std::path::PathBuf {
    let ws = parent.join("big");
    let out = Command::new(cli)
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
    cli_lands(
        cli,
        &ws,
        &["delete", "big--welcome-to-memstead", "--note", "clear"],
    );
    generated_package(cli, &ws, (10, 12, 15));
    cli_lands(cli, &ws, &["mem", "set-schema", "big", "widgets@0.1.0"]);
    let mut entries: Vec<(String, String, String)> = [
        (
            "task",
            "Retry on timeout",
            "A request that times out is sent again.",
        ),
        (
            "task",
            "Retry count",
            "A request is sent again at most three times.",
        ),
        (
            "task",
            "Retry pause",
            "Between two sends of a request lies a pause of two seconds.",
        ),
        (
            "task",
            "Cache rotation",
            "The build cache is rotated every week.",
        ),
        (
            "task",
            "Cache rotation schedule",
            "The build cache is rotated every week, on Monday morning, and once more after each \
             toolchain update.",
        ),
    ]
    .iter()
    .map(|(k, t, s)| (k.to_string(), t.to_string(), s.to_string()))
    .collect();
    for (kind, count) in [("note", 6), ("log", 2)] {
        for n in 1..=count {
            entries.push((
                kind.to_string(),
                format!("{}{} {n:04}", kind[..1].to_uppercase(), &kind[1..]),
                format!("Entry {n} of the generated fixture. It holds one plain sentence."),
            ));
        }
    }
    for (kind, title, sentence) in &entries {
        cli_lands(
            cli,
            &ws,
            &[
                "create",
                "--mem",
                "big",
                "--type",
                kind,
                "--title",
                title,
                "--section",
                &format!("summary={sentence}"),
                "--note",
                "generated",
            ],
        );
    }
    ws
}

/// The mems a run of the plugin's tidy skill is judged on, built from
/// the generator of the run at real size, each standing where its name
/// says: the generated mem of 3,000 entities filled to `notice` and to
/// `warn` on its count bound, a small mem at `warn` in which nearly
/// every entity is cited, and a folder mem at `warn`.
///
/// With `MEMSTEAD_TIDY_FIXTURES` naming a folder that does not hold
/// them yet, the four workspaces are left there (`at-notice`,
/// `at-warn`, `dense-at-warn`, `folder-at-warn/big`) for a run of the
/// skill; without it they are built in a scratch folder and dropped.
#[test]
fn the_fixtures_of_a_tidy_run_stand_at_the_steps_they_are_built_for() {
    let tmp = TempDir::new().unwrap();
    let kept = std::env::var_os("MEMSTEAD_TIDY_FIXTURES").map(std::path::PathBuf::from);
    let cli = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    assert!(
        cli.exists(),
        "memstead CLI binary not built — run the workspace test surface (run-tests.sh)"
    );
    let fresh = |dir: std::path::PathBuf| {
        assert!(!dir.exists(), "{} holds a fixture already", dir.display());
        std::fs::create_dir_all(&dir).unwrap();
        dir
    };
    // The generated mem, filled with further tasks past `notice`, and
    // where asked past `warn`.
    let big = |dir: &Path, to_warn: bool| {
        generated_mem(&cli, dir);
        assert_eq!(count_bound_standing(&cli, dir), None, "3,000: below notice");
        land_generated(
            &cli,
            dir,
            generated_batch("task", 701, 12, |n| Some(format!("big--note-{n:04}"))),
        );
        assert_eq!(
            count_bound_standing(&cli, dir),
            Some((3012, "notice".to_string()))
        );
        if to_warn {
            land_generated(
                &cli,
                dir,
                generated_batch("task", 713, 9, |n| Some(format!("big--note-{n:04}"))),
            );
            assert_eq!(
                count_bound_standing(&cli, dir),
                Some((3021, "warn".to_string()))
            );
        }
    };
    match &kept {
        Some(root) => {
            big(&fresh(root.join("at-notice")), false);
            big(&fresh(root.join("at-warn")), true);
        }
        // One build passes through both steps.
        None => big(&fresh(tmp.path().join("at-warn")), true),
    }
    let root = kept.as_deref().unwrap_or(tmp.path());

    let dense = fresh(root.join("dense-at-warn"));
    dense_mem(&cli, &dense);
    assert_eq!(
        count_bound_standing(&cli, &dense),
        Some((44, "warn".to_string()))
    );
    // One entity is cited by nothing, and the gated note that carries a
    // check reads as confirmed by an identity that wrote none of it.
    let preview = |id: &str| -> Value {
        let text = cli_lands(&cli, &dense, &["delete", id, "--dry-run", "--json"]);
        serde_json::from_str(text[text.find('{').unwrap()..].trim()).unwrap()
    };
    let uncited: Vec<String> = {
        let text = cli_lands(
            &cli,
            &dense,
            &["list", "--mem", "big", "--limit", "100", "--json"],
        );
        let listed: Value = serde_json::from_str(text[text.find('{').unwrap()..].trim()).unwrap();
        listed["hits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hit| hit["id"].as_str().unwrap().to_string())
            .filter(|id| preview(id)["relations_incoming"] == json!(0))
            .collect()
    };
    assert_eq!(uncited, ["big--log-0009"]);
    assert_eq!(
        preview("big--log-format")["cited_burial"],
        json!({ "policy": "check", "check_kind": "x-burial", "standing": "confirmed_independent" })
    );
    assert_eq!(
        preview("big--port-number")["would_refuse"],
        json!(true),
        "the gated note without a check stays"
    );
    assert_eq!(
        preview("big--cache-rotation")["cited_burial"],
        json!({ "policy": "allow" })
    );

    let folder = folder_mem(&cli, &fresh(root.join("folder-at-warn")));
    assert_eq!(
        count_bound_standing(&cli, &folder),
        Some((13, "warn".to_string()))
    );
    assert_eq!(
        preview_of(&cli, &folder, "big--retry-count")["would_bury"],
        json!(false),
        "a delete on the folder mem is final"
    );
}

/// The delete preview of `id` in `ws`.
fn preview_of(cli: &Path, ws: &Path, id: &str) -> Value {
    let text = cli_lands(cli, ws, &["delete", id, "--dry-run", "--json"]);
    serde_json::from_str(text[text.find('{').unwrap()..].trim()).unwrap()
}

/// The package of the shape fixture: the scaffolded `note`, a `task`
/// and an `index` like it, and the declarations on the shape readings
/// in `readings` (the manifest's `readings:` block, or nothing).
fn shape_package(cli: &Path, ws: &Path, readings: &str) {
    cli_lands(cli, ws, &["schema", "new", "widgets"]);
    let base = std::fs::read_to_string(ws.join("widgets/types/note.yaml")).unwrap();
    for name in ["task", "index"] {
        std::fs::write(
            ws.join(format!("widgets/types/{name}.yaml")),
            base.replace("name: note", &format!("name: {name}")),
        )
        .unwrap();
    }
    let manifest = ws.join("widgets/schema.yaml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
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
    cli_lands(cli, ws, &["schema", "install", "widgets"]);
}

/// The declarations of the shape fixture: every reading that needs one
/// is declared, and steps stand on one figure of each reading so that
/// the fixture leaves some at `none`, some at `notice`, two at `warn`.
const SHAPE_READINGS: &str = "readings:
  - kind: type_share
    type: note
    thresholds:
      share: [{ at_least: 0.4, level: notice }, { at_least: 0.6, level: warn }]
  - kind: type_share
    type: task
  - kind: uncited_share
    type: task
    thresholds:
      share: [{ at_least: 0.8, level: warn }]
  - kind: uncited_share
    type: note
    relationships: [PART_OF]
  - kind: hub_degree
    thresholds:
      highest: [{ at_least: 4, level: notice }]
  - kind: depth
    entry_types: [index]
    thresholds:
      highest: [{ at_least: 5, level: notice }]
      unreachable: [{ at_least: 3, level: notice }, { at_least: 5, level: warn }]
  - kind: clusters
    thresholds:
      single_entity: [{ at_least: 3, level: notice }]
  - kind: components
    thresholds:
      count: [{ at_least: 6, level: warn }]
  - kind: citing_buried
    thresholds:
      count: [{ at_least: 1, level: notice }]
";

/// The shape fixture: a mem `shape` of eleven live entities whose
/// figures are known by construction.
///
/// - One index `Start` and the notes N1 and N2 form a triangle (Start
///   to N1, N1 to N2, N2 to Start).
/// - The notes N3, N4 and N5 form a second triangle (N3 to N4, N4 to
///   N5, N5 to N3), N2 points at N3, and N4 is `PART_OF` N3.
/// - The tasks T1 and T2 are a pair (T1 to T2); T3 and T4 stand alone.
/// - The task T5 points at `Gone`, a task that was buried before, and
///   at nothing else.
fn shape_mem(cli: &Path, ws: &Path, readings: &str) {
    cli_lands(cli, ws, &["mem-repo", "init", "."]);
    cli_lands(
        cli,
        ws,
        &["workspace", "allow-create", "--schema", "*", "*"],
    );
    shape_package(cli, ws, readings);
    cli_lands(
        cli,
        ws,
        &["mem", "init", "shape", "--schema", "widgets@0.1.0"],
    );
    let create = |kind: &str, title: &str| {
        cli_lands(
            cli,
            ws,
            &[
                "create",
                "--mem",
                "shape",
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
    };
    create("index", "Start");
    for n in 1..=5 {
        create("note", &format!("N{n}"));
        create("task", &format!("T{n}"));
    }
    create("task", "Gone");
    cli_lands(cli, ws, &["delete", "shape--gone", "--note", "fixture"]);
    let relate = |from: &str, rel: &str, to: &str| {
        cli_lands(
            cli,
            ws,
            &[
                "relate",
                &format!("shape--{from}"),
                rel,
                &format!("shape--{to}"),
                "--note",
                "fixture",
            ],
        );
    };
    for (from, to) in [
        ("start", "n1"),
        ("n1", "n2"),
        ("n2", "start"),
        ("n3", "n4"),
        ("n4", "n5"),
        ("n5", "n3"),
        ("n2", "n3"),
        ("t1", "t2"),
        ("t5", "gone"),
    ] {
        relate(from, "RELATES_TO", to);
    }
    relate("n4", "PART_OF", "n3");
}

/// Each reading of the closed list reports the figure the fixture was
/// built with, over the command line and over MCP, and two runs on the
/// same state report the same. The figures, derived from the fixture's
/// construction ([`shape_mem`]):
///
/// - Eleven live entities: 1 index, 5 notes, 5 tasks. A share has four
///   places.
/// - Degrees (edges to live entities of the mem, both directions):
///   Start 2, N1 2, N2 3, N3 4, N4 3, N5 2, T1 1, T2 1, T3 0, T4 0, T5 0
///   (its one edge ends at a buried entity). The ninetieth percentile
///   is the nearest rank: of five values the fifth.
/// - From `Start`: N1 and N2 at one hop, N3 at two, N4 and N5 at three;
///   the five tasks cannot be reached.
/// - Connected parts: the six of the two joined triangles, the pair,
///   and three single tasks. Clusters: each triangle, the pair, and the
///   three single tasks.
#[test]
fn each_shape_reading_reports_the_figures_its_fixture_was_built_with() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    let cli = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    assert!(
        cli.exists(),
        "memstead CLI binary not built — run the workspace test surface (run-tests.sh)"
    );
    shape_mem(&cli, ws, SHAPE_READINGS);

    let step = |figure: &str, value: Value, thresholds: Value, step: &str, about: Value| {
        json!({
            "about": about,
            "figure": figure,
            "value": value,
            "thresholds": thresholds,
            "step": step,
        })
    };
    let top = |rows: &[(&str, u64)]| {
        json!({
            "count": rows.len(),
            "items": rows
                .iter()
                .map(|(id, degree)| json!({ "id": format!("shape--{id}"), "degree": degree }))
                .collect::<Vec<_>>(),
        })
    };
    let hub_steps = json!([{ "at_least": 4, "level": "notice" }]);
    let expected = json!({
        "type_share": {
            "status": "declared",
            "cure": "remodel",
            "count": 2,
            "items": [
                { "type": "note", "entities": 5, "of": 11, "share": 0.4545 },
                { "type": "task", "entities": 5, "of": 11, "share": 0.4545 },
            ],
            "standing": [step(
                "share",
                json!(0.4545),
                json!([{ "at_least": 0.4, "level": "notice" }, { "at_least": 0.6, "level": "warn" }]),
                "notice",
                json!({ "type": "note" }),
            )],
        },
        "uncited_share": {
            "status": "declared",
            "cure": "tidy",
            "count": 2,
            "items": [
                // N3 is the one note a PART_OF edge points at.
                {
                    "type": "note", "relationships": ["PART_OF"], "uncited": 4, "of": 5, "share": 0.8,
                    "uncited_entities": {
                        "count": 4,
                        "items": ["shape--n1", "shape--n2", "shape--n4", "shape--n5"],
                    },
                },
                // T2 is the one task anything points at.
                {
                    "type": "task", "relationships": [], "uncited": 4, "of": 5, "share": 0.8,
                    "uncited_entities": {
                        "count": 4,
                        "items": ["shape--t1", "shape--t3", "shape--t4", "shape--t5"],
                    },
                },
            ],
            "standing": [step(
                "share",
                json!(0.8),
                json!([{ "at_least": 0.8, "level": "warn" }]),
                "warn",
                json!({ "type": "task", "relationships": [] }),
            )],
        },
        "hub_degree": {
            "status": "read",
            "cure": "remodel",
            "count": 3,
            "items": [
                { "type": "index", "entities": 1, "highest": 2, "p90": 2, "top": top(&[("start", 2)]) },
                {
                    "type": "note", "entities": 5, "highest": 4, "p90": 4,
                    "top": top(&[("n3", 4), ("n2", 3), ("n4", 3), ("n1", 2), ("n5", 2)]),
                },
                { "type": "task", "entities": 5, "highest": 1, "p90": 1, "top": top(&[("t1", 1), ("t2", 1)]) },
            ],
            "standing": [
                step("highest", json!(2), hub_steps.clone(), "none", json!({ "type": "index" })),
                step("highest", json!(4), hub_steps.clone(), "notice", json!({ "type": "note" })),
                step("highest", json!(1), hub_steps, "none", json!({ "type": "task" })),
            ],
        },
        "depth": {
            "status": "declared",
            "cure": "relate",
            "entry_types": ["index"],
            "entries": 1,
            "highest": 3,
            "p90": 3,
            "unreachable": 5,
            "unreachable_entities": {
                "count": 5,
                "items": ["shape--t1", "shape--t2", "shape--t3", "shape--t4", "shape--t5"],
            },
            "standing": [
                step(
                    "highest",
                    json!(3),
                    json!([{ "at_least": 5, "level": "notice" }]),
                    "none",
                    json!({ "entry_types": ["index"] }),
                ),
                step(
                    "unreachable",
                    json!(5),
                    json!([{ "at_least": 3, "level": "notice" }, { "at_least": 5, "level": "warn" }]),
                    "warn",
                    json!({ "entry_types": ["index"] }),
                ),
            ],
        },
        "clusters": {
            "status": "read",
            "cure": "remodel",
            "count": 6,
            "largest": 3,
            "of": 11,
            "largest_share": 0.2727,
            "single_entity": 3,
            "standing": [step(
                "single_entity",
                json!(3),
                json!([{ "at_least": 3, "level": "notice" }]),
                "notice",
                json!({}),
            )],
        },
        "components": {
            "status": "read",
            "cure": "relate",
            "count": 5,
            "largest": 6,
            "of": 11,
            "largest_share": 0.5455,
            "standing": [step(
                "count",
                json!(5),
                json!([{ "at_least": 6, "level": "warn" }]),
                "none",
                json!({}),
            )],
        },
        "citing_buried": {
            "status": "read",
            "cure": "relate",
            "count": 1,
            "of": 11,
            "standing": [step(
                "count",
                json!(1),
                json!([{ "at_least": 1, "level": "notice" }]),
                "notice",
                json!({}),
            )],
        },
    });

    let over_cli = || -> Value {
        let text = cli_lands(
            &cli,
            ws,
            &[
                "health",
                "--mem",
                "shape",
                "--include",
                "vital_signs",
                "--json",
            ],
        );
        let health: Value = serde_json::Deserializer::from_str(&text[text.find('{').unwrap()..])
            .into_iter::<Value>()
            .next()
            .unwrap()
            .unwrap();
        health["vital_signs"]["shape"]["readings"].clone()
    };
    let first = over_cli();
    assert_eq!(first, expected, "over the command line");
    assert_eq!(over_cli(), first, "a second run on the same state");
    // The axis holds the seven readings of the closed list and no other.
    let kinds: Vec<&str> = first
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut closed = memstead_schema::types::READING_KINDS.to_vec();
    closed.sort_unstable();
    assert_eq!(kinds, closed);

    let mut server = WireHarness::start(ws);
    let over_mcp = |server: &mut WireHarness| -> Value {
        let reply = server.call_tool(
            "memstead_health",
            json!({ "mem": "shape", "include": ["vital_signs"] }),
        );
        reply["structuredContent"]["vital_signs"]["shape"]["readings"].clone()
    };
    assert_eq!(over_mcp(&mut server), expected, "over MCP");
    assert_eq!(over_mcp(&mut server), expected, "a second call");
    // The schema reply carries the declarations, in both modes.
    for verbosity in ["lite", "full"] {
        let schema = server.call_tool(
            "memstead_schema",
            json!({ "name": "widgets@0.1.0", "verbosity": verbosity }),
        );
        let declared = &schema["structuredContent"]["readings"];
        assert_eq!(
            declared.as_array().map(Vec::len),
            Some(9),
            "{verbosity}: {schema}"
        );
        assert_eq!(
            declared[5],
            json!({
                "kind": "depth",
                "entry_types": ["index"],
                "thresholds": {
                    "highest": [{ "at_least": 5, "level": "notice" }],
                    "unreachable": [
                        { "at_least": 3, "level": "notice" },
                        { "at_least": 5, "level": "warn" },
                    ],
                },
            }),
            "{verbosity}"
        );
    }
    // The command line's text names each reading with its figures and
    // its cure, and beneath it each figure at notice or warn.
    let text = cli_lands(
        &cli,
        ws,
        &["health", "--mem", "shape", "--include", "vital_signs"],
    );
    for line in [
        "  - type_share: note 0.4545 (5 of 11); task 0.4545 (5 of 11); cure: the remodel skill",
        "    - type_share of type note, share: 0.4545 (notice from 0.4, warn from 0.6), step notice",
        "  - uncited_share: note by PART_OF 0.8 (4 of 5); task 0.8 (4 of 5); cure: the tidy skill",
        "    - uncited_share of type task, share: 0.8 (warn from 0.8), step warn",
        "  - hub_degree: index highest 2, p90 2; note highest 4, p90 4; task highest 1, p90 1; cure: the remodel skill",
        "    - hub_degree of type note, highest: 4 (notice from 4), step notice",
        "  - depth: highest 3, p90 3, unreachable 5; cure: relating entities",
        "    - depth from index, unreachable: 5 (notice from 3, warn from 5), step warn",
        "  - clusters: count 6, largest share 0.2727, single-entity 3; cure: the remodel skill",
        "  - components: count 5, largest share 0.5455; cure: relating entities",
        "  - citing_buried: count 1; cure: relating entities",
        "    - citing_buried, count: 1 (notice from 1), step notice",
    ] {
        assert!(
            text.lines().any(|l| l == line),
            "no line `{line}` in:\n{text}"
        );
    }
    assert!(
        !text.contains("components, count: 5"),
        "a figure below its first step has no line of its own:\n{text}"
    );
}

/// On a schema that declares nothing on the readings, the three that
/// need a declaration read `not_declared`, never a figure, and the
/// other four are read without steps.
#[test]
fn a_reading_that_needs_a_declaration_reads_not_declared_without_one() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    let cli = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    shape_mem(&cli, ws, "");
    let mut server = WireHarness::start(ws);
    let reply = server.call_tool(
        "memstead_health",
        json!({ "mem": "shape", "include": ["vital_signs"] }),
    );
    let readings = &reply["structuredContent"]["vital_signs"]["shape"]["readings"];
    for kind in ["type_share", "uncited_share", "depth"] {
        assert_eq!(
            readings[kind],
            json!({
                "status": "not_declared",
                "cure": memstead_schema::types::reading_cure(kind),
                "standing": [],
            }),
            "{kind}"
        );
    }
    for kind in ["hub_degree", "clusters", "components", "citing_buried"] {
        assert_eq!(readings[kind]["status"], json!("read"), "{kind}");
        assert_eq!(readings[kind]["standing"], json!([]), "{kind}");
    }
    assert_eq!(readings["components"]["count"], json!(5));
    let text = cli_lands(
        &cli,
        ws,
        &["health", "--mem", "shape", "--include", "vital_signs"],
    );
    for kind in ["type_share", "uncited_share", "depth"] {
        assert!(
            text.contains(&format!("  - {kind}: not_declared; cure: ")),
            "{kind}: {text}"
        );
    }
}

/// The readings of one mem are read on that mem's own front, whatever
/// stands beside it and under whichever name it is mounted. Three
/// states a grade of the first build found the cluster reading wrong
/// in, each held here for every reading:
///
/// - a workspace whose graph has no edge at all: every entity is a
///   cluster of one and a connected part of one;
/// - the same branch mounted under a second name: both names read the
///   same figures;
/// - edges into another mem and back: the figures of the mem do not
///   move, since such an edge is no part of its graph.
#[test]
fn the_readings_of_a_mem_do_not_depend_on_what_stands_beside_it() {
    let tmp = TempDir::new().unwrap();
    let cli = Path::new(memstead_mcp_bin())
        .parent()
        .expect("binary has a parent dir")
        .join("memstead");
    let readings_of = |ws: &Path, mem: &str| -> Value {
        let text = cli_lands(
            &cli,
            ws,
            &["health", "--mem", mem, "--include", "vital_signs", "--json"],
        );
        let health: Value = serde_json::Deserializer::from_str(&text[text.find('{').unwrap()..])
            .into_iter::<Value>()
            .next()
            .unwrap()
            .unwrap();
        health["vital_signs"][mem]["readings"].clone()
    };

    // --- No edge anywhere in the workspace ---
    let flat = tmp.path().join("flat");
    std::fs::create_dir_all(&flat).unwrap();
    cli_lands(&cli, &flat, &["mem-repo", "init", "."]);
    cli_lands(
        &cli,
        &flat,
        &["workspace", "allow-create", "--schema", "*", "*"],
    );
    shape_package(&cli, &flat, "");
    cli_lands(
        &cli,
        &flat,
        &["mem", "init", "shape", "--schema", "widgets@0.1.0"],
    );
    for title in ["One", "Two", "Three"] {
        cli_lands(
            &cli,
            &flat,
            &[
                "create",
                "--mem",
                "shape",
                "--type",
                "note",
                "--title",
                title,
                "--section",
                "summary=One line.",
                "--note",
                "fixture",
            ],
        );
    }
    let readings = readings_of(&flat, "shape");
    assert_eq!(
        (
            &readings["clusters"]["count"],
            &readings["clusters"]["largest"],
            &readings["clusters"]["single_entity"],
            &readings["clusters"]["largest_share"],
        ),
        (&json!(3), &json!(1), &json!(3), &json!(0.3333)),
        "three entities without an edge are three clusters of one: {readings}"
    );
    assert_eq!(readings["components"]["count"], json!(3));

    // --- The fixture, a second name for its branch, and another mem ---
    let ws = tmp.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    shape_mem(&cli, &ws, SHAPE_READINGS);
    let alone = readings_of(&ws, "shape");

    cli_lands(
        &cli,
        &ws,
        &[
            "mem",
            "mount",
            "twin",
            "--branch",
            "shape",
            "--capability",
            "write",
            "--operator-mode",
        ],
    );
    let under = |mem: &str| -> Value {
        // The ids a mount renders carry its own name; the figures are
        // compared with the name put back.
        let text = readings_of(&ws, mem).to_string();
        serde_json::from_str(&text.replace(&format!("{mem}--"), "shape--")).unwrap()
    };
    assert_eq!(
        under("shape"),
        alone,
        "the first name, with a second mounted"
    );
    assert_eq!(
        under("twin"),
        alone,
        "the second name reads the same figures"
    );

    cli_lands(
        &cli,
        &ws,
        &["mem", "init", "other", "--schema", "widgets@0.1.0"],
    );
    cli_lands(
        &cli,
        &ws,
        &["workspace", "grant-cross-link", "shape", "other"],
    );
    cli_lands(
        &cli,
        &ws,
        &["workspace", "grant-cross-link", "other", "shape"],
    );
    cli_lands(
        &cli,
        &ws,
        &[
            "create",
            "--mem",
            "other",
            "--type",
            "note",
            "--title",
            "Far",
            "--section",
            "summary=One line.",
            "--note",
            "fixture",
        ],
    );
    // T3 and T4 stand alone in the mem. Through the other mem they
    // would hang together, and with the first triangle too.
    for (from, to) in [
        ("shape--t3", "other--far"),
        ("other--far", "shape--t4"),
        ("other--far", "shape--n1"),
    ] {
        cli_lands(
            &cli,
            &ws,
            &["relate", from, "RELATES_TO", to, "--note", "fixture"],
        );
    }
    assert_eq!(
        under("shape"),
        alone,
        "edges into another mem and back move no figure of the mem"
    );
    assert_eq!(under("twin"), alone);

    // The other mem holds one entity and no edge of its own.
    let other = readings_of(&ws, "other");
    assert_eq!(other["clusters"]["count"], json!(1));
    assert_eq!(other["hub_degree"]["items"][0]["highest"], json!(0));

    // A burial in the other mem: `shape--t3` now cites a buried entity,
    // but one of another mem. The buried layer a reading counts is the
    // mem's own, so the count stays at one (T5, which cites `Gone`).
    cli_lands(
        &cli,
        &ws,
        &[
            "relate",
            "other--far",
            "RELATES_TO",
            "shape--t4",
            "--remove",
            "--note",
            "fixture",
        ],
    );
    cli_lands(
        &cli,
        &ws,
        &[
            "relate",
            "other--far",
            "RELATES_TO",
            "shape--n1",
            "--remove",
            "--note",
            "fixture",
        ],
    );
    // The scaffolded type refuses the burial of a cited entity, so the
    // citation is cut, the entity buried, and the citation set again.
    cli_lands(
        &cli,
        &ws,
        &[
            "relate",
            "shape--t3",
            "RELATES_TO",
            "other--far",
            "--remove",
            "--note",
            "fixture",
        ],
    );
    cli_lands(&cli, &ws, &["delete", "other--far", "--note", "fixture"]);
    cli_lands(
        &cli,
        &ws,
        &[
            "relate",
            "shape--t3",
            "RELATES_TO",
            "other--far",
            "--note",
            "fixture",
        ],
    );
    // An edge to the mem's own branch under its other name is an edge
    // within the mem, under either name: T4, which stood alone, now
    // hangs on the pair T1 and T2.
    cli_lands(
        &cli,
        &ws,
        &["workspace", "grant-cross-link", "shape", "twin"],
    );
    cli_lands(
        &cli,
        &ws,
        &[
            "relate",
            "shape--t4",
            "RELATES_TO",
            "twin--t1",
            "--note",
            "fixture",
        ],
    );
    let joined = under("shape");
    assert_eq!(
        (&joined["components"]["count"], &joined["clusters"]["count"]),
        (&json!(4), &json!(5)),
        "one connected part and one cluster fewer: {joined}"
    );
    assert_eq!(under("twin"), joined, "and the same under the other name");
    cli_lands(
        &cli,
        &ws,
        &[
            "relate",
            "shape--t4",
            "RELATES_TO",
            "twin--t1",
            "--remove",
            "--note",
            "fixture",
        ],
    );
    let after_the_burial = under("shape");
    assert_eq!(
        after_the_burial, alone,
        "a burial in another mem moves no figure of this mem"
    );
    assert_eq!(after_the_burial["citing_buried"]["count"], json!(1));
    assert_eq!(under("twin"), alone);
    // The signal beside the readings does list that citation.
    let text = cli_lands(
        &cli,
        &ws,
        &[
            "health",
            "--mem",
            "shape",
            "--include",
            "vital_signs",
            "--json",
        ],
    );
    assert!(
        text.contains("other--far"),
        "the signal lists the citation into the other mem's buried layer"
    );
}
