---
title: 'pch/36.3 A real Host run is verified on a machine that is not the Host'
type: feature
ticket: '3'
created: '2026-12-25'
status: built
baseline_revision: 'c0f98c0f'
route: full
route_source: auto
risk: high
review: independent
review_source: pinned
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/tickets/story-a-real-host-run-is-verified-on-a-machine-that-is-not-the-hos.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** E36-REQ-15, -16, -17, -24, -58, -83, -91, -119, -145, -163, -169, -194, -201, -210, -217; INV-4 to INV-7, INV-10; contract v1.6.1 (`evidence_bundle`, `encodings`, `receipts`, `epic_exit`, `writer_interlock`, rulings n1 to n3, r9, r10); C-4, C-10, C-12.

**Problem:** A Host holds a signed tree over its log, but nothing carries that evidence to a machine that does not trust the Host, and nothing proves the bundle verifies with the unchanged standalone verifier.

**Approach:** `maosctl audit export-evidence` (door verb `audit.export_evidence`, offline fallback) writes a bundle that covers every row committed at export start, publishes it by one rename under the `tlog.erasure.lock` flock, and refuses with a typed code when it cannot. The journey `evidence_core_36` runs a real `maos serve` and verifies each bundle with `tools/verify-evidence/verify.py`; CI re-verifies them in `--network=none` containers.

## Boundaries & Constraints

**Always:** no partial bundle under the public name; no erased payload or committed column of an erased row leaves in a bundle; memory does not grow with rows; the verifier and the frozen fixture are never edited; an export races a scrub, rotation or expiry into a verifying bundle or a typed refusal.

**Never:** export while an erasure is open (OD-12); replace an existing file; widen the mode of a bundle (0600 files, 0700 directories).

</frozen-after-approval>

## Tasks & Acceptance

- [x] `maos-tlog` `bundle.rs` (pure byte forms: records, index, signed message, ustar) and `partials.rs` (marker files with flocks; stale `.partial` removal): `tests/bundle.rs`, `tests/partials.rs`.
- [x] `maos-iac` `transparency_log/export.rs`: cover (forced checkpoint, one snapshot, retries), own-head check callback, windowed streaming rows, receipts, signed index, spool plus tar and tar.gz (8 GiB - 1 per member), publish under the shared flock with `still_eligible`, retry once on `RacedErasure`: `tests/export_tests/{bundle,refusals,race}.rs`.
- [x] Door verb and `maosctl audit export-evidence [--audit-bundle]` (offline fallback, wait 0): `maos-control` route and `OperatorAction::AuditExportEvidence` (ordinal 33), `maos-bin` handler `export_now`, `maos-cli` `export_evidence`.
- [x] Host activates before its first row (`activate_before_first_row`, refused while a scrub recovery is pending, a failure never stops the Host) so a fresh Host verifies with exit 0: `tests/evidence_export_36_3.rs::activation_before_the_first_row_*`.
- [x] Real-verifier tests for every golden `history: host` shape (fresh with two expiry generations, backfilled, pre-tree gap, resume in every later bundle, three container forms, missing note, own head that does not verify): `crates/maos-bin/tests/evidence_export_36_3.rs`.
- [x] Journey `crates/maos-journey-test/tests/evidence_core_36.rs` and the CI wiring (`journey-hermetic-tier-1` artifact, `evidence-clean-room` per-case containers, `release.yml` step, `packaging/evidence-real-run.py`).
- [x] Claim rows `36-3.a` to `36-3.t` in `RELEASE-HOLDS.md`, run guide section "Export an evidence bundle", verifier README backup order: `tests/evidence_claim_36_3.rs`.
- [x] `failure-modes.toml` row `checkpoint_coverage`: new code `evidence_export_write_failed`, new tests.

## Implementation Notes

- *Codes:* the export codes live in the `checkpoint_coverage` control row and the run-guide table, not in `error-catalog.json` (keyed by `E*` variants; a bijection check).
- *Windows:* each window is a short read transaction that re-checks `mutation_epoch` and `registry_generation`; a change is `RacedErasure`.
- *Index signature:* the signer builds the message from the index bytes (`Purpose::Index`); the exporter passes the index bytes, never the 55-byte message.
- *Door:* a route budget of 30 s; an export that outlives it answers 75 `handler_still_running`, keeps writing, and publishes by rename only when complete (the contract's typed running state).
- *Journey deviations:* `hello-spirit` is a `rust-inproc` class only `maos shell` admits, so `maos serve` cannot host it (standing cast, J0 cassette); principal rows are planted by the same `INSERT`, and one erasure is of a row the Host wrote (`provider.ollama:*`, `forget --principal ollama`); the simulated clock is the `now` of the production `expire_segments` on the stopped Host's files.
- *Stage 36.4* adds the `--consistent-with` step; *36.5* adds the `status` caller of stale-partial cleanup (r7).

## Verification

Run on the final tree: `cargo test -p maos-tlog`; `cargo test -p maos-iac --lib export_tests` (23 tests, about 4 s); `cargo test -p maos-bin --test evidence_export_36_3 --test evidence_claim_36_3`; `cargo test -p maos-control`; `cargo test -p maos-cli`; `cargo test -p maos-journey-test --test evidence_core_36` (about 13 s); `python3 -m unittest test_evidence_real_run_36_3` in `packaging/`; the gates `check-failure-modes`, `check-env-contract`, `check-log-openers`, `check-dependency-closure`, `check-kernel-baseline`, `check-serde-error-handling`, `check-pub-field-constructors`, `check-ticket-tree`, `check-j1-two-host-signed-run`, `check-fixture-frozen`, `check-test-cost`.

Planted reds (each fails the test named): no forced checkpoint, eligibility ignored, pending `tlog_op` ignored at the lock, shred entry ignored, resume receipt dropped, note not written, root check skipped, erasure-open ignored, partial mode 0644, tar order reversed, stale partials never removed, activation over a non-empty log, activation call removed from `main.rs` (journey), paired-restore sentence deleted, backup order reversed, one corrupted row (packaging test).
