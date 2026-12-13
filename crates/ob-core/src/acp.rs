//! ACP (Agent Client Protocol) + Codex app-server clients.
//!
//! OpenBot spawns ACP harnesses as stdio JSON-RPC servers
//! (`cursor-agent acp`, `cline --acp`, `kimi acp`, `devin acp`,
//! `copilot --acp`, `vibe-acp`, `hermes acp`, antigravity `acp`) and Codex
//! via its app-server (`codex app-server`, JSON-RPC: initialize →
//! thread/start → turn/start, streaming notifications).
//! Implementations here speak the same wire shapes (JSON-RPC 2.0,
//! `initialize`, `session/new` resp. `thread/start`, `session/prompt`
//! resp. `turn/start`, `session/update|item/agentMessage/delta`
//! notifications) with generous field tolerance: unknown fields ignored,
//! several known model-list shapes accepted.

use crate::harness::HarnessDef;
use serde_json::{json, Value};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

// NOTE: tokio ChildStdout is not cloneable, so each helper below owns the
// child end-to-end. A long-lived multi-request client would need a
// persistent reader task + mpsc routing — tracked in BLOCKERS.md.

/// One-shot: spawn ACP server, initialize, session/new, extract model ids,
/// kill. Tolerates several response shapes:
/// `result.models.availableModels[].modelId`, `result.availableModels[]`,
/// `result.session.models[]`, plain string arrays.
pub async fn acp_model_list(def: &HarnessDef, bin: &Option<std::path::PathBuf>, custom: &[crate::config::CustomAcpAgent]) -> anyhow::Result<Vec<String>> {
    let (bin_path, args) = if let Some(b) = bin {
        (b.clone(), def.acp_args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    } else if let Some(c) = custom.iter().find(|c| c.id == def.id) {
        (std::path::PathBuf::from(&c.command), c.args.clone())
    } else {
        anyhow::bail!("no binary for {}", def.id);
    };
    let mut child = Command::new(&bin_path).args(&args)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut id: u64 = 0;
    let mut mk = |id: &mut u64, method: &str, params: Value| {
        *id += 1;
        json!({"jsonrpc": "2.0", "id": *id, "method": method, "params": params})
    };
    // initialize
    let init = mk(&mut id, "initialize", json!({"protocolVersion": 1, "clientCapabilities": {}, "clientInfo": {"name": "openbot-alt", "version": "0.1.0"}}));
    stdin.write_all(format!("{}\n", init).as_bytes()).await?;
    stdin.flush().await?;
    let _ = read_until_id(&mut reader, id, Duration::from_secs(15)).await;
    // session/new (workspace param name varies: cwd / _meta / fs)
    let news = mk(&mut id, "session/new", json!({"cwd": std::env::current_dir().unwrap_or_default(), "mcpServers": []}));
    stdin.write_all(format!("{}\n", news).as_bytes()).await?;
    stdin.flush().await?;
    let resp = read_until_id(&mut reader, id, Duration::from_secs(20)).await.unwrap_or(Value::Null);
    let _ = child.kill().await;
    Ok(extract_model_ids(&resp))
}

async fn read_until_id(reader: &mut BufReader<tokio::process::ChildStdout>, want: u64, timeout: Duration) -> anyhow::Result<Value> {
    let fut = async {
        let mut line = String::new();
        loop {
            line.clear();
            let n = reader.read_line(&mut line).await?;
            if n == 0 { anyhow::bail!("acp server closed stdout"); }
            if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                if v.get("id").and_then(|i| i.as_u64()) == Some(want) { return Ok(v); }
                // server->client requests (e.g. fs/read) get a minimal ok reply handled by caller absence; ignore here
            }
        }
    };
    tokio::time::timeout(timeout, fut).await.map_err(|_| anyhow::anyhow!("acp timeout"))?
}

pub fn extract_model_ids(resp: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let result = resp.get("result").unwrap_or(resp);
    let candidates = [
        result.pointer("/models/availableModels"),
        result.pointer("/availableModels"),
        result.pointer("/session/models"),
        result.get("availableModels"),
        result.get("models"),
    ];
    for c in candidates.into_iter().flatten() {
        if let Some(arr) = c.as_array() {
            for m in arr {
                if let Some(s) = m.as_str() { out.push(s.to_string()); }
                else if let Some(s) = m.get("modelId").and_then(|x| x.as_str()).or_else(|| m.get("id").and_then(|x| x.as_str())) {
                    out.push(s.to_string());
                }
            }
            if !out.is_empty() { return out; }
        }
    }
    out
}

/// Codex app-server: initialize → model/list. One-shot, tolerant shapes.
pub async fn codex_model_list(bin: &Path) -> anyhow::Result<Vec<String>> {
    let mut child = Command::new(bin).args(["app-server"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"clientInfo": {"name": "openbot-alt", "version": "0.1.0"}, "capabilities": {}}});
    stdin.write_all(format!("{init}\n").as_bytes()).await?; stdin.flush().await?;
    let _ = read_until_id(&mut reader, 1, Duration::from_secs(15)).await;
    // some builds require notifications/initialized
    let _ = stdin.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\",\"params\":{}}\n").await;
    let req = json!({"jsonrpc": "2.0", "id": 2, "method": "model/list", "params": {"limit": 100}});
    stdin.write_all(format!("{req}\n").as_bytes()).await?; stdin.flush().await?;
    let resp = read_until_id(&mut reader, 2, Duration::from_secs(20)).await.unwrap_or(Value::Null);
    let _ = child.kill().await;
    let mut out = Vec::new();
    if let Some(arr) = resp.pointer("/result/data").and_then(|d| d.as_array()).or_else(|| resp.pointer("/result/models").and_then(|d| d.as_array())) {
        for m in arr {
            if let Some(s) = m.get("id").and_then(|x| x.as_str()).or_else(|| m.get("model").and_then(|x| x.as_str())) { out.push(s.to_string()); }
        }
    }
    Ok(out)
}

/// Run one prompt through an ACP harness, streaming text deltas to `on_delta`.
/// Returns full accumulated text. Owns the child end-to-end (single session).
pub async fn acp_prompt(
    bin: &Path, args: &[&str], cwd: &Path, prompt: &str, model: Option<&str>,
    mut on_delta: impl FnMut(&str) + Send,
) -> anyhow::Result<String> {
    let mut child = Command::new(bin).args(args).current_dir(cwd)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true).spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());

    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": 1, "clientCapabilities": {}, "clientInfo": {"name": "openbot-alt", "version": "0.1.0"}}});
    stdin.write_all(format!("{init}\n").as_bytes()).await?; stdin.flush().await?;
    let _ = read_until_id(&mut reader, 1, Duration::from_secs(30)).await;

    let mut new_params = json!({"cwd": cwd, "mcpServers": []});
    if let Some(m) = model { new_params["model"] = json!(m); }
    let news = json!({"jsonrpc": "2.0", "id": 2, "method": "session/new", "params": new_params});
    stdin.write_all(format!("{news}\n").as_bytes()).await?; stdin.flush().await?;
    let sess_resp = read_until_id(&mut reader, 2, Duration::from_secs(30)).await.unwrap_or(Value::Null);
    let session_id = sess_resp.pointer("/result/sessionId").and_then(|s| s.as_str())
        .or_else(|| sess_resp.pointer("/result/session_id").and_then(|s| s.as_str())).unwrap_or("").to_string();

    let prompt_req = json!({"jsonrpc": "2.0", "id": 3, "method": "session/prompt", "params": {
        "sessionId": session_id,
        "prompt": [{"type": "text", "text": prompt}]
    }});
    stdin.write_all(format!("{prompt_req}\n").as_bytes()).await?; stdin.flush().await?;

    let mut full = String::new();
    let mut line = String::new();
    loop {
        line.clear();
        let n = tokio::time::timeout(Duration::from_secs(600), reader.read_line(&mut line)).await
            .map_err(|_| anyhow::anyhow!("acp prompt timeout"))??;
        if n == 0 { break; }
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { continue };
        if v.get("id").and_then(|i| i.as_u64()) == Some(3) { break; }
        // notifications: session/update with update.content[].text or agent_message_delta-ish shapes
        if let Some(upd) = v.get("params").and_then(|p| p.get("update")) {
            let texts = extract_update_texts(upd);
            for t in texts { full.push_str(&t); on_delta(&t); }
        }
        // server->client request (permission etc.): reply minimal allow once
        if v.get("method").is_some() && v.get("id").is_some() {
            let rid = v.get("id").cloned().unwrap_or(Value::Null);
            let reply = json!({"jsonrpc": "2.0", "id": rid, "result": {"outcome": {"outcome": "selected", "optionId": "allow_once"}}});
            let _ = stdin.write_all(format!("{reply}\n").as_bytes()).await;
            let _ = stdin.flush().await;
        }
    }
    let _ = child.kill().await;
    Ok(full)
}

pub fn extract_update_texts(upd: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let kind = upd.get("sessionUpdate").and_then(|s| s.as_str()).unwrap_or("");
    if kind.contains("agent_message") || kind.contains("agentMessage") || kind.is_empty() || kind.contains("thought") {
        if let Some(content) = upd.get("content").and_then(|c| c.as_array()) {
            for c in content {
                if let Some(t) = c.get("text").and_then(|x| x.as_str()) { out.push(t.to_string()); }
            }
        } else if let Some(t) = upd.get("text").and_then(|x| x.as_str()) {
            out.push(t.to_string());
        }
    }
    out
}
