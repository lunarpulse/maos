# fault-table-v1

The frozen golden set of Epic 42 story 42.0, second of two (the other is `stop-bound-v1`): the control table of the
main line as it stood when this fixture was added, and the plants the control gate (42.8) must come to hold. It is
written from `docs/controls/failure-modes.toml` (read on 6c84279b, 2027-01-01) and `contract.yaml` v1.1.0
(`fault_injection`, `controls`) before the gate exists.

Frozen means frozen. A change is a new version directory, a new row in `xtask/frozen-fixtures.toml` and an explicit
regrade; `cargo xtask check-fixture-frozen` enforces it.

## Files

| File | Holds |
|---|---|
| `table.json` | The snapshot (46 control ids with failure mode, owner and the count of `fault_injection` entries; 7 hole ids with state; totals) and the expected plant list with the retrofit counts per owner at inception. |
| `generate.py` | The only author of `table.json` and `manifest.json`. `--check` re-reads the table at the freeze commit and compares it with the snapshot. `--against-contract` compares counts and plants with the contract. |
| `manifest.json` | Digest and size of every other file (`maos.golden-fixture.v1`). |

## The snapshot

At inception: 46 controls, 21 with fault injection, 25 with an empty list (E35 8, E38 7, E39 10), 7 holes, all
closed. `generate.py --check` finds the first commit in which the register row `fault-table-v1` is `frozen`
(`xtask/frozen-fixtures.toml` read from git history), `git show`s the table there and reduces it to the same shape; a
differing id, failure mode, owner, count or hole fails by id. While no commit has the row frozen the working tree
file stands in, so the check is complete only after the freeze commit exists.

## The plants

Nine entries: the three new rows (`halt`, `stop_sequence`, `inflight_cancel`), the five rows of the operator's ruling
OD-6 B (`pdp`, `approval_hold`, `log_write`, `kms`, `consent`) and the publication gate `halt_claim`, which is not a
runtime row and has no plant file. A plant's text is the contract's where it gives one and null where the story that
adds the row decides it. The eight E35 rows still empty are retrofitted by 42.8 (operator, 2027-01-01); E38's seven
and E39's ten stay with their owners.
