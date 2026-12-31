# The timed setup run (`setup-v1`)

Frozen before any setup code. A different rule is a new version of the set and a regrade.

## Machine

A virtual machine of Debian 13 or Ubuntu 24.04 (glibc 2.39 or newer) with `python3`, `python3-cryptography` and a
trusted checkout already present, and no MAOS. The network reaches only the release host and the distribution mirror.
The run records the image kind.

## Runner

The scripted follower only: it replays the skill's command sequence and answers each declared prompt from a fixed
script, as a non-root user with the three-command sudoers. No model and no agent product. A record of any other
runner is not admissible in this version.

## Clock

- Starts at the first command the follower runs.
- Stops when the harness's own `sudo -u maos <harness binary> setup check --live --json` returns ready in a fresh
  process.
- Excludes the pre-installed tooling, and is paused while a declared prompt waits for the operator.

## Grading

The harness grades with a read-only copy of the binary it verified itself, never one the run installed, and records
the installed binaries' digests against `SHA256SUMS`. What the follower says is not an input.

## A failed record

- an operator input that is not a prompt of `prompts.json`, counted from the argv record and the input log;
- any executed argv outside the list: `maos setup …`, `python3 <checkout>/packaging/verify-release.py …`, the
  read-only probes (`uname`, `id -u`, `command -v`, `df`, `cat /etc/os-release`, `systemctl show maos.service`) and
  the three privileged commands exactly (install, `sudo -k` with `sudo maos setup apply`, the check as `maos`);
- a clock not started at the first command.

## What a time shows

No band is claimed from a follower record. Its time is a floor: over 30 minutes shows Good cannot be reached on this
skill, over 10 minutes that Excellent cannot; at or under either shows neither band. The recorded reading is
"OKR-8: not scored; scripted-follower floor T, ready", with the number of follower runs.

## Recorded

Wall time, step times, manual step count, executed argv, follower version, check output, installed binary digests,
verify report digest, receipt digest, image kind. Never recorded: an agent transcript, prompt text, anything typed at
a prompt.
