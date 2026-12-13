use std::path::{Path, PathBuf};

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::config::InferenceDevice;
use crate::types::{GeoPoint, MediaKind, MediaMetadata, Place, ValueSource, VisualLabel};

#[derive(Debug, Clone, Default)]
pub struct ProbeResult {
    pub metadata: MediaMetadata,
    pub warnings: Vec<String>,
    pub capture_time_source: ValueSource,
    pub gps_source: ValueSource,
    pub device_source: ValueSource,
    /// Offset derived from the difference between a filename local time and a UTC
    /// container timestamp (e.g. QuickTime). Not embedded metadata.
    pub derived_utc_offset_minutes: Option<i32>,
}

/// Format-specific metadata reader. Implementations must be read-only and must
/// not depend on network access. Failures should be per-file, not fatal.
#[async_trait]
pub trait MediaProbe: Send + Sync {
    fn name(&self) -> &'static str;

    async fn probe(&self, path: &Path, kind_hint: MediaKind) -> Result<ProbeResult>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisualInput {
    pub id: String,
    pub path: PathBuf,
    pub kind: MediaKind,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VisualFeatures {
    pub brightness: f32,
    pub saturation: f32,
    pub warmth: f32,
    pub green_ratio: f32,
    pub edge_density: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VisualResult {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perceptual_hash: Option<String>,
    pub labels: Vec<VisualLabel>,
    pub features: Option<VisualFeatures>,
    /// Compact 4x4 YCbCr scene layout. Optional so remote workers can adopt it
    /// without breaking older clients.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signature: Vec<f32>,
    /// L2-normalized semantic embedding from an ONNX/remote model, if available.
    /// Used for content grouping and archive-label matching.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embedding: Vec<f32>,
    pub confidence: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl VisualResult {
    pub fn failed(id: impl Into<String>, error: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            error: Some(error.into()),
            ..Default::default()
        }
    }
}

/// Visual analysis backend. `LocalHeuristic` is the CPU default; `RemoteWorker`
/// is an HTTP client for a future GPU node. `device()` advertises where the
/// work actually runs; the planner records it and warns on CPU fallback.
#[async_trait]
pub trait InferenceBackend: Send + Sync {
    fn name(&self) -> &'static str;

    fn device(&self) -> InferenceDevice;

    /// Whether this backend is expected to produce useful results. A remote
    /// worker that is unreachable is still "available" until the call fails.
    fn available(&self) -> bool {
        true
    }

    /// Whether `analyze` can return semantic embeddings. Archive-label learning
    /// uses this to avoid scanning the archive with a signature-only backend.
    fn supports_embeddings(&self) -> bool {
        false
    }

    async fn analyze(&self, inputs: &[VisualInput]) -> Result<Vec<VisualResult>>;
}

/// Optional reverse geocoder. Implementations must be best-effort: a failure is
/// logged and the plan proceeds without a place name.
#[async_trait]
pub trait Geocoder: Send + Sync {
    fn name(&self) -> &'static str;

    async fn reverse(&self, point: &GeoPoint) -> Result<Option<Place>>;
}
