use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Utc};
use include_dir::{include_dir, Dir};
use media_sorterr_core::settling::system_time_to_utc;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
use tokio_util::io::ReaderStream;

use crate::api::ApiError;
use crate::AppState;

static UI: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../../ui");

pub async fn index() -> Response {
    serve_embedded("index.html")
}

pub async fn asset(AxumPath(path): AxumPath<String>) -> Response {
    if path.split('/').any(|part| part == ".." || part == ".") {
        return StatusCode::NOT_FOUND.into_response();
    }
    serve_embedded(&format!("assets/{path}"))
}

fn serve_embedded(path: &str) -> Response {
    let Some(file) = UI.get_file(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = if path.ends_with(".woff2") {
        "font/woff2".to_string()
    } else {
        mime_guess::from_path(path)
            .first_or_octet_stream()
            .to_string()
    };
    let cache = "no-cache";
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, cache)
        .body(Body::from(file.contents().to_vec()))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[derive(Debug, Deserialize)]
pub struct PreviewQuery {
    pub path: String,
}

pub async fn preview(
    State(state): State<Arc<AppState>>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let canonical = validate_media_path(&state, &query.path)?;
    let metadata = tokio::fs::metadata(&canonical)
        .await
        .map_err(|_| ApiError::not_found("file not found"))?;
    if !metadata.is_file() {
        return Err(ApiError::bad_request("preview path is not a file"));
    }
    let size = metadata.len();
    let mime = mime_guess::from_path(&canonical).first_or_octet_stream();

    // Single-range support, primarily so <video> previews work in browsers.
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| parse_range(v, size));
    let mut file = tokio::fs::File::open(&canonical)
        .await
        .map_err(|_| ApiError::not_found("file not found"))?;
    let mut builder = Response::builder()
        .header(header::CONTENT_TYPE, mime.as_ref())
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "private, max-age=60");
    let body = if let Some((start, end)) = range {
        file.seek(SeekFrom::Start(start))
            .await
            .map_err(|e| ApiError::internal(format!("seek preview: {e}")))?;
        let len = end.saturating_sub(start) + 1;
        builder = builder
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"))
            .header(header::CONTENT_LENGTH, len.to_string());
        Body::from_stream(ReaderStream::new(file.take(len)))
    } else {
        builder = builder
            .status(StatusCode::OK)
            .header(header::CONTENT_LENGTH, size.to_string());
        Body::from_stream(ReaderStream::new(file))
    };
    builder
        .body(body)
        .map_err(|e| ApiError::internal(format!("build preview response: {e}")))
}

fn validate_media_path(state: &AppState, requested: &str) -> Result<PathBuf, ApiError> {
    let requested = PathBuf::from(requested);
    if !requested.is_absolute() {
        return Err(ApiError::bad_request("media path must be absolute"));
    }
    let canonical = requested
        .canonicalize()
        .map_err(|_| ApiError::not_found("file not found"))?;
    let roots = allowed_roots(state);
    if !roots.iter().any(|root| canonical.starts_with(root)) {
        return Err(ApiError::forbidden(
            "media path is outside the landing zone and archive",
        ));
    }
    let ext = canonical
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !state.config().accepts_extension(&ext) {
        return Err(ApiError::forbidden(
            "media access is limited to configured extensions",
        ));
    }
    Ok(canonical)
}

#[derive(Debug, Deserialize)]
pub struct ThumbnailQuery {
    pub path: String,
    #[serde(default)]
    pub w: Option<u32>,
}

pub async fn thumbnail(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ThumbnailQuery>,
) -> Result<Response, ApiError> {
    let canonical = validate_media_path(&state, &query.path)?;
    let metadata = tokio::fs::metadata(&canonical)
        .await
        .map_err(|_| ApiError::not_found("file not found"))?;
    if !metadata.is_file() {
        return Err(ApiError::bad_request("thumbnail path is not a file"));
    }
    let width = query.w.unwrap_or(320).clamp(64, 640);
    let cache_dir = state.config().work_dir().join("thumbnails");
    let cache_key = {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        canonical.hash(&mut hasher);
        metadata.len().hash(&mut hasher);
        metadata.modified().ok().hash(&mut hasher);
        width.hash(&mut hasher);
        format!("{:016x}.jpg", hasher.finish())
    };
    let cache_path = cache_dir.join(cache_key);
    if let Ok(bytes) = tokio::fs::read(&cache_path).await {
        return thumbnail_response(bytes, true);
    }
    let source = canonical.clone();
    let bytes = tokio::task::spawn_blocking(move || {
        media_sorterr_media::visual::thumbnail_jpeg(&source, width)
    })
    .await
    .map_err(|err| ApiError::internal(format!("thumbnail task: {err}")))?
    .map_err(|err| ApiError::bad_request(format!("thumbnail unavailable: {err:#}")))?;
    let cache_bytes = bytes.clone();
    let cache_target = cache_path.clone();
    let _ = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        if let Some(parent) = cache_target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = cache_target.with_extension(format!("tmp-{}", std::process::id()));
        std::fs::write(&tmp, &cache_bytes)?;
        std::fs::rename(&tmp, &cache_target)?;
        Ok(())
    })
    .await;
    thumbnail_response(bytes, false)
}

fn thumbnail_response(bytes: Vec<u8>, cached: bool) -> Result<Response, ApiError> {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/jpeg")
        .header(
            header::CACHE_CONTROL,
            if cached {
                "private, max-age=86400"
            } else {
                "private, max-age=3600"
            },
        )
        .body(Body::from(bytes))
        .map_err(|err| ApiError::internal(format!("build thumbnail response: {err}")))
}

fn parse_range(value: &str, size: u64) -> Option<(u64, u64)> {
    if size == 0 {
        return None;
    }
    let rest = value.strip_prefix("bytes=")?;
    let (start, end) = rest.split_once('-')?;
    let (start, end) = if start.is_empty() {
        let suffix: u64 = end.parse().ok()?;
        let start = size.saturating_sub(suffix);
        (start, size - 1)
    } else {
        let start: u64 = start.parse().ok()?;
        let end = if end.is_empty() {
            size - 1
        } else {
            end.parse::<u64>().ok()?.min(size - 1)
        };
        (start, end)
    };
    (start <= end && start < size).then_some((start, end))
}

fn allowed_roots(state: &AppState) -> Vec<PathBuf> {
    let config = state.config();
    [&config.paths.landing_zone, &config.paths.archive_root]
        .iter()
        .filter_map(|p| p.canonicalize().ok())
        .collect()
}

#[derive(Debug, Deserialize)]
pub struct BrowseQuery {
    pub root: String,
    #[serde(default)]
    pub path: String,
}

#[derive(Debug, Serialize)]
pub struct BrowseEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub modified_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
pub struct BrowseResponse {
    pub root: String,
    pub path: String,
    pub entries: Vec<BrowseEntry>,
}

pub async fn browse(
    State(state): State<Arc<AppState>>,
    Query(query): Query<BrowseQuery>,
) -> Result<Json<BrowseResponse>, ApiError> {
    let config = state.config();
    let base = match query.root.as_str() {
        "landing" => config.paths.landing_zone.clone(),
        "archive" => config.paths.archive_root.clone(),
        _ => return Err(ApiError::bad_request("root must be 'landing' or 'archive'")),
    };
    let base = base
        .canonicalize()
        .map_err(|_| ApiError::not_found("configured root does not exist"))?;
    let relative = PathBuf::from(query.path.trim_start_matches('/'));
    if relative.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(ApiError::bad_request("browse path must be relative"));
    }
    let target = if relative.as_os_str().is_empty() {
        base.clone()
    } else {
        base.join(&relative)
    };
    let target = target
        .canonicalize()
        .map_err(|_| ApiError::not_found("directory not found"))?;
    if !target.starts_with(&base) {
        return Err(ApiError::forbidden("path escapes the selected root"));
    }
    if !target.is_dir() {
        return Err(ApiError::bad_request("browse path is not a directory"));
    }
    let entries = tokio::task::spawn_blocking(move || -> std::io::Result<Vec<BrowseEntry>> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&target)?.take(2000) {
            let entry = entry?;
            let metadata = match entry.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            let path = entry.path();
            let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_string()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            out.push(BrowseEntry {
                name,
                path: path.clone(),
                is_dir: metadata.is_dir(),
                size_bytes: metadata.len(),
                modified_at: metadata.modified().ok().map(system_time_to_utc),
            });
        }
        out.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(out)
    })
    .await
    .map_err(|e| ApiError::internal(format!("browse task: {e}")))?
    .map_err(|e| ApiError::internal(format!("read directory: {e}")))?;
    Ok(Json(BrowseResponse {
        root: query.root,
        path: Path::new(&query.path).to_string_lossy().to_string(),
        entries,
    }))
}

#[derive(Debug, Deserialize, Default)]
pub struct DirectoriesQuery {
    #[serde(default)]
    pub path: String,
}

#[derive(Debug, Serialize)]
pub struct DirectoryEntry {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Serialize)]
pub struct DirectoriesResponse {
    pub path: String,
    pub parent: Option<String>,
    pub home: String,
    pub entries: Vec<DirectoryEntry>,
}

fn home_dir() -> PathBuf {
    for key in ["HOME", "USERPROFILE"] {
        if let Some(value) = std::env::var_os(key) {
            if !value.is_empty() {
                return PathBuf::from(value);
            }
        }
    }
    let drive = std::env::var_os("HOMEDRIVE");
    let path = std::env::var_os("HOMEPATH");
    if let (Some(mut combined), Some(rest)) = (drive, path) {
        combined.push(rest);
        if !combined.is_empty() {
            return PathBuf::from(combined);
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn list_subdirectories(target: &Path, home: PathBuf) -> std::io::Result<DirectoriesResponse> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(target)? {
        let Ok(entry) = entry else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_dir() {
            continue;
        }
        entries.push(DirectoryEntry {
            name,
            path: target.join(entry.file_name()),
        });
    }
    entries.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    entries.truncate(500);
    let parent = target
        .parent()
        .filter(|p| *p != target && !p.as_os_str().is_empty())
        .map(|p| p.to_string_lossy().to_string());
    Ok(DirectoriesResponse {
        path: target.to_string_lossy().to_string(),
        parent,
        home: home.to_string_lossy().to_string(),
        entries,
    })
}

pub async fn directories(
    Query(query): Query<DirectoriesQuery>,
) -> Result<Json<DirectoriesResponse>, ApiError> {
    let home = home_dir();
    let requested = if query.path.trim().is_empty() {
        home.clone()
    } else {
        PathBuf::from(&query.path)
    };
    let target = std::path::absolute(&requested)
        .map_err(|err| ApiError::bad_request(format!("invalid folder path: {err}")))?;
    let metadata = tokio::fs::metadata(&target).await.map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            ApiError::bad_request("folder does not exist")
        } else {
            ApiError::internal(format!("read folder {}: {err}", target.display()))
        }
    })?;
    if !metadata.is_dir() {
        return Err(ApiError::bad_request("path is not a folder"));
    }
    let list_target = target.clone();
    let response = tokio::task::spawn_blocking(move || list_subdirectories(&list_target, home))
        .await
        .map_err(|err| ApiError::internal(format!("directory task: {err}")))?
        .map_err(|err| ApiError::internal(format!("read directory: {err}")))?;
    Ok(Json(response))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_subdirectories_skips_hidden_and_files() {
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::path::absolute(std::env::temp_dir().join(format!(
            "media-sorterr-dirs-test-{}-{suffix}",
            std::process::id()
        )))
        .unwrap();
        std::fs::create_dir_all(base.join("beta")).unwrap();
        std::fs::create_dir_all(base.join("Alpha")).unwrap();
        std::fs::create_dir_all(base.join(".hidden")).unwrap();
        std::fs::write(base.join("note.txt"), b"x").unwrap();

        let response = list_subdirectories(&base, base.clone()).unwrap();
        let names: Vec<_> = response.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["Alpha", "beta"]);
        assert!(response.entries.iter().all(|e| e.path.is_absolute()));
        assert_eq!(
            response.parent,
            base.parent().map(|p| p.to_string_lossy().to_string())
        );
        assert_eq!(response.home, base.to_string_lossy().to_string());

        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn range_parsing() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=0-2000", 1000), Some((0, 999)));
        assert_eq!(parse_range("bytes=1000-", 1000), None);
    }
}
