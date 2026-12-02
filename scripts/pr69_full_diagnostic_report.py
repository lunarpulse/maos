#!/usr/bin/env python3
"""Sanitized report for the PR #69 full worker_terminal_facts_17_7 hosted diagnostic.

Usage:
    pr69_full_diagnostic_report.py RAW_NEXTEXT_LOG RAW_WRAPPER_LOG OUTPUT_REPORT WRAPPER_EXIT_CODE

RAW_NEXTEXT_LOG  raw nextest output of the delegated full-suite command (input)
RAW_WRAPPER_LOG  raw output of scripts/run_cgroup_ceiling_17_2.py (input)
OUTPUT_REPORT    sanitized report (output; also printed to stdout)
WRAPPER_EXIT_CODE exit status of the delegated wrapper (0-255)

The raw logs are only matched against anchored allowlist patterns; no raw line
is ever copied into the report. Only fixed vocabulary, integers, roster names
and allowlisted phase metadata are emitted.

Exit status: 0 pass, 10 reproduced S5 stall, 11 setup refusal, 12 other
failure, 2 usage error.
"""

import hashlib
import re
import sys
from pathlib import Path

ROSTER_SHA256 = "cd33ec2c10ee1b3f79d23b1ab457909f6ac2e6d025d97e1df00ba0efbfa6ef17"
ROSTER_PATH = Path(__file__).with_name("pr69_full_diagnostic_history.txt")
EXPECTED_TESTS = 36
BIN = "maos-bin::worker_terminal_facts_17_7"
OVER_BUDGET = "unload_scenes::s5_on_unload_over_budget_keeps_planned_container_ownership"
PANIC = "unload_scenes::s5_on_unload_panic_before_stop_keeps_planned_container_ownership"
MAX_LOG_BYTES = 64 * 1024 * 1024

RUST_PHASES = (
    "run-enter", "pump-enter", "pump-recv", "pump-received", "journal-insert",
    "journal-inserted", "pump-return", "finalize-enter", "client-wait",
    "client-reaped", "terminal-teardown", "terminal-facts", "finalize-return",
    "run-return",
)
MAX_RUST_SEQUENCE = 64

ANSI = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
STAMP = re.compile(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:.]+Z ")


def read_log(path):
    try:
        with open(path, "rb") as handle:
            data = handle.read(MAX_LOG_BYTES + 1)
    except OSError:
        return None
    text = data[:MAX_LOG_BYTES].decode("utf-8", errors="replace")
    if text.startswith("\ufeff"):
        text = text[1:]
    return text


def normalize(text):
    return [STAMP.sub("", ANSI.sub("", line.rstrip("\r")), count=1) for line in text.split("\n")]


def load_roster():
    try:
        data = ROSTER_PATH.read_bytes()
    except OSError:
        return None, False
    ok = hashlib.sha256(data).hexdigest() == ROSTER_SHA256
    names = data.decode("utf-8", errors="replace").split("\n")
    if names and names[-1] == "":
        names.pop()
    return names, ok and len(names) == EXPECTED_TESTS and len(set(names)) == EXPECTED_TESTS


# --- nextest patterns -------------------------------------------------------
BANNER = re.compile(
    rf"^\s*Starting {EXPECTED_TESTS} tests across 1 binary(?: \([0-9]+ binar(?:y|ies) skipped\))?$"
)
START = re.compile(
    rf"^\s*START \[ *\] \( ?([0-9]+)/{EXPECTED_TESTS}\) {re.escape(BIN)} ([A-Za-z0-9_:]+)$"
)
VERDICT = re.compile(
    rf"^\s*(PASS|FAIL) \[ *[0-9.]+m?s\] \( ?([0-9]+)/{EXPECTED_TESTS}\) {re.escape(BIN)} ([A-Za-z0-9_:]+)$"
)
SUMMARY = re.compile(
    rf"^\s*Summary \[ *[0-9.]+m?s\] {EXPECTED_TESTS} tests run: ([0-9]+) passed(?: \([0-9]+ slow\))?"
    r"(?:, ([0-9]+) failed(?:, [0-9]+ timed out)?)?(?:, ([0-9]+) skipped)?$"
)
ANY_SUMMARY = re.compile(r"^\s*Summary \[")
CANARY_SUMMARY = re.compile(
    r"^\s*Summary \[ *[0-9.]+m?s\] 1 test run: 1 passed(?: \([0-9]+ slow\))?(?:, [0-9]+ skipped)?$"
)
CANARY_TEST = "maos-bin::smoke_cli_wrapper_8_12 maos_run_cli_wrapper_worker_spawns_real_subprocess"
CANARY_START = re.compile(rf"^\s*START \[ *\] \( ?1/1\) {re.escape(CANARY_TEST)}$")
CANARY_PASS = re.compile(rf"^\s*PASS \[ *[0-9.]+m?s\] \( ?1/1\) {re.escape(CANARY_TEST)}$")
CANARY_FAIL = re.compile(rf"^\s*FAIL \[ *[0-9.]+m?s\] \( ?1/1\) {re.escape(CANARY_TEST)}$")
CANARY_NOTICE = re.compile(
    r"^##\[notice\]uid=([0-9]+) user-manager=reachable store=provisioned "
    r"tests=1 passed,0 failed,0 ignored$"
)
SKIP_LINE = re.compile(r"^\s*SKIP\b")

# --- cgroup / canary patterns (run_cgroup_ceiling_17_2.py) -------------------
UNIT = r"[A-Za-z0-9._-]+-[0-9a-f]{12}"
MEMBERSHIP = re.compile(
    rf"^CGROUP-17-2 delegated membership=/system\.slice/({UNIT})\.service/daemon "
    r"controllers=cpu,memory,pids$"
)
MODE = re.compile(
    rf"^CGROUP-17-2 mode=delegated uid=([0-9]+) unit=({UNIT}) "
    rf"membership=/system\.slice/({UNIT})\.service/daemon Delegate=yes$"
)
CANARY = re.compile(
    r"^T3-ROOTLESS-CANARY uid=([0-9]+) user-manager=reachable runtime=(podman|docker) "
    r"locked-image=present store=provisioned$"
)
HARNESS_REFUSAL = re.compile(r"^cgroup-ceiling harness: ")

# --- S5 phase allowlist (same anchored forms as pr69-s5-diagnostic.yml) ------
DUR = r"[0-9]+(?:\.[0-9]+)?(?:ns|µs|ms|s)"
IDENT = r"ProcIdentity \{ parent: [0-9]+, start_tick: [0-9]+ \}"
OPT_IDENT = rf"(?:None|Some\({IDENT}\))"
OPT_PIPE = r"(?:None|Some\([0-9]+\))"
WRITER = rf"\([0-9]+, [0-9]+, {OPT_IDENT}\)"
SAMPLE = (
    r"pipe-writers=not-sampled|pipe-writers=unavailable|"
    rf"pipe-writers=\[(?:{WRITER}(?:, {WRITER}){{0,7}})?\] "
    r"unavailable=[0-9]+ truncated=(?:true|false)"
)
AWAIT_RUN = re.compile(
    r"phase=await-run-return timeout "
    rf"attach=(?:None|Some\(AttachObservation \{{ pid: [0-9]+, identity: {OPT_IDENT}, "
    rf"pipes: \[{OPT_PIPE}, {OPT_PIPE}\] \}}\)) "
    r"verified-client-state=(?:None|Some\('[A-Za-z]'\)) "
    r"worker-tid=(?:None|Some\([0-9]+\)) "
    r"worker-wait=(?:None|Some\(\"[A-Za-z0-9_.]{1,64}\"\)) "
    rf"(?:None|Some\(\"(?:{SAMPLE})\"\))"
)
RUN_RETURN = re.compile(
    rf"phase=run-return outcome=(ok|error) elapsed={DUR} cid-receipt=(true|false)(?:; .*)?"
)
CID_STOPPED = re.compile(rf"phase=cid-stopped state=(stopped|absent) elapsed={DUR}")
RUST_MARKER = re.compile(
    r"pr69-worker-phase=(" + "|".join(RUST_PHASES) + r")(?: [a-z][a-z0-9-]{0,31}=[A-Za-z0-9_.:-]{1,64}){0,8}"
)


def strip_known_prefix(line, names):
    for name in names:
        for prefix in (f"{BIN} {name}: ", f"{name}: "):
            if line.startswith(prefix):
                return line[len(prefix):]
    return line


def main(argv):
    if len(argv) != 5 or not re.fullmatch(r"[0-9]{1,3}", argv[4]):
        print("usage: pr69_full_diagnostic_report.py RAW_NEXTEXT_LOG RAW_WRAPPER_LOG "
              "OUTPUT_REPORT WRAPPER_EXIT_CODE", file=sys.stderr)
        return 2
    nextest_path, wrapper_path, report_path, wrapper_rc = argv[1], argv[2], argv[3], int(argv[4])

    roster, roster_bound = load_roster()
    nextest_raw = read_log(nextest_path)
    wrapper_raw = read_log(wrapper_path)
    nlines = normalize(nextest_raw) if nextest_raw is not None else []
    wlines = normalize(wrapper_raw) if wrapper_raw is not None else []

    refusal_reasons = []
    out = []

    # Setup proof: delegated cgroup and rootless canary.
    # Markers come from the wrapper log; the nextest log is consulted only when
    # the wrapper log carries none (a merged-stream capture), never both.
    def markers(pattern):
        found = [m for l in wlines if (m := pattern.fullmatch(l))]
        return found or [m for l in nlines if (m := pattern.fullmatch(l))]

    membership = markers(MEMBERSHIP)
    mode = markers(MODE)
    canary = markers(CANARY)
    cgroup_ok = (len(membership) == 1 and len(mode) == 1
                 and len({membership[0][1], mode[0][2], mode[0][3]}) == 1)
    canary_ok = len(canary) == 1 and (not mode or canary[0][1] == mode[0][1])
    harness_refusal = any(HARNESS_REFUSAL.match(l) for l in wlines)
    canary_start = markers(CANARY_START)
    canary_pass = markers(CANARY_PASS)
    canary_fail = markers(CANARY_FAIL)
    canary_notice = markers(CANARY_NOTICE)
    canary_tests = len(markers(CANARY_SUMMARY))
    canary_selected_ok = (
        len(canary_start) == 1 and len(canary_pass) == 1 and not canary_fail
        and canary_tests == 1 and len(canary_notice) == 1
        and len(canary) == 1 and canary_notice[0][1] == canary[0][1]
        and (not mode or canary_notice[0][1] == mode[0][1])
    )
    explicit_skip = any(SKIP_LINE.match(l) for l in nlines)
    if not roster_bound:
        refusal_reasons.append("roster-unbound")
    if nextest_raw is None:
        refusal_reasons.append("nextest-log-missing")
    if wrapper_raw is None:
        refusal_reasons.append("wrapper-log-missing")
    if harness_refusal:
        refusal_reasons.append("harness-refusal")
    if not cgroup_ok:
        refusal_reasons.append("cgroup-delegate-proof-missing")
    if not canary_selected_ok:
        refusal_reasons.append("canary-test-proof-missing")
    if explicit_skip:
        refusal_reasons.append("explicit-skip")
    if not canary_ok:
        refusal_reasons.append("rootless-canary-proof-missing")

    # Roster: exact START order including nextest padded counters.
    banner = sum(1 for l in nlines if BANNER.fullmatch(l))
    starts = []
    start_format_ok = True
    for l in nlines:
        m = START.fullmatch(l)
        if m:
            starts.append(m[2])
            if l.strip() != f"START [         ] ({int(m[1]):>2}/{EXPECTED_TESTS}) {BIN} {m[2]}" \
                    or int(m[1]) != len(starts):
                start_format_ok = False
    roster_matches = bool(roster_bound and banner == 1 and start_format_ok and starts == roster)
    if not starts or banner != 1:
        refusal_reasons.append("suite-never-started")

    # Verdicts and summary.
    verdicts = {}
    verdict_conflict = False
    for l in nlines:
        m = VERDICT.fullmatch(l)
        if not m:
            continue
        index, name = int(m[2]), m[3]
        if roster and (index < 1 or index > EXPECTED_TESTS or roster[index - 1] != name):
            verdict_conflict = True
            continue
        if name in verdicts and verdicts[name] != m[1]:
            verdict_conflict = True
        verdicts[name] = m[1]
    summaries = [m for l in nlines if (m := SUMMARY.fullmatch(l))]
    foreign_summaries = sum(
        1 for l in nlines
        if ANY_SUMMARY.match(l) and not SUMMARY.fullmatch(l) and not CANARY_SUMMARY.fullmatch(l)
    )
    summary_ok = len(summaries) == 1 and foreign_summaries == 0
    passed = int(summaries[0][1]) if summary_ok else None
    failed = int(summaries[0][2] or 0) if summary_ok else None
    skipped = int(summaries[0][3] or 0) if summary_ok else None
    pass_names = sorted(n for n, v in verdicts.items() if v == "PASS")
    fail_names = sorted(n for n, v in verdicts.items() if v == "FAIL")
    verdict_counts_ok = (summary_ok and not verdict_conflict
                         and len(pass_names) == passed and len(fail_names) == failed
                         and passed + failed == EXPECTED_TESTS and skipped == 0)

    # S5 phase metadata, isolated to the PANIC case: the latest exact START test
    # name owns every following line until the next START.
    await_hits, cid_hits, run_hits = [], [], []
    event_order = []
    rust_counts = {name: 0 for name in RUST_PHASES}
    rust_sequence = []
    current = None
    for raw in nlines:
        if (m := START.fullmatch(raw)):
            current = m[2]
            continue
        if current != PANIC:
            continue
        l = strip_known_prefix(raw, [PANIC])
        if (m := RUST_MARKER.fullmatch(l)):
            rust_counts[m[1]] += 1
            if len(rust_sequence) < MAX_RUST_SEQUENCE:
                rust_sequence.append(m[1])
        elif AWAIT_RUN.fullmatch(l):
            if len(await_hits) < 4:
                await_hits.append(l)
            event_order.append("await")
        elif (m := CID_STOPPED.fullmatch(l)):
            if len(cid_hits) < 4:
                cid_hits.append(m[1])
            event_order.append("cid")
        elif (m := RUN_RETURN.fullmatch(l)):
            if len(run_hits) < 4:
                run_hits.append((m[1], m[2]))

    stopped_then_timeout = False
    if "await" in event_order and "cid" in event_order:
        first_cid = event_order.index("cid")
        stopped_then_timeout = any(e == "await" for e in event_order[first_cid + 1:])

    exact_full_pass = (roster_matches and verdict_counts_ok and passed == EXPECTED_TESTS
                       and failed == 0 and wrapper_rc == 0)
    s5_only_failed = (fail_names == [PANIC] and passed == EXPECTED_TESTS - 1 and failed == 1)
    s5_stall = bool(roster_matches and verdict_counts_ok and s5_only_failed
                    and stopped_then_timeout and wrapper_rc != 0)

    failed_reasons = []
    if not roster_matches:
        failed_reasons.append("roster-mismatch")
    if not summary_ok:
        failed_reasons.append("summary-invalid")
    elif not verdict_counts_ok:
        failed_reasons.append("verdict-count-mismatch")
    elif skipped != 0:
        failed_reasons.append("skipped-tests")
    if wrapper_rc == 0 and failed:
        failed_reasons.append("exit-zero-with-failures")

    if refusal_reasons:
        result = "refused-setup:" + ",".join(sorted(set(refusal_reasons)))
        code = 11
    elif exact_full_pass:
        result = "pass"
        code = 0
    elif s5_stall:
        result = "reproduced-s5-panic-join-timeout"
        code = 10
    else:
        if not failed_reasons:
            failed_reasons.append("failure-elsewhere")
        if verdicts and fail_names and fail_names != [PANIC]:
            failed_reasons.append("failure-outside-s5-panic")
        elif fail_names == [PANIC] and not stopped_then_timeout:
            failed_reasons.append("s5-panic-failed-without-stop-then-timeout")
        result = "fail:" + ",".join(sorted(set(failed_reasons)))
        code = 12

    out.append(f"sha256_roster={ROSTER_SHA256} roster_bound={str(roster_bound).lower()}")
    out.append(f"wrapper_exit={wrapper_rc} harness_refusal={str(harness_refusal).lower()}")
    out.append(
        f"cgroup_delegate={'delegated-ok' if cgroup_ok else 'invalid'} "
        f"rootless_canary={'ok' if canary_ok else 'invalid'} "
        f"canary_summary_1_passed={'true' if canary_tests == 1 else 'false'} "
        f"canary_selected_test={'ok' if canary_selected_ok else 'invalid'} "
        f"explicit_skip={str(explicit_skip).lower()}"
    )
    out.append(
        f"banner_count={banner} start_lines={len(starts)} "
        f"start_format_ok={str(start_format_ok).lower()}"
    )
    out.append(f"roster_matches={str(roster_matches).lower()}")
    if roster and starts != roster:
        first = next((i + 1 for i, (a, b) in enumerate(zip(starts, roster)) if a != b),
                     min(len(starts), len(roster)) + 1)
        out.append(f"roster_first_divergence_index={first}")
    if summary_ok:
        out.append(f"summary tests_run={EXPECTED_TESTS} passed={passed} failed={failed} skipped={skipped}")
    else:
        out.append("summary invalid")
    out.append(f"verdict_counts pass={len(pass_names)} fail={len(fail_names)} "
               f"conflict={str(verdict_conflict).lower()}")
    for n in fail_names:
        out.append(f"failed_case={n}")
    out.append(f"s5_over_budget={verdicts.get(OVER_BUDGET, 'none').lower()} "
               f"s5_panic={verdicts.get(PANIC, 'none').lower()}")
    for l in await_hits:
        out.append(l)
    for state in cid_hits:
        out.append(f"phase=cid-stopped state={state}")
    for outcome, receipt in run_hits:
        out.append(f"phase=run-return outcome={outcome} cid-receipt={receipt}")
    out.append(f"phase_case={PANIC}")
    out.append("rust_phase_counts " + " ".join(f"{n}={rust_counts[n]}" for n in RUST_PHASES))
    if rust_sequence:
        out.append("rust_phase_sequence " + ",".join(rust_sequence))
    out.append(f"s5_stall={str(s5_stall and not refusal_reasons).lower()}")
    out.append(f"diagnostic_result={result}")

    text = "\n".join(out) + "\n"
    try:
        Path(report_path).write_text(text, encoding="utf-8")
    except OSError:
        print("report-write-failed", file=sys.stderr)
        sys.stdout.write(text)
        return 12 if code == 0 else code
    sys.stdout.write(text)
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv))
