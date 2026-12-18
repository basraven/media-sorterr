# media-sorterr — Architecture

> Status: initial scaffold (v0.1). This document is the source of truth for crate
> boundaries, configuration, and on-disk formats. Implementation notes track
> status in `docs/IMPLEMENTATION_PLAN.md` and in Beads (`bd list`).

## 1. Product invariant: two commits, never one

```
              ┌──────────────────────────── Commit 1 (read-only) ───────────────────────────┐
 landing zone │ scan → settle → probe → hash → cluster → infer → target paths → PLAN (draft)  │
              └───────────────────────────────────────────────────────────────────────────────┘
                                              │
                                      Web GUI review / edit / deny / approve
                                              │
              ┌──────────────────────────── Commit 2 (explicit approval) ────────────────────┐
              │ execute approved items only → copy/rename → verify → run record → archive index   │
              └───────────────────────────────────────────────────────────────────────────────┘
```

* Commit 1 never opens a source file for writing, renames it, or deletes it.
* Commit 2 is rejected unless the plan is in state `approved` (or `partially_approved`
  where every executable item carries an explicit `approved` decision).
* The executor re-hashes each source immediately before transferring. If the source
  changed since analysis, the item fails rather than archiving unknown bytes.
* Every approved execution writes a JSON run record that is updated
  atomically after each item, so a crash cannot lose the record of what moved.

## 2. Workspace / crate layout

```
media-sorterr/
├── Cargo.toml                     # [workspace] + shared dependency versions
├── crates/
│   ├── core/                      # media-sorterr-core — no HTTP, no UI, no I/O policy leaks
│   │   └── src/
│   │       ├── config.rs          # TOML/env schema, defaults, validation
│   │       ├── settings.rs        # shared settings apply/auto-detect/validate/save
│   │       ├── storage.rs         # shared media checks, storage status, active-run guard
│   │       ├── lock.rs            # cross-process per-work-dir mutation lock
│   │       ├── types.rs           # MediaMetadata, plan, cluster, run record, decisions
│   │       ├── error.rs
│   │       ├── pathfmt.rs         # tokens, sanitization, collision suffixes
│   │       ├── archive_structure.rs # read-only inference of existing archive folder/file templates
│   │       ├── settling.rs        # persisted partial-write guard
│   │       ├── scanner.rs         # read-only landing-zone walk
│   │       ├── cluster.rs         # time/GPS + scene-change clustering, evidence, confidence
│   │       ├── planner.rs         # analysis orchestration + plan construction
│   │       ├── executor.rs        # EXDEV-safe copy/move, verify, rollback
│   │       ├── store.rs           # atomic JSON state, plans, run records, archive index
│   │       ├── hash.rs            # streaming SHA-256
│   │       └── traits.rs          # MediaProbe / InferenceBackend / Geocoder
│   ├── media/                     # media-sorterr-media — format + visual + enrichment adapters
│   │   └── src/
│   │       ├── probe.rs           # JPEG/TIFF EXIF, MP4/QuickTime, image dimensions
│   │       ├── filename_time.rs   # camera/screenshot filename timestamp parsing
│   │       ├── mp4.rs             # pure-Rust mvhd box reader
│   │       ├── visual.rs          # resized features, dHash, 4x4 scene signature, video frames
│   │       ├── onnx.rs            # optional tract-onnx semantic embeddings + CLIP prompts
│   │       ├── inference.rs       # LocalHeuristic + OnnxBackend + RemoteWorker + device policy
│   │       ├── geocode.rs         # Nominatim + persistent cache
│   │       └── build.rs           # factory: Config -> Engine
│   ├── server/                    # media-sorterr-server — axum API, auth, jobs, ntfy, UI
│   │   └── src/
│   │       ├── lib.rs             # router + AppState
│   │       ├── api.rs             # REST handlers
│   │       ├── auth.rs            # forward-auth + explicit dev bypass
│   │       ├── jobs.rs            # in-process background job manager
│   │       ├── ntfy.rs            # completion / approval notifications
│   │       └── files.rs           # root-confined previews/browse
│   ├── cli/                       # media-sorterr — binary entry point
│   └── ...
├── ui/                            # dependency-free static GUI, embedded with include_dir!
├── config/                        # example.toml + test-content.toml
├── docs/
└── test-content/                  # user-provided fixtures (gitignored)
```

Why a workspace instead of one crate:

* `core` is testable without `tokio`, HTTP, or media decoders. It owns the safety
  invariants (approval gate, run record, EXDEV fallback, path sanitization).
* `media` can degrade independently (pure Rust now, optional FFmpeg/ONNX later)
  without changing planner or executor contracts.
* `server` is optional for library/CLI users; the embedded UI is plain files.
* `cli` is the only binary and wires feature flags (e.g. `--features onnx`).

There is no service mesh, no database server, and no prerequisite sidecar. Durable
state lives with the archive as JSON; disposable plans and caches live under
`paths.work_dir`. The only network calls are opt-in (Nominatim,
ntfy, remote inference, Authentik reverse proxy) and failures never block local
analysis or transfers.

## 3. Configuration (`TOML` + env overrides)

Loaded in this precedence order (last wins):

1. compiled defaults,
2. TOML file (`--config`, `MEDIA_SORTER_CONFIG`, or `./media-sorterr.toml`),
3. environment variables prefixed `MEDIA_SORTER_` with `__` for nesting,
4. `<archive_root>/.media-sorterr/settings.toml` saved by the web console.

Examples: `MEDIA_SORTER_PATHS__LANDING_ZONE=/incoming`,
`MEDIA_SORTER_TRANSFER__DEFAULT_MODE=copy`,
`MEDIA_SORTER_AUTH__MODE=forward_auth`.

The settings projection exposes live-editable fields, including both
`paths.landing_zone` and `paths.archive_root`; only `server.bind`,
`paths.work_dir`, `auth`, and `logging` remain startup-only. Saving a changed
`paths.archive_root` writes the settings override under both the previous and
new archive's `.media-sorterr/settings.toml` (so a restart still loads the new
path) and rebuilds the engine. The shared `core::settings` path is used by both
`PUT /api/settings` and offline `media-sorterr settings set`, including
automatic archive-layout detection when the archive root changes. CLI settings
writes do not hot-reload a separate running `serve`; restart it to pick them up.

Secrets are **never** placed in TOML values directly. The schema refers to env var
names (`token_env`, `client_secret_env`, `shared_secret_env`).

See `config/example.toml` for the full annotated schema. Key sections:

| Section | Purpose |
| --- | --- |
| `[server]` | bind address, public base URL, request body limits |
| `[paths]` | landing zone, archive root, work dir |
| `[scan]` | extensions, recursion, hidden-file policy, settling window |
| `[clustering]` | event gap, scene/semantic split thresholds, spatial split, extrapolation switches, default UTC offset |
| `[localization]` | language for generated group labels (`en`, `nl`, `es`, `de`) |
| `[folders]` | folder/filename templates, sanitization limits, collision policy |
| `[transfer]` | global default mode, hash verification, mtime preservation |
| `[dedupe]` | off/exact/perceptual, archive index checks |
| `[archive_dedup]` | archive scan mode, keeper policy, quarantine dir, comparison bound |
| `[archive_learning]` | sample archive folders, semantic/scene match thresholds, label voting |
| `[inference]` | backend (local/remote), optional ONNX model, video frames, device policy |
| `[geocoding]` | reverse-geocoding endpoint (Nominatim; enabled in example/Docker, coordinates leave the host), cache TTL |
| `[metadata]` | opt-in write-back / sidecar (never part of commit 1) |
| `[notifications.ntfy]` | server, topic, auth env, events |
| `[auth]` | `dev` / `forward_auth` / `oidc`, group allow-list |

### Authentication model

* `auth.mode = "forward_auth"` (recommended behind Authentik): trust
  `X-Authentik-Username` / `X-Authentik-Groups` **only** from configured
  `trusted_proxies`, optionally requiring a shared secret header matched against an
  env var. Missing identity → `401`.
* `auth.mode = "dev"` is an explicit local bypass. It refuses to start on a
  non-loopback bind unless `dev_bypass_confirm = true`. It is never the default.
* `auth.mode = "oidc"` is reserved for the native Authentik OIDC flow; the schema is
  present and the process fails closed with a clear error until enabled (tracked in
  Beads). Forward-auth already satisfies Authentik deployment without it.

### Inference / GPU policy

`InferenceBackend` is a trait with three implementations:

* `LocalHeuristic` — CPU, decoded/resized images → color/edge features + dHash +
  scene signature; safe on CPU-only machines and the default.
* `OnnxBackend` — optional `onnx` feature, pure-Rust `tract-onnx` CPU inference.
  Produces semantic embeddings and optional zero-shot/classification labels.
* `RemoteWorker` — HTTP JSON client for a GPU node; disabled unless
  `inference.backend = "remote"`. A remote worker must share the landing/archive
  storage or receive thumbnails; the request schema is versioned:
  `POST {remote_url}/v1/analyze` with
  `{"version":1,"items":[{"id","path","kind"}]}` →
  `{"results":[{id,perceptual_hash,labels,features,signature,embedding,confidence,error}]}`.

`inference.device = "gpu"` with a local backend logs a warning and runs on CPU.
The local ONNX backend is CPU-only; use `inference.backend = "remote"` for GPU
execution providers. This is deliberate: the default installation must run on a
CPU-only box with no model download at startup.

## 4. On-disk state and formats

Durable, archive-owned data (travels with the archive):

```
<archive_root>/.media-sorterr/
├── runs/<batch_id>.json       # Commit 2 audit + rollback source of truth
├── settings.toml              # Web GUI-edited config; applied after TOML/env
└── quarantine/<batch>/…       # archive-dedup quarantine (media, rollbackable)
```

Disposable work directory (`paths.work_dir`, OS temp by default; safe to delete):

```
<work_dir>/
├── observations.json          # settling guard (path, size, mtime, first/last seen)
├── archive-index.json         # sha256 -> archived path/size/batch/item
├── archive-labels.json        # folder label -> sampled signatures/embeddings
├── geocode-cache.json         # rounded lat/lon -> place + fetched_at
├── plans/<batch_id>.json      # Commit 1 output; mutable during review only
├── events.ndjson              # append-only audit trail (disposable)
└── thumbnails/                # preview cache
```

All JSON writes are **atomic**: serialize to `<name>.tmp-<pid>`, fsync, rename over the
target (same directory), then fsync the directory on Unix. Plans and run records are
pretty-printed for human inspection; event logs are NDJSON. Analysis never writes
into the archive; run records are created only by Commit 2, while settings saves
write only `settings.toml`.

### Analysis plan (Commit 1)

```jsonc
{
  "schema_version": 1,
  "kind": "landing",                 // landing | archive_dedup
  "batch_id": "batch-20261211T132500Z-a1b2c3d4",
  "created_at": "2026-12-11T13:25:00Z",
  "updated_at": "2026-12-11T13:27:10Z",
  "status": "draft",                 // draft|approved|executing|completed|partially_completed|failed|rolled_back|declined
  "landing_zone": "/incoming",
  "archive_root": "/archive",
  "folder_template": "{year}/{month}-{activity}",
  "filename_template": "{original_name}",
  "default_transfer_mode": "copy",
  "clusters": [
    {
      "id": "cluster-3f2a",
      "label": { "value": "nature-outing", "source": "visual_inference", "confidence": 0.54 },
      "start": "2026-06-25T09:08:27",
      "end": "2026-06-25T11:25:36",
      "centroid": { "lat": 46.51, "lon": 6.63, "altitude_m": 372.0 },
      "place": { "city": "Lausanne", "country": "Switzerland", "provider": "nominatim" },
      "confidence": 0.71,
      "low_confidence": false,
      "decision": "pending",            // pending|approved|denied
      "item_ids": ["item-...", "..."],
      "visual_summary": { "labels": [{"label":"nature","score":0.6}], "confidence": 0.4 },
      "warnings": []
    }
  ],
  "items": [
    {
      "id": "item-8f2a1c0e",
      "source_path": "/incoming/20260625_090827.jpg",
      "relative_source": "20260625_090827.jpg",
      "size_bytes": 2335376,
      "modified_at": "2026-12-11T13:18:00Z",
      "sha256": "…",
      "perceptual_hash": "f0e1c2…",       // 64-bit dHash, hex
      "metadata": { "kind": "photo", "width": 4032, "height": 3024,
                    "capture_time": "2026-06-25T09:08:27", "gps": {…},
                    "make": "samsung", "model": "Galaxy S25", … },
      "inferred": {
        "capture_time": { "value": "2026-06-25T09:08:27", "source": "exif", "confidence": 1.0 },
        "gps":          { "value": {…}, "source": "exif", "confidence": 1.0 },
        "city":         { "value": "Lausanne", "source": "reverse_geocode", "confidence": 0.9 },
        "activity":     { "value": "nature-outing", "source": "visual_inference", "confidence": 0.54 },
        "utc_offset_minutes": { "value": 120, "source": "exif", "confidence": 1.0 },
        "confidence": 0.77,
        "low_confidence": false
      },
      "target_dir": "2026/06-nature-outing",
      "target_name": "20260625_090827.jpg",
      "target_path": "/archive/2026/06-nature-outing/20260625_090827.jpg",
      "cluster_id": "cluster-3f2a",
      "decision": "pending",              // pending|approved|denied
      "transfer_mode": "copy",
      "overrides": {},                    // user edits; never destructive to inferred values
      "duplicate": { "kind": "none" },    // none|exact_hash|perceptual|already_archived
      "flags": ["inferred_time", "low_confidence_activity"],
      "warnings": []
    }
  ],
  "summary": {
    "items": 145, "approved": 0, "denied": 0, "pending": 145,
    "clusters": 9, "low_confidence_clusters": 3,
    "duplicates": 0, "already_archived": 0, "total_bytes": 2624642000
  },
  "warnings": []
}
```

User edits live in `overrides`; `inferred` remains as evidence. Effective display
values are override → inferred → template fallback. The target path is recomputed
whenever a decision/override changes, so the GUI always shows the exact paths that
Commit 2 will use.

### Archive-side dedup plans (`kind = "archive_dedup"`)

The archive is analyzed read-only and produces the **same** `AnalysisPlan` shape,
which lets it reuse the approval gate, executor, run record, and rollback:

* `clusters` are duplicate groups; their `warnings` carry the keeper path.
* `items` contain only non-keepers. `duplicate.of_path` points at the keeper.
* `target_dir`/`target_name` overrides point inside
  `<archive_root>/<archive_dedup.quarantine_dir>/<batch_id>/<original relative path>`.
* execution mode is fixed to `move`; approved files are quarantined, never
  deleted. The run record restores them on rollback.
* quarantine paths are excluded from future archive scans and the archive index.
* keeper policy: `oldest`, `newest`, `largest`, `shortest_path`.
* perceptual comparison is bounded by `max_perceptual_compare`; beyond that the
  scan warns and falls back to exact grouping.

This is still two commits: scanning writes only the draft plan; nothing is moved
until the reviewer approves the plan and chooses **Execute**.

### Run record / rollback manifest (Commit 2)

```jsonc
{
  "schema_version": 1,
  "batch_id": "batch-…",
  "created_at": "2026-12-11T13:30:00Z",
  "updated_at": "2026-12-11T13:31:12Z",
  "mode": "copy",                       // default mode for this execution
  "status": "completed",                // executing|completed|partially_completed|failed|rolled_back
  "archive_root": "/archive",
  "items": [
    {
      "item_id": "item-8f2a1c0e",
      "source_path": "/incoming/20260625_090827.jpg",
      "destination_path": "/archive/2026/06-nature-outing/20260625_090827.jpg",
      "transfer_mode": "copy",
      "size_bytes": 2335376,
      "source_sha256": "…",
      "destination_sha256": "…",
      "status": "copied",                // pending|copied|moved|verified|skipped_duplicate|failed|rolled_back
      "error": null,
      "started_at": "…",
      "finished_at": "…"
    }
  ],
  "rollback": null                     // filled with timestamp/results after undo
}
```

Rollback rules:

* `copy`: require destination hash to match the run record, then delete the created copy;
  never touch the source.
* `move`: require destination hash, restore to the original source path (rename, or
  copy+verify+delete across devices). If the source path is occupied by identical
  bytes, remove the archive copy; if occupied by different bytes, fail that entry.
* A single mismatched/absent file never aborts the whole rollback; each entry records
  `rolled_back` or `failed`, and the run record status becomes `partially_completed`.

### Cross-filesystem moves (`EXDEV`)

`move` first attempts `std::fs::rename` (atomic on the same filesystem). On
`EXDEV`/`ERROR_NOT_SAME_DEVICE` it copies to a sibling temp file, verifies size and
SHA-256 against the pre-move source hash, atomically renames temp → destination, and
only then deletes the source. Any failure leaves the source and destination temp
file in place and records the error; the source is never deleted before verification.

## 5. Settling, clustering, and confidence

* **Settling:** every scan records `(size, mtime)`. A file is eligible only after both
  remain unchanged for `scan.settle_window_secs`. Observations persist across restarts.
  With `settle_max_wait_secs > 0` the analysis job waits for already-known files to
  settle before planning (new arrivals after the wait begin are handled next run).
* **Clustering:** sort by effective capture time; start a new event when the gap
  exceeds `clustering.gap_hours` (default 6). Inside that session cap, a pause longer
  than `clustering.event_gap_minutes` (default 30) starts a new event unless the
  scene signature is nearly unchanged (`clustering.visual_bridge_threshold`).
  When visual analysis is available, a larger scene change also splits an event
  (`clustering.visual_split_threshold`), except inside rapid bursts
  (`clustering.visual_min_gap_seconds`). If both clusters have GPS and the jump
  exceeds `clustering.spatial_split_km`, split as well. Optional cluster-centroid
  extrapolation fills missing GPS for nearby members. Missing UTC offsets are
  borrowed from neighbors, derived from filename-vs-QuickTime differences, or taken
  from `clustering.default_utc_offset_minutes`; UTC QuickTime times are converted to
  local before folder paths are resolved.
* **Scene signatures:** each analyzed image gets a compact 4x4 YCbCr layout
  signature. It is not a semantic embedding, but it is cheap, exposure-tolerant,
  and effective at separating "different room/place/setting" from "another frame
  of the same moment". The same signal is stored on `VisualResult`, so a remote
  worker can return a stronger embedding later without changing the planner.
  Videos optionally contribute one or more `ffmpeg` keyframes; without `ffmpeg`
  they remain metadata-only.
* **Semantic embeddings:** the optional `onnx` feature adds a pure-Rust
  `tract-onnx` backend. It accepts a user-supplied vision model and stores an
  L2-normalized embedding on `VisualResult` and `ClusterMember`. When both
  adjacent items have embeddings, clustering uses cosine distance
  (`semantic_split_threshold` / `semantic_bridge_threshold`) instead of the
  coarse scene layout. A 512-dimensional CLIP ViT-B/32 model also gets zero-shot
  activity labels from the bundled prompt embeddings in
  `crates/media/assets/clip_vit_b32_prompts.json`. The CLIP ViT-B/32 image
  encoder itself is embedded in the binary behind the `onnx` feature, so no
  external model download is needed. GPU providers remain the remote worker's
  job; the local ONNX backend is CPU-only. See
  [`docs/SEMANTIC.md`](SEMANTIC.md) for tuning.
* **Grouping evidence:** every event boundary records a `grouping_note` (time gap,
  GPS jump, visual scene change, or semantic change) that is shown in the review
  UI.
* **Confidence:** blend of evidence coverage (EXIF time, GPS, device), burst
  tightness, cluster size, and visual-label agreement. Clusters below
  `clustering.low_confidence_threshold` are flagged in the plan and the GUI; the
  activity label's own confidence is shown independently. Low confidence never blocks
  approval; it guides review.

## 6. Metadata, enrichment, and write-back

Read-only enrichment (always part of Commit 1):

1. EXIF/QuickTime metadata (time, offset, GPS, make/model, orientation, dimensions,
   duration, codec).
2. Filename patterns (`YYYYMMDD_HHMMSS`, `PXL_…`, `IMG_…`, common screenshot forms).
3. File mtime as the last-resort timestamp.
4. Cluster-neighbor extrapolation for time/GPS/device (marked
   `cluster_neighbor`, lower confidence, never silently presented as EXIF).
5. Optional reverse geocoding of cluster centroids (cached, rate-limited). The
   `Place` record carries city/locality, neighbourhood, country, OSM
   category/type and feature name. When enabled, cluster activity labels use
   category evidence first (`leisure/park` → park visit, `amenity/restaurant` →
   meal out, `highway/path` → walk, etc.), then visual labels, then time-of-day.
   The location suffix prefers the named feature, then city, then neighbourhood.
6. Recurring-place post-processing: cluster centroids that recur within ~250 m on
   at least three distinct days are relabelled `At home - <city>` (when morning
   and evening visits also recur) or `Frequent spot - <city>`; this only upgrades
   weak time-of-day fallbacks, never OSM-category or strong visual evidence.
7. Optional local visual analysis → activity candidates + dHash + scene signature.
8. Archive-label learning (`[archive_learning]`): sample a few representative
   files per archive folder, store their scene signatures in
   `<work_dir>/archive-labels.json`, and vote for a folder label when a new cluster
   resembles that folder. Generic app-generated folder names are ignored. Labels
   learned this way use `ValueSource::ArchiveLabel` and include vote/similarity
   evidence in the plan.

Write-back (opt-in, Commit 2 only, `metadata.write_back = true`):

* With `metadata.sidecar_xmp = true`, the executor writes an XMP sidecar next to
  each approved destination containing the selected inferred/overridden fields
  (`gps`, `capture_time`, `activity`, `city`, `country`, `make`, `model`). The
  sidecar path is recorded in the run record; rollback removes it (copy mode) or moves
  it back beside the restored source (move mode).
* Rewriting original EXIF tags is not implemented; the config validates and warns
  if write-back is enabled without sidecar mode.
* Read-only analysis never writes metadata and never depends on write-back.

## 7. Deduplication

* Exact: streaming SHA-256, compared within the plan and against
  `archive-index.json`. Exact duplicates inside a plan default to `denied` (the
  earliest file wins) and are clearly shown; the reviewer can override.
  On first run the archive index is seeded from existing archive files
  (`dedupe.index_archive_on_first_run`, default on).
* Perceptual: 64-bit dHash for decodable images (Hamming threshold, default 8).
  Videos require optional frame sampling (FFmpeg) and are skipped by default.
* Already archived: archive index hit; default `denied` unless
  `dedupe.reimport_already_archived = true`.
* The archive index is updated only after verified transfers, and rollback removes
  the corresponding entries.
* **Archive dedup:** archive analysis groups exact SHA-256 duplicates and optional
  perceptual near-duplicates, chooses a keeper, and proposes the remaining copies
  for quarantine. It is a Commit 1 plan; approved items are moved to
  `<archive_root>/<quarantine_dir>/<batch>`, recorded, and rollback-restorable.
  Quarantine is excluded from scans/indexing. Deletion is intentionally not
  offered; operators can inspect and purge quarantine separately.

## 8. API surface (initial)

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/health` | liveness + version |
| `GET` | `/api/config` | redacted effective config |
| `POST` | `/api/analyze` | Commit 1 as a background job |
| `POST` | `/api/analyze-archive` | read-only archive dedup scan (draft quarantine plan) |
| `GET` | `/api/settings` | editable settings projection + startup-only list |
| `PUT` | `/api/settings` | validate, persist, rebuild engine, and live-apply settings; changing `archive_root` to an existing library may scan its layout and update templates when `folders.auto_detect_from_archive` is enabled |
| `POST` | `/api/archive-structure/scan` | read-only scan of the configured archive folders; returns detected `folder_template`/`filename_template`, coverage, confidence, examples, warnings |
| `POST` | `/api/archive-structure/apply` | scan and persist the detected templates to settings; returns `{applied, archive_structure_applied, settings, saved_to, archive_structure}` with `saved_to: null` on a no-op |
| `GET` | `/api/storage` | landing/archive folder existence and media presence (`landing_exists`, `landing_has_media`, `archive_exists`, `archive_has_media`) |
| `GET` | `/api/directories?path=…` | folder-picker listing of `home`, `parent`, and subdirectories |
| `GET` | `/api/whoami` | authenticated identity/groups for the admin console |
| `GET` | `/api/jobs`, `/api/jobs/:id` | progress polling |
| `POST` | `/api/jobs/:id/cancel` | request cooperative cancellation (analysis, execution, rollback) |
| `GET` | `/api/plans` | plan summaries |
| `GET` | `/api/plans/:id` | full plan |
| `PATCH` | `/api/plans/:id/items/:item_id` | decision/overrides |
| `POST` | `/api/plans/:id/items/bulk` | bulk approve/deny selected items |
| `PATCH` | `/api/plans/:id/clusters/:cluster_id` | cluster label/decision/mode; omit `transfer_mode` to leave it unchanged, send `null` to clear it so the cluster inherits the plan default (CLI: `--transfer-mode inherit`) |
| `POST` | `/api/plans/:id/approve` | approval gate (Commit 2 precondition) |
| `POST` | `/api/plans/:id/execute` | Commit 2 as a background job |
| `GET` | `/api/runs`, `/api/runs/:id` | transfer audit |
| `POST` | `/api/runs/:id/rollback` | undo a batch |
| `GET` | `/api/preview?path=…` | root-confined media preview (range-capable) |
| `GET` | `/api/thumbnail?path=…&w=…` | cached, root-confined JPEG thumbnail |
| `GET` | `/api/browse?root=landing\|archive&path=…` | root-confined tree |

Only one run is active at a time. `POST /api/analyze` and
`POST /api/analyze-archive` return `409 Conflict` while a job is active or a plan
is in `draft`, `approved`, or `executing` state, and when the target landing or
archive folder is empty or contains no supported media. `GET /api/storage`
reports folder existence and media presence so the console can open the folder
picker when a folder is empty.

Every mutating endpoint is protected by the configured auth mode. Preview/browse
canonicalize paths and reject anything outside the configured roots, including
symlink escapes.

### Offline-first CLI parity

Every command except `serve` works directly against local config/work/archive
state without a running server. The CLI reuses the same `core` modules as the
API: `core::settings` (apply/auto-detect/validate/persist settings),
`core::storage` (`directory_has_media`, `storage_status`, `media_missing_message`,
`active_run_guard`), `core::planner` edit/decline/reopen/approve guards, and
`core::archive_structure` detection. Commands are `scan`, `scan-archive`,
`detect-archive-structure`, `settings` / `settings set`, `plans`, `show`,
`edit-item`, `edit-items`, `edit-cluster`, `decline`, `reopen`, `approve`,
`execute`, `rollback`, `runs`, `show-run`, `storage`, `config`, and `update`.
Read commands expose `--json` (and existing `config`/`show` remain JSON);
`edit-item` supports repeatable `--clear <field>` and full `--overrides-file
<file|->` replacement, while `edit-cluster --transfer-mode inherit` clears the
cluster override. `scan --wait` is the intentional CLI-only opt-in to settling
waits; without it `scan` imports only already-settled files.

Both server and CLI mutations acquire `core::lock::ProcessLock` at
`<work_dir>/.mutation.lock`. The lock is advisory, exclusive, reentrant within a
process (so the server can hold it across a background job while in-process
settings/edits re-enter), and fails immediately across processes with a clear
contention error. The shared on-disk settings file is the interchange format:
settings saved by the web console under `<archive_root>/.media-sorterr/settings.toml`
are loaded automatically by offline CLI commands (and `settings set` writes the
same file for the GUI to load on server restart). Server-only features remain
live job cancellation/hot-reload of in-memory state, browser
browse/preview/thumbnail, and `/healthz`/`/whoami`; CLI settings writes require
restarting a running `serve` to appear there.

## 9. Trade-offs: pure Rust vs optional native fallbacks

| Concern | Default (pure Rust) | Optional fallback | Trade-off / plan |
| --- | --- | --- | --- |
| EXIF | `kamadak-exif` | `exiftool` shell | Pure Rust covers JPEG/TIFF EXIF and GPS; HEIC/RAW nuances are better with exiftool. Keep shell fallback opt-in only; never required. |
| Video metadata | hand-rolled `mvhd` + `mp4parse` boxes | `ffprobe` | Pure Rust reads MP4/MOV container time, duration, dimensions/codecs; fragmented/odd containers and frame-level analysis need FFmpeg. Feature-gated fallback. |
| Video thumbnails / perceptual hash | none by default | FFmpeg frame sampling | Avoid a mandatory multi-hundred-MB dependency; surface "perceptual dedupe unavailable for video" in the GUI. |
| Image decode / dHash | `image` + in-house dHash | `img_hash` | No extra native libs; decode cost bounded by 64×64 resize. |
| Inference | local CPU heuristics + optional `tract` ONNX | local GPU providers / remote GPU worker | Default must run CPU-only with no model download. ONNX is opt-in and CPU-only; remote worker is the GPU path. |
| HTTP/TLS | `axum` + `reqwest` `rustls` | OpenSSL | No system OpenSSL requirement. |
| Geo | Nominatim HTTP (enabled in example/Docker) | local GeoNames/SQLite | Offline reverse geocoding is a large data dependency; disable `geocoding.enabled` for fully offline runs. Responses are cached. |
| DB | JSON files + atomic rename | SQLite | Single-process planner/executor does not need relational queries or concurrent writers; JSON is inspectable and portable. Revisit only for multi-user concurrency. |
| Auth | forward-auth headers / dev bypass | native OIDC | Forward-auth is how Authentik commonly fronts internal apps and avoids session/token storage in the app. Native OIDC is a follow-up. |

Windows notes: path sanitization handles reserved names (`CON`, `PRN`, `AUX`, `NUL`,
`COM1..`, `LPT1..`), trailing dots/spaces, illegal characters, and long-segment
truncation. File operations use Rust `std` APIs; `EXDEV` is mapped for both Unix and
Windows (`ERROR_NOT_SAME_DEVICE`). No SMB/NFS/mount management is implemented:
directories are expected to be mounted by the host/container runtime.

## 10. Failure and safety model

* Analysis failures are isolated per file (warning + low confidence), not fatal.
* Plan writes are atomic; a crash leaves the previous plan intact.
* Execution re-verifies source size/hash, writes a per-item run record before/after each
  transfer, and never removes a source before destination verification.
* Duplicate/collision handling defaults to no-overwrite.
* Rollback verifies content hashes before deleting or restoring.
* ntfy and reverse geocoding are best-effort; network failures are logged and never
  block commit 1 or 2.
* Jobs are in-process; a restart loses progress display. Run records live with the
  archive; draft plans survive until the disposable work directory is cleaned.
* Only one run is active at a time: analysis requests are rejected with
  `409 Conflict` while a job is active or a plan is in `draft`, `approved`, or
  `executing` state.
