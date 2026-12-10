//! Drift detection and per-mem change synthesis.
//!
//! `reload_if_stale` probes each candidate mount's `current_head()`
//! cursor on every operation (no throttle), reloads mems whose
//! on-disk state has advanced past the engine's cached head, and
//! surfaces `MemReloaded` warnings for handlers that need to
//! re-derive conclusions from a now-reloaded snapshot. `changes_since`
//! produces
//! the per-entity diff between a stored cursor and the backend's
//! current state — folder mounts synthesise from the changelog, the
//! git-branch hook walks the tree with rename detection, archive
//! mounts return empty.

use crate::backend::BackendError;
use crate::workspace::MountStorage;

use super::mutation::lookup_title_and_type;
use super::{Engine, EngineError};

/// What [`Engine::fast_forward_ref`] did with one local ref.
enum FastForward {
    /// The remote-tracking ref does not exist.
    NotOnRemote,
    /// Local and remote already point at the same commit.
    InSync,
    /// The local ref moved (or was created, `previous` empty).
    Moved { previous: String, new: String },
    /// The local ref already contains the remote's commit and more
    /// (unpushed local work); it was left alone.
    LocalAhead,
    /// Local and remote each have commits the other lacks; not moved.
    Diverged,
}

/// What [`Engine::follow_moved_pin`] found for one mounted mem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::engine) enum PinFollow {
    /// The pin in the mem's configuration is the one this engine serves
    /// the mem under, or the backend has no configuration cursor:
    /// nothing was touched.
    Unmoved,
    /// The configuration's cursor or the configuration itself could not
    /// be read. That says nothing about the pin, and "nothing" must not
    /// read as "not moved": the caller treats the mem's view as unsure,
    /// as after a failed head probe, until a reload has asked again.
    Unsure,
    /// The pin moved and resolves: the new schema is bound, and the
    /// mem's entities are still the ones parsed under the old one. The
    /// caller reloads the mem.
    Rebound,
    /// The pin moved to a schema this engine cannot resolve: the mem is
    /// out of service, quarantined with the reason a boot gives.
    OutOfService,
}

impl Engine {
    /// Reload-before-operation: before any read or write executes,
    /// check the mem ref; if it advanced past the engine's cached
    /// `last_known_head`, reload the affected mem(s) and return one
    /// [`WarningHint::MemReloaded`] per reload so the caller can
    /// surface the drift to the agent (the response *itself* already
    /// carries fresh content — the warning explains why state
    /// shifted).
    ///
    /// The ref check runs on **every** call — there is no throttle
    /// window. A per-operation `current_head()` read is microseconds,
    /// effectively free at LLM latencies, and a throttle that let an
    /// operation execute against an already-moved ref would reintroduce
    /// the exact silent-staleness this guards against. This is the
    /// correctness floor: no operation acts on a projection that is
    /// behind git truth.
    ///
    /// `mem = Some(name)` scopes the probe to one mount; `None`
    /// scans every mount. Read handlers that target a known mem
    /// (`memstead_entity` derives the mem from the id;
    /// `memstead_changes_since` takes it as a param) and every mutation
    /// (which knows its target mem) pass a name; tools that scan
    /// multi-mem (`memstead_search` without a mem filter,
    /// `memstead_overview`, `memstead_health`) pass `None`.
    ///
    /// Behaviour matrix per mount:
    /// - cached `Some(old)` + on-disk `Some(new)`, `old != new` →
    ///   reload the mem, emit `MemReloaded`, refresh the cached
    ///   head to `new`.
    /// - cached `None` + on-disk `Some(new)` → reload the mem and
    ///   emit `MemReloaded`: a head appeared where none was seen (a
    ///   branch that arrived, a folder ledger written by another
    ///   process), so the view is behind it.
    /// - cached / on-disk match, or on-disk `None` (a backend without a
    ///   head) → no-op.
    /// - `current_head` errors, or the mem's last reload failed or was
    ///   incomplete → reload the mem whatever the head says; until a
    ///   reload succeeds the mem takes no write.
    /// - the schema pin in the mem's configuration moved (another
    ///   workspace switched it where the mem lives; the head does not
    ///   move with it) → bind the new schema and reload the mem under
    ///   it, or take the mem out of service when the new pin does not
    ///   resolve ([`Self::follow_moved_pin`]). No warning of its own:
    ///   the replies name the pin.
    ///
    /// Reload errors are warn-logged and the affected mem is
    /// skipped — the caller's response is still served from the (now
    /// stale) in-memory snapshot rather than failing the entire
    /// request. The next operation retries.
    ///
    /// Cache invalidation rides on `reload_one_mem` — community
    /// and search-index memos drop when any mem reloads.
    pub fn reload_if_stale(&mut self, mem: Option<&str>) -> Vec<crate::ops::WarningHint> {
        let mut warnings = self.roster_warnings();
        warnings.extend(self.reload_if_stale_content_only(mem));
        warnings
    }

    /// Bring the mems `id`'s outgoing edges point into up to date, the
    /// entity's own mem excepted (the caller reloaded that one). A read
    /// of one entity says things about its targets in other mems (that
    /// one is buried, that one is a stub), and those are facts of the
    /// target's mem: served from a view taken before a sibling process
    /// buried the target, the read would show the edge as if nothing had
    /// happened. Costs one head probe per mem the entity cites into,
    /// and the first read of such an entity loads a cited mem that was
    /// still deferred: the mark cannot be served without it.
    pub fn reload_cited_mems_if_stale(
        &mut self,
        id: &crate::entity::EntityId,
    ) -> Vec<crate::ops::WarningHint> {
        let mut mems: Vec<String> = self
            .store
            .get(id)
            .map(|entity| {
                entity
                    .relationships
                    .iter()
                    .map(|r| r.target.mem().to_string())
                    .filter(|mem| mem != id.mem())
                    .collect()
            })
            .unwrap_or_default();
        mems.sort();
        mems.dedup();
        let mut warnings = Vec::new();
        for mem in mems {
            if self.mounts.iter().any(|m| m.mount.mem == mem) {
                warnings.extend(self.reload_if_stale_content_only(Some(&mem)));
            }
        }
        warnings
    }

    /// The membership half of [`Self::reload_if_stale`]: the roster is
    /// probed before content, because a mem that left must not be loaded
    /// or served and a mem that arrived must be there for the operation
    /// that follows (roster.rs). Also run on its own by a verb that
    /// locks every writable mount, before it computes that lock set.
    pub(in crate::engine) fn roster_warnings(&mut self) -> Vec<crate::ops::WarningHint> {
        let mut warnings = Vec::new();
        match self.reconcile_roster() {
            Ok(Some(change)) if !change.is_empty() => {
                warnings.push(crate::ops::WarningHint::MemRosterChanged {
                    added: change.added,
                    removed: change.removed,
                    quarantined: change.quarantined,
                    failures: change
                        .failures
                        .iter()
                        .map(|f| format!("{}: {}", f.item, f.error))
                        .collect(),
                });
            }
            Ok(_) => {}
            Err(e) => {
                warnings.push(crate::ops::WarningHint::MemRosterChanged {
                    added: Vec::new(),
                    removed: Vec::new(),
                    quarantined: Vec::new(),
                    failures: vec![e.to_string()],
                });
            }
        }
        self.pending_roster_warnings
            .extend(warnings.iter().cloned());
        warnings
    }

    /// The roster-change reports produced since the last take, each once:
    /// what a surface adds to a response whose own path did not carry it.
    pub fn take_roster_notices(&mut self) -> Vec<crate::ops::WarningHint> {
        std::mem::take(&mut self.pending_roster_warnings)
    }

    /// The content half of [`Self::reload_if_stale`] alone — the branch-tip
    /// probe without the roster probe. Exposed for the cost comparison the
    /// roster probe is held to; every operation goes through the full form.
    pub fn reload_if_stale_content_only(
        &mut self,
        mem: Option<&str>,
    ) -> Vec<crate::ops::WarningHint> {
        let mut warnings = Vec::new();
        // A single-caller surface has been there since boot: it is known
        // with the heads as they stand before this reload, so what the
        // reload brings in is news to it.
        self.know_default_caller();
        // Phase 0 — the lazy-mount first-read trigger. Every operation
        // funnels through this check, so a deferred mem the operation's
        // scope touches loads here, before the staleness probes — a
        // scoped operation loads exactly its mem, a workspace-scoped one
        // loads every deferred mem so no answer is computed over a
        // partial store. Operations scoped to eager mems never load a
        // lazy sibling as a side effect.
        self.ensure_mems_loaded(mem);

        // Phase 1 — pick candidate mem names that match the filter.
        // Cloned so the immutable borrow doesn't survive into the
        // mutation phase.
        let candidates: Vec<String> = self
            .mounts
            .iter()
            .filter(|m| mem.is_none_or(|v| m.mount.mem == v))
            .map(|m| m.mount.mem.clone())
            .collect();

        if candidates.is_empty() {
            return warnings;
        }

        // Before anything reads a backend: drop what a failed mutation
        // left staged on it when its discard failed. While that cannot
        // be done the mem's view takes no write, and no reload reads
        // the backend (it would read the staged bytes as content).
        for name in &candidates {
            if let Err(e) = self.discard_strays(name)
                && let Some(state) = self.mounts.iter_mut().find(|m| &m.mount.mem == name)
            {
                state.reload_failure = Some(crate::engine::ViewFailure {
                    cause: crate::engine::StaleCause::DiscardFailed,
                    detail: e.to_string(),
                });
            }
        }

        // The pin before the heads: a mem's schema decides how what the
        // head names is parsed. A mem whose pin moved to a schema that
        // does not resolve leaves the mounts here and is no candidate
        // below; one that was bound again is reloaded in phase 3 whether
        // its head moved or not.
        let mut rebound: Vec<String> = Vec::new();
        for name in &candidates {
            match self.follow_moved_pin(name) {
                PinFollow::Rebound => rebound.push(name.clone()),
                // Like a failed head probe: the reload below asks again,
                // and no write lands on the mem until one went through.
                PinFollow::Unsure => {
                    if let Some(state) = self.mounts.iter_mut().find(|m| &m.mount.mem == name) {
                        state.reload_failure = Some(crate::engine::ViewFailure::drift(
                            "the mem's configuration could not be read, so its schema pin is \
                             not known to stand",
                        ));
                    }
                }
                PinFollow::Unmoved | PinFollow::OutOfService => {}
            }
        }

        // Phase 2 — probe every candidate's current head via the
        // backend. A probe error surfaces no warning; it marks the
        // mem's view as unsure, which a reload below settles.
        let mut probe_failures: Vec<(String, String)> = Vec::new();
        let probes: Vec<(String, Option<String>, Option<String>, bool)> = candidates
            .iter()
            .filter_map(|name| {
                let m = self.mounts.iter().find(|m| &m.mount.mem == name)?;
                // A probe that fails says nothing about drift, and
                // "nothing" must not read as "none": a write that
                // followed would be computed from a view a sibling may
                // have moved past. The mem is marked like one whose
                // reload failed, and reloaded below regardless of what
                // the head says.
                let new_head = match m.backend.current_head() {
                    Ok(head) => head,
                    Err(e) => {
                        probe_failures.push((name.clone(), e.to_string()));
                        None
                    }
                };
                let cached = m.last_known_head.clone();
                let unsure = m.reload_failure.is_some()
                    || probe_failures.last().is_some_and(|(n, _)| n == name);
                Some((name.clone(), cached, new_head, unsure))
            })
            .collect();
        for (name, error) in probe_failures {
            if let Some(state) = self.mounts.iter_mut().find(|m| m.mount.mem == name) {
                state.reload_failure = Some(crate::engine::ViewFailure::drift(format!(
                    "the drift probe failed: {error}"
                )));
            }
        }

        // Phase 3 — act on each probe. The drift case is the only
        // one that calls `reload_one_mem`; every other arm just
        // (for first-observation) captures the baseline head silently.
        for (name, cached, new_head, view_incomplete) in probes {
            match (cached, new_head.clone()) {
                (Some(old), Some(new)) if old != new => {
                    match self.reload_one_mem(&name) {
                        Ok(report) => {
                            let new = self.head_after_reload(&name, new);
                            warnings.push(crate::ops::WarningHint::MemReloaded {
                                mem: name.clone(),
                                old_head: old.clone(),
                                new_head: new.clone(),
                                entities_loaded: report.added.len() + report.changed.len(),
                            });
                            if let Some(state) =
                                self.mounts.iter_mut().find(|m| m.mount.mem == name)
                            {
                                state.last_known_head = Some(new.clone());
                            }
                            // The structured notice is built once the
                            // reload is through, per caller
                            // (`note_changes_for_caller`): the delta from
                            // the head that caller last saw, which for a
                            // single-caller surface is `old → new`.
                            // Emit the same change on the mem-change
                            // event channel: subscribers (SSE forwarders
                            // foremost) previously saw only this engine's
                            // own writes — a sibling process's commit,
                            // detected here as drift, is every bit as
                            // much a change. `n_commits: 1` per the
                            // watcher precedent (events batch by
                            // detection, not by commit archaeology).
                            self.emit_mem_changed(&crate::engine::events::MemChangedEvent {
                                mem: name.clone(),
                                head: new.clone(),
                                previous: old.clone(),
                                n_commits: 1,
                            });
                        }
                        Err(e) => {
                            self.note_reload_failure(&name, &e);
                            tracing::warn!(
                                mem = %name,
                                error = %e,
                                "drift-detected reload_one_mem failed; serving \
                                 stale snapshot — will retry on the next operation"
                            );
                        }
                    }
                }
                // A head that appears where none was cached is a change
                // too: the branch was born, fetched or pushed into place
                // since the engine last looked (a mount whose branch was
                // missing at boot, an unborn mem that took its first
                // commit). Adopting the head silently left the store at
                // the empty load and the boot-time `MOUNT_UNBACKED`
                // probe standing over entities the branch now holds.
                (None, Some(new)) => match self.reload_one_mem(&name) {
                    Ok(report) => {
                        let new = self.head_after_reload(&name, new);
                        warnings.push(crate::ops::WarningHint::MemReloaded {
                            mem: name.clone(),
                            old_head: String::new(),
                            new_head: new.clone(),
                            entities_loaded: report.added.len() + report.changed.len(),
                        });
                        if let Some(state) = self.mounts.iter_mut().find(|m| m.mount.mem == name) {
                            state.last_known_head = Some(new.clone());
                        }
                        // The notice for a head that appeared where
                        // none was is built per caller once the reload is
                        // through (`note_changes_for_caller`).
                        self.appeared_heads
                            .insert(name.clone(), report.added.clone());
                        self.emit_mem_changed(&crate::engine::events::MemChangedEvent {
                            mem: name.clone(),
                            head: new.clone(),
                            previous: String::new(),
                            n_commits: 1,
                        });
                    }
                    Err(e) => {
                        self.note_reload_failure(&name, &e);
                        tracing::warn!(
                            mem = %name,
                            error = %e,
                            "reload of a mem whose branch appeared failed; serving the \
                             empty snapshot — will retry on the next operation"
                        );
                    }
                },
                // A head that was there and is gone: the mem's storage
                // was moved or removed under this engine (a mem rename
                // by another process moves the branch away). The view
                // is of storage that no longer exists under this name,
                // and a write would recreate it beside the mem that
                // moved. The view takes no write; the roster reconcile
                // of a workspace engine unmounts the mem, and a reload
                // settles an engine that has no roster.
                (Some(old), None) if !view_incomplete => {
                    // Only storage that says it is gone: a backend with
                    // no head to report (an in-memory mem) is as
                    // present as ever.
                    if let Some(state) = self.mounts.iter_mut().find(|m| m.mount.mem == name)
                        && matches!(state.backend.storage_present(), Ok(false))
                    {
                        state.reload_failure = Some(crate::engine::ViewFailure::drift(format!(
                            "the mem's storage is gone: its head was {old} and it has none now"
                        )));
                    }
                }
                // No drift, and the view in place is known to be
                // incomplete or behind (its last load could not read
                // everything): try again, so the mem takes writes again
                // once storage delivers. The same for a mem whose schema
                // was just bound again: its entities are still the ones
                // parsed under the schema it had.
                _ if view_incomplete || rebound.contains(&name) => {
                    if let Err(e) = self.reload_one_mem(&name) {
                        self.note_reload_failure(&name, &e);
                    }
                }
                _ => {}
            }
        }

        // A commit that a load completed is reported by an operation,
        // whatever became of that load after it. It waits while its
        // mem's view is still behind (the operation at hand will be
        // refused or serve the stale view), and it keeps a standing copy
        // among the load warnings.
        let (ready, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.completed_commits)
            .into_iter()
            .partition(|w| {
                !self.mounts.iter().any(|m| {
                    m.reload_failure.is_some() && w.source_mem() == Some(m.mount.mem.as_str())
                })
            });
        self.completed_commits = waiting;
        for warning in ready {
            let text = warning.to_string();
            if !self.load_warnings.iter().any(|w| w.to_string() == text) {
                self.load_warnings.push(warning.clone());
            }
            warnings.push(warning);
        }
        // The reload is through and nothing of this operation is written
        // yet: tell the caller what moved since it last looked.
        let told = self.note_changes_for_caller();
        if self.callers.catching_up {
            // A reload on behalf of a notice in the making: the step
            // that asked for it reads what this reload recorded.
            return warnings;
        }
        if self.current_caller_is_default() {
            // The default caller. Where it is the single caller of a
            // surface, a mem this call reloaded has its warning already
            // and that warning runs between the very heads its notice
            // names: it stays as it is. Where the default caller shares
            // the engine and was behind it, its notice runs from an
            // older head than the reload's warning: the warning built
            // from the notice takes its place. A mem that moved without
            // a reload in this call gets its warning here.
            for told in told {
                let crate::ops::WarningHint::MemReloaded {
                    mem: told_mem,
                    old_head: told_from,
                    new_head: told_to,
                    ..
                } = &told
                else {
                    continue;
                };
                let same_delta = warnings.iter().any(|w| {
                    matches!(
                        w,
                        crate::ops::WarningHint::MemReloaded { mem, old_head, new_head, .. }
                            if mem == told_mem && old_head == told_from && new_head == told_to
                    )
                });
                if same_delta {
                    continue;
                }
                let told_mem = told_mem.clone();
                warnings.retain(|w| {
                    !matches!(
                        w,
                        crate::ops::WarningHint::MemReloaded { mem, .. } if *mem == told_mem
                    )
                });
                warnings.push(told);
            }
        } else {
            // A named caller: the warning is the text form of its
            // notice and nothing else. What this call's reload moved in
            // the engine may be more or less than what is news to this
            // caller (it may have been behind the engine already, or
            // have come after the change), so the warnings of the
            // reload give way to the ones built from its notices, which
            // run from the head it last saw.
            warnings.retain(|w| !matches!(w, crate::ops::WarningHint::MemReloaded { .. }));
            warnings.extend(told);
        }
        self.appeared_heads.clear();
        warnings
    }

    /// Follow a schema pin that moved where the mem lives.
    ///
    /// A pin is written into the mem's configuration, which lives with
    /// the mem: on the schema-and-config ref of its git directory, or in
    /// the folder's `.memstead/config.json`. Another workspace that
    /// mounts the same mem moves it there without touching this
    /// workspace's roster and without moving the mem's head, so neither
    /// probe of [`Self::reload_if_stale`] sees it. This is the third
    /// probe, run with the other two before every operation and again
    /// under a write's locks, and by every reload of the mem.
    ///
    /// Cheap when nothing moved: the backend's configuration cursor
    /// ([`crate::backend::MemBackend::config_head`]) is compared with
    /// the one this engine last saw, and the configuration is read only
    /// when they differ. Only a moved pin acts: a configuration whose
    /// pin is the one the mem is served under (its version, title, sync
    /// state or stamp changed, a schema was installed beside it, another
    /// mem of the same git directory was configured) advances the cursor
    /// and touches nothing else.
    ///
    /// The pin is resolved in a boot's order: this workspace's own
    /// migration target first (a migration it started is not overridden),
    /// then the configuration's pin, then the roster row's. The schema
    /// sources are read again first, so a schema the new pin names is
    /// taken from where it is installed (from another git directory's
    /// registry a workspace holds only what its mounts pin, and this pin
    /// is new). The roster row is left as it is: its pin is this
    /// workspace's own statement and stays a cross-check.
    ///
    /// A pin that does not resolve takes the mem out of service, under
    /// the reason a boot gives: its writes would otherwise keep being
    /// validated against a schema the mem no longer has. A reload brings
    /// it back once the schema resolves.
    pub(in crate::engine) fn follow_moved_pin(&mut self, mem: &str) -> PinFollow {
        let Some(idx) = self.mounts.iter().position(|m| m.mount.mem == mem) else {
            return PinFollow::Unmoved;
        };
        let state = &self.mounts[idx];
        let head = match state.backend.config_head() {
            Ok(Some(head)) => head,
            // No cursor: nobody else changes this configuration.
            Ok(None) => return PinFollow::Unmoved,
            Err(_) => return PinFollow::Unsure,
        };
        if state.last_known_config_head.as_deref() == Some(head.as_str()) {
            return PinFollow::Unmoved;
        }
        // The configuration may have changed: read it, as a boot reads
        // it (one that is absent or does not parse states no pin). A
        // read that fails leaves the cursor where it was.
        let config = match state.backend.read_mem_config() {
            Ok(bytes) => bytes.and_then(|bytes| {
                let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
                memstead_schema::config::parse_mem_config(&value).ok()
            }),
            Err(_) => return PinFollow::Unsure,
        };
        let config_pin = config.as_ref().and_then(|c| c.schema.clone());
        let cached_pin = state.mem_config.as_ref().and_then(|c| c.schema.clone());
        let wanted = state
            .mount
            .migration_target
            .clone()
            .or_else(|| config_pin.clone())
            .or_else(|| state.mount.schema.clone());
        let served_under_wanted = match (&wanted, self.schemas.get(mem)) {
            (Some(pin), Some(bound)) => {
                let (name, version) = bound.id();
                name == pin.name && version == pin.version
            }
            _ => false,
        };
        let mount = state.mount.clone();
        self.mounts[idx].last_known_config_head = Some(head);
        if served_under_wanted {
            // The schema writes are validated against stands. Where the
            // settled pin moved all the same (under a migration this
            // workspace started), the replies name the new one.
            if config_pin != cached_pin {
                self.mounts[idx].mem_config = config;
            }
            return PinFollow::Unmoved;
        }

        let mut refresh = crate::ops::FullRefreshReport::default();
        self.refresh_schema_sources(&mut refresh);
        let resolved = match &wanted {
            Some(pin) => {
                let catalogue: Vec<std::sync::Arc<memstead_schema::Schema>> = self
                    .workspace_schemas
                    .iter()
                    .cloned()
                    .chain(crate::engine::boot::embedded_archive_schemas(&mount))
                    .chain(self.builtin_schemas.iter().cloned())
                    .collect();
                crate::engine::SchemaResolver::new(&catalogue)
                    .resolve(pin)
                    .map_err(|sources| self.unresolved_pin(Some(mem), pin, sources))
            }
            None => Err(EngineError::MemConfigIncomplete {
                mem: mem.to_string(),
                missing_fields: vec!["schema".to_string()],
            }),
        };
        match resolved {
            Ok(schema) => {
                self.mounts[idx].mem_config = config;
                self.schemas_insert(mem.to_string(), schema);
                PinFollow::Rebound
            }
            Err(reason) => {
                match self.unmount_mem(mem) {
                    Ok(()) => {
                        // Out of service, not off the roster: an
                        // operation naming it answers with the reason.
                        self.recently_unmounted.remove(mem);
                        self.quarantine_mount(mount, reason.code(), reason.to_string());
                    }
                    // The mem could not be taken down: its view takes no
                    // write, and the pin is asked for again next time.
                    Err(e) => {
                        if let Some(state) = self.mounts.iter_mut().find(|m| m.mount.mem == mem) {
                            state.last_known_config_head = None;
                            state.reload_failure = Some(crate::engine::ViewFailure::drift(
                                format!("{reason} (and the mem could not be unmounted: {e})"),
                            ));
                        }
                    }
                }
                PinFollow::OutOfService
            }
        }
    }

    /// Remember that the drift reload of `mem` failed: its view is
    /// behind storage until a reload succeeds, and no write may land on
    /// it meanwhile ([`Self::commit_staged`]).
    /// After this engine moved a mem's branch (a pull, a reset): serve the
    /// tree the branch now names. The head cursor moves only with a
    /// reload that went through; a failed one marks the view stale, so
    /// the next operation reloads again and no write lands from the old
    /// view in the meantime.
    fn adopt_moved_head(
        &mut self,
        mount_idx: usize,
        mem: &str,
        new_head: &str,
    ) -> Result<(), EngineError> {
        match self.reload_one_mem(mem) {
            Ok(_) => {
                if let Some(state) = self.mounts.get_mut(mount_idx) {
                    let before = state
                        .last_known_head
                        .replace(new_head.to_string())
                        .unwrap_or_default();
                    // The caller moved the branch itself (a pull, a
                    // reset): it has seen where it now points.
                    self.caller_saw_own_write(mem, &before, new_head);
                }
                Ok(())
            }
            Err(e) => {
                self.note_reload_failure(mem, &e);
                Err(e)
            }
        }
    }

    pub(in crate::engine) fn note_reload_failure(&mut self, mem: &str, error: &EngineError) {
        if let Some(state) = self.mounts.iter_mut().find(|m| m.mount.mem == mem) {
            state.reload_failure = Some(crate::engine::ViewFailure::drift(error.to_string()));
        }
    }

    /// The head to record after a reload of `mem`. A load can move the
    /// head itself: it completes a commit that was cut off, and the
    /// cursor probed before the reload named the unfinished commit.
    /// Recording that stale cursor would make the next operation see
    /// drift again and reload a second time.
    fn head_after_reload(&self, mem: &str, probed: String) -> String {
        self.mounts
            .iter()
            .find(|m| m.mount.mem == mem)
            .and_then(|m| m.backend.current_head().ok().flatten())
            .unwrap_or(probed)
    }

    /// Mark `mount_idx`'s on-disk head as advanced by *this* engine's
    /// own write so the next `reload_if_stale` doesn't surface
    /// `MEM_RELOADED` for the commit we just produced. Mutation
    /// paths call this immediately after `backend.commit` returns —
    /// the cached `last_known_head` jumps straight to the new SHA
    /// without going through a reload. Because every mutation runs
    /// `reload_if_stale` for its target mem *before* committing,
    /// the cached `last_known_head` is current at commit time, so
    /// this advance is over a verified parent — it can never jump
    /// the cache past an unobserved sibling commit. Cross-session and
    /// out-of-band advances (sibling engine, manual `git pull`) that
    /// land before the next operation still mismatch the cached value
    /// and fire the warning as before.
    ///
    /// Empty SHA is a no-op (no commit landed — e.g. duplicate-add
    /// relate). A folder backend's head is its change-ledger
    /// watermark, recorded here like a branch tip; an archive tracks
    /// no head and leaves `last_known_head` at `None`.
    pub(crate) fn record_self_write(&mut self, mount_idx: usize, write_id: &str) {
        if write_id.is_empty() {
            return;
        }
        // Capture the pre-write head + mem name so the
        // `MemChangedEvent` we emit reflects the transition the
        // current commit produced. We do this before mutating
        // `last_known_head` because that field is the previous SHA
        // from the event's point of view.
        let (mem, previous) = match self.mounts.get(mount_idx) {
            Some(state) => (
                state.mount.mem.clone(),
                state.last_known_head.clone().unwrap_or_default(),
            ),
            None => return,
        };
        // The recorded head must equal what the backend's next
        // `current_head()` probe will report, or every self-write
        // would look like sibling drift on the following operation.
        // For git-branch backends the probe returns exactly the commit
        // SHA just produced; the folder backend's drift cursor is the
        // changelog's last-line timestamp (a different dialect from
        // its synthetic commit id), so probe once and prefer the
        // backend's answer. Probe errors fall back to the commit id —
        // drift detection stays best-effort, never blocking the write.
        let recorded = self
            .mounts
            .get(mount_idx)
            .and_then(|state| state.backend.current_head().ok().flatten())
            .unwrap_or_else(|| write_id.to_string());
        if let Some(state) = self.mounts.get_mut(mount_idx) {
            state.last_known_head = Some(recorded.clone());
        }
        // The write is the current caller's own: it has seen this head.
        self.caller_saw_own_write(&mem, &previous, &recorded);
        // Skip emit when no SHA actually advanced — folder backends
        // (and archive backends) carry `last_known_head: None` and
        // pass `write_id = ""` in some paths; the early-return at
        // the top already catches the explicit empty case, but
        // `previous == write_id` covers idempotent re-writes that
        // pass through the same write path (e.g. a relate that
        // re-applies the same edge). Skipping keeps the event stream
        // a stream of *changes* rather than a stream of *writes*.
        if previous == recorded {
            return;
        }
        let event = crate::engine::events::MemChangedEvent {
            mem,
            // The corrected head, not the raw commit id: consumers feed
            // event heads into `changes_since`, whose folder dialect is
            // the changelog-timestamp cursor `recorded` carries.
            head: recorded,
            previous,
            n_commits: 1,
        };
        self.emit_mem_changed(&event);
    }

    /// Build a [`crate::ops::MemChangedNotice`] describing the
    /// per-entity delta a reload applied to `mem` (from `from_head`
    /// to `to_head`). Derived from [`Self::changes_since`] so it
    /// carries rename detection on git-branch mounts; on any backend
    /// error (e.g. an unresolvable cursor) it falls back to an empty
    /// delta — the heads alone still tell the agent the mem moved.
    ///
    /// Callers pair this with [`Self::reload_if_stale`]: a returned
    /// [`crate::ops::WarningHint::MemReloaded`] carries the
    /// `old_head` / `new_head` to pass here. The delta matches the
    /// transition the reload applied (`changes_since` walks the same
    /// `from_head → current` range).
    pub fn mem_changed_notice(
        &self,
        mem: &str,
        from_head: &str,
        to_head: &str,
    ) -> crate::ops::MemChangedNotice {
        let report = self.changes_since(mem, from_head, None).ok();
        let (changes, notes) = match report {
            Some(r) => (r.changes, r.notes),
            None => (Vec::new(), None),
        };
        self.notice_for(mem, from_head, to_head, changes, notes.as_deref())
    }

    /// Build the notice for a delta of `mem` that starts at `from_head`.
    /// For a delta small enough for the `detailed` tier, each entry
    /// names the newest write to its entity in the range: on a
    /// git-branch mem from the commit notes the change feed returned
    /// (`notes`), on a folder mem from its change ledger. A larger
    /// delta reads neither, and a storage kind without a history of
    /// writes names nobody.
    pub(in crate::engine) fn notice_for(
        &self,
        mem: &str,
        from_head: &str,
        to_head: &str,
        changes: Vec<crate::ops::ChangeEnvelope>,
        notes: Option<&[crate::ops::agent_notes::CommitNote]>,
    ) -> crate::ops::MemChangedNotice {
        let writes = if changes.len() <= crate::ops::changes::NOTICE_DETAILED_MAX {
            match self.find_mount(mem).map(|m| &m.mount.storage) {
                Ok(MountStorage::Folder { path }) => {
                    crate::ops::changes::folder_newest_writes(path, from_head)
                }
                Ok(MountStorage::GitBranch { .. }) => {
                    crate::ops::changes::newest_writes_from_notes(notes.unwrap_or_default())
                }
                _ => std::collections::BTreeMap::new(),
            }
        } else {
            std::collections::BTreeMap::new()
        };
        crate::ops::MemChangedNotice::from_delta_with_writes(
            mem.to_string(),
            from_head.to_string(),
            to_head.to_string(),
            changes,
            &writes,
        )
    }

    /// Per-entity events for `mem` between `since` and the backend's
    /// current state.
    ///
    /// 1. Resolves the mount (returns [`EngineError::UnknownMem`]
    ///    on unknown mem).
    /// 2. Validates `rename_similarity` against
    ///    `[RENAME_SIMILARITY_MIN, RENAME_SIMILARITY_MAX]`. Out-of-range
    ///    values refuse with [`EngineError::InvalidInput`] carrying
    ///    `details.allowed_range` and `details.requested`. `None` falls
    ///    back to [`crate::ops::RENAME_SIMILARITY_DEFAULT`].
    /// 3. Dispatches on the mount's `MountStorage`:
    ///    - Folder mounts synthesize from the JSONL changelog via
    ///      [`crate::ops::folder_changes_since`].
    ///    - Git-branch mounts call the registered
    ///      [`GitBranchOps::changes_since`] hook (real tree-diff with
    ///      rename detection); missing hook = git-branch ops not wired
    ///      and the report comes back empty. The cursor is the empty
    ///      tree or a commit of the mem's own history (its branch tip
    ///      or an ancestor), given as a hash, as the mem's branch or as
    ///      `HEAD`, with `~n` and `^n` parent steps. A cursor anchored
    ///      anywhere else (another mem's branch or commit in the same
    ///      git directory, a history that was replaced since) is
    ///      refused `INVALID_CURSOR` exactly as a cursor that names
    ///      nothing is, so a workspace learns nothing of mems it does
    ///      not mount.
    ///    - Archive mounts return an empty report.
    /// 4. Enriches each envelope's `title` / `entity_type` from the
    ///    in-memory store (best-effort — `Removed` envelopes always
    ///    leave both `None`; missing-from-store entities also leave
    ///    them `None`).
    /// 5. Returns [`crate::ops::ChangesReport`] with `mem`,
    ///    `since` (echoed), `head` (backend-resolved current
    ///    cursor), enriched `changes`, and any clamping warnings.
    pub fn changes_since(
        &self,
        mem: &str,
        since: &str,
        rename_similarity: Option<f32>,
    ) -> Result<crate::ops::ChangesReport, EngineError> {
        let m = self.find_mount(mem)?;

        // Reject out-of-range `rename_similarity` early so CLI and MCP
        // share one refusal surface.
        // The prior clamp+warn shape silently accepted nonsense values
        // (e.g. 1.5 ≡ 1.0); typed refusal gives the agent a recoverable
        // signal.
        if let Some(v) = rename_similarity
            && !(crate::ops::RENAME_SIMILARITY_MIN..=crate::ops::RENAME_SIMILARITY_MAX).contains(&v)
        {
            return Err(EngineError::RenameSimilarityOutOfRange {
                requested: v,
                allowed_min: crate::ops::RENAME_SIMILARITY_MIN,
                allowed_max: crate::ops::RENAME_SIMILARITY_MAX,
            });
        }
        let clamped = rename_similarity.unwrap_or(crate::ops::RENAME_SIMILARITY_DEFAULT);

        // The folder replay pairs a rename row with the id that vanished
        // for it only over a loaded store: a deferred mount would read
        // every id as vanished.
        let store_lookup = |id: &crate::EntityId| -> Option<String> {
            let e = self.store.get(id)?;
            if e.stub {
                return None;
            }
            Some(
                e.metadata
                    .get("created_date")
                    .map(|v| v.to_frontmatter_string())
                    .unwrap_or_default(),
            )
        };
        let store_ref: Option<crate::ops::StoreLookup<'_>> = if m.deferred {
            None
        } else {
            Some(&store_lookup)
        };
        let backend_changes = match &m.mount.storage {
            MountStorage::Folder { path } => {
                match crate::ops::folder_changes_since_within(
                    path,
                    mem,
                    since,
                    store_ref,
                    self.settings.mutations.write_lock_timeout(),
                ) {
                    Ok(c) => c,
                    // A commit of the mem is decided and not applied, and
                    // its writer kept the lock past the workspace's
                    // deadline: the mem's own typed condition, named
                    // with the mem.
                    Err(BackendError::CommitNotApplied { detail }) => {
                        return Err(EngineError::CommitNotApplied {
                            mem: mem.to_string(),
                            detail,
                        });
                    }
                    // Lift the backend's typed bad-`since` marker, parallel
                    // to the git arm's COMMIT_NOT_FOUND lift below: the
                    // folder cursor is a timestamp, and anything else —
                    // a mutation's `write_id` above all — refuses instead
                    // of silently replaying the whole history.
                    Err(BackendError::Other(msg)) if msg.starts_with("INVALID_TS_CURSOR:") => {
                        let since = msg
                            .strip_prefix("INVALID_TS_CURSOR:")
                            .unwrap_or_default()
                            .to_string();
                        return Err(EngineError::InvalidTimestampCursor {
                            mem: mem.to_string(),
                            since,
                        });
                    }
                    Err(e) => return Err(EngineError::Backend(e)),
                }
            }
            MountStorage::GitBranch { gitdir, branch } => match self.git_branch_ops.as_ref() {
                Some(hook) => match (hook.changes_since)(gitdir, branch, mem, since, clamped) {
                    Ok(c) => c,
                    // Lift the backend's typed bad-`since` marker to a typed
                    // engine error carrying the untruncated SHA, parallel
                    // to the UNKNOWN_REMOTE / LOCAL_DIVERGENCE prefixes.
                    Err(BackendError::Other(msg)) if msg.starts_with("COMMIT_NOT_FOUND:") => {
                        let since = msg
                            .strip_prefix("COMMIT_NOT_FOUND:")
                            .unwrap_or_default()
                            .to_string();
                        return Err(EngineError::InvalidChangesCursor {
                            mem: mem.to_string(),
                            since,
                        });
                    }
                    Err(e) => return Err(EngineError::Backend(e)),
                },
                None => crate::ops::BackendChanges::empty_at(since),
            },
            // Archive is sealed; the in-memory backend keeps a
            // provenance log but no cursor-addressable change history,
            // so both yield no backend-derived changes here (the live
            // playground stream rides the engine's event broadcast, not
            // this path).
            MountStorage::Archive { .. } | MountStorage::InMemory => {
                crate::ops::BackendChanges::empty_at(since)
            }
        };

        // Enrich each id-only envelope from the engine's store.
        // `Removed` always leaves title / entity_type None — the
        // entity is gone by definition; the post-reload store does
        // not have it. Other variants populate when the lookup
        // succeeds; missing ids stay None.
        let enriched: Vec<crate::ops::ChangeEnvelope> = backend_changes
            .changes
            .into_iter()
            .map(|env| match env {
                crate::ops::ChangeEnvelope::Added { id, .. } => {
                    let (title, entity_type) = lookup_title_and_type(&self.store, &id);
                    crate::ops::ChangeEnvelope::Added {
                        id,
                        title,
                        entity_type,
                    }
                }
                crate::ops::ChangeEnvelope::Updated { id, .. } => {
                    let (title, entity_type) = lookup_title_and_type(&self.store, &id);
                    crate::ops::ChangeEnvelope::Updated {
                        id,
                        title,
                        entity_type,
                    }
                }
                crate::ops::ChangeEnvelope::Removed { id, .. } => {
                    crate::ops::ChangeEnvelope::Removed {
                        id,
                        title: None,
                        entity_type: None,
                    }
                }
                crate::ops::ChangeEnvelope::Renamed { from_id, to_id, .. } => {
                    let (title, entity_type) = lookup_title_and_type(&self.store, &to_id);
                    crate::ops::ChangeEnvelope::Renamed {
                        from_id,
                        to_id,
                        title,
                        entity_type,
                    }
                }
            })
            .collect();

        // Out-of-range `rename_similarity` is now a hard refusal (see
        // early-return above); the response carries no clamping warning.
        let warnings: Vec<crate::ops::WarningHint> = Vec::new();

        // The backend populates
        // notes + memstead_ref on every git-branch call (folder + archive
        // backends leave them empty / None). Surface them
        // unconditionally; the MCP `include_notes` parameter becomes
        // a renderer-side filter rather than a separate engine call.
        let notes = if backend_changes.notes.is_empty() && backend_changes.memstead_ref.is_none() {
            None
        } else {
            Some(backend_changes.notes)
        };
        Ok(crate::ops::ChangesReport {
            mem: mem.to_string(),
            since: backend_changes.since,
            head: backend_changes.head,
            changes: enriched,
            warnings,
            notes,
            memstead_ref: backend_changes.memstead_ref,
        })
    }

    /// Fetch updates from `remote` into the workspace's mem-repo.
    /// Advances remote-tracking refs only; the local branch pointer
    /// is not moved.
    ///
    /// `refspecs` is forwarded verbatim to `git fetch`. An empty list
    /// uses the remote's configured defaults.
    ///
    /// Refusal codes: `UNKNOWN_MEM`, `UNKNOWN_REMOTE`,
    /// `INVALID_INPUT` (folder / archive mounts).
    ///
    /// V1 atomicity: schema-validation quarantine for
    /// fetched commits is not yet wired. The remote-tracking refs
    /// advance unconditionally on a successful fetch; downstream
    /// schema validation runs on read via the engine's existing
    /// reload pipeline.
    pub fn fetch(
        &self,
        mem: &str,
        remote: &str,
        refspecs: &[String],
    ) -> Result<crate::ops::FetchOutcome, EngineError> {
        // A fetch moves remote-tracking refs only. A refspec whose
        // destination is a local branch would move a mem's branch or the
        // schema ref with no fast-forward test and no schema gate; the
        // routes that move local branches are `pull` and `pull --all`.
        // The destination is admitted by allowlist (`refs/remotes/`, in
        // the exact spelling), never by denying `refs/heads/`: on a
        // case-insensitive filesystem `refs/HEADS/x` is the same file.
        for spec in refspecs {
            if spec.starts_with('-') {
                return Err(EngineError::InvalidInput(format!(
                    "refspec `{spec}` starts with '-'; a refspec is never a git option"
                )));
            }
            let spec_body = spec.trim_start_matches('+');
            if spec_body.starts_with('^') {
                continue;
            }
            if let Some((_, dst)) = spec_body.split_once(':')
                && !dst.is_empty()
                && !dst.starts_with("refs/remotes/")
            {
                return Err(EngineError::InvalidInput(format!(
                    "refspec `{spec}` writes outside the remote-tracking refs (`{dst}`); a fetch \
                     only updates `refs/remotes/<remote>/…` — move local branches with \
                     `memstead pull <mem>` or `memstead pull --all`"
                )));
            }
        }
        let m = self.find_mount(mem)?;
        match &m.mount.storage {
            MountStorage::Folder { .. } | MountStorage::Archive { .. } | MountStorage::InMemory => {
                Err(EngineError::NotGitBacked {
                    mem: Some(mem.to_string()),
                    operation: "memstead_fetch".to_string(),
                })
            }
            MountStorage::GitBranch { gitdir, .. } => match self.git_branch_ops.as_ref() {
                Some(hook) => {
                    let mut outcome =
                        (hook.fetch)(gitdir, remote, refspecs).map_err(|e| match e {
                            other if EngineError::is_remote_marker(&other) => {
                                EngineError::from_transport(other)
                            }
                            other => EngineError::Backend(other),
                        })?;
                    // The mem's check-ledger rows travel with it: the
                    // remote's transport ref, unioned into the local
                    // ledger (engine::checks_transport).
                    let merged = self.import_checks(hook, gitdir, remote, &[mem])?;
                    outcome.checks_imported = merged.appended;
                    outcome.checks_refused = merged.refused;
                    Ok(outcome)
                }
                None => Err(EngineError::Backend(BackendError::Other(
                    "git-branch fetch hook not installed (git-branch ops not wired)".to_string(),
                ))),
            },
        }
    }

    /// Pull updates from `remote` into the named mem's branch.
    /// Fetches into the remote-tracking ref, runs a pre-merge schema
    /// validation pass against the prospective state, then
    /// fast-forwards the local branch. Refuses with
    /// `LOCAL_DIVERGENCE` for diverged local branches and with
    /// `SCHEMA_VIOLATION_IN_FETCH` when the prospective state fails
    /// schema validation — in both refusal cases the local branch
    /// pointer is untouched (the underlying fetch has updated
    /// `refs/remotes/*` but the engine has not promoted the new
    /// state).
    pub fn pull(
        &mut self,
        mem: &str,
        remote: &str,
    ) -> Result<crate::ops::PullOutcome, EngineError> {
        // A ref move waits for a write in progress in any mem: a guard
        // elsewhere may have read a reference the move takes away. The
        // subject itself may be unreadable (a pull is how it is repaired).
        let (_write_lock, _) = self.lock_workspace_for_mem_operation(mem)?;
        let mount_idx = self
            .mounts
            .iter()
            .position(|m| m.mount.mem == mem)
            .ok_or_else(|| self.unknown_mem_error(mem))?;
        let (gitdir, branch) = match &self.mounts[mount_idx].mount.storage {
            MountStorage::Folder { .. } | MountStorage::Archive { .. } | MountStorage::InMemory => {
                return Err(EngineError::NotGitBacked {
                    mem: Some(mem.to_string()),
                    operation: "memstead_pull".to_string(),
                });
            }
            MountStorage::GitBranch { gitdir, branch } => (gitdir.clone(), branch.clone()),
        };

        // Run the fetch step alone first so we can validate the
        // prospective state against the schema before letting the
        // pull's fast-forward land. Errors map to the typed surface
        // just like a standalone `memstead_fetch` call.
        let hook = self.git_branch_ops.ok_or_else(|| {
            EngineError::Backend(BackendError::Other(
                "git-branch pull hook not installed (git-branch ops not wired)".to_string(),
            ))
        })?;
        (hook.fetch)(&gitdir, remote, &[]).map_err(|e| match e {
            other if EngineError::is_remote_marker(&other) => EngineError::from_transport(other),
            other => EngineError::Backend(other),
        })?;

        // Pre-merge schema validation. The remote-tracking ref now
        // points at the fetched tip; we walk it, parse every `.md`
        // blob against the mem's pinned schema, and refuse the
        // pull if any parse fails. The local branch pointer is still
        // unchanged at this point — the refusal is fully atomic.
        // The remote-tracking ref follows the mount's declared
        // branch, never the mem name — the two differ on namespaced
        // mounts.
        let remote_ref = format!(
            "refs/remotes/{remote}/{}",
            crate::workspace::branch_short_name(&branch)
        );
        self.validate_ref_against_schema(&hook, &gitdir, mem, &remote_ref)?;

        // Run the underlying pull (re-runs the fetch via git CLI, but
        // that's a no-op cache-wise and keeps the fast-forward logic
        // co-located with the rest of the transport implementation).
        let mut outcome = (hook.pull)(&gitdir, remote, &branch, mem).map_err(|e| match e {
            other if EngineError::is_remote_marker(&other) => EngineError::from_transport(other),
            BackendError::Other(msg) if msg.starts_with("LOCAL_DIVERGENCE:") => {
                let payload = msg.trim_start_matches("LOCAL_DIVERGENCE:");
                let mut parts = payload.splitn(2, ':');
                let v = parts.next().unwrap_or(mem).to_string();
                let remote_ref = parts.next().unwrap_or("refs/remotes/?/?").to_string();
                EngineError::LocalDivergence { mem: v, remote_ref }
            }
            other => EngineError::Backend(other),
        })?;
        // The mem's check-ledger rows travel with it (engine::checks_transport).
        let merged = self.import_checks(&hook, &gitdir, remote, &[mem])?;
        outcome.checks_imported = merged.appended;
        outcome.checks_refused = merged.refused;

        // Rewind cached head, reload the store so it serves the pulled
        // state before this call returns (as `pull_all` does; a
        // long-lived engine used to serve the old content until its
        // next stale probe), then emit the change event.
        if outcome.previous_sha != outcome.new_sha {
            if let Err(e) = self.adopt_moved_head(mount_idx, mem, &outcome.new_sha) {
                outcome.notices.push(format!(
                    "mem `{mem}` was pulled but did not reload in this process: {e}"
                ));
            }
            let event = crate::engine::events::MemChangedEvent {
                mem: mem.to_string(),
                head: outcome.new_sha.clone(),
                previous: outcome.previous_sha.clone(),
                n_commits: 1,
            };
            self.emit_mem_changed(&event);
        }
        Ok(outcome)
    }

    /// Push the named mem's branch to `remote`. Runs a pre-push
    /// schema validation pass against the local branch tree; refuses
    /// with `LOCAL_INVALID_STATE` when the local state fails schema
    /// validation (the remote is not contacted in that case). Refuses
    /// with `NON_FAST_FORWARD` when the push is not a fast-forward
    /// and `force: false`; with `force: true` runs a
    /// `--force-with-lease` push instead.
    pub fn push(
        &self,
        mem: &str,
        remote: &str,
        force: bool,
    ) -> Result<crate::ops::PushOutcome, EngineError> {
        let m = self.find_mount(mem)?;
        let (gitdir, branch) = match &m.mount.storage {
            MountStorage::Folder { .. } | MountStorage::Archive { .. } | MountStorage::InMemory => {
                return Err(EngineError::NotGitBacked {
                    mem: Some(mem.to_string()),
                    operation: "memstead_push".to_string(),
                });
            }
            MountStorage::GitBranch { gitdir, branch } => (gitdir.clone(), branch.clone()),
        };
        let hook = self.git_branch_ops.ok_or_else(|| {
            EngineError::Backend(BackendError::Other(
                "git-branch push hook not installed (git-branch ops not wired)".to_string(),
            ))
        })?;

        // Pre-push schema validation: walk the local branch tree (the
        // mount's declared branch, never a ref derived from the mem
        // name), run the mem's pinned schema over every `.md` blob.
        // Any parse failure refuses the push with
        // `LOCAL_INVALID_STATE` — the remote is not contacted. A gate
        // that cannot run (the ref unresolvable, the tree unreadable)
        // refuses too: a validation that did not happen must never
        // read as a pass.
        let local_ref = crate::workspace::branch_full_ref(&branch);
        match self.validate_ref_against_schema(&hook, &gitdir, mem, &local_ref) {
            Ok(()) => {}
            Err(EngineError::SchemaViolationInFetch { violations, .. }) => {
                return Err(EngineError::LocalInvalidState {
                    mem: mem.to_string(),
                    remote: remote.to_string(),
                    detail: format!(
                        "{} violation(s) in local branch: {}",
                        violations.len(),
                        violations.join("; "),
                    ),
                });
            }
            Err(EngineError::UnknownRef(raw)) => {
                // Names the declared branch the gate looked for, so
                // the reader sees what was resolved, not an invented
                // ref.
                return Err(EngineError::UnknownRef(raw));
            }
            Err(other) => {
                return Err(EngineError::Backend(BackendError::Other(format!(
                    "pre-push schema validation could not run for mem '{mem}' \
                     (declared branch `{local_ref}`): {other}",
                ))));
            }
        }

        let mut outcome =
            (hook.push)(&gitdir, remote, &branch, mem, force).map_err(|e| match e {
                other if EngineError::is_remote_marker(&other) => {
                    EngineError::from_transport(other)
                }
                BackendError::Other(msg) if msg.starts_with("NON_FAST_FORWARD:") => {
                    let payload = msg.trim_start_matches("NON_FAST_FORWARD:");
                    let mut parts = payload.splitn(2, ':');
                    let v = parts.next().unwrap_or(mem).to_string();
                    let r = parts.next().unwrap_or(remote).to_string();
                    EngineError::NonFastForward { mem: v, remote: r }
                }
                BackendError::Other(msg) if msg.starts_with("UNKNOWN_REF:") => {
                    EngineError::UnknownRef(
                        msg.trim_start_matches("UNKNOWN_REF:").trim().to_string(),
                    )
                }
                other => EngineError::Backend(other),
            })?;
        // The mem's check-ledger rows follow its branch: published on
        // the transport ref and pushed beside it (engine::checks_transport).
        // The branch is on the remote by now, so a failure here names
        // that, and a rerun publishes the rows alone.
        let (published, refused) = self
            .publish_checks(&hook, &gitdir, remote, &[mem])
            .map_err(|e| {
                EngineError::Mem(format!(
                    "the branch of mem '{mem}' was pushed; its check-ledger rows were not \
                     ({}); run the push again to publish them",
                    e.prose_render()
                ))
            })?;
        outcome.checks_published = published.into_iter().next().map(|p| p.new_sha);
        outcome.checks_refused = refused;
        Ok(outcome)
    }

    /// `memstead status --remote`: every mounted git-branch mem and the
    /// schemas ref compared against `remote` by one read-only
    /// `ls-remote` per gitdir, classified in sync / local-ahead / behind
    /// / forked / unfetched (the remote head is not in the local object
    /// store, so behind or forked, which a fetch tells) / missing locally,
    /// plus the remote's branches nothing mounts (a notice, whether or
    /// not a local ref of that name exists) and the mounted branches the
    /// remote lacks (a notice). Moves no ref and never refuses: no git-branch mount, no
    /// hook (git-branch ops not wired), no remote configured or one that cannot be
    /// reached each become a notice and the outcome stands as not stale,
    /// so a network blip never blocks a session. The mount table the
    /// classification reads is this engine's own, so a remote branch with
    /// no mount is a leftover of a retired or re-homed mem, never
    /// staleness; the reconcile itself stays `fetch` and `pull`.
    pub fn remote_status(&self, remote: &str) -> crate::ops::RemoteStatusOutcome {
        use crate::ops::{RemoteRefState, RemoteRefStatus, RemoteStatusOutcome};

        let mut outcome = RemoteStatusOutcome {
            remote: remote.to_string(),
            ..Default::default()
        };
        let mut gitdirs: Vec<std::path::PathBuf> = Vec::new();
        for m in &self.mounts {
            if let MountStorage::GitBranch { gitdir, .. } = &m.mount.storage
                && !gitdirs.contains(gitdir)
            {
                gitdirs.push(gitdir.clone());
            }
        }
        if gitdirs.is_empty() {
            outcome.notices.push(
                "no git-branch mem is mounted, so there is no remote to compare against"
                    .to_string(),
            );
            return outcome;
        }
        let Some(hook) = self.git_branch_ops.as_ref() else {
            outcome.notices.push(
                "git-branch hooks not installed (git-branch ops not wired): the remote was not compared"
                    .to_string(),
            );
            return outcome;
        };

        let memstead_ref = crate::workspace::branch_full_ref(crate::MEMSTEAD_REF_BRANCH);
        let checks_ref = crate::workspace::branch_full_ref(crate::MEMSTEAD_CHECKS_REF_BRANCH);
        for gitdir in &gitdirs {
            let remote_refs: std::collections::BTreeMap<String, String> =
                match (hook.ls_remote)(gitdir, remote) {
                    Ok(v) => v.into_iter().collect(),
                    Err(e) if EngineError::is_remote_marker(&e) => {
                        outcome.notices.push(format!(
                            "{} (from {}): the comparison did not run (fail open)",
                            EngineError::from_transport(e),
                            gitdir.display()
                        ));
                        continue;
                    }
                    Err(e) => {
                        outcome.notices.push(format!(
                            "remote `{remote}` could not be read from {}: {e} (fail open)",
                            gitdir.display()
                        ));
                        continue;
                    }
                };
            // The branches this workspace mounts from this gitdir, by ref.
            let mut mounted: std::collections::BTreeMap<String, String> =
                std::collections::BTreeMap::new();
            for m in &self.mounts {
                if let MountStorage::GitBranch { gitdir: g, branch } = &m.mount.storage
                    && g == gitdir
                {
                    mounted.insert(
                        crate::workspace::branch_full_ref(branch),
                        m.mount.mem.clone(),
                    );
                }
            }
            let local = |ref_name: &str| -> Option<String> {
                (hook.resolve_ref)(gitdir, ref_name).ok().flatten()
            };
            // The ancestry verdict for a tracked ref whose heads differ.
            // A remote head this clone has never fetched is not in the
            // local object store, so neither direction can be tested:
            // that is `Unfetched`, never a guessed `Forked`.
            let compare = |local_sha: &str, remote_sha: &str| -> RemoteRefState {
                match (hook.is_ancestor)(gitdir, remote_sha, local_sha) {
                    Ok(true) => RemoteRefState::LocalAhead,
                    Ok(false) => match (hook.is_ancestor)(gitdir, local_sha, remote_sha) {
                        Ok(true) => RemoteRefState::Behind,
                        Ok(false) => RemoteRefState::Forked,
                        Err(_) => RemoteRefState::Unfetched,
                    },
                    Err(_) => RemoteRefState::Unfetched,
                }
            };

            for (ref_name, remote_sha) in &remote_refs {
                // The checks refs (the old single transport branch, the
                // per-mem refs) are united on every fetch and publish: they
                // have no ahead or behind to report.
                if *ref_name == checks_ref
                    || ref_name.starts_with(crate::workspace::MEMSTEAD_CHECKS_REF_PREFIX)
                {
                    continue;
                }
                let schemas_ref = *ref_name == memstead_ref;
                let mem = mounted.get(ref_name).cloned();
                let tracked = schemas_ref || mem.is_some();
                let local_sha = local(ref_name);
                // Mount first: a branch nothing mounts is not graph state,
                // whatever a local ref of that name says, so it can never
                // be staleness.
                let state = match (&local_sha, tracked) {
                    (_, false) => RemoteRefState::UnmountedRemote,
                    (None, true) => RemoteRefState::MissingLocal,
                    (Some(l), true) if l == remote_sha => RemoteRefState::InSync,
                    (Some(l), true) => compare(l, remote_sha),
                };
                outcome.refs.push(RemoteRefStatus {
                    ref_name: ref_name.clone(),
                    mem,
                    schemas_ref,
                    state,
                    remote_sha: Some(remote_sha.clone()),
                    local_sha,
                });
            }
            // Tracked refs the remote lacks: every mounted branch, and the
            // schemas ref when this clone carries one. Never pushed, a
            // notice.
            let mut tracked_only: Vec<(String, Option<String>, bool)> = mounted
                .iter()
                .map(|(r, m)| (r.clone(), Some(m.clone()), false))
                .collect();
            if local(&memstead_ref).is_some() {
                tracked_only.push((memstead_ref.clone(), None, true));
            }
            for (ref_name, mem, schemas_ref) in tracked_only {
                if remote_refs.contains_key(&ref_name) {
                    continue;
                }
                outcome.refs.push(RemoteRefStatus {
                    local_sha: local(&ref_name),
                    ref_name,
                    mem,
                    schemas_ref,
                    state: RemoteRefState::NotOnRemote,
                    remote_sha: None,
                });
            }
        }
        outcome.refs.sort_by(|a, b| a.ref_name.cmp(&b.ref_name));
        for r in &outcome.refs {
            *outcome
                .counts
                .entry(r.state.as_wire().to_string())
                .or_default() += 1;
        }
        outcome.stale = outcome.refs.iter().any(|r| r.state.is_stale());
        outcome
    }

    /// Push every mounted git-branch mem's declared branch, plus the
    /// `__MEMSTEAD` ref of every mem-repo those mounts share, to
    /// `remote` — fast-forward only, there is no force variant. One
    /// `ls-remote` per mem-repo decides which refs lag; a ref whose
    /// local and remote SHA agree is reported `in_sync` and never
    /// sent. Each lagging mem branch goes through [`Self::push`]
    /// (the pre-push schema gate included); `__MEMSTEAD` goes through
    /// the same transport seam with no schema gate, it IS the
    /// schemas. A refusal on one ref lands in `refused` with its
    /// typed code and the run continues with the next ref — the
    /// caller decides the exit status from the outcome. Folder,
    /// archive and in-memory mounts have no branch and are skipped.
    /// Only a remote that cannot be listed at all (`UNKNOWN_REMOTE`)
    /// fails the run as a whole.
    pub fn push_all(&self, remote: &str) -> Result<crate::ops::PushAllOutcome, EngineError> {
        use crate::ops::{PushAllOutcome, PushedRef, RefusedRef};

        let hook = self.git_branch_ops.ok_or_else(|| {
            EngineError::Backend(BackendError::Other(
                "git-branch push hook not installed (git-branch ops not wired)".to_string(),
            ))
        })?;

        // Mem-repos in mount order, each once; a workspace may spread
        // its mounts over more than one gitdir.
        let mut gitdirs: Vec<std::path::PathBuf> = Vec::new();
        for m in &self.mounts {
            if let MountStorage::GitBranch { gitdir, .. } = &m.mount.storage
                && !gitdirs.contains(gitdir)
            {
                gitdirs.push(gitdir.clone());
            }
        }

        let mut outcome = PushAllOutcome {
            remote: remote.to_string(),
            ..Default::default()
        };

        for gitdir in &gitdirs {
            let remote_refs: std::collections::HashMap<String, String> =
                (hook.ls_remote)(gitdir, remote)
                    .map_err(|e| match e {
                        other if EngineError::is_remote_marker(&other) => {
                            EngineError::from_transport(other)
                        }
                        other => EngineError::Backend(other),
                    })?
                    .into_iter()
                    .collect();

            // `__MEMSTEAD` first: schemas and mem configs before the
            // content that depends on them, so a clone that pulls
            // mid-run never sees a mem its schema ref lacks.
            let memstead_ref = crate::workspace::branch_full_ref(crate::MEMSTEAD_REF_BRANCH);
            let mut targets: Vec<(String, Option<String>, String)> = Vec::new();
            match (hook.resolve_ref)(gitdir, &memstead_ref) {
                Ok(Some(_)) => targets.push((
                    memstead_ref.clone(),
                    None,
                    crate::MEMSTEAD_REF_BRANCH.to_string(),
                )),
                Ok(None) => {}
                Err(e) => return Err(EngineError::Backend(e)),
            }
            for m in &self.mounts {
                if let MountStorage::GitBranch { gitdir: g, branch } = &m.mount.storage
                    && g == gitdir
                {
                    targets.push((
                        crate::workspace::branch_full_ref(branch),
                        Some(m.mount.mem.clone()),
                        branch.clone(),
                    ));
                }
            }

            for (ref_name, mem, branch) in targets {
                let local_sha = match (hook.resolve_ref)(gitdir, &ref_name) {
                    Ok(Some(sha)) => sha,
                    Ok(None) => {
                        outcome.refused.push(RefusedRef {
                            ref_name: ref_name.clone(),
                            mem: mem.clone(),
                            code: "UNKNOWN_REF".to_string(),
                            message: format!(
                                "{ref_name} does not exist locally{}",
                                mem.as_deref()
                                    .map(|m| format!(" (mem `{m}`'s declared branch)"))
                                    .unwrap_or_default()
                            ),
                        });
                        continue;
                    }
                    Err(e) => return Err(EngineError::Backend(e)),
                };
                let previous_sha = remote_refs.get(&ref_name).cloned().unwrap_or_default();
                if previous_sha == local_sha {
                    outcome.in_sync.push(ref_name);
                    continue;
                }
                let result = match &mem {
                    Some(m) => self.push(m, remote, false).map(|o| o.new_sha),
                    None => (hook.push)(gitdir, remote, &branch, crate::MEMSTEAD_REF_BRANCH, false)
                        .map(|o| o.new_sha)
                        .map_err(|e| match e {
                            BackendError::Other(msg) if msg.starts_with("NON_FAST_FORWARD:") => {
                                EngineError::NonFastForward {
                                    mem: crate::MEMSTEAD_REF_BRANCH.to_string(),
                                    remote: remote.to_string(),
                                }
                            }
                            other if EngineError::is_remote_marker(&other) => {
                                EngineError::from_transport(other)
                            }
                            other => EngineError::Backend(other),
                        }),
                };
                match result {
                    Ok(new_sha) => outcome.pushed.push(PushedRef {
                        ref_name,
                        mem,
                        previous_sha,
                        new_sha,
                    }),
                    Err(e) => {
                        // The single-mem refusal names `force`, which
                        // `--all` does not offer; say what applies here.
                        let message = match &e {
                            EngineError::NonFastForward { .. } => format!(
                                "remote `{remote}` carries commits on {ref_name} this clone lacks; \
                                 fetch and pull {}, then push again",
                                mem.as_deref()
                                    .map(|m| format!("mem `{m}`"))
                                    .unwrap_or_else(|| "the schema ref".to_string()),
                            ),
                            other => other.to_string(),
                        };
                        outcome.refused.push(RefusedRef {
                            ref_name,
                            mem,
                            code: e.code().to_string(),
                            message,
                        })
                    }
                }
            }
            // The check-ledger rows of every mem mounted from this
            // gitdir ride the transport ref, published once per gitdir
            // after the branches (engine::checks_transport).
            let mems: Vec<String> = self
                .mounts
                .iter()
                .filter_map(|m| match &m.mount.storage {
                    MountStorage::GitBranch { gitdir: g, .. } if g == gitdir => {
                        Some(m.mount.mem.clone())
                    }
                    _ => None,
                })
                .collect();
            // Each mem's checks ref is published on its own, so one
            // mem's refusal never holds another's rows back.
            for mem in &mems {
                let checks_ref = self.checks_ref_of(mem);
                let previous_sha = remote_refs.get(&checks_ref).cloned().unwrap_or_default();
                match self.publish_checks(&hook, gitdir, remote, &[mem.as_str()]) {
                    Ok((published, refused)) => {
                        outcome.checks_refused.extend(refused);
                        match published.into_iter().next() {
                            Some(p) => outcome.pushed.push(PushedRef {
                                ref_name: p.ref_name,
                                mem: Some(mem.clone()),
                                previous_sha,
                                new_sha: p.new_sha,
                            }),
                            None => {
                                if !previous_sha.is_empty() {
                                    outcome.in_sync.push(checks_ref);
                                }
                            }
                        }
                    }
                    Err(e) => outcome.refused.push(RefusedRef {
                        ref_name: checks_ref,
                        mem: Some(mem.clone()),
                        code: e.code().to_string(),
                        message: e.prose_render(),
                    }),
                }
            }
        }

        Ok(outcome)
    }

    /// Bring every mem-repo the workspace mounts from to `remote`'s
    /// state, fast-forward only — the inverse of [`Self::push_all`].
    ///
    /// Order, per the dependency between the refs: one fetch per
    /// mem-repo; the `__MEMSTEAD` ref first (schemas and mem configs);
    /// then the schema catalogue is re-read, every mounted mem's pin is
    /// re-resolved from its (possibly new) config, every mem
    /// quarantined `SCHEMA_NOT_FOUND` or `SCHEMA_LOAD_FAILED` is
    /// re-attached, and a mounted mem whose package the ref now holds
    /// in a form this engine does not load is quarantined
    /// `SCHEMA_LOAD_FAILED` (the report names the package and the
    /// loader's fault; the ref moves all the same); then each mounted
    /// mem's declared branch, validated against the schema it now
    /// resolves to exactly as [`Self::pull`] validates; last the check
    /// rows of the mounted mems. A ref absent locally is created; a ref
    /// whose local side has commits the remote lacks is never moved
    /// (`LOCAL_DIVERGENCE`), and the run continues with the next ref.
    /// A mem quarantined for any other reason is never pulled and is
    /// reported with its reason. Only a remote that cannot be fetched at
    /// all (`UNKNOWN_REMOTE`) fails the run as a whole.
    pub fn pull_all(&mut self, remote: &str) -> Result<crate::ops::PullAllOutcome, EngineError> {
        use crate::ops::{PullAllOutcome, PulledRef, QuarantinedAfterPull, RefusedRef};

        // Every ref move waits for a write in progress; each mem is a
        // subject here, so an unreadable one does not refuse the pull
        // that repairs it.
        let subjects: Vec<String> = self
            .mounts
            .iter()
            .map(|m| m.mount.mem.clone())
            .chain(self.quarantined.iter().map(|q| q.mount.mem.clone()))
            .collect();
        let subject_refs: Vec<&str> = subjects.iter().map(String::as_str).collect();
        let (_write_lock, _) = self.lock_workspace_for_mems_operation(&subject_refs)?;

        let hook = self.git_branch_ops.ok_or_else(|| {
            EngineError::Backend(BackendError::Other(
                "git-branch pull hook not installed (git-branch ops not wired)".to_string(),
            ))
        })?;
        let map_fetch_err = |e: BackendError| match e {
            other if EngineError::is_remote_marker(&other) => EngineError::from_transport(other),
            other => EngineError::Backend(other),
        };

        // Mem-repos of mounted AND quarantined git-branch mems, each
        // once: a mem quarantined because its schema lives only on the
        // remote is exactly what this run repairs.
        let gitdirs = self.workspace_gitdirs();

        let mut outcome = PullAllOutcome {
            remote: remote.to_string(),
            ..Default::default()
        };

        // --- Leg 1: fetch, then the schema-and-config ref. ---
        // A mem-repo that cannot be fetched is refused by name and its
        // refs are skipped; the other mem-repos still move. Only when no
        // mem-repo could be fetched because the remote is unknown or
        // unreachable does the run fail as a whole.
        let mut failed: Vec<std::path::PathBuf> = Vec::new();
        let mut first_unknown_remote: Option<EngineError> = None;
        for gitdir in &gitdirs {
            if let Err(e) = (hook.fetch)(gitdir, remote, &[]).map_err(map_fetch_err) {
                outcome.refused.push(RefusedRef {
                    ref_name: gitdir.display().to_string(),
                    mem: None,
                    code: e.code().to_string(),
                    message: format!(
                        "the mem-repo at {} could not be fetched from `{remote}`; its refs \
                         were not touched: {e}",
                        gitdir.display()
                    ),
                });
                if matches!(e, EngineError::UnknownRemote(_)) && first_unknown_remote.is_none() {
                    first_unknown_remote = Some(e);
                }
                failed.push(gitdir.clone());
                continue;
            }
            let local_ref = crate::workspace::branch_full_ref(crate::MEMSTEAD_REF_BRANCH);
            let remote_ref = format!("refs/remotes/{remote}/{}", crate::MEMSTEAD_REF_BRANCH);
            // A local schema ref that is nothing but a bootstrap seed
            // carries no state, so adopting the backup's history in its
            // place loses nothing, whichever engine version seeded either.
            match Self::fast_forward_ref(&hook, gitdir, &local_ref, &remote_ref, true)? {
                FastForward::NotOnRemote => outcome.notices.push(format!(
                    "remote `{remote}` carries no schema-and-config ref for {}; \
                     the local one was left as it is",
                    gitdir.display()
                )),
                FastForward::InSync => outcome.in_sync.push(local_ref),
                FastForward::Moved { previous, new } => outcome.pulled.push(PulledRef {
                    ref_name: local_ref,
                    mem: None,
                    previous_sha: previous,
                    new_sha: new,
                }),
                FastForward::LocalAhead => outcome.local_ahead.push(local_ref),
                // Both clones moved the ref (each created a mem, say).
                // The ref holds files, one per mem and schema, so the two
                // histories merge path by path when no file changed on
                // both sides; a file both changed is a decision the merge
                // does not make, and nothing moves.
                FastForward::Diverged => {
                    match self.merge_config_ref(&hook, gitdir, &local_ref, &remote_ref, remote)? {
                        Ok(pulled) => outcome.pulled.push(pulled),
                        Err(Some(paths)) => outcome.refused.push(RefusedRef {
                            ref_name: local_ref,
                            mem: None,
                            code: "LOCAL_DIVERGENCE".to_string(),
                            message: format!(
                                "the local schema-and-config ref and remote `{remote}`'s both \
                                 changed {}; it was not moved. Settle those files on one clone \
                                 and push them (`memstead push --all`), then pull here",
                                paths
                                    .iter()
                                    .map(|p| format!("`{p}`"))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                        }),
                        Err(None) => outcome.refused.push(RefusedRef {
                            ref_name: local_ref,
                            mem: None,
                            code: "LOCAL_DIVERGENCE".to_string(),
                            message: format!(
                                "the local schema-and-config ref and remote `{remote}`'s share \
                                 no history, so there is nothing to merge from; it was not \
                                 moved. Push from this clone (`memstead push --all`) or \
                                 reconcile on the other clone first"
                            ),
                        }),
                    }
                }
            }
        }

        if failed.len() == gitdirs.len()
            && let Some(e) = first_unknown_remote
        {
            return Err(e);
        }
        let usable: Vec<std::path::PathBuf> = gitdirs
            .iter()
            .filter(|g| !failed.contains(g))
            .cloned()
            .collect();

        // --- Leg 2: schemas, pins and quarantines re-resolved. ---
        let mut refresh = crate::ops::FullRefreshReport::default();
        self.refresh_schema_sources(&mut refresh);
        // A package the registry carries and this engine cannot load is
        // named, with its fault. The ref moved all the same: a clone
        // that refused it could not follow its remote for any mem.
        for f in self.failed_schema_packages() {
            outcome.notices.push(format!(
                "schema package {} is present at {} and failed to load: {}; mems pinned to it \
                 are out of service (SCHEMA_LOAD_FAILED) until it is replaced by one that loads",
                f.package(),
                f.location,
                f.fault
            ));
        }
        let mut unresolved: std::collections::HashMap<String, EngineError> =
            std::collections::HashMap::new();
        let mounted_git: Vec<String> = self
            .mounts
            .iter()
            .filter(|m| matches!(m.mount.storage, MountStorage::GitBranch { .. }))
            .map(|m| m.mount.mem.clone())
            .collect();
        // A mem served under a package the registry now holds broken
        // is out of service, as a boot on this registry would leave it.
        let mounted_git: Vec<String> = mounted_git
            .into_iter()
            .filter(|mem| !self.quarantine_where_the_bound_package_broke(mem))
            .collect();
        for mem in &mounted_git {
            if let Err(e) = self.rebind_schema_from_config(mem) {
                unresolved.insert(mem.clone(), e);
            }
        }
        let schema_quarantined: Vec<String> = self
            .quarantined
            .iter()
            .filter(|q| {
                // Both schema reasons: the package was absent, or present
                // and broken. The pull may have brought the remedy of
                // either.
                matches!(
                    q.reason_code.as_str(),
                    "SCHEMA_NOT_FOUND" | "SCHEMA_LOAD_FAILED"
                ) && matches!(q.mount.storage, MountStorage::GitBranch { .. })
            })
            .map(|q| q.mount.mem.clone())
            .collect();
        for mem in schema_quarantined {
            if self.reload_one_mem(&mem).is_ok() && self.quarantine_reason(&mem).is_none() {
                outcome.returned_to_service.push(mem);
            }
        }

        // Mems on the remote that nothing here mounts: named with the
        // command that mounts them, never mounted by this run.
        let known: std::collections::HashSet<String> = self
            .mounts
            .iter()
            .map(|m| &m.mount.storage)
            .chain(self.quarantined.iter().map(|q| &q.mount.storage))
            .filter_map(|s| match s {
                MountStorage::GitBranch { branch, .. } => {
                    Some(crate::workspace::branch_full_ref(branch))
                }
                _ => None,
            })
            .collect();
        let schema_ref = crate::workspace::branch_full_ref(crate::MEMSTEAD_REF_BRANCH);
        for gitdir in &usable {
            let Ok(remote_refs) = (hook.ls_remote)(gitdir, remote) else {
                continue;
            };
            for (ref_name, _) in remote_refs {
                let Some(short) = ref_name.strip_prefix("refs/heads/") else {
                    continue;
                };
                if known.contains(&ref_name)
                    || short.starts_with(crate::MEMSTEAD_REF_BRANCH)
                    || short == "main"
                {
                    continue;
                }
                let Ok(Some(bytes)) = (hook.read_config_at_ref)(gitdir, &schema_ref, short) else {
                    continue;
                };
                let schema = serde_json::from_slice::<serde_json::Value>(&bytes)
                    .ok()
                    .and_then(|v| memstead_schema::config::parse_mem_config(&v).ok())
                    .and_then(|c| c.schema)
                    .map(|p| p.as_display());
                outcome
                    .unmounted_on_remote
                    .push(crate::ops::UnmountedRemoteMem {
                        branch: short.to_string(),
                        schema,
                    });
            }
        }

        // --- Leg 3: every mounted mem's declared branch. ---
        let targets: Vec<(String, std::path::PathBuf, String)> = self
            .mounts
            .iter()
            .filter_map(|m| match &m.mount.storage {
                MountStorage::GitBranch { gitdir, branch } => {
                    Some((m.mount.mem.clone(), gitdir.clone(), branch.clone()))
                }
                _ => None,
            })
            .collect();
        for (mem, gitdir, branch) in targets {
            if failed.contains(&gitdir) {
                continue;
            }
            let local_ref = crate::workspace::branch_full_ref(&branch);
            if let Some(e) = unresolved.remove(&mem) {
                outcome.refused.push(RefusedRef {
                    ref_name: local_ref,
                    mem: Some(mem.clone()),
                    code: e.code().to_string(),
                    message: e.to_string(),
                });
                continue;
            }
            let remote_ref = format!(
                "refs/remotes/{remote}/{}",
                crate::workspace::branch_short_name(&branch)
            );
            let Some(remote_sha) =
                (hook.resolve_ref)(&gitdir, &remote_ref).map_err(EngineError::Backend)?
            else {
                outcome.notices.push(format!(
                    "remote `{remote}` does not carry {local_ref} (mem `{mem}`); \
                     the local branch was left as it is"
                ));
                continue;
            };
            let local_sha =
                (hook.resolve_ref)(&gitdir, &local_ref).map_err(EngineError::Backend)?;
            if local_sha.as_deref() == Some(remote_sha.as_str()) {
                outcome.in_sync.push(local_ref);
                continue;
            }
            if let Some(l) = &local_sha
                && (hook.is_ancestor)(&gitdir, &remote_sha, l).map_err(EngineError::Backend)?
            {
                outcome.local_ahead.push(local_ref);
                continue;
            }
            // The same whole-tree gate `pull` runs, against the schema
            // the mem resolves to now that the schema ref has arrived.
            if let Err(e) = self.validate_ref_against_schema(&hook, &gitdir, &mem, &remote_ref) {
                outcome.refused.push(RefusedRef {
                    ref_name: local_ref,
                    mem: Some(mem.clone()),
                    code: e.code().to_string(),
                    message: e.to_string(),
                });
                continue;
            }
            match Self::fast_forward_ref(&hook, &gitdir, &local_ref, &remote_ref, false)? {
                FastForward::Moved { previous, new } => {
                    // The store serves the pulled state before the run
                    // returns; a reload failure is reported, the ref
                    // move stands (the next operation reloads again).
                    if let Err(e) = self.reload_one_mem(&mem) {
                        outcome.notices.push(format!(
                            "mem `{mem}` was pulled but did not reload in this process: {e}"
                        ));
                    }
                    let event = crate::engine::events::MemChangedEvent {
                        mem: mem.clone(),
                        head: new.clone(),
                        previous: previous.clone(),
                        n_commits: 1,
                    };
                    self.emit_mem_changed(&event);
                    outcome.pulled.push(PulledRef {
                        ref_name: local_ref,
                        mem: Some(mem.clone()),
                        previous_sha: previous,
                        new_sha: new,
                    });
                }
                FastForward::InSync => outcome.in_sync.push(local_ref),
                FastForward::LocalAhead => outcome.local_ahead.push(local_ref),
                FastForward::NotOnRemote => {}
                FastForward::Diverged => outcome.refused.push(RefusedRef {
                    ref_name: local_ref.clone(),
                    mem: Some(mem.clone()),
                    code: "LOCAL_DIVERGENCE".to_string(),
                    message: EngineError::LocalDivergence {
                        mem: mem.clone(),
                        remote_ref,
                    }
                    .to_string(),
                }),
            }
        }

        // --- Leg 4: the mounted mems' check rows, once per mem-repo. ---
        for gitdir in &usable {
            let mems: Vec<String> = self
                .mounts
                .iter()
                .filter_map(|m| match &m.mount.storage {
                    MountStorage::GitBranch { gitdir: g, .. } if g == gitdir => {
                        Some(m.mount.mem.clone())
                    }
                    _ => None,
                })
                .collect();
            if mems.is_empty() {
                continue;
            }
            let mem_refs: Vec<&str> = mems.iter().map(String::as_str).collect();
            let merged = self.import_checks(&hook, gitdir, remote, &mem_refs)?;
            outcome.checks_imported += merged.appended;
            outcome.checks_refused.extend(merged.refused);
        }

        outcome.quarantined = self
            .quarantined
            .iter()
            .map(|q| QuarantinedAfterPull {
                mem: q.mount.mem.clone(),
                code: q.reason_code.clone(),
                message: q.reason_message.clone(),
            })
            .collect();
        Ok(outcome)
    }

    /// The mem-repos this workspace keeps git-branch mems in, each once:
    /// those of the mounted mems, then those of the quarantined ones (a
    /// mem quarantined because its schema lives only on the remote is
    /// still in its mem-repo), and, when no mount names one, the
    /// workspace's own `mem-repo/` as `memstead mem-repo init` creates
    /// it, so a workspace with no mem yet can still be wired to a remote
    /// and restored from it.
    fn workspace_gitdirs(&self) -> Vec<std::path::PathBuf> {
        let mut gitdirs: Vec<std::path::PathBuf> = Vec::new();
        let storages = self
            .mounts
            .iter()
            .map(|m| &m.mount.storage)
            .chain(self.quarantined.iter().map(|q| &q.mount.storage));
        for storage in storages {
            if let MountStorage::GitBranch { gitdir, .. } = storage
                && !gitdirs.contains(gitdir)
            {
                gitdirs.push(gitdir.clone());
            }
        }
        if gitdirs.is_empty()
            && let Some(root) = self.workspace_root.as_ref()
        {
            let default = root.join("mem-repo").join(".git");
            if default.is_dir() {
                gitdirs.push(default);
            }
        }
        gitdirs
    }

    /// Merge the remote's schema-and-config ref into the local one when
    /// their histories diverged and no file changed on both sides: a
    /// commit with both parents, the ref moved onto it compare-and-set
    /// against the local tip the merge was computed on. `Err` carries
    /// the files both sides changed; then nothing is written or moved.
    fn merge_config_ref(
        &self,
        hook: &crate::engine::GitBranchOps,
        gitdir: &std::path::Path,
        local_ref: &str,
        remote_ref: &str,
        remote: &str,
    ) -> Result<Result<crate::ops::PulledRef, Option<Vec<String>>>, EngineError> {
        let local = (hook.resolve_ref)(gitdir, local_ref)
            .map_err(EngineError::Backend)?
            .ok_or_else(|| {
                EngineError::Backend(BackendError::Other(format!("{local_ref} vanished")))
            })?;
        let theirs = (hook.resolve_ref)(gitdir, remote_ref)
            .map_err(EngineError::Backend)?
            .ok_or_else(|| {
                EngineError::Backend(BackendError::Other(format!("{remote_ref} vanished")))
            })?;
        let ctx = self.commit_context(Some("pull_all"), crate::vcs::Actor::Cli, None, None);
        let message = crate::vcs::format_commit_message(
            &format!("memstead: merge schema-and-config ref from {remote}"),
            &ctx,
        );
        match (hook.merge_disjoint)(gitdir, &local, &theirs, &message)
            .map_err(EngineError::Backend)?
        {
            crate::engine::DisjointMerge::Overlap { paths } => Ok(Err(Some(paths))),
            crate::engine::DisjointMerge::Unrelated => Ok(Err(None)),
            crate::engine::DisjointMerge::Merged { commit } => {
                (hook.update_ref)(
                    gitdir,
                    local_ref,
                    &commit,
                    crate::engine::RefPrevious::At(&local),
                )
                .map_err(EngineError::Backend)?;
                Ok(Ok(crate::ops::PulledRef {
                    ref_name: local_ref.to_string(),
                    mem: None,
                    previous_sha: local,
                    new_sha: commit,
                }))
            }
        }
    }

    /// Fast-forward `local_ref` to what `remote_ref` points at, the
    /// ancestry tested first. A local ref that does not exist is
    /// created (a fast-forward from nothing).
    fn fast_forward_ref(
        hook: &crate::engine::GitBranchOps,
        gitdir: &std::path::Path,
        local_ref: &str,
        remote_ref: &str,
        replace_empty_seed: bool,
    ) -> Result<FastForward, EngineError> {
        let Some(remote_sha) =
            (hook.resolve_ref)(gitdir, remote_ref).map_err(EngineError::Backend)?
        else {
            return Ok(FastForward::NotOnRemote);
        };
        // The move is pinned to the local tip the decision was made on, so
        // a commit that lands in between fails the move instead of being
        // dropped from the branch. A lost race decides again on the new
        // tip, which then usually reads as local-ahead or diverged.
        let mut attempt = 0;
        loop {
            let local_sha = (hook.resolve_ref)(gitdir, local_ref).map_err(EngineError::Backend)?;
            if let Some(l) = &local_sha {
                if *l == remote_sha {
                    return Ok(FastForward::InSync);
                }
                let fast_forward =
                    (hook.is_ancestor)(gitdir, l, &remote_sha).map_err(EngineError::Backend)?;
                let local_ahead = !fast_forward
                    && (hook.is_ancestor)(gitdir, &remote_sha, l).map_err(EngineError::Backend)?;
                if local_ahead {
                    return Ok(FastForward::LocalAhead);
                }
                let replaceable_seed = !fast_forward
                    && replace_empty_seed
                    && (hook.is_empty_root)(gitdir, l).map_err(EngineError::Backend)?;
                if !fast_forward && !replaceable_seed {
                    return Ok(FastForward::Diverged);
                }
            }
            let previous = match &local_sha {
                Some(l) => crate::engine::RefPrevious::At(l),
                None => crate::engine::RefPrevious::Absent,
            };
            match (hook.update_ref)(gitdir, local_ref, &remote_sha, previous) {
                Ok(()) => {
                    return Ok(FastForward::Moved {
                        previous: local_sha.unwrap_or_default(),
                        new: remote_sha,
                    });
                }
                Err(e) => {
                    let now =
                        (hook.resolve_ref)(gitdir, local_ref).map_err(EngineError::Backend)?;
                    attempt += 1;
                    if now == local_sha || attempt == 3 {
                        return Err(EngineError::Backend(e));
                    }
                }
            }
        }
    }

    /// Re-read a mounted mem's config and re-resolve its schema pin
    /// against the current catalogue, the boot resolver's order. Used
    /// after the schema-and-config ref moved: a pin another clone
    /// switched must govern what this engine validates next. A pin that
    /// no longer resolves leaves the mem's current schema in place and
    /// returns the typed refusal.
    fn rebind_schema_from_config(&mut self, mem: &str) -> Result<(), EngineError> {
        let Some(idx) = self.mounts.iter().position(|m| m.mount.mem == mem) else {
            return Ok(());
        };
        let mem_config = self.mounts[idx]
            .backend
            .read_mem_config()
            .ok()
            .flatten()
            .and_then(|bytes| {
                let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
                memstead_schema::config::parse_mem_config(&value).ok()
            });
        let Some(pin) = self.mounts[idx]
            .mount
            .migration_target
            .clone()
            .or_else(|| mem_config.as_ref().and_then(|c| c.schema.clone()))
            .or_else(|| self.mounts[idx].mount.schema.clone())
        else {
            return Ok(());
        };
        let catalogue: Vec<std::sync::Arc<memstead_schema::Schema>> = self
            .workspace_schemas
            .iter()
            .cloned()
            .chain(self.builtin_schemas.iter().cloned())
            .collect();
        let schema = crate::engine::SchemaResolver::new(&catalogue)
            .resolve(&pin)
            .map_err(|sources| self.unresolved_pin(Some(mem), &pin, sources))?;
        let unchanged = self
            .schemas
            .get(mem)
            .is_some_and(|current| current.id() == schema.id());
        if mem_config.is_some() {
            self.mounts[idx].mem_config = mem_config;
        }
        if !unchanged {
            self.schemas_insert(mem.to_string(), schema);
        }
        Ok(())
    }

    /// Configure (or re-point) a named remote on the workspace's
    /// mem-repo, so `fetch` / `pull` / `push` have somewhere to go.
    /// Upsert semantics — safe to re-run with a new URL. The mem-repo
    /// is shared by every git-branch mount, so the op is
    /// workspace-level: any git-branch mount locates it; refuses
    /// `INVALID_INPUT` when the workspace has none.
    pub fn remote_add(
        &self,
        name: &str,
        url: &str,
    ) -> Result<crate::ops::RemoteAddOutcome, EngineError> {
        // Both values become git subprocess arguments — refuse shapes
        // that would parse as flags.
        if name.is_empty() || name.starts_with('-') || url.is_empty() || url.starts_with('-') {
            return Err(EngineError::InvalidInput(format!(
                "remote name and url must be non-empty and must not start with '-' \
                 (got name '{name}', url '{url}')",
            )));
        }
        let gitdir = self.workspace_gitdirs().into_iter().next().ok_or_else(|| {
            EngineError::InvalidInput(
                "no mem-repo in this workspace — `remote-add` requires a mem-repo workspace"
                    .to_string(),
            )
        })?;
        let hook = self.git_branch_ops.ok_or_else(|| {
            EngineError::Backend(BackendError::Other(
                "git-branch remote_add hook not installed (git-branch ops not wired)".to_string(),
            ))
        })?;
        (hook.remote_add)(&gitdir, name, url).map_err(EngineError::Backend)
    }

    /// Pre-merge schema validation pass: walks every `.md` blob at
    /// `ref_name` and runs `parse_entries` with the mem's pinned
    /// schema. Returns `Ok(())` when the tree is schema-clean;
    /// returns `EngineError::SchemaViolationInFetch` with the list of
    /// per-entity violation messages otherwise. The validation is
    /// strict on parse-time errors — any `(path, error)` pair from
    /// `parse_entries` triggers a refusal.
    ///
    /// `ref_name` is the prospective state (a `refs/remotes/*` ref
    /// for pull, `refs/heads/*` for push). The engine layer maps the
    /// returned error into the surface code it needs
    /// (`SCHEMA_VIOLATION_IN_FETCH` for pull, `LOCAL_INVALID_STATE`
    /// for push).
    fn validate_ref_against_schema(
        &self,
        hook: &crate::engine::GitBranchOps,
        gitdir: &std::path::Path,
        mem: &str,
        ref_name: &str,
    ) -> Result<(), EngineError> {
        // The REF first, then the schema. A branch that does not exist is the
        // clearer answer, and asking for the schema first turned "that branch
        // is not there" into "the schema pin did not resolve", which is true
        // of a quarantined mem and tells the reader nothing about why their
        // push failed (04/05).
        let blobs = Self::read_ref_blobs(hook, gitdir, ref_name)?;
        let schema = self
            .schemas
            .get(mem)
            .ok_or_else(|| EngineError::SchemaNotFound {
                mem: mem.to_string(),
                pin: "<missing engine-side resolution>".to_string(),
                // Internal invariant breach (an already-resolved schema
                // absent from the per-mem map), not a source-resolution
                // failure — no per-source diagnostics apply.
                sources: Vec::new(),
                install_hint: None,
            })?
            .clone();
        Self::validate_blobs_against_schema(mem, ref_name, blobs, schema.as_ref())
    }

    /// The same whole-tree validation `pull` runs before it moves a
    /// pointer, for a mem that is not mounted yet: the caller resolved
    /// the schema itself (a fork validates the fetched source tree
    /// against the source's pin before the mount exists). Refuses with
    /// `SCHEMA_VIOLATION_IN_FETCH`, the pull path's code.
    pub(crate) fn validate_ref_with_schema(
        hook: &crate::engine::GitBranchOps,
        gitdir: &std::path::Path,
        mem: &str,
        ref_name: &str,
        schema: &memstead_schema::Schema,
    ) -> Result<(), EngineError> {
        let blobs = Self::read_ref_blobs(hook, gitdir, ref_name)?;
        Self::validate_blobs_against_schema(mem, ref_name, blobs, schema)
    }

    /// Every `.md` blob at `ref_name`; an absent ref is `UNKNOWN_REF`.
    fn read_ref_blobs(
        hook: &crate::engine::GitBranchOps,
        gitdir: &std::path::Path,
        ref_name: &str,
    ) -> Result<Vec<(String, String)>, EngineError> {
        (hook.read_tree)(gitdir, ref_name).map_err(|e| match e {
            BackendError::Other(msg) if msg.starts_with("UNKNOWN_REF:") => {
                EngineError::UnknownRef(msg.trim_start_matches("UNKNOWN_REF:").trim().to_string())
            }
            other => EngineError::Backend(other),
        })
    }

    /// The permissive parse plus the strict per-entity pass over the
    /// blobs of one ref, against one schema.
    fn validate_blobs_against_schema(
        mem: &str,
        ref_name: &str,
        blobs: Vec<(String, String)>,
        schema: &memstead_schema::Schema,
    ) -> Result<(), EngineError> {
        let mut source_entries: Vec<crate::entity::source::SourceEntry> = Vec::new();
        for (rel_path, content) in blobs {
            source_entries.push(crate::entity::source::SourceEntry {
                relative_path: rel_path.clone(),
                source_path: std::path::PathBuf::from(rel_path),
                content,
            });
        }

        // First pass: permissive parse via the engine's loader so we
        // can build Entity values for the strict validator. The
        // loader silently absorbs frontmatter / title / section
        // drift; the strict pass below is what catches it.
        let load_result =
            crate::entity::loader::parse_entries(source_entries.clone(), Vec::new(), mem, schema);
        let mut violations: Vec<String> = load_result
            .errors
            .iter()
            .map(|(path, msg)| format!("{}: {msg}", path.display()))
            .collect();

        // Strict per-entity validator: enforces "looks like a mem
        // entity" invariants (frontmatter shape, title presence,
        // required sections, unknown sections, relationship syntax,
        // wiki-link shape) that the permissive loader doesn't refuse.
        // Re-runs against the same source bytes so unparseable
        // frontmatter surfaces here even when the loader's tolerant
        // path produces an Entity stub.
        let entities_by_path: std::collections::HashMap<String, &crate::entity::Entity> =
            load_result
                .entities
                .iter()
                .map(|p| (p.entity.file_path.clone(), &p.entity))
                .collect();
        for source in &source_entries {
            let Some(entity) = entities_by_path.get(&source.relative_path) else {
                continue;
            };
            let type_def = match schema.get_type(&entity.entity_type) {
                Some(t) => t,
                None => {
                    violations.push(format!(
                        "{}: unknown entity_type '{}' in schema",
                        source.relative_path, entity.entity_type,
                    ));
                    continue;
                }
            };
            if let Err(e) = crate::validator::strict::validate_strict(
                &source.content,
                entity,
                type_def.as_ref(),
                &source.relative_path,
            ) {
                violations.push(format!("{}: {e}", source.relative_path));
            }
        }

        if violations.is_empty() {
            Ok(())
        } else {
            Err(EngineError::SchemaViolationInFetch {
                mem: mem.to_string(),
                ref_name: ref_name.to_string(),
                violations,
            })
        }
    }

    /// Reset a mem's branch pointer to `target_sha`. The only
    /// engine surface that moves a branch pointer over existing
    /// commits — every other mutation appends. Refuses if any commit
    /// that would be discarded by the reset is already reachable from
    /// a `refs/remotes/*` ref (the engine's definition of "pushed").
    ///
    /// `target_sha` accepts anything `gix::rev_parse_single` admits:
    /// a SHA, an abbreviated SHA, a branch name, a tag. The branch
    /// itself (the mount's declared branch) must exist.
    ///
    /// Refusal codes:
    /// - [`EngineError::UnknownMem`] (`UNKNOWN_MEM`)
    /// - [`EngineError::UnknownRef`] (`UNKNOWN_REF`) — branch or
    ///   target ref does not resolve.
    /// - [`EngineError::PushedCommitsProtected`]
    ///   (`PUSHED_COMMITS_PROTECTED`) — at least one discarded commit
    ///   is pushed. The error carries the offending SHAs verbatim.
    /// - [`EngineError::InvalidInput`] (`INVALID_INPUT`) — mem is
    ///   folder / archive-backed (history rewriting only makes sense
    ///   for git-branch mounts).
    ///
    /// Emits a [`crate::engine::events::MemChangedEvent`] on
    /// success when the SHA actually changed; the reset's effect is
    /// observable through the same change-event surface every commit
    /// flows through. Engine's cached `last_known_head` for the
    /// affected mount is rewound to the new SHA so the next drift
    /// probe doesn't flag the reset as a sibling-writer surprise.
    pub fn branch_reset(
        &mut self,
        mem: &str,
        target_sha: &str,
        expected_head: Option<&str>,
    ) -> Result<crate::ops::BranchResetOutcome, EngineError> {
        // A branch move waits for a write in progress in any mem (a
        // delete elsewhere may have read a reference the move removes);
        // the subject may be unreadable. Under a proposal merge's own
        // lock this is a nested acquisition and takes nothing more.
        let (_write_lock, _) = self.lock_workspace_for_mem_operation(mem)?;
        let mount_idx = self
            .mounts
            .iter()
            .position(|m| m.mount.mem == mem)
            .ok_or_else(|| self.unknown_mem_error(mem))?;

        // History rewriting is a write — read-only and archive mounts
        // refuse before any dispatch (parity with the mutation surface).
        if self.mounts[mount_idx].mount.capability != crate::workspace::MountCapability::Write {
            return Err(EngineError::ReadOnlyMount(mem.to_string()));
        }

        let outcome = match &self.mounts[mount_idx].mount.storage {
            MountStorage::Folder { .. } | MountStorage::Archive { .. } | MountStorage::InMemory => {
                return Err(EngineError::NotGitBacked {
                    mem: Some(mem.to_string()),
                    operation: "memstead_branch_reset".to_string(),
                });
            }
            MountStorage::GitBranch { gitdir, branch } => match self.git_branch_ops.as_ref() {
                Some(hook) => (hook.branch_reset)(gitdir, branch, target_sha, expected_head)
                    .map_err(|e| match e {
                        BackendError::Other(msg) if msg.starts_with("UNKNOWN_REF:") => {
                            let raw = msg.trim_start_matches("UNKNOWN_REF:").trim().to_string();
                            EngineError::UnknownRef(raw)
                        }
                        BackendError::Other(msg) if msg.starts_with("EXPECTED_HEAD_MISMATCH:") => {
                            let current = msg
                                .trim_start_matches("EXPECTED_HEAD_MISMATCH:")
                                .trim()
                                .to_string();
                            EngineError::BranchResetHeadMoved {
                                mem: mem.to_string(),
                                expected: expected_head.unwrap_or_default().to_string(),
                                current,
                            }
                        }
                        BackendError::Other(msg)
                            if msg.starts_with("PUSHED_COMMITS_PROTECTED:") =>
                        {
                            let payload =
                                msg.trim_start_matches("PUSHED_COMMITS_PROTECTED:").trim();
                            let pushed_shas = payload
                                .split(',')
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect();
                            EngineError::PushedCommitsProtected {
                                mem: mem.to_string(),
                                target_sha: target_sha.to_string(),
                                pushed_shas,
                            }
                        }
                        other => EngineError::Backend(other),
                    })?,
                None => {
                    return Err(EngineError::Backend(BackendError::Other(
                        "git-branch branch_reset hook not installed (git-branch ops not wired)"
                            .to_string(),
                    )));
                }
            },
        };

        // Rewind the engine's cached HEAD so subsequent drift probes
        // don't surface MEM_RELOADED for the reset we just made.
        // Then emit a change event so subscribers see the transition
        // (skipping the no-op case where previous == new).
        if outcome.previous_sha != outcome.new_sha {
            // The store serves the tree the branch was reset to; a reload
            // that fails leaves the view marked stale, so no write lands
            // from the discarded commits' contents.
            let _ = self.adopt_moved_head(mount_idx, mem, &outcome.new_sha);
            let event = crate::engine::events::MemChangedEvent {
                mem: mem.to_string(),
                head: outcome.new_sha.clone(),
                previous: outcome.previous_sha.clone(),
                // n_commits stays at 1 for reset events. The wire
                // shape is the same `MemChangedEvent` consumers
                // already key on; semantics: "the head moved by this
                // operation". Replay-aware consumers branch on the
                // commit-vs-reset distinction by inspecting the
                // produced commit (a reset's new head is an existing
                // commit, not a freshly minted one).
                n_commits: 1,
            };
            self.emit_mem_changed(&event);
        }
        Ok(outcome)
    }

    /// Cross-mem references that a reset of `mem` to `target_sha` would
    /// strand: incoming edges from entities in *other* mems whose target
    /// exists at the current head but would not exist at the target
    /// commit — entities created after the target, or renamed to their
    /// current id after it (the reset re-materialises the old id, so
    /// references to the new id dangle either way).
    ///
    /// A read — computes against the live store and the commit history,
    /// moves nothing. The human surface calls this fresh at
    /// confirmation-dialog time and warns before `branch_reset`. Sorted
    /// (from_id, to_id, rel_type) for stable rendering.
    ///
    /// Refusals mirror `changes_since`: `UnknownMem`, `InvalidCursor`
    /// for an unresolvable `target_sha`, `InvalidInput` for
    /// non-git-backed mounts.
    pub fn branch_reset_stranded_refs(
        &self,
        mem: &str,
        target_sha: &str,
    ) -> Result<Vec<crate::ops::StrandedCrossMemRef>, EngineError> {
        use crate::ops::ChangeEnvelope;

        let report = self.changes_since(mem, target_sha, None)?;
        let mut discarded: std::collections::HashSet<String> = std::collections::HashSet::new();
        for change in &report.changes {
            match change {
                ChangeEnvelope::Added { id, .. } => {
                    discarded.insert(id.to_string());
                }
                ChangeEnvelope::Renamed { to_id, .. } => {
                    discarded.insert(to_id.to_string());
                }
                ChangeEnvelope::Updated { .. } | ChangeEnvelope::Removed { .. } => {}
            }
        }
        if discarded.is_empty() {
            return Ok(Vec::new());
        }

        let mut stranded: Vec<crate::ops::StrandedCrossMemRef> = self
            .store
            .all_entities()
            .filter(|e| e.mem != mem)
            .flat_map(|e| {
                e.relationships
                    .iter()
                    .filter(|r| discarded.contains(&r.target.to_string()))
                    .map(|r| crate::ops::StrandedCrossMemRef {
                        from_id: e.id.to_string(),
                        from_mem: e.mem.clone(),
                        to_id: r.target.to_string(),
                        rel_type: r.rel_type.clone(),
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        stranded.sort_by(|a, b| {
            (&a.from_id, &a.to_id, &a.rel_type).cmp(&(&b.from_id, &b.to_id, &b.rel_type))
        });
        Ok(stranded)
    }

    /// Two-ref structural diff. Produces a per-entity [`crate::ops::Diff`]
    /// comparing the trees at `ref_a` and `ref_b` for the named
    /// mem's storage. Folder and archive backends carry no git
    /// refs and refuse via [`EngineError::InvalidInput`]; the
    /// git-branch backend routes through [`GitBranchOps::diff`] when
    /// the git-branch ops are wired.
    ///
    /// `mem` selects the storage context (the gitdir, for
    /// git-branch mounts). Each of `ref_a` / `ref_b` names the empty
    /// tree, or is anchored in the history of a mem this workspace
    /// mounts in that git directory (the named mem, or a mounted peer,
    /// which is what keeps a diff across mems working by the peer's
    /// branch name): at such a mem's branch by name, at `HEAD`, which
    /// means this mem's declared branch, or at a commit hash of those
    /// histories, full or abbreviated, with `~n` and `^n` parent steps
    /// from there. No other revision syntax is read.
    ///
    /// A git directory can hold mems the workspace does not mount. A
    /// ref anchored in one of them (its branch by name, a hash out of
    /// its history, a form that starts at its branch and walks into a
    /// mounted history, as a fork's does) refuses `UNKNOWN_REF` exactly
    /// as a ref that names nothing does, and no object outside the
    /// mounted histories is read to tell: what the workspace does not
    /// mount does not exist for its callers, not even by name.
    ///
    /// Refusal codes:
    /// - [`EngineError::UnknownMem`] (`UNKNOWN_MEM`) — no mount
    ///   for `mem`.
    /// - [`EngineError::UnknownRef`] (`UNKNOWN_REF`) — either ref
    ///   names no commit in the history of a mem this workspace
    ///   mounts in the git directory.
    /// - [`EngineError::RenameSimilarityOutOfRange`] (`INVALID_INPUT`)
    ///   — `config.rename_similarity` outside `[0.1, 1.0]`.
    /// - [`EngineError::InvalidInput`] (`INVALID_INPUT`) — mem is
    ///   folder or archive-backed (no refs to diff).
    pub fn diff(
        &self,
        mem: &str,
        ref_a: &str,
        ref_b: &str,
        config: Option<crate::ops::DiffConfig>,
    ) -> Result<crate::ops::Diff, EngineError> {
        let m = self.find_mount(mem)?;
        let config = config.unwrap_or_default();

        if config.rename_similarity < crate::ops::RENAME_SIMILARITY_MIN
            || config.rename_similarity > crate::ops::RENAME_SIMILARITY_MAX
        {
            return Err(EngineError::RenameSimilarityOutOfRange {
                requested: config.rename_similarity,
                allowed_min: crate::ops::RENAME_SIMILARITY_MIN,
                allowed_max: crate::ops::RENAME_SIMILARITY_MAX,
            });
        }

        match &m.mount.storage {
            MountStorage::Folder { .. } | MountStorage::Archive { .. } | MountStorage::InMemory => {
                Err(EngineError::NotGitBacked {
                    mem: Some(mem.to_string()),
                    operation: "memstead_diff".to_string(),
                })
            }
            MountStorage::GitBranch { gitdir, branch } => match self.git_branch_ops.as_ref() {
                Some(hook) => {
                    let readable = self.branches_mounted_in(gitdir, branch);
                    (hook.diff)(gitdir, branch, &readable, mem, ref_a, ref_b, &config).map_err(
                        |e| match e {
                            // Map the standard backend-side "ref not found" shape into the
                            // typed engine-level refusal. The git-branch dispatcher uses
                            // `BackendError::Other` with a leading marker so the engine can
                            // recover the typed code without re-parsing the message.
                            BackendError::Other(msg) if msg.starts_with("UNKNOWN_REF:") => {
                                let raw = msg.trim_start_matches("UNKNOWN_REF:").trim().to_string();
                                EngineError::UnknownRef(raw)
                            }
                            other => EngineError::Backend(other),
                        },
                    )
                }
                None => Err(EngineError::Backend(BackendError::Other(
                    "git-branch diff hook not installed (git-branch ops not wired)".to_string(),
                ))),
            },
        }
    }
}

impl Engine {
    /// The declared branches of the other mems this workspace mounts in
    /// `gitdir`, under either capability: the histories a ref given to
    /// a read verb may lie in beside the named mem's own (`own`).
    fn branches_mounted_in(&self, gitdir: &std::path::Path, own: &str) -> Vec<String> {
        let canonical = |p: &std::path::Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let here = canonical(gitdir);
        self.mounts
            .iter()
            .filter_map(|m| match &m.mount.storage {
                MountStorage::GitBranch { gitdir, branch }
                    if branch != own && canonical(gitdir) == here =>
                {
                    Some(branch.clone())
                }
                _ => None,
            })
            .collect()
    }
}

/// Anything that hands out an [`Engine`]: the engine itself, a mutable
/// borrow, a boxed engine, or a mutex guard. What [`OperationScope`]
/// wraps.
pub trait EngineHandle {
    fn engine(&self) -> &Engine;
    fn engine_mut(&mut self) -> &mut Engine;
}

impl EngineHandle for Engine {
    fn engine(&self) -> &Engine {
        self
    }
    fn engine_mut(&mut self) -> &mut Engine {
        self
    }
}

impl EngineHandle for &mut Engine {
    fn engine(&self) -> &Engine {
        self
    }
    fn engine_mut(&mut self) -> &mut Engine {
        self
    }
}

impl EngineHandle for Box<Engine> {
    fn engine(&self) -> &Engine {
        self
    }
    fn engine_mut(&mut self) -> &mut Engine {
        self
    }
}

impl EngineHandle for std::sync::MutexGuard<'_, Engine> {
    fn engine(&self) -> &Engine {
        self
    }
    fn engine_mut(&mut self) -> &mut Engine {
        self
    }
}

/// The scope of one operation against the engine, and the only way
/// the reload-before-operation notices reach a response.
///
/// [`Engine::reload_if_stale`] runs before every operation and, when
/// it reloaded a mem a sibling had advanced, records a
/// [`crate::ops::MemChangedNotice`] describing the delta. Until
/// 2026-09-11 those notices accumulated on the engine and every
/// response builder had to remember to drain them, or the next
/// operation's response carried a notice that was not its own (the
/// hazard the old drain's doc comment named, guarded by convention at
/// some fifty call sites). Now the notices belong to a scope: opening
/// one ([`OperationScope::begin`]) discards whatever an unscoped
/// caller left behind, [`OperationScope::finish`] hands the notices
/// out as a value together with the engine handle, and dropping a
/// scope without finishing discards them. No operation can inherit
/// another operation's notice, and there is no method on the engine
/// that hands accumulated notices out on demand.
///
/// The scope derefs to the engine, so a handler uses it exactly as it
/// used the engine handle before.
#[must_use = "an operation scope hands its notices out through `finish`; dropping it discards them"]
pub struct OperationScope<G: EngineHandle> {
    inner: Option<G>,
}

impl<G: EngineHandle> OperationScope<G> {
    /// Open the scope: whatever notices an unscoped caller left on the
    /// engine are discarded first, so this operation starts clean.
    pub fn begin(handle: G) -> Self {
        Self::begin_as(handle, crate::engine::callers::CallerKey::default())
    }

    /// Open the scope for a named caller. The notices this operation
    /// hands out describe what moved in each mem since that caller last
    /// saw it, including what another caller wrote through this same
    /// engine ([`crate::engine::callers`]). A surface with one caller
    /// uses [`Self::begin`].
    pub fn begin_as(mut handle: G, caller: crate::engine::callers::CallerKey) -> Self {
        let engine = handle.engine_mut();
        engine.pending_mem_changed.clear();
        engine.set_current_caller(caller);
        Self {
            inner: Some(handle),
        }
    }

    /// Close the scope: the engine handle comes back together with the
    /// notices this operation recorded for its caller, in order. A
    /// dropped scope hands out nothing; what its caller was not told by
    /// a reload of that operation, it is told on a later one.
    pub fn finish(mut self) -> (G, Vec<crate::ops::MemChangedNotice>) {
        let mut handle = self
            .inner
            .take()
            .expect("an operation scope is finished at most once");
        // An operation that reloaded nothing still tells its caller
        // what other callers wrote through this engine.
        handle.engine_mut().bring_caller_up_to_date();
        let notices = std::mem::take(&mut handle.engine_mut().pending_mem_changed);
        handle.engine_mut().close_caller_scope();
        (handle, notices)
    }
}

impl<G: EngineHandle> std::ops::Deref for OperationScope<G> {
    type Target = Engine;
    fn deref(&self) -> &Engine {
        self.inner
            .as_ref()
            .expect("an operation scope holds its engine until finished")
            .engine()
    }
}

impl<G: EngineHandle> std::ops::DerefMut for OperationScope<G> {
    fn deref_mut(&mut self) -> &mut Engine {
        self.inner
            .as_mut()
            .expect("an operation scope holds its engine until finished")
            .engine_mut()
    }
}

impl<G: EngineHandle> Drop for OperationScope<G> {
    fn drop(&mut self) {
        if let Some(handle) = self.inner.as_mut() {
            handle.engine_mut().pending_mem_changed.clear();
            handle.engine_mut().close_caller_scope();
        }
    }
}

#[cfg(test)]
mod remote_status_source_scan;
#[cfg(test)]
mod tests;
