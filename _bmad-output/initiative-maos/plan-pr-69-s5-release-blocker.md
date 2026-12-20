---
title: 'PR #69: S5 Worker unload release blocker'
type: bugfix
ticket: ''
created: '2026-12-07'
status: in-progress
baseline_revision: '1525156fdb8dfdacad4b9ff0302b39197da7fb20'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: [docs/testing/proof-contract.md]
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**문제:** PR #69의 Ubuntu 24.04 signed-T3 S5 테스트에서 unload와 stopped-or-absent 확인은 끝났지만 Worker 완료 대기가 30초를 넘었다. 전체 36개를 같은 순서로 실행한 후속 hosted 진단은 Worker 36/36이 통과해 실패 위치를 밝히지 못했다.

**접근:** 로컬 진단에서 대기 지점을 구분할 증거 또는 동일 증상을 재현하는 결정적 테스트를 확보한 뒤 입증된 원인만 수정한다. 완료 기준은 실패를 잡는 회귀 테스트, 기존 S5 두 시나리오의 무스킵 통과, 그리고 수정된 PR의 정확한 head에 대한 hosted Discipline 통과다.

## Boundaries & Constraints

**Always:** 기존 unload·완료 데드라인, 실제 signed T3, CID 소유권과 중지 판정, planned stop의 비성공 분류, 감사 행과 정리 책임을 유지한다. 진단은 제한된 메타데이터만 로컬에 남긴다.

**Never:** 타임아웃 완화, 테스트 스킵, 근거 없는 런타임 수정, 기존 red SHA 재실행의 통과를 릴리스 증거로 사용, 진단 워크플로를 PR에 포함, frozen v6 tracker 편집, 또는 별도 승인 없는 원격 push·hosted 실행·merge·태그·게시.

</frozen-after-approval>

## Code Map

- `crates/maos-bin/tests/worker_terminal_facts_17_7/unload_scenes.rs`: `s5_on_unload_panic_before_stop_keeps_planned_container_ownership`와 over-budget 대조군. 진단 브랜치의 `run_scene`은 stop 결과와 Worker join을 구분하고 제한된 프로세스 메타데이터를 기록한다.
- `crates/maos-bin/src/worker_spawn.rs`: `run_cli_wrapper_manifest`에서 `watch` → `pump_to_journal` → `wait_and_finalize` → Worker 완료 분류. OCI 클라이언트 사망이 곧 스트림 EOF 또는 payload 종료는 아니다.
- `crates/maos-kernel-core/src/lifecycle/cli_wrapper/runtime.rs`: 펌프 수신과 감사 기록, 클라이언트 reap, terminal facts·teardown, exit 기록이 서로 다른 단계다. 기존 진단은 수신·기록 전이를 처음 8회만 출력하므로 마지막 대기 위치를 놓칠 수 있다.
- `crates/maos-kernel-core/tests/cli_wrapper_bridge_8_12.rs`: 펌프·reap·감사를 함께 검증하는 기존 실제 브리지 테스트. 원인이 이 경계라면 회귀 증거를 여기에 추가한다.
- 진단 기준은 기존 `diagnostic/pr69-worker-full-ubuntu24`의 `c3f59a3af30729cd897103edb247f5ab9edb0485`; PR에 실을 수정은 PR head를 조상으로 하는 깨끗한 별도 작업 트리에서 진행한다. 기존 ledger 보정과 hosted 보고서 파서 보정은 S5 제품 수정으로 취급하지 않는다.

## Tasks & Acceptance

**Execution:**
- [x] `unload_scenes.rs`, `worker_spawn.rs`, `runtime.rs` — 기존 진단을 재사용한다. 고정 단계의 최신 상태를 출력량과 무관하게 보존하고 타임아웃에만 읽는다. 같은 실행의 소유권·stop 결과와 함께 해석하며, 수신 대기·감사 쓰기·reap/teardown을 구분한다.
- [ ] `cli_wrapper_bridge_8_12.rs` 또는 `unload_scenes.rs` — 확인된 원인에 맞는 파일에서 실제 경계를 통과하는 결정적 회귀를 만든다. 원래 동작에서 동일 계약 위반을 잡은 뒤, 확인된 소유 레이어에서 최소 수정한다. 재현 또는 증거가 없으면 원인 미확정으로 유지한다.
- [ ] `docs/testing/proof-contract.md` — 독립 검토와 최종 증거의 소스 SHA, 실행 환경, 실패/통과 및 skip 수를 기록한다. push가 별도 승인되면 정해진 prepush와 정확한 새 head의 hosted Discipline을 사용한다.

**Acceptance Criteria:**
- 중지 확인 뒤 대기 시간이 초과되면, 진단은 마지막 Worker 단계를 기존 stop 결과와 함께 남긴다. 증거가 없으면 단계를 추정하지 않으며 payload, argv, 환경값은 출력하지 않는다.
- 확인된 원인의 실제 테스트가 수정 전 실패하면, 수정 후 같은 테스트가 원래 데드라인 내 통과하고 종료 분류·감사·정리가 보존된다.
- signed Ubuntu 24.04에서 S5 panic 및 over-budget이 둘 다 실행·통과하고, 새 PR head의 `epic-17-exit`, `release-ready`, `aggregate`가 통과할 때만 릴리스 차단이 풀렸다고 기록한다.

## Implementation Notes

- `diagnostic/pr69-s5-last-phase` 로컬 작업 트리에서 첫 8회 stderr 마커를 Worker 최신 단계의 원자적 스냅샷으로 교체했다. 타임아웃 관찰자가 PID·파이프 조회 전에 읽고, 보고서는 허용된 단계 이름만 출력한다. 진단 부모와 소스·실행 파일 해시는 [provenance](../archives/local-worktree-recovery/v110-external/pr69-signed/last-phase-provenance.txt)에 기록했다. PR 브랜치와 제품 동작은 변경하지 않았다.
- `rustfmt --check` 통과. `cargo test --locked --offline -p maos-bin --no-default-features --features network --test worker_terminal_facts_17_7 unload_scenes::s5_budget_oracle_counts_exceeded_kind_not_a_delayed_warning -- --exact` 1/1 통과. 진단 보고서 통합 입력 4/4 통과: 알려진 단계는 출력되고 알 수 없는 메타데이터는 출력되지 않는다.
- [로컬 Ubuntu 24.04 signed-T3 결과](../archives/local-worktree-recovery/v110-external/pr69-signed/last-phase-signed-s5.log): `7.0.0-1018-aws`, Podman 4.9.3, 위임된 `cpu,memory,pids`에서 `over_budget` 6.35초, `panic_before_stop` 13.71초로 각각 통과했다. skip 0. 이전 hosted 실패는 재현되지 않았고, 실제 타임아웃의 단계 스냅샷은 얻지 못했다.
- **차단:** 원인 확정 및 제품 회귀 수정에 필요한 실패 증거가 없다. 별도 승인 시 변경된 진단을 Ubuntu 24.04 hosted 환경에서 사용해 실패 단계부터 확보한다. 이는 PR head의 Release Ready 검증과 별개다. 새 원격 실행·push·merge·tag는 하지 않았다.
- **Hosted 승인 후 사전 검사:** 진단 브랜치 push 1회와 hosted 실행 1회를 승인받았다. 기존 진단 워크플로의 부모 SHA를 갱신했고 `actionlint`는 통과했다. 필수 [`check-kernel-baseline --json`](../archives/local-worktree-recovery/v110-external/pr69-signed/last-phase-hosted-preflight.log)은 28,468행 대 고정값 28,394행, 변경 파일 `lifecycle/cli_wrapper/runtime.rs`로 종료 코드 1을 반환했다. 커널 고정값을 재설정하거나 사전 검사를 우회하지 않았다. 승인된 push와 hosted 실행은 아직 사용하지 않았다.
- **외부 진단 전환:** `diagnostic/pr69-s5-external`은 진단 워크플로와 `scripts/pr69_external_s5_observer.py`만 변경한다. 커널 소스 트리 `10b68be0c2e93894a196bf75b3409e964635bf3b`는 PR head·실패한 hosted 체크아웃과 동일하다. [커널 기준 검사](../archives/local-worktree-recovery/v110-external/pr69-signed/external-s5-kernel-baseline.json)는 28,394/28,394행과 파일 해시 일치로 통과했고 `actionlint`도 통과했다.
- 외부 GDB는 타임아웃을 기록한 동일 테스트 자식과 Worker 스레드만 확인하고 스택의 허용된 단계 이름만 출력한다. 실제 GDB 합성 수신 대기 [스모크](../archives/local-worktree-recovery/v110-external/pr69-signed/external-s5-operator.log)가 `pump-recv`를 관측하고 테스트 종료 코드 17을 보존했다. 내부 프로브가 남은 공유 캐시 실행 파일은 폐기하고 별도 캐시에서 다시 빌드했다. [실행 파일과 소스 바인딩](../archives/local-worktree-recovery/v110-external/pr69-signed/external-s5-provenance.txt).
- [변경 없는 커널로 실행한 로컬 signed-T3 검증](../archives/local-worktree-recovery/v110-external/pr69-signed/external-s5-signed-vfs.log): Ubuntu 24.04, `7.0.0-1018-aws`, rootless Podman VFS, 위임된 `cpu,memory,pids`에서 S5 `panic_before_stop` 1/1 통과, skip 0, 18.23초. 실제 타임아웃 미재현(`not-triggered`); hosted 충족이나 원인 확정으로 해석하지 않는다.
- **Hosted 차단 유지:** `cargo run --locked --offline -p xtask -- prepush --json`이 300초 제한에 걸려 집계 결과나 성공 영수증을 남기지 못했다. 이를 커널 게이트 실패나 특정 하위 단계의 실패로 추정하지 않는다. 진단 푸시·hosted 실행은 미사용이며 PR #69와 릴리스 게이트는 변경하지 않았다.
- **Prepush 복구:** [프로세스 추적](../archives/local-worktree-recovery/v110-external/pr69-signed/external-prepush-processes.log)에서 이전 분기가 상속한 PR 변경 때문에 `cargo nextest`가 `maos-bin`, `maos-journey-test`, `xtask`를 다시 빌드하는 것을 확인했다. `origin/main` 위의 진단 전용 커밋 `a9e78e942c04e13c64f96b17024f9b657f9a166b`는 워크플로와 관찰기만 담고, hosted에서 기존 S5 소스 `cb8c246e4060d80d353c78fc71e6ebb2bbea92a6`와 커널 트리를 별도 체크아웃으로 검증한다. `actionlint`, Python 구문 검사 및 [변경 없는 prepush](../archives/local-worktree-recovery/v110-external/pr69-signed/external-runner-prepush.receipt) 통과(종료 0, 151초). 기존 규칙에 따라 변경된 workspace 멤버가 없을 때만 scoped nextest가 제외됐다.
- **Hosted 시작:** 승인된 1회 push로 `diagnostic/pr69-s5-external-runner`를 만들었다. [Actions 47942197741](https://github.com/lunarpulse/maos/actions/runs/47942197741)은 해당 커밋에서 시작한 유일한 push 진단 실행이며 최초 확인 상태는 `in_progress`. PR #69, `main`, 릴리스, 태그는 수정하지 않았다.
- **Hosted 완료:** [run 47942197741, attempt 1](https://github.com/lunarpulse/maos/actions/runs/47942197741/job/147058307331)은 지정된 subject 및 커널 트리로 Ubuntu 24.04, `7.0.0-1018-aws`, Podman 4.9.3, 위임된 cgroup에서 종료 0. [산출물](../archives/local-worktree-recovery/v110-external/pr69-signed/external-runner-hosted-47942197741/pr69-s5-diagnostic.txt)은 `over-budget` 및 `panic` 각각 1/1 통과, skip 0, `external-s5-stack=not-triggered`를 기록했다. 편성은 정확한 두 S5 케이스이며 과거 전체 36개 실행을 대체하지 않는다. 원래 실패 미재현, 원인 미확정, 추가 실행 승인 미보유. PR #69의 head `1525156fdb8dfdacad4b9ff0302b39197da7fb20`는 그대로이고 `epic-17-exit (ubuntu-24.04)`, `release-ready`, `aggregate`는 실패 상태다.
- **원래 36개 외부 진단 시작:** 진단 브랜치 `diagnostic/pr69-s5-external-36`의 `deef75debb55cf84f6e1c5a64c737160b140aa12`로 push 1회, [Actions 48037864077, attempt 1](https://github.com/lunarpulse/maos/actions/runs/48037864077) 등록. runner와 역사적 소스 체크아웃을 분리했다. `actionlint`와 [로컬 스모크](../archives/local-worktree-recovery/v110-external/pr69-signed/external-36-preflight.log) 통과: 실제 자식·trace 바인딩과 종료 코드 보존 2/2(GDB 호출 대체), 원래 실패 로그의 판정 및 파서 부정 예제 포함 5/5. [변경 없는 prepush](../archives/local-worktree-recovery/v110-external/pr69-signed/external-36-prepush.receipt) 종료 0, 144초. hosted 결과 대기 중이며 PR·`main`·태그에는 푸시하지 않았다.
- **원래 36개 외부 진단 종료 (2026-12-08):** [producer 147379156819](https://github.com/lunarpulse/maos/actions/runs/48037864077/job/147379156819)는 원래 merge SHA·전체 트리·커널 트리 확인과 nextest 아카이브 및 release CLI 빌드를 통과했다. Ubuntu 24.04 producer 이미지 `20261129.29.1`은 원래 consumer의 `20261122.23.1`과 다르다. 이후 [`build-test-fixtures` 종료 1](../archives/local-worktree-recovery/v110-external/pr69-signed/external-36-producer.failed.log#L1524): `fixture transport requires a clean checkout; source tree is dirty`. `xtask`는 untracked 파일도 검사하지만 진단의 사전 확인은 제외했다. 소스 체크아웃 안에 둔 별도 `diagnostic-harness/`가 이 조건과 충돌한다. GitHub 로그에는 dirty 파일 목록이 없다. consumer는 시작하지 않았고 36개 중 실행 0, 산출물·S5 관측 없음. 이는 S5 통과나 미재현이 아니라 진단 셋업 실패다.
- **판정:** PR #69는 `1525156fdb8dfdacad4b9ff0302b39197da7fb20` 그대로이며 `epic-17-exit (ubuntu-24.04)`, `release-ready`, `aggregate` 실패로 릴리스 no-go. 다음 진단의 전제는 하네스를 소스 체크아웃 밖에 두고 fixture와 같은 엄격한 clean-tree 검사를 사전에 통과하는 것이다. 소스와 검증 규칙은 변경하지 않는다. 승인된 1회를 사용했으므로 추가 실행·push·merge·태그 없음.
- **진단 셋업 수정:** `ddec5c22948024a560f004ddea16cb0e008a0bef`는 producer에서 원본 소스만 체크아웃하고 consumer의 관찰 도구를 `RUNNER_TEMP`에 둔다. 두 작업 모두 fixture와 같은 `git status --porcelain -uall --ignore-submodules=none`을 사용한다. [로컬 체크아웃 스모크와 actionlint](../archives/local-worktree-recovery/v110-external/pr69-signed/external-36-correction-preflight.receipt) 통과, [변경 없는 prepush](../archives/local-worktree-recovery/v110-external/pr69-signed/external-36-correction-prepush.receipt) 종료 0, 65초. [수정된 진단 48305653577](https://github.com/lunarpulse/maos/actions/runs/48305653577) 실행 중. PR #69에는 변경을 푸시하지 않았다.
- **릴리스 사전 준비:** 기존 버전 전용 패치가 `main` `040b47ef5f84838d26462caa431e83a2d2f88835`와 PR #69의 frozen-v6 보정 `925fd925eada3a27f3df6614c27bc72320ce68b6`의 로컬 합성 트리 `3d983466b9d132887acb2ef90489fe3cf55a2471`에 적용되는지 `git apply --cached --check`로 확인했다. 병합·버전 PR·후보 검증은 아직 하지 않았다.
- **수정된 hosted 진단 결과:** [run 48305653577, attempt 1](https://github.com/lunarpulse/maos/actions/runs/48305653577/job/148325926913)에서 실패 당시 merge 전체 트리 그대로 빌드·이관했다. signed rootless canary 통과, delegated unit에서 원래 순서 **36/36 통과, skip 0**, 두 S5 모두 통과 및 `external-s5-stack=not-triggered`. [검증 보고서](../archives/local-worktree-recovery/v110-external/pr69-signed/external-36-hosted-48305653577/pr69-worker-full-report.txt), [환경](../archives/local-worktree-recovery/v110-external/pr69-signed/external-36-hosted-48305653577/pr69-worker-full-environment.txt): consumer 이미지 `20261129.29.1`은 원래 `20261122.23.1`과 다르고 kernel/Podman/conmon/crun 버전은 일치한다. 이전 타임아웃의 근본원인은 미확정이며, 이 진단은 공식 PR 게이트를 대체하지 않는다.
- **공식 PR 검증 경로:** 현재 `main`의 v7 전환 뒤 PR #69를 그대로 병합하면 frozen-v6 원장에 이미 제거 대상인 Epic 23 후속 세 행이 다시 생긴다. 이를 막는 기존 보정 `925fd925eada3a27f3df6614c27bc72320ce68b6`에 대해 필수 prepush를 시작했다. 통과 시 이 실제 거버넌스 변경을 PR에 반영해 현재 `main`과의 공식 Discipline 결과로 판단한다. 보정은 S5 제품 수정이 아니며 과거 red 재실행이나 타임아웃 완화는 하지 않는다.
- **로컬 prepush 환경 보정:** 첫 [실행](../archives/local-worktree-recovery/v110-external/pr69-signed/pr69-governance-prepush.receipt)은 종료 1. docs 작업 트리에 Docusaurus가 없었고, [정확한 T2 단일 테스트](local://16.log)는 제품 동작 전에 `MAOS_17_2_CGROUP_MODE is required`로 실패했다. `npm ci`로 잠금 파일의 docs 의존성을 설치했으며 실제 cgroup 마운트가 읽기 전용임을 확인했다. 변경하지 않은 prepush를 `MAOS_17_2_CGROUP_MODE=undelegated`로 실행한다. 이는 로컬 거부 경로를 검증하며 hosted delegated·signed T3를 대신하지 않는다.
- **로컬 한계와 공식 검증:** [두 번째 prepush](../archives/local-worktree-recovery/v110-external/pr69-signed/pr69-governance-prepush-undelegated.receipt)는 docs build·routes 통과, scoped nextest 2,635개 중 실패 1개로 종료 1. 실패한 `signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper`는 쓰기 가능한 위임 cgroup이 필요한 CPU/PID 제한을 이 로컬 호스트에서 설정할 수 없어 시작 전 거부됐다. GitHub 공식 WASM 작업은 같은 테스트를 실제 위임 cgroup에서 실행한다. 로컬 실패를 통과로 바꾸거나 자원 제한·테스트를 건드리지 않는다. 사용자의 기술 작업 진행 지시에 따라 필요한 원장 보정만 PR에 반영해 공식 CI에서 두 경로를 모두 검증하되, 공식 게이트 통과 전 병합하지 않는다.
- **공식 PR 진행:** `925fd925eada3a27f3df6614c27bc72320ce68b6`를 기존 PR 브랜치에 fast-forward 했다. 현재 `main`과 합친 결과의 frozen-v6 원장 blob이 `main`과 동일함을 푸시 전 확인했다. [공식 Discipline 48316585593, attempt 1](https://github.com/lunarpulse/maos/actions/runs/48316585593) 감시 중. 병합·태그 없음. 릴리스/서명 워크플로 활성화와 서명 시크릿 이름만 확인했으며, [PR #42](https://github.com/lunarpulse/maos/pull/42)는 이미 병합되어 기존 버전 패치의 포함 표기가 맞다.
- **공식 gate 결과:** [Discipline 48316585593](https://github.com/lunarpulse/maos/actions/runs/48316585593)에서 Ubuntu 24.04/26.04 Worker와 위임된 WASM admission이 모두 통과했다. 24.04 [Worker 로그](https://github.com/lunarpulse/maos/actions/runs/48316585593/job/148371884519)는 원래 순서 36/36, skip 0, S5 panic 11.320초. 과거 S5 원인은 미확정으로 남지만 이 head의 실제 S5 게이트는 통과했다. 남은 실패는 [신규 RustSec 권고](https://github.com/lunarpulse/maos/actions/runs/48316585593/job/148347518678)와 [Homebrew strict audit](https://github.com/lunarpulse/maos/actions/runs/48316585593/job/148379589751)이며, 후자가 지적한 네 줄은 두 플랫폼 문자열의 조건식 보간이다. 두 실패 때문에 `release-ready`와 `aggregate`가 red다.
- **현재 보정:** Wasmtime/WASI 48.0.11, serde_json 1.0.157과, 재검사에서 새로 확인된 RUSTSEC-2026-0620을 포함해 ed25519-dalek 3.0.0 / curve25519-dalek 5.1.0 적용. 기존 크레이트와 키·서명 표현을 유지하며 예외에는 추가하지 않는다. Homebrew는 플랫폼 선택 결과를 먼저 계산하며 자산 해시, 독립 서명 확인 및 설치 조건은 그대로다.
- **보정 검증 및 푸시:** `cargo deny check --disable-fetch` 4개 범주 모두 통과, 영향받은 크레이트의 `cargo check --locked --tests` 통과, 서명·코호트 72/72 및 패키징 28/28 통과. 활성 fuzz 3종과 native-twin 잠금도 `cargo metadata --locked` 통과. [독립 Claude 검토](https://github.com/lunarpulse/maos/pull/69#issuecomment-7555516317)에서 차단 항목 없음. 비활성 실험용 spike 잠금은 배포·CI 대상이 아니므로 건드리지 않았다. PR head `2cc86e410d145bace365d7e5eaefef53f1cb12d5`의 [공식 Discipline 48332416233](https://github.com/lunarpulse/maos/actions/runs/48332416233) 감시 중. 릴리스 버전 패치는 새 예상 merge tree `ec2e8c19d4b727a463394481d439b431a138a31f`에도 통째로 적용 가능함을 확인했다.
- **현재 PR 게이트:** [Discipline 48332416233](https://github.com/lunarpulse/maos/actions/runs/48332416233)는 `cargo-deny`, Ubuntu 24.04/26.04 Worker, Homebrew/RPM/Arch, `release-ready`, `aggregate` 통과(123개 성공). [docs-site](https://github.com/lunarpulse/maos/actions/runs/48332416099)도 통과. 유일한 비성공은 [macos-check](https://github.com/lunarpulse/maos/actions/runs/48332416233/job/148423922355)가 runner나 step 없이 취소된 것. [macOS 단일 작업과 후속 종속 작업만](https://github.com/lunarpulse/maos/actions/runs/48332416233/attempts/2) 재요청했으며 PR·`main`은 그대로다.
- **버전 PR 로컬 준비:** 테스트된 PR merge SHA `e1e511a0adf5e3520ecb429da39e8ddf2f11665f`의 두 부모와 트리를 확인해 별도 작업 트리에 보관된 35개 파일의 버전 패치를 적용했다. 릴리스 노트에 보안 업데이트를 추가하고 S5가 스택 덤프를 남긴다는 틀린 주장을 바로잡았다. 원래 릴리스 작업 트리는 건드리지 않았다. 실제 병합 트리가 같을 때만 새 `main` 위로 옮긴다.
- **버전 후보 검사:** 로컬 커밋 `133c71055f090d45abc6a636c14d6c65f298f172`, 트리 `36cf07bd01cd76ec371931a70f9b0d612ba95c88`. [잠금·안정성·마이그레이션 확인](../archives/local-worktree-recovery/v110-external/pr69-signed/v110-candidate-local.log) 및 [문서 빌드·라우트 검사](../archives/local-worktree-recovery/v110-external/pr69-signed/v110-candidate-docs.log) 통과(125 routes). 아직 원격 버전 브랜치·PR·태그 없음.
- **PR #69 병합:** [Discipline attempt 2](https://github.com/lunarpulse/maos/actions/runs/48332416233/attempts/2) 전체 성공, [macOS](https://github.com/lunarpulse/maos/actions/runs/48332416233/job/148453749083), `aggregate`, `release-ready`, docs 확인. job 재요청은 macOS에만 했으나 GitHub는 attempt 2에서 다른 작업도 실행했다. 검증된 head `2cc86e410d145bace365d7e5eaefef53f1cb12d5`만 병합했고, `main`의 `1e9db2109de9fcb7f046546d4d36ccf26d99c3e9`는 검증된 두 부모와 트리 `ec2e8c19d4b727a463394481d439b431a138a31f`를 보존한다. [M1 Discipline 48351643749](https://github.com/lunarpulse/maos/actions/runs/48351643749) 감시 중.
- **버전 PR 열림:** [PR #73](https://github.com/lunarpulse/maos/pull/73), head `9e2d1bb8a6ebe1461fc9c0b6600df1f01165574a`는 M1 위에 버전 전용 변경과 검토에서 찾은 문서 수정 두 가지를 담는다. TOML 파싱으로 consent를 찾도록 안내하며 CI 키 교체의 기록과 메타데이터 증거를 구분한다. 잠금·안정성·docs 라우트, env 계약(165개) 및 마지막 편집 뒤 `check-breaking-md` 통과. 원래 S5 원인은 미확정으로 명시했다. 태그·게시 없음.
- **병합 커밋 검증 통과:** [`main`의 M1 Discipline 48351643749](https://github.com/lunarpulse/maos/actions/runs/48351643749), attempt 1 성공. `macos-check`, `release-ready`, `aggregate` 확인. [버전 PR Discipline 48352227083](https://github.com/lunarpulse/maos/actions/runs/48352227083)은 아직 완료 전이며 버전 PR의 docs는 통과했다.
- **버전 PR 검증 및 병합:** [#73 Discipline 48352227083](https://github.com/lunarpulse/maos/actions/runs/48352227083), docs 및 multi-provider 통과. 그 사이 [#71](https://github.com/lunarpulse/maos/pull/71)이 `main`을 `70531df1a7130ba3e82fa677328b8cd30f1d86cb`로 이동했다. #71의 공식 게이트 통과와 변경이 DSA 기록 27개에 한정됨을 확인했다. 기존 검증 merge tree와 실제 새 merge tree를 비교해 DSA 밖은 동일했고 버전 patch-id도 동일했다. 이를 근거로 #73을 병합했으며 최종 후보는 **`3c9da097acea2be35dcc4b52dae16d596359831c`**(트리 `a5fe10f264a8b281af102c1f076375011a047bc6`). 정확한 후보의 [Discipline 48391258593](https://github.com/lunarpulse/maos/actions/runs/48391258593)과 [T3 prerelease 48391391175](https://github.com/lunarpulse/maos/actions/runs/48391391175)를 시작했고 둘 다 감시 중이다. 태그·게시 없음.
- **최종 후보 로컬 검사:** `3c9da097acea2be35dcc4b52dae16d596359831c`의 별도 checkout에서 [잠금 메타데이터, 안정성 매트릭스, 마이그레이션 문서 및 환경 계약](../archives/local-worktree-recovery/v110-external/pr69-signed/v110-c-exact-local.log) 모두 통과(165개 환경 이름, 위반 0). 후보를 변경하지 않았다.
- **최종 후보 공식 CI 통과:** [Discipline 48391258593, attempt 1](https://github.com/lunarpulse/maos/actions/runs/48391258593)은 `3c9da097acea2be35dcc4b52dae16d596359831c`에서 macOS, `release-ready`, `aggregate` 통과. [바이너리 크기 검사](https://github.com/lunarpulse/maos/actions/runs/48391258593/job/148615423354)는 38,959,208바이트 / 한도 41,943,040바이트. `main`은 후보 그대로이며 태그 없음. [T3](https://github.com/lunarpulse/maos/actions/runs/48391391175)는 관측 시 30개 중 20개 통과·10개 실행 중, 실패 없음. 집계 확인 전에는 서명 리허설을 실행하지 않는다.
- **T3 및 GA 사전 조건 통과:** [T3 48391391175](https://github.com/lunarpulse/maos/actions/runs/48391391175)는 30/30 및 [ledger collector](https://github.com/lunarpulse/maos/actions/runs/48391391175/job/148959317530) 성공. `fuzz-ledger` `3da714e5ccc5e4928dfa3f22d0e1466b56b61beb`에서 C의 대상 6종 각각 동일 실행 5개 shard와 360,020–360,025 CPU초를 확인했다. [GA 사전 조건](../archives/local-worktree-recovery/v110-external/pr69-signed/v110-c-ga-precondition.log)에서 latest `aggregate`·`release-ready`, T3 및 명시된 perf `ABSENT` 통과. 같은 C의 [게시 없는 서명 리허설 48496748621](https://github.com/lunarpulse/maos/actions/runs/48496748621)을 시작했다. 태그·게시 없음.
- **게시 전 검증 완료:** [서명 리허설 48496748621](https://github.com/lunarpulse/maos/actions/runs/48496748621)은 후보 C에서 Linux amd64/arm64·macOS arm64 빌드와 [서명·패키징](https://github.com/lunarpulse/maos/actions/runs/48496748621/job/148989245064) 통과. 바이너리 15개와 게시 파일 패턴 26개를 확인했고 dry run에서 GitHub Release를 만들지 않았다. 재확인: `main`은 C 그대로, `v1.1.0` 태그 없음, 최신 `aggregate`·`release-ready` 성공, 서명 시크릿 이름 존재. 실제 GitHub Release와 GHCR 게시를 시작하는 `v1.1.0` 태그 푸시는 운영자 승인 대기.

## Plan Change Log

- Decision (operator, 2026-12-07): 원래 Ubuntu 24.04의 36개 Worker 테스트를 동일 순서로 실행하는 외부 hosted 진단 1회만 승인. 실패 당시 merge `e0945f499380358379b3eab10bbff330a4edd6be`와 전체 트리 `794dd69385131e00bb49574c70bc6e602619cb6a`를 사용하며 제품·테스트·커널 소스는 수정하지 않는다. 같은 실행에서 빌드한 nextest 아카이브와 fixture를 컴파일러 차단 consumer로 옮겨 기존 signed rootless canary 및 delegated unit에서 실행한다. 실제 runner 이미지 차이는 기록한다.
- 기존 30초 Worker 타임아웃 기록이 생길 때만 외부 관찰기가 해당 테스트 자식을 확인하고 허용된 단계 이름을 기록한다. 증상과 대기 단계가 확인되면 그 경계의 결정적 회귀를 설계한다. 미재현, 관찰 실패 또는 셋업 실패이면 원인 미확정과 릴리스 no-go를 유지하며 자동 재실행하지 않는다. E23의 선행 릴리스 조건과 기존 티켓은 그대로이며 PR·`main`·릴리스·태그 변경은 범위 밖이다.
- Decision (operator, 2026-12-09): 실제 권한·서명 결정을 제외한 진단, 수정, 검증, 릴리스 준비는 단계마다 재승인받지 않고 진행한다. 기존 CI 실패를 성공으로 기록하거나 검사를 약화하지 않는다.

## Review Triage Log

## Verification

- `env -u CI -u GITHUB_ACTIONS cargo test --locked --offline -p maos-kernel-core --test cli_wrapper_bridge_8_12 <확인된 회귀 테스트>` — 브리지 변경 시 결정적 실패와 수정 후 통과 검증.
- `cargo test --locked --offline -p maos-bin --features network --test worker_terminal_facts_17_7 unload_scenes::s5_` — 기존 signed T3 및 delegated cgroup에서 두 실환경 S5 사례를 skip 없이 실행한다. 로컬 환경에서 실행 불가하면 proof 미충족으로 기록한다.

## Evidence

- [원래 red job](https://github.com/lunarpulse/maos/actions/runs/46074653667/job/140774507637)
- [후속 전체 hosted 진단의 결과와 한계](../archives/local-worktree-recovery/v110-external/pr69-signed/full/hosted-full-outcome.md)
