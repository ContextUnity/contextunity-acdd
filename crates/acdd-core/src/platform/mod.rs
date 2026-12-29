//! OS and process primitives: file locks, system resources, trace context, and failpoints.

pub mod clock;
pub mod failpoint;
pub mod lock;
pub mod styx;
pub mod sys;
pub mod telemetry;
