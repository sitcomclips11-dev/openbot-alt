//! Local TTS engines with downloadable models + selectable voices.
//!
//! Engines: Kokoro-82M (ONNX, many voices), Pocket TTS by Kyutai
//! (streaming, voice embeddings), Supertonic (ONNX, expressive style vectors).
//! Download/voice-discovery is implemented for all three; ONNX decode is
//! implemented per-engine behind the `onnx` feature (Kokoro first — see
//! docs/research-tts-engines.md for contracts). No cloud voices.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct TtsEngineDef {
    pub id: &'static str,
    pub name: &'static str,
    pub repo: &'static str,
    pub subdir: &'static str,
    pub sample_rate: u32,
    pub notes: &'static str,
}

pub const TTS_ENGINES: &[TtsEngineDef] = &[
    TtsEngineDef { id: "kokoro", name: "Kokoro-82M", repo: "onnx-community/Kokoro-82M-ONNX", subdir: "kokoro-82m", sample_rate: 24000, notes: "82M params, ~50 voices across languages, ONNX CPU." },
    TtsEngineDef { id: "pocket", name: "Pocket TTS (Kyutai)", repo: "kyutai/pocket-tts", subdir: "pocket-tts", sample_rate: 24000, notes: "Kyutai streaming TTS; small footprint, voice embeddings + cloning." },
    TtsEngineDef { id: "supertonic", name: "Supertonic TTS", repo: "Supertone/supertonic-3", subdir: "supertonic", sample_rate: 44100, notes: "Supertone expressive TTS; per-voice style vectors, speed/expressiveness control." },
];

pub fn engine_def(id: &str) -> Option<&'static TtsEngineDef> { TTS_ENGINES.iter().find(|e| e.id == id) }

pub fn tts_root() -> PathBuf {
    directories::ProjectDirs::from("run", "openbot-alt", "openbot-alt")
        .map(|d| d.data_dir().join("tts"))
        .unwrap_or_else(|| PathBuf::from(".openbot-alt/tts"))
}
pub fn engine_dir(id: &str) -> PathBuf {
    let sub = engine_def(id).map(|e| e.subdir).unwrap_or(id);
    tts_root().join(sub)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceInfo {
    pub engine_id: String,
    pub id: String,          // selectable voice id (file stem)
    pub name: String,
    pub language: Option<String>,
    pub gender: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TtsEngineInfo {
    pub id: String,
    pub name: String,
    pub sample_rate: u32,
    pub downloaded: bool,
    pub download_bytes: u64,
    pub voices: Vec<VoiceInfo>,
    pub notes: String,
}

pub fn dir_size(dir: &Path) -> u64 {
    fn walk(d: &Path, total: &mut u64, depth: usize) {
        if depth > 4 { return; }
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() { walk(&p, total, depth + 1); }
            else { *total += e.metadata().map(|m| m.len()).unwrap_or(0); }
        }
    }
    let mut t = 0u64;
    walk(dir, &mut t, 0);
    t
}

/// Discover selectable voices from downloaded files (engine-specific layouts,
/// tolerant: any voice-ish file stem under voices/ or root .bin/.pt/.npy/.onnx styles).
pub fn list_voices(engine_id: &str, dir: &Path) -> Vec<VoiceInfo> {
    let mut voices = Vec::new();
    let mut stems: Vec<(String, Option<String>)> = Vec::new();
    fn collect(d: &Path, depth: usize, out: &mut Vec<(String, Option<String>)>) {
        if depth > 3 { return; }
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                let dn = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                if dn.contains("voice") || depth < 2 { collect(&p, depth + 1, out); }
                continue;
            }
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            let lower = name.to_lowercase();
            if lower.ends_with(".bin") || lower.ends_with(".pt") || lower.ends_with(".npy") || lower.ends_with(".safetensors") {
                let stem = name.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or_else(|| name.clone());
                out.push((stem, None));
            }
        }
    }
    collect(dir, 0, &mut stems);
    stems.sort();
    stems.dedup();
    // Kokoro voice ids encode language+gender+name (e.g. af_heart, am_adam, bf_emma…):
    for (stem, _) in stems {
        let (lang, gender) = kokoro_lang_gender(&stem);
        voices.push(VoiceInfo { engine_id: engine_id.into(), id: stem.clone(), name: stem, language: lang, gender });
    }
    voices
}

pub(crate) fn kokoro_lang_gender(id: &str) -> (Option<String>, Option<String>) {
    // Kokoro naming: <lang-code><gender-letter>_<name>, gender f/m as 2nd char
    let mut ch = id.chars();
    let (first, second) = (ch.next(), ch.nth(0));
    let lang = match first {
        Some('a') => Some("en"), Some('b') => Some("en-GB"), Some('j') => Some("ja"),
        Some('z') => Some("zh"), Some('e') => Some("es"), Some('f') => Some("fr"),
        Some('h') => Some("hi"), Some('i') => Some("it"), Some('k') => Some("ko"),
        Some('p') => Some("pt"), Some('r') => Some("ru"), _ => None,
    }.map(|s| s.to_string());
    let gender = match second { Some('f') => Some("female".into()), Some('m') => Some("male".into()), _ => None };
    (lang, gender)
}

pub fn engine_info(def: &TtsEngineDef) -> TtsEngineInfo {
    let dir = engine_dir(def.id);
    let bytes = dir_size(&dir);
    TtsEngineInfo {
        id: def.id.into(), name: def.name.into(), sample_rate: def.sample_rate,
        downloaded: bytes > 10_000_000,
        download_bytes: bytes,
        voices: make_engine(def.id).map(|e| e.voices()).unwrap_or_default(),
        notes: def.notes.into(),
    }
}

/// Download an engine's model files from HF (tree listing → all files under
/// the repo, skipping huge unrelated assets >2GB). Progress callback.
fn extract_tarbz2(bytes: &[u8], dest: &Path) -> anyhow::Result<()> {
    let dec = bzip2::read::BzDecoder::new(bytes);
    let mut tar = tar::Archive::new(dec);
    tar.unpack(dest)?;
    Ok(())
}

fn extract_zip(bytes: &[u8], dest: &Path) -> anyhow::Result<()> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i)?;
        let outpath = dest.join(f.name());
        if f.is_dir() {
            std::fs::create_dir_all(&outpath)?;
        } else {
            if let Some(parent) = outpath.parent() { std::fs::create_dir_all(parent)?; }
            std::io::copy(&mut f, &mut std::fs::File::create(&outpath)?)?;
        }
    }
    Ok(())
}

async fn download_tarball<F>(url: &str, dest: &Path, is_zip: bool, on_progress: &mut F) -> anyhow::Result<()>
where F: FnMut(&str, u64, u64) {
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(1800)).build()?;
    let resp = client.get(url).send().await?.error_for_status()?;
    let total = resp.content_length().unwrap_or(0);
    let bytes = resp.bytes().await?;
    on_progress(url.rsplit('/').next().unwrap_or(url), bytes.len() as u64, total.max(bytes.len() as u64));
    std::fs::create_dir_all(dest)?;
    if is_zip { extract_zip(&bytes, dest)?; } else { extract_tarbz2(&bytes, dest)?; }
    Ok(())
}

/// Provision sherpa-onnx runtime (once) into tts/sherpa-runtime/.
pub async fn provision_sherpa_runtime<F>(on_progress: &mut F) -> anyhow::Result<()>
where F: FnMut(&str, u64, u64) {
    if crate::kokoro::sherpa_bin().is_some() { return Ok(()); }
    let dest = tts_root().join("sherpa-runtime");
    #[cfg(target_os = "windows")]
    let (url, is_zip) = ("https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.13.8/sherpa-onnx-v1.13.8-win-x64-shared.zip", true);
    #[cfg(not(target_os = "windows"))]
    let (url, is_zip) = ("https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.13.8/sherpa-onnx-v1.13.8-linux-x64-shared.tar.bz2", false);
    download_tarball(url, &dest, is_zip, on_progress).await
}

pub async fn download_engine<F>(engine_id: &str, on_progress: F) -> anyhow::Result<Vec<PathBuf>>
where F: FnMut(&str, u64, u64) + Send {
    let def = engine_def(engine_id).ok_or_else(|| anyhow::anyhow!("unknown TTS engine {engine_id}"))?;
    // Kokoro/Pocket ship as sherpa tarballs (model + runtime binary), not raw HF files.
    if engine_id == "kokoro" || engine_id == "pocket" {
        let mut on_progress = on_progress;
        provision_sherpa_runtime(&mut on_progress).await?;
        let (url, _) = if engine_id == "kokoro" {
            ("https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/kokoro-int8-multi-lang-v1_0.tar.bz2", ())
        } else {
            ("https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/sherpa-onnx-pocket-tts-int8-2026-01-26.tar.bz2", ())
        };
        let dir = engine_dir(engine_id);
        download_tarball(url, &dir, false, &mut on_progress).await?;
        return Ok(vec![dir]);
    }
    let dir = engine_dir(engine_id);
    std::fs::create_dir_all(&dir)?;
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(1800)).build()?;
    let tree_url = format!("https://huggingface.co/api/models/{}/tree/main?recursive=true", def.repo);
    let tree: serde_json::Value = client.get(&tree_url).send().await?.error_for_status()?.json().await?;
    let mut on_progress = on_progress;
    let mut done = Vec::new();
    let arr = tree.as_array().cloned().unwrap_or_default();
    for f in &arr {
        let name = f.get("path").and_then(|p| p.as_str()).unwrap_or("");
        let size = f.get("size").and_then(|s| s.as_u64()).unwrap_or(0);
        if name.is_empty() || f.get("type").and_then(|t| t.as_str()) != Some("file") { continue; }
        if size > 2_000_000_000 { continue; }
        // skip docs/markdown/license/sample wavs unrelated to inference
        let lower = name.to_lowercase();
        if lower.ends_with(".md") || lower.ends_with(".txt") && !lower.contains("voice") { continue; }
        let dest = dir.join(name);
        if let Some(p) = dest.parent() { std::fs::create_dir_all(p)?; }
        if dest.exists() && std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0) == size { done.push(dest); continue; }
        let url = format!("https://huggingface.co/{}/resolve/main/{}", def.repo, name);
        let part = dest.with_extension("part");
        let mut resp = client.get(&url).send().await?.error_for_status()?;
        let total = resp.content_length().unwrap_or(size);
        let mut received = 0u64;
        let mut file = tokio::fs::File::create(&part).await?;
        use tokio::io::AsyncWriteExt;
        while let Some(chunk) = resp.chunk().await? {
            received += chunk.len() as u64;
            file.write_all(&chunk).await?;
            on_progress(name, received, total);
        }
        file.flush().await?;
        tokio::fs::rename(&part, &dest).await?;
        done.push(dest);
    }
    Ok(done)
}

#[derive(Debug, thiserror::Error)]
pub enum TtsError {
    #[error("TTS model not downloaded for {0}")]
    ModelNotDownloaded(String),
    #[error("voice not found: {0}")]
    VoiceNotFound(String),
    #[error("ONNX engine unavailable in this build (enable feature `onnx`)")]
    EngineUnavailable,
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}
pub type Result<T> = std::result::Result<T, TtsError>;

pub trait TtsEngine: Send + Sync {
    fn engine_id(&self) -> &'static str;
    /// Synthesize speech; returns WAV bytes (16-bit PCM mono at engine sample rate).
    fn speak(&self, text: &str, voice_id: &str, speed: f32) -> Result<Vec<u8>>;
    fn voices(&self) -> Vec<VoiceInfo>;
}

/// WAV writer (16-bit PCM mono).
pub fn encode_wav(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let n = samples.len() as u32;
    let byte_rate = sample_rate * 2;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + n * 2).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(n * 2).to_le_bytes());
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

pub mod kokoro;
pub mod pocket;
pub mod supertonic;

pub fn make_engine(engine_id: &str) -> Option<Box<dyn TtsEngine>> {
    match engine_id {
        "kokoro" => Some(Box::new(kokoro::KokoroEngine::new(engine_dir("kokoro")))),
        "pocket" => Some(Box::new(pocket::PocketEngine::new(engine_dir("pocket")))),
        "supertonic" => Some(Box::new(supertonic::SupertonicEngine::new(engine_dir("supertonic")))),
        _ => None,
    }
}
