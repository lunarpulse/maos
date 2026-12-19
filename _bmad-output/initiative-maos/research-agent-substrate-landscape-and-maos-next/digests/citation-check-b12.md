# Citation check
checked: 81

Count uses citation-bearing sentences outside tables and citation-bearing cells in B2; additional unmarked MAOS and absence assertions were also examined. Verdict totals below count finding blocks, not mutually exclusive statement units.

## 21
text: It has built what it set out to build and has not yet proven or shared it.
marker: none (project record)
verdict: partly supported
digest says: “Founder made v0.1 placeholder/kernel J0, moving founder loop to v0.8”; “No record of ... a qualifying complete four-pattern operator demonstration” (part-a-goal-audit.md, Goals and differentiators). It records the original generic third-party subprocess form as never built (part-a-goal-audit.md, Roadmap departure).
suggested confidence or wording note: Distinguish delivered mechanisms from unmet, unmeasured or superseded original goals; the no-anchoring qualification is not enough for this blanket claim.

## 33
text: AWS, Google and Microsoft each ship per-agent identity, policy at a tool gateway, and a registry with approval [7][125][109][150].
marker: [7][125][109][150]
verdict: partly supported
digest says: “Policy is generally available ... attached to Gateway” (aws-r1-1.md:19); “Agent Identity assigns each deployed agent ... SPIFFE ID” (google-r2-1.md:6); “An agent identity is a special Entra service principal created from a blueprint” (microsoft-r2-1.md:18); “Publishers may submit records for curator review ... admins can approve” (aws-r2-1.md:25).
suggested confidence or wording note: The cited bullets demonstrate different components for different vendors, not all three capabilities for each; Google/Microsoft registry approval and Microsoft per-tool gateway policy are not established here.

## 34
text: No surveyed platform ships a signed, chained record of agent actions as a native feature [149][29][138]. This is the one axis where MAOS leads every substrate surveyed.
marker: [149][29][138]
verdict: partly supported
digest says: “CloudTrail optionally hashes each delivered log file, signs an hourly digest ... and links each digest to the preceding digest signature” (auditprov-r3-1.md:7); “earlier broad finding that no tamper-evident agent audit exists is too broad” (auditprov-r3-1.md:33); “removal of the newest segments together with live log is not detected because no external anchor is built” (part-a-capability-inventory.md, Audit).
suggested confidence or wording note: Limit to native, complete action-level capture not established by the search; a categorical survey-wide absence and unconditional lead are stronger than the evidence.

## 35
text: The largest runtimes won on reach and suffered malicious skills and sandbox escapes [116][59][81][119].
marker: [116][59][81][119]
verdict: partly supported
digest says: “GitHub ... showed 396,379 stars ... this is repository metadata” (claw-r2-1.md:6); “five malicious skills that escaped contemporaneous screening” (oss-r1-1.md:20); “Hermes ... goal gate ... outside the configured terminal sandbox” (claw-r2-1.md:19).
suggested confidence or wording note: Stars and incidents do not show that distribution caused adoption, or that both runtimes suffered both incident types.

## 87
text: The managed platforms converged on one governance stack: an identity per agent, policy at a tool-call gateway, a registry with approval, and OpenTelemetry traces.
marker: none (B1 heading; see [7][125][109][150])
verdict: partly supported
digest says: “Foundry explicitly says its governance integrations are not one interchangeable control plane, that policies have different enforcement points” (redteam-interop.md, Microsoft Foundry control plane); AWS curator approval is documented in aws-r2-1.md:25.
suggested confidence or wording note: Treat this as shared capabilities rather than a demonstrated uniform enforcement stack; approval and gateway interception are not established for every platform.

## 89
text: AWS Bedrock AgentCore runs each session in its own microVM, capped at eight hours, with an EC2-backed option up to 14 days [3][4].
marker: [3][4]
verdict: partly supported
digest says: “On the microVM compute type, each session has a dedicated microVM” (aws-r1-1.md:10); “Instances ... can co-locate multiple agents” (aws-r1-1.md:9); “Instances can be configured up to 14 days” (aws-r1-1.md:11).
suggested confidence or wording note: Limit the per-session microVM and eight-hour statements to the microVM compute type, not the Instances option.

## 89
text: The Registry ... can quarantine an agent and stop its live sessions [5][150].
marker: [5][150]
verdict: partly supported
digest says: “Quarantining an autodetected Registry workload denies new AgentCore Runtime invocations and stops its live sessions” (aws-r2-1.md:26).
suggested confidence or wording note: Restrict quarantine and session-stop claims to autodetected Registry workloads and Runtime sessions.

## 93
text: Google's air-gapped Distributed Cloud hosts models and local agents ... but not the managed Agent Runtime [136].
marker: [136]
verdict: partly supported
digest says: “this announcement does not establish that the managed Gemini Enterprise Agent Runtime itself runs disconnected on premises” (google-r2-1.md:38).
suggested confidence or wording note: A source not establishing disconnected Runtime is not affirmative evidence it cannot run there; preserve the search-bound qualification.

## 99
text: agentgateway reports unified logs with no tamper evidence [124].
marker: [124]
verdict: partly supported
digest says: “AAIF reports unified logs for LLM, MCP and A2A calls in v1.3; this does not establish tamper evidence or replay” (claw-r2-1.md:40).
suggested confidence or wording note: Say the cited documentation does not establish tamper evidence, rather than stating the logs have none.

## 100
text: Tamper-evident agent records exist only in small projects [178][179].
marker: [178][179]
verdict: partly supported
digest says: “Bedrock agent API data events can be combined with CloudTrail file-integrity validation” (auditprov-r3-1.md:33); “Obsigna ... proxy signs tool calls” (auditprov-r3-1.md:11); AgentAudit documents signed roots and external anchoring (auditprov-r3-1.md:13).
suggested confidence or wording note: The examples are real project claims, but “only” excludes configured CloudTrail integrity for agent API records and overgeneralizes the search.

## 101
text: The official MCP Registry ... verifies only the publisher's namespace [76][77].
marker: [76][77]
verdict: partly supported
digest says: “repository architecture lists an internal OSV.dev malware check at publish and scheduled sweep ... actual hosted rollout and coverage were not verified” (standards-r2-1.md:40).
suggested confidence or wording note: Namespace ownership is established; “only” overlooks documented scanning and its unverified rollout.

## 105
text: Microsoft's MIT-licensed Agent Governance Toolkit enforces policy at framework adapters, not at an operating-system boundary [197][198].
marker: [197][198]
verdict: partly supported
digest says: “Agent-OS's architecture describes framework adapter interception ... not evidence of mandatory kernel syscall confinement” (kernels-r3-1.md:20); “Treat the architecture document as potentially stale, not as authoritative proof of current interfaces” (kernels-r3-1.md:43).
suggested confidence or wording note: Frame adapter-level enforcement as documented architecture, not verified current or exhaustive enforcement.

## 107
text: MCP's current revision ... a required `server/discover` call [65][185].
marker: [65][185]
verdict: partly supported
digest says: “servers must implement discovery, while clients need not call it” (verify-open.md, claim 1); “mandates `server/discover`” (compose-r3-1.md:6).
suggested confidence or wording note: Clarify that the server must implement discovery, not that every client must invoke it.

## 107
text: The portable unit for an agent is a container with a small HTTP contract [151][27][12]. Declarative formats have thin adoption [194][157].
marker: [151][27][12][194][157]
verdict: partly supported
digest says: “Marketplace's listed MCP container contract ... agent listing specifies ... /ping and /invocations ... A2A uses port 9000” (aws-r2-1.md:31); Oracle shows adapters for several frameworks (compose-r3-1.md:31); Letta's retrieved examples are Letta-server imports, “not evidence of independent framework adoption” (frameworks-r2-1.md:23).
suggested confidence or wording note: These document several platform-specific contracts and examples, not one universal portable unit or quantified adoption of declarative formats.

## 115
text: No general spend cap beyond Payments [5].
marker: [5]
verdict: partly supported
digest says: “these payment-specific controls do not establish a universal inference-and-compute spending cap” (aws-r2-1.md:40).
suggested confidence or wording note: State that a universal spend cap was not established, not that none exists.

## 116
text: Crash resume lives in a separate preview component [131].
marker: [131]
verdict: partly supported
digest says: “Agent Executor, available in preview in May 2026, claims ... resumption” (google-r2-1.md:20); “May 2026 preview status is stale for determining its current release stage” (google-r2-1.md:21).
suggested confidence or wording note: Preserve the dated preview status and qualify current maturity and the scope of managed-runtime recovery.

## 118
text: Disabling an identity does not kill a running process [110].
marker: [110]
verdict: partly supported
digest says: “The disable control prevents authentication and token issuance, not necessarily immediate termination of an already running process” (microsoft-r2-1.md:21).
suggested confidence or wording note: “Not necessarily” does not support a universal claim that a running process is never terminated.

## 119
text: No agent identity, signing or spend cap found.
marker: none (OpenAI cons cell)
verdict: partly supported
digest says: “Searches for hosted container security and pricing did not establish ... agent identity, tamper-evident audit, signing/attestation, or an organization-wide kill switch” (openai-r2-1.md, Looked for, not found).
suggested confidence or wording note: The recorded search is hosted-container scoped and does not mention spend caps; it cannot support a conclusion covering all OpenAI offerings and spending controls.

## 120
text: Claude models only [19].
marker: [19]
verdict: not supported
digest says: “The hosting guide requires outbound HTTPS to Anthropic or supported Bedrock/Google endpoints, so self-hosting the SDK is not evidence of air-gapped inference” (biglabs-r1-1.md:40).
suggested confidence or wording note: The cited hosting bullets do not establish model exclusivity for the three grouped products; verify and scope the claim.

## 121
text: Proof that distribution beats guarantees for adoption, and a ready population that needs a safer host.
marker: none (OpenClaw family MAOS relation)
verdict: not supported
digest says: “Image pulls include multiple components and repeat pulls, not unique users; stars and contributors are not production deployments ... data do not establish security as the cause of growth” (redteam-adoption.md:9).
suggested confidence or wording note: Comparative stars and security incidents do not prove causal adoption drivers or demand for a separate safer host.

## 122
text: No tamper-evident log [124]. Kubernetes required.
marker: [124]
verdict: partly supported
digest says: “unified logs ... this does not establish tamper evidence or replay” (claw-r2-1.md:40); “container images, Helm charts and standalone binaries” (oss-r1-1.md:47).
suggested confidence or wording note: Treat tamper evidence as unestablished; Kubernetes is not required to run agentgateway standalone, even if kagent requires it.

## 123
text: No tamper-evident audit found [195]. ... without MAOS's audit, halt or agent ABI.
marker: [195][196]
verdict: partly supported
digest says: “The sources read did not establish precise OpenShell, Substrate or AIOS audit schemas or tamper-evidence ... absence here is not evidence the capabilities do not exist” (kernels-r3-1.md, Looked for, not found).
suggested confidence or wording note: Retain the search-bound audit qualification in the relation cell; the cited evidence does not establish absence of halt or ABI features either.

## 124
text: Temporal requires I/O tools to be wrapped as activities and does not support local shell tools [156].
marker: [156]
verdict: partly supported
digest says: “The integration requires I/O-performing tools to be backed by an activity or Nexus operation ... LocalShellTool and ComputerTool are unsupported” (frameworks-r2-1.md:16); “filesystem or shell backends must be wrapped as activities” for the Deep Agents integration (auditprov-r3-1.md:22).
suggested confidence or wording note: Scope the LocalShellTool restriction to the OpenAI Agents SDK integration, not all Temporal integrations; include Nexus as an alternative.

## 125
text: microVM isolation, snapshots, egress controls, per-second pricing near $0.05 to $0.13 per vCPU-hour [36][171][172][173][169][165].
marker: [172][169][165]
verdict: partly supported
digest says: “Modal's sandbox price is $0.00003942 per core-second active CPU ... fixed-billing equivalents of $0.00001389/core-second ... two billing bases must not be conflated” (sandbox-r2-1.md:34); “Daytona as OCI containers with a Kata option ... does not establish which isolation option current customers receive” (sandbox-r2-1.md:25); Cloudflare's cited bullet establishes per-instance microVMs, not this row's complete pricing and feature bundle (sandbox-r2-1.md:8).
suggested confidence or wording note: Scope prices to explicitly sourced providers and units; do not imply all five always use microVMs or share every listed capability. Modal active CPU is about $0.142 per core-hour, with vCPU equivalence requiring the separate product-page definition.

## 126
text: No project was found that enforces signatures on third-party agent components.
marker: none (WASM cons cell)
verdict: partly supported
digest says: “Searched wasmCloud 2026 architecture and releases ... enforcement of signatures on third-party components were not established”; “Searched IronClaw WASM sandbox signing; distribution and enforced signature verification for third-party tools were not established by its README” (wasm-r2-1.md, Looked for, not found).
suggested confidence or wording note: Specify the investigated projects and source limitations; the digest does not substantiate an exhaustive search across all projects.
