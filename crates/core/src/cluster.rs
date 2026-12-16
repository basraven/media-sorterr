use std::collections::{BTreeMap, BTreeSet};

use chrono::{Datelike, NaiveDateTime, Timelike};

use crate::config::ClusteringConfig;
use crate::localization::{localize, qualifier, time_media_label, time_phrase, Language};
use crate::types::{Cluster, GeoPoint, InferredValue, MediaKind, Place, ValueSource, VisualLabel};

#[derive(Debug, Clone)]
pub struct ClusterMember {
    /// Monotonic index after sorting by capture time.
    pub time: NaiveDateTime,
    pub gps: Option<GeoPoint>,
    pub kind: MediaKind,
    pub time_is_observed: bool,
    pub visual_labels: Vec<VisualLabel>,
    pub visual_confidence: f32,
    /// Compact scene signature from the visual analysis backend, when available.
    pub visual_signature: Option<Vec<f32>>,
    /// L2-normalized semantic embedding from an ONNX/remote backend, if available.
    pub semantic_embedding: Option<Vec<f32>>,
}

/// One event-sized group plus a human-readable explanation of why it starts
/// where it does. The note is surfaced in the review UI so a surprising group
/// can be traced back to a time gap, a GPS jump, or a visual scene change.
#[derive(Debug, Clone)]
pub struct ClusterGroup {
    pub indices: Vec<usize>,
    pub boundary_note: Option<String>,
}

/// Assign sorted members to events. The time/GPS rules remain the hard
/// boundaries; inside a session, a compact scene signature splits bursts when
/// the content changes. Two deliberate safety valves keep the result from
/// fragmenting: very short gaps never split on vision alone, and a nearly
/// unchanged scene may bridge a longer gap.
pub fn cluster_members(members: &[ClusterMember], config: &ClusteringConfig) -> Vec<ClusterGroup> {
    if members.is_empty() {
        return Vec::new();
    }
    let max_gap_secs = (config.gap_hours * 3600.0).round().max(1.0) as i64;
    let event_gap_secs = (config.event_gap_minutes * 60.0).round().max(1.0) as i64;
    let visual_min_gap_secs = config.visual_min_gap_seconds.max(0);
    let mut groups: Vec<ClusterGroup> = vec![ClusterGroup {
        indices: vec![0],
        boundary_note: None,
    }];
    let mut last_gps: Option<GeoPoint> = members[0].gps;

    for i in 1..members.len() {
        let previous = &members[i - 1];
        let current = &members[i];
        let gap = (current.time - previous.time).num_seconds();
        let spatial_jump = match (last_gps, current.gps) {
            (Some(a), Some(b)) if config.spatial_split_km > 0.0 => {
                let d = a.distance_km(&b);
                if d > config.spatial_split_km {
                    Some(d)
                } else {
                    None
                }
            }
            _ => None,
        };
        let visual = member_distance(previous, current);
        let bridge = config.visual_grouping
            && gap > event_gap_secs
            && visual
                .map(|distance| distance.distance <= distance.bridge_threshold(config))
                .unwrap_or(false);

        let boundary = if gap > max_gap_secs {
            Some(format!(
                "new session: {:.1} h since the previous item",
                gap as f64 / 3600.0
            ))
        } else if let Some(distance_km) = spatial_jump {
            Some(format!("moved {distance_km:.1} km since the previous item"))
        } else if gap > event_gap_secs && !bridge {
            Some(format!(
                "{:.0} min gap since the previous item",
                gap as f64 / 60.0
            ))
        } else if config.visual_grouping
            && gap >= visual_min_gap_secs
            && visual
                .map(|distance| distance.distance > distance.split_threshold(config))
                .unwrap_or(false)
        {
            let distance = visual.unwrap();
            Some(format!(
                "{} after {:.0} min (distance {:.2})",
                distance.kind.note(),
                gap as f64 / 60.0,
                distance.distance
            ))
        } else {
            None
        };

        if let Some(note) = boundary {
            groups.push(ClusterGroup {
                indices: vec![i],
                boundary_note: Some(note),
            });
            last_gps = current.gps;
        } else {
            groups.last_mut().unwrap().indices.push(i);
            if current.gps.is_some() {
                last_gps = current.gps;
            }
        }
    }
    groups
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DistanceKind {
    Semantic,
    Scene,
}

impl DistanceKind {
    fn note(self) -> &'static str {
        match self {
            DistanceKind::Semantic => "semantic scene change",
            DistanceKind::Scene => "visual scene change",
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct MemberDistance {
    kind: DistanceKind,
    distance: f32,
}

impl MemberDistance {
    fn split_threshold(self, config: &ClusteringConfig) -> f32 {
        match self.kind {
            DistanceKind::Semantic => config.semantic_split_threshold,
            DistanceKind::Scene => config.visual_split_threshold,
        }
    }

    fn bridge_threshold(self, config: &ClusteringConfig) -> f32 {
        match self.kind {
            DistanceKind::Semantic => config.semantic_bridge_threshold,
            DistanceKind::Scene => {
                if config.visual_bridge_threshold <= 0.0 {
                    -1.0
                } else {
                    config.visual_bridge_threshold
                }
            }
        }
    }
}

fn member_distance(a: &ClusterMember, b: &ClusterMember) -> Option<MemberDistance> {
    if let (Some(a), Some(b)) = (
        a.semantic_embedding.as_deref(),
        b.semantic_embedding.as_deref(),
    ) {
        if let Some(distance) = embedding_distance(a, b) {
            return Some(MemberDistance {
                kind: DistanceKind::Semantic,
                distance,
            });
        }
    }
    crate::signature::distance(
        a.visual_signature.as_deref()?,
        b.visual_signature.as_deref()?,
    )
    .map(|distance| MemberDistance {
        kind: DistanceKind::Scene,
        distance,
    })
}

fn embedding_distance(a: &[f32], b: &[f32]) -> Option<f32> {
    if a.is_empty() || a.len() != b.len() {
        return None;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm_a = a.iter().map(|v| v * v).sum::<f32>().sqrt();
    let norm_b = b.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm_a <= f32::EPSILON || norm_b <= f32::EPSILON {
        return None;
    }
    Some((1.0 - dot / (norm_a * norm_b)).clamp(0.0, 2.0))
}

/// 0..1 confidence in the grouping itself (not the activity name).
pub fn cluster_confidence(
    members: &[ClusterMember],
    start: Option<NaiveDateTime>,
    end: Option<NaiveDateTime>,
    config: &ClusteringConfig,
) -> f32 {
    if members.is_empty() {
        return 0.0;
    }
    let observed_time =
        members.iter().filter(|m| m.time_is_observed).count() as f32 / members.len() as f32;
    let gps = members.iter().filter(|m| m.gps.is_some()).count() as f32 / members.len() as f32;
    let tightness = match (start, end) {
        (Some(s), Some(e)) => {
            let span_hours = (e - s).num_seconds().max(0) as f32 / 3600.0;
            let ratio = (span_hours / config.gap_hours.max(0.1) as f32).clamp(0.0, 1.0);
            (1.0 - ratio).clamp(0.0, 1.0)
        }
        _ => 0.0,
    };
    let visual = members.iter().map(|m| m.visual_confidence).sum::<f32>() / members.len() as f32;
    let size_factor = if members.len() >= config.min_cluster_size_for_confidence {
        1.0
    } else {
        0.6 + 0.4 * (members.len() as f32 / config.min_cluster_size_for_confidence.max(1) as f32)
    };
    (0.40 * observed_time + 0.20 * gps + 0.20 * tightness + 0.10 * visual + 0.10 * size_factor)
        .clamp(0.0, 1.0)
}

/// Infer a human-readable activity label from OSM place category (best), visual
/// evidence, then time of day. A place suffix adds "where" without pretending the
/// heuristics know more than they do. The evidence is preserved in `note`.
pub fn infer_activity(
    members: &[ClusterMember],
    start: Option<NaiveDateTime>,
    _config: &ClusteringConfig,
    place: Option<&Place>,
    language: Language,
) -> InferredValue<String> {
    let labels = aggregate_labels(members);
    let top_label = labels.first().map(|(label, score)| (label.clone(), *score));
    let start_hour = start.map(|t| t.hour()).unwrap_or(12);
    let weekend = start.map(is_weekend).unwrap_or(false);
    let video_ratio = if members.is_empty() {
        0.0
    } else {
        members
            .iter()
            .filter(|m| m.kind == MediaKind::Video)
            .count() as f32
            / members.len() as f32
    };
    let base_location = location_suffix(place, false);

    if let Some(place) = place {
        if let Some((activity, confidence, kind)) = category_activity(place) {
            let feature_ok = !matches!(kind, "street");
            let location = location_suffix(Some(place), feature_ok);
            let mut note = format!(
                "OpenStreetMap {kind} near {}; {} media",
                place
                    .feature
                    .as_deref()
                    .or(place.city.as_deref())
                    .or(location.as_deref())
                    .unwrap_or("the cluster centroid"),
                members.len()
            );
            if video_ratio > 0.0 {
                note.push_str(&format!(", {:.0}% video", video_ratio * 100.0));
            }
            return InferredValue {
                value: Some(attach_location(
                    &localize(language, activity),
                    location.as_deref(),
                )),
                source: ValueSource::ReverseGeocode,
                confidence,
                note: Some(note),
            };
        }
    }

    if let Some((label, score)) = top_label {
        if score >= 0.50 {
            let activity = match label.as_str() {
                "nature" | "greenery" => "Nature walk",
                "water" => "Waterfront walk",
                "beach" => "Beach day",
                "urban" | "city" => "City walk",
                "sunset" | "golden-hour" => "Sunset walk",
                "night" => "Night out",
                "indoor" if weekend => "Indoor gathering",
                "indoor" => "Indoor session",
                "scenery" => "Photo walk",
                other => other,
            };
            let activity = localize(language, activity);
            let confidence =
                (0.38 + score * 0.45 + if base_location.is_some() { 0.05 } else { 0.0 })
                    .clamp(0.0, 0.88);
            let mut note = format!(
                "visual label '{label}' score {:.2}, {:.0}% videos",
                score,
                video_ratio * 100.0
            );
            if let Some(location) = &base_location {
                note.push_str(&format!("; place: {location}"));
            }
            return InferredValue {
                value: Some(attach_location(&activity, base_location.as_deref())),
                source: ValueSource::VisualInference,
                confidence,
                note: Some(note),
            };
        }
    }

    let bucket = time_bucket_name(start_hour);
    let label = if let Some(location) = &base_location {
        format!(
            "{} {} {location}",
            time_phrase(language, bucket),
            localize(language, "in")
        )
    } else {
        let media = match (
            members.iter().all(|m| m.kind == MediaKind::Photo),
            members.iter().all(|m| m.kind == MediaKind::Video),
        ) {
            (true, _) => "photos",
            (_, true) => "video",
            _ => "media",
        };
        time_media_label(language, bucket, media)
    };
    let mut note = format!(
        "time-of-day fallback ({}), no strong place/category/visual evidence",
        bucket.to_ascii_lowercase()
    );
    if let Some(location) = &base_location {
        note.push_str(&format!("; place: {location}"));
    }
    InferredValue {
        value: Some(label),
        source: ValueSource::Default,
        confidence: if base_location.is_some() { 0.61 } else { 0.58 },
        note: Some(note),
    }
}

fn attach_location(activity: &str, location: Option<&str>) -> String {
    match location {
        Some(location)
            if !activity
                .to_ascii_lowercase()
                .contains(&location.to_ascii_lowercase()) =>
        {
            format!("{activity} - {location}")
        }
        _ => activity.to_string(),
    }
}

fn location_suffix(place: Option<&Place>, allow_feature: bool) -> Option<String> {
    let place = place?;
    let feature = if allow_feature {
        place.feature.clone()
    } else {
        None
    };
    feature
        .or_else(|| place.city.clone())
        .or_else(|| place.neighbourhood.clone())
        .or_else(|| place.country.clone())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn category_activity(place: &Place) -> Option<(&'static str, f32, &'static str)> {
    let category = place.category.as_deref()?.to_ascii_lowercase();
    let kind = place.feature_type.as_deref()?.to_ascii_lowercase();
    let activity = match (category.as_str(), kind.as_str()) {
        ("leisure", "park" | "garden" | "nature_reserve" | "playground") => {
            ("Park visit", 0.82, "park")
        }
        ("tourism", "museum" | "gallery") => ("Museum visit", 0.84, "museum"),
        ("tourism", "attraction" | "viewpoint" | "artwork") => ("Sightseeing", 0.76, "attraction"),
        ("amenity", "restaurant" | "fast_food") => ("Meal out", 0.80, "restaurant"),
        ("amenity", "cafe") => ("Coffee stop", 0.76, "cafe"),
        ("amenity", "bar" | "pub" | "biergarten") => ("Drinks out", 0.75, "bar"),
        ("amenity", "nightclub") => ("Night out", 0.80, "nightclub"),
        ("shop", _) => ("Shopping", 0.74, "shop"),
        ("natural", "beach") => ("Beach day", 0.82, "beach"),
        ("natural", "water" | "bay" | "strait") => ("Waterfront walk", 0.72, "water"),
        ("leisure", "sports_centre" | "stadium" | "pitch" | "fitness_centre") => {
            ("Sports", 0.68, "sports venue")
        }
        ("tourism", "hotel" | "guest_house" | "apartment") => ("Hotel stay", 0.55, "hotel"),
        ("railway", "station") => ("Travel day", 0.62, "station"),
        ("aeroway", _) => ("Travel day", 0.62, "airport"),
        ("highway", "path" | "footway" | "cycleway" | "track" | "pedestrian" | "bridleway") => {
            ("Walk", 0.68, "path")
        }
        ("highway", _) => ("City walk", 0.58, "street"),
        _ => return None,
    };
    Some(activity)
}

fn time_bucket_name(hour: u32) -> &'static str {
    match hour {
        5..=9 => "Morning",
        10..=15 => "Daytime",
        16..=20 => "Evening",
        _ => "Night",
    }
}

/// Second-pass heuristic over the whole plan: a centroid that recurs on several
/// days is likely home or a frequent spot rather than a one-off event. Only
/// time-of-day fallback labels are upgraded; geocoded categories and stronger
/// visual evidence always win.
pub fn apply_recurring_place_labels(clusters: &mut [Cluster], language: Language) {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (index, cluster) in clusters.iter().enumerate() {
        let Some(point) = cluster.centroid else {
            continue;
        };
        if let Some(group) = groups.iter_mut().find(|group| {
            group.iter().any(|&other| {
                clusters[other]
                    .centroid
                    .map(|p| p.distance_km(&point) <= 0.25)
                    .unwrap_or(false)
            })
        }) {
            group.push(index);
        } else {
            groups.push(vec![index]);
        }
    }

    for group in groups {
        if group.len() < 3 {
            continue;
        }
        let dates: BTreeSet<chrono::NaiveDate> = group
            .iter()
            .filter_map(|&i| clusters[i].start.map(|t| t.date()))
            .collect();
        if dates.len() < 3 {
            continue;
        }
        let city = {
            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            for &i in &group {
                if let Some(city) = clusters[i].place.as_ref().and_then(|p| p.city.clone()) {
                    *counts.entry(city).or_default() += 1;
                }
            }
            counts
                .into_iter()
                .max_by_key(|(_, count)| *count)
                .map(|(city, _)| city)
        };
        let morning = group.iter().any(|&i| {
            clusters[i]
                .start
                .map(|t| (5..10).contains(&t.hour()))
                .unwrap_or(false)
        });
        let evening = group
            .iter()
            .any(|&i| clusters[i].start.map(|t| t.hour() >= 17).unwrap_or(false));
        let home = group.len() >= 4 && dates.len() >= 3 && morning && evening;
        let base = localize(language, if home { "At home" } else { "Frequent spot" });
        for &i in &group {
            let cluster = &mut clusters[i];
            let content = content_qualifier(cluster, language);
            let composed = compose_region_label(&base, content.as_deref(), city.as_deref());
            match cluster.label.source {
                ValueSource::Default => {
                    cluster.label = InferredValue {
                        value: Some(composed),
                        source: ValueSource::Default,
                        confidence: if home { 0.68 } else { 0.62 },
                        note: Some(format!(
                            "recurring GPS area ({} clusters across {} distinct days); {} intent inferred from repeated visits{}",
                            group.len(),
                            dates.len(),
                            if home { "home" } else { "frequent place" },
                            content
                                .as_ref()
                                .map(|value| format!("; content hint: {value}"))
                                .unwrap_or_default()
                        )),
                    };
                }
                ValueSource::VisualInference if content.is_some() => {
                    cluster.label.value = Some(composed);
                    let note = cluster.label.note.get_or_insert_with(String::new);
                    if !note.contains("recurring") {
                        if !note.is_empty() {
                            note.push_str("; ");
                        }
                        note.push_str("combined with recurring home area");
                    }
                }
                ValueSource::ReverseGeocode if is_generic_road(cluster.place.as_ref()) => {
                    cluster.label = InferredValue {
                        value: Some(composed),
                        source: ValueSource::Default,
                        confidence: if home { 0.68 } else { 0.62 },
                        note: Some(format!(
                            "recurring GPS area ({} clusters across {} distinct days); generic street/path category replaced by home label{}",
                            group.len(),
                            dates.len(),
                            content
                                .as_ref()
                                .map(|value| format!("; content hint: {value}"))
                                .unwrap_or_default()
                        )),
                    };
                }
                _ => {}
            }
        }
    }
}

fn is_generic_visual_label(label: &str) -> bool {
    matches!(
        label.to_ascii_lowercase().as_str(),
        "scenery"
            | "indoor"
            | "outdoor"
            | "urban"
            | "city"
            | "nature"
            | "greenery"
            | "water"
            | "night"
            | "sunset"
            | "golden-hour"
            | "photo walk"
            | "photos"
            | "video"
            | "media"
            | "daytime"
            | "evening"
            | "morning"
    )
}

fn content_qualifier(cluster: &Cluster, language: Language) -> Option<String> {
    let summary = cluster.visual_summary.as_ref()?;
    summary
        .labels
        .iter()
        .find(|label| label.score >= 0.30 && !is_generic_visual_label(&label.label))
        .map(|label| qualifier(language, &label.label))
}

fn compose_region_label(base: &str, content: Option<&str>, city: Option<&str>) -> String {
    let mut label = base.to_string();
    if let Some(content) = content {
        label.push_str(", ");
        label.push_str(content);
    }
    if let Some(city) = city {
        label.push_str(" - ");
        label.push_str(city);
    }
    label
}

fn is_generic_road(place: Option<&Place>) -> bool {
    let Some(place) = place else {
        return false;
    };
    place.category.as_deref() == Some("highway")
        || matches!(
            place.feature_type.as_deref(),
            Some("residential" | "living_street" | "service" | "unclassified" | "road" | "house")
        )
}

fn is_weekend(t: NaiveDateTime) -> bool {
    matches!(t.weekday(), chrono::Weekday::Sat | chrono::Weekday::Sun)
}

/// Sum label scores across members, returning them sorted by score descending.
pub fn aggregate_labels(members: &[ClusterMember]) -> Vec<(String, f32)> {
    let mut totals: BTreeMap<String, f32> = BTreeMap::new();
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    for member in members {
        for label in &member.visual_labels {
            *totals.entry(label.label.clone()).or_default() += label.score;
            *counts.entry(label.label.clone()).or_default() += 1;
        }
    }
    let n = members.len().max(1) as f32;
    let mut labels: Vec<(String, f32)> = totals
        .into_iter()
        .map(|(label, total)| {
            // Average score across members with this label, damped by coverage.
            let coverage = counts.get(&label).copied().unwrap_or(0) as f32 / n;
            (label, (total / n).clamp(0.0, 1.0) * coverage.sqrt())
        })
        .collect();
    labels.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    labels
}

pub fn visual_confidence_average(members: &[ClusterMember]) -> f32 {
    if members.is_empty() {
        return 0.0;
    }
    members.iter().map(|m| m.visual_confidence).sum::<f32>() / members.len() as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn dt(h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 6, 25)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    fn member(time: NaiveDateTime) -> ClusterMember {
        ClusterMember {
            time,
            gps: None,
            kind: MediaKind::Photo,
            time_is_observed: true,
            visual_labels: vec![],
            visual_confidence: 0.0,
            visual_signature: None,
            semantic_embedding: None,
        }
    }

    fn indices(groups: &[ClusterGroup]) -> Vec<Vec<usize>> {
        groups.iter().map(|group| group.indices.clone()).collect()
    }

    #[test]
    fn time_gap_splits_bursts() {
        let cfg = ClusteringConfig {
            gap_hours: 4.0,
            event_gap_minutes: 240.0,
            spatial_split_km: 0.0,
            ..Default::default()
        };
        let members = vec![
            member(dt(9, 0)),
            member(dt(9, 30)),
            member(dt(15, 0)),
            member(dt(20, 0)),
        ];
        let clusters = indices(&cluster_members(&members, &cfg));
        assert_eq!(clusters, vec![vec![0, 1], vec![2], vec![3]]);
    }

    #[test]
    fn spatial_jump_splits_bursts() {
        let cfg = ClusteringConfig {
            gap_hours: 8.0,
            event_gap_minutes: 480.0,
            spatial_split_km: 50.0,
            ..Default::default()
        };
        let mut a = member(dt(9, 0));
        a.gps = Some(GeoPoint {
            lat: 46.52,
            lon: 6.63,
            altitude_m: None,
        });
        let mut b = member(dt(9, 30));
        b.gps = Some(GeoPoint {
            lat: 48.85,
            lon: 2.35,
            altitude_m: None,
        });
        let clusters = indices(&cluster_members(&[a, b], &cfg));
        assert_eq!(clusters, vec![vec![0], vec![1]]);
    }

    #[test]
    fn visual_change_splits_within_event_gap() {
        let cfg = ClusteringConfig {
            event_gap_minutes: 20.0,
            visual_grouping: true,
            visual_split_threshold: 0.05,
            visual_min_gap_seconds: 30,
            ..Default::default()
        };
        let mut a = member(dt(9, 0));
        a.visual_signature = Some(vec![0.0; 48]);
        let mut b = member(dt(9, 10));
        b.visual_signature = Some(vec![0.5; 48]);
        let groups = cluster_members(&[a, b], &cfg);
        assert_eq!(indices(&groups), vec![vec![0], vec![1]]);
        assert!(groups[1]
            .boundary_note
            .as_deref()
            .unwrap_or_default()
            .contains("visual scene change"));
    }

    #[test]
    fn short_gap_does_not_split_on_vision_alone() {
        let cfg = ClusteringConfig {
            event_gap_minutes: 20.0,
            visual_grouping: true,
            visual_split_threshold: 0.05,
            visual_min_gap_seconds: 30,
            ..Default::default()
        };
        let mut a = member(dt(9, 0));
        a.visual_signature = Some(vec![0.0; 48]);
        let mut b = member(dt(9, 0));
        b.time = dt(9, 0) + chrono::Duration::seconds(10);
        b.visual_signature = Some(vec![0.5; 48]);
        let clusters = indices(&cluster_members(&[a, b], &cfg));
        assert_eq!(clusters, vec![vec![0, 1]]);
    }

    #[test]
    fn event_gap_splits_unless_scene_bridges() {
        let cfg = ClusteringConfig {
            event_gap_minutes: 20.0,
            visual_grouping: true,
            visual_bridge_threshold: 0.025,
            ..Default::default()
        };
        let mut a = member(dt(9, 0));
        a.visual_signature = Some(vec![0.0; 48]);
        let mut b = member(dt(9, 45));
        b.visual_signature = Some(vec![0.0; 48]);
        let mut c = member(dt(9, 45));
        c.time = dt(9, 45) + chrono::Duration::seconds(1);
        c.visual_signature = Some(vec![0.5; 48]);
        // Same scene bridges the 45 min gap, a different scene does not.
        let bridged = indices(&cluster_members(&[a.clone(), b], &cfg));
        assert_eq!(bridged, vec![vec![0, 1]]);
        let split = indices(&cluster_members(&[a, c], &cfg));
        assert_eq!(split, vec![vec![0], vec![1]]);
    }

    #[test]
    fn semantic_embedding_splits_when_available() {
        let cfg = ClusteringConfig {
            event_gap_minutes: 30.0,
            visual_grouping: true,
            semantic_split_threshold: 0.25,
            visual_min_gap_seconds: 0,
            ..Default::default()
        };
        let mut a = member(dt(9, 0));
        a.semantic_embedding = Some(vec![1.0, 0.0, 0.0]);
        let mut b = member(dt(9, 10));
        b.semantic_embedding = Some(vec![-1.0, 0.0, 0.0]);
        let groups = cluster_members(&[a, b], &cfg);
        assert_eq!(indices(&groups), vec![vec![0], vec![1]]);
        assert!(groups[1]
            .boundary_note
            .as_deref()
            .unwrap_or_default()
            .contains("semantic scene change"));
    }

    #[test]
    fn semantic_embedding_keeps_same_scene_together() {
        let cfg = ClusteringConfig {
            event_gap_minutes: 30.0,
            visual_grouping: true,
            semantic_split_threshold: 0.25,
            visual_min_gap_seconds: 0,
            ..Default::default()
        };
        let mut a = member(dt(9, 0));
        a.semantic_embedding = Some(vec![1.0, 0.0, 0.0]);
        let mut b = member(dt(9, 10));
        b.semantic_embedding = Some(vec![0.99, 0.01, 0.0]);
        let groups = cluster_members(&[a, b], &cfg);
        assert_eq!(indices(&groups), vec![vec![0, 1]]);
    }

    #[test]
    fn time_bucket_activity() {
        let cfg = ClusteringConfig::default();
        let members = vec![member(dt(9, 0)), member(dt(9, 10))];
        let inferred = infer_activity(&members, Some(dt(9, 0)), &cfg, None, Language::En);
        assert_eq!(inferred.value.as_deref(), Some("Morning photos"));
        assert_eq!(inferred.source, ValueSource::Default);
    }

    #[test]
    fn place_category_wins_and_adds_location() {
        let cfg = ClusteringConfig::default();
        let place = Place {
            city: Some("Amsterdam".into()),
            category: Some("leisure".into()),
            feature_type: Some("park".into()),
            feature: Some("Vondelpark".into()),
            display_name: Some("Vondelpark, Amsterdam".into()),
            ..Default::default()
        };
        let members = vec![member(dt(11, 0)), member(dt(11, 10))];
        let inferred = infer_activity(&members, Some(dt(11, 0)), &cfg, Some(&place), Language::En);
        assert_eq!(inferred.value.as_deref(), Some("Park visit - Vondelpark"));
        assert_eq!(inferred.source, ValueSource::ReverseGeocode);
        assert!(inferred.confidence > 0.75);
    }

    #[test]
    fn recurring_place_becomes_home() {
        let mut clusters: Vec<Cluster> = (0..5)
            .map(|day| Cluster {
                id: format!("cluster-{day}"),
                label: InferredValue {
                    value: Some("Evening out".into()),
                    source: ValueSource::Default,
                    confidence: 0.58,
                    note: None,
                },
                start: Some(
                    NaiveDate::from_ymd_opt(2026, 6, 10 + day as u32)
                        .unwrap()
                        .and_hms_opt(if day < 2 { 8 } else { 19 }, 0, 0)
                        .unwrap(),
                ),
                centroid: Some(GeoPoint {
                    lat: 52.229,
                    lon: 5.168,
                    altitude_m: None,
                }),
                place: Some(Place {
                    city: Some("Hilversum".into()),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .collect();
        apply_recurring_place_labels(&mut clusters, Language::En);
        assert_eq!(
            clusters[0].label.value.as_deref(),
            Some("At home - Hilversum")
        );
    }

    #[test]
    fn recurring_home_combines_visual_content_and_localizes() {
        let mut clusters: Vec<Cluster> = (0..5)
            .map(|day| Cluster {
                id: format!("cluster-{day}"),
                label: InferredValue {
                    value: Some("Ochtend foto's".into()),
                    source: ValueSource::Default,
                    confidence: 0.58,
                    note: None,
                },
                start: Some(
                    NaiveDate::from_ymd_opt(2026, 6, 10 + day as u32)
                        .unwrap()
                        .and_hms_opt(if day < 2 { 8 } else { 19 }, 0, 0)
                        .unwrap(),
                ),
                centroid: Some(GeoPoint {
                    lat: 52.229,
                    lon: 5.168,
                    altitude_m: None,
                }),
                place: Some(Place {
                    city: Some("Hilversum".into()),
                    ..Default::default()
                }),
                visual_summary: Some(crate::types::VisualSummary {
                    labels: vec![VisualLabel {
                        label: "Family".into(),
                        score: 0.6,
                    }],
                    confidence: 0.6,
                    backend: None,
                }),
                ..Default::default()
            })
            .collect();
        apply_recurring_place_labels(&mut clusters, Language::Nl);
        assert_eq!(
            clusters[0].label.value.as_deref(),
            Some("Thuis, familie - Hilversum")
        );
    }

    #[test]
    fn dutch_time_bucket_label() {
        let cfg = ClusteringConfig::default();
        let members = vec![member(dt(9, 0)), member(dt(9, 10))];
        let inferred = infer_activity(&members, Some(dt(9, 0)), &cfg, None, Language::Nl);
        assert_eq!(inferred.value.as_deref(), Some("Ochtend foto's"));
    }

    #[test]
    fn visual_activity_wins() {
        let cfg = ClusteringConfig::default();
        let mut m = member(dt(9, 0));
        m.visual_labels = vec![VisualLabel {
            label: "nature".into(),
            score: 0.8,
        }];
        m.visual_confidence = 0.6;
        let inferred = infer_activity(&[m], Some(dt(9, 0)), &cfg, None, Language::En);
        assert_eq!(inferred.value.as_deref(), Some("Nature walk"));
        assert_eq!(inferred.source, ValueSource::VisualInference);
    }
}
