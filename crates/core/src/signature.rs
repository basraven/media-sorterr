//! Shared helpers for the compact visual scene signature.

/// Mean L1 distance between two scene signatures, normalized to 0..1.
///
/// Returns `None` when either vector is empty or the lengths differ, so callers
/// can fall back to time/GPS-only grouping instead of comparing incompatible
/// embeddings.
pub fn distance(a: &[f32], b: &[f32]) -> Option<f32> {
    if a.is_empty() || a.len() != b.len() {
        return None;
    }
    let total: f32 = a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum();
    Some((total / a.len() as f32).clamp(0.0, 1.0))
}
