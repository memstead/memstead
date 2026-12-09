//! Schema-as-artifact type format.
//!
//! Serde-based, YAML-authorable type definitions.

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Complete type definition — serde/schemars-based, authored in YAML.
/// `skip_serializing_if` helper for default-false flags.
fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TypeDefinition {
    pub name: String,
    pub description: String,
    pub when_to_use: String,
    #[serde(default)]
    pub boundaries: Vec<String>,
    /// One canonical, ENGINE-VALIDATED exemplar entity for this type
    /// — the few-shot material an authoring
    /// agent actually learns from. Validated against this very type
    /// through the real create path (`dry_run`) at schema
    /// install/seal time: a package whose exemplar does not conform
    /// refuses with a typed error naming the type and the defect —
    /// there is no warn-and-carry mode, so an exemplar can never
    /// drift into teaching the wrong shape. Served at
    /// `verbosity: full` only (the lite skeleton stays unchanged).
    /// Optional per type; the built-in reference schemas are complete.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exemplar: Option<Exemplar>,
    /// Legacy-key sentinel for the retired `examples:` list — a field
    /// that promised few-shot teaching but was never validated nor
    /// served by any surface (dead vocabulary). Authoring contexts
    /// refuse it with a typed error naming `exemplar`; sealed
    /// contexts tolerate and drop it. Never serialized.
    #[serde(default, rename = "examples", skip_serializing)]
    #[schemars(skip)]
    pub legacy_examples: Option<serde_yaml_ng::Value>,
    #[serde(default)]
    pub system_message: Option<String>,
    pub sections: Vec<SectionDef>,
    pub metadata_fields: Vec<MetadataFieldDef>,
    pub title_weight: f32,
    pub text_fields: Vec<String>,
    pub hierarchy_relationship: String,
    /// The schema's last-resort type: the catch-all an author falls
    /// back to when no more specific type fits (`spec` in the software
    /// schemas' own prose). A declaration, so a reader of the model can
    /// count how much of a cluster sits on it (the `vital_signs` health
    /// axis) without guessing from names; at most one type per schema
    /// may declare it (`MultipleLastResortTypes` at load). Default
    /// false.
    #[serde(default)]
    pub last_resort: bool,
    #[serde(default)]
    pub edge_weight_overrides: IndexMap<String, f32>,
    /// Rel-types on which `memstead_relate` refuses a SELF-LOOP
    /// (from == to) when this type is the source. That refusal is this
    /// field's ONLY effect — it propagates nothing, implies no
    /// evidence obligation (real impact propagation is the
    /// `status_propagation` constraint). Renamed from the misleading
    /// `propagating_relationships`: the old key
    /// refuses at authoring/install load with a typed error naming
    /// this one; sealed content (built-ins, installed refs) loads
    /// with the old key translated.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub no_self_loop_relationships: Vec<String>,
    /// Legacy-key sentinel: captures a `propagating_relationships:`
    /// value during deserialization so the loader can refuse (strict
    /// authoring contexts) or translate (sealed contexts). Never
    /// serialized; never part of the payload surface.
    #[serde(default, rename = "propagating_relationships", skip_serializing)]
    #[schemars(skip)]
    pub legacy_propagating_relationships: Option<Vec<String>>,
    /// Terminal-by-construction marker: entities of this type are
    /// leaves — they carry no edges BY DESIGN, so health's orphan
    /// axis exempts their edge-less entities and reports them as a
    /// separate leaf population instead (visible, never vanished).
    /// Leaf means "no edges required", not "edges forbidden": a
    /// leaf-typed entity WITH edges stays legal, and every other
    /// health axis, search, and traversal treats leaf entities
    /// exactly like any other. Declarative per-type flag (the sixth
    /// declarative form the constraint vocabulary
    /// anticipated), served at both schema verbosity levels.
    #[serde(default, skip_serializing_if = "is_false")]
    pub leaf: bool,
    pub updatable_fields: Vec<String>,
    pub health_required_fields: Vec<String>,
    pub staleness_threshold_days: u32,
    pub write_rules: Vec<String>,
    /// Outgoing-edge invariants the schema asserts for this type.
    /// Each entry names a list of relationship names plus a cardinality
    /// constraint. The engine evaluates these on every `memstead_create` /
    /// `memstead_update` (post-application of inline `relations:` / patches)
    /// and, per entry's `severity`, surfaces an unsatisfied entry as a
    /// `MISSING_REQUIRED_OUTGOING` warning (`warn`, the default) or
    /// refuses the write (`block`). Empty default: a type without
    /// `required_outgoing` asserts no outgoing edge.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_outgoing: Vec<RequiredOutgoing>,
    /// Declared reachability obligations (see [`MustReach`]): entities
    /// of this type must reach at least one entity of a named terminal
    /// type, following edges of a named relation set in a named
    /// direction, within an optional maximum depth. Health-path only,
    /// always warn-tier (the loader refuses `block`: a transitive
    /// property is established by writes on OTHER entities, so a
    /// write-time refusal would punish the wrong mutation). Empty
    /// default keeps current behaviour.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub must_reach: Vec<MustReach>,
    /// Declared aggregate signals (see [`SignalDef`]): exact,
    /// parameter-free counts with declared thresholds, computed at
    /// read time and served with their evidence — never scored,
    /// never blocking, never stored. Empty default keeps every
    /// response byte-identical.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signals: Vec<SignalDef>,
    /// Declared bounds on entities of this type (see [`BoundDef`]):
    /// how many there may be, how large they and their sections may
    /// grow, how many edges of a relation set they may carry. Empty for
    /// a type that declares none, and such a type reads byte-identically
    /// to before the key existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bounds: Vec<BoundDef>,
    /// Declared keep-health constraints (the constraint vocabulary —
    /// see [`ConstraintDef`]). Empty default: a schema declaring no
    /// constraints behaves byte-identically to before the vocabulary
    /// existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<ConstraintDef>,
    /// The type's declared due axis (see [`DueAxis`]) — absent for
    /// types without deadline semantics; a schema without any `due:`
    /// declaration behaves byte-identically to before the axis
    /// existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<DueAxis>,
    /// The type's declared resolution condition (see [`ResolutionAxis`]):
    /// where an open entity of this type says what would resolve it, and
    /// which check kind counts as having checked that condition. Absent
    /// for types without the notion; a schema without any `resolution:`
    /// behaves byte-identically to before the key existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<ResolutionAxis>,
    /// The type's declared burial policy (see [`BurialPolicy`]): whether
    /// an entity of this type that others still cite may be buried.
    /// Absent means the referrer guard stands as it always did: a delete
    /// of a cited entity refuses. A schema without any `burial:` behaves
    /// byte-identically to before the key existed.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "burial_as_written"
    )]
    pub burial: Option<BurialPolicy>,
    // Populated by loader from schema-level defaults merged with
    // edge_weight_overrides. Skipped during serialization so the on-disk
    // form round-trips.
    #[serde(skip)]
    pub edge_weights: IndexMap<String, f32>,
    /// Raw author-declared metadata-field keys, recorded by the loader
    /// BEFORE the base-metadata merge injects the engine fields
    /// (`type`, `created_date`, `last_modified`, `tags`). The
    /// install-path reserved-key check
    /// ([`crate::loader::check_reserved_metadata_keys`]) reads this
    /// list so it can refuse an author-declared reserved key without
    /// false-positives on the injected ones. Skipped during
    /// serialization so the on-disk form round-trips.
    #[serde(skip)]
    pub declared_metadata_keys: Vec<String>,
}

/// One outgoing-edge requirement block on a type definition. Lists one
/// or more relationship names and a cardinality constraint they must
/// jointly satisfy. The schema author groups multiple alternative
/// relationships into a single block when "any of these" satisfies the
/// rule (e.g. `[CHOSEN, REJECTED]` together with `at_least_one` would
/// require at least one outgoing edge across both names — but the
/// planning schema lists each as its own block instead, so each block
/// gets its own warning entry).
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequiredOutgoing {
    /// Edge names the rule applies to. Loader validates each against
    /// the schema's declared relationship vocabulary; unknown names
    /// raise `SchemaLoadError::UndeclaredRelationship`.
    pub relationships: Vec<String>,
    pub cardinality: RequiredCardinality,
    /// Constraint severity (form 4 of the constraint vocabulary):
    /// `warn` (the historical default — health finding +
    /// `MISSING_REQUIRED_OUTGOING` write-time warning) or `block`
    /// (write-time refusal when a create/update would land, or a
    /// relate-remove would leave, the entity below cardinality).
    #[serde(default)]
    pub severity: ConstraintSeverity,
    /// Optional condition: the block applies only when this metadata
    /// field of the entity holds `when_value`. The same two keys
    /// `requires_when` uses — one vocabulary for one idea. The loader
    /// requires the pair to appear together, `when_field` to name a
    /// declared metadata field of this type carrying `enum_values`,
    /// and `when_value` to be a member. Absent pair = unconditional
    /// block = long-standing behaviour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when_field: Option<String>,
    /// The triggering value (see `when_field`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when_value: Option<String>,
}

/// One reachability obligation on a type definition. The obligated
/// entity must reach at least one non-stub entity whose type is in
/// `terminal_types`, walking edges whose rel-type is in
/// `relationships` (an inline relation set), in `direction`, within
/// `max_depth` hops when bounded. Evaluated on the health sweep only
/// (`constraints` axis), never on the write path — no single write
/// completes a transitive absence. The incoming direction with
/// `max_depth: 1` covers the required-incoming-edge case.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MustReach {
    /// Edge names the walk follows — any name in the set continues the
    /// path. Loader validates each against the schema's relationship
    /// vocabulary.
    pub relationships: Vec<String>,
    /// `out` follows edges pointing away from the walked entity, `in`
    /// follows edges pointing at it — the same vocabulary the store
    /// and `memstead_search` speak.
    pub direction: ReachDirection,
    /// Type names that satisfy the obligation when reached. Loader
    /// validates each against the schema's declared types.
    pub terminal_types: Vec<String>,
    /// Maximum number of hops a conforming path may take. Absent =
    /// unbounded. Zero refuses at load (nothing is reachable in zero
    /// hops).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<u32>,
    /// Always `warn` — the loader refuses `block` on this form.
    #[serde(default)]
    pub severity: ConstraintSeverity,
}

/// One declared aggregate signal on a type definition. This wave
/// ships one kind, `edge_load`: count the edges of a named rel-type
/// set, in a named direction, on entities of this type, optionally
/// restricted to edges whose counterpart entity holds a named enum
/// value. Thresholds map counts to levels; below the first threshold
/// the served level is `none`. Values are computed at read time in
/// O(degree), never stored, never part of `_hash`; a signal may not
/// reference another signal, and nothing multiplies, averages, or
/// decays — a count and a threshold are the whole vocabulary.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SignalDef {
    /// Unique per type, `[a-z][a-z0-9_]*` — the stable name prose
    /// and consumers bind guidance to.
    pub name: String,
    /// Closed kind enum — one member in this wave.
    pub kind: SignalKind,
    /// Edge names the count covers (inline relation set; loader
    /// validates each against the vocabulary).
    pub relationships: Vec<String>,
    /// `in` counts edges pointing at the entity, `out` edges pointing
    /// away — the same vocabulary the store and search speak.
    pub direction: ReachDirection,
    /// Optional counterpart filter, whole or not at all: count only
    /// edges whose counterpart entity holds `neighbour_value` in
    /// `neighbour_field`. A counterpart lacking the field or holding
    /// another value simply does not count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neighbour_field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neighbour_value: Option<String>,
    /// Non-empty, strictly increasing `at_least` values.
    pub thresholds: Vec<SignalThreshold>,
}

impl SignalDef {
    /// The served level for a count: the highest threshold whose
    /// `at_least` the count meets, `None` below the first (wire level
    /// `none`).
    pub fn level_for(&self, count: u64) -> Option<SignalLevel> {
        self.thresholds
            .iter()
            .rev()
            .find(|t| count >= t.at_least)
            .map(|t| t.level)
    }
}

/// One declared bound: a size the front of a mem may grow to, measured
/// against the live entities and mapped by steps to `notice` and `warn`.
/// A bound is a count or a token figure with thresholds, nothing more:
/// nothing is scored, and the figure is the one a read reports.
///
/// The kinds are a closed list ([`BOUND_KINDS`]):
///
/// - `entity_count`: the live entities, of the type or of the mem.
/// - `total_tokens`: the tokens of those entities together.
/// - `entity_tokens`: the tokens of one entity of the type.
/// - `section_tokens`: the tokens of one section (`section`) of one
///   entity.
/// - `section_share`: that section's share of its entity's tokens, with
///   an upper end (`thresholds`) and a lower end (`lower`), read only on
///   an entity of at least `min_entity_tokens`.
/// - `edge_count`: the edges of a relation set (`relationships`) in a
///   direction (`direction`) on one entity, both ends live entities of
///   the mem. An upper end only.
///
/// On a type every kind may be declared; for the whole mem (the
/// manifest's `bounds`) the two that range over all entities:
/// `entity_count` and `total_tokens` ([`MEM_BOUND_KINDS`]).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundDef {
    /// One of [`BOUND_KINDS`]. Kept as written so the loader refuses an
    /// unknown kind by name with the closed list.
    #[serde(deserialize_with = "cited_as_written")]
    pub kind: String,
    /// The section key, for `section_tokens` and `section_share`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// The relation set, for `edge_count`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relationships: Vec<String>,
    /// `in` or `out`, for `edge_count`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<ReachDirection>,
    /// The entity size from which a `section_share` is read. A small
    /// entity's shares say nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_entity_tokens: Option<u64>,
    /// The upper end: steps with strictly ascending `at_least`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thresholds: Vec<BoundStep>,
    /// The lower end, for `section_share` only: steps with strictly
    /// descending `at_most`, all below the upper end.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lower: Vec<BoundLowerStep>,
    /// The limit: a write that would leave the value above it, and
    /// higher than it stood before, is refused. Absent, the bound
    /// announces and refuses nothing. At or above every step of
    /// `thresholds`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "whole_limit_as_integer"
    )]
    pub limit: Option<f64>,
}

/// A declaration on one shape reading of the `vital_signs` health axis
/// (the manifest's `readings`). A reading says how the front of a mem
/// is shaped: how much of it one type holds, how much of it nothing
/// cites, how heavily its hubs are loaded, how far its entities lie
/// from the entry types, how its clusters and its connected parts are
/// sized, and how much of it cites the buried layer.
///
/// A declaration does two things. For the readings that need one it
/// says what to read: the type of a `type_share`, the type and the
/// relation set of an `uncited_share`, the entry types of a `depth`.
/// And for any reading it may give `thresholds`, per figure of the
/// reading, that map the figure to the steps `notice` and `warn`.
///
/// A reading refuses no write. It has no `limit`, and its steps end at
/// `warn`: the write that tips a ratio across a mem is often not its
/// cause.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadingDef {
    /// One of [`READING_KINDS`]. Kept as written so the loader refuses
    /// an unknown kind by name with the closed list.
    #[serde(deserialize_with = "cited_as_written")]
    pub kind: String,
    /// The entity type the reading is about: required for `type_share`
    /// and `uncited_share`, optional for `hub_degree` (absent, the
    /// thresholds hold for every type), read by no other kind.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub entity_type: Option<String>,
    /// The relation set of an `uncited_share`: an entity counts as
    /// cited when an edge of one of these relationships points at it.
    /// Empty, every relationship counts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relationships: Vec<String>,
    /// The entry types of a `depth`: the types a reader starts from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entry_types: Vec<String>,
    /// Steps per figure of the reading ([`reading_figures`]), each a
    /// list with strictly ascending `at_least`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub thresholds: std::collections::BTreeMap<String, Vec<ReadingStep>>,
    /// Not declarable. Parsed so that the loader refuses it by name: a
    /// reading refuses no write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
}

/// One step of a reading: the figure at or above which the reading
/// stands at `level`. The level is kept as written so the loader
/// refuses anything beyond `notice` and `warn` by name.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadingStep {
    #[serde(serialize_with = "whole_as_integer")]
    pub at_least: f64,
    pub level: String,
}

/// The kinds of [`ReadingDef::kind`]: the closed list of shape readings.
pub const READING_KINDS: [&str; 7] = [
    "type_share",
    "uncited_share",
    "hub_degree",
    "depth",
    "clusters",
    "components",
    "citing_buried",
];

/// The readings that say nothing without a declaration: they read
/// `not_declared` on a schema that declares none of their kind.
pub const READING_KINDS_NEEDING_A_DECLARATION: [&str; 3] = ["type_share", "uncited_share", "depth"];

/// The figures of a reading kind, each of which may carry thresholds.
/// Empty for an unknown kind.
pub fn reading_figures(kind: &str) -> &'static [&'static str] {
    match kind {
        "type_share" | "uncited_share" => &["share"],
        "hub_degree" => &["highest", "p90"],
        "depth" => &["highest", "p90", "unreachable"],
        "clusters" => &["count", "largest_share", "single_entity"],
        "components" => &["count", "largest_share"],
        "citing_buried" => &["count"],
        _ => &[],
    }
}

/// Whether a figure is a share between zero and one (else a whole count).
pub fn reading_figure_is_a_share(figure: &str) -> bool {
    matches!(figure, "share" | "largest_share")
}

/// The cures a reading may name: the closed list.
pub const READING_CURES: [&str; 4] = ["tidy", "remodel", "relate", "none"];

/// What cures a reading that stands too high, from [`READING_CURES`]:
/// `tidy` (the plugin's tidy skill), `remodel` (its remodel skill),
/// `relate` (relating entities), `none`.
pub fn reading_cure(kind: &str) -> &'static str {
    match kind {
        // The mem's cut: too much on one type, on one hub, in one cluster.
        "type_share" | "hub_degree" | "clusters" => "remodel",
        // Entities nothing points at: linked where they belong, or room.
        "uncited_share" => "tidy",
        // Entities far from an entry, parts with no path between them,
        // citations that end in the buried layer: an edge is missing or
        // points at what has left.
        "depth" | "components" | "citing_buried" => "relate",
        _ => "none",
    }
}

/// The kinds of [`BoundDef::kind`].
pub const BOUND_KINDS: [&str; 6] = [
    "entity_count",
    "total_tokens",
    "entity_tokens",
    "section_tokens",
    "section_share",
    "edge_count",
];

/// The kinds a schema may declare for the whole mem.
pub const MEM_BOUND_KINDS: [&str; 2] = ["entity_count", "total_tokens"];

/// The kinds measured on one entity: an entity read shows them, the
/// mem's overview the others.
pub const ENTITY_BOUND_KINDS: [&str; 4] = [
    "entity_tokens",
    "section_tokens",
    "section_share",
    "edge_count",
];

/// A threshold as the value surfaces spell it: a whole number without a
/// fraction (`4`, not `4.0`), a share as written.
fn whole_as_integer<S: serde::Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    if value.fract() == 0.0 && *value >= 0.0 && *value <= u64::MAX as f64 {
        serializer.serialize_u64(*value as u64)
    } else {
        serializer.serialize_f64(*value)
    }
}

fn whole_limit_as_integer<S: serde::Serializer>(
    value: &Option<f64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(value) => whole_as_integer(value, serializer),
        None => serializer.serialize_none(),
    }
}

/// One step of a bound's upper end: the value at or above which the
/// bound stands at `level`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundStep {
    #[serde(serialize_with = "whole_as_integer")]
    pub at_least: f64,
    pub level: SignalLevel,
}

/// One step of a share's lower end: the value at or below which the
/// bound stands at `level`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundLowerStep {
    #[serde(serialize_with = "whole_as_integer")]
    pub at_most: f64,
    pub level: SignalLevel,
}

impl BoundDef {
    /// Whether a value stands above the declared limit. A value at the
    /// limit is within it.
    pub fn is_over(&self, value: f64) -> bool {
        self.limit.is_some_and(|limit| value > limit)
    }

    /// The step a value stands at: the highest step of the upper end it
    /// reaches, else the furthest step of the lower end it falls to,
    /// else none.
    pub fn step_for(&self, value: f64) -> Option<SignalLevel> {
        self.thresholds
            .iter()
            .rev()
            .find(|t| value >= t.at_least)
            .map(|t| t.level)
            .or_else(|| {
                self.lower
                    .iter()
                    .rev()
                    .find(|t| value <= t.at_most)
                    .map(|t| t.level)
            })
    }

    /// Whether the bound is measured on one entity
    /// ([`ENTITY_BOUND_KINDS`]) and not over a set of them.
    pub fn is_per_entity(&self) -> bool {
        ENTITY_BOUND_KINDS.contains(&self.kind.as_str())
    }
}

/// Closed signal-kind vocabulary. Adding a member is a
/// format-generation event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    EdgeLoad,
}

/// One threshold step of a signal declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SignalThreshold {
    pub at_least: u64,
    pub level: SignalLevel,
}

/// Signal levels — deliberately NOT [`ConstraintSeverity`]: a signal
/// level is the output of a threshold, not the severity of a
/// violation. `warn` participates in `health --strict` like a
/// warn-tier constraint finding; `notice` never does — that is the
/// whole difference between the two.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SignalLevel {
    Notice,
    Warn,
}

impl std::fmt::Display for SignalLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SignalLevel::Notice => "notice",
            SignalLevel::Warn => "warn",
        })
    }
}

/// Walk direction for [`MustReach`] — wire literals `out` / `in`,
/// matching the store's relationship rendering and `memstead_search`'s
/// `direction` parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReachDirection {
    Out,
    In,
}

impl std::fmt::Display for ReachDirection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ReachDirection::Out => "out",
            ReachDirection::In => "in",
        })
    }
}

/// Uniform severity for the constraint vocabulary — one model across
/// every constraint form, never five ad-hoc ones. `warn` produces a
/// health finding only; `block` additionally refuses at write time
/// (and still surfaces pre-existing violations in health). Severity
/// applies to every write surface uniformly — operator-mode bypasses
/// allowlists, never validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConstraintSeverity {
    /// Health finding only (and, where a write-time warning exists,
    /// that warning). The default for every form except uniqueness.
    #[default]
    Warn,
    /// Write-time refusal plus health finding for pre-existing
    /// violations.
    Block,
}

impl ConstraintSeverity {
    /// Serde default for forms whose default tier is `block`
    /// (uniqueness: its whole point is bouncing the duplicate).
    pub fn block() -> Self {
        Self::Block
    }
}

/// One declared keep-health constraint on a type — the constraint
/// vocabulary. Declarations travel sealed with
/// the schema package and are rendered on the `memstead_schema`
/// response at BOTH verbosity levels (a hidden legality condition is a
/// defect class of its own). The `kind` tag is closed: an unknown kind
/// fails deserialization, so no declaration can load and be silently
/// ignored. Forms land vertically — a form is only declarable once the
/// engine evaluates it.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConstraintDef {
    /// Form 1 — conditional requirement: `field` (a metadata field or
    /// section key of this type) is required whenever `when_field`
    /// holds `when_value` ("`status: checked` requires `checked_by`").
    RequiresWhen {
        /// The field or section that becomes required.
        field: String,
        /// The metadata field whose value triggers the requirement.
        when_field: String,
        /// The triggering value (validated against `when_field`'s
        /// enum, when it declares one).
        when_value: String,
        #[serde(default)]
        severity: ConstraintSeverity,
    },
    /// Form 2 — uniqueness: the tuple of metadata-field values named
    /// in `fields` is unique among entities of this type within one
    /// mem. Entities missing any of the fields carry no tuple and are
    /// not compared. Defaults to `block` — the whole point of the
    /// declaration is preventing the duplicate at write time.
    Unique {
        /// The metadata fields forming the unique tuple (each must be
        /// a declared metadata field of this type).
        fields: Vec<String>,
        #[serde(default = "ConstraintSeverity::block")]
        severity: ConstraintSeverity,
    },
    /// Form 3 — enum-from-neighbour: the legal values of `field` are
    /// the bullet-list entries (`- value` lines) of the `section`
    /// section on an entity reached from this one over an outgoing edge
    /// of one of `relationships`. A set value with no backing entry in any reached
    /// neighbour's section — including the no-neighbour and
    /// missing-section cases, where nothing can back it — is a
    /// violation.
    EnumFromNeighbour {
        /// The metadata field whose values the neighbour enumerates.
        field: String,
        /// The outgoing relationships that reach the enumerating
        /// entities; a value is legal when any entity reached over any
        /// of them lists it.
        relationships: Vec<String>,
        /// The section key on the reached entity whose bullet entries
        /// are the legal values.
        section: String,
        #[serde(default)]
        severity: ConstraintSeverity,
    },
    /// Form 5 — status propagation: when `field` on an entity of this
    /// type holds `value` (the terminal value), every entity reaching
    /// it — transitively — via `relationships` edges in `direction` is
    /// tainted; tainted entities surface as health findings naming
    /// their tainting ancestor. Always warn-tier: the taint arises
    /// from the ancestor's *later* change, so it can never refuse the
    /// descendant's historical write (the loader refuses a `block`
    /// declaration on this form rather than accepting a promise the
    /// engine will not keep).
    StatusPropagation {
        /// The status metadata field on this (the tainting) type.
        field: String,
        /// The terminal value that starts the taint (validated
        /// against `field`'s enum, when it declares one).
        value: String,
        /// The relation set the taint travels along: the union
        /// subgraph, so a taint crosses rel-type boundaries. Inline
        /// list of declared names, per the bundle-wide convention.
        relationships: Vec<String>,
        /// Which direction reaches the dependents: `in` taints the
        /// entities whose edges point at the terminal entity (and their
        /// dependents, transitively); `out` the entities the terminal
        /// entity points at.
        direction: ReachDirection,
        #[serde(default)]
        severity: ConstraintSeverity,
    },
    /// Form 6 — gated transition: a write that moves the entity onto
    /// `field` holding `to_value` (it did not exist, was of a type without
    /// this form, or held another value) requires every entity related via `relationships`
    /// edges in `direction` to carry a fresh confirming check record
    /// (derived verification state `checked_ok` — the engine's checks
    /// substrate; a stale or failed check does not confirm). Generic
    /// by construction: any schema, any enum field, any relation set —
    /// no type semantics baked in. Evaluated at write time on the
    /// transition only (block refuses, warn warns): a write that leaves
    /// the entity at the value is not gated, and nothing is carried. The
    /// health `constraints` include reports it as a standing violation
    /// when a check goes stale after the transition. An
    /// empty related set satisfies the rule (universal quantification
    /// over nothing); pair with `required_outgoing` where at least one
    /// related entity must exist. On an engine without a check ledger
    /// (no workspace root) every related entity derives
    /// `never_checked`, so a declared gate refuses rather than
    /// silently passing.
    TransitionRequiresChecks {
        /// The metadata field whose value gates (must declare
        /// `enum_values`; validated by the loader).
        field: String,
        /// The gated value — landing it requires the checks.
        to_value: String,
        /// Edge names whose related entities must be checked (each
        /// validated against the relationship vocabulary).
        relationships: Vec<String>,
        /// Which side of the edges holds the entities to check: `in`,
        /// entities whose edges point at this one; `out`, entities this
        /// one points at.
        direction: ReachDirection,
        /// The least number of related entities the transition needs.
        /// Default 0: universal quantification over nothing satisfies,
        /// the sealed semantics every earlier generation carries. `1`
        /// turns the gate into "at least one related entity, and every
        /// one confirmed": the floor a graded contract needs so an
        /// entity with no related checkable entity cannot land the
        /// gated value vacuously.
        #[serde(default)]
        min_related: usize,
        /// Defaults to `block` — the declaration exists to refuse the
        /// unverified transition at write time.
        #[serde(default = "ConstraintSeverity::block")]
        severity: ConstraintSeverity,
    },
    /// Form 7 — gated transition on the entity's own check record: a
    /// write that moves the entity onto `field` holding `to_value` (it did
    /// not exist, was of a type without this form, or held another value)
    /// requires the entity ITSELF to carry a fresh confirming check record of `check_kind`
    /// (an engine kind, `verification` or `conformance`, or a foreign
    /// `x-<name>` kind the engine records verbatim), recorded under an
    /// identity that wrote none of the content it checked (every identity
    /// on a write of the entity up to the write the record names in
    /// `checked_write`; under the workspace policy `[checks] independence
    /// = "owner"`, no identity with the same part before the first `/`). The record names either the bytes the write
    /// produces, or the stored content when the write changes nothing but
    /// `field` and the engine-stamped timestamps; only in that second case
    /// is it carried to the new hash, so a later edit leaves the check
    /// behind. Fields required at the gated value are written before the
    /// check. The
    /// engine never judges what the check asserts; it requires that
    /// the act was recorded, fresh against the entity's content, by
    /// someone else. Generic by construction: any type, any enum
    /// field, any declared kind. Evaluated at write time in the shared
    /// declared-constraints pass on the transition only (block refuses,
    /// warn warns) and reported by the health `constraints` include as a
    /// standing violation when the check goes stale after it. On an
    /// engine without a check ledger the entity derives
    /// `never_checked`, so a declared gate refuses rather than passing.
    TransitionRequiresSelfCheck {
        /// The metadata field whose value gates (must declare
        /// `enum_values`; validated by the loader).
        field: String,
        /// The gated value — landing it requires the check.
        to_value: String,
        /// The check kind the record must carry: `verification`,
        /// `conformance`, or a foreign `x-<name>` kind (validated by
        /// the loader against the wire grammar).
        check_kind: String,
        /// Defaults to `block` — the declaration exists to refuse the
        /// unrecorded transition at write time.
        #[serde(default = "ConstraintSeverity::block")]
        severity: ConstraintSeverity,
    },
}

/// Required-cardinality variants. `AtLeastOne` is the only variant
/// shipped initially; `ExactlyOne` is the obvious next variant but is
/// not yet wired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RequiredCardinality {
    AtLeastOne,
}

impl std::fmt::Display for RequiredCardinality {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            RequiredCardinality::AtLeastOne => "at_least_one",
        })
    }
}

impl RequiredOutgoing {
    /// Returns `true` iff `outgoing_count` of edges across the block's
    /// `relationships` list satisfies the declared cardinality.
    pub fn admits(&self, outgoing_count: usize) -> bool {
        match self.cardinality {
            RequiredCardinality::AtLeastOne => outgoing_count >= 1,
        }
    }
}

impl TypeDefinition {
    /// Look up an edge weight by relationship name. Falls back to `_default`
    /// when the relationship is unknown; returns `1.0` only if `_default`
    /// itself is missing (the loader normally guarantees it exists).
    pub fn edge_weight(&self, rel: &str) -> f32 {
        if let Some(&w) = self.edge_weights.get(rel) {
            return w;
        }
        if let Some(&w) = self.edge_weights.get("_default") {
            return w;
        }
        1.0
    }

    pub fn section(&self, key: &str) -> Option<&SectionDef> {
        self.sections.iter().find(|s| s.key == key)
    }

    pub fn catch_all_section(&self) -> Option<&SectionDef> {
        self.sections.iter().find(|s| s.catch_all)
    }

    pub fn metadata_field(&self, key: &str) -> Option<&MetadataFieldDef> {
        self.metadata_fields.iter().find(|f| f.key == key)
    }

    /// Closest declared metadata-field key for a typo, used by the CRUD layer
    /// to build a "did you mean ..." hint when rejecting an unknown key.
    pub fn suggest_metadata_field(&self, key: &str) -> Option<String> {
        crate::schema::closest_match(key, self.metadata_fields.iter().map(|f| f.key.as_str()))
    }

    /// Closest declared section key for a typo. Used by the CRUD layer to
    /// build the `UNKNOWN_SECTION` envelope's `suggestion` field on inbound
    /// create/update writes.
    pub fn suggest_section(&self, key: &str) -> Option<String> {
        crate::schema::closest_match(key, self.sections.iter().map(|s| s.key.as_str()))
    }

    /// Required sections in declaration order.
    pub fn required_sections(&self) -> impl Iterator<Item = &SectionDef> {
        self.sections.iter().filter(|s| s.required)
    }

    /// Optional sections in declaration order.
    pub fn optional_sections(&self) -> impl Iterator<Item = &SectionDef> {
        self.sections.iter().filter(|s| !s.required)
    }

    /// System message as a string — empty if unset.
    pub fn system_message_str(&self) -> &str {
        self.system_message.as_deref().unwrap_or("")
    }
}

/// One canonical exemplar entity for a type — a complete entity in the
/// mem markdown shape: title, metadata overrides, section bodies, and
/// relationship entries with placeholder targets. Engine-validated at
/// schema install/seal through the real create path, so it can never
/// teach a shape the validator would refuse.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Exemplar {
    /// The exemplar entity's title (drives the id slug exactly as a
    /// real create would).
    pub title: String,
    /// Metadata overrides, keyed by declared field key — validated
    /// like a real create's metadata (enums included). Engine-stamped
    /// fields (`created_date`, …) are omitted; the engine fills them.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub metadata: IndexMap<String, String>,
    /// Section bodies keyed by section key. Required sections must all
    /// be present — the validator enforces it like any create.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub sections: IndexMap<String, String>,
    /// Relationship entries with PLACEHOLDER targets: each `target` is
    /// a bare slug (no `mem--` prefix — an exemplar lives outside any
    /// mem); validation checks rel-type legality and shape, never
    /// target existence.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<ExemplarRelation>,
}

/// One relationship entry on an [`Exemplar`].
///
/// Authored in the mutation vocabulary (`target:` / `rel_type:`) so the
/// exemplar an agent reads is byte-for-byte the shape `memstead_create`
/// accepts. The retired authoring spelling (`to:` / `type:`) is
/// captured into the `legacy_*` sentinels for the loader's legality
/// gate: authoring contexts refuse it with a rename pointer, sealed
/// content (built-ins, installed refs) is translated so shipped
/// versions keep loading — install-time strict, sealed-tolerant.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExemplarRelation {
    /// Placeholder target: a bare slug, scoped to the exemplar's own
    /// (virtual) mem at validation time. `Option` only for the sealed
    /// translate path — the loader guarantees `Some` on every loaded
    /// schema.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Relationship type (UPPER_SNAKE_CASE; validated against the
    /// schema's declared vocabulary). `Option` only for the sealed
    /// translate path — the loader guarantees `Some` on every loaded
    /// schema.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rel_type: Option<String>,
    /// Retired spelling of `target:` — loader-gate sentinel, never
    /// populated on a loaded schema.
    #[serde(default, rename = "to", skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub legacy_to: Option<String>,
    /// Retired spelling of `rel_type:` — loader-gate sentinel, never
    /// populated on a loaded schema.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub legacy_type: Option<String>,
    /// Optional per-edge description — validated against the
    /// rel-type's `per_edge_description` posture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl ExemplarRelation {
    /// The resolved placeholder target. Loader-guaranteed present on
    /// any loaded schema; empty string only on a hand-built value that
    /// bypassed the loader.
    pub fn target_slug(&self) -> &str {
        self.target.as_deref().unwrap_or_default()
    }

    /// The resolved rel-type name. Loader-guaranteed present on any
    /// loaded schema.
    pub fn rel_type_name(&self) -> &str {
        self.rel_type.as_deref().unwrap_or_default()
    }
}

/// Derive the storage key a `## Heading` line resolves to.
///
/// The single owner of the heading→key mapping: the entity parser uses it
/// to place parsed section content, and the schema loader's round-trip
/// check uses it to refuse schemas whose declared headings could never
/// find their way back to their declared keys. A second copy of this
/// logic is how silent section forks return — both sides must call this
/// function.
///
/// The mapping is deliberately narrow: lowercase the heading, replace
/// spaces with underscores. Anything looser (slugging punctuation,
/// folding diacritics) would let two distinct declared sections collide
/// on one key, trading a visible refusal for an invisible content merge.
pub fn derive_section_key(heading: &str) -> String {
    heading.to_lowercase().replace(' ', "_")
}

/// A section within an entity (e.g. "Claim", "Evidence").
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SectionDef {
    pub key: String,
    pub heading: String,
    /// Whether an entity must carry this section — **absence means
    /// optional**, the same rule metadata fields follow. `required:
    /// true` refuses a create without the section
    /// (`MISSING_REQUIRED_SECTION`).
    #[serde(default)]
    pub required: bool,
    /// Whether this section is **load-bearing** for the entity's claim:
    /// the part of the entity a dependent conclusion rests on, as
    /// opposed to notes, context, or bookkeeping. Consumed by the
    /// `entity-load-bearing` preparation (`memstead-base::preparation`):
    /// an entity-grain anchor's prepared form is the stable
    /// serialization of the type's load-bearing sections, so a notes-only
    /// edit never breaks a dependent's prepared hash while a load-bearing
    /// edit always does. **Absence means undeclared**: when NO section of
    /// a type declares this flag, the type's required sections are its
    /// load-bearing set (and a type with no required sections falls back
    /// to every section). Declaring `load_bearing: false` on a required
    /// section is legal and excludes it once any section of the type
    /// declares the flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_bearing: Option<bool>,
    pub search_weight: f32,
    #[serde(default)]
    pub catch_all: bool,
    #[serde(default)]
    pub write_rules: Vec<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Declared markdown shape (section-format vocabulary):
    /// a flat content expression over the mdast block vocabulary —
    /// see [`crate::content_expr::ContentExpr`]. Absent = free-form,
    /// exactly the pre-declaration behavior. Validated and compiled
    /// at schema load ([`SectionDef::compiled_content`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// Regex applied to the repeating unit of the declared `content`
    /// (list items with lazy continuation joined; paragraph source
    /// lines). Implicitly anchored `^…$`; named capture groups name
    /// the parts in refusal payloads. Legal only when `content`
    /// contains exactly one of `list` / `paragraph`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_pattern: Option<String>,
    /// Table contract — only legal when `content` contains `table`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<TableFormat>,
    /// One conforming snippet, echoed verbatim in every format
    /// refusal — for an agent, a conforming example outperforms any
    /// grammar string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<String>,
    /// Severity of format violations (the uniform severity model).
    /// Default `block`: a shape violation is deterministic and
    /// one-round-trip repairable (the enum-value analogy) — `warn`
    /// stays available per section.
    #[serde(
        default = "ConstraintSeverity::block",
        skip_serializing_if = "severity_is_block"
    )]
    pub format_severity: ConstraintSeverity,
    /// The compiled `content` expression — populated by the loader
    /// (parse once, match per write). Skipped in serialization so the
    /// on-disk form round-trips. `None` when no format is declared OR
    /// the declaration is defective (see `format_problems`).
    #[serde(skip)]
    pub compiled_content: Option<crate::content_expr::ContentExpr>,
    /// Problems the loader found in this section's format declaration.
    /// Same posture as the reserved-metadata-key check: install and
    /// strict validation refuse on these
    /// ([`crate::loader::check_section_formats`]); boot and
    /// sealed-schema loads do NOT — a sealed schema carrying a bad
    /// declaration keeps loading (refusing at boot would brick the
    /// workspace) and the defect surfaces as a health finding. A
    /// defective declaration is never enforced (`compiled_content`
    /// stays `None`).
    #[serde(skip)]
    pub format_problems: Vec<String>,
}

fn severity_is_block(s: &ConstraintSeverity) -> bool {
    *s == ConstraintSeverity::Block
}

/// The table contract of a format-declared section: `columns` pins
/// header names and order; `column_patterns` maps column name → regex
/// per cell (implicitly anchored). Column-count enforcement is ours by
/// decision — GFM silently pads/truncates short or long rows, so a
/// row with the wrong cell count is *our* refusal, not the parser's.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TableFormat {
    pub columns: Vec<String>,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub column_patterns: IndexMap<String, String>,
}

/// A type's declared **resolution condition**: the section in which an open entity states
/// what would resolve it, and the check kind under which that condition
/// counts as checked. With it the `open_questions` health axis answers
/// two questions without reading prose: which open entities have no
/// condition written (`resolution_missing`), and which have one nobody
/// has checked (`resolution_unchecked`, from the check ledger). The
/// declaration is a reading, not a rule: the write path refuses nothing
/// new, the section's own `required` flag stays the author's choice, and
/// the engine never judges whether a condition is well-formed. Validated
/// at schema load: `condition_section` must name a declared section;
/// `status_field` (optional) an enum-typed metadata field with every
/// `open_values` entry in its enum, and without it every entity of the
/// type counts as open; `check_kind` (optional, default `verification`)
/// an engine kind or a well-formed `x-` kind.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolutionAxis {
    /// The section where an open entity states what would resolve it.
    pub condition_section: String,
    /// Enum-typed metadata field whose value says whether the entity is
    /// still open; absent means every entity of the type is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_field: Option<String>,
    /// The `status_field` values under which the entity is open.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open_values: Vec<String>,
    /// The check kind that counts as having checked the condition:
    /// `verification` (default), `conformance`, or an `x-<name>` kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_kind: Option<String>,
}

/// A type's declared **burial policy**: whether an entity of this type
/// may be buried while entities in writable mems still cite it. Burial is
/// what a delete does on a mem whose storage keeps history; on a storage
/// that holds one state a delete is final, and the referrer guard stands
/// there whatever this declares.
///
/// `cited` takes one of three values. `refuse` is the default and the
/// behaviour of a schema that declares nothing: the delete refuses
/// `HAS_INCOMING_REFS` until the citations are cut. `allow` buries the
/// cited entity; the citing entities are not rewritten and their edges
/// resolve to the buried entity. `check` buries it only when the entity
/// carries a fresh confirming check of `check_kind` on its current
/// content, recorded by an identity that wrote none of it: the standing
/// the self-check transition gate reads. An uncited entity is buried
/// freely under every value.
///
/// Validated at schema load ([`crate::loader`]): `cited` one of the
/// three, `check_kind` present exactly under `check` and an engine kind
/// or a well-formed `x-` kind. `cited` is kept as written so the loader
/// can refuse a value outside the three by name, with the allowed set.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BurialPolicy {
    /// `refuse` | `allow` | `check`.
    #[serde(deserialize_with = "cited_as_written")]
    pub cited: String,
    /// Set by the reader when a value stood on the `burial` key itself
    /// (`burial: allow`) where the block with `cited` belongs: the
    /// loader refuses it by name. Never written, never part of the
    /// declaration.
    #[serde(skip)]
    #[schemars(skip)]
    pub written_on_the_key: bool,
    /// The check kind `cited: check` reads: `verification`,
    /// `conformance`, or an `x-<name>` kind. Required under `check`,
    /// refused under the other two values.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "kind_as_written"
    )]
    pub check_kind: Option<String>,
}

/// Read the `burial` key: nothing for an empty value, the block as
/// declared, and for a value written on the key itself (a scalar, a
/// list) that value as text, marked, so the loader refuses it by name
/// with the allowed values instead of the parser naming a type.
fn burial_as_written<'de, D>(deserializer: D) -> Result<Option<BurialPolicy>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match serde_yaml_ng::Value::deserialize(deserializer)? {
        serde_yaml_ng::Value::Null => Ok(None),
        serde_yaml_ng::Value::Mapping(mut block) => {
            // A block without `cited` reads as an empty value, which
            // the loader refuses with the allowed set.
            let cited = serde_yaml_ng::Value::String("cited".to_string());
            if !block.contains_key(&cited) {
                block.insert(cited, serde_yaml_ng::Value::String(String::new()));
            }
            serde_yaml_ng::from_value(serde_yaml_ng::Value::Mapping(block))
                .map(Some)
                .map_err(serde::de::Error::custom)
        }
        other => Ok(Some(BurialPolicy {
            cited: match other {
                serde_yaml_ng::Value::String(text) => text,
                other => serde_yaml_ng::to_string(&other)
                    .unwrap_or_default()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            },
            check_kind: None,
            written_on_the_key: true,
        })),
    }
}

/// Take whatever stands under `check_kind` as text, as
/// [`cited_as_written`] does for `cited`: nothing for an empty value, a
/// scalar as written, a list or a map in its YAML form on one line, so
/// the loader refuses a malformed kind by name.
fn kind_as_written<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(match serde_yaml_ng::Value::deserialize(deserializer)? {
        serde_yaml_ng::Value::Null => None,
        serde_yaml_ng::Value::String(text) => Some(text),
        other => Some(
            serde_yaml_ng::to_string(&other)
                .unwrap_or_default()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        ),
    })
}

/// Take whatever stands under `cited` as text: a scalar as written, a
/// list or a map in its YAML form on one line. The loader then refuses
/// anything outside the three values by name and with the allowed set,
/// where a type error from the parser would name neither.
fn cited_as_written<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(match serde_yaml_ng::Value::deserialize(deserializer)? {
        serde_yaml_ng::Value::String(text) => text,
        other => serde_yaml_ng::to_string(&other)
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
    })
}

/// The three values of [`BurialPolicy::cited`].
pub const CITED_BURIAL_VALUES: [&str; 3] = ["refuse", "allow", "check"];

/// What a type says about burying a cited entity, as the engine reads
/// it ([`TypeDefinition::cited_burial`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CitedBurial<'a> {
    /// The delete of a cited entity refuses (the default).
    Refuse,
    /// The delete of a cited entity buries it.
    Allow,
    /// It buries only on a fresh independent confirming check of this
    /// kind.
    Check(&'a str),
}

impl TypeDefinition {
    /// What this type declares for the burial of a cited entity. A type
    /// without a declaration refuses; so does a declaration the loader
    /// would not have let through (a value outside the three, `check`
    /// without a kind), which no loaded schema carries.
    pub fn cited_burial(&self) -> CitedBurial<'_> {
        match self.burial.as_ref() {
            Some(policy) => match (policy.cited.as_str(), policy.check_kind.as_deref()) {
                ("allow", _) => CitedBurial::Allow,
                ("check", Some(kind)) => CitedBurial::Check(kind),
                _ => CitedBurial::Refuse,
            },
            None => CitedBurial::Refuse,
        }
    }
}

/// A type's declared **due axis**: which
/// of its fields carry deadline semantics, so the engine's due-brief
/// (`memstead due`) can render "what is due next" without knowing any
/// domain vocabulary. The due date comes from exactly one of
/// `date_field` (a date-typed metadata field of the type, or an
/// engine-stamped timestamp) and `check_kind` (the act of the newest
/// confirming check of that kind). Validated at schema load:
/// `status_field` an enum-typed field, every `open_values` entry a
/// member of that enum, and `lead_section` (optional, rendered as "what
/// must happen first") a declared section key. The axis is a reading:
/// it never enforces anything (constraints own enforcement) and the
/// engine never advances a date (the agent loop is the runtime).
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DueAxis {
    /// The metadata field the due date is read from: a `date`-typed
    /// field of the type, or one of the engine-stamped timestamps every
    /// entity carries (`created_date`, `last_modified`; the date part is read)
    /// — so a deadline can be "N days after the last change" without an
    /// author writing a date. Exactly one of `date_field` and
    /// `check_kind` is declared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_field: Option<String>,
    /// The check kind whose newest record dates the entity: an engine
    /// kind (`verification`, `conformance`) or an `x-<name>` kind. When
    /// that record confirms (ok, fresh against the current content,
    /// independent, in a checking role), the due date is the UTC date of
    /// its act plus `offset_days`; otherwise the entity is due now and
    /// the brief names the standing instead of a date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_kind: Option<String>,
    /// Days added to the base date to reach the due date (default 0). An
    /// archive window, a review interval, a grace period: the date the
    /// field holds (or the check was made) plus this offset is when the
    /// entity is due.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub offset_days: u32,
    /// Enum-typed metadata field holding the lifecycle status.
    pub status_field: String,
    /// The `status_field` values under which the entity counts as
    /// still open (due-relevant). Every entry must be declared in the
    /// field's `enum_values`.
    pub open_values: Vec<String>,
    /// Optional section key whose content renders with each entry as
    /// "what must happen first".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_section: Option<String>,
    /// Optional gate: the entity is not due while any related entity is
    /// still open (see [`DueGate`]) — a container whose members are not
    /// yet closed, a milestone whose review waits for its tasks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unless_open_via: Option<DueGate>,
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

/// The roster gate of a [`DueAxis`]: which related entities must all be
/// closed before the entity counts as due. Validated at schema load:
/// `relationships` non-empty and declared in the schema's vocabulary,
/// `open_values` non-empty. The neighbour's `status_field` is read on the
/// neighbour as authored; a neighbour without that field never blocks.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DueGate {
    /// The relationships walked from the entity to its members.
    pub relationships: Vec<String>,
    /// `in` walks edges pointing at the entity (its members point at
    /// it, as plans PART_OF a bundle), `out` edges pointing away.
    pub direction: ReachDirection,
    /// The neighbour's status field.
    pub status_field: String,
    /// The neighbour's status values under which it is still open, and
    /// therefore blocks the entity from being due.
    pub open_values: Vec<String>,
}

/// A metadata (frontmatter) field.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MetadataFieldDef {
    pub key: String,
    pub description: String,
    pub field_type: FieldType,
    #[serde(default)]
    pub default_value: Option<String>,
    #[serde(default)]
    pub enum_values: Option<Vec<String>>,
    /// Whether an entity must carry this field — **absence means
    /// optional**, the same rule sections follow. `required: true`
    /// refuses a create that leaves the field unset
    /// (`REQUIRED_FIELD_UNSET`); a required field with a
    /// `default_value` (or an `init_timestamp`) is auto-filled and
    /// therefore never refused — required-with-default means "always
    /// present", not "caller must type it". Replaces the retired
    /// `optional:` key (opposite polarity): sealed schemas carrying
    /// `optional` keep loading with inverted-but-equivalent
    /// semantics; authoring refuses it naming this key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
    /// The retired `optional:` key, captured raw so sealed content
    /// keeps loading (inverted) while authoring refuses it. Never
    /// serialized, never part of the authoring language.
    #[serde(default, rename = "optional", skip_serializing)]
    #[schemars(skip)]
    pub legacy_optional: Option<bool>,
    /// Resolved requiredness — computed at load from `required`,
    /// the retired `optional`, and the package's format generation
    /// (an unmarked sealed package reads absence as required, the
    /// legacy meaning; everything else reads absence as optional).
    /// Read via [`Self::is_required`]; never parsed from YAML.
    #[serde(skip)]
    #[schemars(skip)]
    pub required_resolved: bool,
    #[serde(default)]
    pub init_timestamp: bool,
    #[serde(default)]
    pub auto_timestamp: bool,
    #[serde(default)]
    pub serialization: Serialization,
    #[serde(default)]
    pub filterable: Filterable,
    /// A regular expression every written value must match in full
    /// (the engine anchors it at both ends). For a `csv_array` field
    /// each member is matched on its own, so a list of shaped entries
    /// (`name=constant`, `YYYY-Qn`, a ticket key) refuses one malformed
    /// member naming it (`INVALID_FIELD_VALUE`, the pattern quoted as
    /// the expected format). The loader refuses a pattern that does not
    /// compile at install. Absent means any string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_pattern: Option<String>,
}

impl MetadataFieldDef {
    /// Whether an entity must carry this field, after the load-time
    /// polarity resolution. The single read every validator and
    /// projection uses — `required`/`legacy_optional` are raw parse
    /// captures, not behaviour.
    pub fn is_required(&self) -> bool {
        self.required_resolved
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FieldType {
    String,
    Number,
    Date,
    Boolean,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum Serialization {
    #[default]
    Default,
    CsvArray,
    OmitWhenFalsy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum Filterable {
    #[default]
    None,
    Equality,
    Range,
}

impl Filterable {
    /// Agent-facing wire token for this posture, or `None` when the field
    /// is not filterable. Single source of truth for the string both MCP
    /// schema projections (`memstead_schema`) emit so an agent reads a field's
    /// `filters` / `range_filters` eligibility straight from the schema
    /// body instead of trial-and-error against filter warnings.
    pub fn as_wire_str(self) -> Option<&'static str> {
        match self {
            Filterable::None => None,
            Filterable::Equality => Some("equality"),
            Filterable::Range => Some("range"),
        }
    }
}

/// The engine's own check kinds on the wire — the closed half of the
/// check-kind vocabulary. The other half is the foreign form
/// `x-<name>`, recorded verbatim and never interpreted.
pub const ENGINE_CHECK_KINDS: &[&str] = &["verification", "conformance"];

/// Prefix of a caller-declared check kind the engine records verbatim
/// and never interprets: `x-<name>`, `name` lowercase letters, digits
/// and hyphens, not starting or ending with a hyphen.
pub const FOREIGN_CHECK_KIND_PREFIX: &str = "x-";

/// Whether a wire check kind is well-formed: an engine kind, or a
/// foreign `x-<name>` kind under the grammar above. ONE definition,
/// shared by the schema loader (a `transition_requires_self_check`
/// declaration naming a malformed kind refuses at load) and the
/// engine's check surface (a malformed kind refuses at record time),
/// so a declaration can never name a kind no check could carry.
pub fn check_kind_wire_is_well_formed(kind: &str) -> bool {
    if ENGINE_CHECK_KINDS.contains(&kind) {
        return true;
    }
    let Some(name) = kind.strip_prefix(FOREIGN_CHECK_KIND_PREFIX) else {
        return false;
    };
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}
