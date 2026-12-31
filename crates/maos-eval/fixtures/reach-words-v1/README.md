# reach-words-v1: what an outside caller is told (E39 story 39.1)

Written from the design contract (`vocabulary`, `e43_answers`, `settled_word_codes`) by an author who saw no implementation, and committed before `crates/maos-reach` exists. `cases.json` holds one input and expected word per case; `table.json` the states, reasons, phrases and settled codes. `generate.py --check` rebuilds both. A correction is a new version directory.

## Choices this version settles, where the contract leaves them open

- A failed task with no stored reason, or a reason outside the 22 and the queued pair, is `unmapped_reason`.
- A terminal outcome whose row is not yet logged reads as a bare `WORKING`: no reason, retry, kind, resolver or blocked-by.
- A halted task with a pending halt is `INPUT_REQUIRED` whether or not its row is logged (the rule covers terminal words only).
- A queued task behind a held Spirit carries `blocked_by` and `resolver`; a held running task carries `kind`, not `blocked_by`.
- `retry` is absent on `completed` and on every non-terminal word. The four pre-dispatch reasons stay `REJECTED` and `safe` whatever `dispatches_possible` says.
- `held_since` is not part of the case format.
