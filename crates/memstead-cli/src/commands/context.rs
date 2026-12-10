use clap::Parser;
use serde_json::json;

use memstead_base::EntityId;
use memstead_base::chunking::apply_chunking;
use memstead_base::ops::{ContextResult, Query, SearchScope};
use memstead_base::render;

use crate::CliError;
use crate::output::{print_json, print_markdown};
use crate::setup::{CliContext, CliEngine};

const DEFAULT_TOKEN_BUDGET: usize = 25_000;

/// Read an entity's community cluster.
#[derive(Parser, Debug)]
pub struct Args {
    /// Entity ID (exact match preferred) or search text (fallback).
    pub id_or_query: String,

    /// 1-based chunk index for large contexts.
    #[arg(long)]
    pub chunk: Option<usize>,
}

pub fn run(ctx: &CliContext, args: Args) -> anyhow::Result<()> {
    let id = EntityId::canonical(&args.id_or_query);
    let cli_engine = ctx.cli_engine()?;
    // An id of a mem that is out of service is answered for the mem,
    // before the fallback search that would call it not found.
    if let Some(refusal) = cli_engine.base().mem_out_of_view(&args.id_or_query) {
        return Err(CliError::from_engine_op(refusal).into());
    }
    // A buried id has left the graph the clusters are computed over.
    // It is answered as buried, cited or not, before the lookup that
    // would find its stub and before the fallback search that would
    // call it not found or hand back some other entity.
    if let Some(refusal) = cli_engine.base().buried_refusal(&id) {
        // The engine's message ends without a full stop, and what
        // follows is a sentence of its own.
        let mut err = CliError::from_engine_op(refusal);
        err.message = format!(
            "{}. A buried entity has no cluster. Read its last body with `memstead entity <id>`.",
            err.message
        );
        return Err(err.into());
    }
    let outcome: ContextOutcome = match cli_engine {
        CliEngine::MemRepo(engine) => resolve_context_mem_repo(&engine, &id, ctx, &args)?,
        CliEngine::Filesystem(engine) => resolve_context_filesystem(&engine, &id, ctx, &args)?,
    };

    match outcome {
        ContextOutcome::Resolved(Some(result)) => {
            let cluster_id = result.community.as_deref().unwrap_or("unknown").to_string();
            let md = render::render_context_markdown(&result, &cluster_id);
            let chunked = apply_chunking(
                &md,
                DEFAULT_TOKEN_BUDGET,
                args.chunk,
                &[("_cluster_id", cluster_id.as_str())],
            )
            .map_err(CliError::from_engine_op)?;
            if ctx.json {
                print_json(&json!({ "markdown": chunked, "cluster_id": cluster_id }))?;
            } else {
                print_markdown(&chunked);
            }
            Ok(())
        }
        ContextOutcome::Resolved(None) => Err(CliError::from_engine_op(
            memstead_base::EngineError::ContextNotComputable {
                id: args.id_or_query.clone(),
            },
        )
        .into()),
        // The search found nothing, so there is nothing similar to suggest.
        ContextOutcome::NotFound { query } => Err(CliError::from_engine_op(
            memstead_base::EngineError::NotFound {
                id: query,
                suggestions: Vec::new(),
            },
        )
        .into()),
        ContextOutcome::Ambiguous { query, candidates } => Err(CliError::from_engine_with_hint(
            memstead_base::EngineError::AmbiguousQuery { query, candidates },
            "Pass an exact entity id.",
        )
        .into()),
    }
}

/// Outcome of an `id_or_query` lookup. Resolved carries the engine's
/// `context()` reply (which may itself be `None` if a found entity has
/// no computable cluster); NotFound and Ambiguous carry the typed
/// recovery payload after their user-facing body has already printed.
enum ContextOutcome {
    Resolved(Option<ContextResult>),
    NotFound {
        query: String,
    },
    Ambiguous {
        query: String,
        candidates: Vec<serde_json::Value>,
    },
}

/// Resolve context for an id-or-query against the mem-repo engine.
/// On a successful unique resolution returns `Ok(Some(_))`. On
/// not-found / ambiguous results, prints the user-facing notice and
/// returns `Ok(None)` so the caller exits cleanly without invoking
/// the markdown render path.
fn resolve_context_mem_repo(
    engine: &memstead_base::Engine,
    id: &EntityId,
    ctx: &CliContext,
    args: &Args,
) -> anyhow::Result<ContextOutcome> {
    if engine.get_entity(id).is_some() {
        return Ok(ContextOutcome::Resolved(engine.context(id)));
    }
    let search = engine.search(&fuzzy_scope(engine, &args.id_or_query))?;
    if let Some(miss) = handle_id_or_query_miss(ctx, &args.id_or_query, &search.hits)? {
        return Ok(miss);
    }
    Ok(ContextOutcome::Resolved(engine.context(&search.hits[0].id)))
}

/// Mirror of [`resolve_context_mem_repo`] for the filesystem engine.
fn resolve_context_filesystem(
    engine: &memstead_base::Engine,
    id: &EntityId,
    ctx: &CliContext,
    args: &Args,
) -> anyhow::Result<ContextOutcome> {
    if engine.get_entity(id).is_some() {
        return Ok(ContextOutcome::Resolved(engine.context(id)));
    }
    let search = engine.search(&fuzzy_scope(engine, &args.id_or_query))?;
    if let Some(miss) = handle_id_or_query_miss(ctx, &args.id_or_query, &search.hits)? {
        return Ok(miss);
    }
    Ok(ContextOutcome::Resolved(engine.context(&search.hits[0].id)))
}

/// Build the fallback search scope used when the user-supplied
/// `id_or_query` doesn't resolve to an exact entity id.
///
/// An input in the shape of an id of a mounted mem that names no entity
/// there is a question about that mem: its path is searched within the
/// mem. The mem's name is no search word. Bodies carry the names their
/// authors wrote, and a branch may be mounted under more names than
/// one, so with the name among the words the answer depended on which
/// name of the branch the id carried.
fn fuzzy_scope(engine: &memstead_base::Engine, query_text: &str) -> SearchScope {
    let id = EntityId(query_text.to_string());
    let of_a_mounted_mem = query_text.contains("--")
        && !query_text.contains(char::is_whitespace)
        && engine.mem_names().contains(&id.mem());
    let (text, mem) = if of_a_mounted_mem {
        (id.path().to_string(), Some(id.mem().to_string()))
    } else {
        (query_text.to_string(), None)
    };
    SearchScope {
        query: Some(Query {
            any: vec![text],
            ..Default::default()
        }),
        mem,
        limit: Some(5),
        ..Default::default()
    }
}

/// Print the not-found / ambiguous body (text output only), then return
/// the typed miss disposition so the caller can build the recovery
/// envelope. Returns
/// `None` when the search produced exactly one hit and the caller
/// should proceed with that hit.
fn handle_id_or_query_miss(
    ctx: &CliContext,
    query_text: &str,
    hits: &[memstead_base::SearchHit],
) -> anyhow::Result<Option<ContextOutcome>> {
    if hits.is_empty() {
        // With `--json` the refusal envelope is the one document the
        // call prints: a second one before it made the output two JSON
        // documents, which no JSON reader takes.
        if !ctx.json {
            print_markdown(&format!("_No entity found for: {query_text}_"));
        }
        return Ok(Some(ContextOutcome::NotFound {
            query: query_text.to_string(),
        }));
    }
    if hits.len() > 1 {
        let candidates: Vec<_> = hits
            .iter()
            .map(|h| json!({ "id": h.id.to_string(), "title": &h.title }))
            .collect();
        // With `--json` the candidates ride in the refusal envelope's
        // details, the one document the call prints.
        if !ctx.json {
            let mut lines = vec!["# Ambiguous match".to_string(), String::new()];
            for h in hits {
                lines.push(format!("- {} — {}", h.id, h.title));
            }
            print_markdown(&lines.join("\n"));
        }
        return Ok(Some(ContextOutcome::Ambiguous {
            query: query_text.to_string(),
            candidates,
        }));
    }
    Ok(None)
}
