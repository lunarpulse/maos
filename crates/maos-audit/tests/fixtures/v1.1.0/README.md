# v1.1.0 audit bundle fixture

`audit-bundle.json` is a sealed-export bundle written by the **v1.1.0** release binaries
(tag `v1.1.0`, commit `f9d3a8b9bce4e7a87f7dc4b8770aaa849906dbef`), and `exporter.pub` is the
hex public key of the exporter that signed it. Story 35.8 (D-35.8-15 A) commits it so that
"an audit bundle issued by v1.1 still verifies" is checked against a real v1.1 artifact by
`tests/v1_1_bundle_35_8.rs`, with the verifier of the tree under test.

How it was made (the tag exported with `git archive`, built offline in a separate target
directory; the signing key is a throwaway generated for this one export and is not kept):

```text
maosctl audit keygen --output <key>                       # v1.1.0 maosctl
maos run crates/maos-bin/tests/fixtures/boot_loud_unlisted_halt_manifest.toml --once   # v1.1.0 maos, empty MAOS_HOME
maosctl audit sealed-export --audit-key <key> --output audit-bundle.json               # v1.1.0 maosctl
```

The bundle holds 12 log entries of that one boot. It carries no region and no host tag.
