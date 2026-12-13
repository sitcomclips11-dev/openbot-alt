//! Supertonic TTS — direct ONNX (upstream 4-graph layout, fp32).
//! Contract (docs/research-tts-engines.md §4.2, upstream helper.py):
//!   UnicodeProcessor: NFKD → strip via unicode_indexer → "<lang>text</lang>"
//!   duration_predictor(text_ids, style_dp[1,8,16], text_mask) -> seconds
//!   text_encoder(text_ids, style_ttl[1,50,256], text_mask) -> text_emb[1,256,T]
//!   vector_estimator ×steps(noisy[1,144,L], text_emb, style_ttl, latent_mask,
//!                           text_mask, current_step, total_step) -> latent
//!   vocoder(latent) -> wav @44.1kHz (assert via tts.json ae.sample_rate)
//! Voices: voice_styles/{F1..F5,M1..M5}.json {style_ttl, style_dp} float arrays.

use super::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

pub struct SupertonicEngine { dir: PathBuf }

struct Bundle {
    #[cfg(feature = "onnx")]
    dp: Mutex<ort::session::Session>,
    #[cfg(feature = "onnx")]
    te: Mutex<ort::session::Session>,
    #[cfg(feature = "onnx")]
    ve: Mutex<ort::session::Session>,
    #[cfg(feature = "onnx")]
    voc: Mutex<ort::session::Session>,
    indexer: HashMap<i64, i64>,
    sample_rate: u32,
}

fn bundle_cache() -> &'static Mutex<HashMap<PathBuf, std::sync::Arc<Bundle>>> {
    static C: OnceLock<Mutex<HashMap<PathBuf, std::sync::Arc<Bundle>>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(feature = "onnx")]
fn ort_env() -> &'static ort::environment::Environment {
    static ENV: OnceLock<ort::environment::Environment> = OnceLock::new();
    ENV.get_or_init(|| {
        ort::init()
            .with_execution_providers([ort::ep::CPU::default().with_arena_allocator(false).build()])
            .build()
            .expect("ort env init")
    })
}

#[cfg(feature = "onnx")]
fn load_session(path: &std::path::Path) -> Result<ort::session::Session> {
    ort::session::Session::builder(ort_env())
        .map_err(|e| TtsError::Other(anyhow::anyhow!("ort builder: {e}")))?
        .with_intra_threads(4)
        .map_err(|e| TtsError::Other(anyhow::anyhow!("ort threads: {e}")))?
        .commit_from_file(path)
        .map_err(|e| TtsError::Other(anyhow::anyhow!("ort load {}: {e}", path.display())))
}

#[cfg(feature = "onnx")]
fn load_bundle(dir: &std::path::Path) -> Result<std::sync::Arc<Bundle>> {
    if let Some(b) = bundle_cache().lock().unwrap().get(dir) { return Ok(b.clone()); }
    let onnx_dir = dir.join("onnx");
    let need = ["duration_predictor.onnx", "text_encoder.onnx", "vector_estimator.onnx", "vocoder.onnx"];
    for f in need {
        if !onnx_dir.join(f).exists() {
            return Err(TtsError::ModelNotDownloaded(format!("supertonic missing onnx/{f}")));
        }
    }
    // unicode_indexer.json: object {codepoint: id} or array indexed by codepoint
    let idx_path = onnx_dir.join("unicode_indexer.json");
    let idx_txt = std::fs::read_to_string(&idx_path)
        .map_err(|e| TtsError::Other(anyhow::anyhow!("unicode_indexer: {e}")))?;
    let idx_val: serde_json::Value = serde_json::from_str(&idx_txt)
        .map_err(|e| TtsError::Other(anyhow::anyhow!("unicode_indexer parse: {e}")))?;
    let mut indexer: HashMap<i64, i64> = HashMap::new();
    match &idx_val {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                if let (Ok(cp), Some(id)) = (k.parse::<i64>(), v.as_i64()) { indexer.insert(cp, id); }
            }
        }
        serde_json::Value::Array(arr) => {
            for (cp, v) in arr.iter().enumerate() {
                if let Some(id) = v.as_i64() { indexer.insert(cp as i64, id); }
            }
        }
        _ => {}
    }
    let mut sample_rate = 44100u32;
    if let Ok(tts) = std::fs::read_to_string(onnx_dir.join("tts.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&tts) {
            if let Some(sr) = v.pointer("/ae/sample_rate").and_then(|x| x.as_u64()) {
                sample_rate = sr as u32;
            }
        }
    }
    let bundle = std::sync::Arc::new(Bundle {
        dp: Mutex::new(load_session(&onnx_dir.join("duration_predictor.onnx"))?),
        te: Mutex::new(load_session(&onnx_dir.join("text_encoder.onnx"))?),
        ve: Mutex::new(load_session(&onnx_dir.join("vector_estimator.onnx"))?),
        voc: Mutex::new(load_session(&onnx_dir.join("vocoder.onnx"))?),
        indexer,
        sample_rate,
    });
    bundle_cache().lock().unwrap().insert(dir.to_path_buf(), bundle.clone());
    Ok(bundle)
}

struct VoiceStyle { ttl: Vec<f32>, dp: Vec<f32> }

fn load_voice(dir: &std::path::Path, voice_id: &str) -> Result<VoiceStyle> {
    let id = if voice_id.is_empty() { "F1" } else { voice_id };
    let path = dir.join("voice_styles").join(format!("{id}.json"));
    let txt = std::fs::read_to_string(&path)
        .map_err(|_| TtsError::VoiceNotFound(id.into()))?;
    let v: serde_json::Value = serde_json::from_str(&txt)
        .map_err(|e| TtsError::Other(anyhow::anyhow!("voice json: {e}")))?;
    fn flatten(v: &serde_json::Value, out: &mut Vec<f32>) {
        match v {
            serde_json::Value::Array(a) => for x in a { flatten(x, out); },
            serde_json::Value::Number(n) => if let Some(f) = n.as_f64() { out.push(f as f32); },
            _ => {}
        }
    }
    let arr = |key: &str| -> Result<Vec<f32>> {
        let a = v.pointer(&format!("/{}/data", key))
            .ok_or_else(|| TtsError::Other(anyhow::anyhow!("voice {id} missing {key}.data")))?;
        let mut out = Vec::new();
        flatten(a, &mut out);
        Ok(out)
    };
    Ok(VoiceStyle { ttl: arr("style_ttl")?, dp: arr("style_dp")? })
}

struct SimpleRng(u64);
impl SimpleRng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13; x ^= x >> 7; x ^= x << 17;
        self.0 = x;
        x
    }
    fn next_f32(&mut self) -> f32 { (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32 }
    fn gaussian(&mut self) -> f32 {
        // Box-Muller
        let u1 = self.next_f32().max(1e-9);
        let u2 = self.next_f32();
        (-2.0f32 * u1.ln()).sqrt() * (2.0 * std::f32::consts::PI * u2).cos()
    }
}

fn split_chunks(text: &str, max_chars: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut cur = String::new();
    for sent in text.split_inclusive(['.', '!', '?', '\n']) {
        if cur.len() + sent.len() > max_chars && !cur.is_empty() {
            chunks.push(std::mem::take(&mut cur));
        }
        // hard-split very long sentences
        let mut rest = sent;
        while rest.len() > max_chars {
            let cut = rest.char_indices().nth(max_chars).map(|(i, _)| i).unwrap_or(rest.len());
            chunks.push(rest[..cut].to_string());
            rest = &rest[cut..];
        }
        cur.push_str(rest);
    }
    if !cur.trim().is_empty() { chunks.push(cur); }
    if chunks.is_empty() { chunks.push(text.to_string()); }
    chunks
}

impl SupertonicEngine {
    pub fn new(dir: PathBuf) -> Self { Self { dir } }
    fn has_weights(&self) -> bool { self.dir.join("onnx/vector_estimator.onnx").exists() }
}

#[cfg(feature = "onnx")]
fn run_first(sess: &mut ort::session::Session, inputs: Vec<(String, ort::session::SessionInputValue<'static>)>, what: &str) -> Result<(Vec<usize>, Vec<f32>)> {
    let name = sess.outputs()[0].name().to_string();
    let outputs = sess.run(inputs).map_err(|e| TtsError::Other(anyhow::anyhow!("{what}: {e}")))?;
    let arr = outputs[name.as_str()].try_extract_array::<f32>()
        .map_err(|e| TtsError::Other(anyhow::anyhow!("{what} extract: {e}")))?;
    Ok((arr.shape().to_vec(), arr.iter().cloned().collect()))
}

impl TtsEngine for SupertonicEngine {
    fn engine_id(&self) -> &'static str { "supertonic" }
    fn voices(&self) -> Vec<VoiceInfo> {
        // Supertonic voices are style JSONs F1..F5/M1..M5 (no language/gender split beyond letter)
        let mut out = Vec::new();
        for id in ["F1", "F2", "F3", "F4", "F5", "M1", "M2", "M3", "M4", "M5"] {
            if self.dir.join("voice_styles").join(format!("{id}.json")).exists() {
                out.push(VoiceInfo { engine_id: "supertonic".into(), id: id.into(), name: id.into(),
                    language: None, gender: Some(if id.starts_with('F') { "female".into() } else { "male".into() }) });
            }
        }
        if out.is_empty() { out = list_voices("supertonic", &self.dir); }
        out
    }

    fn speak(&self, text: &str, voice_id: &str, speed: f32) -> Result<Vec<u8>> {
        if !self.has_weights() { return Err(TtsError::ModelNotDownloaded("supertonic".into())); }
        #[cfg(not(feature = "onnx"))]
        { let _ = (text, voice_id, speed); return Err(TtsError::EngineUnavailable); }
        #[cfg(feature = "onnx")]
        {
            use unicode_normalization::UnicodeNormalization;
            let bundle = load_bundle(&self.dir)?;
            let voice = load_voice(&self.dir, voice_id)?;
            let sr = bundle.sample_rate as f64;
            let speed = if speed <= 0.0 { 1.0 } else { speed };
            let lang = if text.chars().any(|c| (c as u32) > 0x2FFF) { "na" } else { "en" };
            let mut all: Vec<f32> = Vec::new();
            let mut rng = SimpleRng(
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64).unwrap_or(0x1234_5678) ^ (text.len() as u64) << 7,
            );
            for (ci, chunk) in split_chunks(text, 300).iter().enumerate() {
                if ci > 0 { all.extend(std::iter::repeat(0f32).take((sr * 0.3) as usize)); }
                let wrapped = format!("<{lang}>{chunk}</{lang}>");
                let mut ids: Vec<i64> = Vec::new();
                for ch in wrapped.nfkd() {
                    if let Some(id) = bundle.indexer.get(&(ch as i64)) { ids.push(*id); }
                }
                if ids.is_empty() { continue; }
                let tlen = ids.len();
                let text_mask: Vec<f32> = vec![1.0; tlen];
                fn mk_i64(data: &[i64], shape: Vec<usize>) -> Result<ort::session::SessionInputValue<'static>> {
                    ort::value::Tensor::<i64>::from_array((shape, data.to_vec()))
                        .map(|t| t.into_dyn().into())
                        .map_err(|e| TtsError::Other(anyhow::anyhow!("ids tensor: {e}")))
                }
                fn mk_f32(data: &[f32], shape: Vec<usize>) -> Result<ort::session::SessionInputValue<'static>> {
                    ort::value::Tensor::<f32>::from_array((shape, data.to_vec()))
                        .map(|t| t.into_dyn().into())
                        .map_err(|e| TtsError::Other(anyhow::anyhow!("f32 tensor: {e}")))
                }
                // duration
                let dur_secs = {
                    let mut sess = bundle.dp.lock().unwrap();
                    let inputs = vec![
                        ("text_ids".to_string(), mk_i64(&ids, vec![1, tlen])?),
                        ("style_dp".to_string(), mk_f32(&voice.dp, vec![1, 8, 16])?),
                        ("text_mask".to_string(), mk_f32(&text_mask, vec![1, 1, tlen])?),
                    ];
                    let (_s, out) = run_first(&mut sess, inputs, "duration_predictor")?;
                    (out.first().cloned().unwrap_or(1.0) / speed).max(0.1)
                };
                // text embeddings
                let (temb_shape, text_emb) = {
                    let mut sess = bundle.te.lock().unwrap();
                    let inputs = vec![
                        ("text_ids".to_string(), mk_i64(&ids, vec![1, tlen])?),
                        ("style_ttl".to_string(), mk_f32(&voice.ttl, vec![1, 50, 256])?),
                        ("text_mask".to_string(), mk_f32(&text_mask, vec![1, 1, tlen])?),
                    ];
                    run_first(&mut sess, inputs, "text_encoder")?
                };
                let samples_want = (dur_secs as f64 * sr) as usize;
                let latent_len = ((samples_want as f64) / 3072.0).ceil().max(1.0) as usize;
                let mut latent: Vec<f32> = (0..144 * latent_len).map(|_| rng.gaussian()).collect();
                let latent_mask: Vec<f32> = vec![1.0; latent_len];
                let total_steps = 8f32;
                for step in 0..total_steps as usize {
                    let mut sess = bundle.ve.lock().unwrap();
                    let inputs = vec![
                        ("noisy_latent".to_string(), mk_f32(&latent, vec![1, 144, latent_len])?),
                        ("text_emb".to_string(), mk_f32(&text_emb, temb_shape.clone())?),
                        ("style_ttl".to_string(), mk_f32(&voice.ttl, vec![1, 50, 256])?),
                        ("latent_mask".to_string(), mk_f32(&latent_mask, vec![1, 1, latent_len])?),
                        ("text_mask".to_string(), mk_f32(&text_mask, vec![1, 1, tlen])?),
                        ("current_step".to_string(), mk_f32(&[step as f32], vec![1])?),
                        ("total_step".to_string(), mk_f32(&[total_steps], vec![1])?),
                    ];
                    let (_s, out) = run_first(&mut sess, inputs, "vector_estimator")?;
                    latent = out;
                }
                let wav = {
                    let mut sess = bundle.voc.lock().unwrap();
                    let inputs = vec![("latent".to_string(), mk_f32(&latent, vec![1, 144, latent_len])?)];
                    let (_s, out) = run_first(&mut sess, inputs, "vocoder")?;
                    out
                };
                let take = samples_want.min(wav.len());
                all.extend_from_slice(&wav[..take]);
            }
            if all.is_empty() {
                return Err(TtsError::Other(anyhow::anyhow!("Supertonic produced no audio (empty text after unicode filtering?)")));
            }
            Ok(encode_wav(&all, bundle.sample_rate))
        }
    }
}
