use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use crate::store::atomic_write_json;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    pub size_bytes: u64,
    pub mtime: DateTime<Utc>,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettlingState {
    pub schema_version: u32,
    pub observations: BTreeMap<PathBuf, Observation>,
}

impl Default for SettlingState {
    fn default() -> Self {
        Self {
            schema_version: 1,
            observations: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettleStatus {
    /// Size and mtime have been stable for at least the configured window.
    Ready,
    /// Not yet stable; `changed` is true when this observation reset the timer.
    Pending { remaining_secs: u64, changed: bool },
}

impl SettleStatus {
    pub fn is_ready(self) -> bool {
        matches!(self, SettleStatus::Ready)
    }
}

/// Persisted partial-write guard. Call `observe` on every scan; files become
/// eligible only after `size` + `mtime` are unchanged for `window`.
#[derive(Debug)]
pub struct SettlingGuard {
    path: PathBuf,
    window: Duration,
    state: SettlingState,
    dirty: bool,
}

impl SettlingGuard {
    pub fn load(path: impl Into<PathBuf>, window: Duration) -> Result<Self> {
        let path = path.into();
        let state = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<SettlingState>(&bytes) {
                Ok(state) => state,
                Err(err) => {
                    tracing::warn!(path = %path.display(), error = %err, "ignoring corrupt settling state");
                    SettlingState::default()
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => SettlingState::default(),
            Err(err) => {
                return Err(err).with_context(|| format!("read {}", path.display()));
            }
        };
        Ok(Self {
            path,
            window,
            state,
            dirty: false,
        })
    }

    pub fn window(&self) -> Duration {
        self.window
    }

    pub fn observe(
        &mut self,
        path: &Path,
        size_bytes: u64,
        mtime: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> SettleStatus {
        if self.window.is_zero() {
            if size_bytes > 0 {
                return SettleStatus::Ready;
            }
            return SettleStatus::Pending {
                remaining_secs: 0,
                changed: false,
            };
        }
        let observation = self.state.observations.get(path);
        match observation {
            Some(obs) if obs.size_bytes == size_bytes && obs.mtime == mtime => {
                let elapsed = (now - obs.first_seen).num_seconds().max(0) as u64;
                let window_secs = self.window.as_secs();
                if let Some(entry) = self.state.observations.get_mut(path) {
                    if entry.last_seen != now {
                        entry.last_seen = now;
                        self.dirty = true;
                    }
                }
                if elapsed >= window_secs {
                    SettleStatus::Ready
                } else {
                    SettleStatus::Pending {
                        remaining_secs: window_secs.saturating_sub(elapsed),
                        changed: false,
                    }
                }
            }
            _ => {
                self.state.observations.insert(
                    path.to_path_buf(),
                    Observation {
                        size_bytes,
                        mtime,
                        first_seen: now,
                        last_seen: now,
                    },
                );
                self.dirty = true;
                SettleStatus::Pending {
                    remaining_secs: self.window.as_secs(),
                    changed: true,
                }
            }
        }
    }

    /// Drop observations for files that no longer exist in the landing zone.
    pub fn retain_paths(&mut self, seen: &HashSet<PathBuf>) {
        let before = self.state.observations.len();
        self.state
            .observations
            .retain(|path, _| seen.contains(path));
        if self.state.observations.len() != before {
            self.dirty = true;
        }
    }

    /// Forget observations older than `max_age` (default caller: 30 days).
    pub fn prune_older_than(&mut self, now: DateTime<Utc>, max_age: Duration) {
        let cutoff = now - chrono::Duration::from_std(max_age).unwrap_or_default();
        let before = self.state.observations.len();
        self.state
            .observations
            .retain(|_, obs| obs.last_seen >= cutoff);
        if self.state.observations.len() != before {
            self.dirty = true;
        }
    }

    pub fn observation(&self, path: &Path) -> Option<&Observation> {
        self.state.observations.get(path)
    }

    pub fn save_if_dirty(&mut self) -> Result<()> {
        if self.dirty {
            atomic_write_json(&self.path, &self.state)
                .with_context(|| format!("save {}", self.path.display()))?;
            self.dirty = false;
        }
        Ok(())
    }

    pub fn save(&mut self) -> Result<()> {
        self.dirty = true;
        self.save_if_dirty()
    }
}

pub fn system_time_to_utc(time: std::time::SystemTime) -> DateTime<Utc> {
    let duration = time
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    Utc.timestamp_opt(duration.as_secs() as i64, duration.subsec_nanos())
        .single()
        .unwrap_or_else(Utc::now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(secs: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000 + secs, 0).unwrap()
    }

    #[test]
    fn zero_window_is_immediately_ready() {
        let dir = tempfile::tempdir().unwrap();
        let mut guard =
            SettlingGuard::load(dir.path().join("obs.json"), Duration::from_secs(0)).unwrap();
        let status = guard.observe(Path::new("/x.jpg"), 5, t(0), t(0));
        assert!(status.is_ready());
    }

    #[test]
    fn waits_for_window_and_resets_on_change() {
        let dir = tempfile::tempdir().unwrap();
        let mut guard =
            SettlingGuard::load(dir.path().join("obs.json"), Duration::from_secs(10)).unwrap();
        let p = Path::new("/x.jpg");
        assert!(matches!(
            guard.observe(p, 5, t(0), t(0)),
            SettleStatus::Pending {
                remaining_secs: 10,
                changed: true
            }
        ));
        assert!(matches!(
            guard.observe(p, 5, t(0), t(4)),
            SettleStatus::Pending {
                remaining_secs: 6,
                changed: false
            }
        ));
        assert!(guard.observe(p, 5, t(0), t(11)).is_ready());
        // A size change resets the timer.
        assert!(matches!(
            guard.observe(p, 6, t(0), t(12)),
            SettleStatus::Pending {
                remaining_secs: 10,
                changed: true
            }
        ));
    }

    #[test]
    fn persists_and_prunes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("obs.json");
        {
            let mut guard = SettlingGuard::load(&path, Duration::from_secs(1)).unwrap();
            guard.observe(Path::new("/x.jpg"), 1, t(0), t(0));
            guard.observe(Path::new("/y.jpg"), 1, t(0), t(0));
            guard.save().unwrap();
        }
        let mut guard = SettlingGuard::load(&path, Duration::from_secs(1)).unwrap();
        assert!(guard.observation(Path::new("/x.jpg")).is_some());
        let mut seen = HashSet::new();
        seen.insert(PathBuf::from("/x.jpg"));
        guard.retain_paths(&seen);
        guard.save().unwrap();
        let guard = SettlingGuard::load(&path, Duration::from_secs(1)).unwrap();
        assert!(guard.observation(Path::new("/y.jpg")).is_none());
    }
}
