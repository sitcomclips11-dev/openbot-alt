#!/usr/bin/env bash
# Provision the named Cloudflare Tunnel for OpenBot Alt with the `cf` CLI
# (Cloudflare's current CLI; Wrangler's OAuth login is shared with it).
#
# What it does (idempotent):
#   1. Finds or creates the locally-managed tunnel named $TUNNEL_NAME.
#   2. Writes tunnel credentials (0600) to the app-owned location
#      ~/.config/openbot-alt/cloudflared/<tunnel-name>.json and to
#      ~/.cloudflared/<tunnel-id>.json (cloudflared convention).
#   3. Routes DNS: CNAME $DOMAIN and CNAME *.$DOMAIN -> <id>.cfargotunnel.com
#      (proxied), unless those records already exist.
#   4. Prints status. Start the tunnel from the app
#      (Settings -> Network -> "Start named tunnel") or set
#      "cloudflare_autostart": true in ~/.config/openbot-alt/config.json.
#
# Auth: uses your existing `cf`/`wrangler` OAuth login (`cf auth login` or
# `wrangler login` if needed). No API tokens are printed. The tunnel secret
# is generated locally and only ever written into the credential files.
#
# Env overrides: TUNNEL_NAME, ZONE (default yellod.dpdns.org),
# DOMAIN (default bot.yellod.dpdns.org).
set -euo pipefail

TUNNEL_NAME="${TUNNEL_NAME:-openbot-alt}"
ZONE="${ZONE:-yellod.dpdns.org}"
DOMAIN="${DOMAIN:-bot.yellod.dpdns.org}"

command -v cf >/dev/null || { echo "ERROR: 'cf' CLI not found (npm install -g cf@latest)" >&2; exit 1; }
command -v python3 >/dev/null || { echo "ERROR: python3 required" >&2; exit 1; }

APP_CREDS_DIR="$HOME/.config/openbot-alt/cloudflared"
mkdir -p "$APP_CREDS_DIR" "$HOME/.cloudflared"
chmod 700 "$APP_CREDS_DIR" "$HOME/.cloudflared"

# --- 1. Find or create the tunnel -------------------------------------------
TUNNEL_ID="$(cf tunnels list 2>/dev/null | python3 -c '
import json, sys
raw = sys.stdin.read()
start = raw.find("[")
try:
    tunnels = json.loads(raw[start:])
except Exception:
    sys.exit(0)
for t in tunnels:
    if t.get("name") == "'"$TUNNEL_NAME"'":
        print(t.get("id", ""))
        break
')"

if [ -z "$TUNNEL_ID" ]; then
  echo "Creating tunnel '$TUNNEL_NAME' via cf..."
  SECRET="$(python3 -c 'import base64, secrets; print(base64.b64encode(secrets.token_bytes(32)).decode())')"
  RESP="$(cf tunnels create --name "$TUNNEL_NAME" --config-source local \
      --tunnel-secret "$SECRET" --quiet)"
  TUNNEL_ID="$(printf '%s' "$RESP" | python3 -c '
import json, re, sys
raw = sys.stdin.read()
start = raw.find("{")
try:
    d = json.loads(raw[start:])
    print(d.get("id") or d.get("tunnel_id") or "")
except Exception:
    m = re.search(r"[0-9a-f]{8}-[0-9a-f-]{27,}", raw)
    print(m.group(0) if m else "")
')"
  [ -n "$TUNNEL_ID" ] || { echo "ERROR: tunnel creation failed" >&2; exit 1; }

  ACCOUNT_ID="$(printf '%s' "$RESP" | python3 -c '
import json, sys
raw = sys.stdin.read()
try:
    d = json.loads(raw[raw.find("{"):])
    print(d.get("account_tag") or d.get("account_id") or "")
except Exception:
    print("")
')"
  [ -n "$ACCOUNT_ID" ] || ACCOUNT_ID="$(cf tunnels get "$TUNNEL_ID" 2>/dev/null | python3 -c '
import json, sys
raw = sys.stdin.read()
try:
    d = json.loads(raw[raw.find("{"):])
    print(d.get("account_tag") or "")
except Exception:
    print("")
')"
  python3 - "$ACCOUNT_ID" "$SECRET" "$TUNNEL_ID" "$APP_CREDS_DIR" "$HOME/.cloudflared" <<'PY'
import json, os, sys
acct, secret, tid, app_dir, home_dir = sys.argv[1:6]
creds = {"AccountTag": acct, "TunnelSecret": secret, "TunnelID": tid, "Endpoint": ""}
for p in [os.path.join(app_dir, "openbot-alt.json"), os.path.join(home_dir, f"{tid}.json")]:
    with open(p, "w") as f:
        json.dump(creds, f, indent=2)
        f.write("\n")
    os.chmod(p, 0o600)
PY
  unset SECRET
  echo "Tunnel created: $TUNNEL_ID (credentials written 0600)"
else
  echo "Tunnel '$TUNNEL_NAME' exists: $TUNNEL_ID"
  if [ ! -f "$APP_CREDS_DIR/openbot-alt.json" ] && [ ! -f "$HOME/.cloudflared/$TUNNEL_ID.json" ]; then
    echo "WARNING: no local credentials found for this tunnel. The tunnel secret" >&2
    echo "cannot be recovered from Cloudflare; the connector credentials from the" >&2
    echo "original 'cloudflared tunnel create' are required to run it." >&2
  fi
fi

# --- 2. DNS records ----------------------------------------------------------
ensure_dns() {
  local name="$1"
  local count
  count="$(cf dns records list -z "$ZONE" --name "$name" --per-page 100 2>/dev/null \
    | python3 -c '
import json, sys
raw = sys.stdin.read()
try:
    print(len(json.loads(raw[raw.find("["):]) or []))
except Exception:
    print("?")
' 2>/dev/null || echo '?')"
  if [ "$count" = "0" ]; then
    echo "Creating DNS CNAME $name -> $TUNNEL_ID.cfargotunnel.com (proxied)"
    cf dns records create -z "$ZONE" --quiet --body \
      "{\"type\":\"CNAME\",\"name\":\"$name\",\"content\":\"$TUNNEL_ID.cfargotunnel.com\",\"proxied\":true,\"ttl\":1,\"comment\":\"OpenBot Alt tunnel\"}" >/dev/null
  else
    echo "DNS $name already present (count=$count)"
  fi
}
ensure_dns "$DOMAIN"
ensure_dns "*.$DOMAIN"

# --- 3. Status ---------------------------------------------------------------
echo
echo "Tunnel:    $TUNNEL_NAME ($TUNNEL_ID)"
cf tunnels get "$TUNNEL_ID" 2>/dev/null | python3 -c '
import json, sys
raw = sys.stdin.read()
try:
    d = json.loads(raw[raw.find("{"):])
    print("Status:   ", d.get("status"))
    print("Config:   ", d.get("config_src"), "(locally managed)")
    print("Conns:    ", len(d.get("connections") or []), "active connector(s)")
except Exception:
    print("Status:    (see: cf tunnels get)")
' || true
echo
echo "Next: start it from the app (Settings -> Network -> Start named tunnel),"
echo "or set \"cloudflare_autostart\": true in ~/.config/openbot-alt/config.json"
echo "and restart openbotd. Control/inspect anytime with:"
echo "  cf tunnels list | cf tunnels get <id> | cf tunnels connections list"
echo "Note: *.${DOMAIN} TLS needs an Advanced Certificate (ACM) on paid plans;"
echo "the apex host is covered by Universal SSL (*.${ZONE})."
