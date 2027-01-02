//! Hosting an agent that is not a MAOS Spirit (Epic 38): the `container` form and the ACP Worker.
#[cfg(all(feature = "network", unix))]
pub mod acp;
#[cfg(all(feature = "network", unix))]
pub mod boot;
pub mod config;
#[cfg(all(feature = "network", unix))]
pub mod files;
#[cfg(feature = "network")]
pub mod gate;
#[cfg(all(feature = "network", unix))]
pub mod launch;
#[cfg(feature = "network")]
pub mod operation_gate;
#[cfg(all(feature = "network", unix))]
pub mod session;
#[cfg(all(feature = "network", unix))]
pub mod stop;
