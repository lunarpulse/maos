//! Story 37.4 — one worker per witness, beside the checkpoint cycle and never inside it.
//!
//! What an attempt does is `maos_tlog::exchange`; this module gives it a thread, a read connection of its own,
//! the adapter's write path, the journal and the one in-flight slot an export shares. A worker holds no lock
//! while a request is out, so a witness that never answers delays no append, head, export or other witness.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_tlog::exchange::{
    attempt, has_verified_line, next_wake, Ask, Attempt, Exchange, Transport, Witness,
};
use maos_tlog::offline::{self, AnswerFor, OfflineError};
use maos_tlog::since::advertised_head;
use maos_tlog::tree::Hash;
use maos_tlog::witness::SignatureVerifier;
use maos_tlog::witness_state::{register, witness, witnesses, WITNESS_TABLE_SQL};
use maos_tlog::{read_state, CycleError, CycleHost, StoreLeaves};
use rusqlite::{Connection, TransactionBehavior};

use super::checkpoint::{lock, now_ns, AdapterHost, AdapterRows};
use super::{open_log_connection, LogRole, TransparencyLogAdapter};

/// How long a worker sleeps at a time, so that a stop is seen.
const SLICE: Duration = Duration::from_millis(250);
/// How long a worker waits for the evidence store to start before it looks again.
const NOT_ACTIVE_WAIT: Duration = Duration::from_secs(1);
/// Exports waiting for one worker. An export that finds the queue full is told so.
const QUEUED_ASKS: usize = 4;
const SECOND_NS: i64 = 1_000_000_000;

/// An export asking one worker to get the current head cosigned.
pub struct WitnessAsk {
    asked: Instant,
    reply: SyncSender<Attempt>,
}

/// How an export reaches one worker, and how long it waits for it.
pub(super) struct Mailbox {
    name: String,
    asks: SyncSender<WitnessAsk>,
    export_wait: Duration,
}

/// The witnesses this process is configured with, and the check of their lines. Whether a head is externally
/// witnessed is decided here and nowhere else: a line counts when it verifies under a configured key over the
/// head's own text. A signer name on a line counts for nothing.
pub(super) struct WitnessConfig {
    witnesses: Vec<Witness>,
    verifier: Arc<dyn SignatureVerifier + Send + Sync>,
}

impl WitnessConfig {
    fn carries(&self, note: &str, name: &str) -> bool {
        self.witnesses
            .iter()
            .filter(|witness| witness.name == name)
            .any(|witness| has_verified_line(note, witness, &*self.verifier))
    }

    fn carries_any(&self, note: &str) -> bool {
        self.witnesses
            .iter()
            .any(|witness| has_verified_line(note, witness, &*self.verifier))
    }
}

/// What an export learned from one witness within its wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WitnessRefresh {
    pub name: String,
    /// `None`: nothing arrived within the wait.
    pub attempt: Option<Attempt>,
}

impl WitnessRefresh {
    /// Whether the answer is about `head`: the head its last POST carried.
    #[must_use]
    pub fn is_for(&self, head: (u64, Hash)) -> bool {
        self.attempt
            .as_ref()
            .is_some_and(|attempt| attempt.posted == Some(head))
    }
}

/// The last attempt of a worker: an ask that arrived while it was out takes its answer.
struct Done {
    finished: Instant,
    attempt: Attempt,
}

impl TransparencyLogAdapter {
    /// The queue on which the worker of `name` receives export asks. Registered before the thread starts.
    pub fn witness_mailbox(&self, name: &str, export_wait: Duration) -> Receiver<WitnessAsk> {
        let (asks, receive) = sync_channel(QUEUED_ASKS);
        lock(&self.checkpoint_rt.witnesses).push(Mailbox {
            name: name.to_owned(),
            asks,
            export_wait,
        });
        receive
    }

    /// The witnesses this process holds: the ones a head can be externally witnessed by. Nothing else counts, in
    /// the status, an export summary or an inclusion proof. Set at the Host's start and by an offline command.
    pub fn set_witnesses(
        &self,
        witnesses: Vec<Witness>,
        verifier: Arc<dyn SignatureVerifier + Send + Sync>,
    ) {
        *lock(&self.checkpoint_rt.witness_config) = Some(Arc::new(WitnessConfig {
            witnesses,
            verifier,
        }));
    }

    fn witness_config(&self) -> Option<Arc<WitnessConfig>> {
        lock(&self.checkpoint_rt.witness_config).clone()
    }

    /// The configured witnesses by name.
    pub(super) fn configured_witnesses(&self) -> Vec<String> {
        self.witness_config().map_or_else(Vec::new, |config| {
            config.witnesses.iter().map(|w| w.name.clone()).collect()
        })
    }

    /// Whether `note` carries a verified line of the configured witness `name`.
    pub(super) fn carries_line_of(&self, note: &str, name: &str) -> bool {
        self.witness_config()
            .is_some_and(|config| config.carries(note, name))
    }

    /// Whether `note` carries a verified line of any configured witness.
    pub(super) fn is_witnessed(&self, note: &str) -> bool {
        self.witness_config()
            .is_some_and(|config| config.carries_any(note))
    }

    /// The longest export wait of the workers.
    pub(super) fn export_wait(&self) -> Duration {
        lock(&self.checkpoint_rt.witnesses)
            .iter()
            .map(|worker| worker.export_wait)
            .max()
            .unwrap_or(Duration::ZERO)
    }

    /// Ask every witness once and wait at most the configured export wait for all of them together.
    pub fn refresh_witnesses(&self) -> Vec<WitnessRefresh> {
        self.ask_workers(None, None)
    }

    /// Ask the named witnesses again, and wait at most `wait` for them together.
    pub(super) fn refresh_named(&self, names: &[String], wait: Duration) -> Vec<WitnessRefresh> {
        self.ask_workers(Some(names), Some(wait))
    }

    fn ask_workers(&self, only: Option<&[String]>, cap: Option<Duration>) -> Vec<WitnessRefresh> {
        let asked = Instant::now();
        let mut wait = Duration::ZERO;
        let replies: Vec<(String, Option<Receiver<Attempt>>)> = lock(&self.checkpoint_rt.witnesses)
            .iter()
            .filter(|worker| only.is_none_or(|names| names.contains(&worker.name)))
            .map(|worker| {
                wait = wait.max(worker.export_wait);
                let (reply, receive) = sync_channel(1);
                let sent = worker.asks.try_send(WitnessAsk { asked, reply }).is_ok();
                (worker.name.clone(), sent.then_some(receive))
            })
            .collect();
        let wait = cap.map_or(wait, |cap| wait.min(cap));
        replies
            .into_iter()
            .map(|(name, reply)| {
                let left = wait.saturating_sub(asked.elapsed());
                WitnessRefresh {
                    attempt: reply.and_then(|r| r.recv_timeout(left).ok()),
                    name,
                }
            })
            .collect()
    }

    /// What `maosctl audit status` says of the witnesses: the block and its plain-words lines. A cosigned size
    /// is one the Host verified; a claimed size is only what a 409 said. Read-only.
    pub fn witness_status(&self) -> Result<(serde_json::Value, Vec<String>), CycleError> {
        let names = self.configured_witnesses();
        if names.is_empty() {
            return Ok((
                serde_json::json!({ "witness_status": "none_configured", "witnesses": [] }),
                Vec::new(),
            ));
        }
        let conn = open_log_connection(&self.live_path()?, LogRole::ReadOnly)?;
        let mut rows = witnesses(&conn)?;
        rows.retain(|row| names.contains(&row.name));
        // A log that was never activated has no head; a store that is active and cannot be read is an error.
        let head = if read_state(&conn)?.is_some() {
            advertised_head(&conn)?
        } else {
            None
        };
        let on_head = |name: &str| {
            head.as_ref()
                .is_some_and(|h| self.carries_line_of(&h.note, name))
        };
        let witnessed = names.iter().any(|name| on_head(name));
        let mut lines = Vec::new();
        if !witnessed {
            lines.push("the newest head is not externally witnessed".to_owned());
        }
        let mut list: Vec<serde_json::Value> = Vec::new();
        for name in &names {
            let Some(row) = rows.iter().find(|row| &row.name == name) else {
                // Configured and never asked or imported.
                lines.push(format!("witness {name}: never; cosigned size none"));
                list.push(serde_json::json!({
                    "witness": name,
                    "state": "never",
                    "on_newest_head": on_head(name),
                }));
                continue;
            };
            let cosigned = row.cosigned.map(|(size, _)| size);
            lines.push(format!(
                "witness {}: {}{}; cosigned size {}{}",
                row.name,
                row.state.as_str(),
                row.last_code
                    .as_ref()
                    .map_or_else(String::new, |c| format!(" ({c})")),
                cosigned.map_or_else(|| "none".to_owned(), |s| s.to_string()),
                row.claimed_size
                    .map_or_else(String::new, |s| format!("; the witness claims size {s}")),
            ));
            list.push(serde_json::json!({
                "witness": row.name,
                "state": row.state.as_str(),
                "code": row.last_code,
                "since_unix": row.state_since_ns / SECOND_NS,
                "cosigned_size": cosigned,
                "cosigned_unix": row.cosigned_unix,
                "claimed_size": row.claimed_size,
                "claimed_size_is": row.claimed_size.map(|_| "the witness's claim"),
                "on_newest_head": on_head(&row.name),
            }));
        }
        list.sort_by(|a, b| a["witness"].as_str().cmp(&b["witness"].as_str()));
        Ok((
            serde_json::json!({
                "witness_status": if witnessed { "externally witnessed" } else { "not externally witnessed" },
                "witnesses": list,
            }),
            lines,
        ))
    }

    /// `maosctl audit witness export-request` (37.5): the request file of `name`, opening no socket.
    pub fn witness_request(&self, name: &str, old: Option<u64>) -> Result<String, OfflineError> {
        let reader =
            open_log_connection(&self.live_path()?, LogRole::ReadOnly).map_err(CycleError::from)?;
        let leaves = StoreLeaves {
            conn: &reader,
            rows: AdapterRows(self),
        };
        offline::request(&reader, &leaves, name, old)
    }

    /// `maosctl audit witness import` (37.5), on connections of its own: a running Host need not stop.
    pub fn witness_import(
        &self,
        config: &Witness,
        answer: &[u8],
        of: AnswerFor<'_>,
        verifier: &dyn SignatureVerifier,
    ) -> Result<Vec<String>, OfflineError> {
        let path = self.live_path()?;
        let reader = open_log_connection(&path, LogRole::ReadOnly).map_err(CycleError::from)?;
        let mut writer = open_log_connection(&path, LogRole::Segment).map_err(CycleError::from)?;
        let mut write = |f: &mut dyn FnMut(&Connection) -> Result<(), CycleError>| {
            let tx = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
            f(&tx)?;
            Ok(tx.commit()?)
        };
        offline::import(&reader, &mut write, config, answer, of, verifier, now_ns())
    }

    // maos-control: witness_isolation
    /// The worker of one witness. Blocking; returns when `shutdown` is set or the adapter drops its queue.
    pub fn run_witness_loop(
        &self,
        config: &Witness,
        transport: &mut dyn Transport,
        verifier: &dyn SignatureVerifier,
        asks: &Receiver<WitnessAsk>,
        shutdown: &AtomicBool,
        report: &dyn Fn(&str),
    ) {
        let mut reader: Option<Connection> = None;
        let mut last: Option<Done> = None;
        let mut said: Option<String> = None;
        let mut wake = Instant::now();
        while !shutdown.load(Ordering::SeqCst) {
            let left = wake.saturating_duration_since(Instant::now());
            let ask = match asks.recv_timeout(left.min(SLICE)) {
                Ok(ask) => Some(ask),
                Err(RecvTimeoutError::Timeout) if Instant::now() < wake => continue,
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            // maos-control: witness_refresh
            // An ask made while the last attempt was out is answered by it: one POST, not two.
            if let (Some(ask), Some(done)) = (&ask, &last) {
                let current = reader
                    .as_ref()
                    .and_then(|conn| advertised_head(conn).ok().flatten())
                    .map(|head| (head.size, head.root));
                // The head its POST carried, not the head advertised after it.
                let same_head = current.is_some() && current == done.attempt.posted;
                if ask.asked <= done.finished && same_head {
                    let _ = ask.reply.try_send(done.attempt.clone());
                    continue;
                }
            }
            let kind = if ask.is_some() {
                Ask::Export
            } else {
                Ask::Interval
            };
            match self.witness_attempt(&mut reader, config, kind, transport, verifier) {
                Ok(Some((done, next))) => {
                    said = None;
                    wake = Instant::now() + next;
                    if let Some(ask) = ask {
                        let _ = ask.reply.try_send(done.attempt.clone());
                    }
                    last = Some(done);
                }
                Ok(None) => wake = Instant::now() + NOT_ACTIVE_WAIT,
                Err(error) => {
                    let text = error.to_string();
                    if said.as_ref() != Some(&text) {
                        report(&text);
                        said = Some(text);
                    }
                    wake = Instant::now() + Duration::from_secs(config.interval_secs);
                }
            }
        }
    }

    /// One attempt with its journal rows, and how long to wait for the next. `None` while the evidence
    /// store is not started.
    fn witness_attempt(
        &self,
        slot: &mut Option<Connection>,
        config: &Witness,
        ask: Ask,
        transport: &mut dyn Transport,
        verifier: &dyn SignatureVerifier,
    ) -> Result<Option<(Done, Duration)>, CycleError> {
        if slot.is_none() {
            *slot = Some(open_log_connection(&self.live_path()?, LogRole::ReadOnly)?);
        }
        let Some(reader) = slot.as_ref() else {
            return Ok(None);
        };
        if read_state(reader)?.is_none() {
            return Ok(None);
        }
        let mut write = |f: &mut dyn FnMut(&Connection) -> Result<(), CycleError>| {
            AdapterHost(self).write(&mut |conn| {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                f(&tx)?;
                Ok(tx.commit()?)
            })
        };
        let now = now_ns();
        // A store activated by an earlier version has no table yet; `new-origin` may have dropped the row.
        write(&mut |conn| {
            conn.execute_batch(WITNESS_TABLE_SQL)?;
            register(conn, &config.name, &config.vkeys(), now)
        })?;
        let leaves = StoreLeaves {
            conn: reader,
            rows: AdapterRows(self),
        };
        let done = attempt(
            config,
            ask,
            now,
            &mut Exchange {
                reader,
                leaves: &leaves,
                write: &mut write,
                transport,
                verifier,
            },
        )?;
        for row in &done.journal {
            self.try_journal(row.as_str(), serde_json::json!({ "witness": config.name }));
        }
        let after = now_ns();
        let next = witness(reader, &config.name)?.map_or(after.saturating_add(SECOND_NS), |row| {
            next_wake(&row, after, config.interval_secs)
        });
        Ok(Some((
            Done {
                finished: Instant::now(),
                attempt: done,
            },
            Duration::from_nanos(u64::try_from(next.saturating_sub(after)).unwrap_or(0)),
        )))
    }
}
