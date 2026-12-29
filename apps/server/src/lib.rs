//! GateOS server library: modules and platform wiring exposed for
//! integration tests and the binary.

pub mod app_state;
pub mod bootstrap;
pub mod config;
pub mod modules;
pub mod platform;
#[cfg(feature = "standalone")]
pub mod standalone;
