#!/usr/bin/env bash
# Launch openbotd (headless daemon) + openbot-gui on the real desktop,
# detached with setsid so they survive terminal/session restarts.
# The GUI runs under a tiny supervisor loop: if it exits (window closed,
# crash), it relaunches after 2s — the daemon keeps working regardless.
# Usage: scripts/launch-desktop.sh [--no-supervise]
set -u
cd "$(dirname "$0")/.."
export DISPLAY="${DISPLAY:-:0}"
[ -e /tmp/opencode/libclang-deb ] && source scripts/lvgl-env.sh || true

if ! curl -s -m 3 http://127.0.0.1:4319/health >/dev/null 2>&1; then
  echo "starting openbotd..."
  setsid nohup ./target/release/openbotd > target/e2e/daemon.log 2>&1 &
  sleep 2
fi
curl -s -m 3 http://127.0.0.1:4319/health >/dev/null && echo "daemon: healthy" || echo "daemon: NOT responding (check target/e2e/daemon.log)"

if pgrep -x openbot-gui >/dev/null 2>&1; then
  echo "openbot-gui already running (pid $(pgrep -x openbot-gui | head -1))"
  exit 0
fi

if [ "${1:-}" = "--no-supervise" ]; then
  setsid nohup env DISPLAY="$DISPLAY" ./target/release/openbot-gui > /tmp/opencode/lvgl-spike/gui-desktop.log 2>&1 &
  echo "openbot-gui launched on $DISPLAY (pid $!)"
else
  setsid nohup bash -c '
    while true; do
      DISPLAY="'"$DISPLAY"'" ./target/release/openbot-gui >> /tmp/opencode/lvgl-spike/gui-desktop.log 2>&1
      sleep 2
    done' >/dev/null 2>&1 &
  echo "openbot-gui supervisor launched on $DISPLAY (auto-restart on exit)"
fi
sleep 3
pgrep -ax openbot-gui || echo "GUI failed to start — see /tmp/opencode/lvgl-spike/gui-desktop.log"
