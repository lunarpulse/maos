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
review_loop_iteration: 1
followup_review_recommended: false
context: []
warnings: []
deferred: []
---

## Auto Run Result

Status: built

Round three closed the blockers named by both independent reviews (approved-argument gate, header allow-list and encoded comparison, decoding exhaustion, typed variant schemas accepting the checked-in synthetic fixtures and Epic 33/34 evidence, sanitized refusal paths, verifier accounting, test independence). Operator scope reduction 2026-12-19: stories 36.4-36.7 are cancelled; acceptance criteria that exist only for live captures are unverified and out of scope by operator decision, and vendor interoperability is UNVERIFIED (neither failed nor verified). Optional hardening is recorded as residual limitations in the runbook. Self-review performed; independent review deferred to the orchestrator.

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
| D17 | Operator ruling 2026-12-19: apply the full privacy gate to every approved tool argument before plan digest and dispatch and again before sealing and promotion. |
| D18 | Operator ruling 2026-12-19: allow-list safe response header names, compare all other complete values and their encodings across retained data, and fail closed on decoding exhaustion. |
| D19 | Operator ruling 2026-12-19: use typed, variant-discriminated vendor schemas derived from checked-in evidence and synthetic fixtures, including Kimi nullable reasoning prose under the operator-approved-prompt assumption. |
| D20 | Operator ruling 2026-12-19: schema refusals name direction and a sanitized known parent path; verifier accounting must match wire output bounds and usage. |
| D21 | Operator ruling 2026-12-19: use independent planted-red controls, actual stderr and real success-fake header values; correct the evidence table. |

Review dispositions: D6 isolates vendor, credential and continuation; D7 binds separate spend authorization to the complete priced plan; D8 applies nested vendor/direction allowlists, path-specific artifacts and digest-bound approved tool arguments; D9 rejects secrets, known header identifiers and encoded/split fragments across bodies and metadata; D10 requires a clean tracked external approval bound to the candidate and a separately trusted commit. D11 validates endpoints, request IDs and requested/echoed model provenance; D12 rechecks price dates before reservation and dispatch; D13 reserves bounded capacity including approved arguments; D14 uses pinned no-symlink directories and exclusive mode-0600 output; D15 rejects outer duplicate keys; D16 uses offline fakes, sink checks, independent anchor mutation and linked distinct multi-leg responses.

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
| D11 independent anchor | Removed external final-anchor equality | `anchored_chain_rejects_tampering_and_reordering`: accepted a re-sealed parsed-and-raw mutation | `cp /tmp/maos-d11-clean.rs xtask/src/vendor_capture.rs`, then `cmp` passed | 6.919 s |
| D12 expiry rollover | Removed price recheck immediately before dispatch | `recorder_refuses_unconfirmed_calls_and_runs_all_vendor_shapes`: dispatched once after expiry | `cp /tmp/maos-d12-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 7.166 s |
| D13 cumulative size | Removed capacity check before dispatch | `recorder_refuses_unconfirmed_calls_and_runs_all_vendor_shapes`: accepted oversized input | `cp /tmp/maos-d13-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 9.778 s |
| D10 external approval anchor | Removed equality with the independently supplied reviewed commit | `promotion_requires_independent_unchanged_review`: accepted a different approval commit | `cp /tmp/maos-d10-clean.rs xtask/src/vendor_capture.rs`, then `cmp` passed | 9.918 s |
| D16 missing replay fragment | Replaced selected fragment with `null` | `recorder_refuses_unconfirmed_calls_and_runs_all_vendor_shapes`: expected signed fragment missing | `cp /tmp/maos-d16-clean.rs xtask/src/vendor_capture_wire.rs`, then `cmp` passed | 6.041 s |
| D8 approved arguments | Removed comparison with operator-approved tool arguments | `four_vendor_tool_turns_replay_original_wire_fragments`: accepted unapproved tool input | `cp /tmp/maos-d8-approved-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 9.294 s |
| D16 tool-result linkage | Changed a continuation's call ID before sending | `four_vendor_tool_turns_replay_original_wire_fragments`: fake saw `wrong` rather than `call-1` | `cp /tmp/maos-d16-link-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 6.973 s |
| D14 symlink parent | Removed no-follow from pinned directory traversal | `complete_offline_capture_and_promotion_flow`: promoted through a symlinked parent | `cp /tmp/maos-d14-symlink-clean.rs xtask/src/vendor_capture_cli.rs`, then `cmp` passed | 6.848 s |
| D9 source metadata | Excluded original version and request ID from sensitive-header comparison | `private_response_material_never_becomes_a_candidate`: accepted account ID embedded in request ID | `cp /tmp/maos-d9-metadata-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 6.229 s |
| D13 approval size | Omitted approved-input bytes from the pre-dispatch capacity reservation | `recorder_refuses_unconfirmed_calls_and_runs_all_vendor_shapes`: dispatched before detecting insufficient capacity | `cp /tmp/maos-d13-approved-size-clean.rs xtask/src/vendor_capture_record.rs`, then `cmp` passed | 8.210 s |
| D11 echoed model | Removed the echoed-model/body comparison | `anchored_chain_rejects_tampering_and_reordering`: accepted independently resealed false echoed model | `cp /tmp/maos-d11-model-clean.rs xtask/src/vendor_capture.rs`, then `cmp` passed | 7.611 s |

After restoring the review-fix mutations, `cargo test --locked --offline -p xtask --test vendor_capture_36_1` passed 9 tests, formatting passed, and the kernel gate passed at 29,349 lines. The new schemas deliberately accept only a conservative supported subset; a valid but unclassified vendor field is refused rather than captured. The orchestrator will conduct independent re-review and whole-suite checks before acceptance.


### Round-three planted reds (this revision; each restored from a `cp` backup and verified with `cmp`, tree clean afterwards)
| Numeric exemption ignores identity-bearing header names (identity detection disabled) | `numeric_header_exemption_is_by_known_name` | `x-ratelimit-account-id: 48291` accepted |

| Mutation | Test | Failing assertion |
|---|---|---|
| Artifact alphabet check dropped | `artifact_policy_refuses_under_schema_legal_parents` | schema-legal reasoning artifact with spaces accepted |
| Artifact non-empty check dropped | same | empty `encrypted_content` accepted |
| Artifact length bound dropped | same | 9000-byte artifact accepted |
| Kimi reasoning unbroken-blob check dropped | same | 200-byte blob accepted |
| Kimi reasoning prose reverted to alphabet-only | `documented_vendor_shapes_are_accepted` | kimi documented shape refused |
| Gemini `toolUsePromptTokenCount` removed | same | gemini documented shape refused |
| Kimi `max_completion_tokens` removed | same | kimi documented shape refused |
| OpenAI `parallel_tool_calls` removed | same | openai documented shape refused |
| Anthropic `adaptive` type value removed | same | anthropic documented shape refused |
| Numeric fields accept any value | `schemas_check_types_variants_and_name_only_known_parents` | string `input_tokens` accepted |
| `arguments` allowed on OpenAI message items | same | message `arguments` accepted |
| Tool-schema `default`/`examples`/`const` accepted | same | `default` subtree accepted |
| Safe-header allow-list disabled | `unlisted_header_values_are_compared_in_full_against_every_retained_field` | allow-listed echo refused |
| Headers selected by identity name only | same | `x-edge-node` leak accepted |
| Needles compared unencoded only | same; `private_response_material_never_becomes_a_candidate` | aligned base64/hex artifact accepted |
| Percent decoding removed | `private_response_material_never_becomes_a_candidate` | percent-encoded key/sk accepted |
| Denylist not applied to decoded forms | same; `approved_arguments_face_the_full_privacy_gate` | base64/hex sk key accepted |
| Decoding rounds 4 to 64 | `decoding_that_does_not_settle_refuses` | 8-level encoding accepted |
| Pre-dispatch approval check removed | `approved_arguments_face_the_full_privacy_gate` | second leg refused with the retained-field message instead |
| Verifier body gate removed | same | resealed encoded-key body verified |
| Verifier approval gate removed | same | resealed encoded approval verified |
| Plan-time approval gate removed | same | `account_id`/cookie approvals accepted |
| Approvals omitted from retained fields | same | refusal came from the final gate, message differed |
| File creation mode 0600 to 0666 (umask 0 child) | `private_outputs_depend_on_creation_mode_alone` | mode 0666 observed |
| Fixture-level duplicate check removed | `duplicate_keys_are_refused_at_the_fixture_and_at_the_recorder` | identical-duplicate fixture accepted |
| Process stderr suppressed | `complete_offline_capture_and_promotion_flow` | stderr empty, expected the library refusal |
| Verifier ignores response header values | `anchored_chain_rejects_tampering_and_reordering` | smuggled `content-type` value verified |
| Nested JSON text not checked for private fields before flattening | `nested_json_and_password_like_approvals_are_refused` | approved `{"note":"{\"account_id\":...}"}` accepted |
| Numeric header exemption by length for every header | `numeric_header_exemption_is_by_known_name` | `x-principal: 48291` accepted |
| Approval path check removed | `sensitive_approval_paths_never_reach_a_golden` | golden written under `approvals/org-12345678/` |
| Password/passwd/token field names unclassified | `nested_json_and_password_like_approvals_are_refused` | `password` approval accepted |
| Labelled `Account ID:`-style pattern removed | `labelled_account_numbers_in_text_refuse_the_candidate` | labelled account number accepted |

Not independent, so not claimed (the shared duplicate-parser mutation fails the same fixture assertion as the fixture-level check, so it is counted as overlapping evidence and its row was removed): removing only the recorder-level duplicate call (the final verification still refuses) and the sealed-view gate (every per-leg retained check already covers it for fields other than response headers).

## Self-review and verification

The privacy pass traced planted keys, bearer values, account and organization IDs, URL queries and request IDs through the fake transport and candidate/error paths. Long base64-shaped unknown strings and duplicate JSON fields are refused; signed request and response bytes are preserved. Price reservations, endpoint restrictions, synthetic classification and independent approval were inspected. The sanitizer is pattern-based, not proof that every opaque encoding, arbitrary account identifier or signed object is private; human review remains mandatory. Independent code and privacy review is deferred to the orchestrator.

- Focused offline target: 18 passed, 0 failed (round three); library filter `vendor_capture` selects 0 tests because the crate has no unit tests for these modules; no live vendor call or credential was used.
- The earlier table originally listed 32 controls; four disputed non-independent rows have been removed. The remaining historical rows have not been re-planted for this revision.
- `cargo fmt --all --check`: passed.
- `cargo run --locked --offline -p xtask -- check-kernel-baseline`: passed, 89 files and 29,349 physical kernel lines; pre-change and post-change counts both 29,349.
- Whole `xtask` and `maos-bin` suites and the eight-name baseline comparison were not run here; they remain for the orchestrator's join. The above focused result is not a whole-suite claim.
- No live vendor observation, reviewed capture, paid run, push, or CI matrix claim is made.

## Review Triage Log

Self-review and review repairs cover noncanonical replay bytes, nested schemas and approved dynamic inputs, duplicate JSON fields, cross-field privacy and source metadata, bounded pre-dispatch costs and output sizes, pinned private paths, provenance and externally anchored approval. Independent code and privacy re-review remains with the orchestrator. No live transport was exercised.
