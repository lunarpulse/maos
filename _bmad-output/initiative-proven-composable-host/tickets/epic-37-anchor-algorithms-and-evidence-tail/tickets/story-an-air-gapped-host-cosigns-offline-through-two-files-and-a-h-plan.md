---
title: "An air-gapped Host cosigns offline through two files, and a Host with no witness behaves as in E36"
ticket: 5
status: done
---
# 37.5 — build record

## Built

`maos_tlog::offline` (request and import, the worker's `attach` for storage), `maosctl audit witness
export-request | import | status`, control row `witness_import`, the run-maos text. The witness list parser moved to
`maos_tlog::exchange::Witness::parse_list`, so `maosctl` and the Host read `audit_witnesses` the same way.

## Differs from the story or the contract

- The commands read the witness list from `MAOS_AUDIT_WITNESSES` or `--config <host.toml>`.
- No sandbox test watches for a socket: `unshare` is refused and `strace` absent on the build machine. The
  commands call no network code; `maos-cli` has no network feature, so the air-gap shape has the same verbs.
- The end-to-end loop against litewitness is 37.10's lane.

## Checks

The 10 frozen offline scenarios (`witness_scenarios`), the signature check planted (`import_flipped_bit` and
`import_other_size` fail); `witness_offline_37_5` through the `maosctl` binary; `check-failure-modes`.
