---
story_id: '23.0'
story_key: 23-0-online-adapters-skeleton-and-outbound-policy
created: 2026-11-24
context_commit: 576bce70
baseline_commit: "main after the 22-7..22-9 merge and the WP-23 PR (SHA not known at creation; preflight §7.1 step 0)"
security_sensitive: true
kernel_grant: "Not needed: kernel-Δ forecast 0 tokei. Method: I read the files this story touches, no prototype. None is under crates/maos-kernel-core/src, the set check-kernel-baseline pins (xtask/src/check_kernel_baseline.rs:409 walks it; at 576bce70 `check-kernel-baseline --json` passed with 89 entries and 28,324 lines, actual = pinned). I read crates/maos-kernel-core/src/io/mod.rs (IoSubsystemAdapter :65-75, http_get :104, http_post_exchange :134, 3xx-as-data :160-167) to confirm the port is used as is (D-23-1-04 A). The new `url` dependency goes into crates/maos-domain/Cargo.toml, which is not a kernel file. url 2.5.9 is already in the kernel closure through ureq 2.12.1 (Cargo.lock:5818-5831). Envelope: kernel-core is 22,143 at 576bce70 (+11 pending from 22-9 → 22,154). Under the 2026-11-24 ruling the alarm is 23,000 and the row is 24,000 (ADR-069 amendment, carried by the WP-23 PR; not on 576bce70). A forecast of 0 crosses neither, so no D-row is owed."
kloc_grant: "Forecast in tokei, estimated by reading the files; no prototype. Measured at 576bce70 with the prebuilt `xtask kloc-check --json` (passed, alarm true, aggregate 215,951; the aggregate includes the uncommitted WP-23 xtask edits in /home/lunarpulse/dev_ws-wp23). maos-domain 10,890, +170…+260 (new src/outbound.rs: classify_ip +35…+45, policy and refusal types +45…+65, vet_url / vet_host_port +45…+70, PolicedIo +40…+60, ResolveHost +5). maos-egress 1,776, −28…−30 under D-23-0-03 A (public_ip :1087-1117 moves; 0 under B). maos-bin 44,851, 0 (Cargo.toml and tests/ only; tokei counts Rust outside tests/, xtask/src/kloc_check.rs:287-310). maos-kernel-core 22,143, 0. Aggregate +140…+260. Decision 11 (2026-11-24) removes the non-kernel ceilings in the WP-23 PR, so these forecasts have no ceiling to breach and D-23-0-01 needs no raise."
review: "bmad-code-review under docs/testing/proof-contract.md. The author and the reviewer come from different model families. The module is an SSRF control for server-supplied URLs (D-23-1-04 A); under D-23-0-03 A it also replaces Worker egress's upstream classifier (ADR-061), so a security-focused review applies. Created by anthropic/claude-opus-5-5."
---

# Story 23.0: Online-adapters skeleton and outbound policy

Status: ready-for-dev

<!-- Created 2026-11-24 by bmad-create-story under the lighter measured creation contract. Code cites were measured in /home/lunarpulse/dev_ws-wp23 at main 576bce70 (PR #54). That tree's only uncommitted edits are WP-23 changes to xtask/src/kloc_check.rs and its tests; this story cites neither file. Gates were run with the prebuilt /mnt/build/cargo-maos/debug/xtask (kloc-check, check-kernel-baseline, check-composition-root-completeness, check-env-contract; all passed). No cargo was run. Inputs: epic-23-preflight-2026-11-24.md §7.1 Wave 0 (:377), D-23-6-01 (:244), D-23-6-02 (:245), D-23-0-01 (:302), D-23-0-02 (:303), D-23-1-04 (:107), §5.1 check list (:315-326), §5.3 (:343), §7.3 (:389), §7.4 (:393); epic-22-landing-record-2026-11-24.md §2 (:25-30) and §3 (:36-40); epics/epic-23-standards-interop-w8.md. Operator rulings of 2026-11-24: every preflight D-row is confirmed as recommended, decision 11 is confirmed (non-kernel ceilings removed), and the kernel envelope is raised to alarm 23,000 and row 24,000. -->

**Creation rationale.** Preflight §7.1 puts Wave 0 before every other Epic 23 story: one small PR that adds the `online-adapters` feature skeleton, the shared outbound-endpoint policy module with its plants, and the ADR/RELEASE-HOLDS amendment headings, proven once with checks 1–3. The epic file has no story for this, so this story adds key `23-0` (see the OLD → NEW table). Size **S**. It closes no FR. It is the precondition that D-23-6-02 A ("decided before any other Epic 23 story writes code") and D-23-0-02 A ("landed by the first story that needs it") place in front of Waves A–D.

> **The capability:** *the build has one switch for everything that dials out, and every Epic 23 adapter shares one rule for where it may dial. The default build carries `online-adapters`. `network` + `wasm-host` without it still builds and is built in CI, which proves the online adapters can be removed. A URL that a server hands MAOS is refused if it is plain `http`, loopback, link-local, private or reserved, or if it answers with a redirect. Each refusal is typed by its class, and each class has a plant that fails when its check is removed.*

## Story

As **the integration owner of Epic 23**,
I want **the `online-adapters` feature and one outbound-endpoint policy to exist, tested and built in every feature combination CI uses, before any adapter is written**,
so that **23-1…23-8 put their code behind one feature from their first commit and share one SSRF rule, and the PR #54 round-1 failure (code that is not behind the feature that owns it) cannot recur in this epic.**

**Contract:** preflight §7.1 Wave 0 (`:377`) under the ruled D-23-6-02 A, D-23-6-01 A (iii), D-23-0-02 A, D-23-1-04 A and D-23-0-01 (decision 11). Create-story may tighten the ACs. It may not add an AC without a cite. AC1 is the command set. AC2–AC6 each make one ruled clause observable. AC7–AC8 cover the hosted legs and the records.

## Inventory at HEAD (`576bce70`)

- **Feature table.** `crates/maos-bin/Cargo.toml`: `default = ["network", "wasm-host"]` (`:15`); `network = [ … ]` (`:16-33`, which includes `dep:maos-sso` `:29` and `dep:maos-siem` `:30`); `air-gap = []` (`:34`); `wasm-host` (`:35`); `spirit_test`, `fixture_replay`, `crypto-recording`, `kms-fault-inject`, `sso-fault-inject` each enable `network` (`:36-43`). `maos-secrets` is not optional (`:65`). No `online-adapters` feature exists. `toml = "0.8"` is a normal dependency of maos-bin (`:106`).
- **Build shape in code.** `verbs::CURRENT_BUILD` keys on `cfg!(feature = "network")` (`crates/maos-bin/src/verbs.rs:46-50`). The `#[cfg(not(feature = "network"))] fn main()` (`crates/maos-bin/src/main.rs:1432-1470`) offers six verbs, and its `run` refuses with `BuildShapeUnsupported`, exit 2 (`:1532-1540`). D-20-2-01 A: the deployment is the default build in a network namespace, and `--no-default-features --features air-gap` is a compile-shape control only (`docs/runbooks/ag-1-air-gap-deployment.md:3-11`).
- **Other readers of the feature table.** `xtask/src/check_export_control.rs:262` (`MAOS_BIN_MANIFEST`) requires that `default` contains `wasm-host` and that `wasm-host` forwards `dep:maos-wasm-host` (`check_wasm_default_contract` `:354`, checks `:360`, `:365`). Adding `online-adapters` to `default` keeps both true. No other test or gate parses the `default` list (`rg 'default = \[' crates xtask tests scripts .github`: only the export-control vectors `:654`, `:707`, `:716` and an unrelated xtask fixture).
- **Feature combinations CI builds for maos-bin** (`rg 'p maos-bin' .github/workflows`):
  - default: almost every job, including `macos-check` (`discipline.yml:5250`, `cargo check --workspace --all-targets --target aarch64-apple-darwin` `:5281`) and the release builds;
  - `--no-default-features`: `check-composition-root-completeness` (`discipline.yml:667-691`, test `verb_table_15_3` `:691`);
  - `--no-default-features --features network`: `example-spirit-ts-tests` (`:943`; `:1046`, `:1070`);
  - `--no-default-features --features air-gap`: `check-air-gap`, advisory (`:4985-5005`; built by `xtask/src/check_air_gap.rs:54-67`);
  - default plus extras: `--features network,wasm-host` (`:1756`), `--features network` (`:1762`), `fixture_replay` (`:387`), `crypto-recording` (`:681`).
  
  No leg builds `network` + `wasm-host` without the defaults. That profile is "without `online-adapters`" (preflight `:317`).
- **Composition-root gate.** `xtask check-composition-root-completeness` is regex-based. It matches `api.rs` re-exported `*Adapter` names against constructions in `main.rs` (`xtask/src/check_composition_root_completeness.rs:1-14`, `:59-80`). At 576bce70 it passes with 11 adapters and 20 constructions. It builds nothing, so the feature-combination class is caught by the job's cargo steps (`discipline.yml:678-691`), not by the gate. PR #54 round 1 red in that job (`epic-22-landing-record-2026-11-24.md:27`).
- **The IO port that consumers will use.** `IoSubsystemPort` (`crates/maos-domain/src/ports/io_subsystem.rs:15-56`): `http_get`, `http_post`, and `http_post_exchange` (status, body and one named header). `IoError` is a closed enum `InvalidUrl | Transport | Decode` (`:64-76`). The kernel adapter builds one `ureq` agent with `.redirects(0)` (`crates/maos-kernel-core/src/io/mod.rs:65-75`). `http_get` turns a non-2xx into `Transport("… status N")` (`:104-118`). `http_post_exchange` returns a 3xx as status-only data (`:134-186`, 3xx `:160-167`). ureq resolves the host itself, and the port offers no resolver hook. Under D-23-1-04 A ("the IO port stays as is; no kernel change") a policy can therefore only check a hostname by resolving it *before* the call, and the adapter resolves it again when it connects.
- **Existing outbound classifiers.**
  - **(a) Worker egress** (`crates/maos-egress/src/proxy.rs`): the private `public_ip` (`:1087-1117`) admits only public unicast. It refuses private, loopback, link-local, multicast, broadcast, unspecified, 0/8, 240/4, CGNAT 100.64/10, 192.0.0/24, 192.0.2/24, 198.18/15, 198.51.100/24 and 203.0.113/24. For IPv6 it admits only 2000::/3, minus 2001:0000–01ff, 2001:db8::/32 and 2002::/16; v4-mapped addresses are unwrapped. It is called by `vetted_addresses` (`:1040-1069`; literal-IPv4 check `:1050`, every-answer check `:1065`), which allows `http` only to a literal loopback (`:1044-1049`). `resolve_bounded` runs on a helper thread with a 10 s deadline (`:1071-1085`). The caller's refusal code is `unsafe-upstream-resolution` (`:792-800`). No test pins its classes: `crates/maos-egress/tests/*` route only through `127.0.0.1`. maos-egress depends on maos-domain under its default `daemon` feature (`crates/maos-egress/Cargo.toml:11-12`, `:15`). maos-egress is in `FORBIDDEN_CRATES` for the kernel and domain closure (`xtask/src/check_dependency_closure.rs:62`, checked crates `:70`), so maos-domain can never depend on it.
  - **(b) Registry endpoint**: `canonical_uri` (`crates/maos-registry/src/security.rs:77`) and `literal_loopback` (`:95-101`) apply to an operator-pinned endpoint. They are not server-supplied URLs and stay as they are.
  - **(c) Loopback-only binds**: `maos-control/src/lib.rs:820`, `maos-cli/src/door_client.rs:243`, `maos-domain/src/operator_door.rs:357`, `maos-bin/src/host_config.rs:381`, `maos-egress/src/forwarder.rs:26`. These guard inbound listeners or the door, not outbound URLs, and are out of scope.
- **Consumers named by D-23-0-02 A and their dependencies.** maos-mcp (`maos-domain`, serde, thiserror), maos-sso (`maos-domain`, base64, jsonwebtoken, serde, thiserror), maos-siem (`maos-audit`, `maos-domain`), maos-secrets (`maos-domain`, getrandom, ring, sha2), maos-telemetry (`maos-domain`, opentelemetry…). **Every one depends on maos-domain non-optionally, and none has a URL parser.** maos-domain has no `url` dependency (`crates/maos-domain/Cargo.toml` `[dependencies]`). `url = "2.5"` is the workspace convention (`crates/maos-registry/Cargo.toml:28`). It resolves to the url 2.5.9 that ureq 2.12.1 already uses (`Cargo.lock:5818-5837`), so the policy and the IO adapter parse a URL with the same parser.
- **Domain rules that bind a new module.** `check-pub-field-constructors` scans `crates/maos-domain/src` (`xtask/src/check_pub_field_constructors.rs:158`): use private fields and constructors. `check-dependency-closure` forbids only the listed stacks (`:41-67`), and `url` is not among them. ADR-051 Consequences: "OIDC/KMS/SIEM dependencies stay out of `maos-kernel-core` and `maos-domain`" (`docs/adr/ADR-051-enterprise-identity-at-rest-siem.md:65`). A URL parser that is already in the kernel closure is not an OIDC/KMS/SIEM dependency, but the amendment says so explicitly.
- **Size and dependency gates.** The release limit is `tests/integration/release-size-limit` = 39,069,022 B. It is read by the hosted `onb-nfr2-timing` (`discipline.yml:1182-1194`, `tests/integration/onb_nfr2_timing.sh:180`) and by prepush `binary-size` (`xtask/src/prepush.rs:20`, `:634-660`; it triggers on any Cargo.toml/Cargo.lock change). `cargo-deny` job: `discipline.yml:69-94`, `CARGO_DENY_VERSION` 0.19.4 (`:32`). The same version is installed here (`cargo-deny 0.19.4`).
- **Records.** `RELEASE-HOLDS.md` sections: "Claim boundaries — Epic 22 release (bounded audit store)" `:147-161`, then "GA-tag procedure" `:163`. ADR-051 ends with "## Ratification" (`:71`). ADR-061's last section is "## Amendment — Story 17-1" (`:130`). The ADR index row for ADR-051 is `docs/adr/index.md:40`. Next free ADR number on main: ADR-073 (`ls docs/adr`), which epic `:118` reserves for 23-5's listener ADR; this story takes no number.
- **Env contract.** `check-env-contract --json`: passed, 159 registered names (not 156). This story adds no `MAOS_*` name.

## Current-tree corrections: read before implementing (OLD → NEW)

The epic and the preflight are not edited by this run. Main applies these rows.

| Source | OLD | NEW (code at `576bce70`) |
|---|---|---|
| Epic stories table `epic-23-standards-interop-w8.md:31-40` | no Wave 0 story | add `23-0-online-adapters-skeleton-and-outbound-policy` · Wave 0: `online-adapters` umbrella (D-23-6-02 A) and shared outbound policy (D-23-0-02 A) · S. The tracker gets `23-0-…: ready-for-dev` above `23-1` (`sprint-status.yaml:440`) |
| Epic Dependencies `:116` | "`23-6` decides which parts of `23-2`, `23-3` and `23-4` stay compiled out of air-gap builds" | Topology ruled by D-23-6-02 A and landed by `23-0`: every online adapter (OIDC discovery 23-2, MCP OAuth 23-1, TLS SIEM sink 23-4, OTLP 23-3, A2A HTTP listener 23-5) sits behind `online-adapters` from its first commit. `23-6` proves removability and runs the netns witness (D-23-6-01 A) |
| Epic `:118` | ADR-051 amendment: `23-2`, `23-4`, `23-6`, `23-8` | `23-0` first (umbrella and outbound policy), then `23-2`, `23-4`, `23-6`, `23-8`, each in its own dated section in landing order (preflight §7.3) |
| Epic 23-6 HEAD bullet `:94` | `crates/maos-bin/Cargo.toml:16-31` | `:16-33` (`network` list; `]` at `:33`); `default` `:15`; `air-gap` `:34` |
| Preflight D-23-6-02 A `:245` | "one umbrella, `online-adapters`, in `default` through `network`" | Read as `online-adapters = ["network"]` and `default = ["network", "online-adapters", "wasm-host"]`. **`network` must not enable `online-adapters`**: otherwise the D-23-6-01 A (iii) profile "`network` without `online-adapters`" cannot be built. The preflight's own check `:317` names that profile `--no-default-features --features network,wasm-host` |
| Preflight check 1 `:317` | `cargo check --locked -p maos-bin` ; `… --features network` ; `… --features wasm-host` ; `… --no-default-features` | With the defaults on, the first three are the same build. The distinct shapes CI uses are default; `--no-default-features --features network` (`discipline.yml:1046`); `--no-default-features` (`:691`); `--no-default-features --features air-gap` (`check_air_gap.rs:54-67`); and the new `--no-default-features --features network,wasm-host`. No leg builds `wasm-host` without `network` |
| Preflight §2.1 `:37`, §4 `:302`, §7.4 `:393` | maos-bin ceiling 45,500, headroom 649; "A now, C when ruled"; "`maos-bin` passes its ceiling → stop" | Decision 11 (2026-11-24) removes the non-kernel ceilings in the WP-23 PR (`xtask bless`, printed size table). No ceiling to raise; D-23-0-01 resolves as C. The forecast stays in `kloc_grant` |
| Preflight §2.1 `:37`, `:58` | kernel alarm 22,000, row 23,000 (ADR-069) | alarm 23,000, row 24,000 (operator ruling 2026-11-24; ADR-069 amendment in the WP-23 PR) |
| Preflight §4 D-23-0-02 `:303` | "landed by the first story that needs it … `23-2` lands it first" | §7.1 Wave 0 (`:377`) supersedes: `23-0` lands it, and 23-2 is its first consumer |
| Preflight §7.3 `:389` | `xtask/kloc.toml` is a hot file | No non-kernel rows after decision 11; only the kernel row stays (WP-23 PR) |
| Preflight §2.1 `:405`, §5.1 `:319` | 156 env-contract entries | 159 (`check-env-contract --json` at 576bce70) |
| Preflight §3.6 `:233` | `main.rs:1533-1540` | `air_gap_run` `:1532-1540` (refusal text `:1534-1537`); air-gap `main()` `:1432-1470` |

## Kernel and kloc pricing: forecast at creation

**Kernel: 0.** The method and files are in `kernel_grant`. No kernel-core file is touched, and the IO port is used as is. Landing still runs `check-kernel-baseline --json` and `kloc-check --json`. If either moves (it should not), the same commit runs `scripts/repin.py` and writes the HISTORY row. **kloc:** see `kloc_grant`. maos-domain +170…+260, maos-egress −28…−30 (D-23-0-03 A), maos-bin 0. There are no non-kernel ceilings (decision 11). `[INFERENCE]` estimates.

## Decisions

**Ruled 2026-11-24 (operator: every preflight D-row confirmed as recommended).**

| ID | Ruling | What it means for 23-0 |
|---|---|---|
| D-23-6-02 | **A**: one umbrella `online-adapters`, in `default`; each adapter's code behind it from its first commit | AC2: the feature, its place in `default`, and that `network` does not enable it. It gates no code in 23-0 (no adapter exists yet). The rule binds 23-1…23-5 |
| D-23-6-01 | **A**: the default build in a netns is the deployment; (iii) a CI-built profile `network` without `online-adapters`; (iv) `--no-default-features` stays the compile-shape control | AC6: the profile is built and tested in CI from 23-0 on. The netns witness and the runbook corrections stay with 23-6 |
| D-23-0-02 | **A**: one shared outbound-endpoint module reused by 23-1, 23-2, 23-3, 23-4, 23-8, with a plant per class (loopback, link-local, private, redirect, http) | AC3–AC5. Home `maos_domain::outbound`: every named consumer already depends on maos-domain and on nothing else in common (Inventory); maos-bin cannot be the home because the URLs arrive inside the library crates |
| D-23-1-04 | **A**: https only; refuse loopback, link-local and private unless `allow_private`; no redirects; issuer pinned by config (pinning is per consumer); the IO port stays as is, no kernel change | The policy classes and knobs (AC3). A hostname is vetted by resolving it through an injected `ResolveHost` and requiring every answer to pass (AC4). The refusal must cover hostnames, and the port has no resolver hook, so the rebinding window between that lookup and ureq's own lookup becomes a claim boundary (23-0.a) |
| D-23-1-04 reading | `allow_private` admits loopback and private (RFC 1918, fc00::/7). **Link-local (169.254/16, fe80::/10) and reserved blocks are never admitted** | The ruling's rationale is "enterprise MCP servers are usually on private addresses". Link-local holds the cloud metadata address (169.254.169.254) and is never a server address. Loopback `http` is a separate knob, `allow_loopback_http` (D-23-3-05 A, D-23-8-01 A) |
| D-23-0-01 | **A now, C when ruled**; decision 11 is now ruled | No ceiling to raise (OLD → NEW). The forecast is recorded only |

**Opened by this story, forced by the code. CONFIRMED by the operator 2026-11-25 (as recommended: D-23-0-03 A).**

| ID | Question | Options | Recommendation and evidence | Status |
|---|---|---|---|---|
| **D-23-0-03** | Worker egress already has an outbound IP classifier, `public_ip` (`crates/maos-egress/src/proxy.rs:1087-1117`, private, used at `:1050`, `:1065`). The preflight did not see it. D-23-0-02 A creates a second one unless egress moves to the shared one | **A** *One classifier.* `maos_domain::outbound::classify_ip` is egress's function with its true-set kept bit for bit as `IpClass::Public`; the rest is partitioned into `Loopback`, `LinkLocal`, `Private` and `Reserved`. `public_ip` is deleted, and egress calls `classify_ip(ip) == IpClass::Public` at the same two sites. `resolve_bounded`, the loopback-`http` rule and the refusal code `unsafe-upstream-resolution` stay in egress. ADR-061 gets an amendment · **B** *Leave egress alone.* The domain module has its own classifier, and a `deferred-work.md` row names the duplication with an owner the operator picks · **C** *B plus an equivalence test.* Egress exposes `public_ip` (`pub(crate)` → `pub`), and a maos-egress test pins agreement with `classify_ip` over the AC3 vector table | **A.** D-23-0-02 A's own reason ("inlined copies … would drift") applies to a sixth copy. Egress has **no** test that pins its classes (Inventory), and A gives it the AC3 plants for free. Egress behaviour does not change: same predicate, same call sites, same codes. maos-egress already depends on maos-domain (`Cargo.toml:12,15`), and the reverse is forbidden (`check_dependency_closure.rs:62`), so domain is the only shared home. Cost: a security-sensitive crate (ADR-061) changes in a skeleton PR; maos-egress −28…−30 tokei. B keeps two policies that can drift. C still has two definitions and widens egress's API | **CONFIRMED A** (operator 2026-11-25, as recommended) |

## Acceptance Criteria

1. **AC1 (command set; preflight §5.1 checks 1–3, Wave 0 `:377`).** On the branch, with `unset CI GITHUB_ACTIONS MAOS_17_2_CGROUP_MODE; export CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-23-0 MAOS_FIXTURE_DIR=$CARGO_TARGET_DIR/maos-fixtures`:
   - **(a) four feature builds**, each `cargo check --locked -p maos-bin --lib --bins --tests`:
     - default;
     - `--no-default-features --features network,wasm-host` (= without `online-adapters`);
     - `--no-default-features --features network`;
     - `--no-default-features`;
     
     plus the advisory shape `--no-default-features --features air-gap`. All succeed. Each is first run on the branch base before any edit, and the result is recorded: a shape that is already red at the base is recorded and compared, not fixed here.
   - **(b)** `cargo test --locked -p maos-domain --test outbound_policy_23_0` passes. Under D-23-0-03 A, `cargo test --locked -p maos-egress` passes too.
   - **(c)** `cargo test --locked -p maos-bin --test online_adapters_23_0` passes in the default build and under `--no-default-features --features network,wasm-host`.
   - **(d)** The CCRC job's existing commands pass unchanged: `cargo test -p maos-bin --test verb_table_15_3` in both builds.
   - **(e)** The prebuilt-or-built `xtask` gates `check-composition-root-completeness --json`, `check-env-contract --json` (still 159), `check-dependency-closure --json`, `check-export-control --json`, `check-kernel-baseline --json` and `kloc-check --json` pass.
   
   **Proven red:** each AC below names its plant. Each plant is run once and recorded under `23-0-online-adapters-skeleton-and-outbound-policy-evidence/proven-red/<AC>/`.
2. **AC2 (feature topology; D-23-6-02 A, D-23-6-01 A iii).** `crates/maos-bin/Cargo.toml` has `online-adapters = ["network"]`, and `default` is `["network", "online-adapters", "wasm-host"]`. Test `crates/maos-bin/tests/online_adapters_23_0.rs` parses the manifest with `toml`:
   - `the_umbrella_is_in_default_and_enables_network`;
   - `no_feature_but_default_reaches_the_umbrella`: walk the feature graph; the only feature that transitively enables `online-adapters` is `default`. In particular `network`, `spirit_test`, `fixture_replay`, `crypto-recording`, `kms-fault-inject` and `sso-fault-inject` do not;
   - `the_compiled_shape_matches_the_features`: `cfg!(feature = "online-adapters")` implies `cfg!(feature = "network")`. In the network,wasm-host-only run it asserts `!cfg!(feature = "online-adapters")`, keyed on an env-free `cfg!`, not on an environment variable.
   
   The feature gates no code in 23-0 and adds no dependency. **Proven red:** adding `"online-adapters"` to `network` fails the second test; removing it from `default` fails the first.
3. **AC3 (classes and literals; D-23-0-02 A, D-23-1-04 A).** `maos_domain::outbound` provides:
   - `IpClass { Public, Loopback, LinkLocal, Private, Reserved }` with `classify_ip(IpAddr)`;
   - `OutboundPolicy` (private fields; `strict()`, `.allow_private()`, `.allow_loopback_http()`);
   - `OutboundRefusal`, whose `code()` returns the stable strings `outbound_http_refused`, `outbound_loopback_refused`, `outbound_link_local_refused`, `outbound_private_refused`, `outbound_reserved_refused`, `outbound_redirect_refused`, `outbound_unresolved`, `outbound_url_invalid`;
   - `vet_url(&str, &dyn ResolveHost) -> Result<VettedUrl, OutboundRefusal>`, which parses with `url` 2.5;
   - `vet_host_port(host, port, &dyn ResolveHost)` for non-HTTP TLS sinks (23-4; D-23-4-02 A applies the policy to the host class only).
   
   Tests in `crates/maos-domain/tests/outbound_policy_23_0.rs`, one per class, each with IPv4, IPv6 and v4-mapped literals:
   - `an_http_url_to_a_public_host_is_refused` (`http://1.1.1.1/`);
   - `a_loopback_host_is_refused_unless_allowed`: `https://127.0.0.1/`, `https://[::1]/`, `https://[::ffff:127.0.0.1]/`, and the WHATWG forms `https://2130706433/` and `https://0x7f.1/`, which `url` normalises to 127.0.0.1. `allow_loopback_http` admits `http://127.0.0.1:port/`;
   - `a_link_local_host_is_refused_even_with_private_allowed` (`169.254.169.254`, `[fe80::1]`);
   - `a_private_host_is_refused_unless_private_is_allowed` (10/8, 172.16/12, 192.168/16, `[fd00::1]`);
   - `a_reserved_host_is_always_refused`: the egress special-use list from the Inventory, plus 0.0.0.0 and `[::]`;
   - `a_public_https_url_is_vetted` (positive control: `1.1.1.1`, `[2606:4700::1111]`);
   - `a_refusal_names_its_class_and_never_the_url`: no part of the input URL appears in `code()`, `Display` or `Debug`.
   
   Under D-23-0-03 A, `classify_ip(ip) == Public` equals egress's former `public_ip` on the whole vector table. **Proven red:** for each of http, loopback, link-local and private, deleting that one check fails its test and no other.
4. **AC4 (names; D-23-1-04 A).** A host name is resolved through the injected `ResolveHost`. Every answer must pass, mixed answers fail closed, and an empty answer or a resolver error is `outbound_unresolved`. Tests use a fake resolver only, with no DNS, no network and no clock:
   - `a_name_whose_answers_include_a_private_address_is_refused`;
   - `localhost_resolving_to_loopback_is_refused`;
   - `an_unresolvable_name_is_refused`.
   
   **Proven red:** checking only the first answer fails the first test.
5. **AC5 (redirect; D-23-0-02 A class "redirect").** `PolicedIo<P: IoSubsystemPort, R: ResolveHost>` implements `IoSubsystemPort`:
   - it vets every URL before it delegates;
   - a refused URL never reaches the inner port;
   - a 3xx from `http_post_exchange` becomes `Err(IoError::Transport("outbound_redirect_refused"))`, with no `Location` and no body;
   - a URL refusal is `Err(IoError::InvalidUrl(<code>))`. `IoError` gains no variant, so the kernel adapter and kernel-pinned signatures are untouched.
   
   Tests:
   - `a_redirect_answer_is_refused_and_not_followed` (an inner fake port returns 302 with a `Location`; the inner port sees exactly one call);
   - `a_refused_url_never_reaches_the_inner_port`.
   
   **Proven red:** passing a 3xx exchange through fails the first test.
6. **AC6 (CI profile; D-23-6-01 A iii; PR #54 lesson 1).** The existing `check-composition-root-completeness` job (`discipline.yml:667-691`) gains one step, the same shape as the 21-1 AC4 both-builds step (`:687-691`): `cargo check --locked -p maos-bin --lib --bins --tests --no-default-features --features network,wasm-host` and `cargo test --locked -p maos-bin --no-default-features --features network,wasm-host --test online_adapters_23_0`, plus the default run of `online_adapters_23_0`. There is no new job and no new xtask gate (lane rule 2, epic `:21`), and `aggregate.needs` does not change.
7. **AC7 (hosted legs, pre-verified; PR #54 lessons 1–5).** The PR records each hosted leg it touches, the local pre-verification with its output, and the first hosted run id (Dev Notes, hosted-legs table). Specifically:
   - the release binary is built (`cargo build --locked --release -p maos-bin --bin maos`), stripped, and its size is recorded against 39,069,022 B, with the delta from the base;
   - `cargo deny check` (0.19.4) passes, and `Cargo.lock` gains only the edge maos-domain → url;
   - prepush is run, and its `binary-size` and `cargo-deny` records are attached;
   - one full run of the touched tests with a random 0600 hex `MAOS_AUDIT_KEY` file set shows no behaviour change (lesson 3).
   
   The story budgets **one** hosted round (preflight §5.3 `:343`).
8. **AC8 (records; Wave 0 "amendment headings").** Every new heading carries 23-0's own content; none is an empty placeholder.
   - (a) `RELEASE-HOLDS.md` gains the section "## Claim boundaries — Epic 23 release (standards interop)" after the Epic 22 section (`:147-161`) and before "GA-tag procedure" (`:163`). Its source note says later Epic 23 stories add rows in landing order through the integration owner. It holds rows 23-0.a (DNS rebinding window), 23-0.b (scope: the shared policy governs Epic 23 online adapters, and Worker egress under D-23-0-03 A, but not provider endpoints, the registry endpoint or operator-configured MCP URIs) and 23-0.c (`online-adapters` is a compile-time switch; the air-gap boundary is still the network namespace, D-20-2-01 A; it is not claimed that the default build makes no outbound connection).
   - (b) ADR-051 gains "## Amendment — Story 23-0" after `## Ratification` (`:71`): the umbrella rule, the policy module and its classes and knobs, the consumer list, and a sentence that `url` in maos-domain is not an OIDC/KMS/SIEM dependency (`:65`).
   - (c) Under D-23-0-03 A, ADR-061 gains "## Amendment — Story 23-0" after `:130`.
   - (d) The ADR index rows for ADR-051 (`index.md:40`) and ADR-061 note the amendment.
   - (e) No new ADR number is taken.

## Tasks / Subtasks

- [ ] T0 Rulings recorded (table above); D-23-0-03 answered by the operator. Base: main after the 22-7..22-9 merge and the WP-23 PR (preflight §7.1 step 0). Run AC1(a) on the base and record each shape's result before editing.
- [ ] T1 `crates/maos-domain`: `url = "2.5"` in `Cargo.toml`; new `src/outbound.rs`; `pub mod outbound;` in `src/lib.rs` (`:14-46`). Pure code and std only: the module performs no DNS itself (`ResolveHost` is injected), and it reads no environment and no clock. Private fields with constructors (`check-pub-field-constructors`). Tests go in the external `tests/outbound_policy_23_0.rs`, never inline: inline tests count in kloc.
- [ ] T2 Under D-23-0-03 A, `crates/maos-egress/src/proxy.rs`: delete `public_ip` (`:1087-1117`) and call `maos_domain::outbound::classify_ip(..) == IpClass::Public` at `:1050` and `:1065`. Nothing else in egress changes.
- [ ] T3 `crates/maos-bin/Cargo.toml`: `online-adapters = ["network"]`, with a one-line comment citing D-23-6-02 A and D-23-6-01 A (iii); add `online-adapters` to `default` (`:15`). New test `crates/maos-bin/tests/online_adapters_23_0.rs` (AC2). No `src/` file is added, so `cohort_daemon_smoke_13_5c.rs` keeps its count.
- [ ] T4 `.github/workflows/discipline.yml`: the AC6 step in the `check-composition-root-completeness` job.
- [ ] T5 Records: AC8 (a)–(e).
- [ ] T6 Landing:
  - `cargo fmt --all`; the AC1 command set; `cargo clippy --locked -p maos-domain -p maos-egress -p maos-bin --all-targets` in the default and network,wasm-host shapes;
  - `check-kernel-baseline --json` and `kloc-check --json`: expected kernel 0. If anything moves, run `scripts/repin.py` and write the HISTORY row in the same commit;
  - AC7: size, deny, prepush, audit-key run;
  - proven reds AC2–AC5, one run each, recorded;
  - first hosted run id in the record.
  
  Hand the tracker row and the OLD → NEW rows to Main.

## Dev Notes

- **Preserve.**
  - The adapter's `.redirects(0)` and its 3xx handling (`io/mod.rs:65-75`, `:160-167`). `PolicedIo` adds a refusal in front of it and never replaces it.
  - Egress's literal-loopback `http` path, its 10 s bounded resolver and its refusal code (`proxy.rs:1044-1049`, `:1071-1085`, `:792-800`).
  - `check-export-control`'s default-closure contract (`check_export_control.rs:354-366`).
  - The `--no-default-features` shape's six verbs and its `BuildShapeUnsupported` run (`main.rs:1432-1470`, `:1532-1540`).
  - `air-gap = []` (`Cargo.toml:34`) is unchanged; it is the compile-shape control's feature, not the umbrella's opposite.
- **What sits behind `online-adapters` later.** 23-1 (MCP OAuth client wiring), 23-2 (discovery fetcher wiring), 23-3 (OTLP install), 23-4 (TLS sink), 23-5 (listener), at the composition root with `#[cfg(feature = "online-adapters")]` and optional `dep:` entries listed in the umbrella. The production `ResolveHost` arrives with the first consumer at the composition root, behind the umbrella, reusing egress's bounded resolver. Whether 23-8's KMS endpoint belongs behind the umbrella is not ruled: D-23-6-01's list omits it, and the 23-8 story opened D-23-8-09 for it. The policy module itself is not an adapter and is compiled in every shape.
- **Why `vet` resolves.** D-23-1-04 A refuses private ranges, and a hostname is the common case. The ruled port has no resolver hook, so the check is resolve-then-check with a rebinding window (23-0.a). Closing the window means changing the IO port or the kernel adapter, which needs a new operator decision (preflight §7.4) and is not in scope.
- **PR #54 lessons applied.**
  1. Feature combinations: AC1(a) and AC6.
  2. Hosted-only legs: the table below. 23-0 touches no packaging.
  3. Ambient env: the module reads no environment, and AC7 runs once with `MAOS_AUDIT_KEY` set.
  4. Packaging: not touched.
  5. Timing: no test waits on time. The resolver is a fake, and egress's 10 s deadline is not exercised.
- **Hosted legs this PR touches, and how each is pre-verified here.**

| Hosted leg | Effect of 23-0 | Pre-verified locally by |
|---|---|---|
| `check-composition-root-completeness` (`discipline.yml:667-691`) | new step (AC6) | the same commands, AC1(a) (c) (d) (e) |
| `example-spirit-ts-tests` network-only legs (`:1046`, `:1070`) | that shape now lacks `online-adapters` (it gates nothing yet) | AC1(a) `--no-default-features --features network` |
| `check-air-gap` advisory (`discipline.yml:5046–5071` at `41e9cd61`) | none expected | AC1(a) air-gap shape |
| `macos-check` (`:5250-5281`) | new pure-std module and `url` in maos-domain | not runnable here; no target-specific code `[INFERENCE]` |
| `cargo-deny` (`:69-94`) | one new lock edge maos-domain → url 2.5.9 | `cargo deny check` 0.19.4 (AC7) |
| `onb-nfr2-timing` size (`:1182-1194`) | about +10…+40 KB of code; url is already linked `[INFERENCE]` | release build, strip, compare with 39,069,022 B (AC7); prepush `binary-size` |
| `workspace-test-suite` (`:5471`) | two new test binaries (maos-domain, maos-bin) and egress's tests under A | AC1(b) (c) |
| `air-gap-netns-witness` (`discipline.yml:5022–5045` at `41e9cd61`) | the default binary gains no new connection: the module dials nothing | not runnable here (no `sudo`); 23-6 extends it |

- **Test budget.** Both new binaries run well under the 60 s default (`xtask/test-budgets.toml:26`). No exception row.
- **External standards (lane rule 4).** WHATWG URL host parsing, as implemented by `url` 2.5.9 (the IPv4 number forms in AC3); IANA IPv4 and IPv6 special-purpose address registries (RFC 6890, RFC 1918, RFC 4193, RFC 3927, RFC 4291 link-local), re-read at implementation for the `Reserved` table. Under D-23-0-03 A the table is egress's as it is, and a disagreement with the registries goes in the record, not into a silent change.
- **Not in scope.** Any adapter (23-1…23-8); `MAOS_*` config names; the issuer pin (per consumer); the netns witness and the runbook fixes (`ent-1:180`, `:182`, ag-1), which belong to 23-6; the registry endpoint and provider base URLs; the inbound listener (23-5); any IO-port or kernel change.

### References

- Preflight `epic-23-preflight-2026-11-24.md:107` (D-23-1-04), `:244-245` (D-23-6-01/02), `:302-303` (D-23-0-01/02), `:309-343` (§5), `:365` (air-gap boundary), `:377` (Wave 0), `:389` (hot files), `:393` (stop conditions).
- Epic `epics/epic-23-standards-interop-w8.md:19`, `:21`, `:31-40`, `:90-95`, `:112-118`. Landing record `epic-22-landing-record-2026-11-24.md:25-40`.
- ADR-051 (`:36`, `:65`, `:71`), ADR-061 (`:130`), ADR-069 and its 2026-11-24 amendment (WP-23 PR), `docs/runbooks/ag-1-air-gap-deployment.md:3-11`. Ruling `kfree`: `decisions-2026-11-12-dedrift.md`.
- 22-9 story (same directory) for the format.

## Dev Agent Record

### Agent Model Used

### Completion Notes List

### File List

## Change Log

- 2026-11-24: created by bmad-create-story (anthropic/claude-opus-5-5). Code cites at `576bce70` (`/home/lunarpulse/dev_ws-wp23`). Preflight D-rows stated as ruled (operator 2026-11-24). D-23-0-03 opened as PROPOSED (forced by egress's existing classifier). This run did not edit the epic, the preflight, the tracker or `deferred-work.md`; the OLD → NEW rows and the new tracker row `23-0-online-adapters-skeleton-and-outbound-policy: ready-for-dev` are for Main.
- 2026-11-25: operator ruling: D-23-0-03 CONFIRMED A (as recommended). All D-rows of this story are now ruled; the story stays ready-for-dev. The OLD → NEW rows above were applied to the epic and the preflight by Main on this date.
