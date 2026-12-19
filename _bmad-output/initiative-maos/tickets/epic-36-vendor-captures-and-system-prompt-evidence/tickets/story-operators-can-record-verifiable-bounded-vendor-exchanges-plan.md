---
title: 'Operators can record verifiable bounded vendor exchanges'
type: feature
ticket: '1'
created: '2026-12-19'
status: in-progress
baseline_revision: '0bbd7086d86a3c00cfcaff795eae44f1883445e4'
route: full
route_source: auto
risk: high
review: thorough
review_source: pinned
lenses_ran: []
review_loop_iteration: 0
followup_review_recommended: false
context: []
warnings: []
deferred: []
---

## Auto Run Result

Status: in-progress

The prior no-subagents halt was waived by the orchestrator. The kernel source measured 29,349 physical lines before implementation. Independent review deferred to the orchestrator; self-review to be performed before handoff.

## Planted-red evidence

| Control | Production mutation | Red | Restore | Wall-clock |
|---|---|---|---|---|
| Privacy | `scrub` returned success without applying its recursive policy | `secret_and_identifiers_do_not_survive_scrubbing`: private material survived scrubbing | `cp /tmp/maos-vendor-capture-36-1-clean.rs xtask/src/vendor_capture.rs`, then `cmp` passed | 7.810 s |
| Provenance | `verify` trusted stored digests instead of checking computed digests | `anchored_chain_rejects_tampering_and_reordering`: tampered fixture was accepted | same copy and `cmp` passed | 9.687 s |
| Spend | `Budget::reserve` allowed one nanodollar over the cap | `price_reservations_fail_closed_and_round_up`: over-cap reservation was accepted | `cp /tmp/maos-price-36-1-clean.rs xtask/src/vendor_capture_price.rs`, then `cmp` passed | 7.662 s |
| Dispatch | Recorder ignored the current-price confirmation | `recorder_refuses_unconfirmed_calls_and_runs_all_vendor_shapes`: unconfirmed calls ran | `cp /tmp/maos-record-36-1-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 7.399 s |
| Promotion | Removed the self-approval refusal | `promotion_requires_independent_unchanged_review`: self-approval was accepted | `cp /tmp/maos-promotion-36-1-clean.rs xtask/src/vendor_capture.rs`, then `cmp` passed | 13.983 s |
| Exact replay | Parsed and reserialized the selected prior response fragment | `noncanonical_signed_bytes_are_replayed_without_reserialization`: output no longer contained the original bytes | `cp /tmp/maos-wire-36-1-clean.rs xtask/src/vendor_capture_wire.rs`, then `cmp` passed | 11.454 s |
| Privacy vectors | Disabled response scrub and duplicate-field rejection | `private_response_material_never_becomes_a_candidate`: accepted cases `[0, 1, 2, 3, 4, 5]` (key, bearer, key pattern, account, URL query, duplicate field) | `cp /tmp/maos-privacy-recorder-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 8.759 s |
| Command cap | Changed over-cap refusal to success | `complete_offline_capture_and_promotion_flow`: over-cap dry-run unexpectedly succeeded | `cp /tmp/maos-cli-36-1-clean.rs xtask/src/vendor_capture_cli.rs`, then `cmp` passed | 15.252 s |
| Request ID | Returned the raw request ID without checking it | `secret_and_identifiers_do_not_survive_scrubbing`: `customer-123` was emitted instead of `redacted` | `cp /tmp/maos-header-policy-clean.rs xtask/src/vendor_capture.rs`, then `cmp` passed | 4.168 s |

After restoring the mutations, `cargo test --locked --offline -p xtask --test vendor_capture_36_1` passed 8 tests. Independent review is deferred to the orchestrator.

## Remaining work

- Slice 1 remains incomplete: finish verifier integration and comprehensive privacy review. The recorder retains original response bytes, binds their digest, inserts raw selected subtrees into transport request bytes and rejects duplicate JSON fields; unknown account identifier shapes remain a privacy risk.
- Recheck provider-enforced input limits and all applicable charge semantics; the opt-in commands, checked-in price verification, dry-run, anchored checking and separate promotion now have offline coverage.
- Extend continuation and refusal coverage for every vendor, and perform the independent privacy review deferred to the orchestrator.
- Validate schema and synthetic-fixture handling against all required provenance cases.
- Add remaining offline integration and CLI tests and record each required planted-red proof and restoration.
- Document the operator workflow, measure the kernel again, run the story verification and required focused checks, and complete self-review before requesting the orchestrator's independent code and privacy reviews.
