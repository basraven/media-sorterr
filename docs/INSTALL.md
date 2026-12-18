# Installation

## Windows

### Winget (recommended once published)

```powershell
winget install mediasorterr.MediaSorterr
```

The first package submission is in review. Until it is available, use the
PowerShell installer or the ZIP.

Uninstall:

```powershell
winget uninstall mediasorterr.MediaSorterr
```

### PowerShell one-liner

```powershell
irm https://raw.githubusercontent.com/basraven/media-sorterr/main/install.ps1 | iex
```

It downloads the latest Windows ZIP, verifies `SHA256SUMS`, installs to
`%LOCALAPPDATA%\Programs\media-sorterr`, adds it to your user `PATH`, and prints
the version. Open a new terminal afterwards.

Pin a version or destination:

```powershell
$env:MEDIA_SORTER_VERSION = "0.1.3"
$env:MEDIA_SORTER_INSTALL_DIR = "C:\Tools\media-sorterr"
irm https://raw.githubusercontent.com/basraven/media-sorterr/main/install.ps1 | iex
```

If script execution is blocked:

```powershell
Set-ExecutionPolicy -Scope Process Bypass -Force
```

> Windows binaries are currently **unsigned**, so SmartScreen may warn. Verify the
> checksum and choose **More info → Run anyway**. See [SIGNING.md](SIGNING.md).

Uninstall:

```powershell
irm https://raw.githubusercontent.com/basraven/media-sorterr/main/uninstall.ps1 | iex
```

It stops a running instance, removes `media-sorterr.exe`, deletes the install
directory if it is empty, and removes the directory from your user `PATH`. If you
installed elsewhere, point it at the same destination:

```powershell
$env:MEDIA_SORTER_INSTALL_DIR = "C:\Tools\media-sorterr"
irm https://raw.githubusercontent.com/basraven/media-sorterr/main/uninstall.ps1 | iex
```

Your config file and run history are left untouched.

### Manual ZIP

Download `media-sorterr-<version>-x86_64-pc-windows-msvc.zip`, verify it against
`SHA256SUMS`, extract it anywhere, and run `media-sorterr.exe`.

To uninstall, delete the extracted `media-sorterr.exe` (and the folder if you
created one). If you added it to `PATH` yourself, remove that entry.

## Linux and macOS

```bash
curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/install.sh | sh
```

The script detects Linux/macOS and x86_64/arm64 (plus 32-bit x86/i686 Linux),
downloads the latest release, verifies `SHA256SUMS`, and installs to
`~/.local/bin`.

Options:

```bash
# Pin a version
curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/install.sh \
  | MEDIA_SORTER_VERSION=0.1.3 sh

# Install system-wide
curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/install.sh \
  | PREFIX=/usr/local sudo -E sh
```

Review before piping if you prefer:

```bash
curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/install.sh -o install.sh
less install.sh
PREFIX="$HOME/.local" sh install.sh
```

Uninstall:

```bash
curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/uninstall.sh | sh
```

It removes `<prefix>/bin/media-sorterr` and deletes the `bin` directory if it is
empty. Use the same `PREFIX` as during install:

```bash
# System-wide install
curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/uninstall.sh \
  | PREFIX=/usr/local sudo -E sh
```

If you added `~/.local/bin` to your `PATH` yourself, remove that entry from your
shell profile. Your config file and run history are left untouched.

The equivalent manual removal is:

```bash
rm -f "$HOME/.local/bin/media-sorterr"
```

## First run

After installing, `media-sorterr serve` starts the console at
<http://127.0.0.1:8787>. With no `media-sorterr.toml` in the current directory it
uses `./landing` and `./archive`, and creates the landing zone on startup. Plans
and caches go to a disposable folder under the OS temp directory; run records and
UI settings are written to `<archive>/.media-sorterr/`. Change either folder in
**Runs** or **Settings** (both have a folder picker), or copy the sample config
and pass `--config` (see
[GETTING_STARTED.md](GETTING_STARTED.md#2-create-a-configuration)).

## Updating

```bash
media-sorterr update
```

The built-in updater works on Linux, macOS, and Windows regardless of how the
binary was installed (installer script, manual archive, or winget). It detects
your OS and architecture, queries GitHub Releases, downloads the matching archive
and `SHA256SUMS`, verifies the checksum, extracts the binary, and replaces the
running executable in place. On Windows the old executable is renamed first. It
does not need a config file.

- `--check` reports whether a newer release is available without installing it.
- `--force` installs the latest release even if the current version is already
  up to date.

For private releases or when the unauthenticated GitHub API is rate-limited, set
`GITHUB_TOKEN` or `MEDIA_SORTER_GITHUB_TOKEN` in the environment. See
[GETTING_STARTED.md](GETTING_STARTED.md#updating) for manual replacement and
upgrade notes.

## Container

```bash
docker run --rm -p 8888:8787 \
  -v "$PWD/config:/config:ro" \
  -v /srv/incoming:/incoming \
  -v /srv/archive:/archive \
  -e MEDIA_SORTER_CONFIG=/config/docker.toml \
  ghcr.io/basraven/media-sorterr:latest
```

Stop and remove the container when done (`docker rm <container>`; use `--rm` as
above to have Docker remove it automatically). To remove the image:
`docker rmi ghcr.io/basraven/media-sorterr:latest`. Run records live inside the
archive at `<archive>/.media-sorterr/`; mounted config and media directories are
never deleted by Docker.

## Verifying downloads

Every release includes `SHA256SUMS`. Example:

```bash
curl -fsSLO https://github.com/basraven/media-sorterr/releases/download/v0.1.3/SHA256SUMS
sha256sum -c SHA256SUMS --ignore-missing
```

The installers do this automatically and abort on a mismatch.

## Signing status

Signing is optional in the release workflow: if SignPath or a PFX certificate is
not configured, builds still succeed and ship unsigned. The project plans to
reapply to SignPath Foundation after it has more release history ("recertify
later"). See [SIGNING.md](SIGNING.md).
