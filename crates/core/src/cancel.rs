//! Cooperative cancellation for long-running plans and transfers.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::Result;

/// Human-readable error used when a job stops because the user cancelled it.
pub const CANCELLED_MESSAGE: &str = "cancelled by user";

/// Shared cancellation flag. Cloneable; every clone observes the same state.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// Request cancellation. Safe to call from any thread.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

/// `Ok(())` unless cancellation was requested.
pub fn check(token: &CancelToken) -> Result<()> {
    if token.is_cancelled() {
        anyhow::bail!(CANCELLED_MESSAGE);
    }
    Ok(())
}
