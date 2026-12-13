# Networking / reachability model

The daemon (`openbotd`, port 4319 on loopback) is reachable three ways.
Local use always works with no networking at all.

## 1. Cloudflare Tunnel — PRIMARY (public, secure)

The whole app runs at **https://bot.yellod.dpdns.org** through a Cloudflare
named tunnel (`openbot-alt`). Every user/server install gets its own
subdomain of it:

    https://<user-id>.bot.yellod.dpdns.org

e.g. this install (no user-id configured) is the apex host
`https://bot.yellod.dpdns.org`; another user's server sets
`user_id = "alice"` in Settings → Network and becomes
`https://alice.bot.yellod.dpdns.org` — same tunnel, wildcard ingress.

Security: TLS is terminated at Cloudflare (edge → tunnel is encrypted),
and the daemon still requires the Bearer pairing token on every API call.
A user URL is therefore safe to use from that user's own devices
(phone, laptop, other servers) and useless to anyone else without the token.

How it works in code (`crates/ob-core/src/tunnel.rs`, `config.rs`):

- `Config.tunnel_domain` defaults to `bot.yellod.dpdns.org`;
  `Config.user_id` empty = apex host, set = `https://<user_id>.<domain>`
  (`cloudflare_public_url()`).
- Settings → Network edits both fields (`POST /api/settings`
  `{user_id, tunnel_domain}`), persisted in `~/.config/openbot-alt/config.json`.
- `write_cloudflare_config()` generates cloudflared ingress: exact host
  first, then `*.<domain>` (all user subdomains share the tunnel), then apex.
- Pairing URLs prefer the Cloudflare URL unless `prefer_tailscale` is set.

One-time setup per tunnel owner (interactive Cloudflare login):

```bash
cloudflared tunnel login
cloudflared tunnel create openbot-alt        # prints tunnel id + credentials json
cloudflared tunnel route dns openbot-alt bot.yellod.dpdns.org
cloudflared tunnel route dns openbot-alt '*.bot.yellod.dpdns.org'
# credentials land in ~/.cloudflared/<tunnel-id>.json; copy/point the app's
# generated config at it, then Settings → Network → "Start named tunnel".
```

Fallback: **Quick tunnel** (Settings → Network → "Quick tunnel") runs
`cloudflared tunnel --url http://127.0.0.1:4319` and yields a random
`*.trycloudflare.com` URL — good for a one-off test, not for pairing links
you want to keep. The daemon parses the URL from cloudflared's stderr and
`GET /api/tunnels` reports `cloudflare_running` / `cloudflare_public_url`.

## 2. Tailscale — PRIVATE (per-user tailnet)

Tailscale is the private route: **each user logs into their own tailnet**
and connects this computer to it. Only devices signed into that same
tailnet can reach the app — nothing is public, no ports open on the internet.

Flow (Settings → Network → Tailscale card → "Connect Tailscale…"):

1. The app opens https://login.tailscale.com/ in your browser.
2. You log in / authenticate the machine (`tailscale up` completes in the
   browser; the daemon machine joins YOUR tailnet).
3. The app detects it automatically within ~1s (`tailscale status --json`):
   MagicDNS name + 100.x IP → `http://<machine>.<tailnet>.ts.net:4319`,
   shown in the card, the sidebar COMPUTERS switcher, and pairing QR payloads.

Rules of the road:

- Local use works with Tailscale completely off/uninstalled.
- Cross-device over Tailscale requires this daemon machine to be **up and
  connected on that user's tailnet** (tailscale daemon running, machine online).
- Phones/laptops must be signed into the same tailnet (Tailscale app logged in).
- The switcher row flips label to "Tailscale (your tailnet)" and the status
  chip turns green (`tailscale_connected`) once MagicDNS resolves.

Detection is read-only (`crates/ob-core/src/tunnel.rs::tailscale_status`);
the app never joins a tailnet itself — joining is always the user's own
account action in the browser.

## 3. Pairing (how a device earns its token)

1. Desktop: Settings → Network → Pair a device → **New code** (or the chat
   header "Pair device" button) → daemon mints a 6-digit code, 5-min expiry
   (`POST /api/pair/start`, unauthenticated, rate-trivial by design).
2. Phone/other device scans the QR (`openbot-alt://pair?url=…&code=…`) or
   types URL + code → `POST /api/pair` exchanges code for a Bearer token.
3. Daemon stores only the SHA-256 hash of each token; the raw token lives
   on the client. Every API/WS call checks the hash (`authed()`).

So both routes (public Cloudflare URL, private Tailscale URL) carry the
same token-authenticated API; they differ only in who can reach the socket.

## API surface

- `GET  /api/tunnels` → `{cloudflare_installed, cloudflare_public_url,
  cloudflare_running, cloudflare_domain, user_id, tailscale_installed,
  tailscale_connected, tailscale_magicdns, tailscale_ip, tailscale_url,
  cloudflared_path}`
- `POST /api/tunnels/cloudflare/start` `{mode: "quick"|"named", tunnel_id?}`
- `POST /api/tunnels/cloudflare/stop`
- `GET/POST /api/settings` includes `user_id`, `tunnel_domain`,
  `prefer_tailscale`, `cloudflare_public_url`.
