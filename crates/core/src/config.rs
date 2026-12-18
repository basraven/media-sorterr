use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{bail, Context};
use figment::providers::{Env, Format, Serialized, Toml};
use figment::Figment;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::localization::Language;
use crate::pathfmt;

/// App-owned metadata directory inside `archive_root`. Hidden so archive scans,
/// label learning, and the file browser skip it; path templates are prevented
/// from writing into it.
pub const ARCHIVE_METADATA_DIR: &str = ".media-sorterr";

/// Fully-resolved application configuration. Missing TOML keys fall back to the
/// defaults implemented here; environment variables override the TOML file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub server: ServerConfig,
    pub paths: PathsConfig,
    pub scan: ScanConfig,
    pub clustering: ClusteringConfig,
    pub archive_learning: ArchiveLearningConfig,
    pub localization: LocalizationConfig,
    pub folders: FolderConfig,
    pub transfer: TransferConfig,
    pub dedupe: DedupeConfig,
    pub archive_dedup: ArchiveDedupConfig,
    pub inference: InferenceConfig,
    pub geocoding: GeocodingConfig,
    pub metadata: MetadataConfig,
    pub notifications: NotificationsConfig,
    pub auth: AuthConfig,
    pub logging: LoggingConfig,
}

impl Config {
    /// Load compiled defaults, then `<config>` (if any), then `MEDIA_SORTER_*`
    /// environment variables. `MEDIA_SORTER_CONFIG` selects the file when no
    /// explicit path is passed. A missing default `./media-sorterr.toml` is fine.
    pub fn load(explicit_path: Option<&Path>) -> anyhow::Result<Self> {
        let config = Self::load_raw(explicit_path)?;
        config.validate()?;
        Ok(config)
    }

    /// Load configuration for the web console. Unlike [`Config::load`], a
    /// missing landing zone is created first, so a fresh install can start
    /// `serve` and choose real folders in Settings without hitting a validation
    /// error before the UI is reachable.
    pub fn load_for_serve(explicit_path: Option<&Path>) -> anyhow::Result<Self> {
        let config = Self::load_raw(explicit_path)?;
        config.ensure_landing_zone()?;
        config.validate()?;
        Ok(config)
    }

    /// Load defaults, config file, environment, and the Web GUI settings
    /// override without running [`Config::validate`]. The CLI uses this to
    /// prompt interactively for missing folders instead of failing immediately.
    pub fn load_unvalidated(explicit_path: Option<&Path>) -> anyhow::Result<Self> {
        Self::load_raw(explicit_path)
    }

    /// Create `paths.landing_zone` when it is missing. `serve` calls this on
    /// startup and the settings API calls it before validating a new path.
    pub fn ensure_landing_zone(&self) -> anyhow::Result<()> {
        let landing = &self.paths.landing_zone;
        if landing.as_os_str().is_empty() || landing.exists() {
            return Ok(());
        }
        std::fs::create_dir_all(landing).with_context(|| {
            format!(
                "create landing zone {} (set paths.landing_zone to an existing folder, or create it)",
                landing.display()
            )
        })?;
        tracing::info!(path = %landing.display(), "created landing zone");
        Ok(())
    }

    /// Create `paths.archive_root` when it is missing and
    /// `paths.create_archive_root` is true. When automatic creation is disabled,
    /// the folder must already exist.
    pub fn ensure_archive_root(&self) -> anyhow::Result<()> {
        let archive = &self.paths.archive_root;
        if archive.as_os_str().is_empty() {
            return Ok(());
        }
        if archive.is_dir() {
            return Ok(());
        }
        if archive.exists() {
            bail!(
                "paths.archive_root exists but is not a directory: {}",
                archive.display()
            );
        }
        if !self.paths.create_archive_root {
            bail!(
                "paths.archive_root does not exist or is not a directory: {} (create it, or \
                 enable paths.create_archive_root)",
                archive.display()
            );
        }
        std::fs::create_dir_all(archive).with_context(|| {
            format!(
                "create archive root {} (set paths.archive_root to an existing folder, or create it)",
                archive.display()
            )
        })?;
        tracing::info!(path = %archive.display(), "created archive root");
        Ok(())
    }

    /// Ensure both configured storage roots exist (respecting
    /// `paths.create_archive_root`).
    pub fn ensure_paths(&self) -> anyhow::Result<()> {
        self.ensure_landing_zone()?;
        self.ensure_archive_root()
    }

    /// Disposable working area for plans and caches. `paths.work_dir` overrides
    /// the default per-archive folder under the OS temp directory. Losing this
    /// directory only costs a re-scan or re-fetch; it is never the source of
    /// truth for your media.
    pub fn work_dir(&self) -> PathBuf {
        self.paths
            .work_dir
            .clone()
            .unwrap_or_else(|| default_work_dir(&self.paths.archive_root))
    }

    /// Durable metadata owned by the archive: run records and UI settings.
    /// Hidden so archive scans, label learning, and the file browser skip it.
    pub fn archive_metadata_dir(&self) -> PathBuf {
        self.paths.archive_root.join(ARCHIVE_METADATA_DIR)
    }

    /// UI-saved settings file, stored with the archive.
    pub fn settings_path(&self) -> PathBuf {
        self.archive_metadata_dir().join("settings.toml")
    }

    fn load_raw(explicit_path: Option<&Path>) -> anyhow::Result<Self> {
        let path = explicit_path
            .map(Path::to_path_buf)
            .or_else(|| std::env::var_os("MEDIA_SORTER_CONFIG").map(PathBuf::from))
            .or_else(|| {
                let candidate = PathBuf::from("media-sorterr.toml");
                candidate.is_file().then_some(candidate)
            });

        let mut figment = Figment::from(Serialized::defaults(Config::default()));
        if let Some(path) = &path {
            if !path.is_file() {
                bail!("config file not found: {}", path.display());
            }
            figment = figment.merge(Toml::file(path));
        }
        figment = figment.merge(Env::prefixed("MEDIA_SORTER_").split("__"));

        let mut config: Config = figment.extract().with_context(|| match &path {
            Some(p) => format!("invalid configuration in {}", p.display()),
            None => "invalid configuration from environment".to_string(),
        })?;
        config.normalize();
        let settings_path = settings_override_path(&config);
        if !config.paths.archive_root.as_os_str().is_empty() && settings_path.is_file() {
            match EditableSettings::load(&settings_path) {
                Ok(settings) => {
                    config = settings.apply_to(&config);
                    config.normalize();
                    tracing::info!(path = %settings_path.display(), "applied Web GUI settings override");
                }
                Err(err) => {
                    tracing::warn!(
                        path = %settings_path.display(),
                        error = %err,
                        "ignoring unreadable Web GUI settings override"
                    );
                }
            }
        }
        Ok(config)
    }

    /// Trim, lowercase, and de-duplicate user-supplied lists. Called after
    /// loading and after live settings updates.
    pub fn normalize(&mut self) {
        self.scan.include_extensions = normalize_extensions(&self.scan.include_extensions);
        self.scan.exclude_extensions = normalize_extensions(&self.scan.exclude_extensions);
        self.auth.forward_auth.allowed_groups.sort();
        self.auth.forward_auth.allowed_groups.dedup();
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        if self.paths.landing_zone.as_os_str().is_empty() {
            bail!("paths.landing_zone must be set");
        }
        if self.paths.archive_root.as_os_str().is_empty() {
            bail!("paths.archive_root must be set");
        }
        if !self.paths.landing_zone.is_dir() {
            bail!(
                "paths.landing_zone does not exist or is not a directory: {}\n\
                 help: create it, set paths.landing_zone in media-sorterr.toml, \
                 or run `media-sorterr serve` to configure it in the web console",
                self.paths.landing_zone.display()
            );
        }
        if self.scan.extension_filter == ExtensionFilter::Include
            && self.scan.include_extensions.is_empty()
        {
            bail!("scan.include_extensions must not be empty when scan.extension_filter=include");
        }
        if self.clustering.gap_hours <= 0.0 || !self.clustering.gap_hours.is_finite() {
            bail!("clustering.gap_hours must be a positive finite number");
        }
        if self.clustering.event_gap_minutes <= 0.0
            || !self.clustering.event_gap_minutes.is_finite()
        {
            bail!("clustering.event_gap_minutes must be a positive finite number");
        }
        if self.clustering.event_gap_minutes > self.clustering.gap_hours * 60.0 {
            bail!("clustering.event_gap_minutes must not exceed clustering.gap_hours");
        }
        if !(0.0..=1.0).contains(&self.clustering.visual_split_threshold) {
            bail!("clustering.visual_split_threshold must be between 0 and 1");
        }
        if !(0.0..=1.0).contains(&self.clustering.visual_bridge_threshold) {
            bail!("clustering.visual_bridge_threshold must be between 0 and 1");
        }
        if self.clustering.visual_bridge_threshold > self.clustering.visual_split_threshold {
            bail!(
                "clustering.visual_bridge_threshold must not exceed \
                 clustering.visual_split_threshold"
            );
        }
        if !(0.0..=2.0).contains(&self.clustering.semantic_split_threshold) {
            bail!("clustering.semantic_split_threshold must be between 0 and 2");
        }
        if !(0.0..=2.0).contains(&self.clustering.semantic_bridge_threshold) {
            bail!("clustering.semantic_bridge_threshold must be between 0 and 2");
        }
        if self.clustering.semantic_bridge_threshold > self.clustering.semantic_split_threshold {
            bail!(
                "clustering.semantic_bridge_threshold must not exceed \
                 clustering.semantic_split_threshold"
            );
        }
        if self.clustering.visual_min_gap_seconds < 0 {
            bail!("clustering.visual_min_gap_seconds must be >= 0");
        }
        if self.inference.video_frames > 10 {
            bail!("inference.video_frames must be <= 10");
        }
        if self.inference.onnx_std.contains(&0.0) {
            bail!("inference.onnx_std must not contain zero");
        }
        if self.inference.onnx_top_k == 0 || self.inference.onnx_top_k > 20 {
            bail!("inference.onnx_top_k must be between 1 and 20");
        }
        if self.inference.onnx_resize_shortest > 4096 {
            bail!("inference.onnx_resize_shortest must be <= 4096");
        }
        if !(0.0..=1.0).contains(&self.inference.semantic_min_similarity) {
            bail!("inference.semantic_min_similarity must be between 0 and 1");
        }
        if self.inference.semantic_logit_scale <= 0.0
            || !self.inference.semantic_logit_scale.is_finite()
        {
            bail!("inference.semantic_logit_scale must be a positive finite number");
        }
        if self.inference.onnx_output_size == 0 || self.inference.onnx_output_size > 100_000 {
            bail!("inference.onnx_output_size must be between 1 and 100000");
        }
        if self.archive_learning.max_samples_per_folder > 20 {
            bail!("archive_learning.max_samples_per_folder must be <= 20");
        }
        if self.archive_learning.max_index_per_run > 10_000 {
            bail!("archive_learning.max_index_per_run must be <= 10000");
        }
        if !(0.0..=1.0).contains(&self.archive_learning.min_similarity) {
            bail!("archive_learning.min_similarity must be between 0 and 1");
        }
        if !(0.0..=1.0).contains(&self.archive_learning.min_embedding_similarity) {
            bail!("archive_learning.min_embedding_similarity must be between 0 and 1");
        }
        if !(0.0..=1.0).contains(&self.archive_learning.min_coverage) {
            bail!("archive_learning.min_coverage must be between 0 and 1");
        }
        if !(0.0..=1.0).contains(&self.clustering.low_confidence_threshold) {
            bail!("clustering.low_confidence_threshold must be between 0 and 1");
        }
        if !(0.0..=1.0).contains(&self.clustering.activity_confidence_threshold) {
            bail!("clustering.activity_confidence_threshold must be between 0 and 1");
        }
        if let Some(offset) = self.clustering.default_utc_offset_minutes {
            if !(-840..=840).contains(&offset) {
                bail!("clustering.default_utc_offset_minutes must be between -840 and 840");
            }
        }
        if self.dedupe.perceptual_threshold > 64 {
            bail!("dedupe.perceptual_threshold must be <= 64");
        }
        if self.archive_dedup.perceptual_threshold > 64 {
            bail!("archive_dedup.perceptual_threshold must be <= 64");
        }
        if self.folders.sanitize_max_segment_len < 8 {
            bail!("folders.sanitize_max_segment_len must be >= 8");
        }
        pathfmt::validate_template(&self.folders.folder_template)
            .context("folders.folder_template")?;
        pathfmt::validate_template(&self.folders.filename_template)
            .context("folders.filename_template")?;

        let landing = absolute_lexical(&self.paths.landing_zone)?;
        let archive = absolute_lexical(&self.paths.archive_root)?;
        let work = absolute_lexical(&self.work_dir())?;
        if archive == landing || archive.starts_with(&landing) || landing.starts_with(&archive) {
            bail!(
                "paths.archive_root must not overlap paths.landing_zone ({} vs {})",
                archive.display(),
                landing.display()
            );
        }
        if work.starts_with(&landing) {
            bail!(
                "paths.work_dir must not live inside the landing zone: {}",
                work.display()
            );
        }
        if work.starts_with(&archive) || archive.starts_with(&work) {
            bail!(
                "paths.work_dir must not overlap paths.archive_root ({} vs {})",
                work.display(),
                archive.display()
            );
        }

        if self.inference.backend == InferenceBackendKind::Remote
            && self.inference.remote_url.trim().is_empty()
        {
            bail!("inference.backend=remote requires inference.remote_url");
        }
        if self.geocoding.enabled && self.geocoding.endpoint.trim().is_empty() {
            bail!("geocoding.enabled=true requires geocoding.endpoint");
        }
        if self.notifications.ntfy.enabled && self.notifications.ntfy.topic.trim().is_empty() {
            bail!("notifications.ntfy.enabled=true requires notifications.ntfy.topic");
        }
        if self.archive_dedup.mode == DedupeMode::Off {
            bail!("archive_dedup.mode must be exact or perceptual (off is not supported for archive scans)");
        }
        if self.archive_dedup.max_perceptual_compare == 0 {
            bail!("archive_dedup.max_perceptual_compare must be > 0");
        }
        let quarantine = self.archive_dedup.quarantine_dir.trim();
        if quarantine.is_empty()
            || Path::new(quarantine).is_absolute()
            || quarantine.split(['/', '\\']).any(|p| p == ".." || p == ".")
            || quarantine.starts_with('/')
            || quarantine.starts_with('\\')
        {
            bail!("archive_dedup.quarantine_dir must be a safe relative path, got {quarantine:?}");
        }
        if self.metadata.write_back && !self.metadata.sidecar_xmp {
            tracing::warn!(
                "metadata.write_back=true but metadata.sidecar_xmp=false; EXIF rewriting is \
                 not implemented in this build, so no metadata will be written"
            );
        }
        if self.metadata.write_back && self.metadata.sidecar_xmp {
            tracing::info!(
                "metadata write-back enabled: approved executions will write XMP sidecars \
                 for fields {:?}",
                self.metadata.write_back_fields
            );
        }

        self.auth.validate(&self.server.bind)?;
        Ok(())
    }

    /// True if the requested extension is one we are configured to ingest.
    pub fn accepts_extension(&self, ext: &str) -> bool {
        let listed = |list: &[String]| list.iter().any(|e| e.eq_ignore_ascii_case(ext));
        match self.scan.extension_filter {
            ExtensionFilter::Include => listed(&self.scan.include_extensions),
            ExtensionFilter::Exclude => {
                crate::scanner::media_kind_for_extension(ext) != crate::types::MediaKind::Other
                    && !listed(&self.scan.exclude_extensions)
            }
        }
    }

    /// Read-only snapshot safe to expose through the API (no secret values).
    pub fn redacted(&self) -> serde_json::Value {
        let mut value = serde_json::to_value(self).unwrap_or(serde_json::Value::Null);
        if let Some(auth) = value.get_mut("auth") {
            auth["oidc"]["client_secret_env"] = serde_json::json!("<env>");
            auth["forward_auth"]["shared_secret_env"] = serde_json::json!("<env>");
        }
        if let Some(ntfy) = value
            .get_mut("notifications")
            .and_then(|n| n.get_mut("ntfy"))
        {
            ntfy["token_env"] = serde_json::json!("<env>");
        }
        value
    }
}

/// Editable subset persisted by the Web GUI at
/// `<archive>/.media-sorterr/settings.toml`. Both storage roots
/// (`paths.landing_zone` and `paths.archive_root`) are editable; it deliberately
/// excludes server bind, work_dir, auth, and logging, which are
/// startup/security-managed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EditableSettings {
    pub paths: EditablePaths,
    pub scan: ScanConfig,
    pub clustering: ClusteringConfig,
    pub archive_learning: ArchiveLearningConfig,
    pub localization: LocalizationConfig,
    pub folders: FolderConfig,
    pub transfer: TransferConfig,
    pub dedupe: DedupeConfig,
    pub archive_dedup: ArchiveDedupConfig,
    pub inference: InferenceConfig,
    pub geocoding: GeocodingConfig,
    pub metadata: MetadataConfig,
    pub notifications: NotificationsConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EditablePaths {
    pub landing_zone: PathBuf,
    pub archive_root: PathBuf,
    pub create_archive_root: bool,
}

impl Default for EditablePaths {
    fn default() -> Self {
        let paths = PathsConfig::default();
        Self {
            landing_zone: paths.landing_zone,
            archive_root: paths.archive_root,
            create_archive_root: paths.create_archive_root,
        }
    }
}

impl Default for EditableSettings {
    fn default() -> Self {
        Self::from_config(&Config::default())
    }
}

impl EditableSettings {
    pub fn from_config(config: &Config) -> Self {
        Self {
            paths: EditablePaths {
                landing_zone: config.paths.landing_zone.clone(),
                archive_root: config.paths.archive_root.clone(),
                create_archive_root: config.paths.create_archive_root,
            },
            scan: config.scan.clone(),
            clustering: config.clustering.clone(),
            archive_learning: config.archive_learning.clone(),
            localization: config.localization.clone(),
            folders: config.folders.clone(),
            transfer: config.transfer.clone(),
            dedupe: config.dedupe.clone(),
            archive_dedup: config.archive_dedup.clone(),
            inference: config.inference.clone(),
            geocoding: config.geocoding.clone(),
            metadata: config.metadata.clone(),
            notifications: config.notifications.clone(),
        }
    }

    /// Apply editable sections onto a base config while preserving startup-only
    /// settings such as work_dir, bind address, auth, and logging.
    pub fn apply_to(&self, base: &Config) -> Config {
        let mut config = base.clone();
        config.paths.landing_zone = self.paths.landing_zone.clone();
        config.paths.archive_root = self.paths.archive_root.clone();
        config.paths.create_archive_root = self.paths.create_archive_root;
        config.scan = self.scan.clone();
        config.clustering = self.clustering.clone();
        config.archive_learning = self.archive_learning.clone();
        config.localization = self.localization.clone();
        config.folders = self.folders.clone();
        config.transfer = self.transfer.clone();
        config.dedupe = self.dedupe.clone();
        config.archive_dedup = self.archive_dedup.clone();
        config.inference = self.inference.clone();
        config.geocoding = self.geocoding.clone();
        config.metadata = self.metadata.clone();
        config.notifications = self.notifications.clone();
        config
    }

    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("read settings {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("parse settings {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let text = toml::to_string_pretty(self).context("serialize settings")?;
        crate::store::atomic_write(path, text.as_bytes())
            .with_context(|| format!("save settings {}", path.display()))
    }
}

fn settings_override_path(config: &Config) -> PathBuf {
    config.settings_path()
}

fn default_work_dir(archive_root: &Path) -> PathBuf {
    let absolute = std::path::absolute(archive_root).unwrap_or_else(|_| archive_root.to_path_buf());
    let mut hasher = Sha256::new();
    hasher.update(absolute.as_os_str().as_encoded_bytes());
    let digest = hex::encode(hasher.finalize());
    std::env::temp_dir()
        .join("media-sorterr")
        .join(&digest[..12])
}

fn normalize_extensions(list: &[String]) -> Vec<String> {
    list.iter()
        .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn absolute_lexical(path: &Path) -> anyhow::Result<PathBuf> {
    std::path::absolute(path).with_context(|| format!("resolve {}", path.display()))
}

// ---------------------------------------------------------------------------
// Sections
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub bind: String,
    pub public_url: Option<String>,
    pub max_body_bytes: usize,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:8787".to_string(),
            public_url: None,
            max_body_bytes: 2 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PathsConfig {
    pub landing_zone: PathBuf,
    pub archive_root: PathBuf,
    /// Disposable scratch directory for plans and caches. Defaults to a
    /// per-archive folder under the OS temp directory. The old `state_dir` key
    /// is ignored; durable data lives with the archive.
    pub work_dir: Option<PathBuf>,
    pub create_archive_root: bool,
}

impl Default for PathsConfig {
    fn default() -> Self {
        Self {
            landing_zone: PathBuf::from("./landing"),
            archive_root: PathBuf::from("./archive"),
            work_dir: None,
            create_archive_root: true,
        }
    }
}

/// How the extension lists are interpreted during a landing-zone scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionFilter {
    /// Import only the listed extensions (default).
    #[default]
    Include,
    /// Import every recognized media type except the listed extensions.
    Exclude,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanConfig {
    pub recursive: bool,
    pub follow_symlinks: bool,
    pub ignore_hidden: bool,
    pub settle_window_secs: u64,
    pub settle_max_wait_secs: u64,
    pub max_probe_concurrency: usize,
    pub extension_filter: ExtensionFilter,
    pub include_extensions: Vec<String>,
    pub exclude_extensions: Vec<String>,
}

impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            recursive: true,
            follow_symlinks: false,
            ignore_hidden: true,
            settle_window_secs: 10,
            settle_max_wait_secs: 30,
            max_probe_concurrency: 4,
            extension_filter: ExtensionFilter::Include,
            exclude_extensions: Vec::new(),
            include_extensions: [
                "jpg", "jpeg", "png", "tif", "tiff", "heic", "heif", "webp", "avif", "mp4", "mov",
                "m4v", "3gp", "mkv", "webm",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ClusteringConfig {
    pub gap_hours: f64,
    pub spatial_split_km: f64,
    /// Within the `gap_hours` session cap, start a new event after this many
    /// minutes unless the scene signature is almost unchanged.
    pub event_gap_minutes: f64,
    /// Use visual scene signatures to split/keep events inside a time window.
    pub visual_grouping: bool,
    /// Signature distance (0..1) above which a new scene starts.
    pub visual_split_threshold: f32,
    /// Do not split on visual changes inside this many seconds (burst safety).
    pub visual_min_gap_seconds: i64,
    /// Signature distance below which a longer time gap may stay in one event.
    /// Set 0 to disable bridging.
    pub visual_bridge_threshold: f32,
    /// Cosine distance for semantic embeddings (0..2). Used when both members
    /// have an embedding from an ONNX/remote model.
    pub semantic_split_threshold: f32,
    pub semantic_bridge_threshold: f32,
    pub extrapolate_time: bool,
    pub extrapolate_gps: bool,
    pub extrapolate_device: bool,
    pub neighbor_max_gap_minutes: i64,
    pub low_confidence_threshold: f32,
    pub activity_confidence_threshold: f32,
    pub min_cluster_size_for_confidence: usize,
    /// Optional local offset (minutes east of UTC) used when neither EXIF nor a
    /// cluster neighbor provides one. Applies to naive photo times and converts
    /// UTC QuickTime times to local.
    pub default_utc_offset_minutes: Option<i32>,
}

impl Default for ClusteringConfig {
    fn default() -> Self {
        Self {
            gap_hours: 6.0,
            spatial_split_km: 100.0,
            event_gap_minutes: 30.0,
            visual_grouping: true,
            visual_split_threshold: 0.05,
            visual_min_gap_seconds: 300,
            visual_bridge_threshold: 0.025,
            semantic_split_threshold: 0.25,
            semantic_bridge_threshold: 0.10,
            extrapolate_time: true,
            extrapolate_gps: true,
            extrapolate_device: true,
            neighbor_max_gap_minutes: 240,
            low_confidence_threshold: 0.62,
            activity_confidence_threshold: 0.55,
            min_cluster_size_for_confidence: 3,
            default_utc_offset_minutes: None,
        }
    }
}

/// Learn event labels from folder names already present in the archive. This
/// uses the same scene signature as grouping, so it requires visual analysis to
/// be enabled. It is deliberately bounded: only a few representative files per
/// folder are indexed per run.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchiveLearningConfig {
    pub enabled: bool,
    pub max_samples_per_folder: usize,
    pub max_index_per_run: usize,
    /// Minimum scene similarity (0..1) for an archive sample to vote.
    pub min_similarity: f32,
    /// Minimum cosine similarity for semantic embedding samples. Semantic
    /// embeddings are preferred over scene signatures when both sides have one.
    pub min_embedding_similarity: f32,
    /// Allow scene-signature matching when semantic embeddings are unavailable.
    /// Off by default because coarse signatures can confuse similar-looking scenes.
    pub allow_scene_signature_fallback: bool,
    pub min_votes: usize,
    /// Fraction of a group that must match before a label is suggested.
    pub min_coverage: f32,
    /// Allow archive labels to replace a geocoded activity label. Off by default
    /// so a strong OSM category (restaurant, museum) is not overridden.
    pub override_geocoded: bool,
}

impl Default for ArchiveLearningConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_samples_per_folder: 3,
            max_index_per_run: 300,
            min_similarity: 0.92,
            min_embedding_similarity: 0.70,
            allow_scene_signature_fallback: false,
            min_votes: 2,
            min_coverage: 0.5,
            override_geocoded: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalizationConfig {
    /// Language used for generated activity/time labels. User and archive
    /// folder labels are kept verbatim.
    pub language: Language,
}

impl Default for LocalizationConfig {
    fn default() -> Self {
        Self {
            language: Language::En,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderConfig {
    pub folder_template: String,
    pub filename_template: String,
    pub sanitize_max_segment_len: usize,
    pub on_collision: CollisionPolicy,
    pub collision_suffix: String,
    /// When the archive folder is changed to an existing library, scan its
    /// directory names and update the templates to match its layout.
    pub auto_detect_from_archive: bool,
}

impl Default for FolderConfig {
    fn default() -> Self {
        Self {
            folder_template: "{year}/{month}-{activity}".into(),
            filename_template: "{original_name}".into(),
            sanitize_max_segment_len: 120,
            on_collision: CollisionPolicy::Rename,
            collision_suffix: "-{n}".into(),
            auto_detect_from_archive: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CollisionPolicy {
    #[default]
    Rename,
    Skip,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TransferConfig {
    pub default_mode: crate::types::TransferMode,
    pub verify_source_unchanged: bool,
    pub preserve_mtime: bool,
    pub require_all_items_decided: bool,
}

impl Default for TransferConfig {
    fn default() -> Self {
        Self {
            default_mode: crate::types::TransferMode::Copy,
            verify_source_unchanged: true,
            preserve_mtime: true,
            require_all_items_decided: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DedupeConfig {
    pub mode: DedupeMode,
    pub perceptual_threshold: u32,
    pub check_archive: bool,
    pub reimport_already_archived: bool,
    pub index_archive_on_first_run: bool,
}

impl Default for DedupeConfig {
    fn default() -> Self {
        Self {
            mode: DedupeMode::Exact,
            perceptual_threshold: 8,
            check_archive: true,
            reimport_already_archived: false,
            index_archive_on_first_run: true,
        }
    }
}

/// Archive-side advanced dedup. Analysis is always read-only; execution moves
/// approved duplicates into a reversible quarantine inside the archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchiveDedupConfig {
    pub mode: DedupeMode,
    pub keeper: KeeperPolicy,
    pub perceptual_threshold: u32,
    /// Safety bound for the O(n^2) perceptual comparison stage.
    pub max_perceptual_compare: u64,
    /// Relative to archive_root. Must be a safe relative path.
    pub quarantine_dir: String,
    pub ignore_hidden: bool,
}

impl Default for ArchiveDedupConfig {
    fn default() -> Self {
        Self {
            mode: DedupeMode::Perceptual,
            keeper: KeeperPolicy::Oldest,
            perceptual_threshold: 8,
            max_perceptual_compare: 10_000_000,
            quarantine_dir: ".media-sorterr/quarantine".into(),
            ignore_hidden: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum KeeperPolicy {
    /// Keep the file with the oldest modification time (first archived).
    #[default]
    Oldest,
    /// Keep the newest.
    Newest,
    /// Keep the largest file (rough quality proxy when resolutions are unknown).
    Largest,
    /// Keep the shortest relative path (often the canonical copy).
    ShortestPath,
}

impl KeeperPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            KeeperPolicy::Oldest => "oldest",
            KeeperPolicy::Newest => "newest",
            KeeperPolicy::Largest => "largest",
            KeeperPolicy::ShortestPath => "shortest_path",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DedupeMode {
    Off,
    #[default]
    Exact,
    Perceptual,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct InferenceConfig {
    pub backend: InferenceBackendKind,
    pub device: InferenceDevice,
    pub visual_analysis: bool,
    /// Frames sampled from each video with ffmpeg. 0 disables video content
    /// analysis and keeps the pure metadata path.
    pub video_frames: usize,
    pub max_image_pixels: u64,
    pub onnx_model_path: String,
    pub onnx_labels_path: String,
    /// Optional zero-shot prompt embedding file (prompt + L2-normalized vector).
    pub semantic_prompts_path: String,
    pub onnx_mean: [f32; 3],
    pub onnx_std: [f32; 3],
    /// Shortest-edge resize before center crop. 0 uses the model input size.
    pub onnx_resize_shortest: u32,
    pub onnx_top_k: usize,
    /// Minimum cosine similarity for a zero-shot prompt to become a label.
    pub semantic_min_similarity: f32,
    /// CLIP-style logit scale for prompt ranking (100 for ViT-B/32).
    pub semantic_logit_scale: f32,
    /// Fallback output size for models with dynamic output shapes (CLIP = 512).
    pub onnx_output_size: usize,
    pub remote_url: String,
    pub remote_api_key_env: String,
    pub remote_timeout_secs: u64,
}

#[allow(clippy::excessive_precision)]
impl Default for InferenceConfig {
    fn default() -> Self {
        Self {
            backend: InferenceBackendKind::Local,
            device: InferenceDevice::Auto,
            visual_analysis: true,
            video_frames: 0,
            max_image_pixels: 80_000_000,
            onnx_model_path: String::new(),
            onnx_labels_path: String::new(),
            semantic_prompts_path: String::new(),
            onnx_mean: [0.481_454_66, 0.457_827_5, 0.408_210_73],
            onnx_std: [0.268_629_54, 0.261_302_58, 0.275_777_11],
            onnx_resize_shortest: 224,
            onnx_top_k: 5,
            semantic_min_similarity: 0.22,
            semantic_logit_scale: 100.0,
            onnx_output_size: 512,
            remote_url: String::new(),
            remote_api_key_env: "MEDIA_SORTER_WORKER_TOKEN".into(),
            remote_timeout_secs: 60,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InferenceBackendKind {
    #[default]
    Local,
    Onnx,
    Remote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InferenceDevice {
    #[default]
    Auto,
    Cpu,
    Gpu,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeocodingConfig {
    pub enabled: bool,
    pub provider: String,
    pub endpoint: String,
    pub user_agent: String,
    pub cache_ttl_days: u64,
    pub min_interval_ms: u64,
}

impl Default for GeocodingConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: "nominatim".into(),
            endpoint: "https://nominatim.openstreetmap.org/reverse".into(),
            user_agent: "media-sorterr/0.1 (self-hosted media organizer)".into(),
            cache_ttl_days: 365,
            min_interval_ms: 1100,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MetadataConfig {
    pub write_back: bool,
    pub write_back_fields: Vec<String>,
    pub sidecar_xmp: bool,
}

impl Default for MetadataConfig {
    fn default() -> Self {
        Self {
            write_back: false,
            write_back_fields: vec!["gps".into(), "capture_time".into()],
            sidecar_xmp: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct NotificationsConfig {
    pub ntfy: NtfyConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NtfyConfig {
    pub enabled: bool,
    pub server: String,
    pub topic: String,
    pub priority: String,
    pub token_env: String,
    pub notify_on_job_complete: bool,
    pub notify_on_approval_required: bool,
    pub notify_on_failure: bool,
}

impl Default for NtfyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            server: "https://ntfy.sh".into(),
            topic: String::new(),
            priority: "default".into(),
            token_env: "NTFY_TOKEN".into(),
            notify_on_job_complete: true,
            notify_on_approval_required: true,
            notify_on_failure: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AuthConfig {
    pub mode: AuthMode,
    pub dev_bypass_confirm: bool,
    pub forward_auth: ForwardAuthConfig,
    pub oidc: OidcConfig,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            mode: AuthMode::Dev,
            dev_bypass_confirm: false,
            forward_auth: ForwardAuthConfig::default(),
            oidc: OidcConfig::default(),
        }
    }
}

impl AuthConfig {
    fn validate(&self, bind: &str) -> anyhow::Result<()> {
        match self.mode {
            AuthMode::Dev => {
                if !is_loopback_bind(bind) && !self.dev_bypass_confirm {
                    bail!(
                        "auth.mode=dev on non-loopback bind {bind:?} is refused; set \
                         auth.dev_bypass_confirm=true only if you understand the exposure, \
                         or use auth.mode=forward_auth"
                    );
                }
            }
            AuthMode::ForwardAuth => {
                if self.forward_auth.user_header.trim().is_empty() {
                    bail!("auth.forward_auth.user_header must be set");
                }
                if !self.forward_auth.shared_secret_header.trim().is_empty() {
                    let env_name = self.forward_auth.shared_secret_env.trim();
                    if env_name.is_empty() {
                        bail!("auth.forward_auth.shared_secret_env must be set");
                    }
                    if std::env::var(env_name).unwrap_or_default().is_empty() {
                        bail!(
                            "auth.mode=forward_auth requires environment variable {env_name} \
                             (reverse-proxy shared secret), or clear shared_secret_header to \
                             rely on trusted_proxies only"
                        );
                    }
                    if self.forward_auth.trusted_proxies.is_empty() {
                        tracing::warn!(
                            "forward-auth shared secret is configured but trusted_proxies is \
                             empty; every peer that can reach the bind address is trusted"
                        );
                    }
                } else if self.forward_auth.trusted_proxies.is_empty() {
                    bail!(
                        "auth.mode=forward_auth requires either trusted_proxies or a shared \
                         secret header/env; refusing an unauthenticated forward-auth setup"
                    );
                }
            }
            AuthMode::Oidc => {
                bail!(
                    "auth.mode=oidc is reserved for the native Authentik OIDC flow and is not \
                     implemented in this build; use auth.mode=forward_auth behind Authentik \
                     (see beads media-sorterr-4wt)"
                );
            }
        }
        Ok(())
    }
}

fn is_loopback_bind(bind: &str) -> bool {
    if let Ok(addr) = SocketAddr::from_str(bind) {
        return addr.ip().is_loopback();
    }
    let host = bind
        .rsplit_once(':')
        .map(|(host, _)| host)
        .unwrap_or(bind)
        .trim_matches(['[', ']']);
    host.eq_ignore_ascii_case("localhost") || host == "::1" || host.starts_with("127.")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    #[default]
    Dev,
    ForwardAuth,
    Oidc,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ForwardAuthConfig {
    pub user_header: String,
    pub groups_header: String,
    pub shared_secret_header: String,
    pub shared_secret_env: String,
    pub trusted_proxies: Vec<String>,
    pub allowed_groups: Vec<String>,
}

impl Default for ForwardAuthConfig {
    fn default() -> Self {
        Self {
            user_header: "X-Authentik-Username".into(),
            groups_header: "X-Authentik-Groups".into(),
            shared_secret_header: "X-Media-Sorterr-Auth".into(),
            shared_secret_env: "MEDIA_SORTER_FORWARD_AUTH_SECRET".into(),
            trusted_proxies: Vec::new(),
            allowed_groups: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct OidcConfig {
    pub issuer: String,
    pub client_id: String,
    pub client_secret_env: String,
    pub redirect_url: String,
    pub scopes: Vec<String>,
    pub allowed_groups: Vec<String>,
}

impl Default for OidcConfig {
    fn default() -> Self {
        Self {
            issuer: String::new(),
            client_id: String::new(),
            client_secret_env: "MEDIA_SORTER_OIDC_CLIENT_SECRET".into(),
            redirect_url: String::new(),
            scopes: vec!["openid".into(), "profile".into(), "email".into()],
            allowed_groups: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LoggingConfig {
    pub level: String,
    pub json: bool,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: "info".into(),
            json: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_detection_is_conservative() {
        assert!(is_loopback_bind("127.0.0.1:8787"));
        assert!(is_loopback_bind("[::1]:8787"));
        assert!(is_loopback_bind("localhost:8787"));
        assert!(!is_loopback_bind("0.0.0.0:8787"));
        assert!(!is_loopback_bind("192.168.1.10:8787"));
    }

    #[test]
    fn dev_auth_refuses_public_bind_without_confirmation() {
        let auth = AuthConfig {
            mode: AuthMode::Dev,
            dev_bypass_confirm: false,
            ..Default::default()
        };
        assert!(auth.validate("0.0.0.0:8787").is_err());
        let confirmed = AuthConfig {
            dev_bypass_confirm: true,
            ..auth
        };
        assert!(confirmed.validate("0.0.0.0:8787").is_ok());
    }

    #[test]
    fn editable_settings_roundtrip_and_apply() {
        let mut config = Config::default();
        config.paths.landing_zone = PathBuf::from("/tmp/landing-settings-test");
        config.paths.archive_root = PathBuf::from("/tmp/archive-settings-test");
        config.scan.settle_window_secs = 42;
        config.folders.folder_template = "{year}/{activity}".into();
        config.folders.auto_detect_from_archive = false;
        config.transfer.default_mode = crate::types::TransferMode::Move;
        config.notifications.ntfy.enabled = true;
        config.notifications.ntfy.topic = "media".into();
        let settings = EditableSettings::from_config(&config);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.override.toml");
        settings.save(&path).unwrap();
        let loaded = EditableSettings::load(&path).unwrap();
        let applied = loaded.apply_to(&Config::default());
        assert_eq!(applied.scan.settle_window_secs, 42);
        assert_eq!(applied.folders.folder_template, "{year}/{activity}");
        assert!(!applied.folders.auto_detect_from_archive);
        assert_eq!(
            applied.transfer.default_mode,
            crate::types::TransferMode::Move
        );
        assert!(applied.notifications.ntfy.enabled);
        assert_eq!(applied.notifications.ntfy.topic, "media");
        assert_eq!(
            applied.paths.landing_zone,
            PathBuf::from("/tmp/landing-settings-test")
        );
        assert_eq!(
            applied.paths.archive_root,
            PathBuf::from("/tmp/archive-settings-test")
        );
    }

    #[test]
    fn editable_archive_root_roundtrips_and_overrides_base() {
        let mut config = Config::default();
        config.paths.archive_root = PathBuf::from("/tmp/archive-root-editable");
        let settings = EditableSettings::from_config(&config);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        settings.save(&path).unwrap();
        let loaded = EditableSettings::load(&path).unwrap();
        let mut base = Config::default();
        base.paths.work_dir = Some(PathBuf::from("/tmp/work-startup-only"));
        let applied = loaded.apply_to(&base);
        assert_eq!(
            applied.paths.archive_root,
            PathBuf::from("/tmp/archive-root-editable")
        );
        assert_eq!(
            applied.paths.work_dir,
            Some(PathBuf::from("/tmp/work-startup-only"))
        );
    }

    #[test]
    fn load_unvalidated_skips_validation() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("media-sorterr.toml");
        let landing = dir.path().join("missing-landing");
        let archive = dir.path().join("missing-archive");
        std::fs::write(
            &config_path,
            format!(
                "[paths]\nlanding_zone = {:?}\narchive_root = {:?}\nwork_dir = {:?}\n",
                landing.display().to_string(),
                archive.display().to_string(),
                dir.path().join("work").display().to_string(),
            ),
        )
        .unwrap();

        assert!(Config::load(Some(&config_path)).is_err());
        let loaded = Config::load_unvalidated(Some(&config_path)).unwrap();
        assert_eq!(loaded.paths.landing_zone, landing);
        assert_eq!(loaded.paths.archive_root, archive);
        assert!(loaded.validate().is_err());
    }

    #[test]
    fn ensure_archive_root_respects_create_flag() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config.paths.landing_zone = dir.path().join("landing");
        config.paths.archive_root = dir.path().join("archive");
        config.paths.work_dir = Some(dir.path().join("work"));
        config.paths.create_archive_root = true;

        assert!(!config.paths.archive_root.exists());
        config.ensure_archive_root().unwrap();
        assert!(config.paths.archive_root.is_dir());

        let missing = dir.path().join("archive-disabled");
        config.paths.archive_root = missing.clone();
        config.paths.create_archive_root = false;
        assert!(config.ensure_archive_root().is_err());
        assert!(!missing.exists());
    }

    #[test]
    fn extension_filter_modes() {
        let mut config = Config::default();
        assert!(config.accepts_extension("JPG"));
        assert!(!config.accepts_extension("txt"));

        config.scan.extension_filter = ExtensionFilter::Exclude;
        config.scan.exclude_extensions = vec![" MOV ".into(), ".mp4".into()];
        config.normalize();
        assert_eq!(config.scan.exclude_extensions, vec!["mov", "mp4"]);
        assert!(config.accepts_extension("jpg"));
        assert!(!config.accepts_extension("mov"));
        assert!(!config.accepts_extension("mp4"));
        // Unknown formats are never imported in exclude mode.
        assert!(!config.accepts_extension("txt"));

        let dir = tempfile::tempdir().unwrap();
        config.paths.landing_zone = dir.path().join("landing");
        std::fs::create_dir_all(&config.paths.landing_zone).unwrap();
        config.paths.archive_root = dir.path().join("archive");
        config.paths.work_dir = Some(dir.path().join("work"));
        assert!(config.validate().is_ok());

        config.scan.extension_filter = ExtensionFilter::Include;
        config.scan.include_extensions.clear();
        assert!(config.validate().is_err());
    }

    #[test]
    fn ensure_landing_zone_creates_missing_directory() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config.paths.landing_zone = dir.path().join("landing");
        config.paths.archive_root = dir.path().join("archive");
        config.paths.work_dir = Some(dir.path().join("work"));

        assert!(!config.paths.landing_zone.exists());
        assert!(config.validate().is_err());

        config.ensure_landing_zone().unwrap();
        assert!(config.paths.landing_zone.is_dir());
        assert!(config.validate().is_ok());

        // Existing directories are left alone.
        config.ensure_landing_zone().unwrap();
        assert!(config.paths.landing_zone.is_dir());
    }

    #[test]
    fn work_dir_defaults_to_temp_per_archive() {
        let mut config = Config::default();
        config.paths.archive_root = PathBuf::from("/photos/archive");
        let default = config.work_dir();
        assert!(default.starts_with(std::env::temp_dir()));
        assert_eq!(default, config.work_dir());

        config.paths.work_dir = Some(PathBuf::from("/scratch/media-sorterr"));
        assert_eq!(config.work_dir(), PathBuf::from("/scratch/media-sorterr"));
        assert_eq!(
            config.settings_path(),
            PathBuf::from("/photos/archive")
                .join(ARCHIVE_METADATA_DIR)
                .join("settings.toml")
        );
    }

    #[test]
    fn extension_normalization() {
        let mut cfg = Config::default();
        cfg.scan.include_extensions = vec![".JPG".into(), " PNG ".into(), "".into()];
        cfg.normalize();
        assert_eq!(cfg.scan.include_extensions, vec!["jpg", "png"]);
    }
}
