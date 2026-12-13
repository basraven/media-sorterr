# Installation

## Windows

### Winget (recommended once published)

```powershell
winget install mediasorterr.MediaSorterr
```

The first package submission is in review. Until it is available, use the
PowerShell installer or the ZIP.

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

### Manual ZIP

Download `media-sorterr-<version>-x86_64-pc-windows-msvc.zip`, verify it against
`SHA256SUMS`, extract it anywhere, and run `media-sorterr.exe`.

## Linux and macOS

```bash
curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/install.sh | bash
```

The script detects Linux/macOS and x86_64/arm64, downloads the latest release,
verifies `SHA256SUMS`, and installs to `~/.local/bin`.

Options:

```bash
# Pin a version
curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/install.sh \
  | MEDIA_SORTER_VERSION=0.1.3 bash

# Install system-wide
curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/install.sh \
  | PREFIX=/usr/local sudo -E bash
```

Review before piping if you prefer:

```bash
curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/install.sh -o install.sh
less install.sh
PREFIX="$HOME/.local" bash install.sh
```

Uninstall:

```bash
rm -f "$HOME/.local/bin/media-sorterr"
```

## Container

```bash
docker run --rm -p 8888:8787 \
  -v "$PWD/config:/config:ro" \
  -v /srv/incoming:/incoming \
  -v /srv/archive:/archive \
  -v media-sorterr-state:/state \
  -e MEDIA_SORTER_CONFIG=/config/docker.toml \
  ghcr.io/basraven/media-sorterr:latest
```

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
