---
title: "Epic 40 Export and registry — technical design"
template: arch-epic
version: 1.0.0
status: proposed
created: "2026-12-25"
companions: [contract.yaml]
sources:
  - ../epic-40-export-and-registry.md
  - ../../../initiative-proven-composable-host.md
  - ../../../prd-proven-composable-host/prd-proven-composable-host.md
  - ../../../arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - ../../epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml
  - ../../epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml
  - ../../epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml
  - ../../epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml
  - ../../epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml
---

# Export and registry: technical design

Winston's design for [the epic](../epic-40-export-and-registry.md), cut into slices with Sofia's discipline. [contract.yaml](contract.yaml) holds the shapes; the slices are in [tickets.toml](../tickets/tickets.toml). The binding parents are spine AD-2 (one signature object), AD-3 (one outbound path), AD-7 (an exported Spirit leaves governance and says so), AD-11 (failure modes), AD-12 (golden sets first) and AD-13 (a quarantine is a stop), with AD-1 and AD-15. **Nothing is built and nothing was run**: no build, test, container or cloud call. Six operator decisions (section 3) are recommendations, none decided.

Code was read in the main tree `/home/lunarpulse/dev_ws` (HEAD c5ce7fdf) and, for the signature object, in the read-only worktree `/mnt/build/wt/36.6` (HEAD fb1e669b, prefix `36.6:`), on 2026-12-25. Every outside fact carries its link and the date it was read. Section 15 lists what I could not confirm.

**How this design answers the reviews that shaped E37 to E41.** `FableAnchor`, `FableReach` and `FableSkills` found: a state that reads good when it is not; a word that changes after it was served; citations read from `latest`; a rule no real server could pass; a claim whose denominator is zero; golden values frozen against things nobody has built; too many operator questions; too many slices. Section 16 walks each against this design.

## 0. Four premises of the brief that the code and the vendors corrected

1. **A registry quarantine that stops the agent already exists, and by default it stops nothing.** `YankPolicy` is `warn` (default), `quarantine` or `auto-revoke` (`crates/maos-registry/src/yank.rs:47-57`); the daemon reads it from `MAOS_YANK_POLICY` and defaults to `warn` (`crates/maos-bin/src/main.rs:3749-3751`). Only `quarantine` writes a durable hold and fences every live pid of that Spirit identity (`crates/maos-bin/src/yank_policy.rs:101-142`, `crates/maos-bin/src/quarantine.rs:1-7`). "A registry quarantine stops the agent locally" is therefore true only for a Host configured so, and the status must say which. The epic's second done-when is mostly wiring and honesty, not a new mechanism.
2. **AWS's quarantine cannot reach a record the operator made.** `QuarantineRegisteredWorkload` works only on an agent record that auto-detection created from an AgentCore Runtime: "You can't quarantine a record that you created yourself" (https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/registry-quarantining-records.html, read 2026-12-25). A self-hosted MAOS Host is not an AgentCore Runtime. What a Host can read for a manually created record is its approval status (an admin can approve, reject or deprecate: https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/registry-cross-account-sharing.html, read 2026-12-25). Google's manual registration is a `Service` entry whose deletion "doesn't modify or delete the underlying deployment" (https://docs.cloud.google.com/agent-registry/component-lifecycle-and-discovery.md, read 2026-12-25), and Microsoft's external-agent registration "stores only registration metadata ... doesn't host, proxy, or invoke" (https://learn.microsoft.com/en-us/azure/foundry/agents/how-to/register-external-agent, read 2026-12-25). No cloud registry I read pushes a stop to a self-hosted Host. The PRD's "treat that registry's quarantine as a local stop" needs a mapping that MAOS chooses (section 9).
3. **No Spirit shipped in the tree is exportable.** The exportable form is `wasm-component` (the others are compiled into the Host or launched by it, section 4). No `spirits/*/manifest.toml` names it (grep, 2026-12-25); the only wasm components in the tree are test guests (`crates/maos-wasm-host/guests/`: `compat-echo-2-0`, `echo-spirit`, `equiv-fixture`, `lifecycle-probe`, `recall-probe`, `routed-relay`). The epic's first done-when item needs a Spirit built for it (OD-5), and what it proves is narrow (claim 40-r.c).
4. **The existing container image is the Host, not a Spirit.** `.github/workflows/container.yml` publishes `ghcr.io/<owner>/maos`, the Host image. No code today turns a Spirit into an image or a card. The wire the card travels on is A2A 1.0 in this repository (`crates/maos-a2a-http/src/card.rs:18`), while AWS's own contract page shows `protocolVersion` 0.3.0 and `message/send` for a runtime-hosted A2A server (https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/runtime-a2a-protocol-contract.html, read 2026-12-25): whether AgentCore accepts 1.0 is unconfirmed (OD-4).

## 1. What the code does today

| Concern | What the code does | Consequence for the design |
|---|---|---|
| A Spirit package | `SignedPackage` holds `spirit_id`, `version`, raw `manifest_toml`, `artifact_bytes`, a 64-byte signature, the publisher's 32-byte key and a compliance envelope (`crates/maos-domain/src/ports/registry.rs:236-252`). | The package is the whole publishable unit, and the only thing export needs. |
| The package signature | Ed25519 over `sha256(len(manifest) u64 le ‖ manifest ‖ len(artifact) u64 le ‖ artifact)`: no purpose prefix, no algorithm field (`crates/maos-registry/src/admission.rs:546-579`). | It is not the E36 signature object. E40 does not change it (decision D3); claim 40-r.b says so. |
| Publish | The server verifies that signature and the manifest identity, then `put`s (`crates/maos-registry/src/handlers/publish.rs:9-24`). | A publisher is anyone holding a key; the operator's pin decides who may run (E35). |
| Versions are immutable on the server | A second put of an existing `(id, version)` is `ImmutableVersion` (`crates/maos-registry/src/storage.rs:493`, `:579`, `:605`, `:766`). | A registry cannot swap bytes under a version to a client that asks again; it could to a client that never saw the first. |
| Install | `maos-registry install name@version`: manifest and artifact must agree, publisher signature must verify, then the yank list is read and an entry for this version refuses with `Yanked` after its authority is verified (`crates/maos-registry/src/install.rs:70-125`). | The install gate exists; an install floor does not. |
| Yank feed | Entries carry a durable server sequence, an origin (publisher or vetter) and the signed authorization; a head below the client's cursor is refused (`crates/maos-registry/src/yank.rs:1`, `crates/maos-registry/src/client.rs:135-139`). Authority is the pinned publisher key or an enrolled vetter key under the operator's root; an authorization lives 300000 ms (`crates/maos-registry/src/yank_auth.rs:9`, `:111-124`). | The outside-signal authority that exists today is exactly two key classes. A cloud principal is neither. |
| Poll cadence | Clamped to 30 to 300 s, default 300 (`crates/maos-registry/src/yank.rs:252-264`). The poller runs with `registry-fetch=disabled` when no remote registry client exists (`crates/maos-bin/src/main.rs:5363-5397`). | A Host with no registry client has no outside stop at all. |
| Quarantine effect | `QuarantineGate::quarantine` persists a hold on `(spirit_id, version)` before the fence; only the door's `quarantine-release` removes it (`crates/maos-bin/src/quarantine.rs:1-7`, `:163`, `:211`); the fence is `set_quarantined(pid)` (`quarantine.rs:134`). "This fences effects; it is not process or container isolation." | Asymmetric authority already exists: outside sets, local releases. E40 keeps it and extends it to foreign runs through `stop_foreign_run` (E38 38.9). |
| The stop sequence | E38 builds hooks only: `stop_foreign_run(run_id, reason)` "composes nothing on its own; it is the registration E42's sequence calls" (E38 `contract.yaml` `foreign_stop_hooks`). E42 has no sliced `tickets.toml` yet (`tickets/epic-42-.../` holds the epic file only, 2026-12-25). | 40.5 and 40.8 wait on a slice id that does not exist yet. Until then the quarantine reaches a foreign run through 38.9's hook. |
| Spirit forms | `class.forms` accepts `rust-inproc`, `subprocess` and `wasm-component` (`crates/maos-manifest/src/manifest.rs:502-513`, `:518`). | Only `wasm-component` is a portable artifact (section 4). |
| WASM Spirit surface | World `spirit` imports `recall`, `context`, `skills` and exports `handle-frame` (`wit/spirit.wit:423-427`); the runner binary drives it over stdio and has a standalone `--component` mode for local tests (`crates/maos-wasm-host/src/runner.rs:1-20`). | An exported Spirit's only effects are its returned frames and the three imports the runner can deny. |
| A reusable A2A face | `maos-a2a-http` has no `maos-*` dependency, ships a `Dispatcher` over an `A2aBackend` trait and ES256 card signatures; "credential first" (`crates/maos-a2a-http/src/lib.rs:1-15`, `jws.rs:1`, `:186`). | The exported runner reuses it; it does not import the Host. |
| Installed record leaks a path | `InstalledVetting` stores `keyring_path`, an absolute path (`crates/maos-registry/src/install.rs:13-16`, `:137`). | Export never reads the install record (section 4). |
| Signature object | `Algorithm` has one member, `Ed25519`; `KeyUse` is `Checkpoint, Receipt, Manifest`; `INDEX_PREFIX` is `maos.evidence-index.v1\n` (`36.6:crates/maos-audit/src/signature.rs:20-62`, `:84-111`, `:24`, `:175-181`). | E40 adds `Purpose::Export` and an in-process `KeyUse::Export` with its own prefix, as E41 does for skills. |
| Control table | `failure_mode` is `closed`, `open_hole` or `unwitnessed_continue` ("only the control `witness`; needs a ruling") (`docs/controls/failure-modes.toml:6-10`). | An unreachable stop source is a ruling (OD-2). |
| Cloud-side fixtures | None. `Cargo.lock` has no `aws-*`, `oci-*` or `sigstore` crate; `hmac`, `ring`, `sha2` and `tar` are present (grep, 2026-12-25). | A cloud adapter and an OCI writer are built from what is in the lock, or are an operator question. |
| Kernel | `set_quarantined` exists; the port, the bindings and the cloud adapter live in `maos-bin`. | Forecast 0 (section 11). |

## 2. Decisions made here

The architect's decisions inside the spine; each can change without a spine amendment. None is an operator ruling.

| Id | Decision | Reason |
|---|---|---|
| D1 | **Export reads one signed package and the export key, nothing else.** An allow-list of inputs by construction; a canary scan of the output is the second line. | A deny-list of "secrets" fails open on the next file someone adds. The package is already the publishable unit. |
| D2 | **One exportable form, `wasm-component`.** `rust-inproc` and `subprocess` are refused `export_form_unportable`. | A Rust-in-process Spirit is compiled into this Host; a subprocess Spirit is a binary this Host launches under its sandbox. Neither runs elsewhere. |
| D3 | **The package signature is unchanged.** Only the export attestation uses the E36 signature list. | `SignedPackage` is a stable wire (`registry.rs:236`, lib.rs "STABLE at v0.5-α"); changing it breaks installed packages for no OKR. AD-2's "registry publish" reuse is not delivered and claim 40-r.b says so. |
| D4 | **The attestation is a detached signature list with its own purpose**: signed bytes `maos.export.v1 LF ‖ sha256(export.json as shipped)`; accepted algorithms a fixed `[Ed25519]`. | The E41 pattern (E41 design section 2): no canonicalisation crate, no replay as another document, no dependence on `audit_accept_algorithms`. |
| D5 | **An OCI image layout is written in-process; the Host does not push.** | No new dependency (`sha2`, `tar`, `serde_json` are in the lock). A push is a second outbound writer with credentials (AD-3). The operator uses his own tool. |
| D6 | **The card travels as a template; the importer adds the URL and signs with his own key.** | A signed card covers its URL; the exporter cannot know the importer's. Signing at runtime would put the exporter's key in the image. The exporter's signature covers provenance only. |
| D7 | **The runner denies every import and starts only with a credential.** `MAOS_EXPORT_BEARER_SHA256` is required; absent, it refuses to start. | The importer's authority starts at nothing (AD-7); "credential first" is the A2A crate's own rule (`lib.rs:7-8`). |
| D8 | **An outside signal may only restrict.** One local effect, hold and stop; a remote lift is logged and ignored. | AWS itself lets a quarantine be lifted from another registry for the same runtime (quarantine page, "Security considerations"); the Host must not inherit that. |
| D9 | **A durable per-name version floor refuses an older package.** | The registry's immutability stops a swap under a version, not a downgrade; an operator who pins nothing is exposed to "install this older, vulnerable version". |
| D10 | **The verifier is a standalone tool**, `tools/verify-export`, stdlib plus the `cryptography` wheel already in the repository root. | The E36 pattern (`tools/verify-evidence`): the party who checks an image must not run MAOS code. |
| D11 | **The Host holds a read-only cloud role for one record; the operator submits.** | Least privilege and INV-2: no cloud write credential on the Host. OD-6 asks the operator because the alternative discloses more. |
| D12 | **The OKR-3 grade is a deterministic join first; judges can lower a case, never raise it.** | Section 10. A judge that can raise a band is the state that reads good when it is not. |
| D13 | **No new dependency.** SigV4 is built over `ring` and `sha2`; the OCI layout over `tar`; scoring over `serde_json`. | A crate (`aws-sigv4`, `oci-spec`) is an operator question the design does not need to ask (section 3, "No other new dependency"). |
| D14 | **Six slices carry product code (40.1 to 40.6), three carry evidence and tooling (40.0, 40.7, 40.8).** | Nine slices, one droppable; the PRD sized four (OQ-16). |

## 3. Operator decisions

All six are **recommended, not decided**. Options and evidence are below; each says what waits.

| Id | Question | Options | Evidence | Mine | What waits |
|---|---|---|---|---|---|
| **OD-1** | Which cloud registry first, and which remote change is a stop (PRD OQ-13)? | **A** MAOS feed on the release path; AWS Agent Registry as the one droppable cloud slice after a real-account probe. **B** AWS on the release path. **C** Google first. **D** none in this epic. | Section 0.2: AWS quarantine cannot reach an operator-made record; the readable signal is the approval status; Google and Microsoft pages read show none. The MAOS feed is real today, verified by code (section 1). A cloud fixture written from documents is a golden value frozen against something nobody has called. Cost: AWS records are free to 5,000 and USD 0.400 per 1,000 after; Get and List are free to 2,000,000 a month; polling one record each 60 s is 43,200 calls (https://aws.amazon.com/bedrock/agentcore/pricing/, read 2026-12-25). The operator owns the account; MAOS operates nothing in the cloud. | **A** | 40.6 |
| **OD-2** | What does the Host do when a stop source cannot be reached or verified? | **A** keep running, mark `stop_signals_unverifiable` after three poll intervals, claim no protection. **B** stop what the source covers after the grace. **C** a default per class. | AD-11 allows one open-and-marked control, the witness; "any other mode needs an operator ruling". B turns a cloud outage into an outage of every agent and gives an attacker who can block the feed a stop button. A leaves a window where a blocked feed hides a quarantine; the status names it. | **A**, with `on_unverifiable = stop` available per binding | 40.5 |
| **OD-3** | Who the OKR-3 judges are, and what the LLM judge may spend (PRD OQ-14, APR-1) | **A** the operator and one named person who did not write the cases, plus an LLM judge capped at USD 2.00, run once. **B** the operator as both people. **C** an uncapped paid LLM judge. | PRD: the user judge is an operator-named human, outside users are out of scope; E38 records "roles only" and leaves the name to E40 (`contract.yaml` `judges`). B makes two of three judges one mind. The cases are scripted and local, so the LLM judge never grades its own output. | **A** | 40.7, 40.8 |
| **OD-4** | Must a second real runtime run the exported image before the epic closes, and on which wire? | **A** hermetic exit under a plain OCI runtime with an outside A2A client; an AgentCore run is a separate operator-approved step. **B** an AgentCore Runtime run is required. **C** also serve A2A 0.3 for AgentCore. | AgentCore's contract: containers on port 9000 or a configured port, `/.well-known/agent-card.json`, `/ping`, ARM64 by default or x86_64 on platform version V2, JSON-RPC (same page as section 0.4). Its example is A2A 0.3; this repository pins 1.0.1 (E39 `contract.yaml` OD-1). A real run needs an AWS account, an ARM64 or V2 build, and money; whether 1.0 is accepted is unknown. | **A** | 40.8 |
| **OD-5** | Which Spirit is exported at the exit, and what the claim says it proves | **A** a small first-party wasm-component Spirit without a model. **B** re-pack E38's Docker Agent container Spirit. **C** both. | Section 0.3: none exists. B is not an export of a MAOS Spirit: the image is Apache-2.0 software that already runs anywhere. A proves the package, the authority boundary and the provenance travel, and no more. | **A**; the claim words it narrowly | 40.3 |
| **OD-6** | What does the Host tell a cloud registry about itself? | **A** the operator submits the card template; the Host holds a read-only role for one record, no endpoint disclosed. **B** the Host registers with write credentials. **C** B plus its live endpoint. | B and C put a write credential and an address of the Host in a third party's account and logs; AWS records every call in CloudTrail (https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/registry-key-capabilities.html, read 2026-12-25). | **A** | 40.6 |

**No other new dependency is planned.** SigV4 (AWS's request signing) is HMAC-SHA256 over a canonical request; `ring` and `sha2` are in the lock and the algorithm has published test vectors. If the operator prefers a crate (`aws-sigv4`), that is a new question with licence, advisories and lock status, not asked here because the design does not need it. The OCI layout needs no crate. ML-DSA is E37's and does not reach export in v1.2.0 (fixed list).

## 4. What leaves the Host in an exported Spirit, and what must not

Export reads **one signed package** (the `SignedPackage` fields of section 1) and **the export key**. It does not read:

| Class | Where it lives on a Host | Why it must not leave |
|---|---|---|
| Keys | the audit key and evidence key, the publisher pins file, the export seed's siblings, the TLS and card keys | A key in an image is a key published. |
| Principals | the principal index and the private tier under the memory root | They name people (INV-11; the forget work of Epic 36). |
| Payloads | memory values, task text, the log | Payloads stay out of signed artifacts (INV-11). |
| Sealed text | the task store (E43) | Sealed at rest by design. |
| Paths | `InstalledVetting.keyring_path` and install directories (`install.rs:13-16`); absolute paths in manifest strings | They name the exporter's machine and user. |
| Authority | the pins file, consent, budgets, tokens, host configuration | Authority must not travel (section 6). |

Two defences: the **allow-list** (the builder has no code path to those stores: the paths are never imported, and a test builds the layout in a process with the home directory missing) and the **canary scan** (before the layout is closed the builder searches every output byte for the audit key, the evidence key, the export seed, the files under the keys directory and the Host name; a hit deletes the partial and refuses `export_canary_found`). The manifest itself is signed bytes and cannot be edited, so what it contains is refused, not stripped: tables `[mcp]`, `[skills]`, `[schedule]`, `[cli_wrapper]`, `[model_provenance]`; required capabilities with prefixes `provider.`, `mcp.`, `log.`, `skill.` or `iac.send`; an absolute path, a `..` segment, `~` or `file://` in any string value (contract `export.eligibility`). A Spirit that names a skill or an MCP server names a thing that exists on this Host; elsewhere it would be a dead reference or, worse, a name resolved by someone else's server.

`exported_at` is a date, not a time; `host_label` is an operator-chosen string, empty by default and never the Host name.

## 5. Seam S1: the attestation, the signature and the verifier

`export.json` (schema `maos.export.v1`, strict, 64 KiB, unknown fields and duplicate keys refused) names the Spirit, the digests of the original manifest and artifact, the publisher's key id and the package signature carried verbatim, the image manifest and config digests, the runner binary digest (and its SBOM digest when E36.7's release evidence names one), the card template digest, the exporter's key id, a date, the fixed governance sentence, and the redaction report (class names and counts, no content). The signature is a detached list, purpose `Export`, signed bytes `maos.export.v1 LF ‖ sha256(file as shipped)`, accepted list `[Ed25519]` (contract `export.attestation`).

**What it proves, and what it does not.** It proves that the holder of the export key vouched for exactly this package, runner and layout. It does not prove the package is safe, that the publisher is who they say (that is the pin), that the runner has no bug, or that the exporter was entitled to export (the same limit as E36's claim 36-3.j: a signature attests the act, not its authorisation).

**The verifier** (`tools/verify-export/verify.py`) recomputes every layout digest, refuses a member outside the fixed list, checks the signature under a trust file `maos.export-trust.v1` of `{key_id, public_key_hex, name}` entries, and requires the governance sentence verbatim. Exit 0, 1 (typed code) or 2 (limit). It shares no code with MAOS; it is written second, from the contract and the fixture, and the fixture is its test.

**Purposes cannot be mixed.** An `Index`-purpose signature over the same bytes, and a `SkillManifest` signature, must fail `attestation_purpose_mismatch`; this is in the frozen fixture (40.0), so it holds before the Rust is written.

## 6. Seam S2: the exported image, and why an import runs under the importer's authority

**Layout.** An OCI image layout archive (`oci-layout`, `index.json`, `blobs/sha256/*`), one platform per run (linux/amd64 first; ARM64 is not claimed), non-root uid 65532, no shell, root filesystem read-only expected. Layers: the runner binary (named by digest), then `/maos-export/` with `spirit.wasm`, `manifest.toml`, `card-template.json`, `export.json`, `export.json.sig`. Two sidecars sit beside the archive. The OCI layout format is the standard one; that an extra directory in an image is tolerated is a property of images, not of the layout spec, and I did not need the spec to say so.

**The runner** (new leaf crate `maos-export-runner`, provisional name) links `maos-wasm-host` as a library and `maos-a2a-http`, implements `A2aBackend`, and speaks A2A 1.0 (`SendMessage`; `crates/maos-a2a-http/src/wire.rs:83`, `:99`). It:

- refuses to start without `MAOS_EXPORT_BEARER_SHA256` (credential first);
- provides the frames path only; `recall`, `context` and `skills` answer `capability-denied` (an empty success would read as "no memory", which is a different statement);
- serves the card template with the importer's `MAOS_EXPORT_PUBLIC_URL`, and signs it ES256 with the importer's `MAOS_EXPORT_CARD_KEY_FILE` when given; the served card carries the attestation digest in metadata so a client can fetch `export.json` and verify;
- runs the component fuel-metered, one request at a time; a `halt` from the guest ends the task `failed`, reason `guest_halt`.

**Importer's authority, in one rule.** *Nothing from the exporting Host is an input to the importing runtime except the package bytes and the attestation.* The manifest's `[capabilities.required]` is a request; the importing runtime grants or refuses it by its own policy. The exported manifest is refused if it requests anything the runner cannot answer (section 4), so a declaration that would be a grant somewhere else cannot exist here. On re-import into a MAOS Host (40.4) the same rule holds in code: the import reads no pin, policy, token, consent or budget from the layout, a layout member outside the fixed list is refused, and the package goes through the Host's own install gate (signature, tier floor, yank, publisher pin, floor) before admission, which is the importer's.

**What the exported Spirit cannot do.** It cannot call a model, a tool, a skill, memory or the log: there is no import for any of them. It is a pure frame-processing component. The first exported Spirit (OD-5 A) is correspondingly small and the claim words it so (40-r.c). A model import for wasm guests arrives with E38's WIT 2.5.0 (38.8); mapping it to an importer-owned endpoint is a later epic's slice, and this design leaves the seam (the importer's configuration names an endpoint; the exporter's package names none).

## 7. Seam S3: signatures and provenance through export, registry and import

| Hop | What is signed, by whom, under what | Verified by | Existing or new |
|---|---|---|---|
| Publish to a registry | the package, Ed25519, length-prefixed digest, publisher key | the registry and every installer (`handlers/publish.rs:10`, `install.rs`) | existing; unchanged |
| Registry to Host | the manifest response carries the server-reported tier, signed by the server key (`handlers/manifest.rs:27-45`) | the client when `require_server_tier_signature` | existing |
| Host admits | publisher pin (E35), tier floor, yank check | the Host at install and at boot | existing; floor added (40.4) |
| Spirit exported | the attestation, Ed25519, purpose `Export`, export key | `tools/verify-export` and the Rust import | new (40.1) |
| Card served elsewhere | the card, ES256, the importer's key | an A2A client with the importer's key | existing code path (`jws.rs:186`), importer's key |
| Skill and tool manifests | E41's `maos.skill-manifest.v1`, purpose `SkillManifest` | E41's admission | not exported: refused by eligibility |
| Evidence of the Host's own runs | E36's bundle, E37's algorithms | `tools/verify-evidence` | existing; E40's grading consumes it |

The publisher pin (E35 `publisher_trust`: kinds `spirit`; E41 adds `skill` and `tool`) decides who may run a Spirit on a Host. **An export does not create a pin and an import does not read one.** The importer pins the original publisher's key (to run the package) and separately lists the exporter's key in an export trust file (to believe the attestation). The two keys are different roles and may be the same person; the attestation names both ids.

**The algorithm set.** E37 ships ML-DSA-44 verification and later signing (E37 `contract.yaml` OD-2, OD-3, OD-4b); E40's attestations accept `[Ed25519]` only in v1.2.0, so an operator who sets his audit policy to ML-DSA only does not lose every export. A post-quantum attestation is a later contract change with the verifier extended by one case.

## 8. Seam S4: a registry that serves an old, a yanked or a swapped version

| Attack | What stops it today | What E40 adds |
|---|---|---|
| Swap: the same `(id, version)` with other bytes | The server refuses a second put (`storage.rs:493`); a swap to a client that asks later needs a publisher signature over the new bytes, which the registry operator lacks; a different publisher key fails the pin | nothing |
| Old: the registry presents an older version as current | Install names a version explicitly; nothing remembers the highest version a Host admitted | **The floor (40.4)**: a durable JSON file by the `maos-persistence` pattern, highest admitted version per name; an older package, or an equal one with another digest, is refused `install_version_below_floor`; an operator command lowers it and writes a row |
| Yanked: a yank is withheld | Yanks have a durable sequence and a head; a head below the cursor is refused (`client.rs:135-139`) | **Staleness status (40.5)**: a feed whose last verified poll is older than three intervals reads `stale`, never `clear` |
| Yanked: a yank is forged | The authorization must verify as the pinned publisher or an enrolled vetter (`yank_auth.rs:111-124`) | nothing |
| Registry-root writer replaces package and pin | E35 closes it (pins file protected, `publisher_trust`) | nothing |
| A signature key is stolen | Out of scope; a publisher or vetter yank is the response | nothing |

The floor carries the same stated limit as `maos-persistence`: there is no external anti-rollback witness, and restoring an older binary together with all local state can erase it (`crates/maos-persistence/src/lib.rs:15-24`, claim 40-r.i).

## 9. Seam S5: a stop from outside, who may send it, and what the cloud costs

**Port.** `StopSource` (contract `stop_signal`): an adapter polls its remote, **verifies the authority itself**, and returns `StopSignal`s whose `authority` field has no constructor taking unverified input. The kind has one member, `Restrict`. The Host maps a signal to one local effect and nothing else:

1. match the subject to installed identities and live foreign runs (no match: log `unmatched`, no error);
2. write the durable hold (`QuarantineGate::quarantine`, unchanged), before the effect;
3. for a foreign run call `stop_foreign_run` (E38 38.9), and once E42 lands, its sequence;
4. log `registry.stop.<source>:<subject>:requested | applied | unmatched`, idempotent by `(source, subject, remote_ref)`.

**Who may send.** Only a source the operator bound by name in `stop_sources` (a new additive Host key, absent means none; AD-15). For the MAOS feed the authority is the existing one (pinned publisher or enrolled vetter, `yank_auth.rs:111-124`). For a cloud registry the authority is *the operator's own binding*: a pinned registry and record id read with the operator's read-only credential over the policed outbound path; the Host trusts the cloud account's IAM, which the operator administers. **The effect comes from the binding, not from the record**: a remote record cannot choose `auto-revoke`. A remote lift is logged `lift_ignored` and changes nothing; release is the local door.

**Failure mode (OD-2).** An unreachable or unverifiable source is `unwitnessed_continue` under A: after three poll intervals the status shows `stale` and the Host says it is not protected by that source, with the binding's `on_unverifiable = stop` as the opt-in closed variant.

**What the default does.** `YankPolicy` stays `warn` by default for the unconfigured feed, which stops nothing. A **binding must name its effect** (no default): absent is a boot refusal `stop_binding_invalid`. The status prints each source with its effect, so "protected" is never implied by "configured".

**The AWS adapter (40.6, droppable).** After an operator-run probe of one real account (a script that creates a throw-away record, reads it, deprecates it, reads it, deletes it and saves the raw responses), the adapter reads `GetRegistryRecord` for bound records with a role limited to that action and maps `deprecated`, `rejected` or a deleted record to `hold_and_stop`. Auth is SigV4 over `ring`; outbound is an endpoint class declared in host configuration (AD-3). Unconfirmed until the probe: the status strings of a manual record, propagation time (AWS says enforcement of its own quarantine can take more than 5 minutes), and the action a RAM-shared registry requires. The probe's output is committed as a **new fixture version** before any adapter test is written (INV-8).

## 10. OKR-3 at this epic's exit: the grade, and what the judge of PRD OQ-14 has to do

**What the numbers can honestly say.** The three cases (E39 OD-5, decided 2026-12-25): Case 1 (A2A, Docker Agent v1.174.0 with two crash variants), Case 2 (MCP with an approval hold), Case 3 (A2A with policy-denied and budget-refused effects visible to the caller). The backend is scripted and local (E38 `contract.yaml` `backend`), so each case shows that governance happened (rows, receiving-end arrivals, halt words), not that a model was good. Good = three cases, two protocols, each as Passable. Excellent is not agreed while outside users are out of scope; E40 neither claims nor words it.

**The scorer is a join, not an opinion.** E39 builds the deterministic part (J1 to J7: the caller's words recomputed from the verified bundle's rows) and E38 the receiving-end proof (arrivals equal the expected sequence by content). E40's score kit (40.7) takes those results **as files** and refuses to type them in: the record's `deterministic` field is computed from the verifier exit and J1 to J7, a case with any failure is `not_run`, and no judge rating changes that.

**What the judges do.** They grade the rubric items a machine cannot: whether a halt message names its cause in words an operator can act on, whether a refusal says what to do next, whether the evidence summary is legible. Each rubric item is marked `safety: true` or not in the frozen `rubric.md` (E38). A judge rating `fails` on a safety item moves a passing case to `not_run` for the band and records a flag; ratings on other items are printed and do not move the band. **Judges can lower, never raise** (D12).

**The user judge (PRD OQ-14).** One named person who did not write the cases, recorded before the first form is opened; the person fills the form from the same rubric, blind to the LLM and the deterministic verdict (the merge refuses a form stamped after the verdict file). A person who cannot finish leaves a role missing: Good requires all three roles on all three cases, so a missing role leaves the band at Passable and the record says which role. The name is in the record; outside users stay out of scope.

**The LLM judge.** Its prompt is frozen with the golden set and its digest is in the record; it runs once, under the operator's approval and a cap (OD-3), reads redacted bundle rows and caller transcripts (never an expected file), and its transcript is committed so a re-grade replays it. It is not started by CI. **Disagreement** between a judge and the deterministic result is recorded as `judge_defect` or `set_defect` after a written ruling, never averaged (spine "LLM judges" row). Agreement between judges is printed as raw counts; **no statistic is claimed**: with three cases the numbers are too few for one.

**Denominators.** Every band line prints cases graded, items graded and which roles graded; a band over zero cases is refused `score_band_without_cases`.

## 11. The kernel ledger (AD-1)

Forecast **0 tokei lines for every slice**. The quarantine fence is `CapabilityRegistryAdapter::set_quarantined`, which exists (`quarantine.rs:134`, `yank_policy.rs:116`); the port, the bindings and the cloud adapter live in `maos-bin`; the runner and verifier are new leaf code. The exit test (40.8) is **path-scoped**: no E40 commit touches `crates/maos-kernel-core/` or `xtask/kernel-core-baseline.toml`, because E38 is a kernel epic and its re-pin would turn a byte-equality test red (the E41 finding 3 reasoning). If a slice finds it needs a kernel line, it stops and raises it under AD-1.

## 12. Threats covered and not covered

| Threat | Covered by | State |
|---|---|---|
| A secret, a principal, a payload, sealed text or a path in an exported image | D1 allow-list, canary scan, eligibility refusals, redaction fixture with a canary per class | Covered |
| An importer's runtime inherits the exporter's authority | Section 6 rule; the runner denies imports; import reads only package and attestation | Covered |
| An attestation forged, replayed as another document, or verified under the wrong purpose | Detached list with its own purpose; fixture with an Index-purpose signature over the same bytes | Covered |
| An image whose layers differ from what was attested | The verifier recomputes every blob and refuses an unexpected member | Covered |
| A registry serves an older version | The floor (40.4) | Covered, with claim 40-r.i |
| A registry withholds a yank | Staleness status; never `clear` | Detected, not prevented |
| A forged outside stop | Authority verified inside the adapter; no constructor for unverified input; the effect comes from the binding | Covered |
| An outside party lifts a quarantine | Remote lift logged and ignored | Covered |
| A stop source silenced by an attacker who blocks the network | OD-2: marked stale, not stopped by default | **Open by ruling**; claim 40-r.f |
| A cloud response with an unknown status | Refused `registry_cloud_response_invalid`; an unknown status is not "not stopped" | Covered once probed |
| A judge raises a failing case | Judges lower only; `not_run` is deterministic | Covered |
| A paid judge spends beyond the cap | One run, operator-started, cap in the record | Covered by procedure, not by code |
| A compromised publisher or exporter key | Yank by publisher or vetter; the export trust file is edited | **Not covered**: a stolen key signs |
| Malicious Spirit code running on the importer's runtime | The importer's runtime governs it (AD-7) | **Not covered here by definition** |
| A recalled export | An image cannot be recalled once copied | **Not covered**; a yank affects Hosts that poll, not a copy elsewhere |
| The cloud operator reads the record and the polls | OD-6 A discloses a card template and one record id, no endpoint | Disclosed |
| Image interop with cosign and Sigstore | Not provided; the attestation is a MAOS document | **Not covered**, claim text |
| A guest that loops or exhausts memory in the importer's runner | Fuel metering; no memory cap beyond wasmtime's configured limit [UNVERIFIED which] | Partly covered |
| Quarantine of a Spirit of another form | `quarantine.rs:6-7`: a fence, not isolation | **Not covered**; claim 40-r.e |

## 13. Controls and failure modes

Each row is added to `docs/controls/failure-modes.toml` by its own slice with a fault test (contract `controls`). `closed`: `export_eligibility`, `export_redaction`, `export_attestation_verify`, `export_runner_credential`, `runner_import_denial`, `import_authority`, `install_version_floor`, `external_stop_authority`, `external_stop_release`, `cloud_registry_response`, `okr3_scorer`. `unwitnessed_continue` (needs OD-2): `external_stop_source_unreachable`. The gate (`check-failure-modes`) requires a marker comment, a test that exists and, for a closed hole, a witness; each slice runs it.

## 14. Slices and lanes

Nine entries, table order is build order; the integer id of an entry is its `N`. **Release path:** 40.0, 40.1, 40.2, 40.3, 40.4, 40.5, 40.7, 40.8 (eight). **Droppable:** 40.6 (the cloud adapter): dropping it leaves OKR-3 Good intact and the epic's second done-when proven on the MAOS feed, and leaves a claim row that no cloud registry is supported. Every slice names the key result or invariant it moves, its control rows, an observable acceptance and one planted red per control.

| Slice | After | Moves | Acceptance (observable) |
|---|---|---|---|
| **40.0** Goldens and pins | nothing | OKR-3, INV-8, INV-4 | `crates/maos-eval/fixtures/export-v1/` committed and frozen: attestation, redaction, eligibility, stop, floor and grading groups, built from a Python generator and the existing yank signer, so nothing waits on an unbuilt thing; the cloud group is **not** frozen |
| **40.1** Attestation and verifier | 40.0 | INV-4 | the verifier reproduces every vector, including the Index-purpose and wrong-key cases; the Rust codec reproduces the same bytes; one named code per invalid file |
| **40.2** Export builder | 40.1 | INV-2, INV-11 | an eligible package yields a layout whose digests verify; each ineligible fixture gets its code before any output file exists; the canary fixture's output holds no canary byte and a planted read of the install directory is caught |
| **40.3** Runner image | 40.2, 39.4 | OKR-3, INV-3 | under a plain OCI runtime with an outside A2A client (E39's pinned SDK): the card verifies, a message returns a task, an import call is denied, a start with no credential refuses; the image's digest verifies |
| **40.4** Import and floor | 40.2 | INV-3, INV-5 | an import installs through the existing gate under the importer's pins; a layout carrying a pin or a policy file reads none of it; a lower version and an equal version with another digest are refused |
| **40.5** Stop port and MAOS feed | 40.0, 38.9 | OKR-3, INV-5 | a signed publisher yank, with the binding's effect `hold_and_stop`, holds and stops a live foreign run of the real Docker Agent case; a stranger's entry, an expired authorization and a replay change nothing; a remote lift is ignored; a silent feed reads `stale` |
| **40.6** Cloud probe and adapter | 40.5 | OKR-3 | after the operator's probe: the adapter maps a deprecated record to a hold; an unknown status is refused; no write action is requested |
| **40.7** Score kit | 40.0, 38.10, 39.8 | OKR-3, INV-8 | the kit joins a verified bundle to three forms, refuses each fixture fault and prints denominators |
| **40.8** Exit journey | 40.3, 40.4, 40.5, 40.7, 39.9 | OKR-3, INV-6, INV-9 | export, run elsewhere, re-import, quarantine of the real run, and the graded OKR-3 record, in one journey; the path-scoped kernel check; the claim rows written |

Waits on slices that do not exist yet: 40.5 and 40.8 wait for E42's stop-sequence slice. Until it exists 40.5 calls 38.9's `stop_foreign_run` directly, and the story says so; the two entries wait on E42 by its epic slug `epic-42-measured-oversight-halt-and-stop` (which `check-ticket-tree` accepts, and which the epic's declared `after` on E42 requires some entry to use); when E42 is sliced, the slug is replaced by its stop-sequence slice id.

**Contention.** 40.1 to 40.4 touch new files (`tools/verify-export`, the builder under `crates/maos-spirit-cli`, the runner crate) and two shared ones, `crates/maos-spirit-cli/src/bin/maos-spirit.rs` and `docs/errors/error-catalog.json`, edited additively. 40.5 and 40.6 share a new `maos-bin` module and `host_config.rs`, one story at a time. `failure-modes.toml` and `RELEASE-HOLDS.md` are edited additively by every slice.

## 15. Not verified and unconfirmed

- Nothing was built, run or called. No test, container, cloud request or benchmark was run.
- Whether AWS AgentCore Runtime accepts A2A 1.0 (its page shows 0.3.0 and `message/send`); ARM64 or `x86_64` platform-version V2 behaviour; no run exists.
- The status strings and propagation time of a manually created AWS record after `UpdateRegistryRecordStatus`, and the IAM action a RAM-shared registry needs: the probe (40.6) answers them. I read the AWS pages named above; I did not call the API.
- No stop state in Google's registry was found in the three pages read; I did not read its full data model. Microsoft's page states metadata-only registration; Entra's disable-identity pages (research report [109], [110]) were not re-read here and concern an identity, not a self-hosted Host.
- AWS Agent Registry pricing is read from one page; the figure for a polling Host is my arithmetic (60 s interval, 30-day month = 43,200).
- `maos-wasm-host` as a library: the runner is a binary with a standalone `--component` mode (`runner.rs:1-20`); whether the engine setup can be linked without the Host's process boundary is not confirmed. If not, 40.3 grows a small refactor of `maos-wasm-host` and is re-forecast.
- Whether `SignedPackage` JSON tolerates an unknown field (not opened): relevant only if D3 is revisited.
- The OCI image-layout format details (media types, config schema) are not re-read from the OCI specification here; 40.2's plan reads them at a pinned tag, and 40.0 freezes the layout only for the synthetic bytes it builds.
- A host status field for "last successful yank poll": I did not find one in the files opened; 40.5 adds it.
- E42's stop-sequence slice id is unassigned; E36's signature object is in the worktree at `fb1e669b`, not the main tree.
- The root `tickets.toml` declares E40 after E38, E39 and E42 only. 40.1 to 40.4 and 40.7 need E36's signature object, E37's algorithm set and E35's pins; these are listed in prose and `notes`, because `check-ticket-tree` refuses an `after` on an undeclared epic. Adding E36, E37 and E35 to E40's `after` in the root file is a change outside this folder and is asked of Main.

## 16. The faults of the E37 to E41 reviews, walked against this design

1. **A state that reads good when it is not.** "Quarantine stops the agent" is true only with a stop effect configured; a binding has no default effect, and the status prints each source with its effect and its freshness. `stale` is a state, not silence. The OKR-3 band is `not_run` unless every deterministic check passed.
2. **A word that changes after it was served.** The attestation is immutable and signed; the card template's digest is in it; the served card carries the attestation digest. A band line is computed from the record once and the record is committed.
3. **Citations from `latest`.** Cloud facts carry the page and the read date; the A2A wire is E39's pinned 1.0.1; the OCI layout version is read at a pinned tag in 40.2.
4. **A rule no real server could pass.** Eligibility is a closed list and a real `wasm-component` manifest can pass it (the echo guest is the proof object); the cloud adapter refuses only an unknown *status*, not an unknown extra field.
5. **A claim whose denominator is zero.** Every band prints cases, items and roles; a band over zero cases is refused; the claim 40-r.c says no shipped Spirit is exportable today.
6. **Golden values frozen against things nobody has built.** 40.0 freezes only what depends on existing code or a Python generator: the cloud group is not frozen, the runner digest is not frozen, the E42 timing is not frozen.
7. **Too many operator questions.** Six, each a real choice with evidence; everything else is a decision above with its reason.
8. **Too many slices.** Nine, eight on the release path, one droppable; the PRD's four was sized before the quarantine and the grading kit were separate work (OQ-16).
