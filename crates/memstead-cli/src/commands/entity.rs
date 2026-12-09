use clap::Parser;

use memstead_base::Entity;
use memstead_base::EntityId;
use memstead_base::Store;
use memstead_base::chunking::apply_chunking;
use memstead_base::render;

use crate::CliError;
use crate::output::print_markdown;
use crate::setup::{CliContext, CliEngine};

/// Read one entity as markdown.
#[derive(Parser, Debug)]
pub struct Args {
    /// Entity ID (e.g. `specs--my-entity`).
    pub id: String,

    /// Restrict output to specific section keys (repeatable).
    #[arg(long = "section", value_name = "KEY")]
    pub sections: Vec<String>,

    /// Append relations as a trailing JSON code block.
    #[arg(long)]
    pub include_relations: bool,

    /// Token budget for chunking. Omit for no chunking.
    #[arg(long)]
    pub token_budget: Option<usize>,

    /// 1-based chunk index to return (requires `--token-budget`).
    #[arg(long)]
    pub chunk: Option<usize>,

    /// Append the derived mutation-provenance block: created-by and
    /// last-modified-by with actor, client, declared role (or
    /// `unspecified`), and timestamp — read from the append-only
    /// mutation record, which no verb can edit after the fact. On an
    /// installed archive the block carries the rationale the archive
    /// seals for the entity instead (`sealed`: rationale, kind, actor,
    /// timestamp, history disposition), and says so when the archive
    /// carries none; the archive is read, never modified.
    #[arg(long = "provenance")]
    pub provenance: bool,
}

pub fn run(ctx: &CliContext, args: Args) -> anyhow::Result<()> {
    let id = EntityId::canonical(&args.id);
    // The engine's `get_entity` returns `Option<&Entity>`, so the
    // typed `ENTITY_NOT_FOUND` code lives on the CLI side here —
    // pin it explicitly so the wire envelope matches what the engine
    // would emit from a write-path miss.
    // The engine's refusal answers for the mem where the mem is out of
    // service or left the roster: `MEM_QUARANTINED` or `MEM_UNMOUNTED`,
    // not a phantom `ENTITY_NOT_FOUND`.
    let miss =
        |engine: &memstead_base::Engine| CliError::from_engine_op(engine.not_found(&args.id));
    // Snapshot the store's outgoing edges alongside the entity so the
    // JSON envelope can resolve each relationship's `source` label after
    // the engine goes out of scope. The outgoing edges carry the
    // authoritative `EdgeSource` discriminator (`Explicit` /
    // `BodyLink` / `Hierarchy`); the entity's `relationships` vec
    // doesn't encode it.
    // Derived mutation-provenance block, only
    // when `--provenance` asked for it — default output stays
    // byte-unchanged. Unavailability (an archive seam with no
    // history) is stated, never fabricated.
    let provenance_block = |engine: &memstead_base::Engine| -> Option<serde_json::Value> {
        if !args.provenance {
            return None;
        }
        Some(match engine.entity_provenance(id.mem(), id.as_ref()) {
            Ok(prov) => serde_json::to_value(&prov).unwrap_or(serde_json::Value::Null),
            Err(e) => serde_json::json!({ "unavailable": e.to_string() }),
        })
    };
    // Load scope: everything this command renders lives in the target
    // mem's slice of the store — the entity, its sections, and its
    // OUTGOING edges (carried by its own source record) — plus mount
    // metadata. So a lazy workspace pays only the target mem's load,
    // the cold-path cut the plan names. Three forms are cross-mem and
    // take the full load, never a partial answer:
    // `--include-relations` (INCOMING edges can originate in any mem),
    // declared signals (an `in`-direction signal reads incoming edges,
    // and a neighbour pair reads the counterpart record either side of
    // the edge), and the labelling view (it counts the cross-mem edges
    // it excludes, and the support walk may cross mems). The scoped
    // cold path stays for every mem whose schema declares neither.
    let declares_cross_mem_serving = |schema: Option<std::sync::Arc<memstead_schema::Schema>>| {
        schema.is_some_and(|s| {
            s.manifest.relationships.labelling.is_some()
                || s.types.values().any(|td| !td.signals.is_empty())
        })
    };
    let engine_handle = if args.include_relations {
        ctx.cli_engine()?
    } else {
        let scoped = ctx.cli_engine_scoped(id.mem())?;
        let escalate = match &scoped {
            CliEngine::MemRepo(engine) => declares_cross_mem_serving(engine.schema_for(id.mem())),
            CliEngine::Filesystem(engine) => {
                declares_cross_mem_serving(engine.schema_for(id.mem()))
            }
        };
        if escalate { ctx.cli_engine()? } else { scoped }
    };
    let (
        entity,
        output,
        outgoing_snapshot,
        incoming_snapshot,
        origin,
        provenance,
        signals,
        labelling,
        sidecar_error,
        record_error,
        buried,
        buried_targets,
        own_bounds,
    ) = match engine_handle {
        CliEngine::MemRepo(mut engine) => {
            // The read marks the targets that are buried, and that is a
            // fact of each target's mem: a mem this entity cites into is
            // loaded where it was still deferred.
            let _ = engine.reload_cited_mems_if_stale(&id);
            let view = engine.entity_view(&id).ok_or_else(|| miss(&engine))?;
            let (entity, buried) = (view.entity, view.buried);
            let signals = engine.computed_signals(&entity);
            let labelling = engine.computed_labelling(&entity);
            // Entity grain, not mem grain: a body merged from a fork is a
            // stranger's prose inside a first-party mem.
            let origin = engine.entity_origin_class(&id);
            let mut md = render_with_optional_relations(
                &entity,
                &id,
                engine.store(),
                &args,
                signals.as_deref(),
                labelling.as_ref(),
                origin,
            );
            if let Some(buried) = &buried {
                buried.mark_markdown(&mut md, id.mem());
            }
            // The buried entities this one points at, for both channels.
            let buried_targets = match &buried {
                Some(_) => Vec::new(),
                None => engine.buried_targets_of(&entity),
            };
            if let Some(notice) = memstead_base::burial::buried_targets_notice(&buried_targets) {
                if !md.ends_with('\n') {
                    md.push('\n');
                }
                md.push('\n');
                md.push_str(&notice);
            }
            // The entity's own declared bounds at notice or above.
            let own_bounds = match &buried {
                Some(_) => Vec::new(),
                None => engine.standing_bounds_of(&entity),
            };
            if let Some(notice) = memstead_base::ops::bounds::notice(&own_bounds) {
                if !md.ends_with('\n') {
                    md.push('\n');
                }
                md.push('\n');
                md.push_str(&notice);
            }
            let outgoing = engine.store().outgoing(&id).to_vec();
            let incoming = args
                .include_relations
                .then(|| engine.store().incoming(&id).to_vec());
            let prov = provenance_block(&engine);
            // The provenance layer's readability rides every entity read:
            // an unreadable sidecar means this entity's anchors are unknown,
            // and a read that stayed silent would pass for "none".
            let sidecar = engine.anchors_sidecar_error(id.mem());
            let record_err = engine.proposal_record_error(id.mem());
            (
                entity,
                md,
                outgoing,
                incoming,
                origin,
                prov,
                signals,
                labelling,
                sidecar,
                record_err,
                buried,
                buried_targets,
                own_bounds,
            )
        }
        CliEngine::Filesystem(mut engine) => {
            // The read marks the targets that are buried, and that is a
            // fact of each target's mem: a mem this entity cites into is
            // loaded where it was still deferred.
            let _ = engine.reload_cited_mems_if_stale(&id);
            let view = engine.entity_view(&id).ok_or_else(|| miss(&engine))?;
            let (entity, buried) = (view.entity, view.buried);
            let signals = engine.computed_signals(&entity);
            let labelling = engine.computed_labelling(&entity);
            // Entity grain, not mem grain: a body merged from a fork is a
            // stranger's prose inside a first-party mem.
            let origin = engine.entity_origin_class(&id);
            let mut md = render_with_optional_relations(
                &entity,
                &id,
                engine.store(),
                &args,
                signals.as_deref(),
                labelling.as_ref(),
                origin,
            );
            if let Some(buried) = &buried {
                buried.mark_markdown(&mut md, id.mem());
            }
            // The buried entities this one points at, for both channels.
            let buried_targets = match &buried {
                Some(_) => Vec::new(),
                None => engine.buried_targets_of(&entity),
            };
            if let Some(notice) = memstead_base::burial::buried_targets_notice(&buried_targets) {
                if !md.ends_with('\n') {
                    md.push('\n');
                }
                md.push('\n');
                md.push_str(&notice);
            }
            // The entity's own declared bounds at notice or above.
            let own_bounds = match &buried {
                Some(_) => Vec::new(),
                None => engine.standing_bounds_of(&entity),
            };
            if let Some(notice) = memstead_base::ops::bounds::notice(&own_bounds) {
                if !md.ends_with('\n') {
                    md.push('\n');
                }
                md.push('\n');
                md.push_str(&notice);
            }
            let outgoing = engine.store().outgoing(&id).to_vec();
            let incoming = args
                .include_relations
                .then(|| engine.store().incoming(&id).to_vec());
            let prov = provenance_block(&engine);
            // The provenance layer's readability rides every entity read:
            // an unreadable sidecar means this entity's anchors are unknown,
            // and a read that stayed silent would pass for "none".
            let sidecar = engine.anchors_sidecar_error(id.mem());
            let record_err = engine.proposal_record_error(id.mem());
            (
                entity,
                md,
                outgoing,
                incoming,
                origin,
                prov,
                signals,
                labelling,
                sidecar,
                record_err,
                buried,
                buried_targets,
                own_bounds,
            )
        }
    };

    let chunked = match args.token_budget {
        Some(budget) => apply_chunking(
            &output,
            budget,
            args.chunk,
            &[("_hash", &entity.content_hash)],
        )
        .map_err(CliError::from_engine_op)?,
        None => output.to_string(),
    };

    if ctx.json {
        // The CLI `--json`
        // shape mirrors the MCP `structured_content` envelope —
        // typed fields (`_hash`, `id`, `mem`, `type`, sections,
        // relationships) rather than a
        // `{ markdown: "..." }` flat shape that would force agents to
        // string-scrape frontmatter for `_hash`. Greenfield
        // justifies the wire shape break.
        let sections_filter = if args.sections.is_empty() {
            None
        } else {
            Some(args.sections.as_slice())
        };
        let rendered_body_tokens = memstead_base::chunking::estimate_tokens(&output);
        let full_tokens = if sections_filter.is_some() {
            let full_body = render::render_entity_markdown(&entity, None);
            Some(memstead_base::chunking::estimate_tokens(&full_body))
        } else {
            None
        };
        let mut envelope = render::build_entity_envelope(
            &entity,
            rendered_body_tokens,
            full_tokens,
            sections_filter,
            None,
            origin,
            &outgoing_snapshot,
            incoming_snapshot.as_deref(),
            signals.as_deref(),
            labelling.as_ref(),
        );
        if let (Some(prov), Some(obj)) = (&provenance, envelope.as_object_mut()) {
            obj.insert("mutation_provenance".into(), prov.clone());
        }
        // A buried entity says so in one block, present on a buried
        // read and on no other.
        if let (Some(buried), Some(obj)) = (&buried, envelope.as_object_mut()) {
            obj.insert("_buried".into(), buried.to_json());
        }
        memstead_base::burial::mark_envelope_targets(&mut envelope, &buried_targets);
        memstead_base::ops::bounds::mark_envelope(&mut envelope, &own_bounds);
        if let (Some(why), Some(obj)) = (&sidecar_error, envelope.as_object_mut()) {
            obj.insert(
                "anchors_sidecar_error".into(),
                memstead_base::EngineError::AnchorsSidecarUnreadable {
                    mem: id.mem().to_string(),
                    reason: why.to_string(),
                }
                .as_condition(),
            );
        }
        // Same contract for the proposal record: a mem whose record cannot be
        // read serves every entity as third-party, and the label says why.
        if let (Some(why), Some(obj)) = (&record_error, envelope.as_object_mut()) {
            obj.insert(
                "proposal_record_error".into(),
                serde_json::json!({
                    "code": "PROPOSAL_RECORD_UNREADABLE",
                    "mem": id.mem(),
                    "reason": why,
                }),
            );
        }
        crate::output::print_json(&envelope)?;
    } else {
        let mut text = chunked.clone();
        if let Some(why) = &sidecar_error {
            text.push_str(&format!(
                "\n\n> **ANCHORS_SIDECAR_UNREADABLE** — mem `{}`: {why}. This entity's provenance \
                 anchors are unknown, not absent.\n",
                id.mem()
            ));
        }
        if let Some(why) = &record_error {
            text.push_str(&format!(
                "\n\n> **PROPOSAL_RECORD_UNREADABLE** — mem `{}`: {why}. Which bodies came from a \
                 contributor is therefore unknown, so every entity of this mem is served as \
                 third-party until the record is repaired.\n",
                id.mem()
            ));
        }
        if let Some(prov) = &provenance {
            // A record's client and actor are recorded only when the
            // caller declared them; an absent one reads `unrecorded`,
            // never a guess. The timestamp is epoch seconds on the
            // wire and renders as RFC 3339 here, the form every other
            // date on the read surfaces uses.
            let render_rec = |label: &str, key: &str| -> Option<String> {
                let r = prov.get(key)?;
                let at = r["timestamp"]
                    .as_i64()
                    .and_then(|secs| time::OffsetDateTime::from_unix_timestamp(secs).ok())
                    .and_then(|dt| {
                        dt.format(&time::format_description::well_known::Rfc3339)
                            .ok()
                    })
                    .unwrap_or_else(|| "unrecorded".to_string());
                let mut line = format!(
                    "- {label}: {} ({}), role {}, at {at}",
                    r["client"].as_str().unwrap_or("unrecorded"),
                    r["actor"].as_str().unwrap_or("unrecorded"),
                    r["role"].as_str().unwrap_or("unspecified"),
                );
                if let Some(identity) = r["identity"].as_str() {
                    line.push_str(&format!(", identity {identity}"));
                }
                // A touch a proposal merge made names the merger, the
                // proposal, the disposition it landed under and, when
                // the record carries one, the proposal's description in
                // the owner's words (one line here; `proposal list`
                // shows it as written).
                if let Some(proposal) = r["proposal"].as_str() {
                    line.push_str(&format!(
                        ", merged by {} under proposal {proposal}",
                        r["merged_by"].as_str().unwrap_or("unrecorded")
                    ));
                    if let Some(d) = r["disposition"].as_str() {
                        line.push_str(&format!(" ({d})"));
                    }
                    if let Some(d) = r["proposal_description"].as_str() {
                        let one_line = d.split_whitespace().collect::<Vec<_>>().join(" ");
                        line.push_str(&format!(", described as \"{one_line}\""));
                    }
                }
                Some(line)
            };
            text.push_str(
                "

## Mutation provenance
",
            );
            let render_sealed = |sealed: &serde_json::Value| -> String {
                if sealed["carried"].as_bool() != Some(true) {
                    return match sealed["history"].as_str() {
                        Some(h) => format!(
                            "- sealed rationale: the archive carries none for this entity \
                             (history {h})\n"
                        ),
                        None => "- sealed rationale: the archive carries no provenance payload\n"
                            .to_string(),
                    };
                }
                let mut line = format!(
                    "- sealed rationale: {}",
                    sealed["rationale"].as_str().unwrap_or("")
                );
                let mut meta: Vec<String> = Vec::new();
                if let Some(k) = sealed["kind"].as_str() {
                    meta.push(k.to_string());
                }
                if let Some(a) = sealed["actor"].as_str() {
                    meta.push(format!("by {a}"));
                }
                if let Some(t) = sealed["timestamp"].as_str() {
                    meta.push(format!("at {t}"));
                }
                if let Some(h) = sealed["history"].as_str() {
                    meta.push(format!("history {h}"));
                }
                if !meta.is_empty() {
                    line.push_str(&format!(" ({})", meta.join(", ")));
                }
                line.push('\n');
                line
            };
            // The newest verification record behind the state: who
            // recorded what, and whether the engine carried it across a
            // rename (the JSON form carries the whole record).
            // Whether the check prose on this entity was written by a party
            // other than this workspace, as the engine reports it.
            let foreign_prose = |prov: &serde_json::Value| -> bool {
                prov.get("check_prose_origin").and_then(|v| v.as_str()) == Some("third-party")
            };
            let render_check = |rec: &serde_json::Value, foreign_prose: bool| -> Option<String> {
                let verdict = rec.get("verdict")?.as_str()?;
                let who = rec
                    .get("identity")
                    .and_then(|v| v.as_str())
                    .or_else(|| rec.get("actor").and_then(|v| v.as_str()))
                    .unwrap_or("unknown");
                let mut line = format!("- last check: {verdict} by {who}");
                if foreign_prose {
                    line.push_str(memstead_base::render::QUOTE_LABEL);
                }
                // The method note is the checker's own sentence, and on an
                // installed archive the publisher's. Contained where it is
                // not this workspace's, so it cannot read as the report's
                // own voice.
                if let Some(m) = rec.get("method").and_then(|v| v.as_str()) {
                    let m = if foreign_prose {
                        memstead_base::render::quote_inline(m)
                    } else {
                        m.to_string()
                    };
                    line.push_str(&format!(" ({m})"));
                }
                if let Some(from) = rec.get("renamed_from").and_then(|v| v.as_str()) {
                    line.push_str(&format!(", carried across rename from {from}"));
                }
                line.push('\n');
                Some(line)
            };
            // The conformance state and its record, and the newest record
            // per foreign kind: the same source the verification line
            // reads (the workspace ledger, or an archive's sealed records).
            let render_more_checks = |prov: &serde_json::Value| -> String {
                let mut out = String::new();
                if let Some(state) = prov.get("conformance_state").and_then(|v| v.as_str())
                    && state != "never_checked"
                {
                    out.push_str(&format!("- conformance state: {state}\n"));
                    if let Some(l) =
                        render_check(&prov["last_conformance_check"], foreign_prose(prov))
                    {
                        out.push_str(&l.replacen("- last check:", "- last conformance check:", 1));
                    }
                }
                if let Some(foreign) = prov.get("foreign_checks").and_then(|v| v.as_array()) {
                    for rec in foreign {
                        let kind = rec.get("kind").and_then(|v| v.as_str()).unwrap_or("x-");
                        if let Some(l) = render_check(rec, foreign_prose(prov)) {
                            out.push_str(&l.replacen(
                                "- last check:",
                                &format!("- last {kind} check:"),
                                1,
                            ));
                        }
                    }
                }
                out
            };
            match prov.get("unavailable") {
                Some(reason) => {
                    text.push_str(&format!(
                        "- unavailable: {}
",
                        reason.as_str().unwrap_or("")
                    ));
                }
                None if prov.get("sealed").is_some() => {
                    text.push_str(&render_sealed(&prov["sealed"]));
                    // The check states derive from the archive's sealed
                    // check records; when none answers, the reason.
                    if let Some(reason) = prov["sealed"]["checks_reason"].as_str() {
                        text.push_str(&format!("- sealed checks: {reason}\n"));
                    }
                    if let Some(state) = prov.get("check_state").and_then(|v| v.as_str()) {
                        text.push_str(&format!("- check state (verification): {state}\n"));
                    }
                    if let Some(l) = render_check(&prov["last_check"], foreign_prose(prov)) {
                        text.push_str(&l);
                    }
                    text.push_str(&render_more_checks(prov));
                }
                None => {
                    if let Some(l) = render_rec("created by", "created_by") {
                        text.push_str(&l);
                        text.push('\n');
                    } else {
                        text.push_str(
                            "- created by: not recorded (story truncated)
",
                        );
                    }
                    if let Some(l) = render_rec("last modified by", "last_modified_by") {
                        text.push_str(&l);
                        text.push('\n');
                    }
                    if let Some(state) = prov.get("check_state").and_then(|v| v.as_str()) {
                        text.push_str(&format!("- check state (verification): {state}\n"));
                    }
                    if let Some(l) = render_check(&prov["last_check"], foreign_prose(prov)) {
                        text.push_str(&l);
                    }
                    text.push_str(&render_more_checks(prov));
                }
            }
        }
        print_markdown(&text);
    }
    Ok(())
}

/// Render an entity's markdown body and, when `--include-relations` is
/// set, append the outgoing/incoming JSON block. Engine-agnostic: both
/// workspace shapes expose a `&Store`.
fn render_with_optional_relations(
    entity: &Entity,
    id: &EntityId,
    store: &Store,
    args: &Args,
    signals: Option<&[memstead_base::ops::signals::ComputedSignal]>,
    labelling: Option<&memstead_base::ops::labelling::LabellingView>,
    origin: memstead_base::render::OriginClass,
) -> String {
    let sections_filter = if args.sections.is_empty() {
        None
    } else {
        Some(args.sections.as_slice())
    };
    let mut md = render::render_entity_markdown_with_signals(
        entity,
        sections_filter,
        signals,
        labelling,
        Some(origin),
    );
    if args.include_relations {
        let outgoing = store.outgoing(id).to_vec();
        let incoming = store.incoming(id).to_vec();
        let mut rel_json = render::render_relations_json(id.as_ref(), &outgoing, &incoming);
        // The same mark the JSON read and `memstead relations` carry.
        memstead_base::burial::mark_relation_rows(&mut rel_json, |target| {
            store.is_buried(&EntityId::canonical(target))
        });
        md.push_str("\n## Relations (JSON)\n\n```json\n");
        md.push_str(&serde_json::to_string_pretty(&rel_json).unwrap_or_else(|_| "{}".to_string()));
        md.push_str("\n```\n");
    }
    md
}
