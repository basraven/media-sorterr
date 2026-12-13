use std::collections::{BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};

use anyhow::{bail, Context};
use chrono::NaiveDateTime;

use crate::config::{CollisionPolicy, ARCHIVE_METADATA_DIR};

const MAX_FILENAME_EXT_LEN: usize = 16;

/// Tokens supported in folder/filename templates.
pub const TEMPLATE_TOKENS: &[&str] = &[
    "year",
    "month",
    "day",
    "weekday",
    "activity",
    "device",
    "make",
    "model",
    "city",
    "country",
    "original_name",
    "filename",
    "ext",
    "cluster",
];

#[derive(Debug, Clone, Default)]
pub struct TemplateContext {
    pub capture_time: Option<NaiveDateTime>,
    pub activity: String,
    pub make: Option<String>,
    pub model: Option<String>,
    pub city: Option<String>,
    pub country: Option<String>,
    pub original_stem: String,
    pub original_filename: String,
    pub extension: String,
    pub cluster_id: String,
}

/// Validate a template without rendering it: balanced braces, known tokens, no
/// absolute paths or traversal components, and no separators in filename templates.
pub fn validate_template(template: &str) -> anyhow::Result<()> {
    if template.trim().is_empty() {
        bail!("template must not be empty");
    }
    let mut tokens = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        if let Some(close_rel) = rest[open + 1..].find('}') {
            let close = open + 1 + close_rel;
            let token = &rest[open + 1..close];
            if token.is_empty() || token.contains('{') {
                bail!("malformed template token at {template:?}");
            }
            if !TEMPLATE_TOKENS.contains(&token) {
                bail!(
                    "unknown template token {{{token}}}; supported: {}",
                    TEMPLATE_TOKENS.join(", ")
                );
            }
            tokens.push(token.to_string());
            rest = &rest[close + 1..];
        } else {
            bail!("unclosed {{ in template {template:?}");
        }
    }
    if rest.contains('}') {
        bail!("unmatched }} in template {template:?}");
    }
    if is_absolute_like(template) {
        bail!("template must be relative: {template:?}");
    }
    validate_relative_text(template)
}

fn is_absolute_like(template: &str) -> bool {
    let bytes = template.as_bytes();
    template.starts_with('/')
        || template.starts_with('\\')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

fn validate_relative_text(template: &str) -> anyhow::Result<()> {
    for segment in template.split(['/', '\\']) {
        let literal = segment.trim();
        if literal == "." || literal == ".." {
            bail!("template may not contain '.' or '..' path components");
        }
        // A segment that is entirely tokens is fine. Reject control/NUL anywhere.
        if segment.chars().any(|c| c == '\0') {
            bail!("template may not contain NUL bytes");
        }
    }
    Ok(())
}

pub fn token_names(template: &str) -> BTreeSet<&str> {
    let mut out = BTreeSet::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let Some(close_rel) = rest[open + 1..].find('}') else {
            break;
        };
        let close = open + 1 + close_rel;
        out.insert(&rest[open + 1..close]);
        rest = &rest[close + 1..];
    }
    out
}

/// Expand a folder template into a safe relative directory. Both `/` and `\` are
/// treated as separators; every resulting component is sanitized.
pub fn render_folder(
    template: &str,
    ctx: &TemplateContext,
    max_segment_len: usize,
) -> anyhow::Result<PathBuf> {
    if !template.contains('/') && !template.contains('\\') {
        // fine: single directory
    }
    validate_template(template)?;
    let rendered = substitute(template, ctx)?;
    let mut path = PathBuf::new();
    for segment in rendered.split(['/', '\\']) {
        let mut segment = sanitize_component(segment, max_segment_len);
        if segment.is_empty() || segment == "." || segment == ".." {
            continue;
        }
        if segment.eq_ignore_ascii_case(ARCHIVE_METADATA_DIR) {
            segment = format!("_{segment}");
        }
        path.push(segment);
    }
    if path.as_os_str().is_empty() {
        path.push("unsorted");
    }
    Ok(path)
}

/// Expand a filename template. The original extension is appended unless the
/// template explicitly contains `{ext}`. Returns the final safe file name.
pub fn render_filename(
    template: &str,
    ctx: &TemplateContext,
    max_segment_len: usize,
) -> anyhow::Result<String> {
    validate_template(template)?;
    if template.contains('/') || template.contains('\\') {
        bail!("filename template may not contain path separators: {template:?}");
    }
    let rendered = substitute(template, ctx)?;
    let stem = sanitize_component(&rendered, max_segment_len);
    let stem = if stem.is_empty() {
        sanitize_component(&ctx.original_stem, max_segment_len)
    } else {
        stem
    };
    let ext = sanitize_extension(&ctx.extension);
    let tokens = token_names(template);
    let name = if tokens.contains("ext") || tokens.contains("filename") {
        // `{ext}` and `{filename}` already carry the original extension.
        if stem.is_empty() {
            "unnamed".into()
        } else {
            stem
        }
    } else if ext.is_empty() {
        stem
    } else {
        format!("{stem}.{ext}")
    };
    Ok(ensure_windows_safe_filename(&name))
}

fn substitute(template: &str, ctx: &TemplateContext) -> anyhow::Result<String> {
    let (year, month, day, weekday) = match ctx.capture_time {
        Some(t) => (
            t.format("%Y").to_string(),
            t.format("%m").to_string(),
            t.format("%d").to_string(),
            t.format("%a").to_string(),
        ),
        None => (
            "undated".to_string(),
            "00".to_string(),
            "00".to_string(),
            "unknown".to_string(),
        ),
    };
    let device = match (ctx.make.as_deref(), ctx.model.as_deref()) {
        (Some(make), Some(model))
            if model
                .to_ascii_lowercase()
                .starts_with(&make.to_ascii_lowercase()) =>
        {
            model.to_string()
        }
        (Some(make), Some(model)) => format!("{make} {model}"),
        (None, Some(model)) => model.to_string(),
        (Some(make), None) => make.to_string(),
        (None, None) => "unknown-device".to_string(),
    };
    let activity = if ctx.activity.trim().is_empty() {
        "unsorted".to_string()
    } else {
        ctx.activity.clone()
    };
    let values = [
        ("year", year),
        ("month", month),
        ("day", day),
        ("weekday", weekday),
        ("activity", activity),
        ("device", device),
        ("make", ctx.make.clone().unwrap_or_else(|| "unknown".into())),
        (
            "model",
            ctx.model.clone().unwrap_or_else(|| "unknown".into()),
        ),
        ("city", ctx.city.clone().unwrap_or_else(|| "unknown".into())),
        (
            "country",
            ctx.country.clone().unwrap_or_else(|| "unknown".into()),
        ),
        ("original_name", ctx.original_stem.clone()),
        ("filename", ctx.original_filename.clone()),
        ("ext", ctx.extension.clone()),
        ("cluster", ctx.cluster_id.clone()),
    ];

    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    loop {
        match rest.find('{') {
            Some(open) => {
                out.push_str(&rest[..open]);
                let Some(close_rel) = rest[open + 1..].find('}') else {
                    bail!("unclosed template token in {template:?}");
                };
                let close = open + 1 + close_rel;
                let token = &rest[open + 1..close];
                let value = values
                    .iter()
                    .find(|(name, _)| *name == token)
                    .map(|(_, v)| v.as_str())
                    .with_context(|| format!("unknown template token {{{token}}}"))?;
                // Token values are single path/filename components, never nested.
                out.push_str(&sanitize_component(value, 120));
                rest = &rest[close + 1..];
            }
            None => {
                out.push_str(rest);
                break;
            }
        }
    }
    if out.contains('}') {
        bail!("unmatched }} in template {template:?}");
    }
    Ok(out)
}

const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Sanitize one path component for both Linux and Windows. Never returns `.` or
/// `..`; always returns a non-empty component.
pub fn sanitize_component(input: &str, max_len: usize) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let mapped = match ch {
            c if c.is_control() => '_',
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            // Windows does not allow these at the end; handling is below.
            c => c,
        };
        out.push(mapped);
    }
    // Collapse runs of whitespace and trim invisible edges.
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut trimmed = collapsed.trim().trim_end_matches(['.', ' ']).to_string();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        trimmed = "unnamed".to_string();
    }
    // Windows reserved device names are reserved with or without an extension.
    let stem_upper = trimmed
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if WINDOWS_RESERVED.contains(&stem_upper.as_str()) {
        trimmed = format!("_{trimmed}");
    }
    truncate_chars(&trimmed, max_len)
}

fn truncate_chars(value: &str, max_len: usize) -> String {
    if value.chars().count() <= max_len {
        return value.to_string();
    }
    let mut out: String = value.chars().take(max_len).collect();
    while out.ends_with([' ', '.']) {
        out.pop();
    }
    if out.is_empty() {
        "unnamed".into()
    } else {
        out
    }
}

fn sanitize_extension(ext: &str) -> String {
    let ext = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    let filtered: String = ext
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(MAX_FILENAME_EXT_LEN)
        .collect();
    filtered
}

fn ensure_windows_safe_filename(name: &str) -> String {
    let name = sanitize_component(name, 240);
    if name.starts_with('.') {
        // Hidden files are legal on Unix but we do not want to create new dotfiles.
        format!("_{}", name.trim_start_matches('.'))
    } else {
        name
    }
}

/// Sanitize a user-supplied relative directory override into safe components.
/// Absolute paths and traversal components are neutralized, not trusted.
pub fn sanitize_relative_dir(input: &str, max_segment_len: usize) -> String {
    let mut parts = Vec::new();
    for segment in input.split(['/', '\\']) {
        let segment = segment.trim();
        if segment.is_empty() || segment == "." || segment == ".." {
            continue;
        }
        parts.push(sanitize_component(segment, max_segment_len));
    }
    // The archive owns `.media-sorterr/`. Quarantine is the one allowed media
    // destination inside it; everything else (run records, settings, caches)
    // must not be reachable through a target_dir override.
    if parts
        .first()
        .is_some_and(|p| p.eq_ignore_ascii_case(ARCHIVE_METADATA_DIR))
        && !parts
            .get(1)
            .is_some_and(|p| p.eq_ignore_ascii_case("quarantine"))
    {
        parts[0] = format!("_{}", parts[0]);
    }
    if parts.is_empty() {
        "unsorted".to_string()
    } else {
        parts.join("/")
    }
}

/// Sanitize a user-supplied filename override. Adds the original extension if the
/// override has no extension of its own.
pub fn sanitize_filename_override(
    input: &str,
    original_ext: &str,
    max_segment_len: usize,
) -> String {
    let name = sanitize_component(input, max_segment_len);
    let has_ext = Path::new(&name).extension().is_some();
    let ext = sanitize_extension(original_ext);
    if has_ext || ext.is_empty() {
        ensure_windows_safe_filename(&name)
    } else {
        ensure_windows_safe_filename(&format!("{name}.{ext}"))
    }
}

/// Ensure a path stays lexically within `root` (both should be absolute or both
/// relative with the same base). Used as a final guard around template output.
pub fn ensure_within(root: &Path, candidate: &Path) -> anyhow::Result<()> {
    let root = normalize(root);
    let candidate = normalize(candidate);
    if !candidate.starts_with(&root) {
        bail!(
            "path escapes archive root: {} is not under {}",
            candidate.display(),
            root.display()
        );
    }
    if candidate
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        bail!(
            "path contains a parent-dir component: {}",
            candidate.display()
        );
    }
    Ok(())
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Tracks target paths used within a plan and resolves on-disk collisions without
/// ever overwriting. The suffix template should contain `{n}`.
#[derive(Debug, Clone)]
pub struct PathAllocator {
    used: HashSet<PathBuf>,
    policy: CollisionPolicy,
    suffix: String,
}

impl PathAllocator {
    pub fn new(policy: CollisionPolicy, suffix: impl Into<String>) -> Self {
        Self {
            used: HashSet::new(),
            policy,
            suffix: suffix.into(),
        }
    }

    /// Reserve a target path. `desired` must be absolute. Returns `None` when the
    /// policy is `skip` and the path is already occupied.
    pub fn allocate(&mut self, desired: PathBuf) -> Option<PathBuf> {
        let free = |p: &Path| !self.used.contains(p) && !p.exists();
        if free(&desired) {
            self.used.insert(desired.clone());
            return Some(desired);
        }
        if self.policy == CollisionPolicy::Skip {
            return None;
        }
        let parent = desired.parent().map(Path::to_path_buf).unwrap_or_default();
        let stem = desired
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "unnamed".into());
        let ext = desired.extension().map(|s| s.to_string_lossy().to_string());
        for n in 2..=10_000u32 {
            let suffix = if self.suffix.contains("{n}") {
                self.suffix.replace("{n}", &n.to_string())
            } else {
                format!("{}{n}", self.suffix)
            };
            let name = match &ext {
                Some(ext) => format!("{stem}{suffix}.{ext}"),
                None => format!("{stem}{suffix}"),
            };
            let candidate = parent.join(name);
            if free(&candidate) {
                self.used.insert(candidate.clone());
                return Some(candidate);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> TemplateContext {
        TemplateContext {
            capture_time: NaiveDateTime::parse_from_str("2026-06-25 09:08:27", "%Y-%m-%d %H:%M:%S")
                .ok(),
            activity: "nature-outing".into(),
            make: Some("samsung".into()),
            model: Some("Galaxy S25".into()),
            city: Some("Lausanne".into()),
            country: Some("Switzerland".into()),
            original_stem: "20260625_090827".into(),
            original_filename: "20260625_090827.jpg".into(),
            extension: "jpg".into(),
            cluster_id: "cluster-abc".into(),
        }
    }

    #[test]
    fn default_folder_renders() {
        let p = render_folder("{year}/{month}-{activity}", &ctx(), 120).unwrap();
        assert_eq!(p, PathBuf::from("2026/06-nature-outing"));
    }

    #[test]
    fn archive_metadata_dir_is_reserved() {
        assert_eq!(
            sanitize_relative_dir(".media-sorterr/runs", 120),
            "_.media-sorterr/runs"
        );
        assert_eq!(
            sanitize_relative_dir(".media-sorterr/quarantine/batch-1", 120),
            ".media-sorterr/quarantine/batch-1"
        );
        let p = render_folder(".media-sorterr/{year}", &ctx(), 120).unwrap();
        assert_eq!(p, PathBuf::from("_.media-sorterr/2026"));
    }

    #[test]
    fn token_values_cannot_escape() {
        let mut c = ctx();
        c.activity = "../../etc/passwd".into();
        let p = render_folder("{year}/{month}-{activity}", &c, 120).unwrap();
        assert_eq!(p, PathBuf::from("2026/06-.._.._etc_passwd"));
    }

    #[test]
    fn filename_gets_extension() {
        let name = render_filename("{original_name}", &ctx(), 120).unwrap();
        assert_eq!(name, "20260625_090827.jpg");
        assert_eq!(
            render_filename("{filename}", &ctx(), 120).unwrap(),
            "20260625_090827.jpg"
        );
        assert_eq!(
            render_filename("{year}-{activity}.{ext}", &ctx(), 120).unwrap(),
            "2026-nature-outing.jpg"
        );
    }

    #[test]
    fn windows_reserved_names_are_escaped() {
        assert_eq!(sanitize_component("CON", 120), "_CON");
        assert_eq!(sanitize_component("con.txt", 120), "_con.txt");
        assert_eq!(sanitize_component("...", 120), "unnamed");
        assert_eq!(sanitize_component("a:b?c", 120), "a_b_c");
        assert_eq!(sanitize_component("..", 120), "unnamed");
    }

    #[test]
    fn rejects_bad_templates() {
        assert!(validate_template("{year}/{bogus}").is_err());
        assert!(validate_template("../../{year}").is_err());
        assert!(validate_template("/abs/{year}").is_err());
        assert!(validate_template("{year").is_err());
        assert!(validate_template("{}").is_err());
        assert!(validate_template("C:\\x").is_err());
        assert!(render_filename("{year}/{month}", &ctx(), 120).is_err());
    }

    #[test]
    fn allocator_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("a.jpg");
        std::fs::write(&first, b"x").unwrap();
        let mut alloc = PathAllocator::new(CollisionPolicy::Rename, "-{n}");
        let got = alloc.allocate(first.clone()).unwrap();
        assert_eq!(got, dir.path().join("a-2.jpg"));
        let got2 = alloc.allocate(first).unwrap();
        assert_eq!(got2, dir.path().join("a-3.jpg"));
    }

    #[test]
    fn skip_policy_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("a.jpg");
        std::fs::write(&first, b"x").unwrap();
        let mut alloc = PathAllocator::new(CollisionPolicy::Skip, "-{n}");
        assert!(alloc.allocate(first).is_none());
    }
}
