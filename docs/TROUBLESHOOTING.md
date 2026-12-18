# Troubleshooting

Start with `RUST_LOG=debug media-sorterr --config <file> serve` and reproduce the
problem. Plans live in the disposable work directory and run records live in
`<archive>/.media-sorterr/runs/`, so a failed run leaves them inspectable.

## The console refuses to start on my LAN address

```
auth.mode=dev on non-loopback bind is refused
```

Dev mode trusts every request, so it is limited to loopback. Use
`auth.mode = "forward_auth"` behind a proxy, or set
`auth.dev_bypass_confirm = true` **only** on a trusted private network. See
[GETTING_STARTED.md](GETTING_STARTED.md#authentication).

## Analysis finds no files

Check, in order:

1. **Extension filter** — in `include` mode the extension must be listed; in
   `exclude` mode unknown formats are ignored. The default list is common photos
   and videos.
2. **Settling** — files still being copied are deferred. `settle_window_secs = 0`
   and `settle_max_wait_secs = 0` import only files that are already stable.
3. **Hidden files** — `ignore_hidden = true` skips dotfiles and NAS metadata
   folders.
4. **Already archived** — exact matches are auto-denied with an
   *already archived* flag unless `dedupe.reimport_already_archived = true`.
5. **Permissions** — the process must be able to read the landing zone and list
   subfolders.

The plan's warnings list skipped/pending files and indexing failures.

## Scan asks for folders or fails in a script

`media-sorterr scan` and `media-sorterr scan-archive` load the configuration
without validating it first. If `scan` finds the landing zone or archive root
missing or empty, or `scan-archive` finds the archive root missing or empty, and
stdin is a TTY, the command prompts interactively for the folder (accepting `~`
and creating missing directories), then validates the config.

In a non-interactive context (pipe, service, CI), a missing or empty folder fails
with guidance instead of prompting. Provide real folders via `--config` or
`MEDIA_SORTER_PATHS__LANDING_ZONE` / `MEDIA_SORTER_PATHS__ARCHIVE_ROOT`. Scan
logs at `warn` by default unless `RUST_LOG` is set; `--json` prints the full plan
JSON rather than the compact summary.

`scan` also differs from the server on settling by design: pass `scan --wait` to
opt into waiting for files observed at startup; without it the CLI only imports
files that are already settled and defers changed/new arrivals with a warning.

## CLI command fails with a lock-contention error

Mutating CLI commands and a running `serve` share an exclusive lock at
`<work_dir>/.mutation.lock`. If another process is scanning, editing a plan,
executing, rolling back, or applying settings, wait for it to finish and retry.
The lock prevents concurrent processes from overwriting plans, settings, or run
records; it is not a sign of corrupt state. Read-only commands (`plans`, `show`,
`runs`, `show-run`, `storage`, `settings`, `config`) do not take the mutation
lock.

## CLI settings change is not visible in the running console

CLI `settings set` and `detect-archive-structure --apply` write
`<archive_root>/.media-sorterr/settings.toml`, but a running `serve` process is
not told to hot-reload changes made by another process. Restart the server to
pick them up. CLI commands themselves load saved settings when they start.

The reverse direction needs no restart or export: settings saved in the web
console are in that same file and are read by the next CLI command using the
same `--config`/`MEDIA_SORTER_CONFIG` (or archive root). If the CLI seems to use
old values, confirm it is pointed at the same config/archive and that
`<archive_root>/.media-sorterr/settings.toml` exists and is readable.

Server-only features intentionally have no offline CLI equivalent: live job
cancel, browser browse/preview/thumbnail, and `/healthz`/`/whoami`. CLI runs
support Ctrl-C cancellation; a running server exposes cancel in **Runs**, and
the CLI cannot cancel a job owned by a separate server process.

## Archive layout detection finds nothing

`media-sorterr detect-archive-structure` (and **Scan archive** in
**Settings → Folders**) reads only files the scan rules accept, skipping
`.media-sorterr`, quarantine, and hidden folders. If it reports no folder
pattern, check that `paths.archive_root` points at the library (not the landing
zone), that files use an extension enabled by `scan.extension_filter` /
`include_extensions`, and that files are not sitting directly in the archive
root. Mixed layouts are reported with coverage and warnings; applying still uses
the dominant layout.

## A new analysis is refused

Only one run is active at a time. Starting an analysis or archive scan returns
409 while a job is active or a plan is in draft, approved, or executing state.
Finish, execute, or decline the open plan first. The analyze endpoints also
return 409 when the target folder is empty or contains no supported media; use
the folder picker in **Runs** or set the folder in **Settings**.

## The plan has odd labels or times

- Place names require geocoding. If `geocoding.enabled = false`, labels fall back
  to visual/time evidence.
- Check the inferred-value badges: EXIF, filename, cluster neighbour, file mtime.
  Anything borrowed from a neighbour is marked as inferred.
- Edit the caption, time, place, or target path directly in the run review in
  **Runs**. Edits are stored in the plan, not the source file.
- Tune `clustering.gap_hours`, `spatial_split_km`, or the confidence thresholds
  under **Advanced settings** in **Settings** if groups are too coarse or too
  fragmented.

## "this batch already has a run record"

Executing the same batch twice is refused by design. Roll the batch back from
the past run in **Runs**, then run a fresh analysis. Rollback verifies hashes
before touching files, so it also catches manual changes.

## Execution fails with a hash or size mismatch

The source changed between analysis and execution. This is the safety check
working: the file was edited, moved, or is still being written by another
program. Deny or re-analyze the item. If a whole batch is stale, roll it back and
re-run analysis.

## Execution fails with permission or `EXDEV` errors

- `EXDEV` (cross-device move) is handled automatically with copy → verify →
  delete. It is only a problem if the copy fails.
- Permission denied means the process cannot create the destination directory or
  remove the source. Check ownership of `archive_root` and `landing_zone`.
- Docker: the image runs as an unprivileged `media` user. Mounted folders must be
  writable by that UID/GID.

## Rollback is unavailable or partial

Rollback needs the run record for the batch. If the run record is missing, the batch
cannot be reversed from the UI. Partial rollbacks report the entries that could
not be restored (usually because the destination was moved or edited manually).
Files that were restored are listed in the rollback section of the run record.

## Settings will not save

The API and `media-sorterr settings set` validate the whole effective config
(including engine and notification setup) before writing anything. The error
message names the field, for example `clustering.gap_hours must be a positive
finite number`. Fix the value and save again. Invalid input returns an error
and leaves the existing `<archive_root>/.media-sorterr/settings.toml` untouched.
Changes apply to new runs only; running jobs keep the settings they started
with.

If settings seem to revert after restart, check that
`<archive>/.media-sorterr/settings.toml` exists and is readable. A malformed
override is ignored with a warning in the log.

If you changed `paths.archive_root`, the settings override is saved under both
the previous and new archive's `.media-sorterr/settings.toml` so the new path
survives a restart; run records stay in the archive where they were written.
Startup-only values (`server.bind`, `paths.work_dir`, `auth`, `logging`) still
need a change in TOML/environment and a restart.

## Place names are missing or slow

- Nominatim's public endpoint requires a meaningful `User-Agent` and ≤1 request
  per second. Keep `min_interval_ms >= 1100`.
- Rate limiting or offline networks produce plans without city/place labels.
- Results are cached for `cache_ttl_days`.
- Point `geocoding.endpoint` at your own Nominatim instance for large libraries.

## Notifications do not arrive

- `notifications.ntfy.enabled = true` and a non-empty `topic` are required.
- Tokens live in the environment variable named by `token_env`; the value is
  never stored in TOML.
- Test the server with `curl -d "test" https://ntfy.sh/<topic>`.
- The console shows notification failures in the job event log at `WARN`.

## Runs disappear after a restart

Current-run progress is in-memory. Run records and settings are durable; draft
plans survive until the work directory is cleaned. A run interrupted by a
restart leaves its plan/run record as it was; analyze again or roll back the
past run from **Runs**.

## Cancel seems stuck

Cancellation is cooperative. The current file finishes before the job stops, and
stage-level work such as archive indexing or clustering may need to complete
first. The active run in **Runs** shows *cancelling - finishing the current step*
until it does.

## `media-sorterr update` fails

- **Permission denied** — the updater replaces the running executable, so its
  directory must be writable by the user running the command. Move or reinstall
  the binary in a writable location, or run with appropriate privileges. On
  Windows, make sure no other instance is holding `media-sorterr.exe`.
- **Checksum mismatch** — the downloaded archive did not match `SHA256SUMS`.
  Retry the update; if it persists, download the release manually and verify
  `SHA256SUMS` before replacing the binary.
- **GitHub API authentication or rate limit** — set `GITHUB_TOKEN` or
  `MEDIA_SORTER_GITHUB_TOKEN` to a token with release access. The updater needs
  no config file; `--check` reports availability without installing, and
  `--force` installs the latest release even if already up to date.

## The Playwright check fails

`tests/visual/check.mjs` needs:

- a running server with at least one plan (`config/test-content.toml` is ideal);
- `MEDIA_SORTER_URL` pointing at it;
- `CHROMIUM_EXECUTABLE` pointing at Chrome/Chromium.

The check starts and cancels a real analysis job. Give the server a few seconds
and make sure the landing zone is readable.

## Large libraries are slow

- Raise `scan.max_probe_concurrency` (4 → 8+) on fast storage.
- The first archive index can take a long time; it runs once and reports progress.
- Perceptual archive dedup is O(n²); keep `archive_dedup.max_perceptual_compare`
  bounded or use `mode = "exact"`.
- Disable `inference.visual_analysis` if you only need ordering and metadata.
- A release build is dramatically faster than a debug build.

## Windows SmartScreen says "unrecognized app"

Windows builds are **unsigned** by default, so SmartScreen shows
"Microsoft Defender SmartScreen prevented an unrecognized app from starting".
The binary is intact; this is a reputation warning, not a virus detection.

1. Verify the download against `SHA256SUMS` from the same release.
2. Choose **More info → Run anyway**.

Only Authenticode signing removes the "Unknown Publisher" text; SmartScreen
reputation still builds over time. Microsoft removed the EV instant-trust bypass
in August 2024, so OV and EV behave the same for warnings.

This project uses [SignPath Foundation](SIGNING.md) for free OSS signing when
configured; the fallback is the `WINDOWS_CERTIFICATE` +
`WINDOWS_CERTIFICATE_PASSWORD` PFX secrets. Without either, builds stay unsigned.

## Windows-specific issues

- Use forward slashes (`C:/Photos/incoming`) in TOML to avoid escaping.
- Symlinks require Developer Mode or admin privileges; leave
  `follow_symlinks = false` unless needed.
- Running as a scheduled task: set the working directory so the default
  `media-sorterr.toml` is found, or pass `--config` explicitly.
