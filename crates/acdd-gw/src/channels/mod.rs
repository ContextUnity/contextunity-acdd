//! Local NDJSON stdio channel supervisor, route dispatcher, and heartbeat scheduler.

pub mod protocol;
pub mod router;
pub mod scheduler;
mod supervisor;

pub use protocol::{BackoffPolicy, InboundFrame, OutboundFrame};
pub use router::{RouteDispatcher, RoutePolicy};
pub use scheduler::HeartbeatScheduler;
pub use supervisor::{ChannelSupervisor, InboundDispatchSink};
