# Bug ticket text (for Main to file), found by the E42 design review

> Closed, 2027-01-01: the fix is on the main line (`runtime.rs:742`, `security/sandbox/mod.rs:275-310`, read on 6c84279b).

> Status, 2026-12-25: the fix is being made on the branch `pch/skill-gate`; its tip b9e60903 holds no process-group change yet. Epic 42 story 42.4 calls it once it has landed.

**A Worker's grandchild survives a kill or an unload on the native tiers (T0 to T2).** Outside Epic 42; a smaller fix than the epic's stop sequence.

## Evidence (main line, read 2026-12-25)

- The kill is `pidfd_send_signal(child.pidfd(), KILL)` on the Worker's direct child (`crates/maos-bin/src/supervision.rs:3768-3779`).
- The module header records the measurement: "Real agent CLIs fork"; a grandchild holding stdout was still blocking the pump 10 s after the kill (`supervision.rs:20-27`).
- The Plain and Sandboxed paths call `child.kill()` on the direct child (`crates/maos-kernel-core/src/lifecycle/cli_wrapper/runtime.rs:619-622`); only the container path tears the whole container down (`:607-617`).
- No Worker child is a process-group leader: `base_command` sets none (`runtime.rs:724-732`); a grep of `crates/` finds `process_group` only in the MCP stdio transport (`crates/maos-mcp/src/transport/stdio.rs:66`).
- Without a pidfd (macOS) a stop cannot signal at all (`supervision.rs:36-47`).

## Smallest fix

1. In `base_command` (`runtime.rs:724-732`) add `std::os::unix::process::CommandExt::process_group(&mut cmd, 0)` under `cfg(unix)`: **2 lines in the kernel crate**, so the story carries its AD-1 ledger entry and removes the same number of lines elsewhere in the same story (spine AD-1).
2. In `signal_kill` (`supervision.rs:3768-3779`) send `SIGKILL` to the group with `rustix::process::kill_process_group` before the pidfd signal, while the leader is not yet reaped so the group id cannot be reused (the argument the stdio transport already makes, `stdio.rs:114-120`). `rustix` with the `process` feature is already a dependency of both crates (`crates/maos-bin/Cargo.toml:141`, `crates/maos-kernel-core/Cargo.toml:70`).
3. Optional: where the Worker has a cgroup, write `1` to `cgroup.kill` (`crates/maos-kernel-core/src/security/sandbox/linux.rs:493-523`).

## Does not cover

A descendant that calls `setsid` (only a cgroup or a container covers it), and macOS. Not a substitute for E42's stop sequence; if it lands first, 42.4's tree kill for the native tiers calls it.
