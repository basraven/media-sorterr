use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::NaiveDateTime;
use media_sorterr_core::config::{
    ArchiveDedupConfig, Config, DedupeMode, KeeperPolicy, TransferConfig,
};
use media_sorterr_core::planner::Engine;
use media_sorterr_core::traits::{
    Geocoder, InferenceBackend, MediaProbe, ProbeResult, VisualInput, VisualResult,
};
use media_sorterr_core::types::{
    Decision, GeoPoint, MediaKind, MediaMetadata, Place, PlanKind, PlanStatus, RunItemStatus,
    RunStatus, TransferMode, ValueSource,
};
use media_sorterr_core::CancelToken;

struct FakeProbe;

#[async_trait]
impl MediaProbe for FakeProbe {
    fn name(&self) -> &'static str {
        "fake"
    }

    async fn probe(&self, path: &Path, kind: MediaKind) -> anyhow::Result<ProbeResult> {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let time = parse_name(&name);
        Ok(ProbeResult {
            metadata: MediaMetadata {
                kind,
                mime: Some("image/jpeg".into()),
                width: Some(100),
                height: Some(80),
                capture_time: time,
                make: Some("FakeCam".into()),
                model: Some("Model 1".into()),
                ..Default::default()
            },
            warnings: vec![],
            capture_time_source: ValueSource::Exif,
            gps_source: ValueSource::Exif,
            device_source: ValueSource::Exif,
            derived_utc_offset_minutes: None,
        })
    }
}

fn parse_name(name: &str) -> Option<NaiveDateTime> {
    let date = name.get(0..8)?;
    let time = name.get(9..15)?;
    NaiveDateTime::parse_from_str(&format!("{date} {time}"), "%Y%m%d %H%M%S").ok()
}

struct FakeInference;

#[async_trait]
impl InferenceBackend for FakeInference {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn device(&self) -> media_sorterr_core::config::InferenceDevice {
        media_sorterr_core::config::InferenceDevice::Cpu
    }

    async fn analyze(&self, inputs: &[VisualInput]) -> anyhow::Result<Vec<VisualResult>> {
        Ok(inputs
            .iter()
            .map(|input| VisualResult {
                id: input.id.clone(),
                perceptual_hash: Some("0000000000000000".into()),
                labels: vec![],
                features: None,
                signature: Vec::new(),
                embedding: Vec::new(),
                confidence: 0.4,
                error: None,
            })
            .collect())
    }
}

/// Returns a deliberately different semantic embedding for filenames containing
/// `_b`. Used to prove the planner forwards ONNX/remote embeddings into clustering.
struct SemanticInference;

#[async_trait]
impl InferenceBackend for SemanticInference {
    fn name(&self) -> &'static str {
        "semantic-fake"
    }

    fn device(&self) -> media_sorterr_core::config::InferenceDevice {
        media_sorterr_core::config::InferenceDevice::Cpu
    }

    fn supports_embeddings(&self) -> bool {
        true
    }

    async fn analyze(&self, inputs: &[VisualInput]) -> anyhow::Result<Vec<VisualResult>> {
        Ok(inputs
            .iter()
            .map(|input| {
                let filename = input
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let embedding = if filename.contains("_b") {
                    vec![0.0, 1.0]
                } else {
                    vec![1.0, 0.0]
                };
                VisualResult {
                    id: input.id.clone(),
                    perceptual_hash: None,
                    labels: vec![],
                    features: None,
                    signature: Vec::new(),
                    embedding,
                    confidence: 0.4,
                    error: None,
                }
            })
            .collect())
    }
}

struct FakeGeocoder;

#[async_trait]
impl Geocoder for FakeGeocoder {
    fn name(&self) -> &'static str {
        "noop"
    }

    async fn reverse(&self, _point: &GeoPoint) -> anyhow::Result<Option<Place>> {
        Ok(None)
    }
}

/// Returns a deliberately different scene signature for filenames containing
/// `_b`. Used to prove the planner actually forwards signatures into clustering.
struct SignatureInference;

#[async_trait]
impl InferenceBackend for SignatureInference {
    fn name(&self) -> &'static str {
        "signature-fake"
    }

    fn device(&self) -> media_sorterr_core::config::InferenceDevice {
        media_sorterr_core::config::InferenceDevice::Cpu
    }

    async fn analyze(&self, inputs: &[VisualInput]) -> anyhow::Result<Vec<VisualResult>> {
        Ok(inputs
            .iter()
            .map(|input| {
                let filename = input
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let value = if filename.contains("_b") { 0.5 } else { 0.0 };
                VisualResult {
                    id: input.id.clone(),
                    perceptual_hash: None,
                    labels: vec![],
                    features: None,
                    signature: vec![value; 48],
                    embedding: Vec::new(),
                    confidence: 0.4,
                    error: None,
                }
            })
            .collect())
    }
}

fn test_config(root: &Path) -> Config {
    let mut config = Config::default();
    config.paths.landing_zone = root.join("landing");
    config.paths.archive_root = root.join("archive");
    config.paths.work_dir = Some(root.join("work"));
    config.scan.settle_window_secs = 0;
    config.scan.settle_max_wait_secs = 0;
    config.scan.include_extensions = vec!["jpg".into()];
    config.dedupe.mode = DedupeMode::Exact;
    config.transfer = TransferConfig {
        default_mode: TransferMode::Copy,
        ..config.transfer
    };
    config.archive_dedup = ArchiveDedupConfig {
        mode: DedupeMode::Exact,
        keeper: KeeperPolicy::ShortestPath,
        ..config.archive_dedup
    };
    config
}

fn engine(config: &Config) -> Engine {
    Engine::new(
        config.clone(),
        Arc::new(FakeProbe),
        Arc::new(FakeInference),
        Arc::new(FakeGeocoder),
    )
    .unwrap()
}

fn signature_engine(config: &Config) -> Engine {
    Engine::new(
        config.clone(),
        Arc::new(FakeProbe),
        Arc::new(SignatureInference),
        Arc::new(FakeGeocoder),
    )
    .unwrap()
}

fn semantic_engine(config: &Config) -> Engine {
    Engine::new(
        config.clone(),
        Arc::new(FakeProbe),
        Arc::new(SemanticInference),
        Arc::new(FakeGeocoder),
    )
    .unwrap()
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

#[tokio::test]
async fn cancelled_analysis_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let config = test_config(dir.path());
    std::fs::create_dir_all(&config.paths.landing_zone).unwrap();
    write(
        &config.paths.landing_zone.join("20260625_090827.jpg"),
        b"one",
    );

    let engine = engine(&config);
    let token = CancelToken::new();
    token.cancel();
    let error = engine.analyze_with_cancel(|_| {}, token).await.unwrap_err();
    assert!(
        format!("{error:#}").contains("cancelled"),
        "unexpected error: {error:#}"
    );
    assert!(
        engine.state.list_plans().unwrap().is_empty(),
        "cancelled analysis must not persist a plan"
    );
}

#[tokio::test]
async fn cancelled_execution_keeps_partial_run() {
    let dir = tempfile::tempdir().unwrap();
    let config = test_config(dir.path());
    std::fs::create_dir_all(&config.paths.landing_zone).unwrap();
    for (name, bytes) in [
        ("20260625_090000.jpg", &b"one"[..]),
        ("20260625_100000.jpg", &b"two"[..]),
        ("20260625_110000.jpg", &b"three"[..]),
    ] {
        write(&config.paths.landing_zone.join(name), bytes);
    }

    let engine = engine(&config);
    let mut plan = engine.analyze(|_| {}).await.unwrap();
    let pending: Vec<String> = plan
        .items
        .iter()
        .filter(|i| i.decision == Decision::Pending)
        .map(|i| i.id.clone())
        .collect();
    assert_eq!(pending.len(), 3);
    for id in pending {
        engine
            .patch_item(&mut plan, &id, Some(Decision::Approved), None, None)
            .unwrap();
    }
    engine.approve_plan(&mut plan, Some("test")).unwrap();

    let token = CancelToken::new();
    let flag = token.clone();
    let error = engine
        .execute_with_cancel(
            &plan.batch_id,
            None,
            false,
            move |progress| {
                if progress.done >= 1 {
                    flag.cancel();
                }
            },
            token,
        )
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("cancelled"),
        "unexpected error: {error:#}"
    );

    let run = engine.state.load_run(&plan.batch_id).unwrap();
    assert_eq!(run.status, RunStatus::PartiallyCompleted);
    let done = run
        .items
        .iter()
        .filter(|i| {
            matches!(
                i.status,
                RunItemStatus::Copied | RunItemStatus::Moved | RunItemStatus::Verified
            )
        })
        .count();
    assert_eq!(done, 2);
    assert!(run.items.iter().any(|i| i.status == RunItemStatus::Pending));
    // Rollback must still work for the partial batch.
    let rolled_back = engine.rollback(&plan.batch_id, |_| {}).await.unwrap();
    assert!(matches!(
        rolled_back.status,
        RunStatus::RolledBack | RunStatus::PartiallyRolledBack
    ));
}

#[tokio::test]
async fn visual_signature_splits_an_event_and_records_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = test_config(dir.path());
    std::fs::create_dir_all(&config.paths.landing_zone).unwrap();
    config.inference.visual_analysis = true;
    config.clustering.event_gap_minutes = 60.0;
    config.clustering.visual_grouping = true;
    config.clustering.visual_split_threshold = 0.05;
    config.clustering.visual_min_gap_seconds = 0;
    write(
        &config.paths.landing_zone.join("20260625_090000_a.jpg"),
        b"first scene",
    );
    write(
        &config.paths.landing_zone.join("20260625_090600_b.jpg"),
        b"second scene",
    );

    let engine = signature_engine(&config);
    let plan = engine.analyze(|_| {}).await.unwrap();
    assert_eq!(plan.summary.clusters, 2, "visual change should split");
    let note = plan
        .clusters
        .iter()
        .find_map(|cluster| cluster.grouping_note.as_deref())
        .unwrap_or_default();
    assert!(
        note.contains("visual scene change"),
        "missing grouping evidence: {note}"
    );
}

#[tokio::test]
async fn semantic_embedding_splits_an_event_and_records_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = test_config(dir.path());
    std::fs::create_dir_all(&config.paths.landing_zone).unwrap();
    config.inference.visual_analysis = true;
    config.clustering.event_gap_minutes = 60.0;
    config.clustering.visual_grouping = true;
    config.clustering.semantic_split_threshold = 0.25;
    config.clustering.visual_min_gap_seconds = 0;
    write(
        &config.paths.landing_zone.join("20260625_090000_a.jpg"),
        b"first semantic scene",
    );
    write(
        &config.paths.landing_zone.join("20260625_090600_b.jpg"),
        b"second semantic scene",
    );

    let engine = semantic_engine(&config);
    let plan = engine.analyze(|_| {}).await.unwrap();
    assert_eq!(plan.summary.clusters, 2, "semantic change should split");
    let note = plan
        .clusters
        .iter()
        .find_map(|cluster| cluster.grouping_note.as_deref())
        .unwrap_or_default();
    assert!(
        note.contains("semantic scene change"),
        "missing semantic grouping evidence: {note}"
    );
}

#[tokio::test]
async fn decline_plan_denies_every_item_and_blocks_execution() {
    let dir = tempfile::tempdir().unwrap();
    let config = test_config(dir.path());
    std::fs::create_dir_all(&config.paths.landing_zone).unwrap();
    write(
        &config.paths.landing_zone.join("20260625_090827.jpg"),
        b"decline-one",
    );
    write(
        &config.paths.landing_zone.join("20260625_100000.jpg"),
        b"decline-two",
    );

    let engine = engine(&config);
    let mut plan = engine.analyze(|_| {}).await.unwrap();
    assert_eq!(plan.status, PlanStatus::Draft);
    engine.decline_plan(&mut plan, Some("test")).unwrap();

    assert_eq!(plan.status, PlanStatus::Declined);
    assert!(plan
        .items
        .iter()
        .all(|item| item.decision == Decision::Denied));
    assert_eq!(plan.summary.pending, 0);
    assert_eq!(plan.summary.approved, 0);
    assert_eq!(plan.summary.denied, plan.items.len());
    let error = engine
        .execute(&plan.batch_id, None, false, |_| {})
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("approved"),
        "unexpected error: {error:#}"
    );

    engine.reopen_plan(&mut plan, Some("test")).unwrap();
    assert_eq!(plan.status, PlanStatus::Draft);
    assert!(plan.items.iter().all(|item| item.decision.is_pending()));
    assert_eq!(plan.summary.pending, plan.items.len());
}

#[tokio::test]
async fn landing_copy_plan_approval_execute_and_rollback() {
    let dir = tempfile::tempdir().unwrap();
    let config = test_config(dir.path());
    std::fs::create_dir_all(&config.paths.landing_zone).unwrap();
    write(
        &config.paths.landing_zone.join("20260625_090827.jpg"),
        b"one",
    );
    write(
        &config.paths.landing_zone.join("20260625_100000.jpg"),
        b"two",
    );
    // Byte-identical duplicate: should be auto-denied and never copied.
    write(
        &config.paths.landing_zone.join("20260625_090827_copy.jpg"),
        b"one",
    );

    let engine = engine(&config);
    let plan = engine.analyze(|_| {}).await.unwrap();
    assert_eq!(plan.kind, PlanKind::Landing);
    assert_eq!(plan.items.len(), 3);
    assert_eq!(plan.summary.duplicates, 1);
    assert_eq!(plan.summary.denied, 1);
    assert!(plan.items.iter().any(|i| i.decision == Decision::Denied));

    let mut plan = plan;
    let pending: Vec<String> = plan
        .items
        .iter()
        .filter(|i| i.decision == Decision::Pending)
        .map(|i| i.id.clone())
        .collect();
    for id in pending {
        engine
            .patch_item(&mut plan, &id, Some(Decision::Approved), None, None)
            .unwrap();
    }
    engine.approve_plan(&mut plan, Some("test")).unwrap();
    assert_eq!(plan.status, PlanStatus::Approved);

    let run = engine
        .execute(&plan.batch_id, None, false, |_| {})
        .await
        .unwrap();
    assert_eq!(run.status, media_sorterr_core::types::RunStatus::Completed);
    assert_eq!(run.items.len(), 2);
    let archived: Vec<PathBuf> = walk_files(&config.paths.archive_root);
    assert_eq!(archived.len(), 2);
    let sources: Vec<PathBuf> = walk_files(&config.paths.landing_zone);
    assert_eq!(
        sources.len(),
        3,
        "copy mode must leave all sources in place"
    );

    let run = engine.rollback(&plan.batch_id, |_| {}).await.unwrap();
    assert_eq!(run.status, media_sorterr_core::types::RunStatus::RolledBack);
    assert!(walk_files(&config.paths.archive_root).is_empty());
    assert_eq!(walk_files(&config.paths.landing_zone).len(), 3);
}

#[tokio::test]
async fn move_execution_removes_source_and_rollback_restores_it() {
    let dir = tempfile::tempdir().unwrap();
    let config = test_config(dir.path());
    std::fs::create_dir_all(&config.paths.landing_zone).unwrap();
    write(
        &config.paths.landing_zone.join("20260625_090827.jpg"),
        b"move-me",
    );

    let engine = engine(&config);
    let mut plan = engine.analyze(|_| {}).await.unwrap();
    let item_id = plan.items[0].id.clone();
    engine
        .patch_item(&mut plan, &item_id, Some(Decision::Approved), None, None)
        .unwrap();
    engine.approve_plan(&mut plan, Some("test")).unwrap();
    let run = engine
        .execute(&plan.batch_id, Some(TransferMode::Move), false, |_| {})
        .await
        .unwrap();
    assert_eq!(run.status, media_sorterr_core::types::RunStatus::Completed);
    assert!(!config
        .paths
        .landing_zone
        .join("20260625_090827.jpg")
        .exists());
    assert_eq!(walk_files(&config.paths.archive_root).len(), 1);

    engine.rollback(&plan.batch_id, |_| {}).await.unwrap();
    assert!(config
        .paths
        .landing_zone
        .join("20260625_090827.jpg")
        .exists());
    assert!(walk_files(&config.paths.archive_root).is_empty());
}

#[tokio::test]
async fn archive_dedup_quarantines_duplicate_and_rolls_back() {
    let dir = tempfile::tempdir().unwrap();
    let config = test_config(dir.path());
    std::fs::create_dir_all(&config.paths.landing_zone).unwrap();
    std::fs::create_dir_all(&config.paths.archive_root).unwrap();
    let keeper = config.paths.archive_root.join("a.jpg");
    let duplicate = config.paths.archive_root.join("sub/b.jpg");
    write(&keeper, b"same-bytes");
    write(&duplicate, b"same-bytes");
    write(&config.paths.archive_root.join("sub/unique.jpg"), b"unique");
    write(
        &config
            .paths
            .archive_root
            .join(media_sorterr_core::config::ARCHIVE_METADATA_DIR)
            .join("runs/old-batch.json"),
        b"{}",
    );

    let engine = engine(&config);
    let plan = engine.analyze_archive(|_| {}).await.unwrap();
    assert_eq!(plan.kind, PlanKind::ArchiveDedup);
    assert_eq!(plan.summary.clusters, 1);
    assert_eq!(plan.items.len(), 1);
    let item = plan.items[0].clone();
    assert_eq!(item.source_path, duplicate);
    assert_eq!(
        item.duplicate,
        media_sorterr_core::types::DuplicateStatus::ExactHash {
            of_path: keeper.clone(),
            scope: media_sorterr_core::types::DuplicateScope::Archive,
        }
    );
    assert!(item
        .target_path
        .starts_with(config.paths.archive_root.join(".media-sorterr/quarantine")));

    let mut plan = plan;
    engine
        .patch_item(&mut plan, &item.id, Some(Decision::Approved), None, None)
        .unwrap();
    engine.approve_plan(&mut plan, Some("test")).unwrap();
    let run = engine
        .execute(&plan.batch_id, None, false, |_| {})
        .await
        .unwrap();
    assert_eq!(run.status, media_sorterr_core::types::RunStatus::Completed);
    assert!(keeper.exists());
    assert!(!duplicate.exists());
    assert!(item.target_path.exists());

    engine.rollback(&plan.batch_id, |_| {}).await.unwrap();
    assert!(keeper.exists());
    assert!(duplicate.exists());
    assert!(!item.target_path.exists());
}

#[tokio::test]
async fn move_sidecar_is_restored_with_media() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = test_config(dir.path());
    std::fs::create_dir_all(&config.paths.landing_zone).unwrap();
    let source = config.paths.landing_zone.join("20260625_090827.jpg");
    write(&source, b"move-sidecar");
    config.metadata.write_back = true;
    config.metadata.sidecar_xmp = true;
    config.metadata.write_back_fields = vec!["activity".into()];

    let engine = engine(&config);
    let mut plan = engine.analyze(|_| {}).await.unwrap();
    let item_id = plan.items[0].id.clone();
    engine
        .patch_item(&mut plan, &item_id, Some(Decision::Approved), None, None)
        .unwrap();
    engine.approve_plan(&mut plan, Some("test")).unwrap();
    let run = engine
        .execute(&plan.batch_id, Some(TransferMode::Move), false, |_| {})
        .await
        .unwrap();
    let sidecar = run.items[0]
        .sidecar_path
        .clone()
        .expect("sidecar path recorded");
    assert!(sidecar.exists());
    assert!(!source.exists());

    engine.rollback(&plan.batch_id, |_| {}).await.unwrap();
    assert!(source.exists());
    assert!(source.with_extension("xmp").exists());
    assert!(!sidecar.exists());
}

#[tokio::test]
async fn sidecar_writeback_is_recorded_and_rolled_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = test_config(dir.path());
    std::fs::create_dir_all(&config.paths.landing_zone).unwrap();
    write(
        &config.paths.landing_zone.join("20260625_090827.jpg"),
        b"sidecar",
    );
    config.metadata.write_back = true;
    config.metadata.sidecar_xmp = true;
    config.metadata.write_back_fields = vec!["activity".into(), "capture_time".into()];

    let engine = engine(&config);
    let mut plan = engine.analyze(|_| {}).await.unwrap();
    let item_id = plan.items[0].id.clone();
    engine
        .patch_item(&mut plan, &item_id, Some(Decision::Approved), None, None)
        .unwrap();
    engine.approve_plan(&mut plan, Some("test")).unwrap();
    let run = engine
        .execute(&plan.batch_id, None, false, |_| {})
        .await
        .unwrap();
    let entry = &run.items[0];
    let sidecar = entry.sidecar_path.clone().expect("sidecar path recorded");
    assert!(sidecar.exists());
    let xml = std::fs::read_to_string(&sidecar).unwrap();
    assert!(xml.contains("<dc:subject>"));
    assert!(xml.contains("<exif:DateTimeOriginal>2026-06-25T09:08:27"));

    engine.rollback(&plan.batch_id, |_| {}).await.unwrap();
    assert!(!sidecar.exists());
    assert!(walk_files(&config.paths.archive_root).is_empty());
}

fn walk_files(root: &Path) -> Vec<PathBuf> {
    if !root.exists() {
        return Vec::new();
    }
    walkdir::WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| {
            e.depth() == 0
                || e.file_name().to_str() != Some(media_sorterr_core::config::ARCHIVE_METADATA_DIR)
        })
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| e.path().to_path_buf())
        .collect()
}
