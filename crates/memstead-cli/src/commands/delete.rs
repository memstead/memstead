//! `memstead delete` — remove an entity, its file, and all its relationships.
//! On a git-branch mem the entity is buried and stays readable and
//! restorable; on a folder mem, in whichever workspace it is mounted,
//! the delete is final. The output says which.
//!
//! `--dry-run` does a non-destructive preview by reading the entity and
//! counting its relations; no engine-side dry-run exists — the MCP tool
//! carries no `dry_run` param, and optimistic locking via `expected_hash`
//! is the shipping safety mechanism. One locking design on both surfaces:
//! the engine op takes the hash unconditionally; MCP makes the caller
//! supply it, the CLI reads it itself right before the delete (below).

use clap::Parser;

use memstead_base::vcs::Actor;
use memstead_base::{DeleteEntityArgs, EntityId};

use crate::CliError;
use crate::output::{print_json, print_markdown};
use crate::setup::{CliContext, CliEngine};

#[derive(Parser, Debug)]
pub struct Args {
    /// Entity ID to delete. A bare slug without the `mem--` prefix resolves
    /// when exactly one mounted mem carries it (announced as
    /// `SHORT_ID_RESOLVED`); otherwise refuses `ENTITY_ID_MISSING_MEM` naming
    /// the candidates.
    pub id: String,

    /// Show what would be removed without deleting anything.
    #[arg(long)]
    pub dry_run: bool,

    /// An entity that carries this one's substance on: repeatable
    /// `--successor <id>`. Each names a live entity of the same mem (a
    /// bare slug is read as one of that mem). The burial record keeps
    /// them, the buried entity's read and a buried search hit show
    /// them, and the read follows a successor that was buried in turn
    /// to the live end of the line. A successor that does not exist, is
    /// buried, lies in another mem or is the entity itself refuses
    /// `INVALID_SUCCESSOR` and nothing is deleted; so does any
    /// successor on a delete that buries nothing (a folder mem, a
    /// stub), reason `nothing_buried`. `--dry-run` refuses the same way.
    #[arg(long = "successor", value_name = "ID")]
    pub successor: Vec<String>,

    /// Agent-authored provenance note (≤280 chars). When
    /// `[mutations].require_notes = true` a missing note adds a
    /// `NOTE_MISSING` warning.
    #[arg(long)]
    pub note: Option<String>,
}

pub fn run(ctx: &CliContext, args: Args) -> anyhow::Result<()> {
    let id = EntityId::canonical(&args.id);
    match ctx.cli_engine()? {
        CliEngine::MemRepo(engine) => run_mem_repo(ctx, engine, id, args),
        CliEngine::Filesystem(engine) => run_filesystem(ctx, engine, id, args),
    }
}

fn run_mem_repo(
    ctx: &CliContext,
    engine: memstead_base::Engine,
    id: EntityId,
    args: Args,
) -> anyhow::Result<()> {
    let mut engine = memstead_base::OperationScope::begin(engine);
    let lookup_id = crate::setup::preflight_id(&mut engine, &id)?;
    let successors: Vec<EntityId> = args
        .successor
        .iter()
        .map(|s| EntityId::canonical(s))
        .collect();
    if args.dry_run {
        let entity = engine
            .get_entity(&lookup_id)
            .ok_or_else(|| CliError::from_engine_op(engine.not_found(id.as_ref())))?
            .clone();
        let referrers = engine.classify_delete_referrers(&id);
        let outgoing = engine.store().outgoing(&id).len();
        let cited = referrers
            .is_cited()
            .then(|| engine.cited_burial_verdict(&entity));
        // The preview takes the successors through the delete's own
        // check, and refuses as the delete would.
        let successors = engine
            .successors_for_burial(&id, &successors)
            .map_err(CliError::from_engine_op)?;
        return print_dry_run(
            ctx,
            &id,
            Preview {
                entity: &entity,
                referrers: &referrers,
                cited,
                outgoing,
                would_bury: engine.delete_would_bury(&id),
                successors: &successors,
            },
        );
    }

    // `expected_hash` is mandatory on `Engine::delete_entity`. The CLI
    // reads the current hash itself rather than exposing a flag — the
    // `--auto-hash` posture `update` / `rename` offer as an option is
    // the delete's only mode: agents and humans invoking `memstead
    // delete <id>` want one-shot semantics, and there's no meaningful
    // external concurrency against a user-driven CLI process. MCP keeps
    // the full read-then-lock pattern so a multi-agent workflow can't
    // stomp itself. The `Delete` doc on `cli.rs` and the
    // `memstead_delete` description state this same design.
    let current_hash = engine
        .get_entity(&lookup_id)
        .ok_or_else(|| CliError::from_engine_op(engine.not_found(id.as_ref())))?
        .content_hash
        .clone();
    let result = engine
        .delete_entity_with_ctx(
            &id,
            memstead_base::ExpectedHash::Current(current_hash),
            successors,
            &ctx.commit_ctx_with_note(args.note.clone()),
        )
        .map_err(CliError::from_engine_op)?;
    let (_engine, mem_changed) = engine.finish();

    if ctx.json {
        let mut body = serde_json::to_value(&result).unwrap_or(serde_json::Value::Null);
        super::merge_mem_changed_json(&mut body, &mem_changed);
        print_json(&body)?;
    } else {
        let mut body = format!(
            "# Deleted `{}`\n\n- Relations removed: {}",
            result.id, result.relations_removed,
        );
        if let Some(line) = memstead_base::burial::delete_standing_line(
            result.id.as_ref(),
            result.buried,
            !result.write_id.is_empty(),
        ) {
            body.push_str(&format!("\n{line}"));
        }
        if let Some(line) = cited_by_line(&result.cited_by) {
            body.push_str(&format!("\n{line}"));
        }
        if let Some(line) = successors_line(&result.successors) {
            body.push_str(&format!("\n{line}"));
        }
        // The same warnings line the filesystem branch and the sibling
        // verbs render: a `SHORT_ID_RESOLVED` or `NOTE_MISSING` hint
        // must not be visible only under `--json`.
        if !result.warnings.is_empty() {
            let parts: Vec<String> = result.warnings.iter().map(|w| w.to_string()).collect();
            body.push_str(&format!("\n- Warnings: {}", parts.join("; ")));
        }
        body.push_str(&super::render_mem_changed_block(&mem_changed));
        print_markdown(&body);
    }
    Ok(())
}

fn run_filesystem(
    ctx: &CliContext,
    mut engine: memstead_base::Engine,
    id: EntityId,
    args: Args,
) -> anyhow::Result<()> {
    let lookup_id = crate::setup::preflight_id(&mut engine, &id)?;
    let successors: Vec<EntityId> = args
        .successor
        .iter()
        .map(|s| EntityId::canonical(s))
        .collect();
    if args.dry_run {
        let entity = engine
            .get_entity(&lookup_id)
            .ok_or_else(|| CliError::from_engine_op(engine.not_found(id.as_ref())))?
            .clone();
        let referrers = engine.classify_delete_referrers(&id);
        let outgoing = engine.store().outgoing(&id).len();
        let cited = referrers
            .is_cited()
            .then(|| engine.cited_burial_verdict(&entity));
        // The preview takes the successors through the delete's own
        // check, and refuses as the delete would.
        let successors = engine
            .successors_for_burial(&id, &successors)
            .map_err(CliError::from_engine_op)?;
        return print_dry_run(
            ctx,
            &id,
            Preview {
                entity: &entity,
                referrers: &referrers,
                cited,
                outgoing,
                would_bury: engine.delete_would_bury(&id),
                successors: &successors,
            },
        );
    }

    // Same hash-snapshot posture as the mem-repo path.
    let current_hash = engine
        .get_entity(&lookup_id)
        .ok_or_else(|| CliError::from_engine_op(engine.not_found(id.as_ref())))?
        .content_hash
        .clone();
    let outcome = engine
        .delete_entity(
            DeleteEntityArgs {
                id: id.clone(),
                expected_hash: memstead_base::ExpectedHash::Current(current_hash),
                successors,
            },
            Actor::Cli,
            None,
            args.note.as_deref(),
        )
        .map_err(CliError::from_engine_op)?;

    let relations_removed = outcome.relations_removed;
    if ctx.json {
        let mut body = serde_json::json!({
            "id": outcome.id.as_ref(),
            "file_path": outcome.file_path,
            "relations_removed": relations_removed,
            // Backend write identity — response-shape parity with the
            // MCP server.
            "write_id": outcome.write_id,
            // Whether the entity is buried (readable from history) or
            // gone: `false` on a folder mem, whose delete is final.
            "buried": outcome.buried,
            // Engine-emitted warnings (e.g. `NOTE_MISSING` under
            // `[mutations].require_notes`).
            "warnings": outcome.warnings,
        });
        // The writable entities that still cite the buried one: present
        // only where the type's burial policy let a cited entity be
        // buried, as on the mem-repo path and over MCP.
        if !outcome.cited_by.is_empty() {
            body["cited_by"] = serde_json::json!(outcome.cited_by);
        }
        if !outcome.successors.is_empty() {
            body["successors"] = serde_json::json!(outcome.successors);
        }
        print_json(&body)?;
    } else {
        let mut body = format!(
            "# Deleted `{}`\n\n- Relations removed: {}",
            outcome.id, relations_removed,
        );
        if let Some(line) = memstead_base::burial::delete_standing_line(
            outcome.id.as_ref(),
            outcome.buried,
            !outcome.write_id.is_empty(),
        ) {
            body.push_str(&format!("\n{line}"));
        }
        if let Some(line) = cited_by_line(&outcome.cited_by) {
            body.push_str(&format!("\n{line}"));
        }
        if let Some(line) = successors_line(&outcome.successors) {
            body.push_str(&format!("\n{line}"));
        }
        if !outcome.warnings.is_empty() {
            let parts: Vec<String> = outcome.warnings.iter().map(|w| w.to_string()).collect();
            body.push_str(&format!("\n- Warnings: {}", parts.join("; ")));
        }
        print_markdown(&body);
    }
    Ok(())
}

/// The line a delete prints when writable entities still cite what it
/// buried: they were not rewritten, and their edges resolve.
fn cited_by_line(cited_by: &[EntityId]) -> Option<String> {
    (!cited_by.is_empty()).then(|| {
        format!(
            "- Still cited by: {} (not rewritten; the edges resolve to the buried entity)",
            cited_by
                .iter()
                .map(|id| format!("`{id}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}

/// The line a delete prints for the successors its burial record
/// holds.
fn successors_line(successors: &[EntityId]) -> Option<String> {
    (!successors.is_empty()).then(|| {
        format!(
            "- Carried on by: {} (recorded on the burial; a read of the buried entity names them)",
            successors
                .iter()
                .map(|id| format!("`{id}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}

/// What a delete preview is rendered from: the entity, who cites it and
/// what the burial policy says of that, its outgoing edge count, what
/// the delete would leave, and the successors its record would hold
/// (slugs, already through the delete's own check).
struct Preview<'a> {
    entity: &'a memstead_base::Entity,
    referrers: &'a memstead_base::DeleteReferrers,
    cited: Option<memstead_base::CitedBurialVerdict>,
    outgoing: usize,
    would_bury: bool,
    successors: &'a [String],
}

/// Render the dry-run preview, including the would-be verdict. The
/// referrer classification comes straight from the engine's delete guard
/// (`classify_delete_referrers`), so the preview's verdict matches what
/// the real `memstead delete` would do: Write-Mem referrers would refuse
/// with `HAS_INCOMING_REFS`; ReadOnly-only referrers would proceed and
/// keep the id as their target (the buried entity on a storage with
/// history, a residual stub otherwise); none would remove cleanly. The agent can
/// branch on the preview alone without re-encoding the deletion ruleset.
fn print_dry_run(ctx: &CliContext, id: &EntityId, preview: Preview<'_>) -> anyhow::Result<()> {
    use memstead_base::CitedBurialVerdict as Verdict;
    let Preview {
        entity,
        referrers,
        cited,
        outgoing,
        would_bury,
        successors,
    } = preview;
    let (title, file_path, stub) = (&entity.title, &entity.file_path, entity.stub);
    let blocking = &referrers.write_referrers;
    let readonly = &referrers.readonly_referrers;
    let incoming = blocking.len() + readonly.len();
    let relations_total = incoming + outgoing;
    // Cited from a writable mem, the type's burial policy decides:
    // `cited` is its reading, `None` where nothing writable cites.
    let would_refuse = cited.as_ref().is_some_and(|verdict| !verdict.buries());
    // What the policy says, for a caller that branches on it.
    let cited_burial = cited.as_ref().map(|verdict| match verdict {
        Verdict::Refuse => serde_json::json!({ "policy": "refuse" }),
        Verdict::Allow => serde_json::json!({ "policy": "allow" }),
        Verdict::CheckConfirmed { check_kind } => serde_json::json!({
            "policy": "check", "check_kind": check_kind, "standing": "confirmed_independent",
        }),
        Verdict::CheckRefused {
            check_kind,
            standing,
        } => serde_json::json!({
            "policy": "check", "check_kind": check_kind, "standing": standing,
        }),
    });
    if ctx.json {
        let blocking_json: Vec<_> = blocking
            .iter()
            .map(|r| {
                serde_json::json!({
                    "from_id": r.from_id,
                    "rel_types": r.rel_types,
                    "mem": r.mem,
                })
            })
            .collect();
        let readonly_json: Vec<String> = readonly.iter().map(|r| r.to_string()).collect();
        print_json(&serde_json::json!({
            "id": id.as_ref(),
            "title": title,
            "file_path": file_path,
            // Same `referrers` key the failure-path payload uses, holding
            // the blocking (Write-Mem) sources only — these are what the
            // agent must clear before the real delete can proceed.
            "referrers": blocking_json,
            "readonly_referrers": readonly_json,
            "relations_incoming": incoming,
            "relations_outgoing": outgoing,
            "relations_total": relations_total,
            // The would-be verdict. `would_refuse` lets the agent branch
            // without applying the ruleset; `refusal_code` mirrors the real
            // error code so the preview and the failure share a vocabulary.
            "would_refuse": would_refuse,
            "refusal_code": if would_refuse { Some("HAS_INCOMING_REFS") } else { None },
            "blocking_referrers": if would_refuse { blocking.len() } else { 0 },
            // Present when a writable mem cites the target: what the
            // type's burial policy says about deleting it then.
            "cited_burial": cited_burial,
            // What the delete would leave, by the storage of the mem:
            // buried (readable from history, restorable) or final.
            "would_bury": would_bury && !would_refuse,
            // The successors the burial record would hold, as ids of
            // the mem; empty when none was named.
            "successors": successors
                .iter()
                .map(|slug| EntityId::new(id.mem(), slug).to_string())
                .collect::<Vec<_>>(),
            "dry_run": true,
        }))?;
    } else {
        let verdict = if let Some(Verdict::CheckRefused {
            check_kind,
            standing,
        }) = &cited
        {
            format!(
                "would REFUSE — `HAS_INCOMING_REFS` ({} blocking referrer(s); remove them first, \
                 or record a confirming `{check_kind}` check: this type buries a cited entity on \
                 that check, and its standing is `{standing}`)",
                blocking.len()
            )
        } else if would_refuse {
            format!(
                "would REFUSE — `HAS_INCOMING_REFS` ({} blocking referrer(s); remove them first)",
                blocking.len()
            )
        } else if let Some(verdict) = &cited {
            format!(
                "would PROCEED — {} writable referrer(s) keep citing it and are not rewritten ({})",
                blocking.len(),
                match verdict {
                    Verdict::CheckConfirmed { check_kind } => format!(
                        "this type buries a cited entity on a `{check_kind}` check, which stands"
                    ),
                    _ => "this type lets a cited entity be buried".to_string(),
                }
            )
        } else if !readonly.is_empty() {
            // What stands at the id for them follows the storage.
            format!(
                "would PROCEED — {} read-only referrer(s) keep this id as their target ({})",
                readonly.len(),
                if would_bury {
                    "it will read as the buried entity"
                } else {
                    "a residual stub stays there"
                }
            )
        } else {
            "would PROCEED — clean removal".to_string()
        };
        let mut lines = vec![
            format!("# Dry-run `{}`", id),
            String::new(),
            format!("- Title: {title}"),
            format!("- File: {file_path}"),
            format!("- Relations in: {incoming}"),
            format!("- Relations out: {outgoing}"),
            format!("- Verdict: {verdict}"),
            if would_refuse {
                "- Leaves: the entity as it is. A refused delete changes nothing".to_string()
            } else if would_bury {
                "- Leaves: a burial record. The entity stays readable from the mem's history \
                 and a create under the same title brings it back"
                    .to_string()
            } else if stub {
                // A stub has no body on any storage: the reason is the
                // stub, never the storage.
                "- Leaves: nothing. A stub has no body, so there is nothing to bury".to_string()
            } else {
                "- Leaves: nothing. This mem's storage keeps no history, so the delete is final"
                    .to_string()
            },
        ];
        if !successors.is_empty() {
            lines.push(format!(
                "- Successors: {} (the burial record would name them)",
                successors
                    .iter()
                    .map(|slug| format!("`{}`", EntityId::new(id.mem(), slug)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if !blocking.is_empty() {
            lines.push(String::new());
            lines.push(
                if would_refuse {
                    "## Blocking referrers"
                } else {
                    "## Citing entities (kept as they are)"
                }
                .to_string(),
            );
            for r in blocking {
                lines.push(format!(
                    "- `{}` [{}] ({})",
                    r.from_id,
                    r.rel_types.join(", "),
                    r.mem
                ));
            }
        }
        if !readonly.is_empty() {
            lines.push(String::new());
            lines.push("## Read-only referrers (non-blocking)".to_string());
            for r in readonly {
                lines.push(format!("- `{r}`"));
            }
        }
        print_markdown(&lines.join("\n"));
    }
    Ok(())
}
