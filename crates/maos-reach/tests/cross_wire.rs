//! Story 39.7 — one stored task, two faces: the A2A state and the MCP status of every word agree.

use maos_reach::{
    outside_word, A2aState, Block, Halt, McpStatus, Stored, MCP_FAILED_CODE, REASONS,
};

#[test]
fn the_a2a_state_and_the_mcp_status_agree_for_every_row() {
    let states = [
        "accepted",
        "running",
        "halted",
        "completed",
        "failed",
        "orphaned",
        "bogus",
    ];
    let halts = [
        Halt::None,
        Halt::Pending,
        Halt::Terminated,
        Halt::Resumed,
        Halt::Overridden,
        Halt::UndecidedAbsent,
    ];
    let spirits = [None, Some(Block::Halt), Some(Block::Approval)];
    let reasons: Vec<Option<&str>> = REASONS
        .iter()
        .map(|(name, _)| Some(*name))
        .chain([None, Some("bogus")])
        .collect();
    let mut seen = Vec::new();
    for state in states {
        for reason in &reasons {
            for terminal_logged in [false, true] {
                for dispatches_possible in [0, 1] {
                    for halt in halts {
                        for spirit in spirits {
                            let word = outside_word(
                                Stored {
                                    state,
                                    reason: *reason,
                                    terminal_logged,
                                    dispatches_possible,
                                },
                                None,
                                halt,
                                spirit,
                            );
                            let agrees = matches!(
                                (word.a2a, word.mcp),
                                (A2aState::Submitted | A2aState::Working, McpStatus::Working)
                                    | (A2aState::InputRequired, McpStatus::InputRequired)
                                    | (
                                        A2aState::Completed,
                                        McpStatus::Completed { is_error: false }
                                    )
                                    | (A2aState::Failed, McpStatus::Completed { is_error: true })
                                    | (
                                        A2aState::Rejected,
                                        McpStatus::Failed {
                                            code: MCP_FAILED_CODE
                                        }
                                    )
                            );
                            assert!(
                                agrees,
                                "{state} {reason:?} {halt:?} {spirit:?}: {:?} beside {:?}",
                                word.a2a, word.mcp
                            );
                            // The settled code of a terminal word means the same word again.
                            if let Some(code) = &word.settled_code {
                                let again = outside_word(
                                    Stored {
                                        state,
                                        reason: *reason,
                                        terminal_logged,
                                        dispatches_possible,
                                    },
                                    Some(code),
                                    Halt::None,
                                    None,
                                );
                                assert_eq!((again.a2a, again.mcp), (word.a2a, word.mcp), "{code}");
                            }
                            if !seen.contains(&word.a2a.name()) {
                                seen.push(word.a2a.name());
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(seen.len(), 6, "a state was never produced: {seen:?}");
}
