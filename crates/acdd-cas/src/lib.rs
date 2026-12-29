//! Content-addressable chunk store, secret scrubbing, and CoW overlay engine for ACDD.

#![forbid(unsafe_code)]

pub mod blob;
pub mod digest;
pub mod error;
pub mod gc;
pub mod layout;
pub mod lease;
pub mod pin;
pub mod receipt;
pub mod scrub;
pub mod stream;

pub use blob::{BlobEntry, BlobStore, MaterializeMode, PutOutcome};
pub use digest::{CasContentClass, CasDigest, ScrubberVersion};
pub use error::CasError;
pub use gc::{GcEngine, GcPolicy, GcReport, ShredPolicy};
pub use layout::CasLayout;
pub use lease::{LeaseDir, LeaseId, LeaseMetadata, LeaseReapReport, LeaseReaper};
pub use pin::{PinEntry, PinKind, PinRegistry};
pub use receipt::{
    GateReceiptV1, ReceiptStore, TranscriptStreams, TranscriptTrack, GATE_RECEIPT_V1_SCHEMA,
};
pub use scrub::{StreamScrubber, CURRENT_SCRUBBER_VERSION};
pub use stream::{materialize_tail_chunks, LiveLogTailer, SealedStream, StreamMode, StreamSealer};
