---
id: 4
type: story
title: "The Host signs a card the SDK can verify, with an epoch, and rotates its key by overlap"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-05]
okrs: [OKR-3]
invariants: [INV-2, INV-5, INV-6, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, crates/maos-bin/src/a2a_listener.rs, crates/maos-a2a-http/src/card.rs, crates/maos-a2a-http/src/jws.rs, crates/maos-a2a-http/src/server.rs, tools/verify-agent-card/verify_card.py, crates/maos-persistence/src/lib.rs]
after: [2, 3]
refined: false
hitl: true
risk: medium
---

# The Host signs a card the SDK can verify, with an epoch, and rotates its key by overlap

## Description

Issue the Host's cards in the one form both canonical rules agree on (no empty value, no default plain field: extension entries carry a description and no `required` member, every skill at least one tag, the mTLS scheme a description, and, under OD-3 B, no `securityRequirements`), with `capabilities.extensions` holding `urn:maos:a2a:ext:needs-operator:v1` and `urn:maos:a2a:ext:card-epoch:v1`, the epoch kept in `<data root>/a2a/card-epoch.json` as `max(stored + 1, unix seconds)` and stored before serving only when the canonical card set changes (an unwritable store refuses the listener's start), and a second signature when a staged key exists. The first commit of this story is the fixture `reach-cards-issue-v1`. Add `maos a2a card-key stage|promote|abandon`, the boot row `a2a.card_key` and the builder test that canonicalizes by both rules and requires equal bytes. Add the control row `a2a_card_issue`.

## Requirements

- **E39-REQ-05a — One form:** The Host shall emit each card with no empty value and no default plain field (extension entries with a description and no `required`, every skill with a tag, the mTLS scheme with a description, no `securityRequirements`), and a builder test shall canonicalize by both rules and require equal bytes.
- **E39-REQ-05b — Declarations and epoch:** `capabilities.extensions` shall hold the needs-operator and card-epoch URNs inside the signed bytes; every start shall take the epoch `max(stored + 1, unix seconds)` and store it before serving; an unwritable store shall refuse the listener's start.
- **E39-REQ-05c — Overlap rotation:** `maos a2a card-key stage|promote|abandon` shall exist; a staged valid key shall make two signatures; an unreadable, loose or non-P-256 staged key shall refuse the listener's start.
- **E39-REQ-05d — Boot row:** Each boot shall write one `a2a.card_key` row per alias with the epoch, card hash and every key id.
- **E39-REQ-05e — The SDK gate:** The Host's card shall verify in `a2a-sdk` 1.4.1, in `tools/verify-agent-card` and in the Rust verifier.

## Acceptance from the design

- The Host's card verifies in `a2a-sdk` 1.4.1 (the gate), `tools/verify-agent-card` and the Rust verifier.
- A restore that lowers `card-epoch.json` still issues an epoch at least the earlier one.
- Control row `a2a_card_issue` is added; the rotation runbook is part of done.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-5`, `INV-6`, `INV-10`.
- Must not change: the kernel (ledger 0), E36's and E43's frozen bytes, the operator door, the outcome of any terminal task.
- Every control row this story adds goes into `docs/controls/failure-modes.toml` in this story, closed, with its fault test and its planted red.

## Verification

A card this Host signs verifies in the Rust verifier, in `tools/verify-agent-card` and in the a2a-sdk 1.4.1 verifier (the gate of this story, run in CI with the pinned SDK). Two restarts with no change keep the epoch; a changed description raises it; a restore of the data root that lowers the stored epoch still issues an epoch at least the earlier one (it uses the clock). A staged key makes two signatures that verify under either key in all three verifiers; `promote` yields one signature and a new key id; `abandon` removes the staged key; an unreadable, loose or not-P-256 staged key refuses the listener's start; the boot row names every key id and the epoch. Planted reds: serve one signature while a key is staged; start with an unwritable epoch store; keep `required: false`; leave an empty `tags`; emit an empty mTLS scheme; use `stored + 1` alone; leave the epoch outside the signed bytes; skip the boot row.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#8-seam-c2-the-hosts-own-card
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (card.issue, card.canonical_form)
- spec — https://github.com/a2aproject/A2A/blob/3303592588e388e62e0f69f701af531d2f4e3991/docs/specification.md (lines 913, 998-1110, 2006-2056; read 2026-12-25)
- tool — https://github.com/a2aproject/a2a-python/blob/v1.4.1/src/a2a/utils/signing.py (read 2026-12-25)

## Notes

- Decided by the operator, 2027-01-01: the epoch rises at every start, not only when the card set changes, because the Host cannot tell a restored data root from an unchanged one. Accepted cost: an unwritable epoch file refuses every start of the A2A listener. Accepted limit: a clock set back after a restore. Graded by `reach-cards-issue-v2`; version 1 stays frozen.
- A wider limit, found by the review of 2027-01-01 and recorded in version 2 and the manual: starts within one second take epochs ahead of the clock, so after a restore the clock must have passed the highest epoch a peer saw.
- The equality of both canonical forms (E39-REQ-05a) is tested for every form of card the Host issues (`both_canonical_forms_of_an_issued_card_are_the_same_bytes`); the SDK gate verifies a real card with `a2a-sdk` itself.
- Decided by the operator, 2026-12-25: OD-3 B (no empty value, no default plain field, `securityRequirements` omitted). Follows 39.2 (shared `a2a_listener.rs`) and 39.3. Cards are built at boot, so every rotation step takes effect at the next start. No KMS holds the card key (stated boundary).
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#17-stories-and-lanes
