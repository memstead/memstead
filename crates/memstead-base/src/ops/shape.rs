//! The shape readings of the `vital_signs` health axis: how the front
//! of one mem is shaped, read as counts.
//!
//! A tree has one balance. A graph has none: what a reader pays falls
//! into separate questions, and each reading answers one. How much of
//! the front one type holds (`type_share`), how much of it nothing
//! cites (`uncited_share`), how heavily its hubs are loaded
//! (`hub_degree`), how many hops lie between an entry and an entity and
//! how much cannot be reached at all (`depth`), how the clusters are
//! sized (`clusters`), whether the graph hangs together (`components`),
//! and how much of the front cites the buried layer (`citing_buried`).
//! The list is closed ([`memstead_schema::types::READING_KINDS`]).
//!
//! Each reading is a count, deterministic for one mem state, and names
//! what cures it ([`memstead_schema::types::reading_cure`]). Three of
//! them say nothing without a declaration and read `not_declared` on a
//! schema that makes none, never zero. A schema may put thresholds on a
//! figure of a reading; the reading then stands at `notice` or `warn`,
//! and `warn` fails the strict run. No reading refuses a write: the
//! write that tips a ratio across a mem is often not its cause, since
//! every new entity is uncited at birth.
//!
//! The graph a reading walks is the front of the one mem: its live
//! entities, and the edges between two of them. An edge to a stub, to a
//! buried entity or into another mem is no part of it.
//!
//! What a reading reads is a closed list, and all of it is the mem's
//! own: its live entities with their types, the edges between two of
//! them with their relationship names, its burial records, and the
//! schema it is pinned to (the declarations, the weights of the
//! relationships, the resolution and the seed of the partition).
//! Nothing that stands beside the mem moves a figure: not another mem,
//! not an edge into or out of one, not a burial there, not a second
//! name the branch is mounted under.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use memstead_schema::types::{
    READING_KINDS, ReadingDef, reading_cure, reading_figure_is_a_share, reading_figures,
};
use serde_json::{Value, json};

use crate::engine::Engine;
use crate::entity::EntityId;

/// A share as the readings state it: four decimal places.
fn share(part: usize, of: usize) -> f64 {
    if of == 0 {
        return 0.0;
    }
    ((part as f64 / of as f64) * 10_000.0).round() / 10_000.0
}

/// The ninetieth percentile of `sorted` (ascending) by the nearest-rank
/// rule: the smallest value with at least nine tenths of the values at
/// or below it. Zero for an empty list.
fn p90(sorted: &[usize]) -> usize {
    if sorted.is_empty() {
        return 0;
    }
    let rank = (sorted.len() * 9).div_ceil(10).max(1);
    sorted[rank - 1]
}

/// `items` cut to `cap`, as the axis cuts its lists: `count`, `items`
/// and, where the cut dropped some, `more`.
fn capped(mut items: Vec<Value>, cap: usize) -> Value {
    let count = items.len();
    let more = count.saturating_sub(cap);
    items.truncate(cap);
    let mut o = serde_json::Map::new();
    o.insert("count".into(), json!(count));
    o.insert("items".into(), Value::Array(items));
    if more > 0 {
        o.insert("more".into(), json!(more));
    }
    Value::Object(o)
}

/// Where a figure stands against the steps a declaration gives it:
/// `None` where the declaration gives the figure none.
fn standing(decl: Option<&ReadingDef>, figure: &str, value: f64) -> Option<Value> {
    let steps = decl?.thresholds.get(figure)?;
    let step = steps
        .iter()
        .filter(|s| value >= s.at_least)
        .map(|s| s.level.as_str())
        .next_back()
        .unwrap_or("none");
    let number = |v: f64| -> Value {
        if reading_figure_is_a_share(figure) {
            json!(v)
        } else {
            json!(v as u64)
        }
    };
    Some(json!({
        "figure": figure,
        "value": number(value),
        "thresholds": steps
            .iter()
            .map(|s| json!({ "at_least": number(s.at_least), "level": s.level }))
            .collect::<Vec<_>>(),
        "step": step,
    }))
}

/// The standings of every figure of `kind` that `decl` gives steps,
/// each with what it is about.
fn standings(
    kind: &str,
    decl: Option<&ReadingDef>,
    about: &Value,
    figures: &[(&str, f64)],
) -> Vec<Value> {
    figures
        .iter()
        .filter(|(figure, _)| reading_figures(kind).contains(figure))
        .filter_map(|(figure, value)| {
            let mut s = standing(decl, figure, *value)?;
            s["about"] = about.clone();
            Some(s)
        })
        .collect()
}

/// The shape readings of `mem`: one member per kind of the closed list,
/// each with its `status`, its `cure`, its figures, and under
/// `standing` every figure a declaration gives steps.
pub fn shape_readings(engine: &Engine, mem: &str, cap: usize) -> Value {
    let store = engine.store();
    let mut ids: Vec<&EntityId> = store
        .all_entities()
        .filter(|e| !e.stub && e.id.mem() == mem)
        .map(|e| &e.id)
        .collect();
    ids.sort_by(|a, b| a.0.cmp(&b.0));
    let total = ids.len();
    let index: HashMap<&EntityId, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let type_of: Vec<&str> = ids
        .iter()
        .map(|id| {
            store
                .get(id)
                .map(|e| e.entity_type.as_str())
                .unwrap_or_default()
        })
        .collect();
    // The edges between two live entities of the mem, by index: every
    // edge once as the store holds it, an entity's edge to itself left
    // out. `incoming_rels[i]` keeps the relationship names for the
    // uncited reading.
    let schema = engine.schema_for(mem);
    let weight_of = |rel_type: &str| -> f64 {
        schema
            .as_ref()
            .and_then(|s| {
                s.manifest
                    .relationships
                    .definitions
                    .iter()
                    .find(|d| d.name == rel_type)
            })
            .map(|d| d.default_weight as f64)
            .unwrap_or(1.0)
    };
    let mut neighbours: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); total];
    let mut degree: Vec<usize> = vec![0; total];
    let mut incoming_rels: Vec<Vec<&str>> = vec![Vec::new(); total];
    // The same edges as one weight per pair of entities, for the
    // partition: the weights of the relationships between the two,
    // summed, as the workspace's own partition weighs them.
    let mut pair_weight: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    // One branch may be mounted under more than one name, and an
    // entity may cite its own branch under another of them. Such an
    // edge is an edge within the mem, whichever name the mem is read
    // under: the target is taken under this mem's name.
    let names = engine.mount_names_of_the_branch(mem);
    let within = |target: &EntityId| -> Option<EntityId> {
        if target.mem() == mem {
            Some(target.clone())
        } else if names.iter().any(|name| name == target.mem()) {
            Some(EntityId::new(mem, target.path()))
        } else {
            None
        }
    };
    for (i, id) in ids.iter().enumerate() {
        for edge in store.outgoing(id) {
            let Some(&j) = within(&edge.target).and_then(|target| index.get(&target)) else {
                continue;
            };
            if i == j {
                continue;
            }
            degree[i] += 1;
            degree[j] += 1;
            neighbours[i].insert(j);
            neighbours[j].insert(i);
            incoming_rels[j].push(edge.rel_type.as_str());
            *pair_weight.entry((i.min(j), i.max(j))).or_insert(0.0) += weight_of(&edge.rel_type);
        }
    }

    let declared: Vec<ReadingDef> = schema
        .as_ref()
        .map(|s| s.manifest.readings.clone())
        .unwrap_or_default();
    let of_kind =
        |kind: &str| -> Vec<&ReadingDef> { declared.iter().filter(|d| d.kind == kind).collect() };
    let mut type_names: Vec<String> = schema
        .as_ref()
        .map(|s| s.types.keys().cloned().collect())
        .unwrap_or_default();
    type_names.sort();

    let reading = |kind: &str, status: &str, body: Value, standing: Vec<Value>| -> Value {
        let mut o = json!({ "status": status, "cure": reading_cure(kind) });
        if let (Some(o), Value::Object(body)) = (o.as_object_mut(), body) {
            o.extend(body);
        }
        o["standing"] = Value::Array(standing);
        o
    };
    let not_declared = |kind: &str| reading(kind, "not_declared", json!({}), Vec::new());
    let mut out = serde_json::Map::new();

    // --- type_share: the share of each marked type ---
    let decls = of_kind("type_share");
    out.insert(
        "type_share".into(),
        if decls.is_empty() {
            not_declared("type_share")
        } else {
            let mut rows = Vec::new();
            let mut stand = Vec::new();
            let mut sorted = decls.clone();
            sorted.sort_by(|a, b| a.entity_type.cmp(&b.entity_type));
            for decl in sorted {
                let name = decl.entity_type.clone().unwrap_or_default();
                let entities = type_of.iter().filter(|t| **t == name).count();
                let value = share(entities, total);
                rows.push(
                    json!({ "type": name, "entities": entities, "of": total, "share": value }),
                );
                stand.extend(standings(
                    "type_share",
                    Some(decl),
                    &json!({ "type": name }),
                    &[("share", value)],
                ));
            }
            reading("type_share", "declared", capped(rows, cap), stand)
        },
    );

    // --- uncited_share: per declared type and relation set ---
    let decls = of_kind("uncited_share");
    out.insert(
        "uncited_share".into(),
        if decls.is_empty() {
            not_declared("uncited_share")
        } else {
            let mut rows = Vec::new();
            let mut stand = Vec::new();
            let mut sorted = decls.clone();
            sorted.sort_by(|a, b| {
                (&a.entity_type, &a.relationships).cmp(&(&b.entity_type, &b.relationships))
            });
            for decl in sorted {
                let name = decl.entity_type.clone().unwrap_or_default();
                let of_type: Vec<usize> = (0..total).filter(|i| type_of[*i] == name).collect();
                // The entities themselves, in id order: what the cure
                // works on.
                let uncited_entities: Vec<Value> = of_type
                    .iter()
                    .filter(|i| {
                        !incoming_rels[**i].iter().any(|rel| {
                            decl.relationships.is_empty()
                                || decl.relationships.iter().any(|r| r == rel)
                        })
                    })
                    .map(|i| json!(ids[*i].to_string()))
                    .collect();
                let uncited = uncited_entities.len();
                let value = share(uncited, of_type.len());
                let about = json!({ "type": name, "relationships": decl.relationships });
                rows.push(json!({
                    "type": name,
                    "relationships": decl.relationships,
                    "uncited": uncited,
                    "of": of_type.len(),
                    "share": value,
                    "uncited_entities": capped(uncited_entities, cap),
                }));
                stand.extend(standings(
                    "uncited_share",
                    Some(decl),
                    &about,
                    &[("share", value)],
                ));
            }
            reading("uncited_share", "declared", capped(rows, cap), stand)
        },
    );

    // --- hub_degree: per type, the highest and the p90 degree ---
    {
        let decls = of_kind("hub_degree");
        let mut rows = Vec::new();
        let mut stand = Vec::new();
        for name in &type_names {
            let mut of_type: Vec<usize> = (0..total).filter(|i| type_of[*i] == name).collect();
            if of_type.is_empty() {
                continue;
            }
            // Highest degree first, the id deciding between equals.
            of_type.sort_by(|a, b| {
                degree[*b]
                    .cmp(&degree[*a])
                    .then_with(|| ids[*a].0.cmp(&ids[*b].0))
            });
            let mut degrees: Vec<usize> = of_type.iter().map(|i| degree[*i]).collect();
            degrees.sort_unstable();
            let highest = degrees.last().copied().unwrap_or(0);
            let ninetieth = p90(&degrees);
            let top: Vec<Value> = of_type
                .iter()
                .filter(|i| degree[**i] > 0)
                .map(|i| json!({ "id": ids[*i].to_string(), "degree": degree[*i] }))
                .collect();
            rows.push(json!({
                "type": name,
                "entities": of_type.len(),
                "highest": highest,
                "p90": ninetieth,
                "top": capped(top, cap),
            }));
            // The declaration on this type, else the one on every type.
            let decl = decls
                .iter()
                .find(|d| d.entity_type.as_deref() == Some(name.as_str()))
                .or_else(|| decls.iter().find(|d| d.entity_type.is_none()));
            stand.extend(standings(
                "hub_degree",
                decl.copied(),
                &json!({ "type": name }),
                &[("highest", highest as f64), ("p90", ninetieth as f64)],
            ));
        }
        out.insert(
            "hub_degree".into(),
            reading("hub_degree", "read", capped(rows, cap), stand),
        );
    }

    // --- depth: hops from the entry types ---
    let decls = of_kind("depth");
    out.insert(
        "depth".into(),
        match decls.first() {
            None => not_declared("depth"),
            Some(decl) => {
                let mut hops: Vec<Option<usize>> = vec![None; total];
                let mut queue: VecDeque<usize> = VecDeque::new();
                for i in 0..total {
                    if decl.entry_types.iter().any(|t| t == type_of[i]) {
                        hops[i] = Some(0);
                        queue.push_back(i);
                    }
                }
                let entries = queue.len();
                while let Some(i) = queue.pop_front() {
                    let next = hops[i].unwrap_or(0) + 1;
                    for &j in &neighbours[i] {
                        if hops[j].is_none() {
                            hops[j] = Some(next);
                            queue.push_back(j);
                        }
                    }
                }
                let mut reached: Vec<usize> = hops.iter().flatten().copied().collect();
                reached.sort_unstable();
                let highest = reached.last().copied().unwrap_or(0);
                let ninetieth = p90(&reached);
                let unreachable: Vec<Value> = (0..total)
                    .filter(|i| hops[*i].is_none())
                    .map(|i| json!(ids[i].to_string()))
                    .collect();
                let count = unreachable.len();
                let mut entry_types = decl.entry_types.clone();
                entry_types.sort();
                let stand = standings(
                    "depth",
                    Some(decl),
                    &json!({ "entry_types": entry_types }),
                    &[
                        ("highest", highest as f64),
                        ("p90", ninetieth as f64),
                        ("unreachable", count as f64),
                    ],
                );
                reading(
                    "depth",
                    "declared",
                    json!({
                        "entry_types": entry_types,
                        "entries": entries,
                        "highest": highest,
                        "p90": ninetieth,
                        "unreachable": count,
                        "unreachable_entities": capped(unreachable, cap),
                    }),
                    stand,
                )
            }
        },
    );

    // --- clusters: the partition of the mem's own front ---
    {
        // The partition is run on the graph the other readings walk,
        // with the resolution and the seed the mem's schema declares.
        // The workspace's partition (what the overview shows) is no
        // basis for a reading of one mem: it is cut over every mem at
        // once, so an edge into another mem, or a second mount of the
        // same branch, would move this mem's figures.
        let mut sizes: BTreeMap<usize, usize> = BTreeMap::new();
        if pair_weight.is_empty() {
            // No edge at all: every entity is a cluster of one.
            for i in 0..total {
                sizes.insert(i, 1);
            }
        } else {
            let (resolution, seed) = schema
                .as_ref()
                .map(|s| (s.manifest.community.resolution, s.manifest.community.seed))
                .unwrap_or_else(|| {
                    let default = memstead_schema::Schema::builtin_default();
                    (
                        default.manifest.community.resolution,
                        default.manifest.community.seed,
                    )
                });
            let edges: Vec<(usize, usize, f64)> =
                pair_weight.iter().map(|((a, b), w)| (*a, *b, *w)).collect();
            let nodes: Vec<String> = ids.iter().map(|id| id.0.clone()).collect();
            for community in
                crate::graph::community::partition_graph(nodes, &edges, resolution, seed)
            {
                *sizes.entry(community).or_default() += 1;
            }
        }
        let count = sizes.len();
        let largest = sizes.values().copied().max().unwrap_or(0);
        let single = sizes.values().filter(|n| **n == 1).count();
        let largest_share = share(largest, total);
        let decl = of_kind("clusters").first().copied();
        let stand = standings(
            "clusters",
            decl,
            &json!({}),
            &[
                ("count", count as f64),
                ("largest_share", largest_share),
                ("single_entity", single as f64),
            ],
        );
        out.insert(
            "clusters".into(),
            reading(
                "clusters",
                "read",
                json!({
                    "count": count,
                    "largest": largest,
                    "of": total,
                    "largest_share": largest_share,
                    "single_entity": single,
                }),
                stand,
            ),
        );
    }

    // --- components: the parts with no edge between them ---
    {
        let mut seen = vec![false; total];
        let mut sizes: Vec<usize> = Vec::new();
        for start in 0..total {
            if seen[start] {
                continue;
            }
            seen[start] = true;
            let mut size = 0;
            let mut queue = VecDeque::from([start]);
            while let Some(i) = queue.pop_front() {
                size += 1;
                for &j in &neighbours[i] {
                    if !seen[j] {
                        seen[j] = true;
                        queue.push_back(j);
                    }
                }
            }
            sizes.push(size);
        }
        let count = sizes.len();
        let largest = sizes.iter().copied().max().unwrap_or(0);
        let largest_share = share(largest, total);
        let decl = of_kind("components").first().copied();
        let stand = standings(
            "components",
            decl,
            &json!({}),
            &[("count", count as f64), ("largest_share", largest_share)],
        );
        out.insert(
            "components".into(),
            reading(
                "components",
                "read",
                json!({
                    "count": count,
                    "largest": largest,
                    "of": total,
                    "largest_share": largest_share,
                }),
                stand,
            ),
        );
    }

    // --- citing_buried: the front that leans on the buried layer ---
    {
        // The mem's own buried layer. A buried entity of another mem
        // is that mem's: a burial there would move this count while
        // this mem stood still. The signal `citing_buried_entities`
        // beside the readings lists the citations of either.
        let count = ids
            .iter()
            .filter(|id| {
                store.get(id).is_some_and(|e| {
                    e.relationships
                        .iter()
                        .filter_map(|r| within(&r.target))
                        .any(|target| store.is_buried(&target) && !index.contains_key(&target))
                })
            })
            .count();
        let decl = of_kind("citing_buried").first().copied();
        let stand = standings(
            "citing_buried",
            decl,
            &json!({}),
            &[("count", count as f64)],
        );
        out.insert(
            "citing_buried".into(),
            reading(
                "citing_buried",
                "read",
                json!({ "count": count, "of": total }),
                stand,
            ),
        );
    }

    debug_assert!(out.keys().all(|k| READING_KINDS.contains(&k.as_str())));
    Value::Object(out)
}

/// Whether `mem`'s schema declares steps on a shape reading: where the
/// strict run reads the mem's readings.
pub fn declares_steps(engine: &Engine, mem: &str) -> bool {
    engine
        .schema_for(mem)
        .is_some_and(|s| s.manifest.readings.iter().any(|d| !d.thresholds.is_empty()))
}

/// The figures of `mem`'s readings that stand at `warn`: one row each
/// with the reading, what it is about, the figure, its value, the
/// declared steps and the cure. What the strict run fails on. Computed
/// for a mem whose schema declares steps on a reading
/// ([`declares_steps`]), and empty without a call for any other.
pub fn readings_at_warn(engine: &Engine, mem: &str) -> Vec<Value> {
    if !declares_steps(engine, mem) {
        return Vec::new();
    }
    let readings = shape_readings(engine, mem, 0);
    let mut rows = Vec::new();
    for kind in READING_KINDS {
        let reading = &readings[kind];
        for s in reading["standing"].as_array().into_iter().flatten() {
            if s["step"] == json!("warn") {
                let mut row = s.clone();
                row["reading"] = json!(kind);
                row["mem"] = json!(mem);
                row["cure"] = reading["cure"].clone();
                rows.push(row);
            }
        }
    }
    rows
}

/// What a cure is, in words: the closed list.
pub fn cure_in_words(cure: &str) -> &'static str {
    match cure {
        "tidy" => "the tidy skill",
        "remodel" => "the remodel skill",
        "relate" => "relating entities",
        _ => "none",
    }
}

/// One standing as a line: what it is about, the figure, its value,
/// the steps and the step it stands at.
pub fn standing_line(kind: &str, standing: &Value) -> String {
    let about = &standing["about"];
    let mut what = kind.to_string();
    if let Some(t) = about["type"].as_str() {
        what.push_str(&format!(" of type {t}"));
    }
    if let Some(rels) = about["relationships"].as_array().filter(|r| !r.is_empty()) {
        let names: Vec<&str> = rels.iter().filter_map(Value::as_str).collect();
        what.push_str(&format!(" by {}", names.join("/")));
    }
    if let Some(types) = about["entry_types"].as_array() {
        let names: Vec<&str> = types.iter().filter_map(Value::as_str).collect();
        what.push_str(&format!(" from {}", names.join("/")));
    }
    let steps: Vec<String> = standing["thresholds"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| {
            format!(
                "{} from {}",
                t["level"].as_str().unwrap_or("?"),
                t["at_least"]
            )
        })
        .collect();
    format!(
        "{what}, {}: {} ({}), step {}",
        standing["figure"].as_str().unwrap_or("?"),
        standing["value"],
        steps.join(", "),
        standing["step"].as_str().unwrap_or("?"),
    )
}

/// The rows of a `MEM_READING_WARN` defect as text lines: each figure
/// at `warn` with its reading, its value, its steps and its cure.
pub fn strict_lines(detail: &Value) -> Vec<String> {
    detail
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            format!(
                "  - {}; cure: {}",
                standing_line(row["reading"].as_str().unwrap_or("?"), row),
                cure_in_words(row["cure"].as_str().unwrap_or("none"))
            )
        })
        .collect()
}

/// The readings of one mem as text lines, one per reading of the closed
/// list in its order, each with its figures and its cure, and beneath
/// it one line per figure that stands at `notice` or `warn`.
pub fn reading_lines(readings: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    let n = |v: &Value, k: &str| v[k].as_u64().unwrap_or(0);
    for kind in READING_KINDS {
        let r = &readings[kind];
        if r.is_null() {
            continue;
        }
        let cure = cure_in_words(r["cure"].as_str().unwrap_or("none"));
        let figures = if r["status"] == json!("not_declared") {
            "not_declared".to_string()
        } else {
            match kind {
                "type_share" => r["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| {
                        format!(
                            "{} {} ({} of {})",
                            row["type"].as_str().unwrap_or("?"),
                            row["share"],
                            n(row, "entities"),
                            n(row, "of")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("; "),
                "uncited_share" => r["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| {
                        // Two declarations on one type differ by their
                        // relation set, so the line names it.
                        let by = match row["relationships"].as_array() {
                            Some(rels) if !rels.is_empty() => format!(
                                " by {}",
                                rels.iter()
                                    .filter_map(Value::as_str)
                                    .collect::<Vec<_>>()
                                    .join("/")
                            ),
                            _ => String::new(),
                        };
                        format!(
                            "{}{by} {} ({} of {})",
                            row["type"].as_str().unwrap_or("?"),
                            row["share"],
                            n(row, "uncited"),
                            n(row, "of")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("; "),
                // A mem without entities has no type to read a degree on.
                "hub_degree" if r["items"].as_array().is_none_or(Vec::is_empty) => {
                    "no entities".to_string()
                }
                "hub_degree" => r["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| {
                        format!(
                            "{} highest {}, p90 {}",
                            row["type"].as_str().unwrap_or("?"),
                            n(row, "highest"),
                            n(row, "p90")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("; "),
                "depth" => format!(
                    "highest {}, p90 {}, unreachable {}",
                    n(r, "highest"),
                    n(r, "p90"),
                    n(r, "unreachable")
                ),
                "clusters" => format!(
                    "count {}, largest share {}, single-entity {}",
                    n(r, "count"),
                    r["largest_share"],
                    n(r, "single_entity")
                ),
                "components" => format!(
                    "count {}, largest share {}",
                    n(r, "count"),
                    r["largest_share"]
                ),
                _ => format!("count {}", n(r, "count")),
            }
        };
        lines.push(format!("  - {kind}: {figures}; cure: {cure}"));
        for s in r["standing"].as_array().into_iter().flatten() {
            if matches!(s["step"].as_str(), Some("notice" | "warn")) {
                lines.push(format!("    - {}", standing_line(kind, s)));
            }
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ninetieth_percentile_is_the_nearest_rank() {
        assert_eq!(p90(&[]), 0);
        assert_eq!(p90(&[7]), 7);
        // Ten values: the ninth is the smallest with nine at or below it.
        assert_eq!(p90(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]), 9);
        // Eleven values: rank ceil(9.9) = 10.
        assert_eq!(p90(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 9]), 4);
        assert_eq!(p90(&[1, 1, 1, 5]), 5);
    }

    #[test]
    fn a_share_has_four_places_and_an_empty_whole_reads_zero() {
        assert_eq!(share(1, 3), 0.3333);
        assert_eq!(share(2, 3), 0.6667);
        assert_eq!(share(0, 0), 0.0);
        assert_eq!(share(5, 5), 1.0);
    }

    #[test]
    fn a_figure_stands_at_the_highest_step_it_reaches() {
        let decl: ReadingDef = serde_json::from_value(json!({
            "kind": "clusters",
            "thresholds": { "largest_share": [
                { "at_least": 0.5, "level": "notice" },
                { "at_least": 0.8, "level": "warn" },
            ] },
        }))
        .unwrap();
        let step = |v: f64| standing(Some(&decl), "largest_share", v).unwrap()["step"].clone();
        assert_eq!(step(0.4), json!("none"));
        assert_eq!(step(0.5), json!("notice"));
        assert_eq!(step(0.79), json!("notice"));
        assert_eq!(step(0.8), json!("warn"));
        assert!(
            standing(Some(&decl), "count", 3.0).is_none(),
            "no steps on it"
        );
        assert!(standing(None, "largest_share", 0.9).is_none());
    }
}
