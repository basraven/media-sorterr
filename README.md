# media-sorterr

Self-hosted media organizer with a strict **Analyze → Review → Approve → Execute**
workflow and an embedded web console. One Rust binary, no database, no mandatory
external services.

[![ci](https://github.com/basraven/media-sorterr/actions/workflows/ci.yml/badge.svg)](https://github.com/basraven/media-sorterr/actions/workflows/ci.yml)
[![release](https://img.shields.io/github/v/release/basraven/media-sorterr?include_prereleases)](https://github.com/basraven/media-sorterr/releases)
[![license: GPLv3](https://img.shields.io/badge/license-GPLv3-blue.svg)](LICENSE)
[![rust 1.85+](https://img.shields.io/badge/rust-1.85%2B-orange.svg)](Cargo.toml)

![Operations overview](docs/assets/overview.png)

## Why

Most photo sorters move files first and ask questions later. media-sorterr splits
the work into two commits:

1. **Analyze** — scan, read metadata, group into events, infer labels, resolve
   destination paths, and persist a draft plan. Source files are never opened for
   writing.
2. **Review and approve** — accept, deny, or correct anything in the web console.
3. **Execute** — only approved plans run. Every source is re-hashed first, every
   transfer is verified, and a run record is written per batch.

Nothing is deleted. Archive cleanup moves duplicate files into a quarantine
folder that can be rolled back.

## Features

- **Read-only analysis** with a hard approval gate and hash-verified execution.
- **Place-aware labels** from reverse geocoding plus time, GPS, camera, and
  visual evidence: `Meal out - Balto's`, `Walk - Mariamunsterpad`,
  `At home - Hilversum` — not generic “weekend evening” filler.
- **Event clustering** with configurable gaps, spatial splits, visual scene
  changes, semantic embeddings, and confidence scoring. Missing timestamps/GPS/device
  can be borrowed from neighbours; optional FFmpeg keyframes let videos contribute
  content too.
- **Learn from your archive** by matching new groups to scenes already filed under
  named folders, so manual event names become reusable examples.
- **Optional local CLIP/ONNX semantic labels** (`--features onnx`, adds about
  85 MB) for zero-shot labels like `Birthday party`, `Playground`, or `Roof work`.
  The CLIP encoder is embedded in the binary; no model download is needed. GPU
  workers remain supported through the remote inference endpoint. See
  [`docs/SEMANTIC.md`](docs/SEMANTIC.md).
- **Duplicate detection** against the current batch and the existing archive
  (SHA-256, optional perceptual dHash), with keeper policies.
- **Archive dedup** that moves extras to quarantine instead of deleting them.
- **Reversible transfers** with `EXDEV` copy → verify → delete fallback and
  per-item run records.
- **Embedded admin console** with contact-sheet previews, bulk approve/deny,
  command palette, mobile layout, live jobs, and **cancellable runs**.
- **Editable settings** in the browser, saved to `<archive>/.media-sorterr/settings.toml`
  and applied to new jobs without a restart.
- **Optional** Authentik forward-auth, ntfy notifications, Nominatim geocoding,
  and remote inference. All are off or local by default.
- **Automated releases**: conventional commits open a version-bump PR; merging it
  tags a release and builds Linux, macOS, and Windows binaries plus a container
  image.

## Install

### One-line install

Windows (once the winget package review completes):

```powershell
winget install mediasorterr.MediaSorterr
```

Windows (PowerShell fallback):

```powershell
irm https://raw.githubusercontent.com/basraven/media-sorterr/main/install.ps1 | iex
```

Linux and macOS:

```bash
curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/install.sh | bash
```

Both scripts verify `SHA256SUMS` before installing. Options, pinning, and
uninstall instructions are in [docs/INSTALL.md](docs/INSTALL.md).

### Uninstall

Windows (PowerShell fallback install):

```powershell
irm https://raw.githubusercontent.com/basraven/media-sorterr/main/uninstall.ps1 | iex
```

Linux and macOS:

```bash
curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/uninstall.sh | bash
```

The uninstallers remove the binary and, on Windows, the user `PATH` entry added
by the installer. If you installed with a custom destination, set the same
`MEDIA_SORTER_INSTALL_DIR` / `PREFIX` you used. Winget and manual ZIP installs use
the platform's normal removal (`winget uninstall mediasorterr.MediaSorterr`, or
delete the extracted files). Your config file, archive, and run history are never
deleted.

### Prebuilt binaries

Download the archive for your platform from
[Releases](https://github.com/basraven/media-sorterr/releases/latest):

| Platform | Target |
| --- | --- |
| Linux x86_64 (static musl) | `x86_64-unknown-linux-musl` |
| Linux arm64 (static musl) | `aarch64-unknown-linux-musl` |
| macOS Apple Silicon | `aarch64-apple-darwin` |
| macOS Intel | `x86_64-apple-darwin` |
| Windows x64 | `x86_64-pc-windows-msvc` |

```bash
# Linux example
tar -xzf media-sorterr-<version>-x86_64-unknown-linux-musl.tar.gz
chmod +x media-sorterr
./media-sorterr --help
```

Each release includes `SHA256SUMS`.

> **Windows:** release binaries are unsigned by default, so SmartScreen may show
> “unrecognized app”. Verify the download against `SHA256SUMS` and choose
> **More info → Run anyway**. Maintainers can enable optional Authenticode signing
> with the `WINDOWS_CERTIFICATE` and `WINDOWS_CERTIFICATE_PASSWORD` secrets.

### Container

Container images are published to GHCR for `linux/amd64` and `linux/arm64` on
every release:

```bash
docker run --rm -p 8888:8787 \
  -v "$PWD/config:/config:ro" \
  -v /srv/incoming:/incoming \
  -v /srv/archive:/archive \
  -e MEDIA_SORTER_CONFIG=/config/docker.toml \
  ghcr.io/basraven/media-sorterr:latest
```

Read the dev-auth warning in [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md)
before exposing the console to other machines.

### From source

Requires Rust 1.85 or newer.

```bash
git clone https://github.com/basraven/media-sorterr.git
cd media-sorterr
cargo build --release
./target/release/media-sorterr --help
```

## Quick start

```bash
media-sorterr serve
# creates ./landing if needed, then serves http://127.0.0.1:8787
```

Without a config file the app uses `./landing` and `./archive` in the current
directory. Plans and caches go to a disposable per-archive folder under the OS
temp directory; run records and UI settings are written to
`<archive>/.media-sorterr/`. Pick real folders in **Settings** once the console
is open, or start from the sample config:

```bash
cp config/example.toml media-sorterr.toml
# edit paths.landing_zone and paths.archive_root

media-sorterr --config media-sorterr.toml serve
# open http://127.0.0.1:8787
```

1. Press **Analyze landing zone** and wait for the plan.
2. Review clusters and items. Edit captions, times, places, and destination paths
   where the app guessed wrong.
3. **Approve plan**, then **Execute approved** (copy by default).
4. Inspect the run record. Anything can be rolled back.

The bundled fixtures let you try the full loop without touching real photos:

```bash
media-sorterr --config config/test-content.toml serve
```

`./test-content` and `.local/` are gitignored. Analysis is read-only; execution
copies into `.local/archive`.

## Web console

![Review queue](docs/assets/review.png)

- Overview, review queue, jobs, history, and settings.
- Contact-sheet previews reuse the preview API; no thumbnail pipeline to run.
- Per-cluster and per-item decisions, bulk approve/deny, and filters for
  low-confidence, duplicates, and inferred values.
- Live job progress with **Cancel run** and an event log.
- Settings editor covering folders, import rules, grouping, transfers, dedupe,
  archive cleanup, inference, geocoding, sidecar metadata, and notifications.
- Keyboard: `/` focus search, `Ctrl/Cmd+K` command palette, `Ctrl/Cmd+B` sidebar,
  `g` then `o/r/j/h/s` for sections, `Esc` closes overlays.

## Safety model

**Commit 1 — analyze (read-only)**
: Scan and settle, probe metadata, hash, cluster, infer, geocode, dedupe, and
resolve target paths. Persist the draft plan under the disposable work directory. Nothing is written to
the landing zone or archive.

**Review**
: Approve, deny, or edit every item. Approval requires every item to be decided.

**Commit 2 — execute (approved only)**
: Refuse unless the plan is `approved` and no run record exists. Re-hash each source,
copy to a sibling temp file, fsync, verify, atomic rename. Moves fall back to
copy → verify → delete on `EXDEV`. Write the run record atomically after each file.

**Rollback**
: Hash-verified restore from the run record. Archive dedup rollback moves files back
out of quarantine.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the full data flow and
[docs/SECURITY.md](docs/SECURITY.md) for the threat model.

## Configuration

The canonical reference is [`config/example.toml`](config/example.toml); the
plain-English guide is [docs/CONFIGURATION.md](docs/CONFIGURATION.md).

Most operational settings can also be changed live in **Settings** and are saved
to `<archive>/.media-sorterr/settings.toml`. `server.bind`, `paths.archive_root`,
`paths.work_dir`, `auth`, and `logging` stay startup-managed for safety.

Environment overrides use `MEDIA_SORTER_<SECTION>__<KEY>`:

```bash
MEDIA_SORTER_PATHS__LANDING_ZONE=/srv/incoming
MEDIA_SORTER_AUTH__MODE=forward_auth
```

Secrets are referenced by environment-variable name, never stored in TOML.

### Import filter example

```toml
[scan]
# Only import these types (default)
extension_filter = "include"
include_extensions = ["jpg", "heic", "mp4", "mov"]

# Or: import every supported type except these
# extension_filter = "exclude"
# exclude_extensions = ["mp4", "mov"]
```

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

Run `media-sorterr <command> --help` for details.

## Documentation

| Guide | Contents |
| --- | --- |
| [Getting started](docs/GETTING_STARTED.md) | Install, first run, first batch, auth, Docker |
| [Configuration](docs/CONFIGURATION.md) | Every setting in plain English |
| [Architecture](docs/ARCHITECTURE.md) | State layout, pipeline, invariants, API |
| [Security](docs/SECURITY.md) | Threat model, auth, deployment hardening |
| [Frontend](docs/FRONTEND.md) | Console design direction and UI behavior |
| [Troubleshooting](docs/TROUBLESHOOTING.md) | Common problems and fixes |
| [Releasing](docs/RELEASING.md) | Automated versioning and binary builds |
| [Contributing](CONTRIBUTING.md) | Setup, tests, commit conventions |
| [Implementation plan](docs/IMPLEMENTATION_PLAN.md) | Phased work and current status |

## Development

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

End-to-end UI/visual checks use Playwright against a running server:

```bash
cd tests/visual
npm ci
MEDIA_SORTER_URL=http://127.0.0.1:8888 \
CHROMIUM_EXECUTABLE=/usr/bin/chromium \
npm test
```

Screenshots land in `.local/visual/`.

## Releases

Releases are fully automated:

- `feat`, `fix`, `perf`, `refactor`, and breaking-change merges make
  **release-plz** open a version-bump + changelog PR. Docs, CI, chore, and
  dependency-only merges ride along with the next real release.
- CI on that PR is required; a successful run auto-merges it.
- Merging creates a `vX.Y.Z` tag and GitHub release.
- GitHub Actions builds Linux (static musl, x86_64 + arm64), macOS (Intel +
  Apple Silicon), and Windows x64 archives, attaches SHA-256 checksums, and
  publishes a multi-arch container image.

Maintainers never edit versions by hand. See
[docs/RELEASING.md](docs/RELEASING.md) for the one-time token setup and manual
fallback.

## Platform support

- **Linux**: x86_64 and aarch64, static musl builds; Docker image.
- **macOS**: Intel and Apple Silicon.
- **Windows**: x86_64.
- Analysis and execution use only Rust crates; FFmpeg/ONNX are optional features.

## Security

Please report vulnerabilities privately via GitHub Security Advisories. See
[SECURITY.md](SECURITY.md) for scope and response expectations.

## License

GNU General Public License v3.0 — see [LICENSE](LICENSE). Bundled fonts remain licensed under the SIL Open Font
License; their license files live in `ui/assets/fonts/`.
