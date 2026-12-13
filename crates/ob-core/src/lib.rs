//! ob-core — shared brain of OpenBot Alt.
//!
//! Mirrors nightly-labs/openbot's architecture (local-first daemon/host,
//! per-agent harness sessions, FIFO queues, managed CLI runtimes, live model
//! catalogues, cloudflare/tailscale reachability) reimplemented in Rust.
//! See `docs/research-openbot-backend.md`.

pub mod acp;
pub mod bloub;
pub mod dotscope;
pub mod config;
pub mod harness;
pub mod protocol;
pub mod store;
pub mod tunnel;

pub use config::Config;
pub use harness::{HarnessId, HarnessInfo, HarnessRegistry, ModelInfo};
pub use protocol::*;

/// Platform key in the style of openbot's `native-runtime.lock.json`
/// (`linux-x64`, `win32-x64`, `darwin-arm64`, …).
pub fn platform_key() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        ("windows", "x86_64") => "win32-x64",
        ("windows", "aarch64") => "win32-arm64",
        ("macos", "aarch64") => "darwin-arm64",
        ("macos", "x86_64") => "darwin-x64",
        _ => "linux-x64",
    }
}

pub fn data_dir() -> std::path::PathBuf {
    directories::ProjectDirs::from("run", "openbot-alt", "openbot-alt")
        .map(|d| d.data_dir().to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from(".openbot-alt"))
}

pub fn config_dir() -> std::path::PathBuf {
    directories::ProjectDirs::from("run", "openbot-alt", "openbot-alt")
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from(".openbot-alt/config"))
}
