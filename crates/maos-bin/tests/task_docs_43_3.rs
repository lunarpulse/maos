//! Story 43.3 — what the release documents about task intake says what the code does. The hold rows and the run guide are
//! the only place an operator reads the limits, so a row that went stale is a failure here.

#![forbid(unsafe_code)]

fn read(relative: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn row<'a>(text: &'a str, id: &str) -> &'a str {
    let start = format!("| {id} |");
    text.lines()
        .find(|line| line.starts_with(&start))
        .unwrap_or_else(|| panic!("RELEASE-HOLDS.md has no row {id}"))
}

/// B7: `task show` reads the store, not the log segment, and a store that cannot be read is 503.
#[test]
fn hold_b7_says_task_show_reads_the_store() {
    let holds = read("RELEASE-HOLDS.md");
    let b7 = row(&holds, "B7");
    assert!(
        !b7.contains("live Transparency Log segment"),
        "B7 still describes the log read: {b7}"
    );
    for needed in ["task store", "503", "task_store_fenced"] {
        assert!(b7.contains(needed), "B7 lacks {needed:?}: {b7}");
    }
}

/// 43-3.a: nothing deletes a row yet, a recovery that fails refuses intake, and the lock rule is stated.
#[test]
fn hold_43_3_a_states_the_retention_and_lock_limits() {
    let holds = read("RELEASE-HOLDS.md");
    let row = row(&holds, "43-3.a");
    for needed in [
        "Nothing deletes a task row",
        "story 43.10",
        "task_store_full",
        "refuses intake for that run",
        "spirit_unloaded",
        "task_store_locked",
    ] {
        assert!(row.contains(needed), "43-3.a lacks {needed:?}");
    }
}

/// The configuration reference does not promise a deletion nothing performs.
#[test]
fn the_tasks_table_does_not_promise_a_deletion_nothing_performs() {
    let source = read("crates/maos-bin/src/host_tasks.rs");
    assert!(
        !source.contains("sealed result and task row are deleted this long after the end"),
        "host_tasks.rs still says rows are deleted"
    );
    assert!(source.contains("story 43.10"));
}

/// The run guide names how a fence is cleared and the one-root-per-home rule.
#[test]
fn the_run_guide_names_the_fence_clearing_and_the_lock() {
    let guide = read("docs/maos.dev/run-maos.md");
    for needed in [
        "task-store.fence",
        "state=clear",
        "task_store_locked",
        "503",
    ] {
        assert!(guide.contains(needed), "run-maos.md lacks {needed:?}");
    }
}

/// BREAKING.md carries the 43.3 entry with its migration line.
#[test]
fn breaking_md_has_the_intake_entry_with_a_migration() {
    let breaking = read("BREAKING.md");
    let entry = breaking
        .split("\n## ")
        .find(|entry| entry.contains("Story 43.3"))
        .expect("an entry for story 43.3");
    assert!(entry.contains("**Migration:**"));
    for needed in [
        "key_conflict",
        "task_store_locked",
        "ask_in_progress",
        "closed set",
    ] {
        assert!(entry.contains(needed), "the entry lacks {needed:?}");
    }
}
