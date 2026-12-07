---
title: 에어갭 배포
sidebar_position: 2
description: 외부 경로가 없는 네트워크 네임스페이스에 배포된 MAOS 기본 빌드와 그곳에서 동작하는 엔터프라이즈 통제.
review_status: machine
high_risk: true
---

# 에어갭 배포

**에어갭 배포(air-gap deployment)**는 외부 인터페이스가 없는 호스트 강제 네트워크 네임스페이스 안에서 MAOS Host의 **릴리스된 기본 빌드**를 실행합니다. 보안 경계는 기능 플래그가 아니라 네임스페이스입니다. 기본 빌드에는 여전히 네트워킹 코드(HTTP 클라이언트, TCP 리스너, DNS 리졸버)가 있으며, "네트워킹 코드 없음"이라는 주장은 하지 않습니다.

> 정식 런북: `docs/runbooks/ag-1-air-gap-deployment.md`

`--no-default-features --features air-gap`는 **컴파일 형태 통제(compile-shape control)**일 뿐입니다. 릴리스 산출물이 아니고 부팅 가능한 오프라인 런타임도 아닙니다. 이 빌드의 `run`은 `BuildShapeUnsupported`(종료 코드 2)로 거부합니다.

## 사전 요구 사항

| 항목 | 상세 |
|------|--------|
| 바이너리 | 연결된 스테이징 호스트에서 옮겨 와 설치 전에 검증한 서명된 릴리스 `maos` |
| 호스트 | 외부 인터페이스가 없는 네트워크 네임스페이스를 가진 Linux |
| 추론 | `MAOS_INFERENCE_MODE=replay` 또는 구역 내부 Ollama; 원격 프로바이더는 오프라인에서 동작할 수 없습니다 |
| 시간 | 구역 내부 시간 소스(ID 어서션은 허용 오차 0으로 검사됩니다) |

## 배포 절차

```bash
# Run the daemon inside a network namespace with no interfaces
sudo unshare --net -- setpriv --reuid="$(id -u)" --regid="$(id -g)" --clear-groups ./maos init
```

방화벽 규칙(iptables / nftables)이나 SELinux / AppArmor는 네임스페이스를 대체하지 않고 추가 계층으로만 사용합니다.

## 동작 증명(witness)

차단형 discipline 작업 `air-gap-netns-witness`는 서명된 기본 바이너리에 대해 `tests/air-gap-netns-corroborate.sh`를 실행합니다. `maos shell` 리플레이 세션과, 로컬 자료로 엔터프라이즈 설정을 한 `MAOS_ONE_SHOT=hello-spirit` 실행을 추적하고, 네임스페이스 안의 `AF_INET`/`AF_INET6` 연결 시도(루프백 포함)를 셉니다. 횟수는 0이어야 하고 TCP 카나리가 관측되어야 합니다.

## 구역 내 엔터프라이즈 설정

정적 키 SSO, 로컬 키 저장 시 암호화(at-rest seal), SIEM 파일 싱크는 아웃바운드 연결이 필요하지 않습니다:

| 통제 | 구역 내 형태 |
|------|--------------|
| SSO | `MAOS_SSO_JWKS`(정적 키 집합), `MAOS_SSO_ISSUERS`, `MAOS_SSO_AUDIENCE`, `MAOS_SSO_ASSERTION` |
| 저장 시 암호화 | `MAOS_KMS_MASTER_KEY`(로컬 키) |
| SIEM | `MAOS_SIEM_FILE` |

온라인 형태(`MAOS_SSO_DISCOVERY_ISSUER`, `MAOS_KMS_ENDPOINT`)는 경로가 필요하며 `https` 형태는 공개 CA도 필요합니다. 엔터프라이즈 엔드포인트 변수(`MAOS_KMS_ENDPOINT`, `MAOS_SSO_DISCOVERY_ISSUER`)에 호스트 이름을 넣으면 Host가 DNS를 시도합니다. 사설 CA `https`는 지원되지 않습니다. 정적 키 교체는 하나의 `MAOS_SSO_JWKS`에 이전 키와 새 키를 함께 게시하고, Host를 재시작한 뒤, 나중에 이전 키를 폐기하는 방식입니다.

컴포지션 루트에 도달하는 모든 부팅은 `maos: online adapters compiled: <list|none>; configured: <list|none>`를 출력하고, `maos --version`은 `features:` 줄을 출력합니다. 운영자는 `online-adapters`가 없는 프로파일(`cargo build --locked --release -p maos-bin --no-default-features --features network,wasm-host`)을 직접 빌드할 수 있습니다. 이 프로파일은 CI에서 테스트되지만 릴리스 산출물이 아니며 네임스페이스에서 증명되지도 않았습니다. 이 프로파일에서 `MAOS_KMS_ENDPOINT`는 부팅을 거부하고(종료 코드 78, `kms_endpoint_unsupported_build`), `MAOS_SSO_DISCOVERY_ISSUER`는 SSO를 중단 상태로 설정합니다(`sso_discovery_needs_online_adapters`).

통제 전체 표는 런북의 "Enterprise posture in the enclave" 절을 참조하세요.

## Spirit 임포트 (오프라인)

에어갭 환경은 레지스트리에서 Spirit을 가져올 수 없습니다. 오프라인 임포트 흐름을 사용하세요:

```bash
# On a networked machine: export a signed Spirit bundle
maosctl export --spirit hello-spirit --output hello-spirit.tar.gz

# Transfer to air-gapped host via removable media

# On the air-gapped host: import and verify
maosctl install --source ./hello-spirit.tar.gz
```

임포트는 다음을 검증합니다:

- SHA-256 manifest에 대한 Ed25519 서명
- 번들 무결성(나열된 모든 파일 존재, 해시 일치)
- trust tier 하한선(운영자 정책 시행)

## 역량 토큰 안내

기본 빌드는 호스트가 격리되었다는 이유만으로 네트워킹 스코프 발급을 멈추지 않습니다. 실제 스코프는 `NetHttps`, `ProviderInfer`, `FsRead`, `FsWrite`, `MemRead`, `MemWrite`, `McpCall`이며 `NetworkOutbound`나 `RegistryPoll` 스코프는 없습니다. Spirit에 필요한 역량만 선언하고, 오프라인 Spirit에서는 `net.https`와 원격 MCP 전송을 생략하세요. 토큰은 승인일 뿐 네트워크가 존재한다는 약속이 아닙니다.

## Transparency Log

Transparency Log(SQLite)는 세션, 수명 주기, 거버넌스 항목을 `$MAOS_HOME/audit/transparency.sqlite`에 기록합니다. 로그는 외부 검토를 위해 `maos audit query`로 추출할 수 있습니다.

## 제약 사항

> **정직한 리스크 공개:** 네임스페이스 격리는 외부 통신을 막을 뿐 파일시스템이나 IPC 악용은 막지 않습니다. 역량 검사와 샌드박스 정책을 계속 유지하세요. 증명은 모든 구성이 아니라 두 워크로드만 다루며, `maos serve`, 운영자 door, 루프백 사이드카에 대해서는 아무것도 말하지 않습니다.

1. **라이브 레지스트리 동기화 불가** — Spirit을 오프라인으로 임포트해야 합니다
2. **원격 추론 불가** — LLM 프로바이더에 도달할 수 없습니다
3. **구역 밖 MCP 서버 불가** — stdio 전송 또는 구역 내부 서버를 사용하세요
4. **구역 밖 호스트로의 A2A 불가** — cohort mTLS는 구역 내부 피어에만 도달합니다
5. **모바일 푸시 불가** — Halt 알림이 모바일 기기에 도달할 수 없습니다

## CI 검증

`xtask check-air-gap`(R-AG1)은 권고용입니다. 컴파일 형태 바이너리의 심볼을 스캔하고 더티 픽스처가 거부되는지 검증합니다. 동작상의 경계는 위의 네임스페이스 증명입니다.

## 한국 규제 참고사항

<!-- TODO: Korean regulatory addendum, content deferred post-v1.0 -->
