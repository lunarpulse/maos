#![forbid(unsafe_code)]

//! `policy-check` — the out-of-process operator-policy analyser (Story 43.12, R13).
//!
//! The Host evaluates operator policy with `maos_pdp::OperatorPolicy` and links no solver. This
//! crate links `cedar-policy-symcc` and drives a pinned cvc5 executable as a child process, to
//! prove properties of a candidate policy over the request shape the runtime actually builds
//! (the empty entity store and the context `{actor_kind, resource_kind, attributes}`), and
//! replays every counterexample through the real evaluator before reporting it.
//!
//! Boundaries, each held by a test or a gate:
//!
//! - **Out of process.** Nothing in the Host's dependency closure depends on this crate;
//!   `check-dependency-closure` fails if `cedar-policy-symcc`, `cvc5` or this crate enters the
//!   closure of `maos-bin`, `maos-kernel-core` or `maos-domain`.
//! - **Pinned.** `pins.json` holds the solver digests and `Cargo.lock` (built with `--locked`) the
//!   crate checksums; `tests/pins.rs` holds the lock to one Cedar, and [`solver::StagedSolver`] runs
//!   exactly the bytes whose digest it checked.
//! - **Offline.** No socket is opened and the solver runs with an empty environment.
//! - **Never a pass by accident.** Only [`Class::Safe`] exits `0`; a missing or altered solver,
//!   a timeout, an unknown answer, an unreplayed model and a missing matrix are each their own
//!   typed result.

pub mod analysis;
pub mod pins;
pub mod replay;
pub mod report;
pub mod schema;
pub mod solver;

pub use analysis::{analyse, Config, Inputs, MatrixFile};
pub use report::{Class, Report, RequestValues};
