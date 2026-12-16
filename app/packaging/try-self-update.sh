#!/bin/bash
# Lets an older AppImage of the app update itself to a newer one, all on this machine:
#
#   app/packaging/try-self-update.sh [OLD_VERSION] [NEW_VERSION]     (default 0.3.0 0.3.1)
#
# 1. Builds two AppImages of this checkout baked with the two versions (release builds, so they
#    may update themselves). Kept in $WORK (default /tmp/fc-self-update) and reused: delete
#    that folder after changing the code.
# 2. Serves a pretend GitHub "latest release" of the newer one (its JSON with the asset's
#    sha256 digest, and the asset) on 127.0.0.1.
# 3. Starts the older one from $WORK/Apps with settings, cache and lock of its own, no window,
#    made-up audio, FADER_CONSOLE_UPDATE_API pointing at the pretend GitHub and
#    FADER_CONSOLE_INSTALL_UPDATE=1 (no window to click "Update to …" in).
# 4. Checks that the AppImage file was replaced by the new one, the old copy quit, the new copy
#    runs (with --background and FADER_CONSOLE_RESTARTED=1) and holds the lock, says the new
#    version, and the settings file is unchanged. Then stops it.
#
# MODE=window runs the app with its window and tray instead (needs a display, e.g.
# `MODE=window xvfb-run -a app/packaging/try-self-update.sh`).
#
# Needs what an AppImage build needs (see app/README.md) and FUSE (or APPIMAGE_EXTRACT_AND_RUN=1).
set -euo pipefail

OLD=${1:-0.3.0}
NEW=${2:-0.3.1}
WORK=${WORK:-/tmp/fc-self-update}
HERE=$(cd "$(dirname "$0")" && pwd)
TAURI="$HERE/../src-tauri"
mkdir -p "$WORK/releases" "$WORK/Apps" "$WORK/config/fader-console" "$WORK/cache"

say() { printf '\n== %s\n' "$*"; }
fail() { printf '\nFAILED: %s\n' "$*"; exit 1; }

build() { # build VERSION FILE
  if [ -x "$2" ]; then echo "using $2"; return; fi
  say "building the $1 AppImage (a few minutes)"
  (cd "$TAURI" && FADER_CONSOLE_VERSION=$1 CARGO_TARGET_DIR="$WORK/target" \
    CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_OPT_LEVEL=1 \
    npx --prefix ../ui tauri build --bundles appimage --config "{\"version\":\"$1\"}" -- --locked)
  cp "$WORK"/target/release/bundle/appimage/*_"$1"_amd64.AppImage "$2"
  chmod 755 "$2"
}
build "$OLD" "$WORK/fader-console-$OLD"
build "$NEW" "$WORK/releases/fader-console-x86_64"
test "$("$WORK/fader-console-$OLD" --version)" = "$OLD" || fail "the old build isn't $OLD"
test "$("$WORK/releases/fader-console-x86_64" --version)" = "$NEW" || fail "the new build isn't $NEW"

say "pretend GitHub release v$NEW"
PORT=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
BASE="http://127.0.0.1:$PORT"
DIGEST=$(sha256sum "$WORK/releases/fader-console-x86_64" | cut -d' ' -f1)
cat > "$WORK/releases/latest" <<EOF
{"tag_name": "v$NEW", "html_url": "$BASE/release-page",
 "assets": [{"name": "fader-console-esp32s3.bin", "browser_download_url": "$BASE/nothing"},
            {"name": "fader-console-x86_64", "browser_download_url": "$BASE/fader-console-x86_64",
             "digest": "sha256:$DIGEST"}]}
EOF
python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$WORK/releases" \
  > "$WORK/http.log" 2>&1 &
SERVER=$!
cleanup() {
  kill "$SERVER" 2>/dev/null || true
  if [ -n "${OLD_PID:-}" ]; then kill "$OLD_PID" 2>/dev/null || true; fi
}
trap cleanup EXIT

say "installing $OLD in $WORK/Apps, with settings of its own"
APP="$WORK/Apps/fader-console-x86_64"
cp "$WORK/fader-console-$OLD" "$APP"
rm -rf "$WORK/cache"/* "$WORK/config/fader-console"/*
# settings someone made: they must stay as they are
cat > "$WORK/config/fader-console/config.json" <<'EOF'
{
  "transport": "usb",
  "serial_port": "NO-SUCH-PORT",
  "names": {
    "spotify": "Tunes"
  },
  "colors": {
    "discord": "5865F2"
  }
}
EOF
INSTANCE="fc-self-update-$$"
export XDG_CONFIG_HOME="$WORK/config" XDG_CACHE_HOME="$WORK/cache" FADER_CONSOLE_INSTANCE="$INSTANCE"
export FADER_CONSOLE_FAKE_AUDIO=1 FADER_CONSOLE_UPDATE_API="$BASE/latest" FADER_CONSOLE_INSTALL_UPDATE=1
unset FADER_CONSOLE_RESTARTED
if [ "${MODE:-headless}" = window ]; then
  [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] || fail "MODE=window needs a display"
  ARGS=(-v)
else
  unset DISPLAY WAYLAND_DISPLAY
  ARGS=(--no-tray -v)
fi

say "starting $OLD (it checks for updates 10 s after start)"
"$APP" "${ARGS[@]}" > "$WORK/old.log" 2>&1 &
OLD_PID=$!
sleep 3
SETTINGS_BEFORE=$(sha256sum "$WORK/config/fader-console/config.json" | cut -d' ' -f1)

for _ in $(seq 120); do
  [ "$(sha256sum "$APP" | cut -d' ' -f1)" = "$DIGEST" ] && break
  sleep 0.5
done
[ "$(sha256sum "$APP" | cut -d' ' -f1)" = "$DIGEST" ] || { cat "$WORK/old.log"; fail "the AppImage wasn't replaced"; }
echo "$APP is now the $NEW AppImage"

for _ in $(seq 40); do kill -0 "$OLD_PID" 2>/dev/null || break; sleep 0.5; done
kill -0 "$OLD_PID" 2>/dev/null && fail "the old copy didn't quit"
OLD_PID=""
echo "the old copy quit"

# the new copy: holds the lock (a second start says so), started with --background
for _ in $(seq 60); do
  grep -q "Fader Console app $NEW" "$WORK/config/fader-console/fader-console.log" 2>/dev/null && break
  sleep 0.5
done
grep -q "Fader Console app $NEW" "$WORK/config/fader-console/fader-console.log" \
  || { cat "$WORK/old.log"; fail "the new version didn't start"; }
# the oldest match: the app itself (its helper processes start as copies of it)
NEW_PID=$(pgrep -f -o -- "fader-console ${ARGS[*]} --background") || fail "no new process with --background"
tr '\0' '\n' < "/proc/$NEW_PID/environ" | grep -qx "FADER_CONSOLE_RESTARTED=1" \
  || fail "the new copy wasn't started with FADER_CONSOLE_RESTARTED=1"
tr '\0' '\n' < "/proc/$NEW_PID/environ" | grep -qx "APPIMAGE=$APP" || fail "the new copy isn't the AppImage"
echo "new copy: pid $NEW_PID: $(tr '\0' ' ' < "/proc/$NEW_PID/cmdline")"
SECOND=$("$APP" --background 2>&1 || true)
echo "$SECOND" | grep -q "Fader Console is already running" || fail "the new copy doesn't hold the lock: $SECOND"

SETTINGS_AFTER=$(sha256sum "$WORK/config/fader-console/config.json" | cut -d' ' -f1)
[ "$SETTINGS_BEFORE" = "$SETTINGS_AFTER" ] || fail "the settings file changed"
echo "settings unchanged:"; head -5 "$WORK/config/fader-console/config.json"
[ -z "$(ls -A "$WORK/cache/fader-console/update")" ] || fail "the download was left in the cache"

say "log"
grep -E "update|Fader Console app|installing|starting" "$WORK/config/fader-console/fader-console.log" || true

say "stopping the new copy"
"$APP" --quit || fail "--quit found nothing running"
for _ in $(seq 20); do kill -0 "$NEW_PID" 2>/dev/null || break; sleep 0.1; done
kill -0 "$NEW_PID" 2>/dev/null && fail "the new copy is still running after --quit"
say "self-update $OLD -> $NEW: OK"
