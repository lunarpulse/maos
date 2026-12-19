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
lenses_ran: [self]
review_loop_iteration: 0
followup_review_recommended: false
context: []
warnings: []
deferred: []
---

## Auto Run Result

Status: in-progress

Independent code and privacy reviewers rejected the prior implementation. Review repairs are in progress; whole `xtask` and `maos-bin` suites remain for the orchestrator's join.

## Operator rulings — 2026-12-19

| Decision | Ruling |
|---|---|
| D6 | One vendor and one credential per run; no cross-vendor continuation. |
| D7 | A separately supplied live-spend authorization must match the dry-run digest of the complete ordered priced plan and cap. |
| D8 | Vendor-specific body allowlists, operator-approved inputs bound to the plan digest and path-specific bounded artifacts; unclassified content fails closed. |
| D9 | Compare sensitive header values and key fragments/encodings against every retained field; refuse rather than alter artifacts. |
| D10 | Promotion requires a separately retained, tracked clean committed approval record bound to the candidate, with a distinct named approver and review date. The tool cannot authenticate that person. |
| D11 | Verify exact endpoint/vendor agreement, safe request IDs and requested model/body agreement. Hostnames match the checked-in provider origin checks in `crates/maos-providers/src/openai.rs`, `anthropic.rs`, and `gemini_tool_turn.rs`. |
| D12 | Recheck price validity before each reservation and send. |
| D13 | Enforce the verifier's 8 MiB ceiling while constructing and writing candidates and goldens. |
| D14 | Exclusive private files mode 0600 in a trusted 0700 directory, no symlinked parent, and remove incomplete files on failure. |
| D15 | Reject duplicate keys throughout the whole fixture before parsing. |
| D16 | Offline fake transports must exercise authorization, cross-sink privacy, file modes, tool-result linkage and a resealed raw-and-parsed external-anchor mutation. |

Independent code and privacy reviews rejected the prior build; fixes and new planted-red evidence are required before this plan can return to `built`.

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
| D6 vendor isolation | Removed the pre-dispatch vendor equality guard | `recorder_refuses_unconfirmed_calls_and_runs_all_vendor_shapes`: fake dispatches 8 instead of 0 | `cp /tmp/maos-d6-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 12.778 s |
| D7 live authorization | Removed the live-spend digest check | `complete_offline_capture_and_promotion_flow`: fake dispatches 2 instead of 0 | `cp /tmp/maos-d7-clean.rs xtask/src/vendor_capture_cli.rs`, then `cmp` passed | 7.699 s |
| D14 private file mode | Changed exclusive output mode from 0600 to 0644 | `complete_offline_capture_and_promotion_flow`: observed mode 0644 rather than 0600 | `cp /tmp/maos-d14-clean.rs xtask/src/vendor_capture_cli.rs`, then `cmp` passed | 7.164 s |
| D15 outer duplicate fields | Removed outer JSON duplicate-key validation | `complete_offline_capture_and_promotion_flow`: duplicate fixture returned `unreviewed` | `cp /tmp/maos-d15-clean.rs xtask/src/vendor_capture_cli.rs`, then `cmp` passed | 4.485 s |
| D9 cross-field privacy | Removed cross-field known-header and key-prefix check | `private_response_material_never_becomes_a_candidate`: accepted cases `[1, 2, 3, 4, 100, 101]`; `complete_offline_capture_and_promotion_flow`: leak was accepted | `cp /tmp/maos-d9-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 6.07 s combined |
| D11 independent anchor | Removed external final-anchor equality | `anchored_chain_rejects_tampering_and_reordering`: accepted a re-sealed parsed-and-raw mutation | `cp /tmp/maos-d11-clean.rs xtask/src/vendor_capture.rs`, then `cmp` passed | 6.919 s |
| D12 expiry rollover | Removed price recheck immediately before dispatch | `recorder_refuses_unconfirmed_calls_and_runs_all_vendor_shapes`: dispatched once after expiry | `cp /tmp/maos-d12-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 7.166 s |
| D13 cumulative size | Removed capacity check before dispatch | `recorder_refuses_unconfirmed_calls_and_runs_all_vendor_shapes`: accepted oversized input | `cp /tmp/maos-d13-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 9.778 s |
| D15 compact fixture | Removed whole-fixture duplicate validation on compact output | `complete_offline_capture_and_promotion_flow`: duplicate fixture returned `unreviewed` | `cp /tmp/maos-d15b-clean.rs xtask/src/vendor_capture_cli.rs`, then `cmp` passed | 3.837 s |
| D10 external approval anchor | Removed equality with the independently supplied reviewed commit | `promotion_requires_independent_unchanged_review`: accepted a different approval commit | `cp /tmp/maos-d10-clean.rs xtask/src/vendor_capture.rs`, then `cmp` passed | 9.918 s |
| D16 missing replay fragment | Replaced selected fragment with `null` | `recorder_refuses_unconfirmed_calls_and_runs_all_vendor_shapes`: expected signed fragment missing | `cp /tmp/maos-d16-clean.rs xtask/src/vendor_capture_wire.rs`, then `cmp` passed | 6.041 s |
| D8 artifact path | Accepted artifact-named strings at any path | `private_response_material_never_becomes_a_candidate`: accepted spoofed cases `[9, 10, 11, 12]` | `cp /tmp/maos-d8-artifact-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 8.757 s |
| D8 artifact type | Allowed an object where an artifact string was required | `private_response_material_never_becomes_a_candidate`: accepted spoofed case `[10]` | `cp /tmp/maos-d8-type-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 3.912 s |
| D8 approved arguments | Removed comparison with operator-approved tool arguments | `four_vendor_tool_turns_replay_original_wire_fragments`: accepted unapproved tool input | `cp /tmp/maos-d8-approved-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 9.294 s |

After restoring the review-fix mutations, `cargo test --locked --offline -p xtask --test vendor_capture_36_1` passed 9 tests, formatting passed, and the kernel gate passed at 29,349 lines. Both independent reviews rejected the previous build; re-review is required. D8 remains incomplete: path-specific artifact checks and operator-approved tool-argument binding are present, but full per-vendor nested request/response field allowlists are not implemented. Do not authorize live use or accept a promoted capture until those are complete and reviewed.

## Self-review and verification

The privacy pass traced planted keys, bearer values, account and organization IDs, URL queries and request IDs through the fake transport and candidate/error paths. Long base64-shaped unknown strings and duplicate JSON fields are refused; signed request and response bytes are preserved. Price reservations, endpoint restrictions, synthetic classification and independent approval were inspected. The sanitizer is pattern-based, not proof that every opaque encoding, arbitrary account identifier or signed object is private; human review remains mandatory. Independent code and privacy review is deferred to the orchestrator.

- Focused offline target: 9 passed, 0 failed; no live vendor call or credential was used.
- Planted-red controls: 25 so far; each production mutation failed its control, was restored and checked with `cmp`. Further review fixes require additional evidence.
- `cargo fmt --all --check`: passed.
- `cargo run --locked --offline -p xtask -- check-kernel-baseline`: passed, 89 files and 29,349 physical kernel lines; pre-change and post-change counts both 29,349.
- Whole `xtask` and `maos-bin` suites and the eight-name baseline comparison were not run here; they remain for the orchestrator's join. The above focused result is not a whole-suite claim.
- No live vendor observation, reviewed capture, paid run, push, or CI matrix claim is made.

## Review Triage Log

Self-review patches: protected noncanonical replay bytes, rejected duplicate JSON fields and long base64-shaped unknown content, bounded profile reads, constrained billable request options, and tightened request-ID and review chronology handling. Independent code and privacy review remains with the orchestrator. No live transport was exercised.
