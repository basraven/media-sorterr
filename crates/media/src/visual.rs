use std::io::Cursor;
use std::path::Path;

use anyhow::{bail, Context, Result};
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView};
use media_sorterr_core::hash::format_dhash;
use media_sorterr_core::types::VisualLabel;

#[derive(Debug, Clone, Default)]
pub struct VisualAnalysis {
    pub perceptual_hash: Option<String>,
    pub features: Features,
    pub labels: Vec<VisualLabel>,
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

/// Decode a bounded image, compute a 64-bit difference hash and a small set of
/// colour/edge features, then map them to transparent heuristic scene labels.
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

pub fn analyze_image(path: &Path, max_pixels: u64, want_labels: bool) -> Result<VisualAnalysis> {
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
    let img = image::ImageReader::open(path)
        .with_context(|| format!("open image {}", path.display()))?
        .with_guessed_format()
        .context("guess image format")?
        .decode()
        .with_context(|| format!("decode image {}", path.display()))?;

    let perceptual_hash = Some(dhash(&img));
    let features = features(&img);
    let (labels, confidence) = if want_labels {
        heuristics(&features)
    } else {
        (Vec::new(), 0.0)
    };
    Ok(VisualAnalysis {
        perceptual_hash,
        features,
        labels,
        confidence,
    })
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
        assert!(!analysis.labels.is_empty());
        assert!(analysis.confidence > 0.0);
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
