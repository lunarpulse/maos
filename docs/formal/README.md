# Ordering model of a directed task (Epic 43, story 43.1)

`TaskOrdering.tla` is a finite TLA+ model of the order in which a directed task is committed, logged, dispatched,
delivered, terminated and recovered. TLC checks it offline. The boundary of what this proves is
[ADR-090](../adr/ADR-090-ordering-model-and-trace-check-prove-safety-in-a-finite-space.md).

| File | What it is |
|---|---|
| `TaskOrdering.tla` | the specification: one operator per action, the fourteen invariants of contract `model.invariants` by name plus `acknowledged_only_after_commit`, the contract's fifteen mutants and three added after review as switches (`Mutant`) |
| `TaskOrdering-intake.cfg`, `-recovery.cfg`, `-erase.cfg` | the three pinned bounds (see below) |
| `TaskOrdering-reach.cfg` | reachability of "delivery done, checkpoint behind"; TLC is expected to violate its one invariant |
| `mutants.tsv` | the eighteen mutants, the bound each runs under and the invariant TLC must name |
| `run.sh` | the runner: `check`, `mutants`, `reach`, `map`, `selftest`, `all`; verifies the tool digests first |
| `fetch-tools.sh`, `tools.lock` | the only network step, and the pinned digests |
| `transition-map.md` | each action, its code site, its trace event |
| `traces/good.jsonl`, `traces/reversed.jsonl` | sample inputs of `cargo xtask check-trace` |

## Tools (operator ruling OD-4 A, 2026-12-24: development and CI only, never linked into or bundled with a shipped binary)

The repository holds the digests and the fetch script. The binaries live outside it (`FORMAL_TOOLS`, default
`~/.cache/maos-formal-tools`; on the development workstation `/mnt/build/tools`).

| Tool | Version | Source | SHA-256 | Licence |
|---|---|---|---|---|
| TLC, `tla2tools.jar` | v1.7.4 (published 2024-08-05, build 2024-08-08) | `https://github.com/tlaplus/tlaplus/releases/download/v1.7.4/tla2tools.jar` | `936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88` | MIT (`License.txt` in the jar, Microsoft Research 2019) |
| Eclipse Temurin JRE, linux x64 | 25.0.5.1+2 (Java 25, long-term support) | `https://github.com/adoptium/temurin25-binaries/releases/download/jdk-25.0.5.1%2B2/OpenJDK25U-jre_x64_linux_hotspot_25.0.5.1_2.tar.gz` | `2edef9e4f81ec5ee426d023336d4cfbd7b4644e99884e7a73a6a867b70b17acf` (also `bin/java`: `351ef0d22edde660c5b278e5bb9f2a3c774b51e37e7cba68f6527e04128c1c96`) | GNU GPL v2 with the Classpath Exception (`legal/java.base/LICENSE`, `ADDITIONAL_LICENSE_INFO`, `ASSEMBLY_EXCEPTION` in the archive) |

**Why v1.7.4, not v1.8.0.** The contract and story pinned v1.8.0 with `146093074e50...`; the v1.8.0 assets were
re-uploaded on 2026-12-24T20:16Z, after that digest was recorded (the release API now reports `9b36e67c...`), and a
release whose assets are replaced is not a pin. The v1.7.4 asset was uploaded 2024-08-08T13:30:39Z and last updated one
second later; the API gives no digest for it, so the digest above is the one of the file downloaded on 2026-12-25. The model
uses no 1.8.0 feature: both configurations give identical state counts under both jars. The fetch step fails closed on any
other digest, and CI caches the tools by the digest of `tools.lock`.

**Export control.** TLC is a model checker with no cryptography of its own. The Temurin archive's `NOTICE` states that
the Java runtime may contain encryption software subject to import, possession, use and re-export restrictions and
tells the user to check them. The tools run on the development workstation and the CI runner only; nothing in the
release subject inventory includes them. A recorded legal review of that statement was not made in this story.

Run offline: `docs/formal/fetch-tools.sh` once (network), then `docs/formal/run.sh all` (no network; CI wraps it in
`unshare -n`). TLC runs under `nice -n 19` with at most 8 workers.

## Bounds

The contract's single product of bounds (two callers, two keys, two tasks, two attempts, two crashes, one rotation, plus
log restore, erasure, checkpoint and now requests and per-Spirit runners) does not fit TLC: an earlier version had 233
million distinct states and a growing frontier after 27 minutes, and a version with three requests in the intake
bounds needed 17 minutes with 4 workers. The model is therefore checked as three configurations, each under a minute with 4
workers; ADR-090 says what the split leaves unproven.

| Configuration | Scopes (Spirit x key) | Tasks | Requests | Attempts | Crashes | Rotations | Log restores | Erasures | Checkpoints | States generated | Distinct | Depth | Seconds (4 workers) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `intake` | 2 x 1 (2) | 2 | 2 | 1 | 2 | 1 | 0 | 0 | 0 | 8,645,983 | 2,804,136 | 36 | 25 |
| `recovery` | 2 x 2 (4) | 1 | 2 | 2 | 2 | 1 | 1 | 0 | 1 | 5,744,200 | 1,941,204 | 34 | 15 |
| `erase` | 2 x 1 (2) | 2 | 2 | 1 | 1 | 0 | 0 | 1 | 0 | 1,327,177 | 469,449 | 35 | 4 |

A scope's first component is the target Spirit; a runner is registered per Spirit and chosen per boot. Requests are a bag
of in-flight counters, so two requests for one key can be in flight together; an acknowledgement is its own action after the
commit. Time is not modelled: the replay window never elapses.
