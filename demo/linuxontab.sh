#!/bin/sh
# Browser demo bootstrap for LinuxOnTab (https://linuxontab.com/).
#
# Boots inside LinuxOnTab's disposable Alpine VM, installs the latest
# media-sorterr release, starts it with synthetic sample media, exposes the
# web console through LinuxOnTab's tunnel, and prints both GUI and CLI entry
# points. Run from LinuxOnTab with:
#
#   ?postboot=https://raw.githubusercontent.com/basraven/media-sorterr/main/demo/linuxontab.sh
#
# Optional environment overrides:
#   MEDIA_SORTER_VERSION=0.2.0       pin a release (default: latest)
#   MEDIA_SORTER_DEMO_DIR=/path      demo directory (default: ~/media-sorterr-demo)
#   MEDIA_SORTER_DEMO_TUNNEL=0       skip the LinuxOnTab tunnel (local testing)
set -eu

REPO="basraven/media-sorterr"
RAW_BASE="${MEDIA_SORTER_DEMO_RAW:-https://raw.githubusercontent.com/${REPO}/main}"
DEMO_DIR="${MEDIA_SORTER_DEMO_DIR:-${HOME:-/root}/media-sorterr-demo}"
BIN_DIR="${DEMO_DIR}/bin"
LIBRARY_DIR="${DEMO_DIR}/library"
ARCHIVE_DIR="${DEMO_DIR}/archive"
WORK_DIR="${DEMO_DIR}/work"
CONFIG="${DEMO_DIR}/config.toml"
BIN="${BIN_DIR}/media-sorterr"
SERVER_LOG="${DEMO_DIR}/server.log"
TUNNEL_LOG="${DEMO_DIR}/tunnel.log"
GUI_PORT=8787
TUNNEL_RELAY="${TUNNEL_BASE:-https://linuxontab-tunnel.fly.dev}"

fail() { printf '\n[media-sorterr demo] error: %s\n' "$*" >&2; exit 1; }

need() { command -v "$1" >/dev/null 2>&1 || fail "missing required command: $1"; }

need wget
need tar
need sha256sum
need awk
need sed
need uname

case "$(uname -s)" in
  Linux) ;;
  *) fail "this demo expects Linux (got $(uname -s))" ;;
esac

case "$(uname -m)" in
  x86_64|amd64) arch="x86_64" ;;
  aarch64|arm64) arch="aarch64" ;;
  i386|i486|i586|i686) arch="i686" ;;
  *) fail "unsupported architecture: $(uname -m)" ;;
esac
target="${arch}-unknown-linux-musl"

printf '\n[media-sorterr demo] preparing %s\n' "$DEMO_DIR"
mkdir -p "$BIN_DIR" "$LIBRARY_DIR" "$WORK_DIR" \
  "${ARCHIVE_DIR}/2024/06-lisbon" "${ARCHIVE_DIR}/2024/06-sintra"

# --- Resolve and download a verified release -------------------------------
version="${MEDIA_SORTER_VERSION:-}"
if [ -z "$version" ]; then
  # The release page redirect works without GitHub API rate limits.
  version=$(wget -qO- "https://github.com/${REPO}/releases/latest" \
    | sed -n 's/.*releases\/tag\/v\([0-9][0-9.]*\)".*/\1/p' \
    | head -n 1)
fi
[ -n "$version" ] || fail "could not determine the latest release"
version="${version#v}"
asset="media-sorterr-${version}-${target}.tar.gz"
release_base="https://github.com/${REPO}/releases/download/v${version}"

tmp=$(mktemp -d)
cleanup() { rm -rf "$tmp"; }
trap cleanup EXIT INT TERM

printf '[media-sorterr demo] downloading media-sorterr %s (%s)\n' "$version" "$target"
wget -qO "${tmp}/${asset}" "${release_base}/${asset}" || fail "download failed: ${asset}"
wget -qO "${tmp}/SHA256SUMS" "${release_base}/SHA256SUMS" || fail "download failed: SHA256SUMS"
expected=$(awk -v file="$asset" '{ name=$2; sub(/^\.\//, "", name); if (name == file) { print $1; exit } }' "${tmp}/SHA256SUMS")
[ -n "$expected" ] || fail "checksum for ${asset} not found in SHA256SUMS"
actual=$(sha256sum "${tmp}/${asset}" | awk '{ print $1 }')
[ "$expected" = "$actual" ] || fail "checksum mismatch for ${asset}"
tar -xzf "${tmp}/${asset}" -C "$tmp"
src=$(find "$tmp" -type f -name media-sorterr | head -n 1)
[ -n "$src" ] || fail "media-sorterr binary not found in ${asset}"
install -m 0755 "$src" "$BIN"
"$BIN" --version >/dev/null || fail "downloaded binary could not run on this VM"

# --- Synthetic demo library ------------------------------------------------
# Small generated JPEGs with synthetic EXIF timestamps, GPS, and camera
# fields. They produce Lisbon/Sintra review clusters without real personal
# media.
for name in \
  2025-07-12T09-15-00-lisbon.jpg \
  2025-07-12T09-45-00-lisbon.jpg \
  2025-07-12T10-20-00-lisbon.jpg \
  2025-07-13T15-05-00-sintra.jpg \
  2025-07-13T15-30-00-sintra.jpg \
  2025-07-13T16-10-00-sintra.jpg
do
  if [ ! -s "${LIBRARY_DIR}/${name}" ]; then
    wget -qO "${LIBRARY_DIR}/${name}" "${RAW_BASE}/demo/library/${name}" \
      || fail "could not download demo image ${name}"
  fi
done

# Seed a small existing archive so `scan` has a non-empty destination and
# archive-structure detection has something to learn from.
for rel in \
  2024/06-lisbon/2024-06-08T10-00-00-lisbon.jpg \
  2024/06-sintra/2024-06-09T14-00-00-sintra.jpg
do
  if [ ! -s "${ARCHIVE_DIR}/${rel}" ]; then
    wget -qO "${ARCHIVE_DIR}/${rel}" "${RAW_BASE}/demo/archive/${rel}" \
      || fail "could not download archive sample ${rel}"
  fi
done

cat > "$CONFIG" <<EOF
[server]
bind = "127.0.0.1:${GUI_PORT}"
public_url = "http://localhost:${GUI_PORT}"

[paths]
landing_zone = "${LIBRARY_DIR}"
archive_root = "${ARCHIVE_DIR}"
work_dir = "${WORK_DIR}"

[scan]
settle_window_secs = 0
settle_max_wait_secs = 0
max_probe_concurrency = 4

[clustering]
gap_hours = 6.0

[folders]
folder_template = "{year}/{month}-{activity}"
filename_template = "{original_name}"
auto_detect_from_archive = true

[transfer]
default_mode = "copy"
verify_source_unchanged = true

[dedupe]
mode = "exact"
check_archive = true
index_archive_on_first_run = true

[archive_dedup]
mode = "perceptual"
keeper = "oldest"
perceptual_threshold = 8
quarantine_dir = ".media-sorterr/quarantine"

[inference]
backend = "local"
device = "cpu"
visual_analysis = false
video_frames = 0

[geocoding]
enabled = true
cache_ttl_days = 0

[auth]
mode = "dev"
dev_bypass_confirm = true

[notifications.ntfy]
enabled = false
EOF

# Seed the reverse-geocoder cache for the demo coordinates so review shows
# place-aware labels without calling an external geocoding service.
fetched_at=$(date -u +%Y-%m-%dT%H:%M:%SZ)
cat > "${WORK_DIR}/geocode-cache.json" <<EOF
{
  "schema_version": 1,
  "entries": {
    "38.7222,-9.1394": {
      "place": {
        "city": "Lisbon",
        "country": "Portugal",
        "display_name": "Lisbon, Portugal",
        "provider": "nominatim",
        "country_code": "pt"
      },
      "fetched_at": "${fetched_at}"
    },
    "38.8028,-9.3942": {
      "place": {
        "city": "Sintra",
        "country": "Portugal",
        "display_name": "Sintra, Portugal",
        "provider": "nominatim",
        "country_code": "pt"
      },
      "fetched_at": "${fetched_at}"
    }
  }
}
EOF

# A wrapper makes plain `media-sorterr ...` use the demo config in the
# interactive LinuxOnTab shell, without exporting anything in the VM shell.
wrapper="$BIN_DIR/media-sorterr-demo"
cat > "$wrapper" <<EOF
#!/bin/sh
exec "${BIN}" --config "${CONFIG}" "\$@"
EOF
chmod 0755 "$wrapper"
if [ -d /usr/local/bin ] && [ -w /usr/local/bin ]; then
  ln -sf "$wrapper" /usr/local/bin/media-sorterr
fi

# --- Start the server ------------------------------------------------------
if [ -f "${DEMO_DIR}/server.pid" ] && kill -0 "$(cat "${DEMO_DIR}/server.pid")" 2>/dev/null; then
  printf '[media-sorterr demo] server already running\n'
else
  printf '[media-sorterr demo] starting web console on 127.0.0.1:%s\n' "$GUI_PORT"
  : > "$SERVER_LOG"
  nohup "$BIN" --config "$CONFIG" serve >"$SERVER_LOG" 2>&1 </dev/null &
  echo $! > "${DEMO_DIR}/server.pid"
fi

server_pid=$(cat "${DEMO_DIR}/server.pid")
i=0
ready=0
while [ "$i" -lt 120 ]; do
  if wget -qO /dev/null "http://127.0.0.1:${GUI_PORT}/healthz" 2>/dev/null; then
    ready=1
    break
  fi
  if ! kill -0 "$server_pid" 2>/dev/null; then
    printf '\n[media-sorterr demo] server exited during startup:\n' >&2
    tail -n 30 "$SERVER_LOG" >&2 || true
    fail "server did not start"
  fi
  sleep 1
  i=$((i + 1))
done
[ "$ready" = "1" ] || {
  tail -n 30 "$SERVER_LOG" >&2 || true
  fail "server did not become healthy in time"
}

# --- Expose the console through LinuxOnTab's tunnel ------------------------
gui_url="http://127.0.0.1:${GUI_PORT}/"
if [ "${MEDIA_SORTER_DEMO_TUNNEL:-1}" = "1" ]; then
  printf '[media-sorterr demo] opening browser port tunnel (first run installs helpers)…\n'
  : > "$TUNNEL_LOG"
  # Remove any cached pairing code so we do not reuse a tunnel that lacks 8787.
  rm -f /tmp/tunnel.code
  if wget -qO /tmp/tunnel-up.sh https://linuxontab.com/local/tunnel-up.sh 2>>"$TUNNEL_LOG"; then
    nohup sh /tmp/tunnel-up.sh --new "$GUI_PORT" >"$TUNNEL_LOG" 2>&1 </dev/null &
    echo $! > "${DEMO_DIR}/tunnel.pid"

    i=0
    code=""
    while [ "$i" -lt 360 ]; do
      if [ -s /tmp/tunnel.code ]; then
        code=$(head -n 1 /tmp/tunnel.code | tr -d '[:space:]')
        [ -n "$code" ] && break
      fi
      sleep 1
      i=$((i + 1))
    done
    if [ -n "$code" ]; then
      GUI_URL="${TUNNEL_RELAY}/port/http/${code}/${GUI_PORT}/"
      gui_url="$GUI_URL"
      sleep 4
    else
      printf '[media-sorterr demo] warning: tunnel did not produce a pairing code; see %s\n' "$TUNNEL_LOG" >&2
    fi
  else
    printf '[media-sorterr demo] warning: could not download the LinuxOnTab tunnel helper\n' >&2
  fi
fi

# --- Print the handoff -----------------------------------------------------
cat <<EOF

====================================================================
 media-sorterr browser demo is ready

 Web console:
   ${gui_url}

 CLI (use the terminal in this tab):
   media-sorterr --help
   media-sorterr scan --wait
   media-sorterr plans
   media-sorterr approve <batch_id> --all
   media-sorterr execute <batch_id>
   # Or do review and execution in the web console.

 Sample library: ${LIBRARY_DIR}
 Logs:            ${SERVER_LOG}
                  ${TUNNEL_LOG}

 This is a disposable LinuxOnTab VM with synthetic sample data only.
 The tunnel code is not authentication; do not put real media here.
 Close the tab to discard the VM.
====================================================================

EOF
