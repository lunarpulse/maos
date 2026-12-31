//! Hosting an agent that is not a MAOS Spirit (Epic 38): the `container` form and the ACP Worker.
pub mod config;
#[cfg(feature = "network")]
pub mod gate;
#[cfg(feature = "network")]
pub mod operation_gate;
