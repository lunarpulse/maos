---
title: 'T3 offline image create'
type: feature
ticket: 3
created: '2026-12-09'
status: done
baseline_revision: '56ade1dea802c6355483ef94d5b65b09df2d196b'
route: full
route_source: pinned
risk: high
review: full
review_source: pinned
lenses_ran: []
review_loop_iteration: 0
context: []
---

# 25.3 — T3 offline image create

**After:** 25.1 (maos verify); no dependency on 25.2. **Review:** Full, kernel/trust boundary. The [story](story-t3-offline-image-create.md#requirements) owns AC1–AC3. No open decision rows.

## Measured at 56ade1dea8

- Under `crates/maos-kernel-core/src/security/sandbox/t3/`, `spawn.rs:369-385` checks rootless mode and the local image digest before launch. `spawn.rs:411-427,436-442` builds the runtime argv and passes it to the bounded create client. `argv.rs:64-92,93-110` builds one unconditional create prefix, adds optional resources, mounts and env, then appends the digest-qualified image and payload. `--network=none` constrains the container, not the runtime's image acquisition.
- `xtask/kernel-core-baseline.toml` pins 29,325 physical lines and set hash `fc00908c…`; the same hash is in `crates/maos-bin/verify-assets/i9-scan-record.json:2`. `crates/maos-bin/verify-assets.manifest:30` pins the record bytes (`34e04a1a…`). `crates/maos-bin/src/verify_corpus.rs:192-219` checks both bindings. Neither pin can be updated independently of the other evidence.
- **KLOC forecast (not a measurement of future code):** reading the shared argv vector and external test harness (`crates/maos-kernel-core/tests/t3_argv_custody_17_1.rs:68-98`), one unconditional option, no new kernel branch or file. Budget +1 to +3 kernel production tokei: 22,918 → ≤22,921 (≥79 lines below 23,000; ceiling 24,000). Other production crates +0; tests and evidence are outside kernel `src`. No prototype, surface change or envelope increase.

## Landing tasks and evidence

1. At the shared create prefix add `--pull=never` (or an enforced no-pull equivalent on a supported runtime). Keep the inspected digest as operand. Do not substitute a second inspect, a verify-only override or a network-mode change. Unsupported policy must not fall back to a pull-capable create.
2. Extend the existing external T3 argv tests: inspect actual argument tokens between `create` and the image. Cover default and optional launch shapes, including workspace, egress and environment, and every supported create builder/runtime. Require one effective never-pull policy and no competing policy. Show the test fails on the old argv. Use the existing lifecycle harness to cover a successful inspect followed by local-image absence at create; no retry, start, registry or real network needed. Retain the positive local-image witness. A skipped enforcement leg is not this witness.
3. After formatting the landing, measure `xtask check-kernel-baseline --json` and `xtask kloc-check --json`. Follow `scripts/README-repin.md`, **Landing procedure**: `scripts/repin.py --check` to inspect drift, `scripts/repin.py --apply --story 25.3`, then `scripts/repin.py --check` (exit 0). Re-run both gates green. Keep the envelope untouched; stop and report **ENVELOPE ALARM** if the landing would cross 23,000, and do not exceed 24,000. Record the HISTORY row (25.3, before → after physical/tokei counts and set hash, reason) in the same landing commit message, not a comment in the generated baseline.
4. Re-run the 25.1 `check-empty-kernel` scans against the final kernel and all three recorded controls (clean, persistent-field plant, undocumented exemption). Check the expected findings and clean results before recording measured counts. Set `kernel_set_hash` to the new `[kernel_src].set_hash`, then hash the exact final record bytes with SHA-256 and replace its `i9/i9-scan-record.json` manifest digest. Land the record, manifest, pin, code and tests together. Run the 25.1 installed-asset I9 tests on the new binding, including stale-record and tamper refusals; do not bless old scan counts or hash a reformatted copy.
5. Full independent review of effective argv, missing-image refusal, untouched digest/custody checks, and both evidence bindings on the exact landing. Record focused test and gate outcomes and any substrate limitations; do not claim a broader offline proof.

## Implementation Notes

**Closure (2026-12-10):** Epic 25 and stories 25.1-25.3 are done by operator delegation after a lenient subagent risk check (25.1 DONE-WITH-RISK, 25.2 DONE-OK, 25.3 DONE-WITH-RISK; no must-fix), at the level of local candidate implementation and recorded local evidence, with the residuals in the [retrospective register](../epic-25-proof-you-can-run-w10-retrospective.md#residual-register) accepted for carry-forward. The declared no-skip `maos verify --offline` exit has not been demonstrated: on this host missing T3 enforcement is reported SKIPPED with a nonzero exit unless explicitly allowed; revisit when a provisioned confined T3 host is available. Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

**Integrated verification:** Candidate branch `bmad/e24-integration` at `8101ab1624` (plus docs commit that follows); `cargo check --workspace --all-targets` clean; full `cargo test -p maos-bin --no-fail-fast` after fixture rebuild red only on known pre-existing `spawned_scope_17_3c` (7 failed) and `wasm_skill_authoring_20_8` (1 failed); `-p maos-kernel-core` all green; `verify_25_1` 9 passed, 1 ignored; `control_map_25` 1 passed; T3 argv tests pass; gates check-ticket-tree/env-contract/test-cost/dependency-closure/kernel-baseline/kloc-check/service-boundary pass; kernel 22,919 tokei (alarm 23,000, ceiling 24,000; 81 headroom). Hosted CI not run, deferred to release. No-skip `maos verify --offline` exit not demonstrated on this host: provisioned confined T3 substrate needed (residual). `done` requires a human and the qualifier text in the epic file / Epic 24 closure style.

- **What.** `argv.rs` adds one unconditional `--pull=never` right after `create` in the single shared argv builder (every launch shape; `build_runtime_argv` is the only create builder, for Podman and Docker). Digest operand, inspect, custody and network mode untouched. Kernel 22,918 → 22,919 tokei (physical 29,325 → 29,326); alarm 23,000 untouched.
- **Tests.** `t3_argv_custody_17_1.rs::every_create_shape_carries_exactly_one_never_pull_policy` (both runtime kinds × default/fd-cap/workspace/env; exactly one pull option between `create` and the digest operand). `t3_terminal_helpers_17_7.rs::missing_local_image_at_create_refuses_without_pull_or_retry` (stub runtime refuses `create` when never-pull is present: launch errors, only `create` called, no init/start/retry).
- **Plant.** Removing the `--pull=never` line turned the argv test red (1 failed, 7 passed); restored, green.
- **Re-pin.** `scripts/repin.py --apply --story 25.3`, then `--check` rc 0. `set_hash` fc00908c… → ae15b45d…; `security/sandbox/t3/argv.rs` digest 1824511a… → 4fe305dc…. HISTORY row (25.3, 29,325→29,326 physical, 22,918→22,919 tokei, set hash above, reason: shared create argv gains `--pull=never`) goes in the landing commit message.
- **25.1 I9 re-bind.** `check-empty-kernel` re-run on the final kernel (0 violations) and the three controls (clean 0; persistent-field plant 1; undocumented exemption 1) match the recorded counts, which are unchanged. `kernel_set_hash` updated; record sha256 → a1b31a0e…, `verify-assets.manifest` row replaced.
- **Residuals.** The missing-image witness uses a stub runtime, not a real Podman/Docker; no real-registry or network proof and no broader offline claim. A runtime that ignores `--pull=never` is not detected. Independent review and `done` remain outstanding.
