# Troubleshooting

Start with `RUST_LOG=debug media-sorterr --config <file> serve` and reproduce the
problem. Plans live in the disposable work directory and run records live in
`<archive>/.media-sorterr/runs/`, so a failed job leaves them inspectable.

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

## The plan has odd labels or times

- Place names require geocoding. If `geocoding.enabled = false`, labels fall back
  to visual/time evidence.
- Check the inferred-value badges: EXIF, filename, cluster neighbour, file mtime.
  Anything borrowed from a neighbour is marked as inferred.
- Edit the caption, time, place, or target path directly in Review. Edits are
  stored in the plan, not the source file.
- Tune `clustering.gap_hours`, `spatial_split_km`, or the confidence thresholds in
  Settings if groups are too coarse or too fragmented.

## "this batch already has a run record"

Executing the same batch twice is refused by design. Roll the batch back from
**History**, then run a fresh analysis. Rollback verifies hashes before touching
files, so it also catches manual changes.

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

The API validates the whole effective config. The error message names the field,
for example `clustering.gap_hours must be a positive finite number`. Fix the value
and save again. Changes apply to new jobs only; restart to affect a running job.

If settings seem to revert after restart, check that
`<archive>/.media-sorterr/settings.toml` exists and is readable. A malformed override is ignored with a warning in the log.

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

## Jobs disappear after a restart

Running-job progress is in-memory. Run records and settings are durable; draft plans
survive until the work directory is cleaned. A job interrupted by a restart leaves
its plan/run record as it was; analyze again or roll back the run record.

## Cancel seems stuck

Cancellation is cooperative. The current file finishes before the job stops, and
stage-level work such as archive indexing or clustering may need to complete
first. The job message shows *cancelling - finishing the current step* until it
does.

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
