pub mod anchors;
pub mod changes;
pub mod check;
pub mod conflicts;
pub mod context;
pub mod create;

/// `--help` text describing the title→slug pipeline. Shared by
/// `memstead create` and `memstead rename` so an agent reading either
/// command's help can predict what slug a given title will produce
/// (and therefore why the strict gate refuses titles outside the
/// pipeline's accepted character classes). The leading title-grammar
/// rule is derived from the validator's own
/// [`memstead_base::TITLE_GRAMMAR_RULE`] at build time, not
/// transcribed — the docs cannot drift from the accept set alone.
pub fn slug_derivation_help() -> String {
    format!(
        "Title grammar:\n  {}.\n\n{}",
        memstead_base::TITLE_GRAMMAR_RULE,
        SLUG_DERIVATION_BODY
    )
}

const SLUG_DERIVATION_BODY: &str = "\
Slug derivation:
  The entity slug derives from the title in five steps:
    1. NFC-normalize (combining sequences fold to precomposed form);
    2. Unicode case-fold to lowercase;
    3. rewrite each whitespace character to '-';
    4. drop every character that is not Unicode alphanumeric and not '-';
    5. collapse hyphen runs, trim leading/trailing hyphens.

  When step 4 drops any character, the mutation still lands and the
  response carries warning TITLE_CHARS_DROPPED_FROM_SLUG naming the
  dropped characters and the derived slug — the title stays verbatim
  display text; only the id is sanitised. The mutation entry refuses
  control characters (they would split the stored heading), titles
  whose pipeline output is empty, and over-long composed ids; those
  refusals carry a `proposed_slug` recovery hint where applicable.

  The title body is stored as-sent (byte-form preserved); slug bytes
  derive from the NFC-normalised form. An NFD-spelled title therefore
  produces an NFC-spelled slug — the two byte forms are semantically
  equivalent and compare equal under NFC normalization.

  The gate runs at mutation entry only — it does not retroactively
  reject entities loaded from disk.";

/// `--help` epilog for `memstead create` and `memstead update`. The CLI
/// stores `--section` / `--append` / `--patch` flag values as bytes
/// verbatim — backslash escapes (`\n`, `\t`, …) are NOT interpreted.
/// Agents reading the help learn the multi-line-authoring escape hatch
/// (`--from <JSON file>`) before they hit the friction.
pub const SECTION_BYTES_VERBATIM_HELP: &str = "\
Section / append / patch flag values:
  `--section KEY=VALUE`, `--append KEY=VALUE`, and `--patch KEY=OLD=>NEW`
  store the right-hand side as bytes verbatim. The CLI does NOT
  interpret backslash escapes — `--section purpose=\"line1\\nline2\"`
  writes the literal two-character sequence `\\n` into the section
  body, not a newline.

  For multi-line section content, use `--from <FILE>` where FILE is a
  JSON payload matching the MCP `memstead_create` / `memstead_update` shape.
  The JSON parser de-escapes `\\n`, `\\t`, etc. before the engine
  sees the value, so a JSON-quoted `\"line1\\nline2\"` round-trips as
  two lines on disk.";

/// Combined `--help` epilog for `memstead create`: the section-bytes-
/// verbatim note followed by the title-grammar rule (derived from the
/// validator via [`memstead_base::TITLE_GRAMMAR_RULE`]) and the
/// title→slug pipeline description. `clap`'s `after_long_help` takes a
/// single string, so the epilogs are concatenated here.
pub fn create_after_long_help() -> String {
    format!(
        "{}\n\nTitle grammar:\n  {}.\n\n{}",
        SECTION_BYTES_VERBATIM_HELP,
        memstead_base::TITLE_GRAMMAR_RULE,
        SLUG_DERIVATION_BODY
    )
}

/// `--help` epilog for `memstead search` and `memstead list`. Names the five
/// frozen named-flag shortcuts and points at `--filter KEY=VALUE` as
/// the path to any other schema-declared `filterable: equality` field.
pub const FILTER_HELP: &str = "\
Filter surface:
  Named-flag shortcuts (frozen — no new ones are added; use --filter
  for any other schema-declared filterable field):
    --type <T>          Filter by entity_type (engine first-class axis).
    --level <L>         Filter by level (e.g. M0, M1).
    --status <S>        Filter by status (e.g. active, closed).
    --edge-type <E>     Filter by edge type (engine first-class axis).

  Generic equality filter:
    --filter KEY=VALUE  Filter by any schema-declared `filterable: equality`
                        field. Repeatable. Examples:
                          --filter tags=auth
                          --filter scope=subsystem
                          --filter confidence=high
                          --filter tags=auth --filter level=M0
  Unknown keys are silently dropped by the engine and surface as a
  warning. Named-flag shortcuts and `--filter` populate the same
  underlying filter map; if both set the same key, `--filter` wins
  (declared last in the iteration order).";

/// Parse a `KEY=VALUE` argument supplied via `--filter`. Returns a
/// typed `CliError` on malformed input so the failure rides the
/// `INVALID_INPUT` envelope rather than crashing the process.
pub fn parse_filter_arg(raw: &str) -> Result<(String, String), crate::CliError> {
    let (key, value) = raw.split_once('=').ok_or_else(|| {
        crate::CliError::new(
            crate::output::ExitKind::Validation,
            "INVALID_INPUT",
            format!("--filter expects KEY=VALUE, got `{raw}`"),
        )
    })?;
    if key.is_empty() {
        return Err(crate::CliError::new(
            crate::output::ExitKind::Validation,
            "INVALID_INPUT",
            format!("--filter key must be non-empty: `{raw}`"),
        ));
    }
    Ok((key.to_string(), value.to_string()))
}

/// Render the per-entity-type guidance block surfaced on
/// `memstead_create`'s text mirror. Emits one "Type-level guidance"
/// section per `entity_type` key in the map. Returns an empty string
/// when the map is empty so callers can concatenate unconditionally.
/// The structured channel ships the same data top-level on
/// `type_guidance`.
pub fn render_type_guidance_block(
    type_guidance: &std::collections::BTreeMap<String, Vec<String>>,
) -> String {
    if type_guidance.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for (entity_type, rules) in type_guidance {
        if rules.is_empty() {
            continue;
        }
        out.push_str(&format!("\n>\n> Type-level guidance for `{entity_type}`:",));
        for rule in rules {
            out.push_str(&format!("\n> - {rule}"));
        }
    }
    out
}

/// Merge a `mem_changed` notice array into a `--json` CLI response
/// body. No-op when no reload happened during the operation or the
/// body is not a JSON object. Mirrors the MCP server's
/// `attach_mem_changed` so the two surfaces emit the same key.
/// (On a folder workspace the engine never stashes a notice, so
/// `notices` is empty and this no-ops.)
pub fn merge_mem_changed_json(
    body: &mut serde_json::Value,
    notices: &[memstead_base::ops::MemChangedNotice],
) {
    if notices.is_empty() {
        return;
    }
    if let Some(obj) = body.as_object_mut() {
        obj.insert(
            "mem_changed".to_string(),
            serde_json::to_value(notices).unwrap_or(serde_json::Value::Null),
        );
    }
}

/// Render a human-readable `mem_changed` block for markdown CLI
/// output. Empty when no reload happened. Names `memstead changes`
/// (never `memstead diff`) for the follow-up, matching the cross-surface
/// recovery contract. (On a folder workspace `notices` is always
/// empty, so this returns the empty string.)
pub fn render_mem_changed_block(notices: &[memstead_base::ops::MemChangedNotice]) -> String {
    use memstead_base::ops::NoticeChanges;
    if notices.is_empty() {
        return String::new();
    }
    let mut out = String::from("\n\n## Mem changed under you");
    for n in notices {
        out.push_str(&format!(
            "\n\n- `{}` advanced `{}` → `{}`",
            n.mem, n.from_head, n.to_head
        ));
        match &n.changes {
            NoticeChanges::Detailed { entries } => {
                for e in entries {
                    out.push_str(&format!("\n  - {} `{}`", e.action(), e.primary_id()));
                    // Who wrote it last in the range, and why, where
                    // that write declared either.
                    if let Some(identity) = &e.identity {
                        out.push_str(&format!(" by `{identity}`"));
                    }
                    if let Some(note) = &e.note {
                        out.push_str(&format!(": {note}"));
                    }
                }
            }
            NoticeChanges::Ids { entries } => {
                out.push_str(&format!(
                    "\n  - {} changed ids — `memstead changes --mem {} --since {}` for the full delta",
                    entries.len(),
                    n.mem,
                    n.from_head
                ));
            }
            NoticeChanges::Counts { .. } => {
                // The engine's `self_inform` names the MCP tool; this is
                // the command line, which reads the same delta under its
                // own name.
                out.push_str(&format!(
                    "\n  - mass change — `memstead changes --mem {} --since {}` for the full delta",
                    n.mem, n.from_head
                ));
            }
        }
    }
    out
}

#[cfg(feature = "registry-ops")]
pub mod admin;
pub mod delete;
#[cfg(feature = "registry-ops")]
pub mod domain;
pub mod due;
pub mod entity;
pub mod export;
pub mod gates;
pub mod health;
pub mod init;
pub mod list;
pub mod login;
pub mod logout;
pub mod overview;
pub mod projection;
pub mod proposal;
pub mod publish;
pub mod quickstart;
pub mod relate;
pub mod relations;
pub mod reload;
pub mod rename;
pub mod retype;
pub mod review_mark;
pub mod schema;
pub mod search;
pub mod status;
pub mod type_cmd;
pub mod unpublish;
pub mod update;

// Multi-mem / mem-repo subcommands. On a folder-only workspace the
// shape-dependent ones refuse with `UNSUPPORTED_WORKSPACE_SHAPE`.
pub mod batch;
pub mod batch_create;
pub mod batch_relate;
pub mod batch_update;
pub mod branch_reset;
pub mod install;
pub mod mem;
pub mod mem_repo;
pub mod recover;
pub mod transport;
pub mod uninstall;
pub mod verify_anchors;
pub mod workspace;

/// What `--force` / `--auto-hash` (and their batch-entry forms) present:
/// the entity's current hash as the engine's view holds it now, with a
/// short id resolved for the read. The engine still compares it under its
/// lock after reloading, so a write that lands between this read and the
/// commit is refused with the mismatch, never overwritten. An id that names
/// nothing reads as no hash; the engine then answers with its own refusal.
pub fn refetched_hash(
    engine: &mut memstead_base::Engine,
    id: &memstead_base::EntityId,
) -> memstead_base::ExpectedHash {
    let current = match engine.resolve_entity_id(id) {
        Ok((resolved, _)) => engine.get_entity(&resolved).map(|e| e.content_hash.clone()),
        Err(_) => None,
    };
    memstead_base::ExpectedHash::from_token(current)
}

/// The hash statement a single content-changing command presents to the
/// engine. `refetch` is [`refetched_hash`], refusing an id that names
/// nothing before the write. An explicit token is the hash the caller
/// holds; an empty one counts as none, on every surface.
/// Nothing stated is `Missing`, and whether that is refused is the engine's
/// decision (`EXPECTED_HASH_REQUIRED` for a real entity, made after its
/// existence and stub gates).
pub fn hash_statement(
    engine: &mut memstead_base::Engine,
    id: &memstead_base::EntityId,
    explicit: Option<String>,
    refetch: bool,
) -> anyhow::Result<memstead_base::ExpectedHash> {
    if refetch {
        let exists = match engine.resolve_entity_id(id) {
            Ok((resolved, _)) => engine.get_entity(&resolved).is_some(),
            Err(_) => false,
        };
        if !exists {
            return Err(crate::CliError::from_engine_op(engine.not_found(id.as_ref())).into());
        }
        return Ok(refetched_hash(engine, id));
    }
    Ok(memstead_base::ExpectedHash::from_token(explicit))
}

#[cfg(test)]
mod tests {
    /// A delta too large to list in detail names the command that lists
    /// it: `memstead changes` with the mem and the head the notice
    /// starts from, a command the binary has. It holds for both sizes
    /// past the detailed one, the id list and the counts.
    #[test]
    fn the_notice_block_of_a_larger_delta_names_a_command_that_exists() {
        use clap::Parser as _;
        use memstead_base::ops::{ChangeEnvelope, MemChangedNotice, NoticeChanges};
        let named = "memstead changes --mem specs --since abc123";
        crate::cli::Cli::try_parse_from(named.split(' '))
            .unwrap_or_else(|e| panic!("the named command does not parse: {e}"));
        for changed in [51, 501] {
            let delta = (0..changed)
                .map(|i| ChangeEnvelope::Updated {
                    id: memstead_base::EntityId::new("specs", &format!("e{i}")),
                    title: None,
                    entity_type: None,
                })
                .collect();
            let notice = MemChangedNotice::from_delta(
                "specs".into(),
                "abc123".into(),
                "def456".into(),
                delta,
            );
            assert!(
                !matches!(notice.changes, NoticeChanges::Detailed { .. }),
                "{changed} changes are past the detailed size"
            );
            let block = super::render_mem_changed_block(&[notice]);
            assert!(block.contains(&format!("`{named}`")), "{changed}: {block}");
            assert!(
                !block.contains("memstead_changes_since"),
                "{changed}: {block}"
            );
        }
    }

    /// The markdown block names, per changed entity of a small delta,
    /// who wrote it last and why, where that write declared either.
    #[test]
    fn the_notice_block_names_the_writer_and_the_note_where_declared() {
        use memstead_base::ops::{ChangeEnvelope, MemChangedNotice, NewestWrite};
        let updated = |slug: &str| ChangeEnvelope::Updated {
            id: memstead_base::EntityId::new("specs", slug),
            title: None,
            entity_type: None,
        };
        let write = |identity: Option<&str>, note: Option<&str>| NewestWrite {
            identity: identity.map(str::to_string),
            note: note.map(str::to_string),
        };
        let writes = [
            (
                "specs--a".to_string(),
                write(Some("xavier"), Some("tightened it")),
            ),
            ("specs--b".to_string(), write(Some("yolanda"), None)),
            ("specs--c".to_string(), write(None, Some("no name"))),
        ]
        .into_iter()
        .collect();
        let notice = MemChangedNotice::from_delta_with_writes(
            "specs".to_string(),
            "H0".to_string(),
            "H1".to_string(),
            vec![updated("a"), updated("b"), updated("c"), updated("d")],
            &writes,
        );
        let block = super::render_mem_changed_block(&[notice]);
        let lines: Vec<&str> = block.lines().map(str::trim).collect();
        assert!(
            lines.contains(&"- updated `specs--a` by `xavier`: tightened it"),
            "{block}"
        );
        assert!(
            lines.contains(&"- updated `specs--b` by `yolanda`"),
            "{block}"
        );
        assert!(lines.contains(&"- updated `specs--c`: no name"), "{block}");
        assert!(lines.contains(&"- updated `specs--d`"), "{block}");
    }
}
