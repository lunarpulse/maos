//! Story 39.1 — the outside words (`maos-reach`) and the task store's closed sets stay one set: a reason, a state or a
//! settled code added on one side without the other fails here.

use std::collections::BTreeSet;

use maos_reach::{outside_word, Halt, Stored, REASONS};
use maos_task_store::{is_settled_word, StoredState, FAILURE_REASONS};

/// An added state does not compile until it is listed here, and `ALL` must then hold it.
fn ordinal(state: StoredState) -> usize {
    match state {
        StoredState::Accepted => 0,
        StoredState::Running => 1,
        StoredState::Completed => 2,
        StoredState::Failed => 3,
        StoredState::Halted => 4,
        StoredState::Orphaned => 5,
    }
}

const ALL: [StoredState; 6] = [
    StoredState::Accepted,
    StoredState::Running,
    StoredState::Completed,
    StoredState::Failed,
    StoredState::Halted,
    StoredState::Orphaned,
];

#[test]
fn every_failure_reason_of_the_store_has_a_row() {
    let store: BTreeSet<&str> = FAILURE_REASONS.into_iter().collect();
    let words: BTreeSet<&str> = REASONS.iter().map(|(reason, _)| *reason).collect();
    assert_eq!(store, words);
}

#[test]
fn every_state_has_a_word_and_every_word_the_store_may_be_asked_to_settle_is_accepted() {
    assert!(ALL.into_iter().map(ordinal).eq(0..ALL.len()));
    let halts = [
        Halt::None,
        Halt::Pending,
        Halt::Terminated,
        Halt::Resumed,
        Halt::Overridden,
        Halt::UndecidedAbsent,
    ];
    let reasons = FAILURE_REASONS.into_iter().map(Some).chain([None]);
    let mut settled = 0_usize;
    for state in ALL {
        for reason in reasons.clone() {
            for halt in halts {
                for dispatches_possible in [0, 1] {
                    let stored = Stored {
                        state: state.as_str(),
                        reason,
                        terminal_logged: true,
                        dispatches_possible,
                    };
                    let word = outside_word(stored, None, halt, None);
                    assert_ne!(word.reason, Some("unmapped_state"), "{state:?}");
                    assert_eq!(
                        word.settle,
                        word.settled_code.is_some(),
                        "{state:?} {reason:?}"
                    );
                    let Some(code) = word.settled_code.as_deref() else {
                        continue;
                    };
                    assert!(is_settled_word(code), "the store refuses {code}");
                    // What was settled reads back as the same word.
                    let again = outside_word(stored, Some(code), Halt::Pending, None);
                    assert_eq!(
                        (
                            again.a2a,
                            again.mcp,
                            again.reason,
                            again.retry,
                            again.phrase
                        ),
                        (word.a2a, word.mcp, word.reason, word.retry, word.phrase),
                        "{code}"
                    );
                    assert!(!again.settle);
                    settled += 1;
                }
            }
        }
    }
    assert!(settled > 0);
}
