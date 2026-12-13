//! Auto-download of the Cohere Transcribe Nano ONNX model.
//!
//! Strategy (robust to exact file names): list the HF repo tree via the
//! Hugging Face API, select encoder/decoder/tokenizer files preferring
//! quantised variants (int8/q8/quantised = lowest usable quant → CPU),
//! download each via `resolve/main/<file>` to `.part`, atomically rename.
//! Re-runnable/idempotent (size-checked), progress callback for UI.

use anyhow::Context;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

pub const HF_REPO: &str = "onnx-community/cohere-transcribe-2.0-nano-ONNX";
pub const SOURCE_REPO: &str = "CohereLabs/cohere-transcribe-2.0-nano";

/// Downloadable local STT models. Nano 450M = CPU-first (q4f16, verified).
/// 2B = GPU-first (use CUDA/DirectML ort features; CPU fallback is slow).
#[derive(Debug, Clone)]
pub struct SttModelDef {
    pub id: &'static str,
    pub name: &'static str,
    pub repo: &'static str,
    pub subdir: &'static str,
    pub params: &'static str,
    pub recommended: &'static str, // "cpu" | "gpu"
    pub notes: &'static str,
}
pub const STT_MODELS: &[SttModelDef] = &[
    SttModelDef { id: "cohere-nano-450m", name: "Cohere Transcribe 2 Nano", repo: "onnx-community/cohere-transcribe-2.0-nano-ONNX", subdir: "cohere-transcribe-2.0-nano", params: "450M", recommended: "cpu", notes: "Lowest usable quant (q4f16), CPU, ~373 MB. Verified working." },
    SttModelDef { id: "cohere-2b", name: "Cohere Transcribe 2", repo: "onnx-community/cohere-transcribe-2.0-ONNX", subdir: "cohere-transcribe-2.0", params: "2B", recommended: "gpu", notes: "Largest accuracy; GPU (CUDA/DirectML) recommended, CPU fallback slow. Same graph contract as Nano." },
];
pub fn stt_model_def(id: &str) -> Option<&'static SttModelDef> { STT_MODELS.iter().find(|m| m.id == id) }
pub fn models_base() -> PathBuf {
    directories::ProjectDirs::from("run", "openbot-alt", "openbot-alt")
        .map(|d| d.data_dir().join("models"))
        .unwrap_or_else(|| PathBuf::from(".openbot-alt/models"))
}
pub fn dir_for_model(id: &str) -> PathBuf {
    let sub = stt_model_def(id).map(|m| m.subdir).unwrap_or("cohere-transcribe-2.0-nano");
    models_base().join(sub)
}

#[derive(Debug, Clone)]
pub struct RepoFile { pub name: String, pub size: u64 }

pub async fn list_repo_files(repo: &str) -> anyhow::Result<Vec<RepoFile>> {
    let url = format!("https://huggingface.co/api/models/{repo}/tree/main?recursive=true");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30)).build()?;
    let v: serde_json::Value = client.get(&url).send().await?.error_for_status()?.json().await?;
    let mut out = Vec::new();
    if let Some(arr) = v.as_array() {
        for f in arr {
            let name = f.get("path").and_then(|p| p.as_str()).unwrap_or("").to_string();
            let size = f.get("size").and_then(|s| s.as_u64()).unwrap_or(0);
            if !name.is_empty() && f.get("type").and_then(|t| t.as_str()) == Some("file") {
                out.push(RepoFile { name, size });
            }
        }
    }
    Ok(out)
}

/// Pick the lowest-usable-quant file set: prefer int8/q8/quantised encoder +
/// decoder + tokenizer/config files; fall back to any .onnx set.
pub fn select_lowest_quant_files(files: &[RepoFile]) -> Vec<RepoFile> {
    // Tier preference (lowest usable quant first), by file-name tokens.
    // onnx-community layout example:
    //   onnx/encoder_model_q4f16.onnx + .onnx_data (290MB)
    //   onnx/decoder_model_merged_q4f16.onnx + .onnx_data (80MB)
    fn tier(name: &str) -> i32 {
        let n = name.to_lowercase();
        if n.contains("q4f16") { 400 }
        else if n.contains("q4") { 350 }
        else if n.contains("int8") || n.contains("q8") { 300 }
        else if n.contains("quant") { 250 }
        else if n.contains("fp16") { 50 }
        else { 0 }
    }
    let graphs: Vec<&RepoFile> = files.iter().filter(|f| f.name.ends_with(".onnx")).collect();
    let best_tier = graphs.iter().map(|f| tier(&f.name)).max().unwrap_or(0);
    let mut picked: Vec<RepoFile> = Vec::new();
    let mut have_enc = false; let mut have_dec = false;
    // prefer same-tier encoder+decoder pair
    for f in &graphs {
        if tier(&f.name) != best_tier { continue; }
        let n = f.name.to_lowercase();
        if n.contains("encoder") && !have_enc { have_enc = true; picked.push((*f).clone()); }
        else if n.contains("decoder") && !have_dec { have_dec = true; picked.push((*f).clone()); }
    }
    // fallback: any encoder/decoder if pair incomplete
    if !have_enc || !have_dec {
        let mut rest: Vec<&RepoFile> = graphs.clone();
        rest.sort_by_key(|f| -tier(&f.name));
        for f in rest {
            let n = f.name.to_lowercase();
            if n.contains("encoder") && !have_enc { have_enc = true; picked.push(f.clone()); }
            else if n.contains("decoder") && !have_dec { have_dec = true; picked.push(f.clone()); }
        }
    }
    // sibling external-data files for every picked graph (.onnx_data, .onnx_data_1, ...)
    let graph_names: Vec<String> = picked.iter().map(|f| f.name.clone()).collect();
    for f in files {
        if graph_names.iter().any(|g| f.name.starts_with(&format!("{g}_data")) || f.name.starts_with(&format!("{g}_data_"))) {
            if !picked.iter().any(|p| p.name == f.name) { picked.push(f.clone()); }
        }
    }
    for f in files {
        let n = f.name.to_lowercase();
        if n.ends_with("tokenizer.json") || n.ends_with("tokenizer_config.json") || n.ends_with("config.json") || n.ends_with("special_tokens_map.json") || n.ends_with("preprocessor_config.json") || n.ends_with("generation_config.json") {
            // main tokenizer only (skip alignment_tokenizer subdir variant to save space)
            if n.contains("alignment_tokenizer") { continue; }
            if !picked.iter().any(|p| p.name == f.name) { picked.push(f.clone()); }
        }
    }
    picked
}

pub fn model_dir() -> PathBuf { super::models_root() }
pub fn is_downloaded(dir: &Path) -> bool {
    // Recursive: quantised graphs live under onnx/ with external-data siblings.
    fn walk(d: &Path, depth: usize, onnx_bytes: &mut u64, has_tok: &mut bool) {
        if depth > 3 { return; }
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() { walk(&p, depth + 1, onnx_bytes, has_tok); continue; }
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            if (name.ends_with(".onnx") || name.contains(".onnx_data")) && size > 1_000_000 {
                *onnx_bytes += size;
            }
            if name == "tokenizer.json" { *has_tok = true; }
        }
    }
    let mut bytes = 0u64; let mut tok = false;
    walk(dir, 0, &mut bytes, &mut tok);
    // encoder(290MB) + decoder(80MB) q4f16 external data => >300MB expected;
    // 100MB floor rejects fp32 graph stubs / partial downloads.
    bytes > 100_000_000 && tok
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selects_q4f16_pair_with_data_siblings() {
        let f = |name: &str, size: u64| RepoFile { name: name.into(), size };
        let files = vec![
            f("onnx/encoder_model.onnx", 907_157), f("onnx/encoder_model.onnx_data", 1_068_846_548),
            f("onnx/encoder_model_q4.onnx", 963_817), f("onnx/encoder_model_q4.onnx_data", 423_022_036),
            f("onnx/encoder_model_q4f16.onnx", 1_393_159), f("onnx/encoder_model_q4f16.onnx_data", 290_239_210),
            f("onnx/decoder_model_merged.onnx", 221_153), f("onnx/decoder_model_merged.onnx_data", 402_706_432),
            f("onnx/decoder_model_merged_q4f16.onnx", 306_852), f("onnx/decoder_model_merged_q4f16.onnx_data", 80_740_352),
            f("tokenizer.json", 1_816_684), f("config.json", 2_312),
        ];
        let picked = select_lowest_quant_files(&files);
        let names: Vec<&str> = picked.iter().map(|p| p.name.as_str()).collect();
        assert!(names.contains(&"onnx/encoder_model_q4f16.onnx"), "{names:?}");
        assert!(names.contains(&"onnx/encoder_model_q4f16.onnx_data"));
        assert!(names.contains(&"onnx/decoder_model_merged_q4f16.onnx_data"));
        assert!(!names.iter().any(|n| n.contains("encoder_model.onnx")));
        let total: u64 = picked.iter().map(|p| p.size).sum();
        assert!(total > 360_000_000 && total < 390_000_000, "total={total}");
    }
}

/// Download selected files with progress `(file, received, total)` callbacks.
pub async fn download_model<F>(dir: &Path, on_progress: F) -> anyhow::Result<Vec<PathBuf>>
where F: FnMut(&str, u64, u64) + Send {
    download_model_for_repo(HF_REPO, dir, on_progress).await
}

pub async fn download_model_for_model<F>(model_id: &str, on_progress: F) -> anyhow::Result<Vec<PathBuf>>
where F: FnMut(&str, u64, u64) + Send {
    let def = stt_model_def(model_id).ok_or_else(|| anyhow::anyhow!("unknown STT model {model_id}"))?;
    download_model_for_repo(def.repo, &dir_for_model(model_id), on_progress).await
}

async fn download_model_for_repo<F>(repo: &str, dir: &Path, on_progress: F) -> anyhow::Result<Vec<PathBuf>>
where F: FnMut(&str, u64, u64) + Send {
    let files = list_repo_files(repo).await.context("listing HF repo")?;
    let selected = select_lowest_quant_files(&files);
    anyhow::ensure!(!selected.is_empty(), "no ONNX files found in {HF_REPO}");
    std::fs::create_dir_all(dir)?;
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(1800)).build()?;
    let mut on_progress = on_progress;
    let mut done = Vec::new();
    for f in &selected {
        let dest = dir.join(&f.name);
        if let Some(p) = dest.parent() { std::fs::create_dir_all(p)?; }
        if dest.exists() && std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0) == f.size {
            done.push(dest); continue;
        }
        let url = format!("https://huggingface.co/{repo}/resolve/main/{}", f.name);
        let part = dest.with_extension("part");
        let mut resp = client.get(&url).send().await?.error_for_status()?;
        let total = resp.content_length().unwrap_or(f.size);
        let mut received = 0u64;
        let mut file = tokio::fs::File::create(&part).await?;
        let _ = &resp;
        while let Some(chunk) = resp.chunk().await? {
            received += chunk.len() as u64;
            tokio::io::AsyncWriteExt::write_all(&mut file, &chunk).await?;
            on_progress(&f.name, received, total);
        }
        file.flush().await?;
        tokio::fs::rename(&part, &dest).await?;
        done.push(dest);
    }
    // lockfile marking revision (HF tree listing at download time)
    let _ = std::fs::write(dir.join("DOWNLOADED_FROM.txt"), format!("{repo} (source: {SOURCE_REPO})\nfiles: {}", done.len()));
    Ok(done)
}

#[cfg(feature = "audio")]
pub mod mic {
    //! Always-on desktop microphone (cpal) → 16 kHz mono f32 chunks.
    use super::super::vad::VadConfig;
    pub fn spawn_mic(tx: std::sync::mpsc::Sender<Vec<f32>>, cfg: VadConfig) -> anyhow::Result<()> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let host = cpal::default_host();
        let dev = host.default_input_device().ok_or_else(|| anyhow::anyhow!("no input device"))?;
        let conf = dev.default_input_config()?;
        let sr = conf.sample_rate().0;
        let ch = conf.channels() as usize;
        let stream = dev.build_input_stream(&conf.into(), move |data: &[f32], _| {
            let mut mono = Vec::with_capacity(data.len() / ch.max(1));
            for frame in data.chunks(ch.max(1)) { mono.push(frame.iter().sum::<f32>() / ch.max(1) as f32); }
            // naive linear resample to 16k when needed (production: dasp)
            let out = if sr == 16000 { mono } else {
                let ratio = sr as f64 / 16000.0;
                let mut o = Vec::with_capacity((mono.len() as f64 / ratio) as usize);
                let mut i = 0.0f64;
                while (i as usize) < mono.len() {
                    let a = mono[i as usize];
                    let b = mono[((i as usize) + 1).min(mono.len().saturating_sub(1))];
                    o.push((a as f64 + (b as f64 - a as f64) * (i.fract())) as f32);
                    i += ratio;
                }
                o
            };
            let _ = tx.send(out);
            let _ = cfg;
        }, |e| tracing::warn!("audio stream error: {e}"), None)?;
        stream.play()?;
        std::mem::forget(stream); // lives for process lifetime in daemon mode
        Ok(())
    }
}
