#!/usr/bin/env sh
# Install media-sorterr from GitHub releases into a user-local prefix.
#
#   curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/install.sh | sh
#
# Environment:
#   PREFIX=/usr/local        install prefix (default: ~/.local)
#   MEDIA_SORTER_VERSION=0.1.3  pin a version (default: latest release)
set -eu

REPO="basraven/media-sorterr"
BIN="media-sorterr"

fail() { printf 'error: %s\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || fail "missing required command: $1"; }

need curl
need tar

case "$(uname -s)" in
  Linux)  os="unknown-linux-musl" ;;
  Darwin) os="apple-darwin" ;;
  *) fail "unsupported operating system: $(uname -s). Download a release manually." ;;
esac
case "$(uname -m)" in
  x86_64|amd64) arch="x86_64" ;;
  aarch64|arm64) arch="aarch64" ;;
  i386|i486|i586|i686) arch="i686" ;;
  *) fail "unsupported architecture: $(uname -m). Download a release manually." ;;
esac
if [ "$arch" = "i686" ] && [ "$os" != "unknown-linux-musl" ]; then
  fail "unsupported architecture: $(uname -m) on $(uname -s). Download a release manually."
fi
target="${arch}-${os}"

version="${MEDIA_SORTER_VERSION:-}"
if [ -z "$version" ]; then
  latest_url=$(curl -fsSL -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest")
  version="${latest_url##*/tag/v}"
  version="${version##*/tag/}"
  [ "$version" != "$latest_url" ] || fail "could not determine the latest release"
fi
version="${version#v}"
case "$version" in
  [0-9]*) ;;
  *) fail "invalid version: $version" ;;
esac

asset="${BIN}-${version}-${target}.tar.gz"
base="https://github.com/${REPO}/releases/download/v${version}"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' 0

printf 'Downloading %s %s (%s)...\n' "$BIN" "$version" "$target"
curl -fsSL "${base}/${asset}" -o "${tmp}/${asset}"
curl -fsSL "${base}/SHA256SUMS" -o "${tmp}/SHA256SUMS"

expected=$(awk -v file="$asset" '{ name=$2; sub(/^\.\//, "", name); if (name == file) { print $1; exit } }' "${tmp}/SHA256SUMS")
[ -n "$expected" ] || fail "checksum for ${asset} not found in SHA256SUMS"
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "${tmp}/${asset}" | awk '{print $1}')
else
  actual=$(shasum -a 256 "${tmp}/${asset}" | awk '{print $1}')
fi
[ "$expected" = "$actual" ] || fail "checksum mismatch for ${asset}"

tar -xzf "${tmp}/${asset}" -C "$tmp"
src=$(find "$tmp" -type f -name "$BIN" | head -n 1)
[ -n "$src" ] || fail "binary not found in ${asset}"

prefix="${PREFIX:-$HOME/.local}"
dest="${prefix}/bin"
mkdir -p "$dest" 2>/dev/null || fail "cannot create ${dest}; rerun with PREFIX=\$HOME/.local or use sudo"
install -m 0755 "$src" "${dest}/${BIN}"

if [ "$(uname -s)" = "Darwin" ]; then
  xattr -d com.apple.quarantine "${dest}/${BIN}" 2>/dev/null || true
fi

printf '\nInstalled %s %s to %s\n' "$BIN" "$version" "${dest}/${BIN}"
printf 'To uninstall: curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/uninstall.sh | sh\n'
if ! printf ':%s:' "$PATH" | grep -q ":${dest}:"; then
  printf 'Add it to your PATH:\n\n  export PATH="%s:$PATH"\n\n' "$dest"
fi
"${dest}/${BIN}" --version || true
