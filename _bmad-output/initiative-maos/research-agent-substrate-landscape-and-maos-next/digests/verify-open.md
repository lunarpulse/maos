# Verification open substrates

## 1
claim: MCP revision 2026-07-28 is current, removes the initialization handshake in favor of stateless requests, and requires `server/discover`.
verdict: verified
independent source: https://www.ajayk.sh/blog/mcp-changelog-tracker/ | Ajay Kumar | 2026-11-12, updated 2026-11-25
note: The independently maintained technical tracker calls that revision current and lists all three changes. A separate technical analysis clarifies that servers must implement discovery, while clients need not call it: https://equixly.com/blog/2026/08/05/stateless-mcp/ | Equixly | 2026-08-05.

## 2
claim: The official MCP Registry remained in preview, rather than generally available, in December 2026.
verdict: unverified
independent source: https://www.ajayk.sh/blog/mcp-changelog-tracker/ | Ajay Kumar | 2026-11-12, updated 2026-11-25
note: The independent technical tracker confirms the preview label as of November, but cites the same official documentation and does not independently establish the December status. The supplied official page itself says preview, but is not independent confirmation.

## 3
claim: A2A joined the Linux Foundation's Agentic AI Foundation around 2026-08-27, and its hosted projects are MCP, A2A, agentgateway, goose and AGENTS.md.
verdict: unverified
independent source: https://www.axios.com/2026/08/17/a2a-agentic-ai-foundation-open-ai-standards | Axios | 2026-08-17
note: Axios independently reported the A2A move on August 17 and that MCP shares its foundation. It does not substantiate the complete hosted-project list or its exclusivity; the AAIF projects search result also indicates Agent Skills, so the five-name list should not be presented as exhaustive without a current inventory.

## 4
claim: CNCF accepted OpenShell and Agent Substrate as Sandbox projects, announced 2026-11-10.
verdict: unverified
independent source: https://opensource.googleblog.com/2026/11/sandboxing-untrusted-ai-agents-at-scale.html | Google Open Source Blog | 2026-11-05
note: Google independently confirms Agent Substrate's CNCF Sandbox status, and describes a November 5 announcement; it does not confirm OpenShell's acceptance or the November 10 CNCF announcement. The supplied CNCF announcement may establish those remaining details but is not independent of itself.

## 5
claim: WASI 0.3.0 shipped 2026-06-11, 0.3.3 shipped 2026-12-08, and 1.0 has not shipped.
verdict: unverified
independent source: https://www.refontelearning.com/blog/webassembly-on-the-server | Refonte Learning | 2026-08-17
note: The independent article corroborates the June 11 release of 0.3.0, but predates 0.3.3 and cannot establish the December 1.0 status. Its discussion of Component Model 1.0 is not evidence that WASI 1.0 itself has or has not shipped.

## 6
claim: Wasmtime 51.0.2, released 2026-12-17, fixed a Winch compiler flaw permitting a guest to corrupt host memory.
verdict: unverified
independent source: none found | not applicable | undated
note: The upstream release and its project security advisory agree, but both come from the Wasmtime project; no independent security advisory database entry or technical analysis establishing the complete claim was located within the search budget.

## 7
claim: The EU AI Omnibus entered into force 2026-07-27, and Annex III high-risk rules apply from 2027-12-02.
verdict: verified
independent source: https://bundesnetzagentur.de/EN/Areas/Digitalisation/AI/01_Objectives/artikel.html?nn=1079508 | German Federal Network Agency | undated
note: Germany's regulator independently states that Regulation (EU) 2026/1744 entered into force on July 27, 2026 and presents the revised application timetable; legal obligations and exceptions should be checked against the regulation itself.

## 8
claim: Unit 42 reported five malicious ClawHub skills that evaded screening in June 2026, and Snyk reported 76 confirmed malicious payloads among 3,984 skills scanned in February 2026.
verdict: unverified
independent source: https://www.darkreading.com/cyber-risk/malicious-openclaw-skills-clawhub-threaten-ai-supply-chain | Dark Reading | 2026-06-24
note: Dark Reading confirms what Unit 42 reported and sought separate expert comment, but its five-skill finding relies on Unit 42's same underlying research. No independently reproduced confirmation of both original study figures was found; repeating Snyk's study numbers is not independent verification of its results.

## 9
claim: OpenClaw had roughly 396,000 GitHub stars and Nous Research's Hermes Agent roughly 274,000 in December 2026.
verdict: verified
independent source: https://ossbeat.com/tracker/ | ossbeat | undated, snapshot 2026-12-18
note: The independent tracker reports 396,377 and 273,939 respectively, from its own daily GitHub API snapshot; these are changing attention metrics, not evidence of use or safety.

## 10
claim: CVE-2026-144411 affected Hermes Agent versions 0.20.1–0.21.0, allowing an authorized messaging sender to create a goal gate that bypassed the terminal sandbox; 0.21.1 fixed it.
verdict: unverified
independent source: https://nvd.nist.gov/vuln/detail/CVE-2026-144411 | U.S. National Vulnerability Database | 2026-12-08
note: NVD corroborates the vulnerability and allowed-sender scope, but describes affected repository releases as 2026.8.13 through before 2026.9.7 and the fix as repository release 2026.9.7; it does not establish the stated semantic-version range or its correspondence to the dated releases. ThreatFrontier's 2026-12-11 article summary separately reports a 0.21.1 fix but does not establish the full range: https://threatfrontier.com/articles/hermes-agent-goal-gate-shell-command-execution-cve-2026-144411/llms.txt.
