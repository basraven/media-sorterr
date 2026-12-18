# Configuration reference

media-sorterr reads configuration in this order (later wins):

1. built-in defaults;
2. the TOML file (`--config`, `MEDIA_SORTER_CONFIG`, or `./media-sorterr.toml`);
3. `MEDIA_SORTER_*` environment variables;
4. `<archive_root>/.media-sorterr/settings.toml` saved by the web console.

The canonical example with comments is [`config/example.toml`](../config/example.toml).
Most sections below can be edited live from **Settings**: common fields (folders
and common behavior) are shown first, and tuning options live under **Advanced
settings**. Only `server.bind`, `paths.work_dir`, `auth`, and `logging` are
startup-only.

Environment variables use the section and key separated by double underscores:

```bash
MEDIA_SORTER_SERVER__BIND=0.0.0.0:8888
MEDIA_SORTER_PATHS__LANDING_ZONE=/srv/incoming
MEDIA_SORTER_NOTIFICATIONS__NTFY__TOPIC=media-alerts
```

Secret settings store the **name** of an environment variable, never the value.

## Server

| Setting | Default | Meaning |
| --- | --- | --- |
| `server.bind` | `127.0.0.1:8787` | Listen address. Loopback by default. Startup-only. |
| `server.public_url` | unset | Base URL used in notification links. |
| `server.max_body_bytes` | `2097152` | Maximum JSON body for edits/approvals. |

## Paths

| Setting | Default | Meaning |
| --- | --- | --- |
| `paths.landing_zone` | `./landing` | Folder where new media arrives. Read-only during analysis. Created on `serve` startup or when saved in Settings if it is missing. Editable live in **Runs** and **Settings**; if it is empty or has no supported media, **Analyze landing** prompts with the folder picker. |
| `paths.archive_root` | `./archive` | Folder where sorted media is written. Editable live in **Runs** and **Settings**; if it is empty or has no supported media, **Scan archive** prompts with the folder picker. Changing it saves the settings override under both the old and new archive metadata directories and rebuilds the engine. |
| `paths.work_dir` | OS temp | Disposable plans, caches, and thumbnails. Defaults to a per-archive folder under the system temp directory. Startup-only. |
| `paths.create_archive_root` | `true` | Create a missing archive folder when settings are saved or on first execution. Never during analysis. |

Durable app data lives with the archive under `.media-sorterr/`: run records in
`runs/`, UI-saved settings in `settings.toml`, and deduplication quarantine.
Everything in `paths.work_dir` is disposable: plans, settling observations,
archive index/label caches, geocode cache, events, and thumbnails. Delete it at
any time; the app re-scans or re-fetches as needed. See
[ARCHITECTURE.md](ARCHITECTURE.md#4-on-disk-state-and-formats).

`paths.state_dir` from 0.1.x was removed. Use `paths.work_dir` for scratch space;
run records and UI settings now live in the archive. An old state directory is
ignored and can be deleted (its plans and run records are not migrated).

## Scan / import rules

| Setting | Default | Meaning |
| --- | --- | --- |
| `scan.recursive` | `true` | Descend into subfolders. |
| `scan.follow_symlinks` | `false` | Follow symlinks (must still resolve inside the landing zone). |
| `scan.ignore_hidden` | `true` | Skip dotfiles, `@eaDir`, `#recycle`, etc. |
| `scan.settle_window_secs` | `10` | Wait until a file stops changing before importing it. |
| `scan.settle_max_wait_secs` | `30` | Give up waiting after this long and defer the file to the next run. `0` imports only already-settled files. |
| `scan.max_probe_concurrency` | `4` | Files inspected in parallel. Higher is faster but heavier. |
| `scan.extension_filter` | `"include"` | `include` imports only the listed types; `exclude` imports every recognized media type except the listed ones. |
| `scan.include_extensions` | common photo/video types | Extensions used in `include` mode. Must not be empty in that mode. |
| `scan.exclude_extensions` | `[]` | Extensions skipped in `exclude` mode. Empty = all supported types. |

Supported types are the recognized photo/video extensions (`jpg`, `jpeg`, `png`,
`tif`, `tiff`, `heic`, `heif`, `webp`, `avif`, `dng`, `cr2`, `nef`, `arw`, `raf`,
`orf`, `rw2`, `mp4`, `mov`, `m4v`, `3gp`, `mkv`, `webm`, `avi`, `mpg`, `mpeg`,
`wmv`, `mts`, `m2ts`). Unknown extensions are never imported in `exclude` mode.

## Clustering / grouping

| Setting | Default | Meaning |
| --- | --- | --- |
| `clustering.gap_hours` | `6.0` | Absolute session cap. Files taken further apart than this always start a new event. |
| `clustering.spatial_split_km` | `100.0` | Files taken further apart start a new event, even within the time gap. |
| `clustering.event_gap_minutes` | `30` | Start a new event after this pause unless the scene is almost unchanged. |
| `clustering.visual_grouping` | `true` | Use image scene signatures to split events inside a time window. |
| `clustering.visual_split_threshold` | `0.05` | Scene-distance threshold for a visual split (0–1, lower splits more often). |
| `clustering.visual_min_gap_seconds` | `300` | Never split a rapid burst on vision alone inside this window. |
| `clustering.visual_bridge_threshold` | `0.025` | Allow a longer event gap when the scene is nearly unchanged; `0` disables bridging. |
| `clustering.semantic_split_threshold` | `0.25` | Cosine distance for a semantic split when an ONNX/remote embedding is available. |
| `clustering.semantic_bridge_threshold` | `0.10` | Cosine distance allowed to bridge a longer gap. |
| `clustering.extrapolate_time` | `true` | Fill missing capture times from neighbours in the same event. |
| `clustering.extrapolate_gps` | `true` | Fill missing GPS from neighbours. |
| `clustering.extrapolate_device` | `true` | Fill a missing camera from neighbours. |
| `clustering.neighbor_max_gap_minutes` | `240` | Only borrow details from neighbours within this window. |
| `clustering.low_confidence_threshold` | `0.62` | Plans below this score are flagged for review (0–1). |
| `clustering.activity_confidence_threshold` | `0.55` | Activity guesses below this are flagged (0–1). |
| `clustering.min_cluster_size_for_confidence` | `3` | Small groups are treated as less certain. |
| `clustering.default_utc_offset_minutes` | unset | Offset assumed when a file has no timezone, in minutes east of UTC (60 = CET). |

## Language

| Setting | Default | Meaning |
| --- | --- | --- |
| `localization.language` | `"en"` | Language for generated group labels: `en`, `nl`, `es`, or `de`. Manual and archive labels are preserved as written. |

## Folders and names

| Setting | Default | Meaning |
| --- | --- | --- |
| `folders.folder_template` | `{year}/{month}-{activity}` | Destination folder pattern. |
| `folders.filename_template` | `{original_name}` | File name pattern; the original extension is appended unless `{ext}` is present. |
| `folders.sanitize_max_segment_len` | `120` | Maximum length of a folder or file-name segment. |
| `folders.on_collision` | `"rename"` | `rename` adds a suffix; `skip` leaves the existing file. Overwriting is intentionally unsupported. |
| `folders.collision_suffix` | `"-{n}"` | Suffix template for renamed collisions. |
| `folders.auto_detect_from_archive` | `true` | When `paths.archive_root` is changed to an existing library and the templates were not edited, scan its folders and update the templates to match. |

Template tokens: `{year}`, `{month}`, `{day}`, `{weekday}`, `{activity}`,
`{device}`, `{make}`, `{model}`, `{city}`, `{country}`, `{original_name}`,
`{filename}`, `{ext}`, `{cluster}`.

### Matching an existing archive layout

If your archive already contains files, media-sorterr can infer the folder and
file-name templates from it:

```bash
media-sorterr detect-archive-structure            # preview only
media-sorterr detect-archive-structure --apply    # save detected templates
media-sorterr detect-archive-structure --json     # full machine-readable report
media-sorterr detect-archive-structure --apply --json  # report + applied envelope
```

With `--apply --json`, the output is an apply envelope:
`{ "applied": bool, "archive_structure_applied": bool, "settings": …,
"saved_to": <path|null>, "archive_structure": { … } }`. `saved_to` is `null`
when the current templates already match and no file was written.

In the web console, open **Settings → Folders** and use **Scan archive** to
preview the detected patterns, match coverage, confidence, examples, and
warnings, then **Apply detected layout** to save them. Changing the archive
folder in the UI or folder picker triggers the same scan automatically when
`folders.auto_detect_from_archive = true`, unless the templates were also edited
in that save.

The scan is read-only and looks only at directory and file names (never file
contents). It skips `.media-sorterr`, the quarantine folder, hidden folders when
`archive_dedup.ignore_hidden = true`, and non-media files. Date components are
mapped to `{year}`, `{month}`, `{day}`, `{weekday}`, `{activity}` tokens,
preserving separators such as `-` or `_`; stable category folders and common
date-prefixed folder names are kept as literals. Filename patterns are only
changed when a consistent date pattern covers most files.

## Transfers

| Setting | Default | Meaning |
| --- | --- | --- |
| `transfer.default_mode` | `"copy"` | `copy` keeps the source; `move` removes it after verification. |
| `transfer.verify_source_unchanged` | `true` | Re-hash sources immediately before transfer; changed files fail. |
| `transfer.preserve_mtime` | `true` | Keep the original modified time. |
| `transfer.require_all_items_decided` | `true` | Refuse approval/execution while any item is pending. |

## Duplicates on import

| Setting | Default | Meaning |
| --- | --- | --- |
| `dedupe.mode` | `"exact"` | `off`, `exact` (SHA-256), or `perceptual` (adds dHash). |
| `dedupe.perceptual_threshold` | `8` | Maximum Hamming distance to call two images duplicates (0 = identical). |
| `dedupe.check_archive` | `true` | Compare incoming files against the archive index. |
| `dedupe.reimport_already_archived` | `false` | Import files already present in the archive. |
| `dedupe.index_archive_on_first_run` | `true` | Seed the archive index from existing files on first use (can be slow). |

## Duplicates in the archive

| Setting | Default | Meaning |
| --- | --- | --- |
| `archive_dedup.mode` | `"perceptual"` | `exact` or `perceptual`. |
| `archive_dedup.keeper` | `"oldest"` | Keep `oldest`, `newest`, `largest`, or `shortest_path`. |
| `archive_dedup.perceptual_threshold` | `8` | Similarity threshold for perceptual groups. |
| `archive_dedup.max_perceptual_compare` | `10000000` | Safety cap on pairwise comparisons. Above it, the scan falls back to exact dedup and warns. |
| `archive_dedup.quarantine_dir` | `".media-sorterr/quarantine"` | Quarantine folder relative to `archive_root`. Files are never deleted. |
| `archive_dedup.ignore_hidden` | `true` | Skip hidden folders during the archive scan. |

## Learning event names from the archive

| Setting | Default | Meaning |
| --- | --- | --- |
| `archive_learning.enabled` | `true` | Match new groups to scenes already filed under a named archive folder. |
| `archive_learning.max_samples_per_folder` | `3` | Representative photos sampled per archive folder. |
| `archive_learning.max_index_per_run` | `300` | Upper bound on archive photos analyzed per scan; the rest are sampled later. |
| `archive_learning.min_similarity` | `0.92` | Scene similarity (0–1) needed for a sample to vote when only scene signatures exist. |
| `archive_learning.min_embedding_similarity` | `0.70` | Cosine similarity needed for a semantic embedding match. |
| `archive_learning.allow_scene_signature_fallback` | `false` | Permit coarse scene-signature matching when no semantic embeddings exist. |
| `archive_learning.min_votes` | `2` | Minimum matching photos before a label is suggested. |
| `archive_learning.min_coverage` | `0.5` | Share of the new group that must match. |
| `archive_learning.override_geocoded` | `false` | Let archive folder names replace OSM category labels. |

The cache lives in `work_dir/archive-labels.json`. Generic names generated by
the app (`Morning photos`, `At home`, `Daytime video`, …) are ignored, so learning
does not reinforce placeholder labels. Archive labels use `ValueSource::ArchiveLabel`
and are shown with their match evidence in the review UI.

Archive learning prefers semantic embeddings from an ONNX or remote backend. With
the default `allow_scene_signature_fallback = false`, it stays dormant on a
heuristic-only build. Set it to `true` only if you accept coarser scene matching.

## Image analysis / inference

| Setting | Default | Meaning |
| --- | --- | --- |
| `inference.backend` | `"local"` | `local` heuristics, `onnx` local model (CPU), or `remote` worker. |
| `inference.device` | `"auto"` | `auto`, `cpu`, or `gpu`. Local backends are CPU-only; use a remote worker for GPU. |
| `inference.visual_analysis` | `true` | Look at image content for labels, scene signatures, and perceptual hashes. |
| `inference.video_frames` | `0` | Frames sampled per video with `ffmpeg` for content grouping. `0` keeps videos metadata-only (default). |
| `inference.max_image_pixels` | `80000000` | Skip decoding images larger than this. |
| `inference.onnx_model_path` | `""` | Custom local ONNX model. Empty uses the embedded CLIP ViT-B/32 encoder in `onnx` builds. |
| `inference.onnx_labels_path` | `""` | Optional classification labels, one per line; output size must match. |
| `inference.semantic_prompts_path` | `""` | Optional zero-shot prompt embeddings. Empty uses bundled CLIP ViT-B/32 prompts for 512-d models; `off` disables. |
| `inference.onnx_mean` | `[0.4815,0.4578,0.4082]` | Per-channel mean subtracted before inference. |
| `inference.onnx_std` | `[0.2686,0.2613,0.2758]` | Per-channel standard deviation divisor. |
| `inference.onnx_resize_shortest` | `224` | Shortest-edge resize before center crop. |
| `inference.onnx_top_k` | `5` | Maximum semantic labels returned per item. |
| `inference.onnx_output_size` | `512` | Fallback output size when the model declares a dynamic output shape. |
| `inference.semantic_min_similarity` | `0.22` | Minimum cosine similarity for a zero-shot prompt label. |
| `inference.semantic_logit_scale` | `100` | CLIP logit scale for prompt ranking. |
| `inference.remote_url` | `""` | Remote worker endpoint. |
| `inference.remote_api_key_env` | `MEDIA_SORTER_WORKER_TOKEN` | Environment variable that holds the worker token. |
| `inference.remote_timeout_secs` | `60` | Remote request timeout. |

`inference.video_frames > 0` shells out to `ffmpeg` for a representative frame
per video. The bundled container image intentionally omits FFmpeg and overrides
this to `0`; videos then use metadata-only analysis. Scene signatures and image
labels still work without FFmpeg.

Local ONNX inference is an optional build feature:

```bash
cargo build --release --features onnx
```

An `onnx` build embeds a quantized CLIP ViT-B/32 encoder, so it needs no external
model file. Set `inference.onnx_model_path` only for a custom model. The backend
reads the model's input/output shapes. A 512-dimensional CLIP image encoder gets
zero-shot labels from the bundled prompt embeddings. A classifier with a matching
`onnx_labels_path` gets mapped ImageNet-style labels. GPU execution providers are
not part of the pure-Rust local backend; use `inference.backend=remote` for a GPU
worker.

```toml
[inference]
backend = "onnx"
visual_analysis = true
onnx_model_path = ""                # empty = embedded CLIP ViT-B/32
semantic_prompts_path = ""          # bundled CLIP ViT-B/32 prompts
onnx_mean = [0.48145466, 0.4578275, 0.40821073]
onnx_std = [0.26862954, 0.26130258, 0.27577711]
onnx_resize_shortest = 224
semantic_min_similarity = 0.22
semantic_logit_scale = 100.0
```

If you use a different embedding model, set `semantic_prompts_path` to a JSON
file generated for that model, or `"off"` to keep embeddings for grouping and
archive matching without zero-shot labels.

## Geocoding / place names

| Setting | Default | Meaning |
| --- | --- | --- |
| `geocoding.enabled` | `true` | Send coordinates to the reverse-geocoding endpoint. Disable for fully offline analysis. |
| `geocoding.provider` | `"nominatim"` | Only `nominatim` is implemented. |
| `geocoding.endpoint` | Nominatim public endpoint | Nominatim-compatible reverse endpoint. |
| `geocoding.user_agent` | `media-sorterr/<version> ...` | User-Agent sent to the service. Identify your deployment. |
| `geocoding.cache_ttl_days` | `365` | Cache lifetime for lookups. |
| `geocoding.min_interval_ms` | `1100` | Minimum delay between lookups. Nominatim asks for ≤1 req/s. |

If geocoding is disabled, labels fall back to visual/time evidence and generic
activity names.

## Sidecar metadata

| Setting | Default | Meaning |
| --- | --- | --- |
| `metadata.write_back` | `false` | Write the details the app worked out into sidecar files during execution. |
| `metadata.sidecar_xmp` | `false` | Use XMP sidecars. Original photos are never rewritten; EXIF rewriting is not implemented. |
| `metadata.write_back_fields` | `["gps","capture_time"]` | Fields to include: `gps`, `capture_time`, `activity`, `make`, `model`, `city`, `country`. |

## Notifications (ntfy)

| Setting | Default | Meaning |
| --- | --- | --- |
| `notifications.ntfy.enabled` | `false` | Send push notifications. |
| `notifications.ntfy.server` | `https://ntfy.sh` | ntfy server base URL. |
| `notifications.ntfy.topic` | `""` | Topic to publish to. |
| `notifications.ntfy.priority` | `"default"` | `min`, `low`, `default`, `high`, `urgent`. |
| `notifications.ntfy.token_env` | `NTFY_TOKEN` | Environment variable holding an optional access token. |
| `notifications.ntfy.notify_on_job_complete` | `true` | Notify when an analysis/execution finishes. |
| `notifications.ntfy.notify_on_approval_required` | `true` | Notify when a draft plan needs review. |
| `notifications.ntfy.notify_on_failure` | `true` | Notify on failures. |

## Authentication (startup-only)

| Setting | Default | Meaning |
| --- | --- | --- |
| `auth.mode` | `"dev"` | `dev`, `forward_auth`, or `oidc` (reserved). |
| `auth.dev_bypass_confirm` | `false` | Required to allow dev mode on a non-loopback bind. |
| `auth.forward_auth.user_header` | `X-Authentik-Username` | Header with the authenticated user. |
| `auth.forward_auth.groups_header` | `X-Authentik-Groups` | Header with groups. |
| `auth.forward_auth.shared_secret_header` | `X-Media-Sorterr-Auth` | Header carrying the proxy secret. |
| `auth.forward_auth.shared_secret_env` | `MEDIA_SORTER_FORWARD_AUTH_SECRET` | Env var holding that secret. |
| `auth.forward_auth.trusted_proxies` | `[]` | Only trust forwarded headers from these peers. Empty = any peer (bind privately). |
| `auth.forward_auth.allowed_groups` | `[]` | Restrict access to these groups. Empty = any authenticated user. |
| `auth.oidc.*` | empty | Reserved for the native OIDC flow. |

## Logging (startup-only)

| Setting | Default | Meaning |
| --- | --- | --- |
| `logging.level` | `"info"` | `trace`, `debug`, `info`, `warn`, `error`; `RUST_LOG` overrides. |
| `logging.json` | `false` | Emit structured JSON logs. |

## Settings editor behavior

- **Settings** shows basic fields (both folders and common behavior) first and
  groups tuning options under an expandable **Advanced settings** area.
- Saving validates the effective configuration and rebuilds the engine and
  notification client before swapping them in.
- The CLI exposes the same settings offline:
  `media-sorterr settings [--json]` prints the effective editable projection,
  and `media-sorterr settings set --file <settings.json|-> [--json]` merges a
  partial JSON patch (or a `settings --json` envelope) onto the current
  settings, validates the whole configuration plus engine/notification setup,
  runs archive-layout auto-detection when the archive root changes, and writes
  the same override file atomically. Invalid input fails with the same
  field-specific error as the API and leaves the file untouched.
- **Web GUI settings are reusable from the CLI automatically.** Anything saved
  in **Settings** (or **Runs** folder pickers) is persisted to
  `<archive_root>/.media-sorterr/settings.toml`; the next CLI command started
  with the same `--config`/`MEDIA_SORTER_CONFIG` (or archive root) loads that
  override on top of the TOML/env config. There is no export or duplicate CLI
  configuration. Only startup-only values (`server.bind`, `paths.work_dir`,
  `auth`, `logging`) stay outside the saved file and must match in the config.
- **CLI settings writes do not hot-reload a running `serve`.** Restart the
  server to pick up changes written by the CLI. CLI commands themselves read the
  saved settings from disk when they start.
- `paths.landing_zone` and `paths.archive_root` can both be edited live from
  **Runs** folder cards or **Settings**, using the folder picker. The saved
  override lives at `<archive_root>/.media-sorterr/settings.toml`; when you
  change `paths.archive_root`, the override is saved under both the previous
  and the new archive's metadata directories (so a restart still loads the new
  path) and the engine is rebuilt. Run records stay in the archive where they
  were written, and startup-only settings (`server.bind`, `paths.work_dir`,
  `auth`, `logging`) still require a restart.
- Invalid values return a 400 with the exact field and reason; nothing is saved.
- Settings apply to new scans, plans, and jobs. Running jobs keep their snapshot.
- The file is written atomically with the same restrictive permissions as plans
  and run records.
- An unreadable override is ignored with a warning at startup rather than
  preventing the service from booting.
- The server and offline CLI share an exclusive per-work-directory mutation
  lock (`<work_dir>/.mutation.lock`). While a server job or plan mutation is
  active, another process is rejected with a clear error instead of racing on
  plans/settings/run records.
