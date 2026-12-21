//! RAGEFLOW Core: hardware checks, isolated VODKA runs, telemetry ingest,
//! benchmark statistics and run comparison.
//!
//! Nothing here modifies a VODKA installation, game files, saves or caches.
//! Every metric that cannot be measured reliably is reported as unavailable.

pub mod compare;
pub mod export;
pub mod hwinfo;
pub mod ingest;
pub mod install;
pub mod measured;
pub mod optimize;
pub mod profile;
pub mod report;
pub mod runner;
pub mod runtime;
pub mod scenario;
pub mod session;
pub mod stats;
pub mod store;
pub mod sysmon;
pub mod telemetry;
pub mod time;

#[cfg(test)]
pub(crate) mod testutil;

pub use measured::Measured;
