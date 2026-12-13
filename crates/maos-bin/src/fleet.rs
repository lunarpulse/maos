//! Story 26.1 — the readiness and slot bookkeeping of `maos run --epic <file>
//! --parallel N` (D-26-1-01 A).
//!
//! Pure state, no I/O: the root's dispatch loop asks [`Fleet::next_ready`] for
//! the section to admit, holds its slot from [`Fleet::admit`] until
//! [`Fleet::commit`] or [`Fleet::fail`], and never reads a result by
//! completion order. A section is ready only when it is not yet admitted, a
//! slot is free, and its declared predecessor
//! ([`orchestrator::EpicSection::predecessor`]) has COMMITTED its distillate;
//! independence is only ever the epic's explicit marker.

use orchestrator::EpicSection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Waiting,
    Running,
    Committed,
    Failed,
}

/// Slots, per-section state and the declared predecessor of each section
/// (0-based section index; the section's ordinal is `index + 1`).
#[derive(Debug)]
pub struct Fleet {
    slots: usize,
    predecessor: Vec<Option<usize>>,
    state: Vec<State>,
    running: usize,
    peak: usize,
    stopped: bool,
}

impl Fleet {
    /// `slots` is `--parallel`; `sections` is the epic's split, in file order.
    #[must_use]
    pub fn new(slots: usize, sections: &[EpicSection]) -> Self {
        Self {
            slots,
            predecessor: sections
                .iter()
                .map(|section| section.predecessor().map(|ordinal| ordinal - 1))
                .collect(),
            state: vec![State::Waiting; sections.len()],
            running: 0,
            peak: 0,
            stopped: false,
        }
    }

    /// The first section in file order that may be admitted now: waiting, its
    /// predecessor committed (or none), a slot free, no stop requested.
    #[must_use]
    pub fn next_ready(&self) -> Option<usize> {
        if self.stopped || self.running >= self.slots {
            return None;
        }
        (0..self.state.len()).find(|&index| {
            self.state[index] == State::Waiting
                && self.predecessor[index].is_none_or(|p| self.state[p] == State::Committed)
        })
    }

    /// Hold a slot for section `index` (it must be the ready one).
    pub fn admit(&mut self, index: usize) {
        assert_eq!(self.state[index], State::Waiting, "section admitted twice");
        self.state[index] = State::Running;
        self.running += 1;
        self.peak = self.peak.max(self.running);
    }

    /// Section `index` finished with its distillate committed: free its slot
    /// and release its dependents.
    pub fn commit(&mut self, index: usize) {
        self.finish(index, State::Committed);
    }

    /// Section `index` finished without a usable distillate: free its slot and
    /// stop further admissions; its dependents never become ready.
    pub fn fail(&mut self, index: usize) {
        self.finish(index, State::Failed);
        self.stopped = true;
    }

    fn finish(&mut self, index: usize, to: State) {
        assert_eq!(self.state[index], State::Running, "section finished twice");
        self.state[index] = to;
        self.running -= 1;
    }

    /// Admit nothing further (halt, interruption, failure); running sections
    /// still finish and free their slots.
    pub fn stop(&mut self) {
        self.stopped = true;
    }

    /// Sections currently holding a slot.
    #[must_use]
    pub fn running(&self) -> usize {
        self.running
    }

    /// The most sections that held a slot at once.
    #[must_use]
    pub fn peak(&self) -> usize {
        self.peak
    }

    /// Ordinals of the sections never admitted.
    #[must_use]
    pub fn unstarted(&self) -> Vec<usize> {
        (0..self.state.len())
            .filter(|&index| self.state[index] == State::Waiting)
            .map(|index| index + 1)
            .collect()
    }
}

/// One Worker's finished run, handed back from the blocking pool: its section
/// index and the run (or the flattened error — `Box<dyn Error>` is not `Send`).
pub struct Done {
    pub index: usize,
    pub result: Result<crate::worker_spawn::WorkerRun, String>,
    pub reason: Option<crate::worker_spawn::WorkerFailureReason>,
    pub detail: Option<String>,
}

/// A Worker's end as the dispatch loop sees it: its handed-back run, or the pool thread
/// that panicked (known only by the section it was spawned for).
pub enum Joined {
    Done(Done),
    Panicked(usize),
}

impl Joined {
    /// The section index this join settles.
    #[must_use]
    pub fn index(&self) -> usize {
        match self {
            Self::Done(done) => done.index,
            Self::Panicked(index) => *index,
        }
    }
}

/// The blocking-pool Workers of the fleet, each tracked by task id so a panicked one is
/// attributed to its section rather than lost as an anonymous `JoinError`.
#[derive(Default)]
pub struct Joins {
    set: tokio::task::JoinSet<Done>,
    sections: std::collections::HashMap<tokio::task::Id, usize>,
}

impl Joins {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Run `work` for section `index` on the blocking pool.
    pub fn spawn_blocking(&mut self, index: usize, work: impl FnOnce() -> Done + Send + 'static) {
        let handle = self.set.spawn_blocking(work);
        self.sections.insert(handle.id(), index);
    }

    fn attribute(
        &mut self,
        joined: Result<(tokio::task::Id, Done), tokio::task::JoinError>,
    ) -> Joined {
        match joined {
            Ok((_, done)) => Joined::Done(done),
            Err(error) => Joined::Panicked(
                self.sections
                    .remove(&error.id())
                    .expect("every spawned Worker task is tracked by id"),
            ),
        }
    }

    /// A Worker that has already finished, if any (never waits).
    pub fn try_next(&mut self) -> Option<Joined> {
        let joined = self.set.try_join_next_with_id()?;
        Some(self.attribute(joined))
    }

    /// The next Worker to finish; `None` when none is running.
    pub async fn next(&mut self) -> Option<Joined> {
        let joined = self.set.join_next_with_id().await?;
        Some(self.attribute(joined))
    }
}

/// What the dispatch loop does next: admit a ready section, settle a finished
/// Worker, or end the block (nothing ready, nothing running).
pub enum Step {
    Admit(usize),
    Joined(Joined),
    End,
}

/// The loop's choice: a finished Worker (or failure) is settled BEFORE any admission, so a
/// queued failure stops the fleet before another section can reach a Worker. `None` = nothing
/// finished and nothing admissible: the caller waits for the next join.
#[must_use]
pub fn next_step(state: &Fleet, finished: Option<Joined>) -> Option<Step> {
    match finished {
        Some(joined) => Some(Step::Joined(joined)),
        None => state.next_ready().map(Step::Admit),
    }
}

/// One fleet section's failure, carried as a bounded CODE: the Worker's own error text can
/// quote manifest-controlled input (a rejected CLI command), so it never reaches a rendered
/// line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// 1-based section ordinal.
    pub section: usize,
    pub code: &'static str,
    pub reason: Option<&'static str>,
    pub detail: Option<String>,
}

/// Every failed section of the block in settlement order, kept even after a dispatch error
/// already stopped the fleet (at most one entry per section).
#[derive(Debug, Default)]
pub struct Failures(Vec<Failure>);

impl Failures {
    pub fn record(&mut self, section: usize, code: &'static str) {
        self.0.push(Failure {
            section,
            code,
            reason: None,
            detail: None,
        });
    }

    pub fn record_with_reason(
        &mut self,
        section: usize,
        code: &'static str,
        reason: Option<&'static str>,
        detail: Option<String>,
    ) {
        self.0.push(Failure {
            section,
            code,
            reason,
            detail,
        });
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `section N (code)` for every failure, `; `-separated: ordinals and codes only.
    #[must_use]
    pub fn render(&self) -> String {
        self.0
            .iter()
            .map(|f| match f.reason {
                Some(reason) => format!("section {} ({}, reason: {})", f.section, f.code, reason),
                None => format!("section {} ({})", f.section, f.code),
            })
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// Render the same codes with the bounded public bridge detail, when present.
    pub fn render_with_details(&self) -> String {
        self.0
            .iter()
            .map(|failure| {
                let base = match failure.reason {
                    Some(reason) => format!(
                        "section {} ({}, reason: {})",
                        failure.section, failure.code, reason
                    ),
                    None => format!("section {} ({})", failure.section, failure.code),
                };
                match &failure.detail {
                    Some(detail) => format!("{base} [detail: {detail}]"),
                    None => base,
                }
            })
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// The first failure ends the run with this typed error naming every failed section.
    #[must_use]
    pub fn error(&self) -> String {
        format!("maos run: fleet Worker failed: {}", self.render())
    }
}

/// A finished Worker reduced to what settlement needs: its run, or the bounded failure code
/// (`worker_panic`, `worker_error`, or the non-completion label). The error text is dropped.
pub fn settle_outcome(
    joined: Joined,
) -> (usize, Result<crate::worker_spawn::WorkerRun, &'static str>) {
    match joined {
        Joined::Panicked(index) => (index, Err("worker_panic")),
        Joined::Done(done) => (
            done.index,
            match done.result {
                Err(_) => Err("worker_error"),
                Ok(run) if !run.completion.is_completed() => Err(run.completion.label()),
                Ok(run) => Ok(run),
            },
        ),
    }
}

/// The bounded code the fleet's stdout event carries for a Worker's end: the completion
/// label, or `worker_error` for a run that errored. The error text (which can quote manifest
/// input) never reaches the event.
#[must_use]
pub fn result_code(result: &Result<crate::worker_spawn::WorkerRun, String>) -> String {
    match result {
        Ok(run) => run.completion.label().to_string(),
        Err(_) => "worker_error".to_string(),
    }
}

/// `--parallel` above 1 overlaps the host-bearing Workers as one block, so
/// they must be contiguous in the topology: a hostless entry between two of
/// them would otherwise load at a position the file order no longer decides.
/// `host_bearing` is one flag per topology entry, in file order.
pub fn validate_layout(
    parallel: usize,
    host_bearing: impl IntoIterator<Item = bool>,
) -> Result<(), String> {
    if parallel < 2 {
        return Ok(());
    }
    let mut seen_block_end = false;
    let mut in_block = false;
    for host in host_bearing {
        match (host, in_block) {
            (true, false) if seen_block_end => {
                return Err(format!(
                    "maos run: --parallel {parallel} overlaps the host-bearing Worker entries as \
                     one block, but a hostless entry sits between them; list the Worker entries \
                     together"
                ));
            }
            (true, false) => in_block = true,
            (false, true) => {
                in_block = false;
                seen_block_end = true;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Authorize only an explicitly marked parser section whose goal was not modified.
#[must_use]
pub fn needs_independent_root_authority(
    section: &EpicSection,
    frame: &maos_domain::frame::IacFrame,
    instruction_folded: bool,
) -> bool {
    // Operator-door instructions and other goal modifications are not part of
    // the parser's declaration and must pass ordinary FR21 admission.
    section.independent
        && !instruction_folded
        && matches!(&frame.payload, maos_domain::frame::FramePayload::TaskAssign(payload) if payload.goal == section.text)
}

/// The prior distillate section `section` must carry: its declared
/// predecessor's, by ordinal (never the last completed section's). `priors` is
/// indexed by section index. A dependent whose predecessor holds no committed
/// distillate is refused, never dispatched as a root.
pub fn required_prior<'a, T>(
    section: &EpicSection,
    priors: &'a [Option<T>],
) -> Result<Option<&'a T>, String> {
    let Some(ordinal) = section.predecessor() else {
        return Ok(None);
    };
    match priors.get(ordinal - 1).and_then(Option::as_ref) {
        Some(prior) => Ok(Some(prior)),
        None => Err(format!(
            "maos run: epic section {} follows section {ordinal}, which has no committed \
             distillate; it is not dispatched as an independent root (declare independence with \
             `{}` under its heading)",
            section.ordinal,
            orchestrator::INDEPENDENT_MARKER
        )),
    }
}
