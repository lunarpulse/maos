# Digest: reporting a stop that needs a human or more evidence — deepen round 2

## Findings

### A2A task states and extensions

- [a2a] (LB) A2A v1.0.1's normative protobuf defines exactly nine `TaskState` enum values: `UNSPECIFIED` means unknown or indeterminate; `SUBMITTED` means submitted and acknowledged; `WORKING` means actively processed; `COMPLETED` means finished successfully, terminal; `FAILED` means finished with an error, terminal; `CANCELED` means canceled before completion, terminal; `INPUT_REQUIRED` means additional user input is required, interrupted; `REJECTED` means the agent decided it cannot or will not perform the task, terminal; and `AUTH_REQUIRED` means authentication is needed to proceed, interrupted. | source: https://a2a-protocol.org/v1.0.1/definitions/ | publisher: Linux Foundation / A2A | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [a2a] A task's status includes a state and a message; the task itself also has a separate custom metadata map, artifacts, and history. | source: https://a2a-protocol.org/v1.0.1/definitions/ | publisher: Linux Foundation / A2A | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [extensions] (LB) An agent declares `AgentExtension` entries under its Agent Card capabilities, including an identifying `uri`, optional human description, `required` flag and extension-specific `params`; `required: true` means the client must understand and comply, and the agent should reject requests that fail to activate or follow a required extension. | source: https://a2a-protocol.org/v1.0.1/topics/extensions/ | publisher: Linux Foundation / A2A | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [extensions] Extensions default inactive; an extension-unaware client can use baseline behavior for optional extensions, while HTTP clients request activation using `A2A-Extensions`, and agents may ignore unsupported requested extensions. | source: https://a2a-protocol.org/v1.0.1/topics/extensions/ | publisher: Linux Foundation / A2A | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [extensions] (LB) A2A extensions may add semantic substates through existing metadata, including `TaskStatus.message.metadata`, and the timestamp example annotates `Message` and `Artifact` metadata; extensions must not add enum values or alter core structures, despite a broader description allowing state-machine extensions. | source: https://a2a-protocol.org/v1.0.1/topics/extensions/ | publisher: Linux Foundation / A2A | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard

### ACP

- [acp] ACP announced v2 Preview on 2026-11-20, saying it is implemented and ready for broad review but is not frozen; agents can negotiate v1 and v2, and clients are encouraged to keep v2 opt-in during preview. | source: https://agentclientprotocol.com/announcements/acp-v2-preview | publisher: Agent Client Protocol / Zed Industries | pub: 2026-11-20 | accessed: 2026-12-18 | confidence: high | class: trajectory
- [acp] The v2 preview announcement says elicitation has been stabilized in both v1 and v2; that does not establish a distinct v1 needs-input stop reason. | source: https://agentclientprotocol.com/announcements/acp-v2-preview | publisher: Agent Client Protocol / Zed Industries | pub: 2026-11-20 | accessed: 2026-12-18 | confidence: high | class: features

### MCP

- [mcp] (LB) MCP `tools/call` can return `resultType: input_required` with an `inputRequests` map containing structured elicitation requests and an optional `requestState`; the client retries with `inputResponses` and a different JSON-RPC ID. | source: https://modelcontextprotocol.io/specification/2026-07-28/server/tools | publisher: Model Context Protocol | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [mcp] The MCP Tasks extension reports an `input_required` status with structured `inputRequests`, provides optional status messages, and accepts answers with `tasks/update`; completion, failure and cancellation are terminal states. | source: https://modelcontextprotocol.io/extensions/tasks/overview | publisher: Model Context Protocol | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [extensions] (LB) MCP 2026-07-28 negotiates optional extensions in capability maps keyed by prefixed extension identifiers; when only one party supports an extension, the supporting party MUST fall back to core behavior or reject with an appropriate error. | source: https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning | publisher: Model Context Protocol | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [extensions] The MCP Tasks extension is explicitly presented for human approval and review, with a pause at `input_required` and per-request client capability opt-in. | source: https://modelcontextprotocol.io/extensions/tasks/overview | publisher: Model Context Protocol | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### Abstention evidence

- [abstention] (LB) AgentAbstain evaluates 263 paired should-act/should-abstain tasks across 42 executable sandboxes and 17 models in four harnesses; its best model achieved 59.5% macro-averaged paired accuracy, which requires both sides of a pair to pass, not precision or recall. | source: https://arxiv.org/html/2607.10059 | publisher: Liu et al. / arXiv | pub: 2026-11-18 | accessed: 2026-12-18 | confidence: high | class: features
- [abstention] AgentAbstain checks critical action traces alongside an LLM judge for operational tasks, counting a verbal refusal after a critical commit as post-hoc abstention rather than successful restraint; informational tasks instead rely on the judge alone. | source: https://arxiv.org/html/2607.10059 | publisher: Liu et al. / arXiv | pub: 2026-11-18 | accessed: 2026-12-18 | confidence: high | class: features
- [abstention] The authors report 2.6% post-hoc abstention and 17.8% implicit abstention among qualifying abstain runs; these are benchmark-specific reported rates, not deployment incidence estimates. | source: https://arxiv.org/html/2607.10059 | publisher: Liu et al. / arXiv | pub: 2026-11-18 | accessed: 2026-12-18 | confidence: high | class: features

## Contradictions

- A2A's extension overview mentions adding states or transitions, but its explicit limitations prohibit adding enum values and recommend annotating existing enum values in metadata. Interpret an extension-defined state machine as an overlay rather than a new `TaskState` value unless further normative text resolves the tension.
- The MCP task documentation URL redirected to the current extension overview; its per-request capability description is not independently established as a version-pinned 2026-07-28 Tasks extension schema in this pass.

## Leads

- A2A issue proposing a human sanction gate: https://github.com/a2aproject/A2A/issues/2250 ; search result identifies it as a proposal, not an adopted extension; issue itself was not read.
- kagent documents an A2A human-in-the-loop extension: https://github.com/kagent-dev/kagent/blob/main/docs/architecture/human-in-the-loop.md ; search result only, not independently read.
- LangChain describes a named interrupt for human-in-the-loop review: https://docs.langchain.com/oss/python/concepts/human-in-the-loop ; search result only, not independently read.
- Agentic Abstention describes abstention recall at K: https://agentic-abstention.github.io/ ; search result only, not independently read.

## Looked for, not found

- Searched ACP v1 schema for the complete `StopReason` and `session/request_permission` outcome enums, but the retrieved long page was truncated before the relevant definitions; no exhaustive enum claim is made.
- Searched for agent abstention precision and recall; this pass did not read a primary source establishing both measures. AgentAbstain's paired accuracy is not substituted for precision or recall.
- Searched A2A escalation extensions and LangGraph human-in-the-loop behavior, but did not read the proposal or product documentation; the leads above are not evidence of adoption or a shipped named runtime state.
- The retrieved A2A excerpt did not show every `TaskStatus` field, so status-level metadata is not asserted; the retrieved MCP tools excerpt did not establish `structuredContent` or result `_meta` details.
- Version-pinned and undated documentation has unknown last-updated dates, so freshness relative to the three-month feature and standard bar cannot be verified; treat those claims as freshness-unverified, not verified current.

## Sources read

1. https://a2a-protocol.org/v1.0.1/definitions/ — Linux Foundation / A2A — undated.
2. https://a2a-protocol.org/v1.0.1/topics/extensions/ — Linux Foundation / A2A — undated.
3. https://agentclientprotocol.com/protocol/v1/schema — Agent Client Protocol — undated.
4. https://agentclientprotocol.com/announcements/acp-v2-preview — Agent Client Protocol / Zed Industries — 2026-11-20.
5. https://modelcontextprotocol.io/specification/2026-07-28/basic/utilities/tasks — Model Context Protocol, redirected to https://modelcontextprotocol.io/extensions/tasks/overview — undated.
6. https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning — Model Context Protocol — undated.
7. https://modelcontextprotocol.io/specification/2026-07-28/server/tools — Model Context Protocol — undated.
8. https://arxiv.org/html/2607.10059 — Liu et al. / arXiv — 2026-11-18.
