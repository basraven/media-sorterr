use std::path::Path;
use std::sync::Arc;

use axum::extract::{Extension, Path as AxumPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use media_sorterr_core::types::{
    AnalysisPlan, AnalysisProgress, Decision, ExecutionProgress, ItemOverrides, PlanKind,
    PlanStatus, TransferMode,
};
use serde::Deserialize;
use serde_json::json;
use tracing::{error, info, warn};

use crate::auth::AuthUser;
use crate::jobs::JobRecord;
use crate::AppState;

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl ApiError {
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            message: message.into(),
        }
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: message.into(),
        }
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            message: message.into(),
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: message.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({"error": {"message": self.message}})),
        )
            .into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(err: anyhow::Error) -> Self {
        Self::internal(format!("{err:#}"))
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

// ---------------------------------------------------------------------------
// Health / config
// ---------------------------------------------------------------------------

pub async fn healthz() -> Json<serde_json::Value> {
    Json(json!({"status": "ok"}))
}

pub async fn health(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let config = state.config();
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "started_at": state.started_at,
        "landing_zone": config.paths.landing_zone,
        "archive_root": config.paths.archive_root,
        "auth_mode": config.auth.mode,
        "jobs": state.jobs.list().len(),
    }))
}

pub async fn get_config(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    Json(state.config().redacted())
}

pub async fn get_settings(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let config = state.config();
    Json(json!({
        "settings": media_sorterr_core::config::EditableSettings::from_config(&config),
        "archive_root": config.paths.archive_root,
        "work_dir": config.work_dir(),
        "startup_only": ["server.bind", "paths.work_dir", "auth", "logging"],
    }))
}

pub async fn get_storage(State(state): State<Arc<AppState>>) -> ApiResult<Json<serde_json::Value>> {
    let config = state.config.load_full();
    let landing = config.paths.landing_zone.clone();
    let archive = config.paths.archive_root.clone();
    let landing_check = landing.clone();
    let archive_check = archive.clone();
    let (landing_exists, landing_has_media, archive_exists, archive_has_media) =
        tokio::task::spawn_blocking(move || {
            let landing_exists = landing_check.is_dir();
            let archive_exists = archive_check.is_dir();
            (
                landing_exists,
                landing_exists && directory_has_media(&landing_check, &config),
                archive_exists,
                archive_exists && directory_has_media(&archive_check, &config),
            )
        })
        .await
        .map_err(|err| ApiError::internal(format!("storage check task: {err}")))?;
    Ok(Json(json!({
        "landing_zone": landing,
        "archive_root": archive,
        "landing_exists": landing_exists,
        "landing_has_media": landing_has_media,
        "archive_exists": archive_exists,
        "archive_has_media": archive_has_media,
    })))
}

pub async fn put_settings(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(settings): Json<media_sorterr_core::config::EditableSettings>,
) -> ApiResult<Json<serde_json::Value>> {
    let _guard = state.plan_lock.lock().await;
    let current = state.config().as_ref().clone();
    let mut next = settings.apply_to(&current);
    next.normalize();
    next.ensure_landing_zone()
        .map_err(|err| ApiError::bad_request(format!("invalid settings: {err:#}")))?;
    if next.paths.create_archive_root {
        next.ensure_archive_root()
            .map_err(|err| ApiError::bad_request(format!("invalid settings: {err:#}")))?;
    } else if !next.paths.archive_root.as_os_str().is_empty() && !next.paths.archive_root.is_dir() {
        return Err(ApiError::bad_request(format!(
            "archive folder does not exist or is not a folder: {} (create it or enable \
             paths.create_archive_root)",
            next.paths.archive_root.display()
        )));
    }
    next.validate()
        .map_err(|err| ApiError::bad_request(format!("invalid settings: {err:#}")))?;
    let next_engine = media_sorterr_media::build_engine(next.clone())
        .map_err(|err| ApiError::bad_request(format!("settings could not be applied: {err:#}")))?;
    let next_ntfy = crate::ntfy::NtfyClient::new(&next.notifications.ntfy)
        .map_err(|err| ApiError::bad_request(format!("notification settings: {err:#}")))?;
    let settings_path = next.settings_path();
    let editable = media_sorterr_core::config::EditableSettings::from_config(&next);
    let current_settings_path = current.settings_path();
    if !current.paths.archive_root.as_os_str().is_empty() && current_settings_path != settings_path
    {
        let old_metadata = current.archive_metadata_dir();
        std::fs::create_dir_all(&old_metadata).map_err(|err| {
            ApiError::internal(format!("create {}: {err}", old_metadata.display()))
        })?;
        editable.save(&current_settings_path).map_err(|err| {
            ApiError::internal(format!(
                "save settings {}: {err:#}",
                current_settings_path.display()
            ))
        })?;
    }
    let new_metadata = next.archive_metadata_dir();
    std::fs::create_dir_all(&new_metadata)
        .map_err(|err| ApiError::internal(format!("create {}: {err}", new_metadata.display())))?;
    editable
        .save(&settings_path)
        .map_err(|err| ApiError::internal(format!("save settings: {err:#}")))?;
    next_engine.state.append_event(
        "settings_updated",
        None,
        json!({"saved_to": settings_path, "by": user.username}),
    )?;
    state.config.store(Arc::new(next.clone()));
    state.engine.store(Arc::new(next_engine));
    state.ntfy.store(Arc::new(next_ntfy));
    Ok(Json(json!({
        "settings": media_sorterr_core::config::EditableSettings::from_config(&next),
        "applied": true,
        "saved_to": settings_path,
    })))
}

pub async fn whoami(Extension(user): Extension<AuthUser>) -> Json<serde_json::Value> {
    Json(json!({
        "username": user.username,
        "groups": user.groups,
    }))
}

// ---------------------------------------------------------------------------
// Analysis / jobs
// ---------------------------------------------------------------------------

pub async fn cancel_job(
    State(state): State<Arc<AppState>>,
    AxumPath(job_id): AxumPath<String>,
) -> ApiResult<Json<JobRecord>> {
    if state.jobs.get(&job_id).is_none() {
        return Err(ApiError::not_found(format!("job {job_id} not found")));
    }
    state
        .jobs
        .cancel_request(&job_id)
        .map(Json)
        .ok_or_else(|| ApiError::conflict("job already finished; nothing left to cancel"))
}

pub async fn analyze_landing(State(state): State<Arc<AppState>>) -> ApiResult<Json<JobRecord>> {
    start_analysis(state, PlanKind::Landing).await.map(Json)
}

pub async fn analyze_archive(State(state): State<Arc<AppState>>) -> ApiResult<Json<JobRecord>> {
    start_analysis(state, PlanKind::ArchiveDedup)
        .await
        .map(Json)
}

/// Recursively check whether `root` contains at least one file whose extension
/// is accepted by the configuration. Hidden entries and symlinks are skipped.
pub(crate) fn directory_has_media(
    root: &Path,
    config: &media_sorterr_core::config::Config,
) -> bool {
    if !root.is_dir() {
        return false;
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                stack.push(entry.path());
                continue;
            }
            if file_type.is_file() {
                let path = entry.path();
                if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                    if config.accepts_extension(ext) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn active_job_guard(state: &AppState) -> ApiResult<()> {
    if state.jobs.has_active() {
        return Err(ApiError::conflict(
            "A job is already running. Wait for it to finish or cancel it first.",
        ));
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

fn active_run_guard(state: &AppState) -> ApiResult<()> {
    for plan in state.engine().state.list_plans()? {
        if matches!(
            plan.status,
            PlanStatus::Draft | PlanStatus::Approved | PlanStatus::Executing
        ) {
            return Err(ApiError::conflict(format!(
                "Run {} is still in progress ({}). Finish, decline, or roll back it before \
                 starting another analysis.",
                plan.batch_id,
                plan_status_label(plan.status)
            )));
        }
    }
    Ok(())
}

async fn start_analysis(state: Arc<AppState>, kind: PlanKind) -> ApiResult<JobRecord> {
    let _guard = state.plan_lock.lock().await;
    active_job_guard(&state)?;
    active_run_guard(&state)?;
    let config = state.config.load_full();
    let (target, empty_message) = match kind {
        PlanKind::Landing => (
            config.paths.landing_zone.clone(),
            format!(
                "Landing folder is empty: {}. Choose a different landing folder before analyzing.",
                config.paths.landing_zone.display()
            ),
        ),
        PlanKind::ArchiveDedup => (
            config.paths.archive_root.clone(),
            format!(
                "Archive folder is empty: {}. Choose a different archive folder before scanning.",
                config.paths.archive_root.display()
            ),
        ),
    };
    let has_media = {
        let check_config = config.clone();
        tokio::task::spawn_blocking(move || directory_has_media(&target, &check_config))
            .await
            .map_err(|err| ApiError::internal(format!("media detection task: {err}")))?
    };
    if !has_media {
        return Err(ApiError::conflict(empty_message));
    }
    let kind_name = match kind {
        PlanKind::Landing => "analyze_landing",
        PlanKind::ArchiveDedup => "analyze_archive_dedup",
    };
    let job = state.jobs.create(kind_name, None);
    let job_id = job.id.clone();
    let cancel = state.jobs.token(&job_id).unwrap_or_default();
    let state_task = state.clone();
    tokio::spawn(async move {
        state_task.jobs.running(&job_id);
        let jobs = state_task.jobs.clone();
        let id = job_id.clone();
        let engine = state_task.engine();
        let result = match kind {
            PlanKind::Landing => {
                engine
                    .analyze_with_cancel(
                        move |progress: AnalysisProgress| jobs.progress_analysis(&id, progress),
                        cancel.clone(),
                    )
                    .await
            }
            PlanKind::ArchiveDedup => {
                engine
                    .analyze_archive_with_cancel(
                        move |progress: AnalysisProgress| jobs.progress_analysis(&id, progress),
                        cancel.clone(),
                    )
                    .await
            }
        };
        match result {
            Ok(plan) => {
                state_task
                    .jobs
                    .succeed(&job_id, Some(plan.batch_id.clone()));
                let link = plan_link(&state_task, &plan.batch_id);
                let ntfy = state_task.config();
                if plan.items.is_empty() {
                    if ntfy.notifications.ntfy.notify_on_job_complete {
                        if let Err(err) = state_task
                            .ntfy()
                            .job_complete(
                                if kind == PlanKind::Landing {
                                    "landing analysis"
                                } else {
                                    "archive dedup analysis"
                                },
                                &format!(
                                    "{} finished with no candidates ({})",
                                    plan.batch_id,
                                    plan.warnings.last().cloned().unwrap_or_default()
                                ),
                                link.as_deref(),
                            )
                            .await
                        {
                            warn!(error = %err, "ntfy notification failed");
                        }
                    }
                } else if ntfy.notifications.ntfy.notify_on_approval_required {
                    if let Err(err) = state_task
                        .ntfy()
                        .approval_required(
                            &plan.batch_id,
                            plan.items.len(),
                            plan.summary.low_confidence_clusters,
                            link.as_deref(),
                        )
                        .await
                    {
                        warn!(error = %err, "ntfy notification failed");
                    }
                }
            }
            Err(err) => {
                if cancel.is_cancelled() {
                    info!(job = %job_id, "analysis cancelled by user");
                    state_task.jobs.cancelled(&job_id, "analysis cancelled");
                    return;
                }
                error!(job = %job_id, error = %format!("{err:#}"), "analysis failed");
                state_task.jobs.fail(&job_id, format!("{err:#}"));
                if state_task.config().notifications.ntfy.notify_on_failure {
                    let _ = state_task
                        .ntfy()
                        .job_failed(
                            if kind == PlanKind::Landing {
                                "landing analysis"
                            } else {
                                "archive dedup analysis"
                            },
                            &format!("{err:#}"),
                        )
                        .await;
                }
            }
        }
    });
    Ok(job)
}

pub async fn list_jobs(State(state): State<Arc<AppState>>) -> Json<Vec<JobRecord>> {
    Json(state.jobs.list())
}

pub async fn get_job(
    State(state): State<Arc<AppState>>,
    AxumPath(job_id): AxumPath<String>,
) -> ApiResult<Json<JobRecord>> {
    state
        .jobs
        .get(&job_id)
        .map(Json)
        .ok_or_else(|| ApiError::not_found("job not found"))
}

// ---------------------------------------------------------------------------
// Plans / approvals
// ---------------------------------------------------------------------------

pub async fn list_plans(State(state): State<Arc<AppState>>) -> ApiResult<Json<serde_json::Value>> {
    let plans = state.engine().state.list_plans()?;
    Ok(Json(json!({"plans": plans})))
}

fn load_plan(state: &AppState, batch_id: &str) -> ApiResult<AnalysisPlan> {
    state
        .engine()
        .state
        .load_plan(batch_id)
        .map_err(|err| ApiError::not_found(format!("plan {batch_id} not found: {err:#}")))
}

pub async fn get_plan(
    State(state): State<Arc<AppState>>,
    AxumPath(batch_id): AxumPath<String>,
) -> ApiResult<Json<AnalysisPlan>> {
    Ok(Json(load_plan(&state, &batch_id)?))
}

#[derive(Debug, Deserialize, Default)]
pub struct ItemPatchBody {
    #[serde(default)]
    pub decision: Option<Decision>,
    #[serde(default)]
    pub overrides: Option<ItemOverrides>,
    #[serde(default)]
    pub transfer_mode: Option<TransferMode>,
}

pub async fn patch_item(
    State(state): State<Arc<AppState>>,
    AxumPath((batch_id, item_id)): AxumPath<(String, String)>,
    Json(body): Json<ItemPatchBody>,
) -> ApiResult<Json<AnalysisPlan>> {
    let _guard = state.plan_lock.lock().await;
    let mut plan = load_plan(&state, &batch_id)?;
    if plan.status != PlanStatus::Draft {
        return Err(ApiError::conflict(format!(
            "plan is {:?}; item edits require draft",
            plan.status
        )));
    }
    state
        .engine()
        .patch_item(
            &mut plan,
            &item_id,
            body.decision,
            body.overrides,
            body.transfer_mode,
        )
        .map_err(|err| ApiError::bad_request(format!("{err:#}")))?;
    let updated = load_plan(&state, &batch_id)?;
    Ok(Json(updated))
}

#[derive(Debug, Deserialize)]
pub struct BulkItemBody {
    pub item_ids: Vec<String>,
    pub decision: Decision,
}

pub async fn patch_items_bulk(
    State(state): State<Arc<AppState>>,
    AxumPath(batch_id): AxumPath<String>,
    Json(body): Json<BulkItemBody>,
) -> ApiResult<Json<AnalysisPlan>> {
    let _guard = state.plan_lock.lock().await;
    let mut plan = load_plan(&state, &batch_id)?;
    if plan.status != PlanStatus::Draft {
        return Err(ApiError::conflict(format!(
            "plan is {:?}; bulk item edits require draft",
            plan.status
        )));
    }
    state
        .engine()
        .patch_items_bulk(&mut plan, &body.item_ids, body.decision)
        .map_err(|err| ApiError::bad_request(format!("{err:#}")))?;
    let updated = load_plan(&state, &batch_id)?;
    Ok(Json(updated))
}

#[derive(Debug, Deserialize, Default)]
pub struct ClusterPatchBody {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub decision: Option<Decision>,
    #[serde(default)]
    pub transfer_mode: Option<TransferMode>,
}

pub async fn patch_cluster(
    State(state): State<Arc<AppState>>,
    AxumPath((batch_id, cluster_id)): AxumPath<(String, String)>,
    Json(body): Json<ClusterPatchBody>,
) -> ApiResult<Json<AnalysisPlan>> {
    let _guard = state.plan_lock.lock().await;
    let mut plan = load_plan(&state, &batch_id)?;
    if plan.status != PlanStatus::Draft {
        return Err(ApiError::conflict(format!(
            "plan is {:?}; cluster edits require draft",
            plan.status
        )));
    }
    state
        .engine()
        .patch_cluster(
            &mut plan,
            &cluster_id,
            body.label,
            body.decision,
            body.transfer_mode,
        )
        .map_err(|err| ApiError::bad_request(format!("{err:#}")))?;
    let updated = load_plan(&state, &batch_id)?;
    Ok(Json(updated))
}

#[derive(Debug, Deserialize, Default)]
pub struct ApproveBody {
    #[serde(default)]
    pub approve_pending: bool,
}

pub async fn approve_plan(
    State(state): State<Arc<AppState>>,
    AxumPath(batch_id): AxumPath<String>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<ApproveBody>,
) -> ApiResult<Json<AnalysisPlan>> {
    let _guard = state.plan_lock.lock().await;
    let mut plan = load_plan(&state, &batch_id)?;
    if plan.status != PlanStatus::Draft {
        return Err(ApiError::conflict(format!(
            "plan is {:?}, expected draft",
            plan.status
        )));
    }
    if body.approve_pending {
        let now = Utc::now();
        for item in plan.items.iter_mut().filter(|i| i.decision.is_pending()) {
            item.decision = Decision::Approved;
            item.approved_at = Some(now);
        }
        plan.recompute_summary();
    }
    state
        .engine()
        .approve_plan(&mut plan, Some(&user.username))
        .map_err(|err| ApiError::bad_request(format!("{err:#}")))?;
    let updated = load_plan(&state, &batch_id)?;
    Ok(Json(updated))
}

pub async fn decline_plan(
    State(state): State<Arc<AppState>>,
    AxumPath(batch_id): AxumPath<String>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<AnalysisPlan>> {
    let _guard = state.plan_lock.lock().await;
    let mut plan = load_plan(&state, &batch_id)?;
    if plan.status != PlanStatus::Draft {
        return Err(ApiError::conflict(format!(
            "plan is {:?}, expected draft",
            plan.status
        )));
    }
    state
        .engine()
        .decline_plan(&mut plan, Some(&user.username))
        .map_err(|err| ApiError::bad_request(format!("{err:#}")))?;
    let updated = load_plan(&state, &batch_id)?;
    Ok(Json(updated))
}

pub async fn reopen_plan(
    State(state): State<Arc<AppState>>,
    AxumPath(batch_id): AxumPath<String>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<AnalysisPlan>> {
    let _guard = state.plan_lock.lock().await;
    let mut plan = load_plan(&state, &batch_id)?;
    if plan.status != PlanStatus::Declined {
        return Err(ApiError::conflict(format!(
            "plan is {:?}, expected declined",
            plan.status
        )));
    }
    active_job_guard(&state)?;
    active_run_guard(&state)?;
    state
        .engine()
        .reopen_plan(&mut plan, Some(&user.username))
        .map_err(|err| ApiError::bad_request(format!("{err:#}")))?;
    let updated = load_plan(&state, &batch_id)?;
    Ok(Json(updated))
}

#[derive(Debug, Deserialize, Default)]
pub struct ExecuteBody {
    #[serde(default)]
    pub mode: Option<TransferMode>,
    #[serde(default)]
    pub dry_run: bool,
}

pub async fn execute_plan(
    State(state): State<Arc<AppState>>,
    AxumPath(batch_id): AxumPath<String>,
    Json(body): Json<ExecuteBody>,
) -> ApiResult<Json<JobRecord>> {
    let _guard = state.plan_lock.lock().await;
    active_job_guard(&state)?;
    let plan = load_plan(&state, &batch_id)?;
    if !plan.status.can_execute() {
        return Err(ApiError::conflict(format!(
            "approval gate: plan is {:?}, expected approved",
            plan.status
        )));
    }
    if state.engine().state.run_exists(&batch_id) {
        return Err(ApiError::conflict(
            "this batch already has a run record; roll it back instead of executing twice",
        ));
    }
    let job = state.jobs.create("execute", Some(&batch_id));
    let job_id = job.id.clone();
    let cancel = state.jobs.token(&job_id).unwrap_or_default();
    let state_task = Arc::clone(&state);
    let batch = batch_id.clone();
    let mode = body.mode;
    let dry_run = body.dry_run;
    tokio::spawn(async move {
        state_task.jobs.running(&job_id);
        let jobs = state_task.jobs.clone();
        let id = job_id.clone();
        let engine = state_task.engine();
        let result = engine
            .execute_with_cancel(
                &batch,
                mode,
                dry_run,
                move |progress: ExecutionProgress| jobs.progress_execution(&id, progress),
                cancel.clone(),
            )
            .await;
        match result {
            Ok(run) => {
                state_task.jobs.succeed(&job_id, Some(batch.clone()));
                let link = plan_link(&state_task, &batch);
                if state_task
                    .config()
                    .notifications
                    .ntfy
                    .notify_on_job_complete
                {
                    let _ = state_task
                        .ntfy()
                        .job_complete(
                            if dry_run {
                                "dry run"
                            } else {
                                "batch execution"
                            },
                            &format!(
                                "{}: {:?}, {} item(s), {} failure(s)",
                                batch,
                                run.status,
                                run.items.len(),
                                run.items
                                    .iter()
                                    .filter(|i| i.status
                                        == media_sorterr_core::types::RunItemStatus::Failed)
                                    .count()
                            ),
                            link.as_deref(),
                        )
                        .await;
                }
            }
            Err(err) => {
                if cancel.is_cancelled() {
                    info!(job = %job_id, "execution cancelled by user");
                    state_task.jobs.cancelled(&job_id, format!("{err:#}"));
                    return;
                }
                error!(job = %job_id, error = %format!("{err:#}"), "execution failed");
                state_task.jobs.fail(&job_id, format!("{err:#}"));
                if state_task.config().notifications.ntfy.notify_on_failure {
                    let _ = state_task
                        .ntfy()
                        .job_failed("batch execution", &format!("{err:#}"))
                        .await;
                }
            }
        }
    });
    Ok(Json(job))
}

// ---------------------------------------------------------------------------
// Run records / history
// ---------------------------------------------------------------------------

pub async fn list_runs(State(state): State<Arc<AppState>>) -> ApiResult<Json<serde_json::Value>> {
    let runs = state.engine().state.list_runs()?;
    Ok(Json(json!({"runs": runs})))
}

pub async fn get_run(
    State(state): State<Arc<AppState>>,
    AxumPath(batch_id): AxumPath<String>,
) -> ApiResult<Json<media_sorterr_core::types::RunRecord>> {
    let run =
        state.engine().state.load_run(&batch_id).map_err(|err| {
            ApiError::not_found(format!("run record {batch_id} not found: {err:#}"))
        })?;
    Ok(Json(run))
}

pub async fn rollback_batch(
    State(state): State<Arc<AppState>>,
    AxumPath(batch_id): AxumPath<String>,
) -> ApiResult<Json<JobRecord>> {
    let _guard = state.plan_lock.lock().await;
    active_job_guard(&state)?;
    state
        .engine()
        .state
        .load_run(&batch_id)
        .map_err(|err| ApiError::not_found(format!("run record {batch_id} not found: {err:#}")))?;
    let job = state.jobs.create("rollback", Some(&batch_id));
    let job_id = job.id.clone();
    let cancel = state.jobs.token(&job_id).unwrap_or_default();
    let state_task = Arc::clone(&state);
    let batch = batch_id.clone();
    tokio::spawn(async move {
        state_task.jobs.running(&job_id);
        let jobs = state_task.jobs.clone();
        let id = job_id.clone();
        let engine = state_task.engine();
        let result = engine
            .rollback_with_cancel(
                &batch,
                move |progress: ExecutionProgress| jobs.progress_execution(&id, progress),
                cancel.clone(),
            )
            .await;
        match result {
            Ok(run) => {
                state_task.jobs.succeed(&job_id, Some(batch.clone()));
                if state_task
                    .config()
                    .notifications
                    .ntfy
                    .notify_on_job_complete
                {
                    let _ = state_task
                        .ntfy()
                        .job_complete(
                            "batch rollback",
                            &format!("{}: {:?}", batch, run.status),
                            plan_link(&state_task, &batch).as_deref(),
                        )
                        .await;
                }
            }
            Err(err) => {
                if cancel.is_cancelled() {
                    info!(job = %job_id, "rollback cancelled by user");
                    state_task.jobs.cancelled(&job_id, format!("{err:#}"));
                    return;
                }
                error!(job = %job_id, error = %format!("{err:#}"), "rollback failed");
                state_task.jobs.fail(&job_id, format!("{err:#}"));
                if state_task.config().notifications.ntfy.notify_on_failure {
                    let _ = state_task
                        .ntfy()
                        .job_failed("batch rollback", &format!("{err:#}"))
                        .await;
                }
            }
        }
    });
    Ok(Json(job))
}

fn plan_link(state: &AppState, batch_id: &str) -> Option<String> {
    let config = state.config();
    config
        .server
        .public_url
        .as_ref()
        .map(|base| format!("{}/#plan={batch_id}", base.trim_end_matches('/')))
}
