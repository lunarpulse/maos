---
id: 4
type: story
title: "A Host with witnesses gets cosignatures off the append path, one thread per witness, and a hung, hostile or missing witness never blocks it"
parent: epic-37-anchor-algorithms-and-evidence-tail
covers: [E37-REQ-05]
okrs: [OKR-2]
invariants: [INV-4, INV-5, INV-6, INV-9]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml, crates/maos-iac/src/adapter/transparency_log/checkpoint.rs, crates/maos-iac/src/adapter/transparency_log/export.rs, crates/maos-bin/src/evidence_cycle.rs, crates/maos-bin/src/host_config.rs, crates/maos-bin/src/outbound_io.rs, crates/maos-secrets/src/timed_http.rs, crates/maos-domain/src/outbound_declaration.rs, docs/controls/failure-modes.toml]
after: [3, '35.2', '36.3']
refined: false
hitl: false
risk: high
---

# A Host with witnesses gets cosignatures off the append path, one thread per witness, and a hung, hostile or missing witness never blocks it

## Description

Makes the Host obtain outside cosignatures: one worker thread per configured witness, on its own connection, so that no witness can slow an append, a head or another witness. The Host marks every head not externally witnessed until a verified line is held, an export asks each witness once and says what arrived, and a Host with no witness behaves as in E36.

## Requirements

- **E37-REQ-05a — Class:** The Host shall add the outbound class `witness` on `Inner::TimedHttp` and declare it where 35.3 declared its classes.
- **E37-REQ-05b — Keys:** The Host shall read `audit_witnesses`, the interval, the request timeout and `audit_witness_export_wait_secs` through the Host configuration, and with `audit_witnesses` absent shall start no worker and no client.
- **E37-REQ-05c — Isolation:** The Host shall run one detached thread per witness with its own read connection, so that a worker stuck in DNS or a socket delays no append, head, export or other witness.
- **E37-REQ-05d — Exchange:** The worker shall treat a 200 as success, retry a 409 once with the proof from the size it names, treat a second 409 or a 422 as `conflict`, and map 403, 404, 400, 429, a timeout, a refusal and a redirect to their named states.
- **E37-REQ-05e — Self-verified proof:** The worker shall verify its own consistency proof locally before sending it.
- **E37-REQ-05f — Verified storage:** The Host shall store a cosignature line only after verifying its signature, key, size and root, keep a valid line whose timestamp is skewed and write one `witness.clock_skew` row, and store nothing for a bad signature, an unknown key or a line for another size.
- **E37-REQ-05g — Claim, not pointer:** WHEN a witness answers 409 with a size above the Host's head, the Host shall set `claims_ahead`, print it as the witness's claim and move no pointer.
- **E37-REQ-05h — Behind:** The Host shall set `behind_witness` on local evidence that the witness holds a size above the Host's restored state, and a restore that took the table back and then appended past the witnessed size shall end in `conflict`.
- **E37-REQ-05i — Never claim:** WHILE no verified cosignature line is held for a head, `audit status` and the export summary shall print `not externally witnessed`, and appends and signing shall continue.
- **E37-REQ-05j — Backoff:** IF a witness never answers or answers 409 for ever, THEN the worker shall send at most one request per backoff step, spin nowhere, and write one `witness.unreachable` row and a `witness.recovered` row after recovery.
- **E37-REQ-05k — Boot refusal:** IF a witness key equals the Host's own key or the origin names the witness, THEN the Host shall refuse to start.
- **E37-REQ-05l — Export refresh:** WHEN an export runs, the Host shall ask each witness once, through the worker's single in-flight slot, between the forced head and the read of the head, bounded by `audit_witness_export_wait_secs`, and send one POST when a request is already in flight.
- **E37-REQ-05m — Export summary:** The export summary shall name each witness and what arrived, and when nothing arrived shall carry the latest witnessed note as `earlier.note` with its proof; an old line shall keep its old time.
- **E37-REQ-05n — Control rows:** The story shall add the control rows `witness` (the one `unwitnessed_continue`), `witness_isolation` and `witness_refresh`, each with a planted red.

## Acceptance from the design

- A restart between send and store shall recover through a 409 on the next exchange.
- A witness that never answers for ten request timeouts shall leave append P99 inside E36's bound and one head per interval.
- A resolver that blocks for ever for one of two witnesses shall leave the other cosigning on its interval; the export wait shall stay bounded with a worker stuck in DNS.
- A clone under one origin shall show the other log's size only as a claim; an export after a cut back to a witnessed head with no new append shall be refused by the witness, say so, and leave the old line.
- The five feature shapes shall compile and the air-gap build shall contain no witness client.
- A type `0x06` witness key shall be refused at boot until 37.2 has landed.

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-5` (one honest fallback), `INV-6` (bounded cost), `INV-9` (outbound policy)
- Must not change: the E36 bundle bytes and the E36 verifier's verdict on every bundle, with or without cosignature lines.
- Must not change: the checkpoint pace rule and the forced-head path of an export except for the one refresh between them.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E37-REQ-05d, E37-REQ-05f | First head to a loopback witness; restart between send and store; bad signature; unknown key; wrong size; clock one hour ahead | Cosigned; recovered through 409; nothing stored for bad lines; skewed line stored with one row | Host scenarios of the frozen set |
| E37-REQ-05c, E37-REQ-05j | A witness silent for ten timeouts; a name that never resolves for one of two witnesses; 409 for ever; 429 | P99 inside E36's bound; other witness on its interval; one request per backoff step; `rate_limited` | Host scenarios and benchmark |
| E37-REQ-05g, E37-REQ-05h | A 409 above the head; a restore then append past the witnessed size; a clone | `claims_ahead` as a claim; `conflict`; claim only | Host scenarios |
| E37-REQ-05i | `audit status` and export summary with no verified line | `not externally witnessed`; appends continue | CLI test |
| E37-REQ-05k | The Host's own key listed as a witness | Refused at boot | Negative test |
| E37-REQ-05l, E37-REQ-05m | An export during a request in flight; a stuck worker; an export after a cut back | One POST; bounded wait; refusal named, old line unchanged | Host scenarios |
| E37-REQ-05n | Planted: mark a head witnessed from a 200 whose line fails verification; run all witnesses on one thread; rewrite an old line with a new time or send a second parallel POST | `witness`, `witness_isolation` and `witness_refresh` each fail | Planted red |

Verify: Run the frozen Host scenarios against a loopback witness (all pass, the E36 verifier accepts every bundle, the 37.0 gate stays green), start a Host whose witness never answers and append for ten intervals (appends proceed, one `witness.unreachable` row), then apply the three planted reds in turn.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/epic-37-anchor-algorithms-and-evidence-tail.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail.md#6-seam-w3-the-witness-is-unreachable
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml (witness_protocol, outbound, unreachable_witness, host_configuration, controls)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-3, AD-10, AD-11, AD-15)

## Notes

- Code anchors (worktree `/mnt/build/wt/36.6`, HEAD 5af52a76): the cycle is `crates/maos-iac/src/adapter/transparency_log/checkpoint.rs` (`run_cycle` `:812`, `note_failure` `:857`, `try_journal` `:895`, `force_checkpoint` `:955`, the loop `:1008`, `evidence_since` `:1219`); the Host task is `crates/maos-bin/src/evidence_cycle.rs` (`:172`, `:229`, `:242`); the export is `export.rs` (`export_evidence` `:979`, `cover` `:1125` forcing at `:1132`, the snapshot `:1153`, `checkpoint.note` written at `:1240`); the outbound adapter is `Inner::TimedHttp` in `crates/maos-bin/src/outbound_io.rs:162-163`, built at `:202-208`; `TimedHttp` trusts the webpki root set only (`crates/maos-secrets/src/timed_http.rs:71`); the Host settings are in `host_config.rs` (`audit_checkpoint_interval_secs` documented at `:25`, parsed at `:959`).
- The largest story. It is kept whole because its parts share the worker's single in-flight slot; the plan checkpoint may split it at the export refresh (E37-REQ-05l and E37-REQ-05m) if it is more than one agent's work.
- 37.4 reads the export's `cover` (`export.rs:1125-1140`) and confirms the refresh can land between the force and the read of the head without a change to E36's frozen index rules. If it cannot, the story stops and asks the operator through Main.
- The default interval of 300 s is a planning constant, not a measured value.
- A public witness accepting a MAOS origin is unconfirmed; the CI witness is litewitness, which registers only `POST /add-checkpoint` (no monitoring GET), so the lane never depends on one (OD-1 A, decided by the operator, 2026-12-25).
