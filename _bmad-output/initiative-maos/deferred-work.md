- source_plan: `_bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-every-control-declares-how-it-fails-and-the-host-has-one-set-plan.md`
  summary: `cargo xtask check-failure-modes` excludes maos-kernel-core, so the kernel's own `outbound_unbound_refused` site (`crates/maos-kernel-core/src/io/mod.rs:131`) is unaccounted.
  evidence: A `// maos-control:` marker there would change the kernel physical pin (`xtask/kernel-core-baseline.toml`), so the contract needs an accounting mechanism for kernel-owned code sites (for example a row field naming external sites) before the gate can scan the kernel; settle in a later E35 story that touches the outbound row.

- source_plan: `_bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-a-spirit-starts-only-with-a-budget-or-with-a-logged-warning-plan.md`
  summary: AC8 of pch/35.4 (a budgeted CLI Worker starts successfully in both launch orders) is proven only up to the Worker's own CLI lookup, not by a live start.
  evidence: A live Worker needs the T3 substrate (`worker-cli-fixture`, a delegated cgroup), unavailable in the build sandbox; `tests/budget_start_gate_35_4.rs` asserts the gate and every later admission step in both orders. Re-run with a live Worker where the substrate exists (story 5 touches the same launch path).
