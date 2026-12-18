//! Read-only storage diagnostics and shared safety guards.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::config::{Config, ARCHIVE_METADATA_DIR};
use crate::scanner::{IGNORED_DIR_NAMES, IGNORED_FILE_NAMES};
use crate::store::StateStore;
use crate::types::{PlanKind, PlanStatus};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageStatus {
    pub landing_zone: PathBuf,
    pub archive_root: PathBuf,
    pub landing_exists: bool,
    pub landing_has_media: bool,
    pub archive_exists: bool,
    pub archive_has_media: bool,
}

/// Check whether `root` contains at least one non-empty, eligible media file
/// matching the actual scan rules for `kind` (`Landing` uses `[scan]` recursion,
/// hidden, symlink, ignored-name, extension, and zero-byte rules; `ArchiveDedup`
/// uses the archive-scan rules and skips `.media-sorterr` and quarantine).
pub fn directory_has_media(root: &Path, config: &Config, kind: PlanKind) -> bool {
    if !root.is_dir() {
        return false;
    }
    match kind {
        PlanKind::Landing => landing_has_media(root, config),
        PlanKind::ArchiveDedup => archive_has_media(root, config),
    }
}

fn landing_has_media(root: &Path, config: &Config) -> bool {
    let Ok(canonical_root) = root.canonicalize() else {
        return false;
    };
    let mut walker = WalkDir::new(root).follow_links(config.scan.follow_symlinks);
    if !config.scan.recursive {
        walker = walker.max_depth(1);
    }
    for entry in walker
        .into_iter()
        .filter_entry(|entry| !skip_landing_dir(entry, config))
        .filter_map(|entry| entry.ok())
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if skip_landing_file(path, config) {
            continue;
        }
        let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
            continue;
        };
        if !config.accepts_extension(ext) {
            continue;
        }
        if config.scan.follow_symlinks {
            match path.canonicalize() {
                Ok(canonical) if canonical.starts_with(&canonical_root) => {}
                _ => continue,
            }
        }
        if entry
            .metadata()
            .map(|metadata| metadata.len() > 0)
            .unwrap_or(false)
        {
            return true;
        }
    }
    false
}

fn skip_landing_dir(entry: &walkdir::DirEntry, config: &Config) -> bool {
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
    entry.file_type().is_symlink() && !config.scan.follow_symlinks
}

fn skip_landing_file(path: &Path, config: &Config) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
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
    if !config.scan.follow_symlinks {
        if let Ok(metadata) = path.symlink_metadata() {
            if metadata.file_type().is_symlink() {
                return true;
            }
        }
    }
    false
}

fn archive_has_media(root: &Path, config: &Config) -> bool {
    let metadata_root = root.join(ARCHIVE_METADATA_DIR);
    let quarantine_root = root.join(&config.archive_dedup.quarantine_dir);
    let ignore_hidden = config.archive_dedup.ignore_hidden;
    for entry in WalkDir::new(root)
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
        })
        .filter_map(|entry| entry.ok())
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
            continue;
        };
        if !config.accepts_extension(ext) {
            continue;
        }
        if entry
            .metadata()
            .map(|metadata| metadata.len() > 0)
            .unwrap_or(false)
        {
            return true;
        }
    }
    false
}

/// Snapshot the live storage checks exposed by the server API and CLI.
pub fn storage_status(config: &Config) -> StorageStatus {
    let landing_exists = config.paths.landing_zone.is_dir();
    let archive_exists = config.paths.archive_root.is_dir();
    StorageStatus {
        landing_zone: config.paths.landing_zone.clone(),
        archive_root: config.paths.archive_root.clone(),
        landing_exists,
        landing_has_media: landing_exists
            && directory_has_media(&config.paths.landing_zone, config, PlanKind::Landing),
        archive_exists,
        archive_has_media: archive_exists
            && directory_has_media(&config.paths.archive_root, config, PlanKind::ArchiveDedup),
    }
}

/// Clear error used by both the API and CLI when an analysis target has no
/// supported, non-hidden media files.
pub fn media_missing_message(kind: PlanKind, path: &Path) -> String {
    match kind {
        PlanKind::Landing => format!(
            "Landing folder is empty: {}. Choose a different landing folder before analyzing.",
            path.display()
        ),
        PlanKind::ArchiveDedup => format!(
            "Archive folder is empty: {}. Choose a different archive folder before scanning.",
            path.display()
        ),
    }
}

/// Reject a new scan/reopen while an earlier plan is still active, matching the
/// server's shared serialized-run policy.
pub fn active_run_guard(store: &StateStore) -> Result<()> {
    for plan in store.list_plans()? {
        if matches!(
            plan.status,
            PlanStatus::Draft | PlanStatus::Approved | PlanStatus::Executing
        ) {
            bail!(
                "Run {} is still in progress ({}). Finish, decline, or roll back it before \
                 starting another analysis.",
                plan.batch_id,
                plan_status_label(plan.status)
            );
        }
    }
    Ok(())
}

fn plan_status_label(status: PlanStatus) -> &'static str {
    match status {
        PlanStatus::Draft => "draft",
        PlanStatus::Approved => "approved",
        PlanStatus::Executing => "executing",
        PlanStatus::Completed => "completed",
        PlanStatus::PartiallyCompleted => "partially_completed",
        PlanStatus::Failed => "failed",
        PlanStatus::RolledBack => "rolled_back",
        PlanStatus::Declined => "declined",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        let mut config = Config::default();
        config.scan.include_extensions = vec!["jpg".into()];
        config
    }

    #[test]
    fn landing_media_check_matches_scanner_rules() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("zero.jpg"), b"").unwrap();
        assert!(!directory_has_media(
            dir.path(),
            &config(),
            PlanKind::Landing
        ));

        std::fs::write(dir.path().join(".hidden.jpg"), b"x").unwrap();
        assert!(!directory_has_media(
            dir.path(),
            &config(),
            PlanKind::Landing
        ));
        let mut visible = config();
        visible.scan.ignore_hidden = false;
        assert!(directory_has_media(dir.path(), &visible, PlanKind::Landing));

        let mut recursive = config();
        recursive.scan.ignore_hidden = true;
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/nested.jpg"), b"x").unwrap();
        assert!(directory_has_media(
            dir.path(),
            &recursive,
            PlanKind::Landing
        ));
        recursive.scan.recursive = false;
        assert!(!directory_has_media(
            dir.path(),
            &recursive,
            PlanKind::Landing
        ));
    }

    #[test]
    fn archive_media_check_skips_metadata_quarantine_and_zero_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let config = config();
        std::fs::create_dir_all(dir.path().join(".media-sorterr/quarantine/2024")).unwrap();
        std::fs::write(
            dir.path().join(".media-sorterr/quarantine/2024/q.jpg"),
            b"x",
        )
        .unwrap();
        assert!(!directory_has_media(
            dir.path(),
            &config,
            PlanKind::ArchiveDedup
        ));

        std::fs::write(dir.path().join("zero.jpg"), b"").unwrap();
        assert!(!directory_has_media(
            dir.path(),
            &config,
            PlanKind::ArchiveDedup
        ));
        std::fs::create_dir_all(dir.path().join("2024/06-event")).unwrap();
        std::fs::write(dir.path().join("2024/06-event/a.jpg"), b"x").unwrap();
        assert!(directory_has_media(
            dir.path(),
            &config,
            PlanKind::ArchiveDedup
        ));
    }
}
