//! The per-load bound of the paired comparison.

use super::*;

#[test]
fn only_p99_and_throughput_of_the_backfill_load_get_a_wider_bound() {
    assert_eq!(floor_for("backfill", "p99_ns").0, 0.30);
    assert_eq!(floor_for("backfill", "committed_per_s").0, 0.15);
    assert_eq!(
        floor_for("backfill", "committed_per_s").1,
        "15% throughput during backfill"
    );
    for (group, key) in [
        ("backfill", "p50_ns"),
        ("steady", "p99_ns"),
        ("steady", "p50_ns"),
        ("steady", "committed_per_s"),
    ] {
        assert_eq!(floor_for(group, key).0, FLOOR, "{group} {key}");
    }
    assert_eq!(floor_for("backfill", "p99_ns").1, "30% P99 during backfill");
    assert_eq!(floor_for("steady", "p99_ns").1, "10%");
}

#[test]
fn every_measure_the_comparison_judges_has_a_bound() {
    for (_, key, _) in MEASURES {
        for group in ["steady", "backfill"] {
            assert!(floor_for(group, key).0 >= FLOOR);
        }
    }
}
