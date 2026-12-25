---
id: 5
type: story
title: "An air-gapped Host cosigns offline through two files, and a Host with no witness behaves as in E36"
parent: epic-37-anchor-algorithms-and-evidence-tail
covers: [E37-REQ-06]
okrs: [OKR-2]
invariants: [INV-4, INV-5]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml, crates/maos-cli, crates/maos-tlog/src/schema.rs, crates/maos-bin/Cargo.toml, docs/controls/failure-modes.toml]
after: [3]
refined: false
hitl: false
risk: medium
---

# An air-gapped Host cosigns offline through two files, and a Host with no witness behaves as in E36

## Description

Lets a Host that cannot reach a witness still carry one: it writes the exchange to a request file, a person posts it from another machine, and the Host imports the answer only if it verifies against the configured key and the stored head. These commands open no socket and exist in every build, including the air-gap shape.

## Requirements

- **E37-REQ-06a — Export request:** WHEN `maosctl audit witness export-request` runs, the Host shall write a request file with the origin, the old size line, the consistency proof and the stored note, and shall open no socket.
- **E37-REQ-06b — Import:** WHEN `maosctl audit witness import` reads an answer, the Host shall store the witness line only if its signature verifies against the configured key, its origin and size match the stored head and its root matches.
- **E37-REQ-06c — Refusals:** IF an answer names another origin or size, an unknown key, a flipped bit, a 409 body, an older response or an empty file, THEN the Host shall refuse it and leave the database byte-identical.
- **E37-REQ-06d — Pointer:** WHEN an import is stored, the Host shall move the witness's `cosigned_size` and `cosigned_root` as a verified 200 would.
- **E37-REQ-06e — Status:** `maosctl audit witness status` shall print each witness's state, and for a Host with `audit_witnesses` absent shall print `none_configured`.
- **E37-REQ-06f — No witness, E36 behaviour:** WHERE `audit_witnesses` is absent, the Host shall start no worker and shall write the E36 bytes unchanged.
- **E37-REQ-06g — Air-gap shape:** The three commands shall compile and run in the air-gap shape under a sandbox with no network, and a test shall fail if a socket is opened.
- **E37-REQ-06h — Control row:** The story shall add the control row `witness_import` with a planted red.

## Acceptance from the design

- A request file posted with a plain HTTP client to the reference witness, or answered by the frozen 200 transcript, and the answer imported, shall yield a note with the witness's line that `verify.py` accepts under a policy.
- A type `0x06` key shall import only after 37.2 has landed.
- The files shall be plain text a person can read and carry on removable media; the design's format is in `contract.yaml` section `offline_mode`.

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-5` (one honest fallback)
- Must not change: the E36 bundle bytes, the 37.0 gate verdicts and the behaviour of a Host with no witness.
- Must not change: the worker lane of 37.4; the import writes through the same verified-storage path and shares no thread with it.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E37-REQ-06a, E37-REQ-06b, E37-REQ-06d | A request file posted with a plain client to the reference witness; the answer imported | A note carrying the witness line; `verify.py` accepts it under a policy | End-to-end against litewitness |
| E37-REQ-06c | Another origin, another size, an unknown key, a flipped bit, a 409 body, an older response, an empty file | Each refused; database byte-identical | Negative tests on the frozen set |
| E37-REQ-06e, E37-REQ-06f | Status of a Host with no witness; a bundle from it | `none_configured`; E36 bytes | CLI test and the 37.0 gate |
| E37-REQ-06g | The air-gap shape under a sandbox with no network | Commands run; no socket opened | Sandbox test |
| E37-REQ-06h | Skip the signature check on import | The flipped-bit case is stored and the test fails | Planted red |

Verify: On a scratch Host run `export-request`, post the file with `curl` to the pinned litewitness, run `import` on the answer, and run `verify.py` with a witness policy on the exported bundle (accepted); then import a copy with one bit flipped (refused, database unchanged) and apply the planted red.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/epic-37-anchor-algorithms-and-evidence-tail.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail.md#7-seam-w4-offline-mode-and-the-air-gap
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml (offline_mode, controls)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-10, INV-4)

## Notes

- Code anchors (worktree `/mnt/build/wt/36.6`, HEAD 5af52a76): the `maosctl audit` subcommands live in `crates/maos-cli/src/evidence.rs` (`resume` is `:215`; the new verbs join it); the witness rows come from 37.3 on top of `TABLES` (`crates/maos-tlog/src/schema.rs:13`).
- Independent of the workers (37.4): the import needs the stored note and the witness table only, which is why it depends on 37.3 and not on 37.4.
- Assumption: litewitness registers `POST /add-checkpoint` only (`internal/witness/witness.go:102` in its repository), so the request file is exactly the body such a witness accepts.
- Decided by the operator, 2026-12-25: OD-1 A (the reference witness is litewitness, pinned in CI); the offline loop is tested against it.
