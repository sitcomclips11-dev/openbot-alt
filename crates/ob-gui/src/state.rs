//! Gui state + action/update (Elm-style): `update` mutates state and spawns
//! background HTTP work via `worker::*`; `view` (in view.rs) is pure and
//! reads poll-merged state. Direct port of the old Slint model/callbacks.

use crate::bot::{BotAnim, BotLayers};
use crate::theme::Pal;
use crate::worker::*;
use ob_core::bloub::Mood;
use ob_core::dotscope::DotScope;
use rs_lvgl_ui::{App, Theme, View};
use serde_json::{json, Value};
use std::sync::mpsc::Sender;
use std::time::Instant;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// All GUI actions. Variants carry owned ids/text (Clone required by the
/// framework — messages are cloned per click).
#[derive(Clone, Debug)]
pub enum GuiAction {
    Noop,
    Navigate(&'static str),
    OpenSettings,
    OpenSettingsSection(&'static str),
    AgentHover(String),
    AgentUnhover,
    DockHover(bool),
    CloseSettings,
    SettingsMode(&'static str),
    SettingsSection(&'static str),
    SettingsQuery(String),
    SettingsSearchSubmit,
    AgentSelected(String),
    CycleAgent,
    ModelQuery(String),
    SelectAndChat(String),
    ThreadsMic,
    AgentDeleted(String),
    AgentQuery(String),
    AgentsTab(&'static str),
    ClearAgentFilter,
    DraftChanged(String),
    SendMessage,
    ComposerKey(u32),
    ThreadsText(String),
    ThreadsSend,
    BotClicked,
    ModelMenuToggle,
    ModelPicked(String),
    PinToggle,
    SidebarToggle,
    RailMoreToggle,
    HelpToggle,
    MoreItem(&'static str),
    HelpItem(&'static str),
    PairToggle,
    PairNewCode,
    PairClose,
    ServerPicked(String),
    HarnessPicked(String),
    HarnessRefresh(String),
    HarnessDownload(String),
    HarnessCheck(String),
    ModelRowPicked(String),
    ShapeSet(&'static str),
    ColorSet(String),
    ExprSet(&'static str),
    BotStyleSet(&'static str),
    ThemeSet(bool),
    SettingsSetBool(&'static str, bool),
    SettingsSetStr(&'static str, String),
    SttDownload(String),
    SttSelect(String),
    GroqKey(String),
    GroqSave,
    TtsDownload(String),
    TtsSelectEngine(String),
    TtsSelectVoice(String),
    TtsTest(String),
    TtsVoicePlay(String),
    TtsSpeed(f64),
    VoiceRepliesToggle,
    StartupToggle(bool),
    CheckAllUpdates,
    NetworkUser(String),
    NetworkDomain(String),
    NetworkSave,
    TailscaleSetup,
    TunnelStart(&'static str),
    TunnelStop,
    MsgSpeak(String),
    MsgCopy(String),
    MsgDelete(String),
    MsgRetry(String),
    MsgHover(String),
    MsgUnhover,
    MicToggle,
    DictStop(bool),
    AttachFile,
    OpenFile(String),
    OpenUrl(&'static str),
    FilesTab(&'static str),
    FilesQuery(String),
    TemplatePicked(String, String, String, String), // name, instr, color_hex, shape
    NotchHover(bool),
    NotchClick,
    NotchOpenChat,
    DockSeat(String),
    DockClose,
    DockAdd,
    DockOpenChat,
    NewAgentOpen,
    NewAgentClose,
    NaName(String),
    NaInstr(String),
    NaModel(String),
    NaHarnessIdx(u32),
    NaColor(String),
    NaShape(&'static str),
    NaSuggestion(usize),
    CreateAgentSubmit,
    DefaultModelText(String),
    DefaultModelSave,
    DefaultHarnessIdx(u32),
}

pub struct NotchState {
    pub mode: String,
    pub title: String,
    pub subtitle: String,
    pub ear_mood: String,
    pub greeting_on: bool,
    pub w: f64,
    pub h: f64,
    pub vw: f64,
    pub vh: f64,
    pub hovered: bool,
    pub hover_since: Option<Instant>,
    pub leave_since: Option<Instant>,
    pub click_expanded: bool,
    pub started: Instant,
    pub last_step: Instant,
}

impl Default for NotchState {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            mode: "idle".into(), title: "OpenBot Alt".into(), subtitle: String::new(), ear_mood: String::new(),
            greeting_on: true, w: 268.0, h: 32.0, vw: 0.0, vh: 0.0, hovered: false,
            hover_since: None, leave_since: None, click_expanded: false, started: now, last_step: now,
        }
    }
}

impl NotchState {
    pub fn expanded(&self) -> bool {
        if self.click_expanded { return true; }
        if self.mode == "idle" || !self.hovered { return false; }
        self.hover_since.map(|t| t.elapsed() > std::time::Duration::from_millis(300)).unwrap_or(false)
    }
    fn target(&self) -> (f64, f64) {
        if self.expanded() { (420.0, 112.0) }
        else if self.hovered { (300.0, 40.0) }
        else { (268.0, 32.0) }
    }
    /// Spring step (open k224 / close k195, zeta=1) — ported timings.
    pub fn step(&mut self) {
        let now = Instant::now();
        let mut dt = now.duration_since(self.last_step).as_secs_f64();
        self.last_step = now;
        if !(0.0..0.1).contains(&dt) { dt = 0.012; }
        let (tw0, th0) = self.target();
        let hold = self.leave_since.map(|t| t.elapsed() < std::time::Duration::from_millis(100)).unwrap_or(false);
        let (tw, th) = if hold && self.expanded() { (420.0, 112.0) } else { (tw0, th0) };
        for _ in 0..2 {
            let d = dt / 2.0;
            for (x, v, tgt) in [(&mut self.w, &mut self.vw, tw), (&mut self.h, &mut self.vh, th)] {
                let k = if tgt > *x { 224.0f64 } else { 195.0 };
                let a = k * (tgt - *x) - 2.0 * k.sqrt() * *v;
                *v += a * d;
                *x += *v * d;
            }
        }
    }
    pub fn hold(&self) -> bool {
        self.leave_since.map(|t| t.elapsed() < std::time::Duration::from_millis(100)).unwrap_or(false)
    }
}

/// Greeting cycle (8s): wave in first ~3.5s; returns (text, rot_deg, scale_y).
/// Dingbats only — Montserrat has no color emoji (same constraint as Slint).
pub fn greeting_at(t: f64) -> (String, f64, f64) {
    // Montserrat in LVGL has no dingbat/emoji glyphs: ASCII-safe cycle.
    const EMOJIS: [&str; 4] = ["hi!", "hello", ":)", "hey!"];
    let cycle = 8.0;
    let idx = ((t / cycle) as usize) % 4;
    let phase = t % cycle;
    let rot = if phase < 3.5 {
        18.0 * (2.0 * std::f64::consts::PI * 2.2 * phase).sin() * (-1.8 * phase).exp()
    } else { 0.0 };
    let (emoji, scale_y) = if phase > cycle - 0.45 {
        let p = (phase - (cycle - 0.45)) / 0.45;
        let e = if p < 0.5 { EMOJIS[idx] } else { EMOJIS[(idx + 1) % 4] };
        (e.to_string(), (p * std::f64::consts::PI).cos().abs().max(0.05))
    } else {
        (EMOJIS[idx].to_string(), 1.0)
    };
    (emoji, rot, scale_y)
}

pub struct Gui {
    pub tx: Sender<WorkerMsg>,
    pub page: &'static str,
    pub sidebar_open: bool,
    pub rail_more_open: bool,
    pub help_open: bool,
    pub model_menu_open: bool,
    pub pinned: bool,
    // daemon data (poll-merged)
    pub agents: Vec<Value>,
    pub harnesses: Vec<Value>,
    pub models: Vec<Value>,
    pub messages: Vec<Value>,
    pub files: Vec<Value>,
    pub settings: Value,
    pub stt_status: Value,
    pub stt_models: Value,
    pub tts_engines: Vec<Value>,
    pub tunnels: Value,
    pub notch_v: Value,
    pub daemon_ok: bool,
    pub base: String,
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
    pub usage: Vec<(String, String, i32, i32)>,
    pub voice_on: bool,
    // local UI state
    pub draft: String,
    pub threads_text: String,
    pub agent_query: String,
    pub agents_tab: &'static str,
    pub files_tab: &'static str,
    pub files_query: String,
    pub settings_mode: &'static str,
    pub settings_section: &'static str,
    pub settings_query: String,
    pub dict_listening: bool,
    pub dict_partial: String,
    pub pair_open: bool,
    pub pair_code: String,
    pub pair_payload: String,
    pub status_line: String,
    pub status_until_ms: i64,
    pub network_user_text: String,
    pub network_domain_text: String,
    pub network_user_dirty: bool,
    pub network_domain_dirty: bool,
    pub groq_key_draft: String,
    pub default_model_text: String,
    pub default_model_dirty: bool,
    pub theme_dark: bool,
    last_msg_key: String,
    pub scroll_seq: i32,
    pub scroll_applied: i32,
    pub hover_msg: Option<String>,
    pub hover_agent: Option<String>,
    pub model_query: String,
    // new-agent dialog
    pub na_open: bool,
    pub na_name: String,
    pub na_instr: String,
    pub na_model: String,
    pub na_harness_idx: u32,
    pub na_color: String,
    pub na_shape: &'static str,
    // bot + dictation scope (advanced by main loop timers)
    pub bot: BotAnim,
    pub bot_layers: BotLayers,
    pub bot_t_quant: f64,
    pub scope: DotScope,
    pub scope_t: f64,
    pub sim_phase: f64,
    // notch + dock overlays
    pub notch: NotchState,
    pub dock_open_id: Option<String>,
    pub dock_hovered: bool,
}

impl Gui {
    pub fn new(tx: Sender<WorkerMsg>) -> Self {
        Self {
            tx,
            page: "chat",
            sidebar_open: true,
            rail_more_open: false,
            help_open: false,
            model_menu_open: false,
            pinned: false,
            agents: Vec::new(), harnesses: Vec::new(), models: Vec::new(), messages: Vec::new(), files: Vec::new(),
            settings: json!({}), stt_status: json!({}), stt_models: json!({}), tts_engines: Vec::new(), tunnels: json!({}), notch_v: json!({}),
            daemon_ok: false, base: String::new(),
            selected_id: String::new(), sel_name: String::new(), sel_harness: String::new(), sel_model: String::new(),
            sel_shape: "cercle".into(), sel_expr: "neutre".into(), sel_color: "#3b93f0".into(), sel_workspace: String::new(),
            mood: "idle".into(),
            tunnel_url: String::new(), cf_url: String::new(), ts_url: String::new(),
            ts_connected: false, cf_running: false, user_id: String::new(), domain: "bot.yellod.dpdns.org".into(),
            seats: Vec::new(), usage: Vec::new(), voice_on: false,
            draft: String::new(), threads_text: String::new(),
            agent_query: String::new(), agents_tab: "all",
            files_tab: "all", files_query: String::new(),
            settings_mode: "user", settings_section: "appearance", settings_query: String::new(),
            dict_listening: false, dict_partial: String::new(),
            pair_open: false, pair_code: String::new(), pair_payload: String::new(),
            status_line: "connecting to daemon...".into(), status_until_ms: 0,
            network_user_text: String::new(), network_domain_text: String::new(),
            network_user_dirty: false, network_domain_dirty: false,
            groq_key_draft: String::new(),
            default_model_text: String::new(), default_model_dirty: false,
            theme_dark: true,
            last_msg_key: String::new(), scroll_seq: 0, scroll_applied: 0,
            hover_msg: None,
            hover_agent: None,
            model_query: String::new(),
            na_open: false, na_name: String::new(), na_instr: String::new(), na_model: String::new(),
            na_harness_idx: 0, na_color: "#e5484d".into(), na_shape: "cercle",
            bot: BotAnim::new(), bot_layers: BotLayers::default(), bot_t_quant: -1.0,
            scope: DotScope::new(), scope_t: 0.0, sim_phase: 0.0,
            notch: NotchState::default(),
            dock_open_id: None, dock_hovered: false,
        }
    }

    pub fn pal(&self) -> Pal { Pal::new(self.theme_dark) }

    pub fn set_bool(&self, key: &str, default: bool) -> bool {
        self.settings.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
    }
    pub fn set_str(&self, key: &str, default: &str) -> String {
        self.settings.get(key).and_then(|v| v.as_str()).unwrap_or(default).to_string()
    }
    pub fn set_f64(&self, key: &str, default: f64) -> f64 {
        self.settings.get(key).and_then(|v| v.as_f64()).unwrap_or(default)
    }
    pub fn bot_style(&self) -> String { self.set_str("bot_style", "classic") }

    pub fn harness_ids(&self) -> Vec<String> {
        self.harnesses.iter().map(|h| h.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string()).collect()
    }
    pub fn thread_needs(&self) -> i32 { self.seats.iter().filter(|s| s.mood == "failed").count() as i32 }
    pub fn thread_working(&self) -> i32 { self.seats.iter().filter(|s| s.mood == "working").count() as i32 }
    pub fn thread_waiting(&self) -> i32 { self.seats.iter().filter(|s| s.mood == "waiting").count() as i32 }
    pub fn usage_totals(&self) -> (i32, i32, i32) {
        let u: i32 = self.usage.iter().map(|r| r.2).sum();
        let a: i32 = self.usage.iter().map(|r| r.3).sum();
        (u + a, u, a)
    }

    fn flash(&mut self, msg: String) {
        self.status_line = msg;
        self.status_until_ms = now_ms() + 4500;
    }

    pub fn apply_poll(&mut self, d: PollData) {
        self.daemon_ok = d.daemon_ok;
        self.base = d.base.clone();
        self.agents = d.agents;
        self.harnesses = d.harnesses;
        self.models = d.models;
        self.messages = d.messages;
        self.files = d.files;
        self.settings = d.settings;
        self.stt_status = d.stt_status;
        self.stt_models = d.stt_models;
        self.tts_engines = d.tts_engines;
        self.tunnels = d.tunnels;
        self.notch_v = d.notch;
        self.selected_id = d.selected_id;
        self.sel_name = d.sel_name;
        self.sel_harness = d.sel_harness;
        self.sel_model = d.sel_model;
        self.sel_shape = d.sel_shape;
        self.sel_expr = d.sel_expr;
        self.sel_color = d.sel_color;
        self.sel_workspace = d.sel_workspace;
        self.mood = d.mood;
        self.tunnel_url = d.tunnel_url;
        self.cf_url = d.cf_url;
        self.ts_url = d.ts_url;
        self.ts_connected = d.ts_connected;
        self.cf_running = d.cf_running;
        self.user_id = d.user_id;
        self.domain = d.domain;
        self.seats = d.seats;
        self.usage = d.usage;
        self.voice_on = d.voice_on;
        if !d.mic_partial.is_empty() || self.dict_listening {
            self.dict_partial = d.mic_partial;
        }
        // prefill network fields but never clobber typing (dirty flags)
        if !self.network_user_dirty { self.network_user_text = self.user_id.clone(); }
        if !self.network_domain_dirty { self.network_domain_text = self.domain.clone(); }
        if !self.default_model_dirty {
            self.default_model_text = self.set_str("default_model", "");
        }
        // theme (daemon setting is source of truth)
        let dark = self.set_str("theme", "dark") != "light";
        self.theme_dark = dark;
        // bot identity
        self.bot.shape = self.sel_shape.clone();
        self.bot.expr_id = self.sel_expr.clone();
        self.bot.color = self.sel_color.clone();
        self.bot.style = self.bot_style();
        self.bot.mood = if self.dict_listening { Mood::Listening } else { Mood::from_str(&self.mood) };
        // notch feed (from /api/notch)
        self.notch.title = self.notch_v.get("title").and_then(|v| v.as_str()).unwrap_or("OpenBot Alt").to_string();
        self.notch.subtitle = self.notch_v.get("subtitle").and_then(|v| v.as_str()).unwrap_or("").to_string();
        self.notch.mode = self.notch_v.get("mode").and_then(|v| v.as_str()).unwrap_or("idle").to_lowercase();
        self.notch.ear_mood = self.mood.clone();
        self.notch.greeting_on = self.set_bool("notch_greeting", true);
        // auto-scroll trigger (message count/selection changed)
        let msg_key = format!("{}:{}", self.selected_id, self.messages.len());
        if msg_key != self.last_msg_key {
            self.last_msg_key = msg_key;
            self.scroll_seq += 1;
        }
        // default status only when no flash active
        if now_ms() >= self.status_until_ms {
            let stt_dl = self.stt_status.get("downloaded").and_then(|v| v.as_bool()).unwrap_or(false);
            self.status_line = format!(
                "daemon {} - STT model {} - agents {}",
                self.base,
                if stt_dl { "downloaded" } else { "downloading..." },
                self.agents.len()
            );
        }
    }

    pub fn apply_worker(&mut self, msg: WorkerMsg) {
        match msg {
            WorkerMsg::Flash(m) => self.flash(m),
            WorkerMsg::PairReady { code, payload } => {
                self.pair_code = code;
                self.pair_payload = payload;
                self.pair_open = true;
            }
            WorkerMsg::ComposerAppend(path) => {
                if self.draft.trim().is_empty() {
                    self.draft = path;
                } else {
                    self.draft.push(' ');
                    self.draft.push_str(&path);
                }
            }
            WorkerMsg::AgentCreated(id) => {
                if !id.is_empty() {
                    self.na_open = false;
                }
            }
            WorkerMsg::Poll(_) => {}
        }
    }

    fn settings_post(&self, key: &'static str, value: Value) {
        spawn_action(self.tx.clone(), "/api/settings".into(), Some(json!({key: value})), "Setting saved".into());
    }

    fn send_current(&mut self, text: String) {
        if text.trim().is_empty() { return; }
        spawn_send_message(self.tx.clone(), text);
    }
}

impl App for Gui {
    type Action = GuiAction;

    fn update(&mut self, a: GuiAction) {
        match a {
            GuiAction::Noop => {}
            GuiAction::Navigate(p) => { self.page = p; self.rail_more_open = false; self.help_open = false; }
            GuiAction::OpenSettings => { self.page = "settings"; }
            GuiAction::OpenSettingsSection(sec) => {
                self.page = "settings";
                let local_secs = ["providers", "network", "about", "personality", "agentdefaults", "storage", "local-general"];
                self.settings_mode = if local_secs.contains(&sec) { "local" } else { "user" };
                self.settings_section = sec;
            }
            GuiAction::AgentHover(id) => { self.hover_agent = Some(id); }
            GuiAction::AgentUnhover => { self.hover_agent = None; }
            GuiAction::DockHover(h) => { self.dock_hovered = h; }
            GuiAction::CloseSettings => { self.page = "chat"; }
            GuiAction::SettingsMode(m) => {
                self.settings_mode = m;
                self.settings_section = if m == "local" { "local-general" } else { "general" };
            }
            GuiAction::SettingsSection(s) => { self.settings_section = s; }
            GuiAction::SettingsQuery(q) => { self.settings_query = q; }
            GuiAction::SettingsSearchSubmit => {
                let ql = self.settings_query.to_lowercase();
                let known: &[(&str, &str)] = &[
                    ("general", "general"), ("appearance", "appearance"), ("notification", "notifications"),
                    ("voice", "voice"), ("speech", "voice"), ("tts", "voice"), ("stt", "voice"), ("keyboard", "keyboard"),
                    ("app behavior", "appbehavior"), ("startup", "appbehavior"), ("tray", "appbehavior"),
                    ("dynamic island", "island"), ("notch", "island"), ("agent dock", "dock"), ("dock", "dock"),
                    ("update", "updates"), ("provider", "providers"), ("network", "network"), ("tunnel", "network"),
                    ("cloudflare", "network"), ("tailscale", "network"), ("pair", "network"), ("about", "about"),
                    ("personality", "personality"), ("default", "agentdefaults"), ("storage", "storage"), ("server", "local-general"),
                ];
                if let Some((_, sec)) = known.iter().find(|(pat, _)| ql.contains(pat)) {
                    let local_secs = ["providers", "network", "about", "personality", "agentdefaults", "storage", "local-general"];
                    self.settings_mode = if local_secs.contains(sec) { "local" } else { "user" };
                    self.settings_section = sec;
                } else {
                    self.flash(format!("No setting matching '{}'", self.settings_query));
                }
            }
            GuiAction::AgentSelected(id) => { persist_selected_agent(&id); }
            GuiAction::CycleAgent => {
                if !self.agents.is_empty() {
                    let ids: Vec<String> = self.agents.iter().map(|a| a.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string()).collect();
                    let cur = ids.iter().position(|i| i == &self.selected_id).unwrap_or(0);
                    let next = ids[(cur + 1) % ids.len()].clone();
                    persist_selected_agent(&next);
                }
            }
            GuiAction::ModelQuery(q) => { self.model_query = q; }
            GuiAction::SelectAndChat(id) => { persist_selected_agent(&id); self.page = "chat"; }
            GuiAction::ThreadsMic => { self.dict_listening = true; self.page = "chat"; }
            GuiAction::AgentDeleted(id) => {
                spawn_delete(self.tx.clone(), format!("/api/agents/{id}"), "Agent deleted".into());
            }
            GuiAction::AgentQuery(q) => { self.agent_query = q; }
            GuiAction::AgentsTab(t) => { self.agents_tab = t; }
            GuiAction::ClearAgentFilter => { self.agent_query.clear(); self.agents_tab = "all"; }
            GuiAction::DraftChanged(s) => { self.draft = s; }
            GuiAction::SendMessage => {
                let text = std::mem::take(&mut self.draft);
                self.send_current(text);
            }
            GuiAction::ComposerKey(k) => {
                // LV_KEY_ENTER / ESC via rs_lvgl key codes
                const ENTER: u32 = 10; // LV_KEY_ENTER ('\n') — SDL keyboard indev maps Return here
                const ESC: u32 = 27; // LV_KEY_ESC earlier? verified at compile via key consts below
                let enter = rs_lvgl::input_device::key::ENTER;
                let esc = rs_lvgl::input_device::key::ESC;
                let _ = (ENTER, ESC);
                if k == esc {
                    self.rail_more_open = false;
                    self.help_open = false;
                    self.model_menu_open = false;
                    if self.dict_listening { self.dict_listening = false; }
                } else if k == enter && self.set_str("send_shortcut", "enter") == "enter" {
                    let text = std::mem::take(&mut self.draft);
                    self.send_current(text);
                }
            }
            GuiAction::ThreadsText(s) => { self.threads_text = s; }
            GuiAction::ThreadsSend => {
                let text = std::mem::take(&mut self.threads_text);
                self.send_current(text);
            }
            GuiAction::BotClicked => { self.bot.poke(); }
            GuiAction::ModelMenuToggle => { self.model_menu_open = !self.model_menu_open; }
            GuiAction::ModelPicked(id) => {
                spawn_put_agent_field(self.tx.clone(), "model", json!(id));
                self.model_menu_open = false;
            }
            GuiAction::PinToggle => {
                self.pinned = !self.pinned;
                self.flash(if self.pinned { "Window pinned on top".into() } else { "Window unpinned".into() });
            }
            GuiAction::SidebarToggle => { self.sidebar_open = !self.sidebar_open; }
            GuiAction::RailMoreToggle => { self.rail_more_open = !self.rail_more_open; self.help_open = false; }
            GuiAction::HelpToggle => { self.help_open = !self.help_open; self.rail_more_open = false; }
            GuiAction::MoreItem(item) => {
                // destinations mirror the original rail "..." menu
                self.rail_more_open = false;
                match item {
                    "dashboard" => { self.page = "chat"; }
                    "workflows" => { self.page = "workflows"; }
                    "threads" => { self.page = "threads"; }
                    "usage" => { self.page = "usage"; }
                    "library" => { self.page = "files"; }
                    "providers" => {
                        self.page = "settings";
                        self.settings_mode = "local";
                        self.settings_section = "providers";
                    }
                    _ => {}
                }
            }
            GuiAction::HelpItem(item) => {
                self.help_open = false;
                match item {
                    "about" => { self.page = "settings"; self.settings_mode = "local"; self.settings_section = "about"; }
                    "networking" => spawn_open_url("https://github.com/sitcomclips11-dev/openbot-alt/blob/main/docs/networking.md".into()),
                    "issues" => spawn_open_url("https://github.com/sitcomclips11-dev/openbot-alt/issues/new".into()),
                    "feedback" => spawn_open_url("https://github.com/sitcomclips11-dev/openbot-alt/issues/new?title=Feedback".into()),
                    _ => {}
                }
            }
            GuiAction::PairToggle => {
                self.pair_open = !self.pair_open;
                if self.pair_open { spawn_pair(self.tx.clone()); }
            }
            GuiAction::PairNewCode => { spawn_pair(self.tx.clone()); }
            GuiAction::PairClose => { self.pair_open = false; }
            GuiAction::ServerPicked(url) => {
                persist_selected_base(&url);
                self.flash(format!("Switching to {url} ..."));
            }
            GuiAction::HarnessPicked(id) => { spawn_put_agent_field(self.tx.clone(), "harness", json!(id)); }
            GuiAction::HarnessRefresh(id) => spawn_action(self.tx.clone(), format!("/api/harnesses/{id}/models?refresh=1"), None, "Live models".into()),
            GuiAction::HarnessDownload(id) => spawn_action(self.tx.clone(), format!("/api/harnesses/{id}/download"), Some(json!({})), "Harness download".into()),
            GuiAction::HarnessCheck(id) => spawn_action(self.tx.clone(), format!("/api/harnesses/{id}/check-update"), Some(json!({})), "Update check".into()),
            GuiAction::ModelRowPicked(id) => { spawn_put_agent_field(self.tx.clone(), "model", json!(id)); }
            GuiAction::ShapeSet(s) => { spawn_put_agent_field(self.tx.clone(), "avatar_shape", json!(s)); }
            GuiAction::ColorSet(hex) => { spawn_put_agent_field(self.tx.clone(), "avatar_color", json!(hex)); }
            GuiAction::ExprSet(e) => { spawn_put_agent_field(self.tx.clone(), "avatar_expression", json!(e)); }
            GuiAction::BotStyleSet(s) => { self.settings_post("bot_style", json!(s)); }
            GuiAction::ThemeSet(dark) => {
                self.theme_dark = dark;
                self.settings_post("theme", json!(if dark { "dark" } else { "light" }));
            }
            GuiAction::SettingsSetBool(key, v) => { self.settings_post(key, json!(v)); }
            GuiAction::SettingsSetStr(key, v) => { self.settings_post(key, json!(v)); }
            GuiAction::SttDownload(id) => spawn_action(self.tx.clone(), "/api/stt/model/download".into(), Some(json!({"model": id})), "STT model download".into()),
            GuiAction::SttSelect(id) => self.settings_post("stt_model", json!(id)),
            GuiAction::GroqKey(s) => { self.groq_key_draft = s; }
            GuiAction::GroqSave => {
                let label = if self.groq_key_draft.trim().is_empty() { "Groq key cleared" } else { "Groq key saved" };
                let key = std::mem::take(&mut self.groq_key_draft);
                spawn_action(self.tx.clone(), "/api/settings".into(), Some(json!({"groq_api_key": key})), label.into());
            }
            GuiAction::TtsDownload(id) => spawn_action(self.tx.clone(), "/api/tts/download".into(), Some(json!({"engine": id})), "TTS engine download".into()),
            GuiAction::TtsSelectEngine(id) => {
                spawn_action(self.tx.clone(), "/api/settings".into(), Some(json!({"tts_engine": id, "tts_voice": ""})), "TTS engine selection".into());
            }
            GuiAction::TtsSelectVoice(id) => self.settings_post("tts_voice", json!(id)),
            GuiAction::TtsTest(voice) => {
                let engine = self.set_str("tts_engine", "kokoro");
                let voice = if voice.is_empty() { self.set_str("tts_voice", "") } else { voice };
                spawn_speak(self.tx.clone(), engine, voice, self.set_f64("tts_speed", 1.0), "Hello, this is a voice test from OpenBot Alt.".into());
            }
            GuiAction::TtsSpeed(v) => { self.settings_post("tts_speed", json!(v)); }
            GuiAction::TtsVoicePlay(voice) => {
                // old row behaviour: select the voice AND test it in one click
                self.settings_post("tts_voice", json!(voice.clone()));
                let engine = self.set_str("tts_engine", "kokoro");
                spawn_speak(self.tx.clone(), engine, voice, self.set_f64("tts_speed", 1.0), "Hello, this is a voice test from OpenBot Alt.".into());
            }
            GuiAction::VoiceRepliesToggle => {
                let on = toggle_voice_replies_file();
                self.voice_on = on;
                self.flash(if on { "Voice replies on - new answers will be read aloud".into() } else { "Voice replies off".into() });
            }
            GuiAction::StartupToggle(on) => {
                spawn_startup(self.tx.clone(), on);
                self.settings_post("launch_at_startup", json!(on));
            }
            GuiAction::CheckAllUpdates => spawn_check_all(self.tx.clone()),
            GuiAction::NetworkUser(s) => { self.network_user_text = s; self.network_user_dirty = true; }
            GuiAction::NetworkDomain(s) => { self.network_domain_text = s; self.network_domain_dirty = true; }
            GuiAction::NetworkSave => {
                self.network_user_dirty = false;
                self.network_domain_dirty = false;
                let domain = if self.network_domain_text.trim().is_empty() { self.domain.clone() } else { self.network_domain_text.clone() };
                spawn_action(self.tx.clone(), "/api/settings".into(),
                    Some(json!({"user_id": self.network_user_text.clone(), "tunnel_domain": domain})), "Network settings".into());
            }
            GuiAction::TailscaleSetup => spawn_tailscale_setup(),
            GuiAction::TunnelStart(mode) => spawn_action(self.tx.clone(), "/api/tunnels/cloudflare/start".into(), Some(json!({"mode": mode})), "Cloudflare tunnel".into()),
            GuiAction::TunnelStop => spawn_action(self.tx.clone(), "/api/tunnels/cloudflare/stop".into(), Some(json!({})), "Cloudflare tunnel stop".into()),
            GuiAction::MsgSpeak(text) => {
                let engine = self.set_str("tts_engine", "kokoro");
                let voice = self.set_str("tts_voice", "");
                spawn_speak(self.tx.clone(), engine, voice, self.set_f64("tts_speed", 1.0), text);
            }
            GuiAction::MsgCopy(text) => spawn_copy(self.tx.clone(), text),
            GuiAction::MsgDelete(id) => {
                let sel = self.selected_id.clone();
                spawn_delete(self.tx.clone(), format!("/api/agents/{sel}/messages/{id}"), "Message deleted".into());
            }
            GuiAction::MsgRetry(id) => {
                spawn_retry(self.tx.clone(), self.selected_id.clone(), id);
            }
            GuiAction::MsgHover(id) => { self.hover_msg = Some(id); }
            GuiAction::MsgUnhover => { self.hover_msg = None; }
            GuiAction::MicToggle => {
                self.dict_listening = !self.dict_listening;
                if self.dict_listening { self.bot.mood = Mood::Listening; }
            }
            GuiAction::DictStop(send) => {
                self.dict_listening = false;
                if send {
                    #[cfg(feature = "stt-live")]
                    {
                        let text = self.dict_partial.clone();
                        if !text.is_empty() { self.send_current(text); }
                    }
                    #[cfg(not(feature = "stt-live"))]
                    let _ = send;
                }
                self.dict_partial.clear();
            }
            GuiAction::AttachFile => spawn_attach(self.tx.clone()),
            GuiAction::OpenFile(name) => spawn_open_file(self.tx.clone(), name),
            GuiAction::OpenUrl(url) => spawn_open_url(url.to_string()),
            GuiAction::FilesTab(t) => { self.files_tab = t; }
            GuiAction::FilesQuery(q) => { self.files_query = q; }
            GuiAction::TemplatePicked(name, instr, color, shape) => {
                let harness = self.harness_ids().into_iter().next().unwrap_or_else(|| "opencode".into());
                spawn_create_agent(self.tx.clone(), name, harness, String::new(), instr, color, shape);
                self.page = "chat";
            }
            GuiAction::NotchHover(h) => {
                let n = &mut self.notch;
                n.hovered = h;
                if h { n.hover_since = Some(Instant::now()); n.leave_since = None; }
                else { n.leave_since = Some(Instant::now()); }
            }
            GuiAction::NotchClick => { self.notch.click_expanded = !self.notch.click_expanded; }
            GuiAction::NotchOpenChat => { self.page = "chat"; }
            GuiAction::DockSeat(id) => {
                if self.dock_open_id.as_deref() == Some(id.as_str()) { self.dock_open_id = None; }
                else { self.dock_open_id = Some(id); }
            }
            GuiAction::DockClose => { self.dock_open_id = None; }
            GuiAction::DockAdd => { self.open_new_agent(); }
            GuiAction::DockOpenChat => {
                if let Some(id) = self.dock_open_id.clone() {
                    persist_selected_agent(&id);
                }
                self.page = "chat";
            }
            GuiAction::NewAgentOpen => { self.open_new_agent(); }
            GuiAction::NewAgentClose => { self.na_open = false; }
            GuiAction::NaName(s) => { self.na_name = s; }
            GuiAction::NaInstr(s) => { self.na_instr = s; }
            GuiAction::NaModel(s) => { self.na_model = s; }
            GuiAction::NaHarnessIdx(i) => { self.na_harness_idx = i; }
            GuiAction::NaColor(hex) => { self.na_color = hex; }
            GuiAction::NaShape(s) => { self.na_shape = s; }
            GuiAction::NaSuggestion(i) => {
                let sugs: [(&str, &str, &str, &str); 3] = [
                    ("Inbox Helper", "You are an inbox helper: triage messages, draft replies in my voice, and keep follow-ups from slipping. Ask before sending anything externally.", "#e152b0", "galet"),
                    ("Trip Planner", "You are a trip planner: compare routes, stays and costs, then build practical day-by-day itineraries with times and backups.", "#3b93f0", "triangle"),
                    ("Personal Organizer", "You are a personal organizer: turn notes, errands and tasks into a simple ordered plan, and keep it updated as things change.", "#f0b429", "hexagone"),
                ];
                if let Some((name, instr, color, shape)) = sugs.get(i) {
                    self.na_name = name.to_string();
                    self.na_instr = instr.to_string();
                    self.na_color = color.to_string();
                    self.na_shape = match *shape {
                        "galet" => "galet", "triangle" => "triangle", "hexagone" => "hexagone",
                        "squircle" => "squircle", "capsule" => "capsule", "nuage" => "nuage", "carre" => "carre",
                        "losange" => "losange", "pentagone" => "pentagone", "fantome" => "fantome", "meduse" => "meduse",
                        "poulpe" => "poulpe", _ => "cercle",
                    };
                }
            }
            GuiAction::CreateAgentSubmit => {
                let name = if self.na_name.trim().is_empty() { "New agent".to_string() } else { self.na_name.clone() };
                let ids = self.harness_ids();
                let harness = ids.get(self.na_harness_idx as usize).cloned().unwrap_or_else(|| "opencode".into());
                spawn_create_agent(self.tx.clone(), name, harness, self.na_model.clone(), self.na_instr.clone(), self.na_color.clone(), self.na_shape.to_string());
            }
            GuiAction::DefaultModelText(s) => { self.default_model_text = s; self.default_model_dirty = true; }
            GuiAction::DefaultModelSave => {
                self.default_model_dirty = false;
                let v = self.default_model_text.clone();
                spawn_action(self.tx.clone(), "/api/settings".into(), Some(json!({"default_model": v})), "Setting saved".into());
            }
            GuiAction::DefaultHarnessIdx(i) => {
                let ids = self.harness_ids();
                if let Some(id) = ids.get(i as usize) {
                    let id = id.clone();
                    self.settings_post("default_harness", json!(id));
                }
            }
        }
    }

    fn view(&self, _theme: &Theme) -> View<GuiAction> {
        crate::view::root_view(self)
    }

    fn overlay(&self, _theme: &Theme) -> Option<View<GuiAction>> {
        crate::view::overlay_view(self)
    }
}

impl Gui {
    fn open_new_agent(&mut self) {
        self.na_open = true;
        // defaults from Agent-defaults settings (upstream creation page parity)
        if self.na_model.is_empty() {
            self.na_model = self.set_str("default_model", "");
        }
        let def_h = self.set_str("default_harness", "opencode");
        if let Some(i) = self.harness_ids().iter().position(|h| h == &def_h) {
            self.na_harness_idx = i as u32;
        }
    }
}
