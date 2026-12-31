//! Local NDJSON stdio channel supervisor and wire protocol.

pub mod protocol;
mod supervisor;

pub use protocol::{BackoffPolicy, InboundFrame, OutboundFrame};
pub use supervisor::{ChannelSupervisor, InboundDispatchSink};
