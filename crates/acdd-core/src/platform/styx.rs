//! Cooperative shutdown cancellation handle shared across blocking waits and subprocess loops.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// Cloneable cooperative cancellation token backed by an `Arc<AtomicBool>`.
#[derive(Debug, Clone, Default)]
pub struct ShutdownToken(Arc<AtomicBool>);

impl ShutdownToken {
    /// Create a new uncancelled shutdown token.
    pub fn new() -> Self {
        Self::default()
    }

    /// Signal cooperative cancellation to all clones sharing this token.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Return whether cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
