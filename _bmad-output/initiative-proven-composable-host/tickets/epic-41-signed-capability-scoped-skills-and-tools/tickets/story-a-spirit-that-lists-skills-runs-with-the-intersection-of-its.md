---
id: 4
type: story
title: "A Spirit that lists skills runs with the intersection of its declared scopes and its skills' capabilities in the kernel's own policy data, and a mediated tool call and a WASM guest import outside it are refused"
parent: epic-41-signed-capability-scoped-skills-and-tools
covers: [E41-REQ-05]
okrs: [OKR-4]
invariants: [INV-2, INV-3, INV-6]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml, crates/maos-bin/src/admission.rs, crates/maos-bin/src/spawned_lifecycle.rs, crates/maos-bin/src/operator_door.rs, crates/maos-kernel-core/src/capability/cap_policy/mod.rs, crates/maos-kernel-core/src/capability/mod.rs, crates/maos-kernel-core/src/scheduler/schedule_watchdog.rs, crates/maos-kernel-core/src/hot_swap/coordinator.rs, crates/maos-wasm-host/guests, crates/maos-bin/src/skill_authoring.rs, docs/controls/failure-modes.toml]
after: [2, 3]
refined: false
hitl: false
risk: high
---

# A Spirit that lists skills runs with the intersection of its declared scopes and its skills' capabilities in the kernel's own policy data, and a mediated tool call and a WASM guest import outside it are refused

## Description

The narrowing of the Good band. After admission is granted and before `scheduler.start`, `maos-bin` replaces the pid's entry in the kernel's `PolicyTable` with the effective set. The kernel's `evaluate` then refuses every mint path (the schedule watchdog's included) and `verify_entitled` refuses older tokens, so no table, seam hook, scan or session code is added. Both runtime tests of the epic land here.

## Requirements

- **E41-REQ-05a — Effective set:** WHEN a Spirit that lists skills is admitted, the Host shall install through `security.policy().mutate` the declared scopes whose kind is not `mcp.call`, `log.recall`, `log.fetch` or `skill.author.self` unchanged, plus the declared scopes of those four kinds that some used skill's capability equals or is entitled by.
- **E41-REQ-05b — Escalation by selector:** IF a skill capability is entitled by no declared scope, THEN the launch shall be refused `skill_escalation`.
- **E41-REQ-05c — Before start:** The effective set shall be installed after admission is granted and before the first mint, on every route that registers a pid: spawned and installed-component admission, the shell hello Spirit, the first-party control pid and the foreign launch.
- **E41-REQ-05d — Four kinds only:** A Spirit that lists a skill shall keep `provider.infer`, `fs.*`, `net.https` and `iac.send` as declared; a Spirit that lists no skill shall be unchanged.
- **E41-REQ-05e — Every mint path:** A scope outside the set shall be refused at the schedule watchdog's mint and at the governed mint alike.
- **E41-REQ-05f — Older tokens:** A token minted before the narrowing, or before a revocation, shall fail `verify_and_audit`; the recompute on revocation shall be wired here.
- **E41-REQ-05g — Mediated-tool test:** Through the production builders and a loopback server, a call outside the Spirit's effective set shall be refused with zero requests at the server.
- **E41-REQ-05h — WASM-guest test:** With fixture guests, `recall` outside the set and `author` and `propose` outside the set shall be refused although the pre-narrowing policy would allow them; `context.report` and a reply frame shall still work.
- **E41-REQ-05i — Swap:** In `spawned_successor` the successor's effective set shall be passed as its declared scopes; an unchanged successor shall be accepted, a successor listing a broader skill refused "keep or narrow".
- **E41-REQ-05j — Report counts:** The effective and declared counts of the four kinds, per Spirit, shall be available to the report of 41.6.

## Acceptance from the design

- Kernel forecast 0. `PolicyTable::mutate` is `pub` (`crates/maos-kernel-core/src/capability/cap_policy/mod.rs:295`); `verify_entitled` is `capability/mod.rs:417-433`; the watchdog's mint is `schedule_watchdog.rs:462-486`.
- The operator dry run `precheck` (`hot_swap/coordinator.rs:714`, called at `operator_door.rs:2541`) compares the manifest's full declared scopes with the narrowed policy. The plan tests it with the real swap; if the two cannot agree without a kernel line the story **stops, names the deletion (AD-1) and asks**. OD-8 B holds that no deletion is needed unless this happens.
- The swap gate and the session hole are fixed on main (PR #82: `spawned_lifecycle.rs:1204-1206`, `admission.rs:1584-1608`, `main.rs:3867-3878`, `spirit_session.rs:1339-1354`). This story keeps and extends their red cases: a successor without `skill.author.self` cannot author. The shell's direct `provider.infer` mint is not routed (hold `shell-mint.a`) and is outside the four kinds.
- A foreign launch writes its own policy entry with `NetHttps` scopes only (`foreign/launch.rs:335-379`), so a foreign package that lists a skill with a capability is refused `skill_escalation`.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-3`, `INV-6`
- Must not change: `maos-kernel-core` (path-scoped exit test, slice 41.8); the FR39 rule that nothing is auto-admitted.
- Must not add: a table, a mint-seam hook, a scan, `Authority` code or a `Scope` variant.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E41-REQ-05a, E41-REQ-05d | A Spirit declaring `mcp.call` x2, `provider.infer`, `fs.read` and listing a skill that names one tool | The policy holds one `mcp.call` and the rest unchanged; inference still works | Policy readback and a call |
| E41-REQ-05b | A skill naming `mcp.call(web, fetch)` for a Spirit declaring only `mcp.call(web, search)` | Launch refused `skill_escalation` | The case a kind comparison passes |
| E41-REQ-05c | A mint attempted between admission and start on each route | None possible, or refused | Route test |
| E41-REQ-05e | A `[schedule]` entry naming `mcp.call(web, fetch)` outside the skill | The watchdog's mint is refused and the fire suppressed | Watchdog test |
| E41-REQ-05f | A token minted before narrowing; one minted before a revocation | `verify_and_audit` fails both | Public-port test |
| E41-REQ-05g | The second tool called by the Researcher | Refused at the mint; zero requests at the loopback | Production builders |
| E41-REQ-05h | A guest listing a skill without `log.recall`; a guest without `skill.author.self` | `capability-denied` on `recall`; `author` and `propose` refused, no queue entry | Fixture guests; no delegated cgroup |
| E41-REQ-05i | An unchanged successor; a successor listing a broader skill; the dry run `precheck` for each | Accepted; refused 'keep or narrow'; the dry run agrees or the story stops | Swap and precheck tests |
| Planted reds | Compare `scope_action_key`; narrow every kind; install the set after `scheduler.start` or leave the watchdog on the wide policy; skip the recompute on revocation | Each fails a named test | Planted red |

Verify: Run both runtime tests and the swap tests (all pass), apply each group of planted edits in turn (each fails a named test), revert, and run `cargo xtask check-failure-modes` (pass).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/epic-41-signed-capability-scoped-skills-and-tools.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md#8-seam-s4-narrowing-in-the-kernels-policy-data-and-the-wasm-guest
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml (narrowing, wasm_guest, capability_grammar)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-1, AD-14)

## Notes

- Code anchors (main `6c84279b`): the admission chokepoint grants admission and registers the pid before `scheduler.start(pid)` at `crates/maos-bin/src/admission.rs:1956-1987` (installed components enter through `admit_launched`, `:1650-1684`; the two direct callers of `security.admit_spirit` are at `main.rs:5668-5707` and `:14815-14865`), with `deps.security` in `AdmissionDeps` (`:1473`); the successor's scopes are built at `crates/maos-bin/src/spawned_lifecycle.rs:1231-1243`; the kernel's swap preflight is `hot_swap/coordinator.rs:666-690`, install at `:523`.
- Decided by the operator, 2026-12-25, and shaping this story: OD-4 A (Good is claimed, shown by these two tests; Excellent unclaimed), OD-8 B.
- Only four capability kinds are narrowed and the claim says so. The plan also confirms the pid's policy entry is present and mutable between admission and start on every admission route.
