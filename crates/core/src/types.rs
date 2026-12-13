use std::collections::BTreeSet;
use std::path::PathBuf;

use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};

pub const PLAN_SCHEMA_VERSION: u32 = 1;
pub const LEDGER_SCHEMA_VERSION: u32 = 1;

// ---------------------------------------------------------------------------
// Media metadata
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    #[default]
    Photo,
    Video,
    Other,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaKind::Photo => "photo",
            MediaKind::Video => "video",
            MediaKind::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GeoPoint {
    pub lat: f64,
    pub lon: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub altitude_m: Option<f64>,
}

impl GeoPoint {
    pub fn is_valid(&self) -> bool {
        self.lat.is_finite()
            && self.lon.is_finite()
            && (-90.0..=90.0).contains(&self.lat)
            && (-180.0..=180.0).contains(&self.lon)
    }

    /// Great-circle distance in kilometres.
    pub fn distance_km(&self, other: &GeoPoint) -> f64 {
        let (lat1, lat2) = (self.lat.to_radians(), other.lat.to_radians());
        let dlat = lat2 - lat1;
        let dlon = (other.lon - self.lon).to_radians();
        let a = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
        2.0 * 6371.0088 * a.sqrt().asin()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Place {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neighbourhood: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub road: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country_code: Option<String>,
    /// OSM category/type, e.g. leisure/park, tourism/museum, amenity/restaurant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature_type: Option<String>,
    /// Named feature when OSM returned one (park, museum, restaurant, etc.).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MediaMetadata {
    pub kind: MediaKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<u16>,
    /// Local camera-clock capture time (as recorded in EXIF/QuickTime), or a
    /// lower-confidence fallback sourced per `InferredFields`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_time: Option<NaiveDateTime>,
    /// True when `capture_time` came from a UTC container field (QuickTime).
    #[serde(default)]
    pub capture_time_is_utc: bool,
    /// Minutes east of UTC if the file records an offset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_offset_minutes: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gps: Option<GeoPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub make: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub software: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iso: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub f_number: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure_time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focal_length_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
}

// ---------------------------------------------------------------------------
// Inference provenance
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ValueSource {
    #[default]
    Unknown,
    Exif,
    QuickTime,
    Filename,
    FilenameDate,
    FileMtime,
    ClusterNeighbor,
    ReverseGeocode,
    VisualInference,
    ArchiveLabel,
    User,
    Default,
}

impl ValueSource {
    pub fn is_observed(self) -> bool {
        matches!(
            self,
            ValueSource::Exif | ValueSource::QuickTime | ValueSource::Filename
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InferredValue<T> {
    pub value: Option<T>,
    pub source: ValueSource,
    pub confidence: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl<T> Default for InferredValue<T> {
    fn default() -> Self {
        Self {
            value: None,
            source: ValueSource::Unknown,
            confidence: 0.0,
            note: None,
        }
    }
}

impl<T> InferredValue<T> {
    pub fn observed(value: T, source: ValueSource, confidence: f32) -> Self {
        Self {
            value: Some(value),
            source,
            confidence,
            note: None,
        }
    }

    pub fn missing(note: Option<String>) -> Self {
        Self {
            value: None,
            source: ValueSource::Unknown,
            confidence: 0.0,
            note,
        }
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct InferredFields {
    pub capture_time: InferredValue<NaiveDateTime>,
    pub gps: InferredValue<GeoPoint>,
    pub city: InferredValue<String>,
    pub country: InferredValue<String>,
    pub make: InferredValue<String>,
    pub model: InferredValue<String>,
    pub activity: InferredValue<String>,
    #[serde(default)]
    pub utc_offset_minutes: InferredValue<i32>,
    /// Overall item confidence in inferred metadata.
    pub confidence: f32,
    pub low_confidence: bool,
}

// ---------------------------------------------------------------------------
// Decisions and duplicates
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    #[default]
    Pending,
    Approved,
    Denied,
}

impl Decision {
    pub fn is_approved(self) -> bool {
        matches!(self, Decision::Approved)
    }

    pub fn is_pending(self) -> bool {
        matches!(self, Decision::Pending)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TransferMode {
    Move,
    #[default]
    Copy,
}

impl TransferMode {
    pub fn as_str(self) -> &'static str {
        match self {
            TransferMode::Move => "move",
            TransferMode::Copy => "copy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DuplicateScope {
    #[default]
    PendingBatch,
    Archive,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DuplicateStatus {
    #[default]
    None,
    ExactHash {
        of_path: PathBuf,
        scope: DuplicateScope,
    },
    Perceptual {
        of_path: PathBuf,
        distance: u32,
        scope: DuplicateScope,
    },
    AlreadyArchived {
        path: PathBuf,
    },
}

impl DuplicateStatus {
    pub fn is_duplicate(&self) -> bool {
        !matches!(self, DuplicateStatus::None)
    }

    pub fn label(&self) -> &'static str {
        match self {
            DuplicateStatus::None => "unique",
            DuplicateStatus::ExactHash { .. } => "exact duplicate",
            DuplicateStatus::Perceptual { .. } => "similar",
            DuplicateStatus::AlreadyArchived { .. } => "already archived",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemFlag {
    InferredTime,
    InferredGps,
    InferredDevice,
    InferredTimezone,
    FilenameDateFallback,
    FilenameTimeFallback,
    FileMtimeFallback,
    LowConfidenceActivity,
    LowConfidenceCluster,
    ProbeFailed,
    MissingTimestamp,
    DuplicateInPlan,
    AlreadyArchived,
    PerceptualDuplicate,
    ArchiveDuplicate,
}

// ---------------------------------------------------------------------------
// Plan
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PlanKind {
    #[default]
    Landing,
    ArchiveDedup,
}

impl PlanKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PlanKind::Landing => "landing",
            PlanKind::ArchiveDedup => "archive_dedup",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatus {
    #[default]
    Draft,
    Approved,
    Executing,
    Completed,
    PartiallyCompleted,
    Failed,
    RolledBack,
}

impl PlanStatus {
    pub fn can_execute(self) -> bool {
        matches!(self, PlanStatus::Approved)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct VisualLabel {
    pub label: String,
    pub score: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct VisualSummary {
    pub labels: Vec<VisualLabel>,
    pub confidence: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Cluster {
    pub id: String,
    pub label: InferredValue<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<NaiveDateTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<NaiveDateTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub centroid: Option<GeoPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    pub photo_count: usize,
    pub video_count: usize,
    pub confidence: f32,
    pub low_confidence: bool,
    pub decision: Decision,
    /// Cluster-level transfer override; `None` inherits the plan default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer_mode: Option<TransferMode>,
    pub item_ids: Vec<String>,
    pub warnings: Vec<String>,
    /// Why this group starts where it does (time gap, GPS jump, or scene change).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grouping_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual_summary: Option<VisualSummary>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ItemOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_time: Option<NaiveDateTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gps: Option<GeoPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_offset_minutes: Option<i32>,
    /// Relative to the archive root; validated and sanitized on save.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer_mode: Option<TransferMode>,
}

impl ItemOverrides {
    pub fn is_empty(&self) -> bool {
        self == &ItemOverrides::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PlanItem {
    pub id: String,
    pub source_path: PathBuf,
    pub relative_source: PathBuf,
    pub size_bytes: u64,
    pub modified_at: DateTime<Utc>,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perceptual_hash: Option<String>,
    pub metadata: MediaMetadata,
    pub inferred: InferredFields,
    pub target_dir: String,
    pub target_name: String,
    pub target_path: PathBuf,
    pub cluster_id: String,
    pub decision: Decision,
    pub transfer_mode: TransferMode,
    pub overrides: ItemOverrides,
    pub duplicate: DuplicateStatus,
    pub flags: BTreeSet<ItemFlag>,
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_at: Option<DateTime<Utc>>,
}

impl PlanItem {
    pub fn is_executable(&self) -> bool {
        self.decision.is_approved()
    }

    pub fn has_flag(&self, flag: ItemFlag) -> bool {
        self.flags.contains(&flag)
    }

    /// Effective capture time: user override, then inferred, then raw metadata.
    pub fn effective_capture_time(&self) -> Option<NaiveDateTime> {
        self.overrides
            .capture_time
            .or(self.inferred.capture_time.value)
            .or(self.metadata.capture_time)
    }

    pub fn effective_gps(&self) -> Option<GeoPoint> {
        self.overrides
            .gps
            .or(self.inferred.gps.value)
            .or(self.metadata.gps)
    }

    pub fn effective_activity(&self) -> Option<&str> {
        self.overrides
            .activity
            .as_deref()
            .or(self.inferred.activity.value.as_deref())
    }

    pub fn effective_transfer_mode(&self, cluster: Option<&Cluster>) -> TransferMode {
        self.overrides
            .transfer_mode
            .or_else(|| cluster.and_then(|c| c.transfer_mode))
            .unwrap_or(self.transfer_mode)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PlanSummary {
    pub items: usize,
    pub approved: usize,
    pub denied: usize,
    pub pending: usize,
    pub clusters: usize,
    pub low_confidence_clusters: usize,
    pub duplicates: usize,
    pub already_archived: usize,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisPlan {
    pub schema_version: u32,
    #[serde(default)]
    pub kind: PlanKind,
    pub batch_id: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub status: PlanStatus,
    pub landing_zone: PathBuf,
    pub archive_root: PathBuf,
    pub folder_template: String,
    pub filename_template: String,
    pub default_transfer_mode: TransferMode,
    pub clusters: Vec<Cluster>,
    pub items: Vec<PlanItem>,
    pub summary: PlanSummary,
    pub warnings: Vec<String>,
}

impl AnalysisPlan {
    pub fn cluster(&self, id: &str) -> Option<&Cluster> {
        self.clusters.iter().find(|c| c.id == id)
    }

    pub fn list_item(&self) -> PlanListItem {
        PlanListItem {
            batch_id: self.batch_id.clone(),
            kind: self.kind,
            created_at: self.created_at,
            updated_at: self.updated_at,
            status: self.status,
            landing_zone: self.landing_zone.clone(),
            archive_root: self.archive_root.clone(),
            summary: self.summary.clone(),
            warnings: self.warnings.len(),
        }
    }

    pub fn cluster_mut(&mut self, id: &str) -> Option<&mut Cluster> {
        self.clusters.iter_mut().find(|c| c.id == id)
    }

    pub fn item(&self, id: &str) -> Option<&PlanItem> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn item_mut(&mut self, id: &str) -> Option<&mut PlanItem> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    pub fn executable_items(&self) -> impl Iterator<Item = &PlanItem> {
        self.items.iter().filter(|i| i.is_executable())
    }

    pub fn recompute_summary(&mut self) {
        let mut summary = PlanSummary {
            items: self.items.len(),
            clusters: self.clusters.len(),
            ..Default::default()
        };
        for item in &self.items {
            match item.decision {
                Decision::Approved => summary.approved += 1,
                Decision::Denied => summary.denied += 1,
                Decision::Pending => summary.pending += 1,
            }
            summary.total_bytes += item.size_bytes;
            match &item.duplicate {
                DuplicateStatus::None => {}
                DuplicateStatus::AlreadyArchived { .. } => summary.already_archived += 1,
                _ => summary.duplicates += 1,
            }
        }
        summary.low_confidence_clusters = self.clusters.iter().filter(|c| c.low_confidence).count();
        self.summary = summary;
        self.updated_at = Utc::now();
    }

    pub fn requires_review(&self) -> bool {
        self.summary.pending > 0 || self.summary.low_confidence_clusters > 0
    }
}

// ---------------------------------------------------------------------------
// Ledger / rollback
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LedgerStatus {
    #[default]
    Executing,
    Completed,
    PartiallyCompleted,
    Failed,
    RolledBack,
    PartiallyRolledBack,
}

impl LedgerStatus {
    pub fn is_terminal(self) -> bool {
        !matches!(self, LedgerStatus::Executing)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LedgerItemStatus {
    #[default]
    Pending,
    Copied,
    Moved,
    Verified,
    SkippedDuplicate,
    SkippedMissing,
    Failed,
    RolledBack,
}

impl LedgerItemStatus {
    pub fn is_success(self) -> bool {
        matches!(
            self,
            LedgerItemStatus::Copied
                | LedgerItemStatus::Moved
                | LedgerItemStatus::Verified
                | LedgerItemStatus::SkippedDuplicate
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerItem {
    pub item_id: String,
    pub source_path: PathBuf,
    pub destination_path: PathBuf,
    pub transfer_mode: TransferMode,
    pub size_bytes: u64,
    pub source_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination_sha256: Option<String>,
    /// XMP sidecar created by opt-in write-back (removed/restored on rollback).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidecar_path: Option<PathBuf>,
    pub status: LedgerItemStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct RollbackEntry {
    pub item_id: String,
    pub destination_path: PathBuf,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RollbackRecord {
    pub requested_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub entries: Vec<RollbackEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ledger {
    pub schema_version: u32,
    pub batch_id: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub mode: TransferMode,
    pub status: LedgerStatus,
    pub archive_root: PathBuf,
    pub items: Vec<LedgerItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollback: Option<RollbackRecord>,
}

impl Ledger {
    pub fn recompute_status(&mut self) {
        self.updated_at = Utc::now();
        if self
            .items
            .iter()
            .all(|i| i.status == LedgerItemStatus::Pending)
        {
            self.status = LedgerStatus::Executing;
            return;
        }
        let failed = self
            .items
            .iter()
            .filter(|i| i.status == LedgerItemStatus::Failed)
            .count();
        let successful = self.items.iter().filter(|i| i.status.is_success()).count();
        self.status = if failed == 0 && successful == self.items.len() {
            LedgerStatus::Completed
        } else if successful > 0 {
            LedgerStatus::PartiallyCompleted
        } else if failed > 0 {
            LedgerStatus::Failed
        } else {
            LedgerStatus::Executing
        };
    }
}

// ---------------------------------------------------------------------------
// Archive index
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveIndexEntry {
    pub sha256: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perceptual_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    pub archived_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveIndexFile {
    pub schema_version: u32,
    pub updated_at: DateTime<Utc>,
    pub entries: std::collections::BTreeMap<String, ArchiveIndexEntry>,
}

impl Default for ArchiveIndexFile {
    fn default() -> Self {
        Self {
            schema_version: 1,
            updated_at: Utc::now(),
            entries: Default::default(),
        }
    }
}

// ---------------------------------------------------------------------------
// List projections (cheap API/job views)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanListItem {
    pub batch_id: String,
    pub kind: PlanKind,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub status: PlanStatus,
    pub landing_zone: PathBuf,
    pub archive_root: PathBuf,
    pub summary: PlanSummary,
    pub warnings: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerListItem {
    pub batch_id: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub mode: TransferMode,
    pub status: LedgerStatus,
    pub archive_root: PathBuf,
    pub items: usize,
    pub failures: usize,
}

impl Ledger {
    pub fn list_item(&self) -> LedgerListItem {
        LedgerListItem {
            batch_id: self.batch_id.clone(),
            created_at: self.created_at,
            updated_at: self.updated_at,
            mode: self.mode,
            status: self.status,
            archive_root: self.archive_root.clone(),
            items: self.items.len(),
            failures: self
                .items
                .iter()
                .filter(|i| i.status == LedgerItemStatus::Failed)
                .count(),
        }
    }
}

// ---------------------------------------------------------------------------
// Progress
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisStage {
    #[default]
    Scanning,
    Settling,
    Probing,
    Hashing,
    VisualAnalysis,
    Clustering,
    Enriching,
    Planning,
    Done,
}

impl AnalysisStage {
    pub fn as_str(self) -> &'static str {
        match self {
            AnalysisStage::Scanning => "scanning",
            AnalysisStage::Settling => "settling",
            AnalysisStage::Probing => "probing",
            AnalysisStage::Hashing => "hashing",
            AnalysisStage::VisualAnalysis => "visual analysis",
            AnalysisStage::Clustering => "clustering",
            AnalysisStage::Enriching => "enriching",
            AnalysisStage::Planning => "planning",
            AnalysisStage::Done => "done",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AnalysisProgress {
    pub stage: AnalysisStage,
    pub done: usize,
    pub total: usize,
    pub message: String,
    /// Newest first, capped by the job manager.
    pub discovered: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExecutionProgress {
    pub done: usize,
    pub total: usize,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_source: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_destination: Option<PathBuf>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geo_distance_is_sane() {
        let a = GeoPoint {
            lat: 46.5197,
            lon: 6.6323,
            altitude_m: None,
        };
        let b = GeoPoint {
            lat: 46.2044,
            lon: 6.1432,
            altitude_m: None,
        };
        let d = a.distance_km(&b);
        assert!((d - 51.0).abs() < 5.0, "distance was {d}");
    }

    #[test]
    fn plan_summary_counts_decisions() {
        let mut plan = AnalysisPlan {
            schema_version: PLAN_SCHEMA_VERSION,
            kind: PlanKind::Landing,
            batch_id: "b".into(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
            status: PlanStatus::Draft,
            landing_zone: PathBuf::from("/l"),
            archive_root: PathBuf::from("/a"),
            folder_template: "{year}".into(),
            filename_template: "{original_name}".into(),
            default_transfer_mode: TransferMode::Copy,
            clusters: vec![Cluster {
                low_confidence: true,
                ..Default::default()
            }],
            items: vec![
                PlanItem {
                    decision: Decision::Approved,
                    size_bytes: 5,
                    duplicate: DuplicateStatus::AlreadyArchived {
                        path: PathBuf::from("/a/x"),
                    },
                    ..Default::default()
                },
                PlanItem {
                    decision: Decision::Pending,
                    size_bytes: 7,
                    ..Default::default()
                },
            ],
            summary: PlanSummary::default(),
            warnings: vec![],
        };
        plan.recompute_summary();
        assert_eq!(plan.summary.items, 2);
        assert_eq!(plan.summary.approved, 1);
        assert_eq!(plan.summary.pending, 1);
        assert_eq!(plan.summary.total_bytes, 12);
        assert_eq!(plan.summary.low_confidence_clusters, 1);
        assert_eq!(plan.summary.already_archived, 1);
        assert!(plan.requires_review());
    }
}
