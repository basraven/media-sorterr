use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{Context, Result};
use async_trait::async_trait;
use exif::{In, Tag, Value};
use media_sorterr_core::scanner::media_kind_for_extension;
use media_sorterr_core::traits::{MediaProbe, ProbeResult};
use media_sorterr_core::types::{GeoPoint, MediaKind, MediaMetadata, ValueSource};

use crate::filename_time::{parse_filename_date, parse_filename_time};
use crate::mp4::read_movie;

/// Pure-Rust metadata probe for photos and MP4/QuickTime videos.
#[derive(Debug, Default, Clone)]
pub struct CompositeProbe;

impl CompositeProbe {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl MediaProbe for CompositeProbe {
    fn name(&self) -> &'static str {
        "pure-rust-exif-mp4"
    }

    async fn probe(&self, path: &Path, kind_hint: MediaKind) -> Result<ProbeResult> {
        let path = path.to_path_buf();
        tokio::task::spawn_blocking(move || probe_blocking(&path, kind_hint))
            .await
            .context("probe task failed")?
    }
}

fn probe_blocking(path: &Path, kind_hint: MediaKind) -> Result<ProbeResult> {
    let fs_meta =
        std::fs::metadata(path).with_context(|| format!("metadata {}", path.display()))?;
    if !fs_meta.is_file() {
        anyhow::bail!("not a regular file: {}", path.display());
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let kind = if kind_hint == MediaKind::Other {
        media_kind_for_extension(&ext)
    } else {
        kind_hint
    };
    let mut out = ProbeResult {
        metadata: MediaMetadata {
            kind,
            mime: mime_guess::from_path(path).first_raw().map(str::to_string),
            container: (!ext.is_empty()).then_some(ext.clone()),
            ..Default::default()
        },
        ..Default::default()
    };

    match kind {
        MediaKind::Photo => {
            if matches!(ext.as_str(), "jpg" | "jpeg" | "tif" | "tiff") {
                if let Err(err) = fill_exif(path, &mut out) {
                    out.warnings.push(format!("EXIF read failed: {err:#}"));
                }
            } else {
                out.warnings.push(format!(
                    "no pure-Rust EXIF reader for .{ext}; using filename/mtime fallback"
                ));
            }
            if out.metadata.width.is_none() || out.metadata.height.is_none() {
                if let Ok((w, h)) = image::image_dimensions(path) {
                    out.metadata.width.get_or_insert(w);
                    out.metadata.height.get_or_insert(h);
                }
            }
            if out.metadata.capture_time.is_none() {
                #[cfg(feature = "ffmpeg-fallback")]
                if let Some(movie) = ffprobe(path) {
                    apply_movie(&mut out, &movie);
                }
            }
        }
        MediaKind::Video => {
            let supported = matches!(ext.as_str(), "mp4" | "mov" | "m4v" | "3gp");
            let mut _parsed = false;
            if supported {
                match read_movie(path) {
                    Ok(movie) => {
                        apply_movie(&mut out, &movie);
                        _parsed = true;
                    }
                    Err(err) => out.warnings.push(format!("MP4 parse failed: {err:#}")),
                }
            } else {
                out.warnings
                    .push(format!("no pure-Rust video container reader for .{ext}"));
            }
            #[cfg(feature = "ffmpeg-fallback")]
            if !_parsed || out.metadata.capture_time.is_none() {
                if let Some(movie) = ffprobe(path) {
                    apply_movie(&mut out, &movie);
                }
            }
        }
        MediaKind::Other => {
            out.warnings
                .push("unrecognised media kind; metadata is filename/mtime only".into());
        }
    }

    // Filename timestamps are lower confidence than embedded metadata but higher
    // than mtime, and are always surfaced as such.
    if out.metadata.capture_time.is_none() {
        apply_filename_time(path, &mut out, false);
    } else if out.metadata.capture_time_is_utc {
        // A filename local time plus a UTC container time is strong evidence for
        // the camera's UTC offset. Round to 15 minutes (filename capture can lag).
        if let Some(local) = filename_local_time(path) {
            if let Some(utc) = out.metadata.capture_time {
                let diff = (local - utc).num_minutes() as f64;
                let rounded = (diff / 15.0).round() as i32 * 15;
                if rounded.abs() <= 14 * 60 && rounded.abs() >= 15 {
                    out.derived_utc_offset_minutes = Some(rounded);
                    out.warnings.push(format!(
                        "timezone offset {rounded:+} min derived from filename local time vs \
                         QuickTime UTC"
                    ));
                }
            }
        }
    }
    Ok(out)
}

fn filename_local_time(path: &Path) -> Option<chrono::NaiveDateTime> {
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(parse_filename_time)
}

fn apply_filename_time(path: &Path, out: &mut ProbeResult, only_if_missing: bool) {
    if only_if_missing && out.metadata.capture_time.is_some() {
        return;
    }
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    if let Some(dt) = parse_filename_time(name) {
        out.metadata.capture_time = Some(dt);
        out.capture_time_source = ValueSource::Filename;
        out.warnings
            .push("capture time parsed from filename, not embedded metadata".into());
    } else if let Some(date) = parse_filename_date(name) {
        out.metadata.capture_time = date.and_hms_opt(12, 0, 0);
        out.capture_time_source = ValueSource::FilenameDate;
        out.warnings.push(
            "filename contains a date but no time; using local noon and clustering \
             can refine it from neighbors"
                .into(),
        );
    }
}

fn apply_movie(out: &mut ProbeResult, movie: &crate::mp4::MovieInfo) {
    if out.metadata.capture_time.is_none() {
        out.metadata.capture_time = movie.creation_time;
        if movie.creation_time.is_some() {
            out.metadata.capture_time_is_utc = true;
            out.capture_time_source = ValueSource::QuickTime;
        }
    }
    if out.metadata.duration_ms.is_none() {
        out.metadata.duration_ms = movie.duration_ms;
    }
    if out.metadata.width.is_none() {
        out.metadata.width = movie.width;
    }
    if out.metadata.height.is_none() {
        out.metadata.height = movie.height;
    }
    if out.metadata.codec.is_none() {
        out.metadata.codec = movie.codec.clone();
    }
    if out.metadata.container.is_none() {
        out.metadata.container = movie.container.clone();
    }
}

fn fill_exif(path: &Path, out: &mut ProbeResult) -> Result<()> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let exif = exif::Reader::new()
        .read_from_container(&mut reader)
        .context("parse EXIF container")?;

    let meta = &mut out.metadata;
    meta.orientation = field_uint(&exif, Tag::Orientation).map(|v| v as u16);
    meta.make = field_ascii(&exif, Tag::Make);
    meta.model = field_ascii(&exif, Tag::Model);
    meta.software = field_ascii(&exif, Tag::Software);
    meta.lens = field_ascii(&exif, Tag::LensModel);
    meta.iso = field_uint(&exif, Tag::PhotographicSensitivity)
        .or_else(|| field_uint(&exif, Tag::ISOSpeed));
    meta.f_number = field_rationals(&exif, Tag::FNumber).and_then(|v| v.first().copied());
    meta.exposure_time = field_display(&exif, Tag::ExposureTime);
    meta.focal_length_mm =
        field_rationals(&exif, Tag::FocalLength).and_then(|v| v.first().copied());
    if let Some(w) = field_uint(&exif, Tag::PixelXDimension) {
        meta.width = Some(w);
    }
    if let Some(h) = field_uint(&exif, Tag::PixelYDimension) {
        meta.height = Some(h);
    }

    if let Some(raw) = field_ascii(&exif, Tag::DateTimeOriginal)
        .or_else(|| field_ascii(&exif, Tag::DateTimeDigitized))
        .or_else(|| field_ascii(&exif, Tag::DateTime))
    {
        if let Some(dt) = parse_exif_datetime(&raw) {
            meta.capture_time = Some(dt);
            out.capture_time_source = ValueSource::Exif;
        } else {
            out.warnings
                .push(format!("unparseable EXIF datetime: {raw:?}"));
        }
    }
    if let Some(offset) =
        field_ascii(&exif, Tag::OffsetTimeOriginal).or_else(|| field_ascii(&exif, Tag::OffsetTime))
    {
        meta.utc_offset_minutes = parse_offset_minutes(&offset);
    }

    if let Some(point) = read_gps(&exif) {
        meta.gps = Some(point);
        out.gps_source = ValueSource::Exif;
    }
    if meta.make.is_some() || meta.model.is_some() {
        out.device_source = ValueSource::Exif;
    }
    if meta.capture_time.is_some() {
        out.capture_time_source = ValueSource::Exif;
    }
    Ok(())
}

fn parse_exif_datetime(raw: &str) -> Option<chrono::NaiveDateTime> {
    let raw = raw.trim().trim_matches('"').trim_matches('\0');
    for fmt in [
        "%Y:%m:%d %H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
        "%Y:%m:%d %H:%M:%S%.f",
    ] {
        if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(raw, fmt) {
            return Some(dt);
        }
    }
    None
}

fn parse_offset_minutes(raw: &str) -> Option<i32> {
    let raw = raw.trim().trim_matches('"');
    let (sign, rest) = match raw.as_bytes().first()? {
        b'+' => (1, &raw[1..]),
        b'-' => (-1, &raw[1..]),
        _ => (1, raw),
    };
    let mut parts = rest.split(':');
    let hours: i32;
    let minutes: i32;
    if rest.contains(':') {
        hours = parts.next()?.parse().ok()?;
        minutes = parts.next().unwrap_or("0").parse().ok()?;
    } else if rest.len() == 4 && rest.chars().all(|c| c.is_ascii_digit()) {
        hours = rest[..2].parse().ok()?;
        minutes = rest[2..].parse().ok()?;
    } else {
        hours = rest.parse().ok()?;
        minutes = 0;
    }
    Some(sign * (hours * 60 + minutes))
}

fn read_gps(exif: &exif::Exif) -> Option<GeoPoint> {
    let lat = field_rationals(exif, Tag::GPSLatitude)?;
    let lon = field_rationals(exif, Tag::GPSLongitude)?;
    if lat.len() < 3 || lon.len() < 3 {
        return None;
    }
    let lat_ref = field_ascii(exif, Tag::GPSLatitudeRef).unwrap_or_default();
    let lon_ref = field_ascii(exif, Tag::GPSLongitudeRef).unwrap_or_default();
    let mut lat_dec = lat[0] + lat[1] / 60.0 + lat[2] / 3600.0;
    let mut lon_dec = lon[0] + lon[1] / 60.0 + lon[2] / 3600.0;
    if lat_dec > 90.0 || lon_dec > 180.0 {
        return None;
    }
    if lat_ref.trim().eq_ignore_ascii_case("S") {
        lat_dec = -lat_dec;
    }
    if lon_ref.trim().eq_ignore_ascii_case("W") {
        lon_dec = -lon_dec;
    }
    let altitude_m = field_rationals(exif, Tag::GPSAltitude).and_then(|v| {
        let value = *v.first()?;
        let below = field_uint(exif, Tag::GPSAltitudeRef) == Some(1);
        Some(if below { -value } else { value })
    });
    let point = GeoPoint {
        lat: lat_dec,
        lon: lon_dec,
        altitude_m,
    };
    point.is_valid().then_some(point)
}

fn field_ascii(exif: &exif::Exif, tag: Tag) -> Option<String> {
    let field = exif.get_field(tag, In::PRIMARY)?;
    match &field.value {
        Value::Ascii(values) => values.first().map(|bytes| {
            String::from_utf8_lossy(bytes)
                .trim_matches('\0')
                .trim()
                .to_string()
        }),
        _ => Some(clean(field.display_value().to_string())),
    }
    .filter(|s| !s.is_empty())
}

fn field_display(exif: &exif::Exif, tag: Tag) -> Option<String> {
    exif.get_field(tag, In::PRIMARY)
        .map(|f| clean(f.display_value().to_string()))
        .filter(|s| !s.is_empty())
}

fn field_uint(exif: &exif::Exif, tag: Tag) -> Option<u32> {
    exif.get_field(tag, In::PRIMARY)?.value.get_uint(0)
}

fn field_rationals(exif: &exif::Exif, tag: Tag) -> Option<Vec<f64>> {
    let field = exif.get_field(tag, In::PRIMARY)?;
    match &field.value {
        Value::Rational(values) => Some(values.iter().map(|r| r.to_f64()).collect()),
        Value::SRational(values) => Some(values.iter().map(|r| r.to_f64()).collect()),
        _ => None,
    }
}

fn clean(value: String) -> String {
    value.trim().trim_matches('"').trim().to_string()
}

#[cfg(feature = "ffmpeg-fallback")]
fn ffprobe(path: &Path) -> Option<crate::mp4::MovieInfo> {
    let output = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let format = value.get("format")?;
    let mut info = crate::mp4::MovieInfo {
        container: format
            .get("format_name")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        duration_ms: format
            .get("duration")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<f64>().ok())
            .map(|s| (s * 1000.0) as u64),
        ..Default::default()
    };
    if let Some(creation) = format
        .get("tags")
        .and_then(|t| t.get("creation_time"))
        .and_then(|v| v.as_str())
    {
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(creation) {
            info.creation_time = Some(dt.naive_utc());
        }
    }
    if let Some(streams) = value.get("streams").and_then(|v| v.as_array()) {
        for stream in streams {
            if stream.get("codec_type").and_then(|v| v.as_str()) == Some("video") {
                info.width = stream
                    .get("width")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as u32);
                info.height = stream
                    .get("height")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as u32);
                info.codec = stream
                    .get("codec_name")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                break;
            }
        }
    }
    Some(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_parsing() {
        assert_eq!(parse_offset_minutes("+02:00"), Some(120));
        assert_eq!(parse_offset_minutes("-0530"), Some(-330));
        assert_eq!(parse_offset_minutes("00:00"), Some(0));
    }

    #[test]
    fn exif_datetime_parsing() {
        assert_eq!(
            parse_exif_datetime("2026:06:25 09:08:27")
                .unwrap()
                .to_string(),
            "2026-06-25 09:08:27"
        );
        assert!(parse_exif_datetime("garbage").is_none());
    }
}
