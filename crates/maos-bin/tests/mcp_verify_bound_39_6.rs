//! Story 39.6 — token verifications are bounded in number: a request that gives up keeps its slot until the
//! verification ends, so abandoned requests cannot fill the blocking pool.
#![cfg(feature = "online-adapters")]
#![forbid(unsafe_code)]

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use maos_bin::mcp_listener::verify_bounded;
use maos_domain::ports::identity_assertion::{
    AuthenticatedPrincipal, IdentityAssertionPort, IdentityError,
};
use maos_mcp_server::AuthFailure;
use tokio::sync::Semaphore;

/// A verifier waiting on a key refresh.
#[derive(Default)]
struct Slow(Mutex<bool>, Condvar);

impl IdentityAssertionPort for Slow {
    fn is_healthy(&self) -> bool {
        true
    }

    fn verify(&self, _: &str) -> Result<AuthenticatedPrincipal, IdentityError> {
        let mut open = self.0.lock().unwrap();
        while !*open {
            open = self.1.wait(open).unwrap();
        }
        Err(IdentityError::JwksUnavailable)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_abandoned_verification_keeps_its_slot() {
    let slots = Arc::new(Semaphore::new(1));
    let slow = Arc::new(Slow::default());
    let abandoned = tokio::time::timeout(
        Duration::from_millis(50),
        verify_bounded(&slots, slow.clone(), "a".to_owned()),
    )
    .await;
    assert!(abandoned.is_err(), "the verifier answered: {abandoned:?}");
    assert_eq!(
        slots.available_permits(),
        0,
        "the slot was freed by giving up"
    );
    // Refused at once, without waiting on the verifier.
    let refused = tokio::time::timeout(
        Duration::from_secs(5),
        verify_bounded(&slots, slow.clone(), "b".to_owned()),
    )
    .await
    .expect("refused without waiting");
    assert_eq!(refused.unwrap_err(), AuthFailure::Rejected);
    *slow.0.lock().unwrap() = true;
    slow.1.notify_all();
    for _ in 0..200 {
        if slots.available_permits() == 1 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the finished verification did not free its slot");
}
