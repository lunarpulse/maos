---
id: 6
type: story
title: "Replay says which rows were verified"
parent: epic-36-evidence-core
covers: [E36-REQ-44, E36-REQ-45, E36-REQ-46, E36-REQ-81, E36-REQ-82, E36-REQ-129, E36-REQ-130, E36-REQ-131, E36-REQ-132, E36-REQ-203]
invariants: [INV-4, INV-5, INV-6, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md]
after: [3]
refined: true
hitl: false
risk: medium
---

# Replay says which rows were verified

## Description

Makes `maosctl audit replay` say which rows were verified. On a current-format evidence bundle it checks the bundle signature and the covering head first, then each entry against its row and the head, and replays an entry only after that entry verified. A failed entry stops replay with a typed code, tail entries are labelled and refused without the accept flag, a legacy schema v1 bundle is refused without the legacy flag, and a current-format bundle whose evidence is missing is rejected before any entry even with the tail flag.

## Requirements

- **E36-REQ-44 — Check before replay:** WHEN the operator replays a bundle, `maosctl audit replay` shall verify the bundle signature and each entry against its covering checkpoint before replaying that entry.
- **E36-REQ-45 — Stop on failure:** IF an entry fails its signature or checkpoint check, THEN `maosctl audit replay` shall stop before that entry with a typed code and a non-zero exit.
- **E36-REQ-46 — Tail entries:** IF an entry lies beyond a validated head, THEN `maosctl audit replay` shall mark it `unverified_tail` and refuse with exit 4.
- **E36-REQ-81 — Missing evidence is not a tail:** IF a current-format bundle lacks evidence for an entry inside its tree size, THEN `maosctl audit replay` shall reject it before replaying any entry.
- **E36-REQ-82 — Legacy bundles:** WHEN `maosctl audit replay` reads a schema v1 bundle with no checkpoint marker, it shall refuse every entry as legacy with exit 3.
- **E36-REQ-129 — Erased rows:** WHEN an entry's payload was erased or replaced, `maosctl audit replay` shall mark it `payload_unverifiable`.
- **E36-REQ-130 — Strict run:** IF the entries are not a strictly increasing run, THEN `maosctl audit replay` shall reject the bundle before replaying any entry.
- **E36-REQ-131 — Tail accepted:** WHERE the operator passes the accept flag, `maosctl audit replay` shall replay `unverified_tail` entries and exit 6.
- **E36-REQ-132 — Legacy accepted:** WHERE the operator passes the legacy flag, `maosctl audit replay` shall replay legacy entries and exit 5.
- **E36-REQ-203 — Held at backfill in replay:** WHEN `maosctl audit replay` reads a `held_at_backfill` row, it shall bind the entry's payload to the bytes held at backfill and label it so.

## Acceptance from the design

- **Input kinds.** A file with `schema_version` `maos.audit-bundle.v1` and no `evidence.json` is a legacy bundle: every entry is refused as legacy with exit 3; with `--accept-legacy` its entries replay and the command exits 5 (E36-REQ-82, -132). A directory or tar whose entry point is `evidence.json` with a valid `evidence.json.sig` is an evidence bundle (E36-REQ-44).
- **Head first.** For an evidence bundle replay checks the index signature, the inventory digests, the note's grammar, origin and signature policy, and the head root recomputed from the shipped rows, before it reads an entry. The check shares the tree crate with the Host and is not the audit: the standalone verifier remains the audit.
- **Entry binding.** An entry matches a row by `frame_id`. It must equal the row's `timestamp_ns`, `spirit_pid`, `boot_nonce` and, on an `original` or `held_at_backfill` row (where the recomputed commitment vouches for it), `intent`; `from_spirit_id`, `to_spirit_id`, `correlation_id` and `origin` are not bound. The payload is bound on an `original` row; on a `held_at_backfill` row it is bound to the bytes held at backfill and the output says so, adding that these bytes may be a pre-upgrade redaction and not the original (E36-REQ-44, -203).
- **Erased and replaced rows.** `timestamp_ns`, `spirit_pid` and `boot_nonce` are still compared; the entry's intent and payload are both unverifiable and the entry is marked `payload_unverifiable`, naming the intent with the payload (E36-REQ-129).
- **Stop on failure.** An entry that fails its signature or checkpoint check stops replay before that entry with a typed code (`evidence_signature_failed`, `evidence_root_mismatch`, `evidence_entry_mismatch`) and exit 1; entries before it were replayed only after they verified (E36-REQ-45).
- **Missing evidence is not a tail.** A current-format bundle that lacks, at or below the head, a row for an entry, the checkpoint, the rows or the index or its signature is rejected before any entry is replayed, with `evidence_row_missing`, `evidence_checkpoint_missing` or `evidence_index_unreadable`, exit 1, and no flag overrides it, `--accept-tail` included (E36-REQ-81).
- **Strict run.** The entries must form a strictly increasing run of row indices; a repeated entry is `evidence_entry_duplicate`; omitted entries inside the span are reported; the bundle is rejected before any entry is replayed when the run is not strictly increasing (E36-REQ-130).
- **Tail.** An entry whose row index is at or beyond the head size, under a valid head, is `unverified_tail`; replay refuses with exit 4 and, with `--accept-tail`, replays them and exits 6 (E36-REQ-46, -131).
- **Exit table.** 0 all entries verified and replayed; 1 a typed failure; 2 cannot read or run; 3 legacy refused; 4 tail refused; 5 legacy accepted; 6 tail accepted. Replay's exit 3 means legacy refused and differs from the verifier's exit 3 (a pass on the backfill attestation); the help text says so.
- **Keys.** An evidence bundle's signatures are checked under a pinned trust file given with `--trust`, the way `verify-bundle` takes one; with no key replay refuses, naming that signatures were not checked (the OD-5 rule applied to replay).

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-5` (fail closed), `INV-6` (no gaps in implementation), `INV-10` (compatibility)
- Must not change: The trace-shape document of ADR-028: for entries that verify, the replayed trace shape stays byte-identical to what the command printed before this story; labels go beside it, not into it.
- Must not change: Trajectory bundles (`maos.trajectory.v1`): outside this requirement set; they replay as before.
- Must not change: The standalone verifier and the fixture: replay reads the bundle and edits neither.
- Must not change: The kernel: `maos-kernel-core` gains no tokei line (zero forecast).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E36-REQ-44 | Replay a clean evidence bundle exported by story 36.3 with its trust file | The index signature and head are checked first; each entry verifies against its row and the head before its replay; exit 0; the trace shape equals the earlier shape for the same entries | Hermetic test over a real export. Planted red: replay an entry before its check: the order assertion on a failing entry fails |
| E36-REQ-45 | Flip one byte of a row's payload; change an entry's `spirit_pid`; flip the index signature | Replay stops before that entry with `evidence_root_mismatch`, `evidence_entry_mismatch` and `evidence_signature_failed` respectively, exit 1; earlier entries had been replayed | One test per failure. Planted red: continue past a failed entry: later entries replay and the test fails |
| E36-REQ-46, E36-REQ-131 | Append rows after the head, add entries for them, replay without and with `--accept-tail` | Without the flag: the tail entries are `unverified_tail`, nothing past the head replays, exit 4; with it: they replay and the exit is 6 | Test. Planted red: map the tail to exit 0: the exit assertion fails |
| E36-REQ-81 | Remove `checkpoint.note`, then `rows.jsonl`, then `evidence.json.sig`; also remove a row below the head; each time with `--accept-tail` | Rejected before any entry with `evidence_checkpoint_missing`, `evidence_row_missing`, `evidence_index_unreadable`, exit 1; the tail flag changes nothing | Four runs. Planted red: let `--accept-tail` skip the missing-row rule: the test fails |
| E36-REQ-82, E36-REQ-132 | Replay a schema v1 audit bundle with no `evidence.json`; add `--accept-legacy` | Every entry refused as legacy, exit 3; with the flag the entries replay and the exit is 5; a trajectory bundle replays unchanged | Test over the existing v1 bundle fixtures. Planted red: treat a legacy bundle as current: the exit is 0 and the test fails |
| E36-REQ-129 | Scrub a row, export, replay an entry for it; replay an entry for a row that was `replaced` | `payload_unverifiable` naming intent and payload; time, pid and boot are still compared and a mismatch there is `evidence_entry_mismatch` | Test. Planted red: compare the payload of an erased row: the test fails |
| E36-REQ-130 | Entries out of order; a repeated entry; one with a gap in the span | Rejected before any entry with `evidence_entry_duplicate` for the repeat; the omission is reported; no entry replayed | Test. Planted red: sort the entries instead of rejecting: the test fails |
| E36-REQ-203 | Replay an entry for a row below `leaf_count_at_backfill` | The output labels the payload as held at backfill and says it may be a pre-upgrade redaction; the payload is bound to those bytes | Test over an activation on existing rows. Planted red: drop the label: the output assertion fails |
| No key | Replay an evidence bundle with no `--trust` | Exit 2 naming that signatures were not checked; no entry replays | Test. Planted red: pass with no key: the test fails |
| Exit table and help | `maosctl audit replay --help` | Lists exits 0 to 6 and says replay's exit 3 is not the verifier's exit 3 | Text test. Planted red: remove the sentence: the test fails |

Verify: Replay a clean evidence bundle and see each entry verified before it replays; flip a payload byte and see replay stop with `evidence_root_mismatch` before that entry; replay a bundle with tail entries and see exit 4, then 6 with the flag; replay a v1 bundle and see exit 3, then 5 with its flag; remove `checkpoint.note` and see the bundle rejected before any entry even with `--accept-tail`.

## Code grounding

Opened in `/mnt/build/wt/36.2A` (HEAD `b6a9613a`, stories 36.1, 36.2-A and 36.2-C merged; uncommitted edits in `maos-tlog` and `log_connection.rs` were present when read, so lines in those files may move); lines are those of that tree on 2026-12-25. Where this story adds code the list names the file to create.

- `crates/maos-cli/src/cli.rs:845-857` `AuditQuery::Replay { bundle, output }` (gains `--accept-tail`, `--accept-legacy`, `--trust`), `crates/maos-cli/src/subcommands.rs:3418` the dispatch and `:5588-5700` `audit_replay`, which today reads one JSON file, takes `entries`, canonicalises the bundle minus `signature_block` and exits 0, 1 or 2; the input-kind split and the verification stage go here as new functions in a new module (shared-file rule).
- `crates/maos-audit/src/replay/runner.rs:7` `ReplayError`, `:14` `TraceFrame`, `:25` `TraceShape`, `:62` `replay`, `:99` `replay_to_canonical_bytes`: the replay that must keep its output bytes.
- `crates/maos-audit/src/lib.rs:102-130` `AuditEntry` (`frame_id`, `timestamp_ns`, `spirit_pid`, `boot_nonce`, `kind` as a dotted string, `intent`, `payload`, optional `capability_token`): the entry fields the binding compares; there is no `origin` field.
- `crates/maos-audit/src/sealed_export.rs:95` `AuditBundle`, `:257` and `:282` the schema ids `maos.audit-bundle.v1` and `maos.trajectory.v1`: how the input kinds are told apart.
- `crates/maos-tlog/src/leaf.rs` (leaf, commitment), `tree.rs`, `proof.rs`, `note.rs`: the pure part (no feature) the replay verification links; `crates/maos-cli/Cargo.toml:66` `tar` (already a dependency) for the tar form; `crates/maos-audit/src/note.rs:144` `verify_head` and `trust_file.rs` for the head and the keys.
- `crates/maos-cli/src/subcommands.rs` `verify-bundle` and `verify-segments` (story 36.2-C): the `--trust` handling and the no-key exit to copy.
- `BREAKING.md`, `docs/maos.dev/run-maos.md`, `docs/adr/ADR-028-replay-determinism-trace-shape.md`: the exit change for legacy bundles is a documented behaviour change; the only in-tree callers of `audit replay` are `subcommands.rs` and the comment in `sealed_export.rs` (grep of the tree).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/epic-36-evidence-core.md, sections Requirements, Constraints, Operator decisions
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-7--verification-on-replay-ad-32 (C-7, AD-32)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#story-acceptance (per-story acceptance table)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (replay)
- prd — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md#chunky-story-slice-map (story map and requirement ownership)

## Notes

- Name in the PRD and the design: story 36.6.
- Decision (architect, 2026-12-25, contract v1.6.0 `replay`, proposed by Sofia and confirmed: `--trust`, labels on stderr, trace shape unchanged so ADR-028 needs no amendment, a dated `BREAKING.md` entry with a `**Migration:**` line): today `maosctl audit replay` replays a v1 bundle and exits 0; E36-REQ-82 and -132 make that exit 3 without `--accept-legacy`. This is a behaviour change to an existing command, with no other caller in the tree. It stands as the operator's requirement; the story records it in `BREAKING.md` and the run guide.
- Decision (architect, 2026-12-25, contract v1.6.0 `replay`, proposed by Sofia and confirmed: `--trust`, labels on stderr, trace shape unchanged so ADR-028 needs no amendment, a dated `BREAKING.md` entry with a `**Migration:**` line): the contract names the flags `--accept-legacy` and the tail flag and the exit table, but no trust input for replay and no place for the per-entry labels (`unverified_tail`, held at backfill, `payload_unverifiable`), and ADR-028 promises byte-identical trace shapes. Proposed: `--trust` as in `verify-bundle`; the labels and the typed codes are printed on stderr, one line per entry with its row index, and the trace shape on stdout or `--output` is unchanged. If the architect wants the labels inside the trace shape, ADR-028 needs an amendment first.
- The contract lists `audit-bundle.v1.json` as an optional member of the evidence bundle, and replay's entries come from it. A current-format bundle without it has no entries: replay exits 2 saying there is nothing to replay, which is neither a tail nor a pass.
- An entry whose id lies in an expired range has no row in `rows.jsonl`, only a range record. It cannot verify and is `evidence_row_missing`. `[INFERENCE]` from `replay.missing_evidence`; the contract does not name expired ranges.
- Replay uses Host code (`maos-tlog`) to verify; that is allowed because replay is not the audit (contract `replay.code_sharing`). The statement in the help text and the README is that only the standalone verifier is independent.
