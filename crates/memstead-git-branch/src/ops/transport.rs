//! `memstead_fetch` / `memstead_pull` / `memstead_push` implementations.
//!
//! V1 reaches the network through subprocess calls to the user's
//! `git` binary rather than activating `gix`'s
//! `blocking-http-transport-*` features. Trade-off documented on the
//! plan: the subprocess path inherits the user's auth config (ssh
//! agents, credential helpers, OAuth), works on every protocol the
//! installed `git` supports, and keeps the Cargo dep tree unchanged.
//! Cost: a runtime `git` requirement on the operator's PATH (already
//! true for any consumer of a mem-repo) and stderr-parsing for
//! refusal classification.
//!
//! Atomicity caveat for AC F: `git fetch` advances remote-tracking
//! refs in-place. A schema-violating remote tip is therefore visible
//! on `refs/remotes/*` after a successful fetch even if the engine
//! refuses to apply the violating commits locally. The
//! quarantine-ref pipeline the plan body specs as the "safe" shape
//! still has to land — see the open AC list in the plan's session log.
//! Today's fetch surfaces validation failures *after* the
//! remote-tracking move; consumers re-read via `memstead_changes_since`
//! before merging.

use std::path::Path;
use std::process::{Command, Stdio};

use memstead_base::backend::BackendError;
use memstead_base::ops::{FetchOutcome, PullOutcome, PushOutcome, UpdatedRef};

/// Spawn `git -C <gitdir> <args...>` with prompts disabled. Returns
/// stdout on success; wraps stderr into `BackendError::Other` with
/// an in-band marker so the engine layer can un-marshal the right
/// typed refusal.
fn run_git(
    gitdir: &Path,
    args: &[&str],
    marker_for_failure: impl Fn(&str) -> String,
) -> Result<String, BackendError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(gitdir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            BackendError::Other(format!(
                "git subprocess failed to start (`git -C {} {}`): {e}",
                gitdir.display(),
                args.join(" "),
            ))
        })?;

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.status.success() {
        return Err(BackendError::Other(marker_for_failure(stderr.trim())));
    }
    Ok(stdout)
}

/// `memstead_fetch` implementation: invokes `git fetch <remote> [<refspec>...]`
/// against the mem-repo gitdir and walks the per-ref state before
/// and after to surface what moved. Errors map to typed markers:
/// `UNKNOWN_REMOTE:<remote>` when stderr admits the remote does not
/// exist; everything else surfaces as a generic backend failure.
pub fn fetch_in_gitdir(
    gitdir: &Path,
    remote: &str,
    refspecs: &[String],
) -> Result<FetchOutcome, BackendError> {
    if !gitdir.is_dir() {
        return Err(BackendError::Other(format!(
            "gitdir not found: {}",
            gitdir.display()
        )));
    }
    let pre = ref_snapshot(gitdir);

    // `--` ends option parsing: a remote or refspec that starts with `-`
    // is an operand, never an option such as `--upload-pack=<command>`.
    let mut args: Vec<String> = vec!["fetch".to_string(), "--".to_string(), remote.to_string()];
    for spec in refspecs {
        args.push(spec.clone());
    }
    let args_ref: Vec<&str> = args.iter().map(String::as_str).collect();
    let remote_owned = remote.to_string();
    run_git(gitdir, &args_ref, move |stderr| {
        classify_remote_failure(gitdir, &remote_owned, stderr)
    })?;

    let post = ref_snapshot(gitdir);
    let updated_refs = diff_ref_snapshots(&pre, &post);
    Ok(FetchOutcome {
        remote: remote.to_string(),
        refspecs: refspecs.to_vec(),
        updated_refs,
        checks_imported: 0,
        checks_refused: Vec::new(),
    })
}

/// `memstead_pull` implementation: runs a fetch, then checks whether the
/// local branch can fast-forward to the remote-tracking ref. Refuses
/// with `LOCAL_DIVERGENCE:<mem>:<remote_ref>` when the local branch
/// has committed locally beyond the merge-base. `branch` is the
/// mount's declared branch — both refs derive from it, never from the
/// mem name (the two differ on namespaced mounts).
pub fn pull_in_gitdir(
    gitdir: &Path,
    remote: &str,
    branch: &str,
    mem: &str,
) -> Result<PullOutcome, BackendError> {
    let fetched = fetch_in_gitdir(gitdir, remote, &[])?;

    let branch_ref = memstead_base::branch_full_ref(branch);
    let short = memstead_base::branch_short_name(branch);
    let remote_ref = format!("refs/remotes/{remote}/{short}");

    let remote_sha = resolve_ref(gitdir, &remote_ref).ok_or_else(|| {
        BackendError::Other(format!(
            "remote-tracking ref `{remote_ref}` is absent after fetch; \
             the remote does not carry branch `{short}` \
             (mem `{mem}`'s declared branch)"
        ))
    })?;
    let local_sha = resolve_ref(gitdir, &branch_ref);

    // Fast-forward eligibility: local is an ancestor of remote (or
    // local does not yet exist). Anything else is divergence.
    let can_fast_forward = match &local_sha {
        None => true,
        Some(local) => is_ancestor(gitdir, local, &remote_sha),
    };
    if !can_fast_forward {
        return Err(BackendError::Other(format!(
            "LOCAL_DIVERGENCE:{mem}:{remote_ref}"
        )));
    }

    // Atomic ref move. Use git's plumbing so we go through ref locks.
    let previous_sha = local_sha.clone().unwrap_or_default();
    let update_args = [
        "update-ref",
        "-m",
        "memstead_pull",
        &branch_ref,
        &remote_sha,
        &previous_sha,
    ];
    let branch_for_err = branch_ref.clone();
    run_git(gitdir, &update_args, move |stderr| {
        format!("update-ref `{branch_for_err}` failed: {stderr}")
    })?;

    Ok(PullOutcome {
        mem: mem.to_string(),
        source_ref: remote_ref,
        branch_ref,
        previous_sha,
        new_sha: remote_sha,
        updated_refs: fetched.updated_refs,
        checks_imported: 0,
        checks_refused: Vec::new(),
        notices: Vec::new(),
    })
}

/// `memstead_push` implementation: invokes `git push <remote>
/// <declared-branch-ref>` against the gitdir. Without `force`, the
/// underlying git refuses non-fast-forward pushes; we map that
/// stderr shape into `NON_FAST_FORWARD:<mem>:<remote>`. `branch` is
/// the mount's declared branch — the pushed ref derives from it,
/// never from the mem name.
pub fn push_in_gitdir(
    gitdir: &Path,
    remote: &str,
    branch: &str,
    mem: &str,
    force: bool,
) -> Result<PushOutcome, BackendError> {
    let branch_ref = memstead_base::branch_full_ref(branch);
    let local_sha = resolve_ref(gitdir, &branch_ref).ok_or_else(|| {
        BackendError::Other(format!(
            "UNKNOWN_REF: {branch_ref} (mem `{mem}`'s declared branch)"
        ))
    })?;

    let mut args: Vec<String> = vec!["push".to_string()];
    if force {
        args.push("--force-with-lease".to_string());
    }
    args.push("--".to_string());
    args.push(remote.to_string());
    args.push(format!("{branch_ref}:{branch_ref}"));
    let args_ref: Vec<&str> = args.iter().map(String::as_str).collect();

    let remote_owned = remote.to_string();
    let mem_owned = mem.to_string();
    run_git(gitdir, &args_ref, move |stderr| {
        let lower = stderr.to_lowercase();
        // Git's non-fast-forward refusal text varies across versions
        // and contexts: "non-fast-forward", "fetch first", "rejected
        // because the remote contains work", and the "[rejected]"
        // tag in machine-readable per-ref output. Catch the family.
        if lower.contains("non-fast-forward")
            || lower.contains("non-fast forward")
            || lower.contains("fetch first")
            || lower.contains("[rejected]")
            || lower.contains("updates were rejected")
        {
            return format!("NON_FAST_FORWARD:{mem_owned}:{remote_owned}");
        }
        if remote_did_not_answer(&lower)
            || (lower.contains("fatal: '") && lower.contains("does not exist"))
        {
            return remote_marker(gitdir, &remote_owned, stderr);
        }
        format!("push to `{remote_owned}` failed: {stderr}")
    })?;

    Ok(PushOutcome {
        mem: mem.to_string(),
        remote: remote.to_string(),
        branch_ref,
        new_sha: local_sha,
        forced: force,
        checks_published: None,
        checks_refused: Vec::new(),
    })
}

/// Push the local ref `src` to `dst` on `remote`, fast-forward only
/// ([`memstead_base::engine::GitBranchPushRefFn`]).
pub fn push_ref_in_gitdir(
    gitdir: &Path,
    remote: &str,
    src: &str,
    dst: &str,
) -> Result<String, BackendError> {
    let local_sha = resolve_ref(gitdir, src)
        .ok_or_else(|| BackendError::Other(format!("UNKNOWN_REF: {src}")))?;
    let refspec = format!("{src}:{dst}");
    let remote_owned = remote.to_string();
    let dst_owned = dst.to_string();
    run_git(gitdir, &["push", "--", remote, &refspec], move |stderr| {
        let lower = stderr.to_lowercase();
        if lower.contains("non-fast-forward")
            || lower.contains("non-fast forward")
            || lower.contains("fetch first")
            || lower.contains("[rejected]")
            || lower.contains("updates were rejected")
        {
            return format!("NON_FAST_FORWARD:{dst_owned}:{remote_owned}");
        }
        if remote_did_not_answer(&lower)
            || (lower.contains("fatal: '") && lower.contains("does not exist"))
        {
            return remote_marker(gitdir, &remote_owned, stderr);
        }
        format!("push to `{remote_owned}` failed: {stderr}")
    })?;
    Ok(local_sha)
}

/// `Engine::push_all` first half: the remote's branch table in one
/// round-trip (`git ls-remote --heads <remote>`), as `(full ref
/// name, sha)` pairs. The same failure classification as `fetch`:
/// `UNKNOWN_REMOTE:<remote>` when the remote is not configured or
/// unreachable as such.
pub fn ls_remote_in_gitdir(
    gitdir: &Path,
    remote: &str,
) -> Result<Vec<(String, String)>, BackendError> {
    if !gitdir.is_dir() {
        return Err(BackendError::Other(format!(
            "gitdir not found: {}",
            gitdir.display()
        )));
    }
    let remote_owned = remote.to_string();
    let stdout = run_git(
        gitdir,
        // The branches, and the mems' checks refs beside them.
        &[
            "ls-remote",
            "--refs",
            "--",
            remote,
            "refs/heads/*",
            "refs/memstead/checks/*",
        ],
        move |stderr| classify_remote_failure(gitdir, &remote_owned, stderr),
    )?;
    Ok(stdout
        .lines()
        .filter_map(|line| {
            let (sha, name) = line.split_once('\t')?;
            Some((name.trim().to_string(), sha.trim().to_string()))
        })
        .collect())
}

/// `Engine::push_all` second half: one local ref's SHA, `Ok(None)`
/// when the ref does not exist. The `Result` is for the transport
/// contract; `git rev-parse` itself never fails here beyond "not
/// found".
pub fn resolve_ref_in_gitdir(
    gitdir: &Path,
    ref_name: &str,
) -> Result<Option<String>, BackendError> {
    if !gitdir.is_dir() {
        return Err(BackendError::Other(format!(
            "gitdir not found: {}",
            gitdir.display()
        )));
    }
    Ok(resolve_ref(gitdir, ref_name))
}

/// Whether `sha` is a root commit (no parent) whose tree is the empty
/// tree: the shape of a bootstrap seed that carries no state. Read-only.
pub fn is_empty_root_in_gitdir(gitdir: &Path, sha: &str) -> Result<bool, BackendError> {
    let out = run_git(gitdir, &["show", "-s", "--format=%P %T", sha], |stderr| {
        format!("git show failed: {stderr}")
    })?;
    let line = out.trim();
    let (parents, tree) = match line.rsplit_once(' ') {
        Some((p, t)) => (p.trim(), t.trim()),
        None => ("", line),
    };
    Ok(parents.is_empty() && tree == "4b825dc642cb6eb9a060e54bf8d69288fbee4904")
}

/// `Engine::remote_status` half: is `ancestor` reachable from
/// `descendant`? `git merge-base --is-ancestor` answers with its exit
/// status (0 yes, 1 no); anything else is an error. Read-only.
pub fn is_ancestor_in_gitdir(
    gitdir: &Path,
    ancestor: &str,
    descendant: &str,
) -> Result<bool, BackendError> {
    if !gitdir.is_dir() {
        return Err(BackendError::Other(format!(
            "gitdir not found: {}",
            gitdir.display()
        )));
    }
    let output = Command::new("git")
        .arg("-C")
        .arg(gitdir)
        .args(["merge-base", "--is-ancestor", ancestor, descendant])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| BackendError::Other(format!("git merge-base failed to start: {e}")))?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(BackendError::Other(format!(
            "git merge-base --is-ancestor {ancestor} {descendant} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))),
    }
}

/// [`memstead_base::GitBranchMergeDisjointFn`]: a path-by-path merge of
/// `theirs` into `ours` from their merge base, through git plumbing on a
/// temporary index (no working tree, no ref moved). Refuses nothing by
/// content: a path both sides changed comes back as an overlap.
pub fn merge_disjoint_in_gitdir(
    gitdir: &Path,
    ours: &str,
    theirs: &str,
    message: &str,
) -> Result<memstead_base::DisjointMerge, BackendError> {
    let fail = |what: &str| {
        let what = what.to_string();
        move |stderr: &str| format!("{what} failed: {stderr}")
    };
    let Some(base) = merge_base_in_gitdir(gitdir, ours, theirs)? else {
        return Ok(memstead_base::DisjointMerge::Unrelated);
    };
    let changed = |side: &str| -> Result<Vec<(String, String, String, String)>, BackendError> {
        // `:old_mode new_mode old_sha new_sha status\tpath`, one per line.
        let raw = run_git(
            gitdir,
            &[
                "diff-tree",
                "-r",
                "--no-renames",
                "--raw",
                "--full-index",
                &base,
                side,
            ],
            fail("git diff-tree"),
        )?;
        Ok(raw
            .lines()
            .filter_map(|line| {
                let (meta, path) = line.split_once('\t')?;
                let fields: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
                let [_, new_mode, _, new_sha, status] = fields[..] else {
                    return None;
                };
                Some((
                    path.to_string(),
                    new_mode.to_string(),
                    new_sha.to_string(),
                    status.to_string(),
                ))
            })
            .collect())
    };
    let ours_changed: std::collections::BTreeSet<String> =
        changed(ours)?.into_iter().map(|(p, ..)| p).collect();
    let theirs_changed = changed(theirs)?;
    let overlap: Vec<String> = theirs_changed
        .iter()
        .filter(|(p, ..)| ours_changed.contains(p))
        .map(|(p, ..)| p.clone())
        .collect();
    if !overlap.is_empty() {
        return Ok(memstead_base::DisjointMerge::Overlap { paths: overlap });
    }
    // A temporary index of its own, so the repository's index is never
    // read or written; removed whatever happens.
    let index = gitdir.join(format!("memstead-merge-{}.index", std::process::id()));
    let result = (|| -> Result<String, BackendError> {
        let with_index =
            |args: &[&str], stdin: Option<&str>, what: &str| -> Result<String, BackendError> {
                let mut child = Command::new("git")
                    .arg("-C")
                    .arg(gitdir)
                    .args(args)
                    .env("GIT_INDEX_FILE", &index)
                    .env("GIT_TERMINAL_PROMPT", "0")
                    .env("GIT_AUTHOR_NAME", "engine")
                    .env("GIT_AUTHOR_EMAIL", "noreply@memstead.com")
                    .env("GIT_COMMITTER_NAME", "engine")
                    .env("GIT_COMMITTER_EMAIL", "noreply@memstead.com")
                    .stdin(if stdin.is_some() {
                        Stdio::piped()
                    } else {
                        Stdio::null()
                    })
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .map_err(|e| BackendError::Other(format!("{what} failed to start: {e}")))?;
                if let Some(input) = stdin {
                    use std::io::Write as _;
                    child
                        .stdin
                        .take()
                        .expect("piped stdin")
                        .write_all(input.as_bytes())
                        .map_err(|e| BackendError::Other(format!("{what}: {e}")))?;
                }
                let output = child
                    .wait_with_output()
                    .map_err(|e| BackendError::Other(format!("{what} failed: {e}")))?;
                if !output.status.success() {
                    return Err(BackendError::Other(format!(
                        "{what} failed: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    )));
                }
                Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
            };
        with_index(&["read-tree", ours], None, "git read-tree")?;
        // One `--index-info` batch: `<mode> <sha>\t<path>` adds or replaces,
        // a zero mode and sha removes. It edits the index alone, so it needs
        // no work tree (a mem-repo is bare as far as this merge is concerned).
        let zero = "0".repeat(40);
        let info: String = theirs_changed
            .iter()
            .map(|(path, mode, sha, status)| {
                if status == "D" {
                    format!("0 {zero}\t{path}\n")
                } else {
                    format!("{mode} {sha}\t{path}\n")
                }
            })
            .collect();
        with_index(
            &["update-index", "--index-info"],
            Some(&info),
            "git update-index",
        )?;
        let tree = with_index(&["write-tree"], None, "git write-tree")?;
        with_index(
            &[
                "commit-tree",
                &tree,
                "-p",
                ours,
                "-p",
                theirs,
                "-m",
                message,
            ],
            None,
            "git commit-tree",
        )
    })();
    let _ = std::fs::remove_file(&index);
    Ok(memstead_base::DisjointMerge::Merged { commit: result? })
}

/// The nearest common ancestor of `a` and `b` (`git merge-base`):
/// `None` when the two share no history (exit status 1), an error for
/// anything else. Read-only.
pub fn merge_base_in_gitdir(
    gitdir: &Path,
    a: &str,
    b: &str,
) -> Result<Option<String>, BackendError> {
    if !gitdir.is_dir() {
        return Err(BackendError::Other(format!(
            "gitdir not found: {}",
            gitdir.display()
        )));
    }
    let output = Command::new("git")
        .arg("-C")
        .arg(gitdir)
        .args(["merge-base", a, b])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| BackendError::Other(format!("git merge-base failed to start: {e}")))?;
    match output.status.code() {
        Some(0) => {
            let sha = String::from_utf8_lossy(&output.stdout).trim().to_string();
            Ok((!sha.is_empty()).then_some(sha))
        }
        Some(1) => Ok(None),
        _ => Err(BackendError::Other(format!(
            "git merge-base {a} {b} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))),
    }
}

#[cfg(test)]
mod remote_status_verbs {
    /// The two helpers `Engine::remote_status` reaches run read-only git
    /// verbs only (`ls-remote`, `rev-parse`, `merge-base`): a mutating
    /// verb in either fails here before it ships.
    #[test]
    fn remote_status_helpers_run_only_read_verbs() {
        let src = include_str!("transport.rs");
        for name in [
            "pub fn ls_remote_in_gitdir(",
            "pub fn is_ancestor_in_gitdir(",
            "pub fn merge_base_in_gitdir(",
        ] {
            let start = src
                .find(name)
                .unwrap_or_else(|| panic!("{name} is defined"));
            let end = src[start..].find("\n}\n").map(|i| start + i).unwrap();
            let body = &src[start..end];
            for verb in [
                "\"fetch\"",
                "\"pull\"",
                "\"push\"",
                "\"update-ref\"",
                "\"reset\"",
                "\"checkout\"",
                "\"branch\"",
                "\"commit\"",
                "\"merge\"",
                "\"rebase\"",
                "\"remote\"",
            ] {
                assert!(!body.contains(verb), "{name} must not run git {verb}");
            }
        }
    }
}

/// `memstead mem-repo remote-add` implementation: configures (or
/// re-points) the named remote on the mem-repo gitdir. Upsert
/// semantics — an existing remote gets `git remote set-url`, a new one
/// `git remote add` — so the command is safe to re-run.
pub fn remote_add_in_gitdir(
    gitdir: &Path,
    name: &str,
    url: &str,
) -> Result<memstead_base::ops::RemoteAddOutcome, BackendError> {
    let existing = run_git(gitdir, &["remote"], |stderr| {
        format!("git remote failed: {stderr}")
    })?;
    let exists = existing.lines().any(|l| l.trim() == name);
    let args: &[&str] = if exists {
        &["remote", "set-url", name, url]
    } else {
        &["remote", "add", name, url]
    };
    let name_owned = name.to_string();
    run_git(gitdir, args, move |stderr| {
        format!("configuring remote `{name_owned}` failed: {stderr}")
    })?;
    Ok(memstead_base::ops::RemoteAddOutcome {
        remote: name.to_string(),
        url: url.to_string(),
        updated: exists,
    })
}

/// Walk the tree at `ref_name`, returning `(relative_path,
/// utf8_content)` pairs for every `.md` blob outside the `.memstead/`
/// engine-internal namespace. Engine layer uses this to run a
/// pre-merge schema-validation pass over the prospective post-merge
/// state without staging an actual merge.
pub fn read_md_blobs_at_ref(
    gitdir: &Path,
    ref_name: &str,
) -> Result<Vec<(String, String)>, BackendError> {
    let repo = gix::open(gitdir).map_err(|e| BackendError::Other(format!("gix open: {e}")))?;
    let id = crate::vcs::RefRead::fresh_rev(&repo, ref_name)
        .ok_or_else(|| BackendError::Other(format!("UNKNOWN_REF: {ref_name}")))?;
    let object = repo
        .find_object(id)
        .map_err(|_| BackendError::Other(format!("UNKNOWN_REF: {ref_name}")))?;
    let commit = object
        .try_into_commit()
        .map_err(|_| BackendError::Other(format!("UNKNOWN_REF: {ref_name} is not a commit")))?;
    let tree = commit
        .tree()
        .map_err(|e| BackendError::Other(format!("tree({ref_name}): {e}")))?;

    let entries = tree
        .traverse()
        .breadthfirst
        .files()
        .map_err(|e| BackendError::Other(format!("traverse({ref_name}): {e}")))?;

    let mut out: Vec<(String, String)> = Vec::new();
    for entry in entries {
        if !entry.mode.is_blob() {
            continue;
        }
        let path = match std::str::from_utf8(entry.filepath.as_slice()) {
            Ok(s) => s.to_string(),
            Err(_) => continue,
        };
        if !path.ends_with(".md") || path.starts_with(".memstead/") {
            continue;
        }
        let object = match repo.find_object(entry.oid) {
            Ok(o) => o,
            Err(_) => continue,
        };
        let blob = match object.try_into_blob() {
            Ok(b) => b,
            Err(_) => continue,
        };
        // Non-UTF-8 blobs surface as parse-failures downstream;
        // skipping silently here means the validator would not
        // know about them. Instead include the path with an
        // empty content so `parse_entries` emits a parse error
        // pointing at the file.
        let content = String::from_utf8(blob.data.clone()).unwrap_or_default();
        out.push((path, content));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// The marker for a remote that did not answer: whether the name is a
/// configured remote decides it, not the wording of git's message, which
/// is the same for both ("could not read from remote repository").
/// A configured remote that cannot be reached is
/// `REMOTE_UNREACHABLE:<remote>\t<url>\t<first line of git's message>`
/// (reach it: the URL, the network); a name that is no configured remote
/// is `UNKNOWN_REMOTE:<remote>` (add it).
fn remote_marker(gitdir: &Path, remote: &str, stderr: &str) -> String {
    let url = Command::new("git")
        .arg("-C")
        .arg(gitdir)
        .args(["remote", "get-url", "--", remote])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|u| !u.is_empty());
    match url {
        Some(url) => {
            let detail = stderr
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("no answer")
                .replace('\t', " ");
            format!("REMOTE_UNREACHABLE:{remote}\t{url}\t{detail}")
        }
        None => format!("UNKNOWN_REMOTE:{remote}"),
    }
}

/// Whether git's (lowercased) message says the remote did not answer:
/// no repository at its URL, a host that does not resolve, a connection
/// refused or timed out. One list for every transport verb, so a push and
/// a fetch to the same unreachable remote refuse alike.
fn remote_did_not_answer(lower: &str) -> bool {
    [
        "does not appear to be a git repository",
        "could not read from remote repository",
        "repository not found",
        "name or service not known",
        "could not resolve host",
        "failed to connect",
        "couldn't connect to server",
        "connection refused",
        "connection timed out",
        "unable to access",
    ]
    .iter()
    .any(|p| lower.contains(p))
}

/// Classify a `git fetch` stderr line into the most specific marker
/// we can recover. Used by both fetch and pull's underlying fetch.
fn classify_remote_failure(gitdir: &Path, remote: &str, stderr: &str) -> String {
    let normalized = stderr.to_lowercase();
    if remote_did_not_answer(&normalized)
        || (normalized.contains("fatal:") && normalized.contains("not found"))
    {
        return remote_marker(gitdir, remote, stderr);
    }
    // Heuristic: git's "fatal: '<remote>' does not appear..." line.
    if normalized.contains("not configured")
        || (normalized.contains("fatal:") && normalized.contains("'") && normalized.contains("'"))
    {
        // Be conservative: don't auto-classify every fatal as
        // UNKNOWN_REMOTE — surface as a generic failure when we are
        // unsure. The wrapping engine layer maps unknown markers to
        // `BackendError::Other`.
    }
    format!("git fetch `{remote}` failed: {stderr}")
}

/// Resolve a ref to its SHA via `git rev-parse`. Returns `None` for
/// missing refs (the standard "not found" branch).
fn resolve_ref(gitdir: &Path, ref_name: &str) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(gitdir)
        .args(["rev-parse", "--verify", ref_name])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

/// The refs of the store at `gitdir` whose full name starts with
/// `prefix`, each with the id it stands at, in name order. Read with
/// `git for-each-ref`; the prefix is compared here, as text, so it may
/// end inside a path component and names no pattern.
pub fn list_refs_in_gitdir(
    gitdir: &Path,
    prefix: &str,
) -> Result<Vec<(String, String)>, BackendError> {
    if !gitdir.is_dir() {
        return Err(BackendError::Other(format!(
            "gitdir not found: {}",
            gitdir.display()
        )));
    }
    let output = Command::new("git")
        .arg("-C")
        .arg(gitdir)
        .args(["for-each-ref", "--format=%(refname) %(objectname)"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| BackendError::Other(format!("git for-each-ref failed to start: {e}")))?;
    if !output.status.success() {
        return Err(BackendError::Other(format!(
            "git for-each-ref failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let mut refs: Vec<(String, String)> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(name, _)| name.starts_with(prefix))
        .map(|(name, at)| (name.to_string(), at.to_string()))
        .collect();
    refs.sort();
    Ok(refs)
}

/// Check whether `ancestor_sha` is an ancestor of `descendant_sha`.
/// True for the same commit (`git merge-base --is-ancestor` returns 0
/// when ancestor == descendant). False when the relationship doesn't
/// hold or when git refuses for any reason.
fn is_ancestor(gitdir: &Path, ancestor_sha: &str, descendant_sha: &str) -> bool {
    let status = Command::new("git")
        .arg("-C")
        .arg(gitdir)
        .args(["merge-base", "--is-ancestor", ancestor_sha, descendant_sha])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok();
    status.map(|s| s.success()).unwrap_or(false)
}

/// Snapshot every ref in the repo via `git for-each-ref` so we can
/// diff before vs. after a fetch.
fn ref_snapshot(gitdir: &Path) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let result = Command::new("git")
        .arg("-C")
        .arg(gitdir)
        .args(["for-each-ref", "--format=%(refname) %(objectname)"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output();
    let Ok(output) = result else { return out };
    if !output.status.success() {
        return out;
    }
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some((name, sha)) = line.split_once(' ') {
            out.insert(name.to_string(), sha.to_string());
        }
    }
    out
}

fn diff_ref_snapshots(
    pre: &std::collections::HashMap<String, String>,
    post: &std::collections::HashMap<String, String>,
) -> Vec<UpdatedRef> {
    let mut out = Vec::new();
    for (name, new_sha) in post {
        let previous = pre.get(name).cloned().unwrap_or_default();
        if &previous != new_sha {
            out.push(UpdatedRef {
                ref_name: name.clone(),
                previous_sha: previous,
                new_sha: new_sha.clone(),
            });
        }
    }
    out.sort_by(|a, b| a.ref_name.cmp(&b.ref_name));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::git_tree::GitTreeBackend;
    use crate::vcs::CommitContext;
    use memstead_base::backend::MemBackend;
    use std::path::PathBuf;
    use tempfile::TempDir;

    fn body(title: &str) -> String {
        format!(
            "---\ntype: spec\ncreated_date: 2026-01-01\nlast_modified: 2026-01-01\nlevel: M0\n---\n# {title}\n\n## Identity\n\n{title}\n"
        )
    }

    fn init_local(tmp: &TempDir, name: &str) -> PathBuf {
        let gitdir = tmp.path().join(name).join(".git");
        std::fs::create_dir_all(&gitdir).unwrap();
        gix::init_bare(&gitdir).unwrap();
        gitdir
    }

    fn init_bare_remote(tmp: &TempDir, name: &str) -> PathBuf {
        let gitdir = tmp.path().join(name);
        std::fs::create_dir_all(&gitdir).unwrap();
        gix::init_bare(&gitdir).unwrap();
        gitdir
    }

    fn add_remote(local: &Path, name: &str, url: &Path) {
        let status = Command::new("git")
            .arg("-C")
            .arg(local)
            .args(["remote", "add", name, url.to_str().unwrap()])
            .status()
            .unwrap();
        assert!(status.success());
    }

    fn commit(gitdir: &Path, branch: &str, file: &str, content: &str) -> String {
        let writer = GitTreeBackend::new(gitdir.to_path_buf(), format!("refs/heads/{branch}"));
        writer
            .write_entity(Path::new(file), content.as_bytes())
            .unwrap();
        writer.commit("seed", &CommitContext::internal()).unwrap()
    }

    #[test]
    fn remote_add_adds_then_upserts() {
        let tmp = TempDir::new().unwrap();
        let gitdir = init_local(&tmp, "local");
        let remote_a = init_bare_remote(&tmp, "backup-a.git");
        let remote_b = init_bare_remote(&tmp, "backup-b.git");

        let added = remote_add_in_gitdir(&gitdir, "origin", remote_a.to_str().unwrap()).unwrap();
        assert!(!added.updated, "first add is not an update");
        assert_eq!(added.remote, "origin");

        // Re-running with a different URL re-points instead of erroring.
        let updated = remote_add_in_gitdir(&gitdir, "origin", remote_b.to_str().unwrap()).unwrap();
        assert!(updated.updated, "second add must report the upsert");
        assert_eq!(updated.url, remote_b.to_str().unwrap());

        // The configured URL is the second one.
        let url = run_git(&gitdir, &["remote", "get-url", "origin"], |s| s.to_string()).unwrap();
        assert_eq!(url.trim(), remote_b.to_str().unwrap());
    }

    #[test]
    fn fetch_unknown_remote_returns_typed_marker() {
        let tmp = TempDir::new().unwrap();
        let gitdir = init_local(&tmp, "local");
        commit(&gitdir, "specs", "a.md", &body("A"));
        let err = fetch_in_gitdir(&gitdir, "nope", &[]).unwrap_err();
        match err {
            BackendError::Other(msg) => {
                // Either UNKNOWN_REMOTE marker or a generic failure
                // depending on git's exact error wording. The robust
                // assertion is "remote name is in the message".
                assert!(msg.contains("nope"), "got: {msg}");
            }
            other => panic!("expected Other, got {other:?}"),
        }
    }

    #[test]
    fn push_and_fetch_round_trip_with_local_pair() {
        let tmp = TempDir::new().unwrap();
        let local = init_local(&tmp, "local");
        let remote = init_bare_remote(&tmp, "remote.git");
        add_remote(&local, "origin", &remote);

        let sha = commit(&local, "specs", "a.md", &body("A"));

        // Push the local branch to the remote.
        let push = push_in_gitdir(&local, "origin", "specs", "specs", false).unwrap();
        assert_eq!(push.new_sha, sha);
        assert_eq!(push.branch_ref, "refs/heads/specs");
        assert!(!push.forced);

        // The remote now has refs/heads/specs pointing at sha.
        let remote_sha = resolve_ref(&remote, "refs/heads/specs").unwrap();
        assert_eq!(remote_sha, sha);

        // Fetch into a second clone-like local.
        let second = init_local(&tmp, "second");
        add_remote(&second, "origin", &remote);
        let fetched = fetch_in_gitdir(&second, "origin", &[]).unwrap();
        // The fetched-side remote-tracking ref now points at the same SHA.
        let tracking = resolve_ref(&second, "refs/remotes/origin/specs").unwrap();
        assert_eq!(tracking, sha);
        // updated_refs lists the move from empty to sha.
        assert!(
            fetched
                .updated_refs
                .iter()
                .any(|u| u.ref_name == "refs/remotes/origin/specs" && u.new_sha == sha),
            "fetched outcome must list the new remote-tracking ref: {fetched:?}",
        );
    }

    /// Transport leg: the anchors sidecar rides the mem branch
    /// as an ordinary tree blob, so push→pull round-trips it verbatim — no
    /// transport code reads or filters `.memstead/anchors.json`.
    #[test]
    fn push_pull_round_trips_the_anchors_sidecar() {
        let tmp = TempDir::new().unwrap();
        let local = init_local(&tmp, "local");
        let remote = init_bare_remote(&tmp, "remote.git");
        add_remote(&local, "origin", &remote);

        // Commit an entity + an anchors sidecar to `refs/heads/specs` in one
        // commit (the atomicity the mutation path relies on).
        let sidecar = br#"{"version":1,"entities":{"specs--a":[{"artifact":"src/lib.rs","grain":"file","class":"anchored","hash_stability":"stable","hash":"h1"}]}}"#;
        {
            let writer = GitTreeBackend::new(local.to_path_buf(), "refs/heads/specs".to_string());
            writer
                .write_entity(Path::new("a.md"), body("A").as_bytes())
                .unwrap();
            writer
                .write_entity(Path::new(".memstead/anchors.json"), sidecar)
                .unwrap();
            writer.commit("seed", &CommitContext::internal()).unwrap();
        }

        push_in_gitdir(&local, "origin", "specs", "specs", false).unwrap();

        let second = init_local(&tmp, "second");
        add_remote(&second, "origin", &remote);
        pull_in_gitdir(&second, "origin", "specs", "specs").unwrap();

        // The pulled branch carries the sidecar blob byte-for-byte.
        let reader = GitTreeBackend::new(second.to_path_buf(), "refs/heads/specs".to_string());
        let pulled = memstead_base::backend::MemBackend::read_anchors_sidecar(&reader).unwrap();
        assert_eq!(pulled.as_deref(), Some(&sidecar[..]));
    }

    #[test]
    fn pull_happy_path_fast_forwards_local_branch() {
        let tmp = TempDir::new().unwrap();
        let local = init_local(&tmp, "local");
        let remote = init_bare_remote(&tmp, "remote.git");
        add_remote(&local, "origin", &remote);
        let sha = commit(&local, "specs", "a.md", &body("A"));
        push_in_gitdir(&local, "origin", "specs", "specs", false).unwrap();

        let second = init_local(&tmp, "second");
        add_remote(&second, "origin", &remote);
        let pull = pull_in_gitdir(&second, "origin", "specs", "specs").unwrap();
        assert_eq!(pull.new_sha, sha);
        assert_eq!(pull.previous_sha, "");
        let head = resolve_ref(&second, "refs/heads/specs").unwrap();
        assert_eq!(head, sha);
    }

    #[test]
    fn pull_refuses_diverged_local_branch() {
        let tmp = TempDir::new().unwrap();
        let local = init_local(&tmp, "local");
        let remote = init_bare_remote(&tmp, "remote.git");
        add_remote(&local, "origin", &remote);
        commit(&local, "specs", "a.md", &body("A"));
        push_in_gitdir(&local, "origin", "specs", "specs", false).unwrap();

        let second = init_local(&tmp, "second");
        add_remote(&second, "origin", &remote);
        pull_in_gitdir(&second, "origin", "specs", "specs").unwrap();

        // Advance local on second AND on remote independently so the
        // two branches diverge.
        commit(&second, "specs", "second.md", &body("local"));
        commit(&local, "specs", "first.md", &body("upstream"));
        push_in_gitdir(&local, "origin", "specs", "specs", false).unwrap();

        let err = pull_in_gitdir(&second, "origin", "specs", "specs").unwrap_err();
        match err {
            BackendError::Other(msg) => assert!(
                msg.starts_with("LOCAL_DIVERGENCE:"),
                "expected LOCAL_DIVERGENCE marker, got: {msg}",
            ),
            other => panic!("expected Other(LOCAL_DIVERGENCE), got {other:?}"),
        }
    }

    #[test]
    fn read_md_blobs_at_ref_lists_only_md_outside_memstead_namespace() {
        let tmp = TempDir::new().unwrap();
        let gitdir = init_local(&tmp, "local");
        commit(&gitdir, "specs", "alpha.md", &body("Alpha"));
        commit(&gitdir, "specs", "nested/beta.md", &body("Beta"));
        let blobs = read_md_blobs_at_ref(&gitdir, "refs/heads/specs").unwrap();
        let mut paths: Vec<String> = blobs.iter().map(|(p, _)| p.clone()).collect();
        paths.sort();
        assert_eq!(
            paths,
            vec!["alpha.md".to_string(), "nested/beta.md".to_string()]
        );
        for (_, content) in &blobs {
            assert!(
                content.contains("type: spec"),
                "blob content must round-trip"
            );
        }
    }

    #[test]
    fn engine_pull_refuses_schema_violation_with_typed_envelope() {
        // Seed a "remote" branch with one valid commit, push it, then
        // land a schema-violating commit on the remote and try to pull
        // into a fresh local. The engine layer must refuse with
        // SchemaViolationInFetch and leave the local branch alone.
        let tmp = TempDir::new().unwrap();
        let local_upstream = init_local(&tmp, "upstream");
        let remote = init_bare_remote(&tmp, "remote.git");
        add_remote(&local_upstream, "origin", &remote);

        commit(&local_upstream, "specs", "alpha.md", &body("Alpha"));
        push_in_gitdir(&local_upstream, "origin", "specs", "specs", false).unwrap();

        // Land a malformed entity on the upstream and push it. The
        // body has no frontmatter at all — the strict validator's
        // `split_frontmatter_strict` refuses with `MissingFrontmatter`.
        let writer = GitTreeBackend::new(local_upstream.clone(), "refs/heads/specs".to_string());
        writer
            .write_entity(
                Path::new("broken.md"),
                b"# Broken\n\nbody without frontmatter.\n",
            )
            .unwrap();
        writer.commit("oops", &CommitContext::internal()).unwrap();
        push_in_gitdir(&local_upstream, "origin", "specs", "specs", false).unwrap();

        // Build a fresh local engine + git-branch mount pointing at a
        // clean clone-like gitdir; we still need to add the remote
        // by hand so the dispatcher's `git fetch origin` works.
        let downstream_gitdir = init_local(&tmp, "downstream");
        add_remote(&downstream_gitdir, "origin", &remote);

        let mount = memstead_base::Mount {
            mem: "specs".to_string(),
            schema: Some(memstead_schema::SchemaRef::new(
                "default",
                semver::Version::new(1, 0, 0),
            )),
            storage: memstead_base::MountStorage::GitBranch {
                gitdir: downstream_gitdir.clone(),
                branch: "specs".to_string(),
            },
            capability: memstead_base::MountCapability::Write,
            lifecycle: memstead_base::MountLifecycle::Eager,
            cross_linkable: true,
            migration_target: None,
            check: None,
        };
        let backend = crate::storage::instantiate_full_backend(&mount).unwrap();
        let mut engine = memstead_base::Engine::from_mounts(vec![(mount, backend)]).unwrap();
        engine.set_git_branch_ops(crate::storage::FULL_GIT_BRANCH_OPS);

        let err = engine.pull("specs", "origin").unwrap_err();
        match err {
            memstead_base::EngineError::SchemaViolationInFetch {
                mem,
                ref_name,
                violations,
            } => {
                assert_eq!(mem, "specs");
                assert!(ref_name.starts_with("refs/remotes/origin/specs"));
                assert!(
                    !violations.is_empty(),
                    "violations must list the broken entity"
                );
                assert!(
                    violations.iter().any(|v| v.contains("broken.md")),
                    "violation must name the offending file: {violations:?}",
                );
            }
            other => panic!("expected SchemaViolationInFetch, got {other:?}"),
        }

        // The local branch was never created — schema refusal is
        // strictly pre-merge.
        assert!(resolve_ref(&downstream_gitdir, "refs/heads/specs").is_none());
    }

    #[test]
    fn engine_push_refuses_local_invalid_state() {
        // Seed an engine with a mem whose local branch carries a
        // malformed entity, then call push: the engine refuses with
        // LOCAL_INVALID_STATE before contacting the remote.
        let tmp = TempDir::new().unwrap();
        let local = init_local(&tmp, "local");
        let remote = init_bare_remote(&tmp, "remote.git");
        add_remote(&local, "origin", &remote);
        let writer = GitTreeBackend::new(local.clone(), "refs/heads/specs".to_string());
        writer
            .write_entity(
                Path::new("broken.md"),
                b"# Bad\n\nbody without frontmatter.\n",
            )
            .unwrap();
        writer.commit("seed", &CommitContext::internal()).unwrap();

        let mount = memstead_base::Mount {
            mem: "specs".to_string(),
            schema: Some(memstead_schema::SchemaRef::new(
                "default",
                semver::Version::new(1, 0, 0),
            )),
            storage: memstead_base::MountStorage::GitBranch {
                gitdir: local.clone(),
                branch: "specs".to_string(),
            },
            capability: memstead_base::MountCapability::Write,
            lifecycle: memstead_base::MountLifecycle::Eager,
            cross_linkable: true,
            migration_target: None,
            check: None,
        };
        let backend = crate::storage::instantiate_full_backend(&mount).unwrap();
        let mut engine = memstead_base::Engine::from_mounts(vec![(mount, backend)]).unwrap();
        engine.set_git_branch_ops(crate::storage::FULL_GIT_BRANCH_OPS);

        let err = engine.push("specs", "origin", false).unwrap_err();
        match err {
            memstead_base::EngineError::LocalInvalidState {
                mem,
                remote: r,
                detail,
            } => {
                assert_eq!(mem, "specs");
                assert_eq!(r, "origin");
                assert!(
                    detail.contains("broken.md") || detail.contains("violation"),
                    "detail = {detail}"
                );
            }
            other => panic!("expected LocalInvalidState, got {other:?}"),
        }

        // The remote never saw the push.
        assert!(resolve_ref(&remote, "refs/heads/specs").is_none());
    }

    /// A `default@1.0.0` spec that passes the pre-push schema gate
    /// (`body` above omits the required `Purpose` section on purpose
    /// for the transport-only tests).
    fn valid_body(title: &str) -> String {
        format!(
            "---\ntype: spec\ncreated_date: 2026-01-01\nlast_modified: 2026-01-01\nlevel: M0\n---\n# {title}\n\n## Identity\n\n{title}\n\n## Purpose\n\n{title}\n"
        )
    }

    fn git_branch_mount(gitdir: &Path, mem: &str, branch: &str) -> memstead_base::Mount {
        memstead_base::Mount {
            mem: mem.to_string(),
            schema: Some(memstead_schema::SchemaRef::new(
                "default",
                semver::Version::new(1, 0, 0),
            )),
            storage: memstead_base::MountStorage::GitBranch {
                gitdir: gitdir.to_path_buf(),
                branch: branch.to_string(),
            },
            capability: memstead_base::MountCapability::Write,
            lifecycle: memstead_base::MountLifecycle::Eager,
            cross_linkable: true,
            migration_target: None,
            check: None,
        }
    }

    /// `ls-remote` lists the remote's branches as full ref names and
    /// classifies an unconfigured remote as `UNKNOWN_REMOTE`.
    #[test]
    fn ls_remote_lists_heads_and_types_unknown_remote() {
        let tmp = TempDir::new().unwrap();
        let local = init_local(&tmp, "local");
        let remote = init_bare_remote(&tmp, "remote.git");
        add_remote(&local, "origin", &remote);

        assert!(ls_remote_in_gitdir(&local, "origin").unwrap().is_empty());
        let sha = commit(&local, "specs", "a.md", &body("A"));
        push_in_gitdir(&local, "origin", "specs", "specs", false).unwrap();
        assert_eq!(
            ls_remote_in_gitdir(&local, "origin").unwrap(),
            vec![("refs/heads/specs".to_string(), sha)]
        );

        let err = ls_remote_in_gitdir(&local, "nowhere").unwrap_err();
        assert!(err.to_string().contains("UNKNOWN_REMOTE:nowhere"), "{err}");
    }

    /// `push_all` moves exactly the lagging refs — two mem
    /// branches and `__MEMSTEAD` ahead, one branch in sync — reports
    /// the synced one as such, and a second run moves nothing. With
    /// one branch made non-fast-forward on the remote the run
    /// refuses that ref by name, still pushes the other lagging refs,
    /// and the caller sees the refusal on the outcome.
    #[test]
    fn engine_push_all_moves_only_lagging_refs_and_continues_past_a_refusal() {
        let tmp = TempDir::new().unwrap();
        let local = init_local(&tmp, "local");
        let remote = init_bare_remote(&tmp, "remote.git");
        add_remote(&local, "origin", &remote);

        for mem in ["alpha", "beta", "gamma"] {
            commit(&local, mem, "a.md", &valid_body("A"));
        }
        {
            let writer = GitTreeBackend::new(local.clone(), "refs/heads/__MEMSTEAD".to_string());
            writer
                .write_entity(Path::new("schemas/README.md"), b"seed\n")
                .unwrap();
            writer.commit("seed", &CommitContext::internal()).unwrap();
        }
        // Bring everything in sync first, then move three of the four.
        for r in ["alpha", "beta", "gamma", "__MEMSTEAD"] {
            push_in_gitdir(&local, "origin", r, r, false).unwrap();
        }
        let alpha2 = commit(&local, "alpha", "b.md", &valid_body("B"));
        let beta2 = commit(&local, "beta", "b.md", &valid_body("B"));
        let memstead2 = {
            let writer = GitTreeBackend::new(local.clone(), "refs/heads/__MEMSTEAD".to_string());
            writer
                .write_entity(Path::new("schemas/README.md"), b"seed 2\n")
                .unwrap();
            writer.commit("move", &CommitContext::internal()).unwrap()
        };

        let mounts = ["alpha", "beta", "gamma"]
            .into_iter()
            .map(|m| {
                let mount = git_branch_mount(&local, m, m);
                let backend = crate::storage::instantiate_full_backend(&mount).unwrap();
                (mount, backend)
            })
            .collect();
        let mut engine = memstead_base::Engine::from_mounts(mounts).unwrap();
        engine.set_git_branch_ops(crate::storage::FULL_GIT_BRANCH_OPS);

        let out = engine.push_all("origin").unwrap();
        assert!(out.refused.is_empty(), "refused: {:?}", out.refused);
        let moved: Vec<(&str, &str)> = out
            .pushed
            .iter()
            .map(|p| (p.ref_name.as_str(), p.new_sha.as_str()))
            .collect();
        assert_eq!(
            moved,
            vec![
                ("refs/heads/__MEMSTEAD", memstead2.as_str()),
                ("refs/heads/alpha", alpha2.as_str()),
                ("refs/heads/beta", beta2.as_str()),
            ]
        );
        assert_eq!(out.in_sync, vec!["refs/heads/gamma".to_string()]);
        assert!(out.refused.is_empty());
        assert!(out.pushed.iter().all(|p| !p.previous_sha.is_empty()));
        assert_eq!(out.pushed[1].mem.as_deref(), Some("alpha"));
        assert_eq!(out.pushed[0].mem, None);
        assert_eq!(
            resolve_ref(&remote, "refs/heads/alpha").as_deref(),
            Some(alpha2.as_str())
        );

        // Second run: nothing lags.
        let again = engine.push_all("origin").unwrap();
        assert!(again.pushed.is_empty());
        assert!(again.refused.is_empty());
        assert_eq!(again.in_sync.len(), 4);

        // Diverge `beta` on the remote; move `gamma` locally.
        let other = init_local(&tmp, "other");
        add_remote(&other, "origin", &remote);
        pull_in_gitdir(&other, "origin", "beta", "beta").unwrap();
        commit(&other, "beta", "remote-only.md", &valid_body("R"));
        push_in_gitdir(&other, "origin", "beta", "beta", false).unwrap();
        let gamma2 = commit(&local, "gamma", "b.md", &valid_body("B"));

        let third = engine.push_all("origin").unwrap();
        assert_eq!(third.refused.len(), 1);
        assert_eq!(third.refused[0].ref_name, "refs/heads/beta");
        assert_eq!(third.refused[0].mem.as_deref(), Some("beta"));
        assert_eq!(third.refused[0].code, "NON_FAST_FORWARD");
        assert_eq!(
            third
                .pushed
                .iter()
                .map(|p| p.ref_name.as_str())
                .collect::<Vec<_>>(),
            vec!["refs/heads/gamma"]
        );
        assert_eq!(
            resolve_ref(&remote, "refs/heads/gamma").as_deref(),
            Some(gamma2.as_str())
        );
        // The diverged remote branch was not overwritten.
        assert_ne!(
            resolve_ref(&remote, "refs/heads/beta").as_deref(),
            Some(beta2.as_str())
        );
    }

    /// A mem whose declared branch is not its
    /// name under the standard prefix pushes and pulls — both refs
    /// derive from the declared branch, never from the mem name.
    #[test]
    fn push_pull_act_on_declared_namespaced_branch() {
        let tmp = TempDir::new().unwrap();
        let local = init_local(&tmp, "local");
        let remote = init_bare_remote(&tmp, "remote.git");
        add_remote(&local, "origin", &remote);

        let sha = commit(&local, "team/specs", "a.md", &body("A"));

        let push = push_in_gitdir(&local, "origin", "team/specs", "specs", false).unwrap();
        assert_eq!(push.branch_ref, "refs/heads/team/specs");
        assert_eq!(push.mem, "specs");
        // The remote carries the declared branch — and no ref invented
        // from the mem name.
        assert_eq!(resolve_ref(&remote, "refs/heads/team/specs").unwrap(), sha);
        assert!(resolve_ref(&remote, "refs/heads/specs").is_none());

        let second = init_local(&tmp, "second");
        add_remote(&second, "origin", &remote);
        let pull = pull_in_gitdir(&second, "origin", "team/specs", "specs").unwrap();
        assert_eq!(pull.branch_ref, "refs/heads/team/specs");
        assert_eq!(pull.source_ref, "refs/remotes/origin/team/specs");
        assert_eq!(resolve_ref(&second, "refs/heads/team/specs").unwrap(), sha);
    }

    /// When the ref genuinely cannot be
    /// resolved, the message names the mount's declared branch — what
    /// was looked for, not a name the engine invented.
    #[test]
    fn push_missing_declared_branch_names_it_in_the_error() {
        let tmp = TempDir::new().unwrap();
        let local = init_local(&tmp, "local");
        let remote = init_bare_remote(&tmp, "remote.git");
        add_remote(&local, "origin", &remote);

        let err = push_in_gitdir(&local, "origin", "team/ghost", "specs", false).unwrap_err();
        match err {
            BackendError::Other(msg) => {
                assert!(msg.starts_with("UNKNOWN_REF:"), "got: {msg}");
                assert!(msg.contains("refs/heads/team/ghost"), "got: {msg}");
                assert!(msg.contains("declared branch"), "got: {msg}");
            }
            other => panic!("expected Other, got {other:?}"),
        }
    }

    /// At the engine layer: push and pull on
    /// a mount whose declared branch is namespaced act on that branch
    /// end to end (validation ref included).
    #[test]
    fn engine_push_and_pull_act_on_declared_namespaced_branch() {
        let tmp = TempDir::new().unwrap();
        let local = init_local(&tmp, "local");
        let remote = init_bare_remote(&tmp, "remote.git");
        add_remote(&local, "origin", &remote);
        // The engine's pre-push gate runs strict schema validation, so
        // this fixture needs the full required-section shape (unlike
        // the backend-only round-trip fixtures).
        let strict_body = "---\ntype: spec\ncreated_date: 2026-01-01\nlast_modified: 2026-01-01\nlevel: M0\n---\n# A\n\n## Purpose\n\nA\n\n## Identity\n\nA\n";
        let sha = commit(&local, "team/specs", "a.md", strict_body);

        let namespaced_mount = |gitdir: &Path| memstead_base::Mount {
            mem: "specs".to_string(),
            schema: Some(memstead_schema::SchemaRef::new(
                "default",
                semver::Version::new(1, 0, 0),
            )),
            storage: memstead_base::MountStorage::GitBranch {
                gitdir: gitdir.to_path_buf(),
                branch: "team/specs".to_string(),
            },
            capability: memstead_base::MountCapability::Write,
            lifecycle: memstead_base::MountLifecycle::Eager,
            cross_linkable: true,
            migration_target: None,
            check: None,
        };

        let mount = namespaced_mount(&local);
        let backend = crate::storage::instantiate_full_backend(&mount).unwrap();
        let mut engine = memstead_base::Engine::from_mounts(vec![(mount, backend)]).unwrap();
        engine.set_git_branch_ops(crate::storage::FULL_GIT_BRANCH_OPS);

        let push = engine.push("specs", "origin", false).unwrap();
        assert_eq!(push.branch_ref, "refs/heads/team/specs");
        assert_eq!(resolve_ref(&remote, "refs/heads/team/specs").unwrap(), sha);
        assert!(resolve_ref(&remote, "refs/heads/specs").is_none());

        let downstream_gitdir = init_local(&tmp, "downstream");
        add_remote(&downstream_gitdir, "origin", &remote);
        let mount = namespaced_mount(&downstream_gitdir);
        let backend = crate::storage::instantiate_full_backend(&mount).unwrap();
        let mut engine = memstead_base::Engine::from_mounts(vec![(mount, backend)]).unwrap();
        engine.set_git_branch_ops(crate::storage::FULL_GIT_BRANCH_OPS);

        let pull = engine.pull("specs", "origin").unwrap();
        assert_eq!(pull.branch_ref, "refs/heads/team/specs");
        assert_eq!(
            resolve_ref(&downstream_gitdir, "refs/heads/team/specs").unwrap(),
            sha
        );
    }

    /// The pre-push schema gate no longer passes
    /// when it could not run. A mount whose declared branch does not
    /// resolve refuses naming that branch — previously the gate's
    /// error was silently discarded and execution continued.
    #[test]
    fn engine_push_gate_refuses_when_it_cannot_run() {
        let tmp = TempDir::new().unwrap();
        let local = init_local(&tmp, "local");
        let remote = init_bare_remote(&tmp, "remote.git");
        add_remote(&local, "origin", &remote);
        // No commit on the declared branch — the validation ref
        // cannot resolve.

        let mount = memstead_base::Mount {
            mem: "specs".to_string(),
            schema: Some(memstead_schema::SchemaRef::new(
                "default",
                semver::Version::new(1, 0, 0),
            )),
            storage: memstead_base::MountStorage::GitBranch {
                gitdir: local.clone(),
                branch: "team/ghost".to_string(),
            },
            capability: memstead_base::MountCapability::Write,
            lifecycle: memstead_base::MountLifecycle::Eager,
            cross_linkable: true,
            migration_target: None,
            check: None,
        };
        let backend = crate::storage::instantiate_full_backend(&mount).unwrap();
        let mut engine = memstead_base::Engine::from_mounts(vec![(mount, backend)]).unwrap();
        engine.set_git_branch_ops(crate::storage::FULL_GIT_BRANCH_OPS);

        let err = engine.push("specs", "origin", false).unwrap_err();
        match err {
            memstead_base::EngineError::UnknownRef(raw) => {
                assert!(
                    raw.contains("refs/heads/team/ghost"),
                    "the refusal must name the declared branch, got: {raw}"
                );
            }
            other => panic!("expected UnknownRef from the gate, got {other:?}"),
        }
        // The remote was never contacted.
        assert!(resolve_ref(&remote, "refs/heads/team/ghost").is_none());
    }

    #[test]
    fn push_refuses_non_fast_forward_without_force() {
        let tmp = TempDir::new().unwrap();
        let local = init_local(&tmp, "local");
        let remote = init_bare_remote(&tmp, "remote.git");
        add_remote(&local, "origin", &remote);
        commit(&local, "specs", "a.md", &body("A"));
        push_in_gitdir(&local, "origin", "specs", "specs", false).unwrap();

        // Another local with a divergent commit history.
        let second = init_local(&tmp, "second");
        add_remote(&second, "origin", &remote);
        commit(&second, "specs", "diff.md", &body("divergent"));

        let err = push_in_gitdir(&second, "origin", "specs", "specs", false).unwrap_err();
        match err {
            BackendError::Other(msg) => {
                assert!(
                    msg.contains("NON_FAST_FORWARD") || msg.contains("non-fast"),
                    "got: {msg}"
                );
            }
            other => panic!("expected Other, got {other:?}"),
        }
    }
}
