---
title: 'T3 offline image create'
type: feature
ticket: 3
created: '2026-12-09'
status: ready-for-dev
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
