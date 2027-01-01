//! Story 38.9 — an unload answers success for a foreign Spirit only once its container is confirmed gone.

use super::*;

use std::sync::Mutex;

#[test]
fn an_unload_reports_a_foreign_container_that_is_not_confirmed_gone() {
    for (confirmed, status) in [(Some(false), 500), (Some(true), 200), (None, 200)] {
        let p = Plane::sso(permits(&[(&alice(), "spirit.unload", SPIRIT_TARGET)]));
        let asked: Arc<Mutex<Vec<u32>>> = Arc::default();
        let pids = Arc::clone(&asked);
        p.door.set_foreign_stop(Arc::new(move |pid| {
            pids.lock().unwrap().push(pid);
            confirmed
        }));
        let url = format!("/v1/spirits/{SPIRIT}/unload");
        let reply = post_as(&p, &url, Some(&p.t.alice), "");
        assert_eq!(asked.lock().unwrap().len(), 1, "{confirmed:?}");
        assert_eq!(reply.status, status, "{confirmed:?}: {}", reply.body);
        assert_eq!(
            reply.body.contains("foreign_container_unconfirmed"),
            confirmed == Some(false),
            "{}",
            reply.body
        );
    }
}
