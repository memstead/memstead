---
title: Back up a mem-repo to a remote
description: "Push a workspace's mems to any git remote and restore them on another machine with pull --all, then keep machines in sync."
sidebar:
  order: 6
---

A mem-repo workspace keeps every mem as a branch in one local git
repository that the engine owns. That repository can be pushed to any
git remote — a bare repo on a NAS, a private GitHub repository, a USB
stick — and recovered from it, using only `memstead` commands. This
guide walks a full backup and recovery cycle.

Transport is deliberately a CLI-only surface: agents connected over MCP
have no push/fetch primitive. Moving a mem-repo off-machine is an owner
decision, made at the terminal.

The transport commands need the full build (the default `memstead` binary)
and a git-branch-backed workspace (`memstead mem-repo init`).

## 1. Configure the remote

Point a named remote at wherever the backup should live. Any URL git
accepts works — SSH, HTTPS, or a local path:

```sh
# a private GitHub repo…
memstead mem-repo remote-add origin git@github.com:you/mem-backup.git
# …or a bare repository on any disk
git init --bare /backups/mems.git        # one-time, outside the workspace
memstead mem-repo remote-add origin /backups/mems.git
```

`remote-add` is an upsert: re-running it with a new URL re-points the
remote. Transport commands default to `origin`; pass `--remote <name>`
to use another.

## 2. Push

Each mem is one branch; push the ones you want backed up:

```sh
memstead push knowledge
```

The argument is the mem's name; the pushed ref is the branch the mem's
mount declares. The two usually coincide (`knowledge` lives on
`refs/heads/knowledge`), but a mount may declare any branch it likes —
a mem named `engine` on `refs/heads/team/engine` pushes that declared
branch, and `pull --all` restores that declared branch from
`refs/remotes/origin/team/engine`.

The push refuses rather than surprises:

- `UNKNOWN_REMOTE` — the remote name isn't configured (step 1).
- `REMOTE_UNREACHABLE` — the remote is configured but did not answer at
  its URL (shown in the message): check the address and the network, or
  re-point it with `memstead mem-repo remote-add origin <url>`.
- `NON_FAST_FORWARD` — the remote has commits this workspace lacks
  (another machine pushed). Run `memstead pull <mem>` first, or
  `--force` to overwrite deliberately (force-with-lease under the hood).
- `LOCAL_INVALID_STATE` — the local branch fails schema validation;
  nothing is sent. Fix the named entities first.

## 3. Recover on another machine

Recovery is `memstead pull --all`, the inverse of `push --all`. It
brings the workspace's schema-and-config ref first, so every schema and
mem config the backup carries is in place before any content is
checked against it; then every mounted mem's branch, validated against
the schema it now resolves to; then the mounted mems' check records.
It only fast-forwards: a branch missing locally is created, a branch
with local commits the remote lacks is refused by name and left alone.
A mem that could not load because its schema existed only in the
backup serves again afterwards.

### The workspace's engine state came with a clone

The usual case: the workspace lives inside a repository that tracks
`.memstead/` (the mount roster, the workspace config) and ignores
`mem-repo/`, so a clone on the second machine has the roster but no
mems. Two commands restore it:

```sh
memstead mem-repo init --remote git@github.com:you/mem-backup.git
memstead pull --all
```

`--remote` configures `origin` as part of the bootstrap. The output
lists every ref that moved; `memstead status --remote` then reports
everything in sync. Before the restore, the engine names what is
missing: each mounted git-branch mem is quarantined with
`MEM_REPO_MISSING`, and `memstead health` prints it with these same two
commands as the repair.

### Nothing but the backup

When only the backup exists, the roster has to be rebuilt, one mount
per mem. `pull --all` names each mem the backup carries together with
the exact command that mounts it:

```sh
mkdir restored && cd restored
memstead mem-repo init --remote git@github.com:you/mem-backup.git
memstead pull --all       # schemas and mem configs arrive; each unmounted mem is named
memstead workspace allow-create --schema '*' knowledge
memstead mem mount knowledge --remote origin --capability write
memstead pull --all       # the mem's check records
memstead status           # your entities are back
```

`mem mount --remote` fetches the mem's branch and mounts it as it is,
under the config the backup already holds: no seed commit and no fresh
config, so the schema-and-config ref keeps the backup's history and the
next `push --all` from this machine fast-forwards. The mount is
read-only unless `--capability write` says otherwise.

If the mem was published as an archive instead, `memstead install` is
the simpler recovery; this flow is for live workspaces with history.

## 4. Keep machines in sync

Once the histories are shared, the ongoing cycle is plain
fetch-inspect-pull:

```sh
memstead fetch knowledge     # see what moved (updated refs print per ref)
memstead pull knowledge      # fast-forward + reload, refuses on divergence
memstead pull --all          # the schema ref, every mem branch and the check records
memstead push knowledge      # send your own commits
memstead push --all          # every mem branch, its checks ref, and __MEMSTEAD, fast-forward only
```

A mem's check records travel with it. A check is never a commit on the
mem's branch (that is what keeps staleness derivable by hash), so a
git-branch mem keeps its check rows on one more engine-owned ref beside
the branch and named after it, `refs/memstead/checks/<branch>`, in the
mem-repo that holds it. The rows are the branch's: a rename of the mem
moves them with it, every workspace that mounts the branch, under
whatever name, reads the same rows from there, and the rows a deleted
mem leaves as its record stay listed under its name, marked as a
deleted mem's (`refs/memstead/checks-vanished/<name>`), and are set
aside (`refs/memstead/checks-retired/<name>/<tip>`) when another mem
takes the name. A copy of the mem-repo (`git clone --mirror`, a backup of the git
directory) carries them as a plain ref. `push` pushes the mem's checks
ref beside the branch; `fetch` and `pull` fetch the remote's and add its
rows to the local one; `mem mount --remote` brings them along with an
adopted mem. A row is a fact whose identity is its bytes: two machines
checking the same mem merge by union, nothing is rewritten, a round trip
adds nothing, and an export made on the other machine seals the checks
recorded here. Only the rows of a mem this workspace mounts are ever
imported, and only through its own `fetch`, `pull`, `push` and `mount`;
a fork's ref is never read, so a contributor cannot ship check rows that
close your gates. Merged rows count by their own fields: the newest
check of a kind is the one whose act is latest, not the line that
arrived last, so both machines read the same standing. A row dated more
than five minutes ahead of the receiving engine's clock is refused and
named under `checks_refused`; the other rows still land, and the refused
row stays on the remote.

Rows recorded before the store held them (by an engine before 0.29, in
the workspace's `.memstead/state/checks/checks.jsonl`) move into the
mem's checks ref when an engine of 0.29 or later first opens the
workspace, and again whenever the file grew since; `memstead checks
--migrate` runs the move on demand and reports it per mem. Keep a
workspace's state directory until that has happened: the rows of a
workspace you delete first are gone. A folder mem, and a mem mounted
through a mount that may not check (read-only without the `check`
grant, or writable and denied it), keep their rows in that file.

A checks ref can outlive its branch: a mem renamed by an engine before
0.30.0 left its rows on a ref no branch answers to, and no reading sees
them. `memstead
health --include checks` names such a ref under `unplaced_rows` on the
mem its rows belong to, and `memstead checks --migrate` places them: a
row goes to the one mounted branch whose history holds the write the row
names (`checked_write`). A row that names no write, a row whose write no
mounted branch or more than one holds, and a row of a mem that was
deleted stay where they are and are counted as left. A row the mem named
in its id holds already is counted as held, whether or not it names a
write: a ref that is a copy of a mounted mem's own rows reports nothing
left. The run reports per ref what it placed, what was held and what it
left, a second run places nothing, and the ref itself is never removed. No engine places these rows on its own:
opening a workspace reads them and writes nothing.

`push --all` is the whole-workspace form: it lists the remote once, skips
every ref already in sync (a run with nothing to send prints nothing),
prints one line per ref it moved, and names a ref it could not
fast-forward (`NON_FAST_FORWARD`) while still pushing the others, exiting
non-zero at the end. It also carries the `__MEMSTEAD` ref, where schemas
and mem configs live, which the single-mem form has no route for. There
is no `--force` on `--all`. `pull --all` is its inverse and the one
route that moves the local `__MEMSTEAD` ref from a remote: a `fetch`
given a refspec that writes into a local branch is refused, since a
fetch only updates remote-tracking refs.

`pull` validates the incoming tree against the mem's pinned schema
before moving anything (`SCHEMA_VIOLATION_IN_FETCH` refuses the whole
pull), fast-forwards the branch, and reloads the in-memory store — the
graph reflects the pulled state immediately. `pull`, `pull --all` and
`branch-reset` take the workspace write lock first, so they wait for a
write in progress in any mem instead of moving a branch under it, and
`branch-reset` reloads the mem it reset.

Divergence (both sides committed) on a mem's branch never merges:
`pull` refuses with `LOCAL_DIVERGENCE`, and you choose — `branch-reset`
to adopt the remote, or push from the other machine first.

The schema-and-config ref is the one exception. When two machines each
created a mem (or otherwise changed different files on it), `pull --all`
merges the two histories file by file and pushes nothing for you; run
`push --all` afterwards. The other machine's new mem then shows under
`unmounted_on_remote`; mount it with
`memstead mem mount <name> --remote origin --capability write`, which
fetches its branch. When both machines
changed the same file, `pull --all` refuses `LOCAL_DIVERGENCE` naming it.

## 5. Fork a mem at a recorded ancestor

A proposal against a mem is a second lineage, not an unrelated mem: fork
it, and the diff between the two later has a common ancestor to stand on.

```sh
memstead mem fork knowledge knowledge-proposal            # at the source's tip
memstead mem fork knowledge@<sha> knowledge-proposal      # at a commit the source reaches
memstead mem fork knowledge knowledge-proposal --remote origin   # source fetched from the remote
memstead mem fork knowledge knowledge-proposal --remote origin --adopt   # the fork branch already on the remote, mounted as a fork of the local source
```

The fork's branch starts at the source's commit and makes one commit of
its own right above it, the fork commit: the anchors and derivations
sidecar ids and every body link the source qualified with its own name
(`[[knowledge--slug]]`, `[[knowledge:slug]]`) now carry the fork's name,
with hashes, spans and observations unchanged and links naming any other
mem untouched. Its config is the source's (same schema pin, same version
and description) with `forkedFrom` written in: source mem, `sha` (the
ancestor on the source), `remote` when one was used, and `base` (the fork
commit), the commit a later comparison against the source stands on. The
entities read as the source's at that commit, under the fork's own name.
A local fork carries the source's outgoing cross-link grants under its
own name, so copied cross-mem edges read conformant from the first read;
it starts with no check records (a fork's entity is not the same entity
as its source's). `mem list` shows the origin (`forked from ...`, with the
base). The name obeys the same create rules as `mem init`, and every
refusal (a sha not on the source branch, a name a branch sits above or
below, an existing name, a folder or archive source) lands nothing.

With `--remote`, the source branch and the remote's `__MEMSTEAD` config
are fetched into remote-tracking refs (the local `__MEMSTEAD` never
moves), the fetched tree is validated as `pull` validates before the
mount exists, no grant is inherited (the remote's policy is not this
workspace's), and a schema pin this workspace cannot resolve refuses
naming the remedy, `memstead schema install`.

## 6. Packing the repository

Every write stores a few loose objects in the mem-repo's git
directory: the entity's file, the directory listings up to the root, the
commit. git packs loose objects into pack files when one of its own
commands asks for it, and the engine writes without those commands, so
it asks itself. After a write, when enough loose objects have gathered
in the git directory it wrote to, the engine runs `git gc --auto` there.

What that means in practice:

- It needs `git` on the search path. Without it nothing is packed and
  no write complains; the store keeps growing by loose objects.
- git's own configuration of that directory decides when and how, and
  the engine passes no setting of its own. `gc.auto` is the number of
  loose objects past which git packs (about 6,700 by default, estimated
  from one object directory in 256, so the exact moment varies), and
  `gc.auto = 0` switches the automatic pack off:

  ```sh
  git --git-dir mem-repo/.git config gc.auto 0
  ```

  `gc.autoDetach` decides whether git packs in the background (the
  default) or the write waits for it.
- A write never fails because the pack could not start or did not
  succeed.

You can also pack by hand at any time, with the engine running:

```sh
git --git-dir mem-repo/.git gc
```

That is safe beside a running engine, an MCP server included, at git's
default prune grace (two weeks): nothing the engine wrote is lost, and
it reads and writes on. The same holds for the maintenance git runs
after a fetch and for any other tool that packs the directory. A pack
moves things under a writer, and the engine is built for it. It removes
an object directory it has just emptied, so a write that was about to
store an object there does that step again. It packs the refs, which
moves each branch's value into one file and deletes the branch's own;
the engine reads a branch in the order that stays correct while that
happens. And it moves objects from loose files into a pack file; a
write that looks one up in that instant looks again.

A write of an entity that still meets a pack at the wrong instant is
refused with a storage error, nothing lost and nothing written: send
it again. A mem rename moves several refs and is not repeated by the
engine: one that is refused completes when it is sent again. A mem
delete repeats the step that removes the mem's branch when a ref was
locked for a moment. A delete that still could not remove the branch
says so in its reply (`Files deleted: false`, warning
`MEM_FILES_NOT_DELETED`): the mem is off the roster and its branch
stays. `memstead mem init <name> --reattach` brings it back onto the
roster, and a second delete then removes it whole.

One thing is not covered: a pack with an immediate prune expiry
(`git gc --prune=now`, or `gc.pruneExpire = now`). A write stores its
objects before it moves the mem's branch to them, and for that moment
only the prune grace protects them; such a pack beside a running
engine can destroy a mem.

The `gc` settings and the pack are the git commands to run on a
mem-repo by hand. Everything else that changes a mem-repo goes through
`memstead`.
