//! A scrub that completes removes the private `.partial` bundles of dead exporters, in the adapter,
//! so every erasure verb shares it (the door's forget, the offline one-shot, uninstall, a collective
//! erase): they all end in `complete_scrub_truncate`.

use super::super::scrub_tests::PRINCIPAL;
use super::*;
use std::os::unix::fs::PermissionsExt;

fn started(n: u8) -> Ex {
    let ex = Ex::new();
    ex.put(1..=n);
    ex.start();
    ex.settle();
    ex
}

/// A partial bundle whose exporter is dead: a marker nobody holds lists it.
fn dead_exporter(ex: &Ex, partial: &Path, marker: &str) {
    std::fs::write(partial, b"holds a payload the scrub is about to erase").expect("partial");
    let exports = ex.fx.dir.path().join(maos_tlog::partials::EXPORTS_DIR);
    std::fs::create_dir_all(&exports).expect("exports dir");
    std::fs::write(
        exports.join(format!("{marker}.marker")),
        format!("{}\n", partial.display()),
    )
    .expect("marker");
}

#[test]
fn every_scrub_completion_removes_a_dead_exporters_partial_and_reports_it() {
    // The forget sweep and the single-frame body scrub are different entry points of the adapter.
    for verb in ["forget sweep", "frame body scrub"] {
        let ex = started(3);
        let dead = ex.out.join("dead.tar.partial");
        dead_exporter(&ex, &dead, "7-7-7");
        let _ = crate::adapter::transparency_log::take_scrub_report();
        if verb == "forget sweep" {
            ex.fx.log.scrub_forget_frames(PRINCIPAL).expect("forget");
            let report = crate::adapter::transparency_log::take_scrub_report().expect("a report");
            assert_eq!(report.export_partials_removed, 1, "{verb}");
            assert!(report.export_partials_cleanup_failed.is_none(), "{verb}");
        } else {
            ex.fx
                .log
                .scrub_frame_body([1; 16], 3, "gdpr-forget")
                .expect("body scrub");
        }
        assert!(
            !dead.exists(),
            "{verb}: the dead exporter's partial is gone"
        );
    }
}

#[test]
fn a_live_exporters_partial_survives_a_scrub() {
    let ex = started(3);
    let live = ex.out.join("live.tar.partial");
    std::fs::write(&live, b"being written").expect("partial");
    let _registration =
        maos_tlog::partials::Registration::register(ex.fx.dir.path(), std::slice::from_ref(&live))
            .expect("register");
    ex.fx.log.scrub_forget_frames(PRINCIPAL).expect("forget");
    assert!(live.exists());
}

#[test]
fn a_partial_that_cannot_be_removed_is_reported_by_the_scrub() {
    let ex = started(3);
    let locked = ex.out.join("locked");
    std::fs::create_dir(&locked).expect("dir");
    let stuck = locked.join("stuck.tar.partial");
    dead_exporter(&ex, &stuck, "8-8-8");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).expect("chmod");
    let unlocked = std::fs::write(locked.join("probe"), b"").is_ok();
    let _ = crate::adapter::transparency_log::take_scrub_report();
    ex.fx.log.scrub_forget_frames(PRINCIPAL).expect("forget");
    let report = crate::adapter::transparency_log::take_scrub_report().expect("a report");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    if unlocked {
        // A process that ignores directory permissions (root) cannot make the removal fail.
        return;
    }
    assert!(
        report.export_partials_cleanup_failed.is_some(),
        "the failure is in the report: {report:?}"
    );
    assert!(
        stuck.exists(),
        "and the file is still there for the operator to remove"
    );
}
