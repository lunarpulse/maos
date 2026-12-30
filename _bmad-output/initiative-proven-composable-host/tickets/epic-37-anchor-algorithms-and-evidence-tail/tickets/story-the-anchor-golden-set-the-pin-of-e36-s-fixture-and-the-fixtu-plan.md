---
title: "The anchor golden set, the pin of E36's fixture and the fixture-unchanged gate exist before any code"
ticket: 0
status: done
---
# 37.0 — build record

## Built

- `crates/maos-eval/fixtures/evidence-anchor-v1/`: 133 cases in the ten groups of `fixture.case_groups`, 563 files;
  frozen row and E37 order rule in `xtask/frozen-fixtures.toml`.
- `tools/verify-evidence/tests/run_anchor.py`, and two legs of it in `evidence-clean-room`.
- Authorship, capture tools, spec hashes, the v1.0.0 to v1.1.0 differences and the choices the contract left open
  are in the fixture's `README.md`.

## Where this differs from the story

| Text | Built | Why |
|---|---|---|
| The runner "compares the added verdict keys" on the new fixture | It compares the seven keys on the three cases a verifier without E37 flags can judge | Today's verifier has none of the flags; 37.7 adds them and extends the runner to every case |
| Disagreement with torchwood or ACVP fails the freeze | torchwood and `crypto/mldsa` verdicts are recorded and `--check` compares them | CI has no Go toolchain and takes no new one |
| The E36 exit commit recorded by 36.5 | `53b10f88`, chosen here | No record names one; it is the merge that carries 36.5 |
| sha256 of each C2SP page | sha256 of the markdown at each tag | The rendered pages are not stable bytes |

## Checks

`check-fixture-frozen`, `check-verifier-independence`, the verifier's 91 unit tests, both `run_anchor.py` legs, and
planted one-byte edits of an E36 file and an anchor file (each fails by name). `torchwood` agrees on 23 cosignature
and key-id vectors and on 15 ACVP tests. The E36 verifier disagrees with an expected file only where the case uses a
new flag or a v2 trust file.

## Risk carried forward

The expected verdicts were written before any implementation and about thirty-five of them rest on readings the
contract does not determine (README, last section). A reading proved wrong by 37.1 to 37.9 costs
`evidence-anchor-v2` and a regrade.
