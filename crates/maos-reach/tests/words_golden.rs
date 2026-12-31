//! Every case of the frozen `reach-words-v1` against `outside_word`, and its table against the crate's own.

use std::collections::BTreeSet;

use maos_reach::{
    outside_word, Block, Halt, McpStatus, OutsideWord, Phrase, Retry, Stored, REASONS,
};
use serde_json::{json, Value};

fn fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../maos-eval/fixtures/reach-words-v1")
        .join(name);
    serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap()
}

fn block(name: &str) -> Option<Block> {
    match name {
        "none" => None,
        "halt" => Some(Block::Halt),
        "approval" => Some(Block::Approval),
        other => panic!("unknown block {other}"),
    }
}

fn halt(name: &str) -> Halt {
    match name {
        "none" => Halt::None,
        "pending" => Halt::Pending,
        "terminated" => Halt::Terminated,
        "resumed" => Halt::Resumed,
        "overridden" => Halt::Overridden,
        "undecided_absent" => Halt::UndecidedAbsent,
        other => panic!("unknown halt {other}"),
    }
}

fn rendered(word: &OutsideWord) -> Value {
    let name = |block: Block| match block {
        Block::Halt => "halt",
        Block::Approval => "approval",
    };
    let (status, is_error, code) = match word.mcp {
        McpStatus::Working => ("working", None, None),
        McpStatus::InputRequired => ("input_required", None, None),
        McpStatus::Completed { is_error } => ("completed", Some(is_error), None),
        McpStatus::Failed { code } => ("failed", None, Some(code)),
    };
    json!({
        "a2a_state": word.a2a.name(),
        "mcp_status": status,
        "mcp_is_error": is_error,
        "mcp_error_code": code,
        "reason": word.reason,
        "retry": word.retry.map(|retry| match retry {
            Retry::Safe => "safe",
            Retry::Unknown => "unknown",
            Retry::No => "no",
        }),
        "kind": word.kind.map(name),
        "resolver": word.resolver_operator.then_some("operator"),
        "caller_input": word.caller_input_refused.then_some("not_accepted"),
        "blocked_by": word.blocked_by.map(name),
        "phrase": word.phrase.key(),
        "settle": word.settle,
        "settled_word": word.settled_code,
    })
}

#[test]
fn every_frozen_case_reads_the_same_word() {
    let cases = fixture("cases.json");
    let cases = cases["cases"].as_array().unwrap();
    assert!(!cases.is_empty(), "the golden set holds no case");
    let mut wrong = Vec::new();
    for case in cases {
        let input = &case["input"];
        let word = outside_word(
            Stored {
                state: input["state"].as_str().unwrap(),
                reason: input["reason"].as_str(),
                terminal_logged: input["terminal_logged"].as_bool().unwrap(),
                dispatches_possible: u32::try_from(input["dispatches_possible"].as_u64().unwrap())
                    .unwrap(),
            },
            input["settled"].as_str(),
            halt(input["halt"].as_str().unwrap()),
            block(input["spirit_block"].as_str().unwrap()),
        );
        let got = rendered(&word);
        if got != case["expected"] {
            wrong.push(format!(
                "{}: expected {} got {got}",
                case["id"], case["expected"]
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} cases differ; first: {:#?}",
        wrong.len(),
        cases.len(),
        &wrong[..wrong.len().min(5)]
    );
}

#[test]
fn the_frozen_table_names_the_crates_reasons_and_phrases() {
    let table = fixture("table.json");
    let frozen: BTreeSet<&str> = table["reasons"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .filter(|reason| *reason != "unmapped_reason")
        .collect();
    let built: BTreeSet<&str> = REASONS.iter().map(|(reason, _)| *reason).collect();
    assert_eq!(frozen, built);
    for phrase in [
        Phrase::Submitted,
        Phrase::SubmittedBlocked,
        Phrase::Working,
        Phrase::InputRequiredHalt,
        Phrase::InputRequiredApproval,
        Phrase::Completed,
        Phrase::Failed,
        Phrase::Rejected,
        Phrase::HaltAccepted,
        Phrase::HaltReleasedTaskEnded,
        Phrase::HaltStateUnknown,
    ] {
        assert_eq!(table["phrases"][phrase.key()], phrase.text(), "{phrase:?}");
    }
}
