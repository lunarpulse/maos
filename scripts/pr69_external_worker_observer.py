#!/usr/bin/env python3
"""Observe the last nextest S5 case only after its original timeout marker."""

import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import tempfile
import time

from pr69_full_diagnostic_report import PANIC, START, VERDICT, AWAIT_RUN, STACK_LABELS


CASE = PANIC.encode()
SCENE = b"MAOS_17_7_UNLOAD_SCENE_CHILD=" + CASE
TEST_EXE = re.compile(r"worker_terminal_facts_17_7-[0-9a-f]+")


def identity(pid):
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return int(fields[1]), int(fields[19])  # parent, start tick


def children(pid):
    for task in Path(f"/proc/{pid}/task").iterdir():
        try:
            yield from (int(p) for p in (task / "children").read_text().split())
        except FileNotFoundError:
            continue


def owned_child(pid, parent):
    proc = Path(f"/proc/{pid}")
    if proc.stat().st_uid == os.getuid() and identity(pid)[0] == parent:
        return proc
    return None


def scene_child(nextest, exe_dir):
    matches = []
    for outer_pid in set(children(nextest)):
        try:
            outer = owned_child(outer_pid, nextest)
            if outer is None:
                continue
            executable = (outer / "exe").resolve(strict=True)
            if executable.parent != exe_dir or not TEST_EXE.fullmatch(executable.name):
                continue
            for pid in set(children(outer_pid)):
                try:
                    proc = owned_child(pid, outer_pid)
                    if proc is None or not (proc / "exe").samefile(executable):
                        continue
                    binding = identity(pid)
                    with (proc / "environ").open("rb") as handle:
                        # Match just the scene selector and scratch location; never echo the data.
                        env = handle.read(131073)
                    if len(env) > 131072 or binding != identity(pid):
                        continue
                    entries = env.split(b"\0")
                    homes = [e.partition(b"=")[2] for e in entries if e.startswith(b"MAOS_HOME=")]
                    if entries.count(SCENE) != 1 or len(homes) != 1:
                        continue
                    home = Path(os.fsdecode(homes[0]))
                    if home.name != "runtime-home" or home.parent.parent != Path(tempfile.gettempdir()):
                        continue
                    matches.append((pid, binding, home.parent / "scene.trace"))
                except (OSError, ValueError, IndexError):
                    continue
        except (OSError, ValueError, IndexError):
            continue
    return matches[0] if len(matches) == 1 else None


def has_timeout(path):
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        with os.fdopen(fd, "rb") as handle:
            info = os.fstat(handle.fileno())
            if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid():
                return False
            data = handle.read(65537)
    except OSError:
        return False
    return len(data) <= 65536 and any(AWAIT_RUN.fullmatch(line) for line in data.decode(
        "utf-8", errors="replace").split("\n")[:-1])


# Only bounded symbol names are inspected; never dump stacks, args or memory.
PROBE = '''
import gdb
from pathlib import Path
inferior = gdb.selected_inferior()
assert inferior.pid == pid
fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
assert (int(fields[1]), int(fields[19])) == binding

def classify(names):
    def has(*parts):
        return any(part in name for name in names for part in parts)
    bridge = "cli_wrapper::runtime::SpawnedBridge::"
    journal = has("insert_frame_event_with_sender", "sqlite3_step", "rusqlite::")
    if has(bridge + "pump_to_journal"):
        if journal:
            return "output-journal"
        if has("mpsc::Receiver", "mpmc::", "recv_timeout"):
            return "pump-recv"
        return "pump-undetermined"
    if has(bridge + "wait_and_finalize"):
        if has("ContainerTerminal::facts_capped", "ContainerTerminal::facts_by"):
            return "terminal-facts"
        if has("ContainerTerminal::teardown", "SandboxedContainerChild::teardown"):
            return "terminal-teardown"
        if journal:
            return "exit-journal"
        if has("Process::wait", "waitpid", "wait4"):
            return "client-wait"
        return "finalize-undetermined"
    if has("worker_spawn::run_cli_wrapper_manifest"):
        return "worker-other"
    return None

threads = inferior.threads()
assert len(threads) <= 48
matches = []
for thread in threads:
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
    phase = classify(names)
    if phase is not None:
        matches.append(phase)
if len(matches) == 1:
    print("external-s5-stack=" + matches[0])
'''


def observe(pid, binding):
    try:
        if identity(pid) != binding:
            return "unavailable"
        code = f"pid={pid}; binding={binding!r}\n" + PROBE
        out = subprocess.run(
            ["sudo", "-n", "/usr/bin/timeout", "-k", "1s", "3s", "/usr/bin/gdb",
             "--batch", "--nx", "--nh", "-iex", "set auto-load off", "-iex",
             "set debuginfod enabled off", "-ex", f"attach {pid}", "-ex",
             "python exec(" + repr(code) + ")", "-ex", "detach"],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            text=True, encoding="utf-8", errors="replace", check=False,
        )
    except (OSError, ValueError, IndexError):
        return "unavailable"
    labels = [line.removeprefix("external-s5-stack=") for line in out.stdout.splitlines()
              if line.startswith("external-s5-stack=")]
    if out.returncode == 0 and len(labels) == 1 and labels[0] in STACK_LABELS:
        return labels[0]
    return "unavailable"


def sample(proc, log, exe_dir):
    active = False
    target = None
    while proc.poll() is None:
        end = log.tell()
        while line := log.readline():
            if not line.endswith("\n"):
                log.seek(end)
                break
            end = log.tell()
            line = line.rstrip("\n")
            if (match := START.fullmatch(line)):
                active = match[2] == PANIC
                target = None
            elif (match := VERDICT.fullmatch(line)) and match[3] == PANIC:
                return "not-triggered"
        if active:
            if target is None:
                target = scene_child(proc.pid, exe_dir)
            if target is not None and has_timeout(target[2]):
                return observe(target[0], target[1])
        time.sleep(0.10)
    return "not-triggered"


def main(argv):
    if len(argv) < 5 or argv[4] != "--" or len(argv) == 5:
        return 2
    raw, phase, exe_dir = Path(argv[1]), Path(argv[2]), Path(argv[3]).resolve()
    with raw.open("w", encoding="utf-8") as output, raw.open(encoding="utf-8", errors="replace") as log:
        proc = subprocess.Popen(argv[5:], stdout=output, stderr=subprocess.STDOUT)
        try:
            result = sample(proc, log, exe_dir)
        except (OSError, ValueError, IndexError):
            result = "unavailable"
        status = proc.wait()
    phase.write_text(result + "\n", encoding="ascii")
    return 128 - status if status < 0 else status


if __name__ == "__main__":
    sys.exit(main(sys.argv))
