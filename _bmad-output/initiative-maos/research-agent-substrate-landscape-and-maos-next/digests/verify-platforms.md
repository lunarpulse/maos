# Verification platforms

## 1
claim: Amazon Bedrock AgentCore Policy became generally available in March 2026 and enforces Cedar policies at AgentCore Gateway on agent-to-tool calls.
verdict: unverified
independent source: https://hidekazu-konishi.com/entry/amazon_bedrock_agentcore_policy_implementation_guide.html | Hidekazu Konishi | undated
note: Search surfaced a third-party technical guide reporting March 3 GA and Cedar, but its full text and independent basis were not checked within the call budget. AWS's own announcement is not independent corroboration.

## 2
claim: AgentCore Runtime gives each session a dedicated microVM and a maximum session lifetime of eight hours on the serverless compute type.
verdict: unverified
independent source: https://www.orchestra-labs.ai/blog/aws-bedrock-agentcore-runtime | Orchestra Labs | undated
note: Search surfaced a third-party guide reporting an eight-hour session limit, but its full text and isolation details were not independently checked. The AWS-hosted article found in the same search is not independent of the original publisher.

## 3
claim: AWS Agent Registry became generally available in August 2026 and can quarantine an agent, stopping its live Runtime sessions.
verdict: unverified
independent source: https://opencontroller.lyzr.com/blog/amazon-agent-registry-quarantine-registered-workload | Lyzr | 2026-12-08
note: Lyzr repeats that quarantine blocks new invocations and stops live sessions, but explicitly bases this on AWS release notes and does not establish the August GA date. It is therefore not independent underlying evidence; it dates the quarantine capability to December.

## 4
claim: Google's agent platform assigns each deployed agent a SPIFFE-format Agent Identity with automatically rotated short-lived X.509 certificates.
verdict: unverified
independent source: https://www.paloaltonetworks.com/blog/identity-security/idira-machine-ai-agent-identity-updates-september-october-2026/ | Palo Alto Networks / Idira | 2026-11-02
note: The partner describes exchanging a Google Agent Identity token for an Idira-issued SPIFFE JWT or X.509 identity, with Idira managing certificate renewal. That integration does not establish that Google itself automatically issues a rotated X.509 certificate to every deployed agent.

## 5
claim: Vertex AI Agent Engine has been renamed Agent Runtime within the Gemini Enterprise Agent Platform.
verdict: unverified
independent source: https://cloudrenames.com/gcp/vertex-ai-agent-engine-to-agent-runtime | Cloud Renames | undated
note: This catalog agrees on the name mapping, but cites Google's naming table and release notes as its basis; it is not independent underlying reporting.

## 6
claim: Microsoft Agent 365 costs $15 per user per month standalone and is included in Microsoft 365 E7 at $99 per user per month.
verdict: unverified
independent source: https://samexpert.com/agent-365/ | SAMexpert | 2026-03-11, updated 2026-06-12
note: This licensing specialist reports both prices and a qualifying base-license prerequisite for the standalone SKU, but attributes the prices to Microsoft's announcement and partner materials rather than independent underlying reporting.

## 7
claim: Microsoft Agent Framework reached 1.0 general availability on April 2, 2026 and is MIT licensed.
verdict: disputed
independent source: https://atlan.com/know/ai-agent/microsoft/agent-framework/ | Atlan | 2026-08-31, updated 2026-09-30
note: Atlan reports the MIT license but repeatedly gives April 3 rather than April 2 for 1.0 GA. It cites Microsoft's announcement, so the one-day discrepancy could be a reporting or time-zone issue, not independently established proof of an error.

## 8
claim: OpenAI shut down Agent Builder on November 30, 2026.
verdict: unverified
independent source: https://struan.ai/know-your-ai/reviews/openai-agent-builder | Struan | undated, updated 2026-12-03
note: Struan reports the shutdown on that date, but explicitly says its review relies on OpenAI documentation and is not a controlled test; it does not independently establish the shutdown.

## 9
claim: Claude Managed Agents is in beta using header managed-agents-2026-04-01, and Anthropic announced a fully self-hosted Managed Agents service on November 12, 2026, with customer storage of agents, sessions and history.
verdict: unverified
independent source: https://www.unite.ai/anthropic-lets-customers-self-host-claude-managed-agents/ | Unite.AI | 2026-11-12
note: The article repeats the self-hosted release date and storage architecture but relies on Anthropic's documentation, does not independently check the beta header, and identifies its author as an AI-generated research agent. It notes that inference requests still go to a selected provider.

## 10
claim: Antigravity Turbo disables command sandboxing, and business/enterprise accounts retain older permission presets that do not enable the sandbox by default.
verdict: unverified
independent source: https://orbtile.com/guides/google-antigravity-terminal-sandbox-permissions-security | Orbtile | 2026-12-16
note: Orbtile reports Turbo sandboxing off and older business/enterprise settings, but its listed sources are Google's documentation and it does not establish whether every older preset leaves the sandbox off by default. The composite claim lacks independent confirmation.
