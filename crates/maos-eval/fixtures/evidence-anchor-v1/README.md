# evidence-anchor-v1

The golden set of Epic 37 (story 37.0): cosignature vectors, witness wire and Host scenarios, offline-file and
verifier cases, algorithm-downgrade, inclusion-proof, hostile and air-gap cases. It is frozen before any code of
stories 37.1 to 37.11. A correction is a new version directory and a new register row.

## How it was made

`generate.py` (standard library only) writes everything under `inputs/cases/`, `expected/` and `manifest.json`.
It imports the frozen E36 generator as a library. Its three case slices were each written by a fresh model context
(role: Murat, test architect) that was given `contract.yaml` v1.1.0, the public C2SP texts and the E36 generator,
and no MAOS product code; the context that integrated them added only the E36 pins, the limit flags of two hostile
cases and the second-implementation check. Stories 37.6 and 37.7 are to be built by neither.

    python3 generate.py --check            regenerate in memory and compare every byte
    python3 generate.py --requests FILE    list the ML-DSA-44 signatures the cases need

Three files under `inputs/crypto/` are made outside and kept byte for byte (Ed25519 is computed by the generator):

| File | Made by |
|---|---|
| `mldsa-captured.json` | Go 1.27.5 `crypto/mldsa`, `SignDeterministic`, over the generator's messages and seeds |
| `acvp-ml-dsa-44-sigver.json` | NIST ACVP-Server `3adf0837732eab0f801b387692b2db2166687208`, ML-DSA-44 external pure sigVer |
| `second-implementation.json` | `torchwood` v0.11.0 on every cosignature and key-id vector; `crypto/mldsa` on the ACVP tests |

`generate.py --check` fails when a recorded verdict disagrees with an expected one or judged other bytes.

## E36 pin

`manifest.json` `e36_fixture` holds the tree digest of `evidence-core-v1` and, at the E36 exit commit
`53b10f88bf392b7734be410c7f196a5342ebe1e6` (PR #81, the merge that carries story 36.5), the sha256 of `verify.py`
and of `crates/maos-tlog/src/note.rs`. The old verifier is obtained with `git show` of that commit and checked
against the digest; no second copy of E36's fixture exists.

## Specification texts read

sha256 of the markdown of `github.com/C2SP/C2SP` at the named tag (`main` at
`036496465e60816d209d67dbf550e5f3d7c79d81` for the two untagged texts):

| Text | sha256 |
|---|---|
| signed-note v1.1.0 | `bd9bf002294385e0cf3c79aac74b193a3831ccc7b32073fb00baa727653816ae` |
| tlog-cosignature v1.1.0 | `9cf3f0ef2690319697fcbb4d1e823b593d90a1769912fdcb859ab89a3f924fbe` |
| tlog-witness v1.1.0 | `c9eaf9f403f0e8b3e61229d19f174022b9d80a3851c8c008bfc0ca9ee1180b89` |
| tlog-witness v1.0.0 | `f232cc957b588b9a6e5f5bfda49be83f05eb2402f93979e56c1c662f524ad9a5` |
| tlog-checkpoint v1.1.0 | `528317ad4dabb0568a1c20728b74fdab6fbad99749cc2fb089e8fe92c8ddf00e` |
| tlog-policy | `2a8745ba91627d976ff2922f18c29a1ecd3567a03107749d5ae164cc5825bbd3` |
| tlog-proof | `2b46a3a156ddb477fd88091bdb83b984135d9c42cba53cbed867d13d99afd5e8` |

### tlog-witness v1.0.0 to v1.1.0

- The same size with another root is 422; it was 409.
- A size-zero checkpoint must carry the empty tree's root, and a proof with old size zero must be empty: else 422.
- 403 also covers a line whose name and key id match a trusted key and whose signature fails.
- Base64 must be canonical and padded, and decoders must reject anything else.
- Witnesses should sign with ML-DSA-44.
- A new optional `sign-subtree` call; the monitoring API is no longer a placeholder section.
- The request body of `add-checkpoint` is unchanged.

## Choices the contract did not determine

The expected files fix these. They are the authors' readings, not rulings.

- A failing cosignature line that leaves the quorum unmet reports both `witness_quorum` and `witness_signature`;
  a wrong payload length reports `format` and `witness_quorum`.
- `witness` is `not externally witnessed` for exit 2, for `quorum none` and for `witness_stale`; it stays
  `externally witnessed` when the head meets the quorum and another check fails.
- The quorum is judged on the head: a cosigned earlier note does not satisfy it.
- A 200 answer with no usable line is state `rejected`, code `witness_bad_response`; a body over 65536 bytes is
  refused whole.
- A 422 is retried once with the same request; a step of the backoff is one attempt of up to two POSTs.
- `cosigned_size` of a never-cosigned witness is null; a clock skew of 300 s is not skew, 301 s is.
- No journal row for `rate_limited` or `rejected`.
- An inclusion proof that does not bind takes E36's class for a root the rows do not hash to; `leaf_hash` is the
  RFC 6962 leaf node; a proof of a scrubbed row exits 0; a gap record is `format`.
- A stripped v2 manifest entry is `expiry_unrecorded`, not `policy_downgrade`.
- Air-gap build with witnesses configured: no client, no worker; whether boot should refuse is open.
