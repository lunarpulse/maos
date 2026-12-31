//! The Host's side of the shim: the wire both compile. The shim itself is `src/main.rs`; `maos-bin`'s build script
//! builds it statically and embeds it.

#![forbid(unsafe_code)]

pub mod wire;
