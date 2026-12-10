//! Epic 29 (residual closure) — the single hermetic exit.
//! `cargo test --locked --offline -p maos-bin --test residual_closure_29`.
//!
//! Thin root: each story owns one module file under `residual_closure_29/` and registers it
//! here with a `#[path]` line, following the `operator_plane_24` convention. No placeholder
//! tests live in this file and no module calls Cargo.
#![forbid(unsafe_code)]

#[path = "residual_closure_29/verification_set_29_4.rs"]
mod verification_set_29_4;

#[path = "residual_closure_29/re_review_29_5.rs"]
mod re_review_29_5;

#[path = "residual_closure_29/frozen_packet_hygiene_29_2.rs"]
mod frozen_packet_hygiene_29_2;

#[path = "residual_closure_29/ollama_receipt_29_1.rs"]
mod ollama_receipt_29_1;

#[path = "residual_closure_29/egress_metering_29_3.rs"]
mod egress_metering_29_3;

#[path = "residual_closure_29/air_gap_build_29_6.rs"]
mod air_gap_build_29_6;
