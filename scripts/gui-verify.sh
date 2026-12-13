#!/usr/bin/env bash
# GUI vision-verification loop — runs on a VIRTUAL display (:99, Xvfb + xfwm4),
# never on the user's real desktop (:0). Screenshots are app-level
# (`import -window <id>` on :99) and input is xdotool on :99, so the user's
# working focus/windows/mouse are never touched. The agent reads the PNGs
# back (vision) and iterates until clean.
#
# Click targets are CLIENT-PIXEL coordinates for the deterministic 1320x820
# virtual window (geometry read live via xdotool; formulas use $WIDTH/$HEIGHT
# so they track the actual size). Calibrated from captures:
#   rail x=28 | logo y=28 add 74 forum 120 menu 166 | help H-120 gear H-74 computer H-29
#   mic (393,H-65) | composer (850,H-65) | pair (W-98,36)
#   settings tabs x=475: appearance 98 stt 142 tts 186 providers 230 network 274 about 318
#
# Xvfb: system Xvfb if present, else locally extracted deb in
# /tmp/opencode/xvfb-deb/root/usr/bin/Xvfb (apt-get download + dpkg -x; no sudo).
#
# Usage: scripts/gui-verify.sh <main|chat-send|settings-nav|dictation|pair|sidebar>
# Env:   GUI_SECTION=appearance|stt|tts|providers|network|about (initial page)
#        VD_STOP=1  -> also stop the virtual display servers afterwards
set -u
cd "$(dirname "$0")/.."
export DISPLAY=:99
OUT=target/e2e/verify-vd
mkdir -p "$OUT"
SCEN="${1:-main}"
XVFB_BIN="$(command -v Xvfb || echo /tmp/opencode/xvfb-deb/root/usr/bin/Xvfb)"

ensure_vdisplay() {
  if ! xdotool getdisplaygeometry >/dev/null 2>&1; then
    "$XVFB_BIN" :99 -screen 0 1728x1080x24 -ac >"$OUT/xvfb.log" 2>&1 &
    echo $! > "$OUT/xvfb.pid"
    for _ in $(seq 1 20); do xdotool getdisplaygeometry >/dev/null 2>&1 && break; sleep 0.5; done
  fi
  xdotool getdisplaygeometry >/dev/null 2>&1 || { echo "VIRTUAL DISPLAY :99 FAILED (see $OUT/xvfb.log)"; exit 1; }
  if ! wmctrl -m >/dev/null 2>&1; then
    (DISPLAY=:99 xfwm4 >"$OUT/xfwm4.log" 2>&1 &)
    sleep 2
  fi
  echo "virtual display: $(xdotool getdisplaygeometry) wm: $(wmctrl -m 2>/dev/null | grep '^Name:' || echo none)"
}

kill_stale() { for p in $(pgrep -x openbot-gui 2>/dev/null); do kill "$p" 2>/dev/null; done; sleep 1; }

launch() {
  kill_stale
  if [ -n "${GUI_SECTION:-}" ]; then
    (OPENBOT_GUI_SECTION="$GUI_SECTION" dbus-run-session -- timeout 240 ./target/debug/openbot-gui > "$OUT/gui.log" 2>&1 &)
  else
    (dbus-run-session -- timeout 240 ./target/debug/openbot-gui > "$OUT/gui.log" 2>&1 &)
  fi
  for _ in $(seq 1 40); do
    W=$(xdotool search --name "^OpenBot Alt$" 2>/dev/null | tail -1)
    [ -n "${W:-}" ] && break
    sleep 0.5
  done
  [ -z "${W:-}" ] && { echo "MAIN WINDOW NOT FOUND on :99 (see $OUT/gui.log)"; exit 1; }
  sleep 4
  eval "$(xdotool getwindowgeometry --shell "$W")"
  wmctrl -i -a "$W" 2>/dev/null || true
  xdotool windowraise "$W" windowactivate --sync "$W" 2>/dev/null || true
  sleep 1
  eval "$(xdotool getwindowgeometry --shell "$W")"
  echo "window $W at ${X},${Y} ${WIDTH}x${HEIGHT} (virtual :99)"
}

shot() { import -window "$W" "$OUT/$1.png" && echo "shot $OUT/$1.png ($(stat -c%s "$OUT/$1.png")B)"; }

# click_client <client-x-expr> <client-y-expr> [label] — exprs evaluated with WIDTH/HEIGHT in python
click_client() {
  local ax ay ex ey
  ex="${1//WIDTH/$WIDTH}"; ex="${ex//HEIGHT/$HEIGHT}"
  ey="${2//WIDTH/$WIDTH}"; ey="${ey//HEIGHT/$HEIGHT}"
  ax=$(python3 -c "print(int($X + ($ex)))")
  # xdotool --shell Y is frame-inclusive; client area starts 44px lower
  # (xfwm4 titlebar+borders on :99) — measured empirically, every click
  # otherwise lands 44px below its target.
  ay=$(python3 -c "print(int($Y + ($ey) - 44))")
  xdotool mousemove --sync "$ax" "$ay" click 1
  echo "click client($1,$2) abs($ax,$ay) ${3:-}"
  sleep 1
}

type_text() { xdotool type --delay 25 "$1"; sleep 0.3; }
key() { xdotool key "$1"; sleep 0.5; }

ensure_vdisplay
case "$SCEN" in
  main)
    launch; shot 01-main ;;
  chat-send)
    launch; shot 01-main
    click_client "WIDTH*0.55" "HEIGHT-65" "composer input"
    type_text "Reply with exactly: GUI_VERIFY_OK"
    shot 02-typed
    key Return
    sleep 3; shot 03-sent-queued
    sleep 18; shot 04-reply-wait
    sleep 18; shot 05-reply ;;
  settings-nav)
    launch
    click_client "28" "HEIGHT-74" "rail settings gear"
    sleep 1; shot 01-settings-appearance
    click_client "475" "142" "STT tab"; shot 02-settings-stt
    click_client "475" "186" "TTS tab"; shot 03-settings-tts
    click_client "475" "274" "Network tab"; shot 04-settings-network
    click_client "475" "318" "About tab"; shot 05-settings-about ;;
  dictation)
    launch; shot 01-idle
    click_client "393" "HEIGHT-65" "mic toggle"
    sleep 3; shot 02-listening
    sleep 3; shot 03-listening2
    click_client "393" "HEIGHT-65" "mic toggle stop"
    sleep 2; shot 04-stopped ;;
  pair)
    launch
    click_client "WIDTH-98" "36" "Pair device button"
    sleep 3; shot 01-pair-strip ;;
  sidebar)
    launch; shot 01-expanded
    click_client "28" "166" "menu toggle"
    sleep 1; shot 02-collapsed
    click_client "28" "166" "menu toggle back"
    sleep 1; shot 03-expanded2 ;;
  new-agent)
    launch
    click_client "28" "74" "rail add (new agent dialog)"
    sleep 1; shot 01-dialog
    # name field: dialog is 460x446 centred in the 1320x820 window (calibrated from capture)
    click_client "660" "330" "name field"
    type_text "Verify Bot"
    click_client "810" "617" "Create agent button"
    sleep 2; shot 02-created ;;
  hover)
    launch
    # hover an assistant bubble (centre of the second AGENT bubble, calibrated)
    ax=$(python3 -c "print(int($X + 600))"); ay=$(python3 -c "print(int($Y + 400 - 44))")
    xdotool mousemove --sync "$ax" "$ay"; sleep 1
    shot 01-hover-actions ;;
  theme)
    launch
    click_client "28" "HEIGHT-74" "rail settings gear"
    sleep 1
    # Light toggle in the theme card (calibrate from capture)
    click_client "1193" "181" "Light theme toggle"
    sleep 1; shot 01-light-immediate
    sleep 4; shot 02-light-late
    click_client "1069" "181" "Dark theme toggle"
    sleep 3; shot 03-dark ;;
  *) echo "unknown scenario: $SCEN"; exit 2 ;;
esac
kill_stale
if [ "${VD_STOP:-0}" = "1" ] && [ -f "$OUT/xvfb.pid" ]; then kill "$(cat "$OUT/xvfb.pid")" 2>/dev/null || true; fi
echo "done -> $OUT (vision-check the PNGs)"
