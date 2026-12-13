//! Reachability: Cloudflare Tunnel (primary) + Tailscale (secondary).
//!
//! OpenBot account/reachability model: a server is reachable at a stable
//! user-scoped URL, clients pair with a short code, and transport is
//! authenticated. Alt implementation, no account server:
//!  - Cloudflare (PRIMARY, public/secure): named tunnel `openbot-alt`
//!    (config YAML generated here). Production host is
//!    `https://bot.yellod.dpdns.org` (apex of the tunnel domain); every
//!    additional user/server install uses a further subdomain of it,
//!    `https://<user_id>.bot.yellod.dpdns.org`, routed by the same tunnel
//!    (wildcard ingress `*.bot.yellod.dpdns.org` + one-time
//!    `cloudflared tunnel route dns openbot-alt '*.bot.yellod.dpdns.org'`).
//!    All traffic is TLS-terminated at Cloudflare and the daemon still
//!    requires the Bearer pairing token, so per-user URLs are safe to
//!    share with that user's devices only. Fallback: credential-less quick
//!    tunnel (`cloudflared tunnel --url http://127.0.0.1:<port>`, random
//!    trycloudflare URL). `cloudflared` itself is a managed download.
//!  - Tailscale (PRIVATE, per-user): detection + guided setup only.
//!    Each user logs into their OWN tailnet (`tailscale up`, interactive
//!    browser auth), connects this app (Settings → Network → Tailscale),
//!    and the app then reports the MagicDNS URL
//!    `http://<magicdns>:<port>`. Usable locally with no Tailscale at all;
//!    cross-device over Tailscale requires the daemon machine to be up on
//!    that user's tailnet. No traffic leaves the tailnet.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelStatus {
    pub cloudflare_installed: bool,
    pub cloudflare_public_url: Option<String>,
    pub cloudflare_running: bool,
    /// Apex tunnel domain, e.g. `bot.yellod.dpdns.org`.
    pub cloudflare_domain: String,
    /// This install's user subdomain label (empty = apex host).
    pub user_id: String,
    pub tailscale_installed: bool,
    /// True when logged into a tailnet with a MagicDNS name + 100.x IP.
    pub tailscale_connected: bool,
    pub tailscale_magicdns: Option<String>,
    pub tailscale_ip: Option<String>,
    pub tailscale_url: Option<String>,
    pub cloudflared_path: Option<String>,
}

pub fn cloudflared_bin() -> Option<PathBuf> {
    let managed = crate::harness::runtimes_dir().join("cloudflared").join("bin")
        .join(if cfg!(windows) { "cloudflared.exe" } else { "cloudflared" });
    if managed.exists() { return Some(managed); }
    crate::harness::which("cloudflared")
}

pub async fn tailscale_status(port: u16) -> (bool, Option<String>, Option<String>, Option<String>) {
    let Some(bin) = crate::harness::which("tailscale") else { return (false, None, None, None) };
    let Ok(out) = tokio::time::timeout(std::time::Duration::from_secs(5),
        Command::new(&bin).args(["status", "--json"]).stdin(Stdio::null()).output()).await else { return (true, None, None, None) };
    let Ok(out) = out else { return (true, None, None, None) };
    let txt = String::from_utf8_lossy(&out.stdout);
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) else { return (true, None, None, None) };
    let self_node = v.get("Self").cloned().unwrap_or(serde_json::Value::Null);
    let dns = self_node.get("DNSName").and_then(|d| d.as_str()).map(|s| s.trim_end_matches('.').to_string())
        .filter(|s| !s.is_empty());
    let ip = self_node.get("TailscaleIPs").and_then(|a| a.as_array())
        .and_then(|a| a.iter().find_map(|x| x.as_str()).map(|s| s.to_string()));
    let url = dns.as_ref().map(|d| format!("http://{d}:{port}"));
    (true, dns, ip, url)
}

pub async fn status(cfg: &crate::config::Config) -> TunnelStatus {
    let cf_path = cloudflared_bin();
    let (ts_inst, ts_dns, ts_ip, ts_url) = tailscale_status(cfg.port).await;
    TunnelStatus {
        cloudflare_installed: cf_path.is_some(),
        cloudflare_public_url: cfg.cloudflare_public_url(),
        cloudflare_running: false, // refined by server process tracking
        cloudflare_domain: crate::config::Config::normalize_host(&cfg.tunnel_domain),
        user_id: cfg.user_id.clone(),
        tailscale_installed: ts_inst,
        tailscale_connected: ts_dns.is_some() && ts_ip.is_some(),
        tailscale_magicdns: ts_dns,
        tailscale_ip: ts_ip,
        tailscale_url: ts_url,
        cloudflared_path: cf_path.map(|p| p.to_string_lossy().into_owned()),
    }
}

/// Generate `cloudflared` config for a named tunnel routed at the user sub-url.
/// Returns config path. DNS: CNAME `<user_id>.<domain>` → `<tunnel-id>.cfargotunnel.com`
/// (created with `cloudflared tunnel route dns <name> <host>`; we emit the command).
pub fn write_cloudflare_config(cfg: &crate::config::Config, credentials_file: &Path, tunnel_id: &str) -> anyhow::Result<PathBuf> {
    let dir = crate::config_dir().join("cloudflared");
    std::fs::create_dir_all(&dir)?;
    let domain = crate::config::Config::normalize_host(&cfg.tunnel_domain);
    let host = cfg.cloudflare_public_url()
        .map(|u| u.trim_start_matches("https://").to_string())
        .unwrap_or_default();
    // Ingress: this install's exact host first, then the wildcard
    // `*.<domain>` (per-user subdomains share this tunnel), then the apex
    // domain — deduped. First match wins in cloudflared.
    let mut hosts: Vec<String> = Vec::new();
    let mut candidates = vec![host.clone()];
    if !domain.is_empty() {
        candidates.push(format!("*.{domain}"));
        candidates.push(domain.clone());
    }
    for h in candidates {
        if !h.is_empty() && !hosts.contains(&h) { hosts.push(h); }
    }
    let port = cfg.port;
    let ingress: String = hosts.iter().map(|h| format!("  - hostname: {h}\n    service: http://127.0.0.1:{port}\n")).collect();
    let yaml = format!(
        "tunnel: {tunnel_id}\ncredentials-file: {cred}\ningress:\n{ingress}  - service: http_status:404\n",
        tunnel_id = tunnel_id,
        cred = credentials_file.display(),
        ingress = ingress,
    );
    let path = dir.join("config.yml");
    std::fs::write(&path, yaml)?;
    Ok(path)
}

pub fn route_dns_command(tunnel_name: &str, cfg: &crate::config::Config) -> Option<String> {
    let url = cfg.cloudflare_public_url()?;
    let host = url.trim_start_matches("https://");
    Some(format!("cloudflared tunnel route dns {tunnel_name} {host}"))
}
