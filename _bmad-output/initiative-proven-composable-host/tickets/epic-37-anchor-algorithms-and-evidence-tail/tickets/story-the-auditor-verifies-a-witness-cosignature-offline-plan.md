---
title: "The auditor verifies a witness cosignature offline with a freshness bound of their own, and a cut tail is detected"
ticket: 6
status: done
---
# 37.6 — build record

## Built

`verify.py`: the tlog-policy reader, `--witness-policy`, type 0x04 cosignatures, witness status and
`witnessed_through`, `--witnessed-after`, `--witness-checkpoint` with the truncated-tail and fork rules on the Host
signature alone, the classes `witness_quorum`, `witness_signature`, `witness_stale`, `truncated_tail`, the additive
JSON keys and the input limits. `run_anchor.py --all` judges every verifier case; the clean-room job runs it.

## Independence

The verifier code was written by a fresh model context given the contract, the pinned C2SP texts, the fixture
README's recorded readings, example cases and `verify.py`: no Rust source. It was graded only by the frozen cases.

## Checks

`run_anchor.py --all` (65/65), E36 fixture 180/180 and the pinned E36 verifier leg, `test_hostile`,
`test_forgery`, `test_contract_151`; planted: a tail raised only with a met quorum, `--witnessed-after` ignored.
