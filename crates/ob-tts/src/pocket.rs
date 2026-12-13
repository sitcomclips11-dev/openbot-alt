//! Pocket TTS (Kyutai) via provisioned sherpa-onnx runtime binary.
//! Download provisions sherpa-onnx-pocket-tts-int8 tarball (5 graphs +
//! test_wavs/*.wav reference voices). Voice = reference WAV stem
//! (zero-shot voice cloning from ~5s reference audio).

use super::*;
use crate::kokoro::sherpa_bin;

pub struct PocketEngine { dir: std::path::PathBuf }

fn find_file(root: &std::path::Path, name: &str) -> Option<PathBuf> {
    fn walk(d: &std::path::Path, name: &str, depth: usize) -> Option<PathBuf> {
        if depth > 4 { return None; }
        let rd = std::fs::read_dir(d).ok()?;
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if let Some(f) = walk(&p, name, depth + 1) { return Some(f); }
            } else if p.file_name().map(|n| n == name).unwrap_or(false) {
                return Some(p);
            }
        }
        None
    }
    walk(root, name, 0)
}

impl PocketEngine {
    pub fn new(dir: std::path::PathBuf) -> Self { Self { dir } }
    fn model_dir(&self) -> Option<PathBuf> {
        find_file(&self.dir, "lm_main.int8.onnx").and_then(|p| p.parent().map(|d| d.to_path_buf()))
    }
    fn reference_wav(&self, voice_id: &str) -> Option<PathBuf> {
        let mdir = self.model_dir()?;
        let wavs = mdir.join("test_wavs");
        if voice_id.is_empty() {
            // default: first wav alphabetically
            let mut v: Vec<PathBuf> = std::fs::read_dir(&wavs).ok()?.flatten().map(|e| e.path())
                .filter(|p| p.extension().map(|x| x == "wav").unwrap_or(false)).collect();
            v.sort();
            return v.into_iter().next();
        }
        // Voice ids are file stems — reject anything path-like.
        if voice_id.contains('/') || voice_id.contains('\\') || voice_id.contains("..") { return None; }
        let p = wavs.join(format!("{voice_id}.wav"));
        if p.exists() { Some(p) } else { None }
    }
}

impl TtsEngine for PocketEngine {
    fn engine_id(&self) -> &'static str { "pocket" }
    fn voices(&self) -> Vec<VoiceInfo> {
        let mut out = Vec::new();
        if let Some(mdir) = self.model_dir() {
            if let Ok(rd) = std::fs::read_dir(mdir.join("test_wavs")) {
                let mut stems: Vec<String> = rd.flatten().map(|e| e.path())
                    .filter(|p| p.extension().map(|x| x == "wav").unwrap_or(false))
                    .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()))
                    .collect();
                stems.sort();
                for s in stems {
                    out.push(VoiceInfo { engine_id: "pocket".into(), id: s.clone(), name: s, language: None, gender: None });
                }
            }
        }
        out
    }
    fn speak(&self, text: &str, voice_id: &str, _speed: f32) -> Result<Vec<u8>> {
        // NOTE: sherpa-onnx pocket exposes no speed flag (checked --help:
        // only vits/matcha/kitten length-scales) — speed is intentionally
        // ignored for Pocket; long text is chunked instead.
        let Some(bin) = sherpa_bin() else {
            return Err(TtsError::ModelNotDownloaded("pocket sherpa runtime not provisioned (Download in Settings)".into()));
        };
        let Some(mdir) = self.model_dir() else {
            return Err(TtsError::ModelNotDownloaded("pocket".into()));
        };
        let Some(reference) = self.reference_wav(voice_id) else {
            return Err(TtsError::VoiceNotFound(if voice_id.is_empty() { "(no reference wav)".into() } else { voice_id.into() }));
        };
        let chunks = crate::split_text_chunks(text, 400);
        if chunks.len() <= 1 {
            return self.synth_once(&bin, &mdir, &reference, text);
        }
        let mut wavs = Vec::new();
        for c in &chunks { wavs.push(self.synth_once(&bin, &mdir, &reference, c)?); }
        Ok(crate::concat_wavs(&wavs, 24000))
    }
}

impl PocketEngine {
    fn synth_once(&self, bin: &std::path::Path, mdir: &std::path::Path, reference: &std::path::Path, text: &str) -> Result<Vec<u8>> {
        let tmp = std::env::temp_dir().join(format!("ob-pocket-{}-{}.wav",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
        let mut cmd = std::process::Command::new(&bin);
        cmd.arg(format!("--pocket-lm-flow={}", mdir.join("lm_flow.int8.onnx").display()))
            .arg(format!("--pocket-lm-main={}", mdir.join("lm_main.int8.onnx").display()))
            .arg(format!("--pocket-encoder={}", mdir.join("encoder.onnx").display()))
            .arg(format!("--pocket-decoder={}", mdir.join("decoder.int8.onnx").display()))
            .arg(format!("--pocket-text-conditioner={}", mdir.join("text_conditioner.onnx").display()))
            .arg(format!("--pocket-vocab-json={}", mdir.join("vocab.json").display()))
            .arg(format!("--pocket-token-scores-json={}", mdir.join("token_scores.json").display()))
            .arg(format!("--reference-audio={}", reference.display()))
            .arg(format!("--output-filename={}", tmp.display()))
            .arg(text);
        if let Some(lib) = bin.parent().and_then(|b| b.parent()).map(|r| r.join("lib")) {
            #[cfg(unix)]
            {
                let cur = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
                cmd.env("LD_LIBRARY_PATH", format!("{}:{}", lib.display(), cur));
            }
            #[cfg(windows)]
            {
                let cur = std::env::var("PATH").unwrap_or_default();
                cmd.env("PATH", format!("{};{}", lib.display(), cur));
            }
        }
        let out = crate::run_with_timeout(&mut cmd, std::time::Duration::from_secs(180))
            .map_err(|e| TtsError::Other(anyhow::anyhow!("sherpa pocket spawn/timeout: {e}")))?;
        let wav = std::fs::read(&tmp);
        let _ = std::fs::remove_file(&tmp); // always clean up, incl. failure paths
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let mut tail: Vec<&str> = stderr.lines().rev().take(3).collect();
            tail.reverse();
            return Err(TtsError::Other(anyhow::anyhow!("sherpa pocket failed ({}): {}", out.status, tail.join(" | "))));
        }
        wav.map_err(|e| TtsError::Other(anyhow::anyhow!("read pocket wav: {e}")))
    }
}
