use std::collections::BTreeMap;

use memstead_base::Store;
use memstead_projection::status::{ProjectionStatus, Rollup, projection_overview};
use serde::Serialize;
use serde_json::json;

use crate::output::{ExitKind, print_json, print_markdown};
use crate::setup::{CliContext, CliEngine};

#[derive(clap::Args, Debug, Default)]
pub struct Args {
    /// Compare every mounted git-branch mem and the schemas ref against
    /// the named remote (default `origin`) by one read-only remote query
    /// per mem-repo: no fetch, no ref moved. Each ref is
    /// classified `in_sync`, `local_ahead` (unpushed local work, never
    /// staleness), `behind`, `forked`, `unfetched` (the remote head is
    /// not in the local object store, so behind or forked, which
    /// `memstead fetch` tells), `missing_local` (the remote carries a
    /// mounted branch or the schemas ref this clone lacks),
    /// `unmounted_remote` (a remote branch nothing mounts, whether or not
    /// a local ref of that name exists: a probable leftover of a retired
    /// or re-homed mem, a notice) or `not_on_remote` (a mounted branch
    /// never pushed, a notice). Exit 6 (`REMOTE_STALE`, after the report)
    /// when any ref is behind, forked, unfetched or missing locally — the
    /// local graph lags what another machine
    /// pushed; reconcile with `memstead pull --all` (the schema-and-config
    /// ref first, then every mounted mem, fast-forward only). Exit 0 otherwise, and exit 0 with a named notice when no
    /// git-branch mem is mounted, no remote is configured, or the remote
    /// cannot be reached (fail open: a network blip never blocks a session).
    #[arg(long, value_name = "REMOTE", num_args = 0..=1, default_missing_value = "origin")]
    pub remote: Option<String>,
}

#[derive(Serialize)]
struct EdgeTypeCount<'a> {
    /// Spelled `rel_type`, like every other relation surface. The
    /// sibling `TypeCount` below keeps `type` because ITS field is an
    /// entity type — a different concept that owns the word.
    rel_type: &'a str,
    count: usize,
}

#[derive(Serialize)]
struct TypeCount<'a> {
    // `entity_type` on the wire since the 2026-08-28 batch: one concept,
    // one spelling, matching the entity envelope and the wasm read surface.
    entity_type: &'a str,
    count: usize,
}

/// The `memstead status` JSON payload. The graph-count fields are
/// byte-compatible with the former `stats` command's payload; `projections` is
/// the additive per-binding array. `rollup` is the dashboard lead — one verdict
/// plus the top-three concrete actions derived from the durable findings store
/// and freshness; the graph counts and `projections` are the drill-down.
#[derive(Serialize)]
struct StatusPayload<'a> {
    /// The coverage rule (memstead_base::ops::coverage): the axes the
    /// rollup verdict answers for, from the CLI's registry row.
    verdict_coverage: String,
    rollup: Rollup,
    mems: Vec<MemDurability>,
    total_nodes: usize,
    real_nodes: usize,
    stub_nodes: usize,
    total_edges: usize,
    edge_types: Vec<EdgeTypeCount<'a>>,
    type_distribution: Vec<TypeCount<'a>>,
    projections: Vec<ProjectionStatus>,
    /// The remote comparison, present under `--remote` only.
    #[serde(skip_serializing_if = "Option::is_none")]
    remote: Option<memstead_base::ops::RemoteStatusOutcome>,
    /// Boot-honesty roster, present whenever non-empty and never behind
    /// an opt-in — the same rule `health` follows. On a filesystem
    /// workspace `status` is the roster surface the `mem list` refusal
    /// points at, so a quarantine this payload omitted was simply
    /// invisible: the graph counts read as a small healthy workspace.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    quarantined: Vec<QuarantineLine>,
}

/// One quarantined mem: attached, refused at load, and the engine holds
/// the typed reason and the repair — surfaced, never restated.
#[derive(Serialize)]
struct QuarantineLine {
    mem: String,
    reason_code: String,
    reason: String,
}

fn quarantine_roster(engine: &memstead_base::Engine) -> Vec<QuarantineLine> {
    engine
        .quarantined_mems()
        .iter()
        .map(|q| QuarantineLine {
            mem: q.mount.mem.clone(),
            reason_code: q.reason_code.clone(),
            reason: q.reason_message.clone(),
        })
        .collect()
}

/// One mem's durability line: what the engine can say about whether that
/// mem's writes are recorded anywhere, and what it cannot.
#[derive(Serialize)]
struct MemDurability {
    mem: String,
    backend: &'static str,
    /// The engine's narrow answer: writes survive a process restart.
    durable: bool,
    /// Whether that answer was established from a real commit or read off the
    /// mount kind.
    basis: &'static str,
    /// Present exactly when the engine cannot establish that the mem's writes
    /// reached version control. Never a claim that they did not.
    #[serde(skip_serializing_if = "Option::is_none")]
    unestablished: Option<&'static str>,
}

/// What the engine can and cannot say about each mem's durability.
///
/// `status` used to touch no backend at all, so a folder mem's writes could
/// be sitting outside any version control and nothing said so. It still does
/// not shell out to git: a folder mem's root may not be in a repository, and
/// a missing repository is not a defect. The reportable fact is that the
/// engine cannot ESTABLISH durability there, which is true either way.
/// It never claims debt it did not observe.
fn mem_durability(engine: &memstead_base::Engine) -> Vec<MemDurability> {
    engine
        .mounts()
        .iter()
        .map(|m| {
            let head = engine.mem_head_sha(&m.mem).ok().flatten();
            let basis = m.storage.durability_basis(head.as_deref());
            MemDurability {
                mem: m.mem.clone(),
                backend: m.storage.backend_id(),
                durable: m.storage.is_durable(),
                basis: basis.as_wire(),
                unestablished: match basis {
                    memstead_base::workspace::DurabilityBasis::Established => None,
                    memstead_base::workspace::DurabilityBasis::InferredFromMountKind => Some(
                        "writes land on disk and survive a restart; whether they reached \
                         version control is not something the engine can establish",
                    ),
                },
            }
        })
        .collect()
}

pub fn run(ctx: &CliContext, args: Args) -> anyhow::Result<()> {
    // The workspace root (for the projection store / advance store reads). The
    // engine build below fails before this matters when we are outside a
    // workspace, so a `None` here only ever means "in a workspace that declares
    // no projections" once we get past `cli_engine()?`.
    let root = ctx.workspace_shape().map(|(_, r)| r);

    let mut remote: Option<memstead_base::ops::RemoteStatusOutcome> = None;
    let (status, total, real, schema_counts, projections, rollup, mems, quarantined) =
        match ctx.cli_engine()? {
            CliEngine::MemRepo(engine) => {
                if let Some(name) = args.remote.as_deref() {
                    remote = Some(engine.remote_status(name));
                }
                let status = engine.status();
                let store: &Store = engine.store();
                // One per-binding pass for both projections.
                let (projections, rollup) = root
                    .as_deref()
                    .map(|r| {
                        let o = projection_overview(&engine, r);
                        (o.bindings, o.rollup)
                    })
                    .unwrap_or_default();
                let mems = mem_durability(&engine);
                let quarantined = quarantine_roster(&engine);
                (
                    status,
                    // A stub at a buried id is no node of the front:
                    // its entity left it and is in no count.
                    store
                        .all_entities()
                        .filter(|e| !e.stub || e.is_open_stub())
                        .count(),
                    store.all_entities().filter(|e| !e.stub).count(),
                    count_by_type(store),
                    projections,
                    rollup,
                    mems,
                    quarantined,
                )
            }
            CliEngine::Filesystem(engine) => {
                if let Some(name) = args.remote.as_deref() {
                    remote = Some(engine.remote_status(name));
                }
                let status = engine.status();
                let store: &Store = engine.store();
                // One per-binding pass for both projections.
                let (projections, rollup) = root
                    .as_deref()
                    .map(|r| {
                        let o = projection_overview(&engine, r);
                        (o.bindings, o.rollup)
                    })
                    .unwrap_or_default();
                let mems = mem_durability(&engine);
                let quarantined = quarantine_roster(&engine);
                (
                    status,
                    // A stub at a buried id is no node of the front:
                    // its entity left it and is in no count.
                    store
                        .all_entities()
                        .filter(|e| !e.stub || e.is_open_stub())
                        .count(),
                    store.all_entities().filter(|e| !e.stub).count(),
                    count_by_type(store),
                    projections,
                    rollup,
                    mems,
                    quarantined,
                )
            }
        };
    let stubs = total - real;

    // Name order: both lists are byte-stable across runs, and the
    // health composer and the ui-api carry them in the same order.
    let edge_pairs: Vec<(&String, &usize)> = status.edge_types.iter().collect();
    let schema_pairs: Vec<(String, usize)> = schema_counts.into_iter().collect();

    if ctx.json {
        let payload = StatusPayload {
            verdict_coverage: crate::coverage::STATUS
                .axis_coverage()
                .expect("status is a verdict surface")
                .wire_line(),
            rollup,
            mems,
            total_nodes: total,
            real_nodes: real,
            stub_nodes: stubs,
            total_edges: status.edge_count,
            edge_types: edge_pairs
                .iter()
                .map(|(t, c)| EdgeTypeCount {
                    rel_type: t,
                    count: **c,
                })
                .collect(),
            type_distribution: schema_pairs
                .iter()
                .map(|(s, c)| TypeCount {
                    entity_type: s,
                    count: *c,
                })
                .collect(),
            projections,
            remote: remote.clone(),
            quarantined,
        };
        print_json(&json!(payload))?;
        return remote_exit(remote.as_ref());
    }

    let mut lines = Vec::new();

    // Lead with the dashboard rollup: one verdict + the top-three concrete
    // actions. The graph counts and per-binding projection detail below are the
    // drill-down.
    lines.push("# Status".to_string());
    lines.push(String::new());
    // The subject rides with the verdict, never apart from it: a bare
    // "clean" is read as a claim about the workspace, and this one answers
    // for projection bindings only.
    lines.push(format!(
        "**Verdict:** {} — for {}",
        rollup.verdict.as_wire(),
        rollup.subject,
    ));
    // The coverage rule: the axes the verdict answers for, in the
    // output itself (memstead_base::ops::coverage).
    if let Some(cov) = crate::coverage::STATUS.axis_coverage() {
        lines.push(format!("**Verdict coverage:** {}", cov.wire_line()));
    }

    // What the engine could not establish, named rather than left to the
    // reader's assumption. A mem whose durability IS established says so and
    // adds no caveat.
    let unestablished: Vec<&MemDurability> =
        mems.iter().filter(|m| m.unestablished.is_some()).collect();
    if !unestablished.is_empty() {
        lines.push(String::new());
        lines.push("**Durability not established** for:".to_string());
        for m in &unestablished {
            lines.push(format!(
                "- `{}` ({}) — {}",
                m.mem,
                m.backend,
                m.unestablished.unwrap_or_default(),
            ));
        }
    }
    // The quarantine roster, present whenever non-empty — same rule as
    // `health`. Without it a quarantined mem on a filesystem workspace
    // vanished from the very surface the `mem list` refusal points at.
    if !quarantined.is_empty() {
        lines.push(String::new());
        lines.push(format!(
            "**Quarantined mems ({})** — attached but refused at load; each line carries \
             the engine's reason and repair:",
            quarantined.len()
        ));
        for q in &quarantined {
            lines.push(format!("- `{}` [{}] {}", q.mem, q.reason_code, q.reason));
        }
    }
    lines.push(String::new());
    lines.push(rollup.headline.clone());
    if !rollup.actions.is_empty() {
        lines.push(String::new());
        lines.push("## Do next".to_string());
        lines.push(String::new());
        for action in &rollup.actions {
            lines.push(format!("- {action}"));
        }
    }
    lines.push(String::new());

    lines.push("# Graph status".to_string());
    lines.push(String::new());
    lines.push(format!("- Nodes: {total} ({real} real, {stubs} stubs)"));
    lines.push(format!("- Edges: {}", status.edge_count));
    if !edge_pairs.is_empty() {
        let edges: Vec<String> = edge_pairs
            .iter()
            .map(|(t, c)| format!("{t} ({c})"))
            .collect();
        lines.push(format!("- Edge types: {}", edges.join(", ")));
    }
    if !schema_pairs.is_empty() {
        let schemas: Vec<String> = schema_pairs
            .iter()
            .map(|(s, c)| format!("{s} ({c})"))
            .collect();
        lines.push(format!("- Types: {}", schemas.join(", ")));
    }
    if !projections.is_empty() {
        lines.push(String::new());
        lines.push("## Projections".to_string());
        lines.push(String::new());
        for p in &projections {
            lines.push(format!(
                "- `{}` → `{}` — operations: {}; advance: {} pending, {} disposed",
                p.binding,
                p.destination_mem,
                p.operations.join(", "),
                p.advance.pending,
                p.advance.disposed,
            ));
            for (facet, state) in &p.state {
                lines.push(format!(
                    "  - {facet}: signal {}, synced {}, verified {}",
                    state.signal,
                    state.synced.as_deref().unwrap_or("none"),
                    state.verified.as_deref().unwrap_or("none"),
                ));
            }
        }
    }
    if let Some(r) = &remote {
        lines.push(String::new());
        lines.push(format!("## Remote `{}`", r.remote));
        lines.push(String::new());
        if r.refs.is_empty() && r.notices.is_empty() {
            lines.push("- nothing to compare".to_string());
        }
        for x in &r.refs {
            let who = if x.schemas_ref {
                "schemas ref".to_string()
            } else {
                x.mem
                    .as_deref()
                    .map(|m| format!("mem `{m}`"))
                    .unwrap_or_else(|| "no mount".to_string())
            };
            lines.push(format!(
                "- `{}` ({who}): {} ({} → {})",
                x.ref_name,
                x.state.as_wire(),
                x.remote_sha
                    .as_deref()
                    .map(|s| &s[..8.min(s.len())])
                    .unwrap_or("—"),
                x.local_sha
                    .as_deref()
                    .map(|s| &s[..8.min(s.len())])
                    .unwrap_or("—"),
            ));
        }
        for n in &r.notices {
            lines.push(format!("- notice: {n}"));
        }
        if r.stale {
            lines.push(String::new());
            lines.push(
                "The local graph lags the remote. Reconcile before mutating: \
                 `memstead pull --all` (the schema-and-config ref first, then every mounted \
                 mem, fast-forward only; a forked ref is refused by name)."
                    .to_string(),
            );
        }
    }
    print_markdown(&lines.join("\n"));
    remote_exit(remote.as_ref())
}

/// `--remote` and any ref behind, forked or missing locally: a completed
/// comparison whose result the caller asked to be gated on, exit 6
/// (`REMOTE_STALE`) after the report. Everything else, the fail-open
/// notices included, exits 0.
fn remote_exit(remote: Option<&memstead_base::ops::RemoteStatusOutcome>) -> anyhow::Result<()> {
    let Some(e) = remote.and_then(|r| r.stale_refusal()) else {
        return Ok(());
    };
    Err(crate::CliError {
        kind: ExitKind::Findings,
        code: e.code(),
        details: Some(e.details()),
        message: format!("{e}; reconcile with `memstead pull --all` before mutating"),
    }
    .into())
}

/// Count real (non-stub) entities by `entity_type`. Both workspace
/// shapes expose a `&Store`, so this helper is engine-agnostic.
fn count_by_type(store: &Store) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for e in store.all_entities().filter(|e| !e.stub) {
        *counts.entry(e.entity_type.clone()).or_default() += 1;
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The JSON lists are rendered from name-ordered maps, so the
    /// order is pinned at the type (a `BTreeMap`, never a hash map) and
    /// checked at the render seam.
    #[test]
    fn edge_and_type_lists_render_in_name_order() {
        fn name_ordered(_: &BTreeMap<String, usize>) {}
        let mut edge_types = BTreeMap::new();
        for (k, c) in [("USES", 3), ("DEPENDS_ON", 9), ("MENTIONS", 1)] {
            edge_types.insert(k.to_string(), c);
        }
        let status = memstead_base::ops::Status {
            entity_count: 0,
            edge_count: 13,
            edge_types,
            community_count: 0,
            mem_count: 0,
            types_in_use: vec![],
        };
        name_ordered(&status.edge_types);
        let rendered: Vec<EdgeTypeCount> = status
            .edge_types
            .iter()
            .map(|(t, c)| EdgeTypeCount {
                rel_type: t,
                count: *c,
            })
            .collect();
        let names: Vec<&str> = rendered.iter().map(|e| e.rel_type).collect();
        assert_eq!(names, vec!["DEPENDS_ON", "MENTIONS", "USES"]);
        // `count_by_type` renders from the same ordered map type.
        name_ordered(&count_by_type(&Store::new()));
    }
}
