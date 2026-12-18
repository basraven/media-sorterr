use std::net::SocketAddr;
use std::sync::Arc;

use arc_swap::ArcSwap;

use anyhow::{Context, Result};
use axum::extract::DefaultBodyLimit;
use axum::routing::{get, patch, post};
use axum::{middleware, Router};
use chrono::{DateTime, Utc};
use media_sorterr_core::config::Config;
use media_sorterr_core::planner::Engine;
use tokio::net::TcpListener;
use tracing::info;

pub mod api;
pub mod auth;
pub mod files;
pub mod jobs;
pub mod ntfy;

use jobs::JobManager;
use ntfy::NtfyClient;

#[derive(Clone)]
pub struct AppState {
    /// Hot-swappable effective configuration. The settings API replaces the
    /// config and rebuilt engine atomically; in-flight jobs keep their snapshot.
    pub config: Arc<ArcSwap<Config>>,
    pub engine: Arc<ArcSwap<Engine>>,
    pub jobs: Arc<JobManager>,
    pub ntfy: Arc<ArcSwap<NtfyClient>>,
    pub started_at: DateTime<Utc>,
    pub plan_lock: Arc<tokio::sync::Mutex<()>>,
}

impl AppState {
    pub fn config(&self) -> arc_swap::Guard<Arc<Config>> {
        self.config.load()
    }

    pub fn engine(&self) -> Arc<Engine> {
        self.engine.load_full()
    }

    pub fn ntfy(&self) -> Arc<NtfyClient> {
        self.ntfy.load_full()
    }
}

impl AppState {
    pub fn new(config: Config, engine: Engine) -> Result<Arc<Self>> {
        let ntfy = NtfyClient::new(&config.notifications.ntfy)?;
        Ok(Arc::new(Self {
            config: Arc::new(ArcSwap::from_pointee(config)),
            engine: Arc::new(ArcSwap::from_pointee(engine)),
            jobs: Arc::new(JobManager::new()),
            ntfy: Arc::new(ArcSwap::from_pointee(ntfy)),
            started_at: Utc::now(),
            plan_lock: Arc::new(tokio::sync::Mutex::new(())),
        }))
    }
}

pub async fn serve(config: Config) -> Result<()> {
    let engine = media_sorterr_media::build_engine(config.clone())?;
    let state = AppState::new(config.clone(), engine)?;
    let app = router(state);
    let listener = TcpListener::bind(&config.server.bind)
        .await
        .with_context(|| format!("bind {}", config.server.bind))?;
    info!(
        bind = %config.server.bind,
        landing = %config.paths.landing_zone.display(),
        archive = %config.paths.archive_root.display(),
        auth = ?config.auth.mode,
        "media-sorterr listening"
    );
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .context("axum server")?;
    Ok(())
}

pub fn router(state: Arc<AppState>) -> Router {
    let protected = Router::new()
        .route("/", get(files::index))
        .route("/assets/{*path}", get(files::asset))
        .route("/api/health", get(api::health))
        .route("/api/config", get(api::get_config))
        .route(
            "/api/settings",
            get(api::get_settings).put(api::put_settings),
        )
        .route("/api/storage", get(api::get_storage))
        .route(
            "/api/archive-structure/scan",
            post(api::scan_archive_structure),
        )
        .route(
            "/api/archive-structure/apply",
            post(api::apply_archive_structure),
        )
        .route("/api/whoami", get(api::whoami))
        .route("/api/directories", get(files::directories))
        .route("/api/analyze", post(api::analyze_landing))
        .route("/api/analyze-archive", post(api::analyze_archive))
        .route("/api/jobs", get(api::list_jobs))
        .route("/api/jobs/{job_id}", get(api::get_job))
        .route("/api/jobs/{job_id}/cancel", post(api::cancel_job))
        .route("/api/plans", get(api::list_plans))
        .route("/api/plans/{batch_id}", get(api::get_plan))
        .route(
            "/api/plans/{batch_id}/items/{item_id}",
            patch(api::patch_item),
        )
        .route(
            "/api/plans/{batch_id}/items/bulk",
            post(api::patch_items_bulk),
        )
        .route(
            "/api/plans/{batch_id}/clusters/{cluster_id}",
            patch(api::patch_cluster),
        )
        .route("/api/plans/{batch_id}/approve", post(api::approve_plan))
        .route("/api/plans/{batch_id}/decline", post(api::decline_plan))
        .route("/api/plans/{batch_id}/reopen", post(api::reopen_plan))
        .route("/api/plans/{batch_id}/execute", post(api::execute_plan))
        .route("/api/runs", get(api::list_runs))
        .route("/api/runs/{batch_id}", get(api::get_run))
        .route("/api/runs/{batch_id}/rollback", post(api::rollback_batch))
        .route("/api/preview", get(files::preview))
        .route("/api/thumbnail", get(files::thumbnail))
        .route("/api/browse", get(files::browse))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ))
        .layer(DefaultBodyLimit::max(state.config().server.max_body_bytes));

    Router::new()
        .route("/healthz", get(api::healthz))
        .merge(protected)
        .with_state(state)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    info!("shutdown signal received");
}
