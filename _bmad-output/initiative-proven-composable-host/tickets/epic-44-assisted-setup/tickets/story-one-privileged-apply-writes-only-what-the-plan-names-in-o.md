---
id: 3
type: story
title: "One privileged apply writes only what the plan names, in order, idempotently, and never edits a file it did not write"
parent: epic-44-assisted-setup
covers: [E44-REQ-04]
okrs: [OKR-8]
invariants: [INV-5, INV-3]
context: [crates/maos-persistence/src/lib.rs, crates/maos-bin/src/operator_trust.rs, crates/maos-shell/src/lib.rs, packaging/systemd]
after: [1, 2]
refined: false
hitl: false
risk: high
---

# One privileged apply writes only what the plan names, in order, idempotently, and never edits a file it did not write

## Description

`sudo maos setup apply --plan FILE --digest H` verifies the installed binaries against the signed manifest digest the plan records, runs `maos init` for the home, writes the budget file, the pins file, the Host file and last the receipt, then runs the check's offline legs. Files are root-owned `0644` under `/etc/maos`, written by temp file, `fsync`, owner and mode, `rename` and directory `fsync`. It refuses a stale plan, a wrong digest, an operator-only step, a foreign target file and an unprivileged run. Every step has a postcondition read from disk, so an interrupted apply resumes by planning again.

## Requirements

- **E44-REQ-04a — Order and atomicity:** Steps run in the contract's order, each written by the small-durable-file pattern.
- **E44-REQ-04b — Idempotence:** A second apply of a finished plan changes no byte.
- **E44-REQ-04c — Resume:** Killed after any single step, plan then apply ends in the same final hashes as an uninterrupted run.
- **E44-REQ-04d — Stale and wrong:** A changed state gives `plan_stale`; a wrong digest `digest_mismatch`; neither writes.
- **E44-REQ-04e — Privilege:** An unprivileged run writes nothing and exits 1 `privilege_unavailable`; no fallback to a user-owned file exists.
- **E44-REQ-04f — Foreign files:** A file the receipt does not list as written by setup is left byte-identical; a diff is proposed.
- **E44-REQ-04g — Receipt:** The receipt holds paths, owners, modes and digests and no secret.

## Acceptance from the design

- After apply the check's offline legs read ready except those needing 44.4.
- The receipt is the last file written.

## Invariants & Boundaries

- Binding invariants: `INV-5`, `INV-3`.
- Must not change: `maos init`'s idempotence, the protected-reader rule.
- The test runs as root in a container, never on the developer machine.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-04b | Apply twice | Equal hashes | Test |
| E44-REQ-04c | Kill after each step, one test each | Same final hashes | Test |
| E44-REQ-04d | State changed; wrong digest | plan_stale; digest_mismatch | Test |
| E44-REQ-04e | Unprivileged run | privilege_unavailable, no write | Test |
| E44-REQ-04f | Hand-made host.toml | Byte-identical; diff printed | Test |
| Planted reds | Overwrite a foreign file; apply a stale plan; fall back to a user-owned file; write the receipt first; a secret in the receipt | Each fails a named test | Planted red |

Verify: run the apply tests in the root container, apply each planted red, revert.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/epic-44-assisted-setup.md, section Requirements
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (section 6 S3)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml (apply)
