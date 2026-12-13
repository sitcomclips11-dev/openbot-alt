use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub bind_addr: String,     // default 127.0.0.1 (tunnel exposes it); "0.0.0.0" for LAN
    pub port: u16,
    pub user_id: String,       // for cloudflare sub-url: https://<user_id>.<domain>
    pub tunnel_domain: String, // e.g. openbot.run-style own domain; empty = quick tunnel
    pub cloudflare_tunnel_name: String,
    #[serde(default)]
    pub cloudflare_autostart: bool, // start the named tunnel with the daemon (needs credentials provisioned)
    pub prefer_tailscale: bool,
    pub auto_download_harnesses: bool,
    pub auto_download_stt_on_first_run: bool,
    pub stt_always_on_clean_mode: bool,
    pub keep_running_in_background: bool, // tray visibility when GUI closes
    pub hour_checks: bool,                // hourly harness update checks (openbot parity)
    #[serde(default = "default_stt_model")]
    pub stt_model: String, // cohere-nano-450m (cpu) | cohere-2b (gpu)
    #[serde(default)]
    pub groq_api_key: String, //cloud Whisper fallback; env GROQ_API_KEY overrides
    #[serde(default = "default_tts_engine")]
    pub tts_engine: String, // kokoro | pocket | supertonic
    #[serde(default)]
    pub tts_voice: String,
    #[serde(default = "default_bot_style")]
    pub bot_style: String, // classic | felt (exact OpenBot felt look)
    #[serde(default = "default_theme")]
    pub theme: String, // dark | light (GUI colour theme)
    #[serde(default)]
    pub pairing_tokens_sha256: Vec<String>,
    #[serde(default)]
    pub custom_acp_agents: Vec<CustomAcpAgent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomAcpAgent {
    pub id: String,
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
}

fn default_stt_model() -> String { "cohere-nano-450m".into() }
fn default_tts_engine() -> String { "kokoro".into() }
fn default_bot_style() -> String { "classic".into() }
fn default_theme() -> String { "dark".into() }

impl Default for Config {
    fn default() -> Self {
        Self {
            bind_addr: "127.0.0.1".into(),
            port: crate::protocol::DEFAULT_PORT,
            user_id: String::new(),
            // Primary public host (Cloudflare named tunnel ingress):
            // https://bot.yellod.dpdns.org — per-user installs add their
            // user_id as a further subdomain: https://<user_id>.bot.yellod.dpdns.org
            tunnel_domain: "bot.yellod.dpdns.org".into(),
            cloudflare_tunnel_name: "openbot-alt".into(),
            cloudflare_autostart: false,
            prefer_tailscale: false,
            auto_download_harnesses: false,
            auto_download_stt_on_first_run: true,
            stt_always_on_clean_mode: true,
            keep_running_in_background: true,
            hour_checks: true,
            stt_model: default_stt_model(),
            groq_api_key: String::new(),
            tts_engine: default_tts_engine(),
            tts_voice: String::new(),
            bot_style: default_bot_style(),
            theme: default_theme(),
            pairing_tokens_sha256: Vec::new(),
            custom_acp_agents: Vec::new(),
        }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        crate::config_dir().join("config.json")
    }
    pub fn load_or_default() -> Self {
        let path = Self::path();
        match std::fs::read_to_string(&path) {
            Ok(s) => match serde_json::from_str(&s) {
                Ok(v) => v,
                Err(e) => {
                    let q = path.with_extension(format!("json.corrupt-{}", chrono::Utc::now().timestamp()));
                    let _ = std::fs::rename(&path, &q);
                    eprintln!("openbot-alt: config.json is corrupt ({e}); quarantined to {} — using defaults", q.display());
                    Self::default()
                }
            },
            Err(_) => Self::default(),
        }
    }
    pub fn save(&self) -> anyhow::Result<()> {
        let p = Self::path();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        if let Ok(f) = std::fs::File::open(&tmp) { let _ = f.sync_all(); }
        std::fs::rename(&tmp, &p)?;
        Ok(())
    }
    /// Normalize a user-entered domain/host: strip scheme, path and trailing dots.
    pub fn normalize_host(s: &str) -> String {
        let s = s.trim().trim_start_matches("https://").trim_start_matches("http://");
        let s = s.split('/').next().unwrap_or("");
        s.trim_end_matches('.').trim().to_string()
    }

    /// Cloudflare public URL. Primary install (no user_id) is the apex
    /// tunnel host itself, e.g. `https://bot.yellod.dpdns.org`; each user
    /// gets a further subdomain `https://<user_id>.<tunnel_domain>`.
    pub fn cloudflare_public_url(&self) -> Option<String> {
        let domain = Self::normalize_host(&self.tunnel_domain);
        if domain.is_empty() {
            return None;
        }
        let user = self.user_id.trim();
        if user.is_empty() {
            Some(format!("https://{domain}"))
        } else {
            Some(format!("https://{user}.{domain}"))
        }
    }
}
