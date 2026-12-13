//! Archive-side advanced deduplication.
//!
//! This is deliberately a **Commit 1** operation: it only reads the archive and
//! writes a draft plan. Execution goes through the same approval gate, executor,
//! run records, and rollback machinery as landing-zone imports. Approved duplicates
//! are moved (not deleted) into a quarantine directory inside the archive.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use chrono::Utc;
use tokio::task::JoinSet;
use uuid::Uuid;
use walkdir::WalkDir;

use crate::cancel::CancelToken;
use crate::config::{DedupeMode, KeeperPolicy};
use crate::hash::{hamming_distance, parse_dhash, sha256_file};
use crate::pathfmt::sanitize_filename_override;
use crate::planner::Engine;
use crate::scanner::media_kind_for_extension;
use crate::settling::system_time_to_utc;
use crate::traits::VisualInput;
use crate::types::*;

#[derive(Debug, Clone)]
struct ArchiveFile {
    path: PathBuf,
    relative: PathBuf,
    size_bytes: u64,
    mtime: chrono::DateTime<Utc>,
    kind: MediaKind,
    sha256: String,
    perceptual_hash: Option<String>,
}

#[derive(Debug)]
struct UnionFind {
    parent: Vec<usize>,
    rank: Vec<u8>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
            rank: vec![0; n],
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let (mut ra, mut rb) = (self.find(a), self.find(b));
        if ra == rb {
            return;
        }
        if self.rank[ra] < self.rank[rb] {
            std::mem::swap(&mut ra, &mut rb);
        }
        self.parent[rb] = ra;
        if self.rank[ra] == self.rank[rb] {
            self.rank[ra] += 1;
        }
    }
}

impl Engine {
    /// Read-only archive scan. Produces an `archive_dedup` draft plan containing
    /// only duplicate items (the keeper is never proposed for moving).
    pub async fn analyze_archive<F>(&self, progress: F) -> Result<AnalysisPlan>
    where
        F: Fn(AnalysisProgress) + Send + Sync,
    {
        self.analyze_archive_with_cancel(progress, CancelToken::new())
            .await
    }

    /// Cancellable variant of [`Engine::analyze_archive`] used by the web console.
    pub async fn analyze_archive_with_cancel<F>(
        &self,
        progress: F,
        cancel: CancelToken,
    ) -> Result<AnalysisPlan>
    where
        F: Fn(AnalysisProgress) + Send + Sync,
    {
        crate::cancel::check(&cancel)?;
        let _guard = self.mutation_lock.lock().await;
        crate::cancel::check(&cancel)?;
        let started = Utc::now();
        let batch_id = format!(
            "dedup-{}-{}",
            started.format("%Y%m%dT%H%M%SZ"),
            &Uuid::new_v4().simple().to_string()[..8]
        );
        let archive_root = std::path::absolute(&self.config.paths.archive_root)
            .with_context(|| format!("resolve {}", self.config.paths.archive_root.display()))?;
        if !archive_root.is_dir() {
            bail!("archive root does not exist: {}", archive_root.display());
        }
        let quarantine_abs = archive_root.join(&self.config.archive_dedup.quarantine_dir);
        self.emit_archive(
            &progress,
            AnalysisStage::Scanning,
            0,
            0,
            "walking archive (read-only)",
        );

        let archive_root_scan = archive_root.clone();
        let cfg = self.config.clone();
        let quarantine_scan = quarantine_abs.clone();
        let files = tokio::task::spawn_blocking(move || {
            scan_archive_files(&archive_root_scan, &quarantine_scan, &cfg)
        })
        .await
        .context("archive scan task failed")??;
        crate::cancel::check(&cancel)?;
        let mut warnings = Vec::new();
        if files.is_empty() {
            let mut plan = self.archive_plan_shell(batch_id, archive_root, started);
            plan.warnings
                .push("archive scan found no eligible media files".into());
            self.state.save_plan(&plan)?;
            self.emit_archive(&progress, AnalysisStage::Done, 0, 0, "archive is empty");
            return Ok(plan);
        }

        // Hash every file. This is the exact-dedup foundation and is always needed
        // for a trustworthy plan (even if the user later only reviews perceptual groups).
        let total = files.len();
        self.emit_archive(
            &progress,
            AnalysisStage::Hashing,
            0,
            total,
            format!("hashing {total} archive files"),
        );
        let mut files = files;
        let concurrency = self.config.scan.max_probe_concurrency.max(1);
        let mut done = 0usize;
        for chunk in files.chunks_mut(concurrency) {
            crate::cancel::check(&cancel)?;
            let mut set: JoinSet<(usize, Result<String>)> = JoinSet::new();
            for (offset, file) in chunk.iter().enumerate() {
                let path = file.path.clone();
                set.spawn(async move {
                    let result = tokio::task::spawn_blocking(move || sha256_file(&path))
                        .await
                        .unwrap_or_else(|e| Err(anyhow::anyhow!("hash task failed: {e}")));
                    (offset, result)
                });
            }
            while let Some(joined) = set.join_next().await {
                match joined {
                    Ok((offset, Ok(hash))) => chunk[offset].sha256 = hash,
                    Ok((offset, Err(err))) => {
                        warnings.push(format!(
                            "could not hash {}: {err:#}",
                            chunk[offset].path.display()
                        ));
                        chunk[offset].sha256.clear();
                    }
                    Err(err) => warnings.push(format!("archive hash task panicked: {err}")),
                }
            }
            done += chunk.len();
            self.emit_archive(
                &progress,
                AnalysisStage::Hashing,
                done,
                total,
                format!("hashed {done}/{total}"),
            );
        }
        files.retain(|f| !f.sha256.is_empty());

        crate::cancel::check(&cancel)?;
        // Perceptual stage (opt-in by mode). Bound the O(n^2) comparison.
        let mut perceptual_ok = false;
        if matches!(self.config.archive_dedup.mode, DedupeMode::Perceptual) {
            let candidates: Vec<usize> = files
                .iter()
                .enumerate()
                .filter(|(_, f)| f.kind == MediaKind::Photo && f.sha256.len() == 64)
                .map(|(i, _)| i)
                .collect();
            let n = candidates.len() as u64;
            let comparisons = n.saturating_mul(n.saturating_sub(1)) / 2;
            if comparisons > self.config.archive_dedup.max_perceptual_compare {
                warnings.push(format!(
                    "perceptual archive comparison skipped: {n} images would require \
                     {comparisons} comparisons, above max_perceptual_compare={}; exact dedup \
                     still applies",
                    self.config.archive_dedup.max_perceptual_compare
                ));
            } else if !candidates.is_empty() {
                perceptual_ok = true;
                self.emit_archive(
                    &progress,
                    AnalysisStage::VisualAnalysis,
                    0,
                    candidates.len(),
                    format!("hashing visual content for {} images", candidates.len()),
                );
                let ids: Vec<String> = candidates.iter().map(|&i| format!("archive-{i}")).collect();
                for (batch_no, batch) in candidates.chunks(32).enumerate() {
                    crate::cancel::check(&cancel)?;
                    let inputs: Vec<VisualInput> = batch
                        .iter()
                        .enumerate()
                        .map(|(j, &i)| VisualInput {
                            id: ids[batch_no * 32 + j].clone(),
                            path: files[i].path.clone(),
                            kind: files[i].kind,
                        })
                        .collect();
                    match self.inference.analyze(&inputs).await {
                        Ok(results) => {
                            let by_id: HashMap<String, String> = results
                                .iter()
                                .filter_map(|r| {
                                    r.perceptual_hash.clone().map(|hash| (r.id.clone(), hash))
                                })
                                .collect();
                            for (j, &i) in batch.iter().enumerate() {
                                files[i].perceptual_hash =
                                    by_id.get(&ids[batch_no * 32 + j]).cloned();
                            }
                        }
                        Err(err) => {
                            warnings.push(format!("perceptual analysis batch failed: {err:#}"))
                        }
                    }
                    let processed = ((batch_no + 1) * 32).min(candidates.len());
                    self.emit_archive(
                        &progress,
                        AnalysisStage::VisualAnalysis,
                        processed,
                        candidates.len(),
                        format!("visual analysis {processed}/{}", candidates.len()),
                    );
                }
            }
        }
        if matches!(self.config.archive_dedup.mode, DedupeMode::Perceptual) {
            let videos = files.iter().filter(|f| f.kind == MediaKind::Video).count();
            if videos > 0 {
                warnings.push(format!(
                    "{videos} video file(s) are compared by exact hash only in this build; \
                     video content dedup requires the optional FFmpeg feature"
                ));
            }
        }

        self.emit_archive(
            &progress,
            AnalysisStage::Clustering,
            0,
            files.len(),
            "grouping duplicate candidates",
        );
        let groups = group_duplicates(
            &files,
            perceptual_ok,
            self.config.archive_dedup.perceptual_threshold,
        );
        let mut plan = self.archive_plan_shell(batch_id.clone(), archive_root.clone(), started);
        plan.warnings.extend(warnings);

        let quarantine_rel = self.config.archive_dedup.quarantine_dir.clone();
        let mut group_count = 0usize;
        for mut members in groups {
            if members.len() < 2 {
                continue;
            }
            group_count += 1;
            let cluster_id = format!("dedup-{:03}", group_count);
            let keeper_idx = choose_keeper(&files, &members, self.config.archive_dedup.keeper);
            let keeper = files[keeper_idx].clone();
            members.retain(|i| *i != keeper_idx);
            let exact_group = members.iter().all(|&i| files[i].sha256 == keeper.sha256);
            let mut item_ids = Vec::new();

            for &idx in &members {
                let file = &files[idx];
                let relative_parent = file
                    .relative
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                let target_dir = if relative_parent.is_empty() {
                    format!("{quarantine_rel}/{batch_id}")
                } else {
                    format!("{quarantine_rel}/{batch_id}/{relative_parent}")
                };
                let original_name = file
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "media".into());
                let extension = file
                    .path
                    .extension()
                    .map(|e| e.to_string_lossy().to_string())
                    .unwrap_or_default();
                let target_name = sanitize_filename_override(
                    &original_name,
                    &extension,
                    self.config.folders.sanitize_max_segment_len,
                );
                let same_bytes = file.sha256 == keeper.sha256;
                let distance = match (
                    file.perceptual_hash.as_deref().and_then(parse_dhash),
                    keeper.perceptual_hash.as_deref().and_then(parse_dhash),
                ) {
                    (Some(a), Some(b)) => Some(hamming_distance(a, b)),
                    _ => None,
                };
                let duplicate = if same_bytes {
                    DuplicateStatus::ExactHash {
                        of_path: keeper.path.clone(),
                        scope: DuplicateScope::Archive,
                    }
                } else {
                    DuplicateStatus::Perceptual {
                        of_path: keeper.path.clone(),
                        distance: distance
                            .unwrap_or(self.config.archive_dedup.perceptual_threshold),
                        scope: DuplicateScope::Archive,
                    }
                };
                let confidence = if same_bytes { 1.0 } else { 0.62 };
                let mut flags = std::collections::BTreeSet::new();
                flags.insert(ItemFlag::ArchiveDuplicate);
                flags.insert(ItemFlag::AlreadyArchived);
                if !same_bytes {
                    flags.insert(ItemFlag::PerceptualDuplicate);
                    flags.insert(ItemFlag::LowConfidenceCluster);
                }
                let item_id = format!("item-{}", &Uuid::new_v4().simple().to_string()[..10]);
                item_ids.push(item_id.clone());
                let inferred = InferredFields {
                    capture_time: InferredValue {
                        value: Some(file.mtime.naive_utc()),
                        source: ValueSource::FileMtime,
                        confidence: 0.4,
                        note: Some("archive file mtime; not re-read from media metadata".into()),
                    },
                    gps: InferredValue::missing(None),
                    city: InferredValue::missing(None),
                    country: InferredValue::missing(None),
                    make: InferredValue::missing(None),
                    model: InferredValue::missing(None),
                    activity: InferredValue {
                        value: Some(if same_bytes {
                            "archive exact duplicate".into()
                        } else {
                            "archive similar media".into()
                        }),
                        source: ValueSource::Default,
                        confidence,
                        note: Some("archive dedup group".into()),
                    },
                    utc_offset_minutes: InferredValue::missing(None),
                    confidence,
                    low_confidence: !same_bytes,
                };
                plan.items.push(PlanItem {
                    id: item_id,
                    source_path: file.path.clone(),
                    relative_source: file.relative.clone(),
                    size_bytes: file.size_bytes,
                    modified_at: file.mtime,
                    sha256: file.sha256.clone(),
                    perceptual_hash: file.perceptual_hash.clone(),
                    metadata: MediaMetadata {
                        kind: file.kind,
                        mime: mime_guess::from_path(&file.path)
                            .first_raw()
                            .map(str::to_string),
                        container: file
                            .path
                            .extension()
                            .map(|e| e.to_string_lossy().to_string()),
                        ..Default::default()
                    },
                    inferred,
                    // Recomputed below by the shared target resolver.
                    target_dir: String::new(),
                    target_name: String::new(),
                    target_path: PathBuf::new(),
                    cluster_id: cluster_id.clone(),
                    decision: Decision::Pending,
                    transfer_mode: TransferMode::Move,
                    overrides: ItemOverrides {
                        activity: Some(if same_bytes {
                            "archive exact duplicate".into()
                        } else {
                            "archive similar media".into()
                        }),
                        target_dir: Some(target_dir),
                        target_name: Some(target_name),
                        transfer_mode: Some(TransferMode::Move),
                        ..Default::default()
                    },
                    duplicate,
                    flags,
                    warnings: vec![
                        format!("keeper: {}", keeper.path.display()),
                        if same_bytes {
                            "identical bytes to keeper".into()
                        } else {
                            format!(
                                "visually similar to keeper (distance {}); review before approving",
                                distance.unwrap_or_default()
                            )
                        },
                    ],
                    approved_at: None,
                });
            }

            let mut cluster_warnings = vec![format!("keeper: {}", keeper.path.display())];
            if exact_group {
                cluster_warnings.push("exact byte-for-byte duplicate group".into());
            } else {
                cluster_warnings.push(
                    "perceptual group — similarity is not proof of identity; inspect before approval"
                        .into(),
                );
            }
            plan.clusters.push(Cluster {
                id: cluster_id,
                label: InferredValue {
                    value: Some(if exact_group {
                        "exact duplicate group".into()
                    } else {
                        "perceptually similar group".into()
                    }),
                    source: ValueSource::Default,
                    confidence: if exact_group { 1.0 } else { 0.6 },
                    note: Some(format!(
                        "keeper policy: {}",
                        self.config.archive_dedup.keeper.as_str()
                    )),
                },
                start: None,
                end: None,
                centroid: None,
                place: None,
                photo_count: members
                    .iter()
                    .filter(|&&i| files[i].kind == MediaKind::Photo)
                    .count(),
                video_count: members
                    .iter()
                    .filter(|&&i| files[i].kind == MediaKind::Video)
                    .count(),
                confidence: if exact_group { 1.0 } else { 0.6 },
                low_confidence: !exact_group,
                decision: Decision::Pending,
                transfer_mode: Some(TransferMode::Move),
                item_ids,
                warnings: cluster_warnings,
                grouping_note: None,
                visual_summary: None,
            });
        }

        plan.warnings.push(
            "Commit 1 only: no archive file has been moved or deleted. Approved duplicates \
             will be moved to quarantine, never erased."
                .into(),
        );
        self.emit_archive(
            &progress,
            AnalysisStage::Planning,
            0,
            plan.items.len(),
            "resolving quarantine paths",
        );
        self.recompute_targets(&mut plan)?;
        plan.recompute_summary();
        plan.updated_at = Utc::now();
        self.state.save_plan(&plan)?;
        self.state.append_event(
            "archive_dedup_plan_created",
            Some(&plan.batch_id),
            serde_json::json!({
                "archive_root": plan.archive_root,
                "files_scanned": total,
                "groups": plan.summary.clusters,
                "duplicates": plan.summary.duplicates,
                "perceptual": perceptual_ok,
            }),
        )?;
        self.emit_archive(
            &progress,
            AnalysisStage::Done,
            plan.items.len(),
            plan.items.len(),
            format!(
                "archive plan {} ready: {} groups, {} duplicate candidates",
                plan.batch_id, plan.summary.clusters, plan.summary.items
            ),
        );
        Ok(plan)
    }

    fn archive_plan_shell(
        &self,
        batch_id: String,
        archive_root: PathBuf,
        started: chrono::DateTime<Utc>,
    ) -> AnalysisPlan {
        AnalysisPlan {
            schema_version: PLAN_SCHEMA_VERSION,
            kind: PlanKind::ArchiveDedup,
            batch_id,
            created_at: started,
            updated_at: Utc::now(),
            status: PlanStatus::Draft,
            landing_zone: archive_root.clone(),
            archive_root,
            folder_template: String::new(),
            filename_template: String::new(),
            default_transfer_mode: TransferMode::Move,
            clusters: Vec::new(),
            items: Vec::new(),
            summary: PlanSummary::default(),
            warnings: Vec::new(),
        }
    }

    fn emit_archive<F>(
        &self,
        progress: &F,
        stage: AnalysisStage,
        done: usize,
        total: usize,
        message: impl Into<String>,
    ) where
        F: Fn(AnalysisProgress) + Send + Sync,
    {
        progress(AnalysisProgress {
            stage,
            done,
            total,
            message: message.into(),
            discovered: Vec::new(),
        });
    }
}

fn scan_archive_files(
    root: &Path,
    quarantine: &Path,
    config: &crate::config::Config,
) -> Result<Vec<ArchiveFile>> {
    let root = root.to_path_buf();
    let quarantine = quarantine.to_path_buf();
    let metadata = root.join(crate::config::ARCHIVE_METADATA_DIR);
    let mut out = Vec::new();
    let walker = WalkDir::new(&root)
        .follow_links(false)
        .into_iter()
        .filter_entry(move |entry| {
            if entry.depth() == 0 {
                return true;
            }
            let path = entry.path();
            if path.starts_with(&metadata) || path.starts_with(&quarantine) {
                return false;
            }
            if let Some(name) = entry.file_name().to_str() {
                if config.archive_dedup.ignore_hidden && name.starts_with('.') {
                    return false;
                }
                if name.eq_ignore_ascii_case("@eaDir") || name.eq_ignore_ascii_case("#recycle") {
                    return false;
                }
            }
            true
        });
    for entry in walker.filter_map(|e| e.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(ext) = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
        else {
            continue;
        };
        if !config.accepts_extension(&ext) {
            continue;
        }
        let metadata = match entry.metadata() {
            Ok(m) => m,
            Err(err) => {
                tracing::warn!(path = %path.display(), error = %err, "archive metadata failed");
                continue;
            }
        };
        if metadata.len() == 0 {
            continue;
        }
        let relative = path.strip_prefix(&root).unwrap_or(path).to_path_buf();
        out.push(ArchiveFile {
            path: path.to_path_buf(),
            relative,
            size_bytes: metadata.len(),
            mtime: metadata
                .modified()
                .map(system_time_to_utc)
                .unwrap_or_else(|_| Utc::now()),
            kind: media_kind_for_extension(&ext),
            sha256: String::new(),
            perceptual_hash: None,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

fn group_duplicates(files: &[ArchiveFile], perceptual: bool, threshold: u32) -> Vec<Vec<usize>> {
    let mut uf = UnionFind::new(files.len());
    let mut exact: HashMap<&str, usize> = HashMap::new();
    for (idx, file) in files.iter().enumerate() {
        if let Some(&first) = exact.get(file.sha256.as_str()) {
            uf.union(first, idx);
        } else {
            exact.insert(&file.sha256, idx);
        }
    }
    if perceptual {
        let hashes: Vec<(usize, u64)> = files
            .iter()
            .enumerate()
            .filter_map(|(i, f)| {
                f.perceptual_hash
                    .as_deref()
                    .and_then(parse_dhash)
                    .map(|h| (i, h))
            })
            .collect();
        for i in 0..hashes.len() {
            for j in (i + 1)..hashes.len() {
                if hamming_distance(hashes[i].1, hashes[j].1) <= threshold {
                    uf.union(hashes[i].0, hashes[j].0);
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..files.len() {
        let root = uf.find(i);
        groups.entry(root).or_default().push(i);
    }
    groups.into_values().filter(|g| g.len() > 1).collect()
}

fn choose_keeper(files: &[ArchiveFile], members: &[usize], policy: KeeperPolicy) -> usize {
    let mut sorted = members.to_vec();
    sorted.sort_by(|&a, &b| {
        let (fa, fb) = (&files[a], &files[b]);
        let primary = match policy {
            KeeperPolicy::Oldest => fa.mtime.cmp(&fb.mtime),
            KeeperPolicy::Newest => fb.mtime.cmp(&fa.mtime),
            KeeperPolicy::Largest => fb.size_bytes.cmp(&fa.size_bytes),
            KeeperPolicy::ShortestPath => path_depth(&fa.relative)
                .cmp(&path_depth(&fb.relative))
                .then_with(|| {
                    fa.relative
                        .as_os_str()
                        .len()
                        .cmp(&fb.relative.as_os_str().len())
                }),
        };
        primary.then_with(|| fa.path.cmp(&fb.path))
    });
    sorted[0]
}

fn path_depth(path: &Path) -> usize {
    path.components().count()
}
