use std::collections::HashMap;

use clap::Parser;

use memstead_base::EntityId;
use memstead_base::ops::{Query, SearchScope};
use memstead_base::render;

use crate::output::{print_json, print_markdown};
use crate::setup::{CliContext, CliEngine};

/// Find entities by text or graph proximity.
#[derive(Parser, Debug)]
#[command(after_long_help = super::FILTER_HELP)]
pub struct Args {
    /// Free-text query. Omit for a pure structural filter.
    pub text: Option<String>,

    /// Only entities in this mem. Omit to search every mounted mem.
    #[arg(long)]
    pub mem: Option<String>,

    /// Only entities of this type (e.g. `spec`, `decision`).
    #[arg(long = "type")]
    pub entity_type: Option<String>,

    /// Restrict text matching to a single field (title or section key).
    /// Maps to `Query.field` — narrows `any`, `not`, and `phrase` for the
    /// query. Replaces the former repeatable plural form, which was orphaned
    /// at the engine level.
    #[arg(long = "field")]
    pub field: Option<String>,

    /// Exclude entities whose text matches this token. Repeatable:
    /// `--exclude OAuth --exclude SAML` drops every hit driven by
    /// either. Maps to `Query.not`. When combined with `--field`, the
    /// exclude scopes to that field via the engine's existing
    /// `Query.field` semantics. It needs no search text: given alone,
    /// it returns every entity except the matching ones.
    ///
    /// Example: `memstead search auth --exclude OAuth` returns
    /// "auth"-matching entities that are not driven by an `OAuth`
    /// match; `memstead search --exclude OAuth` returns every entity
    /// that does not match `OAuth`.
    #[arg(long = "exclude", value_name = "TOKEN")]
    pub exclude: Vec<String>,

    /// Restrict hits to entities containing this exact phrase
    /// (adjacency-sensitive). Maps to `Query.phrase`. Composable with
    /// `--field` (narrows the phrase match to one field) and
    /// `--exclude` (drops phrase-matching hits that also match the
    /// excluded token). Shell quoting is stripped before the binary
    /// sees the positional text argument — use this flag rather than
    /// quoting in the positional to express adjacency.
    #[arg(long = "phrase", value_name = "TEXT")]
    pub phrase: Option<String>,

    /// Filter by edge type (e.g. USES, IMPLEMENTS).
    #[arg(long)]
    pub edge_type: Option<String>,

    /// Only entities within `--depth` hops of this ID.
    #[arg(long)]
    pub related_to: Option<String>,

    /// Max hops from `--related-to` (default: 1; ignored without it).
    #[arg(long)]
    pub depth: Option<usize>,

    /// Max results to return (default: all, max 200).
    #[arg(long)]
    pub limit: Option<usize>,

    /// Skip the first N results; page with `--limit`.
    #[arg(long)]
    pub offset: Option<usize>,

    /// Shortcut for `--filter level=<VALUE>` on schemas that declare a `level` field.
    #[arg(long)]
    pub level: Option<String>,

    /// Shortcut for `--filter status=<VALUE>` on schemas that declare a `status` field.
    #[arg(long)]
    pub status: Option<String>,

    /// Equality filter on any schema-declared filterable field:
    /// repeatable `--filter KEY=VALUE`. The four named-flag
    /// shortcuts (`--type` / `--level` / `--status` / `--edge-type`)
    /// handle their common cases; every other `filterable: equality`
    /// field (e.g. `tags`, `scope`) is reachable via this generic
    /// flag. Unknown keys are dropped and surface as engine
    /// warnings. There is no `--confidence` shortcut: a field reached
    /// only when a schema declares it goes through
    /// `--filter <field>=<value>` rather than a dedicated flag.
    #[arg(long = "filter", value_name = "KEY=VALUE")]
    pub filter: Vec<String>,

    /// Range filter on any `filterable: range` field: repeatable
    /// `--range-filter KEY=VALUE` with the same key grammar as the MCP
    /// `range_filters` map — `min_<field>` / `max_<field>` for numbers,
    /// `<field>_after` / `<field>_before` for dates. The strings go to
    /// the same engine path the MCP tool uses, so the same four outcome
    /// codes apply with the same meaning: `RANGE_FILTER_KEY_MALFORMED`
    /// (key ignored), `UNKNOWN_RANGE_FILTER_FIELD` (no type declares
    /// the field — results stay unfiltered), `RANGE_FILTER_TYPE_SCOPED`
    /// (other types declare it — applied with strict type-narrowing),
    /// `FIELD_NOT_RANGE_FILTERABLE` (declared, but not `filterable:
    /// range`). Composable with `--filter` and the named shortcuts.
    #[arg(long = "range-filter", value_name = "KEY=VALUE")]
    pub range_filter: Vec<String>,

    /// Relationship types to follow from primary hits to pull in
    /// graph-proximal neighbours: repeatable `--expand-via REL_TYPE`.
    /// Mirrors the MCP `expand_via` parameter — expanded hits carry
    /// `expansion: { of, via_edge, via_direction, depth }` and a
    /// decayed score (0.5^depth).
    #[arg(long = "expand-via", value_name = "REL_TYPE")]
    pub expand_via: Vec<String>,

    /// Max hops to traverse via `--expand-via` (default: 1). Mirrors
    /// the MCP `expand_depth` parameter.
    #[arg(long = "expand-depth", value_name = "N")]
    pub expand_depth: Option<usize>,

    /// Traversal direction for `--related-to` and `--expand-via`,
    /// applied at EVERY hop: `out` follows edges pointing away from
    /// the seed (what does this rest on), `in` follows edges pointing
    /// at it (what rests on this), `both` (default) is the historical
    /// undirected walk. Depth > 1 is a pure transitive closure in the
    /// chosen direction — never a mixed walk.
    #[arg(long, value_enum, default_value_t = DirectionArg::Both)]
    pub direction: DirectionArg,

    /// Return only stub entities (conflicts with --no-stub).
    #[arg(long, conflicts_with = "no_stub")]
    pub stub: bool,

    /// Return only real (non-stub) entities (conflicts with --stub).
    #[arg(long, conflicts_with = "stub")]
    pub no_stub: bool,

    /// Include the buried layer: entities that left the front of their
    /// mem (deleted on a mem with history), matched on their burial
    /// record's title, type and one-line summary, never on the body,
    /// by whole words with case and diacritics folded as on the front.
    /// Every hit then names its layer (`front` or `buried`) and the
    /// facets count by layer. Read a buried hit with `memstead entity`.
    /// Buried hits are not reached by `--related-to` or `--expand-via`
    /// and not selected by a metadata, range or edge filter.
    #[arg(long)]
    pub include_buried: bool,
}

/// CLI form of the traversal-direction selector. clap's `ValueEnum`
/// refuses an unrecognised value with a typed error naming the
/// accepted values — never a silent fallback to `both`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum DirectionArg {
    Out,
    In,
    Both,
}

impl From<DirectionArg> for memstead_base::graph::query::TraversalDirection {
    fn from(d: DirectionArg) -> Self {
        match d {
            DirectionArg::Out => Self::Out,
            DirectionArg::In => Self::In,
            DirectionArg::Both => Self::Both,
        }
    }
}

/// The text query the flags describe, or `None` when they name no text
/// predicate at all (the metadata-only path). An exclusion is a
/// predicate on its own.
fn query_from_args(args: &Args) -> Option<Query> {
    let any: Vec<String> = args
        .text
        .as_deref()
        .map(|t| t.split_whitespace().map(|s| s.to_string()).collect())
        .unwrap_or_default();
    if any.is_empty() && args.phrase.is_none() && args.exclude.is_empty() {
        return None;
    }
    Some(Query {
        any,
        not: args.exclude.clone(),
        field: args.field.clone(),
        phrase: args.phrase.clone(),
    })
}

pub fn run(ctx: &CliContext, args: Args) -> anyhow::Result<()> {
    // Wrap a positional CLI text argument into the flat Query shape. Each
    // whitespace-separated token becomes an `any` term (OR semantics).
    // `--field` (when set) narrows the query to a single field via
    // `Query.field`. `--exclude` (repeatable) routes each token into
    // `Query.not` for the engine's exclude predicate. `--phrase` routes
    // into `Query.phrase` for adjacency-sensitive matching. Positional
    // text, `--phrase` or `--exclude` each trigger Query construction: an
    // exclusion alone is a query (everything but the matching entities),
    // as the MCP query with only `not` is. A bare `--field` narrows
    // nothing and falls through to the metadata-only filter path.
    let query = query_from_args(&args);

    let mut filters = HashMap::new();
    if let Some(level) = args.level {
        filters.insert("level".to_string(), level);
    }
    if let Some(status) = args.status {
        filters.insert("status".to_string(), status);
    }
    for raw in &args.filter {
        let (key, value) = super::parse_filter_arg(raw)?;
        filters.insert(key, value);
    }

    // Range filters: the CLI only splits KEY=VALUE — the key grammar
    // (`min_*` / `max_*` / `*_before` / `*_after`) is parsed by the
    // same engine path the MCP `range_filters` map goes through, so
    // the typed outcome codes are identical on both surfaces. A
    // second grammar parser here is a defect.
    let mut range_filters = HashMap::new();
    for raw in &args.range_filter {
        let (key, value) = super::parse_filter_arg(raw)?;
        range_filters.insert(key, value);
    }

    let stub = match (args.stub, args.no_stub) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    };

    let scope = SearchScope {
        query,
        mem: args.mem,
        entity_type: args.entity_type,
        limit: args.limit,
        offset: args.offset,
        filters,
        range_filters,
        edge_type: args.edge_type,
        related_to: args.related_to.map(EntityId),
        depth: args.depth,
        expand_via: if args.expand_via.is_empty() {
            None
        } else {
            Some(args.expand_via.clone())
        },
        expand_depth: args.expand_depth,
        direction: args.direction.into(),
        stub,
        token_budget: None,
        include_buried: args.include_buried,
    };

    let cli_engine = ctx.cli_engine()?;
    let result = match &cli_engine {
        CliEngine::MemRepo(engine) => {
            if let Some(name) = scope.mem.as_deref()
                && engine.mount(name).is_none()
            {
                return Err(super::list::unknown_mem_error(name, engine).into());
            }
            engine.search(&scope)?
        }
        CliEngine::Filesystem(engine) => {
            if let Some(name) = scope.mem.as_deref()
                && engine.mount(name).is_none()
            {
                return Err(super::list::unknown_mem_error(name, engine).into());
            }
            engine.search(&scope)?
        }
    };
    let offset = scope.offset.unwrap_or(0);

    if ctx.json {
        let engine = cli_engine.base();
        let envelope =
            render::build_search_envelope(&result, offset, &|id| engine.entity_origin_class(id));
        print_json(&envelope)?;
    } else {
        let engine = cli_engine.base();
        print_markdown(&render::render_search_markdown(&result, offset, &|id| {
            engine.entity_origin_class(id)
        }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    /// There is no `--confidence` flag: the CLI parser doesn't
    /// recognise it — agents pass `--filter confidence=<value>`
    /// instead, which works for any schema that declares the field.
    #[test]
    fn search_rejects_removed_confidence_flag() {
        let parsed = Args::try_parse_from(["search", "--confidence", "high"]);
        assert!(
            parsed.is_err(),
            "--confidence must be removed from the CLI parser",
        );
        let err = parsed.unwrap_err();
        // clap's "unknown argument" diagnostic shape — substrings
        // present across clap minor versions.
        let msg = err.to_string();
        assert!(
            msg.contains("--confidence") || msg.contains("unexpected"),
            "expected clap unknown-argument diagnostic, got: {msg}",
        );
    }

    /// The four remaining named-flag shortcuts still parse.
    #[test]
    fn search_accepts_remaining_named_shortcuts() {
        let parsed = Args::try_parse_from([
            "search",
            "--type",
            "spec",
            "--level",
            "M0",
            "--status",
            "active",
            "--edge-type",
            "USES",
        ]);
        assert!(
            parsed.is_ok(),
            "remaining shortcuts must still parse: {:?}",
            parsed.err()
        );
    }

    /// An exclusion alone is a query: the engine answers a not-only
    /// query with everything but the matching entities, and the command
    /// line used to drop the exclusion when no text came with it.
    #[test]
    fn an_exclusion_alone_builds_a_query() {
        let args = Args::try_parse_from(["search", "--exclude", "OAuth"]).unwrap();
        let query = query_from_args(&args).expect("an exclusion alone is a query");
        assert!(query.any.is_empty());
        assert_eq!(query.not, vec!["OAuth".to_string()]);
        assert!(query.phrase.is_none());
    }

    /// Neither text nor phrase nor exclusion: the metadata-only path.
    #[test]
    fn no_text_predicate_builds_no_query() {
        let args = Args::try_parse_from(["search", "--type", "spec", "--field", "title"]).unwrap();
        assert!(query_from_args(&args).is_none());
    }

    /// `--filter confidence=high` parses via the generic filter
    /// path, which covers any schema that declares the field.
    #[test]
    fn search_filter_confidence_still_parses() {
        let parsed = Args::try_parse_from(["search", "--filter", "confidence=high"]);
        assert!(
            parsed.is_ok(),
            "--filter confidence=high must parse: {:?}",
            parsed.err()
        );
        let args = parsed.unwrap();
        assert!(
            args.filter.iter().any(|f| f.contains("confidence")),
            "filter list must carry the generic confidence pair: {:?}",
            args.filter,
        );
    }
}
