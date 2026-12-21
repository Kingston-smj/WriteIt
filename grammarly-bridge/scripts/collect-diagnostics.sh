#!/usr/bin/env bash
# Collect app logs, crash reports and environment info for bug reports.
#
# Usage:
#   scripts/collect-diagnostics.sh [OUTPUT_DIR]
#
# Writes a redacted report bundle under OUTPUT_DIR (default:
# ~/grammarly-bridge-diagnostics/<timestamp>) and prints a .tar.gz path.
# No window is opened and no Grammarly credentials/cookie values are included.

set -u

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP_DIR="$(dirname "$SCRIPT_DIR")"
REPO_DIR="$(dirname "$APP_DIR")"
STAMP="$(date +%Y%m%d-%H%M%S)"
OUT="${1:-$HOME/grammarly-bridge-diagnostics/$STAMP}"

umask 077
mkdir -p "$OUT"
chmod 700 "$OUT"

APP_ID="com.kingston.grammarlybridge"
APP_DATA="${XDG_DATA_HOME:-$HOME/.local/share}/$APP_ID"
APP_CONFIG="${XDG_CONFIG_HOME:-$HOME/.config}/grammarly-bridge/config.json"
APP_LOG="${XDG_STATE_HOME:-$HOME/.local/state}/grammarly-bridge/app.log"
DESKTOP_FILE="${XDG_DATA_HOME:-$HOME/.local/share}/applications/$APP_ID.desktop"
LOCK_FILE="${XDG_RUNTIME_DIR:-/tmp}/grammarly-bridge.lock"

have() { command -v "$1" >/dev/null 2>&1; }

section() {
  printf '\n===== %s =====\n' "$1"
}

# --- system.txt -------------------------------------------------------------
{
  section "collected"
  date -Is
  printf 'hostname: %s\n' "$(hostname 2>/dev/null || true)"
  uname -a

  section "os-release"
  cat /etc/os-release 2>/dev/null || true

  section "session environment"
  for name in XDG_SESSION_TYPE XDG_CURRENT_DESKTOP XDG_SESSION_DESKTOP \
    WAYLAND_DISPLAY DISPLAY XDG_RUNTIME_DIR DBUS_SESSION_BUS_ADDRESS \
    XDG_DATA_DIRS XDG_STATE_HOME XDG_CONFIG_HOME; do
    printf '%s=%s\n' "$name" "${!name:-}"
  done

  section "processes"
  pgrep -af 'grammarly-bridge|WebKitWebProcess|WebKitNetworkProcess' 2>/dev/null || true

  section "instance lock"
  ls -l "$LOCK_FILE" 2>&1 || true

  section "tree"
  printf 'app_dir: %s\n' "$APP_DIR"
  (cd "$REPO_DIR" 2>/dev/null && git rev-parse HEAD 2>/dev/null && git status --short 2>/dev/null | head -30) || true
  ls -l "$REPO_DIR/target/debug/grammarly-bridge" "$APP_DIR/../target/debug/grammarly-bridge" 2>&1 || true
} > "$OUT/system.txt" 2>&1

# --- versions.txt -----------------------------------------------------------
{
  section "relevant packages"
  if have dpkg-query; then
    for pkg in libwebkit2gtk-4.1-0 libgtk-3-0 libsoup-3.0-0 xdg-desktop-portal \
      xdg-desktop-portal-gnome xdg-desktop-portal-gtk xclip xsel wl-clipboard; do
      dpkg-query -W -f='${Package} ${Version} ${Status}\n' "$pkg" 2>/dev/null || true
    done
  fi

  section "clipboard tools"
  for tool in xclip xsel wl-copy wl-paste; do
    if have "$tool"; then
      printf '%s: %s\n' "$tool" "$(command -v "$tool")"
    else
      printf '%s: missing\n' "$tool"
    fi
  done

  section "rust / cargo"
  rustc --version 2>&1 || true
  cargo --version 2>&1 || true
} > "$OUT/versions.txt" 2>&1

# --- portal.txt -------------------------------------------------------------
{
  section "portal processes"
  pgrep -af 'xdg-desktop-portal' 2>/dev/null || true

  section "portal backend files"
  for file in /usr/share/xdg-desktop-portal/portals/*.portal; do
    [ -f "$file" ] || continue
    printf '%s\n' "--- $file"
    cat "$file"
  done
  cat /usr/share/xdg-desktop-portal/gnome-portals.conf 2>/dev/null || true

  section "portal units"
  for unit in xdg-desktop-portal.service xdg-desktop-portal-gnome.service; do
    if have systemctl; then
      printf '%s: %s\n' "$unit" "$(systemctl --user is-active "$unit" 2>/dev/null || true)"
    fi
  done
} > "$OUT/portal.txt" 2>&1

# --- clipboard.txt ----------------------------------------------------------
{
  section "desktop entry"
  if [ -f "$DESKTOP_FILE" ]; then
    cat "$DESKTOP_FILE"
  else
    printf 'missing: %s\n' "$DESKTOP_FILE"
  fi

  section "config"
  if [ -f "$APP_CONFIG" ]; then
    cat "$APP_CONFIG"
  else
    printf 'missing: %s (using defaults)\n' "$APP_CONFIG"
  fi
} > "$OUT/config-and-desktop.txt" 2>&1

# --- webkit-profile.txt (metadata only, no cookie values) -------------------
{
  section "profile directory"
  ls -la "$APP_DATA" 2>&1 || true

  section "cookie metadata (names/domains only, values redacted)"
  if [ -f "$APP_DATA/cookies" ]; then
    awk 'NF >= 7 {
      domain = $1
      sub(/^#HttpOnly_/, "", domain)
      printf "%s\t%s\texpires=%s\n", domain, $6, $5
    }' "$APP_DATA/cookies"
  else
    printf 'missing cookies file\n'
  fi

  section "profile timestamps"
  find "$APP_DATA" -maxdepth 2 -type f -printf '%TY-%Tm-%Td %TH:%TM:%TS %s %p\n' 2>/dev/null \
    | sort | tail -40 || true
} > "$OUT/webkit-profile.txt" 2>&1

# --- app-log.txt ------------------------------------------------------------
if [ -f "$APP_LOG" ]; then
  cp "$APP_LOG" "$OUT/app-log.txt"
  chmod 600 "$OUT/app-log.txt"
else
  printf 'no app log at %s\n' "$APP_LOG" > "$OUT/app-log.txt"
fi
for rotated in "$APP_LOG.1"; do
  if [ -f "$rotated" ]; then
    cp "$rotated" "$OUT/app-log.1.txt"
  fi
done

# --- crashes.txt ------------------------------------------------------------
{
  section "coredumpctl"
  if have coredumpctl; then
    coredumpctl list --no-pager 2>&1 | tail -30 || true
  else
    printf 'coredumpctl not installed\n'
  fi

  section "journal (user, errors mentioning app/webkit)"
  if have journalctl; then
    journalctl --user -b --no-pager -p warning -n 500 2>/dev/null \
      | grep -iE 'grammarly-bridge|webkit|segfault|panic' | tail -80 || true
  fi
} > "$OUT/crashes.txt" 2>&1

# --- wayland-probe.txt ------------------------------------------------------
PROBE="$REPO_DIR/target/debug/examples/probe"
if [ ! -x "$PROBE" ]; then
  PROBE="$APP_DIR/../target/debug/examples/probe"
fi
if [ -x "$PROBE" ]; then
  timeout 8 "$PROBE" > "$OUT/wayland-probe.txt" 2>&1 || true
else
  printf 'probe binary not built (run: cargo build --example probe)\n' > "$OUT/wayland-probe.txt"
fi

# --- bundle -----------------------------------------------------------------
cat > "$OUT/README.txt" <<EOF
Grammarly Bridge diagnostics collected $(date -Is).

Key files:
- app-log.txt         app info/error/panic log
- system.txt          session, environment, processes, git info
- versions.txt        package and clipboard-tool versions
- portal.txt          portal backend configuration
- config-and-desktop.txt  app config and .desktop entry
- webkit-profile.txt  WebKit profile metadata (cookie values redacted)
- crashes.txt         recent coredump/journal entries
- wayland-probe.txt   Wayland clipboard protocol check

Cookie values/auth tokens are intentionally omitted.
EOF

ARCHIVE="$OUT.tar.gz"
tar -czf "$ARCHIVE" -C "$(dirname "$OUT")" "$(basename "$OUT")"
printf 'Diagnostics written to:\n  %s\n  %s\n' "$OUT" "$ARCHIVE"
