# media-sorterr

Self-hosted media organizer with a strict **Analyze → Review → Approve → Execute**
workflow and an embedded web console. One self-contained Rust binary: extract and
run, with no installer, database, or mandatory external services.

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
- **Place-aware labels** from reverse geocoding, time, GPS, camera, and visual
  evidence: `Meal out - Balto's` instead of generic “weekend evening” filler.
- **Event clustering** with configurable gaps, spatial splits, scene changes,
  embeddings, and confidence scoring. Missing time, GPS, or device metadata is
  borrowed from neighbours; optional FFmpeg keyframes let videos contribute.
- **Archive learning**: new groups match scenes already filed under named folders,
  so manual event names become reusable examples.
- **Optional local CLIP/ONNX labels** (`--features onnx`, ~85 MB) for zero-shot
  tags like `Birthday party` or `Roof work`; the model is embedded, no download.
  Remote GPU inference works without the feature. See
  [`docs/SEMANTIC.md`](docs/SEMANTIC.md).
- **Dedup** across the batch and archive (SHA-256, optional dHash) with keeper
  policies; extras move to quarantine instead of being deleted.
- **Reversible transfers** with `EXDEV` copy → verify → delete fallback,
  per-item run records, and rollback.
- **Embedded console** with contact sheets, bulk approve/deny, command palette,
  mobile layout, and cancellable live jobs.
- **Live settings** saved to `<archive>/.media-sorterr/settings.toml` and applied
  to new jobs without a restart.
- **Optional** Authentik, ntfy, Nominatim, and remote inference; off or local by
  default.

## Install

Prebuilt releases are fully self-contained, so you can run one straight from the
archive or install it on your `PATH` — same binary either way.

| | Run standalone | Install |
| --- | --- | --- |
| Setup | Extract the release archive | One-line installer or `winget` |
| Location | Wherever you unpacked it | User bin folder; Windows adds it to `PATH` |
| Update | Replace the binary | Re-run the installer or `winget upgrade` |
| Remove | Delete the binary | Uninstaller or `winget uninstall` |

### Run standalone (Linux, macOS, Windows)

Download the archive for your platform from
[Releases](https://github.com/basraven/media-sorterr/releases/latest), verify it
against `SHA256SUMS`, and extract it:

| Platform | Target |
| --- | --- |
| Linux x86_64 (static musl) | `x86_64-unknown-linux-musl` |
| Linux arm64 (static musl) | `aarch64-unknown-linux-musl` |
| macOS Apple Silicon | `aarch64-apple-darwin` |
| macOS Intel | `x86_64-apple-darwin` |
| Windows x64 | `x86_64-pc-windows-msvc` |

```bash
tar -xzf media-sorterr-<version>-x86_64-unknown-linux-musl.tar.gz
chmod +x media-sorterr
./media-sorterr serve
# open http://127.0.0.1:8787
```

On Windows, extract the `.zip` and run `media-sorterr.exe serve`. No config file
is needed: it uses `./landing` and `./archive` in the current directory until you
pick folders in **Settings**. Settings and run records live under
`<archive>/.media-sorterr/`.

macOS may quarantine downloaded binaries; if Gatekeeper blocks the first run,
`xattr -d com.apple.quarantine ./media-sorterr`. Windows binaries are unsigned,
so SmartScreen may warn — choose **More info → Run anyway** after verifying the
checksum.

### Install

The installers place the binary in a user bin folder (`~/.local/bin` on
Linux/macOS, `%LOCALAPPDATA%` on Windows):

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

Both scripts verify `SHA256SUMS`. See [docs/INSTALL.md](docs/INSTALL.md) for
pinning, custom prefixes, and PATH setup. Uninstall with
`winget uninstall mediasorterr.MediaSorterr`, the repo's `uninstall.ps1` /
`uninstall.sh`, or by deleting the binary if you ran it standalone. Your config,
archive, and run history are never touched.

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
is open, or start from the sample config in a source checkout:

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

In a source checkout, bundled fixtures let you try the full loop without
touching real photos:

```bash
media-sorterr --config config/test-content.toml serve
```

Analysis is read-only; execution copies into `.local/archive`.

## Web console

![Review queue](docs/assets/review.png)

- Overview, review queue, jobs, history, and settings; contact-sheet previews
  reuse the preview API, so there is no thumbnail pipeline to run.
- Per-cluster and per-item decisions, bulk approve/deny, filters for low
  confidence, duplicates, and inferred values, plus cancellable live jobs.
- Settings editor for folders, import rules, grouping, transfers, dedupe, archive
  cleanup, inference, geocoding, sidecar metadata, and notifications.
- Keyboard: `/` search, `Ctrl/Cmd+K` palette, `Ctrl/Cmd+B` sidebar,
  `g` then `o/r/j/h/s`, `Esc` closes overlays.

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
| [Installation](docs/INSTALL.md) | Standalone binary, installers, pinning, uninstall |
| [Getting started](docs/GETTING_STARTED.md) | First run, first batch, auth, Docker |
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

See [CONTRIBUTING.md](CONTRIBUTING.md) for setup, fixtures, and the Playwright
visual checks.

## Releases

Automated through release-plz: a `feat`/`fix`/`perf`/`refactor` or breaking
commit opens a version-bump + changelog PR; merging it tags `vX.Y.Z`, publishes
Linux (static musl, x86_64 + arm64), macOS (Intel + Apple Silicon), and Windows
x64 archives with `SHA256SUMS`, and pushes a multi-arch image. Docs, CI, chore,
and dependency merges ride along with the next release. Maintainers never edit
versions by hand; see [docs/RELEASING.md](docs/RELEASING.md).

## Security

Please report vulnerabilities privately via GitHub Security Advisories. See
[SECURITY.md](SECURITY.md) for scope and response expectations.

## License

GNU General Public License v3.0 — see [LICENSE](LICENSE). Bundled fonts remain licensed under the SIL Open Font
License; their license files live in `ui/assets/fonts/`.
