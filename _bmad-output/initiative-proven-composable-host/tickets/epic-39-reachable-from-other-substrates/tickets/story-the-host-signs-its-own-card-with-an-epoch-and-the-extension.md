---
id: 4
type: story
title: "The Host signs its own card with an epoch and the extension declarations, and rotates its key by overlap"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-05]
okrs: [OKR-3]
invariants: [INV-2, INV-5, INV-6, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, crates/maos-bin/src/a2a_listener.rs, crates/maos-a2a-http/src/card.rs, crates/maos-a2a-http/src/jws.rs, crates/maos-a2a-http/src/server.rs, tools/verify-agent-card/verify_card.py, crates/maos-persistence/src/lib.rs]
after: [2, 3]
refined: false
hitl: false
risk: medium
---

# The Host signs its own card with an epoch and the extension declarations, and rotates its key by overlap

## Description

The card the Host serves is built once at boot and signed once with one key (`a2a_listener.rs:326-352`); it has no issue order and nothing records which key signed which card. This story gives each card a signed epoch and the two extension declarations, lets an operator rotate the key with an overlap in which the card carries two signatures, and journals every card key and epoch at boot so a replaced key file shows in the bundle.

## Requirements

- **E39-REQ-05a — Declarations:** Each card shall carry `capabilities.extensions` with `urn:maos:a2a:ext:needs-operator:v1` and `urn:maos:a2a:ext:card-epoch:v1`, both `required: false`, inside the signed bytes; `streaming`, `pushNotifications` and `extendedAgentCard` stay false.
- **E39-REQ-05b — Epoch:** The epoch shall be a counter in `<data root>/a2a/card-epoch.json` (`0600`), incremented and stored before serving only when the canonical card set without the epoch differs from the stored hash; an unwritable store shall refuse the listener's start.
- **E39-REQ-05c — Overlap rotation:** `maos a2a card-key stage` shall create `card-signing-key.next.p8` (`0600`, create-by-link as the current key) and print its key id; with it present and valid the cards shall carry two signatures; `promote` shall make it current and rename the old file `.retired`; `abandon` shall remove it; a staged key that is unreadable, loose or not P-256 PKCS#8 shall refuse the listener's start.
- **E39-REQ-05d — Boot row:** Each boot shall write one `a2a.card_key` row per alias with the epoch, the card hash and every key id.
- **E39-REQ-05e — Conformance:** The card builder shall emit no field the field-table rule would strip, and the cards shall verify in `tools/verify-agent-card` and in the Rust verifier.

## Acceptance from the design

- The procedure of the design (stage, restart, peers add the key, promote) is a documented operator runbook; step 3 waits at least the served `Cache-Control` max-age.
- Control row `a2a_card_issue` is added, closed, with its fault test.
- A key file replaced with no `stage` before it shows as a new key id in the boot row (an observation, not a block).

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-5` (a staged key that cannot be used refuses start), `INV-6` (the key and epoch are logged), `INV-10` (a peer pinned to the current key keeps verifying through the overlap).
- Must not change: the card's interface URL, security schemes, privacy bounds (`card.rs:111-165`) or the key's `0600` custody; no KMS holds this key (stated boundary).
- Follows 39.2 (shared `a2a_listener.rs`) and 39.3 (the verifier and the field table).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E39-REQ-05b | Two restarts with no change; a changed description | Same epoch; epoch plus one | Journey |
| E39-REQ-05c | `stage`, restart | Two signatures; each verifies under its key in both verifiers | Golden runner |
| E39-REQ-05c | `promote`, restart; `abandon` | One signature, new key id; staged key gone | Journey |
| E39-REQ-05c | A staged key that is unreadable, loose or not PKCS#8 | The listener refuses to start | Fault test |
| E39-REQ-05d | Boot | One row per alias naming every key id and the epoch | Counted rows |
| E39-REQ-05e | Planted: an empty non-required repeated field | The standard-library verifier refuses the card | Planted red |
| E39-REQ-05a, E39-REQ-05b | Planted: one signature while a key is staged; start with an unwritable epoch store; mark an extension `required: true`; leave the epoch outside the signed bytes; skip the boot row | Each fails its named case | Planted reds |

Verify: Run the rotation journey (stage, restart, verify both, promote, restart), read the boot rows, then run each planted red.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/epic-39-reachable-from-other-substrates.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#8-seam-c2-the-hosts-own-card
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (card.issue)
- spec — https://a2a-protocol.org/latest/topics/extensions/ (read 2026-12-25)

## Notes

- Cards are built at boot, so every rotation step takes effect at the next start; the runbook says so.
- Code anchors: card build and signing `a2a_listener.rs:326-352`; key custody `:429-458`; the served `Cache-Control` and `ETag` `crates/maos-a2a-http/src/server.rs:531-543`; `verify_card` accepts at most four signatures (`jws.rs:24`).
- The URN form of the extension URIs is the architect's decision (A2A extension rules: a URI is an identifier, the `a2a-protocol.org` prefix belongs to the project).
