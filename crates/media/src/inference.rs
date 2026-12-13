use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use media_sorterr_core::config::{InferenceConfig, InferenceDevice};
use media_sorterr_core::traits::{InferenceBackend, VisualFeatures, VisualInput, VisualResult};

use crate::visual::{analyze_image, analyze_video};

/// CPU visual backend: resize, colour/edge heuristics, 64-bit dHash, and a
/// compact scene signature. Videos use an optional `ffmpeg` keyframe when
/// `video_frames > 0`.
#[derive(Debug, Clone)]
pub struct LocalHeuristic {
    max_pixels: u64,
    visual_enabled: bool,
    video_frames: usize,
}

impl LocalHeuristic {
    pub fn new(max_pixels: u64, visual_enabled: bool, video_frames: usize) -> Self {
        Self {
            max_pixels,
            visual_enabled,
            video_frames,
        }
    }
}

#[async_trait]
impl InferenceBackend for LocalHeuristic {
    fn name(&self) -> &'static str {
        "local-heuristic"
    }

    fn device(&self) -> InferenceDevice {
        InferenceDevice::Cpu
    }

    async fn analyze(&self, inputs: &[VisualInput]) -> Result<Vec<VisualResult>> {
        let mut out = Vec::with_capacity(inputs.len());
        for input in inputs {
            let path = input.path.clone();
            let id = input.id.clone();
            let max_pixels = self.max_pixels;
            let want_labels = self.visual_enabled;
            let video_frames = self.video_frames;
            let kind = input.kind;
            let result = tokio::task::spawn_blocking(move || {
                if kind == media_sorterr_core::types::MediaKind::Video {
                    analyze_video(&path, max_pixels, want_labels, video_frames)
                } else {
                    analyze_image(&path, max_pixels, want_labels)
                }
            })
            .await
            .context("visual analysis task failed")?;
            match result {
                Ok(analysis) => out.push(VisualResult {
                    id,
                    perceptual_hash: analysis.perceptual_hash,
                    labels: analysis.labels,
                    features: Some(VisualFeatures {
                        brightness: analysis.features.brightness,
                        saturation: analysis.features.saturation,
                        warmth: analysis.features.warmth,
                        green_ratio: analysis.features.green_ratio,
                        edge_density: analysis.features.edge_density,
                    }),
                    signature: analysis.signature,
                    embedding: analysis.embedding,
                    confidence: analysis.confidence,
                    error: None,
                }),
                Err(err) => out.push(VisualResult::failed(id, format!("{err:#}"))),
            }
        }
        Ok(out)
    }
}

/// HTTP client for a future GPU worker. The worker is expected to share the
/// landing/archive storage; only paths and ids are sent. The request/response
/// schema is versioned so a worker can evolve independently.
#[derive(Debug, Clone)]
pub struct RemoteWorker {
    endpoint: String,
    api_key: Option<String>,
    device: InferenceDevice,
    client: reqwest::Client,
}

impl RemoteWorker {
    pub fn new(config: &InferenceConfig) -> Result<Self> {
        let mut endpoint = config.remote_url.trim().trim_end_matches('/').to_string();
        if endpoint.is_empty() {
            bail!("inference.backend=remote requires inference.remote_url");
        }
        if !endpoint.ends_with("/v1/analyze") {
            endpoint.push_str("/v1/analyze");
        }
        let api_key = std::env::var(&config.remote_api_key_env)
            .ok()
            .filter(|s| !s.is_empty());
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(config.remote_timeout_secs.max(5)))
            .build()
            .context("build HTTP client")?;
        Ok(Self {
            endpoint,
            api_key,
            device: match config.device {
                InferenceDevice::Auto | InferenceDevice::Gpu => InferenceDevice::Gpu,
                InferenceDevice::Cpu => InferenceDevice::Cpu,
            },
            client,
        })
    }
}

#[derive(serde::Serialize)]
struct RemoteRequest<'a> {
    version: u32,
    items: &'a [VisualInput],
}

#[derive(serde::Deserialize)]
struct RemoteResponse {
    #[serde(default)]
    results: Vec<VisualResult>,
    #[serde(default)]
    error: Option<String>,
}

#[async_trait]
impl InferenceBackend for RemoteWorker {
    fn name(&self) -> &'static str {
        "remote-worker"
    }

    fn device(&self) -> InferenceDevice {
        self.device
    }

    fn supports_embeddings(&self) -> bool {
        true
    }

    async fn analyze(&self, inputs: &[VisualInput]) -> Result<Vec<VisualResult>> {
        let request = RemoteRequest {
            version: 1,
            items: inputs,
        };
        let mut builder = self.client.post(&self.endpoint).json(&request);
        if let Some(key) = &self.api_key {
            builder = builder.bearer_auth(key);
        }
        let response = builder.send().await.context("remote worker request")?;
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if !status.is_success() {
            bail!("remote worker returned {status}: {body}");
        }
        let parsed: RemoteResponse =
            serde_json::from_str(&body).context("parse remote worker response")?;
        if let Some(error) = parsed.error {
            bail!("remote worker error: {error}");
        }
        Ok(parsed.results)
    }
}

/// Derive a backend from configuration.
pub fn backend_from_config(
    config: &InferenceConfig,
) -> Result<std::sync::Arc<dyn InferenceBackend>> {
    match config.backend {
        media_sorterr_core::config::InferenceBackendKind::Local => {
            if config.device == InferenceDevice::Gpu {
                tracing::warn!(
                    "inference.device=gpu requested with the local heuristic backend; \
                     running on CPU (use inference.backend=onnx or remote)"
                );
            }
            Ok(std::sync::Arc::new(LocalHeuristic::new(
                config.max_image_pixels,
                config.visual_analysis,
                config.video_frames,
            )))
        }
        media_sorterr_core::config::InferenceBackendKind::Onnx => {
            #[cfg(feature = "onnx")]
            {
                Ok(std::sync::Arc::new(crate::onnx::OnnxBackend::new(config)?))
            }
            #[cfg(not(feature = "onnx"))]
            {
                tracing::warn!(
                    "inference.backend=onnx but this build lacks the onnx feature; \
                     using local heuristics"
                );
                Ok(std::sync::Arc::new(LocalHeuristic::new(
                    config.max_image_pixels,
                    config.visual_analysis,
                    config.video_frames,
                )))
            }
        }
        media_sorterr_core::config::InferenceBackendKind::Remote => {
            Ok(std::sync::Arc::new(RemoteWorker::new(config)?))
        }
    }
}

/// Helper for archive scans that only need a filename's hash without image labels.
#[allow(dead_code)]
pub fn dhash_only(path: &Path, max_pixels: u64) -> Result<Option<String>> {
    let path: PathBuf = path.to_path_buf();
    let analysis = analyze_image(&path, max_pixels, false)?;
    Ok(analysis.perceptual_hash)
}
