#!/usr/bin/env python3
"""Golden fixture generator for Epic 43, task-crash-v1.

The case table below is the only source of the fixture's JSON files and of manifest.json.
It is written from contract.yaml v0.4.1 of
_bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/
arch-epic-epic-43-durable-tasks-and-checked-ordering/ (sections crash_points, measurement,
fixture, attempts_and_recovery) and the design's section 9 crash matrix, with the rulings of
2026-12-24 applied: OD-1 B (empty default list; the only class that can qualify is
native.mira.peer_signal), OD-2 B, OD-3 A.  Python >= 3.9, standard library only.  No MAOS code
is imported or run, and the Rust evaluator is not consulted: this script is the second reader
of the fixture's invariants (--check), so a fault in the evaluator cannot also hide a fault in
the fixture.

Usage
    python3 generate.py                       write the directory this file lives in
    python3 generate.py --check               regenerate in memory, compare every byte, check invariants
    python3 generate.py --against-contract C  compare cases, points, tests and owners with crash_points of C
    python3 generate.py --out DIR             write the generated tree to DIR instead
"""
from __future__ import annotations

import sys

sys.dont_write_bytecode = True  # --check must never write into the tree

import argparse
import hashlib
import json
import os
import re

REVISION = "task-crash-v1"
CONTRACT_VERSION = "0.4.1"
MANIFEST_SCHEMA = "maos.golden-fixture.v1"
HERE = os.path.dirname(os.path.abspath(__file__))
HAND_WRITTEN = ("README.md", "generate.py", "tests/second_reader.py")  # hashed from disk, never generated
GENERATED = (
    "cases.json",
    "crash-boundary-manifest.json",
    "safe-classes.json",
    "observations.json",
    "bands.json",
)
GENERATOR_AUTHOR = (
    "Amelia, BMad developer agent, story 43.0 build session, from the contract and the design "
    "before any evaluator existed; the story's own evaluator and harness are written in the "
    "same session, so INV-8 independence rests on this script's --check, which re-reads the "
    "fixture without any evaluator code"
)
GENERATOR_METHOD = (
    "table below transcribed from contract.yaml v0.4.1 crash_points and design section 9; "
    "--against-contract compares it with the contract text so a transcription slip fails"
)

SAFE = "native.mira.peer_signal"
ANNOUNCE_LINE = "crash-point {point}"

# --- the outcome vocabulary (contract: epic "Outcome set", attempts_and_recovery reasons) ---
TERMINAL = ["completed", "halted", "orphaned"]
FAILED_REASONS = [
    # added by this epic
    "interrupted_effect_unknown",
    "retry_exhausted",
    "accept_audit_unavailable",
    "dispatch_evidence_unavailable",
    "assertion_not_replayable",
    "legacy_interrupted",
    # kept from today
    "dispatch_refused",
    "session_ended",
    "spirit_unloaded",
    "spirit_quarantined",
    "reply_unavailable",
    # erasure of a live task (contract erasure.protocol)
    "erased",
]

# --- the story that owns each case (contract crash_points.case_owner) ---
CASE_OWNER = {}
for _story, _cases in {
    "43.2": ["K02"],
    "43.3": ["K01", "K07", "K20", "K23"],
    "43.4": ["K03", "K04", "K05", "K06", "K19", "K40"],
    "43.5": ["K41"],
    "43.6": ["K14", "K15", "K16", "K17", "K36"],
    "43.8": ["K08", "K09", "K10", "K11", "K12", "K13", "K18", "K21", "K22", "K32", "K33", "K34", "K35"],
    "43.10": ["K24", "K25", "K26", "K27", "K28", "K38"],
    "43.11": ["K29", "K30", "K31", "K37", "K39"],
}.items():
    for _case in _cases:
        CASE_OWNER[_case] = _story

# --- the declared boundaries: one per distinct point of contract crash_points ---
# (name, kind).  The story that builds a point's hook is the earliest owner of a case on it.  Kinds: kill
# (process stops there), fault (an I/O error is
# injected there), restart (a boot condition), restore (a restored state), input (a late or stale input).
POINTS = [
    ("task_store.accept.before_commit", "kill"),
    ("task_store.commit.sync_fault", "fault"),
    ("accept.after_store_commit", "kill"),
    ("audit.append_once.before_commit", "kill"),
    ("audit.append_once.after_commit", "kill"),
    ("accept.after_marker", "kill"),
    ("accept.after_response", "kill"),
    ("attempt.after_begin_commit", "kill"),
    ("dispatch.after_marker", "kill"),
    ("runner.mid_turn", "kill"),
    ("reply.after_reply_row", "kill"),
    ("terminal.before_commit", "kill"),
    ("terminal.sync_fault", "fault"),
    ("terminal.after_commit", "kill"),
    ("audit.terminal_row.after_commit", "kill"),
    ("publish.after_marker", "kill"),
    ("recovery.mid_pass", "kill"),
    ("rotation.mid_seal_and_after_expiry", "kill"),
    ("attempt.second_dispatch_marker_commit", "kill"),
    ("boot.no_runner", "restart"),
    ("migrate.mid_import", "kill"),
    ("erase.after_intent", "kill"),
    ("erase.after_content_delete", "kill"),
    ("erase.after_mapping_delete_and_tombstone", "kill"),
    ("erase.before_wal_truncate", "kill"),
    ("erase.after_complete", "kill"),
    ("restore.store_behind_log", "restore"),
    ("restore.log_behind_store", "restore"),
    ("restore.store_missing_with_marker", "restore"),
    ("attempt.second_begin_commit", "kill"),
    ("dispatch.after_marker_then_expiry", "kill"),
    ("terminal.stale_attempt", "input"),
    ("recovery.requires_assertion", "restart"),
    ("claims.retirement_step", "kill"),
    ("restore.log_only_rolled_back_before_dispatch", "restore"),
    ("erase.live_task", "input"),
    ("restore.after_ledger_pruning", "restore"),
    ("audit.append_once.fault", "fault"),
    ("dispatch.assignment_row_fault", "fault"),
]


# --- per point: the story that writes the hook's code, whether a source hook is needed, and when it fires ---
# (hook story, needs a source hook, fires_on).  A point with no source hook is produced by the harness through the
# Host's public surface or by a restart and a restore of files; the evaluator does not look for it in source.
POINT_META = {
    "task_store.accept.before_commit": ("43.2", True, "inside the accept transaction, before COMMIT"),
    "task_store.commit.sync_fault": ("43.2", True, "an injected I/O error from the synchronous check after the accept transaction"),
    "accept.after_store_commit": ("43.3", True, "after the accept transaction is durable, before any audit row is appended"),
    "audit.append_once.before_commit": ("43.4", True, "inside the append-once transaction for the event kind `accepted`, before COMMIT; armed with event=accepted so the boot-time `store_opened` append never fires it"),
    "audit.append_once.after_commit": ("43.4", True, "after the append-once transaction for event kind `accepted` committed, before the marker is set; armed with event=accepted"),
    "accept.after_marker": ("43.4", True, "after acceptance_logged is set, before the task is queued to its pump"),
    "accept.after_response": ("43.3", True, "after the acknowledgement is written to the caller and before the enqueue wakes the pump, so no attempt exists"),
    "attempt.after_begin_commit": ("43.5", True, "after begin_attempt committed, before mark_dispatching"),
    "dispatch.after_marker": ("43.5", True, "after mark_dispatching committed and synced, before the router or handle_task is called"),
    "runner.mid_turn": ("43.5", True, "while the runner is executing the turn, after the assignment was delivered"),
    "reply.after_reply_row": ("43.6", True, "after the reply row is appended, before the terminal commit"),
    "terminal.before_commit": ("43.6", True, "inside the terminal transaction, before COMMIT, with the reply and any halt held in memory"),
    "terminal.sync_fault": ("43.6", True, "an injected I/O error from the synchronous check after the terminal transaction"),
    "terminal.after_commit": ("43.6", True, "after the terminal transaction is durable, before the terminal audit row is appended"),
    "audit.terminal_row.after_commit": ("43.6", True, "after the append-once transaction for event kind `terminal` committed, before terminal_logged is set; armed with event=terminal"),
    "publish.after_marker": ("43.6", True, "after terminal_logged is set, before publish(task_id) runs"),
    "recovery.mid_pass": ("43.8", True, "after the first task of recovery pass 1 is handled, before the second"),
    "rotation.mid_seal_and_after_expiry": ("43.4", True, "the process stops while the log segment is being sealed; the harness then runs rotation and segment expiry to completion between the kill and the restart"),
    "attempt.second_dispatch_marker_commit": ("43.5", True, "after the second mark_dispatching of one task committed, before delivery"),
    "boot.no_runner": ("43.8", False, "at restart: the harness changes the configured cast so a task's target has no runner"),
    "migrate.mid_import": ("43.3", True, "after the first legacy task is imported, before the second"),
    "erase.after_intent": ("43.10", True, "after the erase intent transaction committed"),
    "erase.after_content_delete": ("43.10", True, "after the sealed content and wrapped key are deleted"),
    "erase.after_mapping_delete_and_tombstone": ("43.10", True, "after the transaction that deletes the mappings and inserts their tombstones committed"),
    "erase.before_wal_truncate": ("43.10", True, "after both erase transactions, before the WAL is truncated"),
    "erase.after_complete": ("43.10", True, "after erasure was reported complete"),
    "restore.store_behind_log": ("43.11", False, "files: the harness restores an older task store beside a newer log, then starts the Host"),
    "restore.log_behind_store": ("43.11", False, "files: the harness restores an older log beside a newer task store, then starts the Host"),
    "restore.store_missing_with_marker": ("43.11", False, "files: the harness deletes the task store and keeps the sidecar marker, then starts the Host"),
    "attempt.second_begin_commit": ("43.5", True, "after the second begin_attempt of one task committed, before mark_dispatching"),
    "dispatch.after_marker_then_expiry": ("43.5", True, "after mark_dispatching, as dispatch.after_marker; the harness then expires the log segment holding the assignment row before the restart"),
    "terminal.stale_attempt": ("43.6", False, "input: the harness delivers a late wire reply, or calls terminalize, naming a superseded attempt while a later attempt runs"),
    "recovery.requires_assertion": ("43.8", False, "at restart: recovery meets a non-terminal task whose requires_assertion is set"),
    "claims.retirement_step": ("43.4", True, "after the claim-retirement step named by the variant (1, 2 or 3); armed with step=N"),
    "restore.log_only_rolled_back_before_dispatch": ("43.11", False, "files: the harness restores only the log to a point before the assignment row, then starts the Host"),
    "erase.live_task": ("43.10", False, "input: the harness erases the task while its turn is running, then delivers a late result or retries the key"),
    "restore.after_ledger_pruning": ("43.11", False, "files: the harness prunes task and ledger rows past retention while their audit rows remain, then starts the Host"),
    "audit.append_once.fault": ("43.4", True, "an injected I/O error at the append-once call for event kind `accepted`; the process is not killed"),
    "dispatch.assignment_row_fault": ("43.5", True, "an injected I/O error at the router's assignment-row write after the dispatch marker; the process is not killed"),
}

ARMING = {
    "kill": "The Host prints the announce line at the point and stops; the harness then sends SIGKILL.",
    "fault": "The Host injects the I/O error at the point and prints the announce line; it is never killed. The harness reads the outcome live and again after one clean restart (outcome_unchanged_across_restart).",
    "restart": "No source hook: the harness restarts the Host under a changed condition. A case with a setup point first kills the Host there.",
    "restore": "No source hook: the harness restores files while the Host is stopped, then starts it.",
    "input": "No source hook: the harness injects a late or stale input through the Host's own interfaces.",
    "setup": "A setup point is a kill point the harness arms before the case's own condition, so the state it starts from is the same every run.",
}

# --- the named observations a case may require (set-compared, never counted) ---
OBSERVATIONS = [
    ("first_request_left_no_task", "The request killed before the store commit left no task; the retry was handled as a first request."),
    ("typed_fence_task_store_fenced", "The Host answered with the typed fence task_store_fenced."),
    ("typed_fence_reported", "The Host refused with a typed fence (the contract names no code for a restore mismatch)."),
    ("nothing_runs_while_fenced", "No task was delivered or started while the fence stood."),
    ("open_refused_until_fence_cleared", "The next open of the store refused until an operator cleared the fence."),
    ("committed_state_read_after_fence_cleared", "After the fence was cleared the store showed exactly what had committed."),
    ("keyed_retry_returns_original_task", "A retry under the same scoped key returned the original task id."),
    ("acceptance_row_written_once", "Exactly one acceptance row exists for the task, whatever recovery repeated."),
    ("terminal_state_visible_on_get_after_restart", "A read of the task after the restart showed a terminal state."),
    ("inference_port_never_called", "No inference port call was made by the re-run."),
    ("no_redelivery_after_restart", "No frame was delivered a second time after the restart for a task whose dispatch was marked."),
    ("no_caller_saw_terminal_answer_before_commit", "Measured from outside the process: no caller saw a terminal answer before the terminal commit."),
    ("answer_seen_survives_restart", "Measured from outside the process: the answer read after the first restart equals the answer read after a second, clean restart."),
    ("never_reported_completed", "The task was never reported completed, whatever was in memory at the kill."),
    ("no_execution_after_restart", "Recovery executed nothing for the task; it only finished bookkeeping."),
    ("terminal_row_written_once", "Exactly one terminal audit row exists for the task."),
    ("outcome_unchanged_across_restart", "The outcome read after the restart equals the outcome committed before the kill."),
    ("published_once", "Peers saw one terminal publication for the task."),
    ("second_pass_finishes_and_third_changes_nothing", "A second recovery pass finished the work and a third pass changed nothing."),
    ("acceptance_row_not_duplicated_after_expiry", "After the acceptance row's segment expired, no second row was inserted."),
    ("claim_names_original_frame", "The permanent claim names the frame id of the original acceptance row."),
    ("both_callers_same_task_id", "Both concurrent callers of one scoped key were given the same task id."),
    ("one_task_per_scoped_key", "The ledger holds one task for the scoped key."),
    ("no_task_left_non_terminal", "After the restart no task stayed queued or running."),
    ("import_idempotent_by_task_id", "The legacy import, repeated after the kill, produced one task per old task id."),
    ("sentinel_decrypts_before_erasure", "Before erasure the planted sentinel decrypted from the store with the key present."),
    ("erasure_completes_before_intake_opens", "Recovery finished the interrupted erasure before intake opened."),
    ("no_delivery_or_admission_for_erased_identity", "No delivery or admission happened for the identity once the intent committed."),
    ("mapping_and_tombstone_commit_together", "The scoped-key mappings were deleted and their tombstones inserted in one transaction."),
    ("tombstone_present", "A tombstone with the task's deadline exists for each deleted mapping."),
    ("wal_truncated_before_completion_reported", "Completion was reported only after the WAL was truncated and verified."),
    ("retry_creates_no_task", "A retry under the tombstone created no task."),
    ("sentinel_absent_from_store_bytes", "The sentinel is absent from the database, the WAL and a byte scan."),
    ("ciphertext_wrapped_key_and_index_rows_gone", "The ciphertext, the wrapped key and the index rows are gone."),
    ("host_refuses_to_start_until_repaired", "The Host did not start until an operator repaired the state."),
    ("empty_store_never_created", "No empty store was created in place of the missing one."),
    ("normal_start_no_fence", "The Host started normally and wrote no fence."),
    ("retired_task_reads_normally", "A task whose claims were retired reads as it did before."),
    ("claim_counter_decremented_once", "The log's byte counter fell once for the retired claims, not twice."),
    ("day_eight_reboot_healthy", "A reboot after the replay window fenced nothing."),
    ("stale_input_refused", "The stale attempt's input was refused."),
    ("only_current_attempt_finishes", "Only the current attempt's result became the task's outcome."),
    ("late_result_refused_and_never_stored", "A late runner result for the erased task was refused and never stored."),
    ("retry_returns_no_new_task_until_deadline", "A retry during the window created no task."),
    ("tombstone_carries_task_deadline", "The tombstone expires at the task's own replay deadline."),
    ("zero_redeliveries", "After the log was restored alone, no frame was delivered again."),
    ("no_delivery_after_log_fault", "No frame was delivered for the task after the log append failed."),
    ("no_dispatch_before_assertion_check", "No dispatch of any attempt happened before the assertion check failed the task."),
]
OBS_NAMES = {n for n, _ in OBSERVATIONS}

# --- the case table ---
NOT_RUN_HOOK = "needs the crash-point hook {point}, which no code declares on this revision"


def task(label, permitted, ack="required", required=True, d=1):
    return {
        "label": label,
        "required": required,
        "ack": ack,
        "permitted": list(permitted),
        "deliveries": d,  # exact deliveries counted at the receiving runner over all attempts
        "attempts": d,  # exact distinct attempts delivered: one delivery per attempt (OD-2 B)
    }


def failed(reason):
    return "failed:" + reason


def entry(case, point, test, tasks, observations, *, variant=None, cls="installed.*", safe=(),
          grading="ids", effect_receiver=False, today=None, note=None, setup=None):
    story = CASE_OWNER[case]
    if today is None:
        today = {"runs": False, "trigger": None, "stands_in": None,
                 "reason": NOT_RUN_HOOK.format(point=point)}
    e = {
        "id": case + ("/" + variant if variant else ""),
        "case": case,
        "variant": variant,
        "point": point,
        "story": story,
        "contract_test": test,
        "grading": grading,
        "class": cls,
        "safe_classes": list(safe),
        "effect_receiver": effect_receiver,
        "setup": setup,
        "tasks": tasks,
        "observations": list(observations),
        "today": today,
    }
    if note:
        e["note"] = note
    return e


def runs(trigger, stands_in):
    return {"runs": True, "trigger": trigger, "stands_in": stands_in, "reason": None}


def not_run(reason):
    return {"runs": False, "trigger": None, "stands_in": None, "reason": reason}


SETUP_MARKER = {"point": "accept.after_marker",
                "note": "the task is committed, logged and marked, and the process stops before it is queued: no attempt exists, so the case that follows is deterministic"}

ENTRIES = [
    entry("K01", "task_store.accept.before_commit", "task_crash::k01_kill_before_store_commit",
          [task("t1", ["completed"])], ["first_request_left_no_task"],
          note="t1 is the retried request; the request killed before the commit left no task and no acknowledgement"),
    entry("K02", "task_store.commit.sync_fault", "task_crash::k02_ambiguous_accept_commit_fences",
          [task("t1", ["completed"], ack="never", required=False)],
          ["typed_fence_task_store_fenced", "nothing_runs_while_fenced", "open_refused_until_fence_cleared",
           "committed_state_read_after_fence_cleared"],
          note="the commit is uncertain: t1 may or may not be in the ledger, and if it is it runs after the fence is cleared"),
    entry("K03", "accept.after_store_commit", "task_crash::k03_kill_after_store_commit_before_acceptance_row",
          [task("t1", ["completed"])], ["keyed_retry_returns_original_task", "acceptance_row_written_once"],
          note="the caller retries under its key after the restart and is acknowledged"),
    entry("K04", "audit.append_once.before_commit", "task_crash::k04_kill_inside_acceptance_append",
          [task("t1", ["completed"], ack="never")], ["acceptance_row_written_once"],
          note="no retry: a committed task nobody saw acknowledged is in the denominator and must reach one outcome"),
    entry("K05", "audit.append_once.after_commit", "task_crash::k05_kill_after_acceptance_row_before_marker",
          [task("t1", ["completed"])], ["keyed_retry_returns_original_task", "acceptance_row_written_once"],
          note="the caller retries under its key after the restart and is acknowledged"),
    entry("K06", "accept.after_marker", "task_crash::k06_kill_after_marker_before_enqueue",
          [task("t1", ["completed"], ack="never")], ["acceptance_row_written_once"],
          note="no retry: committed, never acknowledged, still in the denominator"),
    entry("K07", "accept.after_response", "task_crash::k07_kill_after_acknowledgement",
          [task("t1", ["completed"])], ["terminal_state_visible_on_get_after_restart"],
          note="the hook stops the process after the response is written and before the enqueue wakes the pump, so no attempt exists",
          today=runs("accept_row", "the client holds the acknowledgement and the harness kills as soon as the accept row is readable; "
                     "the exact point (after the response) cannot be told from outside on this revision")),
    entry("K08", "attempt.after_begin_commit", "task_crash::k08_kill_after_attempt_row_before_dispatch_marker",
          [task("t1", ["completed"])], []),
    entry("K09", "dispatch.after_marker", "task_crash::k09_native_signal_task_killed_after_claim_is_rerun_once_without_inference",
          [task("t1", ["completed"], d=1)], ["inference_port_never_called"],
          cls=SAFE, safe=[SAFE],
          today=not_run(NOT_RUN_HOOK.format(point="dispatch.after_marker")
                        + "; the replay-safe list and a class declaration exist only from story 43.5")),
    entry("K10", "dispatch.after_marker", "task_crash::k10_installed_task_killed_after_claim_fails",
          [task("t1", [failed("interrupted_effect_unknown")], d=0)], ["no_redelivery_after_restart"]),
    entry("K11", "runner.mid_turn", "task_crash::k11_kill_mid_turn_by_class",
          [task("t1", [failed("interrupted_effect_unknown")])], ["no_redelivery_after_restart"],
          variant="installed_unknown",
          today=runs("assignment_row", "the runner is frozen with SIGSTOP once the session is warm, the task is asked, and the harness kills "
                     "as soon as the TaskAssign row is readable: a turn is running and unanswered")),
    entry("K11", "runner.mid_turn", "task_crash::k11_kill_mid_turn_by_class",
          [task("t1", ["completed"], d=2)], ["inference_port_never_called"],
          variant="native_peer_signal", cls=SAFE, safe=[SAFE],
          today=not_run(NOT_RUN_HOOK.format(point="runner.mid_turn")
                        + "; a peer signal task needs an A2A peer and the replay-safe list of story 43.5")),
    entry("K12", "reply.after_reply_row", "task_crash::k12_kill_after_reply_row_before_terminal",
          [task("t1", ["completed"], d=2)],
          ["no_caller_saw_terminal_answer_before_commit", "inference_port_never_called"],
          variant="peer_signal_safe", cls=SAFE, safe=[SAFE],
          today=not_run(NOT_RUN_HOOK.format(point="reply.after_reply_row")
                        + "; a peer signal task needs an A2A peer and the replay-safe list of story 43.5")),
    entry("K12", "reply.after_reply_row", "task_crash::k12_kill_after_reply_row_before_terminal",
          [task("t1", [failed("interrupted_effect_unknown")])],
          ["no_caller_saw_terminal_answer_before_commit"],
          variant="unsafe_class",
          today=runs("reply_row", "the harness kills as soon as the reply row of the task is readable; the terminal commit of "
                     "this revision is a later, separate step")),
    entry("K13", "terminal.before_commit", "task_crash::k13_unsafe_turn_halt_and_reply_then_kill_never_completed",
          [task("t1", [failed("interrupted_effect_unknown")])], ["never_reported_completed"],
          cls="native.mira.operator_turn",
          note="a halt and a reply exist only in memory at the kill; recovery fails the task and never completes it"),
    entry("K14", "terminal.sync_fault", "task_crash::k14_ambiguous_terminal_commit_fences",
          [task("t1", ["completed", failed("interrupted_effect_unknown")])],
          ["typed_fence_task_store_fenced", "open_refused_until_fence_cleared"],
          note="the terminal commit is uncertain: either it landed (completed) or it did not and the reply row existed"),
    entry("K15", "terminal.after_commit", "task_crash::k15_kill_after_terminal_commit_before_terminal_row",
          [task("t1", ["completed"])],
          ["no_execution_after_restart", "terminal_row_written_once", "outcome_unchanged_across_restart",
           "no_caller_saw_terminal_answer_before_commit", "answer_seen_survives_restart"], variant="completed"),
    entry("K15", "terminal.after_commit", "task_crash::k15_kill_after_terminal_commit_before_terminal_row",
          [task("t1", ["halted"])],
          ["no_execution_after_restart", "terminal_row_written_once", "outcome_unchanged_across_restart"], variant="halted",
          note="the task ended halted before the kill; a restart never turns a committed halt into anything else"),
    entry("K15", "terminal.after_commit", "task_crash::k15_kill_after_terminal_commit_before_terminal_row",
          [task("t1", [failed("dispatch_refused")], d=0)],
          ["no_execution_after_restart", "terminal_row_written_once", "outcome_unchanged_across_restart"], variant="failed",
          note="the task ended failed (its dispatch was refused) before the kill; a restart never re-runs or upgrades a committed failure"),
    entry("K16", "audit.terminal_row.after_commit", "task_crash::k16_kill_after_terminal_row_before_marker",
          [task("t1", ["completed"])], ["terminal_row_written_once", "outcome_unchanged_across_restart"]),
    entry("K17", "publish.after_marker", "task_crash::k17_kill_after_terminal_before_publication",
          [task("t1", ["completed"])],
          ["published_once", "outcome_unchanged_across_restart", "no_caller_saw_terminal_answer_before_commit",
           "answer_seen_survives_restart"]),
    entry("K18", "recovery.mid_pass", "task_crash::k18_kill_inside_recovery_then_recover_twice",
          [task("t1", ["completed"]), task("t2", ["completed"]),
           task("t3", [failed("interrupted_effect_unknown")])],
          ["second_pass_finishes_and_third_changes_nothing"],
          note="t1 accepted and never dispatched, t2 terminal with its row unwritten, t3 dispatched on an unsafe class"),
    entry("K19", "rotation.mid_seal_and_after_expiry", "task_crash::k19_rotation_and_expiry_between_kill_and_restart",
          [task("t1", ["completed"])],
          ["acceptance_row_not_duplicated_after_expiry", "claim_names_original_frame", "keyed_retry_returns_original_task"]),
    entry("K20", "accept.after_store_commit", "task_crash::k20_concurrent_identical_requests_across_a_kill",
          [task("t1", ["completed"])], ["both_callers_same_task_id", "one_task_per_scoped_key"],
          today=runs("accept_row", "two identical keyed asks are in flight, the harness kills as soon as an accept row is readable, "
                     "then retries the key once after the restart")),
    entry("K21", "attempt.second_dispatch_marker_commit", "task_crash::k21_second_marked_dispatch_exhausts_retries",
          [task("t1", [failed("retry_exhausted")], d=1)], [], cls=SAFE, safe=[SAFE]),
    entry("K22", "boot.no_runner", "task_crash::k22_restart_with_no_remaining_target",
          [task("t1", [failed("spirit_unloaded")], d=0)], ["no_task_left_non_terminal"], variant="installed_only", setup=SETUP_MARKER,
          today=not_run("the harness has no verified way to hand a native Spirit a task through the door, so the task whose "
                        "target disappears cannot be made; story 43.8 builds the recovery this variant grades")),
    entry("K22", "boot.no_runner", "task_crash::k22_restart_with_no_remaining_target",
          [task("t1", [failed("spirit_unloaded")], d=0)], ["no_task_left_non_terminal"], variant="native_only", setup=SETUP_MARKER,
          today=runs("accept_row", "the harness kills as soon as the accept row of a task for the installed Spirit is readable, then "
                     "restarts a cast that holds only the native Spirit, so the task's target is gone")),
    entry("K22", "boot.no_runner", "task_crash::k22_restart_with_no_remaining_target",
          [task("t1", [failed("spirit_unloaded")], d=0)], ["no_task_left_non_terminal"], variant="no_target", setup=SETUP_MARKER,
          today=not_run("a Host with an empty cast is not known to start on this revision; story 43.8 builds the boot path this "
                        "variant grades")),
    entry("K23", "migrate.mid_import", "task_crash::k23_kill_during_legacy_import",
          [task("l1", ["completed"], ack="either"), task("l2", [failed("legacy_interrupted")], ack="either", d=0)],
          ["import_idempotent_by_task_id"],
          note="l1 and l2 were accepted by the previous binary; l1 has a terminal record, l2 only its accept row"),
    entry("K24", "erase.after_intent", "task_crash::k24_erase_kill_after_intent",
          [task("t1", ["completed"])],
          ["sentinel_decrypts_before_erasure", "erasure_completes_before_intake_opens",
           "no_delivery_or_admission_for_erased_identity"]),
    entry("K25", "erase.after_content_delete", "task_crash::k25_erase_kill_after_content_delete",
          [task("t1", ["completed"])],
          ["sentinel_decrypts_before_erasure", "erasure_completes_before_intake_opens",
           "no_delivery_or_admission_for_erased_identity"]),
    entry("K26", "erase.after_mapping_delete_and_tombstone", "task_crash::k26_erase_kill_after_mapping_delete_and_tombstone_commit",
          [task("t1", ["completed"])],
          ["sentinel_decrypts_before_erasure", "erasure_completes_before_intake_opens",
           "no_delivery_or_admission_for_erased_identity", "mapping_and_tombstone_commit_together"]),
    entry("K27", "erase.before_wal_truncate", "task_crash::k27_erase_kill_before_wal_truncate",
          [task("t1", ["completed"])],
          ["sentinel_decrypts_before_erasure", "tombstone_present", "wal_truncated_before_completion_reported",
           "retry_creates_no_task"]),
    entry("K28", "erase.after_complete", "task_crash::k28_erase_kill_after_completion",
          [task("t1", ["completed"])],
          ["sentinel_decrypts_before_erasure", "sentinel_absent_from_store_bytes",
           "ciphertext_wrapped_key_and_index_rows_gone", "retry_creates_no_task"]),
    entry("K29", "restore.store_behind_log", "task_crash::k29_task_store_older_than_log_fences", [],
          ["typed_fence_reported", "host_refuses_to_start_until_repaired"], grading="observations_only",
          note="the Host does not start, so no task outcome can be read; the case is graded on the fence alone"),
    entry("K30", "restore.log_behind_store", "task_crash::k30_log_older_than_store_marker_fences", [],
          ["typed_fence_reported", "host_refuses_to_start_until_repaired"], grading="observations_only",
          note="the Host does not start, so no task outcome can be read; the case is graded on the fence alone"),
    entry("K31", "restore.store_missing_with_marker", "task_crash::k31_missing_store_with_marker_fences", [],
          ["typed_fence_reported", "host_refuses_to_start_until_repaired", "empty_store_never_created"],
          grading="observations_only",
          note="the Host does not start, so no task outcome can be read; the case is graded on the fence alone"),
    entry("K32", "attempt.second_begin_commit", "task_crash::k32_second_attempt_never_marked_is_abandoned_and_a_third_runs",
          [task("t1", ["completed"], d=2)], [], cls=SAFE, safe=[SAFE]),
    entry("K33", "dispatch.after_marker_then_expiry", "task_crash::k33_dispatched_unsafe_task_across_segment_expiry_fails",
          [task("t1", [failed("interrupted_effect_unknown")])], ["no_redelivery_after_restart"]),
    entry("K34", "terminal.stale_attempt", "task_crash::k34_stale_attempt_cannot_finish_the_task",
          [task("t1", ["completed"], d=2)], ["stale_input_refused", "only_current_attempt_finishes"],
          variant="late_wire_reply", cls=SAFE, safe=[SAFE]),
    entry("K34", "terminal.stale_attempt", "task_crash::k34_stale_attempt_cannot_finish_the_task",
          [task("t1", ["completed"], d=2)], ["stale_input_refused", "only_current_attempt_finishes"],
          variant="stale_store_proposal", cls=SAFE, safe=[SAFE]),
    entry("K35", "recovery.requires_assertion", "task_crash::k35_recovered_task_needing_an_assertion_fails_before_any_dispatch",
          [task("t1", [failed("assertion_not_replayable")], d=0)], ["no_dispatch_before_assertion_check"],
          setup=SETUP_MARKER),
    entry("K36", "claims.retirement_step", "task_crash::k36_claim_retirement_is_crash_safe_and_day_eight_reboot_is_healthy",
          [task("t1", ["completed"])],
          ["retired_task_reads_normally", "claim_counter_decremented_once", "day_eight_reboot_healthy"],
          variant="after_step_1"),
    entry("K36", "claims.retirement_step", "task_crash::k36_claim_retirement_is_crash_safe_and_day_eight_reboot_is_healthy",
          [task("t1", ["completed"])],
          ["retired_task_reads_normally", "claim_counter_decremented_once", "day_eight_reboot_healthy"],
          variant="after_step_2"),
    entry("K36", "claims.retirement_step", "task_crash::k36_claim_retirement_is_crash_safe_and_day_eight_reboot_is_healthy",
          [task("t1", ["completed"])],
          ["retired_task_reads_normally", "claim_counter_decremented_once", "day_eight_reboot_healthy"],
          variant="after_step_3"),
    entry("K37", "restore.log_only_rolled_back_before_dispatch",
          "task_crash::k37_log_restored_alone_to_before_dispatch_causes_zero_redeliveries",
          [task("t1", [failed("interrupted_effect_unknown")])], ["zero_redeliveries"],
          note="the one delivery counted is the original one made before the log was restored"),
    entry("K38", "erase.live_task", "task_crash::k38_erasing_a_live_task_fences_terminalizes_and_tombstones_with_its_deadline",
          [task("t1", [failed("erased")])], ["late_result_refused_and_never_stored"], variant="late_runner_result"),
    entry("K38", "erase.live_task", "task_crash::k38_erasing_a_live_task_fences_terminalizes_and_tombstones_with_its_deadline",
          [task("t1", [failed("erased")])],
          ["retry_returns_no_new_task_until_deadline", "tombstone_carries_task_deadline"], variant="retry_during_window"),
    entry("K39", "restore.after_ledger_pruning", "task_crash::k39_reboot_after_task_pruning_with_audit_rows_present_is_healthy", [],
          ["normal_start_no_fence"], grading="observations_only",
          note="task and ledger rows were pruned while their audit rows remain; only claims are compared, so nothing fences"),
    entry("K40", "audit.append_once.fault", "task_crash::k40_acceptance_append_fault_fails_the_task_and_delivers_nothing",
          [task("t1", [failed("accept_audit_unavailable")], ack="either", d=0)],
          ["no_delivery_after_log_fault", "outcome_unchanged_across_restart"],
          note="the log append of the acceptance row fails; the task ends failed and nothing is delivered"),
    entry("K41", "dispatch.assignment_row_fault", "task_crash::k41_assignment_row_fault_refuses_the_dispatch_and_delivers_nothing",
          [task("t1", [failed("dispatch_refused")], d=0)],
          ["no_delivery_after_log_fault", "outcome_unchanged_across_restart"],
          note="the log append of the assignment row fails after the dispatch marker; the router delivers only on Written, so nothing is delivered"),
]



# ---------------------------------------------------------------------------
# documents
# ---------------------------------------------------------------------------
def story_key(story):
    return int(story.split(".")[1])


def hook_story(point):
    return POINT_META[point][0]


def dump(obj):
    return (json.dumps(obj, indent=2, ensure_ascii=False) + "\n").encode("utf-8")


def sha(data):
    return hashlib.sha256(data).hexdigest()


def documents():
    all_ids = [e["id"] for e in ENTRIES]
    docs = {}
    docs["cases.json"] = {
        "schema": "maos.task-crash.cases.v1",
        "revision": REVISION,
        "contract_version": CONTRACT_VERSION,
        "rulings": {"OD-1": "B", "OD-2": "B", "OD-3": "A", "decided": "2026-12-24"},
        "outcome_vocabulary": {"terminal": TERMINAL, "failed_reasons": FAILED_REASONS},
        "entries": ENTRIES,
    }
    docs["crash-boundary-manifest.json"] = {
        "schema": "maos.task-crash.boundary-manifest.v1",
        "revision": REVISION,
        "announce_line": ANNOUNCE_LINE,
        "arming": ARMING,
        "points": [
            {"point": p, "kind": k, "hook_story": hook_story(p), "needs_source_hook": POINT_META[p][1],
             "fires_on": POINT_META[p][2]}
            for p, k in POINTS
        ],
    }
    docs["safe-classes.json"] = {
        "schema": "maos.task-crash.safe-classes.v1",
        "revision": REVISION,
        "default_replay_safe_classes": [],
        "retry_case_list": [SAFE],
        "qualifying_classes": [SAFE],
        "never_qualifying": ["native.mira.peer_free_text", "native.mira.operator_turn", "installed.*"],
        "rule": "a class is re-run only if its runner declares it side_effect_free or effect_keyed for this input and the "
                "operator lists its id; the only class that can qualify is work that provably cannot call inference",
    }
    docs["observations.json"] = {
        "schema": "maos.task-crash.observations.v1",
        "revision": REVISION,
        "observations": [{"name": n, "describes": d} for n, d in OBSERVATIONS],
        "erasure_limits": [
            "filesystem_snapshots", "backups", "exported_bundles", "ssd_wear_leveling",
            "external_systems", "raw_media", "in_flight_effects",
        ],
        "restore_not_graded": [
            {"case": "task store, log, signer state and sidecar marker all restored to one earlier consistent point",
             "reason": "undetectable by design; only a later head held outside the Host reveals it; a claim boundary, never a passing case"},
            {"case": "log restored to just before an acceptance append while the store is just before its marker",
             "reason": "indistinguishable from the ordinary missing-append crash (K03); nothing was delivered because delivery follows the marker"},
        ],
    }
    docs["bands.json"] = {
        "schema": "maos.task-crash.bands.v1",
        "revision": REVISION,
        "okr": "OKR-7",
        "ruling": "OD-1 B",
        "bands": [
            {"band": "passable", "reachable": True, "requires_cases": all_ids, "outside_fixture": [],
             "rule": "every committed task id has exactly one permitted outcome, zero duplicates under OD-2 B, and the denominator is non-empty"},
            {"band": "good", "reachable": True,
             "requires_cases": ["K09", "K11/native_peer_signal", "K12/peer_signal_safe", "K32"],
             "outside_fixture": [],
             "rule": "passable, plus every task of an operator-listed safe class is re-run and completed after a crash, and every other interrupted task fails with a typed reason"},
            {"band": "excellent", "reachable": True, "requires_cases": all_ids,
             "outside_fixture": ["the finite ordering model checked (story 43.1)", "the suite's event order checked against the model (story 43.1)"],
             "rule": "good at every declared durable write boundary, with the ordering model checked and the suite's event order checked against it"},
        ],
    }
    return {name: dump(doc) for name, doc in docs.items()}


def read_disk(rel, base):
    with open(os.path.join(base, rel), "rb") as fh:
        return fh.read()


def build(base):
    """The whole generated tree: name -> bytes, manifest.json last."""
    files = documents()
    hashed = dict(files)
    for rel in HAND_WRITTEN:
        hashed[rel] = read_disk(rel, base)
    listing = [
        {"path": p, "sha256": sha(d), "bytes": len(d)}
        for p, d in sorted(hashed.items(), key=lambda t: t[0].encode())
    ]
    manifest = {
        "schema": MANIFEST_SCHEMA,
        "revision": REVISION,
        "contract_version": CONTRACT_VERSION,
        "generator": {"path": "generate.py", "author": GENERATOR_AUTHOR, "method": GENERATOR_METHOD},
        "files": listing,
    }
    files["manifest.json"] = dump(manifest)
    return files


# ---------------------------------------------------------------------------
# invariants (the second reader)
# ---------------------------------------------------------------------------
def invariants():
    bad = []
    ids = [e["id"] for e in ENTRIES]
    if not ids:
        bad.append("no case")
    if len(set(ids)) != len(ids):
        bad.append("duplicate case id")
    point_names = [p for p, _ in POINTS]
    if len(set(point_names)) != len(point_names):
        bad.append("duplicate point")
    used_points = {e["point"] for e in ENTRIES}
    for p in point_names:
        if p not in used_points:
            bad.append("point without a case: " + p)
    for e in ENTRIES:
        if e["point"] not in point_names:
            bad.append(e["id"] + ": point not declared: " + e["point"])
        if not re.fullmatch(r"43\.([1-9]|1[0-5])", e["story"]):
            bad.append(e["id"] + ": story outside 43.1..43.15 (OD-3 A)")
        for o in e["observations"]:
            if o not in OBS_NAMES:
                bad.append(e["id"] + ": unknown observation " + o)
        labels = [t["label"] for t in e["tasks"]]
        if len(set(labels)) != len(labels):
            bad.append(e["id"] + ": duplicate label")
        if e["grading"] == "ids" and not e["tasks"]:
            bad.append(e["id"] + ": graded on ids with no task")
        if e["grading"] == "observations_only" and e["tasks"]:
            bad.append(e["id"] + ": observation-only case with a task")
        if e["grading"] not in ("ids", "observations_only"):
            bad.append(e["id"] + ": unknown grading")
        for t in e["tasks"]:
            if t["ack"] not in ("required", "never", "either"):
                bad.append(e["id"] + ": unknown ack " + t["ack"])
            if not t["permitted"]:
                bad.append(e["id"] + ": empty permitted set for " + t["label"])
            for code in t["permitted"]:
                if code in TERMINAL:
                    continue
                if code.startswith("failed:") and code[len("failed:"):] in FAILED_REASONS:
                    continue
                bad.append(e["id"] + ": outcome not in the vocabulary: " + code)
            if t["attempts"] != t["deliveries"]:
                bad.append(e["id"] + ": one delivery per attempt (OD-2 B): attempts must equal deliveries")
            if t["deliveries"] > 1 and e["class"] not in e["safe_classes"]:
                bad.append(e["id"] + ": more than one delivery for a class not listed (OD-2 B)")
        for c in e["safe_classes"]:
            if c != SAFE:
                bad.append(e["id"] + ": only " + SAFE + " can qualify (OD-1 B)")
        if e["safe_classes"] and e["class"] not in e["safe_classes"]:
            bad.append(e["id"] + ": lists a safe class that is not the case's class")
        today = e["today"]
        if today["runs"]:
            if not today["trigger"] or not today["stands_in"] or today["reason"]:
                bad.append(e["id"] + ": a case that runs today names a trigger and what it stands in for, and no reason")
            if today["trigger"] not in ("accept_row", "assignment_row", "reply_row"):
                bad.append(e["id"] + ": unknown trigger")
        elif today["trigger"] or today["stands_in"] or not today["reason"]:
            bad.append(e["id"] + ": a case that cannot run today names a reason only")
    for name in POINT_META:
        if name not in point_names:
            bad.append("meta for an undeclared point: " + name)
    for name in point_names:
        if name not in POINT_META:
            bad.append("no meta for point: " + name)
    kinds = dict(POINTS)
    for e in ENTRIES:
        # a case cannot be graded before the hook it needs exists
        if e["point"] in POINT_META and story_key(e["story"]) < story_key(POINT_META[e["point"]][0]):
            bad.append(e["id"] + ": owned by " + e["story"] + ", before its hook story " + POINT_META[e["point"]][0])
        setup = e["setup"]
        if setup is not None:
            if setup["point"] not in point_names:
                bad.append(e["id"] + ": setup point not declared")
            elif kinds[setup["point"]] != "kill":
                bad.append(e["id"] + ": a setup point must be a kill point")
        if e["point"] in kinds and kinds[e["point"]] in ("restart", "restore", "input") and e["id"].startswith(("K22", "K35")) and setup is None:
            bad.append(e["id"] + ": a restart case needs a setup kill point")
    if not any(e["safe_classes"] for e in ENTRIES):
        bad.append("OD-1 B needs at least one retry case")
    used_obs = {o for e in ENTRIES for o in e["observations"]}
    for n in OBS_NAMES - used_obs:
        bad.append("observation no case uses: " + n)
    if not any(e["today"]["runs"] for e in ENTRIES):
        bad.append("the baseline needs at least one case that runs today")
    return bad


# The contract gives K11 no variants, but its matrix row says "by class as K09 and K10" and its test is
# named "by_class": the two classes are this fixture's reading, recorded here so the comparison does not
# silently accept any other split.
EXTRA_VARIANTS = {"K11": ["installed_unknown", "native_peer_signal"]}


def against_contract(path):
    text = open(path, encoding="utf-8").read()
    bad = []
    contract = {}
    for line in text.splitlines():
        m = re.match(r"^\s{4}(K\d\d): \{(.*)\}\s*$", line)
        if not m:
            continue
        body = m.group(2)
        point = re.search(r"point: ([A-Za-z0-9_.]+)", body)
        test = re.search(r'test: "([^"]+)"', body)
        variants = re.search(r"variants: \[([^\]]*)\]", body)
        contract[m.group(1)] = (
            point.group(1) if point else None,
            test.group(1) if test else None,
            sorted(v.strip() for v in variants.group(1).split(",")) if variants else [],
        )
    owner_line = next((l for l in text.splitlines() if l.strip().startswith("case_owner:")), "")
    owners = {}
    for story, cases in re.findall(r'"(43\.\d+)": \[([^\]]*)\]', owner_line):
        for c in cases.split(","):
            owners[c.strip()] = story
    ours = {}
    for e in ENTRIES:
        ours.setdefault(e["case"], []).append(e)
    if not contract:
        bad.append("no crash_points case found in the contract")
    for c in sorted(set(contract) | set(ours)):
        if c not in contract:
            bad.append(c + ": in the fixture, not in the contract")
            continue
        if c not in ours:
            bad.append(c + ": in the contract, not in the fixture")
            continue
        point, test, variants = contract[c]
        es = ours[c]
        if {e["point"] for e in es} != {point}:
            bad.append(c + ": point differs from the contract (" + str(point) + ")")
        if {e["contract_test"] for e in es} != {test}:
            bad.append(c + ": test name differs from the contract (" + str(test) + ")")
        variants = variants or sorted(EXTRA_VARIANTS.get(c, []))
        if sorted(e["variant"] for e in es if e["variant"]) != variants:
            bad.append(c + ": variants differ from the contract " + str(variants))
        if not variants and len(es) != 1:
            bad.append(c + ": more than one entry without a variant")
        if owners.get(c) != CASE_OWNER.get(c) or {e["story"] for e in es} != {owners.get(c)}:
            bad.append(c + ": owner differs from case_owner (" + str(owners.get(c)) + ")")
    contract_points = {p for p, _, _ in contract.values()}
    if contract_points != {p for p, _ in POINTS}:
        bad.append("declared points differ from the contract's: " + str(sorted(contract_points ^ {p for p, _ in POINTS})))
    return bad


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true", help="regenerate in memory, compare every byte, check invariants; exit 1 on any problem")
    ap.add_argument("--against-contract", metavar="CONTRACT_YAML", help="compare the case list with crash_points of the contract")
    ap.add_argument("--out", metavar="DIR", help="write the generated tree to DIR instead of this directory")
    args = ap.parse_args(argv)
    problems = invariants()
    if args.against_contract:
        problems += against_contract(args.against_contract)
        for p in problems:
            print("FAIL:", p)
        print("contract comparison:", "FAILED" if problems else "ok")
        return 1 if problems else 0
    files = build(HERE)
    if args.check:
        for name, data in sorted(files.items()):
            path = os.path.join(HERE, name)
            if not os.path.isfile(path):
                problems.append(name + ": missing on disk")
            elif read_disk(name, HERE) != data:
                problems.append(name + ": differs from the regenerated bytes")
        on_disk = set()
        for root, dirs, names in os.walk(HERE):
            dirs[:] = [d for d in dirs if d != "__pycache__"]
            for n in names:
                on_disk.add(os.path.relpath(os.path.join(root, n), HERE).replace(os.sep, "/"))
        expected = set(files) | set(HAND_WRITTEN)
        for extra in sorted(on_disk - expected):
            problems.append(extra + ": on disk, not generated")
        for p in problems:
            print("FAIL:", p)
        print("check:", "FAILED" if problems else "ok", "(%d cases, %d points)" % (len(ENTRIES), len(POINTS)))
        return 1 if problems else 0
    if problems:
        for p in problems:
            print("FAIL:", p)
        return 1
    out = args.out or HERE
    for name, data in files.items():
        dest = os.path.join(out, name)
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        with open(dest, "wb") as fh:
            fh.write(data)
    if out != HERE:
        for rel in HAND_WRITTEN:
            dest = os.path.join(out, rel)
            os.makedirs(os.path.dirname(dest), exist_ok=True)
            with open(dest, "wb") as fh:
                fh.write(read_disk(rel, HERE))
    print("wrote %d files to %s" % (len(files), out))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
