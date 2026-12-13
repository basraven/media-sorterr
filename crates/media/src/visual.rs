use std::io::Cursor;
use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView};
use media_sorterr_core::hash::format_dhash;
use media_sorterr_core::types::VisualLabel;

/// Number of floats in a scene signature: a 4x4 grid of mean Y, Cb, Cr.
pub const SCENE_SIGNATURE_LEN: usize = 48;

#[derive(Debug, Clone, Default)]
pub struct VisualAnalysis {
    pub perceptual_hash: Option<String>,
    pub features: Features,
    pub labels: Vec<VisualLabel>,
    /// Compact 4x4 YCbCr layout used for content-aware grouping. Not a semantic
    /// embedding, but stable enough to tell "different room / different scene"
    /// from "another frame of the same moment".
    pub signature: Vec<f32>,
    /// Optional L2-normalized semantic embedding from an ONNX/remote model.
    pub embedding: Vec<f32>,
    pub confidence: f32,
}

#[derive(Debug, Clone, Default)]
pub struct Features {
    pub brightness: f32,
    pub saturation: f32,
    pub warmth: f32,
    pub green_ratio: f32,
    pub edge_density: f32,
}

/// Generate a small JPEG thumbnail for the admin GUI. Disk caching is handled by
/// the server; this function only decodes/resizes/encodes.
pub fn thumbnail_jpeg(path: &Path, max_dim: u32) -> Result<Vec<u8>> {
    let (width, height) = image::image_dimensions(path)
        .with_context(|| format!("read image dimensions {}", path.display()))?;
    if (width as u64) * (height as u64) > 200_000_000 {
        bail!("refusing to thumbnail an image larger than 200 megapixels");
    }
    let img = image::ImageReader::open(path)
        .with_context(|| format!("open image {}", path.display()))?
        .with_guessed_format()
        .context("guess image format")?
        .decode()
        .with_context(|| format!("decode image {}", path.display()))?;
    let small = img.thumbnail(max_dim.clamp(32, 1024), max_dim.clamp(32, 1024));
    let mut buffer = Vec::new();
    let mut cursor = Cursor::new(&mut buffer);
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut cursor, 82);
    encoder
        .encode_image(&small)
        .context("encode thumbnail JPEG")?;
    Ok(buffer)
}

/// Decode a bounded image, compute a 64-bit difference hash, colour/edge
/// features, and a compact scene signature, then map the features to transparent
/// heuristic labels.
pub fn analyze_image(path: &Path, max_pixels: u64, want_labels: bool) -> Result<VisualAnalysis> {
    let img = decode_bounded(path, max_pixels)?;
    Ok(analyze_decoded(&img, want_labels))
}

/// Analyze a bounded video by sampling representative frames. Uses `ffmpeg` when
/// it is available; the metadata-only probe path remains the fallback. Frames are
/// decoded in memory and never written to disk.
pub fn analyze_video(
    path: &Path,
    max_pixels: u64,
    want_labels: bool,
    frames: usize,
) -> Result<VisualAnalysis> {
    let images = video_frame_images(path, max_pixels, frames)?;
    let analyses: Vec<VisualAnalysis> = images
        .iter()
        .map(|img| analyze_decoded(img, want_labels))
        .collect();
    Ok(merge_frame_analyses(analyses))
}

pub(crate) fn video_frame_images(
    path: &Path,
    max_pixels: u64,
    frames: usize,
) -> Result<Vec<DynamicImage>> {
    let frames = frames.clamp(1, 10);
    let duration_secs = crate::mp4::read_movie(path)
        .ok()
        .and_then(|movie| movie.duration_ms)
        .map(|ms| ms as f64 / 1000.0);
    let mut images = Vec::new();
    let mut last_error = None;
    for index in 0..frames {
        let seconds = duration_secs.map(|duration| {
            if frames == 1 {
                duration / 2.0
            } else {
                duration * (index as f64 + 0.5) / frames as f64
            }
        });
        match extract_video_frame(path, seconds) {
            Ok(bytes) => match image::load_from_memory(&bytes) {
                Ok(img) => {
                    if (img.width() as u64).saturating_mul(img.height() as u64) > max_pixels {
                        last_error = Some(format!(
                            "video frame is {}x{}, above inference.max_image_pixels={max_pixels}",
                            img.width(),
                            img.height()
                        ));
                        continue;
                    }
                    images.push(img);
                }
                Err(err) => last_error = Some(format!("decode video frame: {err}")),
            },
            Err(err) => last_error = Some(format!("{err:#}")),
        }
    }
    if images.is_empty() {
        bail!(
            "video frame analysis failed: {}",
            last_error.unwrap_or_else(|| "no frames were returned".into())
        );
    }
    Ok(images)
}

pub(crate) fn decode_bounded(path: &Path, max_pixels: u64) -> Result<DynamicImage> {
    let (width, height) = image::image_dimensions(path)
        .with_context(|| format!("read image dimensions {}", path.display()))?;
    if (width as u64) * (height as u64) > max_pixels {
        bail!(
            "image {} is {}x{} ({} pixels), above inference.max_image_pixels={}",
            path.display(),
            width,
            height,
            width as u64 * height as u64,
            max_pixels
        );
    }
    image::ImageReader::open(path)
        .with_context(|| format!("open image {}", path.display()))?
        .with_guessed_format()
        .context("guess image format")?
        .decode()
        .with_context(|| format!("decode image {}", path.display()))
}

pub(crate) fn analyze_decoded(img: &DynamicImage, want_labels: bool) -> VisualAnalysis {
    let perceptual_hash = Some(dhash(img));
    let features = features(img);
    let signature = scene_signature(img);
    let (labels, confidence) = if want_labels {
        heuristics(&features)
    } else {
        (Vec::new(), 0.0)
    };
    VisualAnalysis {
        perceptual_hash,
        features,
        labels,
        signature,
        embedding: Vec::new(),
        confidence,
    }
}

fn extract_video_frame(path: &Path, seconds: Option<f64>) -> Result<Vec<u8>> {
    let mut command = Command::new("ffmpeg");
    command.arg("-v").arg("error").arg("-nostdin");
    if let Some(seconds) = seconds.filter(|s| s.is_finite() && *s > 0.0) {
        command.arg("-ss").arg(format!("{seconds:.3}"));
    }
    let output = command
        .arg("-i")
        .arg(path)
        .arg("-frames:v")
        .arg("1")
        .arg("-vf")
        .arg("scale=640:-2")
        .arg("-pix_fmt")
        .arg("yuvj420p")
        .arg("-f")
        .arg("image2pipe")
        .arg("-vcodec")
        .arg("mjpeg")
        .arg("pipe:1")
        .output()
        .with_context(|| {
            format!(
                "run ffmpeg for {} (install ffmpeg to analyze video frames)",
                path.display()
            )
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "ffmpeg could not extract a frame from {}: {}",
            path.display(),
            stderr.trim()
        );
    }
    if output.stdout.is_empty() {
        bail!("ffmpeg returned no frame for {}", path.display());
    }
    Ok(output.stdout)
}

pub(crate) fn merge_frame_analyses(analyses: Vec<VisualAnalysis>) -> VisualAnalysis {
    let count = analyses.len() as f32;
    let mut brightness = 0.0;
    let mut saturation = 0.0;
    let mut warmth = 0.0;
    let mut green_ratio = 0.0;
    let mut edge_density = 0.0;
    let mut confidence = 0.0;
    let mut signature = vec![0.0; SCENE_SIGNATURE_LEN];
    let mut embedding = vec![0.0; analyses.first().map(|a| a.embedding.len()).unwrap_or(0)];
    let mut label_totals: std::collections::BTreeMap<String, f32> =
        std::collections::BTreeMap::new();
    let mut label_counts: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    for analysis in &analyses {
        brightness += analysis.features.brightness;
        saturation += analysis.features.saturation;
        warmth += analysis.features.warmth;
        green_ratio += analysis.features.green_ratio;
        edge_density += analysis.features.edge_density;
        confidence += analysis.confidence;
        for (index, value) in analysis.signature.iter().enumerate() {
            if index < signature.len() {
                signature[index] += value;
            }
        }
        if !embedding.is_empty() && analysis.embedding.len() == embedding.len() {
            for (index, value) in analysis.embedding.iter().enumerate() {
                embedding[index] += value;
            }
        }
        for label in &analysis.labels {
            *label_totals.entry(label.label.clone()).or_default() += label.score;
            *label_counts.entry(label.label.clone()).or_default() += 1;
        }
    }
    for value in &mut signature {
        *value /= count;
    }
    if !embedding.is_empty() {
        let norm = embedding
            .iter()
            .map(|value| value * value)
            .sum::<f32>()
            .sqrt()
            .max(1e-6);
        for value in &mut embedding {
            *value /= norm;
        }
    }
    let mut labels: Vec<VisualLabel> = label_totals
        .into_iter()
        .map(|(label, total)| {
            let coverage = label_counts.get(&label).copied().unwrap_or(0) as f32 / count;
            VisualLabel {
                label,
                // Average score, damped when only one sampled frame saw it.
                score: (total / count) * coverage.sqrt(),
            }
        })
        .collect();
    labels.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    labels.truncate(3);
    VisualAnalysis {
        perceptual_hash: analyses
            .first()
            .and_then(|analysis| analysis.perceptual_hash.clone()),
        features: Features {
            brightness: brightness / count,
            saturation: saturation / count,
            warmth: warmth / count,
            green_ratio: green_ratio / count,
            edge_density: edge_density / count,
        },
        labels,
        signature,
        embedding,
        confidence: confidence / count,
    }
}

fn dhash(img: &DynamicImage) -> String {
    let gray = img.to_luma8();
    let small = image::imageops::resize(&gray, 9, 8, FilterType::Triangle);
    let mut bits = 0u64;
    let mut index = 0u32;
    for y in 0..8 {
        for x in 0..8 {
            let left = small.get_pixel(x, y).0[0];
            let right = small.get_pixel(x + 1, y).0[0];
            if left > right {
                bits |= 1u64 << index;
            }
            index += 1;
        }
    }
    format_dhash(bits)
}

/// A cheap, exposure-tolerant scene fingerprint: mean Y/Cb/Cr in a 4x4 grid.
/// Comparing two fingerprints is more about "same place/setting" than about
/// semantic categories. It is deliberately small enough to ship over the remote
/// worker protocol and cheap enough to compute for every photo.
pub fn scene_signature(img: &DynamicImage) -> Vec<f32> {
    let rgb = img.thumbnail(64, 64).to_rgb8();
    let (w, h) = rgb.dimensions();
    if w == 0 || h == 0 {
        return vec![0.0; SCENE_SIGNATURE_LEN];
    }
    let cells = 4u32;
    let cell_w = (w / cells).max(1);
    let cell_h = (h / cells).max(1);
    let mut out = Vec::with_capacity(SCENE_SIGNATURE_LEN);
    for gy in 0..cells {
        for gx in 0..cells {
            let mut sum_y = 0.0f32;
            let mut sum_cb = 0.0f32;
            let mut sum_cr = 0.0f32;
            let mut count = 0.0f32;
            for y in (gy * cell_h)..((gy + 1) * cell_h).min(h) {
                for x in (gx * cell_w)..((gx + 1) * cell_w).min(w) {
                    let p = rgb.get_pixel(x, y).0;
                    let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
                    sum_y += (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
                    sum_cb +=
                        ((-0.168_736 * r - 0.331_264 * g + 0.5 * b) / 255.0 + 0.5).clamp(0.0, 1.0);
                    sum_cr +=
                        ((0.5 * r - 0.418_688 * g - 0.081_312 * b) / 255.0 + 0.5).clamp(0.0, 1.0);
                    count += 1.0;
                }
            }
            let count = count.max(1.0);
            out.push(sum_y / count);
            out.push(sum_cb / count);
            out.push(sum_cr / count);
        }
    }
    out
}

/// Mean L1 distance between two scene signatures, re-exported for callers that
/// already depend on the media crate.
pub use media_sorterr_core::signature::distance as signature_distance;

fn features(img: &DynamicImage) -> Features {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Features::default();
    }
    let rgb = img.thumbnail(64, 64).to_rgb8();
    let (w, h) = rgb.dimensions();
    let mut sum_r = 0.0f64;
    let mut sum_g = 0.0f64;
    let mut sum_b = 0.0f64;
    let mut sum_sat = 0.0f64;
    let mut lum = vec![0.0f32; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let p = rgb.get_pixel(x, y).0;
            let (r, g, b) = (p[0] as f64, p[1] as f64, p[2] as f64);
            sum_r += r;
            sum_g += g;
            sum_b += b;
            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            sum_sat += if max > 0.0 { (max - min) / max } else { 0.0 };
            let l = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
            lum[(y * w + x) as usize] = l as f32;
        }
    }
    let n = (w * h) as f64;
    let brightness = ((0.2126 * sum_r + 0.7152 * sum_g + 0.0722 * sum_b) / n / 255.0) as f32;
    let saturation = (sum_sat / n) as f32;
    let warmth = ((sum_r - sum_b) / n / 255.0) as f32;
    let total = sum_r + sum_g + sum_b;
    let green_ratio = if total > 0.0 {
        (sum_g / total) as f32
    } else {
        0.0
    };
    // Average absolute horizontal + vertical local gradient, normalized.
    let mut edge_sum = 0.0f64;
    let mut edge_n = 0u64;
    for y in 0..h {
        for x in 0..w {
            let l = lum[(y * w + x) as usize];
            if x + 1 < w {
                edge_sum += (l - lum[(y * w + x + 1) as usize]).abs() as f64;
                edge_n += 1;
            }
            if y + 1 < h {
                edge_sum += (l - lum[((y + 1) * w + x) as usize]).abs() as f64;
                edge_n += 1;
            }
        }
    }
    let edge_density = if edge_n > 0 {
        (edge_sum / edge_n as f64) as f32
    } else {
        0.0
    };
    Features {
        brightness,
        saturation,
        warmth,
        green_ratio,
        edge_density,
    }
}

fn heuristics(f: &Features) -> (Vec<VisualLabel>, f32) {
    let mut labels = Vec::new();
    if f.brightness < 0.16 {
        labels.push(VisualLabel {
            label: "night".into(),
            score: (0.72 - f.brightness as f64 * 2.0).clamp(0.45, 0.85) as f32,
        });
    }
    if f.warmth > 0.16 && f.brightness > 0.32 && f.saturation > 0.25 {
        labels.push(VisualLabel {
            label: "sunset".into(),
            score: (0.45 + f.warmth as f64 * 1.2).clamp(0.0, 0.8) as f32,
        });
    }
    if f.green_ratio > 0.37 && f.saturation > 0.18 {
        labels.push(VisualLabel {
            label: "nature".into(),
            score: (0.35 + (f.green_ratio as f64 - 0.37) * 2.0).clamp(0.0, 0.8) as f32,
        });
    }
    if f.saturation > 0.15 && f.brightness > 0.30 && f.green_ratio < 0.37 && f.warmth < -0.02 {
        labels.push(VisualLabel {
            label: "water".into(),
            score: 0.42,
        });
    }
    if f.edge_density > 0.10 && f.brightness > 0.25 {
        labels.push(VisualLabel {
            label: "urban".into(),
            score: (0.35 + f.edge_density as f64 * 1.5).clamp(0.0, 0.75) as f32,
        });
    }
    if f.brightness < 0.38 && f.saturation < 0.30 && f.edge_density < 0.10 {
        labels.push(VisualLabel {
            label: "indoor".into(),
            score: 0.38,
        });
    }
    if labels.is_empty() {
        labels.push(VisualLabel {
            label: "scenery".into(),
            score: 0.35,
        });
    }
    labels.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    labels.truncate(3);
    let top = labels.first().map(|l| l.score).unwrap_or(0.0);
    // Deliberately conservative: these are heuristics, not a trained classifier.
    let confidence = (0.25 + top * 0.45).clamp(0.0, 0.70);
    (labels, confidence)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_hash_and_labels() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("green.png");
        let mut img = image::RgbImage::from_pixel(64, 64, image::Rgb([20, 180, 30]));
        for y in 20..40 {
            for x in 20..40 {
                img.put_pixel(x, y, image::Rgb([220, 200, 40]));
            }
        }
        img.save(&path).unwrap();
        let analysis = analyze_image(&path, 10_000_000, true).unwrap();
        assert_eq!(analysis.perceptual_hash.as_deref().map(str::len), Some(16));
        assert_eq!(analysis.signature.len(), SCENE_SIGNATURE_LEN);
        assert!(!analysis.labels.is_empty());
        assert!(analysis.confidence > 0.0);
    }

    #[test]
    fn scene_signature_separates_different_scenes() {
        let dir = tempfile::tempdir().unwrap();
        let green = dir.path().join("green.png");
        let mut first = image::RgbImage::from_pixel(64, 64, image::Rgb([20, 180, 30]));
        for y in 0..32 {
            for x in 0..64 {
                first.put_pixel(x, y, image::Rgb([120, 160, 220]));
            }
        }
        first.save(&green).unwrap();
        let again = dir.path().join("again.png");
        let mut similar = first.clone();
        similar.put_pixel(10, 10, image::Rgb([121, 161, 221]));
        similar.save(&again).unwrap();
        let different = dir.path().join("different.png");
        image::RgbImage::from_pixel(64, 64, image::Rgb([180, 40, 40]))
            .save(&different)
            .unwrap();

        let a = scene_signature(&image::open(&green).unwrap());
        let b = scene_signature(&image::open(&again).unwrap());
        let c = scene_signature(&image::open(&different).unwrap());
        let close = signature_distance(&a, &b).unwrap();
        let far = signature_distance(&a, &c).unwrap();
        assert!(close < 0.01, "expected tiny distance, got {close}");
        assert!(
            far > close,
            "different scene should be farther: {far} vs {close}"
        );
    }

    #[test]
    fn signature_distance_rejects_mismatched_lengths() {
        assert!(signature_distance(&[], &[]).is_none());
        assert!(signature_distance(&[0.0, 0.1], &[0.0]).is_none());
    }

    #[test]
    fn merges_video_frame_analyses() {
        let frame = |signature: f32, label: &str| VisualAnalysis {
            perceptual_hash: Some("0000000000000000".into()),
            features: Features {
                brightness: 0.5,
                ..Default::default()
            },
            labels: vec![VisualLabel {
                label: label.into(),
                score: 0.6,
            }],
            signature: vec![signature; SCENE_SIGNATURE_LEN],
            embedding: Vec::new(),
            confidence: 0.4,
        };
        let merged = merge_frame_analyses(vec![
            frame(0.0, "nature"),
            frame(0.4, "nature"),
            frame(0.6, "indoor"),
        ]);
        assert_eq!(merged.signature.len(), SCENE_SIGNATURE_LEN);
        assert!((merged.signature[0] - 0.333_333_3).abs() < 0.001);
        assert_eq!(
            merged.labels.first().map(|l| l.label.as_str()),
            Some("nature")
        );
        assert!((merged.features.brightness - 0.5).abs() < f32::EPSILON);
    }

    #[test]
    fn rejects_oversized_images() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.png");
        image::RgbImage::from_pixel(10, 10, image::Rgb([0, 0, 0]))
            .save(&path)
            .unwrap();
        assert!(analyze_image(&path, 50, true).is_err());
    }
}
