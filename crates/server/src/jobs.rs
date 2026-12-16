use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use media_sorterr_core::types::{AnalysisProgress, ExecutionProgress};
use media_sorterr_core::CancelToken;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl JobStatus {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            JobStatus::Succeeded | JobStatus::Failed | JobStatus::Cancelled
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobEvent {
    pub at: DateTime<Utc>,
    pub stage: String,
    pub done: usize,
    pub total: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRecord {
    pub id: String,
    pub kind: String,
    pub status: JobStatus,
    pub stage: String,
    pub done: usize,
    pub total: usize,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<DateTime<Utc>>,
    pub discovered: Vec<String>,
    pub events: Vec<JobEvent>,
}

/// In-process job registry. Run records are durable; draft plans and progress
/// display are not.
#[derive(Debug, Default)]
pub struct JobManager {
    jobs: RwLock<BTreeMap<String, JobRecord>>,
    cancels: RwLock<BTreeMap<String, CancelToken>>,
}

impl JobManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn create(&self, kind: &str, plan_id: Option<&str>) -> JobRecord {
        let now = Utc::now();
        let record = JobRecord {
            id: format!(
                "job-{}-{}",
                now.format("%Y%m%dT%H%M%SZ"),
                &Uuid::new_v4().simple().to_string()[..8]
            ),
            kind: kind.to_string(),
            status: JobStatus::Queued,
            stage: "queued".into(),
            done: 0,
            total: 0,
            message: "queued".into(),
            plan_id: plan_id.map(str::to_string),
            error: None,
            created_at: now,
            started_at: None,
            finished_at: None,
            discovered: Vec::new(),
            events: Vec::new(),
        };
        self.jobs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(record.id.clone(), record.clone());
        self.cancels
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(record.id.clone(), CancelToken::new());
        record
    }

    /// Cancellation flag for a job, if it is still tracked.
    pub fn token(&self, id: &str) -> Option<CancelToken> {
        self.cancels
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
    }

    /// Request cancellation. Returns `None` when the job is unknown or already
    /// finished; the engine observes the flag between files/stages.
    pub fn cancel_request(&self, id: &str) -> Option<JobRecord> {
        let token = self.token(id)?;
        let job = self.get(id)?;
        if job.status.is_terminal() {
            return None;
        }
        token.cancel();
        self.update(id, |job| {
            job.message = "cancelling - finishing the current step".into();
            push_event(job, "cancel requested");
        });
        self.get(id)
    }

    pub fn cancelled(&self, id: &str, message: impl Into<String>) {
        self.update(id, |job| {
            let message = message.into();
            job.status = JobStatus::Cancelled;
            job.stage = "cancelled".into();
            job.message = message.clone();
            job.error = None;
            job.finished_at = Some(Utc::now());
            push_event(job, &message);
        });
    }

    pub fn list(&self) -> Vec<JobRecord> {
        let mut jobs: Vec<_> = self
            .jobs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        jobs.sort_by_key(|p| std::cmp::Reverse(p.created_at));
        jobs
    }

    pub fn get(&self, id: &str) -> Option<JobRecord> {
        self.jobs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
    }

    /// True while any tracked job is queued or running.
    pub fn has_active(&self) -> bool {
        self.jobs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|job| !job.status.is_terminal())
    }

    pub fn running(&self, id: &str) {
        self.update(id, |job| {
            job.status = JobStatus::Running;
            job.started_at = Some(Utc::now());
            job.stage = "starting".into();
            job.message = "running".into();
        });
    }

    pub fn progress_analysis(&self, id: &str, progress: AnalysisProgress) {
        self.update(id, |job| {
            job.stage = progress.stage.as_str().to_string();
            job.done = progress.done;
            job.total = progress.total;
            job.message = progress.message.clone();
            for path in progress.discovered.iter().rev() {
                if !job.discovered.contains(path) {
                    job.discovered.insert(0, path.clone());
                }
            }
            job.discovered.truncate(40);
            let message = job.message.clone();
            push_event(job, &message);
        });
    }

    pub fn progress_execution(&self, id: &str, progress: ExecutionProgress) {
        self.update(id, |job| {
            job.stage = "executing".into();
            job.done = progress.done;
            job.total = progress.total;
            job.message = progress.message.clone();
            if let Some(source) = &progress.current_source {
                let text = source.display().to_string();
                if job.discovered.first() != Some(&text) {
                    job.discovered.insert(0, text);
                    job.discovered.truncate(40);
                }
            }
            let message = job.message.clone();
            push_event(job, &message);
        });
    }

    pub fn succeed(&self, id: &str, plan_id: Option<String>) {
        self.update(id, |job| {
            job.status = JobStatus::Succeeded;
            job.stage = "done".into();
            job.message = "completed".into();
            job.finished_at = Some(Utc::now());
            if plan_id.is_some() {
                job.plan_id = plan_id;
            }
            push_event(job, "completed");
        });
    }

    pub fn fail(&self, id: &str, error: impl Into<String>) {
        self.update(id, |job| {
            let error = error.into();
            job.status = JobStatus::Failed;
            job.stage = "failed".into();
            job.message = error.clone();
            job.error = Some(error);
            job.finished_at = Some(Utc::now());
            push_event(job, "failed");
        });
    }

    fn update(&self, id: &str, f: impl FnOnce(&mut JobRecord)) {
        if let Some(job) = self
            .jobs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(id)
        {
            f(job);
        }
    }
}

fn push_event(job: &mut JobRecord, message: &str) {
    job.events.push(JobEvent {
        at: Utc::now(),
        stage: job.stage.clone(),
        done: job.done,
        total: job.total,
        message: message.to_string(),
    });
    let excess = job.events.len().saturating_sub(100);
    if excess > 0 {
        job.events.drain(0..excess);
    }
}

#[allow(dead_code)]
fn assert_send_sync() {
    fn check<T: Send + Sync>() {}
    check::<Arc<JobManager>>();
}
