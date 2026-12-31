#!/usr/bin/env python3
"""Generate the frozen golden set for outside_word, derived from the contract only.

Usage:
    generate.py            write cases.json and table.json beside this file
    generate.py --check    rebuild in memory; exit 1 on any difference; write nothing
"""

import json
import sys
from pathlib import Path

OPEN_POINTS = [
    "table.json allows one retry value per reason, but the queued refusals are "
    "safe or unknown by dispatches_possible; the table records unknown.",
    "A failed task with no stored reason is mapped to unmapped_reason.",
    "A failed task whose stored reason is outside the 22 listed reasons, including "
    "a state-derived name such as orphaned, is mapped to unmapped_reason.",
    "An unlogged terminal outcome is a bare WORKING word: phrase working, and no "
    "reason, retry, kind, resolver, caller_input or blocked_by.",
    "An unlogged halted task with a resolved or unresolvable halt is WORKING by the "
    "row_logged rule, although the contract also says INPUT_REQUIRED returns to "
    "WORKING only for a running task.",
    "halted with a pending halt is INPUT_REQUIRED whether logged or not, because "
    "the row_logged rule covers terminal words only.",
    "A blocked accepted task has blocked_by and resolver only; kind and "
    "caller_input are null.",
    "A blocked running task has a null blocked_by; its block is named by kind.",
    "retry is null on completed and on every non-terminal word.",
    "The four pre-dispatch reasons stay REJECTED and safe even when "
    "dispatches_possible is above 0, because the contract states them "
    "without a condition.",
    "An unknown stored state, once logged, has settle true as the contract says, "
    "although the store may refuse to settle a task it does not hold as terminal.",
    "A settled value outside the closed set has no defined word and has no case.",
    "held_since is not part of the case format and is not asserted.",
]

STATES = ["accepted", "running", "completed", "failed", "orphaned", "halted"]
HALTS = ["none", "pending", "terminated", "resumed", "overridden", "undecided_absent"]
BLOCKS = ["none", "halt", "approval"]

PHRASES = {
    "submitted": "accepted",
    "submitted_blocked": "accepted; the Host's operator holds the Spirit for a decision",
    "working": "running",
    "input_required_halt": "held for a decision by the Host's operator; a reply cannot release it",
    "input_required_approval": "held for an approval by the Host's operator; a reply cannot release it",
    "completed": "completed",
    "failed": "ended with an error",
    "rejected": "not performed",
    "halt_accepted": "the operator accepted the halt as final",
    "halt_released_task_ended": "the operator released the Spirit; this task ended at the halt",
    "halt_state_unknown": "the halt can no longer be resolved by anyone; this task ended",
}

REJECTED_SAFE = [
    "accept_audit_unavailable",
    "assertion_not_replayable",
    "dispatch_refused",
    "peer_origin_unsupported",
]
QUEUED = ["spirit_unloaded", "spirit_quarantined"]
FAILED_UNKNOWN = [
    "interrupted_effect_unknown",
    "interrupted_after_reply",
    "retry_exhausted",
    "dispatch_evidence_unavailable",
    "legacy_interrupted",
    "session_ended",
    "reply_unavailable",
    "deadline_exceeded",
    "session_changed",
    "no_answer",
    "invalid_task",
    "inference_refused",
    "memory_refused",
    "halt_refused",
    "extraction_abstained",
]
FAILED_NO = ["erased"]
LISTED_REASONS = REJECTED_SAFE + QUEUED + FAILED_UNKNOWN + FAILED_NO
HALT_REASONS = ["halt_accepted", "halt_released_task_ended", "halt_state_unknown"]

SETTLED_WORDS = (
    ["completed"]
    + ["rejected:" + reason for reason in REJECTED_SAFE + QUEUED]
    + [
        "failed:" + reason
        for reason in FAILED_UNKNOWN
        + FAILED_NO
        + QUEUED
        + ["orphaned"]
        + HALT_REASONS
        + ["unmapped_state", "unmapped_reason"]
    ]
)


def word(a2a_state, mcp_status, phrase, **fields):
    result = {
        "a2a_state": a2a_state,
        "mcp_status": mcp_status,
        "mcp_is_error": None,
        "mcp_error_code": None,
        "reason": None,
        "retry": None,
        "kind": None,
        "resolver": None,
        "caller_input": None,
        "blocked_by": None,
        "phrase": phrase,
        "settle": False,
        "settled_word": None,
    }
    unknown_fields = set(fields) - set(result)
    if unknown_fields:
        raise ValueError("unknown fields: %s" % sorted(unknown_fields))
    result.update(fields)
    return result


def working():
    return word("TASK_STATE_WORKING", "working", "working")


def input_required(kind):
    return word(
        "TASK_STATE_INPUT_REQUIRED",
        "input_required",
        "input_required_" + kind,
        kind=kind,
        resolver="operator",
        caller_input="not_accepted",
    )


def terminal_word(code, settle):
    """The word that a code of the closed set means."""
    if code not in SETTLED_WORDS:
        raise ValueError("code outside the closed set: %s" % code)
    if code == "completed":
        return word(
            "TASK_STATE_COMPLETED",
            "completed",
            "completed",
            mcp_is_error=False,
            settle=settle,
            settled_word=code,
        )
    word_class, reason = code.split(":", 1)
    if word_class == "rejected":
        return word(
            "TASK_STATE_REJECTED",
            "failed",
            "rejected",
            mcp_error_code=-32603,
            reason=reason,
            retry="safe",
            settle=settle,
            settled_word=code,
        )
    return word(
        "TASK_STATE_FAILED",
        "completed",
        reason if reason in HALT_REASONS else "failed",
        mcp_is_error=True,
        reason=reason,
        retry="no" if reason in FAILED_NO else "unknown",
        settle=settle,
        settled_word=code,
    )


def failed_code(reason, dispatches_possible):
    if reason in REJECTED_SAFE:
        return "rejected:" + reason
    if reason in QUEUED:
        word_class = "rejected" if dispatches_possible == 0 else "failed"
        return word_class + ":" + reason
    if reason in FAILED_UNKNOWN or reason in FAILED_NO:
        return "failed:" + reason
    return "failed:unmapped_reason"


def outside_word(case_input):
    if case_input["settled"] is not None:
        return terminal_word(case_input["settled"], settle=False)

    state = case_input["state"]
    halt = case_input["halt"]
    block = case_input["spirit_block"]

    if state == "accepted":
        if block == "none":
            return word("TASK_STATE_SUBMITTED", "working", "submitted")
        return word(
            "TASK_STATE_SUBMITTED",
            "working",
            "submitted_blocked",
            blocked_by=block,
            resolver="operator",
        )
    if state == "running":
        return working() if block == "none" else input_required(block)
    if state == "halted" and halt == "pending":
        return input_required("halt")

    if state == "completed":
        code = "completed"
    elif state == "failed":
        code = failed_code(case_input["reason"], case_input["dispatches_possible"])
    elif state == "orphaned":
        code = "failed:orphaned"
    elif state == "halted":
        code = "failed:" + {
            "terminated": "halt_accepted",
            "resumed": "halt_released_task_ended",
            "overridden": "halt_released_task_ended",
            "undecided_absent": "halt_state_unknown",
            "none": "halt_state_unknown",
        }[halt]
    else:
        code = "failed:unmapped_state"

    if not case_input["terminal_logged"]:
        return working()
    return terminal_word(code, settle=True)


def build_cases():
    cases = []
    seen = set()

    def add(case_id, state, reason=None, terminal_logged=True,
            dispatches_possible=0, settled=None, halt="none", spirit_block="none"):
        if case_id in seen:
            raise ValueError("duplicate case id: %s" % case_id)
        seen.add(case_id)
        case_input = {
            "state": state,
            "reason": reason,
            "terminal_logged": terminal_logged,
            "dispatches_possible": dispatches_possible,
            "settled": settled,
            "halt": halt,
            "spirit_block": spirit_block,
        }
        expected = outside_word(case_input)
        cases.append({"id": case_id, "input": case_input, "expected": expected})
        return expected

    for state in STATES:
        for halt in HALTS:
            for block in BLOCKS:
                for logged in (False, True):
                    add(
                        "grid/%s/halt=%s/block=%s/logged=%d" % (state, halt, block, logged),
                        state,
                        reason="retry_exhausted" if state == "failed" else None,
                        terminal_logged=logged,
                        dispatches_possible=0 if state == "accepted" else 1,
                        halt=halt,
                        spirit_block=block,
                    )

    for reason in LISTED_REASONS:
        counts = (0, 1, 2) if reason in QUEUED else (0, 2)
        for count in counts:
            for logged in (False, True):
                add(
                    "reason/%s/dispatches=%d/logged=%d" % (reason, count, logged),
                    "failed",
                    reason=reason,
                    terminal_logged=logged,
                    dispatches_possible=count,
                )

    fallbacks = [
        ("unknown", "reason_from_the_future"),
        ("null", None),
        ("state-derived", "orphaned"),
    ]
    for label, reason in fallbacks:
        for count in (0, 2):
            for logged in (False, True):
                add(
                    "fallback/%s/dispatches=%d/logged=%d" % (label, count, logged),
                    "failed",
                    reason=reason,
                    terminal_logged=logged,
                    dispatches_possible=count,
                )

    for halt, block in (("none", "none"), ("pending", "halt"), ("terminated", "approval")):
        for logged in (False, True):
            add(
                "unknown-state/halt=%s/block=%s/logged=%d" % (halt, block, logged),
                "state_from_the_future",
                terminal_logged=logged,
                halt=halt,
                spirit_block=block,
            )

    for state, reason in (
        ("accepted", "erased"),
        ("running", "dispatch_refused"),
        ("completed", "erased"),
        ("orphaned", "dispatch_refused"),
        ("halted", "erased"),
    ):
        add("reason-ignored/%s" % state, state, reason=reason)

    for code in SETTLED_WORDS:
        if code == "completed":
            add(
                "settled/%s/over-failed" % code,
                "failed",
                reason="erased",
                dispatches_possible=2,
                settled=code,
                halt="pending",
                spirit_block="halt",
            )
        else:
            add("settled/%s/over-completed" % code, "completed", settled=code)
        add(
            "settled/%s/over-held-unlogged" % code,
            "running",
            terminal_logged=False,
            dispatches_possible=0 if code.startswith("failed:") else 2,
            settled=code,
            spirit_block="halt",
        )

    # A halt drained by a Spirit stop, then carried back after restart.
    add("story/drained/1-held", "halted", halt="pending", dispatches_possible=1)
    first = add("story/drained/2-drained", "halted",
                halt="undecided_absent", dispatches_possible=1)
    later = add("story/drained/3-carried-back", "halted", halt="pending",
                spirit_block="halt", dispatches_possible=1,
                settled=first["settled_word"])
    require_sticky(first, later, "halt_state_unknown")

    # A resolved halt, seen again after restart.
    for resolution, reason in (
        ("terminated", "halt_accepted"),
        ("resumed", "halt_released_task_ended"),
        ("overridden", "halt_released_task_ended"),
    ):
        prefix = "story/resolved-%s" % resolution
        add(prefix + "/1-held", "halted", halt="pending", dispatches_possible=1)
        first = add(prefix + "/2-resolved", "halted",
                    halt=resolution, dispatches_possible=1)
        for seen_halt in ("none", "undecided_absent", "pending"):
            later = add(
                "%s/3-after-restart-%s" % (prefix, seen_halt),
                "halted",
                halt=seen_halt,
                dispatches_possible=1,
                settled=first["settled_word"],
            )
            require_sticky(first, later, reason)

    return cases


def require_sticky(first, later, reason):
    if not first["settle"] or later["settle"] or first["reason"] != reason:
        raise ValueError("sticky story broken for %s" % reason)
    if dict(first, settle=False) != later:
        raise ValueError("settled word changed for %s" % reason)


def build_table():
    reasons = {}
    for names, word_class, retry in (
        (REJECTED_SAFE, "rejected", "safe"),
        (QUEUED, "queued", "unknown"),
        (FAILED_UNKNOWN, "failed", "unknown"),
        (FAILED_NO, "failed", "no"),
        (["unmapped_reason"], "fallback", "unknown"),
    ):
        for name in names:
            reasons[name] = {"class": word_class, "retry": retry}
    return {
        "states": STATES,
        "reasons": reasons,
        "phrases": PHRASES,
        "settled_words": SETTLED_WORDS,
    }


def render(document):
    return (json.dumps(document, indent=2, sort_keys=True) + "\n").encode("utf-8")


def main(argv):
    if argv not in ([], ["--check"]):
        sys.stderr.write("usage: generate.py [--check]\n")
        return 2

    directory = Path(__file__).resolve().parent
    outputs = {
        "cases.json": render({"cases": build_cases()}),
        "table.json": render(build_table()),
    }

    if not argv:
        for name, content in outputs.items():
            (directory / name).write_bytes(content)
        return 0

    status = 0
    for name, content in outputs.items():
        try:
            current = (directory / name).read_bytes()
        except OSError as error:
            sys.stderr.write("%s: cannot read: %s\n" % (name, error))
            status = 1
            continue
        if current != content:
            sys.stderr.write("%s: differs from the generated content\n" % name)
            status = 1
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
