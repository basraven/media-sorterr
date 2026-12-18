# media-sorterr

Self-hosted media organizer with a strict **Analyze → Review → Approve → Execute**
workflow and an embedded web console. One self-contained Rust binary — no
installer, database, or external services required.

[![ci](https://github.com/basraven/media-sorterr/actions/workflows/ci.yml/badge.svg)](https://github.com/basraven/media-sorterr/actions/workflows/ci.yml)
[![release](https://img.shields.io/github/v/release/basraven/media-sorterr?include_prereleases)](https://github.com/basraven/media-sorterr/releases)
[![license: GPLv3](https://img.shields.io/badge/license-GPLv3-blue.svg)](LICENSE)
[![rust 1.85+](https://img.shields.io/badge/rust-1.85%2B-orange.svg)](Cargo.toml)

![Operations overview](docs/assets/overview.png)

## Try it in your browser

[Launch the browser demo on LinuxOnTab →](https://linuxontab.com/shell/?postboot=https%3A%2F%2Fraw.githubusercontent.com%2Fbasraven%2Fmedia-sorterr%2Fmain%2Fdemo%2Flinuxontab.sh&tn-autostart=0)

No install: this boots a disposable Linux VM in your browser, downloads the
latest release, loads a small synthetic photo library, and starts the console.
Use the terminal for the CLI (try `media-sorterr --help` or
`media-sorterr scan --wait`); the boot output prints a URL for the web console.
The first boot takes a while and needs network access. LinuxOnTab is a
third-party service, and the demo VM and its tunnel are not a secure place for
real media. Close the tab to discard the VM.

## Run it

### Install

Linux and macOS (installs to `~/.local/bin`, verifies `SHA256SUMS`):

```bash
curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/install.sh | sh
```

Windows:

```powershell
winget install mediasorterr.MediaSorterr
# or, while winget review is pending:
irm https://raw.githubusercontent.com/basraven/media-sorterr/main/install.ps1 | iex
```

See [docs/INSTALL.md](docs/INSTALL.md) for pinning versions, custom prefixes,
and uninstalling.

### Run standalone (no install)

1. Download the archive for your platform from
   [Releases](https://github.com/basraven/media-sorterr/releases/latest) and
   verify it against `SHA256SUMS`.
2. Extract it and run the binary:

```bash
tar -xzf media-sorterr-<version>-x86_64-unknown-linux-musl.tar.gz
chmod +x media-sorterr
./media-sorterr serve
```

On Windows, extract the `.zip` and run `media-sorterr.exe serve`. On macOS, if
Gatekeeper blocks the first run: `xattr -d com.apple.quarantine ./media-sorterr`.
Windows binaries are unsigned — verify the checksum, then choose
**More info → Run anyway** if SmartScreen warns.

### Docker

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

Requires Rust 1.85+.

```bash
git clone https://github.com/basraven/media-sorterr.git
cd media-sorterr
cargo build --release
./target/release/media-sorterr serve
```

## First batch

Open <http://127.0.0.1:8787>. With no config file, the app uses `./landing` and
`./archive` in the current directory; change either folder in **Runs** or
**Settings** (both have a folder picker), or pass a config:

```bash
cp config/example.toml media-sorterr.toml   # edit paths.landing_zone and paths.archive_root
media-sorterr --config media-sorterr.toml serve
```

Then:

1. In **Runs**, press **Analyze landing** and wait for the plan. If the landing
   folder is empty, the folder picker opens so you can choose another folder.
2. Review clusters and items; fix captions, times, places, and destinations.
3. **Approve plan**, then **Execute approved** (copies by default).
4. Inspect the run record. Current and past runs stay listed in **Runs**;
   anything can be rolled back.

Only one run is active at a time. Starting a new analysis is refused while a job
is active or a plan is in draft, approved, or executing state.

Try the bundled fixtures without touching real photos:

```bash
media-sorterr --config config/test-content.toml serve
```

![Review queue](docs/assets/review.png)

## What it does

- **Read-only analysis** with a hard approval gate and hash-verified execution.
  Nothing is deleted; duplicates move to a reversible quarantine.
- **Place-aware labels** from reverse geocoding, time, GPS, camera, and visual
  evidence, plus event clustering and optional local CLIP/ONNX tags
  ([docs/SEMANTIC.md](docs/SEMANTIC.md)).
- **Archive learning**: new groups match scenes already filed in named folders.
- **Archive layout detection**: point at an existing archive to infer its folder/file templates and keep new imports consistent.
- **Review-friendly**: generated labels in English, Dutch, Spanish, or German, a
  plain-language copy/move preview before approval, and a clear decline/reopen flow.
- **Dedup** across batch and archive (SHA-256, optional dHash) with keeper
  policies.
- **Reversible transfers** with copy → verify → delete fallback, per-item run
  records, and rollback.
- **Web console** with contact sheets, bulk approve/deny, live settings, and
  cancellable jobs.
- **Optional** Authentik, ntfy, Nominatim, and remote inference; off or local by
  default.

### Safety model

1. **Analyze** — scan, read metadata, hash, cluster, resolve target paths, and
   save a draft plan. Source files are never written to.
2. **Review** — approve, deny, or edit every item in the console.
3. **Execute** — runs only approved plans. Each source is re-hashed, copied to a
   temp file, verified, and atomically renamed. Run records are written per file.
4. **Rollback** — hash-verified restore from the run record, including quarantine.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and
[docs/SECURITY.md](docs/SECURITY.md).

## Configuration

Copy [`config/example.toml`](config/example.toml) or use
[docs/CONFIGURATION.md](docs/CONFIGURATION.md) for plain-English descriptions.
Most settings can be changed live in **Settings** and are saved to
`<archive>/.media-sorterr/settings.toml`. Environment overrides use
`MEDIA_SORTER_<SECTION>__<KEY>`:

```bash
MEDIA_SORTER_PATHS__LANDING_ZONE=/srv/incoming
MEDIA_SORTER_AUTH__MODE=forward_auth
```

Secrets are referenced by environment-variable name, never stored in TOML.

## CLI

```text
media-sorterr serve
media-sorterr scan [--wait] [--json]
media-sorterr scan-archive [--json]
media-sorterr detect-archive-structure [--apply] [--json]
media-sorterr settings [--json]
media-sorterr settings set --file <settings.json|-> [--json]
media-sorterr plans [--json]
media-sorterr show <batch_id>
media-sorterr edit-item <batch_id> <item_id> ... [--json]
media-sorterr edit-items <batch_id> <item_id>... --decision pending|approved|denied [--json]
media-sorterr edit-cluster <batch_id> <cluster_id> [label/decision/mode] [--json]
media-sorterr decline <batch_id> [--json]
media-sorterr reopen <batch_id> [--json]
media-sorterr approve <batch_id> [--all] [--json]
media-sorterr execute <batch_id> [--mode copy|move] [--dry-run] [--json]
media-sorterr rollback <batch_id> [--json]
media-sorterr runs [--json]
media-sorterr show-run <batch_id> [--json]
media-sorterr storage [--json]
media-sorterr config
media-sorterr update [--check] [--force]
```

Every command except `serve` works offline against the configured local
state; no running server is required. The CLI shares the same settings
validation, archive auto-detection, empty-media checks, and active-plan guards
as the API, and uses `--json` for machine-readable output. `scan` is the one
intentional difference: it does not wait for settling files unless `--wait` is
passed. Mutating commands take a cross-process lock (`<work_dir>/.mutation.lock`)
shared with `serve`; another process gets a clear contention error instead of
corrupting plans. CLI settings writes go to
`<archive>/.media-sorterr/settings.toml` but do **not** hot-reload a running
`serve` — restart it to pick them up. In the other direction, settings saved from
the web console are picked up automatically by the next CLI invocation using
the same config/archive (no export step). Live job cancel, live server hot-swap,
browser browse/preview/thumbnail, and `/healthz`/`/whoami` remain server/UI-only.

Run `media-sorterr <command> --help` for details.

## Docs

- [Install](docs/INSTALL.md) · [Getting started](docs/GETTING_STARTED.md) ·
  [Configuration](docs/CONFIGURATION.md)
- [Architecture](docs/ARCHITECTURE.md) · [Security](docs/SECURITY.md) ·
  [Troubleshooting](docs/TROUBLESHOOTING.md)
- [Frontend](docs/FRONTEND.md) · [Releasing](docs/RELEASING.md) ·
  [Contributing](CONTRIBUTING.md)

## Development

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for fixtures and Playwright visual checks.
Releases are automated in [docs/RELEASING.md](docs/RELEASING.md).

## Security

Report vulnerabilities privately via GitHub Security Advisories; see
[SECURITY.md](SECURITY.md).

## License

GNU General Public License v3.0 — see [LICENSE](LICENSE). Bundled fonts remain
under the SIL Open Font License; their license files live in `ui/assets/fonts/`.
