//! `memstead mem init` / `memstead mem delete` — the mem-repo-only
//! mem-lifecycle CLI front-ends.
//!
//! Both subcommands call the
//! engine in-process via `memstead_base::mem_management::create_mem` /
//! `delete_mem`. An earlier design spawned `memstead-mcp --operator-mode`
//! as a child process and drove the matching MCP tool over JSON-RPC
//! — wire-format parity with the agent path was the intent,
//! but the CLI-as-MCP-consumer relationship cut against the layering
//! posture that CLI and MCP are sibling surfaces over the
//! engine (AGENTS.md's parity rule). In-process
//! collapses CLI and MCP onto the same Rust call, with `operator_mode:
//! true` hardcoded at the call site so the engine bypasses the
//! `[[mem_management.create]]` / `[[mem_management.delete]]`
//! allowlists and the `MEM_REFERENCED_BY_POLICY` safeguard for these
//! two operator-tool surfaces (matching the spirit of the
//! transport-establishes-posture rule).
//!
//! Outer-repo gitignore: a CLI-only concern. The shared helper in
//! [`crate::outer_gitignore`] walks upward from the workspace root
//! looking for an enclosing `.git/`, then idempotently appends the
//! workspace path (or `mem-repo/` inside it) to the outer repo's
//! `.gitignore`. Refused for `$HOME` and disabled by `--no-gitignore`.

use std::path::PathBuf;

use clap::{Args, Subcommand, ValueEnum};

use crate::CliError;
use crate::outer_gitignore::{OuterRepoOutcome, apply_outer_gitignore};
use crate::output::ExitKind;
use crate::setup::{CliContext, CliEngine, find_workspace_root};
use memstead_base::mem_management::{
    self, MemCreateParams, MemCreateResponse, MemDeleteParams, MemDeleteResponse, MemForkParams,
    MemForkResponse,
};

/// Subcommands under `memstead mem`.
#[derive(Subcommand, Debug)]
pub enum MemAction {
    /// Register a new mem via the engine's mem-management
    /// orchestrator.
    Init(InitArgs),
    /// Create a mem as a fork of another git-branch mem at a recorded
    /// ancestor: `<SOURCE>[@<SHA>] <NAME>`. The new branch starts at
    /// the source's commit (its tip, or the given sha the source
    /// reaches) and makes one commit of its own above it, the fork
    /// commit, which moves the anchors and derivations sidecar ids and
    /// the mem-qualified self-links from the source's name to the new
    /// one; the config is the source's with `forkedFrom` (source, sha,
    /// remote, base: the fork commit) written in and the source's schema
    /// pin copied, the source's outgoing cross-link grants ride under
    /// the new name, and the mount is registered. A fork starts with no
    /// check records. With `--remote <NAME>` the source branch
    /// and config are fetched from that mem-repo remote instead; the
    /// fetched tree is validated as `pull` validates, no grant is
    /// inherited, and a schema pin this workspace cannot resolve refuses
    /// naming `memstead schema install`. With `--remote <NAME> --adopt`
    /// the fork branch already exists on the remote (a fork of a mounted
    /// mem made elsewhere and pushed): it is fetched and mounted as a
    /// fork of the local source at their nearest common commit, with no
    /// commit of its own and no engine registry ref needed on the remote.
    /// The name obeys the create rules like `mem init`; every refusal
    /// lands nothing.
    Fork(ForkArgs),
    /// Mount a mem that already exists as a branch, with a chosen
    /// capability: a branch of this workspace's own mem-repo
    /// (`--branch`), of another mem-repo's git directory (`--branch`
    /// with `--gitdir`), or of a configured remote, fetched first
    /// (`--remote`). Lays no storage and no seed commit: the mount
    /// serves the branch as it is, with its history. Writes nothing
    /// into a git directory other than this workspace's own mem-repo.
    /// A running engine in the workspace serves the mem from its next
    /// operation on. A branch whose schema pin does not resolve in
    /// this workspace refuses with the code of the cause
    /// (`SCHEMA_NOT_FOUND`, or `SCHEMA_LOAD_FAILED` with the loader's
    /// fault for a package that is present and does not load), and
    /// nothing is mounted. Remove the mount with `memstead mem
    /// unregister`.
    Mount(MountArgs),
    /// Router-only removal — unregisters the mem from the workspace
    /// but leaves its stored content in place for archive workflows.
    /// Cross-mem grants pointing at the unregistered mem stay valid
    /// (the data they rely on survives); a follow-up `memstead mem init
    /// <same name>` re-attaches against the preserved storage. Refuses
    /// with `MEM_HAS_INCOMING_REFS` when entities in other mems still
    /// link into this one — remove those incoming cross-mem references
    /// first (mirrors `mem delete`'s precondition). A mount that is out
    /// of service (quarantined) leaves the roster the same way, whatever
    /// its capability and whatever put it out of service: nothing of its
    /// content is read or locked, storage that is gone gets nothing
    /// written, and entities of other mems in service that point into
    /// it are reported as detached referrers and are no reason to
    /// refuse.
    Unregister(UnregisterArgs),
    /// Storage-destroying removal — unregisters the mem AND deletes
    /// its stored content. Refuses with `MEM_REFERENCED_BY_POLICY`
    /// when any other writable mem has a `cross_mem_links` grant
    /// pointing at the target (revoke the grant first). For router-only
    /// removal that keeps the storage, use `memstead mem unregister`,
    /// which is also what removes a quarantined mount: destroying a mem
    /// that is out of service refuses `MEM_QUARANTINED`, whatever else
    /// in the workspace is out of service. Storage that is not the
    /// mem's own is never destroyed: a branch mounted out of another
    /// workspace's git directory (that workspace deletes it; leave it
    /// here with `mem unregister`) and a folder that holds the storage
    /// of another mem the roster names (that mem leaves first) refuse
    /// before anything changes.
    Delete(DeleteArgs),
    /// Rename a mem: `<old> <new>`, complete across every surface
    /// that carries the name — entity-id prefixes, cross-mem edges and
    /// wiki-links in every writable mem, anchors, workspace grants,
    /// bindings, sync-state, findings store, and on a git-branch mem
    /// the check rows its store holds — with the mem's commit
    /// history preserved (a branch move, never a fresh seed). Agent
    /// mode requires the old name to pass `[[mem_management.delete]]`
    /// AND the new name to pass `[[mem_management.create]]` (schema
    /// pin unchanged). An interrupted rename is completable by
    /// re-issuing the same command. Read-only mounts refuse.
    Rename(RenameArgs),
    /// Update a mem's `version` field. The version is consumed by
    /// `memstead export --format mem` to stamp the archive filename and
    /// the `.mem` archive's published config. `version` is seeded at
    /// init (`0.1.0`); bump via this command before publishing.
    #[command(name = "set-version")]
    SetVersion(SetVersionArgs),
    /// Set a mem's schema pin — the integrity-driven schema-migration
    /// trigger. Already-integral mems switch immediately; otherwise
    /// the mem enters dual-pin migration (writes validate against
    /// the target) and the response lists the non-integral entities.
    /// Re-issue after repairing to complete the switch. A completed
    /// switch re-stamps the mem's mutation stamp (the marker the
    /// `ENGINE_VERSION_SKEW` hint reads) with the target; a dual-pin
    /// entry leaves it on the old generation, and `stamped_schema` in
    /// the response names what the marker carries after the call.
    #[command(name = "set-schema")]
    SetSchema(SetSchemaArgs),
    /// Set a mem's one-line `description` — embedded in `.mem` archive
    /// exports and surfaced on the registry card at publish time. An
    /// empty string clears the field. Set it before `memstead export` /
    /// `memstead publish` so the shared archive carries its card text.
    #[command(name = "set-description")]
    SetDescription(SetDescriptionArgs),
    /// Set a mem's human-readable display `title` — display text, NOT
    /// identity (the mem name stays the sole handle everywhere). Every
    /// surface that prints a mem prefers the title and falls back to
    /// the name. An empty string clears it.
    #[command(name = "set-title")]
    SetTitle(SetTitleArgs),
    /// Set a mem's `subject` block — scope, optional method, and the
    /// deliberate exclusions — published verbatim in archives and on
    /// the registry mem page. Passing only the name with no fields
    /// clears the block as a unit.
    #[command(name = "set-subject")]
    SetSubject(SetSubjectArgs),
    /// Set (or clear) one opaque sync-state token in a mem's config —
    /// the pipeline layer's durable "last synced source state" baseline.
    /// `<KEY>` and `<TOKEN>` are opaque to the engine (the binding layer
    /// keys per `<binding-id>/<facet>#synced` and owns the token's
    /// meaning). An empty `<TOKEN>` clears the key. Written into the
    /// per-mem config and surfaced verbatim on `memstead workspace dump`.
    #[command(name = "set-sync-state")]
    SetSyncState(SetSyncStateArgs),
    /// Mark (or unmark) a mem as internal — hidden from the default
    /// `memstead overview` roster and public projections, while staying a
    /// real, inspectable (`overview --mem <name>`), deletable mem. Ingest
    /// process-state mems are flagged this way.
    #[command(name = "set-internal")]
    SetInternal(SetInternalArgs),
    /// Declare (or clear) a mem's paired process mem: the mem holding its
    /// process tier (verification targets, findings, inquiry entries),
    /// which `projection brief` and the open-questions health axis pair
    /// it with. The declaration wins over the binding-name convention
    /// (`<mem>/<stem>`, or `<mem>-<stem>` for a nested destination). The
    /// process mem must be a mounted mem pinned to an `ingest@*` schema
    /// and not the mem itself (`PROCESS_MEM_NOT_ELIGIBLE` otherwise);
    /// `--clear` returns the mem to the convention.
    #[command(name = "set-process-mem")]
    SetProcessMem(SetProcessMemArgs),
    /// Enumerate every mounted mem in the workspace with its
    /// schema pin, version, entity count, and capability (writable
    /// vs read-only). Markdown by default; pass `--json` (root flag)
    /// for the structured envelope.
    List(ListArgs),
}

/// `memstead mem fork <SOURCE>[@<SHA>] <NAME> [--remote <NAME>]` arguments.
#[derive(Args, Debug)]
pub struct ForkArgs {
    /// The source mem, optionally with the commit to start at:
    /// `<source>` forks at the source branch's tip, `<source>@<sha>` at
    /// that commit (a full or abbreviated sha; it must be on the source
    /// branch, `UNKNOWN_REF` otherwise). Local form: a mounted
    /// git-branch mem of the workspace's mem-repo (a folder, archive or
    /// in-memory source refuses `INVALID_INPUT`). With `--remote`: the
    /// branch and the config of that name on the remote.
    pub source: String,

    /// The new mem's name: the full hierarchical identifier, under the
    /// same grammar and `[[mem_management.create]]` rules as `mem init`
    /// (`MEM_PATH_NOT_ALLOWED`, `MEM_SCHEMA_NOT_ALLOWED`); an existing
    /// name refuses `MEM_NAME_COLLISION`, a name a branch sits above or
    /// below `MEM_NAME_REF_CONFLICT`.
    pub name: String,

    /// Fetch the source branch and its config from this mem-repo remote
    /// (`memstead mem-repo remote-add`) instead of a mounted mem. Your
    /// own schema and mem registry is never changed by the fetch (only
    /// the fork's config is added), the fetched tree is validated against
    /// the source's schema pin before the mount exists
    /// (`SCHEMA_VIOLATION_IN_FETCH`), and the pin must resolve in this
    /// workspace (`SCHEMA_NOT_FOUND`, remedy `memstead schema install`;
    /// `SCHEMA_LOAD_FAILED` with the loader's fault where this
    /// workspace holds the package and cannot load it).
    /// No grant is inherited from a remote; the create rule's
    /// `default_cross_links` apply as for any created mem. Unknown
    /// remote: `UNKNOWN_REMOTE`; a configured one that cannot be reached:
    /// `REMOTE_UNREACHABLE`; a branch the remote lacks: `UNKNOWN_REF`.
    #[arg(long)]
    pub remote: Option<String>,

    /// The fork branch already exists on the remote: adopt it. With
    /// `--remote <NAME> --adopt`, `<SOURCE>` is a mounted mem of this
    /// workspace and the remote carries a branch named `<NAME>` (a fork
    /// of it made elsewhere: by the engine on another machine and
    /// pushed, or by a server that accepts proposal branches). The
    /// branch is fetched, its ancestor is the nearest commit it shares
    /// with the local source branch (`UNKNOWN_REF` when there is none:
    /// not a fork of this mem), the fetched tree is validated against
    /// the local source's schema pin as `pull` validates, and the new
    /// mem's branch is created at the fetched tip with no commit of its
    /// own: its config is derived from the local source (`forkedFrom`
    /// names the source, the ancestor, the remote and, when the branch
    /// carries the engine's fork commit, that commit as `base`; a
    /// branch made without one reads as based on its ancestor). The
    /// remote needs no engine registry ref in this form. A remote branch
    /// `<NAME>` that does not exist refuses `UNKNOWN_REF`;
    /// `<SOURCE>@<sha>` is refused beside it (the fork starts at the
    /// remote tip).
    #[arg(long, requires = "remote")]
    pub adopt: bool,

    /// Optional provenance note (≤280 chars) recorded on the fork's
    /// config commit. Under `require_notes` a missing note warns
    /// `NOTE_MISSING`.
    #[arg(long)]
    pub note: Option<String>,

    /// Bypass the workspace `[[mem_management.create]]` allowlist for
    /// this invocation. See `InitArgs::operator_mode` for the design
    /// rationale. Also settable via `MEMSTEAD_OPERATOR_MODE=1`.
    #[arg(long = "operator-mode")]
    pub operator_mode: bool,
}

/// `memstead mem list` — no positional args. The verb itself is the
/// signal; `--json` (root-level) toggles the output shape.
#[derive(Args, Debug)]
pub struct ListArgs {}

/// `memstead mem set-version <NAME> <VERSION>` arguments.
#[derive(Args, Debug)]
pub struct SetVersionArgs {
    /// Mem name (the leaf-folder identifier the engine assigned at
    /// init time). Must already be registered in the workspace.
    pub name: String,

    /// New semver version (e.g. `0.2.0`, `1.0.0-beta.1`). Malformed
    /// values refuse with `INVALID_INPUT`. The engine bypasses the
    /// mem-create allowlist for this surface — set-version is
    /// gate-free.
    pub version: String,

    /// Optional provenance note (≤280 chars) recorded on the
    /// version-bump commit body, like the other commit-producing
    /// mem-lifecycle commands. When the workspace sets
    /// `require_notes`, omitting it rides a non-blocking `NOTE_MISSING`
    /// warning (the bump still lands).
    #[arg(long)]
    pub note: Option<String>,
}

/// `memstead mem set-description <NAME> <DESCRIPTION>` arguments.
#[derive(Args, Debug)]
pub struct SetDescriptionArgs {
    /// Mem name (must be registered in the workspace).
    pub name: String,

    /// One-line description of the mem — what a registry visitor (or
    /// an agent browsing the catalogue) should know before installing.
    /// An empty string clears the field.
    pub description: String,

    /// Optional provenance note (≤280 chars) recorded on the commit
    /// body, like the other commit-producing mem-lifecycle commands.
    #[arg(long)]
    pub note: Option<String>,
}

/// `memstead mem set-sync-state <NAME> <KEY> <TOKEN>` arguments.
#[derive(Args, Debug)]
pub struct SetSyncStateArgs {
    /// Mem name (must be registered in the workspace).
    pub name: String,

    /// Opaque sync-state key. The binding layer keys per
    /// `<binding-id>/<facet>#synced` (and `#verified`), but the engine
    /// treats it as an arbitrary string.
    pub key: String,

    /// Opaque token recording the source state last synced under
    /// `<KEY>` (git → commit id, graph → snapshot token, filesystem →
    /// a JSON-stringified stat digest). An **empty** value clears the
    /// key. The engine never parses it.
    pub token: String,

    /// Optional provenance note (≤280 chars) recorded on the commit
    /// body, like the other commit-producing mem-lifecycle commands.
    #[arg(long)]
    pub note: Option<String>,
}

/// `memstead mem set-schema <NAME> <SCHEMA>` arguments.
#[derive(Args, Debug)]
pub struct SetSchemaArgs {
    /// Mem name (must be registered in the workspace).
    pub name: String,

    /// Target schema ref, exact `name@x.y.z`. Must resolve against
    /// the loaded schema catalogue; a ref no source holds refuses
    /// with `SCHEMA_NOT_FOUND`, one whose package is present and does
    /// not load with `SCHEMA_LOAD_FAILED` (the loader's fault in the
    /// details), malformed refs with `INVALID_INPUT`.
    pub schema: String,
}

/// `memstead mem init <path>` arguments.
///
/// `--vcs-shared` translates into the engine's `vcs` block;
/// `--no-gitignore` suppresses the outer-repo `.gitignore` append. The
/// `<path>` argument supplies the new mem's `location` (relative
/// to the workspace root) plus its `name` (basename of the path); a
/// slashed `<a>/<b>` form additionally derives `--org-path a` so
/// `memstead mem init a/b` and `memstead mem init b --org-path a` produce
/// identical engine calls. Cross-mem edge authorization is
/// workspace-level policy (`[cross_mem_links]` in `.memstead/workspace.toml`); the
/// previous `--belongs-to` flag is gone.
#[derive(Args, Debug)]
pub struct InitArgs {
    /// Mem name — the full hierarchical identifier (e.g. `foo` for
    /// a flat-layout mem, `team/sub-mem` for a hierarchical
    /// layout). The value flows through to the engine verbatim with no
    /// auto-split or composition step. Grammar:
    /// `[a-z0-9-]+(/[a-z0-9-]+)*` — lowercase ASCII letters, digits,
    /// hyphens; segments separated by `/`; no leading, trailing, or
    /// double slashes (validated engine-side; bad names return
    /// `INVALID_INPUT`).
    pub path: PathBuf,

    /// Schema pin (`name@x.y.z`) for the new mem. Defaults to
    /// `default@1.3.0` — the same pin `memstead init` and `memstead
    /// quickstart` write, so every bootstrap verb produces one schema.
    #[arg(long, default_value = "default@1.3.0")]
    pub schema: String,

    /// Pass a shared-gitdir `vcs` block to `memstead_mem_create`:
    /// `{ "gitdir": "../.git", "worktree": ".." }`. Without this flag the
    /// engine uses the default isolated layout.
    #[arg(long)]
    pub vcs_shared: bool,

    /// Skip outer-repo `.gitignore` auto-append. Useful when the user
    /// intends to track the workspace as a git submodule, or when the
    /// detection heuristic would pick the wrong outer repo.
    #[arg(long)]
    pub no_gitignore: bool,

    /// Optional provenance note recorded in the seed commit's body
    /// (≤280 chars). Forwarded as the MCP tool's `note` parameter.
    #[arg(long)]
    pub note: Option<String>,

    /// Adopt residual entities left by a prior `memstead mem unregister`
    /// at this mem's path instead of failing on detected residue.
    /// Default when the residue carries an `unregistered_at` tombstone
    /// (the deliberate unregister signal); pass `--reattach` explicitly
    /// to override for crash-residue you have verified is safe to adopt.
    /// A reattach keeps the leftover's own schema pin: `--schema` is
    /// not applied to a mem that already exists, and the reply names
    /// the pin that was adopted. Mutually exclusive with
    /// `--force-overwrite` and `--hard-cleanup-first`.
    #[arg(long, group = "recovery_action")]
    pub reattach: bool,

    /// Destroy residual storage at this mem's path and proceed with a
    /// fresh create: the residue is removed atomically — either it is
    /// gone and the mem is created, or nothing changed — and the prior
    /// entities are gone by design.
    /// Mutually exclusive with `--reattach` and `--hard-cleanup-first`.
    #[arg(long = "force-overwrite", group = "recovery_action")]
    pub force_overwrite: bool,

    /// Refuse with `MEM_STORAGE_RESIDUE_DETECTED` and change nothing: a
    /// hard barrier for a caller that wants residue handled by an
    /// explicit `--reattach` or `--force-overwrite`, never recovered
    /// automatically. A mem delete does not remove residue: the name is
    /// off the roster, so it answers that the mem is unknown. Mutually
    /// exclusive with `--reattach` and `--force-overwrite`.
    #[arg(long = "hard-cleanup-first", group = "recovery_action")]
    pub hard_cleanup_first: bool,

    /// Bypass the workspace `[[mem_management.create]]` allowlist
    /// for this invocation. The CLI honours the allowlist by default
    /// (matching the MCP-surface posture); operator-mode is explicit
    /// opt-in. Also settable via the `MEMSTEAD_OPERATOR_MODE=1` env var for
    /// script convenience; the flag wins when both are set. Use this
    /// when the CLI invocation is the operator administering the
    /// workspace itself (initial scaffold, recovery flows) rather than
    /// scripted/agent usage.
    #[arg(long = "operator-mode")]
    pub operator_mode: bool,

    /// Explicit storage backend for the new mem. Omit to use the
    /// workspace-shape default (git-branch in a mem-repo workspace,
    /// folder otherwise). `folder` creates a plain-markdown folder mem
    /// at the mem's location even inside a mem-repo workspace — its
    /// files sit visibly in the outer tree; `git-branch` requires a
    /// mem-repo and refuses without one.
    #[arg(long, value_enum)]
    pub storage: Option<StorageArg>,

    /// Explicit on-disk location for the new mem, overriding the
    /// default `<workspace_root>/<name>`. Relative paths anchor at the
    /// workspace root and may leave it (`--location ../public/engineering`
    /// — the monorepo/submodule case); the expressed form is preserved
    /// in `mounts.json`, so a relative location stays clone-portable
    /// while an absolute one stays machine-pinned. The location's
    /// basename must equal the mem name's last segment
    /// (engine-enforced). Meaningful for folder-backed mems only —
    /// git-branch storage derives its identity from the mem name and
    /// ignores location. Out-of-root locations refuse for agent-mode
    /// calls (`MEM_PATH_NOT_ALLOWED` / `outside_workspace`); pass
    /// `--operator-mode` when the operator is placing the mem.
    #[arg(long)]
    pub location: Option<PathBuf>,

    /// Optional per-instance writing guidance as a JSON object, written
    /// verbatim into the new mem's config `writeGuidance` map — e.g.
    /// `--write-guidance '{"phase_context":"early design","stack":"Rust"}'`.
    /// Opaque to the engine (the keys are
    /// client-owned vocabulary); a wrapper that read the schema
    /// package's `mem-template.json` fills the instance keys. Omit to
    /// seed no guidance. Must be a JSON object; anything else refuses
    /// with `INVALID_INPUT`.
    #[arg(long = "write-guidance")]
    pub write_guidance: Option<String>,
}

/// `--storage` values for `memstead mem init` — the CLI face of
/// [`mem_management::StorageKind`]. Kebab-case on the wire
/// (`folder` / `git-branch`).
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageArg {
    /// Plain-markdown folder mount at the mem's location — files
    /// visible in the outer tree, even inside a mem-repo workspace.
    Folder,
    /// Per-mem branch in the workspace's mem-repo. Refuses when the
    /// workspace has no `mem-repo/.git/`.
    GitBranch,
}

impl From<StorageArg> for mem_management::StorageKind {
    fn from(arg: StorageArg) -> Self {
        match arg {
            StorageArg::Folder => mem_management::StorageKind::Folder,
            StorageArg::GitBranch => mem_management::StorageKind::GitBranch,
        }
    }
}

/// The access a mount gives.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapabilityArg {
    /// Entities read; every write refuses `READ_ONLY_MOUNT`.
    ReadOnly,
    /// Entities read and written.
    Write,
}

/// `memstead mem mount <name>` arguments. Exactly one of `--branch`
/// and `--remote` names where the branch comes from.
///
/// The mem's schema pin and configuration are read from the registry
/// of the git directory that holds the branch. Where that registry has
/// no entry for the mem, `--schema` names the pin: for a branch of
/// this workspace's own mem-repo the entry is then written there (from
/// the fetched copy of the remote's registry when that lists the mem);
/// for a branch of another git directory nothing is written there and
/// the pin is kept on the mount.
///
/// Refuses `MEM_NAME_COLLISION` for a name already mounted,
/// `UNKNOWN_REF` for a branch that does not exist, `UNKNOWN_REMOTE`
/// for a remote that is not configured, `INVALID_INPUT` when no
/// registry entry and no `--schema` name the pin or when the git
/// directory is no mem-repo, and `MEM_PATH_NOT_ALLOWED`
/// when the workspace's `[[mem_management.create]]` rules do not admit
/// the name. A refusal leaves the mount roster as it was.
#[derive(Args, Debug)]
#[command(group(
    clap::ArgGroup::new("mount_source")
        .required(true)
        .args(["branch", "remote"])
))]
pub struct MountArgs {
    /// Name the mem is mounted under.
    pub name: String,

    /// A branch that exists already: a short name (`notes`) or a full
    /// ref (`refs/heads/notes`), in this workspace's own mem-repo or
    /// in the git directory `--gitdir` names.
    #[arg(long)]
    pub branch: Option<String>,

    /// The git directory of the mem-repo that holds the branch, when
    /// it is not this workspace's own: another workspace's
    /// `<workspace>/mem-repo/.git`. A relative path is taken from the
    /// current directory. The mount itself, of either capability, lays
    /// nothing there, and through a read-only mount no ref and no
    /// object is ever written there; an operation that takes the mem's
    /// lock lays its lock file under `memstead-locks/`.
    #[arg(long, requires = "branch")]
    pub gitdir: Option<PathBuf>,

    /// A configured remote of this workspace's own mem-repo: the mem's
    /// branch is fetched from it and mounted from the local branch
    /// created at its tip, so a later `memstead pull` fast-forwards.
    #[arg(long, conflicts_with = "gitdir")]
    pub remote: Option<String>,

    /// The access the mount gives.
    #[arg(long, value_enum, default_value = "read-only")]
    pub capability: CapabilityArg,

    /// Whether checks may be recorded through the mount, granted apart
    /// from the capability: `true` lets a read-only mount record checks
    /// (it writes nothing into the store but the mem's checks ref),
    /// `false` refuses checks through a writable mount
    /// (`CHECK_NOT_GRANTED`). Omitted: checks exactly when the
    /// capability is write, as every mount before the grant existed.
    #[arg(long, value_name = "BOOL")]
    pub check: Option<bool>,

    /// Schema pin (`name@x.y.z`) for a mem no registry has an entry
    /// for. Refused when it contradicts the entry that exists: a mount
    /// never re-pins.
    #[arg(long)]
    pub schema: Option<String>,

    /// Optional provenance note (≤280 chars), carried by the registry
    /// entry's commit when the mount writes one. Under `require_notes`
    /// a missing note warns `NOTE_MISSING`.
    #[arg(long)]
    pub note: Option<String>,

    /// Bypass the workspace `[[mem_management.create]]` allowlist for
    /// this invocation. Also settable via `MEMSTEAD_OPERATOR_MODE=1`.
    #[arg(long = "operator-mode")]
    pub operator_mode: bool,

    /// Make the current directory a workspace when it is none yet: a
    /// workspace of engine state only, whose mems live in other git
    /// directories and which has no `mem-repo/` of its own. Lays the
    /// workspace's marker and nothing else, and takes it away again
    /// when the mount is refused.
    #[arg(long = "new-workspace")]
    pub new_workspace: bool,
}

/// `memstead mem delete <name>` arguments — full destruction. The
/// CLI honours the workspace `[[mem_management.delete]]`
/// allowlist by default; pass `--operator-mode` or set
/// `MEMSTEAD_OPERATOR_MODE=1` to skip the allowlist. The
/// `MEM_REFERENCED_BY_POLICY` and `MEM_HAS_INCOMING_REFS`
/// safeguards always fire regardless of operator-mode. The verb
/// uniquely identifies the storage-destroying intent — use
/// `memstead mem unregister` for router-only removal.
///
/// On success delete scrubs only the now-dangling
/// `[cross_mem_links]` grants naming this mem on either side
/// (reported in the `## Allowlist entries scrubbed` block of the
/// response) — those reference the gone instance and would otherwise
/// dangle. The workspace's `[[mem_management.create]]` /
/// `[[mem_management.delete]]` allowlist rules are PRESERVED, exact
/// name and glob alike: they are forward-looking permissions for the
/// name, not references to the instance. Re-creating a mem of the
/// same name afterward needs no fresh `allow-create` / `allow-delete`
/// grant.
#[derive(Args, Debug)]
pub struct DeleteArgs {
    /// Name of the mem to destroy.
    pub name: String,

    /// Optional provenance note (≤280 chars). On a mem-repo workspace
    /// it rides the prune commit on the schema-and-config ref, the one
    /// commit a deletion produces, beside the Role and Identity
    /// trailers; a folder-mem deletion produces no commit to carry
    /// it. Under `require_notes` a missing note warns `NOTE_MISSING`.
    #[arg(long)]
    pub note: Option<String>,

    /// Bypass the workspace `[[mem_management.delete]]` allowlist
    /// for this invocation. See `InitArgs::operator_mode` for the
    /// full design rationale. Also settable via `MEMSTEAD_OPERATOR_MODE=1`.
    #[arg(long = "operator-mode")]
    pub operator_mode: bool,

    /// Mem-replacement affordance: skip the `MEM_HAS_INCOMING_REFS`
    /// refusal and leave surviving Write-Mems' cross-mem edges into
    /// this mem dangling as stubs. The referrers' files stay
    /// untouched; a later `memstead mem init <same name>` re-adopts
    /// the edges. Use when re-homing a mem (backend or location
    /// change) under a stable name — the response lists every
    /// detached referrer so re-adoption can be verified.
    #[arg(long = "detach-incoming")]
    pub detach_incoming: bool,
}

/// `memstead mem unregister <name>` arguments — router-only removal,
/// storage preserved. The CLI honours the workspace
/// `[[mem_management.delete]]` allowlist by default; pass
/// `--operator-mode` or set `MEMSTEAD_OPERATOR_MODE=1` to skip the
/// allowlist. The `MEM_REFERENCED_BY_POLICY` safeguard does not
/// apply to unregister (storage is preserved), so unregistering a
/// mem with cross-mem grants pointing at it succeeds without
/// refusing — the data the grants rely on survives.
///
/// Refuses with `MEM_HAS_INCOMING_REFS` when an entity in another
/// Write-Mem still carries a graph edge into this mem (`details.referrers`
/// names each `{from_id, rel_types, mem}`) — remove those edges via
/// `memstead relate --remove` / `memstead update` first. This guard fires for
/// `unregister` just as it does for `delete`: the edge-graph axis is
/// independent of the storage-preservation choice, so a gentle
/// removal that left dangling cross-mem edges would be just as broken.
#[derive(Args, Debug)]
pub struct UnregisterArgs {
    /// Name of the mem to unregister.
    pub name: String,

    /// Optional provenance note (≤280 chars). The one thing an
    /// unregister may write to storage is the `unregistered_at` marker
    /// in the mem's registry entry, and on a mem-repo the note rides
    /// that commit; where no marker is written (a read-only mount, a
    /// mount of another git directory, storage that is gone) the note
    /// has no commit to ride. Under `require_notes` a missing note
    /// warns `NOTE_MISSING`.
    #[arg(long)]
    pub note: Option<String>,

    /// Bypass the workspace `[[mem_management.delete]]` allowlist
    /// for this invocation. See `InitArgs::operator_mode` for the
    /// full design rationale. Also settable via `MEMSTEAD_OPERATOR_MODE=1`.
    #[arg(long = "operator-mode")]
    pub operator_mode: bool,
}

pub fn run(ctx: &CliContext, args: InitArgs) -> anyhow::Result<()> {
    let cwd = std::env::current_dir()
        .map_err(|e| generic_error(format!("determine current directory: {e}")))?;

    // Locate the workspace via the post-rebuild marker
    // (`.memstead/workspace.toml`). The presence of this file is the
    // engine's own boot precondition — `memstead-mcp` walks for it too.
    let workspace_root = find_workspace_root(&cwd).ok_or_else(|| {
        anyhow::Error::from(crate::setup::workspace_not_initialised_error(&format!(
            "no workspace found above {}. Run `memstead mem-repo init` first or \
             change directory into an existing workspace.",
            cwd.display(),
        )))
    })?;

    // Hierarchical paths are first-class mem identifiers. The CLI forwards
    // the `<PATH>` argument verbatim as `params.name` (`team/sub-mem`
    // or just `sub-mem` — the engine's mem-name grammar
    // validates the shape). There is no `--org-path` flag or path-vs-name
    // auto-split — the value flows through unchanged.
    let mem_name = args.path.to_str().map(|s| s.to_string()).ok_or_else(|| {
        invalid_input_error(format!(
            "mem name {:?} is not valid UTF-8 — mem names must be ASCII \
                 (lowercase letters / digits / hyphens) optionally segmented by '/'.",
            args.path.display(),
        ))
    })?;
    // `--location` overrides the default `<name>` location (both are
    // workspace-root-relative unless absolute); the engine's basename
    // invariant keeps name leaf and on-disk basename aligned.
    let location: PathBuf = args
        .location
        .clone()
        .unwrap_or_else(|| PathBuf::from(&mem_name));

    let schema_ref = memstead_base::EngineError::parse_schema_pin(&args.schema)
        .map_err(crate::CliError::from_engine_op)?;
    let vcs_config = if args.vcs_shared {
        Some(memstead_schema::VcsConfig {
            gitdir: "../.git".to_string(),
            worktree: "..".to_string(),
        })
    } else {
        None
    };
    let write_guidance = match &args.write_guidance {
        None => std::collections::HashMap::new(),
        Some(raw) => {
            serde_json::from_str::<std::collections::HashMap<String, serde_json::Value>>(raw)
                .map_err(|e| {
                    invalid_input_error(format!("--write-guidance must be a JSON object: {e}"))
                })?
        }
    };
    let params = MemCreateParams {
        name: mem_name.clone(),
        location,
        schema_ref,
        vcs: vcs_config,
        note: args.note.clone(),
        write_guidance,
        // The workspace `[[mem_management.create]]`
        // allowlist applies to CLI calls by default; the operator
        // opts into bypass explicitly via `--operator-mode` (flag
        // wins) or `MEMSTEAD_OPERATOR_MODE=1` (env-var fallback).
        operator_mode: resolve_operator_mode(args.operator_mode),
        recovery: recovery_from_flags(args.reattach, args.force_overwrite, args.hard_cleanup_first),
        // Explicit storage override (`--storage folder|git-branch`);
        // omitted flag keeps the engine's workspace-shape heuristic.
        storage: args.storage.map(Into::into),
        // CLI-direct provenance, matching the entity mutations'
        // `Actor::Cli, None` convention.
        actor: memstead_base::vcs::Actor::Cli,
        client: Some(crate::setup::cli_client_id()),
    };

    let mut engine = match ctx.store_engine()? {
        CliEngine::MemRepo(e) => e,
        CliEngine::Filesystem(_) => {
            // Same situation, same code: every mem-repo-only verb
            // refuses a filesystem-mem workspace with
            // `UNSUPPORTED_WORKSPACE_SHAPE` (the code the cold-start
            // disclosure teaches by name). The message text is
            // unchanged; only the typed code routes differently.
            return Err(crate::setup::unsupported_shape_error(
                &workspace_root,
                "use `memstead mem-repo init` first to migrate",
            )
            .into());
        }
    };
    let response =
        mem_management::create_mem(&mut engine, params).map_err(full_engine_err_to_cli)?;
    if ctx.json {
        crate::output::print_json(&serde_json::json!({
            "name": response.name,
            "location": response.location,
            "schema_ref": response.schema_ref.to_string(),
            "seed_write_id": response.seed_write_id,
            // The reattach branch surfaces `MEM_REATTACHED_AFTER_UNREGISTER`
            // through the response envelope rather than dropping it on
            // the floor. Fresh-create ships an empty array.
            "warnings": response
                .warnings
                .iter()
                .map(|w| serde_json::json!({"code": w.code(), "message": w.message()}))
                .collect::<Vec<_>>(),
        }))?;
    } else {
        crate::output::print_markdown(&render_mem_create_markdown(&response));
    }

    // Outer-repo gitignore handling. Append `mem-repo/` (the post-cutover
    // gitignore target — every mem's content lives inside that one
    // directory) to the outer repo's `.gitignore`. Idempotent on re-run;
    // refuses when the outer is `$HOME`. Skipped for an explicit-folder
    // create: a folder mem's visibility in the outer tree is the point,
    // and `mem-repo/` is unrelated to it.
    if !args.no_gitignore && args.storage != Some(StorageArg::Folder) {
        let mem_repo_path = workspace_root.join("mem-repo");
        // Walk from the workspace root itself so the workspace-IS-the-
        // repo-root layout appends too; `mem-repo/.git` sits a level
        // below and is never rediscovered as the outer.
        let walk_start = workspace_root.clone();
        // Outer-repo provenance is human-facing context, not part of the
        // structured result. It goes to stderr — never stdout — so a `--json`
        // caller's stdout stays exactly one JSON document (the contract
        // `--help` advertises and steers callers to pipe through `jq`). A
        // human still sees it on the terminal in normal runs; `--quiet`
        // suppresses it, the first time this site consults the flag.
        match apply_outer_gitignore(&walk_start, &mem_repo_path)? {
            OuterRepoOutcome::Appended { outer_root, rel } => {
                if !ctx.quiet {
                    eprintln!(
                        "  outer:    {} — added `{}` to .gitignore",
                        outer_root.display(),
                        rel,
                    );
                }
            }
            OuterRepoOutcome::AlreadyIgnored { outer_root, rel } => {
                if !ctx.quiet {
                    eprintln!(
                        "  outer:    {} — `{}` already in .gitignore, no change",
                        outer_root.display(),
                        rel,
                    );
                }
            }
            OuterRepoOutcome::NoOuter | OuterRepoOutcome::Skipped => {}
        }
    }

    // Client-side mem-template consumption: when the operator did not
    // supply --write-guidance, surface the resolved schema's
    // mem-template instance keys so they know what to fill. The engine
    // treats `writeGuidance` opaquely — filling is the operator's job.
    if let Some(note) =
        mem_template_guidance_note(&response.schema_ref, args.write_guidance.is_some())
        && !ctx.quiet
    {
        eprintln!("  template: {note}");
    }

    Ok(())
}

/// When the operator did not supply `--write-guidance`, surface the
/// resolved (built-in) schema's `mem-template.json` instance guidance
/// keys so they know what to fill. Returns the operator notice, or
/// `None` when there is nothing to surface — guidance was already given,
/// the schema ships no template, or its template carries no guidance.
/// Reads only built-in templates; an installed/authored package's
/// template is a follow-up.
fn mem_template_guidance_note(
    schema_ref: &memstead_schema::SchemaRef,
    guidance_given: bool,
) -> Option<String> {
    if guidance_given {
        return None;
    }
    let template = memstead_schema::builtins::builtin_mem_template(&schema_ref.name)?;
    let wg = template.get("writeGuidance")?.as_object()?;
    if wg.is_empty() {
        return None;
    }
    let keys: Vec<&str> = wg.keys().map(String::as_str).collect();
    let first = keys.first().copied().unwrap_or("key");
    Some(format!(
        "schema {schema_ref} ships a mem-template with instance guidance key(s) [{}] — \
         the mem was created without guidance. Re-run with \
         --write-guidance '{{\"{first}\": \"…\"}}' (or edit the mem config) to fill them.",
        keys.join(", "),
    ))
}

/// `memstead mem rename <old> <new>` arguments.
#[derive(Args, Debug)]
pub struct RenameArgs {
    /// Current mem name.
    pub old: String,
    /// New mem name (mem-name grammar; must not be registered).
    pub new: String,
    /// Agent-authored provenance note (≤280 chars), carried on every
    /// commit the rename produces.
    #[arg(long)]
    pub note: Option<String>,
    /// Bypass both workspace allowlists (`[[mem_management.delete]]`
    /// for the old name, `[[mem_management.create]]` for the new) for
    /// this invocation — same posture as `mem init` / `mem delete`.
    /// Also settable via `MEMSTEAD_OPERATOR_MODE=1`.
    #[arg(long)]
    pub operator_mode: bool,
}

pub fn run_rename(ctx: &CliContext, args: RenameArgs) -> anyhow::Result<()> {
    let cwd = std::env::current_dir()
        .map_err(|e| generic_error(format!("determine current directory: {e}")))?;
    let workspace_root = find_workspace_root(&cwd).ok_or_else(|| {
        anyhow::Error::from(crate::setup::workspace_not_initialised_error(&format!(
            "no workspace found above {}. `memstead mem rename` must run \
             inside a configured workspace.",
            cwd.display(),
        )))
    })?;

    let mut engine = match ctx.store_engine()? {
        CliEngine::MemRepo(e) => e,
        CliEngine::Filesystem(_) => {
            return Err(crate::setup::unsupported_shape_error(
                &workspace_root,
                "`memstead mem rename` runs on mem-repo workspaces",
            )
            .into());
        }
    };
    let params = mem_management::MemRenameParams {
        old: args.old,
        new: args.new,
        operator_mode: resolve_operator_mode(args.operator_mode),
        note: args.note,
    };
    let response =
        mem_management::rename_mem(&mut engine, params).map_err(full_engine_err_to_cli)?;
    if ctx.json {
        crate::output::print_json(&serde_json::json!({
            "old": response.old,
            "new": response.new,
            "rewritten_mems": response.rewritten_mems,
            "resumed": response.resumed,
            "warnings": response
                .warnings
                .iter()
                .map(|w| serde_json::json!({"code": w.code(), "message": w.message()}))
                .collect::<Vec<_>>(),
        }))?;
    } else {
        let mut out = if response.resumed {
            format!(
                "# Mem rename completed\n\n`{}` → `{}` — the identity flip had already \
                 happened; the remaining reference sweep and store relocations ran.\n",
                response.old, response.new,
            )
        } else {
            format!("# Mem `{}` renamed to `{}`\n", response.old, response.new)
        };
        if !response.rewritten_mems.is_empty() {
            out.push_str(&format!(
                "\n- Reference rewrites committed in: {}\n",
                response
                    .rewritten_mems
                    .iter()
                    .map(|m| format!("`{m}`"))
                    .collect::<Vec<_>>()
                    .join(", "),
            ));
        }
        if !response.warnings.is_empty() {
            out.push_str("\n## Warnings\n\n");
            for w in &response.warnings {
                out.push_str(&format!("- **{}**: {}\n", w.code(), w.message()));
            }
        }
        crate::output::print_markdown(&out);
    }
    Ok(())
}

pub fn run_delete(ctx: &CliContext, args: DeleteArgs) -> anyhow::Result<()> {
    run_delete_inner(
        ctx,
        args.name,
        args.note,
        /* delete_files */ true,
        "delete",
        resolve_operator_mode(args.operator_mode),
        args.detach_incoming,
    )
}

pub fn run_mount(ctx: &CliContext, args: MountArgs) -> anyhow::Result<()> {
    let cwd = std::env::current_dir()
        .map_err(|e| generic_error(format!("determine current directory: {e}")))?;
    let mut laid: Option<(PathBuf, Option<PathBuf>)> = None;
    if find_workspace_root(&cwd).is_none() {
        if !args.new_workspace {
            return Err(crate::setup::workspace_not_initialised_error(&format!(
                "no workspace found above {}. `memstead mem mount` runs inside a workspace; \
                 pass `--new-workspace` to make this directory one that holds engine state \
                 only (its mems live in other git directories)",
                cwd.display(),
            ))
            .into());
        }
        // What this call lays for the new workspace goes again when the
        // mount is refused: a refused command leaves no workspace behind.
        let state_dir = cwd.join(".memstead");
        let state_dir_stood = state_dir.exists();
        let marker = memstead_git_branch::lay_workspace_marker(&cwd)
            .map_err(|e| generic_error(format!("mem mount: {e}")))?;
        laid = Some((marker, (!state_dir_stood).then_some(state_dir)));
    }
    let outcome = mount_in_workspace(ctx, args, &cwd);
    if outcome.is_err()
        && let Some((marker, state_dir)) = laid
    {
        match state_dir {
            Some(dir) => {
                let _ = std::fs::remove_dir_all(dir);
            }
            None => {
                let _ = std::fs::remove_file(marker);
            }
        }
    }
    outcome
}

fn mount_in_workspace(
    ctx: &CliContext,
    args: MountArgs,
    cwd: &std::path::Path,
) -> anyhow::Result<()> {
    let schema = args
        .schema
        .as_deref()
        .map(memstead_base::EngineError::parse_schema_pin)
        .transpose()
        .map_err(|e| anyhow::Error::from(CliError::from_engine_op(e)))?;
    let source = match (args.branch, args.remote) {
        (Some(branch), None) => mem_management::MountSource::Branch {
            branch,
            // Relative to where the operator stands, not to the root.
            gitdir: args
                .gitdir
                .map(|p| if p.is_absolute() { p } else { cwd.join(p) }),
        },
        (None, Some(remote)) => mem_management::MountSource::Remote { remote },
        _ => {
            return Err(invalid_input_error(
                "pass exactly one of `--branch` and `--remote`".to_string(),
            ));
        }
    };
    let params = mem_management::MemMountParams {
        name: args.name,
        source,
        capability: match args.capability {
            CapabilityArg::ReadOnly => memstead_base::MountCapability::ReadOnly,
            CapabilityArg::Write => memstead_base::MountCapability::Write,
        },
        check: args.check,
        schema,
        note: args.note,
        operator_mode: resolve_operator_mode(args.operator_mode),
        actor: memstead_base::vcs::Actor::Cli,
        client: Some(crate::setup::cli_client_id()),
    };
    // Either workspace shape: a workspace of engine state only mounts
    // mems of other git directories.
    let mut engine = ctx.cli_engine()?.into_base();
    let response =
        mem_management::mount_mem(&mut engine, params).map_err(full_engine_err_to_cli)?;
    if ctx.json {
        crate::output::print_json(&serde_json::json!({
            "name": response.name,
            "gitdir": response.gitdir,
            "branch": response.branch,
            "capability": response.capability,
            "schema_ref": response.schema_ref,
            "head": response.head,
            "fetched": response.fetched,
            "config_written": response.config_written,
            "check": response.check,
            "checks_imported": response.checks_imported,
            "checks_refused": response.checks_refused,
            "warnings": response
                .warnings
                .iter()
                .map(|w| serde_json::json!({"code": w.code(), "message": w.message()}))
                .collect::<Vec<_>>(),
        }))?;
    } else {
        let mut out = format!(
            "# Mounted `{}` ({}{})\n\n- Branch: `{}` at `{}`\n- Git directory: `{}`\n- Schema: `{}`",
            response.name,
            response.capability,
            match (response.capability, response.check) {
                ("read-only", true) => ", checks granted",
                ("write", false) => ", checks not granted",
                _ => "",
            },
            response.branch,
            response.head,
            response.gitdir,
            response.schema_ref,
        );
        if response.fetched {
            out.push_str("\n- Fetched from the remote; `memstead pull` brings it up to date");
        }
        if response.config_written {
            out.push_str("\n- Registry entry written into this workspace's mem-repo");
        }
        if response.checks_imported > 0 {
            out.push_str(&format!(
                "\n- Check records brought from the remote: {}",
                response.checks_imported
            ));
        }
        out.push_str(&crate::commands::transport::refused_check_lines(
            &response.checks_refused,
        ));
        for w in &response.warnings {
            out.push_str(&format!("\n\n> [!warning] {}: {}", w.code(), w.message()));
        }
        crate::output::print_markdown(&out);
    }
    Ok(())
}

pub fn run_unregister(ctx: &CliContext, args: UnregisterArgs) -> anyhow::Result<()> {
    run_delete_inner(
        ctx,
        args.name,
        args.note,
        /* delete_files */ false,
        "unregister",
        resolve_operator_mode(args.operator_mode),
        /* detach_incoming */ false,
    )
}

/// Resolve the effective operator-mode for a CLI invocation. The
/// workspace allowlist applies by default; the operator opts into
/// bypass via `--operator-mode` (highest precedence) or the
/// `MEMSTEAD_OPERATOR_MODE` env var. The env-var accepts `1`, `true`, `yes`
/// (case-insensitive); any other value is treated as unset.
fn resolve_operator_mode(flag: bool) -> bool {
    if flag {
        return true;
    }
    match std::env::var("MEMSTEAD_OPERATOR_MODE") {
        Ok(v) => matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes"),
        Err(_) => false,
    }
}

fn run_delete_inner(
    ctx: &CliContext,
    name: String,
    note: Option<String>,
    delete_files: bool,
    verb: &str,
    operator_mode: bool,
    detach_incoming: bool,
) -> anyhow::Result<()> {
    let cwd = std::env::current_dir()
        .map_err(|e| generic_error(format!("determine current directory: {e}")))?;
    let workspace_root = find_workspace_root(&cwd).ok_or_else(|| {
        anyhow::Error::from(crate::setup::workspace_not_initialised_error(&format!(
            "no workspace found above {}. `memstead mem {verb}` must run \
             inside a configured workspace.",
            cwd.display(),
        )))
    })?;

    let params = MemDeleteParams {
        name: name.clone(),
        delete_files,
        note: note.clone(),
        // CLI-direct provenance, matching the entity mutations'
        // `Actor::Cli, None` convention.
        actor: memstead_base::vcs::Actor::Cli,
        client: Some(crate::setup::cli_client_id()),
        operator_mode,
        detach_incoming,
    };
    // A branch mount is unregistered in either workspace shape: a
    // workspace of engine state only has nothing but such mounts.
    let is_branch_mount = |e: &memstead_base::Engine| {
        let branch = |m: &memstead_base::Mount| {
            matches!(m.storage, memstead_base::MountStorage::GitBranch { .. })
        };
        e.mount(&name).is_some_and(branch)
            || e.quarantine_reason(&name).is_some_and(|q| branch(&q.mount))
    };
    let mut engine = match ctx.store_engine()? {
        CliEngine::MemRepo(e) => e,
        CliEngine::Filesystem(e) if !delete_files && is_branch_mount(&e) => e,
        CliEngine::Filesystem(_) => {
            return Err(crate::setup::unsupported_shape_error(
                &workspace_root,
                &format!("`memstead mem {verb}` runs on mem-repo workspaces"),
            )
            .into());
        }
    };
    let response =
        mem_management::delete_mem(&mut engine, params).map_err(full_engine_err_to_cli)?;
    if ctx.json {
        crate::output::print_json(&serde_json::json!({
            "name": response.name,
            "deleted_from_router": response.deleted_from_router,
            "files_deleted": response.files_deleted,
            // Set only when an operator-mode delete removed a config a
            // failed create left on `__MEMSTEAD` (no mount, no branch).
            "pruned_orphan_config": response.pruned_orphan_config,
            "warnings": response
                .warnings
                .iter()
                .map(|w| serde_json::json!({"code": w.code(), "message": w.message()}))
                .collect::<Vec<_>>(),
            // Surface scrubbed `.memstead/workspace.toml` entries so the
            // agent sees every policy side effect in one round-trip.
            "allowlist_entries_removed": &response.allowlist_entries_removed,
            // Referrers left dangling: under `--detach-incoming`, or by
            // the unregister of a quarantined mount, which reports them
            // without the flag. Empty otherwise.
            "detached_referrers": response
                .detached_referrers
                .iter()
                .map(|r| serde_json::json!({"from_id": r.from_id, "rel_types": r.rel_types, "mem": r.mem}))
                .collect::<Vec<_>>(),
        }))?;
    } else {
        crate::output::print_markdown(&render_mem_delete_markdown(&response, verb));
    }
    Ok(())
}

/// Render a successful `MemCreateResponse` as a CLI markdown block.
/// The CLI owns its own prose rather than echoing the MCP subprocess's
/// pre-rendered text channel.
fn render_mem_create_markdown(r: &MemCreateResponse) -> String {
    // The reattach
    // branch surfaces a `MEM_REATTACHED_AFTER_UNREGISTER` warning on
    // the response. Adjust the heading so an operator picking up an
    // empty `seed_write_id` plus the reattach warning learns the
    // branch tip kept its prior history rather than starting fresh.
    let reattached = r.warnings.iter().any(|w| {
        matches!(
            w,
            memstead_base::ops::WarningHint::MemReattachedAfterUnregister { .. }
        )
    });
    let heading = if reattached {
        format!("# Mem `{}` reattached\n\n", r.name)
    } else {
        format!("# Mem `{}` created\n\n", r.name)
    };
    let mut out = heading;
    out.push_str(&format!("- Location: `{}`\n", r.location.display()));
    out.push_str(&format!("- Schema: `{}`\n", r.schema_ref));
    out.push_str(&format!("- Seed write: `{}`\n", r.seed_write_id));
    if !r.warnings.is_empty() {
        out.push_str("\n## Warnings\n\n");
        for w in &r.warnings {
            out.push_str(&format!("- **{}**: {}\n", w.code(), w.message()));
        }
    }
    out
}

/// `memstead mem fork <SOURCE>[@<SHA>] <NAME>` — the in-process engine
/// call, honouring the create allowlist by default like `init`.
pub fn run_fork(ctx: &CliContext, args: ForkArgs) -> anyhow::Result<()> {
    let cwd = std::env::current_dir()
        .map_err(|e| generic_error(format!("determine current directory: {e}")))?;
    if find_workspace_root(&cwd).is_none() {
        return Err(anyhow::Error::from(
            crate::setup::workspace_not_initialised_error(&format!(
                "no workspace found above {}. Run `memstead mem-repo init` first or \
             change directory into an existing workspace.",
                cwd.display(),
            )),
        ));
    }
    // `<source>[@<sha>]`: the `@` splits the source name from the commit.
    let (source, sha) = match args.source.split_once('@') {
        Some((source, sha)) => (source.to_string(), Some(sha.to_string())),
        None => (args.source.clone(), None),
    };
    if source.is_empty() || sha.as_deref() == Some("") {
        return Err(invalid_input_error(format!(
            "source {:?} must be `<source>` or `<source>@<sha>`",
            args.source
        )));
    }
    let params = MemForkParams {
        source,
        sha,
        name: args.name.clone(),
        remote: args.remote.clone(),
        adopt: args.adopt,
        note: args.note.clone(),
        operator_mode: resolve_operator_mode(args.operator_mode),
        actor: memstead_base::vcs::Actor::Cli,
        client: Some(crate::setup::cli_client_id()),
    };
    // Either workspace shape reaches the engine: a folder-only
    // workspace refuses inside `fork_mem` with `INVALID_INPUT` naming
    // the reason (no mem-repo, so no branch to fork), the same code the
    // engine gives every other caller.
    let mut engine = ctx.cli_engine()?;
    let response =
        mem_management::fork_mem(engine.base_mut(), params).map_err(full_engine_err_to_cli)?;
    if ctx.json {
        crate::output::print_json(&serde_json::json!({
            "name": response.name,
            "branch_ref": response.branch_ref,
            "schema_ref": response.schema_ref.to_string(),
            "forked_from": forked_from_json(&response.forked_from),
            "inherited_grants": inherited_grants_json(response.inherited_grants.as_ref()),
            "warnings": response
                .warnings
                .iter()
                .map(|w| serde_json::json!({"code": w.code(), "message": w.message()}))
                .collect::<Vec<_>>(),
        }))?;
    } else {
        crate::output::print_markdown(&render_mem_fork_markdown(&response));
    }
    Ok(())
}

/// The origin block every surface renders the same way: the source
/// mem, the ancestor sha, the remote when one was used, and the fork
/// commit's sha as `base` (null on a fork recorded before the fork
/// commit existed, which reads as based on `sha`).
fn forked_from_json(origin: &memstead_schema::ForkedFrom) -> serde_json::Value {
    serde_json::json!({
        "mem": origin.mem,
        "sha": origin.sha,
        "remote": origin.remote,
        "base": origin.base,
    })
}

/// The inherited grant value: `"*"`, a list of targets, or `null`.
fn inherited_grants_json(
    value: Option<&memstead_schema::workspace_config::CrossLinkValue>,
) -> serde_json::Value {
    use memstead_schema::workspace_config::CrossLinkValue;
    match value {
        None => serde_json::Value::Null,
        Some(CrossLinkValue::Wildcard) => serde_json::json!("*"),
        Some(CrossLinkValue::List(targets)) => serde_json::json!(targets),
    }
}

fn render_mem_fork_markdown(r: &MemForkResponse) -> String {
    use memstead_schema::workspace_config::CrossLinkValue;
    let mut out = format!("# Mem `{}` forked from `{}`\n\n", r.name, r.forked_from.mem);
    let via = match &r.forked_from.remote {
        Some(remote) => format!(" via remote `{remote}`"),
        None => String::new(),
    };
    out.push_str(&format!("- Ancestor: `{}`{via}\n", r.forked_from.sha));
    if let Some(base) = &r.forked_from.base {
        out.push_str(&format!(
            "- Base: `{base}` (the fork commit: sidecar ids and self-links carry the fork's name)\n"
        ));
    }
    out.push_str(&format!("- Branch: `{}`\n", r.branch_ref));
    out.push_str(&format!("- Schema: `{}`\n", r.schema_ref));
    let grants = match &r.inherited_grants {
        None => "none".to_string(),
        Some(CrossLinkValue::Wildcard) => "`*`".to_string(),
        Some(CrossLinkValue::List(targets)) => targets
            .iter()
            .map(|t| format!("`{t}`"))
            .collect::<Vec<_>>()
            .join(", "),
    };
    out.push_str(&format!("- Inherited cross-link grants: {grants}\n"));
    if !r.warnings.is_empty() {
        out.push_str("\n## Warnings\n\n");
        for w in &r.warnings {
            out.push_str(&format!("- **{}**: {}\n", w.code(), w.message()));
        }
    }
    out
}

/// Render a successful `MemDeleteResponse` as a CLI markdown block.
/// `verb` is the CLI subcommand name (`"delete"` or `"unregister"`)
/// — drives the heading prose so the output matches the user's
/// invocation.
fn render_mem_delete_markdown(r: &MemDeleteResponse, verb: &str) -> String {
    let past_participle = match verb {
        "unregister" => "unregistered",
        _ => "deleted",
    };
    let mut out = format!("# Mem `{}` {past_participle}\n\n", r.name);
    out.push_str(&format!(
        "- Removed from router: {}\n",
        r.deleted_from_router,
    ));
    out.push_str(&format!("- Files deleted: {}\n", r.files_deleted));
    if let Some(blob) = &r.pruned_orphan_config {
        out.push_str(&format!(
            "- Pruned orphan config: `{blob}` (the name was not registered and had no \
             content branch; a failed create had left the config behind)\n"
        ));
    }
    if !r.detached_referrers.is_empty() {
        out.push_str("\n## Detached referrers (edges now dangle as stubs)\n\n");
        for referrer in &r.detached_referrers {
            out.push_str(&format!(
                "- `{}` ({}) — {}\n",
                referrer.from_id,
                referrer.mem,
                referrer.rel_types.join(", "),
            ));
        }
    }
    // Surface every scrubbed `.memstead/workspace.toml` entry so the
    // operator sees what the destructive delete just cleaned up.
    if !r.allowlist_entries_removed.is_empty() {
        out.push_str("\n## Allowlist entries scrubbed\n\n");
        for entry in &r.allowlist_entries_removed {
            match (&entry.pattern, &entry.from, &entry.to) {
                (Some(p), _, _) => {
                    out.push_str(&format!("- `[{}]` pattern `{p}`\n", entry.table,));
                }
                (_, Some(from), Some(to)) => {
                    out.push_str(&format!("- `[{}]` `{from} → {to}`\n", entry.table,));
                }
                _ => {
                    out.push_str(&format!("- `[{}]`\n", entry.table));
                }
            }
        }
    }
    if !r.warnings.is_empty() {
        out.push_str("\n## Warnings\n\n");
        for w in &r.warnings {
            out.push_str(&format!("- **{}**: {}\n", w.code(), w.message()));
        }
    }
    out
}

/// Lift a `FullEngineError` into a typed `CliError`. The lift sources
/// every field from the engine error directly — `err.code()` for the
/// wire token, `err.details()` for the structured payload,
/// `err.prose_render()` for the text message. Wrapped base-engine errors
/// delegate to [`crate::CliError::from_engine_op`] so the per-variant
/// exit-kind mapping (`NotFound` → exit 3, `HashMismatch` → exit 4,
/// validation → exit 5, generic → exit 1) is consumed in one place;
/// lifecycle variants (`MEM_PATH_NOT_ALLOWED`,
/// `MEM_SCHEMA_NOT_ALLOWED`, `MEM_REFERENCED_BY_POLICY`,
/// `INVALID_MEM_NAME`, `CONFIG_ERROR`, `MEM_STORAGE_RESIDUE_DETECTED`,
/// `MEM_NAME_REF_CONFLICT`)
/// are user-recoverable validation refusals and land at exit 5.
///
/// Sourcing from the engine error directly means any new engine code
/// automatically reaches the CLI envelope without a hand-maintained
/// translation table to update.
fn full_engine_err_to_cli(err: memstead_base::FullEngineError) -> anyhow::Error {
    let mut cli = CliError::from_full_engine_op(err);
    // The engine names the recovery by its field value; on the command
    // line the same choices are flags of `mem init`.
    if cli.code == "MEM_STORAGE_RESIDUE_DETECTED" {
        cli.message.push_str(
            ". On the command line: `memstead mem init <name> --reattach` adopts it, \
             `--force-overwrite` destroys it.",
        );
    }
    cli.into()
}

/// `memstead mem set-version <NAME> <VERSION>` — bump the mem's
/// `version` field via the in-process engine, persisting through the
/// backend's `write_mem_config`. Unlike `init` / `delete`, this
/// surface doesn't spawn the MCP subprocess: set-version is gate-free
/// (no operator-mode bypass needed), so a direct engine call keeps
/// the implementation simpler and faster.
pub fn run_set_version(ctx: &CliContext, args: SetVersionArgs) -> anyhow::Result<()> {
    let new_version = semver::Version::parse(&args.version).map_err(|e| {
        invalid_input_error(format!(
            "version {:?} is not a valid semver: {e}",
            args.version,
        ))
    })?;

    let note = args.note.as_deref();
    let outcome = match ctx.cli_engine()? {
        crate::setup::CliEngine::MemRepo(mut engine) => engine
            .set_mem_version(&args.name, new_version, note)
            .map_err(crate::CliError::from_engine_op)?,
        crate::setup::CliEngine::Filesystem(mut engine) => engine
            .set_mem_version(&args.name, new_version, note)
            .map_err(crate::CliError::from_engine_op)?,
    };

    if ctx.json {
        crate::output::print_json(&outcome)?;
    } else {
        let old = outcome
            .old_version
            .as_ref()
            .map(|v| v.to_string())
            .unwrap_or_else(|| "<none>".to_string());
        let warnings = if outcome.warnings.is_empty() {
            String::new()
        } else {
            let rendered: Vec<String> = outcome.warnings.iter().map(ToString::to_string).collect();
            format!("\n\n> warnings:\n> - {}", rendered.join("\n> - "))
        };
        crate::output::print_markdown(&format!(
            "# Mem `{}` version updated\n\n- Old version: {}\n- New version: {}{}",
            outcome.mem, old, outcome.new_version, warnings,
        ));
    }
    Ok(())
}

/// `memstead mem set-description <NAME> <DESCRIPTION>` — set or clear
/// the mem's one-line description via the in-process engine,
/// persisting through the backend's `write_mem_config`. Like
/// set-version, this surface is gate-free and calls the engine
/// directly. An empty DESCRIPTION clears the field.
pub fn run_set_description(ctx: &CliContext, args: SetDescriptionArgs) -> anyhow::Result<()> {
    let new_description = {
        let trimmed = args.description.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    };
    let note = args.note.as_deref();
    let outcome = match ctx.cli_engine()? {
        crate::setup::CliEngine::MemRepo(mut engine) => engine
            .set_mem_description(&args.name, new_description, note)
            .map_err(crate::CliError::from_engine_op)?,
        crate::setup::CliEngine::Filesystem(mut engine) => engine
            .set_mem_description(&args.name, new_description, note)
            .map_err(crate::CliError::from_engine_op)?,
    };

    if ctx.json {
        crate::output::print_json(&outcome)?;
    } else {
        let old = outcome.old_description.as_deref().unwrap_or("<none>");
        let new = outcome.new_description.as_deref().unwrap_or("<cleared>");
        let warnings = if outcome.warnings.is_empty() {
            String::new()
        } else {
            let rendered: Vec<String> = outcome.warnings.iter().map(ToString::to_string).collect();
            format!("\n\n> warnings:\n> - {}", rendered.join("\n> - "))
        };
        crate::output::print_markdown(&format!(
            "# Mem `{}` description updated\n\n- Old: {}\n- New: {}{}",
            outcome.mem, old, new, warnings,
        ));
    }
    Ok(())
}

/// `memstead mem set-title <NAME> <TITLE>` arguments.
#[derive(Args, Debug)]
pub struct SetTitleArgs {
    /// Mem name (must be registered in the workspace).
    pub name: String,

    /// Human-readable display title (free text — no slug grammar, no
    /// uniqueness rule). An empty string clears it.
    pub title: String,

    /// Optional provenance note (≤280 chars) recorded on the commit
    /// body, like the other commit-producing mem-lifecycle commands.
    #[arg(long)]
    pub note: Option<String>,
}

/// `memstead mem set-subject <NAME> --scope … [--method …]
/// [--exclusion …]…` arguments.
#[derive(Args, Debug)]
pub struct SetSubjectArgs {
    /// Mem name (must be registered in the workspace).
    pub name: String,

    /// What this mem covers. Required to SET the block; omit every
    /// field to CLEAR the block as a unit.
    #[arg(long)]
    pub scope: Option<String>,

    /// How the mem's content was arrived at.
    #[arg(long)]
    pub method: Option<String>,

    /// What was considered and deliberately left out — repeatable;
    /// order preserved. May be omitted (empty exclusions).
    #[arg(long = "exclusion", value_name = "TEXT")]
    pub exclusions: Vec<String>,

    /// Optional provenance note (≤280 chars) recorded on the commit
    /// body, like the other commit-producing mem-lifecycle commands.
    #[arg(long)]
    pub note: Option<String>,
}

/// `memstead mem set-internal <NAME> [--off]` arguments.
#[derive(Args, Debug)]
pub struct SetInternalArgs {
    /// Mem name (must be registered in the workspace).
    pub name: String,

    /// Unmark the mem as internal (make it visible in the default overview
    /// again). Without this flag, the mem is marked internal.
    #[arg(long)]
    pub off: bool,

    /// Optional provenance note (≤280 chars) recorded on the commit body.
    #[arg(long)]
    pub note: Option<String>,
}

/// `memstead mem set-process-mem <NAME> <PROCESS_MEM>` / `--clear` arguments.
#[derive(Args, Debug)]
pub struct SetProcessMemArgs {
    /// Mem whose pairing is declared (must be registered in the workspace).
    pub name: String,

    /// The process mem to pair with: a mounted mem pinned to an `ingest@*`
    /// schema. Omit it and pass `--clear` to remove the declaration.
    #[arg(required_unless_present = "clear", conflicts_with = "clear")]
    pub process_mem: Option<String>,

    /// Clear the declaration: the mem pairs by the binding-name convention
    /// again.
    #[arg(long)]
    pub clear: bool,

    /// Optional provenance note (≤280 chars) recorded on the commit body.
    #[arg(long)]
    pub note: Option<String>,
}

/// Warnings as a markdown block, or empty when there are none.
///
/// Shared because three setters rendered warnings in `--json` only and stayed
/// silent in human mode, which is where an operator would actually read
/// `CONFIG_WRITE_INTERVENED` (found by the
/// re-grade). One renderer, so the next setter cannot forget it.
fn warning_block(warnings: &[memstead_base::ops::WarningHint]) -> String {
    if warnings.is_empty() {
        return String::new();
    }
    let rendered: Vec<String> = warnings.iter().map(ToString::to_string).collect();
    format!("\n\n> warnings:\n> - {}", rendered.join("\n> - "))
}

pub fn run_set_title(ctx: &CliContext, args: SetTitleArgs) -> anyhow::Result<()> {
    let new_title = {
        let trimmed = args.title.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    };
    let note = args.note.as_deref();
    let outcome = match ctx.cli_engine()? {
        crate::setup::CliEngine::MemRepo(mut engine) => engine
            .set_mem_title(&args.name, new_title, note)
            .map_err(crate::CliError::from_engine_op)?,
        crate::setup::CliEngine::Filesystem(mut engine) => engine
            .set_mem_title(&args.name, new_title, note)
            .map_err(crate::CliError::from_engine_op)?,
    };

    if ctx.json {
        crate::output::print_json(&outcome)?;
    } else {
        let old = outcome.old_title.as_deref().unwrap_or("<none>");
        let new = outcome.new_title.as_deref().unwrap_or("<cleared>");
        crate::output::print_markdown(&format!(
            "# Mem `{}` title updated\n\n- Old: {}\n- New: {}{}",
            outcome.mem,
            old,
            new,
            warning_block(&outcome.warnings),
        ));
    }
    Ok(())
}

pub fn run_set_subject(ctx: &CliContext, args: SetSubjectArgs) -> anyhow::Result<()> {
    // A subject needs a scope; no fields at all clears the block as a
    // unit. `--method`/`--exclusion` without `--scope` is refused —
    // a subject block cannot exist without its scope member.
    let new_subject = match &args.scope {
        Some(scope) => Some(memstead_schema::MemSubject {
            scope: scope.clone(),
            method: args.method.clone(),
            exclusions: args.exclusions.clone(),
        }),
        None if args.method.is_none() && args.exclusions.is_empty() => None,
        None => {
            return Err(crate::CliError::new(
                crate::output::ExitKind::Validation,
                "INVALID_INPUT",
                "--method / --exclusion require --scope (a subject block cannot exist \
                 without its scope); pass no fields at all to clear the block as a unit",
            )
            .into());
        }
    };
    let note = args.note.as_deref();
    let outcome = match ctx.cli_engine()? {
        crate::setup::CliEngine::MemRepo(mut engine) => engine
            .set_mem_subject(&args.name, new_subject, note)
            .map_err(crate::CliError::from_engine_op)?,
        crate::setup::CliEngine::Filesystem(mut engine) => engine
            .set_mem_subject(&args.name, new_subject, note)
            .map_err(crate::CliError::from_engine_op)?,
    };

    if ctx.json {
        crate::output::print_json(&outcome)?;
    } else {
        let describe = |s: &Option<memstead_schema::MemSubject>| match s {
            None => "<none>".to_string(),
            Some(sub) => format!(
                "scope: {}; method: {}; exclusions: {}",
                sub.scope,
                sub.method.as_deref().unwrap_or("<none>"),
                if sub.exclusions.is_empty() {
                    "<none>".to_string()
                } else {
                    sub.exclusions.join(" | ")
                }
            ),
        };
        crate::output::print_markdown(&format!(
            "# Mem `{}` subject updated\n\n- Old: {}\n- New: {}{}",
            outcome.mem,
            describe(&outcome.old_subject),
            describe(&outcome.new_subject),
            warning_block(&outcome.warnings),
        ));
    }
    Ok(())
}

/// `memstead mem set-process-mem <NAME> <PROCESS_MEM>` / `--clear`: declare
/// or clear the mem's paired process mem, through the same config-commit
/// path as the sibling setters.
pub fn run_set_process_mem(ctx: &CliContext, args: SetProcessMemArgs) -> anyhow::Result<()> {
    let value = if args.clear {
        None
    } else {
        args.process_mem.clone()
    };
    let note = args.note.as_deref();
    let outcome = match ctx.cli_engine()? {
        crate::setup::CliEngine::MemRepo(mut engine) => engine
            .set_mem_process_mem(&args.name, value, note)
            .map_err(crate::CliError::from_engine_op)?,
        crate::setup::CliEngine::Filesystem(mut engine) => engine
            .set_mem_process_mem(&args.name, value, note)
            .map_err(crate::CliError::from_engine_op)?,
    };

    if ctx.json {
        crate::output::print_json(&outcome)?;
    } else {
        let old = outcome.previous.as_deref().unwrap_or("<none>");
        let new = outcome.process_mem.as_deref().unwrap_or("<cleared>");
        crate::output::print_markdown(&format!(
            "# Mem `{}` process mem updated\n\n- Old: {}\n- New: {}{}",
            outcome.mem,
            old,
            new,
            warning_block(&outcome.warnings),
        ));
    }
    Ok(())
}

/// `memstead mem set-internal <NAME> [--off]` — mark or unmark a mem as
/// internal (hidden from the default overview roster + public projections).
pub fn run_set_internal(ctx: &CliContext, args: SetInternalArgs) -> anyhow::Result<()> {
    let internal = !args.off;
    let note = args.note.as_deref();
    let applied = match ctx.cli_engine()? {
        crate::setup::CliEngine::MemRepo(mut engine) => engine
            .set_mem_internal(&args.name, internal, note)
            .map_err(crate::CliError::from_engine_op)?,
        crate::setup::CliEngine::Filesystem(mut engine) => engine
            .set_mem_internal(&args.name, internal, note)
            .map_err(crate::CliError::from_engine_op)?,
    };

    let internal_applied = applied.internal;
    if ctx.json {
        crate::output::print_json(&serde_json::json!({
            "mem": args.name,
            "internal": internal_applied,
            "warnings": applied
                .warnings
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
        }))?;
    } else {
        crate::output::print_markdown(&format!(
            "# Mem `{}` {}\n\nHidden from the default overview: **{}**. Inspect with \
             `memstead overview --mem {}`.{}",
            args.name,
            if internal_applied {
                "marked internal"
            } else {
                "un-marked internal"
            },
            internal_applied,
            args.name,
            warning_block(&applied.warnings),
        ));
    }
    Ok(())
}

/// `memstead mem set-sync-state <NAME> <KEY> <TOKEN>` — set or clear
/// one opaque sync-state token in a mem's config via the in-process
/// engine, persisting through the backend's `write_mem_config`. Like
/// set-version, this surface is gate-free and calls the engine directly.
pub fn run_set_sync_state(ctx: &CliContext, args: SetSyncStateArgs) -> anyhow::Result<()> {
    let note = args.note.as_deref();
    let outcome = match ctx.cli_engine()? {
        crate::setup::CliEngine::MemRepo(mut engine) => engine
            .set_mem_sync_state(&args.name, &args.key, &args.token, note)
            .map_err(crate::CliError::from_engine_op)?,
        crate::setup::CliEngine::Filesystem(mut engine) => engine
            .set_mem_sync_state(&args.name, &args.key, &args.token, note)
            .map_err(crate::CliError::from_engine_op)?,
    };

    if ctx.json {
        crate::output::print_json(&outcome)?;
    } else {
        let action = if outcome.removed {
            "cleared".to_string()
        } else if outcome.previous.is_some() {
            "overwrote".to_string()
        } else {
            "set".to_string()
        };
        let warnings = if outcome.warnings.is_empty() {
            String::new()
        } else {
            let rendered: Vec<String> = outcome.warnings.iter().map(ToString::to_string).collect();
            format!("\n\n> warnings:\n> - {}", rendered.join("\n> - "))
        };
        crate::output::print_markdown(&format!(
            "# Mem `{}` sync state {}\n\n- Key: `{}`{}",
            outcome.mem, action, outcome.key, warnings,
        ));
    }
    Ok(())
}

pub fn run_set_schema(ctx: &CliContext, args: SetSchemaArgs) -> anyhow::Result<()> {
    let target = memstead_base::EngineError::parse_schema_pin(&args.schema)
        .map_err(crate::CliError::from_engine_op)?;
    let outcome = match ctx.cli_engine() {
        Ok(crate::setup::CliEngine::MemRepo(mut engine)) => engine
            .set_mem_schema(&args.name, &target)
            .map_err(crate::CliError::from_engine_op)?,
        Ok(crate::setup::CliEngine::Filesystem(mut engine)) => engine
            .set_mem_schema(&args.name, &target)
            .map_err(crate::CliError::from_engine_op)?,
        // Below-boot repair: this verb is the named remedy for an
        // unresolvable schema pin, so a failing boot must not block it
        // (the 2026-08-06/07 outage: both named remedies failed on the very
        // boot they were supposed to repair). Requires a workspace root
        // to exist — with none, the boot error (typically
        // WORKSPACE_NOT_INITIALISED) stands.
        Err(boot_err) => {
            let Some((_shape, root)) = ctx.workspace_shape() else {
                return Err(boot_err);
            };
            return run_set_schema_below_boot(ctx, &root, &args.name, &target);
        }
    };
    if ctx.json {
        crate::output::print_json(&outcome)?;
    } else {
        let findings = if outcome.findings.is_empty() {
            String::new()
        } else {
            let rendered: Vec<String> = outcome
                .findings
                .iter()
                .map(|f| format!("- {} — {}", f.id, f.code))
                .collect();
            format!("\n\n## Non-integral entities\n\n{}", rendered.join("\n"))
        };
        crate::output::print_markdown(&format!(
            "# Mem `{}` schema: {:?}\n\n- Pin: {}\n- Migration target: {}\n- Stamped schema: {}{}",
            outcome.mem,
            outcome.outcome,
            outcome.schema_pin,
            outcome.migration_target.as_deref().unwrap_or("<none>"),
            outcome.stamped_schema.as_deref().unwrap_or("<none>"),
            findings,
        ));
    }
    Ok(())
}

/// The below-boot leg of `memstead mem set-schema` — runs when the
/// workspace boot failed. Routes through the engine's below-boot
/// repair surface (`memstead_git_branch::repair`), which shares the
/// booted path's target-ref resolution and pin-write implementation.
/// The booted path's conformance gate over loaded entities cannot run
/// here (entities are unreadable before boot); the output says so and
/// the next boot's health carries any findings.
fn run_set_schema_below_boot(
    ctx: &CliContext,
    root: &std::path::Path,
    mem: &str,
    target: &memstead_schema::SchemaRef,
) -> anyhow::Result<()> {
    let outcome = memstead_git_branch::repair::set_mem_schema_below_boot(
        root,
        mem,
        target,
        &ctx.commit_ctx_with_note(None),
    )
    .map_err(|e| crate::setup::boot_error_to_cli(root, e))?;
    if ctx.json {
        crate::output::print_json(&serde_json::json!({
            "mem": outcome.mem,
            "schema_pin": outcome.schema_pin,
            "below_boot": true,
            "config_updated": outcome.config_updated,
            "conformance_checked": outcome.conformance_checked,
        }))?;
    } else {
        crate::output::print_markdown(&format!(
            "# Mem `{}` schema repinned below boot\n\n- Pin: {}\n- Backend config updated: {}\n\n\
             The workspace did not boot, so this repair switched the pin without the booted \
             path's entity-conformance gate. Boot again — health will surface any conformance \
             findings against the new schema.",
            outcome.mem, outcome.schema_pin, outcome.config_updated,
        ));
    }
    Ok(())
}

fn generic_error(msg: String) -> anyhow::Error {
    CliError::from_engine_op(memstead_base::EngineError::Mem(msg)).into()
}

fn invalid_input_error(msg: String) -> anyhow::Error {
    CliError {
        code: "INVALID_INPUT",
        kind: ExitKind::Validation,
        message: msg,
        details: None,
    }
    .into()
}

/// Bridge the three single-purpose CLI flags into a single
/// `RecoveryAction` enum value. clap's `group = "recovery_action"`
/// annotation on each flag enforces the mutex at parse time, so at most
/// one boolean is `true` here. Returns `None` for the bare invocation,
/// mapping to the engine's tombstone-driven default (residue with
/// tombstone → `Reattach`; residue without → refuse).
fn recovery_from_flags(
    reattach: bool,
    force_overwrite: bool,
    hard_cleanup_first: bool,
) -> Option<memstead_base::RecoveryAction> {
    if reattach {
        Some(memstead_base::RecoveryAction::Reattach)
    } else if force_overwrite {
        Some(memstead_base::RecoveryAction::ForceOverwrite)
    } else if hard_cleanup_first {
        Some(memstead_base::RecoveryAction::HardCleanupFirst)
    } else {
        None
    }
}

pub fn run_list(ctx: &CliContext, _args: ListArgs) -> anyhow::Result<()> {
    let setup_ctx = CliContext {
        json: ctx.json,
        quiet: ctx.quiet,
        role: Default::default(),
        identity: None,
    };
    // A read: every workspace shape lists its mems, one that holds
    // engine state only included.
    let engine = setup_ctx
        .cli_engine()
        .map_err(|e| generic_error(format!("mem list: could not initialize engine: {e}")))?
        .into_base();

    let mut rows: Vec<serde_json::Value> = Vec::new();
    for name in engine.mem_names() {
        let cfg = engine
            .mounts_with_optional_config()
            .find(|(n, _)| *n == name)
            .and_then(|(_, c)| c);
        let entity_count = engine
            .store()
            .all_entities()
            .filter(|e| e.id.mem() == name && !e.stub)
            .count();
        let capability = if engine.mem_router().is_writable(name) {
            "write"
        } else {
            "read_only"
        };
        rows.push(serde_json::json!({
            "name": name,
            // Display title, when set — display text, not identity.
            "title": cfg.and_then(|c| c.title.clone()),
            "description": cfg.and_then(|c| c.description.clone()),
            "schema_ref": engine.schema_pin(name).map(|s| s.to_string()),
            "version": cfg.and_then(|c| c.version.clone()),
            "entity_count": entity_count,
            "capability": capability,
            // Whether checks may be recorded through the mount (the row's
            // grant, or the capability where the row states none).
            "check": engine.mount(name).map(|m| m.may_check()),
            // The engine-owned stamp of the last validated mutation —
            // the marker `ENGINE_VERSION_SKEW` reads — so a reader can
            // see which generation and which binary last wrote the mem
            // without opening its config.
            "mutation_stamp": cfg.and_then(|c| c.mutation_stamp.as_ref()).map(|st| {
                // The row's own spelling (snake_case, like every sibling
                // key and the overview roster), not the config's wire
                // form: a reader of this surface meets one casing.
                serde_json::json!({ "engine_version": st.engine_version, "schema": st.schema })
            }),
            // The recorded ancestor of a forked mem: source, sha, remote.
            // Absent (null) on every mem that was not forked.
            "forked_from": cfg
                .and_then(|c| c.forked_from.as_ref())
                .map(forked_from_json)
                .unwrap_or(serde_json::Value::Null),
        }));
    }

    // The quarantine roster, on the surface that names itself a mem list.
    // A quarantined mount is held out of the mounted
    // set, so before this it did not degrade here — it vanished, and a fix
    // that quarantines without rendering this would trade a mount that looks
    // healthy for one that is simply gone, which is the worse failure.
    let quarantined: Vec<serde_json::Value> = engine
        .quarantined_mems()
        .iter()
        .map(|q| {
            serde_json::json!({
                "name": q.mount.mem,
                "reason_code": q.reason_code,
                "reason": q.reason_message,
            })
        })
        .collect();

    if ctx.json {
        crate::output::print_json(&serde_json::json!({
            "mems": rows,
            "quarantined": quarantined,
        }))?;
        return Ok(());
    }

    let mut lines: Vec<String> = vec![format!("# Mems ({})", rows.len()), String::new()];
    if rows.is_empty() {
        lines.push("_no mems mounted_".to_string());
    } else {
        for v in &rows {
            let name = v["name"].as_str().unwrap_or("?");
            let schema = v["schema_ref"].as_str().unwrap_or("—");
            let version = v["version"].as_str().unwrap_or("—");
            let count = v["entity_count"].as_u64().unwrap_or(0);
            let cap = match (v["capability"].as_str(), v["check"].as_bool()) {
                (Some("read_only"), Some(true)) => "read_only, checks granted".to_string(),
                (Some("write"), Some(false)) => "write, checks not granted".to_string(),
                (c, _) => c.unwrap_or("?").to_string(),
            };
            // Prefer the display title, fall back to the name — the
            // name (the identity) stays visible in the backticked slug.
            let display = match v["title"].as_str() {
                Some(t) => format!("{t} (`{name}`)"),
                None => format!("`{name}`"),
            };
            let mut line = format!(
                "- {display} ({cap}) — schema `{schema}`, version `{version}`, {count} entities"
            );
            if let Some(desc) = v["description"].as_str() {
                line.push_str(&format!(" — {desc}"));
            }
            if let Some(origin) = v["forked_from"].as_object() {
                let mem = origin["mem"].as_str().unwrap_or("?");
                let sha = origin["sha"].as_str().unwrap_or("?");
                let short = &sha[..sha.len().min(12)];
                line.push_str(&format!(" — forked from `{mem}`@{short}"));
                if let Some(remote) = origin["remote"].as_str() {
                    line.push_str(&format!(" via remote `{remote}`"));
                }
                if let Some(base) = origin["base"].as_str() {
                    let short = &base[..base.len().min(12)];
                    line.push_str(&format!(", base {short}"));
                }
            }
            lines.push(line);
        }
    }
    if !quarantined.is_empty() {
        lines.push(String::new());
        lines.push(format!("## Quarantined ({})", quarantined.len()));
        lines.push(String::new());
        lines.push(
            "Configured but not serving. These are NOT in the list above, so a roster \
             without this section is not a complete list of what the workspace declares."
                .to_string(),
        );
        for q in &quarantined {
            lines.push(format!(
                "- `{}` [{}] — {}",
                q["name"].as_str().unwrap_or("?"),
                q["reason_code"].as_str().unwrap_or("?"),
                q["reason"].as_str().unwrap_or(""),
            ));
        }
    }
    crate::output::print_markdown(&lines.join("\n"));
    Ok(())
}

#[cfg(test)]
mod tests;
