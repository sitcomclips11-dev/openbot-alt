#!/usr/bin/env bash
# LVGL GUI vision-verification loop — runs on a VIRTUAL display (:99 Xvfb),
# never on the user's real desktop (:0). The agent reads the PNGs back
# (vision) and iterates until clean.
#
# Two capture modes:
#  - snapshot scenarios (sections/pages): OPENBOT_GUI_SNAPSHOT env writes an
#    app-level PPM from Ui::snapshot() (view tree only, overlays excluded) —
#    deterministic, no clicks needed.
#  - interactive scenarios: real SDL window on Xvfb; screenshots via
#    `import -window root`; input via xdotool (client-pixel coords derived
#    from live window geometry; bare Xvfb has no WM decorations, so client
#    origin == window origin).
#
# Window is 1280x800. Calibrated client coords (verified 2026-12-15):
#   rail x=26 | logo 26,35 | hub 26,95 | threads 26,140 | usage 26,185
#   files 26,230 | more 26,275 | flare H-250 | store H-205 | help H-160
#   gear 26,H-115 | computer 26,H-45
#   sidebar + button (95,35) | search (150,35) | tune (230,95)
#   header pair (1115,25) | model pill (640,25) | layout (795,25)
#   composer textarea (430,H-55) | voice (1150,H-55) | mic (1195,H-55) send (1240,H-55)
#   settings nav x=420: general 135 appearance 172 notifications 209 voice 246 keyboard 283
#   dock seat (tucked edge) (1265,375)
#
# Xvfb: system Xvfb if present, else locally extracted deb in
# /tmp/opencode/xvfb-deb/root/usr/bin/Xvfb (apt-get download + dpkg -x; no sudo).
#
# Usage: scripts/gui-verify.sh <main|chat-send|settings-nav|dictation|pair|dialog|dock|pages|section>
# Env:   GUI_SECTION=<section>   (section scenario: appearance|general|voice|network|providers|...)
#        VD_DISPLAY=99           (virtual display number)
#        VD_STOP=1               -> also stop the virtual display afterwards
set -u
cd "$(dirname "$0")/.."
VDISPLAY="${VD_DISPLAY:-99}"
export DISPLAY=":$VDISPLAY"
OUT=target/e2e/verify-vd
mkdir -p "$OUT"
SCEN="${1:-main}"
XVFB_BIN="$(command -v Xvfb || echo /tmp/opencode/xvfb-deb/root/usr/bin/Xvfb)"
[ -f crates/ob-gui/.lvgl-env ] || true
# shellcheck disable=SC1091
[ -e /tmp/opencode/libclang-deb ] && source scripts/lvgl-env.sh || true

ensure_vdisplay() {
  if ! timeout 3 xdotool getdisplaygeometry >/dev/null 2>&1; then
    "$XVFB_BIN" :"$VDISPLAY" -screen 0 1600x1000x24 -ac >"$OUT/xvfb-$VDISPLAY.log" 2>&1 &
    echo $! > "$OUT/xvfb-$VDISPLAY.pid"
    for _ in $(seq 1 20); do timeout 3 xdotool getdisplaygeometry >/dev/null 2>&1 && break; sleep 0.5; done
  fi
  timeout 3 xdotool getdisplaygeometry >/dev/null 2>&1 || { echo "VIRTUAL DISPLAY :$VDISPLAY FAILED (see $OUT/xvfb-$VDISPLAY.log)"; exit 1; }
  echo "virtual display :$VDISPLAY: $(timeout 3 xdotool getdisplaygeometry)"
}

kill_stale() { for p in $(pgrep -x openbot-gui 2>/dev/null); do kill "$p" 2>/dev/null; done; sleep 1; }

WX=0; WY=0; WW=1280; WH=800
launch() {
  kill_stale
  (timeout 240 ./target/debug/openbot-gui > "$OUT/gui.log" 2>&1 &)
  local ok=""
  for _ in $(seq 1 40); do
    W=$(xdotool search --name "^OpenBot Alt$" 2>/dev/null | tail -1)
    [ -n "${W:-}" ] && { ok=1; break; }
    sleep 0.5
  done
  [ -z "$ok" ] && { echo "MAIN WINDOW NOT FOUND on :$VDISPLAY (see $OUT/gui.log)"; exit 1; }
  eval "$(xdotool getwindowgeometry --shell "$W")"
  WX=$X; WY=$Y; WW=$WIDTH; WH=$HEIGHT
  sleep 2
  echo "window at $WX,$WY ${WW}x${WH}"
}
click() { xdotool mousemove $((WX+$1)) $((WY+$2)) click 1; sleep 0.6; }
shot() { import -window root "$OUT/$1.png"; echo "saved $OUT/$1.png"; }

snapshot_scenario() { # $1=name, rest=env assignments
  local name="$1"; shift
  kill_stale
  env DISPLAY=":$VDISPLAY" "$@" \
    OPENBOT_GUI_SNAPSHOT="$OUT/$name.ppm" OPENBOT_GUI_SNAPSHOT_FRAME=220 OPENBOT_GUI_FRAMES=280 \
    timeout 60 ./target/debug/openbot-gui >"$OUT/gui-$name.log" 2>&1
  convert "$OUT/$name.ppm" "$OUT/$name.png" && echo "saved $OUT/$name.png"
}

ensure_vdisplay
case "$SCEN" in
  main)
    launch; shot verify-main ;;
  chat-send)
    launch
    click 430 $((WH-55)); xdotool type --delay 30 "LVGL gui-verify ping"; xdotool key Return; sleep 3
    shot verify-chat ;;
  settings-nav)
    launch
    click 26 $((WH-115)); sleep 1; shot verify-settings
    click 420 135; sleep 0.8; shot verify-settings-general ;;
  dictation)
    launch
    click 1195 $((WH-55)); sleep 1.2; shot verify-dictation ;;
  pair)
    launch
    click 1200 25; sleep 2; shot verify-pair ;;
  dialog)
    launch
    click 95 35; sleep 1; shot verify-dialog ;;
  dock)
    launch
    xdotool mousemove $((WX+1265)) $((WY+375)); sleep 1.2; shot verify-dock-hover
    xdotool click 1; sleep 1; shot verify-dock-panel ;;
  pages)
    for pg in workflows threads usage files; do
      snapshot_scenario "page-$pg" OPENBOT_GUI_PAGE="$pg"
    done ;;
  section)
    [ -n "${GUI_SECTION:-}" ] || { echo "GUI_SECTION required"; exit 1; }
    snapshot_scenario "section-$GUI_SECTION" OPENBOT_GUI_PAGE=settings OPENBOT_GUI_SECTION="$GUI_SECTION" ;;
  *)
    echo "unknown scenario: $SCEN (main|chat-send|settings-nav|dictation|pair|dialog|dock|pages|section)"; exit 1 ;;
esac

kill_stale
if [ "${VD_STOP:-0}" = "1" ] && [ -f "$OUT/xvfb-$VDISPLAY.pid" ]; then
  kill "$(cat "$OUT/xvfb-$VDISPLAY.pid")" 2>/dev/null || true
fi
echo "done: $SCEN (screenshots in $OUT/)"
