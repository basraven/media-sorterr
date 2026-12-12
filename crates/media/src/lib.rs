//! Pure-Rust metadata, visual analysis, and enrichment adapters.

pub mod build;
pub mod filename_time;
pub mod geocode;
pub mod inference;
pub mod mp4;
pub mod probe;
pub mod visual;

pub use build::build_engine;
