# Configuration reference

media-sorterr reads configuration in this order (later wins):

1. built-in defaults;
2. the TOML file (`--config`, `MEDIA_SORTER_CONFIG`, or `./media-sorterr.toml`);
3. `MEDIA_SORTER_*` environment variables;
4. `<state_dir>/settings.override.toml` saved by the web console.

The canonical example with comments is [`config/example.toml`](../config/example.toml).
Most sections below can be edited live from **Settings**; the server bind, state
directory, auth, and logging cannot.

Environment variables use the section and key separated by double underscores:

```bash
MEDIA_SORTER_SERVER__BIND=0.0.0.0:8888
MEDIA_SORTER_PATHS__LANDING_ZONE=/srv/incoming
MEDIA_SORTER_NOTIFICATIONS__NTFY__TOPIC=media-alerts
```

Secret settings store the **name** of an environment variable, never the value.

## Server (startup-only)

| Setting | Default | Meaning |
| --- | --- | --- |
| `server.bind` | `127.0.0.1:8787` | Listen address. Loopback by default. |
| `server.public_url` | unset | Base URL used in notification links. |
| `server.max_body_bytes` | `2097152` | Maximum JSON body for edits/approvals. |

## Paths

| Setting | Default | Meaning |
| --- | --- | --- |
| `paths.landing_zone` | `./landing` | Folder where new media arrives. Read-only during analysis. |
| `paths.archive_root` | `./archive` | Folder where sorted media is written. |
| `paths.state_dir` | `./state` | Plans, ledgers, archive index, caches. Startup-only; cannot be changed in the UI. |
| `paths.create_archive_root` | `true` | Create the archive folder on first execution. Never during analysis. |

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
| `clustering.gap_hours` | `6.0` | Files taken further apart start a new event. |
| `clustering.spatial_split_km` | `100.0` | Files taken further apart start a new event, even within the time gap. |
| `clustering.extrapolate_time` | `true` | Fill missing capture times from neighbours in the same event. |
| `clustering.extrapolate_gps` | `true` | Fill missing GPS from neighbours. |
| `clustering.extrapolate_device` | `true` | Fill a missing camera from neighbours. |
| `clustering.neighbor_max_gap_minutes` | `240` | Only borrow details from neighbours within this window. |
| `clustering.low_confidence_threshold` | `0.62` | Plans below this score are flagged for review (0–1). |
| `clustering.activity_confidence_threshold` | `0.55` | Activity guesses below this are flagged (0–1). |
| `clustering.min_cluster_size_for_confidence` | `3` | Small groups are treated as less certain. |
| `clustering.default_utc_offset_minutes` | unset | Offset assumed when a file has no timezone, in minutes east of UTC (60 = CET). |

## Folders and names

| Setting | Default | Meaning |
| --- | --- | --- |
| `folders.folder_template` | `{year}/{month}-{activity}` | Destination folder pattern. |
| `folders.filename_template` | `{original_name}` | File name pattern; the original extension is appended unless `{ext}` is present. |
| `folders.sanitize_max_segment_len` | `120` | Maximum length of a folder or file-name segment. |
| `folders.on_collision` | `"rename"` | `rename` adds a suffix; `skip` leaves the existing file. Overwriting is intentionally unsupported. |
| `folders.collision_suffix` | `"-{n}"` | Suffix template for renamed collisions. |

Template tokens: `{year}`, `{month}`, `{day}`, `{weekday}`, `{activity}`,
`{device}`, `{make}`, `{model}`, `{city}`, `{country}`, `{original_name}`,
`{filename}`, `{ext}`, `{cluster}`.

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

## Image analysis / inference

| Setting | Default | Meaning |
| --- | --- | --- |
| `inference.backend` | `"local"` | `local` heuristic backend or `remote` worker. |
| `inference.device` | `"auto"` | `auto`, `cpu`, or `gpu`. The built-in backend is CPU-only and warns if GPU is requested. |
| `inference.visual_analysis` | `true` | Look at image content for labels and perceptual hashes. |
| `inference.max_image_pixels` | `80000000` | Skip decoding images larger than this. |
| `inference.onnx_model_path` | `""` | Local ONNX model path when built with the ONNX feature. |
| `inference.remote_url` | `""` | Remote worker endpoint. |
| `inference.remote_api_key_env` | `MEDIA_SORTER_WORKER_TOKEN` | Environment variable that holds the worker token. |
| `inference.remote_timeout_secs` | `60` | Remote request timeout. |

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

- Saving validates the effective configuration and rebuilds the engine and
  notification client before swapping them in.
- Invalid values return a 400 with the exact field and reason; nothing is saved.
- Settings apply to new scans, plans, and jobs. Running jobs keep their snapshot.
- The file is written atomically with the same restrictive permissions as plans
  and ledgers.
- An unreadable override is ignored with a warning at startup rather than
  preventing the service from booting.
