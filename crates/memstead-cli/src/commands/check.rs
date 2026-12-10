//! `memstead check` — record a check of one entity, or a batch of checks from a file.
//!
//! Mirrors the MCP `memstead_check` tool 1:1. A check is the
//! engine-recorded act of verification: verdict from the closed
//! vocabulary (`ok` | `failed`), optional method note,
//! provenance (actor, client, the session's `--role`), and the
//! entity's `content_hash` at check time — appended where the mem's
//! rows live: a git-branch mem's checks ref in its store, when the mount
//! may check into it, the workspace's ledger file otherwise. Checking
//! mutates nothing:
//! no entity write, no mem commit. Derived check state is served by
//! `memstead entity <id> --provenance`.
//!
//! `--from <file>` records many checks in ONE engine boot — the batch
//! family's contract applies: every entry is validated up front
//! (verdict and kind vocabulary, entity existence) and any invalid
//! entry refuses the WHOLE batch naming every failing entry; nothing
//! is recorded on a refusal. The need is measured, not hypothetical:
//! one run paid 242 engine boots for 242 verdicts.

use clap::Parser;
use memstead_base::EntityId;
use memstead_base::check::{CheckFinding, CheckKind, RecordKind, VERDICTS, Verdict};
use memstead_base::vcs::Actor;
use serde::Deserialize;

use crate::CliError;
use crate::output::{ExitKind, print_json, print_markdown};
use crate::setup::CliContext;

#[derive(Parser, Debug)]
pub struct Args {
    /// Full entity id (`mem--slug`) of the entity that was checked.
    #[arg(required_unless_present = "from", conflicts_with = "from")]
    pub id: Option<String>,

    /// The verdict: `ok` | `failed`. The vocabulary is closed —
    /// nuance goes in `--method` or in process-mem entities.
    #[arg(long, required_unless_present = "from", conflicts_with = "from")]
    pub verdict: Option<String>,

    /// Free-text method note — how the check was performed. For a
    /// conformance check, name the judging model here.
    #[arg(long, conflicts_with = "from")]
    pub method: Option<String>,

    /// The check kind: `verification` (default — "I checked this
    /// entity's content") | `conformance` (a semantic judgment
    /// against the type's schema prose; the engine stamps the mem's
    /// schema pin into the record, and the verdict goes stale when
    /// the content hash moves OR the pin changes) | `x-<name>` (a
    /// caller-declared kind the engine records verbatim and never
    /// interprets: it stamps no pin, moves no state, and health lists
    /// it by count). Anything else refuses `INVALID_CHECK_KIND`.
    #[arg(long, conflicts_with = "from")]
    pub kind: Option<String>,

    /// A structured finding as JSON: `{"code": "...", "message": "...",
    /// "section"?: "<key>", "evidence"?: "..."}`. Persisted on the
    /// ledger line, echoed on the output, rendered by `health --include
    /// checks` under the entity's latest verdict. The wrapper shape is
    /// fixed and refuses unknown keys (`INVALID_CHECK_FINDING`). `code`
    /// in `UPPER_SNAKE` is the engine's namespace and must name a health
    /// condition (`memstead health --help`, under `--strict`): with
    /// `--verdict failed` and a `--method` naming the owner and the
    /// closing plan, such a record ACKNOWLEDGES that finding on the
    /// entity for `health --strict`, and a later `ok` on the same
    /// condition withdraws it; any other spelling (`hidden-premise`) is
    /// your own vocabulary and acknowledges nothing.
    #[arg(long, value_name = "JSON", conflicts_with = "from")]
    pub finding: Option<String>,

    /// When the check was MADE, when that is not now: an ISO-8601 UTC
    /// instant (`YYYY-MM-DDTHH:MM:SSZ`) or a civil date (`YYYY-MM-DD`,
    /// midnight UTC). For a recorder transcribing checks made earlier or
    /// out of order: the record stores it as `observed_at` beside the
    /// engine's own write time `ts`. It is the record's time of the act
    /// (`observed_at` where present, `ts` otherwise), and the newest record
    /// of a kind is the one whose act is latest, never the one the ledger
    /// holds last: a line the engine carried across a licensed transition
    /// stands over the record it carried, and equal times are ordered by
    /// the rows' bytes, so two machines holding the same rows read the
    /// same newest. A shape the parser does not read, or an instant more than
    /// five minutes ahead of the engine's clock, refuses `INVALID_INPUT`.
    #[arg(long = "observed-at", value_name = "ISO-8601", conflicts_with = "from")]
    pub observed_at: Option<String>,

    /// Record a batch of checks from a JSON file in one engine boot:
    /// `{"checks": [{"id": "...", "verdict": "ok", "method": "...",
    /// "kind": "...", "finding": {...}, "observed_at": "..."}, ...]}` —
    /// `method`, `kind`, `finding` and `observed_at` optional per entry,
    /// mirroring the single form. All-or-nothing: any invalid entry
    /// (unknown verdict or kind, missing entity, unreadable or future
    /// `observed_at`) refuses the whole batch and names EVERY failing
    /// entry; nothing is recorded.
    #[arg(long, value_name = "PATH")]
    pub from: Option<std::path::PathBuf>,
}

/// `memstead checks`: list check records, every row, every kind, in
/// standing order (the order the newest record is read from), with
/// optional filters; one mem's rows with `--mem`, every row this
/// workspace sees without. Read-only; the read a consumer takes instead
/// of parsing the rows itself, so the line shape and the place they live
/// can change without breaking anyone. A git-branch mem's rows live in
/// its store, on the mem's checks ref, where every workspace that mounts
/// the mem reads them; the workspace's ledger file holds the rest (a
/// folder mem's, rows imported through a mount that may not check, rows
/// of earlier engines). An
/// archive mount's sealed records stay under `entity <id> --provenance`.
#[derive(Parser, Debug)]
pub struct ListArgs {
    /// The mem whose check records to list. The mem need not be mounted:
    /// the rows outlive the mount (an archived bundle, a deleted fork),
    /// read from the ledger file and from the workspace's own mem-repo,
    /// and they are served with `mounted: false`. Omit to list every row
    /// this workspace sees.
    #[arg(long, value_name = "NAME")]
    pub mem: Option<String>,

    /// Keep only records of this check kind (`verification`,
    /// `conformance`, or a caller-declared `x-<name>`). A record written
    /// without a kind is a `verification` record.
    #[arg(long, value_name = "KIND")]
    pub kind: Option<String>,

    /// Keep only records with this verdict: `ok` | `failed`.
    #[arg(long, value_name = "VERDICT")]
    pub verdict: Option<String>,

    /// Keep only records this identity recorded (the handle as declared,
    /// compared exactly).
    #[arg(long, value_name = "IDENTITY")]
    pub identity: Option<String>,

    /// Keep only records of one entity (full id `mem--slug`).
    #[arg(long, value_name = "ID")]
    pub entity: Option<String>,

    /// Keep only records made at or after this instant (ISO-8601 UTC
    /// `YYYY-MM-DDTHH:MM:SSZ` or a civil date `YYYY-MM-DD`). The time a
    /// record is judged by is `observed_at` where the caller stated one
    /// and `ts` otherwise.
    #[arg(long, value_name = "ISO-8601")]
    pub since: Option<String>,

    /// Keep only records made before this instant (same shapes as
    /// `--since`; a civil date means its midnight, so `--until 2026-10-20`
    /// ends at the start of that day).
    #[arg(long, value_name = "ISO-8601")]
    pub until: Option<String>,

    /// Move the rows this workspace's ledger file holds for its git-branch
    /// mems that may check (a writable mount not denied `check`, a mount
    /// granted it) into those mems' stores, and report what moved per
    /// mem: how many of the file's rows the store holds, and how many this
    /// run moved. Idempotent; the file keeps its lines. An engine moves
    /// them on its own when it opens a workspace whose file changed, which
    /// this command's own opening does too, so a first run mostly reports
    /// rows held and none moved. Then place the rows of every checks ref
    /// no branch answers to (left behind by a mem rename under an engine
    /// before 0.30.0, or written by hand): a row goes to the mem whose
    /// history holds the write it names when exactly one mounted
    /// branch's history holds it, and stays where it is otherwise. That
    /// part runs only here, never on opening; the report counts the rows
    /// placed, the rows a mem held already and the rows left, and a
    /// second run places none. Takes no filter.
    #[arg(long, conflicts_with_all = ["mem", "kind", "verdict", "identity", "entity", "since", "until"])]
    pub migrate: bool,
}

fn parse_instant(flag: &str, raw: &str) -> Result<u64, CliError> {
    memstead_base::engine::due::parse_iso_utc_seconds(raw.trim()).ok_or_else(|| {
        CliError::new(
            ExitKind::Validation,
            "INVALID_INPUT",
            format!(
                "--{flag} {raw:?} is not an ISO-8601 UTC instant (`YYYY-MM-DDTHH:MM:SSZ`) or a \
                 civil date (`YYYY-MM-DD`)"
            ),
        )
    })
}

pub fn run_list(ctx: &CliContext, args: ListArgs) -> anyhow::Result<()> {
    if args.migrate {
        return run_migrate(ctx);
    }
    if let Some(v) = args.verdict.as_deref() {
        parse_verdict(v)?;
    }
    if let Some(k) = args.kind.as_deref() {
        parse_kind(Some(k))?;
    }
    let since = args
        .since
        .as_deref()
        .map(|s| parse_instant("since", s))
        .transpose()?;
    let until = args
        .until
        .as_deref()
        .map(|s| parse_instant("until", s))
        .transpose()?;
    let engine = ctx.cli_engine()?.into_base();
    let (rows, mounted) = match args.mem.as_deref() {
        Some(mem) => engine.check_records(mem),
        None => (engine.check_records_all(), true),
    };
    let records: Vec<memstead_base::check::CheckRecord> = rows
        .into_iter()
        .filter(|r| {
            args.kind
                .as_deref()
                .is_none_or(|k| r.kind.as_deref().unwrap_or("verification") == k)
        })
        .filter(|r| args.verdict.as_deref().is_none_or(|v| r.verdict == v))
        .filter(|r| {
            args.identity
                .as_deref()
                .is_none_or(|i| r.identity.as_deref() == Some(i))
        })
        .filter(|r| args.entity.as_deref().is_none_or(|e| r.entity == e))
        .filter(|r| {
            let at = r.observed_at.unwrap_or(r.ts);
            since.is_none_or(|s| at >= s) && until.is_none_or(|u| at < u)
        })
        .collect();
    if ctx.json {
        print_json(&serde_json::json!({
            "mem": args.mem,
            "mounted": mounted,
            "count": records.len(),
            "checks": records,
        }))?;
        return Ok(());
    }
    let mut md = format!(
        "# Check records of {} — {} row(s)\n\n",
        match args.mem.as_deref() {
            Some(mem) => format!("`{mem}`"),
            None => "every mem this workspace reads".to_string(),
        },
        records.len()
    );
    if !mounted {
        md.push_str("- Notice: this mem is not mounted; the rows are the ledger's record of it.\n");
    }
    for r in &records {
        md.push_str(&format!(
            "- `{}` — {} **{}** by {} ({}) at {}{}{}\n",
            r.entity,
            r.kind.as_deref().unwrap_or("verification"),
            r.verdict,
            r.identity.as_deref().unwrap_or("(no identity)"),
            r.role,
            r.observed_at.unwrap_or(r.ts),
            r.observed_at
                .map(|_| format!(", written {}", r.ts))
                .unwrap_or_default(),
            r.method
                .as_deref()
                .map(|m| format!(": {m}"))
                .unwrap_or_default(),
        ));
    }
    print_markdown(&md);
    Ok(())
}

/// The `--from` file payload. `deny_unknown_fields` on both levels so a
/// typo'd key refuses loudly instead of silently dropping data — the
/// batch family's posture.
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct BatchPayload {
    checks: Vec<BatchEntry>,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct BatchEntry {
    id: String,
    verdict: String,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    /// Validated as a whole, so an unknown key or a missing `code` /
    /// `message` refuses the entry rather than dropping data.
    #[serde(default)]
    finding: Option<serde_json::Value>,
    /// The time the check was made, as `--observed-at` takes it.
    #[serde(default)]
    observed_at: Option<String>,
}

/// The engine's clock as epoch seconds, for the batch's up-front
/// `observed_at` validation (the engine re-reads its clock when it
/// records; the two readings are seconds apart at most).
fn now_epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Parse a wire kind string, `None` input meaning the default
/// verification kind; an `x-<name>` kind is recorded verbatim. Shared by
/// the single and batch forms so the two cannot drift.
fn parse_kind(kind: Option<&str>) -> Result<RecordKind, CliError> {
    match kind {
        None => Ok(RecordKind::Engine(CheckKind::Verification)),
        Some(s) => RecordKind::from_wire(s).ok_or_else(|| {
            CliError::new(
                ExitKind::Validation,
                "INVALID_CHECK_KIND",
                format!(
                    "unknown check kind {s:?} — the vocabulary is: {}",
                    RecordKind::vocabulary_hint()
                ),
            )
        }),
    }
}

/// Parse and validate an optional finding, refusing typed on any shape
/// defect — before anything is appended.
fn parse_finding(raw: Option<serde_json::Value>) -> Result<Option<CheckFinding>, CliError> {
    match raw {
        None => Ok(None),
        Some(v) => CheckFinding::from_json(v).map(Some).map_err(|e| CliError {
            kind: ExitKind::Validation,
            code: e.code(),
            details: Some(e.details()),
            message: e.to_string(),
        }),
    }
}

/// The derived state the response reports: the engine kind's own state,
/// or the verification state for a foreign kind (which moves no state).
fn state_for(
    engine: &memstead_base::Engine,
    id: &EntityId,
    kind: &RecordKind,
) -> Result<memstead_base::check::CheckState, CliError> {
    let (state, _) = match kind.engine_kind() {
        Some(CheckKind::Conformance) => engine.entity_conformance_state(id.mem(), id.as_ref()),
        _ => engine.entity_check_state(id.mem(), id.as_ref()),
    }
    .map_err(CliError::from_engine_op)?;
    Ok(state)
}

fn parse_verdict(verdict: &str) -> Result<Verdict, CliError> {
    Verdict::from_wire(verdict).ok_or_else(|| {
        CliError::new(
            ExitKind::Validation,
            "INVALID_VERDICT",
            format!(
                "unknown verdict {verdict:?} — the vocabulary is: {}",
                VERDICTS.join(", ")
            ),
        )
    })
}

pub fn run(ctx: &CliContext, args: Args) -> anyhow::Result<()> {
    if let Some(path) = &args.from {
        return run_batch(ctx, path);
    }
    // The single form: clap guarantees id + verdict are present when
    // `--from` is absent.
    let id_arg = args
        .id
        .as_deref()
        .expect("clap: id required without --from");
    let verdict_arg = args
        .verdict
        .as_deref()
        .expect("clap: verdict required without --from");
    let verdict = parse_verdict(verdict_arg)?;
    let kind = parse_kind(args.kind.as_deref())?;
    let finding_raw = match args.finding.as_deref() {
        None => None,
        Some(text) => Some(
            serde_json::from_str::<serde_json::Value>(text).map_err(|e| {
                CliError::new(
                    ExitKind::Validation,
                    memstead_base::check::INVALID_CHECK_FINDING_CODE,
                    format!(
                        "--finding is not valid JSON ({e}) — shape {}",
                        CheckFinding::SHAPE
                    ),
                )
            })?,
        ),
    };
    let finding = parse_finding(finding_raw)?;
    let id = EntityId::canonical(id_arg);
    let mut engine = ctx.cli_engine()?.into_base();
    let client = crate::setup::cli_client_id();
    let record = engine
        .record_check_with(
            id.mem(),
            id.as_ref(),
            verdict,
            &kind,
            args.method.as_deref(),
            finding,
            args.observed_at.as_deref(),
            Actor::Cli,
            Some(&client),
        )
        .map_err(CliError::from_engine_op)?;
    let state = state_for(&engine, &id, &kind)?;
    if ctx.json {
        print_json(&serde_json::json!({
            "entity": record.entity,
            "verdict": record.verdict,
            "check_state": state.as_str(),
            "kind": record.kind.as_deref().unwrap_or("verification"),
            "schema_ref": record.schema_ref,
            "role": record.role,
            "identity": record.identity,
            "ts": record.ts,
            "observed_at": record.observed_at,
            "method": record.method,
            "finding": record.finding,
        }))?;
        return Ok(());
    }
    print_markdown(&format!(
        "Check recorded: `{}` — kind `{}`, verdict **{}**, state `{}` (role: {})",
        record.entity,
        record.kind.as_deref().unwrap_or("verification"),
        record.verdict,
        state.as_str(),
        record.role
    ));
    Ok(())
}

/// One validated batch entry: id, verdict, kind, method, finding,
/// observed_at (validated here so the batch refuses as a whole, parsed
/// again by the engine from the same string).
type ParsedEntry = (
    EntityId,
    Verdict,
    RecordKind,
    Option<String>,
    Option<CheckFinding>,
    Option<String>,
);

/// The `--from` batch: parse, validate EVERY entry, refuse atomically on
/// any failure, then record all entries against one booted engine.
fn run_batch(ctx: &CliContext, path: &std::path::Path) -> anyhow::Result<()> {
    let raw = std::fs::read_to_string(path).map_err(|e| {
        CliError::new(
            ExitKind::Generic,
            "INVALID_INPUT",
            format!("cannot read --from file {}: {e}", path.display()),
        )
    })?;
    let payload: BatchPayload = serde_json::from_str(&raw).map_err(|e| {
        CliError::new(
            ExitKind::Validation,
            "INVALID_INPUT",
            format!(
                "--from payload is not the documented shape ({e}); expected \
                 {{\"checks\": [{{\"id\", \"verdict\", \"method\"?, \"kind\"?, \"finding\"?, \"observed_at\"?}}, …]}}"
            ),
        )
    })?;
    if payload.checks.is_empty() {
        return Err(CliError::new(
            ExitKind::Validation,
            "INVALID_INPUT",
            "--from payload carries no checks — an empty batch records nothing",
        )
        .into());
    }

    let mut engine = ctx.cli_engine()?.into_base();

    // Validate everything before recording anything — any failure
    // refuses the whole batch, naming every failing entry (the batch
    // family contract).
    let mut parsed: Vec<ParsedEntry> = Vec::new();
    let mut failures: Vec<serde_json::Value> = Vec::new();
    for (i, entry) in payload.checks.iter().enumerate() {
        let id = EntityId::canonical(&entry.id);
        let mut entry_errors: Vec<serde_json::Value> = Vec::new();
        let verdict = match parse_verdict(&entry.verdict) {
            Ok(v) => Some(v),
            Err(e) => {
                entry_errors.push(serde_json::json!({
                    "code": "INVALID_VERDICT",
                    "message": e.to_string(),
                }));
                None
            }
        };
        let kind = match parse_kind(entry.kind.as_deref()) {
            Ok(k) => Some(k),
            Err(e) => {
                entry_errors.push(serde_json::json!({
                    "code": "INVALID_CHECK_KIND",
                    "message": e.to_string(),
                }));
                None
            }
        };
        let finding = match parse_finding(entry.finding.clone()) {
            Ok(f) => Some(f),
            Err(e) => {
                entry_errors.push(serde_json::json!({
                    "code": memstead_base::check::INVALID_CHECK_FINDING_CODE,
                    "message": e.to_string(),
                }));
                None
            }
        };
        let exists = engine
            .store()
            .all_entities()
            .any(|e| !e.stub && e.mem == id.mem() && e.id.0 == *id.as_ref());
        if !exists {
            let e = engine.not_found(id.as_ref());
            entry_errors.push(serde_json::json!({
                "code": e.code(),
                "message": e.prose_render(),
                "details": e.details(),
            }));
        }
        if let Some(raw) = entry.observed_at.as_deref()
            && let Err(reason) = memstead_base::check::parse_observed_at(raw, now_epoch_secs())
        {
            entry_errors.push(serde_json::json!({
                "code": "INVALID_INPUT",
                "message": reason,
            }));
        }
        if entry_errors.is_empty() {
            parsed.push((
                id,
                verdict.unwrap(),
                kind.unwrap(),
                entry.method.clone(),
                finding.unwrap(),
                entry.observed_at.clone(),
            ));
        } else {
            failures.push(serde_json::json!({
                "index": i,
                "id": entry.id,
                "errors": entry_errors,
            }));
        }
    }
    if !failures.is_empty() {
        let e = memstead_base::check::CheckBatchRefused {
            failed_entries: failures,
            total: payload.checks.len(),
        };
        return Err(CliError {
            kind: ExitKind::Validation,
            code: e.code(),
            details: Some(e.details()),
            message: e.to_string(),
        }
        .into());
    }

    let client = crate::setup::cli_client_id();
    let mut recorded: Vec<serde_json::Value> = Vec::new();
    for (id, verdict, kind, method, finding, observed_at) in &parsed {
        let record = engine
            .record_check_with(
                id.mem(),
                id.as_ref(),
                *verdict,
                kind,
                method.as_deref(),
                finding.clone(),
                observed_at.as_deref(),
                Actor::Cli,
                Some(&client),
            )
            .map_err(CliError::from_engine_op)?;
        recorded.push(serde_json::json!({
            "entity": record.entity,
            "verdict": record.verdict,
            "kind": record.kind.as_deref().unwrap_or("verification"),
            "schema_ref": record.schema_ref,
            "ts": record.ts,
            "observed_at": record.observed_at,
            "finding": record.finding,
        }));
    }

    if ctx.json {
        print_json(&serde_json::json!({
            "recorded": recorded.len(),
            "checks": recorded,
        }))?;
        return Ok(());
    }
    let mut md = format!("# Batch check recorded — {} entr(ies)\n\n", recorded.len());
    for r in &recorded {
        md.push_str(&format!(
            "- ✓ `{}` — {} ({})\n",
            r["entity"].as_str().unwrap_or_default(),
            r["verdict"].as_str().unwrap_or_default(),
            r["kind"].as_str().unwrap_or_default(),
        ));
    }
    print_markdown(&md);
    Ok(())
}

/// `memstead checks --migrate`: the workspace's file rows into the stores.
fn run_migrate(ctx: &CliContext) -> anyhow::Result<()> {
    let engine = ctx.cli_engine()?.into_base();
    let moved = engine
        .migrate_checks_to_stores()
        .map_err(|e| CliError::new(ExitKind::Validation, e.code(), e.prose_render()))?;
    let orphaned = engine
        .place_orphaned_check_rows()
        .map_err(|e| CliError::new(ExitKind::Validation, e.code(), e.prose_render()))?;
    let placed: usize = orphaned.iter().flat_map(|o| o.placed.values()).sum();
    let left: usize = orphaned.iter().map(|o| o.left).sum();
    if ctx.json {
        print_json(&serde_json::json!({
            "migrated": moved,
            "orphaned": { "placed": placed, "left": left, "refs": orphaned },
        }))?;
        return Ok(());
    }
    let mut md = String::from("# Check rows moved into the stores\n\n");
    if moved.is_empty() {
        md.push_str("- None: the ledger file holds no row of a writable git-branch mem.\n");
    }
    for m in &moved {
        md.push_str(&format!(
            "- `{}`: {} of the file's row(s) in the store, {} moved by this run\n",
            m.mem, m.held, m.moved
        ));
    }
    if !orphaned.is_empty() {
        md.push_str(&format!(
            "\n# Rows of checks refs no branch answers to\n\n{placed} row(s) placed, {left} left.\n\n"
        ));
        for o in &orphaned {
            let to: Vec<String> = o
                .placed
                .iter()
                .map(|(mem, rows)| format!("{rows} placed in `{mem}`, "))
                .collect();
            let why = if o.left > 0 {
                " (a row left names no write, names a write that no mounted branch's history \
                 holds or more than one holds, is a deleted mem's, or belongs to a mem that \
                 may not take checks)"
            } else {
                ""
            };
            md.push_str(&format!(
                "- `{}`: {}{} already held, {} left{why}\n",
                o.ref_name,
                to.concat(),
                o.held,
                o.left
            ));
        }
    }
    print_markdown(&md);
    Ok(())
}
