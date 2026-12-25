---
id: 3
type: story
title: "A peer's Agent Card is believed only under a pinned, unretired key, in order, and nothing is sent without a verified verdict"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-04]
okrs: [OKR-3]
invariants: [INV-2, INV-3, INV-5, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, crates/maos-a2a-http/src/jws.rs, crates/maos-a2a-http/src/jcs.rs, crates/maos-a2a-http/src/card.rs, crates/maos-bin/src/a2a_outbound.rs, crates/maos-bin/src/host_a2a.rs, crates/maos-persistence/src/lib.rs, docs/errors/error-catalog.json, crates/maos-a2a-http/tests/wire_and_cards.rs]
after: [0]
refined: false
hitl: false
risk: high
---

# A peer's Agent Card is believed only under a pinned, unretired key, in order, and nothing is sent without a verified verdict

## Description

The outbound client already refuses a card unless a key the operator pinned verifies it (`a2a_outbound.rs:357`, `jws.rs:233-`). Four things make that enforcement weaker than it reads: a card that was valid last year still verifies (nothing orders cards in time), a retired key cannot be retired, rotation needs a config edit and a restart, and the verifier canonicalizes the card as received while the specification says to remove default-valued fields first. This story makes the check enforce what the specification and the PRD ask of it.

## Requirements

- **E39-REQ-04a — Spec procedure:** The signer and the verifier shall apply the field-presence rule of A2A sections 8.4.1 and 8.4.3 over a closed field table before canonicalizing, keeping any member the table does not know.
- **E39-REQ-04b — Pinned and unretired:** A card shall pass only when a key from the peer's pin set (one to three keys, each with an optional `retire_after`; the single `key` form stays; both together refuse boot) that is not retired by the Host clock verifies a signature; a key from the network (`jku`) shall never be added.
- **E39-REQ-04c — Order:** A card with the MAOS epoch extension shall not carry a lower epoch than the floor, and an equal epoch with different canonical bytes shall be `card_changed_without_epoch`; a card without it shall carry a strict `MAJOR.MINOR.PATCH` version not lower than the floor, an equal version with different bytes shall be `card_changed_without_version`, and any other version shape shall need the configured exact `card_version`.
- **E39-REQ-04d — Floor state:** The floor shall be one `0600` file per peer under `<data root>/a2a/card-floor/`, written the `maos-persistence` way, raised before the verdict row says `verified`, surviving a key rotation; an unreadable or unwritable floor shall send nothing.
- **E39-REQ-04e — Unsigned metadata never decides:** `ETag`, `Last-Modified`, `Age` and `Cache-Control` shall not influence any verdict.
- **E39-REQ-04f — One verdict row:** Exactly one verdict row shall be written per fetch before anything is sent, with the new codes registered in the error catalog.
- **E39-REQ-04g — Operator verbs and the independent verifier:** `maos a2a card-floor show|accept|reset` shall exist (accept and reset write a row), and `tools/verify-agent-card/verify_card.py` shall verify with the Python standard library only and return the same verdict codes on the golden cards.

## Acceptance from the design

- The spec's own worked example (section 8.4.1) is a golden case.
- Control rows `a2a_card_admit` and `a2a_card_floor` are added, closed, each with its fault test.
- Today's header refusals (`jku`, `jwk`, `x5u`, `x5c`, `crit`, unprotected header, `alg` other than ES256, more than four signatures) stay.

## Invariants & Boundaries

- Binding invariants: `INV-2` (every outbound call crosses the policed class), `INV-3` (same governance), `INV-5` (unreadable state refuses), `INV-10` (existing peers keep working: a peer whose card is semver and carries no epoch is accepted at first sight).
- Must not change: the policed fetch, the origin check (`a2a_outbound.rs:384`), the verdict-sink contract.
- The stated limits (first sight sets the floor; a restore of the data root resets it) are written into the story's record and later into RELEASE-HOLDS by 39.8.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E39-REQ-04a | A card signed over its stripped form with an empty `extensions` array | Verifies in the Rust client and in `tools/verify-agent-card` | Golden runner |
| E39-REQ-04b | Retired key; unpinned key; dual-signed with one pinned key; five signatures; `jku` | `card_key_retired`; unknown key; verifies; refused; refused | Golden runner |
| E39-REQ-04c | Lower epoch; same epoch different bytes; lower version; same version different bytes; non-semver version with and without `card_version` | `card_rolled_back`; `card_changed_without_epoch`; `card_rolled_back`; `card_changed_without_version`; verified; `card_version_unpinned` | Golden runner |
| E39-REQ-04d | Unreadable floor; unwritable floor; rotation | Nothing sent; nothing sent; the floor survives | Fault test |
| E39-REQ-04e | A changed `ETag` with unchanged bytes; unchanged `ETag` with changed bytes | Same verdict as the bytes decide | Planted red |
| E39-REQ-04f | A fetch | One verdict row before the send | Counted rows |
| E39-REQ-04g | `accept`, `reset` | One row each | Counted rows |
| E39-REQ-04b, E39-REQ-04c, E39-REQ-04d | Accept a retired key; skip the order check; write the verdict before the floor; treat an unreadable floor as first sight; drop an unknown member from the signed bytes; accept `key` and `keys` together; follow a `jku` | Each fails its named case | Planted reds |

Verify: Run the golden card cases through the Rust client and through the standard-library verifier and compare verdicts case by case; run each planted red; run the existing `wire_and_cards` and outbound tests unchanged.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/epic-39-reachable-from-other-substrates.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#7-seam-c1-signed-agent-card-verification-enforced
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (card)
- spec — https://a2a-protocol.org/latest/specification/ (sections 8.4.1 to 8.4.3, 8.6; read 2026-12-25)
- spec — https://www.rfc-editor.org/rfc/rfc8785 (JCS)

## Notes

- Open decision: OD-6 (order policy for peers without the MAOS epoch). The recommended answer (A with B as the fallback form) is built.
- Runs beside 39.2: it touches the outbound client, `jws.rs` and `host_a2a.rs`, not the listener or the view. `tools/verify-agent-card` must be written by someone other than the author of 39.4.
- Code anchors: `verify_card` `crates/maos-a2a-http/src/jws.rs:233-`; `signing_payload` `:216-222`; `MAX_SIGNATURES` `:24`; outbound verdict sink and fetch `a2a_outbound.rs:331-390`; the pin is `OutboundPeer.key` (`:91-` ). The tests to keep green are in `crates/maos-a2a-http/tests/wire_and_cards.rs:208-357`.
