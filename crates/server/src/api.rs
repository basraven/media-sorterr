use std::sync::Arc;

use axum::extract::{Extension, Path as AxumPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use media_sorterr_core::archive_structure::{detect_archive_structure, ArchiveStructureReport};
use media_sorterr_core::config::{Config, EditableSettings};
use media_sorterr_core::lock::ProcessLock;
use media_sorterr_core::settings::{
    config_with_archive_structure, prepare_settings, save_editable_settings,
};
use media_sorterr_core::storage::{
    active_run_guard, directory_has_media, media_missing_message, storage_status,
};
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
    let status = tokio::task::spawn_blocking(move || storage_status(&config))
        .await
        .map_err(|err| ApiError::internal(format!("storage check task: {err}")))?;
    Ok(Json(serde_json::to_value(status).map_err(|err| {
        ApiError::internal(format!("storage json: {err}"))
    })?))
}

pub async fn put_settings(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(settings): Json<EditableSettings>,
) -> ApiResult<Json<serde_json::Value>> {
    let _guard = state.plan_lock.lock().await;
    let _process_lock = ProcessLock::try_acquire(state.engine().state.work_root())
        .map_err(|err| ApiError::conflict(format!("{err:#}")))?;
    let current = state.config().as_ref().clone();
    let prepare_current = current.clone();
    let prepared =
        tokio::task::spawn_blocking(move || prepare_settings(&prepare_current, &settings))
            .await
            .map_err(|err| ApiError::internal(format!("settings validation task: {err}")))?
            .map_err(|err| ApiError::bad_request(format!("invalid settings: {err:#}")))?;
    // When archive_root moves and work_dir is derived from it, guard both the
    // old and new work directories before persisting or swapping the engine.
    let _next_process_lock = ProcessLock::try_acquire(&prepared.next.work_dir())
        .map_err(|err| ApiError::conflict(format!("{err:#}")))?;
    let settings_path = persist_settings(&state, &user, &current, prepared.next.clone())?;
    Ok(Json(json!({
        "settings": EditableSettings::from_config(&prepared.next),
        "applied": true,
        "saved_to": settings_path,
        "archive_structure": prepared.archive_structure,
        "archive_structure_applied": prepared.archive_structure_applied,
    })))
}

fn persist_settings(
    state: &Arc<AppState>,
    user: &AuthUser,
    current: &Config,
    next: Config,
) -> ApiResult<std::path::PathBuf> {
    let next_engine = media_sorterr_media::build_engine(next.clone())
        .map_err(|err| ApiError::bad_request(format!("settings could not be applied: {err:#}")))?;
    let next_ntfy = crate::ntfy::NtfyClient::new(&next.notifications.ntfy)
        .map_err(|err| ApiError::bad_request(format!("notification settings: {err:#}")))?;
    let settings_path = save_editable_settings(current, &next)
        .map_err(|err| ApiError::internal(format!("save settings: {err:#}")))?;
    next_engine.state.append_event(
        "settings_updated",
        None,
        json!({"saved_to": settings_path, "by": user.username}),
    )?;
    state.config.store(Arc::new(next));
    state.engine.store(Arc::new(next_engine));
    state.ntfy.store(Arc::new(next_ntfy));
    Ok(settings_path)
}

pub async fn scan_archive_structure(
    State(state): State<Arc<AppState>>,
) -> ApiResult<Json<ArchiveStructureReport>> {
    let config = state.config.load_full();
    if !config.paths.archive_root.is_dir() {
        return Err(ApiError::bad_request(format!(
            "archive folder does not exist or is not a folder: {}",
            config.paths.archive_root.display()
        )));
    }
    let root = config.paths.archive_root.clone();
    let report =
        tokio::task::spawn_blocking(move || detect_archive_structure(&root, config.as_ref()))
            .await
            .map_err(|err| ApiError::internal(format!("archive layout scan task: {err}")))?
            .map_err(|err| ApiError::bad_request(format!("archive layout scan failed: {err:#}")))?;
    Ok(Json(report))
}

pub async fn apply_archive_structure(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<serde_json::Value>> {
    let _guard = state.plan_lock.lock().await;
    let _process_lock = ProcessLock::try_acquire(state.engine().state.work_root())
        .map_err(|err| ApiError::conflict(format!("{err:#}")))?;
    let current = state.config().as_ref().clone();
    if !current.paths.archive_root.is_dir() {
        return Err(ApiError::bad_request(format!(
            "archive folder does not exist or is not a folder: {}",
            current.paths.archive_root.display()
        )));
    }
    let root = current.paths.archive_root.clone();
    let detect_config = current.clone();
    let mut report =
        tokio::task::spawn_blocking(move || detect_archive_structure(&root, &detect_config))
            .await
            .map_err(|err| ApiError::internal(format!("archive layout scan task: {err}")))?
            .map_err(|err| ApiError::bad_request(format!("archive layout scan failed: {err:#}")))?;
    if !report.has_folder_pattern() {
        let detail = report
            .warnings
            .first()
            .cloned()
            .unwrap_or_else(|| "no folder pattern was detected".into());
        return Err(ApiError::conflict(format!(
            "Could not detect an archive folder layout: {detail}"
        )));
    }
    let (next, changed) = config_with_archive_structure(&current, &report)
        .map_err(|err| ApiError::bad_request(format!("invalid detected settings: {err:#}")))?;
    if !changed {
        report.current_folder_template = next.folders.folder_template.clone();
        report.current_filename_template = next.folders.filename_template.clone();
        report.changes_needed = false;
        return Ok(Json(json!({
            "applied": false,
            "archive_structure_applied": false,
            "settings": EditableSettings::from_config(&current),
            "saved_to": serde_json::Value::Null,
            "archive_structure": report,
        })));
    }
    let saved_to = persist_settings(&state, &user, &current, next.clone())?;
    report.current_folder_template = next.folders.folder_template.clone();
    report.current_filename_template = next.folders.filename_template.clone();
    report.changes_needed = false;
    Ok(Json(json!({
        "applied": true,
        "archive_structure_applied": true,
        "settings": EditableSettings::from_config(&next),
        "saved_to": saved_to,
        "archive_structure": report,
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

fn active_job_guard(state: &AppState) -> ApiResult<()> {
    if state.jobs.has_active() {
        return Err(ApiError::conflict(
            "A job is already running. Wait for it to finish or cancel it first.",
        ));
    }
    Ok(())
}

fn process_mutation_lock(state: &AppState) -> ApiResult<ProcessLock> {
    ProcessLock::try_acquire(state.engine().state.work_root())
        .map_err(|err| ApiError::conflict(format!("{err:#}")))
}

async fn start_analysis(state: Arc<AppState>, kind: PlanKind) -> ApiResult<JobRecord> {
    let _guard = state.plan_lock.lock().await;
    active_job_guard(&state)?;
    active_run_guard(&state.engine().state)
        .map_err(|err| ApiError::conflict(format!("{err:#}")))?;
    let process_lock = process_mutation_lock(&state)?;
    let config = state.config.load_full();
    let target = match kind {
        PlanKind::Landing => config.paths.landing_zone.clone(),
        PlanKind::ArchiveDedup => config.paths.archive_root.clone(),
    };
    let has_media = {
        let check_config = config.clone();
        let check_target = target.clone();
        tokio::task::spawn_blocking(move || directory_has_media(&check_target, &check_config, kind))
            .await
            .map_err(|err| ApiError::internal(format!("media detection task: {err}")))?
    };
    if !has_media {
        return Err(ApiError::conflict(media_missing_message(kind, &target)));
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
        let _process_lock = process_lock;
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
    let _process_lock = process_mutation_lock(&state)?;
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
    let _process_lock = process_mutation_lock(&state)?;
    let mut plan = load_plan(&state, &batch_id)?;
    if plan.status != PlanStatus::Draft {
        return Err(ApiError::conflict(format!(
            "plan is {:?}; bulk item edits require draft",
            plan.status
        )));
    }
    let _changed = state
        .engine()
        .patch_items_bulk(&mut plan, &body.item_ids, body.decision)
        .map_err(|err| ApiError::bad_request(format!("{err:#}")))?;
    let updated = load_plan(&state, &batch_id)?;
    Ok(Json(updated))
}

fn deserialize_double_option<'de, D, T>(
    deserializer: D,
) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize, Default)]
pub struct ClusterPatchBody {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub decision: Option<Decision>,
    /// Absent leaves the mode unchanged; `null` clears the override so the
    /// cluster inherits the plan default; a value sets it.
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub transfer_mode: Option<Option<TransferMode>>,
}

pub async fn patch_cluster(
    State(state): State<Arc<AppState>>,
    AxumPath((batch_id, cluster_id)): AxumPath<(String, String)>,
    Json(body): Json<ClusterPatchBody>,
) -> ApiResult<Json<AnalysisPlan>> {
    let _guard = state.plan_lock.lock().await;
    let _process_lock = process_mutation_lock(&state)?;
    let mut plan = load_plan(&state, &batch_id)?;
    if plan.status != PlanStatus::Draft {
        return Err(ApiError::conflict(format!(
            "plan is {:?}; cluster edits require draft",
            plan.status
        )));
    }
    state
        .engine()
        .patch_cluster_with_mode(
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
    let _process_lock = process_mutation_lock(&state)?;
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
    let _process_lock = process_mutation_lock(&state)?;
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
    let _process_lock = process_mutation_lock(&state)?;
    let mut plan = load_plan(&state, &batch_id)?;
    if plan.status != PlanStatus::Declined {
        return Err(ApiError::conflict(format!(
            "plan is {:?}, expected declined",
            plan.status
        )));
    }
    active_job_guard(&state)?;
    active_run_guard(&state.engine().state)
        .map_err(|err| ApiError::conflict(format!("{err:#}")))?;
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
    let process_lock = process_mutation_lock(&state)?;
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
        let _process_lock = process_lock;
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
    let process_lock = process_mutation_lock(&state)?;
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
        let _process_lock = process_lock;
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

#[cfg(test)]
mod tests {
    use super::*;
    use media_sorterr_core::localization::Language;
    use media_sorterr_core::types::TransferMode;

    #[test]
    fn cluster_patch_body_distinguishes_unchanged_inherit_and_set() {
        let unchanged: ClusterPatchBody = serde_json::from_str("{}").unwrap();
        assert_eq!(unchanged.transfer_mode, None);

        let inherit: ClusterPatchBody = serde_json::from_str(r#"{"transfer_mode":null}"#).unwrap();
        assert_eq!(inherit.transfer_mode, Some(None));

        let set: ClusterPatchBody = serde_json::from_str(r#"{"transfer_mode":"move"}"#).unwrap();
        assert_eq!(set.transfer_mode, Some(Some(TransferMode::Move)));
    }

    #[tokio::test]
    async fn put_settings_persists_gui_settings_for_cli_processes() {
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "media-sorterr-gui-settings-test-{}-{suffix}",
            std::process::id()
        ));
        let landing = root.join("landing");
        let archive = root.join("archive");
        let work = root.join("work");
        for dir in [&landing, &archive, &work] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let config_path = root.join("media-sorterr.toml");
        let quoted =
            |path: &std::path::Path| serde_json::to_string(path.to_str().unwrap()).unwrap();
        std::fs::write(
            &config_path,
            format!(
                "[paths]\nlanding_zone = {}\narchive_root = {}\nwork_dir = {}\n\
                 create_archive_root = true\n\n[scan]\nsettle_window_secs = 0\n\
                 settle_max_wait_secs = 0\n",
                quoted(&landing),
                quoted(&archive),
                quoted(&work),
            ),
        )
        .unwrap();

        let config = Config::load(Some(&config_path)).unwrap();
        let engine = media_sorterr_media::build_engine(config.clone()).unwrap();
        let state = crate::AppState::new(config.clone(), engine).unwrap();
        let mut editable = EditableSettings::from_config(&config);
        editable.folders.folder_template = "{year}/gui-{activity}".into();
        editable.folders.filename_template = "gui-{original_name}".into();
        editable.localization.language = Language::Nl;
        editable.transfer.default_mode = TransferMode::Move;

        let Json(body) = put_settings(
            State(Arc::clone(&state)),
            Extension(AuthUser {
                username: "gui-user".into(),
                groups: vec![],
            }),
            Json(editable),
        )
        .await
        .unwrap();
        assert_eq!(body["applied"], true);
        assert_eq!(
            body["settings"]["folders"]["folder_template"],
            "{year}/gui-{activity}"
        );
        assert_eq!(
            body["settings"]["folders"]["filename_template"],
            "gui-{original_name}"
        );
        assert_eq!(body["settings"]["localization"]["language"], "nl");
        assert_eq!(body["settings"]["transfer"]["default_mode"], "move");

        let settings_path = archive.join(".media-sorterr/settings.toml");
        assert_eq!(
            body["saved_to"].as_str().unwrap(),
            settings_path.to_str().unwrap()
        );
        assert!(settings_path.is_file());

        // A fresh process (like an offline CLI invocation) loads the exact
        // settings written by the web console handler.
        let reloaded = Config::load(Some(&config_path)).unwrap();
        assert_eq!(reloaded.folders.folder_template, "{year}/gui-{activity}");
        assert_eq!(reloaded.folders.filename_template, "gui-{original_name}");
        assert_eq!(reloaded.localization.language, Language::Nl);
        assert_eq!(reloaded.transfer.default_mode, TransferMode::Move);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
