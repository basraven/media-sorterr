use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use walkdir::{DirEntry, WalkDir};

use crate::config::Config;
use crate::settling::{system_time_to_utc, SettleStatus, SettlingGuard};
use crate::types::MediaKind;

pub(crate) const IGNORED_DIR_NAMES: &[&str] = &[
    "@eaDir",
    "#recycle",
    "System Volume Information",
    "$RECYCLE.BIN",
    ".Trash",
    ".Trashes",
];

pub(crate) const IGNORED_FILE_NAMES: &[&str] = &["thumbs.db", "desktop.ini"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LandingFile {
    pub path: PathBuf,
    pub relative_path: PathBuf,
    pub size_bytes: u64,
    pub mtime: DateTime<Utc>,
    pub media_kind: MediaKind,
    pub extension: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScanReport {
    /// Eligible files: stable size/mtime for the settling window.
    pub ready: Vec<LandingFile>,
    /// Files observed but not yet eligible; `settle_remaining_secs` is the max wait.
    pub pending: Vec<LandingFile>,
    pub pending_max_remaining_secs: u64,
    pub ignored: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ScanOptions {
    pub wait_for_settling: bool,
    pub max_wait: Duration,
}

/// Walk the landing zone and classify files using the persisted settling guard.
/// Strictly read-only: only metadata and the guard state file are touched.
pub fn scan_landing(
    config: &Config,
    guard: &mut SettlingGuard,
    options: &mut ScanOptions,
) -> Result<ScanReport> {
    let start = std::time::Instant::now();
    let mut report = scan_once(config, guard)?;
    loop {
        if !options.wait_for_settling
            || report.pending.is_empty()
            || start.elapsed() >= options.max_wait
        {
            break;
        }
        let remaining = report.pending_max_remaining_secs.clamp(1, 2);
        std::thread::sleep(Duration::from_secs(remaining));
        report = scan_once(config, guard)?;
    }
    report.warnings.push(format!(
        "scanned {} eligible, {} settling, {} ignored",
        report.ready.len(),
        report.pending.len(),
        report.ignored
    ));
    guard.save_if_dirty()?;
    Ok(report)
}

fn scan_once(config: &Config, guard: &mut SettlingGuard) -> Result<ScanReport> {
    let root = std::path::absolute(&config.paths.landing_zone).with_context(|| {
        format!(
            "resolve landing zone {}",
            config.paths.landing_zone.display()
        )
    })?;
    let canonical_root = root
        .canonicalize()
        .with_context(|| format!("canonicalize landing zone {}", root.display()))?;
    let now = Utc::now();
    let mut report = ScanReport::default();
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();

    let mut walker = WalkDir::new(&root)
        .follow_links(config.scan.follow_symlinks)
        .into_iter();
    if !config.scan.recursive {
        walker = WalkDir::new(&root)
            .max_depth(1)
            .follow_links(config.scan.follow_symlinks)
            .into_iter();
    }

    for entry in walker.filter_entry(|e| !should_skip_dir(e, config)) {
        let entry = match entry {
            Ok(e) => e,
            Err(err) => {
                report.warnings.push(format!("walk error: {err}"));
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if should_skip_file(&entry, config) {
            report.ignored += 1;
            continue;
        }
        let Some(ext) = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
        else {
            report.ignored += 1;
            continue;
        };
        if !config.accepts_extension(&ext) {
            report.ignored += 1;
            continue;
        }
        if config.scan.follow_symlinks {
            // Even followed links must not escape the landing root.
            match path.canonicalize() {
                Ok(canonical) if canonical.starts_with(&canonical_root) => {}
                Ok(canonical) => {
                    report.warnings.push(format!(
                        "skipping symlink escape {} -> {}",
                        path.display(),
                        canonical.display()
                    ));
                    report.ignored += 1;
                    continue;
                }
                Err(err) => {
                    report
                        .warnings
                        .push(format!("cannot resolve {}: {err}", path.display()));
                    report.ignored += 1;
                    continue;
                }
            }
        }
        let metadata = match entry.metadata() {
            Ok(m) => m,
            Err(err) => {
                report
                    .warnings
                    .push(format!("metadata {}: {err}", path.display()));
                report.ignored += 1;
                continue;
            }
        };
        if metadata.len() == 0 {
            report
                .warnings
                .push(format!("skipping zero-byte file {}", path.display()));
            report.ignored += 1;
            continue;
        }
        let mtime = metadata.modified().map(system_time_to_utc).unwrap_or(now);
        let kind = media_kind_for_extension(&ext);
        let rel = path.strip_prefix(&root).unwrap_or(path).to_path_buf();
        seen_paths.insert(path.to_path_buf());

        let status = guard.observe(path, metadata.len(), mtime, now);
        let file = LandingFile {
            path: path.to_path_buf(),
            relative_path: rel,
            size_bytes: metadata.len(),
            mtime,
            media_kind: kind,
            extension: ext,
        };
        match status {
            SettleStatus::Ready => report.ready.push(file),
            SettleStatus::Pending { remaining_secs, .. } => {
                report.pending_max_remaining_secs =
                    report.pending_max_remaining_secs.max(remaining_secs);
                report.pending.push(file);
            }
        }
    }

    guard.retain_paths(&seen_paths);
    report.ready.sort_by(|a, b| a.path.cmp(&b.path));
    report.pending.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(report)
}

fn should_skip_dir(entry: &DirEntry, config: &Config) -> bool {
    if entry.depth() == 0 {
        return false;
    }
    let Some(name) = entry.file_name().to_str() else {
        return true;
    };
    if IGNORED_DIR_NAMES
        .iter()
        .any(|ignored| name.eq_ignore_ascii_case(ignored))
    {
        return true;
    }
    if config.scan.ignore_hidden && name.starts_with('.') {
        return true;
    }
    if entry.file_type().is_symlink() && !config.scan.follow_symlinks {
        return true;
    }
    false
}

fn should_skip_file(entry: &DirEntry, config: &Config) -> bool {
    let Some(name) = entry.file_name().to_str() else {
        return true;
    };
    if config.scan.ignore_hidden && name.starts_with('.') {
        return true;
    }
    if IGNORED_FILE_NAMES
        .iter()
        .any(|ignored| name.eq_ignore_ascii_case(ignored))
    {
        return true;
    }
    if entry.file_type().is_symlink() && !config.scan.follow_symlinks {
        return true;
    }
    false
}

pub fn media_kind_for_extension(ext: &str) -> MediaKind {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" | "png" | "tif" | "tiff" | "heic" | "heif" | "webp" | "avif" | "dng"
        | "cr2" | "nef" | "arw" | "raf" | "orf" | "rw2" => MediaKind::Photo,
        "mp4" | "mov" | "m4v" | "3gp" | "mkv" | "webm" | "avi" | "mpg" | "mpeg" | "wmv" | "mts"
        | "m2ts" => MediaKind::Video,
        _ => MediaKind::Other,
    }
}

/// Convert a landing-relative path to a display string; non-UTF-8 paths are a
/// documented unsupported edge (the GUI/JSON contract is UTF-8).
pub fn display_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settling::SettlingGuard;

    fn test_config(dir: &Path) -> Config {
        let mut config = Config::default();
        config.paths.landing_zone = dir.to_path_buf();
        config.paths.archive_root = dir.join("archive");
        config.paths.work_dir = Some(dir.join("work"));
        config.scan.settle_window_secs = 0;
        config.scan.settle_max_wait_secs = 0;
        config
    }

    #[test]
    fn scans_only_media_and_ignores_hidden() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.jpg"), b"x").unwrap();
        std::fs::write(dir.path().join("b.txt"), b"x").unwrap();
        std::fs::write(dir.path().join(".hidden.jpg"), b"x").unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/c.mp4"), b"x").unwrap();
        let config = test_config(dir.path());
        let mut guard = SettlingGuard::load(dir.path().join("obs.json"), Duration::ZERO).unwrap();
        let mut opts = ScanOptions::default();
        let report = scan_landing(&config, &mut guard, &mut opts).unwrap();
        let names: Vec<_> = report
            .ready
            .iter()
            .map(|f| f.relative_path.to_string_lossy().to_string())
            .collect();
        assert!(names.contains(&"a.jpg".to_string()));
        assert!(names.contains(&"sub/c.mp4".to_string()));
        assert!(!names.iter().any(|n| n.contains("hidden")));
        assert!(!names.iter().any(|n| n.ends_with("b.txt")));
        assert_eq!(report.ready.len(), 2);
        assert_eq!(report.ignored, 1);
    }

    #[test]
    fn recursive_false_stays_top_level() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/c.mp4"), b"x").unwrap();
        let mut config = test_config(dir.path());
        config.scan.recursive = false;
        let mut guard = SettlingGuard::load(dir.path().join("obs.json"), Duration::ZERO).unwrap();
        let report = scan_landing(&config, &mut guard, &mut ScanOptions::default()).unwrap();
        assert!(report.ready.is_empty());
    }
}
