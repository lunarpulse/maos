#!/usr/bin/env bash
# Story 20-2: shipped default binary, real replay session and TL growth.
# Story 23-6: plus the enterprise posture workload (static-key SSO, local master key, file sink), one namespace.
# Plants (hosted, one per PR commit, then removed): arg 3 = --plant-outbound | --plant-endpoint | --plant-expired.
# No local missing-prerequisite result is evidence. CI cannot green-skip.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
missing() {
  echo "NOT RUN: $*" >&2
  if [[ ${CI:-} == true || ${GITHUB_ACTIONS:-} == true ]]; then exit 1; fi
  exit 77
}
# A mistyped plant would run a plain green witness and spend a hosted round: refuse unknown values.
check_plant() {
  case $1 in
    ''|--plant-outbound|--plant-endpoint|--plant-expired) ;;
    *) echo "usage error: unknown plant '$1' (expected --plant-outbound, --plant-endpoint or --plant-expired)" >&2; exit 2 ;;
  esac
}
need_cryptography() {
  python3 -c 'import cryptography' 2>/dev/null || missing 'python3 module cryptography unavailable (the enterprise workload generates its key pair with it)'
}
if [[ ${1:-} == --workload ]]; then
  shift
  binary=$1; cassette=$2; out=$3; plant=${4:-}
  export HOME="$out/home" MAOS_HOME="$out/home/maos" XDG_DATA_HOME="$out/home/data"
  export XDG_CONFIG_HOME="$out/home/config" XDG_STATE_HOME="$out/home/state" XDG_RUNTIME_DIR="$out/home/runtime"
  export MAOS_INFERENCE_MODE=replay MAOS_REPLAY_CASSETTE="$cassette" MAOS_NOTIFY_DISABLE=1
  unset MAOS_ANTHROPIC_API_KEY MAOS_OPENAI_API_KEY ANTHROPIC_API_KEY OPENAI_API_KEY MAOS_OLLAMA_URL
  mkdir -p "$HOME" "$XDG_RUNTIME_DIR"
  chmod 700 "$XDG_RUNTIME_DIR"
  "$binary" init --plain
  python3 "$root/tests/air-gap-trace.py" rows "$MAOS_HOME/audit/transparency.sqlite" > "$out/before"
  if [[ $plant == --plant-outbound ]]; then
    python3 -c 'import socket; s=socket.socket(); s.settimeout(1); print("outbound plant"); rc=s.connect_ex(("198.51.100.1",443)); print(rc); s.close()'
  fi
  printf '@hello-spirit hello\n' | "$binary" shell --plain > "$out/session.log" 2>&1
  cat "$out/session.log"
  python3 "$root/tests/air-gap-trace.py" rows "$MAOS_HOME/audit/transparency.sqlite" > "$out/after"
  python3 - "$out" <<'PY'
import pathlib, sys
p = pathlib.Path(sys.argv[1])
assert int((p/'after').read_text()) > int((p/'before').read_text()), 'no new session TL entry'
assert 'Hello! I am the MAOS hello-spirit reference implementation.' in (p/'session.log').read_text(), 'missing replay response'
print('PASS: expected replay response and new Transparency Log entries')
PY
  exit 0
fi
if [[ ${1:-} == --enterprise-workload ]]; then
  # Story 23-6 (D-23-6-04 A): the enterprise posture set from local material only. The key pair is
  # generated here per run and never committed; the private key is never written to disk. The
  # assertion and the master key are files under the scratch directory, deleted before this
  # workload returns (the whole scratch directory is uploaded as the job artifact).
  shift
  binary=$1; cassette=$2; out=$3; plant=${4:-}
  check_plant "$plant"
  need_cryptography
  ent="$out/enterprise"
  export HOME="$ent/home" MAOS_HOME="$ent/home/maos" XDG_DATA_HOME="$ent/home/data"
  export XDG_CONFIG_HOME="$ent/home/config" XDG_STATE_HOME="$ent/home/state" XDG_RUNTIME_DIR="$ent/home/runtime"
  export MAOS_INFERENCE_MODE=replay MAOS_REPLAY_CASSETTE="$cassette" MAOS_NOTIFY_DISABLE=1
  unset MAOS_ANTHROPIC_API_KEY MAOS_OPENAI_API_KEY ANTHROPIC_API_KEY OPENAI_API_KEY MAOS_OLLAMA_URL
  unset MAOS_SSO_JWKS MAOS_SSO_ISSUERS MAOS_SSO_AUDIENCE MAOS_SSO_ASSERTION MAOS_SSO_ALGS MAOS_SSO_DISCOVERY_ISSUER
  unset MAOS_KMS_MASTER_KEY MAOS_KMS_ENDPOINT MAOS_KMS_ALLOW_PRIVATE MAOS_SIEM_FILE MAOS_AUDIT_KEY MAOS_REGISTRY_URI
  mkdir -p "$HOME" "$XDG_RUNTIME_DIR"
  chmod 700 "$XDG_RUNTIME_DIR" "$ent"
  "$binary" init --plain
  python3 "$root/tests/air-gap-trace.py" identity "$MAOS_HOME/audit/transparency.sqlite" > "$ent/identity-before"
  umask 077
  python3 - "$ent" "$plant" <<'PY'
import base64, json, os, pathlib, sys, time
from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.asymmetric.utils import decode_dss_signature
ent, plant = pathlib.Path(sys.argv[1]), sys.argv[2]
b64 = lambda raw: base64.urlsafe_b64encode(raw).rstrip(b'=').decode()
key = ec.generate_private_key(ec.SECP256R1())
numbers = key.public_key().public_numbers()
jwks = {'keys': [{'kty': 'EC', 'crv': 'P-256', 'use': 'sig', 'alg': 'ES256', 'kid': 'witness-key',
                  'x': b64(numbers.x.to_bytes(32, 'big')), 'y': b64(numbers.y.to_bytes(32, 'big'))}]}
now = int(time.time())
# Zero verifier leeway: iat = now - 5 s, exp = now + 600 s. The expired-assertion plant moves both back.
iat, exp = (now - 700, now - 100) if plant == '--plant-expired' else (now - 5, now + 600)
signing_input = '.'.join(b64(json.dumps(part, separators=(',', ':')).encode()) for part in (
    {'alg': 'ES256', 'typ': 'JWT', 'kid': 'witness-key'},
    {'iss': 'https://idp.witness.invalid', 'aud': 'maos-air-gap-witness', 'sub': 'witness-operator',
     'iat': iat, 'exp': exp}))
r, s = decode_dss_signature(key.sign(signing_input.encode(), ec.ECDSA(hashes.SHA256())))
for name, text in (('jwks.json', json.dumps(jwks)),
                   ('assertion.jwt', signing_input + '.' + b64(r.to_bytes(32, 'big') + s.to_bytes(32, 'big'))),
                   ('master.key', os.urandom(32).hex())):
    fd = os.open(ent / name, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, 'w') as handle:
        handle.write(text)
PY
  export MAOS_SSO_JWKS=$(<"$ent/jwks.json") MAOS_SSO_ISSUERS=https://idp.witness.invalid MAOS_SSO_AUDIENCE=maos-air-gap-witness
  export MAOS_SSO_ASSERTION=$(<"$ent/assertion.jwt") MAOS_SIEM_FILE="$ent/siem.log" MAOS_SECRETS_BACKEND=encrypted-file
  if [[ $plant == --plant-endpoint ]]; then
    # Plant: a public literal endpoint instead of the local key; the boot probe must attempt a connect.
    export MAOS_KMS_ENDPOINT=https://93.184.216.34
  else
    export MAOS_KMS_MASTER_KEY=$(<"$ent/master.key")
  fi
  secrets=("$MAOS_SSO_ASSERTION" "$(<"$ent/master.key")")
  rm -f "$ent/assertion.jwt" "$ent/master.key"
  rc=0
  MAOS_ONE_SHOT=hello-spirit "$binary" > "$ent/session.out" 2> "$ent/session.log" || rc=$?
  cat "$ent/session.log"
  for secret in "${secrets[@]}"; do
    ! grep -qF -- "$secret" "$ent/session.out" "$ent/session.log" "$ent/siem.log" 2>/dev/null || { echo 'FAIL: a secret reached an uploaded file' >&2; exit 1; }
  done
  python3 "$root/tests/air-gap-trace.py" identity "$MAOS_HOME/audit/transparency.sqlite" > "$ent/identity-after"
  if [[ $plant == --plant-endpoint ]]; then
    # Whatever the one-shot then does, none of the success assertions below applies; the trace
    # classifier run by the caller is the only judge, and it must see the connect attempt.
    echo "PLANT: --plant-endpoint; success assertions skipped, the trace classifier decides (rc=$rc)"
    exit 0
  fi
  python3 - "$ent" "$rc" <<'PY'
import pathlib, sys
p, rc = pathlib.Path(sys.argv[1]), int(sys.argv[2])
log = (p/'session.log').read_text()
assert 'sso=true, kms=true, siem=true' in log, 'posture line missing'
assert 'online adapters compiled:' in log and 'configured: none' in log, 'online-adapter posture line missing or an adapter variable set'
assert 'registry-fetch=disabled' in log, 'registry-fetch=disabled line missing'
# The kind-30 check comes before the exit status: under --plant-expired the mint is refused, the
# exit status is non-zero too, and the kind-30 counter is the check that must report it.
assert int((p/'identity-after').read_text()) > int((p/'identity-before').read_text()), 'no new kind-30 identity.asserted row'
assert rc == 0, f'enterprise one-shot exited {rc}'
print('PASS: enterprise posture booted from local material; identity.asserted row written')
PY
  exit 0
fi
if [[ ${1:-} == --both ]]; then
  # One namespace, one strace: the unchanged replay workload, then the enterprise workload (Story 23-6).
  shift
  binary=$1; cassette=$2; out=$3; plant=${4:-}
  bash "$0" --workload "$binary" "$cassette" "$out" "$plant"
  bash "$0" --enterprise-workload "$binary" "$cassette" "$out" "$plant"
  exit 0
fi
binary=${1:-$root/dist/maos-linux-amd64}
check_plant "${3:-}"
cassette="$root/crates/maos-journey-test/cassettes/j0/shell-intro.json"
for tool in unshare setpriv strace sudo python3; do command -v "$tool" >/dev/null || missing "$tool unavailable"; done
[[ -x $binary ]] || missing "executable $binary unavailable"
[[ -f $cassette ]] || missing "cassette unavailable"
need_cryptography
sudo -n unshare -n -- setpriv --reuid="$(id -u)" --regid="$(id -g)" --clear-groups true || missing 'network namespace privilege unavailable'
binary=$(realpath "$binary")
out=${2:-$(mktemp -d /tmp/maos-netns.XXXXXX)}
mkdir -p "$out"; out=$(realpath "$out")
# Only namespace creation is privileged. Tracer, canary and MAOS run as runner uid.
prefix=(sudo -n unshare -n -- setpriv --reuid="$(id -u)" --regid="$(id -g)" --clear-groups)
"${prefix[@]}" strace -f -yy -s 2048 -e trace=network,sendmmsg,io_uring_enter -o "$out/canary.trace" \
  python3 -c 'import socket; s=socket.socket(); s.settimeout(1); s.connect_ex(("198.51.100.1",443)); s.close()'
python3 "$root/tests/air-gap-trace.py" canary "$out/canary.trace"
wrc=0
"${prefix[@]}" strace -f -yy -s 2048 -e trace=network,sendmmsg,io_uring_enter -o "$out/workload.trace" \
  bash "$0" --both "$binary" "$cassette" "$out" "${3:-}" || wrc=$?
# The classifier runs whatever the workload did: a plant must be judged by the trace, and a workload
# failure is reported only after it.
python3 "$root/tests/air-gap-trace.py" workload "$out/workload.trace"
if [[ $wrc != 0 ]]; then echo "FAIL: a workload assertion failed (status $wrc); traces $out" >&2; exit "$wrc"; fi
echo "PASS: no outbound attempts in the witnessed replay session and enterprise posture workload; journal grew; traces $out"
