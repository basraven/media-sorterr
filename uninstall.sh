#!/usr/bin/env bash
# Uninstall media-sorterr installed by install.sh.
#
#   curl -fsSL https://raw.githubusercontent.com/basraven/media-sorterr/main/uninstall.sh | bash
#
# Removes the executable from <prefix>/bin. Your config file and state directory
# are left untouched.
#
# Environment:
#   PREFIX=/usr/local   prefix used during install (default: ~/.local)
set -euo pipefail

BIN="media-sorterr"
prefix="${PREFIX:-$HOME/.local}"
dest="${prefix}/bin"
target="${dest}/${BIN}"

fail() { printf 'error: %s\n' "$*" >&2; exit 1; }

if [ ! -e "$target" ]; then
  printf '%s is not installed in %s\n' "$BIN" "$dest"
  exit 0
fi

# A system-wide install (PREFIX=/usr/local with sudo) needs the same privileges
# to remove it. Surface a useful hint instead of a bare "permission denied".
if ! rm -f "$target" 2>/dev/null; then
  fail "cannot remove ${target}; rerun with PREFIX=${prefix} and sudo"
fi

# install.sh creates <prefix>/bin; drop it again when nothing else lives there.
rmdir "$dest" 2>/dev/null || true

printf '\nUninstalled %s from %s\n' "$BIN" "$target"
case ":${PATH}:" in
  *":${dest}:"*)
    printf 'Remove this directory from PATH in your shell profile:\n\n  %s\n\n' "$dest"
    ;;
esac
printf 'Your config file and state directory were left untouched.\n'
