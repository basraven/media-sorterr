# Security notes

## Deployment boundary

media-sorterr is designed to run on a trusted host and be reached through a
reverse proxy (Authentik, nginx, Caddy, Traefik). It does not terminate TLS and
does not provide a multi-tenant user model.

* `auth.mode = "forward_auth"` is the recommended exposed configuration. It
  trusts the configured user/groups headers only from `trusted_proxies`
  (exact IP or CIDR) and/or when the reverse proxy supplies the shared secret
  from the configured environment variable. Missing identity fails closed.
* `auth.mode = "dev"` is an explicit local bypass. It refuses a non-loopback
  bind unless `dev_bypass_confirm = true`. `config/docker.toml` uses this for a
  quick demo and must be put behind Authentik/private networking before exposure.
* Native OIDC is not implemented in v0.1 (`media-sorterr-4wt`); the schema fails
  closed rather than silently disabling auth.
* Put secrets in environment variables, never TOML. The config stores env-var
  *names* only; `/api/config` redacts them.
* `/api/settings` is authenticated and changes operational behavior immediately.
  Bind address, `archive_root`, `work_dir`, auth mode, and logging are excluded and remain
  startup/security-managed. UI settings are persisted to
  `<archive>/.media-sorterr/settings.toml` with the same restrictive directory
  permissions as run records.

## Data safety

* Commit 1 analysis opens sources read-only. It writes only plans and observations
  under the disposable work directory.
* Commit 2 requires plan status `approved`, refuses an existing run record, and
  re-hashes every source immediately before transfer. A changed source fails the
  item.
* Copy uses a temporary sibling, fsync, hash verification, and a final
  no-overwrite check. Move uses atomic rename; cross-device moves copy → verify →
  remove source. Sources are never deleted before verification.
* Collision policy defaults to no-overwrite (`rename` suffix). Overwrite is not
  implemented.
* Archive dedup only moves approved duplicates into a quarantine directory inside
  the archive. It never deletes. Deletion is intentionally left to the operator.
* Run records store source/destination paths and SHA-256 values and are updated
  atomically after each item. Rollback verifies hashes before deleting or
  restoring. XMP sidecars are recorded and removed/restored with the media.
* JSON writes use temp file + fsync + rename (Windows uses a replace fallback).

## Path confinement

* Folder/filename templates support a fixed token set; token values are
  sanitized as single components. Absolute paths and `..` components are
  rejected. Windows reserved names, trailing dots/spaces, and illegal characters
  are handled.
* Preview, thumbnail, and browse endpoints canonicalize requested paths and
  reject anything outside the configured landing/archive roots (including symlink
  escapes); preview/thumbnail are also restricted to configured media extensions.
  Browse paths must be relative and cannot contain `..`.
* Landing/archive symlink escapes are rejected during scans (symlink following is
  off by default).

## Network integrations

* Reverse geocoding (Nominatim), ntfy, and remote inference are opt-in. The
  example/Docker configs enable Nominatim to produce place-aware labels; cluster
  centroid coordinates are then sent to the configured endpoint. Set
  `geocoding.enabled=false` for fully offline analysis. Failures are best-effort
  and never block analysis or transfers.
* Remote inference assumes the worker shares the media storage or otherwise has
  access to the supplied paths. Treat the worker as a trusted internal service.
* The Docker image exposes `/healthz` unauthenticated for health checks; it
  reveals only liveness.

## Operational recommendations

* Run as a dedicated user; keep the work directory and `<archive>/.media-sorterr/`
  permissions restrictive (run records and plans contain filesystem paths).
* Back up `<archive>/.media-sorterr/` with the archive; the index is a rebuildable
  cache in the work directory.
* Inspect quarantine before purging it; rollback is available only while the
  run record exists.
* Video perceptual dedup is not enabled in this build (exact hash only), and
  HEIC/RAW metadata may be incomplete without the optional FFmpeg path.
