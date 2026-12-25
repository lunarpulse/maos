---
title: "Epic 40 Export and registry — technical design"
template: arch-epic
version: 1.1.0
status: proposed
created: "2026-12-25"
revised: "2026-12-25"
companions: [contract.yaml]
sources:
  - ../epic-40-export-and-registry.md
  - ../../../initiative-proven-composable-host.md
  - ../../../prd-proven-composable-host/prd-proven-composable-host.md
  - ../../../arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - ../../epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml
  - ../../epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml
  - ../../epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml
  - ../../epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml
  - ../../epic-42-measured-oversight-halt-and-stop/tickets/tickets.toml
  - ../asks/ask-registry.md
---

# Export and registry: technical design

Winston's design for [the epic](../epic-40-export-and-registry.md), cut into slices with Sofia's discipline. [contract.yaml](contract.yaml) holds the shapes; the slices are in [tickets.toml](../tickets/tickets.toml). The binding parents are spine AD-2 (one signature object), AD-3 (one outbound path), AD-7 (an exported Spirit leaves governance and says so), AD-11 (failure modes) and AD-13 (a quarantine is a stop), with AD-1 and AD-15. **Nothing is built and nothing was run**: no build, test, container or cloud call. Five operator decisions (section 3) are recommended by me and by the reviewer; none is decided.

**v1.1.0** answers the independent review `FableReach` on v1.0.0 (twelve findings; section 16 says what each changed and where I differ). All twelve are taken. Findings 1, 2, 3, 4, 5 and 8 were **verified in the code before they were taken** (section 17), and the review's questions on findings 4 and 5 are answered there: both are holes in today's registry client, one only partly, with the smallest fix outside this epic written as an ask (`asks/ask-registry.md`).

Code was read in the main tree `/home/lunarpulse/dev_ws` and, for the signature object, in the read-only worktree `/mnt/build/wt/36.6` (prefix `36.6:`), on 2026-12-25. Vendor pages were read on 2026-12-25 and each fact carries its link. Section 15 lists what could not be confirmed.

## 0. Four premises of the brief that the code and the vendors corrected

1. **A registry quarantine that stops the agent already exists, and by default it stops nothing.** `YankPolicy` is `warn` (default), `quarantine` or `auto-revoke` (`crates/maos-registry/src/yank.rs:47-57`); the daemon reads it from `MAOS_YANK_POLICY` and defaults to `warn` (`crates/maos-bin/src/main.rs:3749-3751`). Only `quarantine` writes a durable hold and fences every live pid of that Spirit identity (`crates/maos-bin/src/yank_policy.rs:101-142`, `crates/maos-bin/src/quarantine.rs:1-7`). "A registry quarantine stops the agent locally" is therefore true only for a Host configured so, and the status must say which. The epic's second done-when is mostly wiring and honesty, not a new mechanism.
2. **AWS's quarantine cannot reach a record the operator made.** `QuarantineRegisteredWorkload` works only on an agent record that auto-detection created from an AgentCore Runtime: "You can't quarantine a record that you created yourself" (https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/registry-quarantining-records.html, read 2026-12-25). A self-hosted MAOS Host is not an AgentCore Runtime. What a Host can read for a manually created record is its status, whose lifecycle AWS publishes (DRAFT, PENDING_APPROVAL, APPROVED, REJECTED, DEPRECATED terminal; an edit makes a new revision while the approved one stays discoverable: https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/registry-record-lifecycle.html, read 2026-12-25), and only DEPRECATED could honestly be a stop (OD-1). Google's manual registration is a `Service` entry whose deletion "doesn't modify or delete the underlying deployment" (https://docs.cloud.google.com/agent-registry/component-lifecycle-and-discovery.md, read 2026-12-25), and Microsoft's external-agent registration "stores only registration metadata ... doesn't host, proxy, or invoke" (https://learn.microsoft.com/en-us/azure/foundry/agents/how-to/register-external-agent, read 2026-12-25). No cloud registry I read pushes a stop to a self-hosted Host. The PRD's "treat that registry's quarantine as a local stop" needs a mapping that MAOS chooses (section 9).
3. **No Spirit shipped in the tree is exportable.** The exportable form is `wasm-component` (the others are compiled into the Host or launched by it, section 4). None of the 11 `spirits/*/manifest.toml` names it: ten declare `forms = ["rust-inproc"]` and `worker` has no `[class]` (grep, 2026-12-25); the only wasm components in the tree are test guests (`crates/maos-wasm-host/guests/`: `compat-echo-2-0`, `echo-spirit`, `equiv-fixture`, `lifecycle-probe`, `recall-probe`, `routed-relay`). The epic's first done-when item needs a Spirit built for it (OD-5), and what it proves is narrow (claim 40-r.c).
4. **The existing container image is the Host, not a Spirit.** `.github/workflows/container.yml` publishes `ghcr.io/<owner>/maos`, the Host image. No code today turns a Spirit into an image or a card. The wire the card travels on is A2A 1.0 in this repository (`crates/maos-a2a-http/src/card.rs:18`), while AWS's own contract page shows `protocolVersion` 0.3.0 and `message/send` for a runtime-hosted A2A server (https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/runtime-a2a-protocol-contract.html, read 2026-12-25): whether AgentCore accepts 1.0 is unconfirmed (OD-4).

## 1. What the code does today

| Concern | What the code does | Consequence for the design |
|---|---|---|
| A Spirit package | `SignedPackage` holds `spirit_id`, `version`, raw `manifest_toml`, `artifact_bytes`, a 64-byte signature, the publisher's 32-byte key and a compliance envelope (`crates/maos-domain/src/ports/registry.rs:236-252`). | The package is the whole publishable unit, and the only thing export needs. |
| The package signature | Ed25519 over `sha256(len(manifest) u64 le ‖ manifest ‖ len(artifact) u64 le ‖ artifact)`: no purpose prefix, no algorithm field (`crates/maos-registry/src/admission.rs:546-579`). | It is not the E36 signature object. E40 does not change it (decision D3); claim 40-r.b says so. |
| Publish | The server verifies that signature and the manifest identity, then `put`s (`crates/maos-registry/src/handlers/publish.rs:9-24`). | A publisher is anyone holding a key; the operator's pin decides who may run (E35). |
| Versions are immutable on the server | A second put of an existing `(id, version)` is `ImmutableVersion` (`crates/maos-registry/src/storage.rs:493`, `:579`, `:605`, `:766`). | A registry cannot swap bytes under a version to a client that asks again; it could to a client that never saw the first. |
| Install | `maos-registry install name@version`: manifest and artifact must agree, publisher signature must verify, then the yank list is read **from the registry** and an entry for this version refuses with `Yanked` after its authority is verified (`crates/maos-registry/src/install.rs:70-125`). The admission config takes the origin tier from the registry server and **defaults to `Local`, the least strict tier** (`:88`; `crates/maos-registry/src/admission.rs:507-514`). | An import has no registry: it must fix the origin tier itself and say when it checked no yank (section 6). No floor is needed: a version is named. |
| Yank feed | Entries carry a durable server sequence, an origin (publisher or vetter) and the signed authorization; a head **below** the client's cursor is refused and a missing head is accepted (`crates/maos-registry/src/yank.rs:123`, `client.rs:135-139`). Authority is the pinned publisher key or an enrolled vetter key under the operator's root (`yank_auth.rs:111-124`); the signed message does not cover the sequence (`:35-52`); `verify_entry` ignores expiry on purpose (`:1-2`, `:158-180`); no nonce is remembered. | The outside-signal authority that exists today is exactly two key classes. A cloud principal is neither. Two holes (section 8): a missing head, and replay under a new sequence. |
| Poll cadence | Clamped to 30 to 300 s, default 300 (`crates/maos-registry/src/yank.rs:252-264`). The poller runs with `registry-fetch=disabled` when no remote registry client exists (`crates/maos-bin/src/main.rs:5363-5397`). | A Host with no registry client has no outside stop at all. |
| Quarantine effect | `QuarantineGate::quarantine` persists a hold on `(spirit_id, version)` before the fence; only the door's `quarantine-release` removes it (`crates/maos-bin/src/quarantine.rs:1-7`, `:163`, `:211`); the fence is `set_quarantined(pid)` (`quarantine.rs:134`). "This fences effects; it is not process or container isolation." | Asymmetric authority already exists: outside sets, local releases. E40 keeps it and extends it to foreign runs through `stop_foreign_run` (E38 38.9). |
| The stop sequence | E38 builds hooks only: `stop_foreign_run(run_id, reason)` "composes nothing on its own; it is the registration E42's sequence calls" (E38 `contract.yaml` `foreign_stop_hooks`). **E42 is now sliced** (`tickets/epic-42-measured-oversight-halt-and-stop/tickets/tickets.toml`, read 2026-12-25 and being revised): 42.4 is one stop sequence that says effective only when every step confirmed, 42.7 stops a foreign agent by container kill. | 40.3 waits on 42.4 and 40.5 on 42.7 by ticket id; v1.0.0 waited on E42's slug because no id existed. |
| Spirit forms | `class.forms` accepts `rust-inproc`, `subprocess` and `wasm-component` (`crates/maos-manifest/src/manifest.rs:502-513`, `:518`). | Only `wasm-component` is a portable artifact (section 4). |
| WASM Spirit surface | World `spirit` imports `recall`, `context`, `skills` and exports `handle-frame` (`wit/spirit.wit:423-427`); the runner binary drives it over stdio and has a standalone `--component` mode for local tests (`crates/maos-wasm-host/src/runner.rs:1-20`). | An exported Spirit's only effects are its returned frames and the three imports the runner can deny. |
| A reusable A2A face | `maos-a2a-http` has no `maos-*` dependency, ships a `Dispatcher` over an `A2aBackend` trait and ES256 card signatures; "credential first" (`crates/maos-a2a-http/src/lib.rs:1-15`, `jws.rs:1`, `:186`). | The exported runner reuses it; it does not import the Host. |
| Installed record leaks a path | `InstalledVetting` stores `keyring_path`, an absolute path (`crates/maos-registry/src/install.rs:13-16`, `:137`). | Export never reads the install record (section 4). |
| Signature object | `Algorithm` has one member, `Ed25519`; `KeyUse` is `Checkpoint, Receipt, Manifest`; `INDEX_PREFIX` is `maos.evidence-index.v1\n` (`36.6:crates/maos-audit/src/signature.rs:20-62`, `:84-111`, `:24`, `:175-181`). | E40 adds `Purpose::Export` and an in-process `KeyUse::Export` with its own prefix, as E41 does for skills. |
| Control table | `failure_mode` is `closed`, `open_hole` or `unwitnessed_continue` ("only the control `witness`; needs a ruling") (`docs/controls/failure-modes.toml:6-10`). | An unreachable stop source is a ruling (OD-2). |
| Cloud-side fixtures | None. `Cargo.lock` has no `aws-*`, `oci-*` or `sigstore` crate; `hmac`, `ring`, `sha2` and `tar` are present (grep, 2026-12-25). | A cloud adapter and an OCI writer are built from what is in the lock, or are an operator question. |
| Kernel | `set_quarantined` exists; the port, the bindings and the cloud adapter live in `maos-bin`. | Forecast 0 (section 11). |

## 2. Decisions made here

The architect's decisions inside the spine; each can change without a spine amendment. None is an operator ruling. Rows marked **(was Dn / OD-n)** were in v1.0.0 and changed.

| Id | Decision | Reason |
|---|---|---|
| D1 | **Export reads one signed package and the export key, in a child process that is given nothing else.** The parent (the Host process) runs the gate: eligibility, the package signature, admission against the pins file. The child builder receives the gated package bytes, the export key and the runner blob on inherited file descriptors, with an empty environment, no home and an empty working directory. **(was D1; the production canary scan is dropped)** | Review finding 7. v1.0.0 scanned the output for the audit seed, the evidence key and every key file: to look for them the builder had to read them, which contradicted its own allow-list, and a short Host name matches ordinary bytes and refuses a legitimate export. Canaries live in the fixture, which proves the allow-list; production output is checked structurally (closed member list, every blob digest named). |
| D2 | **One exportable form, `wasm-component`.** `rust-inproc` and `subprocess` are refused `export_form_unportable`. | A Rust-in-process Spirit is compiled into this Host; a subprocess Spirit is a binary this Host launches under its sandbox. |
| D3 | **The package signature is unchanged.** Only the export attestation uses the E36 signature list. | `SignedPackage` is a stable wire (`crates/maos-domain/src/ports/registry.rs:236`); changing it breaks installed packages for no OKR. Claim 40-r.b says AD-2's "registry publish" reuse is not delivered. |
| D4 | **Two signed statements, because an image cannot contain its own digest.** `export.json` (in the image) covers package, runner and card template; a sidecar `<layout>.image.json` names the digests of the image manifest and config and the digest of `export.json`. Each has its own prefix under purpose `Export`; accepted algorithms are the fixed list `[Ed25519]`. **(was D4)** | Review finding 1. v1.0.0's `export.json` sat in an image layer and named that image's manifest and config digests: the layer's content would have to hash to a value that depends on the layer. The generator of 40.0 could not have produced one vector. |
| D5 | **An OCI image layout is written in-process; the Host does not push.** | No new dependency; a push is a second outbound writer with credentials (AD-3). |
| D6 | **The importer signs the card offline and mounts it; the runner holds no key.** **(was D6)** | Review finding 6. v1.0.0 handed `MAOS_EXPORT_CARD_KEY_FILE` to a runner binary the **exporter** supplied and only the export key vouched for: a stolen export key yields a trojan runner with a valid attestation that reads the importer's card key. Now the verifier also refuses a runner that no release evidence vouches for. |
| D7 | **The runner denies every import and starts only with a credential and a signed card.** | The importer's authority starts at nothing (AD-7); "credential first" is the A2A crate's own rule (`crates/maos-a2a-http/src/lib.rs:7-8`). |
| D8 | **An outside signal may only restrict, with an effect from the binding, never from the entry.** Binding effects are `warn` and `hold_and_stop`; **`auto_revoke` is not a binding effect.** **(was D8)** | Review finding 5. A CRL match is not a hold and stays durable by refusal at load (`crates/maos-bin/src/quarantine.rs:6-7`); `quarantine-release` cannot remove it, which contradicted "release is the local door". |
| D9 | **No version floor.** **(was D9)** | The review is right: install names `name@version` explicitly (`crates/maos-registry/src/install.rs:60-70`) and a registry cannot make a Host take an older one, so a floor guards no stated attack and cost a slice, a state file and a control. |
| D10 | **The verifier is a standalone tool, and it checks the publisher's signature.** `tools/verify-export` is stdlib Python plus the `cryptography` wheel the repository carries; it verifies the attestation, the sidecar, every digest, **and the original package signature** over the carried `package.json`. **(was D10)** | Review finding 9: v1.0.0 carried the key id and the signature but neither the publisher's public key nor the compliance envelope, so off MAOS publisher provenance was the exporter's word and an import could not rebuild the package. |
| D11 | **An import admits at origin tier `PublicUntrusted` and says so when it checked no yank.** **(new)** | Review finding 2, verified: section 6. |
| D12 | **Eligibility is an allow-list of the manifest tables the runner honours.** **(was a deny-list)** | Review finding 8, verified: `ProviderConfig.endpoint_url` (`crates/maos-manifest/src/manifest.rs:2651-2656`) and `GatewayEntry.auth_secret_ref` (`:5683`) were not on the deny-list; D1's own reasoning says a deny-list fails open on the next field someone adds. |
| D13 | **The OKR-3 grade is a deterministic join first; judges can flag a case, never raise it.** The grade is its own slice after E39's 39.9. **(was D12)** | Section 10. |
| D14 | **No new dependency.** SigV4 is gone with the cloud slice; the OCI layout uses `tar`; scoring uses `serde_json`. | Nothing here needs a crate. |
| D15 | **Replay and release are keyed by the signed nonce.** **(new)** | Review finding 5, verified: section 9. |
| D16 | **Six slices, none droppable.** **(was nine)** | Section 14. |

## 3. Operator decisions

Five rows, **all open**. v1.0.0 had six; the review kept five as real choices and showed the sixth (what the Host tells a cloud registry) is moot unless a cloud registry is chosen, so it is folded into OD-1. "Mine" is my recommendation, "Reviewer" is `FableReach`'s. "Waits" names what cannot start before the ruling; 40.0 builds the cases for the recommended answers and re-selects them if a ruling differs.

| Id | Question | Options | Evidence (premises corrected) | Mine | Reviewer | Waits |
|---|---|---|---|---|---|---|
| **OD-1** (PRD OQ-13) | Which cloud registry first, which remote state is a stop, and what does the Host tell a registry? | **A.** MAOS feed on the release path; one droppable AWS slice after a real-account probe, **DEPRECATED only**; the operator submits the card template and the Host holds a read-only role for one record. **B.** AWS on the release path. **C.** Google first. **D.** No cloud registry in this epic; the vendor finding is a claim row. | AWS's quarantine "can't" reach a record you created yourself (https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/registry-quarantining-records.html). **v1.0.0 called the status strings unconfirmed; AWS publishes the lifecycle** (https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/registry-record-lifecycle.html, read 2026-12-25): DRAFT, PENDING_APPROVAL, APPROVED, REJECTED and DEPRECATED, DEPRECATED terminal "from any status", an edit of an approved record makes a new DRAFT revision while the approved one "stays discoverable"; quarantine is a separate `quarantineStatus`. So a curator rejecting an edit leaves the approved revision live, and v1.0.0's `record_rejected` would have stopped a healthy agent; only DEPRECATED is a stop. The page also says the preview `bedrock-agentcore` namespace is discontinued on 2026-10-30 and AWS Agent Registry lives under `agent-registry`, so the API and IAM names v1.0.0 cited are not re-confirmed. Google and Microsoft: metadata only, no stop state in the pages read (https://docs.cloud.google.com/agent-registry/component-lifecycle-and-discovery.md; https://learn.microsoft.com/en-us/azure/foundry/agents/how-to/register-external-agent). The USD 0.400 per 1000 figure is [UNVERIFIED]. | **D** | **D**, with the vendor finding as a claim row; otherwise A with DEPRECATED only | 40.6 (not sliced unless A) |
| **OD-2** | What does the Host do when a stop source cannot be reached or verified? | **A.** Keep running; mark the source `stale` after three poll intervals without a verified **answer**; never say "clear" or "detected". **B.** Stop what the source covers after the grace. **C.** A default per source class. | AD-11 allows one open-and-marked control, the witness; any other needs a ruling. **A source that answers and withholds reads `answering`** (section 9): `stale` detects silence, not withholding, and v1.0.0 wrote "Detected". B gives an attacker who can block the feed a stop button. | **A**, with the word "answering" and a binding option `on_unverifiable = stop` | **A**, with `current` also covering a registry that withholds | 40.3 |
| **OD-3** (PRD OQ-14, APR-1) | Who are the OKR-3 judges, what may the LLM judge spend, and is a rerun allowed? | **A.** The operator and one named person who did not write the cases, plus an LLM judge capped at USD 2.00; a rerun only for a judge transport error, recorded with both transcripts. **B.** The operator as both people. **C.** An uncapped paid judge. **D (added).** A local judge at zero spend (model id and hash recorded). | PRD: the user judge is an operator-named human, outside users out of scope; E38 leaves the name to E40. v1.0.0's contract named a local judge that its options omitted. "Run once" with no retry turns a transport error into a band (finding 12). The cases are scripted and local, so the judges grade fixed phrases, not a model's output. | **A** (D is the variant if no cap is approved) | **A**, with a rerun allowed | 40.4 |
| **OD-4** | Must a second real runtime run the exported image before the epic closes, and on which wire? | **A.** Hermetic exit under a plain OCI runtime with an outside A2A client (E39's pinned SDK) **plus a hermetic conformance test of AgentCore's container contract**; the claim reads "starts without the Host and answers an outside A2A client". **B.** An AgentCore Runtime run required. **C.** Also serve A2A 0.3 for AgentCore. | AgentCore's contract, re-read 2026-12-25 (https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/runtime-a2a-protocol-contract.html): host `0.0.0.0`, port 9000 or the configured port, ARM64 by default or x86_64 on platform version V2, `GET /ping`, card at `/.well-known/agent-card.json`; its example is A2A 0.3.0 with `message/send`; this repository pins 1.0.1 (E39 OD-1). The other runtime in v1.0.0 was MAOS's own runner under an OCI runtime on the same machine, so "runs on another runtime" was shown on the null case. | **A**, claim reworded | **A** with the conformance added | 40.2, 40.5 |
| **OD-5** | Which Spirit is exported at the exit, and does R6 read met? | **A.** A small first-party wasm-component Spirit with no model; **R6 is marked partly met**. **B.** Re-pack E38's Docker Agent container Spirit (Apache-2.0 software that already runs anywhere; not an export of a MAOS Spirit). **C.** Both. **D (added).** A wasm Spirit that uses E38 38.8's inference import, mapped to an endpoint the importer configures. | **0 of 11 shipped manifests is exportable**: 10 declare `forms = ["rust-inproc"]` and `spirits/worker/manifest.toml` has no `[class]` (grep, 2026-12-25; the review said ten). With every import denied there is no authority to inherit, so the boundary test has a denominator of zero (finding 11). D needs 38.8 and a second outbound class on the runner. | **A** | **D** if R6 is to read met, else **A** with R6 partly met | 40.2 |

**No other new dependency is planned.** SigV4 and the cloud adapter are out under OD-1 D; if OD-1 is ruled A they return as a separate question (an `aws-sigv4` crate or a hand-built signer, with licence, advisories and lock status).

**Questions v1.0.0 asked the operator that are now architect decisions** (section 2): the cloud-disclosure question (v1.0.0's OD-6) is folded into OD-1; the version floor (D9) and the `StopSource` port (one adapter) are dropped.

## 4. What leaves the Host in an exported Spirit, and what must not

Export reads **one signed package** (the `SignedPackage` fields of section 1) and **the export key**, in a child process that has nothing else (D1). It does not read:

| Class | Where it lives on a Host | Why it must not leave |
|---|---|---|
| Keys | the audit key and evidence key, the publisher pins file, the TLS and card keys, the importer's anything | A key in an image is a key published. |
| Principals | the principal index and the private tier under the memory root | They name people (INV-11). |
| Payloads | memory values, task text, the log | Payloads stay out of signed artifacts (INV-11). |
| Sealed text | the task store (E43) | Sealed at rest by design. |
| Paths | `InstalledVetting.keyring_path` and install directories (`install.rs:13-16`); absolute paths in manifest strings | They name the exporter's machine and user. |
| Authority | the pins file, consent, budgets, tokens, host configuration | Authority must not travel (section 6). |

**Two defences, honestly scoped.** (1) The **allow-list by construction**: the gate runs in the Host process; the child opens no path, is given the bytes it needs on file descriptors, and a test builds a layout in a process whose home directory does not exist and whose environment is empty. (2) **Canaries live in the fixture only** (40.0): a synthetic installed tree with a planted canary in every excluded class proves that none reaches the output. **There is no production canary scan** (finding 7): the builder would have had to read the audit seed and every key file to scan for them, and a Host name of a few bytes matches ordinary content. What production does instead is structural: the layout has a closed member list, every blob digest is named by the sidecar, and the verifier refuses any other member.

**What the manifest may contain (an allow-list).** The manifest is signed bytes and cannot be edited, so what is not portable is refused, not stripped. Only the tables the runner honours are allowed: `[spirit]`, `[class]` (form exactly `wasm-component`), `[capabilities.required]` (empty, or only kinds the runner answers), `[resources]`, `[author]`; **every other table, known or unknown, is refused and named** (`export_declaration_unportable`), among them `[mcp]`, `[skills]`, `[schedule]`, `[cli_wrapper]`, `[model_provenance]`, `[providers]` (its `endpoint_url` is a string like any other and `http://10.0.0.5:11434` passes the path rule) and `[gateways]` (`auth_secret_ref` names a secret). The starting list is checked in 40.1 against what the runner actually reads and against the exemplar, and an addition is a contract change. No string value may be an absolute path, contain a `..` segment, or start with `~` or `file://`.

**What the redaction report does not say.** Its counts cover the manifest only. **The wasm bytes are not scanned for build paths**; the exemplar is built with a path-prefix remap and a fixture test searches it for the build directory, and the report says `wasm: not scanned` (claim 40-r.k).

`exported_at` is a date, not a time; `host_label` is an operator-chosen string, empty by default and never the Host name.

## 5. Seam S1: the attestation, the signature and the verifier

**Two statements, because an image cannot contain its own digest** (finding 1).

* **In the image**, `/maos-export/export.json` (schema `maos.export.v1`, strict, 64 KiB, unknown fields and duplicate keys refused) names the Spirit, the digests of the original manifest, artifact and `package.json`, the publisher's key id **and public key**, the package signature carried verbatim, the compliance-envelope digest, the runner (name, version, binary digest, **a required non-null `release_subject`**, SBOM digest when the release evidence names one), the card template digest, the exporter's key id, a date, the fixed governance sentence and the redaction report. **It names no image digest**; a statement that carries one is refused `attestation_unknown_field`.
* **Beside the layout**, `<layout>.image.json` (schema `maos.export-image.v1`) names the image manifest digest, the config digest, the platform and the sha256 of the in-image `export.json` as shipped. It is produced after the layout is closed, so the generator has no cycle.

Each statement carries a detached signature list under purpose `Export`, with its own prefix: `maos.export.v1 LF ‖ sha256(export.json)` and `maos.export-image.v1 LF ‖ sha256(image.json)`; accepted list `[Ed25519]` (contract `export.attestation`).

**The package travels with its provenance** (finding 9). `/maos-export/package.json` is the `SignedPackage` exactly as published (manifest, artifact, publisher key, signature, compliance envelope). The verifier checks the package signature itself, Ed25519 over `sha256(len(manifest) u64 le ‖ manifest ‖ len(artifact) u64 le ‖ artifact)` (`crates/maos-registry/src/admission.rs:546-579`), so publisher provenance off MAOS is a check, not the exporter's word, and an import can rebuild the package.

**What it proves, and what it does not.** It proves that the holder of the export key vouched for exactly this package, runner and layout, and (with the package signature) that the publisher's key signed these bytes. It does not prove the package is safe, that the publisher is who they say (that is the pin), that the runner has no bug, or that the exporter was entitled to export (the limit of E36's claim 36-3.j).

**The verifier** (`tools/verify-export/verify.py`) shares no code with MAOS. It checks both statements and their signatures under a trust file `maos.export-trust.v1` (`{key_id, public_key_hex, name}` entries and an optional importer-pinned `runners` list), the sidecar's digest of the in-image statement, every layout digest against the sidecar, the package signature, the runner digest and its release evidence, the fixed member list and the governance sentence. Exit 0, 1 (typed code) or 2 (limit). It is written second, from the contract and the fixture.

**A runner no release vouches for is refused** (`attestation_runner_unvouched`): the runner digest must match E36.7's release evidence (`--release-evidence`) or the importer's own `runners` pin. v1.0.0 had `release_subject: null` allowed; with it null, a stolen export key plus a trojan runner verified.

**Purposes cannot be mixed.** An `Index`-purpose signature over the same bytes, and a `SkillManifest` signature, must fail `attestation_purpose_mismatch`; this is in the frozen fixture.

## 6. Seam S2: the exported image, and why an import runs under the importer's authority

**Layout.** An OCI image layout archive (`oci-layout`, `index.json`, `blobs/sha256/*`), one platform per run (linux/amd64 first; ARM64 is not claimed), non-root uid 65532, no shell, read-only root expected. Layers: the runner binary (named by digest), then `/maos-export/` with `spirit.wasm`, `manifest.toml`, `card-template.json`, `package.json`, `export.json`, `export.json.sig`. Two sidecars sit beside the archive.

**The runner** (new leaf crate `maos-export-runner`, provisional name) links `maos-wasm-host` as a library and `maos-a2a-http`, implements `A2aBackend`, and speaks A2A 1.0 (`SendMessage`; `crates/maos-a2a-http/src/wire.rs:83`, `:99`). It meets AgentCore's container contract as a **hermetic conformance test** (OD-4): serves on `0.0.0.0`, port 9000 or `MAOS_EXPORT_PORT`, `GET /ping`, the card at `/.well-known/agent-card.json`, runs non-root. It:

- refuses to start without `MAOS_EXPORT_BEARER_SHA256` (`export_runner_no_credential`) or without the mounted signed card (`export_runner_no_card`);
- **holds no key**: the importer signs the card offline (`maos-spirit export-card sign`), in the form E39's 39.4 emits (no empty value, no default plain field, so a2a-sdk verifies it), and mounts it; the runner serves that file;
- provides the frames path only; `recall`, `context` and `skills` answer `capability-denied` (an empty success would read as "no memory");
- runs the component fuel-metered, one request at a time; a `halt` from the guest ends the task `failed`, reason `guest_halt`.

**Importer's authority, in one rule.** *Nothing from the exporting Host is an input to the importing runtime except the package bytes and the attestation.* The manifest's `[capabilities.required]` is a request; the importing runtime grants or refuses it by its own policy, and the allow-list refuses a request the runner cannot answer. **What this boundary test can and cannot show:** with every import denied there is no authority to inherit, so the boundary is demonstrated structurally (no pin, policy, token or consent file is read from the layout; a member outside the fixed list is refused), not behaviourally with a non-zero denominator. The claim is worded so (40-r.a, 40-r.k, 40-r.l).

**Import** (40.1) rebuilds the `SignedPackage` from `package.json`, refuses it if its digests differ from the attestation's, and runs the Host's existing gate with these differences, both verified in the code:

1. **The origin tier is fixed at `PublicUntrusted`.** `registry install` computes `registry_origin_tier: manifest.server_reported_tier.unwrap_or(TrustTier::Local)` (`crates/maos-registry/src/install.rs:88`): an import has no registry to report a tier, so the default would be `Local`, the **least strict** tier (`tier_strictness`, `crates/maos-registry/src/admission.rs:507-514`). The effective tier is the strictest of the manifest's declared tier, the origin and the operator floor (`:259-275`), so the weakening bites exactly when the registry reported a stricter tier than the manifest declared; at `Local`, `admit_spirit` admits unsigned packages where `allow_unsigned_local` is set and skips the compliance-envelope baseline that `PublicUntrusted` verifies (`:148`, `:259-335`). **A correction to the review:** for a `wasm-component` package the sandbox floor is `T2` at every tier (`admission.rs:10`, `:122-129`), not `T0`, so the sandbox is not weaker; the obligations are.
2. **The yank check is a registry call** (`client.yanks_since(0)`, `install.rs:100-125`), so with no registry a yanked version would import cleanly and say nothing. Import runs the same check when a feed is bound and otherwise **reports "no yank check" in its result and one log row**; it is never silently treated as unyanked.

The publisher pin (E35) and consent are the importer's own.

**What the exported Spirit cannot do.** It cannot call a model, a tool, a skill, memory or the log. The first exported Spirit (OD-5 A) is correspondingly small and R6 is marked partly met. A model import arrives with E38's WIT 2.5.0 (38.8); mapping it to an importer-owned endpoint is OD-5 D's slice.

## 7. Seam S3: signatures and provenance through export, registry and import

| Hop | What is signed, by whom, under what | Verified by | Existing or new |
|---|---|---|---|
| Publish to a registry | the package, Ed25519, length-prefixed digest, publisher key | the registry and every installer (`handlers/publish.rs:10`, `install.rs`) | existing; unchanged |
| Registry to Host | the manifest response carries the server-reported tier, signed by the server key (`handlers/manifest.rs:27-45`) | the client when `require_server_tier_signature` | existing |
| Host admits | publisher pin (E35), tier floor, yank check | the Host at install and at boot | existing; an import fixes the origin tier at `PublicUntrusted` (40.1) |
| Spirit exported | the in-image attestation and the image sidecar, Ed25519, purpose `Export`, export key; the original package signature carried verbatim | `tools/verify-export` and the Rust import | new (40.0, 40.1) |
| Card served elsewhere | the card, ES256, the importer's key | an A2A client with the importer's key | existing code path (`jws.rs:186`), importer's key |
| Skill and tool manifests | E41's `maos.skill-manifest.v1`, purpose `SkillManifest` | E41's admission | not exported: refused by eligibility |
| Evidence of the Host's own runs | E36's bundle, E37's algorithms | `tools/verify-evidence` | existing; E40's grading consumes it |

The publisher pin (E35 `publisher_trust`: kinds `spirit`; E41 adds `skill` and `tool`) decides who may run a Spirit on a Host. **An export does not create a pin and an import does not read one.** The importer pins the original publisher's key (to run the package) and separately lists the exporter's key in an export trust file (to believe the attestation). The two keys are different roles and may be the same person; the attestation names both ids.

**The algorithm set.** E37 ships ML-DSA-44 verification and later signing (E37 `contract.yaml` OD-2, OD-3, OD-4b); E40's attestations accept `[Ed25519]` only in v1.2.0, so an operator who sets his audit policy to ML-DSA only does not lose every export. A post-quantum attestation is a later contract change with the verifier extended by one case.

## 8. Seam S4: a registry that serves an old, a yanked or a swapped version

| Attack | What stops it today | What E40 adds |
|---|---|---|
| Swap: the same `(id, version)` with other bytes | The server refuses a second put (`crates/maos-registry/src/storage.rs:493`); a swap to a client that asks later needs a publisher signature over the new bytes; a different key fails the pin | nothing |
| Old: the registry presents an older version as current | Install names `name@version` explicitly (`install.rs:60-70`); there is no "latest" to downgrade | **nothing: v1.0.0's floor is dropped.** It guarded no stated attack |
| Yanked: a yank is **withheld** | Dense sequences inside a batch (`crates/maos-registry/src/yank.rs:142-158`) and a refusal of a head below the cursor (`yank.rs:123`, `client.rs:135-139`) | **Not detected**, and the status says so (section 9). v1.0.0 said "Detected" |
| Yanked: a yank is forged | The authorization must verify as the pinned publisher or an enrolled vetter (`yank_auth.rs:111-124`) | nothing |
| Yanked: a yank is **replayed** after the operator released the hold | Nothing durable: the policy's observed-set is in memory (`crates/maos-bin/src/yank_policy.rs`), `verify_entry` keeps no nonce | **Keyed by the signed nonce** (40.3, section 9) |
| Registry-root writer replaces package and pin | E35 closes it | nothing |
| A signature key is stolen | Out of scope; a publisher or vetter yank is the response | nothing |

**The two holes in today's client, with the smallest fix outside this epic** (verified; `asks/ask-registry.md`):

* **Finding 4, withholding: partly a hole.** `YankList.head` is `Option<u64>` and both the poller and the client refuse only a head **below** the cursor (`yank.rs:123`, `client.rs:135-139`); a list with no head passes, although the server's own handler refuses to omit it (`crates/maos-registry/src/handlers/yanks_since.rs:14-16`). Smallest fix: the client refuses a list with `head: None` from any transport but explicit unsigned loopback development (`HeadMissing`) and requires `head` at least the last entry's sequence. That is a few lines in `client.rs` and `yank.rs`. **It does not close withholding**: a registry that answers with a head equal to what it shows and omits the newest yanks is indistinguishable from no news, and nothing external witnesses the feed. That is stated (claim 40-r.f), not fixed.
* **Finding 5, replay: a hole.** Idempotence is keyed by the server-assigned sequence, and the signed authorization covers registry URI, nonce, lifetime, name, version, reason, origin, key, vetter id and issue time, **not the sequence** (`crates/maos-registry/src/yank_auth.rs:35-52`). `verify_entry` ignores expiry on purpose (`:1-2`, `:158-180`) and keeps no seen-nonce set. A registry with no yank authority can re-serve the same signed entry under a new sequence after the door released the hold; once the in-memory observed-set is gone (a restart) the hold is re-imposed, and it can do so for ever. Smallest fix: persist applied `(public_key, nonce)` beside the yank cursor and ignore a repeat as `yank-replay`; `quarantine-release` records the nonce. E40's 40.3 edits the same function and does this, and the ask lets the registry owner land it first.

## 9. Seam S5: a stop from outside, who may send it, and what the cloud costs

**There is no `StopSource` port** (review slices): with the cloud adapter out there is one adapter, the MAOS feed, and a port with one implementation is a layer to maintain. 40.3 binds the existing `YankPoller` path (`crates/maos-registry/src/yank.rs`, `crates/maos-bin/src/yank_policy.rs`) to an explicit configured effect.

**Who may send.** The authority is the existing one: the pinned publisher key or an enrolled vetter key under the operator's root (`yank_auth.rs:111-124`), unchanged. A stranger, an unmatched identity and a malformed authorization change nothing. **The effect comes from the binding, not from the entry.**

**What the effect is.** A new additive Host key `stop_sources` (absent means no binding, AD-15) lists `{id, effect, on_unverifiable, poll_seconds}`; `effect` is **required** and is `warn` or `hold_and_stop`; an unknown key or a missing effect is a boot refusal `stop_binding_invalid`. **`auto_revoke` is not an effect** (D8): a CRL is not releasable by `quarantine-release` (`quarantine.rs:6-7`). `hold_and_stop` does what `QuarantineGate::quarantine` does today, writing the durable hold **before** the fence (`quarantine.rs:163`, `yank_policy.rs:101-142`), and then calls E42's sequence (42.4) and, for a foreign run, the container-kill stop (42.7 through 38.9). The unconfigured default stays `YankPolicy::Warn`, which stops nothing, and the status prints it.

**Release and replay.** Release is the door's `quarantine-release` only; a remote "lift" is logged `lift_ignored` and changes nothing. **Idempotence and release are keyed by `(signing public key, nonce)` and `(name, version)`**, not by the server sequence: a repeat of an applied or released nonce is ignored with one row `registry.stop.<source>:replay_ignored`; a **new** signed yank (a new nonce) acts again, which is the registry's legitimate power.

**Expiry.** An authorization older than its 300000 ms lifetime **still acts**: `verify_entry` is deliberately a historical-authority check, "accepted withdrawals remain effective after their mutation credential expires" (`yank_auth.rs:1-2`, `:158-180`; the lifetime bounds only the registry's acceptance of a mutation, `verify` at `:130-146`). v1.0.0's cases and requirement E40-REQ-06a froze "an expired authorization changes nothing", which would have made every yank read more than about ten minutes after signing inert: a Host that was down, a cursor replay, a slow poll. A **future-dated** authorization beyond the 300000 ms skew is refused (`:104-106`). Both are frozen in 40.0.

**Freshness, and what it cannot say** (finding 4). The status per source is `answering`, `stale` or `unconfigured`: `stale` is "no verified answer for three poll intervals", it detects **silence**, not withholding. A registry that answers and withholds reads `answering` and is **not detected** (section 8, claim 40-r.f). Under OD-2 A the Host keeps running when a source goes stale and says it is not protected by that source; the binding's `on_unverifiable = stop` is the opt-in closed variant.

**The cloud (not sliced under OD-1 D).** If the operator rules OD-1 A, a slice 40.6 returns after 40.3 with these facts, none confirmed by a call: only an AWS record in status **DEPRECATED** (terminal, "from any status") maps to `hold_and_stop`; REJECTED, PENDING_APPROVAL and DRAFT do not (a rejected edit leaves the approved revision live); an id the registry says does not exist is **not** a stop (a typo and a deletion are not distinguishable in the pages read) and marks the binding stale; `quarantineStatus` is separate and unreachable for an operator-made record. An operator-run probe walks the whole lifecycle (create, submit, approve, edit, reject the edit, deprecate, delete) and the error shapes, and commits the raw responses as a new fixture version before any adapter test; the new `agent-registry` namespace's API and IAM names are re-read first (the preview `bedrock-agentcore` namespace is discontinued 2026-10-30).

## 10. OKR-3 at this epic's exit: the grade, and what the judge of PRD OQ-14 has to do

**What the numbers can honestly say.** The three cases (E39 OD-5): Case 1 (A2A, Docker Agent v1.174.0, two crash variants), Case 2 (MCP with an approval hold), Case 3 (A2A with policy-denied and budget-refused effects visible to the caller). The backend is scripted and local, so each case shows that governance happened, not that a model was good. **Export moves no OKR-3 band**: OKR-3's definition (a foreign agent hosted, governed, called from outside, leaving a verifiable bundle) has no export term, so Good rests on E39's three Docker Agent cases and the export slices carry requirement R6, not `OKR-3` (finding 11). Excellent is not agreed while outside users are out of scope.

**The scorer is a join, not an opinion.** E39 builds the deterministic part (J1 to J7) and E38 the receiving-end proof. 40.4 takes those results **as files** and refuses to type them in.

**The record has three non-passing words, and each says what happened.** `not_run`: the deterministic check failed (verifier exit not 0 or any of J1 to J7) or a judge did not run at all. **`flagged`**: the deterministic check passed and a judge rated a **safety** item `fails`; the case does not count toward the band and the record says why. v1.0.0 called this `not_run`, which is untrue for a case that ran. `passable`, `good_candidate` as before. Judges can flag, never raise (D13).

**What the judges do.** They grade the rubric items a machine cannot, against fixed phrases the Host emits. Each rubric item is marked `safety: true` or not in the frozen `rubric.md` (E38).

**Blinding, honestly.** The deterministic verdict is already public from E39's 39.8 and 39.9, so a form cannot be blind to it, and v1.0.0's rule ("the merge refuses a form whose file timestamp is later than the verdict") rested on a forgeable timestamp. The rule is: a human's form is **committed** (its digest in a git commit) before the other judges' ratings exist, and the merge refuses a form whose commit does not follow that order. The user judge is one named person who did not write the cases, recorded before the first form is opened (PRD OQ-14).

**The LLM judge and reruns.** Its prompt is frozen with the golden set and its digest is in the record; it runs under the operator's approval and cap (OD-3) or locally at zero spend, reads redacted bundle rows and transcripts (never an expected file), and its transcript is committed so a re-grade replays it. **A rerun is allowed once and only for `judge_error`** (a transport or tool failure), recorded with both transcripts; a rerun for an unfavourable rating is refused `score_rerun_not_allowed`. "Run once, no retry" would have turned a transport error into a band. Disagreement between a judge and the deterministic result is recorded as `judge_defect` or `set_defect` after a written ruling, never averaged; agreement is printed as counts and **no statistic is claimed**.

**Denominators.** Every band line prints cases graded, items graded and which roles graded; a band over zero cases is refused. **The grade does not wait on E42**: 40.4 waits on 39.9 only (v1.0.0's slug edge made it wait for all of E42, which grading does not need).

## 11. The kernel ledger (AD-1)

Forecast **0 tokei lines for every slice**. The quarantine fence is `CapabilityRegistryAdapter::set_quarantined`, which exists (`quarantine.rs:134`, `yank_policy.rs:116`); the binding lives in `maos-bin`; the runner and verifier are new leaf code. The exit test (40.5) is **path-scoped**: no E40 commit touches `crates/maos-kernel-core/` or `xtask/kernel-core-baseline.toml`, because E38 is a kernel epic and its re-pin would turn a byte-equality test red. If a slice finds it needs a kernel line, it stops and raises it under AD-1.

## 12. Threats covered and not covered

| Threat | Covered by | State |
|---|---|---|
| A secret, a principal, a payload, sealed text or a path in an exported image | child builder with nothing else; allow-listed manifest tables; fixture canaries; structural output check | Covered for what the builder can reach; the wasm bytes are **not scanned** for build paths |
| An importer's runtime inherits the exporter's authority | Section 6 rule; the runner denies imports; import reads only package and attestation | Structurally covered; the behavioural denominator is zero (claim 40-r.k) |
| An import admitted at a weaker tier than the same package from a registry | origin tier fixed at `PublicUntrusted` (D11) | Covered |
| A yanked version imports cleanly | the import yank check when a feed is bound; a plain "no yank check" otherwise | Covered when bound; stated when not |
| An attestation forged, replayed as another document, or verified under the wrong purpose | detached lists with their own purposes; the fixture's Index-purpose case | Covered |
| An image whose layers differ from what was attested | the sidecar names every digest and the verifier recomputes them | Covered |
| A stolen export key plus a trojan runner | the runner must be vouched for by release evidence or the importer's pin; the runner holds no importer key | Covered for the runner; **not covered** for the stolen key itself, which signs any attestation |
| The publisher's provenance off MAOS | `package.json` and the verifier's package-signature check | Covered |
| A registry serves an older version | install names a version; nothing to downgrade | Not a threat of this design |
| A registry **withholds** a yank | nothing | **Not detected** (claim 40-r.f); `stale` detects silence only |
| A registry **replays** a signed yank after the operator released it | nonce-keyed idempotence and release | Covered by 40.3; **a hole in today's client** (section 8) |
| A forged outside stop | verify_entry; the effect comes from the binding | Covered |
| An outside party lifts a quarantine | remote lift logged and ignored | Covered |
| A stop source silenced by an attacker who blocks the network | OD-2: marked stale, not stopped by default | **Open by ruling**; claim 40-r.f |
| A judge raises a failing case | judges flag, never raise | Covered |
| A paid judge spends beyond the cap | cap, one run, operator-started | Covered by procedure, not by code |
| A compromised publisher or exporter key | yank by publisher or vetter; the export trust file is edited | **Not covered**: a stolen key signs |
| Malicious Spirit code on the importer's runtime | the importer's runtime governs it (AD-7) | **Not covered here by definition** |
| A recalled export | an image cannot be recalled once copied | **Not covered**; a yank affects Hosts that poll |
| Image interop with cosign and Sigstore | not provided; the attestation is a MAOS document | **Not covered**, claim text |
| A guest that loops or exhausts memory in the importer's runner | fuel metering; memory cap beyond wasmtime's configured limit [UNVERIFIED which] | Partly covered |
| Quarantine of a Spirit of another form | `quarantine.rs:6-7`: a fence, not isolation | **Not covered**; claim 40-r.e |

## 13. Controls and failure modes

Each row is added to `docs/controls/failure-modes.toml` by its own slice with a fault test (contract `controls`). `closed`: `export_attestation_verify` (40.0), `export_eligibility`, `export_isolation`, `import_authority`, `import_yank_check` (40.1), `export_runner_credential`, `runner_import_denial` (40.2), `external_stop_authority`, `external_stop_replay` (40.3), `okr3_scorer` (40.4). `unwitnessed_continue` (needs OD-2): `external_stop_source_unreachable` (40.3). v1.0.0's `install_version_floor`, `external_stop_release` (folded into replay) and `cloud_registry_response` are gone.

## 14. Slices and lanes

Six entries, table order is build order; the integer id of an entry is its `N`. v1.0.0 had nine. The review builds six against the PRD's four; I take them as the review has them and give each reason:

| Slice | What | After (ticket ids) | Why its own slice |
|---|---|---|---|
| **40.0** | The attestation, its sidecar, the verifier and their fixture, **frozen first** (the merge of v1.0.0's 40.0 and 40.1) | 35.1, 36.2C | The spine binds AD-12 to E39, E42 and E44, not E40, so a separate "goldens and pins" slice buys nothing; the fixture is the first commit of this slice. A different file set and reviewer (`tools/verify-export`, the signature object) |
| **40.1** | Export in a child process, and import with the tier and yank rule (v1.0.0's 40.2 and the import half of 40.4) | 40.0, 35.6 | The builder and the importer share the layout reader and the eligibility allow-list; the floor is dropped |
| **40.2** | The runner image and the exemplar, with the AgentCore container-contract conformance test | 40.1, 36.7, 39.4 | A new crate and a new container contract; waits on E36.7 for the runner's release subject and on E39's card form |
| **40.3** | The stop binding on the MAOS feed: effect from the binding, nonce-keyed replay and release, `stale` status (v1.0.0's 40.5 without the port) | 38.9, 42.4 | Edits `maos-bin`'s quarantine path; needs E42's one stop sequence |
| **40.4** | The score kit and the grade | 39.9 | Waits on E39 only, so it must not share a slice with the journey that waits on E42 (finding 12) |
| **40.5** | The exit journey: export, run, import, quarantine of a real run | 40.1, 40.2, 40.3, 40.4, 38.10, 42.7 | The exit; the quarantine of the real Docker Agent run needs E42's container-kill stop |

**Dropped:** v1.0.0's 40.6 (the cloud adapter; it returns only if OD-1 is ruled A), the `StopSource` port, and the version floor.

**Why six against four.** The PRD sized four before the quarantine, the grade and the runner were separate work (OQ-16). Merging 40.0 with 40.1 (attestation with builder) would put the verifier's author and the builder's under one reviewer, which the independence rule forbids; merging the grade with the journey would make the grade wait for E42 (finding 12).

**The epic's `after` edges** (root `tickets.toml`, entry 40): E35 (35.1, 35.6), E36 (36.2C, 36.7), E38 (38.9, 38.10), E39 (39.4, 39.9) and E42 (42.4, 42.7), each matched by a ticket-level id above; E42's ids were read last, from its `tickets.toml` as it stood on 2026-12-25, and E42 is being revised.

**Contention.** 40.0 to 40.2 touch new files (`tools/verify-export`, the builder under `crates/maos-spirit-cli`, the runner crate) and two shared ones, `crates/maos-spirit-cli/src/bin/maos-spirit.rs` and `docs/errors/error-catalog.json`, edited additively. 40.3 edits `crates/maos-bin/src/yank_policy.rs`, `quarantine.rs` and `host_config.rs`. `failure-modes.toml` and `RELEASE-HOLDS.md` are edited additively by every slice. 40.0 adds `Purpose::Export` to the signature object beside E41's `Purpose::SkillManifest`: whichever lands second rebases.

## 15. Not verified and unconfirmed

- Nothing was built, run or called. No test, container, cloud request or benchmark was run.
- **The AWS API in the new `agent-registry` namespace**: IAM action names, the record-not-found error shape, and whether `GetRegistryRecord` returns the latest revision (the reviewer's reading of the lifecycle page; I read the lifecycle diagram, not the API reference). Matters only if OD-1 is ruled A; the probe answers it.
- Whether AWS AgentCore Runtime accepts A2A 1.0 (its page shows 0.3.0 and `message/send`); ARM64 and `x86_64` V2 behaviour. OD-4 A tests the container contract hermetically and claims nothing about a real AgentCore run.
- The USD 0.400 per 1000 records figure is [UNVERIFIED].
- Which manifest tables the runner honours (the allow-list of section 4 is a starting set; 40.1 checks it against the runner and the exemplar).
- Whether E36.7's release-subject inventory can vouch a runner digest offline in a form `verify.py` can read; the fallback is the importer's own `runners` pin.
- `maos-wasm-host` as a library: the runner is a binary with a standalone `--component` mode (`crates/maos-wasm-host/src/runner.rs:1-20`); whether the engine setup can be linked without the Host's process boundary is not confirmed. If not, 40.2 grows a small refactor and is re-forecast.
- The OCI image-layout details (media types, config schema) are not re-read from the OCI specification here; 40.1 reads them at a pinned tag.
- Whether the registry owner lands the head and nonce fixes of `asks/ask-registry.md`; if not, 40.3 carries the nonce fix and the head fix stays an ask.
- Whether a local judge is available at zero spend (OD-3 D).
- E42's ticket ids (42.4, 42.7) were read from `epic-42-.../tickets/tickets.toml` on 2026-12-25 and E42 is being revised; the edges must be re-read before they are relied on.

## 16. The independent review (FableReach) and what changed

All twelve findings are taken. "Verified" means I read the code before taking it (section 17).

| # | Finding | Taken | Where |
|---|---|---|---|
| 1 | The attestation has no fixed point | **Verified by reading the layout**; two statements: in-image (package, runner, card template) and a sidecar with the image digests; a statement carrying an image digest is refused | D4, 5, contract `export.attestation` |
| 2 | An import can be admitted at a weaker tier, with no yank check | **Verified** (`install.rs:88`, `:100-125`, `admission.rs:259-335`); origin tier fixed at `PublicUntrusted`, "no yank check" reported. I correct one detail: the sandbox floor of a wasm component is `T2` at every tier | D11, 6 |
| 3 | The "expired authorization" case is frozen against a misreading | **Verified** (`yank_auth.rs:1-2`, `:158-180`); expected result is "acts"; a future-dated one beyond skew is refused | 9, contract `stop_binding.expiry` |
| 4 | A withheld yank reads `current` | **Verified**, partly a hole in today's client (a missing head passes; suffix withholding is undetectable); claim and threat row say "not detected"; the status word is `answering` | 8, 9, claim 40-r.f, `asks/ask-registry.md` |
| 5 | A replay re-imposes a hold the operator released; `auto_revoke` | **Verified**, a hole in today's client; idempotence and release keyed by (key, nonce); `auto_revoke` dropped from bindings | D8, D15, 8, 9 |
| 6 | The importer's card key is handed to the exporter's binary | Taken: the importer signs offline; the runner holds no key; a runner not vouched by release evidence is refused | D6, 5, 6 |
| 7 | The canary scan contradicts the allow-list | Taken: the gate runs in the Host process, the child gets only package and key; canaries live in the fixture only | D1, 4 |
| 8 | Eligibility is a deny-list | **Verified** (`ProviderConfig.endpoint_url`, `GatewayEntry.auth_secret_ref` are fields); allow-list; wasm bytes stated as not scanned | D12, 4 |
| 9 | `verify-export` never checks the publisher's signature | Taken: `package.json` and the public key travel; the verifier checks the package signature | D10, 5 |
| 10 | The AWS mapping contradicts AWS's lifecycle | Taken: only DEPRECATED stops; not-found is not a stop; probe walks the lifecycle; the namespace migration is noted | OD-1, 9 |
| 11 | "Runs on another runtime" is the null case; export moves no OKR-3 band | Taken: claim reworded; the AgentCore container contract is a hermetic conformance test; export slices carry R6, not OKR-3; R6 marked partly met; 0 of 11 | OD-4, OD-5, 6, 10 |
| 12 | The grade waits on all of E42 and uses a false word | Taken: its own slice after 39.9 only; a `flagged` state; one recorded rerun for a judge error; blinding by commit order, not file timestamp | 10, 14 |

**Where I differ, with the source.** (a) The review says the Local default gives a "sandbox floor T0": for a `wasm-component` package it is `T2` at every tier (`crates/maos-registry/src/admission.rs:10`, `:122-129`); the finding stands because the *tier obligations* differ, not the sandbox. (b) The review says "all ten shipped manifests are `rust-inproc`": there are 11 manifests, ten `rust-inproc` and `spirits/worker/manifest.toml` with no `[class]` (grep, 2026-12-25); the conclusion (none exportable) is the same. (c) On finding 4 the review says an empty list "passes every poll"; the client does also refuse a head below the cursor and an out-of-order batch (`yank.rs:123`, `:142-158`), so the hole is a missing head and suffix withholding, not any withholding; I state it that narrowly.

## 17. What I read in the code before taking findings 1, 2, 3, 4 and 5

| Finding | What I opened | What it showed |
|---|---|---|
| 1 | v1.0.0 contract `export.layout.image`, `attestation.fields.image` | `export.json` is a layer member and names `image.manifest_digest` and `config_digest`: a self-referential hash |
| 2 | `crates/maos-registry/src/install.rs:86-125`, `admission.rs:1-14`, `:108-129`, `:259-335`, `:507-531` | `registry_origin_tier: manifest.server_reported_tier.unwrap_or(TrustTier::Local)`; `Local` has strictness 0; the yank check is `client.yanks_since(0)` against the registry; wasm floor is T2 at every tier |
| 3 | `crates/maos-registry/src/yank_auth.rs:1-2`, `:100-180` | `verify_entry` calls `verify_signature` only; `verify` (freshness) is for mutations; "accepted withdrawals remain effective after their mutation credential expires" |
| 4 | `crates/maos-registry/src/client.rs:120-141`, `yank.rs:114-160`, `handlers/yanks_since.rs`, `crates/maos-domain/src/ports/registry.rs:381-392` | `head: Option<u64>`; refusal only `head < cursor`; dense-sequence check inside a batch; the server refuses to omit the head, the client does not require it |
| 5 | `yank_auth.rs:35-52`, `yank.rs:142-158`, `crates/maos-bin/src/yank_policy.rs:60-200`, `quarantine.rs:1-12` | the signed message omits the sequence; no nonce set anywhere; the observed-set is in memory; a CRL "is not a hold" |
