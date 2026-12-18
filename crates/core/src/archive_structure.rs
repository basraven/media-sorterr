//! Infer the folder/file layout of an existing archive.
//!
//! When the archive already contains media, its directory names are the best
//! description of how the user wants new imports filed. This module walks the
//! archive (read-only), classifies path segments into existing template tokens
//! (`{year}`, `{month}`, `{day}`, `{weekday}`, `{activity}`), and recommends a
//! `folders.folder_template` that reproduces the dominant layout.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::config::{Config, ARCHIVE_METADATA_DIR};
use crate::pathfmt::validate_template;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveStructureReport {
    pub archive_root: PathBuf,
    pub total_files: usize,
    pub folder_count: usize,
    /// Files whose relative folder matches the recommended `folder_template`.
    pub matched_files: usize,
    /// Fraction of media files matching the recommended layout (0..1).
    pub coverage: f32,
    /// Reliability score for the recommendation (0..1).
    pub confidence: f32,
    /// Empty when files live directly in the archive root or no pattern exists.
    pub folder_template: String,
    /// Recommended filename template. When `filename_detected` is false this
    /// echoes the current configured template so applying does not reset it.
    pub filename_template: String,
    /// True when the archive filenames themselves gave a positive pattern.
    pub filename_detected: bool,
    pub current_folder_template: String,
    pub current_filename_template: String,
    pub changes_needed: bool,
    /// A few archive-relative example paths from the dominant layout.
    pub examples: Vec<String>,
    pub warnings: Vec<String>,
}

impl ArchiveStructureReport {
    pub fn has_folder_pattern(&self) -> bool {
        !self.folder_template.is_empty()
    }

    /// Copy the detected templates onto a live config when they differ.
    /// Returns true when a setting changed.
    pub fn apply_to(&self, config: &mut Config) -> Result<bool> {
        if !self.has_folder_pattern() {
            return Ok(false);
        }
        let mut changed = false;
        if !self.folder_template.is_empty()
            && self.folder_template != config.folders.folder_template
        {
            validate_template(&self.folder_template).context("detected folders.folder_template")?;
            config.folders.folder_template = self.folder_template.clone();
            changed = true;
        }
        if self.filename_detected
            && !self.filename_template.is_empty()
            && self.filename_template != config.folders.filename_template
        {
            validate_template(&self.filename_template)
                .context("detected folders.filename_template")?;
            config.folders.filename_template = self.filename_template.clone();
            changed = true;
        }
        Ok(changed)
    }
}

#[derive(Debug, Clone)]
struct ArchiveMediaSample {
    relative_path: String,
    parent_components: Vec<String>,
    file_stem: String,
}

#[derive(Debug, Default)]
struct DateState {
    seen_month: bool,
    seen_day: bool,
}

#[derive(Debug, Clone, Default)]
struct LayoutStats {
    files: usize,
    folders: BTreeSet<String>,
    examples: Vec<String>,
}

/// Read-only scan of an existing archive. Only directory/file names and file
/// extensions are inspected; files are never opened or modified.
pub fn detect_archive_structure(
    archive_root: &Path,
    config: &Config,
) -> Result<ArchiveStructureReport> {
    let archive_root = std::path::absolute(archive_root)
        .with_context(|| format!("resolve archive root {}", archive_root.display()))?;
    if !archive_root.is_dir() {
        bail!(
            "archive root does not exist or is not a directory: {}",
            archive_root.display()
        );
    }

    let samples = collect_media_samples(&archive_root, config)?;
    let total_files = samples.len();
    let current_folder_template = config.folders.folder_template.clone();
    let current_filename_template = config.folders.filename_template.clone();
    let mut warnings = Vec::new();

    if total_files == 0 {
        warnings.push("archive scan found no eligible media files".into());
        return Ok(ArchiveStructureReport {
            archive_root,
            total_files: 0,
            folder_count: 0,
            matched_files: 0,
            coverage: 0.0,
            confidence: 0.0,
            folder_template: String::new(),
            filename_template: current_filename_template.clone(),
            filename_detected: false,
            current_folder_template,
            current_filename_template,
            changes_needed: false,
            examples: Vec::new(),
            warnings,
        });
    }

    let common_literals = find_common_literal_segments(&samples);
    let mut patterns: BTreeMap<String, LayoutStats> = BTreeMap::new();
    let mut folder_paths: BTreeSet<String> = BTreeSet::new();
    for sample in &samples {
        let parent = if sample.parent_components.is_empty() {
            String::new()
        } else {
            sample.parent_components.join("/")
        };
        if !parent.is_empty() {
            folder_paths.insert(parent);
        }
        let pattern = infer_folder_pattern(&sample.parent_components, &common_literals);
        let stats = patterns.entry(pattern).or_default();
        stats.files += 1;
        if !sample.parent_components.is_empty() {
            stats.folders.insert(sample.parent_components.join("/"));
        }
        if stats.examples.len() < 5 {
            stats.examples.push(sample.relative_path.clone());
        }
    }

    let mut ranked: Vec<(String, LayoutStats)> = patterns.into_iter().collect();
    ranked.sort_by(|(pattern_a, a), (pattern_b, b)| {
        b.files
            .cmp(&a.files)
            .then_with(|| b.folders.len().cmp(&a.folders.len()))
            .then_with(|| pattern_a.cmp(pattern_b))
    });
    let (best_pattern, best_stats) = ranked
        .first()
        .cloned()
        .unwrap_or_else(|| (String::new(), LayoutStats::default()));

    let folder_template = if best_pattern.is_empty() {
        warnings.push(
            "media files sit directly in the archive root; no folder pattern was detected".into(),
        );
        String::new()
    } else {
        best_pattern
    };
    let matched_files = if folder_template.is_empty() {
        0
    } else {
        best_stats.files
    };
    let coverage = if total_files == 0 {
        0.0
    } else {
        matched_files as f32 / total_files as f32
    };

    if !folder_template.is_empty() {
        if let Err(err) = validate_template(&folder_template) {
            warnings.push(format!(
                "detected folder pattern {folder_template:?} is not usable: {err:#}"
            ));
            // Fall back to no recommendation rather than returning an unsafe template.
            return Ok(ArchiveStructureReport {
                archive_root,
                total_files,
                folder_count: folder_paths.len(),
                matched_files: 0,
                coverage: 0.0,
                confidence: 0.0,
                folder_template: String::new(),
                filename_template: current_filename_template.clone(),
                filename_detected: false,
                current_folder_template,
                current_filename_template,
                changes_needed: false,
                examples: Vec::new(),
                warnings,
            });
        }
        if matched_files < total_files {
            let unmatched = total_files - matched_files;
            if let Some((other_pattern, other_stats)) = ranked.get(1) {
                let other_label = if other_pattern.is_empty() {
                    "archive root".to_string()
                } else {
                    other_pattern.clone()
                };
                warnings.push(format!(
                    "{unmatched} of {total_files} media file(s) use a different layout; \
                     the next most common is {other_label:?} ({})",
                    other_stats.files
                ));
            } else {
                warnings.push(format!(
                    "{unmatched} of {total_files} media file(s) use a different folder layout"
                ));
            }
        }
    }

    let filename = detect_filename_template(&samples, &current_filename_template);
    if filename.detected {
        if let Err(err) = validate_template(&filename.template) {
            warnings.push(format!(
                "detected filename pattern {:?} is not usable: {err:#}",
                filename.template
            ));
        }
    }
    let (filename_template, filename_detected) =
        if filename.detected && validate_template(&filename.template).is_ok() {
            (filename.template, true)
        } else {
            (current_filename_template.clone(), false)
        };

    let confidence = if matched_files == 0 {
        0.0
    } else {
        let sample_factor = if matched_files >= 3 {
            1.0
        } else if matched_files == 2 {
            0.85
        } else {
            0.6
        };
        (coverage * sample_factor).clamp(0.0, 1.0)
    };

    let changes_needed = !folder_template.is_empty()
        && (folder_template != current_folder_template
            || (filename_detected && filename_template != current_filename_template));

    Ok(ArchiveStructureReport {
        archive_root,
        total_files,
        folder_count: folder_paths.len(),
        matched_files,
        coverage,
        confidence,
        examples: best_stats.examples,
        folder_template,
        filename_template,
        filename_detected,
        current_folder_template,
        current_filename_template,
        changes_needed,
        warnings,
    })
}

fn collect_media_samples(archive_root: &Path, config: &Config) -> Result<Vec<ArchiveMediaSample>> {
    let metadata_root = archive_root.join(ARCHIVE_METADATA_DIR);
    let quarantine_root = archive_root.join(&config.archive_dedup.quarantine_dir);
    let ignore_hidden = config.archive_dedup.ignore_hidden;
    let mut samples = Vec::new();
    let walker = WalkDir::new(archive_root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            let path = entry.path();
            if path.starts_with(&metadata_root) || path.starts_with(&quarantine_root) {
                return false;
            }
            if let Some(name) = entry.file_name().to_str() {
                if ignore_hidden && name.starts_with('.') {
                    return false;
                }
                if name.eq_ignore_ascii_case("@eaDir") || name.eq_ignore_ascii_case("#recycle") {
                    return false;
                }
            }
            true
        });
    for entry in walker.filter_map(|entry| entry.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(ext) = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_lowercase())
        else {
            continue;
        };
        if !config.accepts_extension(&ext) {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.len() == 0 {
            continue;
        }
        let relative = path.strip_prefix(archive_root).unwrap_or(path);
        let Some(relative_path) = relative.to_str() else {
            continue;
        };
        let parent = relative
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| {
                parent
                    .components()
                    .filter_map(|component| component.as_os_str().to_str())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let file_stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default()
            .to_string();
        samples.push(ArchiveMediaSample {
            relative_path: relative_path.replace('\\', "/"),
            parent_components: parent,
            file_stem,
        });
    }
    samples.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(samples)
}

/// Identify path depths where every (or nearly every) directory repeats the
/// same non-date name. These are stable category folders such as `Photos/` or
/// `Trips/` and should stay literal instead of becoming `{activity}`.
fn find_common_literal_segments(samples: &[ArchiveMediaSample]) -> HashMap<usize, String> {
    let mut out = HashMap::new();
    let max_depth = samples
        .iter()
        .map(|sample| sample.parent_components.len())
        .max()
        .unwrap_or(0);
    for depth in 0..max_depth {
        let mut values = BTreeSet::new();
        let mut considered = 0usize;
        let mut all_non_leaf = true;
        for sample in samples {
            let Some(segment) = sample.parent_components.get(depth) else {
                continue;
            };
            considered += 1;
            if sample.parent_components.len() <= depth + 1 {
                all_non_leaf = false;
            }
            values.insert(segment.as_str());
        }
        if considered == 0 || values.len() != 1 || !all_non_leaf {
            continue;
        }
        let value = values.into_iter().next().unwrap_or_default();
        if value.contains(['{', '}']) {
            continue;
        }
        let mut state = DateState::default();
        let classified = classify_segment(value, &mut state);
        if classified == "{activity}" && !value.trim().is_empty() {
            out.insert(depth, value.to_string());
        }
    }
    out
}

fn infer_folder_pattern(components: &[String], common_literals: &HashMap<usize, String>) -> String {
    let mut state = DateState::default();
    let mut parts = Vec::with_capacity(components.len());
    for (depth, segment) in components.iter().enumerate() {
        if common_literals
            .get(&depth)
            .is_some_and(|literal| literal == segment)
        {
            parts.push(segment.clone());
        } else {
            parts.push(classify_segment(segment, &mut state));
        }
    }
    parts.join("/")
}

fn classify_segment(segment: &str, state: &mut DateState) -> String {
    let trimmed = segment.trim();
    if trimmed.is_empty() {
        return "{activity}".into();
    }
    if let Some(pattern) = exact_date_pattern(trimmed) {
        if pattern.contains("{month}") {
            state.seen_month = true;
        }
        if pattern.contains("{day}") {
            state.seen_day = true;
        }
        return pattern;
    }
    if is_weekday(trimmed) {
        return "{weekday}".into();
    }
    if let Some(pattern) = date_prefixed_activity(trimmed, state) {
        return pattern;
    }
    if is_year(trimmed) {
        return "{year}".into();
    }
    if is_numeric(trimmed) {
        if let Some(number) = parse_small_number(trimmed) {
            if !state.seen_month && (1..=12).contains(&number) {
                state.seen_month = true;
                return "{month}".into();
            }
            if !state.seen_day && state.seen_month && (1..=31).contains(&number) {
                state.seen_day = true;
                return "{day}".into();
            }
        }
    }
    "{activity}".into()
}

fn exact_date_pattern(segment: &str) -> Option<String> {
    if let Some((year, sep, rest)) = split_year_separator(segment) {
        if let Some(month_pattern) = parse_month_day(rest, sep, year) {
            return Some(month_pattern);
        }
    }
    // Compact YYYYMMDD / YYYYMM.
    if segment.len() == 8 && segment.bytes().all(|b| b.is_ascii_digit()) {
        let year = parse_four_digit(&segment[0..4])?;
        let month = segment[4..6].parse::<u32>().ok()?;
        let day = segment[6..8].parse::<u32>().ok()?;
        if year >= 1900 && (1..=12).contains(&month) && (1..=31).contains(&day) {
            return Some("{year}{month}{day}".into());
        }
    }
    if segment.len() == 6 && segment.bytes().all(|b| b.is_ascii_digit()) {
        let year = parse_four_digit(&segment[0..4])?;
        let month = segment[4..6].parse::<u32>().ok()?;
        if year >= 1900 && (1..=12).contains(&month) {
            return Some("{year}{month}".into());
        }
    }
    None
}

fn split_year_separator(segment: &str) -> Option<(u32, char, &str)> {
    if segment.len() < 6 {
        return None;
    }
    let year_text = segment.get(0..4)?;
    let year = parse_four_digit(year_text)?;
    let sep = segment.as_bytes().get(4).copied()? as char;
    if !matches!(sep, '-' | '_' | '.' | ' ') {
        return None;
    }
    Some((year, sep, &segment[5..]))
}

fn parse_month_day(rest: &str, year_sep: char, year: u32) -> Option<String> {
    if year < 1900 {
        return None;
    }
    let (month_text, after_month) = take_digits(rest);
    if month_text.is_empty() || month_text.len() > 2 {
        return None;
    }
    let month = month_text.parse::<u32>().ok()?;
    if !(1..=12).contains(&month) {
        return None;
    }
    if after_month.is_empty() {
        return Some(format!("{{year}}{year_sep}{{month}}"));
    }
    let day_sep = after_month.chars().next()?;
    if !matches!(day_sep, '-' | '_' | '.' | ' ') {
        return None;
    }
    let after_day_sep = &after_month[day_sep.len_utf8()..];
    let (day_text, remaining) = take_digits(after_day_sep);
    if day_text.is_empty() || day_text.len() > 2 || !remaining.is_empty() {
        return None;
    }
    let day = day_text.parse::<u32>().ok()?;
    if !(1..=31).contains(&day) {
        return None;
    }
    if day_sep == year_sep {
        Some(format!("{{year}}{year_sep}{{month}}{year_sep}{{day}}"))
    } else {
        Some(format!("{{year}}{year_sep}{{month}}{day_sep}{{day}}"))
    }
}

fn date_prefixed_activity(segment: &str, state: &mut DateState) -> Option<String> {
    // Compact YYYYMMDD<sep>activity.
    if segment.len() > 9 && segment.as_bytes()[0..8].iter().all(|b| b.is_ascii_digit()) {
        let date = &segment[0..8];
        let year = parse_four_digit(&date[0..4])?;
        let month = date[4..6].parse::<u32>().ok()?;
        let day = date[6..8].parse::<u32>().ok()?;
        let sep = segment[8..].chars().next()?;
        let rest = segment[8 + sep.len_utf8()..].trim();
        if year >= 1900
            && (1..=12).contains(&month)
            && (1..=31).contains(&day)
            && matches!(sep, '-' | '_' | '.' | ' ')
            && !rest.is_empty()
        {
            state.seen_month = true;
            state.seen_day = true;
            return Some(format!("{{year}}{{month}}{{day}}{sep}{{activity}}"));
        }
    }

    // YYYY<sep>MM<sep>DD<sep>activity or YYYY<sep>MM<sep>activity.
    if segment.len() >= 8 {
        if let Some(year_text) = segment.get(0..4) {
            if let Some(year) = parse_four_digit(year_text) {
                if year >= 1900 {
                    let sep1 = segment.as_bytes().get(4).copied()? as char;
                    if matches!(sep1, '-' | '_' | '.' | ' ') {
                        let rest = &segment[5..];
                        if let Some(pattern) = parse_year_prefixed_activity(rest, sep1, state) {
                            return Some(pattern);
                        }
                    }
                }
            }
        }
    }

    // MM<sep>DD<sep>activity or MM<sep>activity.
    let (month_text, after_month) = take_digits(segment);
    if !month_text.is_empty() && month_text.len() <= 2 {
        if let Ok(month) = month_text.parse::<u32>() {
            if (1..=12).contains(&month) {
                if let Some(sep1) = after_month.chars().next() {
                    if matches!(sep1, '-' | '_' | '.' | ' ') {
                        let rest = &after_month[sep1.len_utf8()..];
                        if let Some(pattern) = parse_month_prefixed_activity(rest, sep1, state) {
                            return Some(pattern);
                        }
                    }
                }
            }
        }
    }
    None
}

fn parse_year_prefixed_activity(rest: &str, sep1: char, state: &mut DateState) -> Option<String> {
    let (month_text, after_month) = take_digits(rest);
    if month_text.is_empty() || month_text.len() > 2 {
        return None;
    }
    let month = month_text.parse::<u32>().ok()?;
    if !(1..=12).contains(&month) {
        return None;
    }
    let sep2 = after_month.chars().next()?;
    if !matches!(sep2, '-' | '_' | '.' | ' ') {
        return None;
    }
    let after_sep2 = &after_month[sep2.len_utf8()..];
    let (maybe_day, after_day) = take_digits(after_sep2);
    if !maybe_day.is_empty()
        && maybe_day.len() <= 2
        && (1..=31).contains(&maybe_day.parse::<u32>().ok()?)
    {
        if let Some(sep3) = after_day.chars().next() {
            if matches!(sep3, '-' | '_' | '.' | ' ') {
                let activity = after_day[sep3.len_utf8()..].trim();
                if !activity.is_empty() {
                    state.seen_month = true;
                    state.seen_day = true;
                    return Some(format!(
                        "{{year}}{sep1}{{month}}{sep2}{{day}}{sep3}{{activity}}"
                    ));
                }
            }
        }
    }
    let activity = after_sep2.trim();
    if activity.is_empty() {
        return None;
    }
    state.seen_month = true;
    Some(format!("{{year}}{sep1}{{month}}{sep2}{{activity}}"))
}

fn parse_month_prefixed_activity(rest: &str, sep1: char, state: &mut DateState) -> Option<String> {
    let (maybe_day, after_day) = take_digits(rest);
    if !maybe_day.is_empty()
        && maybe_day.len() <= 2
        && (1..=31).contains(&maybe_day.parse::<u32>().ok()?)
    {
        if let Some(sep2) = after_day.chars().next() {
            if matches!(sep2, '-' | '_' | '.' | ' ') {
                let activity = after_day[sep2.len_utf8()..].trim();
                if !activity.is_empty() {
                    state.seen_month = true;
                    state.seen_day = true;
                    return Some(format!("{{month}}{sep1}{{day}}{sep2}{{activity}}"));
                }
            }
        }
    }
    let activity = rest.trim();
    if activity.is_empty() {
        return None;
    }
    state.seen_month = true;
    Some(format!("{{month}}{sep1}{{activity}}"))
}

fn detect_filename_template(samples: &[ArchiveMediaSample], current: &str) -> DetectedFilename {
    if samples.is_empty() {
        return DetectedFilename::none(current);
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for sample in samples {
        if let Some(pattern) = exact_date_pattern(&sample.file_stem) {
            *counts.entry(pattern).or_default() += 1;
        }
    }
    let Some((pattern, count)) = counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
    else {
        return DetectedFilename::none(current);
    };
    let required = ((samples.len() as f32) * 0.8).ceil() as usize;
    if count >= required.max(2) {
        DetectedFilename {
            template: pattern,
            detected: true,
        }
    } else {
        DetectedFilename::none(current)
    }
}

struct DetectedFilename {
    template: String,
    detected: bool,
}

impl DetectedFilename {
    fn none(current: &str) -> Self {
        Self {
            template: current.to_string(),
            detected: false,
        }
    }
}

fn take_digits(input: &str) -> (&str, &str) {
    let end = input
        .bytes()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    input.split_at(end)
}

fn parse_four_digit(text: &str) -> Option<u32> {
    if text.len() != 4 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let year = text.parse::<u32>().ok()?;
    (1900..=2100).contains(&year).then_some(year)
}

fn is_year(segment: &str) -> bool {
    parse_four_digit(segment).is_some()
}

fn is_numeric(segment: &str) -> bool {
    !segment.is_empty() && segment.bytes().all(|byte| byte.is_ascii_digit())
}

fn parse_small_number(segment: &str) -> Option<u32> {
    if segment.len() > 2 || !segment.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    segment.parse().ok()
}

fn is_weekday(segment: &str) -> bool {
    matches!(
        segment.to_ascii_lowercase().as_str(),
        "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_archive() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn touch(root: &Path, relative: &str) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, b"media").unwrap();
    }

    fn config_for(root: &Path) -> Config {
        let mut config = Config::default();
        config.paths.archive_root = root.to_path_buf();
        config.scan.include_extensions = vec!["jpg".into(), "mp4".into()];
        config.archive_dedup.ignore_hidden = true;
        config
    }

    #[test]
    fn detects_year_month_activity_layout() {
        let dir = temp_archive();
        touch(dir.path(), "2024/06-birthday party/IMG_0001.jpg");
        touch(dir.path(), "2024/06-birthday party/IMG_0002.jpg");
        touch(dir.path(), "2025/12-trip/clip.mp4");

        let mut config = config_for(dir.path());
        config.folders.folder_template = "{year}/{month}".into();
        let report = detect_archive_structure(dir.path(), &config).unwrap();
        assert_eq!(report.folder_template, "{year}/{month}-{activity}");
        assert_eq!(report.filename_template, "{original_name}");
        assert!(!report.filename_detected);
        assert_eq!(report.total_files, 3);
        assert_eq!(report.matched_files, 3);
        assert!((report.coverage - 1.0).abs() < f32::EPSILON);
        assert!(report.changes_needed);
        assert_eq!(report.folder_count, 2);
        assert_eq!(
            report.examples,
            vec![
                "2024/06-birthday party/IMG_0001.jpg",
                "2024/06-birthday party/IMG_0002.jpg",
                "2025/12-trip/clip.mp4"
            ]
        );
    }

    #[test]
    fn detects_nested_year_month_day_layout() {
        let dir = temp_archive();
        touch(dir.path(), "2024/06/15/a.jpg");
        touch(dir.path(), "2024/07/04/b.jpg");

        let report = detect_archive_structure(dir.path(), &config_for(dir.path())).unwrap();
        assert_eq!(report.folder_template, "{year}/{month}/{day}");
        assert_eq!(report.matched_files, 2);
    }

    #[test]
    fn detects_combined_dates_and_underscores() {
        let dir = temp_archive();
        touch(dir.path(), "2024-06-15/beach/a.jpg");
        touch(dir.path(), "2024-07-04/dinner/b.jpg");

        let report = detect_archive_structure(dir.path(), &config_for(dir.path())).unwrap();
        assert_eq!(report.folder_template, "{year}-{month}-{day}/{activity}");
    }

    #[test]
    fn preserves_common_literal_root_and_separator() {
        let dir = temp_archive();
        touch(dir.path(), "Photos/2024/06_birthday/a.jpg");
        touch(dir.path(), "Photos/2025/12_trip/b.jpg");

        let report = detect_archive_structure(dir.path(), &config_for(dir.path())).unwrap();
        assert_eq!(report.folder_template, "Photos/{year}/{month}_{activity}");
    }

    #[test]
    fn detects_filename_date_pattern() {
        let dir = temp_archive();
        touch(dir.path(), "2024/2024-06-15.jpg");
        touch(dir.path(), "2024/2024-07-04.jpg");

        let report = detect_archive_structure(dir.path(), &config_for(dir.path())).unwrap();
        assert!(report.filename_detected);
        assert_eq!(report.filename_template, "{year}-{month}-{day}");
    }

    #[test]
    fn flat_archive_has_no_folder_pattern() {
        let dir = temp_archive();
        touch(dir.path(), "a.jpg");
        touch(dir.path(), "b.jpg");

        let report = detect_archive_structure(dir.path(), &config_for(dir.path())).unwrap();
        assert!(!report.has_folder_pattern());
        assert_eq!(report.matched_files, 0);
        assert_eq!(report.folder_template, "");
        assert!(!report.changes_needed);
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.contains("archive root")));
    }

    #[test]
    fn ignores_metadata_hidden_and_non_media() {
        let dir = temp_archive();
        touch(dir.path(), "2024/06-event/a.jpg");
        touch(dir.path(), ".media-sorterr/quarantine/x.jpg");
        touch(dir.path(), ".hidden/2025/01-other/b.jpg");
        touch(dir.path(), "2024/06-event/notes.txt");

        let report = detect_archive_structure(dir.path(), &config_for(dir.path())).unwrap();
        assert_eq!(report.total_files, 1);
        assert_eq!(report.folder_template, "{year}/{month}-{activity}");
    }

    #[test]
    fn reports_mixed_layout_coverage_and_other_pattern() {
        let dir = temp_archive();
        touch(dir.path(), "2024/06-event/a.jpg");
        touch(dir.path(), "2024/06-event/b.jpg");
        touch(dir.path(), "2024/06-event/c.jpg");
        touch(dir.path(), "random/loose/d.jpg");

        let report = detect_archive_structure(dir.path(), &config_for(dir.path())).unwrap();
        assert_eq!(report.folder_template, "{year}/{month}-{activity}");
        assert_eq!(report.matched_files, 3);
        assert_eq!(report.total_files, 4);
        assert!(report.coverage < 1.0);
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.contains("different layout")));
    }

    #[test]
    fn apply_to_updates_only_detected_templates() {
        let dir = temp_archive();
        touch(dir.path(), "2024/06-event/a.jpg");
        touch(dir.path(), "2024/07-event/b.jpg");
        let mut config = config_for(dir.path());
        config.folders.folder_template = "{year}/{month}".into();
        config.folders.filename_template = "{year}-{activity}".into();
        let report = detect_archive_structure(dir.path(), &config).unwrap();
        assert!(report.apply_to(&mut config).unwrap());
        assert_eq!(config.folders.folder_template, "{year}/{month}-{activity}");
        // No filename pattern was detected, so the configured filename template stays.
        assert_eq!(config.folders.filename_template, "{year}-{activity}");
    }

    #[test]
    fn flat_archive_apply_ignores_detected_filename_pattern() {
        let dir = temp_archive();
        touch(dir.path(), "2024-06-15.jpg");
        touch(dir.path(), "2024-07-04.jpg");
        let mut config = config_for(dir.path());
        config.folders.filename_template = "{original_name}".into();
        let report = detect_archive_structure(dir.path(), &config).unwrap();
        assert!(!report.has_folder_pattern());
        assert!(report.filename_detected);
        assert!(!report.changes_needed);
        assert!(!report.apply_to(&mut config).unwrap());
        assert_eq!(config.folders.filename_template, "{original_name}");
    }

    #[test]
    fn same_layout_needs_no_change() {
        let dir = temp_archive();
        touch(dir.path(), "2024/06-event/a.jpg");
        let mut config = config_for(dir.path());
        config.folders.folder_template = "{year}/{month}-{activity}".into();
        let report = detect_archive_structure(dir.path(), &config).unwrap();
        assert!(!report.changes_needed);
        assert!(!report.apply_to(&mut config).unwrap());
    }
}
