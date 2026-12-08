//! `xtask sizing-curve` — the measured operating-limits harness.
//!
//! Generates graded synthetic mem-repo workspaces entirely through the
//! product surface (`memstead mem-repo init` → `memstead mem init` →
//! `memstead batch-create`), then times the four everyday cold-CLI
//! operations at every size point:
//!
//! - **boot** — first command against a cold engine (`memstead list
//!   --limit 1`): process spawn + engine boot + full workspace load,
//!   which is exactly what a user's first command pays.
//! - **update** — one `memstead update --auto-hash --append …`,
//!   including the write commit and index invalidation.
//! - **search** — `memstead search` immediately after the update, i.e.
//!   the run that pays the search-index rebuild.
//! - **overview** — `memstead overview`, the community/summary path.
//!
//! Then the **warm path** at the same size point: one `memstead-mcp`
//! server is spawned over the workspace, boots once (a warm-up call
//! absorbs the load), and the three reads an agent issues most are
//! timed per call, request-to-reply over the server's stdio JSON-RPC:
//!
//! - **warm search** — `memstead_search` for a term present in the
//!   corpus, `limit` 10.
//! - **warm entity** — `memstead_entity` with `include_relations`, the
//!   read that scans the store for incoming edges.
//! - **warm overview** — `memstead_overview`, the workspace-global
//!   partition and roster.
//!
//! The warm figures are what a long-lived agent session pays per
//! call after boot; the cold figures are what a fresh CLI command
//! pays. Both come from the same corpus and the same binaries.
//!
//! Every workspace lives in a `tempfile::TempDir` and is deleted when
//! the run ends — a harness run leaves no state behind that `git
//! status` or the test suite would see. Results are written as one
//! machine-readable JSON document (`format: "sizing-curve/v2"`; v1
//! carried the cold leg alone, v2 adds the warm leg beside it); the
//! committed curve document `docs/sizing-curve.md` is written from that
//! output, never from prose estimates.
//!
//! Deliberately measurement-only: the harness contains no engine code
//! and no tuning knobs that would change engine behaviour.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::{Value, json};

/// `xtask sizing-curve` arguments.
#[derive(clap::Args, Debug)]
pub struct SizingArgs {
    /// Comma-separated workspace sizes (entity counts) to measure.
    /// The default grid spans below, inside, and above the advertised
    /// 1,000–5,000 range.
    #[arg(long, default_value = "500,2500,5000,7500")]
    pub sizes: String,

    /// Timed iterations per cold operation per size (median is reported).
    #[arg(long, default_value_t = 3)]
    pub iterations: usize,

    /// Timed calls per warm operation per size (median is reported). Warm
    /// calls are sub-millisecond at the small end, so the warm leg runs
    /// more of them and reports microseconds.
    #[arg(long, default_value_t = 20)]
    pub warm_iterations: usize,

    /// Where to write the machine-readable results JSON.
    #[arg(long, default_value = "target/sizing-curve.json")]
    pub output: PathBuf,

    /// Path to a pre-built `memstead` binary. When omitted, the harness
    /// builds `memstead-cli` in release mode and uses that — benchmark
    /// numbers from a debug binary would be fiction.
    #[arg(long)]
    pub memstead: Option<PathBuf>,

    /// Path to a pre-built `memstead-mcp` binary for the warm leg. When
    /// omitted, the harness builds `memstead-mcp` in release mode
    /// beside the CLI.
    #[arg(long)]
    pub memstead_mcp: Option<PathBuf>,
}

#[derive(Serialize)]
struct Results {
    format: &'static str,
    /// Host fingerprint — the curve is hardware-relative.
    host: Host,
    /// Release binaries the run used: the CLI (cold leg) and the MCP
    /// server (warm leg).
    binary: String,
    mcp_binary: String,
    iterations: usize,
    warm_iterations: usize,
    sizes: Vec<SizePoint>,
}

#[derive(Serialize)]
struct Host {
    os: String,
    arch: String,
    /// Best-effort CPU model string (empty when the probe fails).
    cpu: String,
}

#[derive(Serialize)]
struct SizePoint {
    entities: usize,
    /// Wall-clock of the whole corpus generation leg (init + one
    /// `batch-create` call) — context, not one of the four operations.
    generation_ms: u128,
    boot: OpStats,
    update: OpStats,
    search: OpStats,
    overview: OpStats,
    /// Warm leg: one long-lived MCP server, boot paid once and excluded,
    /// per-call request-to-reply time in microseconds.
    warm_search: WarmStats,
    warm_entity: WarmStats,
    warm_overview: WarmStats,
}

#[derive(Serialize)]
struct WarmStats {
    median_us: u128,
    runs_us: Vec<u128>,
}

impl WarmStats {
    fn from_runs(runs: Vec<u128>) -> Self {
        let mut sorted = runs.clone();
        sorted.sort_unstable();
        Self {
            median_us: sorted[sorted.len() / 2],
            runs_us: runs,
        }
    }
}

#[derive(Serialize)]
struct OpStats {
    median_ms: u128,
    runs_ms: Vec<u128>,
}

impl OpStats {
    fn from_runs(mut runs: Vec<u128>) -> Self {
        let mut sorted = runs.clone();
        sorted.sort_unstable();
        let median_ms = sorted[sorted.len() / 2];
        runs.shrink_to_fit();
        Self {
            median_ms,
            runs_ms: runs,
        }
    }
}

pub fn run(args: SizingArgs) -> Result<()> {
    let sizes: Vec<usize> = args
        .sizes
        .split(',')
        .map(|s| s.trim().parse::<usize>())
        .collect::<std::result::Result<_, _>>()
        .context("--sizes must be comma-separated entity counts")?;
    if sizes.is_empty() || args.iterations == 0 || args.warm_iterations == 0 {
        bail!("need at least one size and one iteration per leg");
    }

    let (binary, mcp_binary) = match (args.memstead, args.memstead_mcp) {
        (Some(cli), Some(mcp)) => (cli, mcp),
        (cli, mcp) => {
            let (built_cli, built_mcp) = build_release_binaries()?;
            (cli.unwrap_or(built_cli), mcp.unwrap_or(built_mcp))
        }
    };
    if !binary.exists() {
        bail!("memstead binary not found at {}", binary.display());
    }
    if !mcp_binary.exists() {
        bail!("memstead-mcp binary not found at {}", mcp_binary.display());
    }

    let mut points = Vec::new();
    for &n in &sizes {
        eprintln!("── size {n}: generating workspace…");
        let ws = tempfile::TempDir::new().context("create temp workspace")?;
        let gen_start = Instant::now();
        generate_workspace(&binary, ws.path(), n)?;
        let generation_ms = gen_start.elapsed().as_millis();
        eprintln!("   generated in {generation_ms} ms; measuring…");

        let mut boot = Vec::new();
        let mut update = Vec::new();
        let mut search = Vec::new();
        let mut overview = Vec::new();
        for iter in 0..args.iterations {
            // boot: first command against a cold engine.
            boot.push(timed(&binary, ws.path(), &["list", "--limit", "1"])?);
            // update: one mutation including its index invalidation.
            // A fresh appended sentence per iteration keeps the write
            // non-trivial and the search term below present.
            let target = format!("bench--topic-{}", (iter % n.min(50)) + 1);
            let append = format!("purpose=Benchmark touch {iter}, quicksilver probe.");
            update.push(timed(
                &binary,
                ws.path(),
                &["update", &target, "--auto-hash", "--append", &append],
            )?);
            // search: the first search after a mutation pays the
            // index rebuild.
            search.push(timed(
                &binary,
                ws.path(),
                &["search", "quicksilver", "--limit", "10"],
            )?);
            // overview: the community/summary path.
            overview.push(timed(&binary, ws.path(), &["overview"])?);
        }
        // Warm leg: one server over the same workspace, boot paid once.
        eprintln!("   cold leg done; warm leg…");
        let mut session = McpSession::start(&mcp_binary, ws.path())?;
        // Warm-up: absorbs the boot and the first partition; not timed.
        session.call_tool("memstead_overview", json!({}))?;
        let mut warm_search = Vec::new();
        let mut warm_entity = Vec::new();
        let mut warm_overview = Vec::new();
        for iter in 0..args.warm_iterations {
            let target = format!("bench--topic-{}", (iter % n.min(50)) + 1);
            warm_search.push(session.timed_call(
                "memstead_search",
                json!({ "query": { "any": ["quicksilver"] }, "limit": 10 }),
            )?);
            warm_entity.push(session.timed_call(
                "memstead_entity",
                json!({ "id": target, "include_relations": true }),
            )?);
            warm_overview.push(session.timed_call("memstead_overview", json!({}))?);
        }
        drop(session);
        points.push(SizePoint {
            entities: n,
            generation_ms,
            boot: OpStats::from_runs(boot),
            update: OpStats::from_runs(update),
            search: OpStats::from_runs(search),
            overview: OpStats::from_runs(overview),
            warm_search: WarmStats::from_runs(warm_search),
            warm_entity: WarmStats::from_runs(warm_entity),
            warm_overview: WarmStats::from_runs(warm_overview),
        });
        // TempDir drop deletes the workspace — no residue.
    }

    let results = Results {
        format: "sizing-curve/v2",
        host: host_fingerprint(),
        binary: binary.display().to_string(),
        mcp_binary: mcp_binary.display().to_string(),
        iterations: args.iterations,
        warm_iterations: args.warm_iterations,
        sizes: points,
    };
    if let Some(parent) = args.output.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    std::fs::write(&args.output, serde_json::to_string_pretty(&results)?)
        .with_context(|| format!("write {}", args.output.display()))?;

    // Human summary on stderr; the JSON file is the machine contract.
    eprintln!(
        "\nentities  boot  update  search  overview (median ms) | warm search  warm entity  warm overview (median µs)"
    );
    for p in &results.sizes {
        eprintln!(
            "{:>8}  {:>4}  {:>6}  {:>6}  {:>8} | {:>11}  {:>11}  {:>13}",
            p.entities,
            p.boot.median_ms,
            p.update.median_ms,
            p.search.median_ms,
            p.overview.median_ms,
            p.warm_search.median_us,
            p.warm_entity.median_us,
            p.warm_overview.median_us,
        );
    }
    eprintln!("\nresults written to {}", args.output.display());
    Ok(())
}

/// Build the release `memstead` and `memstead-mcp` binaries and return
/// their paths (CLI first).
fn build_release_binaries() -> Result<(PathBuf, PathBuf)> {
    let root = crate::workspace_root();
    eprintln!("building release memstead and memstead-mcp binaries…");
    let status = Command::new("cargo")
        .args([
            "build",
            "--release",
            "-p",
            "memstead-cli",
            "-p",
            "memstead-mcp",
        ])
        .current_dir(&root)
        .status()
        .context("spawn cargo build")?;
    if !status.success() {
        bail!("cargo build --release -p memstead-cli -p memstead-mcp failed");
    }
    Ok((
        root.join("target/release/memstead"),
        root.join("target/release/memstead-mcp"),
    ))
}

/// One long-lived `memstead-mcp` child over stdio JSON-RPC: the warm
/// leg's instrument. The same newline-delimited protocol the MCP wire
/// tests drive; here every call is timed request-to-reply.
struct McpSession {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    reader: BufReader<ChildStdout>,
    next_id: i64,
}

impl McpSession {
    fn start(binary: &Path, cwd: &Path) -> Result<Self> {
        let mut child = Command::new(binary)
            .current_dir(cwd)
            .env("MEMSTEAD_OPERATOR_MODE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("spawn memstead-mcp")?;
        let stdin = child.stdin.take().context("child stdin")?;
        let stdout = child.stdout.take().context("child stdout")?;
        let mut session = Self {
            child: Some(child),
            stdin: Some(stdin),
            reader: BufReader::new(stdout),
            next_id: 0,
        };
        let id = session.send(
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "xtask-sizing-curve", "version": "0" }
            }),
        )?;
        session.read_response(id, Duration::from_secs(120))?;
        session.notify("notifications/initialized", json!({}))?;
        Ok(session)
    }

    fn send(&mut self, method: &str, params: Value) -> Result<i64> {
        self.next_id += 1;
        let id = self.next_id;
        let line = serde_json::to_string(&json!({
            "jsonrpc": "2.0", "id": id, "method": method, "params": params,
        }))?;
        let stdin = self.stdin.as_mut().context("stdin open")?;
        writeln!(stdin, "{line}")?;
        stdin.flush()?;
        Ok(id)
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        let line = serde_json::to_string(&json!({
            "jsonrpc": "2.0", "method": method, "params": params,
        }))?;
        let stdin = self.stdin.as_mut().context("stdin open")?;
        writeln!(stdin, "{line}")?;
        stdin.flush()?;
        Ok(())
    }

    fn read_response(&mut self, want_id: i64, timeout: Duration) -> Result<Value> {
        let deadline = Instant::now() + timeout;
        let mut line = String::new();
        loop {
            if Instant::now() >= deadline {
                bail!("no JSON-RPC response with id={want_id} within {timeout:?}");
            }
            line.clear();
            match self.reader.read_line(&mut line)? {
                0 => bail!("memstead-mcp closed stdout before id={want_id}"),
                _ => {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
                        continue;
                    };
                    if value.get("id").and_then(Value::as_i64) == Some(want_id) {
                        return Ok(value);
                    }
                }
            }
        }
    }

    /// `tools/call`, failing loudly on a JSON-RPC error or a tool-level
    /// error envelope (`isError`): a refused call is not a measurement.
    fn call_tool(&mut self, name: &str, arguments: Value) -> Result<Value> {
        let id = self.send(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )?;
        let response = self.read_response(id, Duration::from_secs(120))?;
        if let Some(err) = response.get("error") {
            bail!("{name}: JSON-RPC error {err}");
        }
        let result = response
            .get("result")
            .cloned()
            .context("tools/call reply carries no result")?;
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            bail!("{name} refused: {result}");
        }
        Ok(result)
    }

    /// Time one call, request written to reply read, in microseconds.
    fn timed_call(&mut self, name: &str, arguments: Value) -> Result<u128> {
        let start = Instant::now();
        self.call_tool(name, arguments)?;
        Ok(start.elapsed().as_micros())
    }
}

impl Drop for McpSession {
    fn drop(&mut self) {
        drop(self.stdin.take());
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Set up one mem-repo workspace with `n` entities through the product
/// surface: `mem-repo init` → `mem init bench` → one `batch-create`.
fn generate_workspace(binary: &Path, ws: &Path, n: usize) -> Result<()> {
    run_ok(binary, ws, &["mem-repo", "init", "."])?;
    // Mem creation is refused by default (`MEM_PATH_NOT_ALLOWED` without
    // an allowlist rule); the grant is the operator act the harness
    // performs on its own throwaway workspace. `--schema *` keeps the
    // harness version-agnostic: `mem init` still pins the binary's
    // default generation.
    run_ok(
        binary,
        ws,
        &["workspace", "allow-create", "bench", "--schema", "*"],
    )?;
    run_ok(binary, ws, &["mem", "init", "bench", "--no-gitignore"])?;

    let corpus = corpus_json(n);
    let corpus_path = ws.join("corpus.json");
    std::fs::write(&corpus_path, corpus)?;
    run_ok(
        binary,
        ws,
        &["batch-create", "--from", corpus_path.to_str().unwrap()],
    )?;
    // The corpus file is inside the TempDir; it dies with the
    // workspace. Remove eagerly anyway so the measured workspace holds
    // only engine-owned state.
    std::fs::remove_file(&corpus_path).ok();
    Ok(())
}

/// Synthetic corpus: `n` spec entities with realistic density —
/// two-to-three prose sections, rotating `level` metadata, two explicit
/// edges to earlier entities (USES / DEPENDS_ON), and one body
/// wiki-link (which alias-emits REFERENCES): typed prose at an edge
/// density of ~3 per entity.
fn corpus_json(n: usize) -> String {
    let levels = ["M0", "M0", "M0", "M1", "M2"]; // mostly concrete, like real mems
    let mut creates = Vec::with_capacity(n);
    for i in 1..=n {
        let level = levels[i % levels.len()];
        let link = if i > 1 {
            format!(" It builds on [[topic-{}]].", ((i - 2) % (i - 1)) + 1)
        } else {
            String::new()
        };
        let identity = format!(
            "Synthetic subject number {i} in the sizing corpus, one of {n} \
             entities generated to measure engine behaviour at scale. This \
             sentence exists to give the section body a realistic prose \
             length rather than a stub marker.{link}"
        );
        let purpose = format!(
            "Provides measurement mass for the sizing curve: entity {i} of \
             {n} contributes typical section text, metadata, and edges."
        );
        let specifies = format!(
            "- Grid position {i}\n- Level {level}\n- Two outgoing edges to \
             earlier grid entities\n- One body wiki-link for the alias pass"
        );
        let mut relations = Vec::new();
        if i > 2 {
            relations.push(serde_json::json!({
                "rel_type": "USES",
                "target": format!("bench--topic-{}", i - 1),
            }));
            relations.push(serde_json::json!({
                "rel_type": "DEPENDS_ON",
                "target": format!("bench--topic-{}", i - 2),
            }));
        }
        creates.push(serde_json::json!({
            "title": format!("Topic {i}"),
            "entity_type": "spec",
            "sections": {
                "identity": identity,
                "purpose": purpose,
                "specifies": specifies,
            },
            "metadata": { "level": level },
            "relations": relations,
        }));
    }
    serde_json::to_string(&serde_json::json!({ "creates": creates })).expect("corpus serialises")
}

/// Run the binary, fail loudly on non-zero exit.
fn run_ok(binary: &Path, cwd: &Path, args: &[&str]) -> Result<()> {
    let out = Command::new(binary)
        .args(args)
        .current_dir(cwd)
        .env("MEMSTEAD_OPERATOR_MODE", "1")
        .output()
        .with_context(|| format!("spawn memstead {args:?}"))?;
    if !out.status.success() {
        bail!(
            "memstead {args:?} failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
    }
    Ok(())
}

/// Run the binary and return wall-clock milliseconds (spawn to exit).
fn timed(binary: &Path, cwd: &Path, args: &[&str]) -> Result<u128> {
    let start = Instant::now();
    run_ok(binary, cwd, args)?;
    Ok(start.elapsed().as_millis())
}

fn host_fingerprint() -> Host {
    let cpu = Command::new("sysctl")
        .args(["-n", "machdep.cpu.brand_string"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .or_else(|| {
            std::fs::read_to_string("/proc/cpuinfo").ok().and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("model name"))
                    .and_then(|l| l.split(':').nth(1))
                    .map(|v| v.trim().to_string())
            })
        })
        .unwrap_or_default();
    Host {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        cpu,
    }
}

// ---------------------------------------------------------------------
// `xtask buried-load`: what the buried layer costs the front
// ---------------------------------------------------------------------

/// `xtask buried-load` arguments.
#[derive(clap::Args, Debug)]
pub struct BuriedLoadArgs {
    /// Live entities in both workspaces.
    #[arg(long, default_value_t = 2000)]
    pub live: usize,

    /// Entities created and then deleted (buried) in the measured
    /// workspace. The baseline workspace never holds them.
    #[arg(long, default_value_t = 20000)]
    pub buried: usize,

    /// Timed cold boots per workspace (the median is compared).
    #[arg(long, default_value_t = 7)]
    pub iterations: usize,

    /// The most the measured workspace's median cold boot may cost,
    /// as a multiple of the baseline's. Above it the command fails.
    #[arg(long, default_value_t = 2.0)]
    pub max_ratio: f64,

    /// Where to write the machine-readable result.
    #[arg(long, default_value = "target/buried-load.json")]
    pub output: PathBuf,

    /// Path to a pre-built release `memstead` binary.
    #[arg(long)]
    pub memstead: Option<PathBuf>,

    /// Path to a pre-built release `memstead-mcp` binary.
    #[arg(long)]
    pub memstead_mcp: Option<PathBuf>,
}

#[derive(Serialize)]
struct BuriedLoadResult {
    format: &'static str,
    host: Host,
    live: usize,
    buried: usize,
    iterations: usize,
    /// Cold boot (`memstead list --limit 1`) of the workspace that
    /// never buried anything, per run and as a median, in milliseconds.
    baseline_boot_ms: OpStats,
    /// The same on the workspace with the buried layer.
    buried_boot_ms: OpStats,
    ratio: f64,
    max_ratio: f64,
    /// The default search returned the same hits on both workspaces.
    default_search_identical: bool,
    /// Cold `memstead search --include-buried` on the measured
    /// workspace, for the record: what asking for the layer costs.
    include_buried_search_ms: OpStats,
    /// Burial documents on the measured mem's branch and their total
    /// size, read through the product (`git` is never called here): the
    /// count of buried hits a search over the layer reports.
    buried_hits_reported: u64,
    bury_seconds: f64,
}

/// Generate two workspaces through the product surface, one with
/// `live` entities and one with the same `live` entities plus `buried`
/// more that were created and then deleted, and compare what a cold
/// boot costs on each: the measure `sizing-curve` calls boot. Fails
/// when the buried layer costs the front more than `max_ratio` times
/// the baseline, or when a default search answers differently.
///
/// The fixture is generated at run time and lives in temp directories
/// that are deleted afterwards. Burying goes through one `memstead-mcp`
/// server (a read for the hash, then `memstead_delete`), which is the
/// only practical way to make twenty thousand real burials; nothing
/// here writes a burial record by hand.
pub fn run_buried_load(args: BuriedLoadArgs) -> Result<()> {
    if args.live == 0 || args.iterations == 0 {
        bail!("need at least one live entity and one iteration");
    }
    let (binary, mcp_binary) = match (args.memstead, args.memstead_mcp) {
        (Some(cli), Some(mcp)) => (cli, mcp),
        (cli, mcp) => {
            let (built_cli, built_mcp) = build_release_binaries()?;
            (cli.unwrap_or(built_cli), mcp.unwrap_or(built_mcp))
        }
    };

    eprintln!("── baseline: {} live entities…", args.live);
    let baseline = tempfile::TempDir::new().context("create baseline workspace")?;
    generate_workspace(&binary, baseline.path(), args.live)?;

    eprintln!(
        "── measured: {} live entities, {} to bury…",
        args.live, args.buried
    );
    let measured = tempfile::TempDir::new().context("create measured workspace")?;
    generate_workspace(&binary, measured.path(), args.live)?;
    // The entities to bury: no edges and no links, so nothing cites
    // them and a delete is not refused for a referrer.
    let past: Vec<Value> = (1..=args.buried)
        .map(|i| {
            json!({
                "title": format!("Past {i}"),
                "entity_type": "spec",
                "sections": {
                    "identity": format!(
                        "Former subject number {i}, created to be buried: it stands \
                         for an entry a mem once held at its front and let go."
                    ),
                    "purpose": format!("Measurement mass for the buried layer, entry {i}."),
                },
                "metadata": { "level": "M0" },
            })
        })
        .collect();
    // In slices, so one commit does not carry twenty thousand files.
    for (n, slice) in past.chunks(2000).enumerate() {
        let path = measured.path().join(format!("past-{n}.json"));
        std::fs::write(&path, serde_json::to_string(&json!({ "creates": slice }))?)?;
        run_ok(
            &binary,
            measured.path(),
            &["batch-create", "--from", path.to_str().unwrap()],
        )?;
        std::fs::remove_file(&path).ok();
    }
    let bury_start = Instant::now();
    {
        let mut session = McpSession::start(&mcp_binary, measured.path())?;
        for i in 1..=args.buried {
            let id = format!("bench--past-{i}");
            let read = session.call_tool("memstead_entity", json!({ "id": id }))?;
            let hash = read["structuredContent"]["_hash"]
                .as_str()
                .context("entity read carries _hash")?
                .to_string();
            let deleted = session.call_tool(
                "memstead_delete",
                json!({ "id": id, "expected_hash": hash, "note": "left the front" }),
            )?;
            if deleted["structuredContent"]["buried"] != json!(true) {
                bail!("delete of {id} did not bury: {deleted}");
            }
            if i % 2000 == 0 {
                eprintln!("   buried {i}/{}", args.buried);
            }
        }
    }
    let bury_seconds = bury_start.elapsed().as_secs_f64();

    let boot = |ws: &Path| -> Result<Vec<u128>> {
        // One untimed run first: the first process after generation
        // pays filesystem cache effects that belong to neither side.
        timed(&binary, ws, &["list", "--limit", "1"])?;
        (0..args.iterations)
            .map(|_| timed(&binary, ws, &["list", "--limit", "1"]))
            .collect()
    };
    eprintln!("── measuring cold boot, {} runs each…", args.iterations);
    let baseline_boot = OpStats::from_runs(boot(baseline.path())?);
    let buried_boot = OpStats::from_runs(boot(measured.path())?);
    let ratio = buried_boot.median_ms as f64 / (baseline_boot.median_ms.max(1)) as f64;

    // The default search, compared answer for answer. The terms are
    // ones the buried entities carry too ("subject" stands in every
    // buried summary, "measurement" in every buried body), and the
    // query-less listing is compared as well: a search that let the
    // buried layer in would change totals, hits or facets here. A term
    // only the live corpus carries could not notice it.
    let search_answer = |ws: &Path, query: &[&str]| -> Result<Value> {
        let mut argv = vec!["search"];
        argv.extend_from_slice(query);
        argv.extend_from_slice(&["--limit", "200", "--json", "--quiet"]);
        let out = Command::new(&binary)
            .args(&argv)
            .current_dir(ws)
            .env("MEMSTEAD_OPERATOR_MODE", "1")
            .output()
            .context("spawn memstead search")?;
        if !out.status.success() {
            bail!(
                "memstead {argv:?} failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let mut body: Value =
            serde_json::from_slice(&out.stdout).context("search --json parses")?;
        // The two workspaces were written at different moments: the
        // timestamps differ by construction and are no part of the
        // comparison.
        for hit in body["hits"].as_array_mut().into_iter().flatten() {
            if let Some(obj) = hit.as_object_mut() {
                obj.remove("last_modified");
            }
        }
        Ok(body)
    };
    let mut default_search_identical = true;
    for query in [&["subject"][..], &["measurement"][..], &[][..]] {
        let on_baseline = search_answer(baseline.path(), query)?;
        let on_measured = search_answer(measured.path(), query)?;
        let names_a_layer = on_measured["hits"]
            .as_array()
            .is_some_and(|hits| hits.iter().any(|h| h.get("layer").is_some()))
            || on_measured["facets"].get("by_layer").is_some();
        let empty = on_baseline["hits"].as_array().is_none_or(|h| h.is_empty());
        if on_baseline != on_measured || names_a_layer || empty {
            eprintln!("default search {query:?} differs between the workspaces");
            default_search_identical = false;
        }
    }

    let include_buried: Vec<u128> = (0..args.iterations.min(3))
        .map(|_| {
            timed(
                &binary,
                measured.path(),
                &["search", "former", "--include-buried", "--limit", "5"],
            )
        })
        .collect::<Result<_>>()?;
    let (_, layered) = {
        let mut argv = vec!["search", "--include-buried", "--limit", "1", "--json"];
        argv.push("--quiet");
        let out = Command::new(&binary)
            .args(&argv)
            .current_dir(measured.path())
            .env("MEMSTEAD_OPERATOR_MODE", "1")
            .output()
            .context("spawn memstead search --include-buried")?;
        let body: Value =
            serde_json::from_slice(&out.stdout).context("search --include-buried parses")?;
        ((), body)
    };
    let buried_hits_reported = layered["facets"]["by_layer"]["buried"]
        .as_u64()
        .unwrap_or(0);

    let result = BuriedLoadResult {
        format: "buried-load/v1",
        host: host_fingerprint(),
        live: args.live,
        buried: args.buried,
        iterations: args.iterations,
        baseline_boot_ms: baseline_boot,
        buried_boot_ms: buried_boot,
        ratio,
        max_ratio: args.max_ratio,
        default_search_identical,
        include_buried_search_ms: OpStats::from_runs(include_buried),
        buried_hits_reported,
        bury_seconds,
    };
    if let Some(parent) = args.output.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    std::fs::write(&args.output, serde_json::to_string_pretty(&result)?)?;
    println!("{}", serde_json::to_string_pretty(&result)?);
    if result.buried_hits_reported != args.buried as u64 {
        bail!(
            "the buried layer holds {} records, expected {}",
            result.buried_hits_reported,
            args.buried
        );
    }
    if !result.default_search_identical {
        bail!("a default search answered differently with a buried layer present");
    }
    if result.ratio > args.max_ratio {
        bail!(
            "cold boot with the buried layer cost {:.2}x the baseline (limit {:.2}x)",
            result.ratio,
            args.max_ratio
        );
    }
    Ok(())
}
