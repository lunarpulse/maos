//! Unit tests of story 36.6 that need no bundle on disk: the entry list, the binding, the scrub
//! series, the input kinds and the command's help text. The bundles the exporter writes are the
//! subject of `crates/maos-cli/tests/audit_replay_36_6.rs`.

mod binding;
mod help;
mod input;
mod series;
mod strict;
mod trace;
