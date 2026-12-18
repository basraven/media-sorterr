use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use chrono::{DateTime, NaiveDateTime, Utc};
use tokio::task::JoinSet;
use uuid::Uuid;

use crate::archive_learning::{
    folder_label_from_relative_dir, suggest_archive_label, ArchiveFolderProfile, ArchiveLabelIndex,
    ArchiveMatchInput, ArchiveSceneSample,
};
use crate::cancel::CancelToken;
use crate::cluster::{
    aggregate_labels, cluster_confidence, cluster_members, infer_activity,
    visual_confidence_average, ClusterMember,
};
use crate::config::Config;
use crate::hash::sha256_file;
use crate::pathfmt::{
    ensure_within, render_filename, render_folder, sanitize_filename_override,
    sanitize_relative_dir, PathAllocator, TemplateContext,
};
use crate::scanner::{
    media_kind_for_extension, scan_landing, LandingFile, ScanOptions, ScanReport,
};
use crate::settling::{system_time_to_utc, SettlingGuard};
use crate::store::StateStore;
use crate::traits::{
    Geocoder, InferenceBackend, MediaProbe, ProbeResult, VisualInput, VisualResult,
};
use crate::types::*;

#[derive(Clone)]
pub struct Engine {
    pub config: Config,
    pub state: StateStore,
    pub probe: Arc<dyn MediaProbe>,
    pub inference: Arc<dyn InferenceBackend>,
    pub geocoder: Arc<dyn Geocoder>,
    pub(crate) mutation_lock: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Debug)]
struct WorkingItem {
    id: String,
    file: LandingFile,
    metadata: MediaMetadata,
    sha256: String,
    perceptual_hash: Option<String>,
    visual: Option<VisualResult>,
    capture_time: NaiveDateTime,
    capture_time_source: ValueSource,
    capture_time_is_utc: bool,
    gps: Option<GeoPoint>,
    gps_source: ValueSource,
    make: Option<String>,
    model: Option<String>,
    device_source: ValueSource,
    utc_offset_minutes: Option<i32>,
    utc_offset_source: ValueSource,
    warnings: Vec<String>,
    flags: BTreeSet<ItemFlag>,
    probe_failed: bool,
}

#[derive(Debug, Clone)]
struct ArchiveCandidate {
    relative_path: PathBuf,
    absolute_path: PathBuf,
    folder_key: String,
    folder_label: String,
    size_bytes: u64,
    modified_at: DateTime<Utc>,
    kind: MediaKind,
}

impl WorkingItem {
    fn member(&self) -> ClusterMember {
        let (labels, visual_conf, signature, embedding) = match &self.visual {
            Some(v) if v.error.is_none() => (
                v.labels.clone(),
                v.confidence,
                (!v.signature.is_empty()).then(|| v.signature.clone()),
                (!v.embedding.is_empty()).then(|| v.embedding.clone()),
            ),
            _ => (Vec::new(), 0.0, None, None),
        };
        ClusterMember {
            time: self.capture_time,
            gps: self.gps,
            kind: self.file.media_kind,
            time_is_observed: self.capture_time_source.is_observed(),
            visual_labels: labels,
            visual_confidence: visual_conf,
            visual_signature: signature,
            semantic_embedding: embedding,
        }
    }
}

impl Engine {
    pub fn new(
        config: Config,
        probe: Arc<dyn MediaProbe>,
        inference: Arc<dyn InferenceBackend>,
        geocoder: Arc<dyn Geocoder>,
    ) -> Result<Self> {
        let state = StateStore::from_config(&config);
        state.ensure()?;
        Ok(Self {
            config,
            state,
            probe,
            inference,
            geocoder,
            mutation_lock: Arc::new(tokio::sync::Mutex::new(())),
        })
    }

    fn emit<F>(
        &self,
        progress: &F,
        stage: AnalysisStage,
        done: usize,
        total: usize,
        message: impl Into<String>,
        discovered: Vec<String>,
    ) where
        F: Fn(AnalysisProgress) + Send + Sync,
    {
        progress(AnalysisProgress {
            stage,
            done,
            total,
            message: message.into(),
            discovered,
        });
    }

    /// Commit 1: read-only scan, probe, cluster, enrich, dedupe, plan.
    pub async fn analyze<F>(&self, progress: F) -> Result<AnalysisPlan>
    where
        F: Fn(AnalysisProgress) + Send + Sync,
    {
        self.analyze_with_cancel(progress, CancelToken::new()).await
    }

    /// Cancellable variant of [`Engine::analyze`] used by the web console.
    pub async fn analyze_with_cancel<F>(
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
        let batch_id = new_batch_id();
        let landing_zone = absolute(&self.config.paths.landing_zone)?;
        let archive_root = absolute(&self.config.paths.archive_root)?;

        self.emit(
            &progress,
            AnalysisStage::Scanning,
            0,
            0,
            "walking landing zone",
            vec![],
        );
        let scan_config = self.config.clone();
        let observations_path = self.state.observations_path();
        let settle_window = Duration::from_secs(self.config.scan.settle_window_secs);
        let wait = self.config.scan.settle_max_wait_secs > 0;
        let max_wait = Duration::from_secs(self.config.scan.settle_max_wait_secs);
        let report: ScanReport = tokio::task::spawn_blocking(move || {
            let mut guard = SettlingGuard::load(observations_path, settle_window)?;
            let mut options = ScanOptions {
                wait_for_settling: wait,
                max_wait,
            };
            scan_landing(&scan_config, &mut guard, &mut options)
        })
        .await
        .context("scan task failed")??;
        crate::cancel::check(&cancel)?;

        let mut plan_warnings = report.warnings.clone();
        if !report.pending.is_empty() {
            plan_warnings.push(format!(
                "{} file(s) are still settling or arrived after the wait window; they were \
                 excluded from this plan and will be considered next run",
                report.pending.len()
            ));
        }
        self.emit(
            &progress,
            AnalysisStage::Settling,
            report.ready.len(),
            report.ready.len() + report.pending.len(),
            format!(
                "{} eligible, {} settling, {} ignored",
                report.ready.len(),
                report.pending.len(),
                report.ignored
            ),
            report
                .pending
                .iter()
                .take(5)
                .map(|f| f.relative_path.display().to_string())
                .collect(),
        );

        if self.config.inference.device == crate::config::InferenceDevice::Gpu
            && self.inference.name() == "local-heuristic"
        {
            plan_warnings.push(
                "inference.device=gpu was requested but the local heuristic backend is CPU-only; \
                 results come from CPU. Use inference.backend=remote or build with the ONNX feature."
                    .into(),
            );
        }

        let mut working = self
            .probe_files(&cancel, &progress, &report.ready, &mut plan_warnings)
            .await?;
        crate::cancel::check(&cancel)?;
        self.visual_pass(&progress, &mut working, &mut plan_warnings)
            .await;
        crate::cancel::check(&cancel)?;
        let archive_labels = self
            .refresh_archive_labels(&progress, &cancel, &mut plan_warnings)
            .await?;
        crate::cancel::check(&cancel)?;

        let mut order: Vec<usize> = (0..working.len()).collect();
        order.sort_by_key(|&i| working[i].capture_time);

        let mut item_cluster = vec![0usize; working.len()];
        let clusters = self
            .build_clusters(
                &progress,
                &mut working,
                &order,
                &mut item_cluster,
                &archive_labels,
                &mut plan_warnings,
            )
            .await;

        // Build plan items in chronological order.
        let mut items: Vec<PlanItem> = Vec::with_capacity(working.len());
        for &idx in &order {
            let w = &working[idx];
            let cluster = &clusters[item_cluster[idx]];
            let city = cluster.place.as_ref().and_then(|p| p.city.clone());
            let country = cluster.place.as_ref().and_then(|p| p.country.clone());
            let activity = cluster.label.clone();

            let time_conf = time_source_confidence(w.capture_time_source);
            let gps_conf = match w.gps {
                Some(_) => gps_source_confidence(w.gps_source),
                None => 0.0,
            };
            let device_conf = device_source_confidence(w.device_source);
            let confidence = (0.40 * time_conf
                + 0.25 * gps_conf
                + 0.15 * device_conf
                + 0.20 * activity.confidence)
                .clamp(0.0, 1.0);
            let low_confidence = cluster.low_confidence
                || activity.confidence < self.config.clustering.activity_confidence_threshold
                || confidence < self.config.clustering.low_confidence_threshold;

            let mut flags = w.flags.clone();
            if !w.capture_time_source.is_observed() {
                flags.insert(ItemFlag::InferredTime);
            }
            match w.capture_time_source {
                ValueSource::Filename => {
                    flags.insert(ItemFlag::FilenameTimeFallback);
                }
                ValueSource::FilenameDate => {
                    flags.insert(ItemFlag::FilenameTimeFallback);
                    flags.insert(ItemFlag::FilenameDateFallback);
                }
                ValueSource::FileMtime => {
                    flags.insert(ItemFlag::FileMtimeFallback);
                    flags.insert(ItemFlag::MissingTimestamp);
                }
                _ => {}
            }
            if w.gps_source == ValueSource::ClusterNeighbor {
                flags.insert(ItemFlag::InferredGps);
            }
            if w.device_source == ValueSource::ClusterNeighbor {
                flags.insert(ItemFlag::InferredDevice);
            }
            if w.utc_offset_source == ValueSource::ClusterNeighbor {
                flags.insert(ItemFlag::InferredTimezone);
            }
            if low_confidence {
                flags.insert(ItemFlag::LowConfidenceCluster);
            }
            if activity.confidence < self.config.clustering.activity_confidence_threshold {
                flags.insert(ItemFlag::LowConfidenceActivity);
            }

            let inferred = InferredFields {
                capture_time: InferredValue {
                    value: Some(w.capture_time),
                    source: w.capture_time_source,
                    confidence: time_conf,
                    note: time_source_note(w.capture_time_source),
                },
                gps: InferredValue {
                    value: w.gps,
                    source: w.gps_source,
                    confidence: gps_conf,
                    note: if w.gps_source == ValueSource::ClusterNeighbor {
                        Some("extrapolated from a nearby file in the same cluster".into())
                    } else {
                        None
                    },
                },
                city: InferredValue {
                    value: city,
                    source: if cluster.place.is_some() {
                        ValueSource::ReverseGeocode
                    } else {
                        ValueSource::Unknown
                    },
                    confidence: if cluster.place.is_some() { 0.85 } else { 0.0 },
                    note: cluster.place.as_ref().and_then(|p| p.display_name.clone()),
                },
                country: InferredValue {
                    value: country,
                    source: if cluster.place.is_some() {
                        ValueSource::ReverseGeocode
                    } else {
                        ValueSource::Unknown
                    },
                    confidence: if cluster.place.is_some() { 0.85 } else { 0.0 },
                    note: None,
                },
                make: InferredValue {
                    value: w.make.clone(),
                    source: w.device_source,
                    confidence: device_conf,
                    note: None,
                },
                model: InferredValue {
                    value: w.model.clone(),
                    source: w.device_source,
                    confidence: device_conf,
                    note: None,
                },
                activity: activity.clone(),
                utc_offset_minutes: InferredValue {
                    value: w.utc_offset_minutes,
                    source: w.utc_offset_source,
                    confidence: if w.utc_offset_source == ValueSource::Exif {
                        1.0
                    } else {
                        0.6
                    },
                    note: if w.utc_offset_source == ValueSource::ClusterNeighbor {
                        Some("timezone offset borrowed from a cluster neighbor".into())
                    } else {
                        None
                    },
                },
                confidence,
                low_confidence,
            };

            items.push(PlanItem {
                id: w.id.clone(),
                source_path: w.file.path.clone(),
                relative_source: w.file.relative_path.clone(),
                size_bytes: w.file.size_bytes,
                modified_at: w.file.mtime,
                sha256: w.sha256.clone(),
                perceptual_hash: w.perceptual_hash.clone(),
                metadata: w.metadata.clone(),
                inferred,
                target_dir: String::new(),
                target_name: String::new(),
                target_path: PathBuf::new(),
                cluster_id: cluster.id.clone(),
                decision: Decision::Pending,
                transfer_mode: self.config.transfer.default_mode,
                overrides: ItemOverrides::default(),
                duplicate: DuplicateStatus::None,
                flags,
                warnings: w.warnings.clone(),
                approved_at: None,
            });
        }

        let mut plan = AnalysisPlan {
            schema_version: PLAN_SCHEMA_VERSION,
            kind: PlanKind::Landing,
            batch_id,
            created_at: started,
            updated_at: Utc::now(),
            status: PlanStatus::Draft,
            landing_zone,
            archive_root,
            folder_template: self.config.folders.folder_template.clone(),
            filename_template: self.config.folders.filename_template.clone(),
            default_transfer_mode: self.config.transfer.default_mode,
            clusters,
            items,
            summary: PlanSummary::default(),
            warnings: plan_warnings,
        };

        self.emit(
            &progress,
            AnalysisStage::Planning,
            0,
            plan.items.len(),
            "resolving destination paths",
            vec![],
        );
        self.recompute_targets(&mut plan)?;
        self.apply_dedupe(&mut plan, &progress, &cancel).await?;
        crate::cancel::check(&cancel)?;
        plan.recompute_summary();
        self.state.save_plan(&plan)?;
        self.state.append_event(
            "plan_created",
            Some(&plan.batch_id),
            serde_json::json!({
                "items": plan.summary.items,
                "clusters": plan.summary.clusters,
                "low_confidence_clusters": plan.summary.low_confidence_clusters,
                "duplicates": plan.summary.duplicates,
                "already_archived": plan.summary.already_archived,
                "probe_concurrency": self.config.scan.max_probe_concurrency,
            }),
        )?;
        self.emit(
            &progress,
            AnalysisStage::Done,
            plan.items.len(),
            plan.items.len(),
            format!(
                "plan {} ready: {} items, {} clusters ({} low confidence)",
                plan.batch_id,
                plan.summary.items,
                plan.summary.clusters,
                plan.summary.low_confidence_clusters
            ),
            vec![],
        );
        Ok(plan)
    }

    async fn probe_files<F>(
        &self,
        cancel: &CancelToken,
        progress: &F,
        ready: &[LandingFile],
        plan_warnings: &mut Vec<String>,
    ) -> Result<Vec<WorkingItem>>
    where
        F: Fn(AnalysisProgress) + Send + Sync,
    {
        let mut working = Vec::with_capacity(ready.len());
        let concurrency = self.config.scan.max_probe_concurrency.max(1);
        let mut done = 0usize;
        let total = ready.len();
        for chunk in ready.chunks(concurrency) {
            crate::cancel::check(cancel)?;
            let mut set: JoinSet<(usize, Result<ProbeResult>, Result<String>)> = JoinSet::new();
            for (offset, file) in chunk.iter().enumerate() {
                let probe = self.probe.clone();
                let path = file.path.clone();
                let hash_path = file.path.clone();
                let kind = file.media_kind;
                set.spawn(async move {
                    let probe_result = probe.probe(&path, kind).await;
                    let hash_result = tokio::task::spawn_blocking(move || sha256_file(&hash_path))
                        .await
                        .unwrap_or_else(|e| Err(anyhow::anyhow!("hash task failed: {e}")));
                    (offset, probe_result, hash_result)
                });
            }
            let mut results: Vec<Option<(Result<ProbeResult>, Result<String>)>> =
                (0..chunk.len()).map(|_| None).collect();
            while let Some(joined) = set.join_next().await {
                match joined {
                    Ok((offset, probe_result, hash_result)) => {
                        results[offset] = Some((probe_result, hash_result));
                    }
                    Err(err) => {
                        plan_warnings.push(format!("probe task panicked: {err}"));
                    }
                }
            }
            for (offset, file) in chunk.iter().enumerate() {
                let (probe_result, hash_result) = match results[offset].take() {
                    Some(r) => r,
                    None => continue,
                };
                let mut warnings = Vec::new();
                let mut probe_failed = false;
                let probe = match probe_result {
                    Ok(p) => p,
                    Err(err) => {
                        probe_failed = true;
                        warnings.push(format!("metadata probe failed: {err:#}"));
                        ProbeResult {
                            metadata: MediaMetadata {
                                kind: file.media_kind,
                                ..Default::default()
                            },
                            ..Default::default()
                        }
                    }
                };
                warnings.extend(probe.warnings.iter().cloned());
                let sha256 = match hash_result {
                    Ok(hash) => hash,
                    Err(err) => {
                        probe_failed = true;
                        warnings.push(format!("sha256 failed: {err:#}"));
                        String::new()
                    }
                };
                let metadata = probe.metadata;
                let capture_time_is_utc = metadata.capture_time_is_utc;
                let derived_offset = probe.derived_utc_offset_minutes;
                let metadata_utc_offset = metadata.utc_offset_minutes;
                let utc_offset_source = if metadata_utc_offset.is_some() {
                    ValueSource::Exif
                } else if derived_offset.is_some() {
                    ValueSource::Filename
                } else {
                    ValueSource::Unknown
                };
                let (mut capture_time, capture_time_source) = match metadata.capture_time {
                    Some(time) => {
                        let source = if probe.capture_time_source == ValueSource::Unknown {
                            match file.media_kind {
                                MediaKind::Video => ValueSource::QuickTime,
                                _ => ValueSource::Exif,
                            }
                        } else {
                            probe.capture_time_source
                        };
                        (time, source)
                    }
                    None => (file.mtime.naive_utc(), ValueSource::FileMtime),
                };
                let mut capture_time_is_utc = capture_time_is_utc;
                let utc_offset_minutes = metadata_utc_offset.or(derived_offset);
                // Convert UTC container timestamps before clustering when the offset
                // is already known (embedded offset or filename-vs-QuickTime estimate).
                if capture_time_is_utc {
                    if let Some(offset) = utc_offset_minutes {
                        capture_time += chrono::Duration::minutes(offset as i64);
                        capture_time_is_utc = false;
                        warnings.push(format!(
                            "QuickTime creation time (UTC) converted to local using {}",
                            format_offset(offset)
                        ));
                    }
                }
                let mut flags = BTreeSet::new();
                if probe_failed {
                    flags.insert(ItemFlag::ProbeFailed);
                }
                if utc_offset_source == ValueSource::Filename {
                    flags.insert(ItemFlag::InferredTimezone);
                }
                working.push(WorkingItem {
                    id: format!("item-{}", short_id()),
                    file: file.clone(),
                    metadata,
                    sha256,
                    perceptual_hash: None,
                    visual: None,
                    capture_time,
                    capture_time_source,
                    capture_time_is_utc,
                    gps: None,
                    gps_source: ValueSource::Unknown,
                    make: None,
                    model: None,
                    device_source: ValueSource::Unknown,
                    utc_offset_minutes,
                    utc_offset_source,
                    warnings,
                    flags,
                    probe_failed,
                });
            }
            done += chunk.len();
            self.emit(
                progress,
                AnalysisStage::Probing,
                done,
                total,
                format!("probed {done}/{total} files"),
                chunk
                    .iter()
                    .rev()
                    .take(5)
                    .map(|f| f.relative_path.display().to_string())
                    .collect(),
            );
        }
        // Evidence assignment happens after probing so failures remain isolated.
        for w in &mut working {
            w.gps = w.metadata.gps;
            w.gps_source = if w.metadata.gps.is_some() {
                ValueSource::Exif
            } else {
                ValueSource::Unknown
            };
            w.make = w.metadata.make.clone();
            w.model = w.metadata.model.clone();
            w.device_source = if w.metadata.make.is_some() || w.metadata.model.is_some() {
                ValueSource::Exif
            } else {
                ValueSource::Unknown
            };
            if w.probe_failed && w.sha256.is_empty() {
                w.flags.insert(ItemFlag::ProbeFailed);
            }
        }
        Ok(working)
    }

    async fn visual_pass<F>(
        &self,
        progress: &F,
        working: &mut [WorkingItem],
        plan_warnings: &mut Vec<String>,
    ) where
        F: Fn(AnalysisProgress) + Send + Sync,
    {
        let need_hash = matches!(
            self.config.dedupe.mode,
            crate::config::DedupeMode::Perceptual
        );
        if !self.config.inference.visual_analysis && !need_hash {
            return;
        }
        if !self.inference.available() {
            plan_warnings.push(format!(
                "inference backend {} is not available; visual labels and perceptual hashes are missing",
                self.inference.name()
            ));
            return;
        }
        let inputs: Vec<VisualInput> = working
            .iter()
            .filter(|w| match w.file.media_kind {
                MediaKind::Photo => true,
                MediaKind::Video => self.config.inference.video_frames > 0,
                MediaKind::Other => false,
            })
            .map(|w| VisualInput {
                id: w.id.clone(),
                path: w.file.path.clone(),
                kind: w.file.media_kind,
            })
            .collect();
        let total = inputs.len();
        let mut done = 0usize;
        let batch_size = 24usize;
        for batch in inputs.chunks(batch_size) {
            match self.inference.analyze(batch).await {
                Ok(results) => {
                    let by_id: HashMap<&str, &VisualResult> =
                        results.iter().map(|r| (r.id.as_str(), r)).collect();
                    for w in working.iter_mut() {
                        if let Some(result) = by_id.get(w.id.as_str()) {
                            if let Some(err) = &result.error {
                                w.warnings.push(format!("visual analysis: {err}"));
                                plan_warnings.push(format!(
                                    "visual analysis failed for {}: {err}",
                                    w.file.relative_path.display()
                                ));
                            }
                            w.perceptual_hash = result.perceptual_hash.clone();
                            w.visual = Some((*result).clone());
                        }
                    }
                }
                Err(err) => {
                    plan_warnings.push(format!("visual analysis batch failed: {err:#}"));
                }
            }
            done += batch.len();
            self.emit(
                progress,
                AnalysisStage::VisualAnalysis,
                done,
                total,
                format!("visual analysis {done}/{total} images"),
                vec![],
            );
        }
        if need_hash && self.config.inference.video_frames == 0 {
            let videos = working
                .iter()
                .filter(|w| w.file.media_kind == MediaKind::Video)
                .count();
            if videos > 0 {
                plan_warnings.push(format!(
                    "{videos} video file(s) have no perceptual hash; set \
                     inference.video_frames > 0 and install ffmpeg to include video frames"
                ));
            }
        }
    }

    async fn refresh_archive_labels<F>(
        &self,
        progress: &F,
        cancel: &CancelToken,
        plan_warnings: &mut Vec<String>,
    ) -> Result<ArchiveLabelIndex>
    where
        F: Fn(AnalysisProgress) + Send + Sync,
    {
        if !self.config.archive_learning.enabled {
            return Ok(ArchiveLabelIndex::default());
        }
        if !self.inference.supports_embeddings()
            && !self.config.archive_learning.allow_scene_signature_fallback
        {
            tracing::debug!(
                "archive label learning needs semantic embeddings; skipping until an ONNX \
                 or remote embedding backend is configured"
            );
            return Ok(self.state.load_archive_labels().unwrap_or_default());
        }
        let landing_has_visuals = self.config.inference.visual_analysis
            || matches!(
                self.config.dedupe.mode,
                crate::config::DedupeMode::Perceptual
            );
        if !landing_has_visuals && !self.config.archive_learning.allow_scene_signature_fallback {
            return Ok(self.state.load_archive_labels().unwrap_or_default());
        }
        if !self.inference.available() {
            plan_warnings.push(
                "archive label learning is enabled but the inference backend is unavailable; \
                 using the existing archive label cache"
                    .into(),
            );
            return Ok(self.state.load_archive_labels().unwrap_or_default());
        }
        let archive_root = match absolute(&self.config.paths.archive_root) {
            Ok(root) => root,
            Err(err) => {
                plan_warnings.push(format!("archive label learning skipped: {err:#}"));
                return Ok(self.state.load_archive_labels().unwrap_or_default());
            }
        };
        if !archive_root.is_dir() {
            return Ok(self.state.load_archive_labels().unwrap_or_default());
        }
        let quarantine = self.config.archive_dedup.quarantine_dir.clone();
        let accepts = self.config.clone();
        let video_frames = self.config.inference.video_frames;
        let root = archive_root.clone();
        let candidates = tokio::task::spawn_blocking(move || -> Vec<ArchiveCandidate> {
            let mut out = Vec::new();
            let quarantine_path = root.join(&quarantine);
            for entry in walkdir::WalkDir::new(&root)
                .follow_links(false)
                .into_iter()
                .filter_entry(|entry| {
                    !entry.path().starts_with(&quarantine_path)
                        && (entry.depth() == 0
                            || !entry.file_name().to_string_lossy().starts_with('.'))
                })
                .filter_map(|entry| entry.ok())
            {
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path();
                let ext = path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .map(|ext| ext.to_ascii_lowercase())
                    .unwrap_or_default();
                if !accepts.accepts_extension(&ext) {
                    continue;
                }
                let kind = media_kind_for_extension(&ext);
                if kind != MediaKind::Photo && !(kind == MediaKind::Video && video_frames > 0) {
                    continue;
                }
                let relative_path = match path.strip_prefix(&root) {
                    Ok(relative) => relative.to_path_buf(),
                    Err(_) => continue,
                };
                let parent = match relative_path.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() => parent,
                    _ => continue,
                };
                let Some(folder_label) = folder_label_from_relative_dir(parent) else {
                    continue;
                };
                let metadata = match entry.metadata() {
                    Ok(metadata) => metadata,
                    Err(_) => continue,
                };
                let folder_key = parent.to_string_lossy().replace('\\', "/");
                let modified_at = metadata
                    .modified()
                    .map(system_time_to_utc)
                    .unwrap_or_else(|_| Utc::now());
                out.push(ArchiveCandidate {
                    relative_path,
                    absolute_path: path.to_path_buf(),
                    folder_key,
                    folder_label,
                    size_bytes: metadata.len(),
                    modified_at,
                    kind,
                });
            }
            out.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
            out
        })
        .await
        .unwrap_or_default();
        crate::cancel::check(cancel)?;

        let index = self.state.load_archive_labels().unwrap_or_default();
        let max_samples = self.config.archive_learning.max_samples_per_folder.max(1);
        let mut by_folder: BTreeMap<String, Vec<ArchiveCandidate>> = BTreeMap::new();
        for candidate in candidates {
            by_folder
                .entry(candidate.folder_key.clone())
                .or_default()
                .push(candidate);
        }

        let mut next_index = ArchiveLabelIndex::default();
        let mut pending: Vec<ArchiveCandidate> = Vec::new();
        for (folder_key, mut files) in by_folder {
            files.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
            let existing = index.folders.get(&folder_key);
            let folder_label = existing
                .map(|profile| profile.label.clone())
                .or_else(|| files.first().map(|file| file.folder_label.clone()))
                .unwrap_or_default();
            let selected = select_folder_samples(&files, existing, max_samples);
            let mut samples = Vec::new();
            for file in &selected {
                let existing_sample = existing.and_then(|profile| {
                    profile
                        .samples
                        .iter()
                        .find(|sample| sample.relative_path == file.relative_path)
                });
                let current = existing_sample
                    .map(|sample| sample.is_current(file.size_bytes, file.modified_at))
                    .unwrap_or(false);
                let needs_analysis = !current
                    || existing_sample
                        .map(|sample| !sample.has_content())
                        .unwrap_or(true);
                if needs_analysis && pending.len() < self.config.archive_learning.max_index_per_run
                {
                    pending.push(file.clone());
                }
                let sample = existing_sample
                    .filter(|_| current)
                    .cloned()
                    .unwrap_or_else(|| ArchiveSceneSample {
                        relative_path: file.relative_path.clone(),
                        size_bytes: file.size_bytes,
                        modified_at: file.modified_at,
                        signature: Vec::new(),
                        embedding: Vec::new(),
                        labels: Vec::new(),
                    });
                samples.push(sample);
            }
            if !samples.is_empty() {
                next_index.folders.insert(
                    folder_key,
                    ArchiveFolderProfile {
                        label: folder_label,
                        samples,
                    },
                );
            }
        }
        let mut index = next_index;

        let total_pending = pending.len();
        let mut analyzed = 0usize;
        let mut failures = 0usize;
        let mut semantic_seen = false;
        for chunk in pending.chunks(16) {
            crate::cancel::check(cancel)?;
            let inputs: Vec<VisualInput> = chunk
                .iter()
                .map(|candidate| VisualInput {
                    id: candidate.relative_path.to_string_lossy().to_string(),
                    path: candidate.absolute_path.clone(),
                    kind: candidate.kind,
                })
                .collect();
            match self.inference.analyze(&inputs).await {
                Ok(results) => {
                    let by_id: HashMap<&str, &VisualResult> = results
                        .iter()
                        .map(|result| (result.id.as_str(), result))
                        .collect();
                    for candidate in chunk {
                        let id = candidate.relative_path.to_string_lossy().to_string();
                        let Some(result) = by_id.get(id.as_str()) else {
                            failures += 1;
                            continue;
                        };
                        if result.error.is_some() {
                            failures += 1;
                        }
                        if !result.embedding.is_empty() {
                            semantic_seen = true;
                        }
                        if let Some(profile) = index.folders.get_mut(&candidate.folder_key) {
                            if let Some(sample) = profile
                                .samples
                                .iter_mut()
                                .find(|sample| sample.relative_path == candidate.relative_path)
                            {
                                sample.signature = result.signature.clone();
                                sample.embedding = result.embedding.clone();
                                sample.labels = result
                                    .labels
                                    .iter()
                                    .map(|label| label.label.clone())
                                    .collect();
                                sample.size_bytes = candidate.size_bytes;
                                sample.modified_at = candidate.modified_at;
                            }
                        }
                    }
                }
                Err(err) => {
                    failures += chunk.len();
                    plan_warnings.push(format!("archive label analysis failed: {err:#}"));
                }
            }
            analyzed += chunk.len();
            self.emit(
                progress,
                AnalysisStage::Enriching,
                analyzed,
                total_pending,
                format!("learning archive labels {analyzed}/{total_pending}"),
                vec![],
            );
            if !semantic_seen
                && !self.config.archive_learning.allow_scene_signature_fallback
                && analyzed >= 16
            {
                plan_warnings.push(
                    "archive label learning paused: the inference backend returned no semantic \
                     embeddings"
                        .into(),
                );
                break;
            }
        }
        if failures > 0 {
            plan_warnings.push(format!(
                "archive label learning could not analyze {failures} file(s); \
                 they will be retried on the next run"
            ));
        }
        index.updated_at = Utc::now();
        if let Err(err) = self.state.save_archive_labels(&index) {
            plan_warnings.push(format!("saving archive label cache failed: {err:#}"));
        } else if !pending.is_empty() {
            plan_warnings.push(format!(
                "archive label cache refreshed with {} sample(s)",
                index.content_sample_count()
            ));
        }
        Ok(index)
    }

    async fn build_clusters<F>(
        &self,
        progress: &F,
        working: &mut [WorkingItem],
        order: &[usize],
        item_cluster: &mut [usize],
        archive_labels: &ArchiveLabelIndex,
        plan_warnings: &mut Vec<String>,
    ) -> Vec<Cluster>
    where
        F: Fn(AnalysisProgress) + Send + Sync,
    {
        let members: Vec<ClusterMember> = order.iter().map(|&i| working[i].member()).collect();
        let groups = cluster_members(&members, &self.config.clustering);
        let total = groups.len();
        let mut clusters = Vec::with_capacity(total);
        for (ci, group) in groups.iter().enumerate() {
            let positions = &group.indices;
            let indices: Vec<usize> = positions.iter().map(|&pos| order[pos]).collect();
            let subset: Vec<ClusterMember> =
                positions.iter().map(|&pos| members[pos].clone()).collect();
            let start = indices.iter().map(|&i| working[i].capture_time).min();
            let end = indices.iter().map(|&i| working[i].capture_time).max();
            let cluster_id = format!("cluster-{:02}", ci + 1);

            let observed_points: Vec<GeoPoint> = indices
                .iter()
                .filter_map(|&i| working[i].metadata.gps)
                .collect();
            let centroid = centroid(&observed_points);

            let place = if self.config.geocoding.enabled && self.geocoder.name() != "noop" {
                match centroid {
                    Some(point) => match self.geocoder.reverse(&point).await {
                        Ok(place) => place,
                        Err(err) => {
                            plan_warnings.push(format!(
                                "reverse geocoding failed for cluster {cluster_id}: {err:#}"
                            ));
                            None
                        }
                    },
                    None => None,
                }
            } else {
                None
            };
            let mut label = infer_activity(
                &subset,
                start,
                &self.config.clustering,
                place.as_ref(),
                self.config.localization.language,
            );
            if should_try_archive_label(&label, &self.config.archive_learning) {
                let inputs: Vec<ArchiveMatchInput<'_>> = subset
                    .iter()
                    .map(|member| ArchiveMatchInput {
                        signature: member.visual_signature.as_deref().unwrap_or(&[]),
                        embedding: member.semantic_embedding.as_deref().unwrap_or(&[]),
                    })
                    .filter(ArchiveMatchInput::has_content)
                    .collect();
                if let Some(suggestion) =
                    suggest_archive_label(&inputs, archive_labels, &self.config.archive_learning)
                {
                    let confidence = (0.55 + suggestion.score * 0.4).clamp(0.0, 0.95);
                    let method = if suggestion.semantic_votes > 0 {
                        "semantic"
                    } else {
                        "scene"
                    };
                    label = InferredValue {
                        value: Some(suggestion.label.clone()),
                        source: ValueSource::ArchiveLabel,
                        confidence,
                        note: Some(format!(
                            "archive match: {} of {} item(s) resemble '{}' ({} match, avg similarity {:.2}); folder {}",
                            suggestion.votes,
                            inputs.len(),
                            suggestion.label,
                            method,
                            suggestion.avg_similarity,
                            suggestion.folder
                        )),
                    };
                }
            }
            let confidence = cluster_confidence(&subset, start, end, &self.config.clustering);
            let low_confidence = confidence < self.config.clustering.low_confidence_threshold
                || label.confidence < self.config.clustering.activity_confidence_threshold
                || indices.len() < self.config.clustering.min_cluster_size_for_confidence;
            let aggregated = aggregate_labels(&subset);
            let visual_summary = if aggregated.is_empty() {
                None
            } else {
                Some(VisualSummary {
                    labels: aggregated
                        .iter()
                        .take(5)
                        .map(|(label, score)| VisualLabel {
                            label: label.clone(),
                            score: *score,
                        })
                        .collect(),
                    confidence: visual_confidence_average(&subset),
                    backend: Some(self.inference.name().to_string()),
                })
            };

            // Extrapolate missing GPS and timestamps from observed cluster neighbors.
            let max_gap =
                chrono::Duration::minutes(self.config.clustering.neighbor_max_gap_minutes.max(0));
            let observed_gps: Vec<(usize, GeoPoint)> = indices
                .iter()
                .filter_map(|&i| working[i].metadata.gps.map(|g| (i, g)))
                .collect();
            let observed_times: Vec<(usize, NaiveDateTime)> = indices
                .iter()
                .filter(|&&i| working[i].capture_time_source.is_observed())
                .map(|&i| (i, working[i].capture_time))
                .collect();
            let device_mode = mode_device(working, &indices);
            let offset_mode = mode_offset(working, &indices);

            for &i in &indices {
                item_cluster[i] = ci;
                let current_time = working[i].capture_time;
                if self.config.clustering.extrapolate_time
                    && !working[i].capture_time_source.is_observed()
                {
                    if let Some((_, neighbor_time)) = observed_times
                        .iter()
                        .min_by_key(|(_, t)| (*t - current_time).num_seconds().abs())
                        .filter(|(_, t)| (*t - current_time).abs() <= max_gap)
                    {
                        working[i].capture_time = *neighbor_time;
                        working[i].capture_time_source = ValueSource::ClusterNeighbor;
                        working[i].flags.remove(&ItemFlag::FileMtimeFallback);
                        working[i].flags.insert(ItemFlag::InferredTime);
                        working[i].warnings.push(
                            "timestamp extrapolated from a cluster neighbor (no camera time)"
                                .into(),
                        );
                    }
                }
                if self.config.clustering.extrapolate_gps && working[i].gps.is_none() {
                    let nearest_gps = observed_gps
                        .iter()
                        .map(|(j, gps)| (working[*j].capture_time, *gps))
                        .min_by_key(|(time, _)| (*time - current_time).num_seconds().abs())
                        .filter(|(time, _)| (*time - current_time).abs() <= max_gap)
                        .map(|(_, gps)| gps);
                    if let Some(gps) = nearest_gps {
                        working[i].gps = Some(gps);
                        working[i].gps_source = ValueSource::ClusterNeighbor;
                        working[i].flags.insert(ItemFlag::InferredGps);
                        working[i]
                            .warnings
                            .push("GPS extrapolated from a nearby file in the same cluster".into());
                    }
                }
                if self.config.clustering.extrapolate_device {
                    if let Some((make, model)) = &device_mode {
                        let mut changed = false;
                        if working[i].make.is_none() && make.is_some() {
                            working[i].make = make.clone();
                            changed = true;
                        }
                        if working[i].model.is_none() && model.is_some() {
                            working[i].model = model.clone();
                            changed = true;
                        }
                        if changed {
                            working[i].device_source = ValueSource::ClusterNeighbor;
                            working[i].flags.insert(ItemFlag::InferredDevice);
                        }
                    }
                }
                if working[i].utc_offset_minutes.is_none() {
                    let inferred_offset =
                        offset_mode.or(self.config.clustering.default_utc_offset_minutes);
                    if let Some(offset) = inferred_offset {
                        working[i].utc_offset_minutes = Some(offset);
                        working[i].utc_offset_source = if offset_mode == Some(offset) {
                            ValueSource::ClusterNeighbor
                        } else {
                            ValueSource::Default
                        };
                        working[i].flags.insert(ItemFlag::InferredTimezone);
                        working[i].warnings.push(format!(
                            "timezone offset {} inferred from {}",
                            format_offset(offset),
                            if offset_mode == Some(offset) {
                                "a cluster neighbor"
                            } else {
                                "clustering.default_utc_offset_minutes"
                            }
                        ));
                    }
                }
                if working[i].capture_time_is_utc {
                    let offset = working[i].utc_offset_minutes.unwrap_or(0);
                    if offset != 0 {
                        working[i].capture_time += chrono::Duration::minutes(offset as i64);
                        working[i].warnings.push(format!(
                            "QuickTime creation time (UTC) converted to local using {}",
                            format_offset(offset)
                        ));
                    }
                    working[i].capture_time_is_utc = false;
                }
            }
            // Extrapolation can move timestamps; keep cluster bounds truthful.
            let final_start = indices.iter().map(|&i| working[i].capture_time).min();
            let final_end = indices.iter().map(|&i| working[i].capture_time).max();

            clusters.push(Cluster {
                id: cluster_id,
                label,
                start: final_start,
                end: final_end,
                centroid,
                place,
                photo_count: indices
                    .iter()
                    .filter(|&&i| working[i].file.media_kind == MediaKind::Photo)
                    .count(),
                video_count: indices
                    .iter()
                    .filter(|&&i| working[i].file.media_kind == MediaKind::Video)
                    .count(),
                confidence,
                low_confidence,
                decision: Decision::Pending,
                transfer_mode: None,
                item_ids: indices.iter().map(|&i| working[i].id.clone()).collect(),
                warnings: Vec::new(),
                grouping_note: group.boundary_note.clone(),
                visual_summary,
            });
            self.emit(
                progress,
                AnalysisStage::Enriching,
                ci + 1,
                total,
                format!("enriched cluster {}/{}", ci + 1, total),
                vec![],
            );
        }
        crate::cluster::apply_recurring_place_labels(
            &mut clusters,
            self.config.localization.language,
        );
        clusters
    }

    /// Recompute every target path from overrides + cluster labels. Called after
    /// planning and after any review edit. Paths are sanitized and confined.
    pub fn recompute_targets(&self, plan: &mut AnalysisPlan) -> Result<()> {
        let archive_root = absolute(&plan.archive_root)?;
        let clusters: HashMap<String, Cluster> = plan
            .clusters
            .iter()
            .map(|c| (c.id.clone(), c.clone()))
            .collect();
        let mut allocator = PathAllocator::new(
            self.config.folders.on_collision,
            self.config.folders.collision_suffix.clone(),
        );
        for item in &mut plan.items {
            let cluster = clusters.get(&item.cluster_id);
            let ctx = template_context(item, cluster);
            let folder = match item.overrides.target_dir.as_deref() {
                Some(dir) => PathBuf::from(sanitize_relative_dir(
                    dir,
                    self.config.folders.sanitize_max_segment_len,
                )),
                None => render_folder(
                    &plan.folder_template,
                    &ctx,
                    self.config.folders.sanitize_max_segment_len,
                )?,
            };
            let name = match item.overrides.target_name.as_deref() {
                Some(name) => sanitize_filename_override(
                    name,
                    &ctx.extension,
                    self.config.folders.sanitize_max_segment_len,
                ),
                None => render_filename(
                    &plan.filename_template,
                    &ctx,
                    self.config.folders.sanitize_max_segment_len,
                )?,
            };
            let desired = archive_root.join(&folder).join(&name);
            ensure_within(&archive_root, &desired)?;
            item.target_dir = folder.to_string_lossy().replace('\\', "/");
            item.target_name = name;
            match allocator.allocate(desired.clone()) {
                Some(target) => {
                    item.target_path = target;
                    item.warnings
                        .retain(|w| !w.starts_with("target path collision"));
                }
                None => {
                    item.target_path = desired;
                    item.decision = Decision::Denied;
                    item.warnings.push(format!(
                        "target path collision and folders.on_collision=skip: {}",
                        item.target_path.display()
                    ));
                }
            }
        }
        plan.updated_at = Utc::now();
        Ok(())
    }

    async fn apply_dedupe<F>(
        &self,
        plan: &mut AnalysisPlan,
        progress: &F,
        cancel: &CancelToken,
    ) -> Result<()>
    where
        F: Fn(AnalysisProgress) + Send + Sync,
    {
        crate::cancel::check(cancel)?;
        use crate::config::DedupeMode;
        if self.config.dedupe.mode == DedupeMode::Off || plan.items.is_empty() {
            return Ok(());
        }
        self.emit(
            progress,
            AnalysisStage::Planning,
            0,
            plan.items.len(),
            "checking duplicates",
            vec![],
        );
        let mut index = self.state.load_archive_index()?;
        if index.entries.is_empty()
            && self.config.dedupe.check_archive
            && self.config.dedupe.index_archive_on_first_run
        {
            let archive_root_abs = absolute(&self.config.paths.archive_root)?;
            let quarantine = archive_root_abs.join(&self.config.archive_dedup.quarantine_dir);
            self.emit(
                progress,
                AnalysisStage::Planning,
                0,
                0,
                "indexing existing archive for already-archived detection",
                vec![],
            );
            match index_archive_blocking(&archive_root_abs, &quarantine, &self.config).await {
                Ok(seeded) => {
                    index = seeded;
                    self.state.save_archive_index(&index)?;
                    plan.warnings.push(format!(
                        "seeded archive index with {} existing file(s)",
                        index.entries.len()
                    ));
                }
                Err(err) => plan
                    .warnings
                    .push(format!("archive indexing failed: {err:#}")),
            }
        }

        let mut exact_seen: HashMap<String, PathBuf> = HashMap::new();
        let mut perceptual_seen: Vec<(PathBuf, u64)> = Vec::new();
        for item in &mut plan.items {
            crate::cancel::check(cancel)?;
            if item.sha256.is_empty() {
                continue;
            }
            if self.config.dedupe.check_archive {
                if let Some(archive) = index.entries.get(&item.sha256) {
                    item.duplicate = DuplicateStatus::AlreadyArchived {
                        path: archive.path.clone(),
                    };
                    item.flags.insert(ItemFlag::AlreadyArchived);
                    if !self.config.dedupe.reimport_already_archived {
                        item.decision = Decision::Denied;
                    }
                    continue;
                }
            }
            if let Some(existing) = exact_seen.get(&item.sha256) {
                item.duplicate = DuplicateStatus::ExactHash {
                    of_path: existing.clone(),
                    scope: DuplicateScope::PendingBatch,
                };
                item.flags.insert(ItemFlag::DuplicateInPlan);
                item.decision = Decision::Denied;
                continue;
            }
            if let DedupeMode::Perceptual = self.config.dedupe.mode {
                if let Some(hash) = item
                    .perceptual_hash
                    .as_deref()
                    .and_then(crate::hash::parse_dhash)
                {
                    let plan_match = perceptual_seen
                        .iter()
                        .map(|(path, other)| {
                            (path.clone(), crate::hash::hamming_distance(hash, *other))
                        })
                        .filter(|(_, d)| *d <= self.config.dedupe.perceptual_threshold)
                        .min_by_key(|(_, d)| *d);
                    let archive_match = index
                        .entries
                        .values()
                        .filter_map(|e| {
                            e.perceptual_hash
                                .as_deref()
                                .and_then(crate::hash::parse_dhash)
                                .map(|other| {
                                    (e.path.clone(), crate::hash::hamming_distance(hash, other))
                                })
                        })
                        .filter(|(_, d)| *d <= self.config.dedupe.perceptual_threshold)
                        .min_by_key(|(_, d)| *d);
                    match (plan_match, archive_match) {
                        (Some((path, distance)), _) => {
                            item.duplicate = DuplicateStatus::Perceptual {
                                of_path: path,
                                distance,
                                scope: DuplicateScope::PendingBatch,
                            };
                            item.flags.insert(ItemFlag::PerceptualDuplicate);
                            item.warnings.push(format!(
                                "visually similar to an item in this batch (distance {distance}); review before approving"
                            ));
                        }
                        (None, Some((path, distance))) => {
                            item.duplicate = DuplicateStatus::Perceptual {
                                of_path: path,
                                distance,
                                scope: DuplicateScope::Archive,
                            };
                            item.flags.insert(ItemFlag::PerceptualDuplicate);
                            item.warnings.push(format!(
                                "visually similar to an archived file (distance {distance}); review before approving"
                            ));
                        }
                        _ => {}
                    }
                    perceptual_seen.push((item.source_path.clone(), hash));
                }
            }
            exact_seen.insert(item.sha256.clone(), item.source_path.clone());
        }
        Ok(())
    }

    pub fn patch_item(
        &self,
        plan: &mut AnalysisPlan,
        item_id: &str,
        decision: Option<Decision>,
        mut overrides: Option<ItemOverrides>,
        transfer_mode: Option<TransferMode>,
    ) -> Result<()> {
        if plan.status != PlanStatus::Draft {
            bail!(
                "plan {} is {:?}; review edits require status draft",
                plan.batch_id,
                plan.status
            );
        }
        let cluster_id = {
            let item = plan
                .item(item_id)
                .with_context(|| format!("unknown item {item_id}"))?;
            item.cluster_id.clone()
        };
        if let Some(mode) = transfer_mode {
            overrides
                .get_or_insert_with(ItemOverrides::default)
                .transfer_mode = Some(mode);
        }
        if let Some(overrides) = &overrides {
            validate_item_overrides(overrides)?;
        }
        let now = Utc::now();
        let default_transfer_mode = plan.default_transfer_mode;
        let item = plan.item_mut(item_id).unwrap();
        if let Some(decision) = decision {
            item.decision = decision;
            item.approved_at = decision.is_approved().then_some(now);
        }
        if let Some(overrides) = overrides {
            item.overrides = overrides;
            item.transfer_mode = item
                .overrides
                .transfer_mode
                .unwrap_or(default_transfer_mode);
        }
        let _ = cluster_id;
        self.recompute_targets(plan)?;
        plan.recompute_summary();
        self.state.save_plan(plan)?;
        self.state.append_event(
            "plan_item_edited",
            Some(&plan.batch_id),
            serde_json::json!({"item_id": item_id, "decision": plan.item(item_id).map(|i| i.decision)}),
        )?;
        Ok(())
    }

    pub fn patch_cluster(
        &self,
        plan: &mut AnalysisPlan,
        cluster_id: &str,
        label: Option<String>,
        decision: Option<Decision>,
        transfer_mode: Option<TransferMode>,
    ) -> Result<()> {
        self.patch_cluster_with_mode(plan, cluster_id, label, decision, transfer_mode.map(Some))
    }

    /// Like [`Engine::patch_cluster`] but distinguishes "leave the cluster mode
    /// unchanged" (`None`) from "inherit the plan default" (`Some(None)`).
    pub fn patch_cluster_with_mode(
        &self,
        plan: &mut AnalysisPlan,
        cluster_id: &str,
        label: Option<String>,
        decision: Option<Decision>,
        transfer_mode: Option<Option<TransferMode>>,
    ) -> Result<()> {
        if plan.status != PlanStatus::Draft {
            bail!(
                "plan {} is {:?}; review edits require status draft",
                plan.batch_id,
                plan.status
            );
        }
        let now = Utc::now();
        let item_ids = {
            let cluster = plan
                .cluster_mut(cluster_id)
                .with_context(|| format!("unknown cluster {cluster_id}"))?;
            if let Some(label) = label {
                if !label.trim().is_empty() {
                    cluster.label = InferredValue {
                        value: Some(label.trim().to_string()),
                        source: ValueSource::User,
                        confidence: 1.0,
                        note: Some("edited during review".into()),
                    };
                }
            }
            if let Some(decision) = decision {
                cluster.decision = decision;
            }
            if let Some(mode) = transfer_mode {
                cluster.transfer_mode = mode;
            }
            cluster.item_ids.clone()
        };
        if let Some(decision) = decision {
            for item in plan.items.iter_mut().filter(|i| item_ids.contains(&i.id)) {
                if decision.is_approved() && item.decision.is_pending() {
                    item.decision = Decision::Approved;
                    item.approved_at = Some(now);
                } else if decision == Decision::Denied {
                    item.decision = Decision::Denied;
                    item.approved_at = None;
                }
            }
        }
        self.recompute_targets(plan)?;
        plan.recompute_summary();
        self.state.save_plan(plan)?;
        self.state.append_event(
            "plan_cluster_edited",
            Some(&plan.batch_id),
            serde_json::json!({"cluster_id": cluster_id, "decision": decision, "transfer_mode": transfer_mode}),
        )?;
        Ok(())
    }

    pub fn patch_items_bulk(
        &self,
        plan: &mut AnalysisPlan,
        item_ids: &[String],
        decision: Decision,
    ) -> Result<usize> {
        if plan.status != PlanStatus::Draft {
            bail!(
                "plan {} is {:?}; bulk review edits require status draft",
                plan.batch_id,
                plan.status
            );
        }
        let wanted: BTreeSet<&str> = item_ids.iter().map(String::as_str).collect();
        let unknown: Vec<&str> = wanted
            .iter()
            .copied()
            .filter(|id| plan.item(id).is_none())
            .collect();
        if !unknown.is_empty() {
            bail!("unknown item(s): {}", unknown.join(", "));
        }
        let now = Utc::now();
        let mut changed = 0usize;
        for item in plan
            .items
            .iter_mut()
            .filter(|i| wanted.contains(i.id.as_str()))
        {
            item.decision = decision;
            item.approved_at = decision.is_approved().then_some(now);
            changed += 1;
        }
        self.recompute_targets(plan)?;
        plan.recompute_summary();
        self.state.save_plan(plan)?;
        self.state.append_event(
            "plan_items_bulk_edited",
            Some(&plan.batch_id),
            serde_json::json!({"decision": decision, "requested": item_ids.len(), "changed": changed}),
        )?;
        Ok(changed)
    }

    pub fn decline_plan(&self, plan: &mut AnalysisPlan, declined_by: Option<&str>) -> Result<()> {
        if plan.status != PlanStatus::Draft {
            bail!(
                "plan {} is {:?}, expected draft",
                plan.batch_id,
                plan.status
            );
        }
        let now = Utc::now();
        for item in &mut plan.items {
            item.decision = Decision::Denied;
            item.approved_at = None;
        }
        for cluster in &mut plan.clusters {
            cluster.decision = Decision::Denied;
        }
        plan.status = PlanStatus::Declined;
        plan.updated_at = now;
        plan.recompute_summary();
        self.state.save_plan(plan)?;
        self.state.append_event(
            "plan_declined",
            Some(&plan.batch_id),
            serde_json::json!({
                "items": plan.summary.items,
                "denied": plan.summary.denied,
                "declined_by": declined_by,
            }),
        )?;
        Ok(())
    }

    pub fn reopen_plan(&self, plan: &mut AnalysisPlan, reopened_by: Option<&str>) -> Result<()> {
        if plan.status != PlanStatus::Declined {
            bail!(
                "plan {} is {:?}, expected declined",
                plan.batch_id,
                plan.status
            );
        }
        let now = Utc::now();
        for item in &mut plan.items {
            item.decision = Decision::Pending;
            item.approved_at = None;
        }
        for cluster in &mut plan.clusters {
            cluster.decision = Decision::Pending;
        }
        plan.status = PlanStatus::Draft;
        plan.updated_at = now;
        plan.recompute_summary();
        self.state.save_plan(plan)?;
        self.state.append_event(
            "plan_reopened",
            Some(&plan.batch_id),
            serde_json::json!({
                "items": plan.summary.items,
                "reopened_by": reopened_by,
            }),
        )?;
        Ok(())
    }

    pub fn approve_plan(&self, plan: &mut AnalysisPlan, approved_by: Option<&str>) -> Result<()> {
        if plan.status != PlanStatus::Draft {
            bail!(
                "plan {} is {:?}, expected draft",
                plan.batch_id,
                plan.status
            );
        }
        if plan.summary.approved == 0 {
            bail!("no items are approved; deny or approve items before approving the plan");
        }
        if self.config.transfer.require_all_items_decided && plan.summary.pending > 0 {
            bail!(
                "{} item(s) are still pending; decide every item or use approve-all before \
                 committing the plan",
                plan.summary.pending
            );
        }
        let now = Utc::now();
        for item in plan.items.iter_mut().filter(|i| i.decision.is_approved()) {
            if item.approved_at.is_none() {
                item.approved_at = Some(now);
            }
        }
        plan.status = PlanStatus::Approved;
        plan.updated_at = now;
        plan.recompute_summary();
        self.state.save_plan(plan)?;
        self.state.append_event(
            "plan_approved",
            Some(&plan.batch_id),
            serde_json::json!({
                "approved": plan.summary.approved,
                "denied": plan.summary.denied,
                "approved_by": approved_by,
            }),
        )?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn absolute(path: &Path) -> Result<PathBuf> {
    std::path::absolute(path).with_context(|| format!("resolve {}", path.display()))
}

fn validate_item_overrides(overrides: &ItemOverrides) -> Result<()> {
    if let Some(offset) = overrides.utc_offset_minutes {
        if !(-840..=840).contains(&offset) {
            bail!("utc_offset_minutes override must be between -840 and 840");
        }
    }
    if let Some(gps) = &overrides.gps {
        if !gps.is_valid() {
            bail!("GPS override must have finite latitude -90..90 and longitude -180..180");
        }
        if let Some(altitude) = gps.altitude_m {
            if !altitude.is_finite() {
                bail!("altitude_m override must be finite");
            }
        }
    }
    Ok(())
}

pub fn new_batch_id() -> String {
    format!(
        "batch-{}-{}",
        Utc::now().format("%Y%m%dT%H%M%SZ"),
        short_id()
    )
}

fn short_id() -> String {
    Uuid::new_v4().simple().to_string()[..10].to_string()
}

fn time_source_confidence(source: ValueSource) -> f32 {
    match source {
        ValueSource::Exif | ValueSource::QuickTime => 1.0,
        ValueSource::Filename => 0.85,
        ValueSource::FilenameDate => 0.55,
        ValueSource::ClusterNeighbor => 0.55,
        ValueSource::FileMtime => 0.4,
        ValueSource::User => 1.0,
        _ => 0.3,
    }
}

fn gps_source_confidence(source: ValueSource) -> f32 {
    match source {
        ValueSource::Exif => 1.0,
        ValueSource::ClusterNeighbor => 0.6,
        ValueSource::User => 1.0,
        _ => 0.3,
    }
}

fn device_source_confidence(source: ValueSource) -> f32 {
    match source {
        ValueSource::Exif | ValueSource::QuickTime => 1.0,
        ValueSource::ClusterNeighbor => 0.7,
        ValueSource::User => 1.0,
        _ => 0.3,
    }
}

fn time_source_note(source: ValueSource) -> Option<String> {
    match source {
        ValueSource::Filename => Some("timestamp parsed from filename".into()),
        ValueSource::FilenameDate => {
            Some("date parsed from filename; local noon used as a placeholder".into())
        }
        ValueSource::FileMtime => Some("fallback file modification time".into()),
        ValueSource::ClusterNeighbor => Some("extrapolated from a cluster neighbor".into()),
        _ => None,
    }
}

fn centroid(points: &[GeoPoint]) -> Option<GeoPoint> {
    if points.is_empty() {
        return None;
    }
    let n = points.len() as f64;
    let lat = points.iter().map(|p| p.lat).sum::<f64>() / n;
    let lon = points.iter().map(|p| p.lon).sum::<f64>() / n;
    let altitudes: Vec<f64> = points.iter().filter_map(|p| p.altitude_m).collect();
    let altitude_m = if altitudes.is_empty() {
        None
    } else {
        Some(altitudes.iter().sum::<f64>() / altitudes.len() as f64)
    };
    Some(GeoPoint {
        lat,
        lon,
        altitude_m,
    })
}

fn mode_device(
    working: &[WorkingItem],
    indices: &[usize],
) -> Option<(Option<String>, Option<String>)> {
    let mut counts: BTreeMap<(String, String), usize> = BTreeMap::new();
    for &i in indices {
        let make = working[i].metadata.make.clone();
        let model = working[i].metadata.model.clone();
        if make.is_none() && model.is_none() {
            continue;
        }
        *counts
            .entry((make.unwrap_or_default(), model.unwrap_or_default()))
            .or_default() += 1;
    }
    counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map(|((make, model), _)| {
            (
                (!make.is_empty()).then_some(make),
                (!model.is_empty()).then_some(model),
            )
        })
}

fn mode_offset(working: &[WorkingItem], indices: &[usize]) -> Option<i32> {
    let mut counts: BTreeMap<i32, usize> = BTreeMap::new();
    for &i in indices {
        if let Some(offset) = working[i].utc_offset_minutes {
            *counts.entry(offset).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map(|(offset, _)| offset)
}

fn format_offset(minutes: i32) -> String {
    let sign = if minutes < 0 { '-' } else { '+' };
    let abs = minutes.abs();
    format!("UTC{sign}{:02}:{:02}", abs / 60, abs % 60)
}

fn template_context(item: &PlanItem, cluster: Option<&Cluster>) -> TemplateContext {
    let source = &item.relative_source;
    let original_stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "media".into());
    let original_filename = source
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| original_stem.clone());
    let extension = source
        .extension()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let activity = item
        .overrides
        .activity
        .clone()
        .or_else(|| cluster.and_then(|c| c.label.value.clone()))
        .or_else(|| item.inferred.activity.value.clone())
        .unwrap_or_default();
    TemplateContext {
        capture_time: item.effective_capture_time(),
        activity,
        make: item.inferred.make.value.clone(),
        model: item.inferred.model.value.clone(),
        city: item
            .overrides
            .city
            .clone()
            .or_else(|| item.inferred.city.value.clone()),
        country: item
            .overrides
            .country
            .clone()
            .or_else(|| item.inferred.country.value.clone()),
        original_stem,
        original_filename,
        extension,
        cluster_id: item.cluster_id.clone(),
    }
}

fn select_folder_samples(
    files: &[ArchiveCandidate],
    existing: Option<&ArchiveFolderProfile>,
    max_samples: usize,
) -> Vec<ArchiveCandidate> {
    let mut selected = Vec::new();
    if let Some(profile) = existing {
        for sample in &profile.samples {
            if let Some(file) = files
                .iter()
                .find(|file| file.relative_path == sample.relative_path)
            {
                selected.push(file.clone());
            }
            if selected.len() >= max_samples {
                break;
            }
        }
    }
    if selected.len() < max_samples && !files.is_empty() {
        let slots = max_samples;
        for slot in 0..slots {
            let index = if slots <= 1 {
                files.len() / 2
            } else {
                slot * (files.len() - 1) / (slots - 1)
            };
            let candidate = files[index].clone();
            if !selected
                .iter()
                .any(|file| file.relative_path == candidate.relative_path)
            {
                selected.push(candidate);
            }
            if selected.len() >= max_samples {
                break;
            }
        }
    }
    selected
}

fn should_try_archive_label(
    label: &InferredValue<String>,
    config: &crate::config::ArchiveLearningConfig,
) -> bool {
    if !config.enabled {
        return false;
    }
    match label.source {
        ValueSource::Default | ValueSource::VisualInference | ValueSource::Unknown => true,
        ValueSource::ReverseGeocode => config.override_geocoded,
        _ => false,
    }
}

async fn index_archive_blocking(
    archive_root: &Path,
    quarantine: &Path,
    config: &Config,
) -> Result<ArchiveIndexFile> {
    let root = archive_root.to_path_buf();
    let quarantine = quarantine.to_path_buf();
    let config = config.clone();
    tokio::task::spawn_blocking(move || -> Result<ArchiveIndexFile> {
        let mut index = ArchiveIndexFile::default();
        if !root.is_dir() {
            return Ok(index);
        }
        for entry in walkdir::WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                !e.path().starts_with(&quarantine)
                    && (e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'))
            })
            .filter_map(|e| e.ok())
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            if !config.accepts_extension(&ext) {
                continue;
            }
            let metadata = match entry.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            let sha256 = match sha256_file(path) {
                Ok(s) => s,
                Err(err) => {
                    tracing::warn!(path = %path.display(), error = %err, "archive index hash failed");
                    continue;
                }
            };
            index.entries.insert(
                sha256.clone(),
                ArchiveIndexEntry {
                    sha256,
                    path: path.to_path_buf(),
                    size_bytes: metadata.len(),
                    perceptual_hash: None,
                    batch_id: None,
                    item_id: None,
                    archived_at: Utc::now(),
                },
            );
        }
        index.updated_at = Utc::now();
        Ok(index)
    })
    .await
    .context("archive index task failed")?
}

/// Build a minimal plan for an empty scan (used by the GUI to show "nothing found").
pub fn empty_plan(config: &Config, warning: impl Into<String>) -> Result<AnalysisPlan> {
    let mut plan = AnalysisPlan {
        schema_version: PLAN_SCHEMA_VERSION,
        kind: PlanKind::Landing,
        batch_id: new_batch_id(),
        created_at: Utc::now(),
        updated_at: Utc::now(),
        status: PlanStatus::Draft,
        landing_zone: absolute(&config.paths.landing_zone)?,
        archive_root: absolute(&config.paths.archive_root)?,
        folder_template: config.folders.folder_template.clone(),
        filename_template: config.folders.filename_template.clone(),
        default_transfer_mode: config.transfer.default_mode,
        clusters: vec![],
        items: vec![],
        summary: PlanSummary::default(),
        warnings: vec![warning.into()],
    };
    plan.recompute_summary();
    Ok(plan)
}
