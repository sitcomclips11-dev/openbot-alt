#!/usr/bin/env bash
# GUI vision-verification loop — runs on a VIRTUAL display (:99, Xvfb + xfwm4),
# never on the user's real desktop (:0). Screenshots are app-level
# (`import -window <id>` on :99) and input is xdotool on :99, so the user's
# working focus/windows/mouse are never touched. The agent reads the PNGs
# back (vision) and iterates until clean.
#
# Click targets are CLIENT-PIXEL coordinates (geometry read live via xdotool;
# formulas use $WIDTH/$HEIGHT so they track the actual size). Calibrated from
# captures (1360x820 window):
#   rail x=26 | logo 26 hub 70 list 114 chart 158 folder 202 more 246
#   flare H-202 storefront H-158 help H-114 gear H-70 computer H-26
#   mic (W-115,H-65) | composer (W*0.55,H-65) | pair (W-98,36)
#   header layout toggle (W-545,36) | model pill (645,36)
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
VDISPLAY="${VD_DISPLAY:-99}"
export DISPLAY=":$VDISPLAY"
OUT=target/e2e/verify-vd
mkdir -p "$OUT"
SCEN="${1:-main}"
XVFB_BIN="$(command -v Xvfb || echo /tmp/opencode/xvfb-deb/root/usr/bin/Xvfb)"

ensure_vdisplay() {
  if ! timeout 3 xdotool getdisplaygeometry >/dev/null 2>&1; then
    "$XVFB_BIN" :"$VDISPLAY" -screen 0 1728x1080x24 -ac >"$OUT/xvfb-$VDISPLAY.log" 2>&1 &
    echo $! > "$OUT/xvfb-$VDISPLAY.pid"
    for _ in $(seq 1 20); do timeout 3 xdotool getdisplaygeometry >/dev/null 2>&1 && break; sleep 0.5; done
  fi
  timeout 3 xdotool getdisplaygeometry >/dev/null 2>&1 || { echo "VIRTUAL DISPLAY :$VDISPLAY FAILED (see $OUT/xvfb-$VDISPLAY.log)"; exit 1; }
  if ! timeout 3 wmctrl -m >/dev/null 2>&1; then
    (DISPLAY=":$VDISPLAY" xfwm4 >"$OUT/xfwm4-$VDISPLAY.log" 2>&1 &)
    sleep 2
  fi
  echo "virtual display :$VDISPLAY: $(timeout 3 xdotool getdisplaygeometry) wm: $(timeout 3 wmctrl -m 2>/dev/null | grep '^Name:' || echo none)"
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
    click_client "26" "HEIGHT-70" "rail settings gear"
    sleep 1; shot 01-settings-general
    click_client "500" "182" "Appearance nav"; shot 02-settings-appearance
    click_client "500" "252" "Voice nav"; shot 03-settings-voice
    click_client "500" "405" "Dynamic Island nav"; shot 04-settings-island
    click_client "500" "800" "Local server settings footer"; shot 05-settings-local ;;
  settings-local)
    launch
    click_client "26" "HEIGHT-70" "rail settings gear"
    click_client "500" "800" "Local server settings footer"
    sleep 1; shot 01-local-general
    click_client "500" "545" "Network nav (local)"; shot 02-local-network ;;
  dictation)
    launch; shot 01-idle
    click_client "WIDTH-95" "HEIGHT-65" "mic toggle"
    sleep 3; shot 02-listening
    sleep 3; shot 03-listening2
    click_client "WIDTH-95" "HEIGHT-65" "mic toggle stop"
    sleep 2; shot 04-stopped ;;
  pair)
    launch
    click_client "WIDTH-98" "36" "Pair device button"
    sleep 3; shot 01-pair-strip ;;
  sidebar)
    launch; shot 01-expanded
    click_client "WIDTH-545" "36" "header layout toggle"
    sleep 1; shot 02-collapsed
    click_client "WIDTH-545" "36" "header layout toggle back"
    sleep 1; shot 03-expanded2 ;;
  pages)
    launch
    click_client "26" "70" "rail workflows"; shot 01-workflows
    click_client "26" "114" "rail threads"; shot 02-threads
    click_client "26" "158" "rail usage"; shot 03-usage
    click_client "26" "202" "rail files"; shot 04-files
    click_client "26" "246" "rail more popover"; shot 05-more-popover
    click_client "26" "HEIGHT-114" "rail help popover"; shot 06-help-popover
    click_client "26" "26" "rail logo back to chat"
    click_client "645" "36" "header model selector"; shot 07-model-menu ;;
  new-agent)
    launch
    click_client "312" "32" "sidebar + button (new agent dialog)"
    sleep 1; shot 01-dialog
    # name field: dialog is 620x648 centred (calibrate from 01-dialog capture)
    click_client "680" "405" "name field"
    type_text "Verify Bot"
    key Return
    sleep 2; shot 02-created ;;
  hover)
    launch
    # hover an assistant bubble (centre of the second AGENT bubble, calibrated)
    ax=$(python3 -c "print(int($X + 600))"); ay=$(python3 -c "print(int($Y + 400 - 44))")
    xdotool mousemove --sync "$ax" "$ay"; sleep 1
    shot 01-hover-actions ;;
  theme)
    launch
    click_client "26" "HEIGHT-70" "rail settings gear"
    sleep 1
    # Light toggle in the theme card (calibrate from capture)
    click_client "1215" "185" "Light theme toggle"
    sleep 1; shot 01-light-immediate
    sleep 4; shot 02-light-late
    click_client "1090" "185" "Dark theme toggle"
    sleep 3; shot 03-dark ;;
  *) echo "unknown scenario: $SCEN"; exit 2 ;;
esac
kill_stale
if [ "${VD_STOP:-0}" = "1" ] && [ -f "$OUT/xvfb-$VDISPLAY.pid" ]; then kill "$(cat "$OUT/xvfb-$VDISPLAY.pid")" 2>/dev/null || true; fi
echo "done -> $OUT (vision-check the PNGs)"
