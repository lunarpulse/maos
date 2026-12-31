#![forbid(unsafe_code)]

//! Story 23-5 (D-23-5-05, -10, -12, -22) — what an authenticated A2A peer may do on this
//! Host, and the only way a peer's request reaches a directed task.
//!
//! The listener (`maos-a2a-http`) authenticates a caller to an operator peer NAME and parses
//! the request. It then calls [`A2aAuthority::authorize`], which runs the SHARED consent
//! entry [`A2ARouterCore::admit_external`] (the same granter / expiry / fail-closed /
//! accept-allowlist-with-rupture chain the cohort intake runs; TOFU, boot nonce and the
//! cohort verdict never run) against the operator's `[[host.a2a.peer]]` intents for that
//! alias. Only a successful `authorize` yields an [`Authorized`] — the capability every
//! other method requires — so there is no path to a task that skips consent.
//!
//! The authority never gives a peer the operator's authority: tasks are minted with origin
//! `a2a` and actor = the peer name, carry no assertion, are bounded by their own quotas, and
//! are read back only by the peer that submitted them ([`DirectedTasks::get_for_peer`]).

use crate::directed_task::{AcceptError, Accepted, DirectedTasks, Outside, TaskRecord};
use crate::host_a2a::{A2aHostConfig, INTENT_CANCEL, INTENT_READ, INTENT_SEND, PEER_INTENTS};
use crate::reach_authority::{ReachAuthority, ReachFace};
use maos_a2a_core::cohort::ConsentRuptureSink;
use maos_a2a_core::{ConsentAllowlists, ConsentRefusalKind};
use std::sync::Arc;

/// Why the authority refused. None of these minted a task id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityRefusal {
    /// The name is not a configured peer (authentication should have prevented this):
    /// nothing is journaled.
    UnknownPeer,
    /// The alias is not a well-formed public alias: nothing is journaled, so a malformed
    /// string never reaches a row. (A denial row for a well-formed alias does carry that
    /// alias, `[a-z0-9-]` and at most 63 characters, and a task's reply row echoes what the
    /// Spirit's answer contains.)
    MalformedAlias,
    /// The intent is not one of the three A2A intents (a programming error in the caller).
    UnsupportedIntent,
    /// The shared consent chain refused (alias not exposed, intent not granted, ...). For
    /// [`ConsentRefusalKind::Denied`] the rupture row was written first.
    Consent(ConsentRefusalKind),
    /// The [`Authorized`] presented was granted for a different intent.
    WrongIntent,
    /// The task store could not be read (fenced, unreadable, key down): a read is never answered as
    /// "no such task" (Story 43.3).
    StoreUnavailable,
}

/// A request that passed the shared consent entry. Only [`A2aAuthority::authorize`] makes
/// one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authorized {
    peer: String,
    spirit: String,
    intent: &'static str,
}

/// The outcome of `CancelTask` (D-23-5-20 A: 22-4 has no cancel).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelOutcome {
    /// The caller owns the task and 22-4 cannot cancel it (`TaskNotCancelableError`).
    NotCancelable,
    /// Absent or not the caller's: indistinguishable (`TaskNotFoundError`).
    NotFound,
}

pub struct A2aAuthority {
    config: Arc<A2aHostConfig>,
    reach: ReachAuthority,
    tasks: Arc<DirectedTasks>,
}

impl A2aAuthority {
    /// `rupture` is the primary Transparency Log's rupture sink (the cohort daemon's
    /// `CohortRuptureLogSink`): a denial is journaled through it before it is returned, and
    /// without a working sink a denial is `RuptureFailed`, never a silent refusal.
    pub async fn new(
        config: Arc<A2aHostConfig>,
        tasks: Arc<DirectedTasks>,
        rupture: Arc<dyn ConsentRuptureSink>,
    ) -> Self {
        Self {
            config,
            reach: ReachAuthority::new(rupture).await,
            tasks,
        }
    }

    pub fn config(&self) -> &A2aHostConfig {
        &self.config
    }

    /// Pass `peer`'s request for `intent` on `alias` through the shared consent entry.
    ///
    /// # Errors
    /// [`AuthorityRefusal`]; an `Err` has minted nothing.
    pub async fn authorize(
        &self,
        peer: &str,
        alias: &str,
        intent: &str,
    ) -> Result<Authorized, AuthorityRefusal> {
        let intent: &'static str = PEER_INTENTS
            .iter()
            .copied()
            .find(|held| *held == intent)
            .ok_or(AuthorityRefusal::UnsupportedIntent)?;
        let peer_cfg = self
            .config
            .peer(peer)
            .ok_or(AuthorityRefusal::UnknownPeer)?;
        if !is_alias(alias) {
            return Err(AuthorityRefusal::MalformedAlias);
        }
        // An alias this Host does not expose has no Spirit and no grant: it gets the empty
        // allowlist whatever the peer's config says, so the shared entry denies it and writes
        // exactly one rupture row (through the primary Transparency Log's sink) before the
        // typed refusal is returned. A peer not admitted for an exposed alias is denied the
        // same way. The wire never sees the internal code: the listener maps every
        // `Consent(_)` to one public refusal.
        let spirit = self.config.spirit_for(alias);
        let allowlists = match spirit {
            Some(_) => peer_cfg.allowlists_for(alias),
            None => ConsentAllowlists {
                send_allowlist: Vec::new(),
                accept_allowlist: Vec::new(),
            },
        };
        self.reach
            .admit(ReachFace::A2a, peer, alias, &allowlists, intent)
            .await
            .map_err(AuthorityRefusal::Consent)?;
        // Consent passed, so the peer holds a grant on `alias`, which is exposed.
        let spirit = spirit.ok_or(AuthorityRefusal::Consent(ConsentRefusalKind::Denied))?;
        Ok(Authorized {
            peer: peer.to_owned(),
            spirit: spirit.to_owned(),
            intent,
        })
    }

    fn check(auth: &Authorized, intent: &'static str) -> Result<(), AuthorityRefusal> {
        (auth.intent == intent)
            .then_some(())
            .ok_or(AuthorityRefusal::WrongIntent)
    }

    /// `SendMessage`: mint an `a2a` task for the authorized peer (blocking: journals the
    /// accept row; call off the async workers). `message_id` deduplicates per (peer, alias).
    ///
    /// # Errors
    /// `WrongIntent` if `auth` is not an `a2a-task:send` grant; otherwise the registry's
    /// typed refusal.
    pub fn send_message(
        &self,
        auth: &Authorized,
        text: &str,
        message_id: Option<&str>,
    ) -> Result<Result<Accepted, AcceptError>, AuthorityRefusal> {
        Self::check(auth, INTENT_SEND)?;
        Ok(self
            .tasks
            .accept_peer(&auth.peer, &auth.spirit, text, message_id))
    }

    /// The peer was handed the acceptance answer for `task_id` (the ordering trace's `acknowledge`).
    pub fn acknowledged(&self, task_id: &str) {
        self.tasks.acknowledged(task_id);
    }

    /// The state of a task this `a2a-task:send` grant just minted, so a blocking `SendMessage`
    /// can answer with it. It is the peer's own task on the authorized alias, else `None`;
    /// it grants no read of any other task (that needs an `a2a-task:read` grant).
    ///
    /// # Errors
    /// `WrongIntent` if `auth` is not an `a2a-task:send` grant.
    pub fn sent_task(
        &self,
        auth: &Authorized,
        task_id: &str,
    ) -> Result<Option<TaskRecord>, AuthorityRefusal> {
        Self::check(auth, INTENT_SEND)?;
        Ok(self
            .tasks
            .get_for_peer(&auth.peer, task_id)
            .map_err(|_| AuthorityRefusal::StoreUnavailable)?
            .filter(|record| record.spirit_id == auth.spirit))
    }

    /// `GetTask`: the peer's own task, else `None` (never another's, never the door's).
    ///
    /// # Errors
    /// `WrongIntent` if `auth` is not an `a2a-task:read` grant.
    pub fn get_task(
        &self,
        auth: &Authorized,
        task_id: &str,
    ) -> Result<Option<TaskRecord>, AuthorityRefusal> {
        Self::check(auth, INTENT_READ)?;
        Ok(self
            .tasks
            .get_for_peer(&auth.peer, task_id)
            .map_err(|_| AuthorityRefusal::StoreUnavailable)?
            .filter(|record| record.spirit_id == auth.spirit))
    }

    /// `ListTasks`: the peer's own in-memory tasks on this alias, newest first.
    ///
    /// # Errors
    /// `WrongIntent` if `auth` is not an `a2a-task:read` grant.
    pub fn list_tasks(&self, auth: &Authorized) -> Result<Vec<TaskRecord>, AuthorityRefusal> {
        Self::check(auth, INTENT_READ)?;
        let mut records = self
            .tasks
            .list_for_peer(&auth.peer)
            .map_err(|_| AuthorityRefusal::StoreUnavailable)?;
        records.retain(|record| record.spirit_id == auth.spirit);
        Ok(records)
    }

    /// `CancelTask`: 22-4 cannot cancel, so an owned task is `NotCancelable` and anything
    /// else `NotFound`.
    ///
    /// # Errors
    /// `WrongIntent` if `auth` is not an `a2a-task:cancel` grant.
    pub fn cancel_task(
        &self,
        auth: &Authorized,
        task_id: &str,
    ) -> Result<CancelOutcome, AuthorityRefusal> {
        Self::check(auth, INTENT_CANCEL)?;
        let owned = self
            .tasks
            .get_for_peer(&auth.peer, task_id)
            .map_err(|_| AuthorityRefusal::StoreUnavailable)?
            .is_some_and(|record| record.spirit_id == auth.spirit);
        Ok(if owned {
            CancelOutcome::NotCancelable
        } else {
            CancelOutcome::NotFound
        })
    }

    /// The word of a task one of the reads above returned (ownership is theirs to check).
    ///
    /// # Errors
    /// `StoreUnavailable` when the store or the halt history cannot answer, or a terminal word cannot be settled.
    pub fn word(&self, task_id: &str) -> Result<Outside, AuthorityRefusal> {
        match self.tasks.outside(task_id) {
            Ok(Some(outside)) => Ok(outside),
            Ok(None) => Err(AuthorityRefusal::StoreUnavailable),
            Err(error) => {
                eprintln!("maos: the outside word of task {task_id} cannot be told: {error:?}");
                Err(AuthorityRefusal::StoreUnavailable)
            }
        }
    }

    /// [`Self::word`] with the record read after it ([`DirectedTasks::told`]).
    ///
    /// # Errors
    /// `StoreUnavailable`.
    pub fn told(&self, task_id: &str) -> Result<(TaskRecord, Outside), AuthorityRefusal> {
        self.tasks
            .told(task_id)
            .ok()
            .flatten()
            .ok_or(AuthorityRefusal::StoreUnavailable)
    }

    #[cfg(feature = "online-adapters")]
    pub(crate) fn peer_completed(&self) -> &tokio::sync::Notify {
        self.tasks.peer_completed()
    }
}

/// A well-formed public alias: what `[[host.a2a.expose]]` admits.
fn is_alias(alias: &str) -> bool {
    let starts_ok = alias
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    starts_ok
        && alias.len() <= 63
        && alias
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}
