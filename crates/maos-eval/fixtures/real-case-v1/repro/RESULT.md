# Image digest reproduction (first acceptance of the corpus work)

Built with `image/build.sh`; the value is the manifest digest of `RepoDigests`, the one T3 compares.

| Build | podman | manifest digest | layer diff ids |
|---|---|---|---|
| clean GitHub-hosted runner 1 (run 52613209555) | 5.7.0 | `sha256:9935487d11685bc70da8f8748292c4d707f14536c50739073fdd116a02cd36f9` | `6b07eaf2…`, `60eeebf5…`, `143d3bb6…` |
| clean GitHub-hosted runner 2 (same run) | 5.7.0 | the same | the same |
| `quay.io/podman/stable:v5.4.2` on a runner (same run) | 5.4.2 | the same | the same |
| operator machine | pending | pending | pending |

The first recipe did not reproduce across podman versions (run 52612961425: `5bc2761f…` under 5.7.0, `42ec202d…` under 5.4.2, identical layers). The difference was builder-written metadata only: the wording of the config's `history` entries and a `created` manifest annotation one version adds and the other does not. The recipe now omits history and sets the annotation.

The row is a draft until the operator's build is recorded here. If it differs, OD-5 is asked before the freeze.
