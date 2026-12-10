use clap::Parser;

use memstead_base::EntityId;
use memstead_base::render;

use crate::CliError;
use crate::output::{print_json, print_markdown};
use crate::setup::{CliContext, CliEngine};

/// List typed edges for an entity.
#[derive(Parser, Debug)]
pub struct Args {
    /// Entity ID.
    pub id: String,
}

pub fn run(ctx: &CliContext, args: Args) -> anyhow::Result<()> {
    let id = EntityId::canonical(&args.id);
    let Listing {
        outgoing,
        incoming,
        buried_targets,
        burial,
    } = match ctx.cli_engine()? {
        CliEngine::MemRepo(engine) => relations_from_engine(&id, &args.id, &engine)?,
        CliEngine::Filesystem(engine) => relations_from_engine(&id, &args.id, &engine)?,
    };
    let mut payload = render::render_relations_json(id.as_ref(), &outgoing, &incoming);
    // A buried entity that is still cited: the edges are the citing
    // ones, and the answer says what they point at.
    if let (Some(record), Some(obj)) = (&burial, payload.as_object_mut()) {
        let mut block = serde_json::Map::new();
        block.insert("buried_at".into(), record.buried_at.clone().into());
        if let Some(note) = &record.note {
            block.insert("note".into(), note.clone().into());
        }
        obj.insert("_buried".into(), serde_json::Value::Object(block));
    }
    // An outgoing edge whose target is buried says so, as the entity
    // read does: `target_buried: true` on that row and on no other.
    memstead_base::burial::mark_relation_rows(&mut payload, |target| {
        buried_targets.iter().any(|b| b == target)
    });

    if ctx.json {
        print_json(&payload)?;
        return Ok(());
    }

    let mut lines = Vec::new();
    lines.push(format!("# Relations — {}", args.id));
    lines.push(String::new());
    if let Some(record) = &burial {
        lines.push(format!(
            "_Buried: this entity left the front of its mem on {}. The edges below are the ones \
             that still cite it. Read its last body with `memstead entity {}`._",
            record.buried_at, args.id
        ));
        lines.push(String::new());
    }

    lines.push("## Outgoing".to_string());
    if outgoing.is_empty() {
        lines.push("_none_".to_string());
    } else {
        for e in &outgoing {
            let buried = if buried_targets.iter().any(|b| b == e.target.as_ref()) {
                " (buried)"
            } else {
                ""
            };
            lines.push(format!("- **{}** → [[{}]]{buried}", e.rel_type, e.target));
        }
    }
    lines.push(String::new());

    lines.push("## Incoming".to_string());
    if incoming.is_empty() {
        lines.push("_none_".to_string());
    } else {
        for e in &incoming {
            lines.push(format!("- **{}** ← [[{}]]", e.rel_type, e.from));
        }
    }

    print_markdown(&lines.join("\n"));
    Ok(())
}

/// Resolve outgoing/incoming edge lists for `id` from a `&Store`.
/// Engine-agnostic: both workspace shapes expose the same store accessor.
/// Returns `Err(NotFound)` when the entity is not in the store; the
/// not-found check is here so the CLI exit code is uniform across
/// workspace shapes. A buried id the store holds nothing for answers
/// `ENTITY_BURIED` there; a buried id that is still cited is in the
/// store as the target of the citing edges, and comes back with its
/// burial record so the listing can say so.
fn relations_from_engine(
    id: &EntityId,
    id_for_err: &str,
    engine: &memstead_base::Engine,
) -> anyhow::Result<Listing> {
    let store = engine.store();
    let Some(entity) = store.get(id) else {
        return Err(CliError::from_engine_op(engine.not_found(id_for_err)).into());
    };
    let burial = entity.stub.then(|| store.burial(id).cloned()).flatten();
    Ok(Listing {
        outgoing: store.outgoing(id).to_vec(),
        incoming: store.incoming(id).to_vec(),
        buried_targets: engine.buried_targets_of(entity),
        burial,
    })
}

/// What the listing of one entity's edges is made of.
struct Listing {
    outgoing: Vec<memstead_base::Edge>,
    incoming: Vec<memstead_base::InEdge>,
    /// The outgoing targets that are buried.
    buried_targets: Vec<String>,
    /// The entity's own burial record, when it is buried and still cited.
    burial: Option<memstead_base::burial::BurialRecord>,
}
