//! Harness registry — mirrors openbot's provider recognition.
//!
//! OpenBot (docs/architecture/providers.md + native-runtime.lock.json):
//! every provider resolves binary as (1) `OPENBOT_<X>_PATH` env override,
//! (2) its managed download in the app data dir, (3) system CLI on PATH.
//! It checks for newer upstream releases at startup + hourly, downloads the
//! latest upstream into its *managed* store without touching the system CLI,
//! and reads the model catalogue *live* from each harness (Codex app-server
//! `model/list`, ACP `session/new`, `opencode models`, Ollama/LM Studio
//! HTTP probe) instead of hard-coding model lists.
//! This module implements exactly that, in Rust.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(transparent)]
pub struct HarnessId(pub String);
impl std::fmt::Display for HarnessId { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.0) } }
impl From<&str> for HarnessId { fn from(s: &str) -> Self { Self(s.into()) } }

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessKind {
    /// Codex app-server JSON-RPC (stdio)
    CodexAppServer,
    /// Generic Agent Client Protocol (JSON-RPC stdio) — cursor/cline/kimi/devin/copilot/mistral/hermes/gemini/pi/…
    Acp,
    /// CLI models/prompt (`opencode models`, `opencode run`, …)
    Cli,
    /// OpenAI-compatible HTTP endpoint (custom endpoint / Ollama / LM Studio)
    OpenAiCompat,
}

#[derive(Debug, Clone)]
pub struct HarnessDef {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: HarnessKind,
    /// candidate binary names on PATH (first hit wins), `bin/name`
    pub binaries: &'static [&'static str],
    pub env_overrides: &'static [&'static str],
    pub version_args: &'static [&'static str],
    /// ACP server invocation if kind==Acp
    pub acp_args: &'static [&'static str],
    /// managed-download source
    pub install: InstallSource,
    pub github_repo: Option<&'static str>,
    pub npm_package: Option<&'static str>,
    /// curated fallback models (used only when live pull fails; marked source=curated)
    pub fallback_models: &'static [&'static str],
    pub sign_in_hint: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InstallSource { GithubRelease, Npm, Script, Manual }

pub const HARNESSES: &[HarnessDef] = &[
    HarnessDef { id: "codex", name: "Codex", kind: HarnessKind::CodexAppServer, binaries: &["codex"], env_overrides: &["OPENBOT_CODEX_PATH", "OPENBOT_ALT_CODEX_PATH"], version_args: &["--version"], acp_args: &[], install: InstallSource::GithubRelease, github_repo: Some("openai/codex"), npm_package: Some("@openai/codex"), fallback_models: &["gpt-5-codex", "gpt-5"], sign_in_hint: "codex login" },
    HarnessDef { id: "claude", name: "Claude Code", kind: HarnessKind::Cli, binaries: &["claude"], env_overrides: &["OPENBOT_CLAUDE_PATH", "OPENBOT_ALT_CLAUDE_PATH"], version_args: &["--version"], acp_args: &[], install: InstallSource::Npm, github_repo: None, npm_package: Some("@anthropic-ai/claude-code"), fallback_models: &["claude-sonnet-4-5", "claude-opus-4-1"], sign_in_hint: "claude (browser sign-in on first run)" },
    HarnessDef { id: "grok", name: "Grok CLI", kind: HarnessKind::Cli, binaries: &["grok"], env_overrides: &["OPENBOT_GROK_PATH", "OPENBOT_ALT_GROK_PATH"], version_args: &["--version"], acp_args: &[], install: InstallSource::Script, github_repo: None, npm_package: None, fallback_models: &["grok-4", "grok-code-fast-1"], sign_in_hint: "grok login / XAI_API_KEY" },
    HarnessDef { id: "opencode", name: "OpenCode", kind: HarnessKind::Cli, binaries: &["opencode"], env_overrides: &["OPENBOT_OPENCODE_PATH", "OPENBOT_ALT_OPENCODE_PATH"], version_args: &["--version"], acp_args: &["acp"], install: InstallSource::GithubRelease, github_repo: Some("anomalyco/opencode"), npm_package: Some("opencode-ai"), fallback_models: &["opencode-go/muse-spark-1.1"], sign_in_hint: "opencode auth login (free models need no account)" },
    HarnessDef { id: "gemini", name: "Gemini (Antigravity)", kind: HarnessKind::Acp, binaries: &["antigravity"], env_overrides: &["OPENBOT_ANTIGRAVITY_PATH", "OPENBOT_ALT_GEMINI_PATH"], version_args: &["--version"], acp_args: &["acp"], install: InstallSource::Manual, github_repo: None, npm_package: None, fallback_models: &["gemini-2.5-pro"], sign_in_hint: "Google sign-in in desktop browser (callback 127.0.0.1)" },
    HarnessDef { id: "cursor", name: "Cursor CLI", kind: HarnessKind::Acp, binaries: &["cursor-agent"], env_overrides: &["OPENBOT_CURSOR_PATH", "OPENBOT_ALT_CURSOR_PATH"], version_args: &["--version"], acp_args: &["acp"], install: InstallSource::Script, github_repo: None, npm_package: None, fallback_models: &["auto"], sign_in_hint: "CURSOR_API_KEY / browser sign-in" },
    HarnessDef { id: "cline", name: "Cline CLI", kind: HarnessKind::Acp, binaries: &["cline"], env_overrides: &["OPENBOT_CLINE_PATH", "OPENBOT_ALT_CLINE_PATH"], version_args: &["--version"], acp_args: &["--acp"], install: InstallSource::Npm, github_repo: None, npm_package: Some("cline"), fallback_models: &[], sign_in_hint: "CLINE_API_KEY / cline sign-in" },
    HarnessDef { id: "kimi", name: "Kimi Code", kind: HarnessKind::Acp, binaries: &["kimi"], env_overrides: &["OPENBOT_KIMI_PATH", "OPENBOT_ALT_KIMI_PATH"], version_args: &["--version"], acp_args: &["acp"], install: InstallSource::GithubRelease, github_repo: Some("MoonshotAI/kimi-cli"), npm_package: None, fallback_models: &["kimi-k2"], sign_in_hint: "kimi login" },
    HarnessDef { id: "devin", name: "Devin CLI", kind: HarnessKind::Acp, binaries: &["devin"], env_overrides: &["OPENBOT_DEVIN_PATH", "OPENBOT_ALT_DEVIN_PATH"], version_args: &["--version"], acp_args: &["acp"], install: InstallSource::Manual, github_repo: None, npm_package: None, fallback_models: &[], sign_in_hint: "Devin account sign-in" },
    HarnessDef { id: "copilot", name: "Muse CLI", kind: HarnessKind::Acp, binaries: &["copilot"], env_overrides: &["OPENBOT_COPILOT_PATH", "OPENBOT_ALT_COPILOT_PATH"], version_args: &["--version"], acp_args: &["--acp"], install: InstallSource::Manual, github_repo: None, npm_package: None, fallback_models: &[], sign_in_hint: "GitHub/Copilot plan sign-in (system keychain)" },
    HarnessDef { id: "mistral", name: "Mistral Vibe", kind: HarnessKind::Acp, binaries: &["vibe-acp", "mistral-vibe"], env_overrides: &["OPENBOT_MISTRAL_PATH", "OPENBOT_ALT_MISTRAL_PATH"], version_args: &["--version"], acp_args: &[], install: InstallSource::Manual, github_repo: Some("mistralai/mistral-vibe"), npm_package: None, fallback_models: &["mistral-medium-3.5"], sign_in_hint: "MISTRAL_API_KEY" },
    HarnessDef { id: "hermes", name: "Hermes Agent", kind: HarnessKind::Acp, binaries: &["hermes"], env_overrides: &["OPENBOT_HERMES_PATH", "OPENBOT_ALT_HERMES_PATH"], version_args: &["--version"], acp_args: &["acp"], install: InstallSource::Script, github_repo: None, npm_package: None, fallback_models: &[], sign_in_hint: "hermes setup / hermes auth add nous (nouser-managed, never auto-updated by openbot)" },
    HarnessDef { id: "pi", name: "Pi", kind: HarnessKind::Cli, binaries: &["pi"], env_overrides: &["OPENBOT_PI_PATH", "OPENBOT_ALT_PI_PATH"], version_args: &["--version"], acp_args: &[], install: InstallSource::Npm, github_repo: None, npm_package: Some("@mariozechner/pi-coding-agent"), fallback_models: &[], sign_in_hint: "see pi docs" },
    HarnessDef { id: "muse", name: "Muse", kind: HarnessKind::Cli, binaries: &["muse"], env_overrides: &["OPENBOT_MUSE_PATH", "OPENBOT_ALT_MUSE_PATH"], version_args: &["--version"], acp_args: &[], install: InstallSource::Manual, github_repo: None, npm_package: None, fallback_models: &[], sign_in_hint: "see muse docs" },
    HarnessDef { id: "ollama", name: "Ollama (local)", kind: HarnessKind::OpenAiCompat, binaries: &["ollama"], env_overrides: &["OPENBOT_ALT_OLLAMA_PATH"], version_args: &["--version"], acp_args: &[], install: InstallSource::Manual, github_repo: Some("ollama/ollama"), npm_package: None, fallback_models: &[], sign_in_hint: "ollama serve (http://127.0.0.1:11434)" },
    HarnessDef { id: "lmstudio", name: "LM Studio (local)", kind: HarnessKind::OpenAiCompat, binaries: &[], env_overrides: &[], version_args: &[], acp_args: &[], install: InstallSource::Manual, github_repo: None, npm_package: None, fallback_models: &[], sign_in_hint: "LM Studio server (http://127.0.0.1:1234)" },
];

pub fn harness_def(id: &str) -> Option<&'static HarnessDef> { HARNESSES.iter().find(|h| h.id == id) }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessInfo {
    pub id: String,
    pub name: String,
    pub kind: HarnessKind,
    pub installed: bool,
    pub source: String, // env-override|managed|system|not-installed
    pub binary_path: Option<String>,
    pub version: Option<String>,
    pub managed_version: Option<String>,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub installable: bool,
    pub sign_in_hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub harness_id: String,
    pub id: String,
    pub name: String,
    pub provider: Option<String>,
    pub is_free: bool,
    pub source: String, // live:<method>|curated|config-file
    pub fetched_at: i64,
}

pub fn runtimes_dir() -> PathBuf { crate::data_dir().join("runtimes") }
pub fn managed_binary(id: &str, exe: &str) -> PathBuf { runtimes_dir().join(id).join("bin").join(exe) }

pub fn which(binary: &str) -> Option<PathBuf> {
    if binary.contains('/') || binary.contains('\\') {
        let p = PathBuf::from(binary);
        return if p.exists() { Some(p) } else { None };
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let mut cand = dir.join(binary);
        if cand.exists() { return Some(cand); }
        if cfg!(windows) {
            for ext in [".exe", ".cmd", ".bat"] {
                cand.set_extension(ext.trim_start_matches('.'));
                if cand.exists() { return Some(cand); }
                cand = dir.join(binary);
            }
        }
    }
    // common user install spots (openbot checks managed + system; these cover ~/.opencode/bin etc.)
    let home = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf());
    if let Some(h) = home {
        for sub in [".opencode/bin", ".local/bin", ".npm-global/bin", ".bun/bin"] {
            let cand = h.join(sub).join(binary);
            if cand.exists() { return Some(cand); }
        }
    }
    None
}

pub async fn run_capture(bin: &Path, args: &[&str], timeout: Duration) -> anyhow::Result<String> {
    let out = tokio::time::timeout(timeout, Command::new(bin).args(args)
        .stdin(Stdio::null()).stderr(Stdio::piped()).output()).await
        .map_err(|_| anyhow::anyhow!("timeout running {bin:?} {args:?}"))??;
    let mut s = String::from_utf8_lossy(&out.stdout).to_string();
    if s.trim().is_empty() { s = String::from_utf8_lossy(&out.stderr).to_string(); }
    Ok(s)
}

pub fn parse_version(text: &str) -> Option<String> {
    // first semver-ish token in --version output
    for tok in text.split(|c: char| c.is_whitespace() || c == ',' || c == '(') {
        let t = tok.trim().trim_start_matches('v').trim_start_matches('V');
        if let Ok(_v) = semver::Version::parse(t) { return Some(t.to_string()); }
        if let Ok(v) = semver::Version::parse(&format!("{t}.0")) { let _ = v; }
        // loose: digits.digits(.digits)
        let parts: Vec<&str> = t.split('.').collect();
        if parts.len() >= 2 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit() || c == '-')) {
            return Some(t.to_string());
        }
    }
    None
}

pub fn version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let pa = |s: &str| s.trim_start_matches('v').split('-').next().unwrap_or(s).split('.')
        .map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (x, y) = (pa(a), pa(b));
    for i in 0..x.len().max(y.len()) {
        let ord = (*x.get(i).unwrap_or(&0)).cmp(y.get(i).unwrap_or(&0));
        if ord != std::cmp::Ordering::Equal { return ord; }
    }
    std::cmp::Ordering::Equal
}

pub struct HarnessRegistry {
    pub custom: Vec<crate::config::CustomAcpAgent>,
}

impl HarnessRegistry {
    pub fn new(custom: Vec<crate::config::CustomAcpAgent>) -> Self { Self { custom } }

    /// Resolve per openbot precedence: env override > managed > system PATH.
    pub fn resolve(&self, def: &HarnessDef) -> (Option<PathBuf>, String) {
        for var in def.env_overrides {
            if let Ok(p) = std::env::var(var) {
                if !p.is_empty() { return (Some(PathBuf::from(p)), "env-override".into()); }
            }
        }
        for bin in def.binaries {
            let cand = managed_binary(def.id, bin);
            let cand_exe = if cfg!(windows) { cand.with_extension("exe") } else { cand };
            if cand_exe.exists() { return (Some(cand_exe), "managed".into()); }
        }
        // Upstream parity: Antigravity is NEVER resolved from PATH — the
        // `antigravity` command on PATH is the editor app (its --version
        // launches the GUI). Only explicit env override or managed CLI.
        if def.id == "gemini" { return (None, "not-installed".into()); }
        for bin in def.binaries {
            if let Some(p) = which(bin) { return (Some(p), "system".into()); }
        }
        (None, "not-installed".into())
    }

    pub async fn detect_one(&self, def: &HarnessDef) -> HarnessInfo {
        let (path, source) = self.resolve(def);
        let mut version = None;
        if let Some(p) = &path {
            if !def.version_args.is_empty() {
                if let Ok(out) = run_capture(p, def.version_args, Duration::from_secs(5)).await {
                    version = parse_version(&out);
                }
            }
        }
        HarnessInfo {
            id: def.id.into(), name: def.name.into(), kind: def.kind,
            installed: path.is_some(), source,
            binary_path: path.map(|p| p.to_string_lossy().into_owned()),
            version, managed_version: None, latest_version: None, update_available: false,
            installable: def.github_repo.is_some() || def.npm_package.is_some(),
            sign_in_hint: def.sign_in_hint.into(),
        }
    }

    pub async fn detect_all(&self) -> Vec<HarnessInfo> {
        // Version probes run concurrently (16 serial `--version` spawns made
        // every GET /api/harnesses take seconds).
        let mut out = futures_util::future::join_all(HARNESSES.iter().map(|d| self.detect_one(d))).await;
        for c in &self.custom {
            out.push(HarnessInfo {
                id: c.id.clone(), name: c.name.clone(), kind: HarnessKind::Acp,
                installed: which(&c.command).is_some(), source: "custom-acp".into(),
                binary_path: which(&c.command).map(|p| p.to_string_lossy().into_owned()),
                version: None, managed_version: None, latest_version: None, update_available: false,
                installable: false, sign_in_hint: String::new(),
            });
        }
        out
    }

    /// Latest upstream version: GitHub `releases/latest`, npm registry `latest`.
    /// OpenBot semantics: update = newest upstream release; system CLI untouched.
    pub async fn latest_version(&self, def: &HarnessDef) -> Option<String> {
        let client = reqwest::Client::builder().timeout(Duration::from_secs(10)).build().ok()?;
        if let Some(repo) = def.github_repo {
            let url = format!("https://api.github.com/repos/{repo}/releases/latest");
            if let Ok(r) = client.get(&url).header("User-Agent", "openbot-alt/0.1").send().await {
                if let Ok(resp) = r.json::<serde_json::Value>().await {
                    if let Some(tag) = resp.get("tag_name").and_then(|t| t.as_str()) {
                        return Some(tag.trim_start_matches('v').to_string());
                    }
                }
            }
        }
        if let Some(pkg) = def.npm_package {
            let url = format!("https://registry.npmjs.org/{pkg}/latest");
            if let Ok(r) = client.get(&url).send().await {
                if let Ok(resp) = r.json::<serde_json::Value>().await {
                    if let Some(v) = resp.get("version").and_then(|t| t.as_str()) { return Some(v.to_string()); }
                }
            }
        }
        None
    }

    pub async fn check_update(&self, id: &str) -> anyhow::Result<HarnessInfo> {
        let def = harness_def(id).ok_or_else(|| anyhow::anyhow!("unknown harness {id}"))?;
        let mut info = self.detect_one(def).await;
        info.latest_version = self.latest_version(def).await;
        if let (Some(cur), Some(latest)) = (&info.version, &info.latest_version) {
            info.update_available = version_cmp(latest, cur) == std::cmp::Ordering::Greater;
        }
        Ok(info)
    }
}

// ---------- live models ----------

fn now_ts() -> i64 { chrono::Utc::now().timestamp() }
fn model(h: &str, id: &str, source: &str) -> ModelInfo {
    let is_free = id.to_lowercase().contains("free") || id.starts_with("opencode/");
    ModelInfo { harness_id: h.into(), id: id.into(), name: id.into(), provider: id.split('/').next().filter(|p| id.contains('/')).map(|s| s.to_string()), is_free, source: source.into(), fetched_at: now_ts() }
}

impl HarnessRegistry {
    /// Pull the model catalogue LIVE from the harness (never hard-coded first).
    pub async fn live_models(&self, id: &str) -> Vec<ModelInfo> {
        let def = harness_def(id);
        let ts = now_ts();
        let mut models: Vec<ModelInfo> = Vec::new();
        match id {
            "opencode" => {
                if let Some(def) = def {
                    let (path, _) = self.resolve(def);
                    if let Some(p) = path {
                        if let Ok(out) = run_capture(&p, &["models"], Duration::from_secs(20)).await {
                            for line in out.lines() {
                                let line = line.trim();
                                if line.contains('/') || line.chars().next().map(|c| c.is_alphanumeric()).unwrap_or(false) {
                                    if !line.is_empty() && !line.starts_with("Error") { models.push(ModelInfo { fetched_at: ts, ..model(id, line, "live:cli `opencode models`") }); }
                                }
                            }
                        }
                    }
                }
            }
            "codex" => {
                // `codex app-server` JSON-RPC model/list (openbot codex:doctor path)
                if let Some(bin) = def.and_then(|d| self.resolve(d).0) {
                    if let Ok(list) = crate::acp::codex_model_list(&bin).await {
                        for m in list { models.push(ModelInfo { fetched_at: ts, source: "live:app-server model/list".into(), ..model(id, &m, "") }); }
                    }
                }
            }
            "ollama" => { models.extend(ollama_models().await); }
            "lmstudio" => { models.extend(openai_compat_models(id, "http://127.0.0.1:1234").await); }
            _ => {
                // ACP harnesses: initialize + session/new returns availableModels.
                if let Some(def) = def {
                    if def.kind == HarnessKind::Acp {
                        if let Ok(list) = crate::acp::acp_model_list(def, &self.resolve(def).0, &self.custom).await {
                            for m in list { models.push(ModelInfo { fetched_at: ts, source: "live:acp session/new".into(), ..model(id, &m, "") }); }
                        }
                    }
                }
            }
        }
        if models.is_empty() {
            if let Some(def) = def {
                for m in def.fallback_models { models.push(ModelInfo { fetched_at: ts, ..model(id, m, "curated-fallback") }); }
            }
        }
        models
    }
}

async fn ollama_models() -> Vec<ModelInfo> {
    let mut out = Vec::new();
    let client = reqwest::Client::new();
    if let Ok(r) = client.get("http://127.0.0.1:11434/api/tags").timeout(Duration::from_secs(3)).send().await {
        if let Ok(v) = r.json::<serde_json::Value>().await {
            if let Some(arr) = v.get("models").and_then(|m| m.as_array()) {
                for m in arr { if let Some(n) = m.get("name").and_then(|x| x.as_str()) { out.push(model("ollama", n, "live:http://127.0.0.1:11434/api/tags")); } }
            }
        }
    }
    out
}

async fn openai_compat_models(harness: &str, base: &str) -> Vec<ModelInfo> {
    let mut out = Vec::new();
    let client = reqwest::Client::new();
    if let Ok(r) = client.get(format!("{base}/v1/models")).timeout(Duration::from_secs(3)).send().await {
        if let Ok(v) = r.json::<serde_json::Value>().await {
            if let Some(arr) = v.get("data").and_then(|m| m.as_array()) {
                for m in arr { if let Some(n) = m.get("id").and_then(|x| x.as_str()) { out.push(model(harness, n, &format!("live:{base}/v1/models"))); } }
            }
        }
    }
    out
}

/// Detect local OpenAI-compatible endpoints (Ollama / LM Studio) — openbot parity.
pub async fn probe_local_endpoints() -> Vec<ModelInfo> {
    let mut out = ollama_models().await;
    out.extend(openai_compat_models("lmstudio", "http://127.0.0.1:1234").await);
    out
}

// ---------- managed download / update install ----------

/// Download latest upstream into the managed runtimes dir (system CLI untouched).
/// Supports GitHub release tar.gz assets for codex/opencode-style repos and npm
/// tarballs. Returns installed binary path.
pub async fn download_managed(id: &str) -> anyhow::Result<PathBuf> {
    let def = harness_def(id).ok_or_else(|| anyhow::anyhow!("unknown harness {id}"))?;
    let client = reqwest::Client::builder().timeout(Duration::from_secs(600)).build()?;
    let dest_dir = runtimes_dir().join(id);
    std::fs::create_dir_all(dest_dir.join("bin"))?;

    // npm path: registry metadata -> dist.tarball
    if let Some(pkg) = def.npm_package {
        if def.install == InstallSource::Npm || (def.github_repo.is_none() && def.id == "claude") {
            let meta: serde_json::Value = client.get(format!("https://registry.npmjs.org/{pkg}/latest")).send().await?.json().await?;
            let tarball = meta.get("dist").and_then(|d| d.get("tarball")).and_then(|t| t.as_str())
                .ok_or_else(|| anyhow::anyhow!("no dist.tarball for {pkg}"))?;
            let bytes = client.get(tarball).send().await?.bytes().await?;
            extract_targz(&bytes, &dest_dir)?;
            // npm packages ship package/<bin>; find executable-ish file, link into bin/
            let exe = find_package_exe(&dest_dir, def);
            if let Some(exe) = exe { return Ok(exe); }
            anyhow::bail!("downloaded {pkg} but no executable found under {}", dest_dir.display());
        }
    }
    // GitHub release path
    if let Some(repo) = def.github_repo {
        let rel: serde_json::Value = client.get(format!("https://api.github.com/repos/{repo}/releases/latest"))
            .header("User-Agent", "openbot-alt/0.1").send().await?.json().await?;
        let assets = rel.get("assets").and_then(|a| a.as_array()).cloned().unwrap_or_default();
        let pk = crate::platform_key();
        // prefer asset matching platform target tokens (linux-x64/musl etc.), tar.gz
        let mut best: Option<(String, String, u64)> = None;
        for a in &assets {
            let name = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let url = a.get("browser_download_url").and_then(|n| n.as_str()).unwrap_or("");
            let size = a.get("size").and_then(|n| n.as_u64()).unwrap_or(0);
            let plat_ok = name.contains("linux") && (name.contains("x86_64") || name.contains("amd64") || name.contains("x64"));
            let plat_ok_win = name.contains("windows") && (name.contains("x86_64") || name.contains("x64"));
            let ok = match pk { "linux-x64" => plat_ok, "win32-x64" => plat_ok_win, _ => name.contains(pk) };
            if ok && name.ends_with(".tar.gz") { best = Some((name.to_string(), url.to_string(), size)); break; }
        }
        let (_name, url, _size) = best.ok_or_else(|| anyhow::anyhow!("no release asset for {pk} in {repo}"))?;
        let bytes = client.get(&url).header("User-Agent", "openbot-alt/0.1").send().await?.bytes().await?;
        extract_targz(&bytes, &dest_dir)?;
        let exe = find_package_exe(&dest_dir, def);
        if let Some(exe) = exe {
            // normalise into bin/<primary-binary>
            let primary = def.binaries.first().cloned().unwrap_or(def.id);
            let target = dest_dir.join("bin").join(if cfg!(windows) && !primary.ends_with(".exe") { format!("{primary}.exe") } else { primary.to_string() });
            if exe != target { std::fs::copy(&exe, &target)?; #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)); } }
            return Ok(target);
        }
        anyhow::bail!("extracted {repo} release but no executable found");
    }
    anyhow::bail!("harness {id} has no managed download source (install manually: {})", def.sign_in_hint)
}

/// Extract the claude/cline npm tarball layout, codex tarball layout (bin/...),
/// or generic: search extracted tree for a file named like a known binary.
fn find_package_exe(root: &Path, def: &HarnessDef) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
        if depth > 6 { return; }
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, out, depth + 1); } else { out.push(p); }
            }
        }
    }
    walk(root, &mut found, 0);
    for bin in def.binaries {
        for f in &found {
            let name = f.file_name().unwrap_or_default().to_string_lossy().to_string();
            if name == *bin || name == format!("{bin}.exe") || name == format!("{bin}.cmd") {
                #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o755)); }
                return Some(f.clone());
            }
        }
    }
    // package/cli.js style entrypoints
    for f in &found {
        let n = f.file_name().unwrap_or_default().to_string_lossy().to_string();
        if n == "cli.js" && f.parent().map(|p| p.file_name().unwrap_or_default() == "package").unwrap_or(false) {
            return Some(f.clone());
        }
    }
    None
}

fn extract_targz(bytes: &[u8], dest: &Path) -> anyhow::Result<()> {
    use flate2::read::GzDecoder;
    let gz = GzDecoder::new(bytes);
    let mut tar = tar::Archive::new(gz);
    tar.unpack(dest)?;
    // flatten single top-level "package/" dir (npm) into dest merge handled by exe search
    Ok(())
}

pub fn installed_versions_map(infos: &[HarnessInfo]) -> HashMap<String, Option<String>> {
    infos.iter().map(|i| (i.id.clone(), i.version.clone())).collect()
}
