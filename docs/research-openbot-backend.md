# OpenBot backend research — nightly-labs/openbot

Scope: local clone `/tmp/opencode/refs/openbot`, HEAD `610b029`
(2026-12-12), `package.json` version `0.88.0`. Electron + SolidJS (not React
in the desktop renderer; React Native only in `apps/mobile`), TypeScript,
Bun workspaces (`bun@1.4.2` catalog, Node `>=24`). Main entry is
`./out/main/start.js` (`src/main/start.ts` → `src/main/index.ts`).

All paths below are relative to the clone root unless absolute. Short code
quotes only; descriptive text is paraphrased from source and from
`docs/architecture/*.md`, which the repo treats as design history.

---

## 0. Top-level shape

```text
renderer (SolidJS, sandboxed) ──preload (typed, no business logic)──► main ──► backend
        ▲                                                            │        │
        └────────────── local loopback HTTP/WebSocket ───────────────┘        │
        ▲                                                                     ▼
        └── joined-server clients (desktop/web/mobile) ── WebRTC ──► host main/backend
packages/contracts = frozen IPC + Team API codecs (no Electron/Node/Solid/Cloudflare deps)
apps/auth-api       = Cloudflare Worker account service (D1/R2/Stripe), api.openbot.run
remote/api          = Bun "Signal" service (SDP/ICE/tickets/TURN creds), signal*.openbot.run
packages/team-client= shared WebRTC client framing/coordinator used by desktop, web, mobile
packages/ui         = shared SolidJS UI (@openbot/ui); packages/brand = tokens, bloub avatars
```

Enforced by Biome `noRestrictedImports` overrides (`docs/architecture/structure.md`):
renderer/UI cannot import `src/main|src/backend|src/preload`; main/backend/preload
cannot import renderer; contracts cannot import Electron/provider/Cloudflare code;
auth-api server cannot import desktop implementation files. Provider adapters may
not write UI state — events go to `AgentService`, which writes SQLite projections
before main pushes changes to the renderer.

---

## 1. Backend / main-process architecture

### 1.1 `src/main` — Electron lifecycle, trusted IPC, host server, OS adapters

Composition root is `src/main/application-services.ts` (~4k lines; wires every
service, teardown ordinals `TEARDOWN_ORDER`) called from `src/main/index.ts`
(app lifecycle, single-instance lock, window creation, IPC registration,
update checks, tray/dock/island controllers). `src/main/start.ts` is a thin
boot wrapper that catches damaged-install errors; on Linux server installs it
exits without a dialog.

Key files:

| File | Role |
|---|---|
| `src/main/index.ts` | Electron app boot, `app.whenReady`, windows, single instance, dev remote-debugging on loopback |
| `src/main/application-services.ts` | Wires backend `AgentService`, `ProviderRuntimeManager`, host/remote managers, tray, Dynamic Island, Agent Dock, browser host |
| `src/main/main-window.ts` | Main/chat/helper windows; `minWidth` 960 (main) / 380 (chat); close-to-hide logic |
| `src/main/trusted-ipc.ts`, `trusted-renderer.ts`, `renderer-permissions.ts`, `content-security-policy.ts` | Sender validation, CSP, sandbox/context-isolation policy (protected by tests) |
| `src/main/ipc/*.ts` (~70 groups) | Typed IPC handlers; `scopedRequest` + `route-to-server.ts` re-route the same call to a joined server over Team API instead of local service |
| `src/main/team-api-server.ts` | Host HTTP/WebSocket server (see §1.3) |
| `src/main/team-api/route-*.ts` (~130 files) | One file per Team API route family (agents, channels, providers, workflows, vault, browser, routines, storage, …) plus `sync-hub.ts`, `sync-collections.ts`, `dependencies.ts`, `request-context.ts` |
| `src/main/team-webrtc-host-gateway.ts`, `team-webrtc-host-peer.ts`, `team-webrtc-bridge.ts`, `team-webrtc-client-transport.ts`, `team-webrtc-file-transfer.ts` | Host side of WebRTC: one `TeamWebRtcHostPeer` per client device/session, hidden-page `RTCPeerConnection`, `MessagePort` to main |
| `src/main/host-service.ts` | Host lifecycle: configure identity, register with account service, publish/unpublish, Signal-home following, member sync |
| `src/main/host-manager.ts`, `host-events-*.ts`, `host-live-connection.ts`, `host-signal-home.ts` | Presence, host events socket, Signal home choice (`openbot-signal-home-v1.json`) and latency probing |
| `src/main/remote-server-*.ts`, `remote-viewer-proxy.ts`, `remote-screen-gateway.ts`, `remote-desktop-*.ts` | Client side of joined servers: directory, sync, subscriptions, remote-desktop (Sunshine/Moonlight) |
| `src/main/central-auth-manager.ts` (~2.7k lines) | Account sign-in (email code, company SSO), session storage, remote-host registration, tickets, mobile-connect, push/watch tickets |
| `src/main/account-service-access.ts` | Decides account API origin: packaged `https://api.openbot.run`, dev `http://127.0.0.1:3100`, or `OPENBOT_AUTH_API_URL` override |
| `src/main/server-mode.ts` | Headless/self-hosted control socket (see §1.7) |
| `src/main/server-safe-mode.ts` + `team-api/server-safe-mode-api.ts` | Minimal Team API when the DB/start loop failed: no `openbot.db` opens, protocol-10-only `/v1/compatibility` + `GET /v1/server/safe-mode` |
| `src/main/local-server-child.ts`, `local-servers/local-servers.ts`, `default-server.ts`, `local-server-registry.ts` | Extra loopback-only OpenBot child processes treated as joined servers (`LOCAL_SERVER_ID`, ≤ `LOCAL_SERVER_LIMIT`); each has its own agent root/runtime root, fd-3 (Win) / stdin control pipe, `OPENBOT_LOCAL_SERVER_*` env |
| `src/main/automation-server.ts` | Dev/e2e automation HTTP server on loopback |
| `src/main/voice-speech-host*.ts`, `voice-transcription-host*.ts`, `gemini-live-host.ts` | Killable child host processes for local speech models / Gemini Live relay |
| `src/main/background-tray.ts`, `dynamic-island-window.ts`, `agent-dock-window.ts`, `browser-dock-overlay.ts`, `computer-use-highlight-window.ts` | Desktop-shell overlay windows (see §5) |
| `src/main/provider-runtime-manager.ts`, `provider-runtime-descriptors.ts`, `provider-runtime-releases.ts`, `provider-detection.ts`, `hermes-installer.ts`, `acp-registry*.ts` | Managed CLI downloads/updates and detection (see §2) |
| `src/main/update-service.ts`, `host-update-*.ts`, `requested-update.ts`, `required-update.ts` | App self-update and joined-server staged updates |

### 1.2 `src/backend` — agent runtime, provider adapters, event storage, queues, browser host

No Electron imports (except type shims `electron-native-popup.d.ts`). Main
instantiates `AgentService` (`src/backend/agent-service.ts`) and friends from
`application-services.ts`; several subsystems run as separate killable child
processes so a blocked native call cannot stall main:

- `src/backend/agent-data/agent-database-host.ts` (+ `agent-database-supervisor.ts`,
  `agent-database-host-process.ts` in main): separate process hosting the agents'
  shared `agent-data.db` (see §4.5). It may import `effect` + `node:*` only.
- `src/backend/database/*`: SQLite core (`openbot-database.ts`,
  `database-core.ts`), projections, search worker (`conversation-search-worker.ts`),
  wal checkpointer, usage-report worker — long queries run off the main thread.
- `src/backend/agent/*` (~110 files): `AgentService` collaborators —
  `drain-scheduler.ts` (queues), `thread-lifecycle.ts`, `turn-lifecycle.ts`,
  `model-catalog.ts`, `provider-runtime.ts`, `context-compaction.ts`,
  `queue-controls.ts`, `tool-catalog.ts`, `memory-review.ts`, `skill-learning.ts`, …
- Provider clients: `app-server-client.ts` (Codex), `claude-client.ts` (Claude
  Agent SDK), `acp-client.ts` + `acp-configuration.ts` + `acp-flavor*.ts` +
  `acp-connection.ts` (all ACP harnesses), `pi-client.ts`/`pi-rpc.ts` (Pi and
  Pi-based key-only providers), `muse-client.ts`/`muse-protocol.ts` (Muse MSP),
  `grok-client.ts` (subclass of ACP client), `custom-acp-agents-client.ts`,
  plus `provider-drivers.ts` — the driver table that binds each provider id to
  resolve/create/sign-in/catalog behaviour (§3).
- `src/backend/messaging/{whatsapp,telegram,slack,discord}/` +
  `messaging-service.ts`: external-chat drivers that feed agents through the
  same mailbox/queue machinery. WhatsApp uses the clean-room Signal-protocol
  implementation in `packages/whatsapp` (this is the *only* Signal Protocol in
  the repo, for WhatsApp E2E — see §1.6).
- `src/backend/browser-*.ts`, `browser-profiles/`: embedded Chromium host,
  CDP control, profiles, screencast pacing, takeover.
- `src/backend/workflows/`, `routine-*.ts`, `channel-*.ts`, `mailbox-store.ts`,
  `agent-store.ts`, `openbot-tools.ts`: orchestration state (§4).

### 1.3 Host server — ports and transports

The host is **not** a public listening server by default:

- `TeamApiServer.start()` (`src/main/team-api-server.ts:1031`) calls
  `listenLoopback(server, …)` (`src/main/listen-loopback.ts`): binds
  `127.0.0.1` port **0 (ephemeral)**, or a preferred port if given for dev.
  The local desktop reaches its own host at that `http://127.0.0.1:<port>`
  URL; nothing is exposed on LAN/WAN from this socket.
- Remote access is **WebRTC DataChannels only**: hidden Chromium page
  (`src/renderer/team-webrtc.html`) owns each `RTCPeerConnection`; Electron
  main talks to it via `MessagePort` with binary ArrayBuffers
  (`src/main/team-webrtc-bridge.ts`). Channels: `rpc`, `events`, `files`,
  plus `desktop` for Remote Desktop signalling. Signal carries SDP/ICE only.
  Mobile uses the same framing either via `react-native-webrtc` in the RN
  runtime (`apps/mobile/.../native-team-transport.ts`) or a hidden WebView
  peer as fallback (`docs/architecture/team-api.md`).
- Supporting loopback servers with fixed ports:
  - MCP OAuth redirect: `28417` (`src/main/mcp-oauth-redirect-server.ts`,
    `MCP_OAUTH_REDIRECT_PORT`).
  - Sunshine remote-desktop family around base `47989` with offsets
    `[-5,0,1,9,10,11,21]` (`src/main/sunshine-moonlight-runtime.ts`).
  - Routine ICS feed, GitHub MCP proxy, Slack dev callback, sign-in relay
    callbacks: loopback ephemeral (`listenLoopback`) unless a configured port.
  - Server-setup page (self-hosted): `OPENBOT_SETUP_PAGE_PORT` (1024–65535)
    if set (`src/main/server-mode.ts`, `server-setup-page.ts`).
- Dev stack (`scripts/dev-services.ts`): account API `3100`
  (`DEFAULT_API_PORT`), Signal `3101`, Signal health `3102`, renderer Vite
  typically `5173` (`OPENBOT_DEV_RENDERER_PORT`), remote-debugging ports from
  `DEFAULT_REMOTE_DEBUGGING_PORTS`. Packaged defaults: account API
  `https://api.openbot.run`, Signal `wss://signal.openbot.run/v1/signal`
  (overridable, §1.8).

### 1.4 Team API versions and compatibility

Frozen codecs live in `packages/contracts/src/team-protocol/` — one directory
per version (`v1.ts` … `v10.ts`, `*-base-adapter.ts`, `http-codecs.ts`,
`current.ts` capability registry). Rules (`AGENTS.md`, `docs/architecture/team-api.md`):

- Support window: hosts/clients support releases of the **last 60 days**;
  a peer outside the window gets “update required”. Minimum app version only
  moves by explicit PR (CI refuses a minimum < 60 days old).
- Current ranges: desktop/web client **protocol 3–10**
  (`TEAM_WEB_CLIENT_PROTOCOL` in `current.ts`); mobile workspace client 3–9
  (keeps 9 for old hosts, speaks 10 for `server-safe-mode-v1`); mobile share
  extension 9. Host advertises min 3 / max 10.
- Negotiation: HTTP clients send `OpenBot-Protocol-Version` +
  `OpenBot-App-Version`; WS uses subprotocol `openbot-team-v<N>`;
  `GET /v1/compatibility` answers above the protocol gate with host app
  version, min/max protocol, and capability list. On WebRTC the compatibility
  read can ride the `auth-complete` frame (`compatibilityRequest` →
  `auth-confirmed.compatibility`) after proof verification.
- v8: provider ids / auth kinds become open strings (new provider ≠ new
  protocol; old clients show unknown-provider agents disabled).
  v9: capability lists up to 256 names (v7/v8 cap 128 + full).
  v10: split lists — frozen v9 `baseline` minus `absent`, plus `capabilities`;
  headers `OpenBot-Capabilities` / `OpenBot-Absent-Capabilities` on HTTP,
  `capabilities`/`absent` keys on WebRTC `http.request`.
- Optional capabilities (200+ names in `TEAM_CAPABILITY_REGISTRY`,
  `current.ts`) gate additive features; missing capability disables only that
  feature. Notable transports: `sync-v1` (keyed collection sync on the
  `events` channel), `capability-session-v1` (send capability list once per
  connection), `frame-deflate-v1` (raw-deflate frames ≥1024 B on rpc/events).
- Protocol 1 is frozen for fixtures only; its public HTTP/WS/Tunnel transport
  is retired — old endpoints return `host_update_required` /
  `client_update_required` (426).

A `Network route preference` (`openbot-remote-network-route-v1.json`) can force
`private`: host offers no ICE servers and strips non-private host candidates
(RFC1918 / CGNAT / `fc00::/7` / `.local`), closing peers on change.

### 1.5 Auth, membership, pairing

Three distinct credential layers:

1. **OpenBot account** (Cloudflare Worker `apps/auth-api`): email one-time
   code (`/v1/auth/email/start|verify`), company SSO, sessions. Desktop
   stores its session encrypted in `openbot-central-auth-v1.bin` in userData
   (`src/main/account-service-access.ts`, cipher in `secret-storage-cipher.ts`).
   D1 is source of truth for accounts, `remote_hosts`, `remote_memberships`
   (owner/admin/member), `remote_invites`, `remote_sessions`; Stripe for billing.
2. **Host identity**: `TeamStore` (`src/main/team-store.ts`, file
   `openbot-team-server-v2.json`) generates an **Ed25519** keypair
   (`generateKeyPairSync("ed25519", …)`), registers
   `{hostId, name, devicePublicKey, machineTokenHash}` via
   `POST /v2/remote/hosts/register` (machine token = long-lived per-host
   secret whose SHA-256 hash is in D1 `remote_hosts.machine_token_hash`).
   Key rotation/handover exists (`beginKeyRotation`, pending rotation signed
   by old key). Legacy local members (username/password, roles
   owner/admin/member) remain for pre-account HTTP hosts; account-synced
   hosts mirror D1 membership into the local store (`syncRemoteDirectory`).
3. **Per-connection proof** (WebRTC): short-lived **ES256 tickets** issued by
   the account service bind `{hostId, sessionId, userId, membershipId, role,
   clientPublicKey, sessionExpiresAt}`. Handshake in
   `src/main/team-webrtc-host-peer.ts`:
   client sends `auth-init {ticket, clientPublicKey, clientNonce, signature}`;
   host verifies ticket claims match the Signal binding, verifies the client
   Ed25519 signature over a transcript containing both DTLS fingerprints,
   replies `auth-ready {hostNonce, signature}` signed with the host key;
   client sends `auth-complete`; only then are rpc/events frames accepted.
   Logical sessions are bound to the originating account credential; expiry
   is effectively unbounded (far-future sentinel) by design, revocation is
   pushed via D1 outbox → Signal (`sessions-ended`, 24 h retention).

Pairing / mobile:

- **Mobile Connect**: desktop shows/binds `{hostId, sha256(publicKey) fp}`
  (`MobileConnectHostBinding`, `src/main/mobile-connect-host.ts`); one-time
  QR/link expires in 2 min, permanent link reuses the redemption route and
  revokes on host-key change, desktop revocation, or creator-session end.
  D1 stores only the link hash. Phone pins the host key and opens *every*
  host in the account directory (account-wide session), not just the paired one.
- **Server invitations**: `https://openbot.run/join?token=…` (`/join`,
  associated domains `run.openbot.mobile`), email-bound or link invites,
  reviewed on phone before joining. Separate from Mobile Connect.
- **Phone email sign-in**: `/v1/auth/email/start` +
  `/v1/mobile-auth/email/verify` (unbound session; pins each host on first use).
- **Team changes propagate**: membership/profile writes enqueue D1-outbox
  invalidations forwarded by Signal to all of the account's sockets; clients
  also re-check the directory every 15 min while active.

Agent-level access is separate from server role: per-agent levels
(view/chat/manage, `packages/contracts/src/ipc-team-host.ts`
`canAdministerServer` for owner/admin checks) gate Team API routes
(`src/main/team-api/request-context.ts`, `route-team.ts`).

### 1.6 “Signal”, E2E, and what is actually encrypted

- **Signal here is a signalling server, not the Signal Protocol.**
  `remote/api` (Bun, `remote/api/src/{signal-service,protocol,tokens,handoff}.ts`)
  relays SDP/ICE between host and client sockets, validates tickets/resume
  tokens against the account service (batch validate:
  `POST /v2/remote/resume/validate-batch`, ≤128 concurrent, 25 ms coalescing),
  issues TURN credentials for coturn, and relays Slack/Discord/Telegram/
  webhook ingress. Homes: `signal1.openbot.run` (home a), `signal2…` (home b),
  entry `signal.openbot.run` with DNS failover; each home advertises itself in
  the account directory; hosts/clients prefer a pinned home
  (`src/main/host-signal-home.ts`, latency = `GET /health/ready`).
- **Team traffic confidentiality** comes from WebRTC DTLS-SRTP + the signed
  auth transcript above (both peers prove possession of the keys the ticket/
  directory binds, and fingerprints are in the transcript). Signal and TURN
  see only signalling/metadata; they cannot read rpc/events/files payloads.
  The host is an endpoint, so this is device-to-host E2E, not zero-knowledge
  vs the host.
- **True app-layer E2E exists only for sealed side channels**:
  - Watch relay (`docs/architecture/watch-relay.md`,
    `packages/contracts/src/signal-protocol/watch-relay.ts`): watch→host
    requests sealed with AES-256-GCM under a per-request response key wrapped
    to the host's ECDH P-256 watch key (`src/main/ingress-queue-key.ts`,
    key stored encrypted like the ingress queue key); P-256 ECDSA proofs bind
    the watch signing key. Signal forwards ciphertext only.
  - Push/Live Activity seals (`packages/team-client/src/live-activity-seal.ts`,
    `push-notification-seal.ts`): HMAC-derived keys from a phone secret shared
    with that host; Worker/APNs/FCM carry sealed bytes only.
  - Ingress queue (webhooks/messaging grants): host grants sealed to the
    host's P-256 key (`packages/contracts/src/signal-protocol/ingress-queue.ts`).
- The Signal *Protocol* (X3DH/Double Ratchet/XEdDSA) appears only in
  `packages/whatsapp/` — a clean-room reimplementation for WhatsApp itself.

### 1.7 Tunnels, Cloudflare, and the “user-id subdomain” question

**There is no per-user subdomain tunnel to the host in current code.**

- The old Team Tunnel is retired: `apps/auth-api/src/routes/v1/team-tunnels/provision.ts`
  answers POST/DELETE with `426 host_update_required`. Protocol 1's HTTP/WS/
  Cloudflare-Tunnel transport returns `host_update_required`
  (`docs/architecture/team-api.md:402-403`).
- Archaeology (still in tree): `apps/auth-api/migrations/0005_team_tunnels.sql`
  created `team_tunnels(user_id UNIQUE, tunnel_id, tunnel_name UNIQUE,
  api_hostname UNIQUE, vnc_hostname UNIQUE, machine_token_hash)`;
  `0012_remote_control_plane.sql` migrated rows into `remote_hosts`
  (`server_id→host_id`, `tunnel_name→name`) and `remote_memberships`
  (`server_id:owner`). So the historical “one tunnel per user” became
  “many hosts per account” over WebRTC.
- Current reachability: host keeps an **outbound** Signal socket
  (`wss://signal<home>.openbot.run/v1/signal`); clients meet it there and
  upgrade to a direct (or TURN-relayed) WebRTC path. No inbound port, no
  `cloudflared` in the packaged host (verify scripts assert its absence:
  `scripts/verify-macos-package.ts`, `verify-windows-package.ts`;
  `cloudflared` remains in `native-runtime.lock.json` only for legacy/dev).
- `cloudflared` is used today for:
  - dev tunnels: `scripts/dev-tunnels.ts` spawns
    `cloudflared tunnel --no-autoupdate --url http://127.0.0.1:<port>` and
    scrapes `https://<rand>.trycloudflare.com` (mobile/slack dev, 45 s timeout);
  - Cloudflare Access sign-in for `api.openbot.run/v2/admin/*`
    (`scripts/cloudflare-access-headers.ts`, 24 h token, MFA);
  - Vite `allowedHosts` for tunnel hosts in auth-api dev.
- `*.openbot.site` is **published agent sites**, not hosts:
  `apps/auth-api/src/server/hosted-site-service.ts` mints
  `` `${descriptive}-${random}.openbot.site` ``, served from R2 by the
  `apps/site-router` Worker. `openbot.run/app` is the web client; it joins
  hosts over the same WebRTC/Signal path.
- Production Signal/TURN run on plain VPSs (nginx + ACME + coturn,
  `remote/compose.yaml`, `remote/nginx/`, `docs/remote-session-deployment.md`):
  public health `REMOTE_SIGNAL_PUBLIC_PORT=8081` in prod env (8443→443 in the
  example env), health server `:8080` inside the container, TURN `3478` /
  TLS `5349`. DNS-only records; Cloudflare is used for the account Worker,
  DNS/TLS automation (`CLOUDFLARE_DNS_API_TOKEN`), and the entry-name failover.

### 1.8 Self-hosted server — two different things

**(a) Self-hosted host** (`docs/self-hosted-server.md`): the packaged Linux
build (`OPENBOT_SERVER=1`, systemd `openbot.service`, AppArmor, Xvfb agent
display 1280×800 default, `OPENBOT_DISPLAY_SIZE=WxH` 640×480…2576×2576) on
your own VPS/home server. Install via `scripts/install-server.sh` (verifies
SHA-512 of the AppImage from `latest-linux.yml`, unpacks, runs
`resources/hosting/openbot-server-setup`). Managed only through a Unix socket
`$XDG_RUNTIME_DIR/control.sock` (HTTP-over-unix, `key=value` answers, ≤4 KiB
bodies; routes `GET /v1/status`, `POST /v1/login/{start,verify,claim}`,
`/v1/name`, `/v1/mobile-connect`, `/v1/logout` — `src/main/server-mode.ts`).
It still signs in to `api.openbot.run`/`signal.openbot.run` unless overridden;
it publishes no port. `openbot` CLI (`status|login|mobile-connect|logout|name|logs|update|version`)
is a curl script against that socket, with a `/proc` + `ss -xlHe` owner check
when run as root. Optional web setup page on `OPENBOT_SETUP_PAGE_PORT`.
Sign-in can be by email code or one-time **server claim**
(`POST /v2/server-claims`, 15 min, hash-only, stdin-fed to avoid `ps`/sudo-log
leaks; admin-created claims need Cloudflare Access + `SERVER_CLAIMS_ADMIN_TOKEN`).
Docker image via `docker/` (`docs/docker.md`). Restart-from-app works via
systemd/`--restart unless-stopped`; update timer stages releases hourly and
applies at next boot or when idle if auto-update is on.

Memory guard on servers: cgroup-aware ceiling (`MemoryMax=90%` default),
turn concurrency 2 (≤5 GiB) / 8 (≤10 GiB) / 16 (above), owner-configurable
1–128 or unlimited; agent limit default 100 (1–500). Agent processes run
nice 10, OOM score 500, own child cgroup on cgroup v2.

**(b) Self-hosted account + Signal** (`docs/self-hosting.md`): run your own
`apps/auth-api` Worker (own D1/R2, SMTP on 465 for codes, own ES256 ticket
keypair `REMOTE_TICKET_PRIVATE_JWK`/`REMOTE_TICKET_PUBLIC_JWKS`) **and** your
own `remote/api`+coturn (`docker compose -f remote/compose.yaml`). Point every
app at them with `OPENBOT_AUTH_API_URL=https://api.example.com` +
`OPENBOT_REMOTE_SIGNAL_URL=wss://signal.example.com/v1/signal` (must equal the
Worker's `REMOTE_SIGNAL_URL`; enforced in `src/main/content-security-policy.ts`).
Consequences: separate accounts, invitations become manual `openbot://join`
links (no email), `openbot.run/app` web client and hosted servers/GitHub/
Slack/Telegram/Live-Activity relays are off, phone email sign-in always uses
the production service (only Mobile Connect QR pairing works). A production
ticket intentionally does **not** work for a foreign Signal (key separation).

**(c) Hosted servers** (OpenBot-operated VPS pool, `docs/hosted-servers.md`,
`src/main/hosted-server-*.ts`, `apps/auth-api/src/server/hosted-server-service.ts`):
same host binary with `OPENBOT_HOSTED_SERVER=1`, claimed into the customer
account, boat desktop instead of Xvfb, watchdog (10 min heartbeat →
systemd restart), start-loop → safe mode (§1.1).

---

## 2. Recognising, downloading, and updating agent harnesses

### 2.1 Provider census

Canonical list: `AGENT_PROVIDERS` in `packages/contracts/src/agent-providers.ts`
(18 ids). Descriptors there give display name, CLI name, default model,
auth kind, skill folders, workspace-enforcement mode, steer mode, picker order.

| id | Display / CLI | Binary (command name) | Managed runtime? | Notes |
|---|---|---|---|---|
| `codex` | ChatGPT / Codex CLI | `codex` | yes | `codex app-server --listen stdio://` JSON-RPC (§3) |
| `claude` | Claude / Claude Code | `claude` | yes | Claude Agent SDK (`@anthropic-ai/claude-agent-sdk-*`), native binary |
| `grok` | Grok / Grok CLI | `grok` | yes | ACP over stdio (`grok … agent stdio`) |
| `opencode` | OpenCode | `opencode` | yes | ACP (`opencode acp`); free models need no account |
| `antigravity` | Gemini / Antigravity CLI | `antigravity` (legacy `agy_acp_server.par`) | yes | **No PATH discovery** — override or managed only |
| `cursor` | Cursor | `cursor-agent` (`cursor-agent.cmd` on Windows managed) | yes | `cursor-agent acp` |
| `cline` | Cline | `cline` | yes | `cline --acp` |
| `kimi` | Kimi / Kimi Code CLI | `kimi` | yes | `kimi acp` (also supports legacy Python CLI detection) |
| `devin` | Devin | `devin` | yes | `devin acp` |
| `copilot` | GitHub Copilot | `copilot` | yes | `copilot --acp --no-auto-update` |
| `mistral` | Mistral / Mistral Vibe | `vibe-acp` | yes | Bare argv (ACP server itself); `VIBE_EXPERIMENTAL_ENABLE_MODEL_CATALOG=true` |
| `pi` | Pi | `pi` | yes (also the harness for key-only providers) | RPC mode (`--mode rpc`-style JSONL, §3) |
| `muse` | Muse (Meta) | `muse` | yes | Own MSP protocol (`muse serve …`, §3) |
| `inception` | Inception | — (Pi) | no (key-only) | `cliProvider:"pi"`, `KEY_ONLY_PROVIDERS`; Mercury via API key |
| `deepseek` | DeepSeek | — (Pi) | no (key-only) | Pi + key |
| `openrouter` | OpenRouter | — (Pi) | no (key-only) | Pi + key; `:batch` models filtered out |
| `hermes` | Hermes / Hermes Agent | `hermes` | **installer only** | Official Nous installer run as service user (§2.5); `hermes acp` |
| `acp` | Custom agent | user command | no | Arbitrary ACP stdio command per saved agent (§2.6) |

Plus managed *tool* runtime `bun` (`MANAGED_TOOL_RUNTIMES`), and a third
customisation axis: **custom providers** (OpenAI-compatible endpoints) run on
the `opencode` or `pi` harness (`CUSTOM_PROVIDER_HARNESSES = ["opencode","pi"]`,
`packages/contracts/src/ipc-custom-providers.ts`).

`LOCAL_ONLY_PROVIDERS` (antigravity, cursor, cline, kimi, devin, copilot,
mistral, pi, muse, inception, deepseek, openrouter, hermes, acp) are hidden
from Team API peers below protocol 8; codex/claude/grok/opencode are the
portable four.

### 2.2 Recognition: env override → managed → system, with version arbitration

All resolution lives in `src/backend/cli.ts`. `configuredCliPath(provider)`
reads ``process.env[`OPENBOT_${provider.toUpperCase()}_PATH`]`` — so
`OPENBOT_CODEX_PATH`, `OPENBOT_CLAUDE_PATH`, `OPENBOT_GROK_PATH`,
`OPENBOT_OPENCODE_PATH`, `OPENBOT_ANTIGRAVITY_PATH`, `OPENBOT_CURSOR_PATH`,
`OPENBOT_CLINE_PATH`, `OPENBOT_PI_PATH`, `OPENBOT_MUSE_PATH`,
`OPENBOT_KIMI_PATH`, `OPENBOT_DEVIN_PATH`, `OPENBOT_COPILOT_PATH`,
`OPENBOT_MISTRAL_PATH`, `OPENBOT_HERMES_PATH`, `OPENBOT_ACP_PATH` (and
`OPENBOT_INCEPTION_PATH` etc. would map to the Pi binary). An explicit path
wins outright and suppresses managed-update offers.

Otherwise `cliCandidates()` orders **managed copy first, then system
candidates**, but `chooseInstalledFirst()`/`resolveInstalledFirst()` also
resolves the system CLI in parallel (bounded 20 s wait; a hung system CLI is
skipped for 10 min) and prefers a system copy whose version is ≥ the managed
one. Uncomparable versions (e.g. two Cursor date-builds) keep managed.
Auto-updaters of system CLIs are never used (env flags:
`DISABLE_AUTOUPDATER=1` for managed Claude, `OPENCODE_DISABLE_AUTOUPDATE=1`,
`COPILOT_AUTO_UPDATE=false`, `AGY_CLI_DISABLE_AUTO_UPDATE=true`,
`KIMI_CLI_NO_AUTO_UPDATE=1`, `CLINE_NO_AUTO_UPDATE=1`, `MUSE_NO_AUTO_UPDATE=1`,
`--no-auto-update` argv for Grok/Copilot).

System discovery (`cli.ts: collectCandidates`, `loginSearchPath`,
`posixFallbackPaths`, `windowsFallbackPaths`, `windowsWhere`):

- POSIX: login-shell `$PATH` (runs `$SHELL -lic 'printf %s "$PATH"'`, macOS
  fallback `/bin/zsh -lic`, Linux `/bin/sh -lc`; cached 60 s) ∪ process PATH,
  then fixed folders: `~/.local/bin`, provider dirs (`~/.claude/local/claude`,
  `~/.opencode/bin`, `~/.grok/bin`, `~/.kimi-code/bin`), `~/.npm-global/bin`,
  `~/.volta/bin`, `~/.bun/bin`, pnpm home, `/opt/homebrew/bin`,
  `/usr/local/bin`, `/usr/bin`. **nvm directories are deliberately not searched.**
- Windows: `where.exe` over PATH ∪ registry PATH (HKCU + HKLM `Environment`,
  cached 5 min; lookup results 10 min hit / 60 s miss), `PATHEXT` filtering,
  then fallbacks incl. `%LOCALAPPDATA%\Programs\OpenAI\Codex\bin\codex.exe`,
  WinGet `Links\claude.exe|grok.exe|opencode.exe`,
  `%LOCALAPPDATA%\cursor-agent\cursor-agent.cmd`, `~\.kimi-code\bin\kimi.exe`,
  Hermes (`%LOCALAPPDATA%\hermes\bin`, `$env:HERMES_HOME\bin`), `%APPDATA%\npm\<cmd>.cmd`.
- Antigravity: no PATH/fallback discovery at all (override or managed).

Version probing: `<bin> --version` (10 s timeout; antigravity 90 s; a timed-out
binary is retried once at 120 s and remembered as “slow”). Per-provider parsers
(`parseCodexVersion`, `parseClaudeVersion`, …) plus minimum gates: Codex
≥0.156.0, Claude ≥2.1.232, Grok ≥1.0.5, Cline ≥3.0.68, Kimi ≥1.52.0, Pi ≥1.1.0,
Cursor ≥ build `2026.09.28-64d2043`. Hermes tries `acp --version` first, then
`--version`. Codex additionally requires `codex-code-mode-host` beside the
binary (or in `../codex-resources`); launchers are followed ≤4 hops (npm
`@openai/codex/bin/codex.js` → `vendor/<target>/bin/codex`, `.cmd/.ps1` shims,
Scoop `.shim`, Bun `.bunx`, single-`exec` shell wrappers; volta/mise/aqua count
as complete). An incomplete system Codex is used only if nothing complete
starts; on servers `createSystemCliTracker` (`src/main/system-cli-tracker.ts`)
auto-downloads the managed copy once per process. Damaged managed copies are
repaired in place (`requiredFiles`: `bin/codex-code-mode-host[.exe]`,
`codex-path/rg[.exe]`) at most once per copy per run.

Launched processes get `PATH = login folders [+ own dir for system copies]`
(`cliLaunchPath`) so `#!/usr/bin/env node` CLIs work when started from Finder.

### 2.3 Managed runtimes directory and install record

`providerRuntimeRoot()` (`src/main/provider-runtime-manager.ts:150`):

```text
<appData>/OpenBot/provider-runtimes          (packaged; userData = appData/OpenBot)
<--user-data-dir>/provider-runtimes          (explicit override only)
  <provider>/<target>/<version>/             e.g. codex/darwin-arm64/0.174.0/bin/codex
  <provider>/<target>/<version>/openbot-install.json
  .downloads/<provider>-<target>-<version>.partial[.json]   (in userData, per-profile)
  .staging-<target>-<version>-<pid>-<rand>/  .replaced-…/    .locking-…/
```

Downloads are resumable (`.partial` + etag/size metadata). Staging dirs are
swept by age (6 h) because several instances share the store; commits are
idempotent and claimed via an atomic lock-dir so a sibling's verified copy is
adopted, never replaced. Retention: versions stamped within 2 days are kept;
after ≥1 h awake the hourly check tightens to 3 h; `Delete` on a provider page
refuses while on/downloading/overridden. Locked race note: older released
managers sweep aggressively — documented in `docs/architecture/providers.md`.

`openbot-install.json` (`INSTALL_RECORD`, layoutVersion 1) per installed version:

```json
{"layoutVersion":1,"runtime":"codex","version":"0.174.0","target":"darwin-arm64",
 "files":{"bin/codex":"<sha256hex>", "LICENSE":"<sha256hex>", …}}
```
(symlinks recorded as `"link:<target>"`.) Every start re-verifies the record
**and** runs `<bin> --version`; the newest verifying copy runs. Activation
failure rolls back to the previous copy; turns are held while installing.

### 2.4 `native-runtime.lock.json` format and pinned versions

Root lock (`schemaVersion: 1`), validated by zod schemas in
`scripts/agent-runtime-lock.ts` + `scripts/native-runtime-lock.ts`. One block
per runtime: source coordinates (`repository` | `registry` | `distribution`),
`version` (+ `tag`/`sdkVersion`/`sourceCommit`), `license` + `licenseSha256`,
and `artifacts` keyed by `darwin-arm64|darwin-x64|linux-x64|linux-arm64|win32-x64`:

```json
"codex": {"repository":"https://github.com/openai/codex","version":"0.174.0",
  "tag":"rust-v0.174.0","license":"Apache-2.0","licenseSha256":"…",
  "artifacts":{"linux-x64":{"asset":"codex-package-x86_64-unknown-linux-musl.tar.gz",
    "assetSha256":"…","downloadBytes":187892105,"installedBytes":510000000,
    "executable":"bin/codex"}}}
```

Artifact dialects: GitHub-tarball (`asset`), npm (`package`+`asset`+`binarySha256`),
raw binary (`asset` = file name, Grok), explicit `url`+per-file `files{}` hashes
(native ones: pi/muse/devin/copilot/mistral/antigravity), Cursor
(`platformDirectory`+`architecture`+`asset` `agent-cli-package.tar.gz|.zip`).
Extra blocks: `bun`, `cloudflared` (darwin-arm64+win32-x64 only),
`cuaDriver` (`cua-driver-rs-0.69.1`), `remoteDesktop` (Sunshine/Moonlight
source recipes with patch + submodule pins, `recipeVersion:19`).

Pinned versions at HEAD: codex 0.174.0 (`rust-v0.174.0`), claude 2.1.337
(SDK 0.3.337), opencode 2.4.5 (packages `@opencode/cli-*`; license from
`opencode-ai@1.19.6`), grok 1.0.104, antigravity 1.5.4, cursor
`2026.09.28-64d2043`, cline 3.0.76, kimi 1.52.0, pi 1.1.0, muse `1.4.4-R5419.1`,
devin 3000.14.30821, copilot 1.0.122, mistral 3.1.0, bun 1.4.5.

Descriptor/stage/verify logic per runtime: `src/main/provider-runtime-descriptors.ts`
(codex/claude/opencode/grok/cursor/cline/kimi/bun) and
`src/main/native-provider-runtime.ts` (pi/muse/devin/copilot/mistral/antigravity).
Staging enforces safe archives (`provider-runtime-archive.ts`: no absolute/`..`
paths, no non-regular files), writes a `<provider>-package.json` layout
manifest (`{layoutVersion:1, version, target, executable}`; Cursor's is
`cursor-package.json`, also used as its version file).

### 2.5 Download URLs / latest-release checks (`src/main/provider-runtime-releases.ts`)

Checked **at startup, every hour** (`UPDATE_CHECK_INTERVAL_MS = 60*60*1000`,
`startUpdateChecks()` also fires immediately; timer `unref`s), and on demand
(“Check for updates”, coalesced via a single Deferred). Blocklist
(`provider-runtime-blocklist.json`, fetched from
`raw.githubusercontent.com/nightly-labs/openbot/main/…`, schemaVersion 1;
currently blocks opencode 2.3.0–2.3.2 and mistral 3.1.5) is fetched in parallel;
a blocked active copy is auto-replaced (even downgraded), unused blocked
copies are removed, sibling-stamped copies are kept.

| Provider | Latest source | Integrity |
|---|---|---|
| codex | GitHub `openai/codex` `releases/latest`, tag `rust-v<ver>`, `codex-package-<triple>.tar.gz` | asset `digest` sha256 |
| claude | npm `@anthropic-ai/claude-agent-sdk/latest` → `claudeCodeVersion` + platform pkg | npm `dist.integrity` sha512 |
| opencode | npm `@opencode/cli/latest` → platform pkg | npm integrity |
| cline | npm `@cline/cli-<target>@latest` | npm integrity |
| grok | `https://x.ai/cli/stable` (plain version text) → `grok-<ver>-<os>-<arch>` | **none (TLS only)** |
| cursor | ACP registry `raw.githubusercontent.com/agentclientprotocol/registry/main/cursor/agent.json` → `distribution.binary[<target>].archive` under `https://downloads.cursor.com/lab/<build>/…` | **none**, but URL must equal pinned path shape, build must start with registry date, `cmd` must remain `./dist-package/<exe>` |
| antigravity | GitHub `google-antigravity/antigravity-cli`, `agy_cli_<target>.tar.gz/.zip`, tag = bare version | asset `digest` |
| kimi | GitHub `MoonshotAI/kimi-cli`, `kimi-<ver>-<triple>-onedir.*` | asset `digest` |
| pi | GitHub `earendil-works/pi`, `pi-<target>.*` | asset `digest` |
| copilot | GitHub `github/copilot-cli`, `copilot-<target>.*` | asset `digest` |
| mistral | GitHub `mistralai/mistral-vibe`, `vibe-acp-<target>-<ver>.*` | asset `digest` |
| muse | `https://api.meta.ai/muse-code/channels/muse-stable` → manifest at `lookaside.facebook.com/lookaside/muse/download/?channel=muse&version=…&file=manifest.json` | manifest `checksum` sha256; URL origin/path re-validated |
| devin | `https://static.devin.ai/cli/current/manifest.json` → `platforms[<triple>]` | manifest `sha256`; URL must be `static.devin.ai/cli/<ver>/devin-<ver>-<triple>.<ext>` |
| bun | (never latest; stays pinned) | — |

Auto-update rule (`#updatesAutomatically`): only when update checks are running,
provider is on, no system CLI and no env override, user hasn't declined that
version, phase is `ready`/`not-downloaded`, and installed < offered (or blocked).
Otherwise the offer surfaces in Settings > Providers as `availableVersion`.
If the last check found nothing and the CLI isn't installed, Download/Retry
re-checks live for ≤10 s before falling back to the pin (vendors delete old
builds — the Devin 3000.11.234 case). Canary: `.github/workflows/provider-cli-canary.yml`
every 6 h installs latest OpenCode via the real manager and runs conformance
turns on `opencode/big-pickle`; two consecutive failures open one issue.

Hermes is the exception (`INSTALLER_PROVIDERS`): no lock entry. `HermesInstaller`
(`src/main/hermes-installer.ts`) downloads the official script pinned by
commit (`NousResearch/hermes-agent@b200f5bc…/scripts/install.sh`, sha256-pinned,
v0.22.7) and runs it as the current user (stages: prerequisites → repository →
venv → python-deps → config → products; 20 min/stage timeout). macOS/Linux
only, refused with `OPENBOT_HERMES_PATH`. Detection is system-only
(`resolveHermesCli`, no bundled executable).

### 2.6 Custom ACP agents and the ACP registry

- **Saved custom agents** (`provider: "acp"`, model ids `<agentId>/<model>`,
  `CUSTOM_AGENTS_CLI` sentinel): user-saved `{id, name, command, args, env[]}`
  (`src/main/custom-agent-store.ts`, `src/backend/custom-acp-agents-client.ts`).
  Duplicate detection: many saved agents share one client process keyed by
  config. Sign-in is the agent's own command; OpenBot still injects its MCP
  bridge and tools.
- **Detection scan** (`src/backend/acp-agent-scan.ts`): presets in
  `packages/contracts/src/acp-agent-presets.ts` — Goose (`goose acp`),
  Qwen Code (`qwen --acp`), Oh My Pi (`omp acp`), Kiro CLI (`kiro-cli acp`) —
  looked up in login PATH + user-configured folders (10 s, concurrency 4).
- **ACP registry** (`src/main/acp-registry*.ts`): catalog from
  `https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json`
  (≤1000 agents, schema-validated). Distributions: `binary` (https archive,
  optional sha256, safe-extract), `npx` (`npm install --prefix <dir> --save-exact <pkg>@<ver>`),
  `uvx`. Installed under `<userData>/acp-registry/<id>/runtime`, verified by an
  ACP agent-check (`src/backend/acp-agent-check.ts` spawns it and speaks ACP).
  Exposed remotely via `acp-registry-v1` Team API routes (`/v1/admin/acp-registry/*`).

---

## 3. Pulling models LIVE from each harness

### 3.1 The unified internal protocol

`ModelCatalog.refresh()` (`src/backend/agent/model-catalog.ts`) is provider-blind:
for every driver in `BUILT_IN_PROVIDER_DRIVERS` (`src/backend/provider-drivers.ts`)
it calls the internal `client.request("model/list", {limit:100, includeHidden:true, cursor?})`
through `AgentClient`, in parallel, with a 5 s default timeout
(`providerCheckTimeoutMs`, full request timeout for `slowList` drivers).
Paginated drivers (Codex) follow `nextCursor`. Results are merged with
metadata fallbacks (`FALLBACK_MODELS` + free-model lists in
`src/backend/agent/provider-models.ts`), sorted by provider preference +
version compare (unless `ownOrder`), effort variants first when
`thinkingVariantFirst`. Per-driver `catalog` hooks in `provider-drivers.ts`
(`paged`, `slowList`, `hiddenWhenSignedOut`, `fallback`, `source`,
`keyModels`, `modelFields`, `modelName`) specialize behaviour — no provider
branches in the catalog itself.

Each adapter implements `model/list` over its native protocol:

| Provider | Transport | How `model/list` is produced |
|---|---|---|
| codex | `codex app-server --listen stdio://` JSON-RPC, newline-delimited (`src/backend/app-server-client.ts:217`) | Direct passthrough: request `model/list` to the app-server (paged, `limit:100`), decode via `decodeModelListResponse`. `serviceTiers` → Fast/Ultrafast fields. Plus `keyModels`: if `account/read` says `apiKey`, reads `config/read`, derives the OpenAI models URL from config, GETs it with the key from `~/.codex/auth.json`, filters to agent-like ids (`gpt-*`/`codex-*`/`o*`, no embeddings/audio/dated snapshots, ≤200), cached 15 min |
| claude | Claude Agent SDK `query()` (`src/backend/claude-client.ts`) | Spawns a throwaway probe query (`persistSession:false`, no MCP servers, `settingSources: userSetup?[]:[]`, sign-in settings stripped of gateway overrides) and calls `query.supportedModels()` (`#listModelsEffect`). Maps `resolvedModel`/`value`/`supportedEffortLevels`/`supportsFastMode`; default effort = high if supported else first. `modelName` hook pretty-prints `claude-opus-4-1[1m]` → “Claude Opus 4.1 (1M context)” |
| grok | ACP (`src/backend/grok-client.ts`: `grok --no-auto-update [--permission-mode default] agent stdio`) | ACP `session/new` probe (below). Auth via `cached_token`/`xai.api_key` method selection; discovery cwd in a temp folder so probes don't pollute threads. `partialListAtStart` + relist after start |
| opencode | ACP (`opencode acp`, `OPENCODE_ACP_FLAVOR`) | ACP probe; catalog `hiddenWhenSignedOut`, `fallback: modelsAfterOpenCodeDiscoveryFailure` (keep previous, else the 12 free fallbacks: beam-free, big-pickle, … in `provider-models.ts`). `steersTurns` reported per-model (§4.3). Custom-provider models are injected via generated OpenCode config, not discovery |
| antigravity | ACP (`antigravity acp --gemini-dir=<home> --app-data-dir=antigravity-acp`) | ACP probe, `slowList` (full request timeout), `ownOrder` (server order preserved), relist-while-running splits partial/full lists (empty-model e2e scripts in package.json) |
| cursor | ACP (`cursor-agent acp`) | ACP probe. Key accounts (`CURSOR_API_KEY`) supported ≥ `2026.10.01` builds |
| cline | ACP (`cline --acp`, env `CLINE_SESSION_BACKEND_MODE=local`) | ACP probe **plus** `additionalModels`: `clineFreeModels()` fetches `https://api.cline.bot/api/v1/ai/cline/recommended-models` (3 s timeout) → `free[]` + `clinePass[]`, hard-coded fallbacks (5 free + 9 pass) if fetch fails; these are config-based unlisted models |
| kimi | ACP (`kimi acp`; Python legacy CLI gets `KIMI_CLI_ACP_FLAVOR`) | ACP probe; `thinkingVariantFirst` sorting |
| devin | ACP (`devin acp`) | ACP probe; `noModelsWhenSignedOut` |
| copilot | ACP (`copilot --acp --no-auto-update`) | ACP probe; `relistWhileRunning` |
| mistral | ACP (bare `vibe-acp`) | ACP probe; partial-at-start + relist |
| hermes | ACP (`hermes acp`) | ACP probe; requires the `hermes-setup` auth method |
| acp (custom) | ACP (user argv) | ACP probe per saved agent, `slowList`, `allowNoModels`, `steeringFields` |
| pi + inception/deepseek/openrouter | Pi RPC JSONL (`src/backend/pi-rpc.ts`) | Spawns a disposable `pi --no-session --no-tools [--extension key-ext]`; sends `get_state` then `get_available_models`; maps `provider/id`, thinking levels (`off`→`none`). For key-only providers filters to that provider id and drops OpenRouter `:batch` ids. Before listing, `#refreshCatalog` runs `pi update --models` (best-effort) with the provider key env. Custom endpoints enter via a generated Pi extension (`pi-custom-endpoints.ts`) |
| muse | MSP (Meta's protocol over stdio, `src/backend/muse-protocol.ts`) | `host.initialize` handshake (`muse serve --trust-workspace --disable-sandbox`), then internal request `model/list` → host `model/list` command; rows filtered to `providerId:"meta"`, variants → efforts (default `[low,medium,high,xhigh,max]`) |

### 3.2 The ACP probe (all ACP harnesses)

`AcpConfiguration.discoverModels()` (`src/backend/acp-configuration.ts:116`,
used by `AcpAgentClient`): opens a throwaway `session/new {cwd, mcpServers:[]}`
(kept/reused via `resumeSession` when `keepProbeSession`), then reads models
from the response — **there is no `opencode models` CLI call**:

1. `modelsFromSessionSetup()`: prefers `response.models.availableModels[]`
   (`modelId`, `name`, `_meta.reasoningEfforts[]`, `_meta.supportsReasoningEffort`),
   else the `configOptions` select with `category:"model"` (grouped options
   flattened via `selectValues`).
2. Efforts come from the `thought_level` config option or per-model `_meta`;
   if the server lists models without efforts, OpenBot *sweeps*: it actually
   selects each model on the probe session (`session/set_config_option`-style
   calls) and reads back the effort options (`#modelReasoningEffortsEffect`,
   budget-capped, results cached per connection).
3. Probe session is closed (`closeSession`, or `deleteSession` if supported)
   or kept for the next refresh. Failures degrade to previous list / fallback
   per driver flags (`keepModelsOnRefreshFailure` flavours).

Refresh triggers: provider start, sign-in success, settings change
(`startSettingsChanged` → restart), `relist` on demand, and while-running
relists for drivers with `relistWhileRunning` (pi, codex, opencode, antigravity,
copilot). Source labelling: some drivers report a `ProviderModelSource`
(`{kind:"provider",name}` vs `{kind:"catalog"}`) shown in the picker —
Codex reads it from its config (`codex-model-source.ts`, incl. the
`OPENAI_BASE_URL` variable-provider override).

### 3.3 Fallback config parsing (when live discovery fails/returns nothing)

- `FALLBACK_MODELS` (`agent/provider-models.ts`): metadata only (name,
  description, efforts) for currently-shipped codex/claude models
  (e.g. `gpt-6.3-astra`, `claude-haiku-5-5`) — used to enrich live rows and as
  the initial catalog before any client starts. It never invents rows when a
  live list succeeded.
- OpenCode free fallbacks (12 models, §3.1) only when discovery fails *and*
  no previous list exists; the OpenCode Go key gating (`opencode-go/*`,
  stored-key shadowing checks in `opencode-usage.ts`) decides which listed
  models are actually usable (`accountUsageCoversModel`).
- Claude: settings files are read for sign-in probing
  (`readClaudeSettingsFile`, gateway-stripped) but model/effort caps come only
  from `supportedModels()`; `#modelEffortCapabilities` cache drives live
  `setModel` + `applyFlagSettings({effortLevel})` without session restart.
- Codex API-key models (§3.1) are file+HTTP parsed: `~/.codex/auth.json`
  key, app-server `config/read` for base URL, regex family filter.
- Hermes: config files (`config.yaml`, `.env`, `auth.json` under `hermesHome()`)
  are watched for environment/sign-in changes (`hermes-settings.ts`); models
  still come from the ACP probe.
- Pi key-only providers: model list requires the API key present
  (`keyProvider.apiKey()`), otherwise empty; Pi's own `models.json`/`auth.json`
  in the Pi agent dir are the sign-in files.

### 3.4 Ollama / LM Studio / arbitrary OpenAI-compatible endpoints

Detection is a **settings feature**, not a provider: `ProviderDetection`
(`src/main/provider-detection.ts`, contract in
`packages/contracts/src/ipc-provider-detection.ts`):

- Defaults probed: Ollama `http://127.0.0.1:11434/v1`, LM Studio
  `http://127.0.0.1:1234/v1` (`DEFAULT_MODEL_SERVERS`), plus ≤16 user addresses.
- Probe (`src/main/model-server-probe.ts`): `GET <baseUrl>/models` (OpenAI
  envelope `{data:[{id,…}]}`), 1.5 s scan timeout / 8 s manual discover,
  ≤1 MiB body, ≤256 models; extracts `limit.context`, `context_length`,
  modalities (`image`/`pdf`), reasoning efforts if present, `maxOutput`.
  Redirects and 401/403 become typed errors; loopback hosts normalised in keys.
- A hit becomes a suggested **custom provider** (id suggestion avoiding
  collisions with existing configs) running on the OpenCode or Pi harness;
  the user confirms, and the endpoint's models then flow through the normal
  harness model list. `localModel` classification
  (`provider-drivers.ts`): ids `lmstudio/*|ollama/*`, or a custom endpoint
  whose base URL is loopback/private/single-label/`.local|.lan|.internal|home.arpa`
  — used for stall/timeout policy, not for discovery itself.
- Manual “Discover models” with key/headers reuses the same probe and enriches
  context windows from the release catalog (`model-visibility.ts` lookup).

---

## 4. Orchestration

### 4.1 Where sessions/conversations live

Single source of truth: **`openbot.db`** (SQLite via `node:sqlite`
`DatabaseSync`) in the app `userData` dir (packaged: `appData/OpenBot/openbot.db`),
opened by `OpenBotDatabase` (`src/backend/openbot-database.ts`); the
`agent-database-host` process is separate (agents' own DB, §4.5). Migrations
are **irreversible, no backup** (`AGENTS.md`): registry
`src/backend/migrations/registry.ts`, baseline v8 (`0008-baseline.ts`), latest
v77 at HEAD (`0077-agent-thread-workflow.ts`); each migration is one file,
runs in a transaction, records `schema_migrations(version, applied_at)`,
asserts FK integrity, and `PRAGMA quick_check(20)` after upgrade. Released
schemas are frozen under `src/backend/released-schemas/` with parity tests;
a newer DB than the app supports refuses to start (`NewerDatabaseError` →
server safe mode).

Core tables (baseline `0008-baseline.ts`, evolved by migrations 0009–0077):

| Table | Contents |
|---|---|
| `schema_migrations` | applied versions |
| `orchestration_events`, `orchestration_command_receipts` | event log + idempotent command receipts (channel commands rebuild projections from events) |
| `projection_agents`, `projection_agent_memories`, `projection_agent_routines`, `projection_routine_triggers/runs`, `projection_agent_tasks`→threads (0047) | agent profiles (incl. `agent_json` blob: provider, model, workspace path, additional folders ≤32, taskLimit), memories + FTS5 |
| `projection_provider_sessions` | OpenBot thread → native provider session binding (per provider flavour migrations 0009–0028: codex/claude/grok/opencode/cursor/cline/antigravity/custom…) |
| `projection_threads`, `projection_thread_messages`, `projection_turns`, `projection_thread_reads`, `projection_thread_read_baselines`, `projection_thread_activities`, `projection_thread_summaries` | conversations, turns, read cursors per member, activity ordinals |
| `projection_mailbox_messages`, `projection_deliveries`, `projection_queue_state` | mailbox/queue state (see §4.2); persisted via `MailboxStore` snapshots also mirrored in `userData` JSON (`openbot-mailbox`-style versioned stores) |
| `projection_channels` + channel projections (0018/0019) | channels, tasks/assignments, execution threads, summaries, read positions |
| `projection_reactions`, `projection_attachments`, `file_deletion_outbox` | reactions, attachment records (bytes in `userData/transfers/<id>/`), deletion outbox |
| `projection_direct_threads/messages/reads` | agent↔agent direct threads |
| messaging (0025…), MCP servers (0020), workflows (0046), CRM (0063), browser profiles/proxies (0045/0056), routines/results/check-scripts, sync change sequence (0071), mailbox idempotency (0072) | feature stores |

Provider-owned state is **not** OpenBot storage: `~/.codex`, `~/.claude`,
`~/.grok`, `~/.gemini`, `~/.cursor`, `~/.cline`, `~/.kimi`, `~/.pi`, `~/.devin`,
`~/.copilot`, `~/.vibe` (+ XDG equivalents) hold login/resume state
(`docs/architecture/structure.md`). OpenBot keeps only the binding
(thread → native session id) and its own transcript; on harness switch the
agent keeps identity/workspace/thread and gets a bounded **handoff packet**
(≤32,000 chars: 24k recent + 4k older excerpts + 2k work-steps + 2k refs,
`src/backend/agent/handoff-history.ts`) — also used after compaction rotation.

Other durable files (versioned JSON stores, `src/backend/versioned-json-store.ts`;
newer-version files preserved as `<file>.v<N>`, unreadable → `.corrupt-<ts>`):
`browser-tabs.json`, sidebar layout, library folders
(`openbot-library-folders-v1.json`), dashboard cards/pages, messaging
credentials store (encrypted), `openbot-hermes-imports-v1.json`, etc.
`RoutineStore`/`WebhookRouteStore` write routine + webhook secret in one
transaction (secrets encrypted; D1 holds route metadata only).

### 4.2 FIFO queues — mailbox, lanes, turn slots

- `MailboxStore` (`src/backend/mailbox-store.ts`) is the queue authority:
  every incoming unit (user message, teammate message, routine run, channel
  task, messaging event) becomes a `StoredMessage` + one `StoredDelivery`
  per recipient agent with monotonic per-agent `queueOrder`
  (`#nextQueueOrder = max+1`), persisted transactionally with idempotency
  keys. Ordering is `queueOrder`, then `createdAt`, then delivery id
  (`compareQueueOrder`). Users can reorder (rewrites orders for queued set),
  but delivery is otherwise FIFO per lane.
- **Lanes** (`src/backend/agent/drain-scheduler.ts`): per agent, the main
  chat lane, the messaging lane, one lane per side thread (`taskId`), and one
  lane per channel execution thread (`channel:<id>`). Each lane drains
  serially (`#drainingLanes` set); lanes of the same agent may run in parallel
  subject to limits. `nextQueued(agentId, taskId)` picks the head.
- **Turn slots**: server-wide `TurnSlots` caps concurrent turns
  (`MemoryHold.turnLimit()`: auto 2/8/16 by RAM, or configured 1–128/unlimited
  on servers; unlimited on desktop unless memory-critical). Per-agent task
  limit (default 4, agent override 1–4 on wire, host default up to 64;
  custom-ACP agents forced to 1 turn) gates side-thread lanes with typed
  hold reasons (`task-limit|agent-restarting|usage-limit|server-busy|agent-busy|one-turn`).
  People messages jump teammate answers: answers to a multi-teammate request
  wait until the last copy finishes, then batch into one turn (§4.3).
- Steer vs queue: busy-message mode per agent/provider — native steer
  (codex/claude/pi/grok/antigravity/devin/muse/copilot-per-model), reported
  steer (opencode/acp models advertising `steersTurns` via `_meta`/model list),
  or deferred (queued to next turn). Steer-before-turn-id, late-steer and
  hold cases each have e2e scripts (`scripts/*steer*-e2e.ts`).

### 4.3 Agent-to-agent, delegation, channels

Direct teammate messaging (tools in `src/backend/openbot-tools.ts` /
`agent/tool-catalog.ts`, dispatched by `agent/openbot-tool-router.ts`):

- Direct (always loaded): `ask_user`, `send_message`, `list_agents`,
  `search_memories`, `remember`, `forget_memory`, `attach_files_to_response`,
  `react_to_user_message`, `request_api_key`, `routine_no_update`,
  `routine_report_failure`, `generate_image`, `generate_video`.
  Deferred behind `tool_search`/`tool_describe`/`tool_call`: `list_media_models`
  and the long tail (browser, MCP tools, workflows, vault, channels…).
- `openbot.send_message {recipientAgentIds[], text, replyToMessageId?,
  expectsReply}` creates a mailbox message to other agents (not to the user;
  in a channel task it may only target the sender's own id, else use channel
  tools). `list_agents`/`read_agent` report status, queued counts,
  `waitingFor`, last activity (memory-only). `interrupt_agent` can stop only
  the caller's own started turn on a teammate. Replies are never auto-forwarded.
  Delegation policy is prompt-level (`agent/developer-instructions.ts`:
  “Use openbot.send_message for teammate work, never for subagents… keep
  expectsReply true, end turn; never wait with provider tools”) plus the
  empty-answer retry machinery in `turn-lifecycle.ts` (a teammate-result turn
  that produces no answer is failed with `empty_answer` and retried once /
  on a backup model, so the requester never deadlocks).

Channels (`src/backend/channel-service.ts`, `channel-store.ts`,
`channel-tools.ts`, `docs/architecture/channels-and-messaging.md`):

- A channel = host + purpose + member agents + optional lead. Each
  (channel, agent) pair has a private execution thread in `projection_threads`;
  the agent's main thread is never used for channel work.
- Routing is deterministic first (explicit recipient, @mentions incl.
  `@everyone` and typed `@Name`, reply-to-task, “continue” resuming stopped
  root tasks), else the **lead agent's own provider** does a no-tools routing
  call with a strict result schema (selected member ids only, or an existing
  task, or “no answer”). Each selected member gets its own root task with the
  same request + attachments, but not siblings' replies.
- Channel tools: `channel_assign` (child task, parent keeps ownership),
  `channel_transfer` (change owner), `channel_result` / `channel_reply`
  (post result; on Claude these are direct `alwaysLoad` tools named in
  `CLAUDE_CODE_TERMINAL_MCP_TOOLS`), `channel_history`. Limits: 8 automatic
  assignments per root request, 2 active assignments per channel.
  `send_to_channel` from a direct chat posts a brief as `agent:<id>` member
  message; its root-task completion returns as a teammate reply
  (`ChannelRequestReturns`), with optional time/task `historyScope`.
- Side threads (renamed “tasks” internally): same agent identity/workspace,
  separate provider thread + queue lane; `start_task` tool (≤8 open started
  by agent, ≤50 visible), branch-from-message copies transcript with new ids
  (migration 48), archive/delete semantics in `agent-thread-store.ts`.

Provider-native subagents are a separate axis: Codex `spawnAgent` tools,
Claude SDK subagents, ACP `session/update` child sessions — OpenBot surfaces
them as subagent items (`acp-subagent-updates.ts`, `subagent-updates.ts`) and
mirrors OpenCode child-session updates via `_meta`, but orchestration above
teammates/channels is OpenBot's own.

### 4.4 Workspaces per agent

- Root: `~/OpenBot/Agents/<agentId>/` (`AgentStore`:
  `openbotRoot = <home>/OpenBot`, `agentsRoot = …/Agents`; legacy
  `~/OpenBot/Bots/<legacyId>/` still read/rebased,
  `src/backend/workspace-paths.ts`). Shared folder `~/OpenBot/Shared/`,
  downloads `~/OpenBot/Downloads/`, avatars in userData `avatars/agents|channels/`.
- Workspace enforcement is per provider descriptor
  (`workspaceEnforcement`): `tool-sandbox` (Claude), `command-sandbox`
  (Codex), `confined-process` (all ACP/Pi/Muse: `process-confinement.ts`
  bwrap/sandbox-exec confinement with per-provider state paths, e.g.
  `claude-workspace-sandbox.ts`). Writable roots =
  workspace + Shared (read) + user-added `additionalFolders` (≤32, local-only,
  never on Team API; disk roots/home/OpenBot-data folders refused).
  “Workspace only” access level exists for every provider; ACP agents run
  confined only when the agent's access requires it.
- Instruction files per provider (`AGENTS.md`, `CLAUDE.md`, …) are written
  into the workspace; OpenBot's own instructions are delivered as developer
  instructions (stable-first ordering, essential memories last, ≤8 KiB),
  with provider-specific injection points (Codex per-turn `turnContext`
  because `thread/resume` ignores `developerInstructions`).

### 4.5 Agent-data DB and other per-agent stores

`~/OpenBot/Shared/Data/agent-data.db` (`src/backend/agent-data/`): one shared
SQLite file for tables agents create themselves via the `openbot_data` tools.
Single file = one namespace agents can join across; every agent can
read/write every table; `openbot_metadata` records creator agent =
only owner may drop/alter (SQLite authorizer in the host process enforces it,
not SQL parsing). Agent deletion leaves its tables; user deletes via settings.
Separate from `openbot.db`, no migration runner, `PRAGMA user_version` schema.

### 4.6 Compaction and context lifecycle

`src/backend/agent/context-compaction.ts` + `thread-lifecycle.ts`:

- Threshold **80%** of the provider-reported context window
  (`CONTEXT_COMPACTION_THRESHOLD = 0.8`); missing usage ≠ zero. Minimum-growth
  guard (`max(1024, 5% of window)`), ineffective/failed compaction stop after
  2 tries, manual “Compact now” (Team API `context-compact-v1`), size-limit
  triggers per provider (`CONTEXT_COMPACTION_SIZE_PROVIDERS`), cache-expiry
  compaction (`cache-expiry-compaction.ts`, Claude prompt-cache TTL).
- Modes by client (`AgentClient.contextCompaction`): `events` (Codex app-server
  `contextCompaction` items, Muse), `request` (Pi `compact` RPC),
  `native` (Claude manages its own auto-compaction; `CLAUDE_CODE_AUTO_COMPACT_WINDOW`
  optionally set), `handoff` (Antigravity/custom ACP with no compact op:
  OpenBot rotates the provider session and sends the handoff packet),
  `unsupported` (no queue reservation). `compactsOnDemand` distinguishes
  Claude-with-window.
- Thread event compaction (`database/thread-event-compaction.ts`,
  `thread-event-compaction-run.ts`, migrations 0064/0065) folds OpenBot's own
  stored event stream so old turns can be pruned without touching the
  provider session; `context-reset` markers (clear chat) truncate handoff
  history and provider sessions are ended (`context-reset-v1`).
- Idle sessions: `IdleThreadPool` unloads Claude/ACP processes after idle;
  Codex app-server threads release after 5 min (`thread/unsubscribe`, Codex
  unloads after `thread_unload_delay_secs` 60 s), app-server stops 30 min
  after last use (MCP tool-list cache TTL) vs 10 min for other CLIs.
  Memory-critical releases everything idle (`MemoryHold`).

---

## 5. Desktop shell

### 5.1 Tray and background behaviour

- `src/main/background-tray.ts`: Electron `Tray` created **only when needed**:
  `keepRunningInBackground` setting **or** window hidden while agents work
  **or** Remote Desktop is being controlled **or** Computer Use sessions run
  (≤10 shown in menu + “more” submenu, per-agent Stop, Stop all —
  `computer-use-tray-menu.ts`). Click → open main window. Context menu:
  remote-control status lines + Stop, Computer Use items, Open, Quit.
  Tooltip switches when controlled remotely. Icon: menu-bar image or app
  icon resized 32px (16px Windows) + 2× representation.
- Behaviour matrix (`src/main/app-behavior-service.ts`,
  `src/main/main-window.ts:340-358`, `packages/contracts/src/ipc-app-behavior.ts`):
  - macOS: closing the window always hides (app keeps running);
    `keepRunningInBackground` effectively always true.
  - Windows/Linux: close quits unless “keep running in background” is on;
    with working agents and background off, close asks for confirmation.
  - The setting is offered as “menu bar” mode where the platform supports it
    (`#offersBackground`); persisted in userData preference file.
- Headless/server mode is §1.8(a): packaged Linux + `OPENBOT_SERVER=1` +
  `XDG_RUNTIME_DIR` → control socket, no window requirement (still an Electron
  process under Xvfb; agent display vs app display are separate Xvfb servers).
  `OPENBOT_HOSTED_SERVER=1` suppresses server-mode socket (hosted claim flow).
  Local-server children (`local-servers/`) are the desktop-embedded analogue:
  full OpenBot processes serving only loopback, treated as joined servers.

### 5.2 Dynamic Island (macOS notch / top-of-screen island) — the “side notch”

This is a first-class feature, not a mock: `src/main/dynamic-island-window.ts`,
renderer surface `src/renderer/src/helper.tsx?surface=dynamic-island`
(`src/renderer/src/features/dynamic-island/DynamicIslandSurface.tsx`),
shared UI `packages/ui/src/features/dynamic-island/OpenBotDynamicIsland.tsx`,
state machine `packages/team-client/src/dynamic-island-coordinator.ts` +
`dynamic-island-presentation.ts`.

- Window kinds by platform (`DynamicIslandWindowKind`): macOS `panel`
  (NSPanel via `mac-panel-activation.ts`: floating subrole, stationary,
  hidden in Mission Control, visible on all spaces/fullscreen, no shadow,
  always-on-top level `status`), Windows `tool`, Linux X11 (shaped window
  `setShape` + pointer forwarding; Wayland needs XWayland —
  `linux-wayland-output.ts` “above apps” gating, Hyprland overlay keeper).
- Geometry: window 614×380 at top-centre of each display (built-in only by
  default; “additional displays” toggle). macOS notch detection is
  heuristic: internal display whose aspect ratio matches 1512×982 within 1%
  → notch size scaled from reference 185×32 (min 16×32); otherwise free
  island mode. Compact height 50 + 18 hover room; expanded content animates
  the shell between compact/expanded (450/420 ms, `cubic-bezier(0.22,1,0.36,1)`,
  shoulder radii 6→19 px, bottom radius 14→24 px — `dynamic-island.css`).
  Collapse settles after 700 ms of no hover.
- Content modes: `idle | working | message | question | approval | takeover | failed`
  with per-mode badges (success/info/warning/destructive), agent avatar +
  name ears around the notch, inline prompt answering, approval respond,
  send-message (`critical actions` run in main even if the main window is
  closed — `dynamic-island-actions.ts`), stop-agent. Keyboard focus returns
  to the previous window on blur (panel activation dance).
- Preferences (`openbot-dynamic-island-preference-v1.json`,
  `src/main/dynamic-island-preference-store.ts`): `enabled`,
  `hapticsEnabled` (Mac haptics), `idleVisible`, `additionalDisplaysEnabled`,
  `widthPercent/heightPercent` (compact size vs notch), per-server visibility
  map + new-servers default. Settings UI:
  `src/renderer/src/features/settings/SettingsDynamicIslandTab.tsx` with live
  notch/island previews. Idle greeting cycles 👋/😊/🙌/✨ every 8 s
  (`idle-greeting-motion.ts`).
- iPhone counterpart: Live Activities via APNs with sealed payloads (§1.6,
  `docs/architecture/channels-and-messaging.md` “iPhone Live Activity updates”).

### 5.3 Agent Dock — the side panel / floating shelf

`src/main/agent-dock-window.ts` + `packages/ui/src/features/agent-dock/{AgentDock,AgentDockChat,AgentDockShelf}.tsx`,
surface `?surface=agent-dock` on `helper.html`:

- One always-on-top panel/tool window per selected display
  (choice: display-of-main-window / primary / specific / all, ≤ limits in
  `AGENT_DOCK_LIMITS`), 502×640 logical size scaled by `sizePercent`,
  anchored to left **or right screen edge** (`edge`, vertical centre,
  user-draggable along the edge with per-display offsets; drag handle arc).
  macOS `panel` kind gets “floating” level; non-interactive regions pass
  pointer through (`pointer-forwarding-gate.ts`, X11 input-shape rects
  reported by renderer via `setInputRegion`).
- Visuals are bespoke SVG/CSS, **not** a native widget: a “liquid” edge blob
  with goo filter (`agent-dock-filter`, shapes/edge/handle SVGs), seats =
  pinned agents/channels with live mood avatars, click opens an attached
  chat panel (`AgentDockChat`, incl. voice input, channel/thread switcher,
  wait-state cards), finished-work shelf (`AgentDockShelf`). Tuck amount
  animates it off-edge (`--agent-dock-tuck`).
- Separate in-app side panel (not a window): `packages/ui/src/features/conversation/SidePanel.tsx`
  — panes browser/files/threads/terminal/settings/question/subagent with
  split/move, used inside the main window; and BrowserDock overlay
  (`src/main/browser-dock-overlay.ts`) — a glass dock rendered as a
  `WebContentsView` overlay rect at the bottom of the embedded browser page.

### 5.4 Bot/avatar animation — `@norbert_bodziony/bloub` (SVG, not Three.js)

No React Three Fiber, no WebGL/canvas avatar: avatars are **animated SVGs**
from the author's `bloub` package (v0.7.0, catalog-pinned, one local patch
file `patches/@norbert_bodziony%2Fbloub@0.7.0.patch`). Components:
`packages/ui/src/features/agents/AgentAvatar.tsx` → `PlushBot`
(`@norbert_bodziony/bloub/plush`, default) or `BloubBot` (flat style when the
seed ends `:flat:<n>`). Custom photo avatars (`avatarUrl`) replace the
generated bot entirely, with the same breathe CSS var when busy.

Profile generation (`packages/brand/src/bloub-avatar.ts`, re-exported via
`packages/ui/src/features/agents/bloub-avatar.ts`):

- Seed = agent id (FNV-1a stable index) → **silhouette** + **expression**;
  colour automatic from 8 hues or user hue/preset.
- Silhouettes (bloub `SHAPES`, `goutte` unsupported/excluded): `cercle`
  (circle, radii all 1), `galet` (pebble blob), `squircle`, `capsule`,
  `triangle`, `hexagone`, `nuage` (cloud), `carre`, `losange`, `pentagone`,
  plus named `fantome` (ghost), `meduse` (jellyfish), `poulpe` (octopus) —
  shapes are 64-point radial-radius polygons smoothed with Catmull-Rom→Bézier
  (`C` curves, tension 1/6), morphed per-point between shapes.
- Expressions (bloub `EXPRESSIONS`, gaze yaw/pitch/roll + eye w/h/tilt/open):
  `neutre, attentif, surpris, excite, heureux, hilare, colere, triste,
  effraye, mefiant, confus, curieux, fier, timide, blase, somnolent`
  (French ids in the package). Eyes are white rounded-rect paths on a
  3D-projected sphere (yaw/pitch/roll matrices), depth-faded, blink via
  eyelid scale — the “face on a ball” look.
- Colours: bloub palette `encre #0a0a0c, brun #8b5e3c, rouge #e8483f,
  orange #f08a24, ambre #f0b429, vert #3ecf8e, turquoise #2fbfa0,
  bleu #3b93f0, violet #8b5cf6, rose #e152b0, gris #a3a3a3, creme #f1efe9`;
  automatic set = `[rouge, orange, ambre, vert, turquoise, bleu, violet, rose]`.
  Hue choices 0/30/55/100/150/185/215/245/280/320 (100 = `#8ece34`,
  245 = `#5d67ee` hard-coded) + hex presets
  `pink #f27ba5, sky #38bdf8, navy #34479c, wine #a8324e, brown #8b5e3c,
  sand #d6b98c, grey #a3a3a3`.

Animation (`AgentAvatar.tsx`, `packages/brand/src/bloub-avatar-motion.ts`):

- Render loop inside bloub caps at **80 fps** foreground / **30 fps**
  background (`AVATAR_FPS`/`BACKGROUND_AVATAR_FPS`), auto-pauses off-screen
  (`observeOnScreen`), document-hidden, or when `paused`; `prefers-reduced-motion`
  and hidden-document (`documentStillFaces`) freeze at `POSES[state]` frame.
  Per-agent `initialPhase` = FNV(seed) mapped to 0…1.4 s so agents don't sync.
- Plush body scaled `transform: scale(1.15)` (bloub plush shading/ramp via
  `tintRamp(color)`, also used for felt template cards in
  `src/renderer/src/features/agent-templates/felt-card-art.ts` — that one
  *does* use `<canvas>` 2D to rasterise share cards, not the live avatar).
- Moods: `idle|working|connecting|waiting|failed|responded|asleep` →
  plush states `idle|thinking|notify|failed|asleep` + expressions
  (working=attentif/busy, waiting=curieux, failed=triste (flat) / `failed`
  state (plush), responded=heureux, asleep=somnolent). Flat mapping:
  working `{state:idle, expression:attentif, rings:true, breathe:0.03}`,
  connecting `{swirl, attentif, rings:true}`, others breathe 0.
  Bloub plush states (`POSES`): `idle` (2.4 s loop, morph 0.45 s),
  `thinking` (2.6 s — eyes replaced by two pulsing dots), `wink` (1.6 s),
  `wide` (1.8 s), `alert` (2.4 s), `notify` (2.2 s, blue `#2496e8` dot ping),
  `exclaim`, `sleep`, `egg`, `hexagon`, `play`, `orbit` (3.4 s, arc streaks),
  `swirl` (1.3 s), `burst` (dots explode), `comet` — durations/morphs from
  the bloub patch chunk; state morphs use easeOutQuint over 0.3–0.6 s.
- Working faces cycle randomly every 700–3200 ms when `workingFaces` is on;
  activity-driven faces (`searching→curieux, browsing→wide, reading→attentif,
  running→excite, editing→fier, delegating→wink`) held 1.4 s
  (`ACTIVITY_HOLD_MS`). Hover/focus on the avatar's group triggers a random
  face from `wink / surpris / excite / attentif / curieux` (idle mood only).
  Pointer-following gaze (`followPointer`) rotates the 3D gaze toward the cursor.
- CSS breathing for photo/flat avatars: `--agent-avatar-breathe: 0.03` when
  busy+ambient-motion (`packages/ui/src/styles/primitives.css`
  `@keyframes ui-plush-breathe`: scale(1)→scale(1.012,0.978) 3.2 s ease-in-out
  infinite, blink 5.2 s, look-around 6 s — used by the CSS plush loader mascot
  `ui-plush-mascot`, a separate pure-CSS bot used in loading states).

Avatar editor (`packages/ui/src/features/agents/avatar-editor.css`,
`FirstAgentSetup.tsx`): face grid (12 seeded candidates covering all
silhouettes+expressions), shape grid, eyes grid, colour swatches (auto +
10 hues + 7 presets), plush/flat style tabs, photo upload. Seeds encode style:
`<agentId>[:<namedShape>]:face:<n>` (plush) or `:flat:<n>`.

Server/channel marks reuse the same system: server logo = plush colour from
server id hash (`serverPlushColor`), channel avatars = member-face clusters
(`packages/ui/src/features/channels/channel-avatar.css`, optical offset
−14% of size so faces sit optically centred).

### 5.5 Other floating/overlay surfaces found

- Browser picture-in-picture (`src/main/browser-picture-in-picture.ts`):
  always-on-top floating window + controls overlay view; macOS `floating` level.
- Computer-use highlight overlay (`computer-use-highlight-window.ts`):
  fullscreen transparent per-display windows drawing the cua-driver target
  rect, idle-retired after 60 s.
- Separate chat windows (detachable, minWidth 380), email/dashboard windows,
  helper windows for voice/recording surfaces (`src/renderer/helper.html`
  hosts `surface=dynamic-island|agent-dock|browser-dock|…`).
- Linux tiling desktops: compositor-sized windows, no min size
  (`src/main/linux-tiling-desktop.ts`); below 721 px the main window zooms
  out instead of reflowing to a phone layout.

---

## 6. Notable negative findings

- No `OPENBOT_*_HOST`/`PORT` public-server mode: the Team API socket is
  loopback-ephemeral; “server” reachability is outbound-Signal + WebRTC.
- No per-user `https://<userId>.…` host tunnel in current code (retired §1.7);
  `<label>.openbot.site` is published sites only.
- No Signal Protocol for team chat (§1.6); no Three.js/R3F/WebGL avatars
  (§5.4); no `opencode models` shell-out (§3.2).
- Antigravity is the only managed provider with zero system-PATH discovery.
- Bun managed runtime never auto-updates from latest (pinned by design).

## 7. Key file index

```text
src/main/index.ts, application-services.ts, main-window.ts, trusted-ipc.ts
src/main/team-api-server.ts, team-api/route-*.ts, team-api/sync-hub.ts
src/main/team-webrtc-host-peer.ts, team-webrtc-host-gateway.ts, team-webrtc-client-transport.ts
src/main/host-service.ts, team-store.ts, host-signal-home.ts, central-auth-manager.ts
src/main/account-service-access.ts, content-security-policy.ts, listen-loopback.ts
src/main/server-mode.ts, server-safe-mode.ts, local-server-child.ts, local-servers/*
src/main/provider-runtime-manager.ts, provider-runtime-descriptors.ts,
  provider-runtime-releases.ts, native-provider-runtime.ts, hermes-installer.ts,
  acp-registry*.ts, provider-detection.ts, model-server-probe.ts, model-reasoning-probe.ts
src/main/dynamic-island-window.ts, agent-dock-window.ts, background-tray.ts,
  browser-dock-overlay.ts, mac-panel-activation.ts, linux-wayland-output.ts
src/backend/cli.ts                         (resolution, discovery, version gates)
src/backend/provider-drivers.ts            (driver table: argv, clients, catalog hooks)
src/backend/agent/model-catalog.ts, provider-models.ts, codex-api-models.ts, codex-model-source.ts
src/backend/app-server-client.ts, claude-client.ts, pi-client.ts, pi-rpc.ts,
  muse-client.ts, muse-protocol.ts, grok-client.ts, cline-free-models.ts
src/backend/acp-client.ts, acp-configuration.ts, acp-flavor*.ts, acp-agent-scan.ts,
  custom-acp-agents-client.ts, opencode-config.ts, opencode-usage.ts
src/backend/agent-service.ts, agent/drain-scheduler.ts, agent/thread-lifecycle.ts,
  agent/turn-lifecycle.ts, agent/context-compaction.ts, agent/tool-catalog.ts,
  agent/openbot-tool-router.ts, agent/handoff-history.ts
src/backend/mailbox-store.ts, agent-store.ts, channel-service.ts, channel-store.ts,
  workspace-paths.ts, process-confinement.ts
src/backend/openbot-database.ts, openbot-database-schema.ts,
  migrations/0008-baseline.ts … 0077-*.ts, database/*
src/backend/agent-data/*                   (agents' shared agent-data.db host)
packages/contracts/src/agent-providers.ts  (18 providers, descriptors)
packages/contracts/src/team-protocol/*     (v1…v10 codecs, current.ts registry)
packages/contracts/src/ipc-provider-detection.ts, signal-protocol/*
packages/team-client/src/dynamic-island-*.ts
packages/ui/src/features/dynamic-island/*, features/agent-dock/*, features/agents/AgentAvatar.tsx
packages/brand/src/bloub-avatar.ts, bloub-avatar-motion.ts, tokens*.css
remote/api/src/*                           (Signal service)
apps/auth-api/src/server/*, migrations/0005_team_tunnels.sql, 0012_remote_control_plane.sql
native-runtime.lock.json, provider-runtime-blocklist.json, scripts/agent-runtime-lock.ts
docs/architecture/{structure,team-api,providers,servers,channels-and-messaging,agents,watch-relay,sync}.md
docs/{self-hosted-server,self-hosting,hosted-servers,remote-session-deployment}.md
```
