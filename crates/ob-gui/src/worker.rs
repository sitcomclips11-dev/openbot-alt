//! Daemon comms for the LVGL GUI: reqwest client, the ~0.9 s poll thread
//! and fire-and-report action threads. Everything crosses back to the UI
//! thread as `WorkerMsg` on an mpsc channel (LVGL is single-threaded; the
//! poll/action threads never touch widgets).

use ob_core::protocol::*;
use serde_json::{json, Value};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct SeatInfo {
    pub id: String,
    pub name: String,
    pub color: String,
    pub shape: String,
    pub expr: String,
    pub mood: String,
    pub last_text: String,
    pub last_ts: i64,
}

#[derive(Clone, Default)]
pub struct PollData {
    pub daemon_ok: bool,
    pub agents: Vec<Value>,
    pub harnesses: Vec<Value>,
    pub models: Vec<Value>,
    pub messages: Vec<Value>,
    pub notch: Value,
    pub tunnels: Value,
    pub stt_status: Value,
    pub stt_models: Value,
    pub tts_engines: Vec<Value>,
    pub settings: Value,
    pub files: Vec<Value>,
    pub selected_id: String,
    pub sel_name: String,
    pub sel_harness: String,
    pub sel_model: String,
    pub sel_shape: String,
    pub sel_expr: String,
    pub sel_color: String,
    pub sel_workspace: String,
    pub mood: String,
    pub tunnel_url: String,
    pub cf_url: String,
    pub ts_url: String,
    pub ts_connected: bool,
    pub cf_running: bool,
    pub user_id: String,
    pub domain: String,
    pub seats: Vec<SeatInfo>,
    /// (agent_id, name, user_count, assistant_count)
    pub usage: Vec<(String, String, i32, i32)>,
    pub voice_on: bool,
    pub mic_partial: String,
    pub base: String,
}

pub enum WorkerMsg {
    Poll(Box<PollData>),
    /// Status-line flash (any background completion).
    Flash(String),
    /// Pairing code/payload fetched (QR rendered by LVGL qrcode widget).
    PairReady { code: String, payload: String },
    /// Attach-file result to append to the composer draft.
    ComposerAppend(String),
    /// Agent created: carries its id so the UI selects it.
    AgentCreated(String),
}

// ---------- HTTP client (selected server) ----------

pub struct Client {
    pub base: String,
    pub token: String,
    pub http: reqwest::Client,
}

impl Client {
    pub fn token_file() -> std::path::PathBuf { ob_core::data_dir().join("gui-token.txt") }
    pub fn load_token() -> String { std::fs::read_to_string(Self::token_file()).unwrap_or_default().trim().to_string() }
    pub fn save_token(t: &str) {
        let _ = std::fs::create_dir_all(ob_core::data_dir());
        let _ = std::fs::write(Self::token_file(), t);
    }
    pub async fn get(&self, path: &str) -> Option<Value> {
        self.http.get(format!("{}{path}", self.base)).bearer_auth(&self.token).send().await.ok()?.json().await.ok()
    }
    pub async fn post(&self, path: &str, body: Value) -> Option<Value> {
        self.http.post(format!("{}{path}", self.base)).bearer_auth(&self.token).json(&body).send().await.ok()?.json().await.ok()
    }
    pub async fn post_raw_auth(&self, path: &str, body: Value) -> Option<Vec<u8>> {
        let resp = self.http.post(format!("{}{path}", self.base)).bearer_auth(&self.token).json(&body).send().await.ok()?;
        if !resp.status().is_success() { return None; }
        resp.bytes().await.ok().map(|b| b.to_vec())
    }
    pub async fn post_raw(&self, path: &str, body: Value) -> Option<Value> {
        self.http.post(format!("{}{path}", self.base)).json(&body).send().await.ok()?.json().await.ok()
    }
    pub async fn delete(&self, path: &str) -> bool {
        self.http.delete(format!("{}{path}", self.base)).bearer_auth(&self.token).send().await.map(|r| r.status().is_success()).unwrap_or(false)
    }
    pub async fn put(&self, path: &str, body: Value) -> bool {
        self.http.put(format!("{}{path}", self.base)).bearer_auth(&self.token).json(&body).send().await.map(|r| r.status().is_success()).unwrap_or(false)
    }
}

/// Client for the currently selected server (localhost, or the Cloudflare/
/// Tailscale URL chosen in the sidebar). Every write path goes through this.
pub fn current_client() -> Client {
    let base = std::fs::read_to_string(ob_core::data_dir().join("selected-base.txt"))
        .map(|s| s.trim().to_string()).ok().filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("http://127.0.0.1:{}", DEFAULT_PORT));
    Client { base, token: Client::load_token(), http: reqwest::Client::new() }
}

fn selected_agent_id(agents: &[Value]) -> String {
    let sel = std::fs::read_to_string(ob_core::data_dir().join("selected-agent.txt")).unwrap_or_default();
    let sel = sel.trim();
    if agents.iter().any(|a| a.get("id").and_then(|i| i.as_str()) == Some(sel)) {
        sel.to_string()
    } else {
        agents.first().and_then(|a| a.get("id")).and_then(|i| i.as_str()).unwrap_or("").to_string()
    }
}

pub fn truncate_chars(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}...", s.chars().take(n).collect::<String>()) }
}

/// Write WAV bytes to a temp file and play via paplay/aplay if available.
pub fn play_wav(bytes: &[u8], name: &str) -> String {
    let path = std::env::temp_dir().join(name);
    if std::fs::write(&path, bytes).is_err() { return "TTS failed to write audio file".into(); }
    let played = std::process::Command::new("paplay").arg(&path).status().map(|s| s.success()).unwrap_or(false)
        || std::process::Command::new("aplay").arg(&path).status().map(|s| s.success()).unwrap_or(false);
    if played { "Playing audio".to_string() } else { format!("Audio saved to {} (no player found: paplay/aplay)", path.display()) }
}

/// Copy text to the system clipboard via wl-copy / xclip / xsel (first found).
pub fn copy_to_clipboard(text: &str) -> bool {
    use std::io::Write as _;
    for (bin, args) in [("wl-copy", vec![] as Vec<&str>), ("xclip", vec!["-selection", "clipboard"]), ("xsel", vec!["--clipboard", "--input"])] {
        let mut cmd = std::process::Command::new(bin);
        cmd.args(&args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        if let Ok(mut child) = cmd.spawn() {
            let mut stdin = child.stdin.take().unwrap();
            if stdin.write_all(text.as_bytes()).is_ok() && child.wait().map(|s| s.success()).unwrap_or(false) { return true; }
        }
    }
    false
}

pub fn derive_mood(messages: &[Value]) -> &'static str {
    let mut latest_failed = false;
    let mut any_running = false;
    let mut any_pending = false;
    let mut last_done_ts = 0i64;
    for m in messages {
        match m.get("status").and_then(|s| s.as_str()) {
            Some("failed") => latest_failed = true,
            Some("running") => any_running = true,
            Some("pending") => any_pending = true,
            Some("done") => {
                if m.get("role").and_then(|r| r.as_str()) == Some("assistant") {
                    last_done_ts = last_done_ts.max(m.get("ts").and_then(|v| v.as_i64()).unwrap_or(0));
                }
            }
            _ => {}
        }
    }
    let now = chrono::Utc::now().timestamp();
    if latest_failed { "failed" } else if any_running { "working" } else if any_pending { "waiting" }
    else if last_done_ts > 0 && now - last_done_ts < 4 { "responded" } else { "idle" }
}

// ---------- always-on mic (feature stt-live) ----------

#[derive(Default)]
pub struct MicState {
    pub listening: bool,
    pub level: f32,
    pub partial: String,
    pub thread_started: bool,
}
pub type SharedMic = Arc<std::sync::Mutex<MicState>>;

#[cfg(feature = "stt-live")]
pub fn spawn_mic_thread(mic: SharedMic) -> bool {
    use ob_stt::Transcriber;
    let (tx, rx) = std::sync::mpsc::channel::<Vec<f32>>();
    if ob_stt::download::mic::spawn_mic(tx, Default::default()).is_err() {
        tracing::warn!("desktop mic capture failed to start (no input device?)");
        return false;
    }
    let model_id = ob_core::Config::load_or_default().stt_model;
    let engine_dir = ob_stt::download::dir_for_model(&model_id);
    std::thread::spawn(move || {
        let mut seg = ob_stt::SpeechSegmenter::new(Default::default());
        let mut engine = ob_stt::CohereEngine::new(engine_dir);
        let mut acc = String::new();
        while let Ok(chunk) = rx.recv() {
            let listening = mic.lock().map(|m| m.listening).unwrap_or(false);
            if !listening { continue; }
            for ev in seg.push(&chunk) {
                match ev {
                    ob_stt::VadEvent::Level(lv, _) => {
                        if let Ok(mut m) = mic.lock() { m.level = lv; }
                    }
                    ob_stt::VadEvent::Segment(samples) => {
                        if let Ok(tr) = engine.transcribe_pcm16_16k(&samples) {
                            if !tr.text.is_empty() {
                                if !acc.is_empty() { acc.push(' '); }
                                acc.push_str(&tr.text);
                                if let Ok(mut m) = mic.lock() { m.partial = acc.clone(); }
                            }
                        }
                    }
                    ob_stt::VadEvent::Started => {}
                }
            }
        }
    });
    true
}

// ---------- daemon bootstrap + poll thread ----------

async fn ensure_daemon() -> String {
    let base = format!("http://127.0.0.1:{}", DEFAULT_PORT);
    let http = reqwest::Client::new();
    if http.get(format!("{base}/health")).send().await.map(|r| r.status().is_success()).unwrap_or(false) {
        return base;
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let sibling = exe.parent().map(|p| p.join("openbotd"));
    let bin = sibling.filter(|p| p.exists());
    let spawned = match bin {
        Some(p) => std::process::Command::new(p).spawn(),
        None => std::process::Command::new("openbotd").spawn(),
    };
    if spawned.is_ok() {
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if http.get(format!("{base}/health")).send().await.map(|r| r.status().is_success()).unwrap_or(false) { break; }
        }
    }
    base
}

fn rt_current() -> Option<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread().enable_all().build().ok()
}

/// Spawn the poll thread. It owns selection resolution, first-run agent
/// seeding, sort order, seat/usage harvesting and voice-replies speech —
/// exactly the old Slint poll loop, minus widget writes.
pub fn spawn_poll(tx: Sender<WorkerMsg>, mic: SharedMic) {
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
            Ok(r) => r,
            Err(_) => return,
        };
        rt.block_on(async move {
            let base = ensure_daemon().await;
            let mut client = Client { base: base.clone(), token: Client::load_token(), http: reqwest::Client::new() };
            if client.token.is_empty() {
                if let Some(start) = client.post_raw("/api/pair/start", json!({})).await {
                    if let Some(code) = start.get("code").and_then(|c| c.as_str()) {
                        if let Some(pr) = client.post_raw("/api/pair", json!({"code": code})).await {
                            if let Some(tok) = pr.get("token").and_then(|t| t.as_str()) {
                                client.token = tok.to_string();
                                Client::save_token(tok);
                            }
                        }
                    }
                }
            }
            let mut selected: Option<String> = None;
            let mut last_spoken_id: Option<String> = None;
            loop {
                tokio::time::sleep(Duration::from_millis(900)).await;
                if let Ok(sel_url) = std::fs::read_to_string(ob_core::data_dir().join("selected-base.txt")) {
                    let sel_url = sel_url.trim().to_string();
                    if !sel_url.is_empty() && sel_url != client.base {
                        client.base = sel_url;
                    }
                }
                let agents_resp = client.get("/api/agents").await;
                let daemon_ok = agents_resp.is_some();
                let mut agents_v = agents_resp.and_then(|v| v.as_array().cloned()).unwrap_or_default();
                if agents_v.is_empty() && daemon_ok {
                    let seeded = ob_core::bloub::seeded_profile("agent-default", None, None);
                    let a = json!({"id": "", "name": "Buddy", "instructions": "You are a helpful teammate.", "harness": "opencode",
                        "model": "", "reasoning_effort": "medium", "workspace": "", "avatar_seed": "agent-default",
                        "avatar_hue": null, "avatar_color": seeded.color, "avatar_shape": seeded.shape,
                        "avatar_expression": seeded.expression, "created_at": 0, "archived": false});
                    if let Some(created) = client.post("/api/agents", a).await { agents_v = vec![created]; }
                }
                if selected.is_none() {
                    selected = agents_v.first().and_then(|a| a.get("id")).and_then(|i| i.as_str()).map(|s| s.to_string());
                }
                let sel_file = std::fs::read_to_string(ob_core::data_dir().join("selected-agent.txt"))
                    .map(|s| s.trim().to_string()).unwrap_or_default();
                if !sel_file.is_empty() && agents_v.iter().any(|a| a.get("id").and_then(|i| i.as_str()) == Some(sel_file.as_str())) {
                    selected = Some(sel_file);
                } else if let Some(cur) = &selected.clone() {
                    if !agents_v.iter().any(|a| a.get("id").and_then(|i| i.as_str()) == Some(cur.as_str())) {
                        selected = agents_v.first().and_then(|a| a.get("id")).and_then(|i| i.as_str()).map(|s| s.to_string());
                    }
                }
                let sel = selected.clone().unwrap_or_default();
                let sel_agent = agents_v.iter().find(|a| a.get("id").and_then(|i| i.as_str()) == Some(sel.as_str())).cloned();

                let harnesses_v = client.get("/api/harnesses").await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
                let harness_of = sel_agent.as_ref().and_then(|a| a.get("harness")).and_then(|h| h.as_str()).unwrap_or("opencode").to_string();
                let models_v = client.get(&format!("/api/harnesses/{harness_of}/models")).await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
                let messages_v = if sel.is_empty() { vec![] } else { client.get(&format!("/api/agents/{sel}/messages")).await.and_then(|v| v.as_array().cloned()).unwrap_or_default() };
                let notch_v = client.get("/api/notch").await.unwrap_or(json!({}));
                let tunnel_v = client.get("/api/tunnels").await.unwrap_or(json!({}));
                let stt_v = client.get("/api/stt/status").await.unwrap_or(json!({}));
                let stt_models_v = client.get("/api/stt/models").await.unwrap_or(json!({}));
                let tts_engines_v = client.get("/api/tts/engines").await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
                let settings_v = client.get("/api/settings").await.unwrap_or(json!({}));

                let mood_name = derive_mood(&messages_v);
                let mood_name = if !settings_v.get("notify_task_replies").and_then(|v| v.as_bool()).unwrap_or(true) && mood_name == "responded" { "idle" } else { mood_name };

                // seats + usage (all agents, capped at 8 like the old dock)
                let mut seats: Vec<SeatInfo> = Vec::new();
                let mut usage: Vec<(String, String, i32, i32)> = Vec::new();
                for a in agents_v.iter().take(8) {
                    let aid = a.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let aname = a.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let amsgs = client.get(&format!("/api/agents/{aid}/messages")).await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
                    let amood = derive_mood(&amsgs);
                    usage.push((aid.clone(), aname.clone(),
                        amsgs.iter().filter(|m| m.get("role").and_then(|r| r.as_str()) == Some("user")).count() as i32,
                        amsgs.iter().filter(|m| m.get("role").and_then(|r| r.as_str()) == Some("assistant")).count() as i32));
                    seats.push(SeatInfo {
                        id: aid, name: aname,
                        color: a.get("avatar_color").and_then(|v| v.as_str()).unwrap_or("#3b93f0").to_string(),
                        shape: a.get("avatar_shape").and_then(|v| v.as_str()).unwrap_or("cercle").to_string(),
                        expr: a.get("avatar_expression").and_then(|v| v.as_str()).unwrap_or("neutre").to_string(),
                        mood: amood.to_string(),
                        last_text: amsgs.last().map(|m| m.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string()).unwrap_or_default(),
                        last_ts: amsgs.last().and_then(|m| m.get("ts")).and_then(|v| v.as_i64()).unwrap_or(0),
                    });
                }

                // sort chats per Settings (unread groups first / recent / manual)
                let sort_mode = settings_v.get("sort_chats").and_then(|v| v.as_str()).unwrap_or("unread").to_string();
                let mut agents_sorted = agents_v.clone();
                {
                    let mood_rank = |m: &str| match m { "failed" => 0, "waiting" => 1, "working" => 2, "responded" => 3, _ => 4 };
                    let mood_by_id: std::collections::HashMap<&str, &str> = seats.iter().map(|s| (s.id.as_str(), s.mood.as_str())).collect();
                    let preview_by_id: std::collections::HashMap<&str, &str> = seats.iter().map(|s| (s.id.as_str(), s.last_text.as_str())).collect();
                    if sort_mode == "unread" {
                        agents_sorted.sort_by_key(|a| {
                            let aid = a.get("id").and_then(|v| v.as_str()).unwrap_or("");
                            mood_rank(mood_by_id.get(aid).copied().unwrap_or("idle"))
                        });
                    } else if sort_mode == "recent" {
                        agents_sorted.sort_by_key(|a| {
                            let aid = a.get("id").and_then(|v| v.as_str()).unwrap_or("");
                            if preview_by_id.get(aid).map(|s| !s.trim().is_empty()).unwrap_or(false) { 0 } else { 1 }
                        });
                    }
                }

                let files_v = if sel.is_empty() { vec![] } else { client.get(&format!("/api/agents/{sel}/files")).await.and_then(|v| v.as_array().cloned()).unwrap_or_default() };
                let voice_on = std::fs::read_to_string(ob_core::data_dir().join("voice-replies.txt")).map(|s| s.trim() == "on").unwrap_or(false);
                // voice-replies: speak newly-arrived assistant messages
                {
                    let last_asst = messages_v.iter().rev().find(|m| m.get("role").and_then(|r| r.as_str()) == Some("assistant"));
                    if let Some(lm) = last_asst {
                        let lid = lm.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        if !lid.is_empty() {
                            if last_spoken_id.is_none() { last_spoken_id = Some(lid); }
                            else if last_spoken_id.as_deref() != Some(lid.as_str()) {
                                last_spoken_id = Some(lid);
                                if voice_on {
                                    let text_speak = truncate_chars(lm.get("text").and_then(|v| v.as_str()).unwrap_or(""), 600);
                                    let engine_s = settings_v.get("tts_engine").and_then(|v| v.as_str()).unwrap_or("kokoro").to_string();
                                    let voice_s = settings_v.get("tts_voice").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                    let speed_s = settings_v.get("tts_speed").and_then(|v| v.as_f64()).unwrap_or(1.0);
                                    let client_s = Client { base: client.base.clone(), token: client.token.clone(), http: reqwest::Client::new() };
                                    tokio::spawn(async move {
                                        if let Some(bytes) = client_s.post_raw_auth("/api/tts/speak", json!({"engine": engine_s, "voice": voice_s, "speed": speed_s, "text": text_speak})).await {
                                            let _ = tokio::task::spawn_blocking(move || { let _ = play_wav(&bytes, "openbot-voice-reply.wav"); }).await;
                                        }
                                    });
                                }
                            }
                        }
                    }
                }

                #[cfg(feature = "stt-live")]
                let mic_partial = mic.lock().map(|m| m.partial.clone()).unwrap_or_default();
                #[cfg(not(feature = "stt-live"))]
                let mic_partial = String::new();
                let _ = &mic;

                let tunnel_url = tunnel_v.get("cloudflare_public_url").and_then(|u| u.as_str())
                    .or_else(|| tunnel_v.get("tailscale_url").and_then(|u| u.as_str())).unwrap_or(&base).to_string();

                let data = PollData {
                    daemon_ok,
                    agents: agents_sorted,
                    harnesses: harnesses_v,
                    models: models_v,
                    messages: messages_v,
                    notch: notch_v,
                    tunnels: tunnel_v,
                    stt_status: stt_v,
                    stt_models: stt_models_v,
                    tts_engines: tts_engines_v,
                    settings: settings_v,
                    files: files_v,
                    selected_id: sel.clone(),
                    sel_name: sel_agent.as_ref().and_then(|a| a.get("name")).and_then(|n| n.as_str()).unwrap_or("").to_string(),
                    sel_harness: harness_of,
                    sel_model: sel_agent.as_ref().and_then(|a| a.get("model")).and_then(|m| m.as_str()).unwrap_or("").to_string(),
                    sel_shape: sel_agent.as_ref().and_then(|a| a.get("avatar_shape")).and_then(|s| s.as_str()).unwrap_or("cercle").to_string(),
                    sel_expr: sel_agent.as_ref().and_then(|a| a.get("avatar_expression")).and_then(|s| s.as_str()).unwrap_or("neutre").to_string(),
                    sel_color: sel_agent.as_ref().and_then(|a| a.get("avatar_color")).and_then(|s| s.as_str()).unwrap_or("#3b93f0").to_string(),
                    sel_workspace: sel_agent.as_ref().and_then(|a| a.get("workspace")).and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    mood: mood_name.to_string(),
                    tunnel_url,
                    cf_url: String::new(), // filled below from tunnels (kept simple: re-read)
                    ts_url: String::new(),
                    ts_connected: false,
                    cf_running: false,
                    user_id: String::new(),
                    domain: String::new(),
                    seats,
                    usage,
                    voice_on,
                    mic_partial,
                    base: base.clone(),
                };
                // fill tunnel convenience fields (moved after construction to keep the struct literal readable)
                let mut data = data;
                data.cf_url = data.tunnels.get("cloudflare_public_url").and_then(|u| u.as_str()).unwrap_or("").to_string();
                data.ts_url = data.tunnels.get("tailscale_url").and_then(|u| u.as_str()).unwrap_or("").to_string();
                data.ts_connected = data.tunnels.get("tailscale_connected").and_then(|v| v.as_bool()).unwrap_or(false);
                data.cf_running = data.tunnels.get("cloudflare_running").and_then(|v| v.as_bool()).unwrap_or(false);
                data.user_id = data.settings.get("user_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                data.domain = data.settings.get("tunnel_domain").and_then(|v| v.as_str()).unwrap_or("bot.yellod.dpdns.org").to_string();
                if tx.send(WorkerMsg::Poll(Box::new(data))).is_err() { return; }
            }
        });
    });
}

// ---------- action threads (fire-and-report) ----------

fn spawn_rt<F>(f: F)
where
    F: FnOnce() + Send + 'static,
{
    std::thread::spawn(f);
}

/// POST (or GET for /models paths) with a status flash — the old spawn_action.
pub fn spawn_action(tx: Sender<WorkerMsg>, path: String, body: Option<Value>, label: String) {
    spawn_rt(move || {
        let Some(rt) = rt_current() else { return };
        rt.block_on(async move {
            let client = current_client();
            let ok = if path.contains("/models") { client.get(&path).await.is_some() }
                else if let Some(b) = body { client.post(&path, b).await.is_some() }
                else { true };
            let msg = if ok { format!("{label} done") } else { format!("{label} failed - daemon unreachable? ({})", client.base) };
            let _ = tx.send(WorkerMsg::Flash(msg));
        });
    });
}

pub fn spawn_send_message(tx: Sender<WorkerMsg>, text: String) {
    spawn_rt(move || {
        let Some(rt) = rt_current() else { return };
        rt.block_on(async move {
            let client = current_client();
            let agents = client.get("/api/agents").await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
            let target = selected_agent_id(&agents);
            if !target.is_empty() && !text.is_empty() {
                let _ = client.post(&format!("/api/agents/{target}/messages"), json!({"text": text})).await;
            }
            let _ = tx;
        });
    });
}

/// PUT one field on the selected agent (shape/color/expression/harness/model).
pub fn spawn_put_agent_field(tx: Sender<WorkerMsg>, field: &'static str, value: Value) {
    spawn_rt(move || {
        let Some(rt) = rt_current() else { return };
        rt.block_on(async move {
            let client = current_client();
            let agents = client.get("/api/agents").await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
            let target = selected_agent_id(&agents);
            if !target.is_empty() {
                let _ = client.put(&format!("/api/agents/{target}"), json!({field: value})).await;
            }
            let _ = tx;
        });
    });
}

pub fn spawn_delete(tx: Sender<WorkerMsg>, path: String, label: String) {
    spawn_rt(move || {
        let Some(rt) = rt_current() else { return };
        rt.block_on(async move {
            let client = current_client();
            let ok = client.delete(&path).await;
            let _ = tx.send(WorkerMsg::Flash(if ok { format!("{label} done") } else { format!("{label} failed - daemon unreachable") }));
        });
    });
}

pub fn spawn_retry(tx: Sender<WorkerMsg>, agent_id: String, msg_id: String) {
    spawn_rt(move || {
        let Some(rt) = rt_current() else { return };
        rt.block_on(async move {
            let client = current_client();
            let target = if agent_id.is_empty() {
                let agents = client.get("/api/agents").await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
                selected_agent_id(&agents)
            } else { agent_id };
            let ok = client.post(&format!("/api/agents/{target}/messages/{msg_id}/retry"), json!({})).await.is_some();
            let _ = tx.send(WorkerMsg::Flash(if ok { "Message re-queued".into() } else { "Retry failed - daemon unreachable".into() }));
        });
    });
}

pub fn spawn_create_agent(
    tx: Sender<WorkerMsg>,
    name: String, harness: String, model: String, instructions: String, color_hex: String, shape: String,
) {
    spawn_rt(move || {
        let Some(rt) = rt_current() else { return };
        rt.block_on(async move {
            let client = current_client();
            let seed = format!("agent-{}-{}", name.to_lowercase().replace(' ', "-"), chrono::Utc::now().timestamp());
            let seeded = ob_core::bloub::seeded_profile(&seed, None, Some(&color_hex));
            let shape_final = if shape.is_empty() { seeded.shape.clone() } else { shape.clone() };
            let a = json!({"id": "", "name": name, "instructions": instructions, "harness": harness,
                "model": model, "reasoning_effort": "medium", "workspace": "", "avatar_seed": seed,
                "avatar_hue": null, "avatar_color": color_hex, "avatar_shape": shape_final,
                "avatar_expression": seeded.expression, "created_at": 0, "archived": false});
            match client.post("/api/agents", a).await {
                Some(created) => {
                    let id = created.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if !id.is_empty() {
                        let _ = std::fs::create_dir_all(ob_core::data_dir());
                        let _ = std::fs::write(ob_core::data_dir().join("selected-agent.txt"), &id);
                    }
                    let _ = tx.send(WorkerMsg::Flash(format!("Agent '{name}' created")));
                    let _ = tx.send(WorkerMsg::AgentCreated(id));
                }
                None => { let _ = tx.send(WorkerMsg::Flash("Could not create agent - daemon unreachable".into())); }
            }
        });
    });
}

pub fn spawn_pair(tx: Sender<WorkerMsg>) {
    spawn_rt(move || {
        let Some(rt) = rt_current() else { return };
        rt.block_on(async move {
            let client = current_client();
            match client.post_raw("/api/pair/start", json!({})).await {
                Some(start) => {
                    let code = start.get("code").and_then(|c| c.as_str()).unwrap_or("").to_string();
                    let payload = start.get("qr_payload").and_then(|c| c.as_str()).unwrap_or("").to_string();
                    let _ = tx.send(WorkerMsg::PairReady { code, payload });
                }
                None => { let _ = tx.send(WorkerMsg::Flash("Pairing request failed - daemon unreachable".into())); }
            }
        });
    });
}

pub fn spawn_speak(tx: Sender<WorkerMsg>, engine: String, voice: String, speed: f64, text: String) {
    spawn_rt(move || {
        let Some(rt) = rt_current() else { return };
        rt.block_on(async move {
            let client = current_client();
            let resp = client.post_raw_auth("/api/tts/speak", json!({
                "engine": engine, "voice": voice, "speed": speed, "text": text
            })).await;
            let msg = match resp {
                Some(bytes) if bytes.len() > 44 => play_wav(&bytes, "openbot-speak.wav"),
                _ => "TTS failed - engine/model not ready (see Settings Voice)".to_string(),
            };
            let _ = tx.send(WorkerMsg::Flash(msg));
        });
    });
}

pub fn spawn_copy(tx: Sender<WorkerMsg>, text: String) {
    spawn_rt(move || {
        let ok = copy_to_clipboard(&text);
        let _ = tx.send(WorkerMsg::Flash(if ok { "Copied to clipboard".into() } else { "No clipboard tool found (install wl-clipboard or xclip)".into() }));
    });
}

pub fn spawn_startup(tx: Sender<WorkerMsg>, on: bool) {
    spawn_rt(move || {
        let exe = std::env::current_exe().unwrap_or_default();
        let dir = ob_core::config_dir().join("autostart");
        let file = dir.join("openbot-gui.desktop");
        let ok = if on {
            std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&file,
                format!("[Desktop Entry]\nType=Application\nName=OpenBot Alt\nComment=OpenBot Alt desktop GUI\nExec={}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n", exe.display())).is_ok()
        } else {
            let _ = std::fs::remove_file(&file);
            !file.exists()
        };
        let _ = tx.send(WorkerMsg::Flash(if ok {
            if on { "Launch at startup enabled".into() } else { "Launch at startup disabled".into() }
        } else { "Startup toggle failed (cannot write autostart file)".into() }));
    });
}

pub fn spawn_check_all(tx: Sender<WorkerMsg>) {
    spawn_rt(move || {
        let Some(rt) = rt_current() else { return };
        rt.block_on(async move {
            let client = current_client();
            let harnesses = client.get("/api/harnesses").await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
            let mut checked = 0;
            let mut available: Vec<String> = Vec::new();
            for h in &harnesses {
                if h.get("installed").and_then(|v| v.as_bool()).unwrap_or(false) {
                    if let Some(id) = h.get("id").and_then(|v| v.as_str()) {
                        checked += 1;
                        if let Some(info) = client.post(&format!("/api/harnesses/{id}/check-update"), json!({})).await {
                            if info.get("update_available").and_then(|v| v.as_bool()).unwrap_or(false) {
                                available.push(id.to_string());
                            }
                        }
                    }
                }
            }
            let msg = if available.is_empty() {
                format!("All {checked} installed harness(es) up to date")
            } else {
                format!("Updates available: {} (download from Providers)", available.join(", "))
            };
            let _ = tx.send(WorkerMsg::Flash(msg));
        });
    });
}

pub fn spawn_attach(tx: Sender<WorkerMsg>) {
    spawn_rt(move || {
        let picker = if std::process::Command::new("zenity").arg("--version").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().map(|s| s.success()).unwrap_or(false) {
            Some(("zenity", vec!["--file-selection", "--title=Attach file"]))
        } else if std::process::Command::new("kdialog").arg("--version").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().map(|s| s.success()).unwrap_or(false) {
            Some(("kdialog", vec!["--getopenfilename", "."]))
        } else { None };
        match picker {
            Some((bin, args)) => {
                match std::process::Command::new(bin).args(&args).output() {
                    Ok(out) if out.status.success() => {
                        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
                        if !path.is_empty() {
                            let _ = tx.send(WorkerMsg::ComposerAppend(path));
                        }
                    }
                    _ => { let _ = tx.send(WorkerMsg::Flash("File picker cancelled".into())); }
                }
            }
            None => { let _ = tx.send(WorkerMsg::Flash("No file picker found (install zenity or kdialog)".into())); }
        }
    });
}

pub fn spawn_open_file(tx: Sender<WorkerMsg>, name: String) {
    spawn_rt(move || {
        if name.contains('/') || name.contains('\\') || name.contains("..") {
            let _ = tx.send(WorkerMsg::Flash("Invalid file name".into()));
            return;
        }
        let Some(rt) = rt_current() else { return };
        rt.block_on(async move {
            let client = current_client();
            let agents = client.get("/api/agents").await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
            let sel = selected_agent_id(&agents);
            let ws = agents.iter().find(|a| a.get("id").and_then(|i| i.as_str()) == Some(sel.as_str()))
                .and_then(|a| a.get("workspace")).and_then(|v| v.as_str()).unwrap_or("").to_string();
            if ws.is_empty() {
                let _ = tx.send(WorkerMsg::Flash("No workspace for selected agent".into()));
            } else {
                let path = format!("{ws}/{name}");
                let _ = std::process::Command::new("xdg-open").arg(&path).spawn()
                    .or_else(|_| std::process::Command::new("open").arg(&path).spawn());
            }
        });
    });
}

pub fn spawn_open_url(url: String) {
    spawn_rt(move || {
        let _ = std::process::Command::new("xdg-open").arg(&url).spawn()
            .or_else(|_| std::process::Command::new("open").arg(&url).spawn());
    });
}

pub fn spawn_tailscale_setup() {
    spawn_rt(move || {
        let _ = std::process::Command::new("xdg-open").arg("https://login.tailscale.com/").status().map(|s| s.success()).unwrap_or(false)
            || std::process::Command::new("open").arg("https://login.tailscale.com/").status().map(|s| s.success()).unwrap_or(false);
    });
}

/// Persist server selection (sidebar switcher) — file polled by poll thread.
pub fn persist_selected_base(url: &str) {
    let _ = std::fs::create_dir_all(ob_core::data_dir());
    let _ = std::fs::write(ob_core::data_dir().join("selected-base.txt"), url);
}

pub fn persist_selected_agent(id: &str) {
    let _ = std::fs::create_dir_all(ob_core::data_dir());
    let _ = std::fs::write(ob_core::data_dir().join("selected-agent.txt"), id);
}

pub fn toggle_voice_replies_file() -> bool {
    let f = ob_core::data_dir().join("voice-replies.txt");
    let on = std::fs::read_to_string(&f).map(|s| s.trim() == "on").unwrap_or(false);
    let _ = std::fs::create_dir_all(ob_core::data_dir());
    let _ = std::fs::write(&f, if on { "off" } else { "on" });
    !on
}
