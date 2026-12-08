//! Story 24.5 — the operator door's seam to the Host's collective digest producer.
//!
//! Ungated and free of cohort types so the door compiles in every build; the implementation
//! ([`crate::collective_digest_producer`]) is the `network` build's Host-owned producer.

use std::future::Future;
use std::pin::Pin;

use maos_control::OperatorOutcome;
use maos_domain::ports::OperatorPrincipal;

/// Request the consented daily digest of one remote Host on behalf of one authenticated
/// operator and one live admitted Spirit.
pub trait CollectiveDigestReadPort: Send + Sync + 'static {
    /// `spirit_pid` is the kernel PID the door resolved for `spirit_id` (the Spirit is live and
    /// admitted); `operator` is the principal the door authenticated and authorized for THIS
    /// request. The producer answers with the door's typed outcome and never panics.
    fn request<'a>(
        &'a self,
        spirit_id: &'a str,
        spirit_pid: u32,
        target: &'a str,
        operator: &'a OperatorPrincipal,
    ) -> Pin<Box<dyn Future<Output = OperatorOutcome> + Send + 'a>>;
}
