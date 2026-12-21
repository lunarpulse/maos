#![forbid(unsafe_code)]

//! `maos-domain` — pure types, invariants, and pure functions (ADR-010).
//!
//! The domain core compiles without any async runtime. It codifies invariants
//! I1–I14 as zero-async-dependency Rust types with doctested invariant
//! statements. See `invariants` module for the per-invariant type codifications.
//!
//! # Zero-async-dependency guarantee
//!
//! - No `tokio`, `reqwest`, `sqlx`, `async-std`, `smol`, or `futures`.
//! - Only `serde` (derive) and `thiserror` are declared as dependencies.

pub mod approval_hold; // NEW — Story 24.3 interactive approval hold values + gate port
pub mod audit_key;
pub mod budget; // NEW — Story 24.6 budget halt / override values
pub mod invariants; // NEW — Story 9.1 FR44 audit signing key loader (Decision B)
pub use invariants::*;

pub mod cli_wrapper; // NEW — Story 6.2 AC5 CliWrapperSpirit admission errors
pub mod cost; // NEW — Story 9.3b FR64 cost attribution (ADR-046)
pub mod data_root;
pub mod distillation; // NEW — Story 4.4 distillation domain types
pub mod frame;
pub mod governance; // NEW — Story 9.3b FR62 governance audit artifacts (ADR-045)
pub mod halt;
pub mod host_grant; // NEW — Story 8.12 AC5 host-side capability/tier grant allowlist (FORK A)
pub mod hot_swap;
pub mod iac_bus_types;
pub mod lifecycle; // NEW — Story 5.1 lifecycle types + LifecycleResolver trait
pub mod log_recall; // NEW — Story 4.4 log-recall domain types
pub mod memory; // NEW — Story 4.3 memory tier types
pub mod notification;
/// Story 16-1 — the ONE MAOS home rule and the operator door's `control.json`
/// discovery record. Here because `maos init` (`maos-shell`), every daemon root
/// (`maos-bin`) and `maosctl` (`maos-cli`) must agree on one path, one schema
/// and one custody rule, and this is the only crate all three depend on.
pub mod operator_door;
pub mod orchestrator;
pub mod outbound; // NEW — Story 23-0 shared outbound-endpoint policy (D-23-0-02 A)
pub mod outbound_declaration; // NEW — Story 35.2 outbound endpoint declarations (AD-18)
pub mod ports;
pub mod provenance; // NEW — Story 9.4b AC-6 model-provenance admission error taxonomy (D5/D6)
pub mod publisher_trust; // NEW — Story 35.6 publisher-pin port (AD-22)
pub mod region; // NEW — Story 9.4b AC-5/AC-12 region-pinning jurisdiction label
pub mod reserved_namespaces; // NEW — Story 9.4b AC-7 multi-operator tenancy reservation (D8)
pub mod revocation; // NEW — Story 5.4 CRL types + RegistryClient trait
pub mod sandbox; // NEW — Story 5.5a T3 container isolation domain types
pub mod self_telemetry; // NEW — Story 4.3 self-telemetry types
pub mod supervision; // NEW — Story 5.3 crash / hang / silent-failure detection
pub mod team; // Story 13.1 — shared canonical tenant identity (ADR-055)

/// Story 23-4 — the forget-completion fence between an audit-log scrub and a SIEM handoff.
///
/// A scrub (a live body rewrite, a sealed-segment reseal, a whole forget sweep) holds a
/// [`ScrubGuard`] from before its first mutation until after its last one is durable. A reader
/// that materialises a batch takes a [`Capture`] BEFORE it opens its snapshot, and at the one
/// point where it takes ownership of the bytes for transmission calls [`Capture::handoff`]:
/// the epoch comparison and the ownership move happen under one short mutex, so a scrub
/// completes either wholly before the capture (the snapshot is scrubbed), or wholly after the
/// handoff (the bytes are already the sink's: no retraction is claimed), and any overlap
/// refuses the handoff. The mutex is never held over I/O: the closure passed to `handoff` only
/// moves an already-built owned value.
///
/// The fence is per log file inside one process. A scrub by another process is not seen.
pub mod forget_fence {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak};

    #[derive(Debug, Default)]
    struct State {
        /// Bumped when a scrub begins and again when it ends.
        epoch: u64,
        /// Scrubs between begin and end.
        active: u32,
    }

    /// The fence of one log file.
    #[derive(Debug, Default)]
    pub struct ForgetFence {
        state: Mutex<State>,
    }

    /// A scrub overlapped the capture, so the materialised bytes may predate it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Stale;

    impl std::fmt::Display for Stale {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a forget completed after the batch was materialised; retry later")
        }
    }

    impl std::error::Error for Stale {}

    /// Holds a scrub open; dropping it publishes the scrub's completion.
    #[derive(Debug)]
    #[must_use = "the scrub is only fenced while the guard is alive"]
    pub struct ScrubGuard {
        fence: Arc<ForgetFence>,
    }

    impl Drop for ScrubGuard {
        fn drop(&mut self) {
            let mut state = self.fence.lock();
            state.active = state.active.saturating_sub(1);
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    /// The fence state seen before a snapshot was opened.
    #[derive(Debug, Clone)]
    pub struct Capture {
        fence: Arc<ForgetFence>,
        epoch: u64,
        settled: bool,
    }

    impl ForgetFence {
        fn lock(&self) -> MutexGuard<'_, State> {
            // Two counters cannot be left inconsistent by a panic elsewhere.
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }

        /// Start a scrub. Call before the first mutation and keep the guard until the last one
        /// is durable (committed, renamed and registered).
        pub fn begin_scrub(self: &Arc<Self>) -> ScrubGuard {
            let mut state = self.lock();
            state.active = state.active.saturating_add(1);
            state.epoch = state.epoch.wrapping_add(1);
            drop(state);
            ScrubGuard {
                fence: Arc::clone(self),
            }
        }

        /// Record the state BEFORE opening the snapshot that will be read.
        #[must_use]
        pub fn capture(self: &Arc<Self>) -> Capture {
            let state = self.lock();
            Capture {
                fence: Arc::clone(self),
                epoch: state.epoch,
                settled: state.active == 0,
            }
        }
    }

    impl Capture {
        /// Whether no scrub has begun or ended since the capture. A non-linearising early
        /// look so a doomed dispatch is not connected; only [`Self::handoff`] decides.
        #[must_use]
        pub fn is_current(&self) -> bool {
            let state = self.fence.lock();
            self.settled && state.active == 0 && state.epoch == self.epoch
        }

        /// Linearise the handoff: when no scrub overlapped the capture, run `take` under the
        /// fence mutex and return its value; otherwise refuse without running it.
        ///
        /// `take` MUST be bounded and nonblocking: no I/O, no lock, no allocation or copy of
        /// batch bytes, and no call into this module (the mutex is not reentrant). It moves an
        /// owned, already-built value into the dispatch slot.
        ///
        /// # Errors
        /// [`Stale`] when a scrub began or ended since the capture, or was running at it.
        pub fn handoff<T>(&self, take: impl FnOnce() -> T) -> Result<T, Stale> {
            let state = self.fence.lock();
            if self.settled && state.active == 0 && state.epoch == self.epoch {
                Ok(take())
            } else {
                Err(Stale)
            }
        }
    }

    type Registry = Mutex<HashMap<PathBuf, Weak<ForgetFence>>>;
    static REGISTRY: LazyLock<Registry> = LazyLock::new(|| Mutex::new(HashMap::new()));

    /// The fence of the log database at `db_path`, shared by every scrubber and reader of that
    /// file in this process. Canonicalize the file itself so a symlink and its target meet.
    /// Before file creation use the canonical parent and name. Entries die with their last holder.
    #[must_use]
    pub fn for_log(db_path: &Path) -> Arc<ForgetFence> {
        let key = std::fs::canonicalize(db_path).unwrap_or_else(|_| {
            let parent = db_path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let mut key = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
            if let Some(name) = db_path.file_name() {
                key.push(name);
            }
            key
        });
        let mut map = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(live) = map.get(&key).and_then(Weak::upgrade) {
            return live;
        }
        map.retain(|_, fence| fence.strong_count() > 0);
        let fence = Arc::new(ForgetFence::default());
        map.insert(key, Arc::downgrade(&fence));
        fence
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn fence(label: &str) -> Arc<ForgetFence> {
            for_log(
                Path::new("/nonexistent-fence-fixture")
                    .join(label)
                    .as_path(),
            )
        }

        #[test]
        fn a_scrub_after_capture_refuses_the_handoff_without_running_it() {
            let fence = fence("after");
            let capture = fence.capture();
            drop(fence.begin_scrub());
            let mut ran = false;
            assert_eq!(
                capture.handoff(|| ran = true),
                Err(Stale),
                "the completed scrub is detected"
            );
            assert!(!ran);
            assert!(!capture.is_current());
            assert!(
                fence.capture().handoff(|| ()).is_ok(),
                "a fresh capture is current"
            );
        }

        #[test]
        fn a_scrub_after_the_handoff_does_not_reach_back() {
            let fence = fence("before");
            let capture = fence.capture();
            assert_eq!(capture.handoff(|| 7), Ok(7));
            drop(fence.begin_scrub());
            assert!(!capture.is_current());
        }

        #[test]
        fn a_capture_taken_during_a_scrub_never_hands_off() {
            let fence = fence("during");
            let guard = fence.begin_scrub();
            let capture = fence.capture();
            assert_eq!(capture.handoff(|| ()), Err(Stale));
            drop(guard);
            assert_eq!(capture.handoff(|| ()), Err(Stale));
            assert!(fence.capture().handoff(|| ()).is_ok());
        }

        #[cfg(unix)]
        #[test]
        fn a_symlink_and_its_log_share_the_scrub_fence() {
            let dir = tempfile::tempdir().unwrap();
            let log = dir.path().join("log.sqlite");
            let alias = dir.path().join("alias.sqlite");
            std::fs::File::create(&log).unwrap();
            std::os::unix::fs::symlink(&log, &alias).unwrap();
            let read = for_log(&alias).capture();
            drop(for_log(&log).begin_scrub());
            assert_eq!(read.handoff(|| ()), Err(Stale));
        }

        #[test]
        fn one_path_shares_a_fence_and_distinct_logs_do_not() {
            let a = fence("one");
            assert!(Arc::ptr_eq(&a, &fence("one")));
            assert!(!Arc::ptr_eq(&a, &fence("two")));
        }
    }
}
