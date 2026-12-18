# MAOS capability inventory

Scope: repository records and source, not a build, deployment, or independent verification. “Default-linked” means compiled into the default `maos-bin` feature set, not that an adapter is enabled or configured at runtime. Default features are `network`, `online-adapters`, and `wasm-host`; `air-gap` and fixture/test modes are alternative compile choices (`crates/maos-bin/Cargo.toml:14-47`). The workspace package version is 1.1.0 (`Cargo.toml:69-74`).

## 1. Product, deployment and license

- **Default/release build:** `maos` host, `maosctl`, `maos-registry-server`, `maos-spirit`, and separate `maos-wasm-runner` are built by the release workflow (`.github/workflows/release.yml:80-95`); the default host includes Wasmtime (`crates/maos-bin/Cargo.toml:14-38`). Workspace is dual Apache-2.0 OR MIT (`Cargo.toml:69-74`).
- **Runnable deployment forms, configuration-dependent:** local one-process host and cross-host peer transport (`README.md:89-95`, `README.md:137-147`); systemd service (`packaging/systemd/maos.service:1-19`), container/Compose (`packaging/compose/compose.yaml:1-14`, `packaging/compose/compose.yaml:19-63`), and a one-replica persistent Kubernetes Helm StatefulSet (`packaging/helm/maos/README.md:1-24`). Chart A2A is off by default, exposes only a ClusterIP service when enabled, and installs no NetworkPolicy; chart and Compose explicitly do not support T3 Workers in the pod/container (`packaging/helm/maos/README.md:26-39`, `packaging/compose/compose.yaml:9-14`). Debian, RPM, Homebrew and AUR recipe files exist (`packaging/deb/control:1`, `packaging/rpm/maos.spec:1`, `packaging/homebrew/maos.rb:1`, `packaging/aur/PKGBUILD:1`); the ledger records older release recipes as publication scaffolds, not proof of installability (`RELEASE-HOLDS.md:99`).
- **Air-gap:** offline registry import exists (`README.md:238-248`); compile-out is not the isolation boundary, which is a network namespace; only specified replay and one-shot workloads were witnessed, not every deployment or always-on serve (`RELEASE-HOLDS.md:219`, `RELEASE-HOLDS.md:265-270`).

## 2. Isolation and Spirit forms

- **Architecture / implementation:** T0 trusted, T1 UID separation, T2 Linux Landlock plus seccomp, T3 T2 plus container; other OS primitives are ADR design statements, not evidence of equivalent production support (`docs/adr/ADR-004-hexagonal-sandboxing-with-os-native-primitives.md:4-14`, `crates/maos-exec-deps/src/lib.rs:1-16`). Strictest manifest, trust and operator floor is the stated policy (`docs/adr/ADR-004-hexagonal-sandboxing-with-os-native-primitives.md:12`).
- **Default-linked:** compiled-in first-party Rust actors, T3 CLI-wrapper subprocesses, and Wasmtime component runner in a T2 Linux process. Registry refuses third-party `rust-inproc`; `subprocess` is a manifest form, while `[cli_wrapper]` is a separate manifest shape (`docs/adr/ADR-060-spirit-forms-by-trust-tier.md:14-46`, `docs/adr/ADR-060-spirit-forms-by-trust-tier.md:67-96`, `crates/maos-wasm-host/src/lib.rs:3-15`). A component runs out-of-process, not as an in-process plugin; engine-free builds are supported (`crates/maos-bin/Cargo.toml:14-38`).
- **Network control:** T3 Worker has `--network=none`; scoped destination- and identity-bound bearer accesses a daemon proxy over a mounted Unix socket, while the raw vendor key stays daemon-side (`docs/adr/ADR-061-worker-egress-and-scoped-credential.md:14-33`). General outbound policy does not cover provider, registry or operator-configured MCP endpoints (`RELEASE-HOLDS.md:217-220`). Worker workspace disk is explicitly not quota-capped (`RELEASE-HOLDS.md:100`). No microVM implementation established by the scoped evidence.

## 3. Identity, policy and secrets

- **Default-linked, configuration-dependent:** capabilities have token, quota and audit types (`crates/maos-capability/src/lib.rs:3-13`); project specifies short-lived Spirit/PID-bound tokens (`README.md:163-165`, `docs/adr/ADR-023-capability-token-ttl-bind-to-pid.md:1`). Cedar PDP is at the binary edge, activated by policy configuration rather than a mandatory external server (`crates/maos-pdp/src/lib.rs:3-11`, `crates/maos-bin/Cargo.toml:62-68`).
- **OIDC:** static JWT/JWKS verification and online discovery are linked in the default profile (`crates/maos-sso/src/lib.rs:3-15`, `crates/maos-bin/Cargo.toml:35-36`). The loopback bearer holder chooses which valid assertion accompanies a task: door identity is asserted, not authenticated as that user; no SAML, SCIM or group sync (`RELEASE-HOLDS.md:241-244`).
- **Credentials:** environment/encrypted-file stores and Unix OS keyring are compiled as described in the host manifest; optional external `maos.kms.v1` sidecar has no built-in vendor KMS API; local master key is dev/CI only (`crates/maos-bin/Cargo.toml:65-68`, `crates/maos-bin/Cargo.toml:138-144`, `crates/maos-secrets/src/lib.rs:3-14`). The air-gap compile profile excludes external KMS/HSM (`RELEASE-HOLDS.md:225`); configured KMS-sealed Collective rows are currently write-only and fail closed on read, and TL identity assertions are not sealed (`RELEASE-HOLDS.md:221`). Loopback sidecar listener is not authenticated, and private-CA HTTPS is unsupported (`RELEASE-HOLDS.md:222`, `RELEASE-HOLDS.md:227`).

## 4. Audit, provenance and supply chain

- **Default-linked:** IAC routes through a Transparency Log and mailbox (`crates/maos-iac/src/lib.rs:3-11`); SQLite read-side audit adapter exposes Transparency and Approval logs, query and NDJSON (`crates/maos-audit/src/lib.rs:3-14`). Log-before-delivery is an asserted invariant, not a proven universal guarantee (`README.md:173-186`, `RELEASE-HOLDS.md:119`).
- **Configured audit rotation:** SQLite prefix segments have signed manifests, content digests, Merkle root and predecessor chain; rotation policy defaults and opt-in expiry are documented in the proposed ADR (`docs/adr/ADR-072-audit-store-rotation.md:2-5`, `docs/adr/ADR-072-audit-store-rotation.md:22-64`). A signature does not establish completeness or timestamps; removal of the newest segments together with live log is not detected because no external anchor is built (`docs/adr/ADR-072-audit-store-rotation.md:76-87`).
- **Artifacts and standalone verification:** JSON schemas define signed audit and trajectory bundles and cost attribution (`schemas/audit-bundle.schema.json:3-9`, `schemas/trajectory.schema.json:3-10`, `schemas/cost-attribution-payload.schema.json:1`); standalone Ed25519 audit and trajectory verifiers use an independently supplied public key and a Python crypto backend (`tools/verify-audit-bundle/README.md:1-35`, `tools/verify-trajectory/README.md:1-41`). The erasure verifier explicitly labels its v2 inventory contract unreleased and says a valid partial inventory does not prove complete erasure (`tools/verify-erasure/verify.py:1-12`). Audit replay functionality is present as a module (`crates/maos-audit/src/lib.rs:13-16`, `crates/maos-audit/src/replay/mod.rs:1`).
- **Signing:** publisher CLI signs SHA-256 of manifest plus artifact using Ed25519 before registry publication (`crates/maos-spirit-cli/src/lib.rs:3-7`); release workflow signs SHA256SUMS and verifies signature with release key (`.github/workflows/release.yml:331-354`); container workflow signs image digest using keyless cosign (`.github/workflows/container.yml:167`, `.github/workflows/container.yml:191-198`). An SBOM or SLSA provenance attestation is **not established** by these inspected release-signing surfaces. Two signed bundle identities do not prove two machines or operators (`RELEASE-HOLDS.md:89`).
- **Offline verification boundary:** no-skip `maos verify --offline` on a provisioned confined T3 host, direct egress exclusion, and shipped asset/probe verification are not demonstrated (`RELEASE-HOLDS.md:479-485`).

## 5. Governance and control

- **Default-linked / runtime configured:** operator CLI offers lifecycle, postures, halt resolution, audit and registry import; the state-changing door is authenticated loopback HTTP with a local protected bearer file (`README.md:238-264`). Cautious, assistive and autonomous-with-halt postures and halt resolution are described in the CLI (`README.md:83-87`, `README.md:238-255`). Approval, token revocation and control routes are present (`README.md:250-255`, `crates/maos-domain/src/lib.rs:14-16`).
- **Budget:** configured budgeted Spirits use guarded paid provider attempts, per-subject UTC-month ledger, reservations and a halt/fence; a Spirit without a configured budget is not metered by that controller (`crates/maos-bin/src/budget_control.rs:1-21`, `crates/maos-bin/src/budget_control.rs:192-225`). No universal all-cost hard limit follows from this.
- **Trust and registry:** registry exposes search, manifest, artifact, publish and deprecate with three-tier admission (`crates/maos-registry/src/lib.rs:1-16`); skill format discovery and admission queue exist but the kernel does not execute/interpret skill content (`crates/maos-skill/src/lib.rs:3-16`). Escape detector is a read-only structural anomaly signal, not a claim of comprehensive attack detection (`crates/maos-escape-detector/src/lib.rs:3-14`).
- **Claims bounded:** no external penetration test, ECCN determination or performance verdict is claimed (`RELEASE-HOLDS.md:34-54`); all fourteen invariant ledger entries are asserted, not guaranteed (`RELEASE-HOLDS.md:119`). Older one-shot collective erase/legal hold operator-axis boundary is recorded separately; do not generalize it to all newer door paths (`RELEASE-HOLDS.md:82`).

## 6. Extensibility and reference Spirits

- **Default-linked and author tools:** stable Rust ABI and SDK/proc macro (`crates/maos-spirit-abi/src/lib.rs:1-12`, `crates/maos-spirit-sdk/src/lib.rs:3-15`); WIT `maos:spirit@2.4.0` uses Content-Length + CBOR and has recall, context report, skill-authoring and lifecycle interfaces (`wit/spirit.wit:1-25`, `wit/spirit.wit:36`). Rust and TypeScript scaffolds exist; TS builds a component using Node and componentize tooling (`README.md:295-313`, `templates/spirit-ts/README.md:1-25`). `maos-spirit validate` and signed publish support distribution (`templates/spirit-ts/README.md:28-35`, `crates/maos-spirit-cli/src/lib.rs:3-7`); MCP provides tool integration and skills are opaque markdown (`crates/maos-mcp/src/lib.rs:3-14`, `crates/maos-skill/src/lib.rs:3-16`). The checked-in author kit is present (`kit/spirit-author/RUN-PROMPT.md:1`).
- **Important limits:** third-party registry Rust-in-process is refused; componentized domain example cannot call model, network or file via an inference import (`docs/adr/ADR-060-spirit-forms-by-trust-tier.md:69-82`, `RELEASE-HOLDS.md:177`). Components lack guest timers (`RELEASE-HOLDS.md:205`); author-validation success does not guarantee launch on any Host (`RELEASE-HOLDS.md:179`).
- **Manifests:** Butler (`spirits/butler/manifest.toml:1-16`), Researcher (`spirits/researcher/manifest.toml:1-14`), Observer (`spirits/observer/manifest.toml:1-10`), Orchestrator (`spirits/orchestrator/manifest.toml:1-13`), Worker (`spirits/worker/manifest.toml:1-14`), Architect (`spirits/architect/manifest.toml:1-9`), Reviewer (`spirits/reviewer/manifest.toml:1-9`), Mira (`spirits/mira/manifest.toml:1-10`), Nash (`spirits/nash/manifest.toml:1-9`), Digest (`spirits/digest/manifest.toml:1-11`) and hello-spirit (`spirits/hello-spirit/manifest.toml:1-13`). The README's nine omit Digest and hello (`README.md:405-420`); all ten Spirit workspace members including Digest are explicitly listed in `Cargo.toml:46-54` and `Cargo.toml:64`, while hello has a separate crate and manifest (`Cargo.toml:38`, `spirits/hello-spirit/manifest.toml:1-9`). Claude and Codex worker manifest variants exist (`spirits/worker/manifest-claude.toml:25`, `spirits/worker/manifest-codex.toml:57`).

## 7. Composability and protocols

- **Default-linked:** IAC mailbox and routing (`crates/maos-iac/src/lib.rs:3-11`); local orchestration with queued safe-point dispatch (`crates/maos-orchestrator-buffer/src/lib.rs:3-13`) and pairwise signed cohort manifest (`crates/maos-cohort/src/lib.rs:3-12`). Cross-host A2A TCP provides JSON-RPC over mTLS with TOFU pinning (`crates/maos-a2a-tcp/src/lib.rs:3-11`); A2A v1 HTTP Agent Card, JSON-RPC, ES256 card signing and TLS listener are under default `online-adapters` (`crates/maos-a2a-http/src/lib.rs:1-14`, `crates/maos-bin/src/lib.rs:3-15`).
- MCP client supports stdio, SSE and Streamable HTTP; registry itself implements an MCP Streamable HTTP server, which must not be confused with a general-purpose MCP server (`crates/maos-mcp/src/lib.rs:3-14`, `crates/maos-registry/src/lib.rs:1-8`). MCP OAuth is limited to pre-registered client credentials, not user-delegated flows (`RELEASE-HOLDS.md:249-252`). ACP server uses NDJSON stdio (`crates/maos-acp/src/lib.rs:3-8`). v1.0 scope did not establish ACP, public MCP and A2A together in one session (`RELEASE-HOLDS.md:111`); no later positive witness is established here.
- Provider adapter modules include Anthropic, OpenAI, Gemini and Ollama; provider IDs also include Kimi (`crates/maos-providers/src/lib.rs:8-30`). CLI worker variants support Codex and Claude (`spirits/worker/manifest-claude.toml:25`, `spirits/worker/manifest-codex.toml:57`). The checked-in business workflow runs local catalog-backed graphs with rules/cassette and specifically does not call live models or remote agents (`examples/workflows/README.md:1-3`).

## 8. State and durability

- **Default-linked, runtime configuration dependent:** private, shared and collective memory tiers; private uses per-Spirit filesystem and principal index, with per-identity quotas (`crates/maos-kernel-core/src/memory/mod.rs:5-13`, `crates/maos-kernel-core/src/memory/mod.rs:183-210`). Loom-lite is user-space Postgres/pgvector collective storage with kernel mediation (`crates/maos-loom-lite/src/lib.rs:3-14`); configured encrypted Collective reads currently fail closed (`RELEASE-HOLDS.md:221`). Quota does not cover collective tier (`RELEASE-HOLDS.md:128`).
- WIT lifecycle supports state-preserving component swaps (`wit/spirit.wit:19-25`); operator-reverted swap and consent limits are explicit (`RELEASE-HOLDS.md:198-204`). Supervisor and checkpoint/resume primitives exist (`crates/maos-kernel-core/src/lib.rs:9-12`, `crates/maos-orchestrator-buffer/src/lib.rs:3-13`). Delegated-task crash safety is not universal: a crash between `journal(Written)` and worker spawn may leave a durable duplicate with no execution record (`RELEASE-HOLDS.md:90`).

## 9. Observability and evaluation

- **Default-linked but runtime opt-in:** OpenTelemetry is off without a configured sink/endpoint (`crates/maos-telemetry/src/lib.rs:3-16`); OTLP HTTP/JSON projection has only one production live span, `maos.iac_frame`, and task projections after completion; capability spans are unwired, and model/tool durations are unavailable (`docs/reference/otel-genai-v0.1.0.md:20`, `docs/reference/otel-genai-v0.1.0.md:77`, `docs/reference/otel-genai-v0.1.0.md:142`, `RELEASE-HOLDS.md:255-258`). Live spans can drop; completed-task spans can repeat, and no vendor collector proof is claimed (`RELEASE-HOLDS.md:259-261`).
- SIEM projection includes NDJSON, CEF and RFC5424; configured TLS syslog network sink is default-linked through online adapters (`crates/maos-siem/src/lib.rs:3-16`, `crates/maos-bin/Cargo.toml:35-36`). No HEC/HTTP sink or exactly-once claim; collector close is not proof of application receipt (`RELEASE-HOLDS.md:229-231`, `RELEASE-HOLDS.md:237`).
- Evaluation corpora and halt recall/precision gates exist (`crates/maos-eval/Cargo.toml:8`, `crates/maos-eval/src/lib.rs:3-9`), plus performance and journey harnesses (`crates/maos-bench/src/lib.rs:3-16`, `crates/maos-journey-test/src/lib.rs:3-10`). Recorded-input journey success does not prove reasoning quality or live-provider non-drift (`crates/maos-journey-test/src/lib.rs:5-10`); performance figures remain absent as release claims (`RELEASE-HOLDS.md:44-54`).

## 10. Operations, stability and gates

- Binary release recipe, systemd, Compose and Helm are above; release workflow builds Linux x86-64/aarch64 and macOS aarch64, while Windows release support is held (`.github/workflows/release.yml:51-53`, `.github/workflows/release.yml:331-334`).
- ABI 1, current manifest schema 9 with supported window 1–9, CLI wrapper schema 1–2, fail-closed incompatible admission; 2-minor warning then 1-major removal; v1.0 one-year LTS and security-only after year one (`STABILITY.md:14-44`, `STABILITY.md:53-73`).
- README describes PR gates for invariant lock, kernel KLOC, ABI diff, service boundary and I9 (`README.md:422-436`); the lock gate runs PR-supplied code and is not tamper-resistant against that PR (`RELEASE-HOLDS.md:131`). The stated kernel-core budget is 24,000 `tokei` lines, alarm at 23,000, with the README recording 22,143; this is a recorded figure, not a measurement in this audit (`README.md:169-171`).
- The README says 60 members (`README.md:348-350`), generated stability matrix says 61 (`STABILITY.md:21-30`); neither should be inferred from old prose over actual workspace membership (`Cargo.toml:1-65`). `spirits/README.md` and `schemas/README.md` claim empty future directories despite existing files (`spirits/README.md:1-10`, `schemas/README.md:1-7`, `spirits/digest/manifest.toml:1-11`, `schemas/trajectory.schema.json:3-6`). Historical ABI/form prose in ADR-060 is superseded by later WIT and shipped runner evidence (`docs/adr/ADR-060-spirit-forms-by-trust-tier.md:33-61`, `wit/spirit.wit:1-25`, `crates/maos-wasm-host/src/lib.rs:3-15`).

## Crate inventory

The following are crate responsibilities, not claims that every crate is separately included/enabled in the default host. Workspace membership is listed in `Cargo.toml:3-65`; links/feature flags for host are in `crates/maos-bin/Cargo.toml:14-102`.

- `maos-a2a-core` — transport-independent A2A consent, pins and routing (`crates/maos-a2a-core/Cargo.toml:2-8`).
- `maos-a2a-http` — A2A v1 HTTP wire and signed Agent Cards (`crates/maos-a2a-http/Cargo.toml:2-8`).
- `maos-a2a-tcp` — cross-host mTLS TCP transport (`crates/maos-a2a-tcp/Cargo.toml:2-8`).
- `maos-a2a` — in-process A2A loopback router (`crates/maos-a2a/Cargo.toml:2-8`).
- `maos-acp` — editor-facing stdio ACP server (`crates/maos-acp/Cargo.toml:2-8`).
- `maos-attrs` — I9 procedural attribute (`crates/maos-attrs/Cargo.toml:2-8`).
- `maos-audit` — read-side SQLite audit query, export and replay (`crates/maos-audit/Cargo.toml:2-8`, `crates/maos-audit/src/replay/mod.rs:1`).
- `maos-bench` — measurement and halt replay harness (`crates/maos-bench/Cargo.toml:2-8`).
- `maos-bin` — Host executable and composition root (`crates/maos-bin/Cargo.toml:2-12`).
- `maos-capability` — token, quota, audit and working-memory types (`crates/maos-capability/Cargo.toml:2-8`).
- `maos-cli` — operator CLI (`crates/maos-cli/Cargo.toml:2-11`).
- `maos-cohort` — signed cohort manifest and mesh foundation (`crates/maos-cohort/Cargo.toml:2-8`).
- `maos-compliance` — ComplianceClaim evaluator and drift (`crates/maos-compliance/Cargo.toml:2-8`).
- `maos-control` — authenticated loopback operator surface (`crates/maos-control/src/lib.rs:3-6`).
- `maos-corpus-gen` — redaction and adversarial corpus generators (`crates/maos-corpus-gen/Cargo.toml:2-8`).
- `maos-director-surface` — kernel-adjacent notification dispatcher (`crates/maos-director-surface/src/lib.rs:3-8`).
- `maos-domain` — pure types and invariants (`crates/maos-domain/Cargo.toml:2-8`).
- `maos-egress` — daemon Worker proxy and scoped credentials (`crates/maos-egress/Cargo.toml:2-8`).
- `maos-escape-detector` — out-of-kernel structural anomaly signal (`crates/maos-escape-detector/Cargo.toml:2-8`).
- `maos-eval` — corpora and evaluation gates (`crates/maos-eval/Cargo.toml:2-8`).
- `maos-exec-deps` — Linux exec dependency resolution for Landlock (`crates/maos-exec-deps/Cargo.toml:2-8`).
- `maos-fkcs` — frozen-kernel conformance CI infrastructure (`crates/maos-fkcs/src/lib.rs:3-7`).
- `maos-frame-codec` — bounded subprocess frame codec (`crates/maos-frame-codec/src/lib.rs:1-9`).
- `maos-host` — Spirit form to launch-plan port (`crates/maos-host/Cargo.toml:2-8`).
- `maos-iac` — IAC mailbox, transparency and routing (`crates/maos-iac/Cargo.toml:2-8`).
- `maos-journey-test` — recorded-input journey acceptance harness (`crates/maos-journey-test/src/lib.rs:3-10`).
- `maos-kernel-core` — kernel services, mediation and journal (`crates/maos-kernel-core/Cargo.toml:2-8`).
- `maos-loom-lite` — Postgres/pgvector collective memory (`crates/maos-loom-lite/Cargo.toml:2-8`).
- `maos-manifest` — Spirit manifest parsing and validation (`crates/maos-manifest/Cargo.toml:2-8`).
- `maos-mcp` — MCP gateway/client adapter (`crates/maos-mcp/Cargo.toml:2-8`).
- `maos-notify-push` — HTTP push adapter (`crates/maos-notify-push/Cargo.toml:2-8`).
- `maos-orchestrator-buffer` — instruction checkpoint/resume queue (`crates/maos-orchestrator-buffer/Cargo.toml:2-8`).
- `maos-pdp` — Cedar policy decision adapter (`crates/maos-pdp/Cargo.toml:2-8`).
- `maos-persistence` — adapters including durable TOFU pin store (`crates/maos-persistence/src/lib.rs:3-10`).
- `maos-providers` — model-provider drivers (`crates/maos-providers/Cargo.toml:2-8`).
- `maos-registry` — MCP registry server/client (`crates/maos-registry/Cargo.toml:2-8`).
- `maos-secrets` — keyring, secret-provider and KMS adapters (`crates/maos-secrets/src/lib.rs:3-14`).
- `maos-shell` — initialization, REPL and audit surface (`crates/maos-shell/Cargo.toml:2-8`).
- `maos-siem` — redacted SIEM projection and forwarding (`crates/maos-siem/Cargo.toml:2-8`).
- `maos-skill` — skill schema and admission queue (`crates/maos-skill/Cargo.toml:2-8`).
- `maos-spirit-abi` — stable wire types (`crates/maos-spirit-abi/Cargo.toml:2-8`).
- `maos-spirit-cli` — producer validation and publishing CLI (`crates/maos-spirit-cli/Cargo.toml:2-11`).
- `maos-spirit-derive` — Spirit implementation procedural macro (`crates/maos-spirit-derive/Cargo.toml:2-8`).
- `maos-spirit-hello` — reference acknowledgement (`crates/maos-spirit-hello/Cargo.toml:2-8`).
- `maos-spirit-sdk` — Spirit author SDK (`crates/maos-spirit-sdk/Cargo.toml:2-8`).
- `maos-sso` — OIDC assertion verification and discovery (`crates/maos-sso/Cargo.toml:2-8`, `crates/maos-sso/src/lib.rs:3-15`).
- `maos-telemetry` — OpenTelemetry adapter (`crates/maos-telemetry/Cargo.toml:2-8`).
- `maos-topology` — catalog-authorized workflow compiler (`crates/maos-topology/Cargo.toml:2-8`).
- `maos-wasm-host` — Wasmtime component adapter and runner (`crates/maos-wasm-host/Cargo.toml:2-11`).
- `xtask` — workspace build-discipline gates (`Cargo.toml:3-5`, `README.md:422-436`).
- Reference Spirit workspace crates and example crate are separately enumerated in `Cargo.toml:45-54` and `Cargo.toml:64`; their manifests and roles appear in section 6 above.
