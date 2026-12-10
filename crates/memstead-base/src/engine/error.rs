//! Engine error envelopes.
//!
//! `EngineError` lifts the typed payloads every consumer pattern-matches
//! on (`BackendError` via `#[from]`, `ValidationError` from the runtime
//! validator, `SlugError` from the slug helper, `ParseError` from the
//! markdown parser). `BootError` is the smaller envelope produced by
//! `Engine::from_workspace_root` and its full counterpart — the failure
//! modes specific to layout detection, workspace-store load, per-mount
//! backend instantiation, and engine construction.

use std::fmt;
use std::path::PathBuf;

use crate::backend::BackendError;
use crate::entity::EntityId;
use crate::entity::id::SlugError;
use crate::entity::parser::ParseError;
use crate::runtime_validator::{MissingRequiredField, ValidationError};

/// Maximum items rendered inline before truncation kicks in. Picked to
/// keep the typical fanout (1–25 items) on one terminal line while
/// still bounding pathological cases (200+ referrers on a hub entity)
/// to a constant prefix plus a count.
pub const INLINE_LIST_CAP: usize = 3;

/// Every payload key an update recognises as mutation content, in one place.
///
/// WHY a constant: four surfaces hand-copied this list and all four disagreed.
/// The `EMPTY_UPDATE` message named seven keys, its own `details` payload
/// named six (dropping `relations_unset`), the CLI's copy named six, and the
/// MCP copies named eight after one of them was corrected. An agent recovering
/// from the refusal was told, on the CLI, that `anchors` is not a recognised
/// mutation key: false, and false about exactly the flow anchors exist for.
/// The refusal now reads its own list, and so does every surface that repeats
/// it.
pub const RECOGNISED_MUTATION_KEYS: &[&str] = &[
    "sections",
    "append_sections",
    "patch_sections",
    "metadata",
    "metadata_unset",
    "declare_relations",
    "relations_unset",
    "anchors",
    "anchors_unset",
];

/// One blocked-direction summary entry for
/// [`EngineError::RenameBlockedByCrossMemPolicy`]. Pairs the
/// referrer's mem with the renaming entity's mem (the edge's
/// actual `referrer → renamed` direction post-rewrite) and the count
/// of distinct referrers in that mem that would emit the blocked
/// rewrite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockedReferrer {
    /// Referrer's mem — `from_mem` in the propagated edge's
    /// actual direction.
    pub from_mem: String,
    /// Renaming entity's mem — `to_mem` in the propagated edge's
    /// actual direction. Always the same value across every
    /// `blocked_referrers` entry of a single rename refusal.
    pub to_mem: String,
    /// Distinct referrers in `from_mem` that would emit the
    /// blocked rewrite.
    pub count: usize,
}

impl fmt::Display for BlockedReferrer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} → {} ({} referrer{})",
            self.from_mem,
            self.to_mem,
            self.count,
            if self.count == 1 { "" } else { "s" }
        )
    }
}

fn format_blocked_referrers(items: &[BlockedReferrer]) -> String {
    format_inline_list_overflow(items, "blocked_referrers")
}

/// Occupant rendering for [`EngineError::AlreadyExists`]: a real
/// entity renders its quoted title; a stub renders as "a stub" (with
/// its title when it has one — a titleless stub must never render as
/// an empty title).
/// The prose for [`EngineError::ProcessMemNotEligible`]: which of the
/// three eligibility conditions the named mem failed, and what would pass.
fn process_mem_not_eligible_message(
    mem: &str,
    process_mem: &str,
    reason: &str,
    schema: &Option<String>,
) -> String {
    let why = match reason {
        "self_pairing" => "a mem cannot be its own process mem".to_string(),
        "not_mounted" => "no mounted mem carries that name".to_string(),
        _ => format!(
            "it is pinned to `{}`, and a process mem must be pinned to an `{}@*` schema",
            schema.as_deref().unwrap_or("<no schema>"),
            crate::binding_run::PROCESS_MEM_SCHEMA_NAME
        ),
    };
    format!(
        "process mem '{process_mem}' is not eligible for mem '{mem}': {why}. Declare a mounted \
         `{}@*` mem, or clear the declaration to pair by the binding-name convention",
        crate::binding_run::PROCESS_MEM_SCHEMA_NAME
    )
}

fn render_occupant(existing_title: &str, existing_is_stub: bool) -> String {
    match (existing_is_stub, existing_title.is_empty()) {
        (true, true) => "a stub".to_string(),
        (true, false) => format!("a stub titled '{existing_title}'"),
        (false, _) => format!("'{existing_title}'"),
    }
}

/// Render a structured-list payload onto the text-mirror message. The
/// first [`INLINE_LIST_CAP`] items appear inline, comma-separated; when
/// the list is longer, the suffix " +N more — see details.<field>"
/// points the agent at the structured channel's typed list under
/// `field`. Empty input renders as an empty string. The function is
/// generic over any [`fmt::Display`] item — wrap structs in a small
/// `Display` newtype if their default rendering is too verbose for the
/// text channel.
pub fn format_inline_list_overflow<T: fmt::Display>(items: &[T], field: &str) -> String {
    if items.is_empty() {
        return String::new();
    }
    let head: Vec<String> = items
        .iter()
        .take(INLINE_LIST_CAP)
        .map(|i| i.to_string())
        .collect();
    let inline = head.join(", ");
    if items.len() > INLINE_LIST_CAP {
        let extra = items.len() - INLINE_LIST_CAP;
        format!("{inline} +{extra} more — see details.{field}")
    } else {
        inline
    }
}

/// One resolution-source line on [`EngineError::SchemaNotFound`]'s
/// `details.sources` payload.
///
/// The schema registry consults sources in a fixed order — local
/// storage (the mem's own storage backend), built-in (compiled into
/// the engine binary), remote (a registry, reserved) — and records
/// what each held for the pinned *name* so an agent or operator can
/// tell *where* a pin failed: missing from local authoring, absent
/// from the shipped catalogue, or past the not-yet-wired remote. The
/// `local_storage`/`builtin` lines report a wrong-version partial
/// match (right name, wrong version) through `pinned_version_match`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SchemaSourceDiagnostic {
    /// Stable source label: `"local_storage"`, `"builtin"`, or
    /// `"remote"`. Agents may branch on it.
    pub source: &'static str,
    /// Versions of the pinned *name* this source held, ascending.
    /// Empty when the source carried nothing for that name — or was
    /// not enumerated (today only `remote`, see `status`).
    pub versions_found: Vec<String>,
    /// `true` when the pinned exact version is among `versions_found`.
    /// Always `false` across every source on a genuine not-found (the
    /// fixed resolution order means a match on any source would have
    /// resolved); a lone `true` here signals right-name/wrong-version.
    pub pinned_version_match: bool,
    /// Non-enumerable status for sources that do not list versions —
    /// today only `remote`, which reports `"not_configured"`. `None`
    /// for the enumerable `local_storage`/`builtin` sources.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<&'static str>,
    /// Versions of the pinned *name* this source holds as packages
    /// that fail to load, ascending. They are present and serve no
    /// pin; listed apart from `versions_found`, which names what a
    /// repin can take. Absent from the wire when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub versions_failed_to_load: Vec<String>,
}

impl SchemaSourceDiagnostic {
    /// Build the fixed-order source diagnostics for a failed pin.
    ///
    /// `consulted` is the resolution set the call site actually
    /// searched: at boot it is the workspace-authored schemas layered
    /// over the built-ins; at the create/migration sites it is the
    /// set that path consulted (built-in alone, or workspace + built-in
    /// for the migration resolver). The `builtin` line is recomputed
    /// from the static catalogue so it is honest regardless of what the
    /// caller passed; anything in `consulted` the built-in set does not
    /// carry is attributed to `local_storage`. `remote` is always the
    /// reserved `not_configured` slot.
    pub fn for_failed_pin(
        name: &str,
        requested: &semver::Version,
        consulted: &[std::sync::Arc<memstead_schema::Schema>],
    ) -> Vec<Self> {
        use std::collections::BTreeSet;
        let builtin: BTreeSet<semver::Version> = memstead_schema::builtins::load_builtin_schemas()
            .map(|set| {
                set.iter()
                    .filter(|s| s.manifest.name == name)
                    .map(|s| s.version.clone())
                    .collect()
            })
            .unwrap_or_default();
        let local: BTreeSet<semver::Version> = consulted
            .iter()
            .filter(|s| s.manifest.name == name)
            .map(|s| s.version.clone())
            .filter(|v| !builtin.contains(v))
            .collect();
        let to_strings =
            |set: &BTreeSet<semver::Version>| set.iter().map(|v| v.to_string()).collect::<Vec<_>>();
        vec![
            Self {
                source: "local_storage",
                pinned_version_match: local.contains(requested),
                versions_found: to_strings(&local),
                status: None,
                versions_failed_to_load: Vec::new(),
            },
            Self {
                source: "builtin",
                pinned_version_match: builtin.contains(requested),
                versions_found: to_strings(&builtin),
                status: None,
                versions_failed_to_load: Vec::new(),
            },
            Self {
                source: "remote",
                versions_found: Vec::new(),
                pinned_version_match: false,
                status: Some("not_configured"),
                versions_failed_to_load: Vec::new(),
            },
        ]
    }
}

/// One mem's part of an operation over several mems, as a partial
/// failure reports it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PartialMem {
    pub mem: String,
    /// The operation's commit to this mem is in storage.
    pub landed: bool,
    /// Why this mem's part failed; set on the mem that failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub items: Vec<PartialItem>,
}

/// One entity an operation over several mems writes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PartialItem {
    /// The entity's id as storage has it now.
    pub id: String,
    pub landed: bool,
    /// The entity's content hash now; `None` when it does not exist.
    pub current_hash: Option<String>,
}

/// Errors surfaced by [`Engine`].
///
/// `Backend` lifts [`BackendError`] verbatim through a `#[from]`
/// conversion so the engine layer's error envelope preserves the
/// backend's typed `Sealed` / `HashMismatch` payloads. The MCP layer
/// branches on the discriminant when mapping into the typed `code`
/// field of its error envelope.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// `Engine::from_mounts` received two mounts naming the same
    /// mem. Configuration error: the persistence adapter or
    /// caller produced a malformed mount list.
    #[error("duplicate mem in mount list: {0}")]
    DuplicateMem(String),
    /// No mount in this engine names the requested mem. Surfaced
    /// before reaching any backend so callers can distinguish
    /// "wrong mem name" from "backend failure".
    #[error("unknown mem: {name}")]
    UnknownMem {
        name: String,
        /// The mems mounted when it was raised: the recovery set.
        known_mems: Vec<String>,
        /// The writable ones among them, for a call that writes.
        writable_mems: Vec<String>,
    },
    /// The mem left the mount roster during this engine's lifetime (it
    /// was unregistered or deleted by another process and the roster
    /// reconciliation unmounted it). Cached ids and hashes for it are
    /// void; `memstead_health` lists what is mounted now. Typed code
    /// `MEM_UNMOUNTED`.
    #[error(
        "mem `{mem}` was unmounted: it left the mount roster since this engine booted, so \
         nothing of it is served any more — drop cached ids and hashes for it and re-read \
         the roster (memstead_health)"
    )]
    MemUnmounted { mem: String },
    /// The mem exists in the workspace but failed its mem-level boot
    /// step and is quarantined — it serves nothing until repaired
    /// (degrade, never disappear; quarantine is not tolerance).
    /// `reason_message` is the underlying typed failure verbatim, its
    /// final clause the repair command; after the repair,
    /// `memstead_reload` re-attaches the mem without a restart.
    #[error(
        "mem '{mem}' is quarantined — it is out of service and serves nothing until \
         repaired: [{reason_code}] {reason_message}. After repairing, run memstead_reload \
         (or `memstead reload`) to bring it back into service; to take it off the roster \
         instead, run `memstead mem unregister {mem}`."
    )]
    MemQuarantined {
        mem: String,
        reason_code: String,
        reason_message: String,
    },
    /// Mutation rejected because the mount declares
    /// [`MountCapability::ReadOnly`]. Surfaced before reaching the
    /// backend so the typed `Sealed` payload from the archive
    /// backend never triggers — capability gating runs first.
    #[error("mem {0} is mounted read-only; mutations rejected")]
    ReadOnlyMount(String),
    /// A check refused because the mount the mem is served through is
    /// not granted checking: its roster row says `check: false`. The
    /// mount may still be writable; recording a check needs a mount
    /// whose row grants `check` (`memstead mem mount --check`). Nothing
    /// is recorded.
    #[error(
        "mem {0} is not granted checking through this mount; no check recorded \
         (a mount granted `check` records checks)"
    )]
    CheckNotGranted(String),
    /// A check could not be persisted — either the engine has no
    /// workspace root (in-memory engines have no durable check
    /// store) or the ledger append failed. A check the caller
    /// believes recorded but was not is worse than a refusal, so
    /// recording is never best-effort.
    #[error("check not recorded: {reason}")]
    CheckNotRecorded { reason: String },
    /// Entity type is not declared in the pinned schema for this
    /// mem. Carries the declared types (sorted) and a fuzzy
    /// suggestion so the agent can recover without re-reading the
    /// schema. `schema_ref` is the pinned `<name>@<version>`.
    #[error(
        "unknown entity type '{name}' in schema '{schema_ref}'. Declared types: [{}]{}",
        declared.join(", "),
        suggestion.as_deref().map(|s| format!(". Did you mean '{s}'?")).unwrap_or_default()
    )]
    UnknownType {
        name: String,
        schema_ref: String,
        declared: Vec<String>,
        suggestion: Option<String>,
    },
    /// Title slug is empty / invalid.
    #[error("title is invalid: {0}")]
    InvalidTitle(#[from] SlugError),
    /// Create attempted against an id already present in the store.
    /// Names the occupant's title — distinct titles can derive the
    /// same slug, so the id alone does not tell the caller which
    /// entity holds it. `existing_is_stub` marks a stub occupant
    /// (reachable via rename; the create path adopts stubs instead
    /// of refusing).
    #[error(
        "entity already exists: {id} — occupied by {}",
        render_occupant(existing_title, *existing_is_stub)
    )]
    AlreadyExists {
        id: String,
        existing_title: String,
        existing_is_stub: bool,
    },
    /// Write refused: the entity as written would violate a
    /// block-tier declared constraint of its type (`severity: block`
    /// in the schema's `constraints`). Warn-tier violations warn
    /// instead (`WarningHint::ConstraintUnsatisfied`) — same
    /// evaluation, tier decided by the declaration. `violations`
    /// restates each violated declaration so the caller can repair
    /// without re-fetching the schema.
    #[error(
        "write refused: {entity_id} ({entity_type}) violates {n} block-tier declared constraint(s) — first: {first}",
        n = violations.len(),
        first = violations.first().map(|v| v.describe()).unwrap_or_default(),
    )]
    ConstraintUnsatisfied {
        entity_type: String,
        entity_id: String,
        violations: Vec<crate::ops::health::UnsatisfiedConstraint>,
    },
    /// Write refused: a section body violates its schema-declared
    /// markdown format (`content` / `item_pattern` / `table` on the
    /// section, `format_severity: block`). The code and recovery
    /// payload come from the violation itself
    /// (`SECTION_CONTENT_MISMATCH` / `SECTION_ITEM_PATTERN_MISMATCH`
    /// / `INVALID_TABLE_COLUMNS`, or `SECTION_CONTENT_INVALID` for a
    /// reserved setext heading); the payload echoes the declared
    /// `example` where one exists — for an agent, a conforming
    /// example outperforms any grammar string.
    #[error("write refused: {entity_id} ({entity_type}) — {}", violation.describe())]
    SectionFormatRefused {
        entity_type: String,
        entity_id: String,
        violation: crate::section_format::SectionFormatViolation,
    },
    /// Write refused: the entity's final edge set leaves a
    /// block-tier `required_outgoing` block unsatisfied
    /// (`severity: block` on the block). The default warn tier keeps
    /// the long-standing warning behavior; this refusal exists only
    /// where a schema explicitly promoted the block. Shares the
    /// `MISSING_REQUIRED_OUTGOING` code and `missing` payload shape
    /// with the warning — one condition, one vocabulary, tier decided
    /// by the declaration.
    #[error(
        "write refused: {entity_id} ({entity_type}) leaves {n} block-tier `required_outgoing` block(s) unsatisfied",
        n = missing.len(),
    )]
    RequiredOutgoingUnsatisfied {
        entity_type: String,
        entity_id: String,
        missing: Vec<crate::ops::MissingRequiredOutgoingBlock>,
    },
    /// A retype refused: every problem the target type has with the
    /// entity's sections, metadata, edges, and block-tier constraints,
    /// reported together (the report-all contract), with the target's
    /// declared sections, its catch-all, and a proposed `section_map`
    /// as the recovery payload. The wire code is the one shared code
    /// when every problem carries the same one (`UNKNOWN_SECTION`,
    /// `INVALID_REL_SHAPE`, …) and `RETYPE_REFUSED` when they mix.
    #[error(
        "retype of {id} from '{from_type}' to '{to_type}' refused: {} problem(s) — {}",
        problems.len(),
        problems.iter().map(|p| p.message()).collect::<Vec<_>>().join("; ")
    )]
    RetypeRefused {
        id: String,
        from_type: String,
        to_type: String,
        problems: Vec<crate::engine::outcomes::RetypeProblem>,
        target_sections: Vec<String>,
        target_catch_all: Option<String>,
        proposed_section_map: std::collections::BTreeMap<String, String>,
    },
    /// The entity already has the requested type.
    #[error("retype of {id} is a no-op: it already has type '{entity_type}'")]
    RetypeNoOp { id: String, entity_type: String },
    /// A check's structured finding does not match the fixed wrapper
    /// shape (`code` and `message` required and non-empty, `section`
    /// and `evidence` optional, no other keys). Nothing is appended.
    #[error("check finding refused: {reason}")]
    InvalidCheckFinding { reason: String },
    /// A deferred (lazy, unloaded) mem's storage could not be enumerated,
    /// so its edges into the entity could not be re-checked. The retype
    /// refuses rather than assuming those edges fit the target type.
    #[error(
        "retype of {id} refused: referrers in mem '{mem}' cannot be probed ({reason}); load the \
         mem (or repair its storage) and retry"
    )]
    RetypeReferrerUnprobeable {
        id: String,
        mem: String,
        reason: String,
    },
    /// Mutation rejected because the named entity is not in the
    /// store. Distinct from `UnknownMem`: the mem exists, the
    /// entity does not.
    #[error("entity not found: {id}")]
    NotFound {
        id: String,
        /// Ids of entities whose id ends with, or whose slug contains,
        /// the one asked for; at most five.
        suggestions: Vec<String>,
    },
    /// Optimistic-locking failure: the caller's `expected_hash` does
    /// not match the entity's current `content_hash` in the store.
    /// `current` is the live hash — pass it as `expected_hash` after
    /// re-reading to retry. `is_stub` is set when the entity is a
    /// stub (no body, no content_hash); the corrective action is to
    /// pass `expected_hash: ""` rather than re-read via `memstead_entity`.
    /// Surfaces on `details.is_stub` so MCP callers branch on the
    /// structured payload instead of parsing the message text — pre-fix
    /// the wire emitted `(current: )` with an empty paren that
    /// misdirected toward hash-recovery for a stub-shaped entity.
    /// A content-changing mutation of a real entity stated no hash.
    /// The engine's one refusal for that case on every surface.
    #[error(
        "expected_hash is required to change {id}: read the entity first and pass its `_hash`, \
         or preview with a dry run. Only an update that changes no content (anchors only) and a \
         stub need none."
    )]
    ExpectedHashRequired { id: String },
    #[error("{}", _hash_mismatch_msg(id, current, *is_stub))]
    HashMismatch {
        id: String,
        current: String,
        is_stub: bool,
    },
    /// Refusal to delete or rename an entity because other entities
    /// in **Write-Mems** still reference it. There is no force flag
    /// or escape hatch — the agent removes the offending references
    /// (via `memstead_relate --remove` or `memstead_update`) before retrying.
    /// `referrers` carries the typed referrer info (source id,
    /// rel-type, source mem) so the response payload describes the
    /// full surface in one round-trip. ReadOnly-mount referrers are
    /// excluded from this list — they are handled by the residual-
    /// stub demotion path on the destructive mutation.
    ///
    /// `burial_check` is set when the entity's type would bury a cited
    /// entity on a check (`burial.cited: check`) and the entity's
    /// standing under that kind does not confirm: the refusal then
    /// names the kind and the standing, and recording the check is a
    /// second way out beside cutting the references.
    #[error(
        "entity {id} has {n} incoming reference(s) in write mems ({inline}); remove them first via memstead_relate --remove or memstead_update{gate}",
        n = referrers.len(),
        inline = format_inline_list_overflow(referrers, "referrers"),
        gate = burial_check_clause(burial_check.as_ref()),
    )]
    HasIncomingRefs {
        id: String,
        referrers: Vec<ReferrerInfo>,
        burial_check: Option<BurialCheckRefusal>,
    },
    /// Refusal to delete a mem because entities in other Write-Mems
    /// still reference entities inside it. Mirrors entity-level
    /// [`Self::HasIncomingRefs`] at the mem granularity — the
    /// edge-graph axis. Revoking a workspace-level grant only closes
    /// the policy axis; this check closes the actual-edge axis so a
    /// mem delete that would orphan cross-mem edges refuses with
    /// the typed envelope listing every offending `(from_id, rel_type,
    /// source_mem)` triple. No force flag — the operator must
    /// `memstead_relate --remove` (or `memstead_update` to drop the section)
    /// on each referrer first, then retry. ReadOnly-mount referrers
    /// stay out of this list and route through the residual-stub
    /// demotion path on the destructive mutation, same posture as the
    /// entity-level variant.
    #[error(
        "mem `{mem}` has {n} incoming reference(s) in write mems ({inline}); remove them first via memstead_relate --remove or memstead_update",
        n = referrers.len(),
        inline = format_inline_list_overflow(referrers, "referrers"),
    )]
    MemHasIncomingRefs {
        mem: String,
        referrers: Vec<ReferrerInfo>,
    },
    /// Relate across mems rejected because the workspace's
    /// `[cross_mem_links]` policy (or the per-create-rule
    /// `default_cross_links` synthesis) does not permit `from_mem →
    /// to_mem`. Agents adjust the policy or pick a same-mem
    /// target. The hint points at the workspace `[cross_mem_links]`
    /// section.
    #[error(
        "cross-mem link from mem `{from_mem}` to mem `{to_mem}` is not allowed by the workspace `[cross_mem_links]` policy"
    )]
    CrossMemLinkNotAllowed { from_mem: String, to_mem: String },
    /// Any add-shaped cross-mem edge write (`memstead_relate`,
    /// `memstead_create.relations[]`, `memstead_update.declare_relations`,
    /// or a body wiki-link) to a target whose mem is mounted
    /// `MountCapability::ReadOnly` and the target is absent —
    /// judged against the mem's real storage, so an unloaded (lazy)
    /// read-only mem answers without loading and the refusal never
    /// fires for an entity storage actually contains. Auto-stub
    /// is unavailable across the engine/ReadOnly-mem boundary (the
    /// engine cannot persist a stub in a mem it has no write access
    /// to), and a read-only mem never gains the entity later — the
    /// target must already exist before the link is written.
    #[error(
        "cross-mem link target {target_id} is absent in read-only mem `{target_mem}` — auto-stub is unavailable across the read-only boundary; the target must exist before linking"
    )]
    CrossMemTargetNotFound {
        target_id: String,
        target_mem: String,
    },
    /// An entity id arrived without its mem prefix (`slug` where
    /// `mem--slug` is the grammar) and could not be resolved to one
    /// entity: either no mounted mem carries an entity of that slug,
    /// or more than one does. `candidates` names every full id that
    /// carries the slug so the caller can pick one; empty when none
    /// does. A short id that exactly one mounted mem carries never
    /// reaches this error — the verb resolves it and announces the
    /// resolution as `SHORT_ID_RESOLVED`.
    #[error(
        "entity id `{id}` has no mem prefix (the grammar is `mem--slug`){}",
        if candidates.is_empty() { " and no mounted mem carries an entity of that slug".to_string() } else { format!(" and more than one mounted mem carries it: {}", candidates.join(", ")) }
    )]
    EntityIdMissingMem { id: String, candidates: Vec<String> },
    /// `memstead_relate` across mems pinning schemas with different
    /// *names* refused because the source schema's
    /// `cross_mem_relationships:` section declares no entry for the
    /// target schema's domain. Each source schema must explicitly
    /// enumerate outbound cross-mem edges per target domain; the
    /// absence here means the source schema does not speak the target
    /// domain's vocabulary. Eligibility is name-based — a declaration
    /// covers every version of the named target schema. The agent's
    /// recovery is to declare the rel-type in the source schema's
    /// `cross_mem_relationships:` section under the target's bare
    /// schema name (`to_schema: <name>`).
    ///
    /// Orthogonal to the `cross_mem_links` permission policy:
    /// vocabulary and permission fire independently. A policy-admissible
    /// edge that violates vocabulary surfaces here; a vocabulary-admissible
    /// edge that violates policy surfaces as
    /// [`Self::CrossMemLinkNotAllowed`].
    #[error(
        "cross-mem edge {rel_type} from `{from_id}` (schema {source_schema}) to `{to_id}` (schema {target_schema}) is not declared in {source_schema}'s `cross_mem_relationships:` section"
    )]
    CrossMemEdgeNotDeclared {
        source_schema: String,
        target_schema: String,
        rel_type: String,
        from_id: String,
        to_id: String,
    },
    /// `memstead_update` received repair-shaped input (`relations_unset`)
    /// for an entity that currently passes the conformance check.
    /// Repair-powers gate on evidence — a conformance failure on the
    /// target entity — and a conformant entity has the focused tools
    /// instead: `memstead_relate(remove)` detaches an edge, the additive
    /// `memstead_update` params evolve content. The entity is not
    /// modified.
    #[error(
        "repair input refused for {id}: the entity currently passes the conformance check — {recovery}"
    )]
    RepairNotNeeded { id: String, recovery: String },
    /// Rename where the new title would slugify to the existing id.
    /// Surfaced as a typed no-op so callers don't loop on a degenerate
    /// retry.
    #[error(
        "rename would not change the id of {id} — new title {new_title:?} produces the same slug"
    )]
    RenameNoOp { id: String, new_title: String },
    /// `memstead_update` / `memstead_batch_update` payload parsed cleanly but
    /// carries no recognised mutation content — every mutation map is
    /// empty and no relations are declared. Distinct from
    /// `UPDATE_NOOP` (a warning that fires when mutation content was
    /// provided but matched the current state): `EMPTY_UPDATE` is
    /// keyed on "no mutation content provided at all", and refuses
    /// before any mutation work runs so a misspelled/omitted mutation
    /// key doesn't silently land as `succeeded: 1, write_id: ""`.
    #[error(
        "no mutation content for {id}: payload carries an id but every mutation map is empty \
         (recognised keys: {})",
        RECOGNISED_MUTATION_KEYS.join(", ")
    )]
    EmptyUpdate { id: String },
    /// `memstead_rename` cannot proceed because one or more cross-mem
    /// referrers would emit a propagated rewrite whose direction the
    /// workspace's `cross_mem_links` policy does not permit. The
    /// engine refuses the rename up-front (before any write); the
    /// agent's recovery is either to grant the missing direction in
    /// `[cross_mem_links]` or to drop the offending edges first.
    ///
    /// Each `blocked_referrers` entry names a single blocked direction
    /// (`from_mem → to_mem`) — the referrer's mem and the
    /// renaming entity's mem, respectively — together with the
    /// count of distinct referrers in that mem that would emit the
    /// blocked rewrite. The direction is the edge's actual direction
    /// post-rewrite (`referrer → renamed`), which is what the policy
    /// gates.
    #[error(
        "rename blocked: cross-mem rewrite from referrer mem(s) into `{from_mem}` is not permitted by `[cross_mem_links]` — blocked: {} — grant the missing direction or rewrite the blocked referrers manually",
        format_blocked_referrers(blocked_referrers)
    )]
    RenameBlockedByCrossMemPolicy {
        from_mem: String,
        blocked_referrers: Vec<BlockedReferrer>,
    },
    /// `memstead_create` / `memstead_update` / `memstead_batch_update` refused
    /// because the post-mutation entity's section bodies contain
    /// inline wiki-links to targets that have no corresponding
    /// explicit relation in `entity.relationships`. Strict
    /// wiki-link / relation invariant: every body wiki-link must
    /// have a backing relation. The agent's recovery is
    /// `memstead_relate <this-entity> REFERENCES <target>` (or a more
    /// specific rel-type) for each missing entry, then re-issue
    /// the mutation. `missing` enumerates each violation as a
    /// `(section_key, target_id)` pair so the agent can fix every
    /// surviving link in one pass. This validator is gated behind
    /// the workspace's reference-coherence migration completion
    /// marker; workspaces that haven't been migrated continue
    /// running the permissive auto-stub regime.
    #[error(
        "post-mutation body of {from_id} has {n} wiki-link(s) without a backing relation ({inline}) — declare the relation(s) via memstead_relate first (REFERENCES or a more specific rel-type), then retry",
        n = missing.len(),
        inline = format_inline_list_overflow(missing, "missing"),
    )]
    WikiLinkWithoutRelation {
        from_id: String,
        missing: Vec<MissingWikiLink>,
    },
    /// `memstead_relate --remove` refused because the source entity's
    /// section bodies still contain `[[<target>]]` (or
    /// `[[<mem>:<target>]]`) wiki-links pointing at the relation's
    /// target. Removing the explicit relation while body links
    /// survive would violate the strict wiki-link/relation invariant
    /// (inline links require a backing relation). The agent's
    /// recovery is `memstead_update <source-id>` with section content
    /// that drops the wiki-link tokens, then re-issue `memstead_relate
    /// --remove`. `body_links` enumerates the surviving section keys
    /// so the agent can patch them in one pass.
    #[error(
        "cannot remove {rel_type} {from_id} → {to_id}: source body still contains wiki-link(s) to the target in section(s) {inline} — drop them via memstead_update before removing the relation",
        inline = format_inline_list_overflow(body_links, "body_links"),
    )]
    RelationHasBodyLinks {
        from_id: String,
        to_id: String,
        rel_type: String,
        body_links: Vec<String>,
    },
    /// An operation over several mems landed in part: at least one
    /// mem committed, then another mem's part failed, on a storage
    /// error (`failure_cause: "storage"`) or because its head was no
    /// longer the one the operation pinned (`"drift"`). What committed
    /// is durable and the engine's view is level with it; the failed
    /// mem holds nothing of the operation. `mems` states, for every mem
    /// the operation writes and every entity it writes there, whether
    /// it landed and the entity's hash as it is now.
    ///
    /// An entity rename lands the renamed entity's own mem last, so
    /// after a partial failure the entity is still under the id the
    /// caller named, with the hash the caller sent: the identical call
    /// completes the rename. A batch is completed by sending the items
    /// reported as not landed. The code keeps the name it had when
    /// only renames reported it.
    #[error(
        "the operation landed in part: mem `{failed_mem}` failed ({failure_cause}) after {committed_mems:?} committed; details.mems states what landed"
    )]
    RenamePartialFailure {
        committed_mems: Vec<String>,
        failed_mem: String,
        failure_cause: String,
        mems: Vec<PartialMem>,
    },
    /// A folder mem's commit is decided and not yet applied: its commit
    /// record is durable and its files are not all in place. Two ways
    /// lead here. A writer's own commit was cut off by an error and
    /// completing it at once failed as well: the write is neither
    /// failed nor finished, resending it would write twice, and the
    /// store does not show it yet. Or a load, or a direct read, found
    /// another process's unapplied commit and that process kept the
    /// mem's write lock past the workspace's write-lock deadline: the
    /// mem is not served. Either way the next load of the mem that can
    /// take the lock completes the commit before anything else and
    /// names the completed files in an `INTERRUPTED_COMMIT_COMPLETED`
    /// warning.
    #[error(
        "mem `{mem}` holds a commit that is decided and not yet applied ({detail}) — a write that got this answer must not be sent again; the next load of the mem completes the commit first"
    )]
    CommitNotApplied { mem: String, detail: String },
    /// The engine's view of a mem cannot take this write, so nothing was
    /// written. No other code says this: the caller's hash may even
    /// match the view, so `HASH_MISMATCH` would be false, and the
    /// failure behind it belongs to the view, not to this write. The
    /// named mem is the one whose view cannot take it: the mem being
    /// written, a mem whose entity the write relates to, or, for a write
    /// whose guard reads every mem, any mem. `cause` says why, and the
    /// message and `details.cause` name the repair for that cause
    /// ([`StaleCause`]).
    #[error("{}", stale_view_message(mem, *cause, detail))]
    StaleView {
        mem: String,
        cause: StaleCause,
        detail: String,
    },
    /// A write waited for a mem's write lock for as long as the
    /// workspace allows and another writer still held it. Nothing was
    /// written and no lock is held. The wait is
    /// `[mutations] write_lock_timeout_secs` (default 30; `0` waits
    /// without bound).
    #[error(
        "mem {mem}: another writer still held the mem's write lock after {waited_ms} ms, so \
         nothing was written. Retry; if writes to this mem regularly take longer, raise \
         `write_lock_timeout_secs` in the workspace's `[mutations]` table (`0` waits without bound)"
    )]
    WriteLockTimeout { mem: String, waited_ms: u64 },
    /// `memstead_relate` source is a stub — stubs have no `entity_type`
    /// and cannot author edges. The agent must promote the stub to a
    /// real entity via `memstead_create` (stub adoption preserves any
    /// incoming references) before relating. Pre-fix surfaced as the
    /// cryptic `UnknownType { name: "" }`.
    #[error("source entity {id} is a stub — promote it to a real entity via memstead_create first")]
    StubCannotRelate { id: String },
    /// `memstead_update` target is a stub — stubs have no body, no
    /// metadata, no schema-resolved type to validate against. The
    /// agent must promote the stub to a real entity via `memstead_create`
    /// (stub adoption preserves any incoming references) before
    /// updating. Without this variant the case surfaces as the cryptic
    /// `UnknownType { name: "" }` cascade — identical symptom to the
    /// one `StubCannotRelate` replaces on `memstead_relate`.
    #[error("entity {id} is a stub — promote it to a real entity via memstead_create first")]
    StubNotUpdatable { id: String },
    /// `memstead_rename` target is a stub — stubs do not have a title to
    /// rename (their title is derived from the id). Same recovery
    /// path as [`Self::StubNotUpdatable`].
    #[error(
        "entity {id} is a stub — promote it to a real entity via memstead_create before renaming"
    )]
    StubNotRenamable { id: String },
    /// The id names a buried entity ([`crate::burial`]): it left the
    /// front of its mem and is no live entity. It can be read (the
    /// entity read returns its last body from history) and it can be
    /// the target of an edge, but it takes no update, rename, retype or
    /// outgoing edge, and it cannot be deleted a second time. The one
    /// way back is a create onto the id.
    #[error(
        "entity {id} is buried: it left the front of its mem on {buried_at} and takes no update, \
         rename, retype or outgoing edge. Read it with the entity read; to bring it back, create \
         it again under the same title"
    )]
    EntityBuried {
        id: String,
        buried_at: String,
        note: Option<String>,
    },
    /// A delete named a successor that cannot stand on the burial
    /// record: the id names nothing written, names a buried entity,
    /// lies in another mem or is the entity being deleted, or the
    /// delete buries nothing at all (a mem whose storage keeps one
    /// state, a stub). Nothing was deleted. Every refused successor is
    /// named with its reason ([`crate::burial::successor_reason`]).
    #[error(
        "the delete of {id} names a successor that cannot be recorded: {shown}; nothing was \
         deleted. A successor is a live entity of the same mem, other than the entity itself, \
         and is recorded where the delete buries (a mem whose storage keeps history)"
    )]
    InvalidSuccessor {
        id: String,
        refused: Vec<crate::burial::SuccessorRefusal>,
        /// The refused successors as the message shows them:
        /// `` `id` (reason) ``, comma-separated.
        shown: String,
    },
    /// A write would leave a declared bound above its limit and higher
    /// than it stood before ([`crate::ops::bounds::growth_past_a_limit`]).
    /// Nothing was written. A write that lowers the value or keeps it
    /// passes, so the way out is always open: the refusal names it from
    /// a closed vocabulary (`remove_entities`, `shrink_content`,
    /// `split_entity`, `remove_edges`), and the engine never chooses
    /// what leaves.
    #[error(
        "this write would take {about} to {value_after}, above its limit of {limit}{was}; \
         nothing was written. Ways out: {exits}.{also} The standing is read beforehand: counts and \
         totals in the overview's entry for the mem, an entity's own measured bounds on its \
         read, every declared limit in the schema reply"
    )]
    BoundExceeded {
        /// What the bound is about, in the words a bound line uses.
        about: String,
        limit: String,
        value_after: String,
        /// ` (it stands at N)`, or empty where the bound read nothing
        /// before the write.
        was: String,
        exits: String,
        /// One sentence on the further limits the same write would
        /// pass, or empty where the refusal's own is the only one.
        also: String,
        /// The wire details: kind, scope, limit, value_before,
        /// value_after, exits, and under `also` the same for every
        /// further limit the write would pass.
        details: serde_json::Value,
    },
    /// An `EntityId` reaching a write path (notably `memstead_relate to=`)
    /// does not match the wiki-link grammar
    /// (`^[a-z0-9-]+(/[a-z0-9-]+)*$` for the slug; `^[a-z0-9-]+$` for
    /// the mem). The gate prevents an auto-stub being created at a
    /// malformed id — once present, that stub would fail any
    /// downstream wiki-link parse that referenced it.
    #[error("entity id '{id}' is malformed: {reason}")]
    InvalidEntityId { id: String, reason: String },
    /// An entity id longer than the engine accepts.
    #[error("entity id is too long: {length} characters, the limit is {max}")]
    EntityIdTooLong {
        id: String,
        length: usize,
        max: usize,
    },
    /// A body wiki-link target in a section body failed the strict
    /// slug-form grammar gate. The invariant is that every wiki-link target reaching
    /// `entity.relationships` carries a grammar-valid `EntityId` — the
    /// alias-synthesis pass would otherwise emit a relation pointing
    /// at a literal id (e.g. `mem--Knowledge Graph`) that no
    /// downstream wiki-link parse could ever resolve. `raw` is the
    /// input between brackets (after alias / `.md` strip); `suggested`
    /// is the `title_to_slug`-derived slug-form the agent lifts
    /// directly into the retry (omitted when the input has no
    /// meaningful canonical form — empty, all-punctuation, all-emoji);
    /// `section` is the section key whose body carried the link;
    /// `source` is a stable discriminator (`"body_link"`) future-
    /// proofed against additional ingress surfaces.
    #[error("body wiki-link target '{raw}' in section '{section}' is not slug-form: {reason}")]
    InvalidWikiLinkTarget {
        raw: String,
        suggested: Option<String>,
        section: String,
        link_source: String,
        reason: String,
    },
    /// A body wiki-link's Tier-2 mem prefix `[[mem:slug]]` failed
    /// the mem-name grammar (`^[a-z0-9-]+(/[a-z0-9-]+)*$`). Distinct
    /// from `InvalidWikiLinkTarget` because the recovery is different
    /// — mem names are fixed identifiers in the workspace, not
    /// free-form text the agent can mechanically slugify; the agent
    /// correlates the bad prefix against the workspace's known mems
    /// rather than reaching for `title_to_slug`.
    #[error(
        "body wiki-link mem prefix '{raw}' in section '{section}' is not a valid mem name: {reason}"
    )]
    InvalidWikiLinkMem {
        raw: String,
        section: String,
        reason: String,
    },
    /// `memstead_update` was asked to apply more than one section-
    /// mutation mode (`sections`, `append_sections`,
    /// `patch_sections`) to the same key. The request is ambiguous
    /// and rejected before any disk write. `modes` lists the
    /// conflicting modes for the key in canonical order.
    #[error("conflicting section modes for {section}: {modes:?}")]
    ConflictingSectionModes { section: String, modes: Vec<String> },
    /// Adding the proposed edge would close a cycle in an
    /// acyclic-declared subgraph. Carries the existing back-path
    /// `[from, …, current, target's intermediates, … from]` so MCP
    /// envelopes ship the cycle's shape without a follow-up
    /// `memstead_search`. Truncated at
    /// [`RELATIONSHIP_CYCLE_PATH_CAP`] entries. A refusal from a
    /// declared acyclicity SET additionally carries the set and one
    /// rel-type per hop of the path (the path may mix the set's
    /// rel-types); single-rel-type refusals keep their byte-identical
    /// payload (both extras absent).
    #[error("{}", _relationship_cycle_msg(rel_type, from, to, acyclic_set.as_deref()))]
    RelationshipCycle {
        rel_type: String,
        from: EntityId,
        to: EntityId,
        existing_path: Vec<EntityId>,
        path_truncated: bool,
        /// The declared acyclicity set, on set refusals only.
        acyclic_set: Option<Vec<String>>,
        /// One rel-type per hop of `existing_path`, on set refusals
        /// only (truncated alongside the path).
        existing_path_rel_types: Option<Vec<String>>,
    },
    /// `memstead_update` received the same metadata key in both `metadata`
    /// (set) and `metadata_unset` lists. The request is ambiguous and
    /// rejected before any disk write — the caller picks which map the
    /// key belongs in. `keys` lists every overlapping key in alphabetical
    /// order so a single envelope describes the full conflict.
    #[error("metadata keys appear in both set and unset: {keys:?}")]
    SetAndUnsetConflict { keys: Vec<String> },
    /// `metadata_unset` targeted a required field. Carries the
    /// recovery payload so the agent reads the field's purpose,
    /// allowed values, and type-level write rules from the envelope
    /// rather than re-fetching the schema.
    ///
    /// Also fires from `memstead_create` when the
    /// caller did not supply a required metadata field that the
    /// schema does not auto-fill (`default_value` / `init_timestamp`
    /// / `auto_timestamp` all absent). Pre-fix the create path
    /// surfaced this as a `MISSING_REQUIRED_FIELD` warning and let
    /// the entity land with a placeholder — silently corrupted the
    /// export-then-install round-trip when the placeholder was
    /// invalid for the install-time strict validator. The refusal
    /// fires once per call on the first missing field (declaration
    /// order); subsequent fields surface on the next attempt.
    #[error("{}", _required_field_unset_msg(field, entity_type, *on_create))]
    RequiredFieldUnset {
        field: String,
        entity_type: String,
        /// Schema-supplied description of the field.
        field_description: Option<String>,
        /// Allowed enum values when the unset field is enum-typed;
        /// empty when the field is free-form.
        enum_values: Vec<String>,
        /// Type-level `write_rules` for the entity type.
        type_write_rules: Vec<String>,
        /// Path discriminator: `true` when the
        /// create path constructed the variant (caller didn't supply
        /// the field), `false` when the update path constructed it
        /// (caller passed `metadata_unset: ["field"]` against a
        /// required field). The typed code stays `REQUIRED_FIELD_UNSET`
        /// on both paths; only the rendered prose differs.
        ///
        /// Not exposed on the `details` payload — agents already
        /// branch on the typed code; the new field is for the prose
        /// dispatch only.
        on_create: bool,
        /// Multi-field
        /// accumulator on the create path. Every required-no-default
        /// field that was unset, in schema declaration order. Empty
        /// on the unset path (where the agent targets one field by
        /// definition and the singular fields above are authoritative);
        /// always non-empty (and at least a singleton echo of the
        /// singular fields) on the create path.
        ///
        /// Surfaces on `details.missing[]` so an agent fixes every
        /// missing field in one round-trip. `details.field` and
        /// `details.missing[0].field` agree on the first-missing
        /// entry, keeping the back-compat singular-field shape.
        missing: Vec<MissingRequiredField>,
    },
    /// `memstead_create`: one or more required sections for the entity's
    /// type were absent or whitespace-only in the request. Pre-fix
    /// the create path surfaced this as `MISSING_REQUIRED_SECTION`
    /// warnings and wrote the entity with empty placeholders for
    /// the missing sections; the resulting on-disk state failed the
    /// install-time strict validator, breaking the export-then-
    /// install round-trip. The refusal carries every missing section
    /// (one entry per affected key) plus the type-level `type_guidance`
    /// map so the agent has a single round-trip recovery via re-call
    /// with the missing content filled in.
    ///
    /// Loader / health / `memstead_update` paths keep their permissive
    /// posture — a legacy on-disk entity created when this gate was
    /// a warning continues to load, surface in health, and accept
    /// partial updates. The refusal is a write-boundary gate, not a
    /// global invariant.
    #[error("missing {missing_count} required section(s) for type '{entity_type}'")]
    MissingRequiredSection {
        entity_type: String,
        /// Echoed for diagnostics; equals `sections.len()`.
        missing_count: usize,
        /// One entry per missing required section, in schema
        /// declaration order. Each entry mirrors the shape of the
        /// pre-fix `WarningHint::MissingRequiredSection` warning so
        /// agents reading the recovery payload don't branch on
        /// surface (refusal vs warning).
        sections: Vec<crate::runtime_validator::MissingRequiredSection>,
        /// Type-level `write_rules` keyed by `entity_type`. Map shape
        /// matches the mutation-response top-level `type_guidance`
        /// the warning-surface ships so a single decoder reads
        /// guidance from either path.
        type_guidance: std::collections::BTreeMap<String, Vec<String>>,
        /// Cross-gate pre-announcement: what the metadata gate
        /// (`REQUIRED_FIELD_UNSET`) will also demand once the sections
        /// are fixed — computed in the same validation pass so a first
        /// write learns both gates' demands in one refusal. Element
        /// shape matches `RequiredFieldUnset::missing[]` so the same
        /// decoder reads both. Rides `details.pre_announced` on the
        /// wire, and only when non-empty — a refusal from a body
        /// failing only the section gate is byte-identical to the
        /// pre-announcement-free shape. Best-effort by contract: what
        /// is announced is true; gates that cannot run against the
        /// broken body are not forced. Empty on surfaces that report
        /// each gate separately anyway (the integrity linter).
        pre_announced_missing_fields: Vec<MissingRequiredField>,
    },
    /// `patch_sections` targeted a key whose section body is
    /// absent from the entity (or has never been authored).
    #[error("patch target section is empty: {section}")]
    PatchSectionEmpty { section: String },
    /// `patch_sections` provided an `old` substring that does not
    /// appear in the section's current body. Carries a truncated
    /// snapshot of the current content so the caller can surface
    /// the actual state to the operator, and the sections whose
    /// bodies DO contain the substring — the one-call recovery when
    /// the patch simply targeted the wrong section.
    #[error("patch `old` substring not found in {section}")]
    PatchOldNotFound {
        section: String,
        current_content: String,
        truncated: bool,
        found_in_sections: Vec<String>,
    },
    /// `UNTERMINATED_FENCE_IN_STORED_BODY`: the entity on disk already ends a
    /// section inside an open code fence, and this write does not resolve it.
    ///
    /// The state is not the caller's doing: the generator closes every fence
    /// it emits, so it can only arrive by hand-authoring, a folder mem edited
    /// outside the engine, or sibling-committed branch state. But the closer
    /// is appended AFTER the already-absorbed bytes, so a write here would
    /// seal the swallowed sections inside a legitimately closed fence, and no
    /// later pass can tell them from prose the author meant to fence. The
    /// freeze is unrecoverable through the engine, which is why this refuses
    /// rather than warns.
    ///
    /// The way out is replace mode on the named section: that value passes
    /// the `UNTERMINATED_FENCE` guard, so it cannot leave a fence open, and
    /// the caller can lift the swallowed content back out of it. Its sibling
    /// [`ValidationError::UnterminatedFence`] refuses the same condition in
    /// content the caller supplies.
    #[error(
        "entity '{id}' section '{section}' ends inside an unterminated `{fence}` code fence, and \
         this update does not replace it. Writing now would close the fence around content that \
         belongs to other sections and make the loss permanent. Replace section '{section}' with \
         a corrected body in the same call."
    )]
    UnterminatedFenceInStoredBody {
        id: String,
        section: String,
        fence: String,
        swallowed: Vec<String>,
    },
    /// Schema-strictness rejection from the runtime validator
    /// (`UNKNOWN_SECTION`, `UNKNOWN_METADATA`, `INVALID_ENUM_VALUE`).
    #[error("schema validation: {0}")]
    Validation(#[from] ValidationError),
    /// Re-parse of the freshly-generated markdown failed. Should
    /// never happen — the generator's contract is that its output
    /// round-trips through `parse_markdown`. Surfaces if a future
    /// generator change breaks that invariant.
    #[error("parse-after-write failed: {0}")]
    ParseAfterWrite(String),
    /// A wrapped parse error for completeness; today only the
    /// parse-after-write variant above is constructed in the create
    /// path.
    #[error("parse error: {0}")]
    Parse(#[from] ParseError),
    /// A backend operation failed. Inner error carries the typed
    /// payload (e.g. `Sealed`, `Io`, `Path`). A backend's commit-tip
    /// CAS conflict never lands here: the `From` impl below maps
    /// [`BackendError::HashMismatch`] onto [`Self::HashMismatch`] so the
    /// wire carries one `HASH_MISMATCH` code for both detection levels.
    #[error(transparent)]
    Backend(BackendError),
    /// A mem's schema pin did not resolve. `sources` carries the
    /// fixed-order resolution diagnostics (local storage / built-in /
    /// remote) so the caller can tell *where* the pin failed and spot a
    /// right-name/wrong-version partial match; it surfaces under
    /// `details.sources`. Empty `sources` marks an internal lookup miss
    /// (an already-resolved schema absent from the engine's per-mem
    /// map), not a genuine source-resolution failure.
    ///
    /// The MESSAGE summarises the trail — which sources were searched
    /// and whether the name was found at other versions — so the
    /// distinction between a wrong-version pin and a never-installed
    /// package reaches consumers that never open `details` (a reported
    /// autonomous loop burned five rounds on the payload-only shape).
    /// `install_hint` (set by [`EngineError::with_schema_install_probe`]
    /// where a workspace root is known) names the authoring package
    /// that exists in the working tree but was never installed, and
    /// the message then points at `memstead schema install`.
    #[error("{}", schema_not_found_message(mem, pin, sources, install_hint))]
    SchemaNotFound {
        mem: String,
        pin: String,
        sources: Vec<SchemaSourceDiagnostic>,
        /// Path to an authoring package in the working tree whose
        /// manifest name matches the pin's name while NO source holds
        /// any version of that name — i.e. the package was authored
        /// but never installed. `None` when no such package exists,
        /// when the name is installed at other versions (a version
        /// mismatch is a different fix), or when no workspace root
        /// was available to probe.
        install_hint: Option<String>,
    },
    /// A pin switch named a schema that the asking workspace resolves
    /// and the git directory the mem lives in does not: the mem is
    /// mounted from another workspace's mem-repo, and the schema is
    /// neither built in nor installed there. A pin is written where the
    /// mem lives, so this one would take the mem out of service in
    /// every workspace that mounts it without that schema. Refused
    /// before anything is written; shares `SCHEMA_NOT_FOUND`.
    #[error(
        "mem {mem}: schema pin {pin:?} resolves in this workspace only. The mem lives in the git \
         directory {gitdir}, whose schema registry does not hold it, and a pin is written where \
         the mem lives. Nothing was written. Install the schema in the workspace that owns that \
         git directory (run `memstead schema install <package-dir>` there), then set the pin"
    )]
    SchemaNotWhereTheMemLives {
        mem: String,
        pin: String,
        gitdir: String,
    },
    /// A schema source holds the package a pin names, and the package
    /// does not load. Deliberately NOT `SchemaNotFound`: the package is
    /// present, so no advice to get it applies; it has to be replaced by
    /// one that loads, or the pin moved. `mem` is the mem whose pin was
    /// resolved, absent where a ref was resolved for no mem (a schema
    /// read by ref). `package` is `name@version`, `location` where it
    /// lies (a directory of the folder schema source, or a tree of a git
    /// directory's registry ref), `fault` the loader's own diagnosis.
    #[error("{}", schema_load_failed_message(mem.as_deref(), package, location, fault))]
    SchemaLoadFailed {
        mem: Option<String>,
        package: String,
        location: String,
        fault: String,
    },
    /// A sealed schema package carried inside a mem archive could not
    /// be loaded — the archive's own `.memstead/schema/` tree is
    /// broken. Deliberately NOT `SchemaNotFound`: the package is right
    /// here, so the recovery is never "obtain the schema and install
    /// it". The message quotes the loader's own diagnosis and the
    /// refusal leaves nothing mounted and nothing staged; only the
    /// publisher can fix it.
    #[error(
        "mem {mem}: the schema {pin} embedded in the archive could not be loaded: {reason} — \
         the package is inside the archive, so this is the publisher's to fix; nothing was \
         staged or mounted"
    )]
    EmbeddedSchemaInvalid {
        mem: String,
        pin: String,
        reason: String,
    },
    /// A schema package handed to `install_schema` failed validation —
    /// the loader's semantic checks or the section-heading round-trip
    /// gate. The engine refuses to seal an invalid schema onto
    /// `__MEMSTEAD`: install time is the last moment the author can
    /// act, because a schema already sealed keeps loading even when a
    /// later rule would refuse it.
    #[error("schema package '{name}@{version}' failed validation: {message}")]
    SchemaPackageInvalid {
        name: String,
        version: String,
        message: String,
    },
    /// `memstead_schema::builtins::load_builtin_schemas` itself failed.
    /// Surfaces during `Engine::from_mounts`; should never trip in
    /// practice (the built-in catalogue is statically embedded), but
    /// the failure path is preserved so a future on-disk catalogue
    /// switch lifts cleanly.
    #[error("built-in schema catalogue failed to load: {0}")]
    SchemaResolverInit(String),
    /// Generic mem-level error message — used by accessors that
    /// surface "mem exists, but the requested resource is not
    /// available for this backend" (e.g. `gitdir_for` against a
    /// folder mount, `worktree_for` against a git-branch mount).
    #[error("mem error: {0}")]
    Mem(String),
    /// `register_writable_mem` rejected because `name` is already
    /// registered (writable OR read-only). `source_origin` is the
    /// human-readable description of the colliding registration,
    /// rendered via [`MemOrigin::render_source`] for writable
    /// entries or a stand-in for read-only ones.
    #[error("mem name collision: {name} is already registered ({source_origin})")]
    MemNameCollision { name: String, source_origin: String },
    /// `set_mem_process_mem` refused the declared pairing: the named
    /// process mem is not mounted (`not_mounted`), is not pinned to an
    /// `ingest@*` schema (`not_ingest_schema`, with the pin it carries
    /// in `schema`), or is the mem itself (`self_pairing`). Typed code
    /// `PROCESS_MEM_NOT_ELIGIBLE`.
    #[error("{}", process_mem_not_eligible_message(.mem, .process_mem, .reason, .schema))]
    ProcessMemNotEligible {
        mem: String,
        process_mem: String,
        reason: &'static str,
        schema: Option<String>,
    },
    /// Lifecycle orchestrator rejected the input. Carries a single
    /// free-form message — the orchestrator's typed payload (note
    /// length, malformed path, etc.) is the message text.
    #[error("invalid input: {0}")]
    InvalidInput(String),
    /// A mem's anchors sidecar does not parse: its anchors are unknown, not
    /// absent.
    #[error("the anchors sidecar of mem `{mem}` could not be read ({reason})")]
    AnchorsSidecarUnreadable { mem: String, reason: String },
    /// A query that resolves to more than one entity where one is needed.
    #[error("ambiguous query: {} candidates match `{query}`", candidates.len())]
    AmbiguousQuery {
        query: String,
        candidates: Vec<serde_json::Value>,
    },
    /// The context of an entity that resolved could not be computed.
    #[error("could not compute context for `{id}`")]
    ContextNotComputable { id: String },
    /// A call that acts on installed read-mems only, given a writable one.
    #[error("`{mem}` is a writable mem, not an installed read-mem")]
    MemNotReadOnly { mem: String },
    /// A git operation on a mem, or a workspace, with no git branch behind
    /// it: a folder or archive mount, or a workspace with no git-branch
    /// mems at all (`mem` absent).
    #[error("{}", match mem {
        Some(m) => format!("mem '{m}' is not git-backed: `{operation}` requires a git-branch mount"),
        None => format!("this workspace has no git-branch mems: `{operation}` requires a mem-repo workspace"),
    })]
    NotGitBacked {
        mem: Option<String>,
        operation: String,
    },
    /// A command that acts on a workspace's own mem-repo, run where there
    /// is none: a folder workspace, or one that only mounts git branches
    /// of another workspace's git directory. The sentence names what is
    /// missing and no shape, because both shapes get it.
    #[error("the workspace at {path} has no mem-repo of its own; this command needs one")]
    UnsupportedWorkspaceShape { path: String },
    /// A schema pin (`name@version`) that does not parse.
    #[error("invalid schema pin {pin:?}: {reason}")]
    InvalidSchemaPin {
        pin: String,
        reason: String,
        /// The schema names the asking surface could resolve.
        available: Vec<String>,
    },
    /// A chunk asked for past the end of a chunked response.
    #[error("Chunk {chunk} does not exist. Content has {total} chunk{}.", if *total == 1 { "" } else { "s" })]
    ChunkOutOfRange { chunk: usize, total: usize },
    /// An update template whose `title` or `entity_type` differs from the
    /// entity it targets: an update renames or retypes nothing.
    #[error(
        "template `{field}` {template:?} differs from the entity's current {field} {current:?}; an update cannot change it."
    )]
    TemplateIdentityMismatch {
        id: String,
        field: String,
        template: String,
        current: String,
    },
    /// A call that needs a writable mem, in a workspace that mounts none.
    #[error("no writable mem loaded")]
    NoWritableMem,
    /// A call that needs the one writable mem, where several are mounted.
    #[error("multiple writable mems loaded ({})", mems.join(", "))]
    AmbiguousMem { mems: Vec<String> },
    /// A type selection naming types the schema does not declare.
    #[error("unknown entity type(s): [{}]; declared types: [{}]", unknown.join(", "), declared.join(", "))]
    UnknownTypes {
        schema_ref: String,
        unknown: Vec<String>,
        declared: Vec<String>,
    },
    /// A schema asked for by name that no mounted, workspace-installed or
    /// built-in schema carries.
    #[error("schema not found: {name:?}")]
    UnknownSchema {
        name: String,
        available: Vec<String>,
    },
    /// A `target_schema` argument that does not parse as a schema pin.
    #[error("invalid target_schema {raw:?}: {reason}")]
    InvalidTargetSchema { raw: String, reason: String },
    /// Merge-conflict listing/resolution targeted a mem whose backend
    /// cannot acquire git merge conflicts through supported use — the
    /// git-branch mem-repo is engine-managed, archives and in-memory
    /// sketches have no user-git seam at all. Only folder mems live in
    /// the user's own repository where an ordinary merge can write
    /// conflict markers into entity files. Typed code
    /// `CONFLICT_RESOLVE_UNSUPPORTED_BACKEND`.
    #[error(
        "mem `{mem}` is not folder-backed — its storage cannot acquire git merge \
         conflicts through supported use; `conflicts` operations apply to folder mems only"
    )]
    MergeConflictUnsupportedBackend { mem: String },
    /// Conflict resolution targeted an entity whose file carries no git
    /// merge-conflict markers — nothing to resolve. Distinct from
    /// `NotFound` so an agent can tell "already clean" from "no such
    /// entity". Typed code `NOT_CONFLICTED`.
    #[error(
        "entity `{id}` is not conflicted — its file carries no git merge-conflict \
         markers; nothing to resolve"
    )]
    NotConflicted { id: String },
    /// `conflicts resolve --side merged` on a file with a conflict block
    /// that covers more than the engine-stamped `last_modified` key: a
    /// body section, or another frontmatter key (`created_date`
    /// included). Such a block is a content judgement, made by choosing
    /// `ours` or `theirs`. Nothing is written; the file stays in
    /// conflict. `details` names the block's frontmatter `key` or body
    /// `section`.
    #[error(
        "entity `{id}` has a conflict block on {} — only a conflict on `last_modified` alone resolves `merged`; choose `--side ours` or `--side theirs` for it",
        conflict_location(key.as_deref(), section.as_deref())
    )]
    ConflictNotTimestampOnly {
        id: String,
        key: Option<String>,
        section: Option<String>,
    },
    /// `memstead_fetch` / `memstead_pull` / `memstead_push` named a remote that is
    /// not configured on the workspace's mem-repo. Typed code
    /// `UNKNOWN_REMOTE`. Recovery: configure the remote via
    /// `memstead mem-repo remote-add <name> <url>`.
    #[error(
        "unknown remote: {0} — no remote of that name is configured on the mem-repo; add it with `memstead mem-repo remote-add {0} <url>`"
    )]
    UnknownRemote(String),
    /// A remote that IS configured on the mem-repo could not be reached
    /// (the host does not resolve, the connection is refused, the URL
    /// names no repository). Typed code `REMOTE_UNREACHABLE`, apart from
    /// `UNKNOWN_REMOTE` because the repair differs: reach the URL (the
    /// network, the address), or re-point the remote, rather than add
    /// one. `details` names the remote, its configured URL and the first
    /// line of git's answer.
    #[error(
        "remote `{remote}` is configured ({url}) but could not be reached: {detail} — check the URL and the network, or re-point it with `memstead mem-repo remote-add {remote} <url>`"
    )]
    RemoteUnreachable {
        remote: String,
        url: String,
        detail: String,
    },
    /// `memstead_pull` refused because the local branch has diverged from
    /// the remote-tracking ref — fast-forward is impossible without
    /// losing local commits. Recovery: run `memstead branch-reset` to the
    /// remote-tracking ref (if the local commits are dispensable) or
    /// run a replay workflow to rewrite them onto the new remote tip.
    /// Typed code `LOCAL_DIVERGENCE`.
    #[error(
        "mem `{mem}`'s local branch has diverged from `{remote_ref}` — pull cannot fast-forward without losing local commits; rebase / replay first or run memstead branch-reset"
    )]
    LocalDivergence { mem: String, remote_ref: String },
    /// `memstead_push` refused because the push would not be a fast-forward
    /// against the remote and the caller did not pass `force: true`.
    /// Typed code `NON_FAST_FORWARD`. Recovery: re-fetch + replay, or
    /// re-issue with `force: true` (warning: rewrites the remote's
    /// view of the branch — other peers will see the rewrite).
    #[error(
        "push to remote `{remote}` for mem `{mem}` is not a fast-forward; rebase / replay locally or pass `force: true` to overwrite the remote"
    )]
    NonFastForward { mem: String, remote: String },
    /// `memstead_push` refused because the local state failed pre-push
    /// schema validation. The remote was not contacted. Recovery: fix
    /// the schema violations (use `memstead_health` to find them) and
    /// retry. Typed code `LOCAL_INVALID_STATE`.
    #[error(
        "mem `{mem}` failed pre-push schema validation; remote `{remote}` was not contacted: {detail}"
    )]
    LocalInvalidState {
        mem: String,
        remote: String,
        detail: String,
    },
    /// `memstead_pull` (or any future merge path that consumes fetched
    /// commits) refused because the prospective post-merge tree
    /// contains entities that fail schema validation. The branch
    /// pointer was not moved. `violations` carries one entry per
    /// offending entity — typically `(relative_path, parse_error)`
    /// pairs rendered as strings — so the caller can surface the
    /// remediation surface without re-walking the tree. Typed code
    /// `SCHEMA_VIOLATION_IN_FETCH`.
    #[error(
        "mem `{mem}` would fail schema validation at `{ref_name}` — {n} violation(s); fix the remote or replay locally first",
        n = violations.len(),
    )]
    SchemaViolationInFetch {
        mem: String,
        ref_name: String,
        violations: Vec<String>,
    },
    /// `memstead_branch_reset` refused because at least one commit that
    /// would be discarded by the reset is already reachable from a
    /// `refs/remotes/*` ref (the engine's definition of "pushed").
    /// `pushed_shas` lists the offending commits. The agent's
    /// recovery is to pick a target SHA that does not strand a pushed
    /// commit, or to push the pre-reset state under a different
    /// branch name first. Typed code: `PUSHED_COMMITS_PROTECTED`.
    #[error(
        "branch_reset refused: {} pushed commit(s) would be discarded ({}); pick a target that preserves the pushed segment or push the pre-reset state under a different branch first",
        pushed_shas.len(),
        pushed_shas.join(", "),
    )]
    PushedCommitsProtected {
        mem: String,
        target_sha: String,
        pushed_shas: Vec<String>,
    },
    /// `branch_reset` refused because the live branch head no longer
    /// matches the head the caller observed (`expected_head`) — a
    /// sibling writer advanced the mem, and resetting now would discard
    /// that foreign work. Optimistic concurrency for history rewrites;
    /// the caller re-reads and re-decides. Typed code:
    /// `BRANCH_RESET_HEAD_MOVED`.
    #[error(
        "branch_reset refused: '{mem}' has advanced past the observed head (expected {expected}, live {current}) — the span now contains foreign commits; reload and review the accumulated delta instead"
    )]
    BranchResetHeadMoved {
        mem: String,
        expected: String,
        current: String,
    },
    /// `memstead_diff` (or any future ref-comparing op) received a ref
    /// that does not resolve against the workspace's mem-repo.
    /// Carries the ref string verbatim so the caller can fix the
    /// input. Typed code `UNKNOWN_REF`.
    #[error("unknown ref: {0}")]
    UnknownRef(String),
    /// A proposal merge's disposition file does not cover the brief:
    /// it lacks slots for entities the brief lists, or names entities
    /// the brief does not. Typed code `PROPOSAL_DISPOSITIONS_INCOMPLETE`;
    /// `details.missing` and `details.unexpected` list them.
    #[error(
        "the disposition file does not cover the brief of fork '{fork}'{}: re-render the brief \
         (`memstead proposal brief {fork} --out <file>`) and fill every slot",
        proposal_incomplete_summary(.missing, .unexpected)
    )]
    ProposalDispositionsIncomplete {
        fork: String,
        missing: Vec<String>,
        unexpected: Vec<String>,
    },
    /// `adopt` on an entity the target moved since the ancestor. Typed
    /// code `PROPOSAL_CONFLICT`; `details.slug` and `details.kind` name
    /// the entity and the conflict kind.
    #[error(
        "entity '{slug}' of fork '{fork}' is in conflict with the target ({kind}): `adopt` is \
         withheld; supply the merged body under `adopt_with_changes`, or reject it"
    )]
    ProposalConflict {
        fork: String,
        slug: String,
        kind: String,
    },
    /// The disposition file was rendered against a branch tip that has
    /// moved since. Typed code `PROPOSAL_STALE`; `details.side` says
    /// which branch (`target` or `fork`), `details.recorded` and
    /// `details.current` carry both shas.
    #[error(
        "the disposition file of fork '{fork}' was rendered against the {side} tip {recorded}, \
         and that branch now stands at {current}: re-render the brief (`memstead proposal \
         brief {fork} --out <file>`) and fill it again"
    )]
    ProposalStale {
        fork: String,
        side: String,
        recorded: String,
        current: String,
    },
    /// An adopted entity's last fork commit carries no `Identity:`
    /// trailer, so the merge has no proposer to record. Typed code
    /// `PROPOSAL_UNATTRIBUTED`; `details.slug` and `details.sha` name
    /// the entity and the commit.
    #[error(
        "entity '{slug}' of fork '{fork}' was last touched by commit {sha}, which carries no \
         Identity trailer: a merge never invents an author, so re-commit it on the fork under \
         an identity (`--identity`) or reject it"
    )]
    ProposalUnattributed {
        fork: String,
        slug: String,
        sha: String,
    },
    /// An adopted entity links an entity the same disposition file
    /// rejects, and the target mem holds no entity under that slug, so
    /// the merge would land the edge on a dangling stub and the target
    /// would read `UNRESOLVED_STUB` the moment the merge reported
    /// success. Typed code `PROPOSAL_LINKS_REJECTED_ENTITY`;
    /// `details.slug`, `details.rel_type` and `details.target` name the
    /// adopted entity, the edge and the rejected target.
    #[error(
        "entity '{slug}' of fork '{fork}' links '{target}' via {rel_type}, and the same file \
         rejects '{target}' while the target mem holds no entity under that slug: the merge \
         would land a dangling stub. Adopt '{target}' too, or `adopt_with_changes` '{slug}' \
         with a `relations` list that leaves the edge out, or reject '{slug}'"
    )]
    ProposalLinksRejected {
        fork: String,
        slug: String,
        rel_type: String,
        target: String,
    },
    /// `memstead_changes_since` received a `rename_similarity` value
    /// outside the allowed range. Maps to wire code `INVALID_INPUT`
    /// with `details.allowed_range: [min, max]` and
    /// `details.requested`. Promoted from the prior silent-clamp + LIMIT_CLAMPED warning so
    /// nonsense inputs surface as recoverable refusal rather than
    /// silent rounding.
    #[error("rename_similarity {requested} outside allowed range [{allowed_min}, {allowed_max}]")]
    RenameSimilarityOutOfRange {
        requested: f32,
        allowed_min: f32,
        allowed_max: f32,
    },
    /// `memstead_changes_since` / `memstead changes --since` was given a `since`
    /// commit cursor the mem's git repository can't resolve — a
    /// malformed prefix or a well-formed-but-absent 40-hex. Surfaces the
    /// `INVALID_CURSOR` code (the documented contract for this op, which
    /// the CLI previously leaked as the `MEM_ERROR` catch-all) so a
    /// sync loop branches cleanly: `INVALID_CURSOR` → re-seed from the
    /// empty-tree sentinel; `MEM_ERROR` → genuine backend fault.
    /// `details.since` carries the offending cursor untruncated.
    #[error(
        "commit cursor '{since}' is not a known commit in mem '{mem}' — pass the `head` a prior changes read returned (`memstead changes` on the command line, `memstead_changes_since` over MCP), or the empty-tree sentinel to re-seed. A mutation's `write_id` is an identity, not a cursor"
    )]
    InvalidChangesCursor { mem: String, since: String },
    /// `memstead_changes_since` / `memstead changes --since` on a
    /// folder-backed (or in-memory) mem was given a `since` that is not
    /// an RFC3339 timestamp. These backends key the change ledger off
    /// timestamps and compare lexically, so before this refusal a
    /// mutation's `write_id` — fixed-width hex that sorts below every
    /// timestamp — silently replayed the whole history. Shares the
    /// `INVALID_CURSOR` code with the git-backed variant so a sync
    /// loop's branch (`INVALID_CURSOR` → re-seed) is backend-agnostic.
    /// `details.since` carries the offending cursor untruncated.
    #[error(
        "changes cursor '{since}' is not an RFC3339 timestamp — on mem '{mem}' pass the `since` a prior changes read returned (the ledger's latest `ts`; `memstead changes` on the command line, `memstead_changes_since` over MCP), or the empty string / empty-tree sentinel to read from the beginning. A mutation's `write_id` is an identity, not a cursor"
    )]
    InvalidTimestampCursor { mem: String, since: String },
    /// `memstead review-mark set` on a folder-backed mem was given a
    /// state that is not an RFC3339 timestamp. The same code and details
    /// as a refused changes cursor, in the words of the mark: the changes
    /// read's sentence offers the empty string and the empty-tree
    /// sentinel, which read a history from its beginning and name no
    /// state a review could have covered, so a mark refuses both.
    #[error(
        "review mark '{since}' is not an RFC3339 timestamp: on mem '{mem}' pass the head `memstead review-mark list` shows for it, or the `head` a `memstead changes` read returned (a mem nothing was written to yet has no state to mark). `memstead review-mark clear` removes a mark"
    )]
    InvalidReviewMark { mem: String, since: String },
    /// `review_mark_diff` was called on a mem with no review mark set.
    /// Marklessness is a first-class, known-from-the-roster state — the
    /// diff surface refuses typed rather than silently equating "no
    /// mark" with "no changes".
    #[error(
        "mem '{mem}' has no review mark — set one first (`memstead review-mark set`), or read the full history with a changes read (`memstead changes` on the command line, `memstead_changes_since` over MCP)"
    )]
    ReviewMarkNotSet { mem: String },
    /// Mem config is missing a required field that the engine
    /// itself would normally populate (today: `version` at mem
    /// init). Surfaced on the export path — pre-fix this collapsed
    /// to `INTERNAL` with a misleading `.memstead/config.json` reference
    /// that doesn't match the mem-repo backend's blob layout.
    /// Recovery: run `memstead mem set-version <mem> <version>` to
    /// populate the field, then retry the export.
    #[error(
        "mem `{mem}` config is missing required field(s) {missing_fields:?} — \
         set via `memstead mem set-version {mem} <version>` (e.g. 0.1.0)"
    )]
    MemConfigIncomplete {
        mem: String,
        missing_fields: Vec<String>,
    },
    /// An export was asked of a mount whose storage does not exist:
    /// the branch ref, the folder or the archive file the mount names.
    /// Such a mount lists no entity, and an export of it would be an
    /// archive or a document made from nothing. `reason` is the
    /// `MOUNT_UNBACKED` warning's vocabulary (`missing_ref` /
    /// `missing_path`), `location` what the mount names. Recovery:
    /// create the mem there, point the mount at the right place, or
    /// remove the mount.
    #[error(
        "mem `{mem}` has nothing to export: its storage {location} does not exist ({reason}) \
         (the mem was never created there, or it was deleted); create it, point the mount \
         at the right place, or remove the mount"
    )]
    MountUnbacked {
        mem: String,
        reason: String,
        location: String,
    },
    /// `memstead_relate` (or a `declare_relations` entry) targeted a
    /// rel-type whose schema declares `per_edge_description:
    /// required` without supplying a description. Recovery: re-issue
    /// the call with `--description "<text>"` describing why this
    /// particular edge exists (the rel-type's name documents the
    /// kind of edge; the description documents the instance).
    #[error(
        "rel-type `{rel_type}` declares `per_edge_description: required` — \
         {from_id} → {to_id} needs a description; re-issue with \
         `--description \"<text>\"`."
    )]
    MissingRequiredDescription {
        rel_type: String,
        from_id: String,
        to_id: String,
    },
    /// `memstead_relate` (or a `declare_relations` entry) supplied a
    /// description for a rel-type whose schema declares
    /// `per_edge_description: forbidden`. Recovery: drop the
    /// `description` parameter — the rel-type's name describes the
    /// edge; per-edge text is not permitted on this rel-type.
    #[error(
        "rel-type `{rel_type}` declares `per_edge_description: forbidden` — \
         {from_id} → {to_id} cannot carry a description; drop the \
         `--description` argument."
    )]
    DescriptionNotPermitted {
        rel_type: String,
        from_id: String,
        to_id: String,
    },
    /// `memstead_relate` (or a `declare_relations` / `memstead_create`'s
    /// inline `relations:` entry) targeted a rel-type whose schema
    /// declares `manual_authoring: forbidden`. The rel-type is
    /// reserved for engine-emitted synthesis (the body-link →
    /// relation alias machinery, typically). Recovery: don't author
    /// the relation explicitly; instead author a body wiki-link
    /// `[[target]]` in the source's section content, which the
    /// engine surfaces as the appropriate alias relation
    /// automatically.
    #[error(
        "rel-type `{rel_type}` declares `manual_authoring: forbidden` — \
         {from_id} → {to_id} cannot be authored explicitly; this rel-type \
         is reserved for engine-emitted synthesis via the body-link → \
         relation alias path. {guidance}"
    )]
    RelationManualAuthoringForbidden {
        rel_type: String,
        from_id: String,
        to_id: String,
        guidance: String,
    },
    /// Full-text search is unavailable in the current engine build —
    /// `Engine::search` is callable on every target so JS / FFI
    /// consumers don't need to re-shape their call sites, but `wasm32`
    /// builds omit the tantivy index entirely (its native-only
    /// transitives — `getrandom 0.2` without `js`, `memmap2`, `rayon`,
    /// `zstd-sys` — block WASM compilation). Browser consumers route
    /// queries to the bridge's `memstead_search` endpoint. The MCP layer
    /// maps this to typed code `SEARCH_UNAVAILABLE_IN_WASM`.
    #[error(
        "full-text search is unavailable in this engine build (wasm32); \
         route search queries to the bridge's memstead_search endpoint"
    )]
    SearchUnavailable,
    /// `memstead export --format markdown --mem-name <V>` was called
    /// against a mem whose active backend doesn't support markdown
    /// regeneration in place (today: every backend other than
    /// `folder`). Pre-fix this collapsed to a silent
    /// `ExportResult { written: 0, unchanged: 0 }` masquerading as
    /// success. Recovery: use `--format mem` to produce a portable
    /// `.mem` archive, which every backend supports.
    #[error(
        "mem `{mem}` is on backend `{active_backend}`; `memstead export --format markdown` \
         is supported only on backends [{}] — use `--format mem` to produce a portable \
         `.mem` archive instead",
        supported_backends.join(", ")
    )]
    MarkdownExportUnsupportedBackend {
        mem: String,
        active_backend: String,
        supported_backends: Vec<String>,
    },
    /// A `memstead_create` / `memstead_update` `anchors[]` element was
    /// malformed — an unknown provenance class or grain, a missing artifact
    /// reference, a content hash on a class without hash semantics, or a
    /// grain the resolving medium's namespace cannot express. The whole
    /// mutation refuses and the entity is not written; the wrapped
    /// [`crate::anchor::AnchorValidationError`] carries the recovery
    /// `details` (offending field, bad value, allowed set). Typed code
    /// `INVALID_ANCHOR`.
    #[error("invalid anchor: {0}")]
    InvalidAnchor(#[from] crate::anchor::AnchorValidationError),
    /// An error raised while a batch act processed one entity: the
    /// proposal merge rehearsing an adopted body through the write
    /// gate, or any act that walks several entities and refuses on one
    /// of them. Generic by design: `entity` is the entity the act was
    /// on, in the caller's own naming (a slug, an id), `stage` is the
    /// step it was in (the proposal merge says `landing` for the fork's
    /// version and `amend` for the owner's body), and `source` is the
    /// refusal itself. The wire code stays the source's own
    /// ([`Self::code`] delegates), `details` is the source's payload
    /// with `entity` and `stage` added (a key the source already set is
    /// never overwritten), and the message is the source's under a
    /// `<entity> (<stage>): ` prefix. Built with [`Self::in_entity`].
    #[error("{entity} ({stage}): {source}")]
    InEntity {
        entity: String,
        stage: String,
        source: Box<EngineError>,
    },
}

/// `details` with `entity` and `stage` added, the payload shape of
/// [`EngineError::InEntity`]: a key the source payload already carries
/// keeps its value. A payload that is not an object (no variant renders
/// one today) is kept whole under `source_details`. Shared by the
/// engine's [`EngineError::details`] and the surfaces that build their
/// own per-variant payloads, so the wrapper adds the same two keys
/// everywhere.
pub fn scope_details_to_entity(
    details: serde_json::Value,
    entity: &str,
    stage: &str,
) -> serde_json::Value {
    let mut map = match details {
        serde_json::Value::Object(map) => map,
        serde_json::Value::Null => serde_json::Map::new(),
        other => {
            let mut map = serde_json::Map::new();
            map.insert("source_details".to_string(), other);
            map
        }
    };
    map.entry("entity")
        .or_insert_with(|| serde_json::Value::String(entity.to_string()));
    map.entry("stage")
        .or_insert_with(|| serde_json::Value::String(stage.to_string()));
    serde_json::Value::Object(map)
}

/// Typed payload for a single Write-Mem referrer in
/// [`EngineError::HasIncomingRefs`]. Captures the (from_id, rel_types,
/// mem) triple the surface envelope projects so consumers can reason
/// about the offending edges without a follow-up `memstead_entity` call.
/// The mem is always a Write-Mem — ReadOnly referrers are
/// partitioned out before this struct is constructed and surfaced via
/// the residual-stub warning channel instead.
///
/// Per-source deduplication: when one source entity has multiple
/// edges of different rel-types pointing at the deletion target, the
/// engine collapses them into a single `ReferrerInfo` whose
/// `rel_types` list carries every edge type. A prior shape
/// emitted one entry per edge, making a source-with-N-edges look
/// like N distinct referrers in the error message and structured
/// payload.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ReferrerInfo {
    pub from_id: String,
    pub rel_types: Vec<String>,
    pub mem: String,
}

/// The check a type asks for before a cited entity of it is buried
/// (`burial.cited: check`), and the standing the entity has under it:
/// one of the labels the self-check gate reports (`never_checked`,
/// `check_stale`, `check_failed`, `self_checked`, `unconfirmable`, or
/// `role_author` / `role_unspecified` for a record that was not made in
/// a checking role). Rides [`EngineError::HasIncomingRefs`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BurialCheckRefusal {
    pub check_kind: String,
    pub standing: String,
}

/// The clause a referrer refusal adds when a check would let the delete
/// bury: empty without one.
fn burial_check_clause(check: Option<&BurialCheckRefusal>) -> String {
    match check {
        Some(check) => format!(
            ", or have an identity that wrote none of it record a confirming `{}` check on its \
             current content in the role `checker` or `verifier`: this type buries a cited \
             entity on that check, and its standing is `{}`",
            check.check_kind, check.standing
        ),
        None => String::new(),
    }
}

/// Inline rendering on the text mirror. Single rel-type renders as
/// just the referring entity id; multiple rel-types append the
/// `×N [REL1, REL2]` annotation so the count and the offending
/// edge-types stay visible without parsing the structured payload.
impl fmt::Display for ReferrerInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.rel_types.len() <= 1 {
            f.write_str(&self.from_id)
        } else {
            write!(
                f,
                "{} ×{} [{}]",
                self.from_id,
                self.rel_types.len(),
                self.rel_types.join(", ")
            )
        }
    }
}

/// One body wiki-link that violates the strict wiki-link /
/// relation invariant. Surfaces inside
/// [`EngineError::WikiLinkWithoutRelation::missing`].
#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct MissingWikiLink {
    /// Section key of the entity body where the unbacked
    /// wiki-link appears.
    pub section_key: String,
    /// EntityId target of the unbacked wiki-link.
    pub target_id: String,
}

/// Inline rendering pairs the section key with the unbacked target id
/// so an agent reading only the text mirror can see both where the link
/// lives and what it points at without decoding the structured payload.
impl fmt::Display for MissingWikiLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}→{}", self.section_key, self.target_id)
    }
}

/// The clause a `PROPOSAL_DISPOSITIONS_INCOMPLETE` message carries:
/// which slots are missing, which are unexpected.
fn proposal_incomplete_summary(missing: &[String], unexpected: &[String]) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !missing.is_empty() {
        parts.push(format!("missing {}", missing.join(", ")));
    }
    if !unexpected.is_empty() {
        parts.push(format!("not in the brief {}", unexpected.join(", ")));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" ({})", parts.join("; "))
    }
}

impl EngineError {
    /// Stable, surface-independent error code token.
    ///
    /// Each surface (MCP envelope, CLI envelope) maps
    /// the variant to its wire shape; the code returned here is the
    /// canonical name agents key on. Add a new code here when a new
    /// variant lands; do not invent ad-hoc strings inside the
    /// per-surface mapping.
    pub fn code(&self) -> &'static str {
        match self {
            EngineError::DuplicateMem(_) => "DUPLICATE_MEM",
            EngineError::UnknownMem { .. } => "UNKNOWN_MEM",
            EngineError::MemUnmounted { .. } => "MEM_UNMOUNTED",
            EngineError::MemQuarantined { .. } => "MEM_QUARANTINED",
            EngineError::UnknownRef(_) => "UNKNOWN_REF",
            EngineError::ProposalDispositionsIncomplete { .. } => {
                "PROPOSAL_DISPOSITIONS_INCOMPLETE"
            }
            EngineError::ProposalConflict { .. } => "PROPOSAL_CONFLICT",
            EngineError::ProposalStale { .. } => "PROPOSAL_STALE",
            EngineError::ProposalUnattributed { .. } => "PROPOSAL_UNATTRIBUTED",
            EngineError::ProposalLinksRejected { .. } => "PROPOSAL_LINKS_REJECTED_ENTITY",
            EngineError::UnknownRemote(_) => "UNKNOWN_REMOTE",
            EngineError::RemoteUnreachable { .. } => "REMOTE_UNREACHABLE",
            EngineError::LocalDivergence { .. } => "LOCAL_DIVERGENCE",
            EngineError::NonFastForward { .. } => "NON_FAST_FORWARD",
            EngineError::LocalInvalidState { .. } => "LOCAL_INVALID_STATE",
            EngineError::SchemaViolationInFetch { .. } => "SCHEMA_VIOLATION_IN_FETCH",
            EngineError::PushedCommitsProtected { .. } => "PUSHED_COMMITS_PROTECTED",
            EngineError::BranchResetHeadMoved { .. } => "BRANCH_RESET_HEAD_MOVED",
            EngineError::ReadOnlyMount(_) => "READ_ONLY_MOUNT",
            EngineError::CheckNotGranted(_) => "CHECK_NOT_GRANTED",
            EngineError::CheckNotRecorded { .. } => "CHECK_NOT_RECORDED",
            EngineError::UnknownType { .. } => "UNKNOWN_ENTITY_TYPE",
            EngineError::InvalidTitle(_) => "INVALID_TITLE",
            EngineError::AlreadyExists { .. } => "ENTITY_ALREADY_EXISTS",
            EngineError::ConstraintUnsatisfied { .. } => "CONSTRAINT_UNSATISFIED",
            EngineError::RequiredOutgoingUnsatisfied { .. } => "MISSING_REQUIRED_OUTGOING",
            EngineError::SectionFormatRefused { violation, .. } => violation.code(),
            EngineError::NotFound { .. } => "ENTITY_NOT_FOUND",
            EngineError::HashMismatch { .. } => "HASH_MISMATCH",
            EngineError::ExpectedHashRequired { .. } => "EXPECTED_HASH_REQUIRED",
            EngineError::HasIncomingRefs { .. } => "HAS_INCOMING_REFS",
            EngineError::MemHasIncomingRefs { .. } => "MEM_HAS_INCOMING_REFS",
            EngineError::CrossMemLinkNotAllowed { .. } => "CROSS_MEM_LINK_NOT_ALLOWED",
            EngineError::CrossMemTargetNotFound { .. } => "CROSS_MEM_TARGET_NOT_FOUND",
            EngineError::EntityIdMissingMem { .. } => "ENTITY_ID_MISSING_MEM",
            EngineError::CrossMemEdgeNotDeclared { .. } => "CROSS_MEM_EDGE_NOT_DECLARED",
            EngineError::RepairNotNeeded { .. } => "REPAIR_NOT_NEEDED",
            EngineError::RenameNoOp { .. } => "RENAME_NO_OP",
            EngineError::RetypeRefused { problems, .. } => {
                // A section-map defect dominates: until the keys land where
                // the target declares them, nothing else about the sections
                // can be judged, and the missing-required findings it causes
                // ride along in `details.problems`.
                if problems.iter().any(|p| p.code() == "UNKNOWN_SECTION") {
                    return "UNKNOWN_SECTION";
                }
                let first = problems.first().map(|p| p.code());
                match first {
                    Some(code) if problems.iter().all(|p| p.code() == code) => code,
                    _ => "RETYPE_REFUSED",
                }
            }
            EngineError::RetypeNoOp { .. } => "RETYPE_NO_OP",
            EngineError::InvalidCheckFinding { .. } => crate::check::INVALID_CHECK_FINDING_CODE,
            EngineError::RetypeReferrerUnprobeable { .. } => "RETYPE_REFERRER_UNPROBEABLE",
            EngineError::EmptyUpdate { .. } => "EMPTY_UPDATE",
            EngineError::RenameBlockedByCrossMemPolicy { .. } => {
                "RENAME_BLOCKED_BY_CROSS_MEM_POLICY"
            }
            EngineError::RenamePartialFailure { .. } => "RENAME_PARTIAL_FAILURE",
            EngineError::CommitNotApplied { .. } => "COMMIT_NOT_APPLIED",
            EngineError::StaleView { .. } => "MEM_VIEW_STALE",
            EngineError::WriteLockTimeout { .. } => "WRITE_LOCK_TIMEOUT",
            EngineError::RelationHasBodyLinks { .. } => "RELATION_HAS_BODY_LINKS",
            EngineError::WikiLinkWithoutRelation { .. } => "WIKILINK_WITHOUT_RELATION",
            EngineError::StubCannotRelate { .. } => "STUB_CANNOT_RELATE",
            EngineError::StubNotUpdatable { .. } => "STUB_NOT_UPDATABLE",
            EngineError::StubNotRenamable { .. } => "STUB_NOT_RENAMABLE",
            EngineError::EntityBuried { .. } => "ENTITY_BURIED",
            EngineError::BoundExceeded { .. } => "BOUND_EXCEEDED",
            EngineError::InvalidSuccessor { .. } => "INVALID_SUCCESSOR",
            EngineError::InvalidEntityId { .. } => "INVALID_ENTITY_ID",
            EngineError::EntityIdTooLong { .. } => "INVALID_ENTITY_ID",
            EngineError::InvalidWikiLinkTarget { .. } => "INVALID_WIKI_LINK_TARGET",
            EngineError::InvalidWikiLinkMem { .. } => "INVALID_MEM_NAME",
            EngineError::ConflictingSectionModes { .. } => "CONFLICTING_SECTION_MODES",
            EngineError::RelationshipCycle { .. } => "RELATIONSHIP_CYCLE",
            EngineError::SetAndUnsetConflict { .. } => "SET_AND_UNSET_CONFLICT",
            EngineError::RequiredFieldUnset { .. } => "REQUIRED_FIELD_UNSET",
            EngineError::MissingRequiredSection { .. } => "MISSING_REQUIRED_SECTION",
            EngineError::PatchSectionEmpty { .. } => "PATCH_SECTION_EMPTY",
            EngineError::PatchOldNotFound { .. } => "PATCH_OLD_NOT_FOUND",
            EngineError::UnterminatedFenceInStoredBody { .. } => {
                "UNTERMINATED_FENCE_IN_STORED_BODY"
            }
            EngineError::Validation(v) => v.code(),
            EngineError::ParseAfterWrite(_) => "PARSE_ERROR",
            EngineError::Parse(_) => "PARSE_ERROR",
            // The one storage condition that has a code of its own,
            // also where a path did not name the mem beside it.
            EngineError::Backend(BackendError::CommitNotApplied { .. }) => "COMMIT_NOT_APPLIED",
            EngineError::Backend(_) => "MEM_ERROR",
            EngineError::SchemaNotFound { .. } => "SCHEMA_NOT_FOUND",
            EngineError::SchemaNotWhereTheMemLives { .. } => "SCHEMA_NOT_FOUND",
            EngineError::SchemaLoadFailed { .. } => "SCHEMA_LOAD_FAILED",
            EngineError::EmbeddedSchemaInvalid { .. } => "EMBEDDED_SCHEMA_INVALID",
            EngineError::SchemaPackageInvalid { .. } => "SCHEMA_VALIDATION_FAILED",
            EngineError::SchemaResolverInit(_) => "SCHEMA_RESOLVER_INIT_FAILED",
            EngineError::Mem(_) => "MEM_ERROR",
            EngineError::MemNameCollision { .. } => "MEM_NAME_COLLISION",
            EngineError::ProcessMemNotEligible { .. } => "PROCESS_MEM_NOT_ELIGIBLE",
            EngineError::InvalidInput(_) => "INVALID_INPUT",
            EngineError::NoWritableMem => "NO_WRITABLE_MEM",
            EngineError::AnchorsSidecarUnreadable { .. } => "ANCHORS_SIDECAR_UNREADABLE",
            EngineError::AmbiguousQuery { .. } => "AMBIGUOUS_QUERY",
            EngineError::ContextNotComputable { .. } => "CONTEXT_NOT_COMPUTABLE",
            EngineError::MemNotReadOnly { .. } => "MEM_NOT_READ_ONLY",
            EngineError::NotGitBacked { .. } => "INVALID_INPUT",
            EngineError::TemplateIdentityMismatch { .. } => "INVALID_INPUT",
            EngineError::ChunkOutOfRange { .. } => "CHUNK_OUT_OF_RANGE",
            EngineError::InvalidSchemaPin { .. } => "INVALID_INPUT",
            EngineError::UnsupportedWorkspaceShape { .. } => "UNSUPPORTED_WORKSPACE_SHAPE",
            EngineError::AmbiguousMem { .. } => "AMBIGUOUS_MEM",
            EngineError::UnknownTypes { .. } => "UNKNOWN_ENTITY_TYPE",
            EngineError::UnknownSchema { .. } => "SCHEMA_NOT_FOUND",
            EngineError::InvalidTargetSchema { .. } => "INVALID_INPUT",
            EngineError::MergeConflictUnsupportedBackend { .. } => {
                "CONFLICT_RESOLVE_UNSUPPORTED_BACKEND"
            }
            EngineError::NotConflicted { .. } => "NOT_CONFLICTED",
            EngineError::ConflictNotTimestampOnly { .. } => "CONFLICT_NOT_TIMESTAMP_ONLY",
            EngineError::RenameSimilarityOutOfRange { .. } => "INVALID_INPUT",
            EngineError::InvalidChangesCursor { .. } => "INVALID_CURSOR",
            EngineError::InvalidTimestampCursor { .. } => "INVALID_CURSOR",
            EngineError::InvalidReviewMark { .. } => "INVALID_CURSOR",
            EngineError::ReviewMarkNotSet { .. } => "REVIEW_MARK_NOT_SET",
            EngineError::MemConfigIncomplete { .. } => "MEM_CONFIG_INCOMPLETE",
            EngineError::MountUnbacked { .. } => "MOUNT_UNBACKED",
            EngineError::MissingRequiredDescription { .. } => "MISSING_REQUIRED_DESCRIPTION",
            EngineError::DescriptionNotPermitted { .. } => "DESCRIPTION_NOT_PERMITTED",
            EngineError::RelationManualAuthoringForbidden { .. } => {
                "RELATION_MANUAL_AUTHORING_FORBIDDEN"
            }
            EngineError::SearchUnavailable => "SEARCH_UNAVAILABLE_IN_WASM",
            EngineError::MarkdownExportUnsupportedBackend { .. } => {
                "MARKDOWN_EXPORT_UNSUPPORTED_BACKEND"
            }
            EngineError::InvalidAnchor(_) => crate::anchor::INVALID_ANCHOR_CODE,
            EngineError::InEntity { source, .. } => source.code(),
        }
    }

    /// Wrap `self` as the refusal a batch act met on `entity` during
    /// `stage`: the code and payload stay this error's, with the entity
    /// and the stage added (see [`EngineError::InEntity`]).
    pub fn in_entity(self, entity: impl Into<String>, stage: impl Into<String>) -> Self {
        EngineError::InEntity {
            entity: entity.into(),
            stage: stage.into(),
            source: Box::new(self),
        }
    }

    /// Variant-specific recovery payload, rendered as a structured
    /// JSON object that surfaces under `error.details` in MCP /
    /// CLI envelopes.
    ///
    /// Pre-fix the
    /// batch-update per-item envelope (`batch_error_envelope`)
    /// shipped `{}` for every typed code except `Validation`, while
    /// the singleton-call surfaces (`CliError::from_engine_op`,
    /// `memstead-mcp`'s `engine_err_unified`) populated structured
    /// payloads per-variant. Two envelopes, two details paths —
    /// agents' "fix from `details`" recovery loop worked
    /// differently in batch vs singleton mode. The centralised
    /// helper here gives both surfaces one source of truth.
    ///
    /// Returns an empty object for variants whose recovery payload
    /// is the message text alone (no structured fields beyond
    /// `code` + `message`).
    /// The error as a condition carried inside a successful response: its
    /// code beside its own payload keys.
    pub fn as_condition(&self) -> serde_json::Value {
        let mut v = self.details();
        if let Some(obj) = v.as_object_mut() {
            obj.insert("code".into(), serde_json::json!(self.code()));
        }
        v
    }

    pub fn details(&self) -> serde_json::Value {
        match self {
            EngineError::RetypeRefused {
                id,
                from_type,
                to_type,
                problems,
                target_sections,
                target_catch_all,
                proposed_section_map,
            } => serde_json::json!({
                "id": id,
                "from_type": from_type,
                "to_type": to_type,
                "problems": problems
                    .iter()
                    .map(|p| {
                        let mut v = serde_json::to_value(p).unwrap_or(serde_json::Value::Null);
                        if let Some(obj) = v.as_object_mut() {
                            obj.insert("code".into(), serde_json::json!(p.code()));
                            obj.insert("message".into(), serde_json::json!(p.message()));
                        }
                        v
                    })
                    .collect::<Vec<_>>(),
                "target_sections": target_sections,
                "target_catch_all": target_catch_all,
                "proposed_section_map": proposed_section_map,
            }),
            EngineError::RetypeNoOp { id, entity_type } => {
                serde_json::json!({ "id": id, "entity_type": entity_type })
            }
            EngineError::InvalidCheckFinding { reason } => serde_json::json!({
                "reason": reason,
                "shape": crate::check::CheckFinding::SHAPE,
            }),
            EngineError::RetypeReferrerUnprobeable { id, mem, reason } => {
                serde_json::json!({ "id": id, "mem": mem, "reason": reason })
            }
            EngineError::NotFound { id, suggestions } => serde_json::json!({
                "id": id,
                "suggestions": suggestions,
            }),
            EngineError::AlreadyExists {
                id,
                existing_title,
                existing_is_stub,
            } => serde_json::json!({
                "id": id,
                "existing_title": existing_title,
                "existing_is_stub": existing_is_stub,
            }),
            EngineError::MemQuarantined {
                mem,
                reason_code,
                reason_message,
            } => serde_json::json!({
                "mem": mem,
                "reason_code": reason_code,
                "reason_message": reason_message,
            }),
            EngineError::ConstraintUnsatisfied {
                entity_type,
                entity_id,
                violations,
            } => serde_json::json!({
                "entity_type": entity_type,
                "entity_id": entity_id,
                "violations": violations,
            }),
            EngineError::RequiredOutgoingUnsatisfied {
                entity_type,
                entity_id,
                missing,
            } => serde_json::json!({
                "entity_type": entity_type,
                "entity_id": entity_id,
                "missing": missing,
            }),
            EngineError::SectionFormatRefused {
                entity_type,
                entity_id,
                violation,
            } => {
                let mut v = serde_json::to_value(violation).unwrap_or_default();
                if let Some(obj) = v.as_object_mut() {
                    obj.insert("entity_type".into(), serde_json::json!(entity_type));
                    obj.insert("entity_id".into(), serde_json::json!(entity_id));
                }
                v
            }
            EngineError::RepairNotNeeded { id, recovery } => {
                serde_json::json!({ "id": id, "recovery": recovery })
            }
            // Same shape the full MCP singleton envelope ships for
            // UNKNOWN_ENTITY_TYPE — keeps the centralised helper (and
            // every consumer: batch envelopes, the integrity linter)
            // aligned with the wire payload agents already decode.
            EngineError::UnknownType {
                name,
                schema_ref,
                declared,
                suggestion,
            } => serde_json::json!({
                "name": name,
                "schema_ref": schema_ref,
                "declared": declared,
                "suggestion": suggestion,
            }),
            EngineError::ExpectedHashRequired { id } => serde_json::json!({
                "field": "expected_hash",
                "id": id,
            }),
            EngineError::HashMismatch {
                id,
                current,
                is_stub,
            } => serde_json::json!({
                "id": id,
                "current": current,
                "is_stub": is_stub,
            }),
            EngineError::HasIncomingRefs {
                id,
                referrers,
                burial_check,
            } => {
                let referrers_json: Vec<_> = referrers
                    .iter()
                    .map(|r| {
                        serde_json::json!({
                            "from_id": r.from_id,
                            "rel_types": r.rel_types,
                            "mem": r.mem,
                            // Only a Write-Mem referrer blocks a delete; a
                            // read-only one demotes the target to a stub.
                            "capability": "write",
                        })
                    })
                    .collect();
                let mut details = serde_json::json!({ "id": id, "referrers": referrers_json });
                // Present only where the type buries a cited entity on
                // a check that does not stand: the kind to record and
                // the standing it has now.
                if let Some(check) = burial_check {
                    details["burial_check"] = serde_json::json!({
                        "check_kind": check.check_kind,
                        "standing": check.standing,
                    });
                }
                details
            }
            EngineError::MemHasIncomingRefs { mem, referrers } => {
                let referrers_json: Vec<_> = referrers
                    .iter()
                    .map(|r| {
                        serde_json::json!({
                            "from_id": r.from_id,
                            "rel_types": r.rel_types,
                            "mem": r.mem,
                        })
                    })
                    .collect();
                serde_json::json!({ "mem": mem, "referrers": referrers_json })
            }
            EngineError::WikiLinkWithoutRelation { from_id, missing } => serde_json::json!({
                "from_id": from_id,
                "missing": missing,
            }),
            EngineError::RelationHasBodyLinks {
                from_id,
                to_id,
                rel_type,
                body_links,
            } => {
                serde_json::json!({
                    "from_id": from_id,
                    "to_id": to_id,
                    "rel_type": rel_type,
                    "body_links": body_links,
                })
            }
            EngineError::InvalidEntityId { id, reason } => {
                serde_json::json!({ "id": id, "reason": reason })
            }
            EngineError::EntityIdTooLong { id, length, max } => serde_json::json!({
                "id": id,
                "reason": "too_long",
                "length": length,
                "max": max,
            }),
            EngineError::InvalidWikiLinkTarget {
                raw,
                suggested,
                section,
                link_source,
                reason,
            } => {
                // Surface
                // the slug-form retry under `proposed_slug`, mirroring the
                // title gate's `INVALID_TITLE` recovery key, so an agent
                // that wrote `[[Idempotency]]` finds `idempotency` under
                // the same field it already knows. `suggested` is the
                // general hint and is sometimes a colon-form
                // (`mem:slug`) for the ambiguous-grammar case — only
                // promote it to `proposed_slug` when it's a bare slug.
                let proposed_slug = suggested
                    .as_ref()
                    .filter(|s| !s.contains(':') && !s.contains("--"));
                serde_json::json!({
                    "raw": raw,
                    "suggested": suggested,
                    "proposed_slug": proposed_slug,
                    "section": section,
                    "source": link_source,
                    "reason": reason,
                })
            }
            EngineError::InvalidWikiLinkMem {
                raw,
                section,
                reason,
            } => {
                serde_json::json!({ "raw": raw, "section": section, "reason": reason })
            }
            EngineError::ConflictingSectionModes { section, modes } => {
                serde_json::json!({ "section": section, "modes": modes })
            }
            EngineError::SetAndUnsetConflict { keys } => serde_json::json!({ "keys": keys }),
            EngineError::RequiredFieldUnset {
                field,
                entity_type,
                field_description,
                enum_values,
                type_write_rules,
                // `on_create` is a prose-dispatch
                // discriminator only; agents branch on the typed
                // `REQUIRED_FIELD_UNSET` code, not on this field.
                on_create: _,
                missing,
            } => {
                // `details.missing[]` carries every required-no-
                // default field unset on the create path so an
                // agent fixes the whole set in one retry. Each
                // entry echoes the type-level `write_rules` for
                // self-containment. Empty on the unset path.
                let missing_json: Vec<_> = missing
                    .iter()
                    .map(|m| {
                        serde_json::json!({
                            "field": m.key,
                            "description": m.description,
                            "enum_values": m.enum_values,
                            "write_rules": type_write_rules,
                        })
                    })
                    .collect();
                serde_json::json!({
                    "field": field,
                    "entity_type": entity_type,
                    "field_description": field_description,
                    "enum_values": enum_values,
                    "type_write_rules": type_write_rules,
                    "missing": missing_json,
                })
            }
            EngineError::MissingRequiredSection {
                entity_type,
                missing_count,
                sections,
                type_guidance,
                pre_announced_missing_fields,
            } => {
                let sections_json: Vec<_> = sections
                    .iter()
                    .map(|s| {
                        serde_json::json!({
                            "entity_type": s.entity_type,
                            "key": s.key,
                            "heading": s.heading,
                            "write_rules": s.write_rules,
                        })
                    })
                    .collect();
                let mut details = serde_json::json!({
                    "entity_type": entity_type,
                    "missing_count": missing_count,
                    "sections": sections_json,
                    "type_guidance": type_guidance,
                });
                // Cross-gate pre-announcement rides additionally and
                // only when non-empty: the established payload above
                // keeps its exact shape, and a single-gate refusal
                // stays byte-identical to the pre-announcement-free
                // form. Element shape mirrors `REQUIRED_FIELD_UNSET`'s
                // `details.missing[]` so one decoder reads both.
                if !pre_announced_missing_fields.is_empty() {
                    let type_rules = type_guidance.get(entity_type).cloned().unwrap_or_default();
                    let missing_json: Vec<_> = pre_announced_missing_fields
                        .iter()
                        .map(|m| {
                            serde_json::json!({
                                "field": m.key,
                                "description": m.description,
                                "enum_values": m.enum_values,
                                "write_rules": type_rules,
                            })
                        })
                        .collect();
                    details["pre_announced"] = serde_json::json!({
                        "required_field_unset": { "missing": missing_json }
                    });
                }
                details
            }
            EngineError::PatchSectionEmpty { section } => serde_json::json!({ "section": section }),
            EngineError::PatchOldNotFound {
                section,
                current_content,
                truncated,
                found_in_sections,
            } => {
                serde_json::json!({
                    "section": section,
                    "current_content": current_content,
                    "truncated": truncated,
                    "found_in_sections": found_in_sections,
                })
            }
            EngineError::RelationshipCycle {
                rel_type,
                from,
                to,
                existing_path,
                path_truncated,
                acyclic_set,
                existing_path_rel_types,
            } => {
                let path_json: Vec<_> = existing_path.iter().map(|id| id.to_string()).collect();
                let mut d = serde_json::json!({
                    "rel_type": rel_type,
                    "from": from.to_string(),
                    "to": to.to_string(),
                    "existing_path": path_json,
                    "path_truncated": path_truncated,
                });
                // Additive: only set refusals carry the set echo and
                // the per-hop rel-types; single-rel-type refusals stay
                // byte-identical.
                if let Some(set) = acyclic_set {
                    d["acyclic_set"] = serde_json::json!(set);
                }
                if let Some(rels) = existing_path_rel_types {
                    d["existing_path_rel_types"] = serde_json::json!(rels);
                }
                d
            }
            EngineError::CrossMemLinkNotAllowed { from_mem, to_mem } => {
                serde_json::json!({ "from_mem": from_mem, "to_mem": to_mem })
            }
            EngineError::EmptyUpdate { id } => {
                serde_json::json!({
                    "id": id,
                    "recognised_keys": RECOGNISED_MUTATION_KEYS,
                })
            }
            EngineError::RenameBlockedByCrossMemPolicy {
                from_mem,
                blocked_referrers,
            } => {
                let entries: Vec<_> = blocked_referrers
                    .iter()
                    .map(|r| {
                        serde_json::json!({
                            "from_mem": r.from_mem,
                            "to_mem": r.to_mem,
                            "count": r.count,
                        })
                    })
                    .collect();
                serde_json::json!({
                    "from_mem": from_mem,
                    "blocked_referrers": entries,
                })
            }
            EngineError::CrossMemTargetNotFound {
                target_id,
                target_mem,
            } => {
                serde_json::json!({ "target_id": target_id, "target_mem": target_mem })
            }
            EngineError::EntityIdMissingMem { id, candidates } => serde_json::json!({
                "id": id,
                "candidates": candidates,
                "hint": if candidates.is_empty() {
                    "write the id as `<mem>--<slug>`; no mounted mem carries this slug".to_string()
                } else {
                    format!("retry with one of the candidates: {}", candidates.join(", "))
                },
            }),
            EngineError::UnterminatedFenceInStoredBody {
                id,
                section,
                fence,
                swallowed,
            } => serde_json::json!({
                "id": id,
                "section": section,
                "fence": fence,
                "swallowed_sections": swallowed,
                "expected": format!(
                    "supply `sections` with a corrected body for '{section}': lift the swallowed \
                     content back into its own sections and close the fence"
                ),
            }),
            EngineError::Validation(v) => v.details(),
            EngineError::MissingRequiredDescription {
                rel_type,
                from_id,
                to_id,
            } => {
                serde_json::json!({
                    "rel_type": rel_type,
                    "from_id": from_id,
                    "to_id": to_id,
                })
            }
            EngineError::DescriptionNotPermitted {
                rel_type,
                from_id,
                to_id,
            } => {
                serde_json::json!({
                    "rel_type": rel_type,
                    "from_id": from_id,
                    "to_id": to_id,
                })
            }
            EngineError::RelationManualAuthoringForbidden {
                rel_type,
                from_id,
                to_id,
                guidance,
            } => serde_json::json!({
                "rel_type": rel_type,
                "from_id": from_id,
                "to_id": to_id,
                "guidance": guidance,
            }),
            EngineError::MarkdownExportUnsupportedBackend {
                mem,
                active_backend,
                supported_backends,
            } => serde_json::json!({
                "mem": mem,
                "active_backend": active_backend,
                "supported_backends": supported_backends,
            }),
            EngineError::ReviewMarkNotSet { mem } => serde_json::json!({ "mem": mem }),
            EngineError::ProposalDispositionsIncomplete {
                fork,
                missing,
                unexpected,
            } => serde_json::json!({
                "fork": fork,
                "missing": missing,
                "unexpected": unexpected,
            }),
            EngineError::ProposalConflict { fork, slug, kind } => serde_json::json!({
                "fork": fork,
                "slug": slug,
                "kind": kind,
            }),
            EngineError::ProposalStale {
                fork,
                side,
                recorded,
                current,
            } => serde_json::json!({
                "fork": fork,
                "side": side,
                "recorded": recorded,
                "current": current,
            }),
            EngineError::ProposalUnattributed { fork, slug, sha } => serde_json::json!({
                "fork": fork,
                "slug": slug,
                "sha": sha,
            }),
            EngineError::ProposalLinksRejected {
                fork,
                slug,
                rel_type,
                target,
            } => serde_json::json!({
                "fork": fork,
                "slug": slug,
                "rel_type": rel_type,
                "target": target,
            }),
            EngineError::InvalidChangesCursor { mem, since } => serde_json::json!({
                "mem": mem,
                "since": since,
            }),
            EngineError::SchemaNotFound {
                mem,
                pin,
                sources,
                install_hint,
            } => {
                let mut details = serde_json::json!({
                    "pin": pin,
                    "sources": sources,
                });
                // A ref resolved for no mem carries no mem.
                if !mem.is_empty() {
                    details["mem"] = serde_json::json!(mem);
                }
                if let Some(path) = install_hint {
                    details["install_hint"] = if path == SCHEMA_INSTALL_PACKAGE_UNKNOWN {
                        serde_json::json!({
                            "command": format!("memstead schema install {path}"),
                        })
                    } else {
                        serde_json::json!({
                            "authoring_package": path,
                            "command": format!("memstead schema install {path}"),
                        })
                    };
                }
                details
            }
            EngineError::SchemaNotWhereTheMemLives { mem, pin, gitdir } => serde_json::json!({
                "mem": mem,
                "pin": pin,
                "sources": [],
                "mem_git_directory": gitdir,
            }),
            EngineError::SchemaPackageInvalid {
                name,
                version,
                message,
            } => serde_json::json!({
                "schema": format!("{name}@{version}"),
                "error": message,
            }),
            EngineError::InvalidAnchor(e) => {
                serde_json::Value::Object(e.detail().into_iter().collect::<serde_json::Map<_, _>>())
            }
            EngineError::ProcessMemNotEligible {
                mem,
                process_mem,
                reason,
                schema,
            } => serde_json::json!({
                "mem": mem,
                "process_mem": process_mem,
                "reason": reason,
                "schema": schema,
                "expected_schema": format!("{}@*", crate::binding_run::PROCESS_MEM_SCHEMA_NAME),
            }),
            EngineError::InEntity {
                entity,
                stage,
                source,
            } => scope_details_to_entity(source.details(), entity, stage),
            // The payloads below were built by hand in both surface
            // mappers until the error-payload plan moved them here; each
            // carries every key either surface served.
            EngineError::DuplicateMem(name) => serde_json::json!({ "name": name }),
            EngineError::UnknownMem {
                name,
                known_mems,
                writable_mems,
            } => serde_json::json!({
                "name": name,
                "known_mems": known_mems,
                "writable_mems": writable_mems,
            }),
            EngineError::UnknownTypes {
                schema_ref,
                unknown,
                declared,
            } => serde_json::json!({
                "schema_ref": schema_ref,
                "unknown": unknown,
                "declared": declared,
            }),
            EngineError::UnknownSchema { name, available } => serde_json::json!({
                "name": name,
                "available": available,
            }),
            EngineError::InvalidTargetSchema { raw, reason } => serde_json::json!({
                "target_schema": raw,
                "reason": reason,
            }),
            EngineError::MemUnmounted { mem } => serde_json::json!({ "mem": mem }),
            EngineError::ReadOnlyMount(mem) => serde_json::json!({ "mem": mem }),
            EngineError::CheckNotGranted(mem) => serde_json::json!({ "mem": mem }),
            EngineError::CheckNotRecorded { reason } => serde_json::json!({ "reason": reason }),
            EngineError::InvalidTitle(slug_err) => {
                let reason = slug_err.reason();
                match slug_err {
                    SlugError::IdTooLong { input, length, max } => serde_json::json!({
                        "reason": reason,
                        "input": input,
                        "length": length,
                        "max": max,
                    }),
                    SlugError::TitleEmpty { input } => serde_json::json!({
                        "reason": reason,
                        "input": input,
                    }),
                    SlugError::TitleHasControlChars {
                        input,
                        control_chars,
                        proposed_slug,
                    } => serde_json::json!({
                        "reason": reason,
                        "input": input,
                        "control_chars": control_chars
                            .iter()
                            .map(|c| c.escape_default().to_string())
                            .collect::<Vec<_>>(),
                        "proposed_slug": proposed_slug,
                    }),
                }
            }
            EngineError::CrossMemEdgeNotDeclared {
                source_schema,
                target_schema,
                rel_type,
                from_id,
                to_id,
            } => serde_json::json!({
                "source_schema": source_schema,
                "target_schema": target_schema,
                "rel_type": rel_type,
                "from_id": from_id,
                "to_id": to_id,
            }),
            EngineError::RenameNoOp { id, new_title } => serde_json::json!({
                "id": id,
                "new_title": new_title,
            }),
            EngineError::RenamePartialFailure {
                committed_mems,
                failed_mem,
                failure_cause,
                mems,
            } => serde_json::json!({
                "committed_mems": committed_mems,
                "failed_mem": failed_mem,
                "failure_cause": failure_cause,
                "mems": mems,
            }),
            EngineError::CommitNotApplied { mem, detail } => serde_json::json!({
                "mem": mem,
                "detail": detail,
            }),
            EngineError::StaleView { mem, cause, detail } => serde_json::json!({
                "mem": mem,
                "cause": cause.as_str(),
                "detail": detail,
            }),
            EngineError::WriteLockTimeout { mem, waited_ms } => serde_json::json!({
                "mem": mem,
                "waited_ms": waited_ms,
            }),
            EngineError::StubCannotRelate { id }
            | EngineError::StubNotUpdatable { id }
            | EngineError::StubNotRenamable { id }
            | EngineError::NotConflicted { id } => serde_json::json!({ "id": id }),
            EngineError::BoundExceeded { details, .. } => details.clone(),
            EngineError::InvalidSuccessor { id, refused, .. } => serde_json::json!({
                "id": id,
                "refused": refused,
            }),
            EngineError::EntityBuried {
                id,
                buried_at,
                note,
            } => serde_json::json!({
                "id": id,
                "buried_at": buried_at,
                "note": note,
                "restore": "create the entity again under the same title",
            }),
            EngineError::ConflictNotTimestampOnly { id, key, section } => {
                let mut d = serde_json::json!({ "id": id });
                if let Some(k) = key {
                    d["key"] = serde_json::json!(k);
                }
                if let Some(s) = section {
                    d["section"] = serde_json::json!(s);
                }
                d
            }
            EngineError::ParseAfterWrite(detail)
            | EngineError::SchemaResolverInit(detail)
            | EngineError::Mem(detail) => serde_json::json!({ "detail": detail }),
            EngineError::Parse(inner) => serde_json::json!({ "detail": inner.to_string() }),
            EngineError::Backend(inner) => serde_json::json!({ "detail": inner.to_string() }),
            EngineError::EmbeddedSchemaInvalid { mem, pin, reason } => serde_json::json!({
                "mem": mem,
                "schema": pin,
                "error": reason,
            }),
            EngineError::SchemaLoadFailed {
                mem,
                package,
                location,
                fault,
            } => {
                let mut details = serde_json::json!({
                    "package": package,
                    "location": location,
                    "fault": fault,
                });
                if let Some(mem) = mem {
                    details["mem"] = serde_json::json!(mem);
                }
                details
            }
            EngineError::MemNameCollision {
                name,
                source_origin,
            } => serde_json::json!({
                "name": name,
                "source": source_origin,
            }),
            EngineError::InvalidInput(message) => serde_json::json!({ "message": message }),
            EngineError::MergeConflictUnsupportedBackend { mem } => {
                serde_json::json!({ "mem": mem })
            }
            EngineError::UnknownRemote(remote) => serde_json::json!({ "remote": remote }),
            EngineError::RemoteUnreachable {
                remote,
                url,
                detail,
            } => serde_json::json!({ "remote": remote, "url": url, "detail": detail }),
            EngineError::LocalDivergence { mem, remote_ref } => serde_json::json!({
                "mem": mem,
                "remote_ref": remote_ref,
            }),
            EngineError::NonFastForward { mem, remote } => serde_json::json!({
                "mem": mem,
                "remote": remote,
            }),
            EngineError::LocalInvalidState {
                mem,
                remote,
                detail,
            } => serde_json::json!({
                "mem": mem,
                "remote": remote,
                "detail": detail,
            }),
            EngineError::SchemaViolationInFetch {
                mem,
                ref_name,
                violations,
            } => serde_json::json!({
                "mem": mem,
                "ref": ref_name,
                "violations": violations,
            }),
            EngineError::PushedCommitsProtected {
                mem,
                target_sha,
                pushed_shas,
            } => serde_json::json!({
                "mem": mem,
                "target_sha": target_sha,
                "pushed_shas": pushed_shas,
            }),
            EngineError::BranchResetHeadMoved {
                mem,
                expected,
                current,
            } => serde_json::json!({
                "mem": mem,
                "expected": expected,
                "current": current,
            }),
            EngineError::UnknownRef(raw) => serde_json::json!({ "ref": raw }),
            EngineError::RenameSimilarityOutOfRange {
                requested,
                allowed_min,
                allowed_max,
            } => serde_json::json!({
                "field": "rename_similarity",
                "requested": requested,
                "allowed_range": [allowed_min, allowed_max],
            }),
            EngineError::InvalidTimestampCursor { mem, since } => serde_json::json!({
                "mem": mem,
                "since": since,
            }),
            EngineError::InvalidReviewMark { mem, since } => serde_json::json!({
                "mem": mem,
                "since": since,
            }),
            EngineError::MemConfigIncomplete {
                mem,
                missing_fields,
            } => serde_json::json!({
                "mem": mem,
                "missing_fields": missing_fields,
                "set_via": format!("memstead mem set-version {mem} <version>"),
            }),
            EngineError::MountUnbacked {
                mem,
                reason,
                location,
            } => serde_json::json!({
                "mem": mem,
                "reason": reason,
                "location": location,
            }),
            EngineError::SearchUnavailable | EngineError::NoWritableMem => serde_json::json!({}),
            EngineError::AmbiguousMem { mems } => serde_json::json!({ "mems": mems }),
            EngineError::AnchorsSidecarUnreadable { mem, reason } => serde_json::json!({
                "mem": mem,
                "reason": reason,
            }),
            EngineError::AmbiguousQuery { query, candidates } => serde_json::json!({
                "query": query,
                "candidates": candidates,
            }),
            EngineError::ContextNotComputable { id } => serde_json::json!({ "id": id }),
            EngineError::MemNotReadOnly { mem } => serde_json::json!({ "mem": mem }),
            EngineError::NotGitBacked { mem, operation } => {
                serde_json::json!({ "mem": mem, "operation": operation })
            }
            EngineError::UnsupportedWorkspaceShape { path } => serde_json::json!({ "path": path }),
            EngineError::InvalidSchemaPin {
                pin,
                reason,
                available,
            } => serde_json::json!({ "pin": pin, "reason": reason, "available": available }),
            EngineError::ChunkOutOfRange { chunk, total } => {
                serde_json::json!({ "chunk": chunk, "total": total })
            }
            EngineError::TemplateIdentityMismatch {
                id,
                field,
                template,
                current,
            } => serde_json::json!({
                "id": id,
                "field": field,
                "template": template,
                "current": current,
            }),
        }
    }

    /// Render rich, fully-inlined recovery prose for the agent-visible
    /// text channel.
    ///
    /// Warnings
    /// already render their structured payload inline via
    /// `WarningHint::Display`; pre-fix errors with rich payloads
    /// collapsed to `Display` plus `format_inline_list_overflow`'s
    /// "+N more — see details.X" pointer pointing at a structured
    /// channel the agent's MCP client doesn't surface to the model.
    /// This method gives errors the same prose-rich rendering warnings
    /// have, so `result.content[0].text` is self-recoverable.
    ///
    /// Variants whose `Display` already inlines every recovery field
    /// (no truncation, no "see details" pointer) inherit the default
    /// trait impl — they just `to_string()`. Override only the
    /// variants that need richer rendering than `Display` provides.
    ///
    /// The structured `details()` channel is unchanged; consumers
    /// branching on `code` continue to receive the typed shape. The
    /// `Display` impl stays terse for logs, tracing, panic messages,
    /// and other non-agent consumers.
    pub fn prose_render(&self) -> String {
        match self {
            // The writable mems are the recovery set for a call that
            // writes; the text channel names them as the overview and
            // health refusals always did.
            // The ids that look like the one asked for, inline, so a reader
            // of the text channel alone can retry.
            EngineError::NotFound { suggestions, .. } if !suggestions.is_empty() => {
                format!("{self}. Did you mean: {}", suggestions.join(", "))
            }
            EngineError::UnknownMem { writable_mems, .. } if !writable_mems.is_empty() => {
                format!("{self}. Writable mems: [{}]", writable_mems.join(", "))
            }
            // The echoed conforming `example` is the highest-leverage
            // part of a format refusal — inline it on the text channel
            // too, not only under `details.example`.
            EngineError::SectionFormatRefused { violation, .. } => {
                let base = self.to_string();
                match violation.example() {
                    Some(example) => {
                        format!("{base}\nA conforming example:\n{}", example.trim_end())
                    }
                    None => base,
                }
            }
            EngineError::HasIncomingRefs {
                id,
                referrers,
                burial_check,
            } => {
                let inline = render_referrers_inline(referrers);
                format!(
                    "entity {id} has {n} incoming reference(s) in write mems ({inline}); remove them first via memstead_relate --remove or memstead_update{gate}",
                    n = referrers.len(),
                    gate = burial_check_clause(burial_check.as_ref()),
                )
            }
            EngineError::MemHasIncomingRefs { mem, referrers } => {
                let inline = render_referrers_inline(referrers);
                format!(
                    "mem `{mem}` has {n} incoming reference(s) in write mems ({inline}); remove them first via memstead_relate --remove or memstead_update",
                    n = referrers.len(),
                )
            }
            EngineError::WikiLinkWithoutRelation { from_id, missing } => {
                let inline = missing
                    .iter()
                    .map(|m| m.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "post-mutation body of {from_id} has {n} wiki-link(s) without a backing relation ({inline}) — declare the relation(s) via memstead_relate first (REFERENCES or a more specific rel-type), then retry",
                    n = missing.len(),
                )
            }
            EngineError::RelationHasBodyLinks {
                from_id,
                to_id,
                rel_type,
                body_links,
            } => {
                let inline = body_links.join(", ");
                format!(
                    "cannot remove {rel_type} {from_id} → {to_id}: source body still contains wiki-link(s) to the target in section(s) {inline} — drop them via memstead_update before removing the relation"
                )
            }
            EngineError::RelationshipCycle {
                rel_type,
                from,
                to,
                existing_path,
                path_truncated,
                acyclic_set,
                ..
            } => {
                let path_inline = if existing_path.is_empty() {
                    String::from("(unavailable)")
                } else {
                    existing_path
                        .iter()
                        .map(|id| id.to_string())
                        .collect::<Vec<_>>()
                        .join(" → ")
                };
                let trunc = if *path_truncated {
                    " (path truncated)"
                } else {
                    ""
                };
                let subgraph = match acyclic_set {
                    Some(set) => format!("[{}] acyclicity-set", set.join(", ")),
                    None => rel_type.to_string(),
                };
                format!(
                    "creating edge {rel_type} from '{from}' to '{to}' would close a cycle in the {subgraph} subgraph — existing path: {path_inline}{trunc}; remove an edge along this path to break the cycle, then retry"
                )
            }
            EngineError::RequiredFieldUnset {
                field,
                entity_type,
                field_description,
                enum_values,
                type_write_rules,
                on_create,
                missing,
            } => {
                let desc_clause = field_description
                    .as_deref()
                    .map(|d| format!(" Field purpose: {d}."))
                    .unwrap_or_default();
                let enum_clause = if enum_values.is_empty() {
                    String::new()
                } else {
                    format!(" Allowed values: {}.", enum_values.join(", "))
                };
                let rules_clause = if type_write_rules.is_empty() {
                    String::new()
                } else {
                    format!(" Type-level write_rules: {}.", type_write_rules.join("; "))
                };
                // Path-aware wording — create
                // path says "not provided"; update path says "cannot
                // unset". Display impl shares the same dispatch via
                // `_required_field_unset_msg`.
                let lead = if *on_create {
                    format!(
                        "required metadata field '{field}' not provided — type '{entity_type}' declares the field as required and has no default for it"
                    )
                } else {
                    format!("cannot unset required field '{field}' for type '{entity_type}'")
                };
                // Multi-field accumulator. On the create path,
                // append a tail-list naming every other unset
                // required field so the agent's one-shot retry
                // covers all of them. The unset path's `missing`
                // is empty (or singleton), so the clause is empty
                // there.
                let tail_clause = if missing.len() > 1 {
                    let others: Vec<&str> =
                        missing.iter().skip(1).map(|m| m.key.as_str()).collect();
                    format!(" Also unset (declaration order): {}.", others.join(", "))
                } else {
                    String::new()
                };
                format!("{lead}.{desc_clause}{enum_clause}{rules_clause}{tail_clause}")
            }
            EngineError::MissingRequiredSection {
                entity_type,
                missing_count,
                sections,
                type_guidance,
                pre_announced_missing_fields,
            } => {
                let mut out = format!(
                    "missing {missing_count} required section(s) for type '{entity_type}':"
                );
                for s in sections {
                    let rules = if s.write_rules.is_empty() {
                        String::new()
                    } else {
                        format!(" — write_rules: {}", s.write_rules.join("; "))
                    };
                    out.push_str(&format!("\n  - '{}' ({}){rules}", s.key, s.heading));
                }
                if !type_guidance.is_empty() {
                    out.push_str("\nType guidance:");
                    for (etype, rules) in type_guidance {
                        if rules.is_empty() {
                            continue;
                        }
                        out.push_str(&format!("\n  - {etype}: {}", rules.join("; ")));
                    }
                }
                // Cross-gate pre-announcement on the text channel so a
                // consumer reading only prose still fixes both gates in
                // one retry.
                if !pre_announced_missing_fields.is_empty() {
                    out.push_str(
                        "\nPre-announced — the metadata gate will also require (supply in the same retry):",
                    );
                    for m in pre_announced_missing_fields {
                        let enums = if m.enum_values.is_empty() {
                            String::new()
                        } else {
                            format!(" (one of: {})", m.enum_values.join(", "))
                        };
                        out.push_str(&format!("\n  - '{}'{enums} — {}", m.key, m.description));
                    }
                }
                out
            }
            EngineError::UnterminatedFenceInStoredBody {
                id,
                section,
                fence,
                swallowed,
            } => {
                let buried = if swallowed.is_empty() {
                    "No declared section follows it in the file yet".to_string()
                } else {
                    format!("Buried right now: {}", swallowed.join(", "))
                };
                format!(
                    "entity '{id}' section '{section}' ends inside an unterminated `{fence}` code \
                     fence. In CommonMark an open fence runs to end of text, so the sections \
                     after it were absorbed into this body on the last read and are reported as \
                     empty. {buried}. Writing now appends the closing fence AFTER those bytes, \
                     sealing them inside a legitimately fenced block where nothing can tell them \
                     from prose the author meant to fence. Replace section '{section}' with a \
                     corrected body in this same call: lift the swallowed content back into its \
                     own sections and close the fence."
                )
            }
            EngineError::Validation(v) => v.prose_render(),
            EngineError::InEntity {
                entity,
                stage,
                source,
            } => format!("{entity} ({stage}): {}", source.prose_render()),
            // Variants whose `Display` already inlines every recovery
            // field — title invariants, hash mismatch (already explains
            // the stub case), unknown mem / type (already prints
            // declared list verbatim), cross-mem gates, stubs,
            // patch errors, etc. — fall back to `Display`. Logs and
            // tracing consumers see the same string.
            _ => self.to_string(),
        }
    }
}

/// Inline-render every [`ReferrerInfo`] without the truncation suffix
/// `format_inline_list_overflow` applies. Used by
/// [`EngineError::prose_render`]'s `HasIncomingRefs` /
/// `MemHasIncomingRefs` arms — the agent text channel inlines the
/// full list so recovery doesn't depend on the structured channel.
fn render_referrers_inline(referrers: &[ReferrerInfo]) -> String {
    referrers
        .iter()
        .map(|r| r.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Format the `RequiredFieldUnset` message. The same typed code
/// fires from two semantically-distinct call sites:
///
/// * The create path constructs the variant when the caller didn't
///   supply a required metadata field. The pre-fix message ("cannot
///   unset required field …") was misleading because the field was
///   never set in the first place — `on_create: true` flips the
///   wording to "required metadata field … not provided".
/// * The update path constructs the variant when the caller passed
///   `metadata_unset: ["field"]` against a required field. The
///   pre-fix wording is correct for this path — `on_create: false`
///   keeps it.
///
/// Both paths share recovery (provide the field); the typed code
/// stays `REQUIRED_FIELD_UNSET` for code-key branching consumers.
fn _relationship_cycle_msg(
    rel_type: &str,
    from: &EntityId,
    to: &EntityId,
    acyclic_set: Option<&[String]>,
) -> String {
    match acyclic_set {
        Some(set) => format!(
            "creating edge {rel_type} from '{from}' to '{to}' would close a cycle in the [{}] acyclicity-set subgraph",
            set.join(", ")
        ),
        None => format!(
            "creating edge {rel_type} from '{from}' to '{to}' would close a cycle in the {rel_type} subgraph"
        ),
    }
}

fn _required_field_unset_msg(field: &str, entity_type: &str, on_create: bool) -> String {
    if on_create {
        format!(
            "required metadata field '{field}' not provided — type '{entity_type}' declares the field as required and has no default for it"
        )
    } else {
        format!("cannot unset required field '{field}' for type '{entity_type}'")
    }
}

impl EngineError {
    /// Whether `e` is a transport's in-band remote marker
    /// (`UNKNOWN_REMOTE:` or `REMOTE_UNREACHABLE:`), which
    /// [`Self::from_transport`] lifts to its typed code.
    pub(crate) fn is_remote_marker(e: &BackendError) -> bool {
        matches!(e, BackendError::Other(msg)
            if msg.starts_with("UNKNOWN_REMOTE:") || msg.starts_with("REMOTE_UNREACHABLE:"))
    }

    /// A transport failure, lifted: the two remote markers to their typed
    /// codes, anything else as the backend error it is. The one place a
    /// transport verb's remote failure becomes an engine error.
    pub(crate) fn from_transport(e: BackendError) -> Self {
        match e {
            BackendError::Other(msg) if msg.starts_with("UNKNOWN_REMOTE:") => {
                EngineError::UnknownRemote(
                    msg.trim_start_matches("UNKNOWN_REMOTE:").trim().to_string(),
                )
            }
            BackendError::Other(msg) if msg.starts_with("REMOTE_UNREACHABLE:") => {
                let rest = msg.trim_start_matches("REMOTE_UNREACHABLE:");
                let mut parts = rest.splitn(3, '\t');
                EngineError::RemoteUnreachable {
                    remote: parts.next().unwrap_or_default().trim().to_string(),
                    url: parts.next().unwrap_or_default().trim().to_string(),
                    detail: parts.next().unwrap_or_default().trim().to_string(),
                }
            }
            other => EngineError::Backend(other),
        }
    }
}

/// Why a mem's view cannot take a write ([`EngineError::StaleView`]).
/// One code for one state class (the view cannot take it); the cause
/// names the state, and with it the repair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StaleCause {
    /// The mem changed in storage and the reload before the write
    /// failed: the view is behind storage.
    Drift,
    /// The mem is out of service (it failed to attach): it is in no view.
    OutOfService,
    /// The mem's write lock cannot be taken here, so its content cannot
    /// be held still for an operation that reads it.
    LockUnavailable,
    /// Writes a failed mutation left staged on the mem could not be
    /// discarded: a read would serve them as content that never landed.
    DiscardFailed,
}

impl StaleCause {
    /// The wire word, as in `details.cause`.
    pub fn as_str(self) -> &'static str {
        match self {
            StaleCause::Drift => "drift",
            StaleCause::OutOfService => "out_of_service",
            StaleCause::LockUnavailable => "lock_unavailable",
            StaleCause::DiscardFailed => "discard_failed",
        }
    }
}

fn conflict_location(key: Option<&str>, section: Option<&str>) -> String {
    match (key, section) {
        (Some(k), _) => format!("the frontmatter key `{k}`"),
        (None, Some(s)) => format!("the section `{s}`"),
        (None, None) => "content other than `last_modified`".to_string(),
    }
}

fn stale_view_message(mem: &str, cause: StaleCause, detail: &str) -> String {
    match cause {
        StaleCause::Drift => format!(
            "mem `{mem}` changed in storage and could not be reloaded before this write ({detail}) — nothing was written; the next operation retries the reload, resend the write then"
        ),
        StaleCause::OutOfService => format!(
            "mem `{mem}` is out of service ({detail}) — it is in no view, so a write that reads it cannot be planned; nothing was written; repair the mem and reload it, or take it off the roster with `memstead mem unregister {mem}`, then resend the write"
        ),
        StaleCause::LockUnavailable => format!(
            "mem `{mem}`'s write lock cannot be taken here ({detail}) — its content cannot be held still for a write that reads it; nothing was written; make the lock file reachable or unmount the mem, then resend the write"
        ),
        StaleCause::DiscardFailed => format!(
            "writes a failed mutation left staged on mem `{mem}` could not be discarded ({detail}) — nothing was written; the next operation retries the discard, resend the write then"
        ),
    }
}

/// Format the `HashMismatch` message. Stub-shaped entities have no
/// `content_hash` to compare against; rendering the empty `current:`
/// paren the way pre-fix code did misdirects an agent toward
/// hash-recovery via `memstead_entity` (which returns the same empty
/// hash). Surface the actual corrective action — pass
/// `expected_hash: ""` — instead.
/// Render the `SCHEMA_NOT_FOUND` message with its source-trail
/// summary. The trail says exactly which sources were searched and
/// what each held — never more (a source absent from `sources` is not
/// claimed searched). A right-name/wrong-version failure and a
/// never-installed failure are distinguishable from this sentence
/// alone; the structured `details.sources` stays the richer channel.
/// Empty `sources` (internal lookup miss) keeps the bare legacy
/// sentence — there was no source search to summarise.
fn schema_not_found_message(
    mem: &str,
    pin: &str,
    sources: &[SchemaSourceDiagnostic],
    install_hint: &Option<String>,
) -> String {
    // A ref resolved for no mem (a read's target schema) names none.
    let mut msg = if mem.is_empty() {
        format!("schema pin {pin:?} did not resolve in any schema source")
    } else {
        format!("mem {mem}: schema pin {pin:?} did not resolve in any schema source")
    };
    if sources.is_empty() {
        return msg;
    }
    let name = pin.split('@').next().unwrap_or(pin);
    let trail: Vec<String> = sources
        .iter()
        .map(|s| {
            if let Some(status) = s.status {
                format!("{} ({status})", s.source)
            } else if !s.versions_failed_to_load.is_empty() {
                let broken = format!(
                    "holds {} as a package that fails to load",
                    s.versions_failed_to_load.join(", ")
                );
                if s.versions_found.is_empty() {
                    format!("{} ({broken})", s.source)
                } else {
                    format!(
                        "{} (holds {}; {broken})",
                        s.source,
                        s.versions_found.join(", ")
                    )
                }
            } else if s.versions_found.is_empty() {
                format!("{} (nothing for {name:?})", s.source)
            } else {
                format!("{} (holds {})", s.source, s.versions_found.join(", "))
            }
        })
        .collect();
    msg.push_str(&format!(" — searched {}", trail.join(", ")));
    if let Some(hint) = install_hint
        && hint == SCHEMA_INSTALL_PACKAGE_UNKNOWN
    {
        // The caller knows install is the only remedy (a fork copies
        // the source's pin and never moves it) but not where the
        // package sits: the versions a source holds are stated, the
        // repin command is not.
        msg.push_str(&format!(
            "; the pinned version {pin} is not installed in this workspace and the pin is not \
             to be moved (a fork and a reattach keep the pin they find, never re-pin): obtain the schema \
             package for {pin}, then run: memstead schema install {hint}"
        ));
    } else if let Some(path) = install_hint {
        // An authoring package of the name sits in the tree: the
        // remedy is installing it, whatever versions other sources
        // hold (the probe sets this only when none does; a fork sets
        // it whenever the package is there).
        msg.push_str(&format!(
            "; an authoring package named {name:?} exists at {path:?} but is not installed — \
             run: memstead schema install {path}"
        ));
    } else if sources.iter().any(|s| !s.versions_found.is_empty()) {
        // Right name, wrong version. The honest hint is version
        // repair, not silence: the final clause is the concrete repin
        // command against the newest version a source actually holds.
        let best = sources
            .iter()
            .flat_map(|s| &s.versions_found)
            .filter_map(|v| semver::Version::parse(v).ok())
            .max();
        msg.push_str(&format!(
            "; the name {name:?} exists at the versions listed — the pinned version is wrong, \
             or the pinned version was never installed"
        ));
        if let Some(best) = best {
            if mem.is_empty() {
                msg.push_str(&format!("; the newest installed version is {name}@{best}"));
            } else {
                msg.push_str(&format!(
                    "; repin to an installed version: run: memstead mem set-schema {mem} {name}@{best}"
                ));
            }
        }
    } else if let Some(broken) = sources
        .iter()
        .flat_map(|s| &s.versions_failed_to_load)
        .next_back()
    {
        // The name is there at another version only, and that package
        // does not load: nothing to repin to, and the fault is one
        // read away.
        msg.push_str(&format!(
            "; the name {name:?} is present at another version only, as a package that fails \
             to load: read its fault with `memstead schema {name}@{broken}`"
        ));
    } else {
        // Name unknown everywhere and no authoring package in sight —
        // the repair path is still the install path, stated without a
        // concrete package location because none exists to name.
        msg.push_str(&format!(
            "; no source holds any version of {name:?} — author or obtain the schema package, \
             then run: memstead schema install <package-dir>"
        ));
    }
    msg
}

/// Render the `SCHEMA_LOAD_FAILED` message: the package, where it lies
/// and the loader's fault, then the two ways out. It never advises
/// getting the package, which is there.
fn schema_load_failed_message(
    mem: Option<&str>,
    package: &str,
    location: &str,
    fault: &str,
) -> String {
    let subject = match mem {
        Some(mem) => format!("mem {mem}: schema package {package}"),
        None => format!("schema package {package}"),
    };
    format!(
        "{subject} is present at {location} and failed to load: {fault}. The package is there \
         and broken: replace it with a corrected one that this engine loads, or move the pin \
         to another schema"
    )
}

impl EngineError {
    /// The answer to a pin no source resolved: `SCHEMA_LOAD_FAILED` when
    /// a source holds the package and it did not load (`failed` is the
    /// list the schema sources yielded), and `SCHEMA_NOT_FOUND` with the
    /// source trail otherwise. Every path that resolves a pin answers
    /// through here, so none says not-found of a package that is there.
    pub fn unresolved_schema_pin(
        failed: &[crate::engine::boot::FailedSchemaPackage],
        mem: Option<&str>,
        pin: &memstead_schema::SchemaRef,
        sources: Vec<SchemaSourceDiagnostic>,
    ) -> Self {
        match crate::engine::boot::failed_package_for(failed, pin) {
            Some(f) => EngineError::SchemaLoadFailed {
                mem: mem.map(str::to_string),
                package: pin.as_display(),
                location: f.location.clone(),
                fault: f.fault.clone(),
            },
            None => {
                // Other versions of the name that a source holds
                // broken: the trail says so, where it would read
                // "nothing for the name".
                let mut sources = sources;
                let mut broken: Vec<semver::Version> = failed
                    .iter()
                    .filter(|f| f.name.as_deref() == Some(pin.name.as_str()))
                    .filter_map(|f| semver::Version::parse(f.version.as_deref()?).ok())
                    .collect();
                broken.sort();
                broken.dedup();
                if let Some(local) = sources.iter_mut().find(|s| s.source == "local_storage") {
                    local.versions_failed_to_load = broken.iter().map(|v| v.to_string()).collect();
                }
                EngineError::SchemaNotFound {
                    mem: mem.unwrap_or_default().to_string(),
                    pin: pin.as_display(),
                    sources,
                    install_hint: None,
                }
            }
        }
    }

    /// Set the install hint of a `SchemaNotFound` to one the caller
    /// knows; every other error passes through unchanged, a
    /// `SchemaLoadFailed` among them, whose package is present and
    /// needs no hint how to get it.
    pub fn with_install_hint(self, hint: impl FnOnce() -> String) -> Self {
        match self {
            EngineError::SchemaNotFound {
                mem, pin, sources, ..
            } => EngineError::SchemaNotFound {
                mem,
                pin,
                sources,
                install_hint: Some(hint()),
            },
            other => other,
        }
    }

    /// Attach the schema-install hint to a `SchemaNotFound` where a
    /// workspace root is known: probe the root's immediate
    /// subdirectories for an authoring schema package (a directory the
    /// schema loader accepts) whose manifest name matches the pin's
    /// name, and record its path when NO resolution source holds any
    /// version of that name. Any other error variant — and any
    /// `SchemaNotFound` where the name IS installed at some version
    /// (a version mismatch is a different fix), where `sources` is
    /// empty (internal miss, no source search happened), or where no
    /// candidate package exists — passes through unchanged. Read-only:
    /// the probe never writes, installs, or seals anything.
    pub fn with_schema_install_probe(self, workspace_root: Option<&std::path::Path>) -> Self {
        let (mem, pin, sources, install_hint) = match self {
            EngineError::SchemaNotFound {
                mem,
                pin,
                sources,
                install_hint,
            } => (mem, pin, sources, install_hint),
            // The per-entity wrapper of a batch act carries the probe
            // into its source.
            EngineError::InEntity {
                entity,
                stage,
                source,
            } => {
                return EngineError::InEntity {
                    entity,
                    stage,
                    source: Box::new(source.with_schema_install_probe(workspace_root)),
                };
            }
            other => return other,
        };
        let hint = if install_hint.is_some() {
            install_hint
        } else if sources.is_empty()
            || sources
                .iter()
                .any(|s| !s.versions_found.is_empty() || !s.versions_failed_to_load.is_empty())
        {
            // The name is installed at another version, loadable or
            // not: an authoring package beside it is not "not installed".
            None
        } else {
            let name = pin.split('@').next().unwrap_or(&pin).to_string();
            workspace_root.and_then(|root| probe_authoring_package(root, &name))
        };
        EngineError::SchemaNotFound {
            mem,
            pin,
            sources,
            install_hint: hint,
        }
    }
}

/// The `install_hint` a caller passes when it knows the remedy is
/// `memstead schema install` but not where the package sits: the
/// message then names the install command with this placeholder and
/// never the repin advice. A fork copies the source's pin and never
/// moves it, so this is the fork's hint when no authoring package of
/// the name sits in the workspace tree.
pub const SCHEMA_INSTALL_PACKAGE_UNKNOWN: &str = "<package-dir>";

/// Scan `root`'s immediate subdirectories for a loadable schema
/// package whose manifest name is `name`. Hidden directories and the
/// workspace's own storage (`mem-repo`, `.memstead`) are skipped. The
/// full loader runs (error path only, so the cost is acceptable) — a
/// directory that merely LOOKS like a package but fails validation
/// produces no hint, because `memstead schema install` would refuse it
/// anyway.
pub(crate) fn probe_authoring_package(root: &std::path::Path, name: &str) -> Option<String> {
    let entries = std::fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let dir_name = entry.file_name();
        let dir_name = dir_name.to_string_lossy();
        if dir_name.starts_with('.') || dir_name == "mem-repo" {
            continue;
        }
        if !path.join("schema.yaml").is_file() {
            continue;
        }
        if let Ok(schema) = memstead_schema::load_schema_from_dir(&path) {
            let (loaded_name, _) = schema.id();
            if loaded_name == name {
                return Some(path.display().to_string());
            }
        }
    }
    None
}

fn _hash_mismatch_msg(id: &str, current: &str, is_stub: bool) -> String {
    if is_stub {
        format!(
            "hash mismatch for {id} — entity is a stub (no content_hash); pass expected_hash: \"\" to operate on stubs"
        )
    } else {
        format!("hash mismatch for {id} — entity was modified concurrently (current: {current})")
    }
}

/// A schema package directory refused as authoring input: a sealed copy
/// where an authored one belongs, or a package the authoring read refuses.
#[derive(Debug, thiserror::Error)]
pub enum AuthoringPackageError {
    #[error(
        "{} is a sealed schema package (it carries `schema-format.json`, the seal marker), \
         not authoring input; validate the package's source directory instead",
        path.display()
    )]
    Sealed { path: PathBuf },
    #[error("schema at {} is invalid: {error}", path.display())]
    Invalid { path: PathBuf, error: String },
}

impl AuthoringPackageError {
    pub fn code(&self) -> &'static str {
        match self {
            AuthoringPackageError::Sealed { .. } | AuthoringPackageError::Invalid { .. } => {
                "SCHEMA_VALIDATION_FAILED"
            }
        }
    }

    pub fn details(&self) -> serde_json::Value {
        match self {
            AuthoringPackageError::Sealed { path } => serde_json::json!({
                "path": path,
                "reason": "sealed_package",
            }),
            AuthoringPackageError::Invalid { path, error } => serde_json::json!({
                "path": path,
                "error": error,
            }),
        }
    }
}

impl EngineError {
    /// Parse a schema pin, refusing one that does not parse with the one
    /// value every surface renders.
    /// The names in the refusal are the built-in catalogue's; an engine
    /// that knows more schemas parses through [`crate::Engine::parse_schema_pin`].
    pub fn parse_schema_pin(pin: &str) -> Result<memstead_schema::SchemaRef, EngineError> {
        let available = match EngineError::unknown_builtin_schema(pin) {
            EngineError::UnknownSchema { available, .. } => available,
            _ => Vec::new(),
        };
        Self::parse_schema_pin_against(pin, available)
    }

    fn parse_schema_pin_against(
        pin: &str,
        available: Vec<String>,
    ) -> Result<memstead_schema::SchemaRef, EngineError> {
        pin.parse::<memstead_schema::SchemaRef>()
            .map_err(|reason| EngineError::InvalidSchemaPin {
                pin: pin.to_string(),
                reason,
                available,
            })
    }

    /// Refuse an update template that names a title or type other than the
    /// entity's own.
    pub fn check_template_identity(
        entity: &crate::Entity,
        title: Option<&str>,
        entity_type: Option<&str>,
    ) -> Result<(), EngineError> {
        let mismatch =
            |field: &str, template: &str, current: &str| EngineError::TemplateIdentityMismatch {
                id: entity.id.to_string(),
                field: field.to_string(),
                template: template.to_string(),
                current: current.to_string(),
            };
        if let Some(t) = title
            && t != entity.title
        {
            return Err(mismatch("title", t, &entity.title));
        }
        if let Some(ty) = entity_type
            && ty != entity.entity_type
        {
            return Err(mismatch("entity_type", ty, &entity.entity_type));
        }
        Ok(())
    }
}

impl crate::Engine {
    /// Refuse a sealed package where authoring input is asked for.
    pub fn refuse_sealed_authoring_input(
        path: &std::path::Path,
    ) -> Result<(), AuthoringPackageError> {
        if path.join("schema-format.json").is_file() {
            return Err(AuthoringPackageError::Sealed {
                path: path.to_path_buf(),
            });
        }
        Ok(())
    }

    /// Load a schema package directory the way an authoring act reads it:
    /// the loader, the heading round-trip, the reserved metadata keys, the
    /// section formats, the system-message markers and the exemplar gate
    /// installation runs. A package this passes, install accepts.
    pub fn validate_authoring_package(
        path: &std::path::Path,
    ) -> Result<std::sync::Arc<memstead_schema::Schema>, AuthoringPackageError> {
        let invalid = |error: String| AuthoringPackageError::Invalid {
            path: path.to_path_buf(),
            error,
        };
        let schema = memstead_schema::load_schema_from_dir(path)
            .and_then(|s| memstead_schema::check_section_heading_roundtrip(&s).map(|()| s))
            .and_then(|s| memstead_schema::check_reserved_metadata_keys(&s).map(|()| s))
            .and_then(|s| memstead_schema::check_section_formats(&s).map(|()| s))
            .and_then(|s| memstead_schema::check_system_message_markers(&s).map(|()| s))
            .map_err(|e| invalid(e.to_string()))?;
        let schema = std::sync::Arc::new(schema);
        crate::Engine::validate_schema_exemplars(&schema).map_err(invalid)?;
        Ok(schema)
    }
}

/// Errors surfaced by [`Engine::from_workspace_root`] (the folder boot
/// path) and its git-branch counterpart (`memstead_git_branch::engine_from_workspace_root`).
///
/// The boot path layers three error sources: layout detection,
/// workspace-store load failures, per-mount backend instantiation
/// (folder + archive vs git-branch), and engine construction
/// (duplicate-mem checks). `#[from]` lifts the lower-layer types so
/// callers branch on a single error envelope.
// Variants lift lower-layer error types verbatim via `#[from]`, so the enum is
// as wide as its widest member. Boot errors are constructed at most once per
// process; boxing to equalise them would buy nothing.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, thiserror::Error)]
pub enum BootError {
    /// `detect_layout` returned [`crate::Layout::Empty`] — workspace
    /// root has no recognised layout marker. Operator runs
    /// `memstead mem-repo init` rather than booting against an empty
    /// directory.
    #[error("workspace at {0} is not initialised — run `memstead mem-repo init` first")]
    NotInitialised(PathBuf),
    /// Underlying [`crate::WorkspaceStoreAdapter`] load failed
    /// (missing config file, parse error, format-mismatch).
    #[error(transparent)]
    Store(#[from] crate::workspace_store::StoreError),
    /// Per-mount backend instantiation failed. Today: a mount
    /// declared `MountStorage::GitBranch` while the folder boot path
    /// only knows folder + archive.
    #[error(transparent)]
    Instantiate(#[from] crate::workspace_store::InstantiateError),
    /// Engine construction failed (duplicate mem names, etc.).
    #[error(transparent)]
    Engine(#[from] EngineError),
}

impl BootError {
    /// Stable, surface-independent error code token (UPPER_SNAKE, per
    /// the [`EngineError::code`] convention). Every boot failure class
    /// resolves to a typed code — `INTERNAL` is not producible from
    /// this seam. The wrapped layers each own their vocabulary:
    /// store-load failures delegate to
    /// [`crate::workspace_store::StoreError::code`], backend
    /// instantiation to
    /// [`crate::workspace_store::InstantiateError::code`], engine
    /// construction to [`EngineError::code`].
    pub fn code(&self) -> &'static str {
        match self {
            // Same token the CLI's workspace walk uses — "no
            // workspace here" is one condition wherever detected.
            BootError::NotInitialised(_) => "WORKSPACE_NOT_INITIALISED",
            BootError::Store(e) => e.code(),
            BootError::Instantiate(e) => e.code(),
            BootError::Engine(e) => e.code(),
        }
    }

    /// Structured recovery payload for the boot failure, surfacing
    /// under `error.details` on `--json` envelopes. Engine-layer
    /// failures reuse [`EngineError::details`] (so e.g. a boot-time
    /// `SCHEMA_NOT_FOUND` ships the same `details.sources` trail the
    /// per-verb surfaces ship); the other layers name the offending
    /// path.
    pub fn details(&self) -> serde_json::Value {
        use crate::workspace_store::StoreError;
        match self {
            BootError::NotInitialised(path) => {
                serde_json::json!({
                    "path": path.display().to_string(),
                    "hint": { "recovery_command": "memstead mem-repo init" },
                })
            }
            BootError::Store(e) => match e {
                StoreError::NotInitialised { path }
                | StoreError::Io { path, .. }
                | StoreError::Parse { path, .. }
                | StoreError::FormatMismatch { path, .. }
                | StoreError::LegacyLayout { path, .. }
                | StoreError::UnknownBindingVersion { path, .. } => {
                    serde_json::json!({ "path": path.display().to_string() })
                }
                StoreError::LegacyProjectionStore { path } => serde_json::json!({
                    "path": path.display().to_string(),
                    "hint": { "recovery_command": "memstead projection init" },
                }),
                StoreError::Other(_) => serde_json::json!({}),
            },
            BootError::Instantiate(
                crate::workspace_store::InstantiateError::GitBranchBackendUnavailable { mem },
            ) => serde_json::json!({ "mem": mem }),
            BootError::Instantiate(crate::workspace_store::InstantiateError::MemRepoMissing {
                mem,
                gitdir,
            }) => serde_json::json!({
                "mem": mem,
                "gitdir": gitdir,
                "hint": { "recovery_command": "memstead mem-repo init --remote <url>" },
            }),
            BootError::Engine(e) => e.details(),
        }
    }

    /// The one boot-failure message every surface prints verbatim
    /// (CLI stderr / `--json`, MCP boot diagnostics), so the same
    /// broken workspace reads identically wherever it refuses. The
    /// leaf error's own message carries the repair command (or states
    /// plainly that none exists).
    pub fn surface_message(&self, workspace_root: &std::path::Path) -> String {
        format!("init engine at {}: {self}", workspace_root.display())
    }
}

impl From<BackendError> for EngineError {
    /// One `HASH_MISMATCH` for both detection levels. A mutation's commit
    /// that loses the branch race is refused in the engine's landing step
    /// with the entity's id and its hash at the new tip; this mapping is
    /// the fallback for a commit that names no entity, which carries the
    /// new tip as the mem-level conflict. Everything else stays a typed
    /// backend failure.
    fn from(e: BackendError) -> Self {
        match e {
            BackendError::HashMismatch { current } => EngineError::HashMismatch {
                id: String::new(),
                current,
                is_stub: false,
            },
            other => EngineError::Backend(other),
        }
    }
}

#[cfg(test)]
mod details_payload_tests;
#[cfg(test)]
mod inline_list_tests;
/// One value of every error, for the surface-parity tests.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub mod samples;

/// Ids in `store` that look like the one asked for: ending with it, or
/// with `--<it>`, or whose slug contains it; at most five. The recovery
/// set an `ENTITY_NOT_FOUND` carries.
pub fn suggest_similar(store: &crate::store::Store, input: &str) -> Vec<String> {
    let needle = input.trim_start_matches("@memstead/");
    store
        .all_ids()
        .filter(|id| {
            let haystack = id.as_ref();
            haystack.ends_with(needle)
                || haystack.ends_with(&format!("--{needle}"))
                || haystack
                    .rsplit_once("--")
                    .is_some_and(|(_, slug)| slug.contains(needle))
        })
        .take(5)
        .map(|id| id.to_string())
        .collect()
}

impl EngineError {
    /// The id syntax every surface checks before it asks the engine for
    /// anything: not empty, not longer than the engine accepts.
    pub fn check_entity_id_syntax(id: &str) -> Result<(), EngineError> {
        if id.is_empty() {
            return Err(EngineError::InvalidEntityId {
                id: String::new(),
                reason: "empty".to_string(),
            });
        }
        let length = id.chars().count();
        if length > crate::ENTITY_ID_MAX_LEN {
            return Err(EngineError::EntityIdTooLong {
                id: id.to_string(),
                length,
                max: crate::ENTITY_ID_MAX_LEN,
            });
        }
        Ok(())
    }

    /// `SCHEMA_NOT_FOUND` for a schema the built-in registry does not carry
    /// (a command that installs or reads a package needs no engine), with
    /// the built-in names.
    pub fn unknown_builtin_schema(name: &str) -> EngineError {
        EngineError::unknown_schema_among(name, Vec::new())
    }

    /// `SCHEMA_NOT_FOUND` for a ref no source resolves, raised without
    /// an engine by a caller that read the workspace's schema stores
    /// itself: the built-in names and the names of the packages those
    /// stores hold, the list an engine over the same workspace gives.
    pub fn unknown_schema_among(name: &str, installed: Vec<String>) -> EngineError {
        let mut available: Vec<String> = memstead_schema::SchemaRegistry::builtin()
            .identities()
            .into_iter()
            .map(|(n, _)| n)
            .chain(installed)
            .collect();
        available.sort();
        available.dedup();
        EngineError::UnknownSchema {
            name: name.to_string(),
            available,
        }
    }
}

impl super::Engine {
    /// `SCHEMA_NOT_FOUND` for a schema asked for by name, with every name
    /// the engine can serve (mounted, workspace-installed, built-in).
    /// Parse a schema pin, refusing one that does not parse with the
    /// schema names this engine resolves (mounted, workspace-installed,
    /// built-in) in the refusal.
    pub fn parse_schema_pin(&self, pin: &str) -> Result<memstead_schema::SchemaRef, EngineError> {
        let available = match self.unknown_schema(pin) {
            EngineError::UnknownSchema { available, .. } => available,
            _ => Vec::new(),
        };
        EngineError::parse_schema_pin_against(pin, available)
    }

    pub fn unknown_schema(&self, name: &str) -> EngineError {
        // A source holds the package and could not load it: that is the
        // answer, for a ref and for a bare name no loaded schema carries.
        let failed = self.failed_schema_packages();
        if let Ok(pin) = name.parse::<memstead_schema::SchemaRef>()
            && crate::engine::boot::failed_package_for(failed, &pin).is_some()
        {
            return EngineError::unresolved_schema_pin(failed, None, &pin, Vec::new());
        }
        if let Some(f) = failed.iter().find(|f| f.name.as_deref() == Some(name)) {
            return EngineError::SchemaLoadFailed {
                mem: None,
                package: f.package(),
                location: f.location.clone(),
                fault: f.fault.clone(),
            };
        }
        let mut available: Vec<String> = self
            .schemas()
            .values()
            .map(|s| s.manifest.name.clone())
            .chain(
                self.workspace_schemas()
                    .iter()
                    .map(|s| s.manifest.name.clone()),
            )
            .chain(
                self.builtin_schemas()
                    .iter()
                    .map(|s| s.manifest.name.clone()),
            )
            .collect();
        available.sort();
        available.dedup();
        EngineError::UnknownSchema {
            name: name.to_string(),
            available,
        }
    }

    /// The refusal for an entity id that is in no view. `ENTITY_NOT_FOUND`
    /// with the ids that look like it, unless the id's mem is out of
    /// service or left the roster a moment ago: the engine has not read
    /// that mem, so it does not know that the entity is missing, and
    /// answers for the mem ([`Self::unknown_mem_error`]).
    pub fn not_found(&self, id: &str) -> EngineError {
        if let Some(refusal) = self.mem_out_of_view(id) {
            return refusal;
        }
        // An id the store does not hold may still name something: an
        // entity that was buried. Saying "not found" there would send
        // the caller looking for a typo.
        if let Some(refusal) = self.buried_refusal(&crate::entity::EntityId::canonical(id)) {
            return refusal;
        }
        EngineError::NotFound {
            id: id.to_string(),
            suggestions: suggest_similar(&self.store, id),
        }
    }

    /// `ENTITY_BURIED` for `id` when its mem's burial records hold it;
    /// `None` for a live entity, a plain stub and an id that names
    /// nothing. What a mutation that needs a live entity answers with
    /// in place of "not found" or "is a stub".
    pub fn buried_refusal(&self, id: &crate::entity::EntityId) -> Option<EngineError> {
        if self.store.get(id).is_some_and(|e| !e.stub) {
            return None;
        }
        let record = self.store.burial(id)?;
        Some(EngineError::EntityBuried {
            id: id.to_string(),
            buried_at: record.buried_at.clone(),
            note: record.note.clone(),
        })
    }

    /// The refusal for the mem of `id`, when that mem is quarantined or
    /// was unmounted a moment ago; `None` for an id of a mem in service,
    /// of a mem nobody knows, or with no mem prefix.
    pub fn mem_out_of_view(&self, id: &str) -> Option<EngineError> {
        let id = crate::entity::EntityId::canonical(id);
        let mem = id.mem();
        (!mem.is_empty() && (self.quarantine_reason(mem).is_some() || self.recently_unmounted(mem)))
            .then(|| self.unknown_mem_error(mem))
    }

    /// `UNKNOWN_MEM` for `name`, with the mems mounted now and the
    /// writable ones among them. The plain form: it knows nothing of
    /// the quarantine roster or of a mem that was unmounted a moment
    /// ago, so nothing but [`Self::unknown_mem_error`] calls it. Every
    /// caller that has a name which resolved to no mem in service asks
    /// that function, which answers `MEM_QUARANTINED` or
    /// `MEM_UNMOUNTED` where the roster knows the name.
    pub(in crate::engine) fn plain_unknown_mem(&self, name: &str) -> EngineError {
        // Sorted, so the payload does not depend on mount order.
        let mut known_mems: Vec<String> = self.mounts().iter().map(|m| m.mem.clone()).collect();
        known_mems.sort();
        let mut writable_mems: Vec<String> = self
            .mounts()
            .iter()
            .filter(|m| m.capability == crate::workspace::MountCapability::Write)
            .map(|m| m.mem.clone())
            .collect();
        writable_mems.sort();
        EngineError::UnknownMem {
            name: name.to_string(),
            known_mems,
            writable_mems,
        }
    }
}
