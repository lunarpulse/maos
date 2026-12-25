---
title: 'pch/36.6 Replay says which rows were verified'
type: feature
ticket: 36.6
created: '2026-12-25'
status: written-not-compiled
route: full
risk: medium
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
---

## Intent

**Traces:** E36-REQ-44, -45, -46, -81, -82, -129, -130, -131, -132, -203; INV-4, INV-5, INV-6, INV-10; C-7, AD-32; ruling r12.
Story: [story-replay-says-which-rows-were-verified.md](story-replay-says-which-rows-were-verified.md).

**Approach:** a new module `crates/maos-cli/src/audit_replay/` replaces `audit_replay` of `subcommands.rs`: `input` (legacy / plain / evidence), `container` (directory, tar, tar.gz, streamed), `gate` (index signature, inventory, note, origin, policy), `receipts` (authenticated scrub receipts), `rows` (head root recomputed, one verdict per row, same judgement as `verify.py --rows`), `binding` (entry list, binding, labels), `mod` (orchestration, exits, stderr labels). The trace shape comes from `maos_audit::replay` unchanged.

## Code Map

- `crates/maos-cli/src/audit_replay/{mod,input,container,gate,receipts,rows,binding}.rs` (new); `tests/{mod,binding,series,input,help}.rs` (unit).
- `crates/maos-cli/src/{cli.rs,subcommands.rs,lib.rs}`: `--trust`, `--accept-tail`, `--accept-legacy`, the help text; the old function removed; `load_trust` is `pub(crate)`.
- `crates/maos-tlog/src/bundle.rs`: `digest_stream`, `decode_base64_canonical` (pure; maos-cli adds no hash or base64 crate).
- `crates/maos-cli/Cargo.toml`, `Cargo.lock`: `maos-tlog` (no store feature), `tar` (moved from dev), `flate2`; no crate enters the lock.
- `BREAKING.md` (dated entry, `**Migration:**`), `docs/maos.dev/run-maos.md` ("Replay an evidence bundle"), `docs/controls/failure-modes.toml` (row `replay_verification`, marker in `audit_replay/mod.rs`).
- Tests: `crates/maos-cli/tests/audit_replay_36_6.rs` (real exports), `audit_replay_golden_36_6.rs` (Rust vs `verify.py --rows` over the 35 `history: host` cases), `evidence_rig/mod.rs` (shared with 36.4).

## Decisions

- Codes: the contract's three failed-check codes and three missing-evidence codes, `evidence_entry_duplicate`, and `evidence_entry_order` (mine: the contract names no code for a descending list).
- A row that fails its own check is `evidence_root_mismatch`; a row whose scrub is not signed is `evidence_signature_failed`; a head the policy refuses, an origin mismatch and a digest that differs are `evidence_signature_failed`.
- The trace shape prints only when replay ran to its end (exits 0, 5, 6); a stopped or refused replay prints labels and no document.
- Entry payload is compared as lossy UTF-8 of the row's bytes (`AuditEntry.payload` is a String); an absent or NULL payload is the empty string.
- Replay does not judge expiry ranges, gaps, backfill or resume receipts; an entry in an expired range is `evidence_row_missing`.

## Commands (not run; no cargo during the paired cost run)

`cargo fmt --check`; `cargo clippy -p maos-cli -p maos-tlog -p maos-iac --all-targets -- -D warnings`;
`cargo test -p maos-cli --lib audit_replay`; `cargo test -p maos-cli --test audit_replay_36_6 --test audit_replay_golden_36_6`;
`cargo test -p maos-tlog --lib`; `cargo xtask check-failure-modes check-breaking-md check-dependency-closure check-log-openers check-env-contract`.

## Planted reds (one per control; revert after)

1. Replay before the check (REQ-44/45): replay every entry into `replayed` before the bind loop in `evidence()`: `an_entry_that_fails...` sees 0 or 5 replayed, not 2.
2. Continue past a failure (REQ-45): `return Ok(1)` becomes `continue`: same test.
3. Tail to exit 0 (REQ-46): `return Ok(4)` becomes `Ok(0)`: the tail test.
4. Flag skips missing evidence (REQ-81): in `locate` map a missing row to `Place::Tail` when `accept_tail`: `missing_evidence...`.
5. Legacy as current (REQ-82): `detect` returns `Input::Plain` for the v1 schema: the legacy test (exit 0, not 3).
6. Compare the payload of an erased row (REQ-129): drop the `Replaced | Erased` arm in `bind`: the erased test.
7. Sort instead of reject (REQ-130): sort `located` by index in `locate`: the strict-run test (entries replay).
8. Drop the held label (REQ-203): return `Label::Original` for held rows: the held test.
9. Pass with no key: skip the trust check in `evidence()`: the no-key test.
10. Remove the exit-3 sentence in the `Replay` doc comment: `help.rs`.
11. Disagreement with the verifier: in `rows::judge` use `index <= ctx.boundary`: the golden test names the case and row.

## Open

Nothing was compiled. Unsure: closure and lifetime shapes in `container.rs`/`rows.rs`; `tar` entry types for PAX archives; the `ranges` of the golden agreement (19 judged cases, 5 input-limit cases left out, 10 or 11 stopped by both); whether `check-dependency-closure` allows `maos-cli -> maos-tlog`.
