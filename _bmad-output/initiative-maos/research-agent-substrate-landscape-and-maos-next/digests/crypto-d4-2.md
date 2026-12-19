# Digest: post-quantum signatures and algorithm agility — deepen round 2

## Findings

### NIST transition
- [timeline] (LB) NIST IR 8547 Table 2 lists ECDSA with at least 112 bits of classical security, EdDSA with at least 128 bits, and RSA with at least 112 bits; each is deprecated after 2030 and disallowed after 2035 under NIST standards and guidelines. | source: https://nvlpubs.nist.gov/nistpubs/ir/2026/NIST.IR.8547.pdf | publisher: NIST | pub: 2026-10 | accessed: 2026-12-18 | confidence: high | class: standard
- [timeline] NIST records final IR 8547 publication on 2026-10-27, with earlier federal migration deadlines applying to specified high-value and high-impact systems. | source: https://csrc.nist.gov/pubs/ir/8547/final | publisher: NIST | pub: 2026-10-27 | accessed: 2026-12-18 | confidence: high | class: standard
- [agility] NIST CSWP 39upd1 is final, published 2025-12-19 with updates as of 2026-06-29, and supersedes the original CSWP 39; it surveys replacing and adapting algorithms while preserving security and operations (stale). | source: https://csrc.nist.gov/pubs/cswp/39/upd1/considerations-for-achieving-crypto-agility/final | publisher: NIST | pub: 2026-06-29 | accessed: 2026-12-18 | confidence: high | class: standard

### C2SP signed notes and transparency logs
- [tlog] (LB) The current C2SP editor's signed-note specification assigns signature type 0x01 to Ed25519, 0x02 to ECDSA P-256/P-384/P-521, 0x04 to timestamped Ed25519 checkpoint cosignatures, 0x05 to RFC 6962 tree-head signatures, and 0x06 to timestamped ML-DSA-44 checkpoint cosignatures; 0x03 and 0xfa–0xfe are reserved. | source: https://raw.githubusercontent.com/C2SP/C2SP/main/signed-note.md | publisher: C2SP | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [tlog] (LB) ML-DSA-44 checkpoint cosignatures are present in C2SP's main-branch editor's copy, not merely a proposal; the checkpoint specification recommends them and permits use by either the log itself or another cosigner, but their signature covers only the first three checkpoint lines, not extension lines. | source: https://raw.githubusercontent.com/C2SP/C2SP/main/tlog-checkpoint.md | publisher: C2SP | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [tlog] The cosignature specification defines ML-DSA-44 for timestamped checkpoints and untimestamped subtrees, and Ed25519 for checkpoint cosignatures only; ML-DSA-44 commits to the cosigner name and is recommended for new deployments. | source: https://raw.githubusercontent.com/C2SP/C2SP/main/tlog-cosignature.md | publisher: C2SP | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [tlog] Witnesses verify trusted log signatures and consistency proofs before returning checkpoint cosignatures, persist the new checkpoint before responding, and should use ML-DSA-44. | source: https://raw.githubusercontent.com/C2SP/C2SP/main/tlog-witness.md | publisher: C2SP | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [agility] Signed-note verifier keys encode the signature type and public key, and the recommended key ID hashes the key name, newline, signature type and public key; 0xff is reserved for types without an assigned identifier, with a longer collision-resistant identifier recommended after it. | source: https://raw.githubusercontent.com/C2SP/C2SP/main/signed-note.md | publisher: C2SP | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [agility] Signed-note advises implementations to support only the signature types required for their design and avoid multiple runtime types where possible; this is distinct from a recommendation for universal runtime algorithm negotiation. | source: https://raw.githubusercontent.com/C2SP/C2SP/main/signed-note.md | publisher: C2SP | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard

### Archive renewal
- [archive] (LB) RFC 4998 calls for renewal before archive-timestamp algorithms weaken or certificates become invalid: timestamp renewal hashes and timestamps the prior timestamp without accessing archived objects, whereas hash-tree renewal rehashes and timestamps the archived objects and complete existing evidence when the tree hash becomes insecure (stale). | source: https://www.rfc-editor.org/rfc/rfc4998 | publisher: IETF | pub: 2007-08 | accessed: 2026-12-18 | confidence: high | class: standard
- [archive] Evidence records can contain timestamp chains and sequences plus verification data such as certificates, revocation information, trust anchors and policy details; they can be stored separately from the protected data (stale). | source: https://www.rfc-editor.org/rfc/rfc4998 | publisher: IETF | pub: 2007-08 | accessed: 2026-12-18 | confidence: high | class: standard

### Rust TLS and measured costs
- [rust] Rustls 0.23.44 enabled ML-DSA certificates by default in its aws-lc-rs crypto provider; the release states they can be used with private certificate hierarchies but are not supported in the public web PKI (stale). | source: https://github.com/rustls/rustls/releases/tag/v/0.23.44 | publisher: rustls project | pub: 2026-09-07 | accessed: 2026-12-18 | confidence: high | class: features
- [cost] (LB) In Ghostable's benchmark on an Apple M1 Ultra, Go 1.27.4, 512-byte messages and parsed public keys, median Ed25519 sign/verify times were 21.22/43.34 microseconds versus 442.98/116.45 microseconds for randomized ML-DSA-65; public keys were 32 versus 1,952 bytes and signatures 64 versus 3,309 bytes. | source: https://raw.githubusercontent.com/ghostable-dev/ghostable/main/docs/security/pq-benchmarks.md | publisher: Ghostable project | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features

### Agent receipts
- [agents] (LB) Obsigna's accepted 2026-12-05 ADR describes current receipts as Ed25519-only and chooses a future RFC 10073 ML-DSA-65/Ed25519 composite profile, explicitly saying implementation and specification changes follow and require human approval. | source: https://raw.githubusercontent.com/agent-receipts/obsigna/main/docs/adr/0040-signature-algorithm-agility.md | publisher: Agent Receipts / Obsigna | pub: 2026-12-05 | accessed: 2026-12-18 | confidence: high | class: trajectory
- [agents] The same ADR specifies a planned signed key-rotation transition, verifier-maintained active algorithm and post-quantum minimum class, and an independently trusted migration anchor to prevent forged pre-migration forks after a classical signature break. | source: https://raw.githubusercontent.com/agent-receipts/obsigna/main/docs/adr/0040-signature-algorithm-agility.md | publisher: Agent Receipts / Obsigna | pub: 2026-12-05 | accessed: 2026-12-18 | confidence: high | class: trajectory
- [archive] Obsigna's ADR proposes anchoring genuine migration and checkpoints before a break to an external sink whose integrity is not itself dependent on a classical signature; this is a project design decision, not a general transparency-log standard. | source: https://raw.githubusercontent.com/agent-receipts/obsigna/main/docs/adr/0040-signature-algorithm-agility.md | publisher: Agent Receipts / Obsigna | pub: 2026-12-05 | accessed: 2026-12-18 | confidence: high | class: trajectory

## Contradictions
- The first-round assumption that a post-quantum C2SP cosignature might still be only proposed is superseded by the main-branch 0x06 ML-DSA-44 definition. These sources are editor copies; stable-version publication date and implementation deployment were not checked.
- NIST CSWP 39's original version is superseded, not the current final version; 39upd1 is final with a 2026-06-29 update.

## Leads
- Search results pointed to crates.io entries for ml-dsa 0.1.3, aws-lc-rs 1.20.0 and libcrux-ml-dsa 0.0.13, but these pages were not read and release dates, latest status, audit claims and ed25519-dalek remain unverified.
- Microsoft Learn search results show an ML-DSA signing options API marked prerelease and a Managed HSM key-types page; product and availability details require reading primary documentation, not inferring from an SDK API.
- The NIST CSWP 39upd1 PDF is linked from its publication page; inspect its text for exact format and algorithm-negotiation recommendations.

## Looked for, not found
- Searched for Microsoft Key Vault and Managed HSM ML-DSA status, but did not read enough vendor documentation to establish actual service availability.
- Searched for Rust crate releases and audit status, but did not establish dated versions for all four crates or whether RustCrypto ml-dsa has an audit.
- Searched for agent receipt signature and post-quantum choices; Obsigna was established, but AgentAudit, agentgateway and SINT were not independently checked.
- C2SP editor specifications were read for cosigning and witness behavior, but no dedicated transparency-log checkpoint re-anchoring or re-signing standard was established.
- CSWP publication page was read, but its concrete identifiers, configured or negotiated sets, and hard-coding recommendations were not established from the PDF.

## Sources read
1. https://csrc.nist.gov/pubs/ir/8547/final — NIST, 2026-10-27.
2. https://nvlpubs.nist.gov/nistpubs/ir/2026/NIST.IR.8547.pdf — NIST, 2026-10.
3. https://raw.githubusercontent.com/C2SP/C2SP/main/signed-note.md — C2SP, undated.
4. https://raw.githubusercontent.com/C2SP/C2SP/main/tlog-checkpoint.md — C2SP, undated.
5. https://raw.githubusercontent.com/C2SP/C2SP/main/tlog-witness.md — C2SP, undated.
6. https://raw.githubusercontent.com/C2SP/C2SP/main/tlog-cosignature.md — C2SP, undated.
7. https://www.rfc-editor.org/rfc/rfc4998 — IETF, 2007-08.
8. https://csrc.nist.gov/pubs/cswp/39/upd1/considerations-for-achieving-crypto-agility/final — NIST, 2026-06-29.
9. https://raw.githubusercontent.com/ghostable-dev/ghostable/main/docs/security/pq-benchmarks.md — Ghostable project, undated.
10. https://raw.githubusercontent.com/agent-receipts/obsigna/main/docs/adr/0040-signature-algorithm-agility.md — Agent Receipts / Obsigna, 2026-12-05.
11. https://github.com/rustls/rustls/releases/tag/v/0.23.44 — rustls project, 2026-09-07.
