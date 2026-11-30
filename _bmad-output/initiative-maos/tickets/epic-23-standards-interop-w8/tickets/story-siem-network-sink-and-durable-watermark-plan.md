---
title: 'SIEM network sink and durable watermark'
type: feature
ticket: 4
created: '2026-11-30'
status: draft
baseline_revision: 'be4a6ac6bd8ce42cd46c5fb836058ae1dad9ffcb'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: []
---

# SIEM network sink and durable watermark

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Problem:** A post-validation batch can disclose pre-forget data after completion. Gap dedupe retains unbounded raw transition JSON. The network sink also lacks current closing evidence.

**Approach:** Fence forget completion with nonblocking handoff; bound and digest dedupe state; prove the scoped original criteria and remaining release gates on the final revision.

## Boundaries & Constraints

**Always:** RFC 5425 TLS, operator-only CA roots, vetted addresses, TLS-only `externalId`; preserve original AC1–AC9 and later rulings. No WAL read mark or lock over network I/O. Tests deterministic and macOS-portable; one negative plant at a time, restore before the next; no retry-to-green. Independent GPT review required; Claude supplementary. Merge only after v1.1.0 tag and other release gates; hosted runs after tag. Record exact SHA, commands, results and limitations.

**Never:** Change legacy file append, process-local watermark or format; claim TLS close proves application receipt or storage; relabel design defects as features. D-23-4-16 accepts crossed-close limitation; D-23-4-17 allows a singleton through 1 MiB, not above, and requires exact backlog.

## I/O & Edge-Case Matrix

| Scenario | State | Expected behavior | Failure |
|---|---|---|---|
| Forget | Completion after projection, before handoff, including live-only scrub | No stale frame or cursor advance; retry reads scrubbed data | Fail closed |
| Already dispatched | Handoff precedes forget completion | No remote retraction claim | Preserve remote-forget limit |
| Gap retry | Journal committed, cursor save or directory sync fails; row sealed | One gap even after restart | Retain key while durability uncertain |
| Retirement | Durable cursor progress or reset | Reclaim unreachable keys without breaking replay | Preserve keys needed on recovery |
| Sink trouble | No peer close, blocked write, oversize row, or missing segment | No false cursor advance; exact retained backlog where available | Typed failure; missing segment is not a gap |

</frozen-after-approval>

## Code Map

- `/home/lunarpulse/dev_ws-e234/crates/maos-siem/src/export.rs` — `drive` validates a materialized `LogView`, then calls `deliver`; the intervening race is open.
- `/home/lunarpulse/dev_ws-e234/crates/maos-audit/src/insertion.rs` and `/home/lunarpulse/dev_ws-e234/crates/maos-audit/src/segment.rs` — live views and sealed generation checks; sealed identity misses live-only scrubs.
- `/home/lunarpulse/dev_ws-e234/crates/maos-bin/src/enterprise_identity.rs` — `append_raw_row` atomically journals the gap and stores raw JSON in unbounded `siem_journaled_gaps`.
- `/home/lunarpulse/dev_ws-e234/crates/maos-siem/src/tls_sink.rs` — bounded TLS transport; keep I/O outside the fence.

## Tasks & Acceptance

**Execution:**
- [ ] `/home/lunarpulse/dev_ws-e234/crates/maos-audit/src/insertion.rs` and the actual forget-completion path — coordinate a completion epoch/fence across live and sealed scrubs; compare the captured epoch atomically with nonblocking handoff relative to forget completion. Do not hold it over TLS or blocking queue operations.
- [ ] `/home/lunarpulse/dev_ws-e234/crates/maos-siem/src/export.rs` and `/home/lunarpulse/dev_ws-e234/crates/maos-siem/src/tls_sink.rs` — connect the fence to real dispatch; discard stale materialization without cursor movement, preserve bounded buffering, and release the view before transport.
- [ ] `/home/lunarpulse/dev_ws-e234/crates/maos-bin/src/enterprise_identity.rs` and cursor integration — replace raw keys with a versioned domain-separated cryptographic digest of the canonical transition; retain atomic journal/key commit. Safely retire keys only after durable progress, handling restart, reset and existing raw keys; do not evict replay-relevant state.
- [ ] `/home/lunarpulse/dev_ws-e234/crates/maos-audit/tests/insertion_reader_23_4.rs`, `/home/lunarpulse/dev_ws-e234/crates/maos-siem/tests/export_core_23_4.rs`, `/home/lunarpulse/dev_ws-e234/crates/maos-siem/tests/tls_sink_23_4.rs`, `/home/lunarpulse/dev_ws-e234/crates/maos-bin/tests/siem_network_23_4.rs` — deterministically exercise both fence orderings, the post-validation race including live-only scrub, and the matrix; cover crash, rename, directory sync, sealed retry, digest privacy, reset and long sequences.
- [ ] `/home/lunarpulse/dev_ws-e234/crates/maos-siem/tests/tls_sink_23_4.rs` — run the literal additive `webpki-roots` plant against the configured-root oracle; provision its pinned dependency without changing production policy, record the failing oracle, remove the plant. The previous extra-anchor surrogate is insufficient.
- [ ] `/home/lunarpulse/dev_ws-bmad-migration/_bmad-output/initiative-maos/` — record final-revision rotation checkpoint, cursor directory-sync, write-backpressure, original scoped AC1–AC9 and audit-key set/unset evidence; record real collector product/version, configuration, framing and close behavior; obtain macOS and final stripped-size evidence against the applicable ceiling.
- [ ] `/home/lunarpulse/dev_ws-bmad-migration/_bmad-output/initiative-maos/` — obtain independent GPT review and resolve findings; after the tag obtain hosted and final release/size evidence before merge. Update operator docs if claims change.

**Acceptance Criteria:**
- Given a batch and a forget completing after validation but before handoff, when dispatch proceeds, then neither sealed nor live-only pre-forget bytes reach the sink, the cursor stays, and retry sends only the scrubbed form. Given handoff wins, when forget completes, then already-handed-off bytes are not claimed retractable.
- Given a committed gap and failed or uncertain cursor persistence, when the row is sealed and retry or restart occurs, then exactly one gap is journaled. Given durable progress and repeated transitions, when cleanup runs, then obsolete keys are bounded without breaking replay, reset or raw-key migration.
- Given inspection of the dedupe store, when a gap is journaled, then its key is a domain-separated digest rather than gap JSON; identical transitions dedupe and distinct transitions remain distinct.
- Given the final revision, when scoped AC1–AC9 and the listed blockers are exercised, then checkpoint, directory-sync recovery and actual write-backpressure witnesses pass. Given literal additive roots, when the oracle runs, then it fails before the plant is removed.
- Given a real collector, when frames are delivered, then evidence records interoperability and close behavior without claiming application receipt. Given current macOS and size evidence, post-tag hosted results and resolved independent GPT review, when release gates are met, then merge may proceed after the tag.

## Implementation Notes

## Plan Change Log

## Review Triage Log

## Verification

From `/home/lunarpulse/dev_ws-e234`:

- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-e234 cargo test -p maos-audit --test insertion_reader_23_4 --locked --offline`
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-e234 cargo test -p maos-siem --features tls-sink --lib --test export_core_23_4 --test tls_sink_23_4 --locked --offline`
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-e234 cargo test -p maos-bin --test siem_network_23_4 --locked --offline` — run with audit key unset and a fresh 0600 key.
- Run impacted forget, daemon governed-read and cursor tests, individual AC plants, collector, macOS, release-size and post-tag hosted gates; capture commands and final SHA. Every cargo invocation uses the same environment prefix and `--locked --offline`. Missing evidence is an open gate, not a pass.

Supersedes the migrated plan, not its frozen evidence: `/home/lunarpulse/dev_ws-bmad-migration/_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark.md` and `/home/lunarpulse/dev_ws-bmad-migration/_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark-evidence/README.md`.
