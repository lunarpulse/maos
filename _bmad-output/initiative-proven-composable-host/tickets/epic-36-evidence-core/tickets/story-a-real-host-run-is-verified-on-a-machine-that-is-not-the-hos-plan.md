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
- *Journey (OD-11 met):* `hello-spirit` is a `rust-inproc` class only `maos shell` admits, so a real `maos shell` runs it on the SAME home under the J0 cassette between two serve boots; its lifecycle rows and the halt it raises go to the same log, and the `fresh` bundle is asserted to hold them. Principal rows are planted by the same `INSERT` (the cassette answers one message); one erasure is of a row the Host wrote (`provider.ollama:*`, `forget --principal ollama`); the simulated clock is the `now` of the production `expire_segments` on the stopped Host's files.
- *Stage 36.4* adds the `--consistent-with` step; *36.5* adds the `status` caller of stale-partial cleanup (r7).

## Verification

Run on the final tree: `cargo test -p maos-tlog`; `cargo test -p maos-iac --lib export_tests` (23 tests, about 4 s); `cargo test -p maos-bin --test evidence_export_36_3 --test evidence_claim_36_3`; `cargo test -p maos-control`; `cargo test -p maos-cli`; `cargo test -p maos-journey-test --test evidence_core_36` (about 13 s); `python3 -m unittest test_evidence_real_run_36_3` in `packaging/`; the gates `check-failure-modes`, `check-env-contract`, `check-log-openers`, `check-dependency-closure`, `check-kernel-baseline`, `check-serde-error-handling`, `check-pub-field-constructors`, `check-ticket-tree`, `check-j1-two-host-signed-run`, `check-fixture-frozen`, `check-test-cost`.

Planted reds (each fails the test named): no forced checkpoint, eligibility ignored, pending `tlog_op` ignored at the lock, shred entry ignored, resume receipt dropped, note not written, root check skipped, erasure-open ignored, partial mode 0644, tar order reversed, stale partials never removed, activation over a non-empty log, activation call removed from `main.rs` (journey), paired-restore sentence deleted, backup order reversed, one corrupted row (packaging test).

## Review pass (independent review of 9e4bf13b, agent FableExport)

Fixed, each with a named test (and a planted red that fails it):
1. **Forget rows carry the principal's id readable.** `EXPORT_WARNING`, the run guide and claim 36-3.n say so; the journey decodes the payloads of the `fresh` bundle and finds, for each forgotten principal, exactly one `principal.forget` row (id in clear) and one `principal.forget.intent` row (colon-grouped hex) and no other row. The kernel is unchanged; whether new rows should stop carrying the id is the operator's call. The warning also says a dimensional scrub before a head covered the row ships its five columns.
2. **Host-side input.** `read_audit_bundle`: absolute path, `maos_tlog::partials::open_regular_file` (`O_NOFOLLOW|O_NONBLOCK`, `fstat` regular), 64 MiB cap in every form, `schema_version` of `maos.audit-bundle.v1`; `--out` must be absolute. The remote face is the same router and DID reach the route: `/v1/audit/export-evidence` is now refused 403 `operator_route_local_only` there, after the assertion verified (`remote_face_35_9.rs`).
3. **OD-11** met by the shell session above (not by the standing cast).
4. **One export per Host:** `ExportLock` flock in `<audit>/exports/export.lock`, `evidence_export_busy`; free-space check before writing, `evidence_export_no_space` (`ExportRequest.reserve_bytes`).
5. **Expiry under a running export:** `registry_generation` is bumped in the authorising transaction (the existing generation assertion now expects +2).
6. The raced refusal names rotation and expiry. 7. The shared flock is released at the rename (`ExportStage::Renamed`), before the directory fsync. 8. `renameat2(RENAME_NOREPLACE)`. 9. Each artifact has its own ownership flag; a foreign `<out>.partial` is never removed. 10. The cleaner re-checks dev/ino after its flock (`clean_marker`). 11. A completing forget removes dead exporters' partials and reports `export_partials_removed` or `export_partials_cleanup_failed`; `remove_stale` now reports the first removal failure.
12. The clean room names `fresh` (exit 0, 100.0000, no classes), `activated-over-rows` (3) and `no-note` (1) itself; the release step checks `fresh` with `jq`, records the build it measured (`--build`: the dev-profile binaries, not the release archives) and signs the record in `SHA256SUMS-evidence-real-run`.

Also: race tests for expiry, rotation, a second export and a sealed scrub from a real separate process (`export_tests/race.rs`); keyless Host stated in 36-3.c; deleted: the `Io` race remap, the all-rows `read_expired`, `ExportOutcome.members` as a vector, the duplicate hex helper, the single `armed` flag. Not done: removal by `maosctl audit status` (36.5); the door answers an export that outlives its 30 s budget with 503 `handler_still_running` (exit 75), the export finishing and publishing by rename (documented), so no new polling state.

## Closure pass (N1 to N3, agent FableExport, no cargo run yet)

- **N1:** the remote-face refusal moved from the raw path to the parsed command: `Routes.remote` and `OperatorCommand::local_only()`, decided in `submit` before the port sees the command, so no spelling of the path (`//`, `///`, a trailing slash, percent-encoding, a query, an absolute-form target) reaches the verb. The only other raw-path comparison in `maos-control/src/lib.rs` was the one removed (`LOCAL_ONLY_ROUTES`); the router's own segment match is the dispatch, not a decision. Test: `remote_face_35_9.rs::no_spelling_of_the_export_path_reaches_the_verb_from_the_remote_face` (no 500, i.e. no handler) and `..._an_unauthenticated_caller_learns_nothing`.
- **N2:** `verify-release.py` checks the optional third sums file (`SHA256SUMS-evidence-real-run`, same key, exactly one entry, the record's digest; all or nothing) and `reject_unlisted` accepts only those three names; the inventory (`release-subjects.json` `records`) classifies them for `release-evidence.py preflight`; release.yml runs the shipped verifier AFTER the last file lands in `dist`. `packaging/test_release_evidence_real_run_36_3.py` builds a complete dist (the 36.7 fixture plus the signed record), runs the verifier, and fails when a file of the publish list is not covered; it runs in the `release-dry-run` job. The `_ENVELOPE` name pattern now admits hyphens in the suffix.
- **N3:** the cleanup of dead exporters' partials lives in `complete_scrub_truncate`, which every scrub of the adapter ends in (door forget, offline `maosctl forget`, uninstall, collective erase, sweeps); the door's own call is removed; `ScrubReport` carries `export_partials_removed` / `export_partials_cleanup_failed` into the forget's answer. Tests: `export_tests/cleanup.rs`, the journey's door and offline forget steps. Claim 36-3.l names the shared place.
- **Finding 3 rest:** the story's description and journey paragraph now say a real `maos shell` between two serve boots on one home.

Planted reds (prepared; the cargo ones wait for the session): N1 make `local_only` return false -> `no_spelling_of_the_export_path...`; N1 decide on the raw path again (reintroduce the `//` bypass) -> same test; N2 verifier ignores the record sums / verify step before the record / record missing from the publish list -> `test_release_evidence_real_run_36_3.py` (run: all three fail their tests); N3 drop the call in `complete_scrub_truncate` -> `cleanup.rs` tests and the journey's two forget steps.
