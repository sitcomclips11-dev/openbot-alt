//! openbotd — headless Rust daemon (OpenBot server alternative).
//!
//! Runs without any GUI (systemd service / background), serves the Slint
//! desktop GUI and the Kotlin Android client over HTTP+WS on
//! 127.0.0.1:4319 (exposed via Cloudflare Tunnel primary / Tailscale
//! secondary), orchestrates harness sessions with persistent FIFO queues,
//! checks harness updates hourly, auto-downloads the Cohere STT model on
//! first run. RAM profile: single static-ish binary, no Electron/Chromium.

use anyhow::Context;
use axum::{
    extract::{Path as AxPath, Query, State, WebSocketUpgrade},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use ob_core::harness::{HarnessRegistry, HarnessInfo};
use ob_core::protocol::*;
use ob_core::store::Store;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{broadcast, Mutex as TokioMutex};

#[derive(Clone)]
struct AppState {
    cfg: Arc<TokioMutex<ob_core::Config>>,
    store: Arc<Store>,
    registry: Arc<HarnessRegistry>,
    tx: broadcast::Sender<ServerEvent>,
    pairs: Arc<TokioMutex<HashMap<String, i64>>>, // code -> expiry ts
    workers_paused: Arc<TokioMutex<std::collections::HashSet<String>>>,
    cf_child: Arc<TokioMutex<Option<tokio::process::Child>>>,
    cf_url: Arc<TokioMutex<Option<String>>>,
    model_cache: Arc<TokioMutex<HashMap<String, Vec<ob_core::harness::ModelInfo>>>>,
}

fn now_ts() -> i64 { chrono::Utc::now().timestamp() }
fn bearer(h: &HeaderMap) -> Option<String> {
    h.get("authorization")?.to_str().ok()?.strip_prefix("Bearer ").map(|s| s.to_string())
}

async fn authed(st: &AppState, h: &HeaderMap) -> bool {
    let Some(tok) = bearer(h) else { return false };
    let hash = ob_core::store::sha256_hex(&tok);
    if st.store.token_hashes().contains(&hash) { return true; }
    let cfg = st.cfg.lock().await;
    cfg.pairing_tokens_sha256.contains(&hash)
}

async fn require_auth(st: &AppState, h: &HeaderMap) -> Result<(), StatusCode> {
    if authed(st, h).await { Ok(()) } else { Err(StatusCode::UNAUTHORIZED) }
}

// ---------- handlers ----------

async fn health() -> Json<Value> {
    Json(json!({"ok": true, "name": "openbot-alt", "protocol_version": PROTOCOL_VERSION, "version": env!("CARGO_PKG_VERSION")}))
}

async fn info(State(st): State<AppState>) -> Json<Value> {
    let cfg = st.cfg.lock().await.clone();
    Json(json!({"protocol_version": PROTOCOL_VERSION, "port": cfg.port,
        "cloudflare_public_url": cfg.cloudflare_public_url(),
        "prefer_tailscale": cfg.prefer_tailscale}))
}

async fn pair_start(State(st): State<AppState>) -> Json<PairStartResponse> {
    // 6-digit code, 5-minute expiry (openbot-style pairing)
    let code = format!("{:06}", (now_ts() as u64).wrapping_mul(2654435761) % 1_000_000);
    let mut pairs = st.pairs.lock().await;
    pairs.insert(code.clone(), now_ts() + 300);
    let cfg = st.cfg.lock().await.clone();
    let ts = ob_core::tunnel::status(&cfg).await;
    // Primary route: Cloudflare public URL; Tailscale only when preferred.
    let url = if cfg.prefer_tailscale {
        ts.tailscale_url.clone().or(ts.cloudflare_public_url.clone())
    } else {
        ts.cloudflare_public_url.clone().or(ts.tailscale_url.clone())
    }.unwrap_or_else(|| format!("http://127.0.0.1:{}", cfg.port));
    let qr = format!("openbot-alt://pair?url={url}&code={code}");
    Json(PairStartResponse { code, server_url: url, expires_at: now_ts() + 300, qr_payload: qr })
}

async fn pair(State(st): State<AppState>, Json(req): Json<PairRequest>) -> Result<Json<PairResponse>, StatusCode> {
    let mut pairs = st.pairs.lock().await;
    let exp = pairs.get(&req.code).cloned();
    match exp {
        Some(e) if e > now_ts() => { pairs.remove(&req.code); }
        _ => return Err(StatusCode::UNAUTHORIZED),
    }
    drop(pairs);
    let token = uuid::Uuid::new_v4().to_string();
    st.store.add_token_hash(ob_core::store::sha256_hex(&token)).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let cfg = st.cfg.lock().await.clone();
    let url = cfg.cloudflare_public_url().unwrap_or_else(|| format!("http://127.0.0.1:{}", cfg.port));
    Ok(Json(PairResponse { token, server_url: url, protocol_version: PROTOCOL_VERSION }))
}

async fn harnesses(State(st): State<AppState>, h: HeaderMap) -> Result<Json<Vec<HarnessInfo>>, StatusCode> {
    require_auth(&st, &h).await?;
    Ok(Json(st.registry.detect_all().await))
}

async fn harness_models(State(st): State<AppState>, h: HeaderMap, AxPath(id): AxPath<String>, Query(_q): Query<HashMap<String, String>>) -> Result<Json<Vec<ob_core::harness::ModelInfo>>, StatusCode> {
    require_auth(&st, &h).await?;
    if let Some(c) = st.model_cache.lock().await.get(&id) { return Ok(Json(c.clone())); }
    let models = st.registry.live_models(&id).await;
    st.model_cache.lock().await.insert(id, models.clone());
    Ok(Json(models))
}

async fn harness_check(State(st): State<AppState>, h: HeaderMap, AxPath(id): AxPath<String>) -> Result<Json<HarnessInfo>, StatusCode> {
    require_auth(&st, &h).await?;
    st.registry.check_update(&id).await.map(Json).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn harness_download(State(st): State<AppState>, h: HeaderMap, AxPath(id): AxPath<String>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    require_auth(&st, &h).await.map_err(|s| (s, Json(json!({"error": "unauthorized"}))))?;
    match ob_core::harness::download_managed(&id).await {
        Ok(p) => {
            st.model_cache.lock().await.remove(&id);
            let _ = st.tx.send(ServerEvent { kind: "harness.update".into(), agent_id: None, payload: json!({"id": id, "binary": p}) });
            Ok(Json(json!({"ok": true, "binary": p})))
        }
        Err(e) => Err((StatusCode::BAD_REQUEST, Json(json!({"error": format!("{e}")})))),
    }
}

async fn local_models(State(st): State<AppState>, h: HeaderMap) -> Result<Json<Vec<ob_core::harness::ModelInfo>>, StatusCode> {
    require_auth(&st, &h).await?;
    Ok(Json(ob_core::harness::probe_local_endpoints().await))
}

async fn list_agents(State(st): State<AppState>, h: HeaderMap) -> Result<Json<Vec<Agent>>, StatusCode> {
    require_auth(&st, &h).await?; Ok(Json(st.store.agents()))
}

async fn create_agent(State(st): State<AppState>, h: HeaderMap, Json(mut a): Json<Agent>) -> Result<Json<Agent>, StatusCode> {
    require_auth(&st, &h).await?;
    if a.id.is_empty() { a.id = uuid::Uuid::new_v4().to_string(); }
    if a.created_at == 0 { a.created_at = now_ts(); }
    if a.workspace.is_empty() {
        a.workspace = ob_core::data_dir().join("workspaces").join(&a.id).to_string_lossy().into_owned();
    }
    let _ = std::fs::create_dir_all(&a.workspace);
    if a.avatar_seed.is_empty() { a.avatar_seed = a.id.clone(); }
    let seeded = ob_core::bloub::seeded_profile(&a.avatar_seed, a.avatar_hue, a.avatar_color.as_deref());
    if a.avatar_shape.is_empty() { a.avatar_shape = seeded.shape; }
    if a.avatar_expression.is_empty() { a.avatar_expression = seeded.expression; }
    if a.avatar_color.is_none() { a.avatar_color = Some(seeded.color); }
    st.store.put_agent(a.clone()).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(a))
}

async fn update_agent(State(st): State<AppState>, h: HeaderMap, AxPath(id): AxPath<String>, Json(patch): Json<Value>) -> Result<Json<Agent>, StatusCode> {
    require_auth(&st, &h).await?;
    let mut a = st.store.agent(&id).ok_or(StatusCode::NOT_FOUND)?;
    if let Some(v) = patch.get("name").and_then(|v| v.as_str()) { a.name = v.into(); }
    if let Some(v) = patch.get("model").and_then(|v| v.as_str()) { a.model = v.into(); }
    if let Some(v) = patch.get("harness").and_then(|v| v.as_str()) { a.harness = v.into(); }
    if let Some(v) = patch.get("instructions").and_then(|v| v.as_str()) { a.instructions = v.into(); }
    if let Some(v) = patch.get("avatar_shape").and_then(|v| v.as_str()) { a.avatar_shape = v.into(); }
    if let Some(v) = patch.get("avatar_expression").and_then(|v| v.as_str()) { a.avatar_expression = v.into(); }
    if let Some(v) = patch.get("avatar_color").and_then(|v| v.as_str()) { a.avatar_color = Some(v.into()); }
    if let Some(v) = patch.get("avatar_hue") { a.avatar_hue = v.as_i64().map(|n| n as i32); }
    st.store.put_agent(a.clone()).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(a))
}

async fn agent_messages(State(st): State<AppState>, h: HeaderMap, AxPath(id): AxPath<String>) -> Result<Json<Vec<ChatMessage>>, StatusCode> {
    require_auth(&st, &h).await?;
    Ok(Json(st.store.messages(&id, 200)))
}

async fn send_message(State(st): State<AppState>, h: HeaderMap, AxPath(id): AxPath<String>, Json(req): Json<SendMessageRequest>) -> Result<Json<ChatMessage>, StatusCode> {
    require_auth(&st, &h).await?;
    let agent = st.store.agent(&id).ok_or(StatusCode::NOT_FOUND)?;
    let _ = agent;
    let msg = ChatMessage { id: uuid::Uuid::new_v4().to_string(), agent_id: id.clone(), role: "user".into(),
        text: req.text, ts: now_ts(), status: "pending".into() };
    st.store.put_message(msg.clone()).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    st.store.enqueue(&id, &msg.id).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let _ = st.tx.send(ServerEvent { kind: "message.queued".into(), agent_id: Some(id), payload: json!({"id": msg.id}) });
    Ok(Json(msg))
}

async fn agent_stop(State(st): State<AppState>, h: HeaderMap, AxPath(id): AxPath<String>) -> Result<Json<Value>, StatusCode> {
    require_auth(&st, &h).await?;
    st.store.cancel_queued(&id).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({"ok": true})))
}

async fn agent_pause(State(st): State<AppState>, h: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Result<Json<Value>, StatusCode> {
    require_auth(&st, &h).await?;
    let paused = body.get("paused").and_then(|v| v.as_bool()).unwrap_or(true);
    let mut set = st.workers_paused.lock().await;
    if paused { set.insert(id.clone()); } else { set.remove(&id); }
    Ok(Json(json!({"ok": true, "paused": paused})))
}

async fn notch(State(st): State<AppState>, h: HeaderMap) -> Result<Json<NotchPresentation>, StatusCode> {
    require_auth(&st, &h).await?;
    // latest pending/running wins (priority: failed > working > waiting)
    let agents = st.store.agents();
    for a in &agents {
        let msgs = st.store.messages(&a.id, 20);
        if msgs.iter().any(|m| m.status == "failed") {
            return Ok(Json(NotchPresentation { mode: NotchMode::Failed, agent_id: Some(a.id.clone()), title: a.name.clone(), subtitle: "needs attention".into(), priority: 30 }));
        }
        if msgs.iter().any(|m| m.status == "running") {
            return Ok(Json(NotchPresentation { mode: NotchMode::Working, agent_id: Some(a.id.clone()), title: a.name.clone(), subtitle: "working…".into(), priority: 20 }));
        }
        if msgs.iter().any(|m| m.status == "pending") {
            return Ok(Json(NotchPresentation { mode: NotchMode::Waiting, agent_id: Some(a.id.clone()), title: a.name.clone(), subtitle: "queued".into(), priority: 10 }));
        }
    }
    Ok(Json(NotchPresentation { mode: NotchMode::Idle, agent_id: None, title: "OpenBot Alt".into(), subtitle: String::new(), priority: 0 }))
}

async fn tunnels(State(st): State<AppState>, h: HeaderMap) -> Result<Json<ob_core::tunnel::TunnelStatus>, StatusCode> {
    require_auth(&st, &h).await?;
    let cfg = st.cfg.lock().await.clone();
    let mut s = ob_core::tunnel::status(&cfg).await;
    s.cloudflare_running = st.cf_child.lock().await.is_some();
    if let Some(u) = st.cf_url.lock().await.clone() { s.cloudflare_public_url = Some(u); }
    Ok(Json(s))
}

async fn cf_start(State(st): State<AppState>, h: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, StatusCode> {
    require_auth(&st, &h).await?;
    let cfg = st.cfg.lock().await.clone();
    let bin = ob_core::tunnel::cloudflared_bin().ok_or(StatusCode::BAD_REQUEST)?;
    let mode = body.get("mode").and_then(|m| m.as_str()).unwrap_or("quick");
    let args: Vec<String> = if mode == "named" {
        let creds = ob_core::config_dir().join("cloudflared").join(format!("{}.json", cfg.cloudflare_tunnel_name));
        let tunnel_id = body.get("tunnel_id").and_then(|t| t.as_str()).unwrap_or("");
        let conf = ob_core::tunnel::write_cloudflare_config(&cfg, &creds, tunnel_id).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        vec!["tunnel".into(), "--config".into(), conf.to_string_lossy().into_owned(), "run".into(), cfg.cloudflare_tunnel_name.clone()]
    } else {
        vec!["tunnel".into(), "--url".into(), format!("http://127.0.0.1:{}", cfg.port)]
    };
    let mut child = tokio::process::Command::new(&bin).args(&args)
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped())
        .kill_on_drop(true).spawn().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let stderr = child.stderr.take().unwrap();
    let st2 = st.clone();
    tokio::spawn(async move {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            tracing::info!("cloudflared: {line}");
            if line.contains("trycloudflare.com") {
                if let Some(url) = line.split_whitespace().find(|w| w.contains("trycloudflare.com")) {
                    let u = url.trim_end_matches(|c| c == 'h' || c == '"' ).to_string();
                    let u = if u.starts_with("http") { u } else { format!("https://{u}") };
                    *st2.cf_url.lock().await = Some(u.clone());
                    let _ = st2.tx.send(ServerEvent { kind: "tunnel.update".into(), agent_id: None, payload: json!({"cloudflare_public_url": u}) });
                }
            }
        }
    });
    *st.cf_child.lock().await = Some(child);
    Ok(Json(json!({"ok": true, "mode": mode})))
}

async fn cf_stop(State(st): State<AppState>, h: HeaderMap) -> Result<Json<Value>, StatusCode> {
    require_auth(&st, &h).await?;
    if let Some(mut c) = st.cf_child.lock().await.take() { let _ = c.kill().await; }
    *st.cf_url.lock().await = None;
    Ok(Json(json!({"ok": true})))
}

async fn stt_status(State(st): State<AppState>, h: HeaderMap) -> Result<Json<Value>, StatusCode> {
    require_auth(&st, &h).await?;
    let dir = ob_stt::download::model_dir();
    Ok(Json(json!({"downloaded": ob_stt::download::is_downloaded(&dir), "model_dir": dir,
        "repo": ob_stt::download::HF_REPO, "engine": "cohere-transcribe-2.0-nano-onnx-cpu"})))
}

async fn stt_download(State(st): State<AppState>, h: HeaderMap) -> Result<Json<Value>, StatusCode> {
    require_auth(&st, &h).await?;
    let tx = st.tx.clone();
    tokio::spawn(async move {
        let dir = ob_stt::download::model_dir();
        let r = ob_stt::download::download_model(&dir, |f, got, tot| {
            let _ = tx.send(ServerEvent { kind: "stt.download".into(), agent_id: None,
                payload: json!({"file": f, "received": got, "total": tot}) });
        }).await;
        let _ = tx.send(ServerEvent { kind: "stt.status".into(), agent_id: None,
            payload: json!({"downloaded": r.is_ok(), "error": r.err().map(|e| format!("{e}"))}) });
    });
    Ok(Json(json!({"ok": true, "started": true})))
}

async fn stt_transcribe(State(st): State<AppState>, h: HeaderMap, body: axum::body::Bytes) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    require_auth(&st, &h).await.map_err(|s| (s, Json(json!({"error": "unauthorized"}))))?;
    // WAV upload -> local Cohere engine (desktop always-on path transcribes in-process in GUI;
    // this endpoint serves headless/mobile-fallback use honestly).
    let (mut samples, rate) = ob_stt::vad::parse_wav(&body)
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({"error": format!("{e}")}))))?;
    if rate != 16000 { samples = ob_stt::engine::preprocess::resample_to_16k(&samples, rate); }
    let cfg_snap = st.cfg.lock().await.clone();
    let engine = ob_stt::CohereEngine::new(ob_stt::download::dir_for_model(&cfg_snap.stt_model));
    use ob_stt::Transcriber;
    match engine.transcribe_pcm16_16k(&samples) {
        Ok(t) => Ok(Json(json!({"text": t.text, "language": t.language, "words": t.words}))),
        Err(e) => Err((StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": format!("{e}")})))),
    }
}



async fn stt_models(State(st): State<AppState>, h: HeaderMap) -> Result<Json<Value>, StatusCode> {
    require_auth(&st, &h).await?;
    let cfg = st.cfg.lock().await.clone();
    let models: Vec<Value> = ob_stt::download::STT_MODELS.iter().map(|m| {
        let dir = ob_stt::download::dir_for_model(m.id);
        json!({"id": m.id, "name": m.name, "params": m.params, "recommended": m.recommended,
               "notes": m.notes, "repo": m.repo, "downloaded": ob_stt::download::is_downloaded(&dir),
               "selected": cfg.stt_model == m.id, "dir": dir})
    }).collect();
    Ok(Json(json!({"models": models, "selected": cfg.stt_model, "groq_key_set": groq_key(&cfg).is_some()})))
}

fn groq_key(cfg: &ob_core::Config) -> Option<String> {
    std::env::var("GROQ_API_KEY").ok().filter(|s| !s.is_empty()).or_else(|| if cfg.groq_api_key.is_empty() { None } else { Some(cfg.groq_api_key.clone()) })
}

async fn stt_model_download(State(st): State<AppState>, h: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, StatusCode> {
    require_auth(&st, &h).await?;
    let model = body.get("model").and_then(|v| v.as_str()).unwrap_or("cohere-nano-450m").to_string();
    let tx = st.tx.clone();
    let model_resp = model.clone();
    tokio::spawn(async move {
        let r = ob_stt::download::download_model_for_model(&model, |f, got, tot| {
            let _ = tx.send(ServerEvent { kind: "stt.download".into(), agent_id: None,
                payload: json!({"model": model, "file": f, "received": got, "total": tot}) });
        }).await;
        let _ = tx.send(ServerEvent { kind: "stt.status".into(), agent_id: None,
            payload: json!({"model": model, "done": r.is_ok(), "error": r.err().map(|e| format!("{e}"))}) });
    });
    Ok(Json(json!({"ok": true, "started": true, "model": model_resp})))
}

/// Groq Whisper (whisper-large-v3-turbo) cloud fallback. WAV bytes in → transcript JSON out.
async fn stt_groq_transcribe(State(st): State<AppState>, h: HeaderMap, body: axum::body::Bytes) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    require_auth(&st, &h).await.map_err(|s| (s, Json(json!({"error": "unauthorized"}))))?;
    let cfg = st.cfg.lock().await.clone();
    let key = groq_key(&cfg).ok_or((StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": "GROQ_API_KEY not set (Settings → Speech-to-text or env)"}))))?;
    let file = reqwest::multipart::Part::bytes(body.to_vec()).file_name("audio.wav").mime_str("audio/wav")
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({"error": format!("{e}")}))))?;
    let form = reqwest::multipart::Form::new()
        .part("file", file)
        .text("model", "whisper-large-v3-turbo")
        .text("response_format", "verbose_json")
        .text("timestamp_granularities[]", "word");
    let client = reqwest::Client::new();
    let resp = client.post("https://api.groq.com/openai/v1/audio/transcriptions")
        .bearer_auth(&key).multipart(form).send().await
        .map_err(|e| (StatusCode::BAD_GATEWAY, Json(json!({"error": format!("groq unreachable: {e}")}))))?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or_else(|_| json!({"error": "bad groq response"}));
    if !status.is_success() {
        return Err((StatusCode::BAD_GATEWAY, Json(json!({"error": format!("groq HTTP {status}"), "detail": v}))));
    }
    Ok(Json(json!({"engine": "groq:whisper-large-v3-turbo", "text": v.get("text").cloned().unwrap_or(json!("")),
                   "language": v.get("language").cloned(), "words": v.get("words").cloned().unwrap_or(json!([]))})))
}

async fn tts_engines(State(st): State<AppState>, h: HeaderMap) -> Result<Json<Vec<ob_tts::TtsEngineInfo>>, StatusCode> {
    require_auth(&st, &h).await?;
    Ok(Json(ob_tts::TTS_ENGINES.iter().map(ob_tts::engine_info).collect()))
}

async fn tts_download(State(st): State<AppState>, h: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, StatusCode> {
    require_auth(&st, &h).await?;
    let engine = body.get("engine").and_then(|v| v.as_str()).unwrap_or("kokoro").to_string();
    let tx = st.tx.clone();
    let engine_resp = engine.clone();
    tokio::spawn(async move {
        let r = ob_tts::download_engine(&engine, |f, got, tot| {
            let _ = tx.send(ServerEvent { kind: "tts.download".into(), agent_id: None,
                payload: json!({"engine": engine, "file": f, "received": got, "total": tot}) });
        }).await;
        let _ = tx.send(ServerEvent { kind: "tts.status".into(), agent_id: None,
            payload: json!({"engine": engine, "done": r.is_ok(), "error": r.err().map(|e| format!("{e}"))}) });
    });
    Ok(Json(json!({"ok": true, "started": true, "engine": engine_resp})))
}

async fn tts_speak(State(st): State<AppState>, h: HeaderMap, Json(body): Json<Value>) -> Result<axum::response::Response, (StatusCode, Json<Value>)> {
    require_auth(&st, &h).await.map_err(|s| (s, Json(json!({"error": "unauthorized"}))))?;
    use axum::response::IntoResponse;
    use ob_tts::TtsEngine;
    let cfg = st.cfg.lock().await.clone();
    let engine_id = body.get("engine").and_then(|v| v.as_str()).unwrap_or(cfg.tts_engine.as_str()).to_string();
    let voice = body.get("voice").and_then(|v| v.as_str()).unwrap_or(cfg.tts_voice.as_str()).to_string();
    let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let speed = body.get("speed").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
    if text.is_empty() { return Err((StatusCode::BAD_REQUEST, Json(json!({"error": "empty text"})))); }
    let engine = ob_tts::make_engine(&engine_id).ok_or((StatusCode::NOT_FOUND, Json(json!({"error": format!("unknown TTS engine {engine_id}")}))))?;
    let wav = tokio::task::spawn_blocking(move || engine.speak(&text, &voice, speed)).await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": format!("tts task: {e}")}))))?
        .map_err(|e| (StatusCode::NOT_IMPLEMENTED, Json(json!({"error": format!("{e}")}))))?;
    Ok(([("content-type", "audio/wav")], wav).into_response())
}

async fn settings_get(State(st): State<AppState>, h: HeaderMap) -> Result<Json<Value>, StatusCode> {
    require_auth(&st, &h).await?;
    let cfg = st.cfg.lock().await.clone();
    Ok(Json(json!({
        "stt_model": cfg.stt_model, "groq_key_set": groq_key(&cfg).is_some(),
        "tts_engine": cfg.tts_engine, "tts_voice": cfg.tts_voice, "bot_style": cfg.bot_style,
        "stt_always_on_clean_mode": cfg.stt_always_on_clean_mode,
        "cloudflare_public_url": cfg.cloudflare_public_url(),
        "user_id": cfg.user_id, "tunnel_domain": cfg.tunnel_domain,
        "prefer_tailscale": cfg.prefer_tailscale,
    })))
}

async fn settings_post(State(st): State<AppState>, h: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, StatusCode> {
    require_auth(&st, &h).await?;
    let mut cfg = st.cfg.lock().await;
    if let Some(v) = body.get("stt_model").and_then(|v| v.as_str()) { cfg.stt_model = v.into(); }
    if let Some(v) = body.get("groq_api_key").and_then(|v| v.as_str()) { cfg.groq_api_key = v.into(); }
    if let Some(v) = body.get("tts_engine").and_then(|v| v.as_str()) { cfg.tts_engine = v.into(); }
    if let Some(v) = body.get("tts_voice").and_then(|v| v.as_str()) { cfg.tts_voice = v.into(); }
    if let Some(v) = body.get("bot_style").and_then(|v| v.as_str()) { cfg.bot_style = v.into(); }
    if let Some(v) = body.get("stt_always_on_clean_mode").and_then(|v| v.as_bool()) { cfg.stt_always_on_clean_mode = v; }
    if let Some(v) = body.get("user_id").and_then(|v| v.as_str()) { cfg.user_id = v.trim().trim_start_matches('@').into(); }
    if let Some(v) = body.get("tunnel_domain").and_then(|v| v.as_str()) { cfg.tunnel_domain = ob_core::config::Config::normalize_host(v); }
    if let Some(v) = body.get("prefer_tailscale").and_then(|v| v.as_bool()) { cfg.prefer_tailscale = v; }
    cfg.save().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({"ok": true})))
}

async fn ws_handler(ws: WebSocketUpgrade, State(st): State<AppState>, Query(q): Query<HashMap<String, String>>) -> impl IntoResponse {
    let tok_ok = match q.get("token") {
        Some(t) => st.store.token_hashes().contains(&ob_core::store::sha256_hex(t)),
        None => false,
    };
    if !tok_ok { return (StatusCode::UNAUTHORIZED, "unauthorized").into_response(); }
    ws.on_upgrade(move |socket| ws_task(socket, st))
}

async fn ws_task(socket: axum::extract::ws::WebSocket, st: AppState) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = st.tx.subscribe();
    loop {
        tokio::select! {
            ev = rx.recv() => {
                match ev {
                    Ok(ev) => { if sender.send(axum::extract::ws::Message::Text(serde_json::to_string(&ev).unwrap().into())).await.is_err() { break; } }
                    Err(_) => break,
                }
            }
            msg = receiver.next() => {
                match msg {
                    Some(Ok(axum::extract::ws::Message::Text(t))) => {
                        // client events: dictation transcript -> queue to agent
                        if let Ok(v) = serde_json::from_str::<Value>(&t) {
                            if v.get("kind").and_then(|k| k.as_str()) == Some("dictation.transcript") {
                                let text = v.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string();
                                let agent_id = v.get("agent_id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                                if !text.is_empty() && !agent_id.is_empty() {
                                    let m = ChatMessage { id: uuid::Uuid::new_v4().to_string(), agent_id: agent_id.clone(), role: "user".into(), text, ts: now_ts(), status: "pending".into() };
                                    let _ = st.store.put_message(m.clone());
                                    let _ = st.store.enqueue(&agent_id, &m.id);
                                }
                            }
                        }
                    }
                    Some(Ok(axum::extract::ws::Message::Close(_))) | None => break,
                    _ => {}
                }
            }
        }
    }
}

// ---------- orchestration worker ----------

async fn run_prompt(st: &AppState, agent: &Agent, user_text: &str, msg_id: &str) -> anyhow::Result<String> {
    let def = ob_core::harness::harness_def(&agent.harness);
    let model = if agent.model.is_empty() { None } else { Some(agent.model.as_str()) };
    let tx = st.tx.clone();
    let agent_id = agent.id.clone();
    let mut delta_full = String::new();
    let on_text = |t: &str, full: &mut String| {
        full.push_str(t);
        let _ = tx.send(ServerEvent { kind: "message.delta".into(), agent_id: Some(agent_id.clone()),
            payload: json!({"id": msg_id, "delta": t}) });
    };

    // custom ACP agent?
    let cfg = st.cfg.lock().await.clone();
    if let Some(c) = cfg.custom_acp_agents.iter().find(|c| c.id == agent.harness) {
        let bin = ob_core::harness::which(&c.command).ok_or_else(|| anyhow::anyhow!("custom acp binary missing"))?;
        let args: Vec<&str> = c.args.iter().map(|s| s.as_str()).collect();
        let mut d = String::new();
        let out = ob_core::acp::acp_prompt(&bin, &args, std::path::Path::new(&agent.workspace), user_text, model, |t| on_text(t, &mut d)).await?;
        delta_full = out; return Ok(delta_full);
    }
    let def = def.ok_or_else(|| anyhow::anyhow!("unknown harness {}", agent.harness))?;
    let (bin, _src) = st.registry.resolve(def);
    let bin = bin.ok_or_else(|| anyhow::anyhow!("{} not installed (Download it in Providers)", def.name))?;

    match def.kind {
        ob_core::harness::HarnessKind::Acp => {
            let mut d = String::new();
            let args: Vec<&str> = def.acp_args.to_vec();
            let out = ob_core::acp::acp_prompt(&bin, &args, std::path::Path::new(&agent.workspace), user_text, model, |t| on_text(t, &mut d)).await?;
            delta_full = out;
        }
        ob_core::harness::HarnessKind::CodexAppServer => {
            // codex exec is the stable non-interactive CLI surface
            let mut args: Vec<String> = vec!["exec".into()];
            if let Some(m) = model { args.push("-m".into()); args.push(m.into()); }
            args.push("--skip-git-repo-check".into());
            args.push(user_text.into());
            let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            let out = tokio::time::timeout(std::time::Duration::from_secs(900),
                tokio::process::Command::new(&bin).args(&arg_refs).current_dir(&agent.workspace)
                    .stdin(std::process::Stdio::null()).output()).await.context("codex exec timeout")??;
            delta_full = String::from_utf8_lossy(&out.stdout).into_owned();
            if delta_full.trim().is_empty() { delta_full = String::from_utf8_lossy(&out.stderr).into_owned(); }
        }
        ob_core::harness::HarnessKind::Cli => {
            let args: Vec<String> = match def.id {
                "opencode" => { let mut a = vec!["run".to_string()]; if let Some(m) = model { a.push("-m".into()); a.push(m.into()); } a.push(user_text.into()); a }
                "claude" => { let mut a = vec!["-p".to_string()]; if let Some(m) = model { a.push("--model".into()); a.push(m.into()); } a.push(user_text.into()); a }
                "grok" => { let mut a = vec!["-p".to_string()]; if let Some(m) = model { a.push("-m".into()); a.push(m.into()); } a.push(user_text.into()); a }
                "pi" => { let mut a = vec!["-p".to_string()]; a.push(user_text.into()); a }
                _ => vec![user_text.into()],
            };
            let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            let out = tokio::time::timeout(std::time::Duration::from_secs(900),
                tokio::process::Command::new(&bin).args(&arg_refs).current_dir(&agent.workspace)
                    .stdin(std::process::Stdio::null()).output()).await.context("cli timeout")??;
            delta_full = String::from_utf8_lossy(&out.stdout).into_owned();
            if delta_full.trim().is_empty() { delta_full = String::from_utf8_lossy(&out.stderr).into_owned(); }
        }
        ob_core::harness::HarnessKind::OpenAiCompat => {
            let base = match def.id {
                "ollama" => "http://127.0.0.1:11434/v1".to_string(),
                "lmstudio" => "http://127.0.0.1:1234/v1".to_string(),
                _ => std::env::var("OPENBOT_ALT_OPENAI_BASE_URL").unwrap_or_else(|_| "http://127.0.0.1:11434/v1".into()),
            };
            let mdl = model.unwrap_or("llama3.1");
            let client = reqwest::Client::new();
            let resp: Value = client.post(format!("{base}/chat/completions"))
                .json(&json!({"model": mdl, "messages": [{"role": "user", "content": user_text}], "stream": false}))
                .send().await?.error_for_status()?.json().await?;
            delta_full = resp.pointer("/choices/0/message/content").and_then(|c| c.as_str()).unwrap_or("").to_string();
        }
    }
    Ok(delta_full)
}

/// Strip ANSI escape sequences + stray control chars from harness output
/// (CLI harnesses colourize even when piped; chat must stay plain text).
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // CSI ... final byte (0x40-0x7e), or OSC/character-set sequences
            match chars.peek() {
                Some('[') => { chars.next(); for n in chars.by_ref() { if ('\x40'..='\x7e').contains(&n) { break; } } }
                Some(']') => { chars.next(); for n in chars.by_ref() { if n == '\x07' { break; } } }
                Some(_) => { chars.next(); }
                None => {}
            }
        } else if c.is_control() && c != '\n' && c != '\t' && c != '\r' {
            continue;
        } else {
            out.push(c);
        }
    }
    out
}

async fn orchestration_loop(st: AppState) {
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        for agent in st.store.agents() {
            if st.workers_paused.lock().await.contains(&agent.id) { continue; }
            let Some(msg_id) = st.store.dequeue(&agent.id) else { continue };
            let Some(user_msg) = st.store.messages(&agent.id, 500).into_iter().find(|m| m.id == msg_id) else { continue };
            let mut running = user_msg.clone(); running.status = "running".into();
            let _ = st.store.put_message(running);
            let _ = st.tx.send(ServerEvent { kind: "agent.state".into(), agent_id: Some(agent.id.clone()), payload: json!({"state": "working"}) });
            let stc = st.clone(); let ag = agent.clone(); let ut = user_msg.text.clone(); let mid = msg_id.clone();
            tokio::spawn(async move {
                match run_prompt(&stc, &ag, &ut, &mid).await {
                    Ok(text) => {
                        let mut done = user_msg.clone(); done.status = "done".into();
                        let _ = stc.store.put_message(done);
                        let text = strip_ansi(&text);
                        let am = ChatMessage { id: uuid::Uuid::new_v4().to_string(), agent_id: ag.id.clone(), role: "assistant".into(),
                            text: if text.is_empty() { "(no output from harness)".into() } else { text }, ts: now_ts(), status: "done".into() };
                        let _ = stc.store.put_message(am);
                        let _ = stc.tx.send(ServerEvent { kind: "message.done".into(), agent_id: Some(ag.id.clone()), payload: json!({"state": "responded"}) });
                    }
                    Err(e) => {
                        let mut failed = user_msg.clone(); failed.status = "failed".into();
                        let _ = stc.store.put_message(failed);
                        let em = ChatMessage { id: uuid::Uuid::new_v4().to_string(), agent_id: ag.id.clone(), role: "system".into(),
                            text: format!("error: {e:#}"), ts: now_ts(), status: "done".into() };
                        let _ = stc.store.put_message(em);
                        let _ = stc.tx.send(ServerEvent { kind: "message.failed".into(), agent_id: Some(ag.id.clone()), payload: json!({"error": format!("{e:#}")}) });
                    }
                }
            });
            break; // one turn per poll tick per agent set (FIFO fairness)
        }
    }
}

async fn hourly_update_checks(st: AppState) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        for def in ob_core::harness::HARNESSES {
            if let Ok(info) = st.registry.check_update(def.id).await {
                if info.update_available {
                    let _ = st.tx.send(ServerEvent { kind: "harness.update".into(), agent_id: None,
                        payload: json!({"id": def.id, "latest": info.latest_version, "current": info.version}) });
                }
            }
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()
        .add_directive(tracing::Level::INFO.into())).init();
    let args: Vec<String> = std::env::args().collect();
    let cfg_path = args.iter().position(|a| a == "--config").and_then(|i| args.get(i + 1));
    let mut cfg = ob_core::Config::load_or_default();
    if let Some(p) = cfg_path {
        cfg = serde_json::from_str(&std::fs::read_to_string(p)?).unwrap_or_default();
    }
    if let Some(i) = args.iter().position(|a| a == "--port") {
        if let Some(v) = args.get(i + 1) { cfg.port = v.parse().unwrap_or(cfg.port); }
    }
    if args.iter().any(|a| a == "--lan") { cfg.bind_addr = "0.0.0.0".into(); }
    let store = Arc::new(Store::open()?);
    // resume crash-safe queues: pending -> re-enqueue (idempotent-ish: dequeue order preserved by ts)
    for m in store.pending_messages() {
        if store.queue_len(&m.agent_id) == 0 { let _ = store.enqueue(&m.agent_id, &m.id); }
    }
    let registry = Arc::new(HarnessRegistry::new(cfg.custom_acp_agents.clone()));
    let (tx, _) = broadcast::channel::<ServerEvent>(512);
    let st = AppState {
        cfg: Arc::new(TokioMutex::new(cfg.clone())),
        store, registry, tx, pairs: Arc::new(TokioMutex::new(HashMap::new())),
        workers_paused: Arc::new(TokioMutex::new(std::collections::HashSet::new())),
        cf_child: Arc::new(TokioMutex::new(None)), cf_url: Arc::new(TokioMutex::new(None)),
        model_cache: Arc::new(TokioMutex::new(HashMap::new())),
    };

    // first-run STT auto-download (config gate)
    if cfg.auto_download_stt_on_first_run && !ob_stt::download::is_downloaded(&ob_stt::download::model_dir()) {
        let tx2 = st.tx.clone();
        tokio::spawn(async move {
            tracing::info!("STT model not present — auto-downloading Cohere Transcribe Nano (ONNX, lowest quant)");
            let r = ob_stt::download::download_model(&ob_stt::download::model_dir(), |f, got, tot| {
                let _ = tx2.send(ServerEvent { kind: "stt.download".into(), agent_id: None, payload: json!({"file": f, "received": got, "total": tot}) });
            }).await;
            tracing::info!("STT download finished: {r:?}");
        });
    }
    let st_loop = st.clone();
    tokio::spawn(orchestration_loop(st_loop));
    if cfg.hour_checks { let s2 = st.clone(); tokio::spawn(hourly_update_checks(s2)); }

    let app = Router::new()
        .route("/health", get(health))
        .route("/api/info", get(info))
        .route("/api/pair/start", post(pair_start))
        .route("/api/pair", post(pair))
        .route("/api/harnesses", get(harnesses))
        .route("/api/harnesses/{id}/models", get(harness_models))
        .route("/api/harnesses/{id}/check-update", post(harness_check))
        .route("/api/harnesses/{id}/download", post(harness_download))
        .route("/api/local-models", get(local_models))
        .route("/api/agents", get(list_agents).post(create_agent))
        .route("/api/agents/{id}", axum::routing::put(update_agent))
        .route("/api/agents/{id}/messages", get(agent_messages).post(send_message))
        .route("/api/agents/{id}/stop", post(agent_stop))
        .route("/api/agents/{id}/pause", post(agent_pause))
        .route("/api/notch", get(notch))
        .route("/api/tunnels", get(tunnels))
        .route("/api/tunnels/cloudflare/start", post(cf_start))
        .route("/api/tunnels/cloudflare/stop", post(cf_stop))
        .route("/api/stt/status", get(stt_status))
        .route("/api/stt/download", post(stt_download))
        .route("/api/stt/transcribe", post(stt_transcribe))
        .route("/api/stt/models", get(stt_models))
        .route("/api/stt/model/download", post(stt_model_download))
        .route("/api/stt/groq/transcribe", post(stt_groq_transcribe))
        .route("/api/tts/engines", get(tts_engines))
        .route("/api/tts/download", post(tts_download))
        .route("/api/tts/speak", post(tts_speak))
        .route("/api/settings", get(settings_get).post(settings_post))
        .route("/ws", get(ws_handler))
        .layer(tower_http::cors::CorsLayer::permissive())
        .with_state(st);

    let addr = format!("{}:{}", cfg.bind_addr, cfg.port);
    let listener = tokio::net::TcpListener::bind(&addr).await.with_context(|| format!("bind {addr}"))?;
    tracing::info!("openbotd listening on {addr} (tunnel primary: cloudflare, secondary: tailscale)");
    axum::serve(listener, app).await?;
    Ok(())
}
