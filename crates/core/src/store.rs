use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::types::{
    AnalysisPlan, ArchiveIndexEntry, ArchiveIndexFile, PlanListItem, RunListItem, RunRecord,
};

/// File-backed state. A single planner/executor process is assumed; the design
/// favors inspectable JSON over a database. All mutations are atomic renames.
///
/// Durable run records live with the archive under
/// `<archive>/.media-sorterr/runs/`. Everything else is scratch: plans,
/// settling observations, caches, and events go to a work directory that can be
/// deleted at any time.
#[derive(Debug, Clone)]
pub struct StateStore {
    work_root: PathBuf,
    metadata_root: PathBuf,
}

impl StateStore {
    pub fn new(work_root: impl Into<PathBuf>, metadata_root: impl Into<PathBuf>) -> Self {
        Self {
            work_root: work_root.into(),
            metadata_root: metadata_root.into(),
        }
    }

    pub fn from_config(config: &crate::config::Config) -> Self {
        Self::new(config.work_dir(), config.archive_metadata_dir())
    }

    pub fn work_root(&self) -> &Path {
        &self.work_root
    }

    pub fn metadata_root(&self) -> &Path {
        &self.metadata_root
    }

    pub fn plans_dir(&self) -> PathBuf {
        self.work_root.join("plans")
    }

    pub fn runs_dir(&self) -> PathBuf {
        self.metadata_root.join("runs")
    }

    pub fn observations_path(&self) -> PathBuf {
        self.work_root.join("observations.json")
    }

    pub fn archive_index_path(&self) -> PathBuf {
        self.work_root.join("archive-index.json")
    }

    pub fn geocode_cache_path(&self) -> PathBuf {
        self.work_root.join("geocode-cache.json")
    }

    pub fn archive_labels_path(&self) -> PathBuf {
        self.work_root.join("archive-labels.json")
    }

    pub fn events_path(&self) -> PathBuf {
        self.work_root.join("events.ndjson")
    }

    /// Scratch directories. Cheap to recreate; safe to delete.
    pub fn ensure(&self) -> Result<()> {
        for dir in [&self.work_root, &self.plans_dir()] {
            fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        Ok(())
    }

    /// Durable archive-owned directories. Created only when a record is
    /// actually written, so analysis never writes into the archive.
    fn ensure_metadata(&self) -> Result<()> {
        for dir in [&self.metadata_root, &self.runs_dir()] {
            fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        Ok(())
    }

    // -- plans ---------------------------------------------------------------

    pub fn plan_path(&self, batch_id: &str) -> PathBuf {
        self.plans_dir().join(format!("{}.json", safe_id(batch_id)))
    }

    pub fn save_plan(&self, plan: &AnalysisPlan) -> Result<()> {
        self.ensure()?;
        let path = self.plan_path(&plan.batch_id);
        atomic_write_json(&path, plan).with_context(|| format!("save plan {}", path.display()))
    }

    pub fn load_plan(&self, batch_id: &str) -> Result<AnalysisPlan> {
        let path = self.plan_path(batch_id);
        let bytes = fs::read(&path).with_context(|| format!("read plan {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("parse plan {}", path.display()))
    }

    pub fn list_plans(&self) -> Result<Vec<PlanListItem>> {
        let dir = self.plans_dir();
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in fs::read_dir(&dir).with_context(|| format!("list {}", dir.display()))? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            match fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<AnalysisPlan>(&b).ok())
            {
                Some(plan) => out.push(plan.list_item()),
                None => tracing::warn!(path = %path.display(), "skipping unreadable plan"),
            }
        }
        out.sort_by_key(|p| std::cmp::Reverse(p.created_at));
        Ok(out)
    }

    pub fn delete_plan(&self, batch_id: &str) -> Result<()> {
        let path = self.plan_path(batch_id);
        if path.exists() {
            fs::remove_file(&path).with_context(|| format!("remove {}", path.display()))?;
        }
        Ok(())
    }

    // -- runs -------------------------------------------------------------

    pub fn run_path(&self, batch_id: &str) -> PathBuf {
        self.runs_dir().join(format!("{}.json", safe_id(batch_id)))
    }

    pub fn save_run(&self, run: &RunRecord) -> Result<()> {
        self.ensure_metadata()?;
        let path = self.run_path(&run.batch_id);
        atomic_write_json(&path, run).with_context(|| format!("save run {}", path.display()))
    }

    pub fn load_run(&self, batch_id: &str) -> Result<RunRecord> {
        let path = self.run_path(batch_id);
        let bytes = fs::read(&path).with_context(|| format!("read run {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("parse run {}", path.display()))
    }

    pub fn run_exists(&self, batch_id: &str) -> bool {
        self.run_path(batch_id).is_file()
    }

    pub fn list_runs(&self) -> Result<Vec<RunListItem>> {
        let dir = self.runs_dir();
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in fs::read_dir(&dir).with_context(|| format!("list {}", dir.display()))? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            match fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<RunRecord>(&b).ok())
            {
                Some(run) => out.push(run.list_item()),
                None => tracing::warn!(path = %path.display(), "skipping unreadable run"),
            }
        }
        out.sort_by_key(|p| std::cmp::Reverse(p.created_at));
        Ok(out)
    }

    // -- archive index -------------------------------------------------------

    pub fn load_archive_index(&self) -> Result<ArchiveIndexFile> {
        let path = self.archive_index_path();
        if !path.is_file() {
            return Ok(ArchiveIndexFile::default());
        }
        let bytes = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))
    }

    pub fn save_archive_index(&self, index: &ArchiveIndexFile) -> Result<()> {
        self.ensure()?;
        atomic_write_json(&self.archive_index_path(), index).context("save archive index")
    }

    pub fn archive_index_insert(
        &self,
        mut index: ArchiveIndexFile,
        entry: ArchiveIndexEntry,
    ) -> Result<ArchiveIndexFile> {
        index.entries.insert(entry.sha256.clone(), entry);
        index.updated_at = Utc::now();
        self.save_archive_index(&index)?;
        Ok(index)
    }

    // -- events --------------------------------------------------------------

    pub fn load_archive_labels(&self) -> Result<crate::archive_learning::ArchiveLabelIndex> {
        let path = self.archive_labels_path();
        if !path.is_file() {
            return Ok(crate::archive_learning::ArchiveLabelIndex::default());
        }
        let bytes = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))
    }

    pub fn save_archive_labels(
        &self,
        index: &crate::archive_learning::ArchiveLabelIndex,
    ) -> Result<()> {
        self.ensure()?;
        atomic_write_json(&self.archive_labels_path(), index).context("save archive label index")
    }

    // -- events --------------------------------------------------------------

    pub fn append_event(
        &self,
        kind: &str,
        batch_id: Option<&str>,
        detail: serde_json::Value,
    ) -> Result<()> {
        self.ensure()?;
        #[derive(Serialize)]
        struct Event<'a> {
            at: DateTime<Utc>,
            kind: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            batch_id: Option<&'a str>,
            detail: serde_json::Value,
        }
        let event = Event {
            at: Utc::now(),
            kind,
            batch_id,
            detail,
        };
        let mut line = serde_json::to_vec(&event)?;
        line.push(b'\n');
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.events_path())
            .context("open events.ndjson")?;
        file.write_all(&line).context("append events.ndjson")?;
        file.sync_data().ok();
        Ok(())
    }
}

/// Make an externally-supplied id safe to use as a filename.
pub fn safe_id(id: &str) -> String {
    let filtered: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if filtered.is_empty() || filtered == "." || filtered == ".." {
        "invalid".into()
    } else {
        filtered
    }
}

// ---------------------------------------------------------------------------
// Atomic writes
// ---------------------------------------------------------------------------

pub fn atomic_write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    atomic_write(path, &bytes)
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    let file_name = path
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| "state.json".into());
    let tmp = parent.join(format!(".{file_name}.tmp-{}", Uuid::new_v4().simple()));

    let result = (|| -> io::Result<()> {
        let mut file = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        replace_file(&tmp, path)?;
        sync_dir(parent);
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.with_context(|| format!("atomic write {}", path.display()))?;
    Ok(())
}

fn replace_file(tmp: &Path, path: &Path) -> io::Result<()> {
    match fs::rename(tmp, path) {
        Ok(()) => Ok(()),
        Err(_) if cfg!(windows) && path.exists() => {
            // std::fs::rename cannot replace an existing file on Windows.
            fs::remove_file(path)?;
            fs::rename(tmp, path)
        }
        Err(err) => Err(err),
    }
}

fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    {
        if let Ok(f) = File::open(dir) {
            let _ = f.sync_all();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

// ---------------------------------------------------------------------------
// Archive index helpers
// ---------------------------------------------------------------------------

/// Convenience wrapper used by the planner/executor.
pub fn archive_lookup<'a>(
    index: &'a ArchiveIndexFile,
    sha256: &str,
) -> Option<&'a ArchiveIndexEntry> {
    index.entries.get(sha256)
}

pub fn archive_by_path(index: &ArchiveIndexFile) -> BTreeMap<&Path, &ArchiveIndexEntry> {
    index
        .entries
        .values()
        .map(|e| (e.path.as_path(), e))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[test]
    fn atomic_json_roundtrip_and_safe_id() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/x.json");
        #[derive(Serialize, Deserialize, PartialEq, Debug)]
        struct V {
            a: u32,
        }
        atomic_write_json(&path, &V { a: 7 }).unwrap();
        let back: V = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(back, V { a: 7 });
        assert_eq!(safe_id("../../x"), ".._.._x");
        assert_eq!(safe_id("batch-1"), "batch-1");
    }

    #[test]
    fn plans_and_runs_list() {
        let dir = tempfile::tempdir().unwrap();
        let store = StateStore::new(dir.path(), dir.path().join("archive-meta"));
        store.ensure().unwrap();
        assert!(store.list_plans().unwrap().is_empty());
        assert!(store.list_runs().unwrap().is_empty());
    }
}
