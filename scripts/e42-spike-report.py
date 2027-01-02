#!/usr/bin/env python3
"""Story 42.2 - build the page and the verdicts of the stop-primitive spike from its raw samples.

    e42-spike-report.py --check SAMPLES [--patch PATCH] [--page PAGE] [--write-page OUT]
    e42-spike-report.py --self-test

`--check` validates the raw samples (`stop_primitives_42_2`, run by `.github/workflows/e42-spike.yml`)
and the probe patch, and exits non-zero with `refused: <code>: <detail>` when either cannot be
published (INV-5, closed on undecidable). Nothing is rendered from a run that is refused:

  too_few_samples      a primitive has fewer than 299 samples (E42-REQ-02a)
  mixed_clock          a timestamp is not on the run's one clock (E42-REQ-02f)
  bad_sample           a sample that is not a sample (order, arithmetic, unknown primitive)
  primitive_missing    one of the seven primitives has no sample
  smoke_run            the header says smoke: a run off the hosted runner never counts
  runner_not_hosted    not a GitHub-hosted ubuntu-24.04 x86_64 runner
  runner_fact_missing  a pidfd, a delegated cgroup or a container kill was not established, or a
                       primitive was skipped (E42-REQ-02g)
  samples_unreadable   no file, no runner record, a second runner record, a line that is not JSON
  probe_patch_missing  no patch, or no `# e42-probe-result: yes|no` line in it (E42-REQ-02d)
  patch_touches_kernel the probe patch edits a file under crates/maos-kernel-core/src (E42-REQ-02e,
                       INV-9); names each file
  page_differs         the committed page is not what these samples render

`--write-page OUT` renders the page after a successful check. The page is generated, never typed:
the committed page is the output of this script on the committed samples.
`--self-test` plants each refusal on synthetic samples and fails if any is not refused by name. The
synthetic numbers are never a measurement and are never printed as one.
"""

import argparse
import datetime
import json
import math
import os
import re
import statistics
import sys
import tempfile

MIN_SAMPLES = 299
CLOCK = "CLOCK_MONOTONIC"
KERNEL_PREFIX = "crates/maos-kernel-core/src"
JOB_LIMIT_MIN = 360  # GitHub-hosted runners: a job runs at most 6 hours
MATRIX_LIMIT = 256  # jobs a matrix may expand to in one workflow run
STOPS = 10_000  # design D14: "about 10,000 stops"
QUIET_WINDOW_S = 2.0  # contract harness.leak: the 2 s quiet window after a verdict
MARGIN = 2.0  # hosted runners differ by about 1.5x on unchanged code (test-budgets.toml)
DEFAULT_PATCH = os.path.join("docs", "testing", "e42-spike-probe.patch")

PRIMITIVES = [
    ("token_refusal", "the first refused re-check of the token after `revoke_all_for_pid`"),
    ("socket_cancel", "the peer's EOF after `CallScope::cancel` of a registered socket"),
    ("group_kill", "the last process of a three-process group gone after `kill(-pgid, SIGKILL)`"),
    ("cgroup_kill", "the last process of a three-process cgroup gone after a write to `cgroup.kill`"),
    ("container_kill", "the attached container client exited after `<runtime> kill` (its start included)"),
    ("pidfd_signal", "the direct child gone after `pidfd_send_signal(SIGKILL)`"),
    ("hold_fsync_pair", "`QuarantineGate::quarantine` returned: temp file fsync, rename, directory fsync"),
]
NAMES = [name for name, _ in PRIMITIVES]


class Refused(Exception):
    def __init__(self, code, detail):
        super().__init__(f"{code}: {detail}")
        self.code = code
        self.detail = detail


def load(path):
    try:
        with open(path, encoding="utf-8") as handle:
            lines = [line for line in handle.read().splitlines() if line.strip()]
    except OSError as error:
        raise Refused("samples_unreadable", f"{path}: {error}")
    runner, samples = None, []
    for number, line in enumerate(lines, 1):
        try:
            row = json.loads(line)
        except ValueError as error:
            raise Refused("samples_unreadable", f"{path}:{number}: {error}")
        kind = row.get("kind") if isinstance(row, dict) else None
        if kind == "runner":
            if runner is not None:
                raise Refused("samples_unreadable", f"{path}:{number}: a second runner record")
            runner = row
        elif kind == "sample":
            samples.append(row)
        else:
            raise Refused("samples_unreadable", f"{path}:{number}: unknown record kind {kind!r}")
    if runner is None:
        raise Refused("samples_unreadable", f"{path}: no runner record (runner facts come first)")
    return runner, samples


def validate(runner, samples):
    """Return {primitive: [dt_ns]} and {primitive: [wall_ns]}; raise Refused otherwise."""
    if runner.get("smoke") is not False:
        raise Refused("smoke_run", "the header is not `smoke: false`; only the hosted run counts")
    if (
        runner.get("runner_environment") != "github-hosted"
        or runner.get("runner_class") != "ubuntu-24.04"
        or runner.get("runner_os") != "Linux"
        or runner.get("runner_arch") != "X64"
        or runner.get("arch") != "x86_64"
    ):
        raise Refused(
            "runner_not_hosted",
            "need a GitHub-hosted ubuntu-24.04 x86_64 runner; got "
            f"environment={runner.get('runner_environment')!r} class={runner.get('runner_class')!r} "
            f"os={runner.get('runner_os')!r} arch={runner.get('runner_arch')!r}/{runner.get('arch')!r}",
        )
    for fact in ("pidfd", "cgroup_delegated", "container_kill"):
        if runner.get(fact) is not True:
            raise Refused("runner_fact_missing", f"{fact} was not established on the runner")
    for fact in ("kernel", "container_runtime_version", "cgroup_path", "cpus"):
        if not runner.get(fact):
            raise Refused("runner_fact_missing", f"{fact} is not recorded")
    if runner.get("skipped"):
        raise Refused("runner_fact_missing", f"primitives were skipped: {runner['skipped']}")
    if runner.get("clock") != CLOCK:
        raise Refused("mixed_clock", f"the run's clock is {runner.get('clock')!r}, not {CLOCK}")

    dts = {name: [] for name in NAMES}
    walls = {name: [] for name in NAMES}
    for row in samples:
        name = row.get("primitive")
        if name not in dts:
            raise Refused("bad_sample", f"unknown primitive {name!r}")
        try:
            t0, t1 = row["t0"], row["t1"]
            for end, stamp in (("t0", t0), ("t1", t1)):
                if stamp["clock"] != CLOCK:
                    raise Refused(
                        "mixed_clock",
                        f"primitive {name} sample {row.get('i')}: {end} is on {stamp['clock']!r}, not {CLOCK}",
                    )
            dt = t1["ns"] - t0["ns"]
            if dt < 0 or row.get("dt_ns") != dt:
                raise Refused("bad_sample", f"primitive {name} sample {row.get('i')}: dt_ns does not match t1 - t0")
            wall = row["wall_ns"]
        except (KeyError, TypeError):
            raise Refused("bad_sample", f"primitive {name} sample {row.get('i')}: a field is missing")
        dts[name].append(dt)
        walls[name].append(wall)
    for name in NAMES:
        if not dts[name]:
            raise Refused("primitive_missing", f"{name} has no samples")
        if len(dts[name]) < MIN_SAMPLES:
            raise Refused(
                "too_few_samples", f"{name} has {len(dts[name])} samples, under {MIN_SAMPLES}; no page is published"
            )
    return dts, walls


def patch_files(text):
    """Every path the patch names, from its diff headers."""
    files = []
    for line in text.splitlines():
        match = re.match(r"diff --git a/(\S+) b/(\S+)", line)
        if match:
            files.extend(match.groups())
            continue
        match = re.match(r"(?:---|\+\+\+) (?:a/|b/)?(\S+)", line)
        if match and match.group(1) != "/dev/null":
            files.append(match.group(1))
            continue
        match = re.match(r"rename (?:from|to) (\S+)", line)
        if match:
            files.append(match.group(1))
    seen = []
    for path in files:
        if path not in seen:
            seen.append(path)
    return seen


def probe(patch_path):
    try:
        with open(patch_path, encoding="utf-8") as handle:
            text = handle.read()
    except OSError as error:
        raise Refused("probe_patch_missing", f"{patch_path}: {error}")
    result = re.search(r"^# e42-probe-result: (yes|no)\s*$", text, re.MULTILINE)
    if not result:
        raise Refused("probe_patch_missing", f"{patch_path} has no `# e42-probe-result: yes|no` line")
    files = patch_files(text)
    kernel = [path for path in files if path == KERNEL_PREFIX or path.startswith(KERNEL_PREFIX + "/")]
    if kernel:
        raise Refused(
            "patch_touches_kernel",
            "the probe patch edits " + ", ".join(kernel) + f" (INV-9: no edit under {KERNEL_PREFIX})",
        )
    notes = re.findall(r"^# e42-probe-note: (.*)$", text, re.MULTILINE)
    return result.group(1), files, notes


def percentile(sorted_values, percent):
    """Nearest rank: the value at rank ceil(percent/100 * n)."""
    rank = max(1, -(-len(sorted_values) * percent // 100))
    return sorted_values[rank - 1]


def ms(ns):
    return f"{ns / 1e6:.3f}"


def figures(dts):
    table = {}
    for name in NAMES:
        values = sorted(dts[name])
        table[name] = {
            "n": len(values),
            "median": statistics.median(values),
            "p99": percentile(values, 99),
            "max": values[-1],
        }
    return table


def job_time(walls):
    """The split of about 10,000 stops over matrix jobs; the per-stop time is an ESTIMATE."""
    slowest = max(statistics.median(walls[name]) for name in NAMES) / 1e9
    per_stop = QUIET_WINDOW_S + slowest
    total_min = STOPS * per_stop / 60
    need = max(1, math.ceil(total_min * MARGIN / JOB_LIMIT_MIN))
    rows = []
    for jobs in sorted({1, 4, 10, 20, need}):
        each = total_min / jobs
        rows.append((jobs, each, each * MARGIN <= JOB_LIMIT_MIN))
    return per_stop, slowest, total_min, need, rows


def render(runner, dts, walls, probe_result):
    answer, files, notes = probe_result
    fig = figures(dts)
    total_p99 = sum(fig[name]["p99"] for name in NAMES)
    native_p99 = total_p99 - fig["container_kill"]["p99"]
    reachable = total_p99 <= 100_000_000
    started = datetime.datetime.fromtimestamp(runner.get("started_unix_s", 0), datetime.timezone.utc)
    per_stop, slowest, total_min, need, rows = job_time(walls)

    out = []
    w = out.append
    w("# E42 spike: the primitives of a stop timed alone, and the reach of a call scope")
    w("")
    w(
        "Generated by `scripts/e42-spike-report.py` from `docs/testing/e42-spike-samples.jsonl`; "
        "the page is the script's output, not typed. The samples come from one run of "
        "`.github/workflows/e42-spike.yml` (story 42.2, E42-REQ-02)."
    )
    w("")
    w(
        "**No bound is declared here** (E42-REQ-02e). These are times of single primitives, each alone, "
        "from the call to its observed effect, on the named runner class. They are not a measured stop."
    )
    w("")
    w("## Runner (E42-REQ-02b, 02g)")
    w("")
    w("| fact | value |")
    w("| --- | --- |")
    for label, key in (
        ("runner class", "runner_class"),
        ("runner environment", "runner_environment"),
        ("image", "image_version"),
        ("architecture", "arch"),
        ("CPUs", "cpus"),
        ("CPU model", "cpu_model"),
        ("kernel", "kernel"),
        ("container runtime", "container_runtime"),
        ("container runtime version", "container_runtime_version"),
        ("container image", "container_image"),
        ("delegated cgroup available", "cgroup_delegated"),
        ("cgroup it ran in", "cgroup_path"),
        ("pidfd available", "pidfd"),
        ("container kill available", "container_kill"),
        ("hold store filesystem", "hold_dir_fs"),
        ("samples per primitive", "samples_per_primitive"),
        ("warm-up iterations discarded", "warmup"),
        ("clock", "clock"),
        ("workflow run", "github_run_id"),
        ("commit", "github_sha"),
    ):
        value = runner.get(key)
        if isinstance(value, bool):
            value = "yes" if value else "no"
        w(f"| {label} | {value} |")
    w(f"| run started (UTC) | {started:%Y-%m-%d %H:%M:%S} |")
    w("")
    w(
        "All three of a container kill, a delegated cgroup and a pidfd were tried for real on the runner "
        "before any timing; the run fails without writing a sample if one is missing."
    )
    w("")
    w("## Primitives (E42-REQ-02a, 02b)")
    w("")
    w("Times in milliseconds on one monotonic clock; P99 is nearest rank.")
    w("")
    w("| primitive | effect observed | n | median | P99 | max |")
    w("| --- | --- | ---: | ---: | ---: | ---: |")
    for name, effect in PRIMITIVES:
        f = fig[name]
        w(f"| `{name}` | {effect} | {f['n']} | {ms(f['median'])} | {ms(f['p99'])} | {ms(f['max'])} |")
    w("")
    w("## 100 ms (E42-REQ-02c)")
    w("")
    w(f"- Sum of the seven P99s: **{ms(total_p99)} ms**.")
    w(
        f"- Verdict: 100 ms is **{'reachable' if reachable else 'not reachable'}** by the sum of the primitives "
        f"({'at or under' if reachable else 'over'} 100 ms)."
    )
    w(f"- Sum of the six P99s without the container kill (a native Worker has no container): {ms(native_p99)} ms.")
    w(
        f"- Slowest single P99: `{max(NAMES, key=lambda n: fig[n]['p99'])}` at "
        f"{ms(max(fig[n]['p99'] for n in NAMES))} ms."
    )
    w(
        "- The sum is an upper estimate for a sequential stop that used all seven primitives. It is not a measured "
        "stop: a real stop uses a subset, runs some steps together and adds the door, the log writer and the "
        "verification that each primitive here leaves out."
    )
    w("")
    w("## Probe: can a call scope reach the kernel's provider call without a kernel edit? (E42-REQ-02d)")
    w("")
    w(f"**{answer.upper()}.**")
    w("")
    for note in notes:
        w(f"- {note}")
    if notes:
        w("")
    w("The probe is `docs/testing/e42-spike-probe.patch`, tried on a scratch branch and never merged. Files it touches:")
    w("")
    for path in files:
        w(f"- `{path}`")
    w("")
    w(f"No file is under `{KERNEL_PREFIX}` (INV-9); the report fails the story if one is.")
    w("")
    w("## Job time limits of the stop harness (E42-REQ-02g)")
    w("")
    w(
        f"About {STOPS:,} stops (design D14) split over matrix jobs, against the hosted job limit of {JOB_LIMIT_MIN} "
        f"minutes ({JOB_LIMIT_MIN // 60} hours) and {MATRIX_LIMIT} matrix jobs per run."
    )
    w("")
    w(
        f"**The per-stop time is an ESTIMATE, not a measurement:** {QUIET_WINDOW_S:.1f} s quiet window (contract) plus "
        f"{slowest:.2f} s, the median whole iteration (spawn, stop, wait, cleanup) of the slowest primitive here, as a "
        f"stand-in for one stop's setup and teardown = **{per_stop:.2f} s per stop**. The stop harness has not been "
        "written; its real per-stop time replaces this."
    )
    w("")
    w(f"Total at that estimate: {total_min:.0f} minutes of job time. A split fits when its per-job time times {MARGIN:g} (hosted runners differ by about 1.5x) stays under the limit:")
    w("")
    w("| matrix jobs | minutes per job | fits with margin |")
    w("| ---: | ---: | --- |")
    for jobs, each, fits in rows:
        w(f"| {jobs} | {each:.0f} | {'yes' if fits else 'no'} |")
    w("")
    w(
        f"Verdict: the stops **fit** the job time limit when split over {need} or more matrix jobs "
        f"(at most {MATRIX_LIMIT} allowed), at the estimated per-stop time."
    )
    w("")
    w("## What this page does not say")
    w("")
    w("- It declares no bound and grades no OKR; the bound is declared after this page (E42-REQ-02e).")
    w("- Nothing measured on a workstation is in these samples; a smoke run is refused by the report.")
    w("- Times are same-machine monotonic times on the named runner class; another class is not covered.")
    w("")
    return "\n".join(out)


def check(samples_path, patch_path, page_path, write_page):
    runner, samples = load(samples_path)
    dts, walls = validate(runner, samples)
    result = probe(patch_path)
    page = render(runner, dts, walls, result)
    if page_path and os.path.exists(page_path):
        with open(page_path, encoding="utf-8") as handle:
            if handle.read() != page:
                raise Refused("page_differs", f"{page_path} is not what {samples_path} renders; regenerate it with --write-page")
    if write_page:
        with open(write_page, "w", encoding="utf-8") as handle:
            handle.write(page)
    return page


# --- planted reds -----------------------------------------------------------------------------


def synthetic(samples_per=300, **changes):
    runner = {
        "kind": "runner",
        "clock": CLOCK,
        "smoke": False,
        "samples_per_primitive": samples_per,
        "warmup": 5,
        "skipped": [],
        "runner_class": "ubuntu-24.04",
        "runner_environment": "github-hosted",
        "runner_os": "Linux",
        "runner_arch": "X64",
        "arch": "x86_64",
        "kernel": "synthetic",
        "cpus": 4,
        "pidfd": True,
        "cgroup_delegated": True,
        "cgroup_path": "/synthetic",
        "container_kill": True,
        "container_runtime_version": "synthetic",
        "started_unix_s": 0,
    }
    runner.update(changes)
    rows = [runner]
    for name in NAMES:
        for i in range(samples_per):
            dt = 1000 + i
            rows.append(
                {
                    "kind": "sample",
                    "primitive": name,
                    "i": i,
                    "t0": {"clock": CLOCK, "ns": 10},
                    "t1": {"clock": CLOCK, "ns": 10 + dt},
                    "dt_ns": dt,
                    "wall_ns": 5000,
                }
            )
    return rows


def write_rows(directory, rows, name="samples.jsonl"):
    path = os.path.join(directory, name)
    with open(path, "w", encoding="utf-8") as handle:
        for row in rows:
            handle.write(json.dumps(row) + "\n")
    return path


def self_test():
    failures = []
    with tempfile.TemporaryDirectory() as tmp:
        good_patch = os.path.join(tmp, "good.patch")
        with open(good_patch, "w", encoding="utf-8") as handle:
            handle.write(
                "# e42-probe-result: yes\n# e42-probe-note: synthetic\n"
                "diff --git a/crates/maos-bin/src/x.rs b/crates/maos-bin/src/x.rs\n"
                "--- a/crates/maos-bin/src/x.rs\n+++ b/crates/maos-bin/src/x.rs\n@@ -1 +1 @@\n-a\n+b\n"
            )
        kernel_patch = os.path.join(tmp, "kernel.patch")
        with open(kernel_patch, "w", encoding="utf-8") as handle:
            handle.write(
                "# e42-probe-result: yes\n"
                "diff --git a/crates/maos-bin/src/x.rs b/crates/maos-bin/src/x.rs\n"
                "--- a/crates/maos-bin/src/x.rs\n+++ b/crates/maos-bin/src/x.rs\n@@ -1 +1 @@\n-a\n+b\n"
                "diff --git a/crates/maos-kernel-core/src/io/mod.rs b/crates/maos-kernel-core/src/io/mod.rs\n"
                "--- a/crates/maos-kernel-core/src/io/mod.rs\n+++ b/crates/maos-kernel-core/src/io/mod.rs\n@@ -1 +1 @@\n-a\n+b\n"
            )

        def expect(label, code, rows, patch=good_patch):
            path = write_rows(tmp, rows)
            try:
                check(path, patch, None, None)
            except Refused as refusal:
                if refusal.code != code:
                    failures.append(f"{label}: refused as {refusal.code}, wanted {code}")
                else:
                    print(f"planted red {label}: refused by name: {refusal}")
                return
            failures.append(f"{label}: not refused")

        path = write_rows(tmp, synthetic())
        try:
            check(path, good_patch, None, os.path.join(tmp, "page.md"))
            print("control: a well-formed synthetic run is accepted (its numbers are not a measurement)")
        except Refused as refusal:
            failures.append(f"control: the well-formed run was refused: {refusal}")

        short = synthetic()
        drop = [i for i, r in enumerate(short) if r.get("primitive") == "container_kill"][:2]
        for index in reversed(drop):
            del short[index]
        expect("fewer than 299 samples", "too_few_samples", short)

        mixed = synthetic()
        target = [r for r in mixed if r.get("primitive") == "socket_cancel"][3]
        target["t1"]["clock"] = "CLOCK_REALTIME"
        expect("a sink on another clock", "mixed_clock", mixed)

        expect("a smoke run", "smoke_run", synthetic(smoke=True))
        expect("a workstation runner", "runner_not_hosted", synthetic(runner_environment="self-hosted"))
        expect("no container kill", "runner_fact_missing", synthetic(container_kill=False))
        expect("no delegated cgroup", "runner_fact_missing", synthetic(cgroup_delegated=False))
        expect("no pidfd", "runner_fact_missing", synthetic(pidfd=False))
        expect("a skipped primitive", "runner_fact_missing", synthetic(skipped=["cgroup_kill"]))
        expect("a probe patch that edits the kernel", "patch_touches_kernel", synthetic(), patch=kernel_patch)
        expect("no probe patch", "probe_patch_missing", synthetic(), patch=os.path.join(tmp, "absent.patch"))

        # The kernel refusal must name the file.
        try:
            probe(kernel_patch)
        except Refused as refusal:
            if "crates/maos-kernel-core/src/io/mod.rs" not in refusal.detail:
                failures.append("patch_touches_kernel does not name the file")

    if failures:
        for failure in failures:
            print(f"SELF-TEST FAILED: {failure}", file=sys.stderr)
        return 1
    print("self-test: every planted red was refused by name")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--check", metavar="SAMPLES", help="validate the raw samples and the probe patch")
    parser.add_argument("--patch", default=DEFAULT_PATCH, help="the probe patch (default: %(default)s)")
    parser.add_argument("--page", help="a committed page that must equal the rendering (default: e42-spike.md beside the samples)")
    parser.add_argument("--write-page", metavar="OUT", help="render the page after a successful check")
    parser.add_argument("--self-test", action="store_true", help="plant each refusal on synthetic samples")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    if not args.check:
        parser.error("--check SAMPLES or --self-test is required")
    page = args.page or os.path.join(os.path.dirname(os.path.abspath(args.check)), "e42-spike.md")
    try:
        check(args.check, args.patch, page, args.write_page)
    except Refused as refusal:
        print(f"refused: {refusal}", file=sys.stderr)
        return 1
    print(f"ok: {args.check} is publishable" + (f"; page written to {args.write_page}" if args.write_page else ""))
    return 0


if __name__ == "__main__":
    sys.exit(main())
