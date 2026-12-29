//! Pure run closure digests, metrics rollups, typed taps, and Prometheus 0.0.4 exposition formatting.

pub mod digest;
pub mod metrics;
pub mod taps;

#[cfg(test)]
mod tests;

pub use digest::build_completed_run_digest;
pub use metrics::PrometheusText;
#[cfg(feature = "store-sqlite")]
pub use taps::EventLogOutboxTap;
pub use taps::{
    ActiveClaimSnapshot, OutboxTap, TelemetryTap, TraceEventKind, TraceRecord,
    STATE_SNAPSHOT_SCHEMA_VERSION,
};
