//! Declared bounds: the one measure behind every surface that shows
//! how full a mem's front stands (the overview, an entity read, the
//! `bounds` health axis and the `BOUND_APPROACHING` warning on a write).
//!
//! A bound is a count or a token figure with declared steps. The token
//! figure of an entity is the figure a read of it reports
//! ([`crate::render::rendered_body_tokens`]); a section's figure is the
//! figure a read narrowed to that section reports. Only live entities
//! count: a buried entity and a stub take part in no bound, and an edge
//! counts when both its ends are live entities of the mem.

use crate::entity::{Entity, EntityId};
use crate::store::Store;
use memstead_schema::{
    BoundDef, BoundLowerStep, BoundStep, ReachDirection, Schema, SignalLevel, TypeDefinition,
};

/// One bound as it stands: what it is about, its value, its declared
/// steps and the step the value has reached.
#[derive(Debug, Clone, PartialEq)]
pub struct BoundReading {
    pub kind: String,
    pub mem: String,
    /// The type the bound is declared on; `None` for a bound on the
    /// whole mem.
    pub entity_type: Option<String>,
    /// The entity, for the kinds measured on one.
    pub entity: Option<EntityId>,
    pub section: Option<String>,
    pub relationships: Vec<String>,
    pub direction: Option<ReachDirection>,
    pub min_entity_tokens: Option<u64>,
    pub value: f64,
    pub thresholds: Vec<BoundStep>,
    pub lower: Vec<BoundLowerStep>,
    /// `None` below the first step: wire step `none`.
    pub step: Option<SignalLevel>,
}

/// The wire literal of a step.
pub fn step_wire(step: Option<SignalLevel>) -> &'static str {
    match step {
        None => "none",
        Some(SignalLevel::Notice) => "notice",
        Some(SignalLevel::Warn) => "warn",
    }
}

fn number(value: f64) -> serde_json::Value {
    if value.fract() == 0.0 && value >= 0.0 {
        serde_json::json!(value as u64)
    } else {
        // A share: four places are more than a reader weighs.
        serde_json::json!((value * 10_000.0).round() / 10_000.0)
    }
}

impl BoundReading {
    pub fn step_wire(&self) -> &'static str {
        step_wire(self.step)
    }

    /// What the bound is about, as every surface reports it.
    pub fn scope_json(&self) -> serde_json::Value {
        let mut scope = serde_json::Map::new();
        scope.insert("mem".into(), self.mem.clone().into());
        if let Some(t) = &self.entity_type {
            scope.insert("type".into(), t.clone().into());
        }
        if let Some(e) = &self.entity {
            scope.insert("entity".into(), e.to_string().into());
        }
        if let Some(s) = &self.section {
            scope.insert("section".into(), s.clone().into());
        }
        if !self.relationships.is_empty() {
            scope.insert("relationships".into(), self.relationships.clone().into());
        }
        if let Some(d) = self.direction {
            scope.insert(
                "direction".into(),
                match d {
                    ReachDirection::In => "in",
                    ReachDirection::Out => "out",
                }
                .into(),
            );
        }
        serde_json::Value::Object(scope)
    }

    /// The one wire form: `{kind, scope, value, thresholds, step}`, with
    /// `lower` and `min_entity_tokens` where the kind declares them.
    pub fn to_json(&self) -> serde_json::Value {
        let mut out = serde_json::Map::new();
        out.insert("kind".into(), self.kind.clone().into());
        out.insert("scope".into(), self.scope_json());
        out.insert("value".into(), number(self.value));
        out.insert(
            "thresholds".into(),
            self.thresholds
                .iter()
                .map(|t| {
                    serde_json::json!({
                        "at_least": number(t.at_least),
                        "level": t.level.to_string(),
                    })
                })
                .collect::<Vec<_>>()
                .into(),
        );
        if !self.lower.is_empty() {
            out.insert(
                "lower".into(),
                self.lower
                    .iter()
                    .map(|t| {
                        serde_json::json!({
                            "at_most": number(t.at_most),
                            "level": t.level.to_string(),
                        })
                    })
                    .collect::<Vec<_>>()
                    .into(),
            );
        }
        if let Some(min) = self.min_entity_tokens {
            out.insert("min_entity_tokens".into(), min.into());
        }
        out.insert("step".into(), self.step_wire().into());
        serde_json::Value::Object(out)
    }

    /// One line for a text surface: `entity_count of type note in kept:
    /// 4 (notice from 3, warn from 5), step notice`.
    pub fn line(&self) -> String {
        let mut about = self.kind.clone();
        if let Some(s) = &self.section {
            about.push_str(&format!(" of section {s}"));
        }
        if !self.relationships.is_empty() {
            about.push_str(&format!(
                " of {} {}",
                self.relationships.join("/"),
                match self.direction {
                    Some(ReachDirection::In) => "in",
                    _ => "out",
                }
            ));
        }
        let of = match (&self.entity, &self.entity_type) {
            (Some(e), _) => format!("on {e}"),
            (None, Some(t)) => format!("of type {t} in {}", self.mem),
            (None, None) => format!("of {}", self.mem),
        };
        let show = |v: f64| number(v).to_string();
        let mut steps: Vec<String> = self
            .thresholds
            .iter()
            .map(|t| format!("{} from {}", t.level, show(t.at_least)))
            .collect();
        steps.extend(
            self.lower
                .iter()
                .map(|t| format!("{} down to {}", t.level, show(t.at_most))),
        );
        format!(
            "{about} {of}: {} ({}), step {}",
            show(self.value),
            steps.join(", "),
            self.step_wire()
        )
    }

    fn of(def: &BoundDef, mem: &str, entity_type: Option<&str>, value: f64) -> Self {
        BoundReading {
            kind: def.kind.clone(),
            mem: mem.to_string(),
            entity_type: entity_type.map(str::to_string),
            entity: None,
            section: def.section.clone(),
            relationships: def.relationships.clone(),
            direction: def.direction,
            min_entity_tokens: def.min_entity_tokens,
            value,
            thresholds: def.thresholds.clone(),
            lower: def.lower.clone(),
            step: def.step_for(value),
        }
    }
}

/// The text line of a bound from its wire form ([`BoundReading::to_json`]),
/// for a surface that holds the report and not the reading: the same
/// words [`BoundReading::line`] writes.
pub fn line_of_json(bound: &serde_json::Value) -> String {
    let text = |v: &serde_json::Value, key: &str| -> String {
        v.get(key)
            .and_then(|x| x.as_str())
            .unwrap_or_default()
            .to_string()
    };
    let scope = bound.get("scope").cloned().unwrap_or_default();
    let mut about = text(bound, "kind");
    if let Some(section) = scope.get("section").and_then(|s| s.as_str()) {
        about.push_str(&format!(" of section {section}"));
    }
    if let Some(rels) = scope.get("relationships").and_then(|r| r.as_array()) {
        let names: Vec<&str> = rels.iter().filter_map(|r| r.as_str()).collect();
        about.push_str(&format!(
            " of {} {}",
            names.join("/"),
            scope
                .get("direction")
                .and_then(|d| d.as_str())
                .unwrap_or("out")
        ));
    }
    let mem = text(&scope, "mem");
    let of = match (
        scope.get("entity").and_then(|e| e.as_str()),
        scope.get("type").and_then(|t| t.as_str()),
    ) {
        (Some(entity), _) => format!("on {entity}"),
        (None, Some(t)) => format!("of type {t} in {mem}"),
        (None, None) => format!("of {mem}"),
    };
    let mut steps: Vec<String> = bound
        .get("thresholds")
        .and_then(|t| t.as_array())
        .into_iter()
        .flatten()
        .map(|t| format!("{} from {}", text(t, "level"), t["at_least"]))
        .collect();
    steps.extend(
        bound
            .get("lower")
            .and_then(|t| t.as_array())
            .into_iter()
            .flatten()
            .map(|t| format!("{} down to {}", text(t, "level"), t["at_most"])),
    );
    format!(
        "{about} {of}: {} ({}), step {}",
        bound["value"],
        steps.join(", "),
        text(bound, "step")
    )
}

/// One declared bound in words, for a surface that shows a declaration
/// and no value: `entity_count: notice from 3, warn from 5`.
pub fn declaration_line(def: &BoundDef) -> String {
    let mut about = def.kind.clone();
    if let Some(section) = &def.section {
        about.push_str(&format!(" of section {section}"));
    }
    if !def.relationships.is_empty() {
        about.push_str(&format!(
            " of {} {}",
            def.relationships.join("/"),
            match def.direction {
                Some(ReachDirection::In) => "in",
                _ => "out",
            }
        ));
    }
    let show = |v: f64| number(v).to_string();
    let mut steps: Vec<String> = def
        .thresholds
        .iter()
        .map(|t| format!("{} from {}", t.level, show(t.at_least)))
        .collect();
    steps.extend(
        def.lower
            .iter()
            .map(|t| format!("{} down to {}", t.level, show(t.at_most))),
    );
    let from = def
        .min_entity_tokens
        .map(|min| format!(" (read on an entity of {min} tokens or more)"))
        .unwrap_or_default();
    format!("{about}: {}{from}", steps.join(", "))
}

/// The closing lines an entity read's text carries for the entity's own
/// bounds at `notice` or above; nothing when there are none.
pub fn notice(readings: &[BoundReading]) -> Option<String> {
    if readings.is_empty() {
        return None;
    }
    let mut lines = vec!["Bounds at notice or above:".to_string()];
    lines.extend(readings.iter().map(|r| format!("- {}", r.line())));
    Some(lines.join("\n"))
}

/// The same on the structured envelope: `_bounds`, a list of readings in
/// the one wire form. Absent when there are none, so an entity of a
/// schema without bounds reads byte-identically.
pub fn mark_envelope(envelope: &mut serde_json::Value, readings: &[BoundReading]) {
    if readings.is_empty() {
        return;
    }
    if let Some(map) = envelope.as_object_mut() {
        map.insert(
            "_bounds".to_string(),
            readings
                .iter()
                .map(|r| r.to_json())
                .collect::<Vec<_>>()
                .into(),
        );
    }
}

/// The live entities of a mem: what its front holds.
fn live<'a>(store: &'a Store, mem: &'a str) -> impl Iterator<Item = &'a Entity> + 'a {
    store
        .all_entities()
        .filter(move |e| e.mem == mem && !e.stub)
}

fn tokens_of(entity: &Entity) -> u64 {
    crate::render::rendered_body_tokens(entity, None) as u64
}

/// The bounds that range over a set of entities: the count and the
/// token total of the mem and of each type, in declaration order (the
/// mem's first, then each type's by type name). Every declared one is
/// read, whatever its step: a writer planning a large write needs the
/// distance to the next step.
pub fn set_bounds(store: &Store, schema: &Schema, mem: &str) -> Vec<BoundReading> {
    let mut out = Vec::new();
    let measure = |kind: &str, entity_type: Option<&str>| -> f64 {
        let of_scope = live(store, mem).filter(|e| entity_type.is_none_or(|t| e.entity_type == t));
        match kind {
            "entity_count" => of_scope.count() as f64,
            _ => of_scope.map(tokens_of).sum::<u64>() as f64,
        }
    };
    for def in &schema.manifest.bounds {
        out.push(BoundReading::of(def, mem, None, measure(&def.kind, None)));
    }
    let mut types: Vec<&TypeDefinition> = schema.types.values().map(|t| t.as_ref()).collect();
    types.sort_by(|a, b| a.name.cmp(&b.name));
    for td in types {
        for def in td.bounds.iter().filter(|d| !d.is_per_entity()) {
            out.push(BoundReading::of(
                def,
                mem,
                Some(&td.name),
                measure(&def.kind, Some(&td.name)),
            ));
        }
    }
    out
}

/// The bounds measured on one entity, in declaration order: its tokens,
/// a section's tokens, a section's share, an edge count. A section the
/// entity does not carry is not measured, and a share is read only on
/// an entity of the declared size.
pub fn entity_bounds(store: &Store, td: &TypeDefinition, entity: &Entity) -> Vec<BoundReading> {
    if entity.stub {
        return Vec::new();
    }
    let mut out = Vec::new();
    let whole = tokens_of(entity);
    let section_tokens = |key: &str| -> Option<u64> {
        entity
            .sections
            .contains_key(key)
            .then(|| crate::render::rendered_body_tokens(entity, Some(&[key.to_string()])) as u64)
    };
    for def in td.bounds.iter().filter(|d| d.is_per_entity()) {
        let value = match def.kind.as_str() {
            "entity_tokens" => Some(whole as f64),
            "section_tokens" => def
                .section
                .as_deref()
                .and_then(section_tokens)
                .map(|t| t as f64),
            "section_share" => def
                .section
                .as_deref()
                .and_then(section_tokens)
                .filter(|_| whole > 0 && def.min_entity_tokens.is_none_or(|min| whole >= min))
                .map(|t| t as f64 / whole as f64),
            _ => Some(edge_count(store, def, entity) as f64),
        };
        if let Some(value) = value {
            let mut reading = BoundReading::of(def, &entity.mem, Some(&td.name), value);
            reading.entity = Some(entity.id.clone());
            out.push(reading);
        }
    }
    out
}

/// The edges of the declared relation set in the declared direction
/// whose other end is a live entity of the entity's own mem.
fn edge_count(store: &Store, def: &BoundDef, entity: &Entity) -> usize {
    let live_here = |other: &EntityId| {
        store
            .get(other)
            .is_some_and(|e| !e.stub && e.mem == entity.mem)
    };
    let in_set = |rel: &str| def.relationships.iter().any(|n| n == rel);
    match def.direction {
        Some(ReachDirection::In) => store
            .incoming(&entity.id)
            .iter()
            .filter(|e| in_set(&e.rel_type) && live_here(&e.from))
            .count(),
        _ => store
            .outgoing(&entity.id)
            .iter()
            .filter(|e| in_set(&e.rel_type) && live_here(&e.target))
            .count(),
    }
}

/// Every bound of a mem that stands at notice or above: the set bounds
/// and each live entity's own, the set bounds first, the entities' by
/// id. What the `bounds` health axis lists.
pub fn standing_bounds(store: &Store, schema: &Schema, mem: &str) -> Vec<BoundReading> {
    let mut out: Vec<BoundReading> = set_bounds(store, schema, mem)
        .into_iter()
        .filter(|r| r.step.is_some())
        .collect();
    let mut entities: Vec<&Entity> = live(store, mem).collect();
    entities.sort_by(|a, b| a.id.0.cmp(&b.id.0));
    for entity in entities {
        if let Some(td) = schema.types.get(entity.entity_type.as_str()) {
            out.extend(
                entity_bounds(store, td, entity)
                    .into_iter()
                    .filter(|r| r.step.is_some()),
            );
        }
    }
    out
}

/// What the arrival of an entity touches: the entity, and the other end
/// of every edge it now has, outgoing and incoming, where that end lies
/// in its own mem. An entity that comes to stand at an id others already
/// point at (a stub made real, a buried entity restored) makes their
/// edges count, so their bounds are touched as its own are.
pub fn ends_of_a_new_entity(store: &Store, id: &EntityId) -> Vec<EntityId> {
    let mut out = vec![id.clone()];
    let here = |other: &EntityId| other.mem() == id.mem() && other != id;
    for other in store
        .outgoing(id)
        .iter()
        .map(|e| &e.target)
        .chain(store.incoming(id).iter().map(|e| &e.from))
    {
        if here(other) && !out.contains(other) {
            out.push(other.clone());
        }
    }
    out
}

/// Whether a schema declares any bound at all. A schema that declares
/// none changes nothing on any surface.
pub fn declares_any(schema: &Schema) -> bool {
    !schema.manifest.bounds.is_empty() || schema.types.values().any(|t| !t.bounds.is_empty())
}

/// The bounds a write touched that stand at notice or above afterwards,
/// one `BOUND_APPROACHING` warning each. `written` are the entities the
/// write wrote: for each, the bounds over its mem and over its type, and
/// its own. `far_ends` are the entities at the other end of an edge the
/// write added, removed or made count: their own bounds only, since
/// nothing of theirs but an edge count can have moved.
pub fn approaching_warnings(
    store: &Store,
    schemas: &std::collections::HashMap<String, std::sync::Arc<Schema>>,
    written: &[EntityId],
    far_ends: &[EntityId],
) -> Vec<crate::ops::WarningHint> {
    let mut own: Vec<BoundReading> = Vec::new();
    let mut mems: Vec<(String, Vec<String>)> = Vec::new();
    let declaring = |entity: &Entity| {
        schemas
            .get(entity.mem.as_str())
            .filter(|schema| declares_any(schema))
            .cloned()
    };
    for (id, wrote) in written
        .iter()
        .map(|id| (id, true))
        .chain(far_ends.iter().map(|id| (id, false)))
    {
        let Some(entity) = store.get(id).filter(|e| !e.stub) else {
            continue;
        };
        let Some(schema) = declaring(entity) else {
            continue;
        };
        if wrote {
            match mems.iter_mut().find(|(m, _)| *m == entity.mem) {
                Some((_, types)) => {
                    if !types.contains(&entity.entity_type) {
                        types.push(entity.entity_type.clone());
                    }
                }
                None => mems.push((entity.mem.clone(), vec![entity.entity_type.clone()])),
            }
        }
        if let Some(td) = schema.types.get(entity.entity_type.as_str()) {
            own.extend(
                entity_bounds(store, td, entity)
                    .into_iter()
                    .filter(|r| r.step.is_some()),
            );
        }
    }
    let mut set: Vec<BoundReading> = Vec::new();
    for (mem, types) in &mems {
        let Some(schema) = schemas.get(mem.as_str()) else {
            continue;
        };
        set.extend(set_bounds(store, schema, mem).into_iter().filter(|r| {
            r.step.is_some()
                && r.entity_type
                    .as_ref()
                    .is_none_or(|t| types.iter().any(|w| w == t))
        }));
    }
    set.into_iter()
        .chain(own)
        .fold(Vec::<BoundReading>::new(), |mut seen, r| {
            if !seen.contains(&r) {
                seen.push(r);
            }
            seen
        })
        .into_iter()
        .map(|reading| crate::ops::WarningHint::BoundApproaching { reading })
        .collect()
}
