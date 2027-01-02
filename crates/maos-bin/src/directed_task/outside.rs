//! Story 39.2 — the word an outside caller is told about one task (`maos-reach`), from the stored record, the durable
//! halt decision (read before the registry, which answers only "pending"), the hold on the task's Spirit and the word
//! already settled. A terminal word is settled in the store before it is served.

use maos_reach::{outside_word, Block, Halt, OutsideWord, Stored};
use maos_task_store::{Annotated, StoreError, StoredState};

use super::{DirectedTasks, SpiritRunState, TaskRecord};

/// The history of a halt could not be read: an error to the caller, never a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryUnreadable;

/// A task's word and the facts served beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outside {
    pub word: OutsideWord,
    /// Since when the task has been held (nanoseconds since the UNIX epoch, the Host clock), for a held word.
    pub held_since_ns: Option<u64>,
}

/// Why no word could be told.
#[derive(Debug)]
pub enum OutsideError {
    /// The task store cannot be read, or a terminal word could not be settled.
    Store(StoreError),
    /// The halt history cannot be read.
    History,
}

impl From<StoreError> for OutsideError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl DirectedTasks {
    /// The word for `task_id` and the record it is served with. The word is read first: a terminal word is told only
    /// once its end is committed, so the record read after it holds that end. A record read before the word could
    /// be told as completed with no answer.
    ///
    /// # Errors
    /// As [`Self::outside`].
    pub fn told(&self, task_id: &str) -> Result<Option<(TaskRecord, Outside)>, OutsideError> {
        let Some(outside) = self.outside(task_id)? else {
            return Ok(None);
        };
        Ok(self.get(task_id)?.map(|record| (record, outside)))
    }

    /// The word for `task_id`, `Ok(None)` for a task the store does not hold.
    ///
    /// # Errors
    /// [`OutsideError`]: nothing is told when the store or the halt history cannot answer, or when a terminal word
    /// cannot be settled.
    pub fn outside(&self, task_id: &str) -> Result<Option<Outside>, OutsideError> {
        let store = self.store()?;
        let Some(view) = store.task(task_id)? else {
            return Ok(None);
        };
        let stored = Stored {
            state: view.state.as_str(),
            reason: view.reason.as_deref(),
            terminal_logged: view.terminal_logged,
            dispatches_possible: view.dispatches_possible,
        };
        if let Some(code) = view.outside_word.as_deref() {
            return Ok(Some(Outside {
                word: outside_word(stored, Some(code), Halt::None, None),
                held_since_ns: None,
            }));
        }
        let (halt, halted_since) = match (view.state, view.halt_id.as_deref()) {
            (StoredState::Halted, Some(halt_id)) => {
                self.halt_standing(halt_id, view.halt_resolution.as_deref())?
            }
            _ => (Halt::None, None),
        };
        let hold = matches!(view.state, StoredState::Accepted | StoredState::Running)
            .then(|| self.hold(&view.spirit_id, view.state == StoredState::Accepted))
            .flatten();
        let mut word = outside_word(stored, None, halt, hold.map(|(block, _)| block));
        // maos-control: reach_word_settled
        if word.settle {
            if let Some(code) = word.settled_code.clone() {
                // The first word stays: what the store answers is what is told.
                if let Annotated::Existing(first) = store.settle_outside_word(task_id, &code)? {
                    word = outside_word(stored, Some(&first), Halt::None, None);
                }
            }
        }
        let held_since_ns = word
            .kind
            .and_then(|_| halted_since.or(hold.and_then(|(_, since)| since)));
        Ok(Some(Outside {
            word,
            held_since_ns,
        }))
    }

    /// What a live task of `spirit_id` waits behind, and since when where that is known.
    ///
    /// A pending halt is told only where it makes the task wait, by the pump's own condition: it hands work to a
    /// Spirit that runs, whatever halt is open on it, so a halt holds a `queued` task while the Spirit does not run.
    fn hold(&self, spirit_id: &str, queued: bool) -> Option<(Block, Option<u64>)> {
        let waits = queued
            && matches!(
                self.host.spirit_state(spirit_id),
                SpiritRunState::NotRunning(_)
            );
        let halted = waits.then(|| self.host.pending_halt(spirit_id)).flatten();
        match halted {
            Some(since) => Some((Block::Halt, Some(since))),
            None => self
                .host
                .approval_pending(spirit_id)
                .then_some((Block::Approval, None)),
        }
    }

    /// The stored resolution, else the decision row, else the registry for "pending" alone.
    // maos-control: reach_halt_decision_first
    fn halt_standing(
        &self,
        halt_id: &str,
        stored: Option<&str>,
    ) -> Result<(Halt, Option<u64>), OutsideError> {
        let decided = match stored {
            Some(resolution) => Some(resolution),
            None => self
                .host
                .halt_history(halt_id)
                .map_err(|HistoryUnreadable| OutsideError::History)?,
        };
        Ok(match decided {
            Some("terminated") => (Halt::Terminated, None),
            Some("resumed") => (Halt::Resumed, None),
            Some("overridden") => (Halt::Overridden, None),
            _ => match self.host.halt_pending_since(halt_id) {
                Some(since) => (Halt::Pending, Some(since)),
                None => (Halt::UndecidedAbsent, None),
            },
        })
    }
}
