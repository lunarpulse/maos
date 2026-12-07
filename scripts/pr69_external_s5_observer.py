#!/usr/bin/env python3
"""Observe only the timed-out Worker of an isolated S5 test; emit a phase label."""

import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time


CASE = "unload_scenes::s5_on_unload_panic_before_stop_keeps_planned_container_ownership"
TID = re.compile(rb"^phase=await-run-return timeout [^\n]* worker-tid=Some\(([1-9][0-9]{0,9})\) ", re.M)
LABELS = {
    "pump-recv", "output-journal", "pump-undetermined", "client-wait", "terminal-facts",
    "terminal-teardown", "exit-journal", "finalize-undetermined", "worker-other", "unavailable",
}


def stat(pid):
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return int(fields[1]), int(fields[19])  # ppid, starttime (fields 4 and 22)


def bind_target(tid, parent, exe):
    rows = dict(line.split(":", 1) for line in Path(f"/proc/{tid}/status").read_text().splitlines())
    pid = int(rows["Tgid"])
    ppid, started = stat(pid)
    if pid == parent or ppid != parent or int(rows["Uid"].split()[0]) != os.getuid():
        return None
    if not os.path.samefile(f"/proc/{pid}/exe", exe):
        return None
    return pid, started


# Executed by gdb after attach. No inferior calls, argument reads, raw frames,
# memory dumps, or symbol downloads. Only the selected thread is inspected.
PROBE = '''
import gdb
from pathlib import Path
p = gdb.selected_inferior().pid
s = Path(f"/proc/{p}/stat").read_text().rsplit(")", 1)[1].split()
assert p == pid and (int(s[1]), int(s[19])) == (parent, started)
thread = next(t for t in gdb.selected_inferior().threads() if t.ptid[1] == tid)
thread.switch()
frame = gdb.newest_frame()
names = []
for _ in range(32):
    if frame is None:
        break
    names.append((frame.name() or "").replace(">::", "::"))
    try:
        frame = frame.older()
    except gdb.error:
        break
def has(*parts):
    return any(part in name for name in names for part in parts)
bridge = "cli_wrapper::runtime::SpawnedBridge::"
journal = has("insert_frame_event_with_sender", "sqlite3_step", "rusqlite::")
if has(bridge + "pump_to_journal"):
    if journal:
        stage = "output-journal"
    elif has("mpsc::Receiver", "mpmc::", "recv_timeout"):
        stage = "pump-recv"
    else:
        stage = "pump-undetermined"
elif has(bridge + "wait_and_finalize"):
    if has("ContainerTerminal::facts_capped", "ContainerTerminal::facts_by"):
        stage = "terminal-facts"
    elif has("ContainerTerminal::teardown", "SandboxedContainerChild::teardown"):
        stage = "terminal-teardown"
    elif journal:
        stage = "exit-journal"
    elif has("Process::wait", "waitpid", "wait4"):
        stage = "client-wait"
    else:
        stage = "finalize-undetermined"
elif has("worker_spawn::run_cli_wrapper_manifest"):
    stage = "worker-other"
else:
    stage = "unavailable"
print("external-s5-stack=" + stage)
'''


def observe(tid, parent, exe):
    try:
        target = bind_target(tid, parent, exe)
        if target is None:
            return "unavailable"
        pid, started = target
        code = f"pid={pid}; parent={parent}; started={started}; tid={tid}\n" + PROBE
        out = subprocess.run(
            ["sudo", "-n", "/usr/bin/timeout", "-k", "1s", "3s", "/usr/bin/gdb",
             "--batch", "--nx", "--nh", "-iex", "set auto-load off", "-iex",
             "set debuginfod enabled off", "-ex", f"attach {pid}", "-ex",
             "python exec(" + repr(code) + ")", "-ex", "detach"],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            text=True, encoding="utf-8", errors="replace", check=False,
        )
    except (OSError, ValueError, IndexError, KeyError):
        return "unavailable"
    phases = [line.removeprefix("external-s5-stack=") for line in out.stdout.splitlines()
              if line.startswith("external-s5-stack=")]
    if out.returncode == 0 and len(phases) == 1 and phases[0] in LABELS:
        return phases[0]
    return "unavailable"


def timeout_tids(scratch):
    for trace in scratch.glob("*/scene.trace"):
        try:
            with trace.open("rb") as handle:
                data = handle.read(65537)
            if len(data) <= 65536:
                yield from (int(match[1]) for match in TID.finditer(data))
        except OSError:
            continue


def main():
    if len(sys.argv) != 2 or not Path(sys.argv[1]).is_file():
        return 2
    exe = Path(sys.argv[1]).resolve(strict=True)
    stage = "not-triggered"
    with tempfile.TemporaryDirectory(prefix="s5-external-") as tmp:
        scratch = Path(tmp)
        proc = subprocess.Popen([exe, "--exact", CASE, "--nocapture", "--test-threads=1"],
                                env={**os.environ, "TMPDIR": tmp})
        while proc.poll() is None:
            tids = list(timeout_tids(scratch))
            if tids:
                stage = observe(tids[0], proc.pid, exe) if len(tids) == 1 else "unavailable"
                break
            time.sleep(0.05)
        status = proc.wait()
    print(f"external-s5-stack={stage}", flush=True)
    return 128 - status if status < 0 else status


if __name__ == "__main__":
    sys.exit(main())
