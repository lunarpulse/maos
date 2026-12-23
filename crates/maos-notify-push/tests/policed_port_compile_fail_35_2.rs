//! Story 35.2 AC4: an HTTP consumer constructor takes `PolicedPort`, so a raw adapter, the timed adapter or an
//! erased `Arc<dyn IoSubsystemPort>` does not compile where one is required. `MobilePushHttp::new` stands for the
//! consumers: every constructor in the story's list takes the same type. (The crate is the one whose dev
//! dependencies carry the kernel adapter and `TimedHttp` without a feature flag trybuild cannot see.)
//!
//! The `.stderr` snapshots must show a type mismatch against `PolicedPort` (E0308); a failure for any other
//! reason (a missing import, a moved path) would pass the harness and prove nothing, so the positive control
//! under `tests/ui/pass` must keep compiling.

#[test]
#[ignore = "expensive: trybuild compiles each tests/ui case against maos-notify-push"]
fn a_raw_adapter_cannot_stand_where_a_policed_port_is_required() {
    // expensive: trybuild compiles each tests/ui case against maos-notify-push
    let t = trybuild::TestCases::new();
    t.pass("tests/ui/pass/*.rs");
    t.compile_fail("tests/ui/fail/*.rs");
}
