//! Core domain, configuration, planning, and execution for media-sorterr.
//!
//! This crate has no HTTP or UI dependencies. Safety invariants live here:
//! read-only analysis, the approval gate, root-confined path building, atomic
//! state, verified transfers, and rollback records.

pub mod archive;
pub mod archive_learning;
pub mod cancel;
pub mod cluster;
pub mod config;
pub mod error;
pub mod executor;
pub mod hash;
pub mod localization;
pub mod pathfmt;
pub mod planner;
pub mod scanner;
pub mod settling;
pub mod signature;
pub mod store;
pub mod traits;
pub mod types;

pub use cancel::CancelToken;
pub use config::Config;
pub use error::{Error, Result};
pub use types::*;
