//! Story 43.0 — the task crash golden set, its evaluator and the kill harness primitives.
//!
//! * [`fixture`] loads `fixtures/task-crash-v1/`, proves it is the frozen set (every file against its
//!   manifest digest, nothing unlisted, nothing empty) and proves its cases agree with the recorded
//!   operator rulings.
//! * [`results`] is the file a harness writes after killing a real Host at the declared points.
//! * [`evaluate`] compares the two. It compares sets of task ids, never counts, and in baseline mode
//!   it can never produce a passing verdict.
//! * [`kill`] holds the std-only primitives a harness uses to stop a real process at a named point.
//!
//! The crate stays read-only at runtime: nothing here writes under `fixtures/`.

pub mod evaluate;
pub mod fixture;
pub mod kill;
pub mod results;

pub use evaluate::{evaluate, hooks_declared_in, Mode, Options, Report};
pub use fixture::{Fixture, FixtureError, Problem};
pub use results::{Results, ResultsError};
