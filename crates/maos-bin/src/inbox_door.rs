//! Story 24.2 — the door's needs-you inbox projection (child of `operator_door`, so it reads the
//! door's own producer handles; it owns no state and writes nothing).
//!
//! Every producer is read through its existing read-only projection; nothing here resolves,
//! consumes or journals. A producer that is not installed or cannot be read is reported
//! `unavailable` and its rows are omitted (never a guessed empty). Rows are then filtered by the
//! verified principal's per-target, per-verb authorization BEFORE anything is serialized; an
//! unusable policy is an `Err` for the whole snapshot, never partial rows.

use super::*;
use maos_control::{InboxItem, InboxSnapshot, InboxSource, InboxVerb};

type Permit = Result<bool, ()>;

fn permit(
    admission: &crate::operator_wiring::OperatorAdmission,
    who: &OperatorPrincipal,
    command: &OperatorCommand,
) -> Permit {
    match admission.authorize(who, command) {
        Admission::Permit { .. } => Ok(true),
        Admission::Deny { .. } => Ok(false),
        Admission::Unavailable | Admission::Malformed(_) => Err(()),
    }
}

/// The verbs of one row the principal may use, or `Err` when policy cannot decide.
fn allowed(
    candidates: Vec<(InboxVerb, OperatorCommand)>,
    admission: &crate::operator_wiring::OperatorAdmission,
    who: &OperatorPrincipal,
) -> Result<Vec<InboxVerb>, ()> {
    let mut verbs = Vec::new();
    for (verb, command) in candidates {
        if permit(admission, who, &command)? {
            verbs.push(verb);
        }
    }
    Ok(verbs)
}

fn verb(verb: &'static str, args: &[&'static str]) -> InboxVerb {
    InboxVerb {
        verb,
        args: args.to_vec(),
    }
}

impl DoorInner {
    /// Build the principal's snapshot.
    pub(super) fn inbox_for(&self, principal: &OperatorPrincipal) -> Result<InboxSnapshot, ()> {
        let admission = self.admission.get().ok_or(())?;
        // Availability of the operator policy is decided FIRST, independent of any row count.
        permit(
            admission,
            principal,
            &OperatorCommand::ResolveHalt {
                spirit_id: "probe".into(),
                halt_id: "probe".into(),
                resolution: "resume".into(),
                rationale: None,
            },
        )?;
        let mut items: Vec<InboxItem> = Vec::new();
        let mut sources: Vec<(&'static str, InboxSource)> = Vec::new();
        let mut push = |class: &'static str,
                        selector: Vec<(&'static str, String)>,
                        verbs: Vec<InboxVerb>,
                        items: &mut Vec<InboxItem>| {
            if !verbs.is_empty() {
                items.push(InboxItem {
                    class,
                    selector,
                    verbs,
                });
            }
        };

        // halt — the generic registry; a budget halt is its own class and never listed here.
        let mut halt_state = InboxSource::Available;
        for id in self.halt_registry.pending_halt_ids() {
            if id
                .as_str()
                .starts_with(maos_domain::budget::BUDGET_HALT_PREFIX)
            {
                continue;
            }
            let Some(meta) = self.halt_registry.lookup_pending_metadata(&id) else {
                halt_state = InboxSource::Unavailable("incomplete_ownership");
                continue;
            };
            let command = OperatorCommand::ResolveHalt {
                spirit_id: meta.spirit_id.clone(),
                halt_id: id.as_str().to_owned(),
                resolution: "resume".into(),
                rationale: None,
            };
            let verbs = allowed(
                vec![(verb("resolve", &["resolution"]), command)],
                admission,
                principal,
            )?;
            push(
                "halt",
                vec![("spirit", meta.spirit_id), ("halt", id.as_str().to_owned())],
                verbs,
                &mut items,
            );
        }
        sources.push(("halt", halt_state));

        // skill — the reconciled queue, read-only (no migration, no journaling on read).
        let skills = (|| -> Result<Vec<String>, &'static str> {
            use maos_skill::SkillQueueStore;
            let serialization = skill_serialization();
            let _guard = serialization.lock().map_err(|_| "unreadable")?;
            let store = match self.skill_queue_path.get() {
                Some(path) => maos_skill::LocalFsSkillQueueStore::at_path(path.clone()),
                None => maos_skill::LocalFsSkillQueueStore::new().map_err(|_| "unreadable")?,
            };
            // The decision path migrates a legacy queue; a read never does, so it must say so.
            let legacy_waiting = match self.skill_scan.get() {
                Some((_, legacy)) => store.legacy_pending_at(legacy),
                None => store.legacy_pending(),
            };
            if legacy_waiting.map_err(|_| "unreadable")? {
                return Err("migration_required");
            }
            let roots = match self.skill_scan.get() {
                Some((roots, _)) => roots.clone(),
                None => maos_skill::default_search_path(),
            };
            let discovered = maos_skill::discover_skills_quiet(&roots);
            if !discovered.faults.is_empty() {
                return Err("discovery_failed");
            }
            let approvals = self
                .transparency_log
                .query_approvals(None)
                .map_err(|_| "unreadable")?;
            let queue = maos_cli::subcommands::skill_entries(
                &discovered.discovered,
                store.load().map_err(|_| "unreadable")?,
                &approvals,
            )
            .map_err(|_| "unreadable")?;
            Ok(queue
                .entries()
                .iter()
                .filter(|e| {
                    e.state == maos_skill::SkillAdmissionState::Pending && !e.entry_id.is_empty()
                })
                .map(|e| e.entry_id.clone())
                .collect())
        })();
        match skills {
            Ok(entries) => {
                for entry in entries {
                    let candidates = [true, false]
                        .map(|approve| {
                            (
                                verb(if approve { "approve" } else { "reject" }, &[]),
                                OperatorCommand::SkillDecision {
                                    entry: entry.clone(),
                                    approve,
                                    actor: String::new(),
                                },
                            )
                        })
                        .to_vec();
                    let verbs = allowed(candidates, admission, principal)?;
                    push("skill", vec![("entry", entry)], verbs, &mut items);
                }
                sources.push(("skill", InboxSource::Available));
            }
            Err(code) => sources.push(("skill", InboxSource::Unavailable(code))),
        }

        // repin — an installed store (possibly empty) is available; none installed is not.
        match self.repin.pending_healthy() {
            Some(Ok(rows)) => {
                for row in rows.into_iter().filter(|r| !r.expired) {
                    let candidates = [true, false]
                        .map(|approve| {
                            (
                                verb(if approve { "approve" } else { "reject" }, &["boot_nonce"]),
                                OperatorCommand::RepinDecision {
                                    peer: row.peer.clone(),
                                    boot_nonce: row.observed_boot_nonce,
                                    approve,
                                    actor: String::new(),
                                },
                            )
                        })
                        .to_vec();
                    let verbs = allowed(candidates, admission, principal)?;
                    push(
                        "repin",
                        vec![
                            ("peer", row.peer),
                            ("boot_nonce", row.observed_boot_nonce.to_string()),
                        ],
                        verbs,
                        &mut items,
                    );
                }
                sources.push(("repin", InboxSource::Available));
            }
            Some(Err(())) => sources.push(("repin", InboxSource::Unavailable("degraded"))),
            None => sources.push(("repin", InboxSource::Unavailable("not_installed"))),
        }

        // approval — 24.3's live unexpired pending generations.
        match self.approval_hold.get().map(|hold| hold.pending()) {
            Some(Ok(rows)) => {
                for row in rows {
                    let candidates = [true, false]
                        .map(|approve| {
                            (
                                verb(if approve { "approve" } else { "deny" }, &["intent"]),
                                OperatorCommand::ApprovalDecision {
                                    approval_id: row.id.clone(),
                                    approve,
                                    intent: "inbox".into(),
                                },
                            )
                        })
                        .to_vec();
                    let verbs = allowed(candidates, admission, principal)?;
                    push("approval", vec![("approval", row.id)], verbs, &mut items);
                }
                sources.push(("approval", InboxSource::Available));
            }
            Some(Err(_)) => sources.push(("approval", InboxSource::Unavailable("unreadable"))),
            None => sources.push(("approval", InboxSource::Unavailable("not_installed"))),
        }

        // budget — 24.6's pending halts; the ONLY verb is the budget override.
        match self.budget.get().map(|control| control.pending()) {
            Some(Ok(rows)) => {
                for row in rows {
                    let command = OperatorCommand::BudgetOverride {
                        spirit_id: row.spirit_id.clone(),
                        halt_id: row.halt_id.clone(),
                        new_limit_micro_usd: row.limit_micro_usd.saturating_add(1),
                        expected_version: row.version,
                        intent: "inbox".into(),
                    };
                    let verbs = allowed(
                        vec![(
                            verb("override", &["limit", "expected_version", "intent"]),
                            command,
                        )],
                        admission,
                        principal,
                    )?;
                    push(
                        "budget",
                        vec![
                            ("spirit", row.spirit_id),
                            ("halt", row.halt_id),
                            ("version", row.version.to_string()),
                        ],
                        verbs,
                        &mut items,
                    );
                }
                sources.push(("budget", InboxSource::Available));
            }
            Some(Err(_)) => sources.push(("budget", InboxSource::Unavailable("unreadable"))),
            None => sources.push(("budget", InboxSource::Unavailable("not_installed"))),
        }

        let order = |class: &str| maos_control::INBOX_CLASSES.iter().position(|c| *c == class);
        items.sort_by(|a, b| (order(a.class), &a.selector).cmp(&(order(b.class), &b.selector)));
        Ok(InboxSnapshot { items, sources })
    }
}
