# media-sorterr

Self-contained, cross-platform (Linux/Windows) Rust media sorter with a strict
**Analyze → Approve → Execute** workflow and an embedded Web GUI.

* Watches a **landing zone** (read-only during analysis).
* Extracts EXIF/QuickTime metadata, GPS, camera/device details, dimensions and
  video duration/codec.
* Infers missing timestamps, GPS, device and UTC offset from cluster neighbors;
  QuickTime UTC times are converted to local when an offset is known (including
  a filename-vs-container offset estimate).
* **Place-aware cluster labels**: OSM reverse-geocoding categories/features
  (park, museum, restaurant, path, waterfront, etc.) and city/locality names are
  combined with visual/time evidence, e.g. `Meal out - Balto's`,
  `Walk - Mariamunsterpad`, or `At home - Hilversum`. Recurring GPS centroids
  across several days are inferred as home/frequent spots instead of generic
  time-of-day labels.
* Clusters bursts into events, infers activity labels and missing metadata, and
  surfaces confidence/provenance for every inferred value.
* Deduplicates against the current batch and the existing archive (exact SHA-256
  plus optional perceptual dHash). The archive index is seeded from existing
  files on first run unless disabled.
* Builds a pending plan with target paths; nothing moves until you approve it.
* Executes approved plans via verified copy or move (with `EXDEV`
  copy→verify→delete fallback), writing a rollback ledger per batch.
* Scans the **archive itself** for duplicate groups and proposes a reversible
  **quarantine** cleanup — again with the same approval gate.
* Optional Authentik forward-auth, ntfy notifications, reverse geocoding, and a
  remote GPU inference worker.

Detailed design: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).
Security notes: [`docs/SECURITY.md`](docs/SECURITY.md).
Phased work: [`docs/IMPLEMENTATION_PLAN.md`](docs/IMPLEMENTATION_PLAN.md) and Beads
(`bd list`).

## Quick start

```bash
cp config/example.toml media-sorterr.toml
# edit landing_zone, archive_root, state_dir, auth, transfer default

cargo run --release -- --config media-sorterr.toml serve
# open http://127.0.0.1:8787
```

The first run creates `state_dir` but **not** the archive. Press
**Analyze landing zone** (Commit 1). Review the plan, edit/deny/approve clusters
and items, then **Approve plan**. Only then does **Execute approved** become
available (Commit 2). The executor re-hashes every source before transferring.

Try the bundled fixtures:

```bash
cargo run -q -- --config config/test-content.toml scan
# or the GUI:
cargo run -q -- --config config/test-content.toml serve
```

> `./test-content` and `.local/` are gitignored. The fixtures are not moved by
> analysis; test execution uses copy mode into `.local/archive`. The fixture config
> disables visual analysis by default because decoding 2.5 GB of images is slow in
> a debug build; enable `inference.visual_analysis` (and preferably `--release`)
> to exercise scene labels/perceptual hashes.

## Web console

The embedded admin console includes an operations dashboard, persistent section
navigation, a collapsible sidebar / mobile drawer, command palette (`Ctrl/Cmd+K`),
global search, decision filters, per-group sorting and bulk approve/deny, item
detail sheets, cached thumbnails, a destination tree, low-confidence focus,
duplicates/keeper visibility, jobs with progress/events, ledgers with rollback,
and a read-only system/config page. Shortcuts: `/` search, `Ctrl/Cmd+B` sidebar,
`g` then `o/r/j/l/s` for sections, `Esc` closes panels.

## Two-commit safety model

1. **Commit 1 — analyze (read-only)**
   * Scan + settling guard, probe metadata, hash, visual features, cluster,
     extrapolate, reverse geocode (opt-in), dedupe, resolve target paths.
   * Persist `state/plans/<batch>.json`. Source files are never opened for write.
   * Low-confidence clusters, inferred values, duplicates and probe failures are
     flagged in the GUI.
2. **Review/approve**
   * Per cluster and per item: accept/deny, edit activity, capture time, city/
     country, GPS, target directory/name, transfer mode (copy/move).
   * Plan approval requires every item to be decided (`require_all_items_decided`).
3. **Commit 2 — execute (approved only)**
   * Refuse unless plan status is `approved` and a ledger does not already exist.
   * Re-verify source size/SHA-256. Refuse changed sources.
   * Copy to a sibling temp file, fsync, verify hash, atomic rename.
   * Move: atomic `rename`; on `EXDEV`/`ERROR_NOT_SAME_DEVICE`, copy→verify→delete
     source. The source is never deleted before verification.
   * Ledger updated atomically after each file; rollback is hash-verified.

## Archive-side dedup (quarantine, never delete)

`POST /api/analyze-archive` (or `media-sorterr scan-archive`) performs a read-only
scan of `archive_root`:

* exact SHA-256 grouping (all files) and optional perceptual dHash grouping
  (images; O(n²) comparison is bounded by `archive_dedup.max_perceptual_compare`);
* keeper selection by `oldest` (default), `newest`, `largest`, or `shortest_path`;
* a draft plan containing only the non-keeper duplicates;
* approved items are **moved** into
  `<archive_root>/<archive_dedup.quarantine_dir>/<batch_id>/...`;
* a normal ledger is written, so the entire cleanup can be rolled back (files
  restored to their original archive paths).

Nothing changes until plan approval. Quarantine files are excluded from future
archive scans and from the archive index. Actual deletion is intentionally not
implemented; inspect quarantine first.

## CLI

```text
media-sorterr serve
media-sorterr scan [--wait] [--json]
media-sorterr scan-archive [--json]
media-sorterr plans
media-sorterr show <batch_id>
media-sorterr approve <batch_id> [--all]
media-sorterr execute <batch_id> [--mode copy|move] [--dry-run]
media-sorterr rollback <batch_id>
media-sorterr config
```

Config resolution: compiled defaults → TOML (`--config`,
`MEDIA_SORTER_CONFIG`, or `./media-sorterr.toml`) → `MEDIA_SORTER_*` env vars with
`__` nesting, e.g. `MEDIA_SORTER_PATHS__LANDING_ZONE=/incoming`.

## Editable settings

The **Settings** view (`#view=system`) is a live settings editor, not a read-only page. It covers
paths, scanning/settling, clustering, templates, transfers, dedupe, archive
dedupe, inference, geocoding, metadata write-back, and ntfy. Saving:

1. validates the new effective config,
2. writes `<state_dir>/settings.override.toml` atomically,
3. rebuilds the engine and notification client,
4. applies the settings to new jobs immediately (running jobs keep their
   snapshot).

`server.bind`, `paths.state_dir`, `auth`, and `logging` remain startup/security
managed and are shown as read-only. The settings file is loaded after TOML/env on
the next start, so edits survive restarts. Authenticated users can change
operational settings; put the GUI behind Authentik/an admin-only group if
multiple people can reach it.

## Authentication

* `auth.mode = "forward_auth"` for Authentik reverse-proxy auth. Trusts
  `X-Authentik-Username`/`X-Authentik-Groups` only from `trusted_proxies`
  (exact IP or CIDR) and/or when `X-Media-Sorterr-Auth` matches the env-configured
  shared secret. Missing identity fails closed.
* `auth.mode = "dev"` is an explicit local bypass; it refuses a non-loopback bind
  unless `dev_bypass_confirm = true`.
* Native OIDC is tracked in Beads (`media-sorterr-4wt`); the config schema is
  present and fails closed until implemented.

## Environment / deployment

* No SMB/NFS/mount management: the host or container runtime mounts the landing
  zone and archive.
* State is atomic JSON/NDJSON under `state_dir`; no sidecar services or DB server.
* Optional network integrations (Nominatim, ntfy, remote inference) are opt-in;
  failures are non-fatal and do not block analysis or transfers.
* Docker:

```bash
docker build -t media-sorterr .
docker run --rm -p 8787:8787 \
  -v "$PWD/config:/config:ro" \
  -v /mnt/incoming:/incoming \
  -v /mnt/archive:/archive \
  -v media-sorterr-state:/state \
  -e MEDIA_SORTER_CONFIG=/config/docker.toml \
  media-sorterr serve
```

`config/docker.toml` binds `0.0.0.0` and uses the explicit unauthenticated dev
bypass for a quick local demo — put it behind Authentik/forward-auth or a private
network before exposing it. Mounts must be writable by the image's `media` user
(UID/GID created at build time).

## Optional dependencies / trade-offs

* Pure-Rust defaults: `kamadak-exif`, in-house MP4 `mvhd`/`tkhd` parser, `image`,
  in-house dHash, `axum`, `reqwest` + rustls.
* `--features ffmpeg-fallback`: uses `ffprobe` when pure-Rust video parsing fails
  or for broader containers; never required at startup.
* Video perceptual dedupe needs the optional FFmpeg frame-sampling path; this
  build reports it as unavailable.
* `inference.backend = "remote"` points at a future GPU worker. The local
  heuristic backend is CPU-only; `device = "gpu"` falls back with a warning until
  the optional ONNX backend lands (`media-sorterr-bap`).
* Metadata write-back is opt-in and sidecar-only: approved executions can write an
  XMP sidecar with inferred GPS/time/activity/place/device fields, ledgered and
  reverted on rollback. Rewriting original EXIF is not implemented.
* HEIC/RAW nuance may require the optional FFmpeg/exiftool path; the default
  reader falls back to filename/mtime and flags it.

## Tests

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

### Playwright visual/end-to-end check

The UI has a committed Playwright check (`tests/visual/`) that opens the running
server, tests the hamburger/sidebar, mobile drawer, review queue, contact-sheet
minis, collapsible plan details, command palette, no horizontal overflow, no
console/page errors, and writes screenshots for manual review:

```bash
# with the GUI running on :8888 and Chromium installed
cd tests/visual
npm install
MEDIA_SORTER_URL=http://127.0.0.1:8888 CHROMIUM_EXECUTABLE=/usr/bin/chromium npm test
```

Screenshots land in `.local/visual/` (gitignored). Use `VISUAL_OUTPUT=/path` to
override.

Validation performed during the scaffold:

* 145-file `test-content` scan → 145 items / 27 time clusters, with EXIF GPS,
  device, QuickTime UTC→local conversion, filename-date fallback, and timezone
  derivation; no source mutation.
* Full approved **copy** batch (145/145 files, ~2.5 GB) followed by ledger rollback
  → archive emptied, 145 sources unchanged.
* Archive dedup exact+perceptual grouping → keeper retained, duplicates
  quarantined, rollback restored original paths.
* Unit/integration coverage for sanitization/templates, settling, clustering,
  approval gate, copy/move/rollback, archive quarantine, and XMP sidecar write-back.

`test-content/` contains Samsung Galaxy S25 photos/videos with EXIF timestamps,
GPS, and several burst clusters for end-to-end validation. Debug-build visual
analysis is slow on the full 2.5 GB fixture; use `--release` for routine GUI runs.
