# Citation check
checked: 157

Count unit: 91 cited B3 cells, 13 MAOS B3 cells, 10 cited C1 evidence cells, and 43 cited sentences/cells in the remaining sections. Findings also include uncited absence and numerical claims checked against the records; the count is not a count of individual citation markers. Verdict counts in the reply count finding blocks, not checked units.

## 133
text: Google Agent Platform — Composability across vendors: Strong [27][192]
marker: [27][192]
verdict: partly supported
digest says: “Agent Runtime documents A2A-based interoperable multi-agent systems as preview” (google-r1-1.md:34).
suggested confidence or wording note: MEDIUM — qualify preview A2A or use Partial under the stated rating definition; container acceptance and registration are supported.

## 134
text: Microsoft Foundry + Agent 365 — Audit integrity: Partial [110]
marker: [110]
verdict: not supported
digest says: “Agent identity creation is logged as service-principal creation and blueprint creation as application creation; auditors must inspect agentType fields to identify agent involvement.” (microsoft-r2-1.md:22).
suggested confidence or wording note: MEDIUM — ordinary event logging does not establish optional or limited integrity protection; cite actual integrity evidence or downgrade.

## 136
text: kagent + agentgateway — Spend control: Strong [124]
marker: [124]
verdict: partly supported
digest says: “AAIF reports ... API-key-scoped budgets for standalone deployments in v1.5.” (claw-r2-1.md:39).
suggested confidence or wording note: MEDIUM — the documented budget is restricted to standalone/API-key scope; explain that limit or rate Partial.

## 138
text: Anthropic — Provenance of agents and tools: Partial: managed marketplaces, no signing [144][146]
marker: [144][146]
verdict: partly supported
digest says: “Plugin marketplaces are catalogs ... managed policy can register marketplaces and force-enable or block named plugins” (anthropic-r2-1.md:37); “The format specification ... does not specify a required signature or mandatory verification procedure” (anthropic-r2-1.md:52).
suggested confidence or wording note: MEDIUM — neither statement establishes that Anthropic has no signing implementation; distinguish no signature requirement found from absence.

## 139
text: kagent + agentgateway — Agent identity: Partial [62]
marker: [62]
verdict: not supported
digest says: “The demonstrated deployment starts an agent pod, uses Kubernetes Secrets for model credentials, and includes PostgreSQL for state” (oss-r1-1.md:40).
suggested confidence or wording note: MEDIUM — credential storage and gateway authentication do not establish per-agent identity; cite such evidence or use Not found.

## 140
text: Google Agent Platform — Policy enforcement: Strong [127][25]
marker: [127][25]
verdict: partly supported
digest says: “Gateway deployment stages and coverage vary: GKE is preview, Cloud Run ingress is preview and egress limited preview, and cross-cloud is limited preview” (google-r2-1.md:11).
suggested confidence or wording note: MEDIUM — distinguish GA semantic policy from preview deployment modes, or rate Partial under the declared definition.

## 144
text: OpenClaw family — Self-host and air gap: Strong [61]
marker: [61]
verdict: partly supported
digest says: “Hermes can run locally or on user-controlled infrastructure and lists local, Docker, SSH, Modal, Daytona and Vercel Sandbox terminal backends” (oss-r1-1.md:33).
suggested confidence or wording note: MEDIUM — local hosting does not establish disconnected end-to-end operation; separate self-hosting from air-gap evidence.

## 144
text: OpenShell / Agent Substrate — Self-host and air gap: Strong [195][196]
marker: [195][196]
verdict: partly supported
digest says: “signed independently verifiable audit and an end-to-end air-gap deployment are not established by these sources” (redteam-niche.md:10); “Kubernetes deployment requires a CNI that enforces NetworkPolicy” (kernels-r3-1.md:8).
suggested confidence or wording note: MEDIUM — neither cited repository establishes end-to-end air gap; rate that dimension unknown rather than Strong.

## 146
text: OpenClaw family — Outside adoption: Very large [116][61]
marker: [116][61]
verdict: partly supported
digest says: “GitHub ... showed 396,379 stars ... this is repository metadata” (claw-r2-1.md:6); “approximately 274,000 stars” (claw-r2-1.md:16).
suggested confidence or wording note: MEDIUM — stars measure repository attention, not users or outside deployments; label reach as an adoption proxy.

## 150
text: Ahead of every substrate surveyed ... No surveyed platform documents a signed, chained log of agent actions as a native feature [149][29][138][124].
marker: [149][29][138][124]
verdict: partly supported
digest says: “VaultRun already claims an Apache-2.0 self-hosted sandbox runtime with ... HMAC-signed hash-chained logs” (redteam-niche.md:12); “toolcage describes a SHA-256 linked audit chain with Ed25519 signed checkpoints” (kernels-r3-1.md:36).
suggested confidence or wording note: HIGH — limit the comparison to specified major platforms and state the search boundary; surveyed smaller runtimes explicitly claim competing features.

## 151
text: AWS and Google ship the same idea at a gateway with general availability and a vendor behind it [7][127].
marker: [7][127]
verdict: partly supported
digest says: “Gateway deployment stages and coverage vary: GKE is preview, Cloud Run ingress is preview and egress limited preview, and cross-cloud is limited preview” (google-r2-1.md:11).
suggested confidence or wording note: MEDIUM — specify which Google policy feature is GA instead of implying all gateway modes are GA.

## 152
text: cross-vendor composability (cannot be called as an MCP server, cannot register into the registries the platforms run)
marker: none (project record)
verdict: partly supported
digest says: “registry itself implements an MCP Streamable HTTP server ... [not] a general-purpose MCP server” (part-a-capability-inventory.md:43); “Google Cloud Agent Registry documents manual registration of external-cloud, on-premises and cross-project agents ... A2A registrations import or synchronize an Agent Card” (compose-r3-1.md:27).
suggested confidence or wording note: HIGH — qualify the MCP server as registry-only and distinguish an unwitnessed external registration from an established inability.

## 156
text: at least six small projects now do or claim to [ship a signed, chained action log natively]: ... Microsoft's kars reference implementation ... [220]
marker: [220]
verdict: not supported
digest says: “per-tool MCP allowlists and SHA-256 hash-chained audit ... a hash chain is not itself a signature” (redteam-niche.md:11).
suggested confidence or wording note: HIGH — kars is evidence of chaining, not signing; the count of six signed-and-chained implementations is unsubstantiated.

## 160
text: Every managed runtime and sandbox provider surveyed isolates with a microVM or gVisor [3][29][12][36].
marker: [3][29][12][36]
verdict: not supported
digest says: “Cloud environments ... each session receives a fresh isolated Linux container” (anthropic-r2-1.md:13); “Cloudflare offers ... a separate Dynamic Worker JavaScript sandbox using V8 plus a process-level sandbox” (isolation-r1-1.md:8).
suggested confidence or wording note: HIGH — list the supported offerings rather than universalizing the isolation primitive across all surveyed services.

## 168
text: 11% ranked losing the audit trail as the top risk [224]
marker: [224]
verdict: partly supported
digest says: “only 11% chose loss of an audit trail as the single biggest risk of agent access to a person's email” (redteam-niche.md:15).
suggested confidence or wording note: MEDIUM — preserve the question's email-access context; it is not a general agent-risk ranking.

## 182
text: Third parties cannot bring an existing agent
marker: [151][27][146][122] (MAOS record)
verdict: partly supported
digest says: “CLI worker variants support Codex and Claude” (part-a-capability-inventory.md:44); “third-party ACP-compatible agents, including Claude Code, Codex ...” (frameworks-r2-1.md:34).
suggested confidence or wording note: HIGH — qualify that generic external-agent hosting is missing; existing coding-agent harnesses already run through CLI Workers.

## 183
text: MAOS cannot be called or discovered by other substrates
marker: [192][1] (MAOS record)
verdict: partly supported
digest says: “A2A v1 HTTP Agent Card, JSON-RPC, ES256 card signing and TLS listener are under default online-adapters” and “ACP server uses NDJSON stdio” (part-a-capability-inventory.md:42-43).
suggested confidence or wording note: HIGH — existing A2A and ACP endpoints permit calling in supported forms; external registry interoperability is not witnessed.

## 184
text: No native signed action log on any platform [149][29]
marker: [149][29]
verdict: partly supported
digest says: “VaultRun ... HMAC-signed hash-chained logs” (redteam-niche.md:12); “toolcage describes a SHA-256 linked audit chain with Ed25519 signed checkpoints” (kernels-r3-1.md:36).
suggested confidence or wording note: HIGH — restrict the absence to the major managed platforms and make its search scope explicit.

## 185
text: no enforced signatures anywhere [146][76][181]
marker: [146][76][181]
verdict: not supported
digest says: “The earlier broad finding of no enforced verification for agent tool artifacts is challenged by Docker's described verification for Docker Hub `mcp/...` images” (auditprov-r3-1.md:34).
suggested confidence or wording note: HIGH — Docker verification is a specific counterexample; describe its namespace and version limits.

## 191
text: registries are converging under foundations [77][188]
marker: [77][188]
verdict: not supported
digest says: “The registry is a centralized public MCP server metadata service backed by Anthropic, GitHub, PulseMCP and Microsoft” (standards-r2-1.md:7); “Agent Skills became an Agentic AI Foundation hosted project” (compose-r3-1.md:16).
suggested confidence or wording note: MEDIUM — the cited foundation hosts a specification, not evidence that registries are converging under foundations.

## 196
text: SBOM and SLSA provenance on every release, which wasmCloud and Chainguard already publish [100][80]
marker: [100][80]
verdict: partly supported
digest says: “wasmCloud's v2.14.0 release includes Sigstore JSON and SPDX SBOM assets for runtime images” (wasm-r2-1.md:22); Chainguard has “per-build SLSA provenance ... and SPDX SBOM attestations” for mcp-atlassian images (standards-r2-1.md:20).
suggested confidence or wording note: MEDIUM — wasmCloud evidence does not establish SLSA provenance or every-release coverage; retain the narrower artifact-specific claim.

## 220
text: Supply-chain security of skills and tools — The year's main incident class [59][81]
marker: [59][81]
verdict: not supported
digest says: “Unit 42 reported five malicious skills that escaped contemporaneous screening” (oss-r1-1.md:20); Snyk reports “76 human-confirmed malicious payloads” in a historical scan (anthropic-r2-1.md:53).
suggested confidence or wording note: MEDIUM — the two studies establish a significant incident class, not a comparative ranking of all incident classes.

## 222
text: Container and open protocols port; registries, memory and identity do not [5]
marker: [5]
verdict: partly supported
digest says: “Registry IAM/RAM governance, managed Memory APIs and Runtime invocation/session behavior remain AWS-specific integration points; actual migration effort is not quantified” (aws-r2-1.md:49).
suggested confidence or wording note: MEDIUM — specific AWS interfaces are integration boundaries, not evidence that every registry, memory store or identity cannot be migrated.

## 235
text: Pricing rows (AgentCore, sandbox providers, Agent 365) come from undated live pricing pages read on 2026-12-18
marker: none
verdict: wrong number
digest says: “Daytona's December 15 pricing page quotes ...” (sandbox-r2-1.md, Daytona pricing bullet); “Vercel ... | pub: 2026-12-16” (sandbox-r2-1.md, Vercel pricing bullet).
suggested confidence or wording note: LOW — distinguish undated live pages from the dated Daytona and Vercel pages; access date is not publication date.
