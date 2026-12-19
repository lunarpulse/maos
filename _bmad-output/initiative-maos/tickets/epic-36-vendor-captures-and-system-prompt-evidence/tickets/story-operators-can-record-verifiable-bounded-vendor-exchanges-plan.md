---
title: 'Operators can record verifiable bounded vendor exchanges'
type: feature
ticket: '1'
created: '2026-12-19'
status: built
baseline_revision: '0bbd7086d86a3c00cfcaff795eae44f1883445e4'
route: full
route_source: auto
risk: high
review: thorough
review_source: pinned
lenses_ran: [self]
review_loop_iteration: 0
followup_review_recommended: false
context: []
warnings: []
deferred: []
---

## Auto Run Result

Status: built

Implemented opt-in capture, anchored verification, independent promotion, raw-byte replay, spend reservations, privacy filtering and operator instructions. Independent review deferred to the orchestrator; self-review performed. Whole `xtask` and `maos-bin` suites remain for the orchestrator's join; only the focused checks below have been run.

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
| Opaque response | Disabled refusal for unknown opaque response strings | `private_response_material_never_becomes_a_candidate`: private case `[6]` was accepted | `cp /tmp/maos-opaque-guard-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 3.624 s |
| Four vendor replay | Reserialized a previous response fragment before sending | `four_vendor_tool_turns_replay_original_wire_fragments`: original escape bytes disappeared | `cp /tmp/maos-four-replay-clean.rs xtask/src/vendor_capture_wire.rs`, then `cmp` passed | 5.547 s |

After restoring the mutations, `cargo test --locked --offline -p xtask --test vendor_capture_36_1` passed 9 tests. Independent review deferred to the orchestrator; self-review performed.

## Self-review and verification

The privacy pass traced planted keys, bearer values, account and organization IDs, URL queries and request IDs through the fake transport and candidate/error paths. Long base64-shaped unknown strings and duplicate JSON fields are refused; signed request and response bytes are preserved. Price reservations, endpoint restrictions, synthetic classification and independent approval were inspected. The sanitizer is pattern-based, not proof that every opaque encoding, arbitrary account identifier or signed object is private; human review remains mandatory. Independent code and privacy review is deferred to the orchestrator.

- Focused offline target: 9 passed, 0 failed; no live vendor call or credential was used.
- Planted-red controls: 11; each production mutation failed its control, was restored and checked with `cmp`.
- `cargo fmt --all --check`: passed.
- `cargo run --locked --offline -p xtask -- check-kernel-baseline`: passed, 89 files and 29,349 physical kernel lines; pre-change and post-change counts both 29,349.
- Whole `xtask` and `maos-bin` suites and the eight-name baseline comparison were not run here; they remain for the orchestrator's join. The above focused result is not a whole-suite claim.
- No live vendor observation, reviewed capture, paid run, push, or CI matrix claim is made.

## Review Triage Log

Self-review patches: protected noncanonical replay bytes, rejected duplicate JSON fields and long base64-shaped unknown content, bounded profile reads, constrained billable request options, and tightened request-ID and review chronology handling. Independent code and privacy review remains with the orchestrator. No live transport was exercised.
