# Getting started

This guide takes you from zero to a reviewed, executed batch. It assumes a Linux
machine; the flow is identical on macOS and Windows.

## 1. Install

Pick one:

- **One-line installer** — Windows: `irm .../install.ps1 | iex`; Linux/macOS:
  `curl -fsSL .../install.sh | bash`. See [INSTALL.md](INSTALL.md).
- **Release archive** — download the archive for your platform from
  [Releases](https://github.com/basraven/media-sorterr/releases), extract it, and
  put `media-sorterr` somewhere on your `PATH`.
- **Container** — see [Docker](#docker) below.
- **Source** — `cargo build --release` (Rust 1.85+).

Verify:

```bash
media-sorterr --version
```

## 2. Create a configuration

You can start without one: `media-sorterr serve` uses `./landing` and `./archive`
in the current directory and creates the landing zone on startup. Plans and caches
go to a disposable per-archive folder under the OS temp directory. Change either
folder in **Runs** or **Settings** in the console (both have a folder picker), or
create a config file first:

```bash
cp config/example.toml media-sorterr.toml
```

Edit at least:

```toml
[paths]
landing_zone = "/srv/photos/incoming"   # where new media arrives
archive_root = "/srv/photos/archive"    # where sorted media goes
# work_dir   = "/var/tmp/media-sorterr" # optional disposable plans/caches

[scan]
# Only import these types (default), or switch to exclude mode:
extension_filter = "include"
include_extensions = ["jpg", "jpeg", "heic", "png", "mp4", "mov"]

[auth]
mode = "dev"   # loopback only; see Authentication
```

The work directory and `<archive_root>/.media-sorterr/` are created automatically.
Directories do not need to be empty.

If `archive_root` already contains media filed in folders you want to keep
matching, media-sorterr can learn that layout. Pointing the archive folder at an
existing library in **Settings** triggers a scan automatically (unless you also
changed the templates in the same save). You can also preview the detected
pattern with `media-sorterr detect-archive-structure`, apply it from
**Settings → Folders → Scan archive**, or run
`media-sorterr detect-archive-structure --apply`. The scan only reads folder and
file names. See [Configuration](CONFIGURATION.md#matching-an-existing-archive-layout).

Run a configuration check without starting the server:

```bash
media-sorterr --config media-sorterr.toml config
```

### Offline CLI workflow (no server)

The CLI can run the whole workflow directly against local state; `serve` is not
required. Use `--json` on any command for script-friendly output.

```bash
media-sorterr --config media-sorterr.toml detect-archive-structure --apply
media-sorterr --config media-sorterr.toml scan --json > plan.json
media-sorterr --config media-sorterr.toml settings --json
media-sorterr --config media-sorterr.toml edit-item <batch> <item> --clear city --json
media-sorterr --config media-sorterr.toml decline <batch>
media-sorterr --config media-sorterr.toml reopen <batch>
media-sorterr --config media-sorterr.toml approve <batch> --all
media-sorterr --config media-sorterr.toml execute <batch> --dry-run
media-sorterr --config media-sorterr.toml runs --json
media-sorterr --config media-sorterr.toml storage --json
```

- Settings configured in the web GUI under **Settings** are saved to
  `<archive_root>/.media-sorterr/settings.toml`. The CLI reads that same file
  automatically on its next run when given the same `--config` (or pointing at
  the same archive root), so options like folder templates, language, transfer
  default, and extension filters set in the browser are used by `scan` and the
  other CLI commands with no export step. Startup-only values (`server.bind`,
  `paths.work_dir`, `auth`, `logging`) remain in the TOML/env config.
- `settings set --file patch.json` accepts either editable-settings JSON, a
  `settings --json` envelope, or `-` for stdin. Changes are validated and saved
  to the same `<archive_root>/.media-sorterr/settings.toml` file, so they round-trip
  to the web GUI after a server restart.
- `scan --wait` opts into the same settling wait as the server; without it, the
  CLI only imports already-settled files and defers the rest.
- `decline`/`reopen`, item/cluster edits, `approve`, `execute`, `rollback`,
  `runs`/`show-run`, and `storage` match the API rules and guards (including
  the empty-media and active-plan checks).
- Mutating commands take a cross-process lock shared with `serve`. Do not run
  CLI writes against a server that is mid-mutation; the CLI returns a clear
  lock-contention error instead of racing.
- **Restart a running `serve` after CLI settings writes.** Saved settings are
  not hot-reloaded by another process. Job cancel, live hot-swap, browser
  browse/preview/thumbnail, and `/healthz`/`/whoami` remain server/UI-only.

## 3. Start the console

```bash
media-sorterr --config media-sorterr.toml serve
# open http://127.0.0.1:8787
```

Logs go to stderr. Use `RUST_LOG=debug` for more detail and
`logging.json = true` for structured logs.

> **Warning:** the default `auth.mode = "dev"` trusts every request. It is
> refused on non-loopback binds unless you set
> `auth.dev_bypass_confirm = true`. Do not expose dev mode to a LAN or the
> internet.

## 4. Run your first batch

1. Open **Runs** and press **Analyze landing**.
   If the landing folder is empty, a folder picker opens so you can choose
   another folder first. The job scans, reads metadata, groups files into events,
   and writes a draft plan. Nothing is moved. Files that are still being copied
   are skipped until they settle.
2. Review the plan in **Runs**. Check:
   - event captions such as `Walk - Mariamunsterpad`;
   - low-confidence groups (orange);
   - duplicate and already-archived flags;
   - destination paths in the tree preview.
   Edit any caption, time, place, or target path that is wrong. Deny files you
   do not want.
3. **Approve plan**. If some items are still pending, the console offers
   *Approve remaining* or individual decisions.
4. **Execute approved**. Copy is the default; move is available per plan,
   cluster, or item. Every source is re-hashed before transfer.
5. Open **Runs** to see the current run and past runs with per-item status.
   **Rollback** reverses the batch with hash checks.

The interface models one current run plus past runs; parallel runs are not
supported. The backend rejects a new analysis while a job is active or a plan is
in draft, approved, or executing state.

## 5. Archive cleanup (optional)

In **Runs**, press **Scan archive**. If the archive folder is empty, a folder
picker opens so you can choose another folder first. The scan builds a draft
plan from files already in the archive. Approving and executing it moves
non-keeper copies into `<archive_root>/.media-sorterr/quarantine/<batch>/...`.
Nothing is deleted, and the move is recorded and reversible. Inspect quarantine
before deleting anything manually.

## 6. Change settings

Open **Settings** (`/#view=settings`). Basic fields such as folders and common
behavior are visible immediately; tuning options live under **Advanced
settings**. Both `paths.landing_zone` and `paths.archive_root` can be changed
live — from the folder cards in **Runs** or in **Settings** — using the folder
picker.

Changes are validated, written to `<archive_root>/.media-sorterr/settings.toml`,
and applied to the next scan or batch. Running jobs keep the settings they
started with. When you change `paths.archive_root`, the saved override is
written to both the previous and new archive's `.media-sorterr/settings.toml`
(so a restart keeps the new path) and the engine is rebuilt; existing run
records stay under the previous archive.

Startup-only values remain read-only in the UI: `server.bind`, `paths.work_dir`,
`auth`, and `logging`. Change those in TOML or environment variables and
restart.

See [CONFIGURATION.md](CONFIGURATION.md) for every option.

## 7. Cancel a run

Open **Runs** and select the current run. Any active job shows **Cancel run**.
Cancellation is cooperative: the engine stops between files/stages.

- Cancelling an analysis discards the unfinished plan (nothing was written).
- Cancelling an execution keeps the partial run record. Open the past run in
  **Runs** and roll it back if you want to undo the files that already moved.

## Authentication

For anything beyond loopback, put the console behind Authentik (or any reverse
proxy that injects identity headers) and use `forward_auth`:

```toml
[auth]
mode = "forward_auth"

[auth.forward_auth]
user_header = "X-Authentik-Username"
groups_header = "X-Authentik-Groups"
trusted_proxies = ["172.18.0.0/16"]     # proxy addresses only
allowed_groups = ["media-admins"]        # empty = any authenticated user
shared_secret_header = "X-Media-Sorterr-Auth"
shared_secret_env = "MEDIA_SORTER_FORWARD_AUTH_SECRET"
```

Set the secret in the environment of both the proxy and media-sorterr. Bind
media-sorterr to a private interface or container network; the proxy is the only
public entry point.

Validated settings changes are authenticated, but every authenticated user can
change operational behavior. Use `allowed_groups` to restrict access to admins.

## Docker

The image expects a configuration file plus incoming and archive mounts:

```bash
docker run -d --name media-sorterr -p 8888:8787 \
  -v "$PWD/config/docker.toml:/config/docker.toml:ro" \
  -v /srv/photos/incoming:/incoming \
  -v /srv/photos/archive:/archive \
  -e MEDIA_SORTER_CONFIG=/config/docker.toml \
  ghcr.io/basraven/media-sorterr:latest
```

`config/docker.toml` uses dev auth as a demo. Put the container behind your
proxy and switch to `forward_auth` before exposing it. The container runs as an
unprivileged user; make sure the mounted folders are writable by it (the image
uses UID/GID `media`, 100:101 by default).

Images are built for `linux/amd64` and `linux/arm64` on each release.

## Windows notes

- Use absolute paths in TOML (`C:/Photos/incoming`). Forward slashes avoid
  escaping issues.
- The binary is a normal console application; run it from Task Scheduler or a
  service wrapper such as NSSM for unattended use.
- Long paths are supported when Windows long-path support is enabled.

## Updating

Run the built-in self-updater (Linux, macOS, and Windows):

```bash
media-sorterr update
```

It detects your OS and architecture, queries GitHub Releases, downloads the
matching archive and `SHA256SUMS`, verifies the checksum, and replaces the
running executable in place. It works regardless of install method (installer
script, manual archive, or winget) and does not need a config file. Use
`--check` to report whether a newer release is available without installing it,
or `--force` to install the latest release even if the current version is up to
date. Set `GITHUB_TOKEN` or `MEDIA_SORTER_GITHUB_TOKEN` for private releases or
when the GitHub API is rate-limited.

You can also download the new archive and replace the binary manually. Run
records are schema-versioned; back up `<archive_root>/.media-sorterr/` before
major upgrades. Plans and caches are disposable. There is no database to
migrate.

Upgrading from 0.1.x: `paths.state_dir` is no longer used. History and settings
move into `<archive_root>/.media-sorterr/`; old state directories are ignored and
can be deleted.

## Next steps

- [CONFIGURATION.md](CONFIGURATION.md) — every setting explained.
- [TROUBLESHOOTING.md](TROUBLESHOOTING.md) — when something does not behave.
- [ARCHITECTURE.md](ARCHITECTURE.md) — how the pipeline and run records work.
