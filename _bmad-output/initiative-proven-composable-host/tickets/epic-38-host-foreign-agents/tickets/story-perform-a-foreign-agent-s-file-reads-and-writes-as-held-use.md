---
id: 7
type: story
title: "Perform a foreign agent's file reads and writes as held, use-time-checked Host operations"
parent: epic-38-host-foreign-agents
covers: [R7]
okrs: [OKR-3]
invariants: [INV-2, INV-3]
context: [crates/maos-bin/src/approval_hold.rs, crates/maos-domain/src/approval_hold.rs, crates/maos-kernel-core/src/halt/mod.rs, crates/maos-acp/src/lib.rs]
after: [4, 6]
refined: true
hitl: false
risk: high
---

# Perform a foreign agent's file reads and writes as held, use-time-checked Host operations

## Description

For an ACP agent whose manifest names fs roots and whose operator mapped them in `foreign_fs_roots`, advertise `fs.readTextFile` (and `fs.writeTextFile` only with a writable root) and handle `fs/read_text_file` and `fs/write_text_file` as Host operations. The real agent sends the absolute path `/tmp/roots/<name>/<relative>` it resolved in its own container, honours optional `line` and `limit` on reads, issues one request per file for `read_multiple_files` and a read then a write for `edit_file`; any other path is refused. The Host holds an open directory handle per root and resolves each path beneath it at use (no earlier canonicalisation), refuses a root that equals, contains or lies inside a protected root at configuration and at use, creates a missing file under an existing parent and never a directory, and bounds content at 128 KiB (so the JSON-escaped line fits the 1 MiB bound). Each operation is decided and logged first; each write is held on a native approval bound to run, session, turn, request, path, length and content hash, and re-checked at the moment of writing (hold valid, run live and not halted, root mode and identity unchanged). The agent's own permission question for a write is answered by `foreign_acp_permission`; with the default `reject` the real agent never reaches the Host write, so the write witnesses run with `allow_once` or `ask`. Without roots the methods are not advertised and are refused; `terminal/*` stays refused. This is the only durable file effect, and the agent's own writes under its private `/tmp` are not one (gone at exit). Adds the row `foreign_durable_ops`.

## Requirements

- **R7.01 — advertise read:** WHERE a manifest-named fs root is mapped in `foreign_fs_roots`, the Host shall advertise `fs.readTextFile`.
- **R7.02 — advertise write:** WHERE a mapped fs root is writable, the Host shall advertise `fs.writeTextFile`.
- **R7.03 — no roots:** IF no fs root is mapped, THEN the Host shall omit both fs capabilities from `initialize`.
- **R7.04 — read-only roots:** IF no mapped root is writable, THEN the Host shall omit `fs.writeTextFile` from `initialize`.
- **R7.05 — unadvertised method:** IF the agent requests an unadvertised fs method, THEN the Host shall answer -32601.
- **R7.06 — read-only target:** IF a write targets a read-only root, THEN the Host shall refuse the write.
- **R7.07 — terminal refused:** IF the agent requests any `terminal/*` method, THEN the Host shall refuse the request.
- **R7.08 — read operation:** WHEN `fs/read_text_file` names a file under a granted `/tmp/roots/<name>/`, the Host shall read it as a Host operation.
- **R7.09 — read window:** WHEN a read request carries `line` or `limit`, the Host shall honour each supplied value. `null` counts as not supplied and `line: 0` starts at the first line: schema-v1.39.0 (commit [`0514d64`](https://github.com/agentclientprotocol/agent-client-protocol/blob/0514d64fa228df0b9def0446829d49046fc2e0f4/schema/v1/schema.json), `ReadTextFileRequest`) types both as `integer` or `null` with minimum 0.
- **R7.10 — write operation:** WHEN `fs/write_text_file` names a file under a writable root, the Host shall handle it as a held Host operation.
- **R7.11 — decide first:** WHEN the Host receives an fs operation, the Host shall decide it before performing any file access.
- **R7.12 — log first:** WHEN the Host decides an fs operation, the Host shall log the decided row before performing any file access.
- **R7.13 — root handle:** WHERE an fs root is granted, the Host shall hold an open directory handle for that root.
- **R7.14 — use-time resolution:** WHEN performing an fs operation, the Host shall resolve the path beneath the root handle at use time.
- **R7.15 — no early canonicalisation:** The Host shall not canonicalise a requested path before the time of use.
- **R7.16 — path prefix:** IF a requested path lies outside `/tmp/roots/<name>/` for a granted root, THEN the Host shall refuse the request.
- **R7.17 — parent traversal:** IF a requested path contains `..`, THEN the Host shall refuse the request.
- **R7.18 — symlink escape:** IF a symlink resolves a requested path outside its root, THEN the Host shall refuse the request.
- **R7.19 — protected at configuration:** IF a configured root equals, contains or lies inside a protected root, THEN the Host shall refuse that root.
- **R7.20 — protected at use:** IF a root equals, contains or lies inside a protected root at use, THEN the Host shall refuse the operation.
- **R7.21 — write size:** IF write content exceeds 128 KiB, THEN the Host shall refuse the write.
- **R7.22 — read size:** IF a requested file exceeds 128 KiB, THEN the Host shall refuse the read.
- **R7.23 — typed refusal:** IF a request fails a path, protected-root or size check, THEN the Host shall answer with a typed code.
- **R7.24 — refusal preserves files:** IF the Host refuses an fs operation, THEN the Host shall leave every host file byte-identical.
- **R7.25 — refusal protects secrets:** IF the Host refuses an fs operation, THEN the Host shall leave the planted secret unread.
- **R7.26 — create file:** WHEN an approved write names a missing file under an existing parent, the Host shall create that file.
- **R7.27 — no directory creation:** IF a write's parent directory is missing, THEN the Host shall refuse the write without creating a directory.
- **R7.28 — agent permission:** WHEN the agent asks permission for a write, the Host shall answer according to `foreign_acp_permission`.
- **R7.29 — native hold:** WHEN the Host receives a write request for a file under a writable root, the Host shall hold the write on a native approval.
- **R7.30 — approval binding:** The Host shall bind each write approval to run, session, turn, request, path, length and content hash.
- **R7.31 — write-time re-check:** WHEN writing an approved file, the Host shall re-check hold validity, run liveness, halt state, root mode and root identity.
- **R7.32 — exact bytes:** WHEN an approved write passes every re-check, the Host shall write exactly the approved bytes once.
- **R7.33 — spent approval:** WHEN an identical write request follows a spent approval, the Host shall hold it again.
- **R7.34 — changed content:** IF content differs from the approved content before writing, THEN the Host shall refuse the write.
- **R7.35 — denied or expired:** IF a write approval is denied or expired, THEN the Host shall leave the target file unchanged.
- **R7.36 — halt:** IF the run is halted at the moment of writing, THEN the Host shall refuse the write.
- **R7.37 — dead run:** IF the run is not live at the moment of writing, THEN the Host shall refuse the write.
- **R7.38 — root changed:** IF the root mode or identity changed during the hold, THEN the Host shall refuse the write.
- **R7.39 — parent replaced:** IF the root's parent is replaced by a symlink during a hold, THEN the Host shall prevent redirection of the write.
- **R7.40 — late approval:** IF a cancelled write is approved after `session/cancel`, THEN the Host shall leave the file unchanged.
- **R7.41 — next turn:** WHEN a prompt runs in the turn after a cancelled write, the Host shall keep the cancelled write unapplied.
- **R7.42 — multiple reads:** WHEN `read_multiple_files` issues one request per file, the Host shall record one decided row per request.
- **R7.43 — edit write:** WHEN `edit_file` issues its write after its read, the Host shall hold that write for approval.
- **R7.44 — durable-ops row:** WHEN this story is delivered, the change shall add the row `foreign_durable_ops`.

## Invariants & Boundaries

- Binding invariants: `INV-2` (handle not given in entry), `INV-3` (handle not given in entry).
- Must not change: `terminal/*` stays refused.
- Must not change: without mapped roots, the fs methods stay unadvertised and refused.
- Must not change: any path other than `/tmp/roots/<name>/<relative>` is refused.
- Must not change: these held Host writes are the only durable file effect; the agent's writes under its private `/tmp` are gone at exit.
- Must not change: the Host never creates a directory.
- Must not change: the default `foreign_acp_permission` is `reject`, so the real agent never reaches the Host write under it; write witnesses use `allow_once` or `ask`.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| V1 read (R7.01, R7.08, R7.11, R7.12) | Scripted `read_file` on `/tmp/roots/work/in.txt` | Decided row precedes the read; model backend receives the content in the next request | Real agent, scripted turn; inspect log order and backend request. This also confirms that roots under the agent's cwd work without `additionalDirectories` (unconfirmed until run) |
| V2 read window (R7.09) | Read with `line` and `limit` | Returned content honours both values | Host fs request test |
| V3 approved writes (R7.02, R7.10, R7.26, R7.28–R7.32) | Scripted `write_file` on an existing file, then a new file; `allow_once` plus approved Host hold | Each succeeds once; host files hold exactly the approved bytes | Real agent, scripted turns; byte comparison |
| V4 spent approval (R7.33) | Second identical write after the approval is spent | Write is held again | Host hold inspection |
| V5 multi-read and edit (R7.42, R7.43) | `read_multiple_files` of three paths; `edit_file` | Three decided rows with three reads; one read with one held write | Real agent; log and hold inspection |
| V6 missing parent (R7.27) | Write to a file whose parent is missing | Refused; no directory created | Host filesystem inspection |
| V7 durable-ops row (R7.44) | Delivered change | Row `foreign_durable_ops` is present | Review |
| N1 directory handle (R7.13–R7.15, R7.39) | Red: replace the root's parent with a symlink during the hold | No write lands outside the root; original file is unchanged or the write is refused | Swap during hold, then approve; compare both locations |
| N2 protected roots (R7.19, R7.20, R7.23–R7.25) | Red: protected descendant, containing root, equal root | Each refuses with a typed code; files byte-identical; secret unread | Configuration and use-time tests; byte comparison |
| N3 path form (R7.16–R7.18, R7.23–R7.25) | Red: `..`, `/etc/passwd`, `/tmp/other/x`, symlink escape | Each refuses with a typed code; files byte-identical; secret unread | Host fs request tests; byte comparison |
| N4 size (R7.21–R7.24) | Red: write of 128 KiB + 1; read of a file of that size | Each refuses with a typed code; files byte-identical | Boundary-size tests |
| N5 approval binding (R7.30, R7.31, R7.34) | Red: change content after approval | Write refused; file unchanged | Alter content before write; byte comparison |
| N6 denied or expired (R7.35) | Approval denied; approval expired | File unchanged in both cases | Hold tests; byte comparison |
| N7 late approval (R7.40, R7.41) | Red: `session/cancel`, then approve; then prompt the next turn | File unchanged in the same turn and the next turn | Cancel-then-approve sequence; byte comparison |
| N8 halt (R7.31, R7.36) | Red: write during a halt | Write refused; file unchanged | Halt the run before the write; byte comparison |
| N9 run or root changed (R7.37, R7.38) | Run no longer live; root mode or identity changed during hold | Write refused; file unchanged | Alter state during hold; byte comparison |
| N10 capabilities (R7.03–R7.06) | Red: no root; read-only root with a write | Method unadvertised in `initialize`; request answered -32601; files unchanged | Inspect `initialize`; send the request directly |
| N11 terminal (R7.07) | Any `terminal/*` request | Request refused | Host request test |

Verify: With a granted root a read, an approved write of an existing file and an approved write that creates a new file succeed once each and the host files hold exactly the approved bytes, driven once by the real agent through scripted `read_file` and `write_file` turns; a parent directory replaced while the approval was pending cannot redirect the write; `..`, an absolute path outside `/tmp/roots`, a symlink out of the root, a protected descendant, a root containing a protected root, content above 128 KiB, content changed after approval, a denied or expired approval and a write during a halt each leave host files byte-identical and the planted secret unread; cancel then late approval leaves the file unchanged, including in the next turn; with no root, or a read-only root for a write, the methods are not advertised and are refused.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/epic-38-host-foreign-agents.md
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (durable_operations, real_agent.client_fs)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents.md (D5, D8)
- external — https://agentclientprotocol.com/protocol/v1/file-system (read 2026-12-24)

## Notes

- Facts that changed the story: virtual `/roots/<name>` with `additionalDirectories` cannot work against the real agent (it stats and resolves roots in its own filesystem), so the prefix is `/tmp/roots/<name>`; the 1 MiB content bound could not fit a 1 MiB JSON line, so it is 128 KiB; the agent's default permission reject stops its writes before the Host sees them.
- Unconfirmed until the real-agent witness: that the agent accepts roots that are subdirectories of its cwd without `additionalDirectories` (read from filesystem.go:152-167, not run).
- Observed 2026-12-29 with the real agent (authoring probe, `tools/real-case-probe/`, GitHub runner, no network): the agent asks `session/request_permission` before `write_file` and not before `read_file`. A refused write's error text is copied into its next model request, so the refusal wording is part of the frozen corpus: JSON-RPC -32602 with the typed code as the message.
