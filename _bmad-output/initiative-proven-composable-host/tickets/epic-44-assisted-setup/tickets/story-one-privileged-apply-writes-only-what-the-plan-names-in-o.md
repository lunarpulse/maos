---
id: 3
type: story
title: "One privileged apply, confirmed by the operator at the terminal, writes only the constant profile, safely, idempotently, and never edits a file it did not write"
parent: epic-44-assisted-setup
covers: [E44-REQ-04, E44-REQ-05]
okrs: [OKR-8]
invariants: [INV-5, INV-3, INV-11]
context: [crates/maos-persistence/src/lib.rs, crates/maos-bin/src/operator_trust.rs, crates/maos-bin/src/operator_wiring.rs, crates/maos-bin/src/host_config.rs, packaging/systemd]
after: [1, 2, "43.13"]
refined: true
hitl: true
risk: high
---

# One privileged apply, confirmed by the operator at the terminal, writes only the constant profile, safely, idempotently, and never edits a file it did not write

Design 1.1.0. The refined entry is in `tickets.toml` (id 3). It also owns the policy hand-off of the withdrawn 44.4.

## Description

`sudo maos setup apply` takes no argument. It needs a controlling terminal, clears its environment, re-plans from the constant profile, prints every path, owner, mode and digest to `/dev/tty` and proceeds only when the operator types the first 12 hex of the plan digest; that confirmation also approves the starter policy. It rechecks every ancestor, writes through a held directory descriptor with no-follow exclusive temp files, and writes the receipt last. It does not run `maos init`. It adds the Host key `operator_policy_file`, the starter policy and the check leg `policy.provisioned`.

## Requirements

- **E44-REQ-04a — Confirmation:** No terminal, or a digest on argv or standard input, writes nothing; a wrong typed digest writes nothing.
- **E44-REQ-04b — Path safety:** A symlinked, group-writable or non-root ancestor, or a caller-owned input, refuses before any write.
- **E44-REQ-04c — Idempotence and resume:** A second apply changes no byte; a kill after any step resumes to the same hashes.
- **E44-REQ-04d — Foreign files:** Planned bytes are done; other bytes with no receipt entry are left byte-identical and a diff is printed.
- **E44-REQ-04e — Privilege:** An unprivileged run writes nothing, with no fallback to a user-owned file.
- **E44-REQ-05a — No operator-only step:** A plan holding a module step is refused; no secret or pin verb exists.
- **E44-REQ-05b — Receipt:** Hashes only, no secret, never read by the check.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-04a | No tty; piped digest; wrong digest | apply_needs_terminal; confirmation_mismatch; no write | Test on a virtual machine |
| E44-REQ-04b | Symlinked ancestor | path_unsafe, no write | Test |
| E44-REQ-04c | Apply twice; kill after each step | Equal hashes | Test |
| E44-REQ-04d | Hand-made host.toml, other bytes | Byte-identical; diff printed | Test |
| E44-REQ-04e | Unprivileged | privilege_unavailable | Test |
| Planted reds | Digest from argv; foreign overwrite; symlink write; receipt first | Each fails a named test | Planted red |

Verify: run the apply tests as a non-root user with sudo on a virtual machine, apply each planted red, revert.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (section 6 S3)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml (apply, profile)
