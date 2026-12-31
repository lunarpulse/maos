---
title: "One logged row is exported as an inclusion proof another tool reads"
ticket: 8
status: done
---
# 37.8 — build record

## Built

`maosctl audit inclusion-proof` and `POST /v1/audit/inclusion-proof` (a journaled command under the action
`audit.export_evidence`), `TransparencyLogAdapter::inclusion_proof` (the row record as `rows.jsonl` writes it, the
newest witnessed head that covers it, else the newest), `verify.py --inclusion-proof` (independent authorship, as
37.6), the torchwood reader `tools/tlog-proof-reader` in the clean-room job.

## Differs from the story

- The door returns the proof text and `maosctl` writes it; the daemon writes no file.
- A row inside a gap or an expired range is refused by the Host (`gap`, `expired`); no end-to-end test drives an
  expiry for it. The leaf-index arithmetic is the walk `rows.jsonl` takes.
- torchwood cannot bind the leaf hash to the record, so it accepts `proof_record_tampered`; `verify.py` refuses it.

## Checks

`inclusion_proof_37_8` (live, scrubbed, witnessed and refused rows, read by `verify.py`); the frozen
`inclusion_proof` cases in `run_anchor.py --all`; `tools/tlog-proof-reader/run.py`.
