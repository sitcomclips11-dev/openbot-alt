//! Wire protocol shared by daemon (:4319), Slint GUI and the Kotlin Android
//! client. JSON, versioned. Keep field names identical in
//! `android/.../data/Protocol.kt`.

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;
pub const DEFAULT_PORT: u16 = 4319;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub instructions: String,
    /// harness id: codex|claude|grok|opencode|gemini|cursor|cline|kimi|devin|copilot|mistral|hermes|pi|muse|custom-acp|openai-compat
    pub harness: String,
    pub model: String,
    pub reasoning_effort: String,
    pub workspace: String,
    pub avatar_seed: String,
    pub avatar_hue: Option<i32>,
    pub avatar_color: Option<String>,
    pub avatar_shape: String,
    pub avatar_expression: String,
    pub created_at: i64,
    pub archived: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatMessage {
    pub id: String,
    pub agent_id: String,
    pub role: String, // user|assistant|system|tool
    pub text: String,
    pub ts: i64,
    /// pending|running|done|failed|cancelled (user messages in FIFO queue)
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SendMessageRequest {
    pub text: String,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairStartResponse {
    pub code: String,
    pub server_url: String,
    pub expires_at: i64,
    /// payload for QR: `openbot-alt://pair?url=…&code=…`
    pub qr_payload: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairRequest {
    pub code: String,
    #[serde(default)]
    pub device_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairResponse {
    pub token: String,
    pub server_url: String,
    pub protocol_version: u32,
}

/// Server→client push events on `/ws`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerEvent {
    pub kind: String, // message.delta|message.done|agent.state|harness.update|notch|dictation.level|tunnel.update|stt.status
    pub agent_id: Option<String>,
    pub payload: serde_json::Value,
}

/// Dynamic-island / notch presentation (mirrors openbot presentation modes).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum NotchMode {
    Idle,
    Working,
    Waiting,
    Failed,
    Responded,
    Connecting,
    Listening,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotchPresentation {
    pub mode: NotchMode,
    pub agent_id: Option<String>,
    pub title: String,
    pub subtitle: String,
    pub priority: i32,
}
