# Ask of the owner of `crates/maos-registry` (for Main to route), from Epic 40 design v1.1.0

Written text only; no registry file is edited by E40's design. Both items were found by the independent review `FableReach` of E40 and **verified in the code on 2026-12-25**. Both are holes in today's registry client, not only in E40's design.

## 1. A yank list with no head is accepted (review finding 4; partly a hole)

* `YankList.head` is `Option<u64>` (`crates/maos-domain/src/ports/registry.rs:381-392`). The client and the poller refuse only a head **below** the cursor: `crates/maos-registry/src/client.rs:135-139` and `crates/maos-registry/src/yank.rs:123`. A list with `head: None` passes. The server's own handler refuses to omit it (`crates/maos-registry/src/handlers/yanks_since.rs:14-16`), so the client trusts a property the server enforces for itself.
* **Smallest fix** (a few lines, two files): refuse a list with `head: None` from every transport except explicit unsigned loopback development (`RegistryError::HeadMissing`), and refuse a head smaller than the last entry's sequence.
* **What it does not fix, and must not be described as fixing:** a registry that answers with a head equal to what it shows and omits the newest yanks is indistinguishable from no news. The dense-sequence check (`yank.rs:142-158`) catches a gap inside a batch, not a withheld suffix. Nothing external witnesses the feed. E40 states this as claim 40-r.f ("not detected") and its status says `answering`, never `clear`.

## 2. Replay of a signed yank under a new sequence (review finding 5; a hole)

* The signed yank authorization covers registry URI, nonce, lifetime, name, version, reason, origin, key, vetter id and issue time, **not the server's sequence** (`crates/maos-registry/src/yank_auth.rs:35-52`). `verify_entry` ignores expiry by design (`:1-2`, `:158-180`) and keeps no set of seen nonces. The poller's idempotence is the cursor (a sequence), and the policy's observed-set is in memory (`crates/maos-bin/src/yank_policy.rs`, `request_for_running`).
* A registry operator with no yank authority can re-serve the same signed entry under a new sequence after the operator released the hold at the door; after a restart the hold is re-imposed, and again after every release.
* **Smallest fix:** persist applied `(public_key, nonce)` beside the yank cursor (`save_cursor`) and ignore a repeat as `yank-replay` with one log row; have `quarantine-release` record the nonce of the hold it removes so a repeat after release is ignored too. A new signed yank (a new nonce) acts again, which is the registry's legitimate power.
* E40's slice 40.3 edits the same function (the policy path in `maos-bin`) and carries this fix itself if the registry owner has not landed it; landing it first removes the duplicate.

## Related, not an ask

`crates/maos-bin/src/quarantine.rs:6-7`: a CRL match is not a hold and `quarantine-release` cannot remove it. E40 therefore does not offer `auto_revoke` as a binding effect.
