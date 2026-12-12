use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::cancel::CancelToken;
use chrono::Utc;
use uuid::Uuid;

use crate::config::CollisionPolicy;
use crate::hash::{hamming_distance, parse_dhash, sha256_file};
use crate::pathfmt::{ensure_within, PathAllocator};
use crate::planner::Engine;
use crate::types::*;

#[derive(Debug, Clone)]
struct ApprovedJob {
    item_id: String,
    source: PathBuf,
    destination: PathBuf,
    expected_sha256: String,
    expected_size: u64,
    perceptual_hash: Option<String>,
    mode: TransferMode,
    sidecar: Option<SidecarData>,
}

#[derive(Debug, Clone)]
struct SidecarData {
    activity: Option<String>,
    capture_time: Option<chrono::NaiveDateTime>,
    gps: Option<GeoPoint>,
    city: Option<String>,
    country: Option<String>,
    make: Option<String>,
    model: Option<String>,
}

#[derive(Debug, Clone)]
struct TransferJob {
    source: PathBuf,
    destination: PathBuf,
    expected_sha256: String,
    mode: TransferMode,
    verify_source_unchanged: bool,
    preserve_mtime: bool,
    collision_policy: CollisionPolicy,
    collision_suffix: String,
    archive_root: PathBuf,
}

#[derive(Debug)]
struct TransferOutcome {
    status: LedgerItemStatus,
    destination: PathBuf,
    source_sha256: String,
    destination_sha256: Option<String>,
    error: Option<String>,
    started_at: chrono::DateTime<Utc>,
    finished_at: chrono::DateTime<Utc>,
}

impl Engine {
    /// Commit 2: execute only approved items, verify every transfer, and update the
    /// ledger atomically after each file. The plan must be in `approved`.
    pub async fn execute<F>(
        &self,
        batch_id: &str,
        mode_override: Option<TransferMode>,
        dry_run: bool,
        progress: F,
    ) -> Result<Ledger>
    where
        F: Fn(ExecutionProgress) + Send + Sync,
    {
        self.execute_with_cancel(
            batch_id,
            mode_override,
            dry_run,
            progress,
            CancelToken::new(),
        )
        .await
    }

    /// Cancellable variant of [`Engine::execute`] used by the web console.
    pub async fn execute_with_cancel<F>(
        &self,
        batch_id: &str,
        mode_override: Option<TransferMode>,
        dry_run: bool,
        progress: F,
        cancel: CancelToken,
    ) -> Result<Ledger>
    where
        F: Fn(ExecutionProgress) + Send + Sync,
    {
        crate::cancel::check(&cancel)?;
        let _guard = self.mutation_lock.lock().await;
        crate::cancel::check(&cancel)?;
        let mut plan = self.state.load_plan(batch_id)?;
        if !plan.status.can_execute() {
            bail!(
                "approval gate: plan {} is {:?}, expected approved",
                batch_id,
                plan.status
            );
        }
        if self.state.ledger_exists(batch_id) {
            bail!("batch {batch_id} already has a ledger; roll it back instead of executing twice");
        }
        let archive_root = std::path::absolute(&plan.archive_root)
            .with_context(|| format!("resolve {}", plan.archive_root.display()))?;
        if self.config.paths.create_archive_root {
            fs::create_dir_all(&archive_root)
                .with_context(|| format!("create archive root {}", archive_root.display()))?;
        } else if !archive_root.is_dir() {
            bail!(
                "archive root does not exist and paths.create_archive_root=false: {}",
                archive_root.display()
            );
        }

        let clusters: HashMap<String, Cluster> = plan
            .clusters
            .iter()
            .map(|c| (c.id.clone(), c.clone()))
            .collect();
        let jobs: Vec<ApprovedJob> = plan
            .items
            .iter()
            .filter(|i| i.is_executable())
            .map(|item| {
                let cluster = clusters.get(&item.cluster_id);
                let sidecar = (self.config.metadata.write_back
                    && self.config.metadata.sidecar_xmp
                    && plan.kind == PlanKind::Landing)
                    .then(|| SidecarData {
                        activity: item
                            .overrides
                            .activity
                            .clone()
                            .or_else(|| item.inferred.activity.value.clone()),
                        capture_time: item.effective_capture_time(),
                        gps: item.effective_gps(),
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
                        make: item.inferred.make.value.clone(),
                        model: item.inferred.model.value.clone(),
                    });
                ApprovedJob {
                    item_id: item.id.clone(),
                    source: item.source_path.clone(),
                    destination: item.target_path.clone(),
                    expected_sha256: item.sha256.clone(),
                    expected_size: item.size_bytes,
                    perceptual_hash: item.perceptual_hash.clone(),
                    mode: mode_override.unwrap_or_else(|| item.effective_transfer_mode(cluster)),
                    sidecar,
                }
            })
            .collect();
        if jobs.is_empty() {
            bail!("no approved items to execute");
        }
        let batch_default_mode = mode_override.unwrap_or(plan.default_transfer_mode);
        let archive_dedup_plan = plan.kind == PlanKind::ArchiveDedup;
        let total = jobs.len();
        let now = Utc::now();

        if dry_run {
            let mut ledger = build_ledger(batch_id, batch_default_mode, &archive_root, &jobs, now);
            for job in &jobs {
                let transfer_job = make_transfer_job(&self.config, &archive_root, job);
                let outcome =
                    tokio::task::spawn_blocking(move || transfer_one(&transfer_job, true))
                        .await
                        .context("dry-run task failed")?;
                if let Some(entry) = ledger.items.iter_mut().find(|e| e.item_id == job.item_id) {
                    entry.destination_path = outcome.destination;
                    entry.status = if outcome.error.is_some() {
                        LedgerItemStatus::Failed
                    } else {
                        LedgerItemStatus::Pending
                    };
                    entry.error = outcome.error;
                }
            }
            ledger.status = LedgerStatus::Executing;
            return Ok(ledger);
        }

        plan.status = PlanStatus::Executing;
        plan.updated_at = now;
        self.state.save_plan(&plan)?;

        let mut ledger = build_ledger(batch_id, batch_default_mode, &archive_root, &jobs, now);
        self.state.save_ledger(&ledger)?;
        let mut archive_index = self.state.load_archive_index()?;

        let mut processed = 0usize;
        let mut cancelled = false;
        for (pos, job) in jobs.iter().enumerate() {
            if cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            progress(ExecutionProgress {
                done: pos,
                total,
                message: format!(
                    "{} {}",
                    job.mode.as_str(),
                    job.source
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                ),
                current_source: Some(job.source.clone()),
                current_destination: Some(job.destination.clone()),
            });
            let transfer_job = make_transfer_job(&self.config, &archive_root, job);
            let outcome = tokio::task::spawn_blocking(move || transfer_one(&transfer_job, false))
                .await
                .context("transfer task failed")?;

            if outcome.status.is_success() {
                // Archive-dedup moves land in quarantine and must not replace the
                // keeper's archive-index entry (the index is keyed by content hash).
                if !archive_dedup_plan {
                    let sha = outcome
                        .destination_sha256
                        .clone()
                        .unwrap_or_else(|| outcome.source_sha256.clone());
                    archive_index.entries.insert(
                        sha.clone(),
                        ArchiveIndexEntry {
                            sha256: sha,
                            path: outcome.destination.clone(),
                            size_bytes: job.expected_size,
                            perceptual_hash: job.perceptual_hash.clone(),
                            batch_id: Some(batch_id.to_string()),
                            item_id: Some(job.item_id.clone()),
                            archived_at: Utc::now(),
                        },
                    );
                    archive_index.updated_at = Utc::now();
                }
            }

            let mut sidecar_path = None;
            let mut sidecar_error = None;
            if matches!(
                outcome.status,
                LedgerItemStatus::Copied | LedgerItemStatus::Moved | LedgerItemStatus::Verified
            ) {
                if let Some(data) = &job.sidecar {
                    let destination = outcome.destination.clone();
                    let data = data.clone();
                    let fields = self.config.metadata.write_back_fields.clone();
                    match tokio::task::spawn_blocking(move || {
                        write_sidecar(&destination, &data, &fields)
                    })
                    .await
                    {
                        Ok(Ok(path)) => sidecar_path = path,
                        Ok(Err(err)) => {
                            sidecar_error = Some(format!(
                                "media transfer succeeded; XMP sidecar write failed: {err:#}"
                            ));
                        }
                        Err(err) => {
                            sidecar_error = Some(format!(
                                "media transfer succeeded; sidecar task failed: {err}"
                            ));
                        }
                    }
                }
            }

            let mut entry_error = outcome.error.clone();
            if let Some(sidecar_error) = sidecar_error {
                tracing::warn!(item = %job.item_id, error = %sidecar_error, "write-back failed");
                entry_error = Some(match entry_error {
                    Some(existing) => format!("{existing}; {sidecar_error}"),
                    None => sidecar_error,
                });
            }

            if let Some(entry) = ledger.items.iter_mut().find(|e| e.item_id == job.item_id) {
                entry.destination_path = outcome.destination.clone();
                if !outcome.source_sha256.is_empty() {
                    entry.source_sha256 = outcome.source_sha256.clone();
                }
                entry.destination_sha256 = outcome.destination_sha256.clone();
                entry.sidecar_path = sidecar_path;
                entry.status = outcome.status;
                entry.error = entry_error;
                entry.started_at = Some(outcome.started_at);
                entry.finished_at = Some(outcome.finished_at);
            }
            processed = pos + 1;
            self.state.save_ledger(&ledger)?;
            self.state.save_archive_index(&archive_index)?;
            if let Some(err) = &outcome.error {
                tracing::warn!(item = %job.item_id, error = %err, "transfer failed");
            }
        }

        ledger.recompute_status();
        if cancelled && ledger.status == LedgerStatus::Executing {
            // Cancellation before the first transfer leaves every item pending;
            // mark the ledger terminal so it does not look like it is still running.
            ledger.status = LedgerStatus::Failed;
        }
        self.state.save_ledger(&ledger)?;
        plan.status = match ledger.status {
            LedgerStatus::Completed => PlanStatus::Completed,
            LedgerStatus::PartiallyCompleted => PlanStatus::PartiallyCompleted,
            LedgerStatus::Failed => PlanStatus::Failed,
            _ => PlanStatus::Failed,
        };
        plan.updated_at = Utc::now();
        self.state.save_plan(&plan)?;
        self.state.append_event(
            "batch_executed",
            Some(batch_id),
            serde_json::json!({
                "status": ledger.status,
                "mode": ledger.mode,
                "items": ledger.items.len(),
                "processed": processed,
                "cancelled": cancelled,
                "failures": ledger.items.iter().filter(|i| i.status == LedgerItemStatus::Failed).count(),
            }),
        )?;
        if cancelled {
            self.state.append_event(
                "batch_cancelled",
                Some(batch_id),
                serde_json::json!({"processed": processed, "total": total}),
            )?;
            progress(ExecutionProgress {
                done: processed,
                total,
                message: format!(
                    "execution cancelled after {processed}/{total} items; partial ledger saved"
                ),
                current_source: None,
                current_destination: None,
            });
            bail!(
                "cancelled by user after {processed} of {total} items; the partial ledger is \
                 saved and rollback is available"
            );
        }
        progress(ExecutionProgress {
            done: total,
            total,
            message: format!("execution finished: {:?}", ledger.status),
            current_source: None,
            current_destination: None,
        });
        Ok(ledger)
    }

    /// Undo a batch from its ledger. Every deletion/restoration is hash-verified.
    pub async fn rollback<F>(&self, batch_id: &str, progress: F) -> Result<Ledger>
    where
        F: Fn(ExecutionProgress) + Send + Sync,
    {
        self.rollback_with_cancel(batch_id, progress, CancelToken::new())
            .await
    }

    /// Cancellable variant of [`Engine::rollback`] used by the web console.
    pub async fn rollback_with_cancel<F>(
        &self,
        batch_id: &str,
        progress: F,
        cancel: CancelToken,
    ) -> Result<Ledger>
    where
        F: Fn(ExecutionProgress) + Send + Sync,
    {
        crate::cancel::check(&cancel)?;
        let _guard = self.mutation_lock.lock().await;
        crate::cancel::check(&cancel)?;
        let mut ledger = self.state.load_ledger(batch_id)?;
        if ledger.status == LedgerStatus::RolledBack {
            bail!("batch {batch_id} is already rolled back");
        }
        let archive_root = std::path::absolute(&ledger.archive_root)
            .with_context(|| format!("resolve {}", ledger.archive_root.display()))?;
        let total = ledger.items.len();
        let mut archive_index = self.state.load_archive_index()?;
        let mut record = RollbackRecord {
            requested_at: Utc::now(),
            finished_at: None,
            entries: Vec::new(),
        };

        let mut item_indices: Vec<usize> = (0..ledger.items.len()).collect();
        item_indices.reverse();
        let mut cancelled = false;
        for (pos, idx) in item_indices.iter().enumerate() {
            if cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            let entry = ledger.items[*idx].clone();
            progress(ExecutionProgress {
                done: pos,
                total,
                message: format!(
                    "rollback {}",
                    entry
                        .destination_path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                ),
                current_source: Some(entry.source_path.clone()),
                current_destination: Some(entry.destination_path.clone()),
            });
            let outcome = if matches!(
                entry.status,
                LedgerItemStatus::Copied
                    | LedgerItemStatus::Moved
                    | LedgerItemStatus::Verified
                    | LedgerItemStatus::RolledBack
            ) {
                let e = entry.clone();
                let root = archive_root.clone();
                tokio::task::spawn_blocking(move || rollback_one(&e, &root))
                    .await
                    .context("rollback task failed")?
            } else {
                RollbackOutcome {
                    status: if entry.status == LedgerItemStatus::SkippedDuplicate {
                        "skipped (pre-existing duplicate)".into()
                    } else {
                        format!("skipped ({:?})", entry.status)
                    },
                    error: None,
                }
            };
            if outcome.error.is_none()
                && (outcome.status.starts_with("restored") || outcome.status.starts_with("removed"))
            {
                ledger.items[*idx].status = LedgerItemStatus::RolledBack;
                archive_index
                    .entries
                    .retain(|_, e| e.path != entry.destination_path);
                archive_index.updated_at = Utc::now();
            }
            record.entries.push(RollbackEntry {
                item_id: entry.item_id.clone(),
                destination_path: entry.destination_path.clone(),
                status: outcome.status,
                error: outcome.error,
            });
            self.state.save_ledger(&ledger)?;
            self.state.save_archive_index(&archive_index)?;
        }

        record.finished_at = Some(Utc::now());
        let failures = record
            .entries
            .iter()
            .filter(|e| e.status.starts_with("failed"))
            .count();
        ledger.rollback = Some(record);
        ledger.status = if failures == 0 && !cancelled {
            LedgerStatus::RolledBack
        } else {
            LedgerStatus::PartiallyRolledBack
        };
        ledger.updated_at = Utc::now();
        self.state.save_ledger(&ledger)?;
        if let Ok(mut plan) = self.state.load_plan(batch_id) {
            plan.status = if failures == 0 && !cancelled {
                PlanStatus::RolledBack
            } else {
                PlanStatus::PartiallyCompleted
            };
            plan.updated_at = Utc::now();
            self.state.save_plan(&plan)?;
        }
        self.state.append_event(
            "batch_rolled_back",
            Some(batch_id),
            serde_json::json!({
                "status": ledger.status,
                "failures": failures,
                "cancelled": cancelled,
                "entries": ledger.rollback.as_ref().map(|r| r.entries.len()).unwrap_or(0),
            }),
        )?;
        if cancelled {
            bail!("rollback cancelled by user; completed entries are already restored");
        }
        progress(ExecutionProgress {
            done: total,
            total,
            message: format!("rollback finished: {:?}", ledger.status),
            current_source: None,
            current_destination: None,
        });
        Ok(ledger)
    }
}

fn build_ledger(
    batch_id: &str,
    mode: TransferMode,
    archive_root: &Path,
    jobs: &[ApprovedJob],
    now: chrono::DateTime<Utc>,
) -> Ledger {
    let items = jobs
        .iter()
        .map(|job| LedgerItem {
            item_id: job.item_id.clone(),
            source_path: job.source.clone(),
            destination_path: job.destination.clone(),
            transfer_mode: job.mode,
            size_bytes: job.expected_size,
            source_sha256: job.expected_sha256.clone(),
            destination_sha256: None,
            sidecar_path: None,
            status: LedgerItemStatus::Pending,
            error: None,
            started_at: None,
            finished_at: None,
        })
        .collect();
    Ledger {
        schema_version: LEDGER_SCHEMA_VERSION,
        batch_id: batch_id.to_string(),
        created_at: now,
        updated_at: now,
        mode,
        status: LedgerStatus::Executing,
        archive_root: archive_root.to_path_buf(),
        items,
        rollback: None,
    }
}

fn make_transfer_job(
    config: &crate::config::Config,
    archive_root: &Path,
    job: &ApprovedJob,
) -> TransferJob {
    TransferJob {
        source: job.source.clone(),
        destination: job.destination.clone(),
        expected_sha256: job.expected_sha256.clone(),
        mode: job.mode,
        verify_source_unchanged: config.transfer.verify_source_unchanged,
        preserve_mtime: config.transfer.preserve_mtime,
        collision_policy: config.folders.on_collision,
        collision_suffix: config.folders.collision_suffix.clone(),
        archive_root: archive_root.to_path_buf(),
    }
}

fn transfer_one(job: &TransferJob, dry_run: bool) -> TransferOutcome {
    let started_at = Utc::now();
    let fail = |error: String| TransferOutcome {
        status: LedgerItemStatus::Failed,
        destination: job.destination.clone(),
        source_sha256: String::new(),
        destination_sha256: None,
        error: Some(error),
        started_at,
        finished_at: Utc::now(),
    };

    if job.source == job.destination {
        return fail("source and destination are identical".into());
    }
    let source_meta = match fs::metadata(&job.source) {
        Ok(m) => m,
        Err(err) => return fail(format!("source metadata: {err}")),
    };
    if !source_meta.is_file() {
        return fail("source is no longer a regular file".into());
    }
    let source_sha = match sha256_file(&job.source) {
        Ok(s) => s,
        Err(err) => return fail(format!("source hash: {err:#}")),
    };
    if job.verify_source_unchanged {
        if job.expected_sha256.is_empty() {
            return fail(
                "analysis hash is unavailable (probe failed); re-run analysis before executing"
                    .into(),
            );
        }
        if source_sha != job.expected_sha256 {
            return fail(format!(
                "source changed since analysis (expected {}, got {})",
                short_hash(&job.expected_sha256),
                short_hash(&source_sha)
            ));
        }
    }

    let destination = match resolve_destination(job, !dry_run) {
        Ok(Resolved::Free(path)) => path,
        Ok(Resolved::Duplicate { path, sha }) => {
            return TransferOutcome {
                status: LedgerItemStatus::SkippedDuplicate,
                destination: path,
                source_sha256: source_sha,
                destination_sha256: Some(sha),
                error: None,
                started_at,
                finished_at: Utc::now(),
            };
        }
        Err(err) => return fail(err.to_string()),
    };
    if dry_run {
        return TransferOutcome {
            status: LedgerItemStatus::Pending,
            destination,
            source_sha256: source_sha,
            destination_sha256: None,
            error: None,
            started_at,
            finished_at: Utc::now(),
        };
    }

    match job.mode {
        TransferMode::Copy => {
            match copy_verify(&job.source, &destination, &source_sha, job.preserve_mtime) {
                Ok(()) => TransferOutcome {
                    status: LedgerItemStatus::Copied,
                    destination,
                    source_sha256: source_sha.clone(),
                    destination_sha256: Some(source_sha),
                    error: None,
                    started_at,
                    finished_at: Utc::now(),
                },
                Err(err) => fail(format!("copy failed: {err:#}")),
            }
        }
        TransferMode::Move => {
            if destination.exists() {
                return fail(format!(
                    "destination appeared before move; refusing to overwrite: {}",
                    destination.display()
                ));
            }
            match fs::rename(&job.source, &destination) {
                Ok(()) => TransferOutcome {
                    status: LedgerItemStatus::Moved,
                    destination,
                    source_sha256: source_sha.clone(),
                    destination_sha256: Some(source_sha),
                    error: None,
                    started_at,
                    finished_at: Utc::now(),
                },
                Err(err) if is_cross_device(&err) => {
                    // EXDEV: copy -> verify -> remove source. Never delete first.
                    match copy_verify(&job.source, &destination, &source_sha, job.preserve_mtime) {
                        Ok(()) => match fs::remove_file(&job.source) {
                            Ok(()) => TransferOutcome {
                                status: LedgerItemStatus::Moved,
                                destination,
                                source_sha256: source_sha.clone(),
                                destination_sha256: Some(source_sha),
                                error: None,
                                started_at,
                                finished_at: Utc::now(),
                            },
                            Err(remove_err) => TransferOutcome {
                                // Destination is verified, source remains: recoverable as copy.
                                status: LedgerItemStatus::Copied,
                                destination,
                                source_sha256: source_sha.clone(),
                                destination_sha256: Some(source_sha),
                                error: Some(format!(
                                    "verified copy created, but source removal failed: {remove_err}"
                                )),
                                started_at,
                                finished_at: Utc::now(),
                            },
                        },
                        Err(copy_err) => fail(format!(
                            "cross-device copy failed (source untouched): {copy_err:#}"
                        )),
                    }
                }
                Err(err) => fail(format!("rename failed: {err}")),
            }
        }
    }
}

enum Resolved {
    Free(PathBuf),
    Duplicate { path: PathBuf, sha: String },
}

fn resolve_destination(job: &TransferJob, create_dirs: bool) -> Result<Resolved> {
    ensure_within(&job.archive_root, &job.destination)?;
    if create_dirs {
        if let Some(parent) = job.destination.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create destination directory {}", parent.display()))?;
        }
    }
    if !job.destination.exists() {
        return Ok(Resolved::Free(job.destination.clone()));
    }
    // Existing destination: identical bytes are an idempotent skip, never an overwrite.
    match sha256_file(&job.destination) {
        Ok(sha) if !job.expected_sha256.is_empty() && sha == job.expected_sha256 => {
            return Ok(Resolved::Duplicate {
                path: job.destination.clone(),
                sha,
            });
        }
        Ok(_) => {}
        Err(err) => {
            tracing::warn!(
                path = %job.destination.display(),
                error = %err,
                "could not hash existing destination"
            );
        }
    }
    if job.collision_policy == CollisionPolicy::Skip {
        bail!(
            "destination exists with different bytes and collision policy is skip: {}",
            job.destination.display()
        );
    }
    let mut allocator = PathAllocator::new(job.collision_policy, job.collision_suffix.clone());
    allocator
        .allocate(job.destination.clone())
        .map(Resolved::Free)
        .context("could not find a collision-free destination")
}

fn copy_verify(
    source: &Path,
    destination: &Path,
    expected_sha: &str,
    preserve_mtime: bool,
) -> Result<()> {
    let parent = destination
        .parent()
        .with_context(|| format!("destination has no parent: {}", destination.display()))?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(
        ".media-sorterr-part-{}-{}",
        Uuid::new_v4().simple(),
        destination
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into())
    ));
    let result = (|| -> Result<()> {
        let mut reader =
            File::open(source).with_context(|| format!("open source {}", source.display()))?;
        let mut writer = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)
            .with_context(|| format!("create temp {}", temp.display()))?;
        io::copy(&mut reader, &mut writer).context("copy bytes")?;
        writer.sync_all().context("fsync temp")?;
        drop(writer);
        let actual = sha256_file(&temp)?;
        if actual != expected_sha {
            bail!(
                "copy verification failed: expected {}, got {}",
                short_hash(expected_sha),
                short_hash(&actual)
            );
        }
        if destination.exists() {
            bail!(
                "destination appeared during transfer; refusing to overwrite: {}",
                destination.display()
            );
        }
        fs::rename(&temp, destination).with_context(|| {
            format!(
                "atomic rename {} -> {}",
                temp.display(),
                destination.display()
            )
        })?;
        if preserve_mtime {
            if let Ok(meta) = fs::metadata(source) {
                if let Ok(modified) = meta.modified() {
                    if let Ok(file) = OpenOptions::new().write(true).open(destination) {
                        let _ = file.set_times(std::fs::FileTimes::new().set_modified(modified));
                    }
                }
            }
        }
        sync_dir(parent);
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn write_sidecar(
    destination: &Path,
    data: &SidecarData,
    fields: &[String],
) -> Result<Option<PathBuf>> {
    let wants = |name: &str| fields.iter().any(|f| f.eq_ignore_ascii_case(name));
    let mut props = Vec::new();
    if wants("activity") {
        if let Some(activity) = &data.activity {
            props.push(format!(
                "   <dc:subject><rdf:Bag><rdf:li>{}</rdf:li></rdf:Bag></dc:subject>",
                xml_escape(activity)
            ));
        }
    }
    if wants("capture_time") {
        if let Some(time) = data.capture_time {
            props.push(format!(
                "   <exif:DateTimeOriginal>{}</exif:DateTimeOriginal>",
                time.format("%Y-%m-%dT%H:%M:%S")
            ));
        }
    }
    if wants("gps") {
        if let Some(gps) = data.gps {
            props.push(format!(
                "   <exif:GPSLatitude>{}</exif:GPSLatitude>",
                gps_coordinate(gps.lat, 'N', 'S')
            ));
            props.push(format!(
                "   <exif:GPSLongitude>{}</exif:GPSLongitude>",
                gps_coordinate(gps.lon, 'E', 'W')
            ));
            if let Some(altitude) = gps.altitude_m {
                props.push(format!(
                    "   <exif:GPSAltitudeRef>{}</exif:GPSAltitudeRef>",
                    if altitude < 0.0 { 1 } else { 0 }
                ));
                props.push(format!(
                    "   <exif:GPSAltitude>{}/1000</exif:GPSAltitude>",
                    (altitude.abs() * 1000.0).round() as i64
                ));
            }
        }
    }
    if wants("city") {
        if let Some(city) = &data.city {
            props.push(format!(
                "   <photoshop:City>{}</photoshop:City>",
                xml_escape(city)
            ));
        }
    }
    if wants("country") {
        if let Some(country) = &data.country {
            props.push(format!(
                "   <Iptc4xmpCore:CountryName>{}</Iptc4xmpCore:CountryName>",
                xml_escape(country)
            ));
        }
    }
    if wants("make") {
        if let Some(make) = &data.make {
            props.push(format!("   <exif:Make>{}</exif:Make>", xml_escape(make)));
        }
    }
    if wants("model") {
        if let Some(model) = &data.model {
            props.push(format!("   <exif:Model>{}</exif:Model>", xml_escape(model)));
        }
    }
    if props.is_empty() {
        return Ok(None);
    }
    let xml = format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n\
         <rdf:Description rdf:about=\"\"\n\
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n\
         xmlns:exif=\"http://ns.adobe.com/exif/1.0/\"\n\
         xmlns:photoshop=\"http://ns.adobe.com/photoshop/1.0/\"\n\
         xmlns:Iptc4xmpCore=\"http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/\">\n\
         {}\n\
         </rdf:Description>\n\
         </rdf:RDF>\n\
         </x:xmpmeta>\n\
         <?xpacket end=\"w\"?>",
        props.join("\n")
    );
    let mut sidecar = destination.to_path_buf();
    sidecar.set_extension("xmp");
    if sidecar.exists() {
        bail!("sidecar already exists: {}", sidecar.display());
    }
    crate::store::atomic_write(&sidecar, xml.as_bytes())?;
    Ok(Some(sidecar))
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn gps_coordinate(value: f64, positive: char, negative: char) -> String {
    let (hemisphere, absolute) = if value < 0.0 {
        (negative, -value)
    } else {
        (positive, value)
    };
    let degrees = absolute.floor();
    let minutes = (absolute - degrees) * 60.0;
    format!("{degrees:.0},{minutes:.6}{hemisphere}")
}

fn is_cross_device(err: &io::Error) -> bool {
    #[cfg(unix)]
    {
        // EXDEV is 18 on Linux and macOS.
        err.raw_os_error() == Some(18)
    }
    #[cfg(windows)]
    {
        // ERROR_NOT_SAME_DEVICE
        err.raw_os_error() == Some(17)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = err;
        false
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

#[derive(Debug)]
struct RollbackOutcome {
    status: String,
    error: Option<String>,
}

fn rollback_one(entry: &LedgerItem, archive_root: &Path) -> RollbackOutcome {
    let fail = |error: String| RollbackOutcome {
        status: "failed".into(),
        error: Some(error),
    };
    let Some(expected) = entry
        .destination_sha256
        .as_deref()
        .or((!entry.source_sha256.is_empty()).then_some(entry.source_sha256.as_str()))
    else {
        return fail("ledger has no checksum to verify".into());
    };
    if !entry.destination_path.exists() {
        return RollbackOutcome {
            status: "skipped (destination missing)".into(),
            error: None,
        };
    }
    match sha256_file(&entry.destination_path) {
        Ok(sha) if sha == expected => {}
        Ok(sha) => {
            return fail(format!(
                "destination hash mismatch: expected {}, got {}; refusing to delete",
                short_hash(expected),
                short_hash(&sha)
            ));
        }
        Err(err) => return fail(format!("destination hash: {err:#}")),
    }

    match entry.transfer_mode {
        TransferMode::Copy => {
            if !entry.source_path.exists() {
                return fail(
                    "source is missing in copy mode; leaving the archived copy untouched".into(),
                );
            }
            match sha256_file(&entry.source_path) {
                Ok(sha) if sha == expected => {}
                Ok(_) => {
                    return fail(
                        "copy-mode source exists but differs from the ledger; refusing to delete \
                         the archived copy"
                            .into(),
                    );
                }
                Err(err) => return fail(format!("source hash: {err:#}")),
            }
            match fs::remove_file(&entry.destination_path) {
                Ok(()) => {
                    remove_sidecar(entry);
                    prune_empty_parents(&entry.destination_path, archive_root);
                    RollbackOutcome {
                        status: "removed archived copy".into(),
                        error: None,
                    }
                }
                Err(err) => fail(format!("remove archived copy: {err}")),
            }
        }
        TransferMode::Move => {
            if entry.source_path.exists() {
                match sha256_file(&entry.source_path) {
                    Ok(sha) if sha == expected => {
                        return match fs::remove_file(&entry.destination_path) {
                            Ok(()) => {
                                remove_sidecar(entry);
                                prune_empty_parents(&entry.destination_path, archive_root);
                                RollbackOutcome {
                                    status:
                                        "removed duplicate archive copy (source already present)"
                                            .into(),
                                    error: None,
                                }
                            }
                            Err(err) => fail(format!("remove archive copy: {err}")),
                        };
                    }
                    Ok(_) => {
                        return fail(
                            "source path is occupied by different bytes; refusing to restore"
                                .into(),
                        );
                    }
                    Err(err) => return fail(format!("source hash: {err:#}")),
                }
            }
            if let Some(parent) = entry.source_path.parent() {
                if let Err(err) = fs::create_dir_all(parent) {
                    return fail(format!("create source parent: {err}"));
                }
            }
            match fs::rename(&entry.destination_path, &entry.source_path) {
                Ok(()) => {
                    restore_sidecar(entry);
                    prune_empty_parents(&entry.destination_path, archive_root);
                    RollbackOutcome {
                        status: "restored".into(),
                        error: None,
                    }
                }
                Err(err) if is_cross_device(&err) => {
                    if let Err(copy_err) =
                        copy_verify(&entry.destination_path, &entry.source_path, expected, false)
                    {
                        return fail(format!("restore copy failed: {copy_err:#}"));
                    }
                    if let Err(remove_err) = fs::remove_file(&entry.destination_path) {
                        return fail(format!(
                            "restored source but could not remove archive copy: {remove_err}"
                        ));
                    }
                    restore_sidecar(entry);
                    prune_empty_parents(&entry.destination_path, archive_root);
                    RollbackOutcome {
                        status: "restored (cross-device)".into(),
                        error: None,
                    }
                }
                Err(err) => fail(format!("restore rename: {err}")),
            }
        }
    }
}

fn prune_empty_parents(path: &Path, root: &Path) {
    let mut current = path.parent();
    while let Some(dir) = current {
        if dir == root || !dir.starts_with(root) {
            break;
        }
        if fs::remove_dir(dir).is_err() {
            break;
        }
        current = dir.parent();
    }
}

fn remove_sidecar(entry: &LedgerItem) {
    let Some(sidecar) = &entry.sidecar_path else {
        return;
    };
    if !sidecar.exists() {
        return;
    }
    if let Err(err) = fs::remove_file(sidecar) {
        tracing::warn!(
            path = %sidecar.display(),
            error = %err,
            "could not remove XMP sidecar during rollback"
        );
    }
}

fn restore_sidecar(entry: &LedgerItem) {
    let Some(sidecar) = &entry.sidecar_path else {
        return;
    };
    if !sidecar.exists() {
        return;
    }
    let mut target = entry.source_path.clone();
    target.set_extension("xmp");
    if target.exists() {
        tracing::warn!(
            path = %target.display(),
            "source XMP sidecar already exists; leaving archive sidecar in place"
        );
        return;
    }
    if let Some(parent) = target.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            tracing::warn!(path = %parent.display(), error = %err, "create sidecar parent failed");
            return;
        }
    }
    match fs::rename(sidecar, &target) {
        Ok(()) => {}
        Err(err) if is_cross_device(&err) => match fs::copy(sidecar, &target) {
            Ok(_) => {
                let _ = fs::remove_file(sidecar);
            }
            Err(copy_err) => {
                tracing::warn!(
                    path = %target.display(),
                    error = %copy_err,
                    "could not restore XMP sidecar across devices"
                );
            }
        },
        Err(err) => {
            tracing::warn!(
                path = %target.display(),
                error = %err,
                "could not restore XMP sidecar"
            );
        }
    }
}

fn short_hash(value: &str) -> &str {
    value.get(..12).unwrap_or(value)
}

/// Recompute the perceptual duplicate distance for a pair (used by tests / future
/// UI hints); kept here so the core crate has one canonical implementation.
pub fn perceptual_distance(a: &str, b: &str) -> Option<u32> {
    let a = parse_dhash(a)?;
    let b = parse_dhash(b)?;
    Some(hamming_distance(a, b))
}
