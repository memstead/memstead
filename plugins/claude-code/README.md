# Memstead — Claude Code plugin

Typed project knowledge for AI agents. The Memstead plugin gives Claude Code a set
of MCP tools (all prefixed `memstead_`) for reading and mutating a Memstead
knowledge graph, plus a handful of slash commands for the jobs that benefit
from a guided flow.

A Memstead mem is a typed graph of interconnected Markdown entities, stored as
Markdown + git. This plugin is how a Claude Code session reads and grows one.

## Install the plugin

The repo doubles as a Claude Code plugin marketplace (marketplace name:
`memstead`). From a terminal:

```bash
claude plugin marketplace add memstead/memstead
claude plugin install memstead@memstead
```

Or from inside a Claude Code session: `/plugin marketplace add
memstead/memstead`, then `/plugin install memstead@memstead`. A session that is
already running picks the new skills up only after `/reload-plugins` or a
restart.

## Start here: `/setup`

Run **`/setup`** once per workspace. It resolves the `memstead` and
`memstead-mcp` binaries — installing them for you if they aren't on `PATH`
(release installer, Homebrew, or source build, in that order) — then runs
`memstead quickstart`, which creates the workspace, registers a mem named
after the folder, pins it to the built-in `default` schema, seeds one
entity, and writes `.mcp.json`. Started in a repository you already have?
The skill runs `memstead quickstart --repo .` instead, which additionally
scaffolds a source binding over that repository — the mem takes a folder
of its own inside it, and none of your files are adopted as entities. Restart
the agent session afterwards: a session that is already running does not attach
an MCP server added while it runs. After the restart, the `memstead_*` tools and
the commands below are available. (Want a different schema? Pins can be
changed after setup — the skill points the way.)

## I want to… → run this

Every command below is one you type. Pick by the job:

| I want to… | Command |
|---|---|
| set Memstead up in this project (once) | **`/setup`** |
| capture what's in an expert's head, one question at a time | **`/interview`** |
| build a mem in bulk from a body of source — code, docs, a git history | **`/ingest`** |
| load what a mem already knows into context before I start working | **`/learn`** |
| tidy a mem's structure — orphans, stubs, thin or missing links — and make room where its bounds stand at warn | **`/tidy`** |
| bring a mem up to date after its source changed | **`/sync`** |
| measure how faithfully a mem still matches its source | **`/sync --verify`** |
| take a full stock-take — measure a binding completely, repair until clean | **`/sync --inventory`** |
| check whether a mem is still CUT right for its subject — and rebuild where it is not | **`/remodel`** (`--scan` to only look) |

**Everyday graph work has no command — just talk to Claude.** In a session that
started with the server attached, the `memstead_*` MCP tools need no slash
command: Claude reaches for them on its own whenever you describe what you want.
Ask in plain language:

- *"Show me every entity that references the auth module"* (a read).
- *"Add a note that the parser now handles UTF-16, and link it to the parser entity"* (a mutation).

Claude picks `memstead_search` / `memstead_entity` for the first and
`memstead_create` / `memstead_relate` for the second — you never name a tool or
a command.

## Keep a mem true

A mem built from a source (a code tree, a docs folder) drifts as the source
changes. Everything in this loop is operable today:

1. **Bind and build — `/ingest`.** Point a mem at a source once, then build it
   one focused batch per run (resumable, and happy on a `/loop`). No binding
   yet? `/ingest` asks three plain questions — what to read, what the mem should
   capture, which mem — and sets one up for you; you never write config.
   The same loop without the plugin, step by step:
   <https://memstead.com/dev/guides/grow-a-mem-from-a-source/>.
2. **Check freshness — `memstead status`.** Shows, per mem, what has moved in
   the source since the mem last kept pace — so you know when a mem has fallen
   behind before you rely on it.
3. **Catch up — `/sync`.** The sole maintenance writer: it runs the engine's
   sync brief (what changed since the last sync plus any open findings) and
   updates only the affected entities, conservatively. Reads your source, writes
   your mem — never the reverse, and commits nothing itself.
4. **Measure — `/sync --verify`.** A fidelity report — coverage, accuracy,
   freshness — that leads with a verdict and the top actions, and records
   findings for the next `/sync` run to act on. It writes no entity, but it is
   not a pure read: a completed run records the findings store, backfills
   observed content hashes onto hash-less anchors, and records a `#verified`
   baseline.
5. **Stock-take — `/sync --inventory`.** The on-demand full measurement: a
   complete, unsampled verify of the whole binding, then repair passes until
   nothing remains to sync — closing with a fidelity report whose numbers are
   computed, not sampled. If a pass stops making progress, it ends with an
   honest "did not converge" report instead of looping.

The engine records every mutation with provenance (and, on the git-backed mem
backend, commits it to the mem's own history). Your project repo stays yours:
the plugin never commits to it — a mem folder living inside your repo is
versioned like any other files, by you, on your terms.

## How mutations work

All graph changes go **through the MCP tools**, never by editing entity Markdown
by hand. The engine owns the graph: routing writes through MCP is what carries
schema validation, relationship/link integrity, and commit provenance. Editing
the `.md` files directly bypasses all of that. If you ask Claude to "add a note"
or "link these two things," it uses `memstead_create` / `memstead_update` /
`memstead_relate` under the hood.

## Learn more

- The repo [README](../../README.md) — what Memstead is and the quickstart.
- [VISION.md](../../VISION.md) and [GLOSSARY.md](../../GLOSSARY.md) — the design
  rationale and precise term definitions (mem, schema, workspace, …).
- [examples/](../../examples/) — worked schemas you can learn from.
