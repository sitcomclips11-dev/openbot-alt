# OpenBot-Alt — Rust stack research (2026)

**Date:** 2026-12-13 · **Scope:** desktop daemon + GUI (Linux/Windows, x86_64), phone
(Kotlin/Android) client, local ASR. Versions below were checked against crates.io /
Maven Central / upstream docs on this date — pin them, don't float `*`.

## TL;DR recommendation

| Concern | Choice | Pin |
|---|---|---|
| GUI | `slint` + `slint-build` (winit backend) | **1.19.1** (latest stable, MSRV 1.95) |
| Tray (in GUI process) | Slint built-in `SystemTrayIcon` (1.17+) — see §1.4 | included, feature `system-tray` on by default |
| Tray (headless daemon) | `tray-icon` 0.28.0 (`ksni` feature) + `muda` 0.22.2 re-exported as `tray_icon::menu` | see §1.4 |
| CLI modes | `clap` derive | 4.6.10 |
| Async runtime | `tokio` (`full,process`) | 1.54.2 (1.53.x is LTS) |
| HTTP/WS server | `axum` (`ws`) + `futures-util` split | axum **0.8.9**, futures-util 0.3.34 |
| ONNX (desktop) | `ort` = ONNX Runtime **1.31.0** | **2.0.0-rc.15** (exact `=`, still pre-2.0) |
| ONNX (Android) | `com.microsoft.onnxruntime:onnxruntime-android` | **1.31.1** (latest 1.32.0 — align after testing, §4.3) |
| Storage | `rusqlite` (`bundled`), SQLite 3.55 in 0.44 | **0.44.0** (see sqlx conflict, §5.1) |
| — rejected | `sled` 0.34.7 (beta since 2021) | do not start new work on it |
| Config dirs | `directories` `ProjectDirs` | 6.0.0 |
| Config format | TOML (`toml` 1.2.x, serde) — not YAML | serde 1.0.230, serde_json 1.0.157 |
| Single-instance | `fs2` 0.4.3 file lock (or std `File::try_lock`, Rust ≥1.89) per *role* | §1.5 |
| IPC daemon↔GUI | `interprocess` 2.4.11 (Unix socket / named pipe) | §1.5 |
| QR pairing | `qrcode` 0.15.0 → PNG via `image` 0.25.10 | §3.3 |
| Tunnel supervision | spawn `cloudflared` / `tailscale` CLIs via `tokio::process`, `which` 8.0.7 for discovery | §2 |
| Binary find | `which` 8.0.7 | |
| Errors/log | `anyhow` 1.0.105 / `thiserror` 2.0.21, `tracing` 0.1.44 + `tracing-subscriber` 0.3.23 | |

Two findings change the naive plan and are worth stating up front:

1. **Slint grew a built-in tray** (`SystemTrayIcon`, 1.17, polished through 1.19).
   For the GUI process you no longer need `tray-icon`+`muda` at all; keep those
   only for the headless daemon (§1.4).
2. **`ort` is still 2.0 release-candidates.** rc.15 is production-used, but the
   API broke as recently as rc.14 (explicit `Environment`). Pin exactly (§4).

---

## 0. Process shape: one binary, three modes

```text
openbot-alt [--daemon|--headless] [--gui]     (clap derive, clap 4.6.10)

  (default / --daemon)   Daemon in-process: tokio runtime on a std thread,
                         Slint+tray on the main thread. Closing the window
                         hides to tray; tray Quit stops everything.
  --headless             Tokio only. No Slint init, no display needed.
                         Optional tray via tray-icon/ksni (§1.4).
  --gui                  GUI-only frontend to an already-running daemon.
                         Signals the running GUI (or spawns nothing) and exits.
```

Rules that make this work:

- **Slint owns the main thread.** `slint::run_event_loop()` blocks; create
  windows/components before it, and only ever touch Slint objects from that
  thread. Daemon→UI updates go through `Weak::upgrade()` +
  `slint::invoke_from_event_loop(...)` or a `tokio::sync::mpsc` drained by a
  `Timer` in Rust-side code on the UI thread. Never call setters from tokio
  workers directly.
- **Tokio lives on a background thread** (`std::thread` + `Runtime::new()`,
  or build the runtime in `main` and `spawn` tasks before entering the event
  loop). Blocking work (ONNX, rusqlite, `tailscale status`) must go through
  `spawn_blocking`, never on async workers (§3, §4).
- **Headless must not initialise Slint at all** — no backend selection, no
  event loop. Gate all `slint` code behind the mode branch (and a Cargo
  `gui` feature so a pure-headless build doesn't pull Slint/GTK at all).
- Graceful shutdown: one `tokio::sync::watch`/broadcast "shutdown" signal;
  axum `with_graceful_shutdown`, child supervisors (cloudflared) killed,
  DB flushed/closed, then `slint::quit_event_loop()`.

### 0.1 SQLite/ONNX threading corollary

`rusqlite::Connection` is `Send` but not `Sync`; `ort::Session::run` takes
`&mut self`. Both want a *dedicated owner thread* pattern (§4.2, §5.1), which
fits the daemon-thread model above.

---

## 1. Slint 1.19 — text, bot face, tray, single-instance

### 1.1 Version & backends

- **slint / slint-build 1.19.1** (2026-11-24, latest stable; 1.19.0 added
  project files/editions, blur/`backdrop-blur`, animated images).
  MSRV 1.95. Licence: GPL-3.0 **or** Slint royalty-free/commercial — fine for
  internal/personal use, a decision to record if ever distributing closed
  binaries.
- Desktop default backend: **winit + FemtoVG**. Alternatives: Skia, Qt,
  software renderer (CPU fallback; `Path` supported since 1.15), experimental
  WGPU/Vello (1.18+). For this app: default winit/FemtoVG, software renderer
  as automatic fallback is unnecessary complexity — just don't rely on
  GPU-only effects.
- Build: `slint-build` in `build.rs` (`slint_build::compile("ui/main.slint")`)
  or the `slint!` macro. 1.19 also supports `slint-project.json`; optional.

### 1.2 Native text rendering

Since **1.14 all renderers share Fontique + Parley** (Linebender crates) for
font discovery/layout — consistent shaping across Linux/Windows, fixed Linux
font selection. Practical points:

- System fonts are picked up automatically (discovered in background since
  1.19; text/images are pixel-aligned since 1.15 — no more 1px shimmer).
- Custom font: ship a `.ttf/.ttc/.otf` and `import "./fonts/X.ttf"` in the
  `.slint` file; then `font-family: "X";` works everywhere. Do this for the
  bot-face/status glyphs if you want identical rendering on both OSes.
- `Text`, `TextInput`, `TextEdit` are native (not HTML): `font-size`,
  `font-weight` (100–900), `font-italic`, `wrap`, `overflow: elide`,
  `horizontal-alignment`. There is no CSS rich-text flow layout — use
  layouts (`VerticalLayout`/`HorizontalLayout`) of `Text` elements, or the
  newer `StyledText` (selectable/copyable, 1.19 line) for chat transcripts.

### 1.3 The animated "3D-looking bot face"

All doable with declarative elements — no custom Rust paint code:

**Layer stack (back → front), each layer its own element:**

1. **Head plate** — `Path` ellipse (or `Rectangle{border-radius: w/2}`) filled
   with `@radial-gradient(circle, …)`.
   ⚠️ Slint radial gradients are centred on the element and (pre-1.19)
   circle-only — **you cannot offset the gradient centre**. Fake the offset
   highlight with a *separate smaller element* (layer 2), not by moving
   the gradient.
2. **Specular highlight** — small offset ellipse `Path`, fill
   `@radial-gradient(circle, #ffffffcc 0%, transparent 70%)`, positioned
   top-left. This is what sells the sphere.
3. **Rim/shadow** — same ellipse shape offset down a few px, dark
   translucent fill *behind* the plate, plus `drop-shadow-*` on the plate
   `Rectangle` (FemtoVG/Skia; don't use with the software renderer).
4. **Face screen** — inset rounded-rectangle `Path`, darker radial gradient
   (centre lighter). Parallax layer A.
5. **Eyes** — two `Rectangle{border-radius:…}` (or capsule `Path`s) whose
   `height` is blink-driven; pupils are smaller circles inside. Parallax
   layer B (moves *more* than the face screen).
6. **Mouth / level meter** — `Path` arc whose curvature is a bound property,
   driven by the audio/ASR level property from Rust.

**Parallax:** two normalized properties + animation smoothing, fed by a
`TouchArea` (`moved` callback gives `mouse-x/mouse-y`):

```slint
export component BotFace {
    in-out property <float> look-x: 0;   // -1..1
    in-out property <float> look-y: 0;
    in-out property <length> eye-h: 26px;
    in-out property <float> talk: 0;     // 0..1 audio level from Rust
    animate look-x, look-y { duration: 180ms; easing: ease-out; }
    animate eye-h { duration: 70ms; }

    touch := TouchArea {
        moved => {
            look-x = clamp((mouse-x / self.width  - 0.5) * 2, -1, 1);
            look-y = clamp((mouse-y / self.height - 0.5) * 2, -1, 1);
        }
    }
    // face screen shifts a little, pupils shift more — different gains = depth
    pupil-l := Rectangle {
        x: parent.width * 0.36 + root.look-x * 7px;
        y: parent.height * 0.42 + root.look-y * 5px;
        height: root.eye-h; /* … */
    }
}
```

Giving each layer a *different gain* (screen 2px, eyes 7px, highlight −4px
opposite) is the whole trick; `animate` on the properties gives the inertia
for free. Rust can also drive `look-x/look-y` (gaze follows the active
speaker / phone cursor position) — set them via `invoke_from_event_loop`.

**Blink:** Slint `Timer` is declarative (`interval`, `running`, `triggered`).
Two timers = blink state machine, or one Rust-side timer for *randomized*
intervals (Slint has no `rand()`; binding `interval` to a property set from
Rust every blink is the clean way):

```slint
Timer { interval: 2.8s; triggered => { root.eye-h = 2px; } }       // close
Timer { interval: 2.92s; triggered => { root.eye-h = 26px; } }     // open
```

Fine in practice; note the docs' warning — a permanently `running: true`
Timer costs wakeups even when hidden, so bind `running: root.visible-ish`
(window shown) and stop timers in tray-hidden state. Talking: bind mouth
`Path` control points to `talk` (set ~10×/s from the audio thread via
`invoke_from_event_loop`), or simply scale a mouth capsule by `talk`.

`Path` notes: use the element form (`MoveTo/LineTo/CubicTo/ArcTo/Close`
children with `viewbox-width/height`) when geometry must react to
properties (mouth, eyelids); use the `commands: "M …"` string form for
static icons. Both accept `fill`/`stroke` brushes — gradients included.

### 1.4 System tray — two sanctioned paths

**Path A (recommended for GUI mode): Slint's built-in `SystemTrayIcon`.**
Added in 1.17, hardened in 1.18/1.19 (Windows Explorer-restart re-add,
checkable menu items, `visible:false` respected at startup). Top-level
component, *not* inside a `Window`:

```slint
export component AppTray inherits SystemTrayIcon {
    icon: @image-url("tray.png");
    tooltip: "OpenBot";
    callback show-window;
    callback quit;
    Menu {
        MenuItem { title: "Show";    activated => { show-window(); } }
        MenuItem { title: "Quit";    activated => { quit(); } }
    }
}
```

Backends: **ksni on Linux/BSD** (StatusNotifierItem over D-Bus),
`Shell_NotifyIconW` on Windows, AppKit on macOS. Feature `system-tray` is
on by default in the `slint` crate; it pulls `ksni` **0.3.9**. Caveats:
tray and window instances don't share globals (wire callbacks explicitly in
Rust), icon appears only once a non-empty image + event loop exist, and
Linux panels without a StatusNotifierWatcher (stock GNOME without the
AppIndicator extension) simply show nothing — degrade gracefully.

**Path B (headless daemon, or if you need AppIndicator semantics):
`tray-icon` 0.28.0 + `muda` 0.22.2.**

- `tray-icon` re-exports muda as `tray_icon::menu` — depend on `tray-icon`
  alone and build menus with `tray_icon::menu::{Menu, MenuItem, …}`.
  (Direct `muda = "0.22"` only if you also need an in-window menu bar.)
- Linux backends (0.25+): **`ksni` feature** = GTK-free StatusNotifierItem
  (D-Bus), runs its own worker thread, registers when a watcher appears;
  **`libappindicator` feature** (default) = GTK3 + libappindicator/
  libayatana-appindicator, needs an event loop on the thread. If both
  features are on, ksni wins with a warning. For a headless daemon pick
  `ksni` and skip GTK entirely:
  `tray-icon = { version = "0.28", default-features = false, features = ["ksni"] }`
  → then `muda` is *not* pulled with GTK; menus still work via the
  dbusmenu protocol. AppIndicator build needs system packages
  (`libgtk-3-dev libappindicator3-dev` on Debian, `gtk3 libappindicator-gtk3`
  on Arch) — avoid in the default build.
- Windows: `Shell_NotifyIconW`; **an event loop must be pumping on the
  thread** that owns the icon. In GUI mode Slint/winit's loop satisfies
  this (that's how Tauri apps do it) — but if you use Path A there, you
  don't care. In headless Windows mode, run the tray on a dedicated thread
  with a Win32 message loop, or accept "no tray in headless on Windows".
- Events arrive via `tray_icon::TrayIconEvent::receiver()` /
  `muda::MenuEvent::receiver()` — poll/drain them from a thread or
  `spawn_blocking`, forward into tokio with a channel.
- GNOME reality check: no watcher = no icon, regardless of backend. The
  ksni backend at least *appears* when the panel later starts.

**Decision:** GUI process → Path A. Headless process → Path B with `ksni`
(Linux) / dedicated message-loop thread (Windows), behind `cfg` so the
default GUI build ships one less tray stack. Don't run both in one process.

### 1.5 Single-instance (per role, not global)

The mistake to avoid: one global lock, then `--gui` can't start while the
daemon runs (that's the point of `--gui`). Use **two locks**:

- `daemon.lock` — held by the daemon (default and `--headless`).
- `gui.lock` — held by the GUI process.

Implementation: `fs2` 0.4.3 (`FileExt::try_lock_exclusive`) on a file under
the runtime/data dir, or hand-rolled `File::try_lock()` (stable since
Rust 1.89; we're on 1.100). Hold the `File` for process lifetime; the OS
releases on crash — no stale-pid cleanup. The old `single-instance` crate
(0.3.3, untouched since ~2020: named mutex on Windows, abstract socket on
Linux) still works but is unmaintained; `fs2`/std lock is fewer lines.

Wake-up of the running GUI: second `--gui` launch (lock fails) writes
"show window" to the primary over IPC, then exits 0. IPC transport =
`interprocess` 2.4.11: Unix socket at `$XDG_RUNTIME_DIR/openbot-alt.sock`
on Linux, named pipe `\\.\pipe\openbot-alt…` on Windows — one crate, both
OSes. Same channel carries daemon↔GUI status (tunnel URL, pairing code,
device list) if GUI and daemon are separate processes; if they're the same
process, it's just an in-memory `mpsc` and the IPC socket only serves the
"second launch" case. Version 1 can even skip the socket: second launch
touches a `wake` file the GUI polls with a 500 ms `Timer` — ugly; use the
socket.

---

## 2. Remote access: Cloudflare Tunnel vs Tailscale

Both are *external binaries the app supervises* — there is no serious Rust
SDK for either. Budget for: binary discovery (`which` + config override +
well-known paths: `C:\Program Files\Tailscale\tailscale.exe`,
`C:\Program Files (x86)\cloudflared\cloudflared.exe`), `--version` sanity
check, spawn with piped stdout+stderr **both drained** (an undrained pipe
deadlocks the child), exponential-backoff restart, `kill_on_drop(true)`.

### 2.1 Cloudflare — three modes, pick per deployment

| | Quick tunnel | Locally-managed named | Remotely-managed (token) |
|---|---|---|---|
| Command | `cloudflared tunnel --no-autoupdate --url http://127.0.0.1:<port>` | `cloudflared tunnel --config cfg.yml run <uuid>` | `cloudflared tunnel --no-autoupdate run --token-file <file>` |
| Account/domain | none | account + `cert.pem` (`tunnel login`) | account (dashboard/API created) |
| Public name | random `*.trycloudflare.com`, **changes every restart** | your hostname, stable | your hostname, stable |
| Config lives | nowhere | local `config.yml` + `<uuid>.json` creds | in Cloudflare (dashboard/API); only token locally |
| Anyone-with-URL can reach it | yes | yes (hostname) | yes (hostname) |
| Fit | dev/demo, "share my screen now" | single user maintaining own config file | **the autonomous app mode** |

**Named tunnel + user-id subdomain (the requested shape).** Creating the
tunnel mints `<tunnel-uuid>.cfargotunnel.com`. Routing is a DNS CNAME in
*your* zone:

```text
<user-id>.your-domain.example   CNAME   <tunnel-uuid>.cfargotunnel.com   (proxied)
```

You cannot mint arbitrary `*.cfargotunnel.com` names — what you own is the
CNAME record in a zone on your account. Two ways to create it:

- One-time CLI (needs `~/.cloudflared/cert.pem` from `cloudflared tunnel login`):
  `cloudflared tunnel route dns <uuid-or-name> <user-id>.your-domain.example`
- Cloudflare API from the app (`POST /zones/{id}/dns_records`,
  `{"type":"CNAME","name":"<user-id>.…","content":"<uuid>.cfargotunnel.com","proxied":true}`),
  or dashboard. If the app should do this autonomously per user, it needs a
  scoped API token (Zone.DNS Edit for that one zone) stored in the secrets
  file — a deliberate credential to scope tightly.

**Locally-managed `config.yml`** (generate this file from the app;
hand-write the YAML — don't pull deprecated `serde_yaml` just for this):

```yaml
tunnel: <tunnel-uuid>
credentials-file: /home/<user>/.cloudflared/<tunnel-uuid>.json
ingress:
  - hostname: <user-id>.your-domain.example
    service: http://127.0.0.1:8787
  - service: http_status:404        # catch-all is mandatory
```

Credentials file created by `cloudflared tunnel create <name>`:
`{"AccountTag":"…","TunnelID":"<uuid>","TunnelSecret":"…"}` in
`~/.cloudflared/`. (The newer multi-ingress form above replaced the old
single `url:` key form still seen in blogs.)

**Remotely-managed (recommended for the app):** tunnel + ingress created in
the dashboard/API once; the app only needs the token. **Never pass it as
`--token <value>`** — it lands in the process list (`ps`, service files,
shell history). Since cloudflared 2025.4.0 (and `service install` writes it
this way since 2026.7.x): keep the token in a `0600` file in the config dir
and run `… run --token-file <config-dir>/cloudflare.token`, or set env
`TUNNEL_TOKEN_FILE`. `TUNNEL_TOKEN` env also works but spreads wider.

**Detecting "ready" / the URL in Rust:**

- *Quick:* cloudflared prints the URL to stderr (banner box). Read lines
  from **both** streams, buffer across chunk boundaries, regex
  `https://[a-z0-9-]+\.trycloudflare\.com` — and **exclude
  `api.trycloudflare.com`** (the provisioning host appears in logs/errors
  and is not your tunnel). Take the last match. Then wait a couple of
  seconds before probing it: a fresh hostname that gets queried too early
  can be negatively cached by resolvers (observed 1800 s negative TTL on
  trycloudflare.com). Health-probe `GET <url>/healthz` until 200.
- *Named (either kind):* the URL is known in advance — no scraping.
  Readiness = log line containing `Registered tunnel connection`
  **and/or** polling `https://<hostname>/healthz` from the app (with the
  startup delay above). Also `cloudflared tunnel list` exists but spawning
  a second CLI per check is wasteful; logs + HTTP probe suffice.
- Supervision: restart on exit with backoff (1s→60s cap + jitter), reset
  backoff after a successful registration/probe. On Windows, tokio's
  `kill_on_drop` kills the direct child; orphaned grandchildren are not a
  concern here (cloudflared doesn't daemonize when run in foreground).

### 2.2 Tailscale — `serve` vs `funnel` vs direct

| | `tailscale serve` | `tailscale funnel` | Direct bind (no serve) |
|---|---|---|---|
| Reachable from | tailnet devices only | **public internet** | tailnet devices only |
| Name | `https://<host>.<tailnet>.ts.net` | same, public | MagicDNS `<host>.<tailnet>.ts.net` or `100.x.y.z` |
| TLS | real certs, auto (needs HTTPS certs enabled in admin console) | real certs, same | none (plaintext `ws://`) |
| Identity headers | `Tailscale-User-Login/-Name` | none | none |
| Ports | any (you choose `--https`) | **443, 8443, 10000 only**, bandwidth-limited | your app's port |
| Policy gate | HTTPS certs on | + `funnel` nodeAttr for your user | Tailscale up |

**Recommendation for phone↔PC private access: `serve`, with direct-bind as
the zero-config fallback.**

1. **Best default:** both devices on the same tailnet; app runs
   `tailscale serve --bg --https=443 http://127.0.0.1:<port>` once (idempotent:
   check `tailscale serve status --json` first). Phone connects
   `wss://<magicdns-name>` — valid TLS, no app-side cert code, ACLs apply.
   `--bg` matters: without it serve runs in the foreground and your child
   process *is* the server. Since Tailscale 1.52 the flags are
   `serve [--bg] [--https=<port>|--http=<port>|--set-path=<p>] <target>`;
   verify against `tailscale serve --help` at runtime rather than assuming
   an old blog's syntax. Config persists in `tailscaled` across reboots —
   re-running the same command is a no-op in effect.
   One-time manual prerequisite: enable HTTPS certificates + MagicDNS in
   the Tailscale admin console (the CLI will prompt with a URL if not).
2. **Fallback (no serve config / intranet-only):** bind the axum server to
   the Tailscale IPv4 (from `status --json`, §2.3) and have the phone use
   `ws://100.x.y.z:<port>` or the MagicDNS short name. WireGuard encrypts
   transport between tailnet devices, so plaintext app protocol is
   acceptable *inside* the tailnet — but the pairing token is still
   mandatory (a tailnet is a network, not an authorization decision for
   your app), and never bind `0.0.0.0` expecting "Tailscale-only": that
   also exposes the LAN. Bind the specific address.
3. **`funnel` only when the phone cannot join the tailnet** (e.g. no
   Tailscale app allowed). It makes the service world-reachable with no
   identity headers — your token auth becomes the *only* gate, on a
   bandwidth-limited, beta-ish relay. Prefer a named Cloudflare tunnel for
   that case; funnel is the fallback if there's no domain/account.

### 2.3 Detecting Tailscale from Rust (no SDK)

One subprocess call, parse leniently (serde, `#[serde(default)]` everywhere —
upstream warns the JSON shape can change between releases):

```rust
#[derive(serde::Deserialize)]
struct TsStatus {
    #[serde(rename = "BackendState")] backend_state: String, // Running|Stopped|NeedsLogin|…
    #[serde(rename = "MagicDNSSuffix", default)] magic_dns_suffix: Option<String>,
    #[serde(rename = "CertDomains", default)] cert_domains: Vec<String>,
    #[serde(rename = "Health", default)] health: Vec<String>,
    #[serde(rename = "Self", default)] me: Option<TsPeer>,
}
#[derive(serde::Deserialize)]
struct TsPeer {
    #[serde(rename = "DNSName", default)] dns_name: Option<String>, // trailing dot!
    #[serde(rename = "TailscaleIPs", default)] ips: Vec<String>,
    #[serde(rename = "Online", default)] online: bool,
}
```

- Run `tailscale status --json` via `tokio::process` with a ~3 s timeout.
  Exit-non-zero with no JSON = daemon down/absent → "not available"
  (distinguish from `BackendState: Stopped/NeedsLogin` which arrive as
  valid JSON with exit 0).
- Usable when `BackendState == "Running"`: MagicDNS name =
  `Self.DNSName` trimmed of the trailing `.`; IPv4 = first entry of
  `TailscaleIPs` in `100.64.0.0/10`; `CertDomains` non-empty ⇒ `serve` HTTPS
  will work without prompting. `Health` non-empty explains weirdness —
  surface it in the GUI status.
- Poll on startup + every 30–60 s (cheap), and before enabling serve/bind
  features. Never block daemon startup on Tailscale being present.

---

## 3. axum + tokio WebSocket server for the phone client

### 3.1 Versions & shape

`axum` **0.8.9** with features `["ws"]` (0.9 exists only as breaking changes
on `main` — do not chase it), `tokio` 1.54 (`full` + `process` in the
daemon), `futures-util` 0.3 (for `StreamExt::split`), `tokio-tungstenite`
comes with axum's `ws`. Pin `axum = "=0.8.9"`-style (`~` at most).

```rust
let app = Router::new()
    .route("/healthz", get(|| async { "ok" }))
    .route("/pair", post(pair_handler))          // §3.3
    .route("/ws", any(ws_handler))               // any(): H1 GET + H2 CONNECT WS
    .with_state(state)
    .layer(TraceLayer::new_for_http());          // tower-http 0.7.1

let listener = tokio::net::TcpListener::bind(bind_addr).await?;
axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
    .with_graceful_shutdown(shutdown_signal())
    .await?;
```

Notes: `WebSocketUpgrade` on HTTP/1.1 requires GET — `any()` covers both.
In 0.8, `Message::Text` carries `Utf8Bytes` and `Message::Binary` carries
`Bytes` (not `String`/`Vec<u8>` — old blog examples won't compile).
Capture peer IP/headers in `ws_handler` *before* `on_upgrade` — afterwards
you only have the socket.

### 3.2 Auth before upgrade, then split read/write

- Extract `Authorization: Bearer <device-token>` (native phone client can
  set headers; browsers can't — if a browser preview is ever needed, accept
  a short-lived ticket via `Sec-WebSocket-Protocol` instead of `?token=`
  in the URL, which leaks into every log).
- Validate in the handler *before* `ws.on_upgrade(...)`: hash the presented
  token (SHA-256, `sha2` 0.11), compare with the stored hash in constant
  time (`subtle` 2.6). Store only hashes in rusqlite (§5), one token per
  paired device, revocable from the GUI.
- Per connection: `socket.split()` → writer task fed by a bounded
  `tokio::sync::mpsc` (capacity ~64), reader task in the handler. Server→
  phone fan-out via `tokio::sync::broadcast` for status events; per-device
  `mpsc` for directed replies. Ping/pong: axum's `WebSocket` handles
  protocol pings; add an app-level heartbeat (e.g. every 20 s send
  `{"type":"ping"}`) since phone NATs drop idle TCP silently.
- Framing: JSON text envelopes `{"type":"asr.partial","id":…,"payload":…}`
  for control/results; **binary frames for audio** with a 1-byte channel
  prefix — don't base64 audio into JSON.
- Backpressure discipline: audio ingress must never block on inference.
  Reader → bounded channel → ASR worker (§4.2). When the channel is full,
  *drop audio frames* (mark the gap), never block the reader task.
  In 0.8.9 you can also select subprotocols via
  `WebSocketUpgrade::{requested_protocols,set_selected_protocol}` if the
  phone client needs it — not required for v1.

### 3.3 Pairing: QR + short code

1. GUI (or daemon headless log) generates a pairing session: 128-bit random
   session id + 6-digit code, **expires in 3–5 min, single-use**, max ~5
   attempts then burns the session. Store session id + code hash in memory
   (or DB with expiry).
2. QR payload (UTF-8 text): a small JSON or deep link, e.g.
   `openbot://pair?v=1&host=<candidates>&code=123456&session=<id>` where
   `<candidates>` is the ordered list of reachable addresses the phone
   should try: Cloudflare hostname, Tailscale MagicDNS name, `100.x` IP,
   LAN IP. The short code is the manual-entry fallback for when the camera
   can't be used.
3. Phone `POST /pair {session, code, device_name}` → daemon checks
   expiry/attempts, mints a 32-byte random device token
   (`rand` 0.10 / `getrandom` 0.4), stores `sha256(token)` + device name +
   paired-at in rusqlite, returns the token **once** over that TLS/WireGuard
   connection. Phone stores it in Android Keystore.
4. Recommended: GUI shows "Approve new device?" — pairing row stays
   `pending` in DB until approved; headless mode auto-approves only via
   config flag. This is the difference between "anyone on the LAN who saw
   the QR" and actual consent.
5. Rendering the QR in Slint: generate the module matrix with `qrcode`
   **0.15.0** (`QrCode::new(bytes)` → render to `Luma<u8>` via `image`
   0.25.10), then `slint::Image::from_rgba8(...)` → set on an `Image`
   element property. In-memory, no temp files, crisp at any size. (A
   bool-model of `Rectangle`s also works and scales perfectly, but ~1–2k
   elements for zero benefit.)
6. Phone-side scanning (ML Kit/CameraX in Kotlin) is out of Rust scope;
   the contract is just the payload format above.

### 3.4 TLS posture

Terminate TLS at the tunnel/serve layer (`wss://` from the phone) and bind
axum to `127.0.0.1:<port>` — simplest and safest. Direct-bind mode (§2.2.2)
binds the `100.x` address with `ws://` inside WireGuard. LAN-direct
(`192.168.x`) with plaintext is the only mode to refuse by default; if it
must exist, rustls with a cert whose fingerprint is in the QR payload —
defer unless needed.

---

## 4. ONNX Runtime: `ort` on desktop, AAR on Android

### 4.1 Desktop: `ort` 2.0.0-rc.15 (ONNX Runtime 1.31.0)

- Latest is **2.0.0-rc.15** (2026-10); there is still **no stable 2.0**
  (last stable line is 1.16.x, years behind). rc.15 bundles ORT 1.31.0
  (opset 24), MSRV 1.92 — fine on our Rust 1.100.
  **Pin exactly:** `ort = { version = "=2.0.0-rc.15", features = [...] }`,
  commit `Cargo.lock`.
- ⚠️ **rc.14 broke the API everyone blogs about:** the global
  `ort::init().commit()` is gone. You must build an `Environment` and pass
  it to the session builder:

```rust
let env = ort::init().build()?;                       // rc.14+
let mut encoder = ort::session::Session::builder(&env)?
    .with_optimization_level(GraphOptimizationLevel::Level3)?
    .with_intra_threads(4)?
    .commit_from_file(encoder_path)?;
let outputs = encoder.run(ort::inputs![
    "input_features" => ort::value::TensorRef::from_array_view(&features)?,
])?;
let logits = outputs["logits"].try_extract_array::<f32>()?;
```

- Features for CPU x86_64 desktop: defaults are right —
  `download-binaries` (pyke CDN prebuilt ORT 1.31; needs a TLS feature,
  `tls-native` default) + `copy-dylibs`. Do **not** enable `cuda` etc. for
  a CPU-only build: since rc.13, execution-provider features are
  compile-time gated and a mismatch *fails the build* (that's intended).
- Prebuilt-binary constraints to know: x86-64 builds require **x86-64-v3**
  (Haswell 2013+ / any Ryzen); Linux builds are Clang-built and need
  `libc++` at runtime. For shipped binaries, prefer
  **`load-dynamic`**: build without linking, ship `libonnxruntime.so/.dll`
  next to the exe, `ort::init_from(path)?.build()?` at startup. You control
  the exact runtime version, signing works normally, and no build-time
  download happens on user machines. For dev, `download-binaries` is fine.
- `api-31` is the default feature (ORT 1.31 API). `ndarray` 0.17 feature is
  on by default and is what `TensorRef::from_array_view` wants.

### 4.2 Encoder–decoder ASR threading model

- Two `Session`s (encoder, decoder-with-KV/input-embedding) or one combined
  graph — same handling either way. **Keep the `Environment` alive** while
  sessions exist; don't store sessions in globals/statics (upstream
  explicitly warns: ORT internals aren't safe that way).
- `Session::run(&mut self)` — a session is called from one thread at a time.
  Pattern: one dedicated `spawn_blocking` worker thread *owns* both
  sessions and a `std::sync::mpsc` job queue (inference request: feature
  array → `Result<String>`). The tokio side `await`s a oneshot. For a
  second concurrent stream, create a second session on the same `env`
  (sessions are cheap-ish; sharing one `&mut` is the bug).
- Greedy/beam decode is a Rust loop around decoder `run()` calls
  (feed last token + KV tensors back). Keep tensors in `ndarray`/`Vec<f32>`
  and copy outputs out (`try_extract_array`) before the next step —
  outputs borrow the session's buffers.
- Model files: ship under the data dir (`models/encoder.onnx`,
  `decoder.onnx`), verify opset ⊆ ORT 1.31's (opset 24) at load; failures
  surface as `ort::Error` — map to a GUI "model incompatible" state, don't
  panic the daemon.

### 4.3 Android (Kotlin): AAR coordinates

Maven Central, group `com.microsoft.onnxruntime`, artifact
`onnxruntime-android` (AAR, all ABIs):

```kotlin
// build.gradle.kts (module)
repositories { mavenCentral() }
dependencies {
    implementation("com.microsoft.onnxruntime:onnxruntime-android:1.31.1")
}
```

- Latest published is **1.32.0** (2026-11-13); **1.31.1** (2026-10-26) is
  the one matching desktop ORT 1.31 in `ort` rc.15. Pin the *same* ORT
  version on both platforms so a model validated on desktop behaves
  identically on phone; bump both together deliberately.
- The AAR is large (native `.so` per ABI). Use ABI splits / filter to
  `arm64-v8a` (+ `x86_64` for emulator) in the app module to keep the APK
  sane. Models go in `assets/`, copied to `filesDir` on first run (ORT
  needs real file paths), sessions created on a background thread —
  `OrtSession` is likewise not safe for concurrent `run()` from many
  threads; serialize per session, same as desktop.

---

## 5. Storage & config

### 5.1 rusqlite vs sled (and redb) — pick rusqlite

| | `rusqlite` 0.44.0 (`bundled`) | `sled` 0.34.7 | `redb` 5.0.1 |
|---|---|---|---|
| Model | SQL (SQLite 3.55 bundled) | KV, Bw-tree | KV, copy-on-write B+tree |
| Status | actively maintained, battle-tested | **beta since 2021**; stable line untouched, 1.0 alphas stalled at alpha.124 (2024-10); upstream itself says "if reliability is your primary constraint, use SQLite" | stable, actively maintained (5.0.1, 2026-12) |
| On-disk format | SQLite file format — decades stable, inspectable with `sqlite3` CLI | **unstable, manual migrations between versions** | single file; major-version migration walls (v2→v3→…) need `Database::upgrade()` |
| Query/history | joins, indexes, `ORDER BY`, FTS — exactly what device/history/session tables want | manual key design + full scans | manual key design + range scans |
| Concurrency | WAL: 1 writer, many readers | lock-free reads | MVCC, 1 writer |
| Deps | C compile at build (`bundled`) | pure Rust | pure Rust |

**Decision: rusqlite `bundled`.** The data here is relational (devices,
tokens, pairing sessions, ASR history) and must survive upgrades and be
debuggable with the `sqlite3` CLI at 2 a.m. Sled's unstable format +
stalled 1.0 is disqualifying for a store you can't regenerate; redb is the
right answer only if the schema were pure KV.

⚠️ **Version-conflict trap:** rusqlite 0.44 needs `libsqlite3-sys ^0.41`;
`sqlx` 0.9.1's SQLite driver caps at `<0.41` — both in one graph fails to
resolve (Cargo `links` rule: one sqlite3 only). This stack uses rusqlite
only, so 0.44 is fine; if anything ever drags in sqlx-sqlite, drop to
rusqlite 0.43 or upgrade sqlx. Check with `cargo tree -i libsqlite3-sys`.

Usage pattern (sync API, async app):

- One `Connection` owned by a dedicated thread (or `Arc<Mutex<Connection>>`
  with short locks — simplest at this scale), all DB calls via
  `spawn_blocking` from tokio. Size of data (devices, history rows) makes
  contention a non-issue.
- On open: `PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;
  PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;`
- Schema versioning: hand-rolled migrations keyed on `PRAGMA user_version`
  (few `ALTER TABLE` steps; no migration-framework dep needed).
- `bundled` needs a C compiler at build time on all platforms — note for
  CI images; in exchange Windows users need no system SQLite.

### 5.2 Config & data directories (`directories` 6.0.0)

`ProjectDirs::from(qualifier, organization, application)`:

| Path | Linux | Windows |
|---|---|---|
| `config_dir()` | `$XDG_CONFIG_HOME/<proj>` ≈ `~/.config/openbot-alt` | `%APPDATA%\<Org>\<App>\config` (Roaming) |
| `config_local_dir()` | same as above | `%LOCALAPPDATA%\<Org>\<App>\config` |
| `data_dir()` | `$XDG_DATA_HOME/<proj>` ≈ `~/.local/share/openbot-alt` | `%APPDATA%\…\data` |
| `data_local_dir()` | same | `%LOCALAPPDATA%\…\data` |
| `cache_dir()` | `~/.cache/<proj>` | `%LOCALAPPDATA%\…\cache` |
| `runtime_dir()` | `$XDG_RUNTIME_DIR/<proj>` | `None` → use `%LOCALAPPDATA%\…\run` |

Use `config_local_dir` / `data_local_dir` for anything machine-local
(secrets, DB, tokens, cloudflared token file) so Windows roaming-profile
sync doesn't copy your credentials between machines; Linux paths are
identical either way. Runtime dir (locks, IPC socket) → `runtime_dir()`
on Linux, `data_local_dir()/run` fallback on Windows.

### 5.3 File formats

- Main config: **TOML** (`toml` crate, serde derive) — human-editable,
  comments, no deprecated-parser problem. (`serde_yaml` 0.9.34 is
  explicitly deprecated/unmaintained upstream; `serde_json` is fine for
  machine-only files but hostile to hand-editing.)
- Secrets (device-token hashes live in DB; cloudflared token file;
  per-boot IPC secret): separate file, `0600` on Unix
  (`OpenOptionsExt::mode`), user-only ACL on Windows. Never log them;
  never put them in the TOML that users paste into bug reports.
- clap (derive) parses flags; TOML supplies defaults underneath
  (precedence: flag > env > file > default — implement explicitly, it's
  ~20 lines, no `config`/`figment` framework needed at this size).

Suggested layout:

```text
config_local_dir/
  config.toml            # non-secret settings (ports, tunnel mode, bind addr)
  secrets.toml           # 0600: cloudflare token-file path, api token if any
  cloudflared/
    token                # 0600, passed via --token-file
    config.yml           # generated, locally-managed mode only
data_local_dir/
  openbot.db             # rusqlite (WAL)
  models/                # encoder.onnx, decoder.onnx
cache_dir/  logs, downloaded binaries cache
runtime_dir/ daemon.lock, gui.lock, openbot.sock
```

---

## 6. Consolidated `Cargo.toml` (daemon+GUI binary)

```toml
[package]
name = "openbot-alt"
edition = "2021"

[features]
default = ["gui"]
gui = ["dep:slint", "dep:slint-build"]   # features are per-crate; keep simple:
                                         # slint is compiled via build.rs when gui on

[dependencies]
slint        = { version = "=1.19.1", optional = true }        # feature: system-tray (default)
clap         = { version = "4.6", features = ["derive"] }
tokio        = { version = "1.54", features = ["full", "process"] }
axum         = { version = "=0.8.9", features = ["ws"] }
tower-http   = { version = "0.7", features = ["trace"] }
futures-util = "0.3"
serde        = { version = "1.0", features = ["derive"] }
serde_json   = "1.0"
toml         = "1.2"
directories  = "6.0"
rusqlite     = { version = "=0.44.0", features = ["bundled"] }
ort          = { version = "=2.0.0-rc.15" }                      # default: download-binaries, tls-native
ndarray      = "0.17"
tray-icon    = { version = "0.28", default-features = false, features = ["ksni"] }  # headless only
interprocess = "2.4"
fs2          = "0.4"
which        = "8.0"
qrcode       = { version = "0.15", default-features = false, features = ["std"] }
image        = { version = "0.25", default-features = false, features = ["png"] }
rand         = "0.10"
getrandom    = "0.4"
sha2         = "0.11"
subtle       = "2.6"
base64       = "0.23"
anyhow       = "1.0"
thiserror    = "2.0"
tracing      = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter"] }

[build-dependencies]
slint-build  = "=1.19.1"    # only when gui feature on; gate in build.rs
```

Build-time OS deps: a C compiler (rusqlite bundled, ort download);
*only if* tray-icon AppIndicator backend is ever enabled:
`libgtk-3-dev libappindicator3-dev` (Debian) — with the `ksni` feature
selected above, nothing extra is needed on Linux.

---

## 7. Risks & open decisions

1. **Slint licence** (GPL / royalty-free / commercial) — record the choice
   before any public binary distribution.
2. **`ort` rc pin** — rc APIs have broken twice in a year; budget an
   upgrade pass per bump, keep model opset ≤ what ORT 1.31 supports.
3. **Cloudflare named tunnel needs a zone you control** for the
   `<user-id>.` subdomain; autonomous per-user CNAME creation needs a
   scoped Cloudflare API token. Decide: one hostname per install
   (recommended v1) vs per-user subdomains.
4. **Tailscale `serve` needs one-time admin-console setup** (HTTPS certs,
   MagicDNS). The app can detect (`CertDomains` empty) and link the user
   to the right page; it cannot click for them.
5. **GNOME tray absence** — on stock GNOME (no AppIndicator extension) a
   StatusNotifier icon may never appear. GUI must remain fully usable
   without a tray (window close = quit is acceptable there; don't trap
   users in an invisible app).
6. **Windows clockwork:** tray message-loop thread (headless), named-pipe
   IPC path, `cloudflared`/`tailscale` exe discovery under
   `Program Files`, and `TUNNEL_TOKEN_FILE` permissions — all divergent
   from Linux; isolate behind small `platform` modules early.
7. **rusqlite 0.44 vs sqlx** — keep sqlx-sqlite out of the graph (§5.1).

## 8. Key sources

- Slint 1.19.1 / `SystemTrayIcon` / fonts / Timer / Path / gradients —
  <https://slint.dev>, <https://docs.slint.dev/latest/docs/slint/reference/window/systemtrayicon>,
  <https://github.com/slint-ui/slint>
- tray-icon 0.28 / muda 0.22.2 / ksni 0.3.9 — crates.io +
  <https://github.com/tauri-apps/tray-icon>, <https://docs.rs/tray-icon>
- Cloudflare Tunnel — locally-managed / remotely-managed / quick tunnels,
  run parameters (`--token-file`), routing/CNAME —
  <https://developers.cloudflare.com/tunnel/>
- Tailscale Serve/Funnel/MagicDNS, `status --json` fields —
  <https://tailscale.com/docs/features/tailscale-serve>,
  <https://tailscale.com/docs/reference/tailscale-cli/serve>
- axum 0.8.9 `ws` — <https://docs.rs/axum/latest/axum/extract/ws/>,
  <https://github.com/tokio-rs/axum>
- ort 2.0.0-rc.15 (Environment change in rc.14, ORT 1.31) —
  <https://ort.pyke.io>, <https://github.com/pykeio/ort/releases>
- ONNX Runtime Android AAR — Maven Central
  `com.microsoft.onnxruntime:onnxruntime-android` (1.31.1 / 1.32.0),
  <https://onnxruntime.ai/docs/install/>
- rusqlite 0.44 / sled 0.34.7 / redb 5.0.1 — crates.io,
  <https://github.com/rusqlite/rusqlite>, <https://github.com/spacejam/sled>,
  <https://github.com/cberner/redb>
- directories 6.0.0 `ProjectDirs` — <https://docs.rs/directories>
