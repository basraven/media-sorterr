//! Shared editable-settings validation, archive auto-detection, and persistence.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::archive_structure::{detect_archive_structure, ArchiveStructureReport};
use crate::config::{Config, EditableSettings};

#[derive(Debug)]
pub struct PreparedSettings {
    pub next: Config,
    pub archive_structure: Option<ArchiveStructureReport>,
    pub archive_structure_applied: bool,
}

/// Apply editable settings onto a live config, validate them, and infer the
/// archive layout when the archive root changed without an explicit template
/// edit. Used by both the server settings API and offline CLI `settings set`.
pub fn prepare_settings(current: &Config, settings: &EditableSettings) -> Result<PreparedSettings> {
    let mut next = settings.apply_to(current);
    next.normalize();
    next.ensure_landing_zone()?;
    if next.paths.create_archive_root {
        next.ensure_archive_root()?;
    } else if !next.paths.archive_root.as_os_str().is_empty() && !next.paths.archive_root.is_dir() {
        bail!(
            "archive folder does not exist or is not a folder: {} (create it or enable \
             paths.create_archive_root)",
            next.paths.archive_root.display()
        );
    }

    let archive_changed = !same_path(&current.paths.archive_root, &next.paths.archive_root);
    let templates_unchanged = next.folders.folder_template == current.folders.folder_template
        && next.folders.filename_template == current.folders.filename_template;
    let mut archive_structure = None;
    let mut archive_structure_applied = false;
    if archive_changed
        && templates_unchanged
        && next.folders.auto_detect_from_archive
        && next.paths.archive_root.is_dir()
    {
        match detect_archive_structure(&next.paths.archive_root, &next) {
            Ok(report) => {
                let report = if report.has_folder_pattern() && report.confidence >= 0.5 {
                    match report.apply_to(&mut next) {
                        Ok(true) => {
                            archive_structure_applied = true;
                            let mut applied_report = report;
                            applied_report.current_folder_template =
                                next.folders.folder_template.clone();
                            applied_report.current_filename_template =
                                next.folders.filename_template.clone();
                            applied_report.changes_needed = false;
                            applied_report
                        }
                        Ok(false) => report,
                        Err(err) => {
                            tracing::warn!(
                                error = %format!("{err:#}"),
                                "detected archive layout was not usable"
                            );
                            report
                        }
                    }
                } else {
                    report
                };
                archive_structure = Some(report);
            }
            Err(err) => {
                tracing::warn!(
                    error = %format!("{err:#}"),
                    "archive layout scan failed while changing archive folder"
                );
            }
        }
    }

    next.validate()?;
    Ok(PreparedSettings {
        next,
        archive_structure,
        archive_structure_applied,
    })
}

/// Apply a manually detected layout report to a copy of the current config.
/// Returns the validated config and whether any template actually changed.
pub fn config_with_archive_structure(
    current: &Config,
    report: &ArchiveStructureReport,
) -> Result<(Config, bool)> {
    let mut next = current.clone();
    let changed = report.apply_to(&mut next)?;
    if changed {
        next.normalize();
        next.validate()?;
    }
    Ok((next, changed))
}

/// Persist the editable projection of `next`. When the archive root moved, save
/// the same override under the previous archive metadata directory too so a
/// restart from either path still sees the active settings.
pub fn save_editable_settings(current: &Config, next: &Config) -> Result<PathBuf> {
    let settings_path = next.settings_path();
    let editable = EditableSettings::from_config(next);
    let current_settings_path = current.settings_path();
    if !current.paths.archive_root.as_os_str().is_empty()
        && !same_path(&current.paths.archive_root, &next.paths.archive_root)
    {
        let old_metadata = current.archive_metadata_dir();
        std::fs::create_dir_all(&old_metadata)
            .with_context(|| format!("create {}", old_metadata.display()))?;
        editable
            .save(&current_settings_path)
            .with_context(|| format!("save settings {}", current_settings_path.display()))?;
    }
    let new_metadata = next.archive_metadata_dir();
    std::fs::create_dir_all(&new_metadata)
        .with_context(|| format!("create {}", new_metadata.display()))?;
    editable
        .save(&settings_path)
        .with_context(|| format!("save settings {}", settings_path.display()))?;
    Ok(settings_path)
}

fn same_path(a: &Path, b: &Path) -> bool {
    let resolve = |path: &Path| {
        path.canonicalize()
            .or_else(|_| std::path::absolute(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    resolve(a) == resolve(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_detect_requires_confidence_but_manual_apply_accepts_detected_pattern() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let landing = root.join("landing");
        let old_archive = root.join("old-archive");
        let new_archive = root.join("new-archive");
        for path in [&landing, &old_archive] {
            std::fs::create_dir_all(path).unwrap();
        }
        let write = |relative: &str| {
            let path = new_archive.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        };
        // The dominant pattern is non-default but only has 50% coverage, so
        // its confidence (coverage * sample factor) falls below the automatic
        // apply threshold of 0.5.
        write("2024/06/15/a.jpg");
        write("2024/06/15/b.jpg");
        write("2020/Event/c.jpg");
        write("2021/Event/d.jpg");

        let mut current = Config::default();
        current.paths.landing_zone = landing.clone();
        current.paths.archive_root = old_archive.clone();
        current.paths.work_dir = Some(root.join("work"));
        current.paths.create_archive_root = true;
        current.normalize();
        current.validate().unwrap();

        let mut editable = EditableSettings::from_config(&current);
        editable.paths.archive_root = new_archive.clone();
        let prepared = prepare_settings(&current, &editable).unwrap();
        assert_eq!(prepared.next.paths.archive_root, new_archive);
        assert_eq!(
            prepared.next.folders.folder_template, current.folders.folder_template,
            "low-confidence layout must not be auto-applied"
        );
        assert!(!prepared.archive_structure_applied);
        let report = prepared.archive_structure.expect("scan report");
        assert!(report.has_folder_pattern());
        assert!(report.confidence < 0.5);
        assert_eq!(report.folder_template, "{year}/{activity}");

        let (manual, changed) = config_with_archive_structure(&current, &report).unwrap();
        assert!(changed);
        assert_eq!(manual.folders.folder_template, "{year}/{activity}");
        assert_eq!(
            manual.folders.filename_template,
            current.folders.filename_template
        );
    }
}
