---
type: decision
created_date: 2026-12-10T09:17:01Z
last_modified: 2026-12-10T09:38:19Z
status: accepted
decided_on: 2026-12-10
deciders: operator (bundle authorization 2026-12-10), implementing session
scope: subsystem
tags: entity-read, tokens, envelope, bounds
---

# An entity read reports one token figure, computed where both channels read it

## Decision
We chose one token figure for an entity read: `_tokens` is the token count of the rendered body (title, the sections the filter kept, relationships; a third-party body with its containment notice and delimiters) in the text frontmatter and in the structured reply alike, and `_tokens_unfiltered_body` appears in both exactly when a section filter left a part of the body out: a section the entity holds, or the relationships block, which a filter keeps only under the key `relationships`. The unfiltered figure is the `_tokens` of the same read without the filter, on a third-party body with its containment lines as well. A search hit carries the same number: its `tokens` is the `_tokens` an unfiltered read of that entity reports. One function computes both figures (`render::entity_read_tokens`), the markdown renderer, the envelope builder and the search both call it, and the envelope builder takes no figure from its caller. The search learns the origin class of an entity from the engine through a function it is handed, because the figure of a third-party body counts the containment lines.

## Context
Until 2026-12-10 the structured reply of the entity read, on the command line and over MCP, carried the size of the whole rendered document (frontmatter and opted-in relations included) under the name the text frontmatter used for the body, and carried the unfiltered figure for every filter. A schema's declared bounds are judged on the body figure, so a caller checking a bound against the structured reply read a different number than the bound is judged on. The cause was two call sites that computed the figure themselves and handed it to the builder; the JSON export was a third.

## Consequences
- A caller reads one number whichever channel it takes, and it is the number a declared bound names.
- The structured figure changed its value for every caller: a wire change, named as breaking in the changelog of the release that carries it.
- The entities of the JSON export carry the body figure as well, because the builder computes it; the export counted the whole document before.
- What a read opts into beside the body (incoming relations, the cluster, signals, notices) is counted by no figure, so the figure understates the size of such a reply.
- A hit's figure and the total over all matches changed their value as well (they were the stored file's length, frontmatter included): a caller that sizes a read from a hit gets the number the read will state.

## Relationships
- **INFORMED_BY**: [[a-schema-declares-bounds-on-a-mems-front-and-the-engine-measures-and-announces-them]]

## Options

- Keep the structured figure as the size of the whole reply and rename it: rejected, a caller checking a bound against the reply needs the bound's number.
- Fix the two call sites and keep the builder's parameters: rejected, the next call site can hand in a third figure; removing the parameters removes the cause.
- One function called by renderer and builder, no figure passed in: chosen.
