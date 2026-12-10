//! Parameter structs for the runtime mem-lifecycle tools —
//! `memstead_mem_create` and `memstead_mem_delete`.
//!
//! These are the on-the-wire shapes agents send; the MCP handlers
//! translate them before calling the orchestrators.

use rmcp::schemars;

/// On-the-wire shape mirroring `memstead_schema::VcsConfig` with a
/// `JsonSchema` derivation for rmcp tool routing. Kept separate from the
/// core type so the schema crate does not need a `schemars` dependency
/// just to support one MCP-facing parameter. The fields and semantics
/// match 1:1 — see `memstead_schema::VcsConfig` for the canonical
/// documentation.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(rename_all = "camelCase")]
pub struct VcsConfigInput {
    #[schemars(description = "Path to the gitdir relative to the new mem's root.")]
    pub gitdir: String,
    #[schemars(
        description = "Path to the worktree relative to the new mem's root. Defaults to `\".\"` (mem root) when omitted."
    )]
    #[serde(default = "default_worktree")]
    pub worktree: String,
}

fn default_worktree() -> String {
    ".".to_string()
}

impl From<VcsConfigInput> for memstead_schema::VcsConfig {
    fn from(v: VcsConfigInput) -> Self {
        Self {
            gitdir: v.gitdir,
            worktree: v.worktree,
        }
    }
}

/// Wire-shape recovery action for `memstead_mem_create`. The
/// storage-residue refusal path exposes three explicit
/// recovery options the caller picks via this enum. The wire
/// tokens (`reattach` / `force_overwrite` / `hard_cleanup_first`)
/// match `memstead_base::RecoveryAction::as_wire_str()` so the
/// MCP serde shape and the CLI flag bridge converge on a single
/// engine-side enum.
#[derive(Debug, Clone, Copy, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryActionInput {
    /// Adopt the residual entities; skip the seed commit. Default
    /// when the residue was left by a deliberate `memstead mem
    /// unregister`. Explicit `reattach` overrides the default for
    /// crash-residue scenarios where the operator has verified the
    /// content is safe to adopt.
    Reattach,
    /// Destroy the residue, then proceed with the normal create
    /// path: the residual branch and its `__MEMSTEAD` config blob are
    /// pruned in one ref-edit transaction before the fresh seed
    /// commit. Prior entities are gone by design.
    ForceOverwrite,
    /// Refuse with `MEM_STORAGE_RESIDUE_DETECTED` and change nothing.
    /// Hard barrier against automatic recovery, for a caller that
    /// wants the residue handled by an explicit `reattach` or
    /// `force_overwrite`.
    HardCleanupFirst,
}

impl From<RecoveryActionInput> for memstead_base::RecoveryAction {
    fn from(v: RecoveryActionInput) -> Self {
        match v {
            RecoveryActionInput::Reattach => memstead_base::RecoveryAction::Reattach,
            RecoveryActionInput::ForceOverwrite => memstead_base::RecoveryAction::ForceOverwrite,
            RecoveryActionInput::HardCleanupFirst => {
                memstead_base::RecoveryAction::HardCleanupFirst
            }
        }
    }
}

/// Parameters for `memstead_mem_create`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemCreateParams {
    #[schemars(
        description = "Unique name for the new mem — the full hierarchical identifier (e.g. `\"sub-mem\"` for flat layouts or `\"team/sub-mem\"` for hierarchical layouts); the value flows through verbatim. Grammar: lowercase ASCII letters, digits, hyphens; segments separated by `/`; no leading, trailing, or double slashes. Must not collide with any currently-registered mem."
    )]
    pub name: String,
    #[schemars(
        description = "Target filesystem location. Absolute path, or relative to the workspace root. Canonicalized before the allowlist check — `./a/../b` is reduced to `./b` prior to matching."
    )]
    pub location: String,
    #[schemars(
        description = "Schema pin for the new mem. Format: `name@x.y.z` — e.g. `default@1.3.0`. Resolved against the per-mem schema registry at init time."
    )]
    pub schema: String,
    #[schemars(
        description = "Optional VCS layout override. Shape: `{ \"gitdir\": \".git\", \"worktree\": \".\" }` (default isolated) or `{ \"gitdir\": \"../.git\", \"worktree\": \"..\" }` (shared-gitdir idiom). Paths are relative to the new mem's root. When absent, the engine uses the isolated default."
    )]
    pub vcs: Option<VcsConfigInput>,
    #[schemars(
        description = "Optional human-readable display title applied at creation — display text, not identity (the mem is always addressed by `name`). Same validation and storage as the CLI's `mem set-title`. Omit to leave the mem untitled."
    )]
    #[serde(default)]
    pub title: Option<String>,
    #[schemars(
        description = "Optional one-line description applied at creation — embedded in `.mem` archive exports and surfaced on rosters. Same storage as the CLI's `mem set-description`."
    )]
    #[serde(default)]
    pub description: Option<String>,
    #[schemars(
        description = "Optional subject block applied at creation — `{scope, method?, exclusions?}`: what the mem covers, how its content was arrived at, and what was deliberately left out. Same storage as the CLI's `mem set-subject`."
    )]
    #[serde(default)]
    pub subject: Option<MemSubjectInput>,
    #[schemars(
        description = "Agent-authored provenance note recorded in the seed commit's body (≤280 chars). One sentence describing why this mem was created."
    )]
    pub note: Option<String>,
    #[schemars(
        description = "Explicit recovery action when on-disk storage residue is detected at the composed branch path. Three accepted values: `reattach` (adopt the residual entities and the leftover's own schema pin, whatever `schema` names; skip the seed commit), `force_overwrite` (destroy the residue — it is removed atomically, so either the residue is gone and the mem is created or nothing changed; the prior entities are gone by design), `hard_cleanup_first` (refuse with `MEM_STORAGE_RESIDUE_DETECTED` and change nothing, for a caller that wants the residue handled by an explicit `reattach` or `force_overwrite`). When omitted, the engine routes by whether the residue was left by a deliberate `memstead mem unregister`: such residue defaults to `reattach` and emits a `MEM_REATTACHED_AFTER_UNREGISTER` warning; residue from a crash refuses with `MEM_STORAGE_RESIDUE_DETECTED`. Bare create against a name with no residue ignores this field."
    )]
    pub recovery: Option<RecoveryActionInput>,
    #[schemars(
        description = "Inline the resolved schema body on the response (byte-identical to `memstead_schema(name=<resolved-schema>)` at the same verbosity). Default `false` — the response carries only `schema_ref`, `name`, `location`, and `seed_write_id`. Set to `true` for first-time-schema callers that want one round-trip instead of two; the schema is workspace-stable, so for the agent's second+ mem on the same schema the omitted default is the right call."
    )]
    #[serde(default)]
    pub include_schema: bool,
    #[schemars(
        description = "Verbosity of the inlined schema body when `include_schema: true`. `\"lite\"` (default, absent) inlines the cheap cold-start skeleton (entity-type names + section keys + field shapes, relationship names + endpoints, the alias pointer; prose dropped) — the right pairing for a first-mem create that only needs to orient, and byte-identical to `memstead_schema`'s default reply. `\"full\"` inlines the complete schema — byte-identical to `memstead_schema(name=<resolved-schema>, verbosity=\"full\")`. Ignored when `include_schema` is false. Any value other than `\"full\"`/`\"lite\"` returns `INVALID_INPUT` naming the bad value."
    )]
    pub schema_verbosity: Option<String>,
    #[schemars(
        description = "Optional per-instance writing guidance, written verbatim into the new mem's config `writeGuidance` map in the seed commit. An opaque string-keyed JSON object — e.g. `{ \"phase_context\": \"early design\", \"stack\": \"Rust\" }`. The engine never interprets the keys (schema-strictness D8 — `writeGuidance` is client-owned vocabulary); a client that read the resolved schema package's `mem-template.json` fills the instance keys and passes them here. Omit (or pass `{}`) to seed no guidance."
    )]
    #[serde(default)]
    pub write_guidance: std::collections::HashMap<String, serde_json::Value>,
    #[serde(default)]
    #[schemars(description = crate::tools::mutation::ROLE_PARAM_DESCRIPTION)]
    pub role: Option<String>,
    #[serde(default)]
    #[schemars(description = crate::tools::mutation::IDENTITY_PARAM_DESCRIPTION)]
    pub identity: Option<String>,
}

/// Parameters for `memstead_mem_set_schema` — the integrity-driven
/// schema-migration trigger.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemSetSchemaParams {
    #[schemars(description = "Name of the writable mem whose schema pin is being set.")]
    pub mem: String,
    #[schemars(
        description = "Target schema ref, exact `name@x.y.z`. Must resolve against the loaded schema catalogue (mem-pinned, workspace, built-in); a ref no source holds refuses with SCHEMA_NOT_FOUND, one whose package is present and does not load with SCHEMA_LOAD_FAILED (the loader's fault in the details), malformed refs with INVALID_INPUT."
    )]
    pub schema: String,
    #[schemars(
        description = "Optional provenance note (≤280 chars). Reserved: the pin lives in workspace state today (no mem commit is produced), so the note is accepted for wire-compat and recorded once the pin-relocation cut moves the schema pin into mem config."
    )]
    pub note: Option<String>,
    #[serde(default)]
    #[schemars(description = crate::tools::mutation::ROLE_PARAM_DESCRIPTION)]
    pub role: Option<String>,
    #[serde(default)]
    #[schemars(description = crate::tools::mutation::IDENTITY_PARAM_DESCRIPTION)]
    pub identity: Option<String>,
}

/// Parameters for `memstead_mem_set_version`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemSetVersionParams {
    #[schemars(description = "Name of the mem whose `version` field is being updated.")]
    pub name: String,
    #[schemars(
        description = "New semver version (e.g. `0.2.0`, `1.0.0-beta.1`). Validated as semver; malformed values refuse with `INVALID_INPUT`. The version is consumed by `memstead_export --format mem` to stamp the archive filename and the `.mem` archive's published config — bump before publishing. Initial mem-create seeds `0.1.0` so this surface is the only path that needs to be invoked when an agent or operator is ready to ship."
    )]
    pub version: String,
    #[schemars(
        description = "Optional provenance note (≤280 chars) recorded on the version-bump commit body. When the workspace sets `require_notes`, omitting it rides a non-blocking `NOTE_MISSING` warning (the bump still lands)."
    )]
    pub note: Option<String>,
    #[serde(default)]
    #[schemars(description = crate::tools::mutation::ROLE_PARAM_DESCRIPTION)]
    pub role: Option<String>,
    #[serde(default)]
    #[schemars(description = crate::tools::mutation::IDENTITY_PARAM_DESCRIPTION)]
    pub identity: Option<String>,
}

/// Parameters for `memstead_mem_delete`.
///
/// The MCP surface collapses to one verb that always means destructive.
/// The earlier `delete_files: bool` parameter retired — agents have no legitimate
/// need to "preserve storage but unregister"; the router-only
/// unregister-preserve-storage workflow stays reachable via the CLI's
/// `memstead mem unregister` verb (operator-only). The MCP wrapper
/// hardcodes `delete_files: true` when invoking the engine, so the
/// promised refusals (`MEM_REFERENCED_BY_POLICY`,
/// `MEM_HAS_INCOMING_REFS`) and the policy scrub on success always
/// fire.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemDeleteParams {
    #[schemars(description = "Name of the mem to destroy.")]
    pub name: String,
    #[schemars(
        description = "Agent-authored provenance note (≤280 chars). On a mem-repo workspace it rides the prune commit on the schema-and-config ref, the one commit a deletion produces, beside the role and identity trailers; a folder-mem deletion produces no commit to carry it. Under `require_notes` a missing note warns `NOTE_MISSING`."
    )]
    pub note: Option<String>,
    #[serde(default)]
    #[schemars(description = crate::tools::mutation::ROLE_PARAM_DESCRIPTION)]
    pub role: Option<String>,
    #[serde(default)]
    #[schemars(description = crate::tools::mutation::IDENTITY_PARAM_DESCRIPTION)]
    pub identity: Option<String>,
}

/// Subject block for mem curation — mirrors
/// `memstead_schema::MemSubject`.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemSubjectInput {
    #[schemars(description = "What this mem covers. Required to set the block.")]
    pub scope: String,
    #[schemars(description = "How the mem's content was arrived at.")]
    #[serde(default)]
    pub method: Option<String>,
    #[schemars(
        description = "What was considered and deliberately left out — prose statements, order preserved."
    )]
    #[serde(default)]
    pub exclusions: Option<Vec<String>>,
}

impl MemSubjectInput {
    /// Lower into the engine's config shape.
    pub(crate) fn into_engine(self) -> memstead_schema::MemSubject {
        memstead_schema::MemSubject {
            scope: self.scope,
            method: self.method,
            exclusions: self.exclusions.unwrap_or_default(),
        }
    }
}

/// Parameters for `memstead_mem_configure` — set what is present.
///
/// One behaviour, no action discriminator: each optional field left
/// absent is untouched; an empty string (`title` / `description`) or
/// `clear_subject: true` clears that field. Gate-free like the sibling
/// setters (`memstead_mem_set_version` / `_set_schema`): no
/// `[[mem_management.*]]` allowlist applies — but every structural
/// gate does (unknown mem refuses `UNKNOWN_MEM`, read-only mounts
/// refuse `READ_ONLY_MOUNT`).
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemConfigureParams {
    #[schemars(description = "Name of the mem to configure (must be a registered writable mem).")]
    pub name: String,
    #[schemars(
        description = "New display title. Absent = untouched; empty string = clear (the roster falls back to the mem name)."
    )]
    #[serde(default)]
    pub title: Option<String>,
    #[schemars(
        description = "New one-line description. Absent = untouched; empty string = clear."
    )]
    #[serde(default)]
    pub description: Option<String>,
    #[schemars(
        description = "New subject block `{scope, method?, exclusions?}`. Absent = untouched; to clear the block as a unit pass `clear_subject: true` instead."
    )]
    #[serde(default)]
    pub subject: Option<MemSubjectInput>,
    #[schemars(
        description = "Clear the subject block as a unit. Mutually exclusive with `subject` (both set refuses `INVALID_INPUT`)."
    )]
    #[serde(default)]
    pub clear_subject: bool,
    #[schemars(
        description = "Declared process mem: the mounted mem, pinned to an `ingest@*` schema, that holds this mem's process tier (verification targets, findings, inquiry entries). The declaration wins over the binding-name convention on the brief and the open-questions health axis. Absent = untouched; empty string = clear (back to the convention). A name that is not mounted, not pinned to `ingest@*`, or the mem itself refuses `PROCESS_MEM_NOT_ELIGIBLE` with `details.reason`."
    )]
    #[serde(default)]
    pub process_mem: Option<String>,
    #[schemars(
        description = "Optional provenance note (≤280 chars) recorded on each field's config commit."
    )]
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    #[schemars(description = crate::tools::mutation::ROLE_PARAM_DESCRIPTION)]
    pub role: Option<String>,
    #[serde(default)]
    #[schemars(description = crate::tools::mutation::IDENTITY_PARAM_DESCRIPTION)]
    pub identity: Option<String>,
}
