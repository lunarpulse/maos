# Image digest reproduction (first acceptance of the corpus work)

Built with `image/build.sh`.

| Build | podman | manifest digest | layer diff ids |
|---|---|---|---|
| clean GitHub-hosted runner 1 (run 52494054746) | 5.7.0 | `sha256:5bc2761f3de2b7d9027843bca9ae9b7efd9619097c05401bb19ce1e4299bd47c` | `6b07eaf2…`, `60eeebf5…`, `143d3bb6…` |
| clean GitHub-hosted runner 2 (same run) | 5.7.0 | the same | the same |
| operator machine | pending | pending | pending |

The row is a draft until the operator's build is recorded here. If it differs, OD-5 is asked before the freeze.
