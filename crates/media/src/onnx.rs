//! Optional local ONNX inference backend.
//!
//! This module is compiled only with the `onnx` feature. It uses `tract-onnx`,
//! a pure-Rust runtime, so the default release binaries stay dependency-free.
//! The backend supports two common model shapes:
//!
//! * classification: output length matches `inference.onnx_labels_path`
//! * embedding: any other output length, used for semantic grouping and
//!   zero-shot prompt matching
//!
//! GPU execution providers are intentionally left to the remote worker. The
//! local backend is CPU-only and reports that honestly.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView};
use media_sorterr_core::config::{InferenceConfig, InferenceDevice};
use media_sorterr_core::traits::{InferenceBackend, VisualInput, VisualResult};
use media_sorterr_core::types::{MediaKind, VisualLabel};
use serde::Deserialize;
use tract_onnx::prelude::*;
use tract_onnx::tract_hir::infer::Factoid;

use crate::visual::{
    analyze_decoded, decode_bounded, merge_frame_analyses, video_frame_images, VisualAnalysis,
};

/// Bundled zero-shot prompts for OpenAI CLIP ViT-B/32 (512-dimensional
/// embeddings). The image encoder is embedded below, so an `onnx` build is
/// self-contained.
const BUNDLED_PROMPTS: &str = include_str!("../assets/clip_vit_b32_prompts.json");

/// Embedded CLIP ViT-B/32 image encoder (int8). Keeping this in the binary is a
/// deliberate design rule: semantic analysis must not depend on a loose model
/// file or a runtime download. `inference.onnx_model_path` can still point at a
/// custom model.
const EMBEDDED_MODEL: &[u8] = include_bytes!("../assets/clip_vit_b32_vision_int8.onnx");

#[derive(Debug, Clone, Deserialize)]
struct PromptEntry {
    #[serde(alias = "prompt")]
    label: String,
    embedding: Vec<f32>,
}

pub struct OnnxBackend {
    model: OnnxModel,
}

#[derive(Clone)]
struct OnnxModel {
    model: Arc<TypedRunnableModel>,
    input_height: usize,
    input_width: usize,
    output_len: usize,
    max_pixels: u64,
    video_frames: usize,
    mean: [f32; 3],
    std: [f32; 3],
    resize_shortest: u32,
    top_k: usize,
    semantic_min_similarity: f32,
    semantic_logit_scale: f32,
    labels: Option<Arc<Vec<String>>>,
    prompts: Option<Arc<Vec<PromptEntry>>>,
}

impl OnnxBackend {
    pub fn new(config: &InferenceConfig) -> Result<Self> {
        if config.device == InferenceDevice::Gpu {
            tracing::warn!(
                "the local ONNX backend is CPU-only; set inference.backend=remote for a GPU worker"
            );
        }
        let external_path = config.onnx_model_path.trim();
        let (model, input_height, input_width, output_len) = if external_path.is_empty() {
            tracing::info!("using embedded CLIP ViT-B/32 image encoder");
            // tract's in-memory loader behaves differently from the file loader for
            // this quantized graph, so materialize the embedded bytes once in a
            // versioned temp cache and load them through the normal path. The
            // binary remains the source of truth; no model download is involved.
            let cache = std::env::temp_dir().join("media-sorterr-clip-vit-b32-int8-v1.onnx");
            let expected = EMBEDDED_MODEL.len() as u64;
            let current = std::fs::metadata(&cache).map(|m| m.len()).unwrap_or(0);
            if current != expected {
                let tmp = cache.with_extension(format!("tmp-{}", std::process::id()));
                std::fs::write(&tmp, EMBEDDED_MODEL)
                    .with_context(|| format!("write embedded model cache {}", tmp.display()))?;
                std::fs::rename(&tmp, &cache)
                    .with_context(|| format!("install embedded model cache {}", cache.display()))?;
            }
            let mut model = tract_onnx::onnx()
                .with_ignore_value_info(true)
                .with_ignore_output_shapes(true)
                .model_for_path(&cache)
                .context("load embedded ONNX model")?;
            model.set_input_fact(
                0,
                InferenceFact::dt_shape(f32::datum_type(), tvec!(1, 3, 224, 224)),
            )?;
            let typed = model.into_typed().context("type embedded ONNX model")?;
            let symbols = bind_symbols(&typed, 224, 224);
            let model = typed
                .set_symbols(&symbols)
                .context("bind embedded ONNX symbols")?
                .into_runnable()
                .context("prepare embedded ONNX model")?;
            (model, 224usize, 224usize, 512usize)
        } else {
            let path = Path::new(external_path);
            let mut model = tract_onnx::onnx()
                .with_ignore_value_info(true)
                .with_ignore_output_shapes(true)
                .model_for_path(path)
                .with_context(|| format!("load ONNX model {}", path.display()))?;
            let input = *model.inputs.first().context("ONNX model has no inputs")?;
            let input_fact = model
                .outlet_fact(input)
                .context("inspect ONNX input shape")?;
            let input_height = dim_at(input_fact, 2).unwrap_or(224);
            let input_width = dim_at(input_fact, 3).unwrap_or(224);
            let output = *model.outputs.first().context("ONNX model has no outputs")?;
            let output_fact = model
                .outlet_fact(output)
                .context("inspect ONNX output shape")?;
            let output_len = last_dim(output_fact).unwrap_or(config.onnx_output_size);
            if output_len == 0 {
                bail!("could not determine ONNX output size; set inference.onnx_output_size");
            }
            model.set_input_fact(
                0,
                InferenceFact::dt_shape(f32::datum_type(), tvec!(1, 3, input_height, input_width)),
            )?;
            let typed = model.into_typed().context("type ONNX model")?;
            let symbols = bind_symbols(&typed, input_height, input_width);
            let model = typed
                .set_symbols(&symbols)
                .context("bind ONNX symbols")?
                .into_runnable()
                .context("prepare ONNX model")?;
            (model, input_height, input_width, output_len)
        };

        let labels = load_labels(&config.onnx_labels_path, output_len)?;
        let prompts = load_prompts(&config.semantic_prompts_path, output_len)?;
        if labels.is_none() && prompts.is_none() && output_len > 512 {
            tracing::warn!(
                "ONNX model output is {output_len}-dimensional and no labels or prompts were \
                 configured; it will be used for grouping only"
            );
        }
        Ok(Self {
            model: OnnxModel {
                model,
                input_height,
                input_width,
                output_len,
                max_pixels: config.max_image_pixels,
                video_frames: config.video_frames,
                mean: config.onnx_mean,
                std: config.onnx_std,
                resize_shortest: config.onnx_resize_shortest,
                top_k: config.onnx_top_k.clamp(1, 20),
                semantic_min_similarity: config.semantic_min_similarity.clamp(0.0, 1.0),
                semantic_logit_scale: config.semantic_logit_scale.max(1.0),
                labels: labels.map(Arc::new),
                prompts: prompts.map(Arc::new),
            },
        })
    }
}

impl OnnxModel {
    fn analyze_one(&self, image: &DynamicImage) -> Result<VisualAnalysis> {
        let mut analysis = analyze_decoded(image, false);
        let tensor = preprocess(
            image,
            self.input_height,
            self.input_width,
            self.resize_shortest,
            self.mean,
            self.std,
        )?;
        let result = self
            .model
            .run(tvec!(tensor.into_tensor().into()))
            .context("run ONNX model")?;
        let output = result
            .first()
            .context("ONNX model returned no output")?
            .to_plain_array_view::<f32>()
            .context("read ONNX output")?;
        if output.len() != self.output_len {
            bail!(
                "ONNX output size changed from {} to {}",
                self.output_len,
                output.len()
            );
        }
        let values: Vec<f32> = output.iter().copied().collect();
        let embedding = l2_normalize(&values);
        let mut labels = Vec::new();
        if let Some(class_labels) = &self.labels {
            if class_labels.len() == values.len() {
                labels.extend(top_class_labels(&values, class_labels, self.top_k));
            }
        }
        if let Some(prompts) = &self.prompts {
            labels.extend(prompt_labels(
                &embedding,
                prompts,
                self.top_k,
                self.semantic_min_similarity,
                self.semantic_logit_scale,
            ));
        }
        labels.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut seen = std::collections::BTreeSet::new();
        labels.retain(|label| seen.insert(label.label.clone()));
        labels.truncate(self.top_k);
        if !labels.is_empty() {
            analysis.confidence = labels.first().map(|label| label.score).unwrap_or(0.5);
            analysis.labels = labels;
        } else if !embedding.is_empty() {
            analysis.confidence = 0.4;
        }
        analysis.embedding = embedding;
        Ok(analysis)
    }
}

#[async_trait]
impl InferenceBackend for OnnxBackend {
    fn name(&self) -> &'static str {
        "onnx"
    }

    fn device(&self) -> InferenceDevice {
        InferenceDevice::Cpu
    }

    fn supports_embeddings(&self) -> bool {
        true
    }

    async fn analyze(&self, inputs: &[VisualInput]) -> Result<Vec<VisualResult>> {
        let mut out = Vec::with_capacity(inputs.len());
        for input in inputs {
            let model = self.model.clone();
            let path = input.path.clone();
            let id = input.id.clone();
            let kind = input.kind;
            let result = tokio::task::spawn_blocking(move || match kind {
                MediaKind::Video if model.video_frames > 0 => {
                    let images = video_frame_images(&path, model.max_pixels, model.video_frames)?;
                    let analyses: Result<Vec<_>> = images
                        .iter()
                        .map(|image| model.analyze_one(image))
                        .collect();
                    Ok(merge_frame_analyses(analyses?))
                }
                MediaKind::Video => {
                    bail!("video frame analysis is disabled; set inference.video_frames > 0")
                }
                _ => {
                    let image = decode_bounded(&path, model.max_pixels)?;
                    model.analyze_one(&image)
                }
            })
            .await
            .context("ONNX analysis task failed")?;
            match result {
                Ok(analysis) => out.push(VisualResult {
                    id,
                    perceptual_hash: analysis.perceptual_hash,
                    labels: analysis.labels,
                    features: Some(media_sorterr_core::traits::VisualFeatures {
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

fn dim_at(fact: &tract_onnx::prelude::InferenceFact, index: usize) -> Option<usize> {
    fact.shape
        .dims()
        .nth(index)?
        .concretize()?
        .as_i64()
        .and_then(|value| usize::try_from(value).ok())
        .filter(|value| *value > 0)
}

fn last_dim(fact: &tract_onnx::prelude::InferenceFact) -> Option<usize> {
    fact.shape
        .dims()
        .last()?
        .concretize()?
        .as_i64()
        .and_then(|value| usize::try_from(value).ok())
        .filter(|value| *value > 0)
}

fn bind_symbols(
    typed: &TypedModel,
    height: usize,
    width: usize,
) -> std::collections::HashMap<Symbol, TDim> {
    let mut symbols = std::collections::HashMap::new();
    for symbol in typed.symbols.all_symbols() {
        let name = symbol.to_string();
        let value = if name.contains("batch") {
            1
        } else if name.contains("channel") {
            3
        } else if name.contains("height") {
            height
        } else if name.contains("width") {
            width
        } else {
            continue;
        };
        symbols.insert(symbol, TDim::Val(value as i64));
    }
    symbols
}

fn preprocess(
    image: &DynamicImage,
    input_height: usize,
    input_width: usize,
    resize_shortest: u32,
    mean: [f32; 3],
    std: [f32; 3],
) -> Result<tract_ndarray::Array4<f32>> {
    let (source_width, source_height) = image.dimensions();
    if source_width == 0 || source_height == 0 {
        bail!("cannot analyze an empty image");
    }
    let shortest = if resize_shortest == 0 {
        input_height.max(input_width) as u32
    } else {
        resize_shortest
    };
    let scale = shortest as f32 / source_width.min(source_height) as f32;
    let resized_width = ((source_width as f32 * scale).round() as u32)
        .max(input_width as u32)
        .max(1);
    let resized_height = ((source_height as f32 * scale).round() as u32)
        .max(input_height as u32)
        .max(1);
    let resized = image
        .resize_exact(resized_width, resized_height, FilterType::Triangle)
        .to_rgb8();
    let crop_x = (resized_width.saturating_sub(input_width as u32)) / 2;
    let crop_y = (resized_height.saturating_sub(input_height as u32)) / 2;
    let mut data = vec![0f32; 3 * input_height * input_width];
    for y in 0..input_height {
        for x in 0..input_width {
            let pixel = resized.get_pixel(crop_x + x as u32, crop_y + y as u32).0;
            for channel in 0..3 {
                let value = pixel[channel] as f32 / 255.0;
                data[channel * input_height * input_width + y * input_width + x] =
                    (value - mean[channel]) / std[channel];
            }
        }
    }
    Ok(tract_ndarray::Array4::from_shape_vec(
        (1, 3, input_height, input_width),
        data,
    )?)
}

fn l2_normalize(values: &[f32]) -> Vec<f32> {
    let norm = values
        .iter()
        .map(|value| value * value)
        .sum::<f32>()
        .sqrt()
        .max(1e-6);
    values.iter().map(|value| value / norm).collect()
}

fn top_class_labels(values: &[f32], class_labels: &[String], top_k: usize) -> Vec<VisualLabel> {
    let probabilities = softmax(values);
    let mut scored: Vec<(usize, f32)> = probabilities.iter().copied().enumerate().collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut labels: Vec<VisualLabel> = Vec::new();
    for (index, score) in scored.into_iter().take(top_k * 3) {
        let Some(class_name) = class_labels.get(index) else {
            continue;
        };
        if let Some(label) = semantic_label_from_class_name(class_name) {
            if let Some(existing) = labels.iter_mut().find(|existing| existing.label == label) {
                existing.score = existing.score.max(score);
            } else {
                labels.push(VisualLabel {
                    label: label.to_string(),
                    score,
                });
            }
        }
        if labels.len() >= top_k {
            break;
        }
    }
    labels
}

fn prompt_labels(
    embedding: &[f32],
    prompts: &[PromptEntry],
    top_k: usize,
    min_similarity: f32,
    logit_scale: f32,
) -> Vec<VisualLabel> {
    let mut scored: Vec<(&PromptEntry, f32)> = prompts
        .iter()
        .filter_map(|prompt| {
            dot(embedding, &prompt.embedding)
                .filter(|similarity| *similarity >= min_similarity)
                .map(|similarity| (prompt, similarity))
        })
        .collect();
    if scored.is_empty() {
        return Vec::new();
    }
    // Rank with a CLIP-style softmax, then convert the cosine similarity to a
    // calibrated score around the acceptance threshold. This keeps a label at
    // the threshold near 0.5 instead of letting a large prompt set produce
    // overconfident probabilities.
    let max = scored
        .iter()
        .map(|(_, value)| *value)
        .fold(f32::NEG_INFINITY, f32::max);
    let sum: f32 = scored
        .iter()
        .map(|(_, value)| ((value - max) * logit_scale).exp())
        .sum();
    for (_, value) in &mut scored {
        let probability = ((*value - max) * logit_scale).exp() / sum.max(1e-6);
        let similarity = *value;
        let calibrated = 1.0 / (1.0 + (-(similarity - min_similarity) * 15.0).exp());
        *value = (calibrated * 0.7 + probability * 0.3).clamp(0.0, 1.0);
    }
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut labels = Vec::new();
    for (prompt, score) in scored.into_iter().take(top_k) {
        if labels
            .iter()
            .any(|existing: &VisualLabel| existing.label == prompt.label)
        {
            continue;
        }
        labels.push(VisualLabel {
            label: prompt.label.clone(),
            score,
        });
    }
    labels
}

fn dot(a: &[f32], b: &[f32]) -> Option<f32> {
    if a.is_empty() || a.len() != b.len() {
        return None;
    }
    let norm_a = a.iter().map(|value| value * value).sum::<f32>().sqrt();
    let norm_b = b.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm_a <= f32::EPSILON || norm_b <= f32::EPSILON {
        return None;
    }
    Some(a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>() / (norm_a * norm_b))
}

fn softmax(values: &[f32]) -> Vec<f32> {
    let max = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let sum: f32 = values.iter().map(|value| (value - max).exp()).sum();
    values
        .iter()
        .map(|value| (value - max).exp() / sum.max(1e-6))
        .collect()
}

fn load_labels(path: &str, output_len: usize) -> Result<Option<Vec<String>>> {
    if path.trim().is_empty() || path.trim().eq_ignore_ascii_case("off") {
        return Ok(None);
    }
    let path = PathBuf::from(path);
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("read ONNX labels {}", path.display()))?;
    let labels: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    if labels.len() != output_len {
        tracing::warn!(
            path = %path.display(),
            labels = labels.len(),
            output_len,
            "ONNX labels file length does not match model output; ignoring labels"
        );
        return Ok(None);
    }
    Ok(Some(labels))
}

fn load_prompts(path: &str, output_len: usize) -> Result<Option<Vec<PromptEntry>>> {
    let text = if path.trim().is_empty() {
        if output_len == 512 {
            tracing::info!(
                "using bundled CLIP ViT-B/32 prompt embeddings; set \
                 inference.semantic_prompts_path=off if the model is not CLIP ViT-B/32"
            );
            BUNDLED_PROMPTS.to_string()
        } else {
            return Ok(None);
        }
    } else if path.trim().eq_ignore_ascii_case("off") {
        return Ok(None);
    } else {
        let path = PathBuf::from(path);
        std::fs::read_to_string(&path)
            .with_context(|| format!("read semantic prompts {}", path.display()))?
    };
    let prompts: Vec<PromptEntry> =
        serde_json::from_str(&text).context("parse semantic prompt embeddings")?;
    let prompts: Vec<PromptEntry> = prompts
        .into_iter()
        .filter(|prompt| prompt.embedding.len() == output_len)
        .collect();
    if prompts.is_empty() {
        return Ok(None);
    }
    Ok(Some(prompts))
}

/// Map ImageNet-style class names to a small, transparent activity vocabulary.
/// Unknown classes are ignored; the heuristic/time label is kept instead of
/// pretending an arbitrary object class is an event.
fn semantic_label_from_class_name(class_name: &str) -> Option<&'static str> {
    let name = class_name.to_ascii_lowercase();
    const RULES: &[(&[&str], &str)] = &[
        (
            &["balloon", "birthday cake", "candle", "party"],
            "Celebration",
        ),
        (
            &["playground", "swing", "slide", "seesaw", "carousel"],
            "Playground",
        ),
        (
            &[
                "crib",
                "cradle",
                "bassinet",
                "stroller",
                "pram",
                "baby carriage",
            ],
            "Baby",
        ),
        (&["roof", "tile roof", "thatch", "shingle"], "Roof work"),
        (
            &["chain saw", "power drill", "hammer", "screwdriver", "tool"],
            "Tools / DIY",
        ),
        (&["espresso", "coffee", "cup", "mug"], "Coffee"),
        (&["restaurant", "dining table", "menu", "plate"], "Meal out"),
        (&["beach", "seashore", "lakeside", "sandbar"], "Beach"),
        (&["mountain", "valley", "cliff", "alp"], "Nature"),
        (&["forest", "park", "garden", "greenhouse"], "Nature"),
        (
            &["book", "bookcase", "library", "comic book"],
            "Books / paperwork",
        ),
        (
            &["laptop", "computer", "monitor", "screen", "keyboard"],
            "Computer",
        ),
        (&["teddy", "toy", "doll"], "Toys"),
        (
            &["car", "automobile", "minivan", "jeep", "convertible"],
            "Car",
        ),
        (&["church", "castle", "palace", "monastery"], "Sightseeing"),
        (&["dog", "cat", "pet"], "Pets"),
        (&["flower", "daisy", "rose", "sunflower"], "Flowers"),
        (&["snow", "ski"], "Snow"),
        (&["swimming", "pool"], "Swimming"),
        (&["train", "station"], "Travel"),
        (&["airplane", "airport"], "Travel"),
        (&["bicycle", "mountain bike"], "Cycling"),
        (&["soccer", "football"], "Sports"),
        (&["guitar", "piano"], "Music"),
        (&["painting", "museum"], "Museum"),
        (
            &["whiteboard", "notebook", "binder", "envelope"],
            "Paperwork",
        ),
    ];
    for (keywords, label) in RULES {
        if keywords.iter().any(|keyword| name.contains(keyword)) {
            return Some(label);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_imagenet_class_names_to_activity_labels() {
        assert_eq!(
            semantic_label_from_class_name("birthday cake"),
            Some("Celebration")
        );
        assert_eq!(semantic_label_from_class_name("swing"), Some("Playground"));
        assert_eq!(
            semantic_label_from_class_name("tile roof"),
            Some("Roof work")
        );
        assert_eq!(semantic_label_from_class_name("tench, Tinca tinca"), None);
    }

    #[test]
    fn normalizes_embeddings() {
        let normalized = l2_normalize(&[3.0, 4.0]);
        assert!((normalized[0] - 0.6).abs() < 1e-6);
        assert!((normalized[1] - 0.8).abs() < 1e-6);
    }

    #[test]
    fn prompt_labels_are_ranked() {
        let prompts = vec![
            PromptEntry {
                label: "Birthday party".into(),
                embedding: vec![1.0, 0.0],
            },
            PromptEntry {
                label: "Roof work".into(),
                embedding: vec![0.0, 1.0],
            },
        ];
        let labels = prompt_labels(&[1.0, 0.0], &prompts, 1, 0.5, 100.0);
        assert_eq!(labels[0].label, "Birthday party");
        assert!(labels[0].score > 0.5);
    }
}
