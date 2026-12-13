//! Learn event labels from the folder names already present in the archive.
//!
//! The archive index used for dedupe is keyed by SHA-256 and does not know about
//! folder semantics. This module keeps a separate, bounded cache of scene
//! signatures and semantic embeddings sampled from archive folders. When a new
//! landing cluster looks like files the user already filed under `birthday party`
//! or `roof work`, the planner can suggest that label instead of a generic
//! "Evening photos".

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::config::ArchiveLearningConfig;
use crate::signature;

pub const ARCHIVE_LABEL_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveSceneSample {
    /// Relative to the archive root, so the cache survives moving the archive.
    pub relative_path: PathBuf,
    pub size_bytes: u64,
    pub modified_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signature: Vec<f32>,
    /// L2-normalized semantic embedding from an ONNX/remote backend.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embedding: Vec<f32>,
    /// Optional semantic labels from an ONNX/remote backend.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
}

impl ArchiveSceneSample {
    pub fn is_current(&self, size_bytes: u64, modified_at: DateTime<Utc>) -> bool {
        self.size_bytes == size_bytes && self.modified_at == modified_at
    }

    pub fn has_content(&self) -> bool {
        !self.signature.is_empty() || !self.embedding.is_empty() || !self.labels.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveFolderProfile {
    /// Human-readable label derived from the folder name.
    pub label: String,
    #[serde(default)]
    pub samples: Vec<ArchiveSceneSample>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveLabelIndex {
    pub schema_version: u32,
    pub updated_at: DateTime<Utc>,
    /// Keyed by archive-relative folder path, e.g. `2026/06-birthday-party`.
    #[serde(default)]
    pub folders: BTreeMap<String, ArchiveFolderProfile>,
}

impl Default for ArchiveLabelIndex {
    fn default() -> Self {
        Self {
            schema_version: ARCHIVE_LABEL_SCHEMA_VERSION,
            updated_at: Utc::now(),
            folders: BTreeMap::new(),
        }
    }
}

impl ArchiveLabelIndex {
    pub fn sample_count(&self) -> usize {
        self.folders
            .values()
            .map(|folder| folder.samples.len())
            .sum()
    }

    pub fn content_sample_count(&self) -> usize {
        self.folders
            .values()
            .flat_map(|folder| folder.samples.iter())
            .filter(|sample| sample.has_content())
            .count()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ArchiveMatchInput<'a> {
    pub signature: &'a [f32],
    pub embedding: &'a [f32],
}

impl<'a> ArchiveMatchInput<'a> {
    pub fn has_content(&self) -> bool {
        !self.signature.is_empty() || !self.embedding.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArchiveLabelSuggestion {
    pub label: String,
    /// Archive-relative folder that produced the suggestion.
    pub folder: String,
    /// Ranking score: mean similarity × coverage.
    pub score: f32,
    pub votes: usize,
    pub semantic_votes: usize,
    pub coverage: f32,
    pub avg_similarity: f32,
}

/// Turn `2026/06-birthday party` into `birthday party`. Returns `None` for
/// date-only folders, known generic labels, and the archive quarantine area.
pub fn folder_label_from_relative_dir(relative: &Path) -> Option<String> {
    let components: Vec<&str> = relative
        .components()
        .filter_map(|component| component.as_os_str().to_str())
        .filter(|component| !component.is_empty())
        .collect();
    // Walk from the leaf upward. This skips generic bucket folders such as
    // `sub`, `raw`, or `exports` and uses the named event folder above them.
    for name in components.iter().rev() {
        let stripped = strip_date_prefix(name.trim());
        let label = humanize_label(stripped);
        if label.is_empty() || is_generic_label(&label) {
            continue;
        }
        return Some(label);
    }
    None
}

fn strip_date_prefix(name: &str) -> &str {
    let bytes = name.as_bytes();
    let mut index = 0usize;
    let mut digit_groups = 0usize;
    while digit_groups < 3 {
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            break;
        }
        digit_groups += 1;
        if index < bytes.len() && matches!(bytes[index], b'-' | b'_' | b'.' | b' ') {
            index += 1;
        } else {
            break;
        }
    }
    if digit_groups == 0 {
        return name;
    }
    let rest = name[index..].trim();
    if rest.is_empty() {
        name
    } else {
        rest
    }
}

fn humanize_label(raw: &str) -> String {
    let cleaned = raw
        .trim()
        .trim_matches(|c: char| c == '-' || c == '_' || c == '.')
        .replace(['-', '_'], " ");
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty()
        || collapsed
            .split_whitespace()
            .all(|part| part.chars().all(|c| c.is_ascii_digit()))
    {
        return String::new();
    }
    let mut chars = collapsed.chars();
    match chars.next() {
        Some(first) if first.is_lowercase() => {
            format!("{}{}", first.to_uppercase(), chars.as_str())
        }
        _ => collapsed,
    }
}

/// Labels that the app itself generates or that carry no semantic signal. They
/// are ignored as training examples so archive learning does not reinforce
/// generic names.
pub fn is_generic_label(label: &str) -> bool {
    let lower = label.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    const GENERIC: &[&str] = &[
        "at home",
        "frequent spot",
        "morning",
        "daytime",
        "evening",
        "night",
        "morning photos",
        "daytime photos",
        "evening photos",
        "night photos",
        "morning video",
        "daytime video",
        "evening video",
        "night video",
        "photos",
        "video",
        "media",
        "unsorted",
        "other",
        "misc",
        "manual",
        "quarantine",
        "import",
        "inbox",
        "incoming",
        "sub",
        "raw",
        "edited",
        "export",
        "exports",
        "originals",
        "jpgs",
        "videos",
    ];
    GENERIC.contains(&lower.as_str())
        || lower.starts_with("at home -")
        || lower.starts_with("frequent spot -")
        || lower.starts_with("morning in ")
        || lower.starts_with("daytime in ")
        || lower.starts_with("evening in ")
        || lower.starts_with("night in ")
}

/// Vote for a folder label using semantic embeddings first, then scene
/// signatures as an optional fallback.
///
/// A folder earns one vote per cluster item whose closest sample meets the
/// relevant similarity threshold. Requiring coverage and a minimum number of
/// votes keeps a single lucky match from renaming a whole event.
pub fn suggest_archive_label(
    inputs: &[ArchiveMatchInput<'_>],
    index: &ArchiveLabelIndex,
    config: &ArchiveLearningConfig,
) -> Option<ArchiveLabelSuggestion> {
    let inputs: Vec<&ArchiveMatchInput<'_>> =
        inputs.iter().filter(|input| input.has_content()).collect();
    if !config.enabled || inputs.is_empty() {
        return None;
    }
    let scene_min_similarity = config.min_similarity.clamp(0.0, 1.0);
    let scene_max_distance = 1.0 - scene_min_similarity;
    let embedding_min_similarity = config.min_embedding_similarity.clamp(0.0, 1.0);
    let mut candidates = Vec::new();

    for (folder_key, folder) in &index.folders {
        if folder.samples.is_empty() || is_generic_label(&folder.label) {
            continue;
        }
        let mut votes = 0usize;
        let mut semantic_votes = 0usize;
        let mut similarity_sum = 0.0f32;
        for input in &inputs {
            let mut best_similarity = f32::NEG_INFINITY;
            let mut best_semantic = false;
            for sample in &folder.samples {
                let semantic = embedding_similarity(input.embedding, &sample.embedding)
                    .filter(|similarity| *similarity >= embedding_min_similarity);
                let scene = if semantic.is_none() && config.allow_scene_signature_fallback {
                    signature::distance(input.signature, &sample.signature)
                        .filter(|distance| *distance <= scene_max_distance)
                        .map(|distance| 1.0 - distance)
                } else {
                    None
                };
                if let Some(similarity) = semantic {
                    if similarity > best_similarity {
                        best_similarity = similarity;
                        best_semantic = true;
                    }
                } else if let Some(similarity) = scene {
                    if similarity > best_similarity {
                        best_similarity = similarity;
                        best_semantic = false;
                    }
                }
            }
            if best_similarity.is_finite() {
                votes += 1;
                if best_semantic {
                    semantic_votes += 1;
                }
                similarity_sum += best_similarity;
            }
        }
        if votes < config.min_votes.max(1) {
            continue;
        }
        let coverage = votes as f32 / inputs.len() as f32;
        if coverage < config.min_coverage {
            continue;
        }
        let avg_similarity = similarity_sum / votes as f32;
        candidates.push(ArchiveLabelSuggestion {
            label: folder.label.clone(),
            folder: folder_key.clone(),
            score: avg_similarity * coverage,
            votes,
            semantic_votes,
            coverage,
            avg_similarity,
        });
    }

    candidates.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    candidates.into_iter().next()
}

fn embedding_similarity(a: &[f32], b: &[f32]) -> Option<f32> {
    if a.is_empty() || a.len() != b.len() {
        return None;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm_a = a.iter().map(|v| v * v).sum::<f32>().sqrt();
    let norm_b = b.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm_a <= f32::EPSILON || norm_b <= f32::EPSILON {
        return None;
    }
    Some((dot / (norm_a * norm_b)).clamp(-1.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_date_and_month_prefixes() {
        assert_eq!(
            folder_label_from_relative_dir(Path::new("2026/06-birthday-party")),
            Some("Birthday party".into())
        );
        assert_eq!(
            folder_label_from_relative_dir(Path::new("2026/6-roof work")),
            Some("Roof work".into())
        );
        assert_eq!(
            folder_label_from_relative_dir(Path::new("2026/06-06-birthday")),
            Some("Birthday".into())
        );
        assert_eq!(
            folder_label_from_relative_dir(Path::new("2026/06-birthday/sub")),
            Some("Birthday".into())
        );
    }

    #[test]
    fn ignores_date_only_and_generic_folders() {
        assert_eq!(folder_label_from_relative_dir(Path::new("2026/06")), None);
        assert_eq!(
            folder_label_from_relative_dir(Path::new("2026/2026-06")),
            None
        );
        assert_eq!(
            folder_label_from_relative_dir(Path::new("2026/06-daytime-photos")),
            None
        );
        assert_eq!(
            folder_label_from_relative_dir(Path::new("2026/06-At home")),
            None
        );
    }

    fn index_with(
        folder: &str,
        label: &str,
        signatures: Vec<Vec<f32>>,
        embeddings: Vec<Vec<f32>>,
    ) -> ArchiveLabelIndex {
        let mut index = ArchiveLabelIndex::default();
        let count = signatures.len().max(embeddings.len());
        index.folders.insert(
            folder.into(),
            ArchiveFolderProfile {
                label: label.into(),
                samples: (0..count)
                    .map(|i| ArchiveSceneSample {
                        relative_path: PathBuf::from(format!("{folder}/{i}.jpg")),
                        size_bytes: 1,
                        modified_at: Utc::now(),
                        signature: signatures.get(i).cloned().unwrap_or_default(),
                        embedding: embeddings.get(i).cloned().unwrap_or_default(),
                        labels: vec![],
                    })
                    .collect(),
            },
        );
        index
    }

    fn scene_inputs(signatures: &[Vec<f32>]) -> Vec<ArchiveMatchInput<'_>> {
        signatures
            .iter()
            .map(|signature| ArchiveMatchInput {
                signature,
                embedding: &[],
            })
            .collect()
    }

    fn embedding_inputs(embeddings: &[Vec<f32>]) -> Vec<ArchiveMatchInput<'_>> {
        embeddings
            .iter()
            .map(|embedding| ArchiveMatchInput {
                signature: &[],
                embedding,
            })
            .collect()
    }

    #[test]
    fn votes_for_similar_archive_scene_with_fallback() {
        let config = ArchiveLearningConfig {
            allow_scene_signature_fallback: true,
            ..Default::default()
        };
        let index = index_with(
            "2026/06-birthday-party",
            "Birthday party",
            vec![vec![0.1; 48], vec![0.11; 48]],
            vec![],
        );
        let signatures = vec![vec![0.1; 48], vec![0.12; 48]];
        let suggestion =
            suggest_archive_label(&scene_inputs(&signatures), &index, &config).unwrap();
        assert_eq!(suggestion.label, "Birthday party");
        assert_eq!(suggestion.votes, 2);
        assert_eq!(suggestion.semantic_votes, 0);
        assert!(suggestion.avg_similarity > 0.9);
    }

    #[test]
    fn semantic_embeddings_do_not_need_scene_fallback() {
        let config = ArchiveLearningConfig::default();
        let index = index_with(
            "2026/06-birthday-party",
            "Birthday party",
            vec![],
            vec![vec![1.0, 0.0, 0.0], vec![0.99, 0.01, 0.0]],
        );
        let embeddings = vec![vec![1.0, 0.0, 0.0], vec![0.98, 0.02, 0.0]];
        let suggestion =
            suggest_archive_label(&embedding_inputs(&embeddings), &index, &config).unwrap();
        assert_eq!(suggestion.label, "Birthday party");
        assert_eq!(suggestion.semantic_votes, 2);
        assert!(!config.allow_scene_signature_fallback);
    }

    #[test]
    fn requires_enough_coverage() {
        let config = ArchiveLearningConfig {
            allow_scene_signature_fallback: true,
            ..Default::default()
        };
        let index = index_with(
            "2026/06-birthday-party",
            "Birthday party",
            vec![vec![0.1; 48], vec![0.11; 48]],
            vec![],
        );
        let signatures = vec![vec![0.1; 48], vec![0.9; 48], vec![0.9; 48], vec![0.9; 48]];
        assert!(suggest_archive_label(&scene_inputs(&signatures), &index, &config).is_none());
    }

    #[test]
    fn ignores_generic_archive_labels() {
        let config = ArchiveLearningConfig {
            allow_scene_signature_fallback: true,
            ..Default::default()
        };
        let index = index_with(
            "2026/06-daytime-photos",
            "Daytime photos",
            vec![vec![0.1; 48], vec![0.11; 48]],
            vec![],
        );
        let signatures = vec![vec![0.1; 48]];
        assert!(suggest_archive_label(&scene_inputs(&signatures), &index, &config).is_none());
    }

    #[test]
    fn scene_fallback_is_off_by_default() {
        let config = ArchiveLearningConfig::default();
        let index = index_with(
            "2026/06-birthday-party",
            "Birthday party",
            vec![vec![0.1; 48], vec![0.11; 48]],
            vec![],
        );
        let signatures = vec![vec![0.1; 48]];
        assert!(suggest_archive_label(&scene_inputs(&signatures), &index, &config).is_none());
    }
}
