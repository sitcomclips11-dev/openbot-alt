//! Transcriber engines. `CohereEngine` = Cohere Transcribe 2.0 Nano via
//! ONNX Runtime (feature `onnx`); without the feature it reports
//! `EngineUnavailable` honestly while the download/VAD/UX pipeline works.
//! Preprocessing constants are isolated in `preprocess` so they can be
//! corrected against the model card/research without touching call sites.
//! See docs/research-cohere-stt.md.

use crate::{Result, SttError};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Word { pub text: &'static str, pub start_s: f64, pub end_s: f64 }

#[derive(Debug, Clone)]
pub struct Transcript {
    pub text: String,
    pub words: Vec<(String, f64, f64)>, // word-level timestamps (Transcribe 2 feature)
    pub language: Option<String>,
}

pub trait Transcriber: Send + Sync {
    fn transcribe_pcm16_16k(&self, pcm_f32_16k: &[f32]) -> Result<Transcript>;
    fn name(&self) -> &'static str;
}

/// No-op engine used when the `onnx` feature/model is absent.
pub struct StubEngine;
impl Transcriber for StubEngine {
    fn transcribe_pcm16_16k(&self, _pcm: &[f32]) -> Result<Transcript> {
        #[cfg(not(feature = "onnx"))]
        { Err(SttError::EngineUnavailable) }
        #[cfg(feature = "onnx")]
        { Err(SttError::ModelNotDownloaded) }
    }
    fn name(&self) -> &'static str { "stub" }
}

/// Log-mel preprocessing parameters for Cohere Transcribe (to verify against
/// model card — see research doc; isolated constants, not magic numbers).
pub mod preprocess {
    pub const SAMPLE_RATE: u32 = 16000;
    pub const N_FFT: usize = 512;
    pub const HOP: usize = 160;
    pub const N_MELS: usize = 128; // Cohere Transcribe: 128 Slaney mel bins (research-cohere-stt §4.1)
    pub const WIN_MS: f64 = 25.0;
    /// Resample linear (good enough for endpointed clean-mode audio;
    /// production: sinc via dasp — noted in BLOCKERS).
    pub fn resample_to_16k(samples: &[f32], src_rate: u32) -> Vec<f32> {
        if src_rate == SAMPLE_RATE { return samples.to_vec(); }
        let ratio = src_rate as f64 / SAMPLE_RATE as f64;
        let mut out = Vec::with_capacity((samples.len() as f64 / ratio) as usize);
        let mut i = 0.0f64;
        while (i as usize) < samples.len() {
            let a = samples[i as usize] as f64;
            let b = samples.get((i as usize) + 1).map(|v| *v as f64).unwrap_or(a);
            out.push((a + (b - a) * i.fract()) as f32);
            i += ratio;
        }
        out
    }
}

pub struct CohereEngine {
    model_dir: std::path::PathBuf,
    #[cfg(feature = "onnx")]
    session: std::sync::Mutex<Option<ort::session::Session>>,
    #[cfg(feature = "onnx")]
    decoder_session: std::sync::Mutex<Option<ort::session::Session>>,
}


/// The ONE ONNX Runtime environment for this process (ort allows exactly one;
/// a second `EnvironmentBuilder::build()` errors). Shared by ob-stt and
/// ob-tts (Supertonic) — each crate previously built its own, so whichever
/// engine initialised second failed/panicked inside the daemon.
#[cfg(feature = "onnx")]
pub fn shared_ort_env() -> &'static ort::environment::Environment {
    static ENV: std::sync::OnceLock<ort::environment::Environment> = std::sync::OnceLock::new();
    ENV.get_or_init(|| {
        // Register all providers in a SINGLE with_execution_providers call:
        // in ort rc.15 that setter assigns, so calling it per-provider (as
        // before) silently kept only the last one (CPU) — GPU never engaged.
        let mut eps: Vec<ort::ep::ExecutionProviderDispatch> = Vec::new();
        #[cfg(feature = "cuda")]
        eps.push(ort::ep::CUDA::default().build());
        #[cfg(feature = "directml")]
        eps.push(ort::ep::DirectML::default().build());
        eps.push(ort::ep::CPU::default().with_arena_allocator(false).build());
        ort::init()
            .with_execution_providers(eps)
            .build()
            .expect("ort environment init")
    })
}

#[cfg(feature = "onnx")]
fn ort_env() -> &'static ort::environment::Environment { shared_ort_env() }


#[cfg(feature = "onnx")]
fn extract_vec(v: &ort::value::DynValue, what: &str) -> Result<(Vec<usize>, Vec<f32>, bool)> {
    if let Ok(arr) = v.try_extract_array::<f32>() {
        return Ok((arr.shape().to_vec(), arr.iter().cloned().collect(), false));
    }
    // q4f16 graphs emit f16 tensors; q4/fp32 tiers emit f32 — detect per tensor.
    match v.try_extract_array::<half::f16>() {
        Ok(arr) => Ok((arr.shape().to_vec(), arr.iter().map(|x| x.to_f32()).collect(), true)),
        Err(e) => Err(SttError::Other(anyhow::anyhow!("extract {what}: {e}"))),
    }
}

#[cfg(feature = "onnx")]
fn make_tensor_f32_or_f16(shape: Vec<usize>, data: &[f32], is_f16: bool) -> std::result::Result<ort::session::SessionInputValue<'static>, String> {
    if is_f16 {
        ort::value::Tensor::<half::f16>::from_array((shape, data.iter().map(|v| half::f16::from_f32(*v)).collect::<Vec<_>>()))
            .map(|t| t.into_dyn().into()).map_err(|e| e.to_string())
    } else {
        ort::value::Tensor::<f32>::from_array((shape, data.to_vec()))
            .map(|t| t.into_dyn().into()).map_err(|e| e.to_string())
    }
}

impl CohereEngine {
    pub fn new(model_dir: std::path::PathBuf) -> Self {
        Self { model_dir, #[cfg(feature = "onnx")] session: std::sync::Mutex::new(None), #[cfg(feature = "onnx")] decoder_session: std::sync::Mutex::new(None) }
    }
    pub fn model_dir(&self) -> &std::path::Path { &self.model_dir }
    pub fn is_model_present(&self) -> bool { crate::download::is_downloaded(&self.model_dir) }

    fn decode_tokens(&self, ids: &[i64]) -> String {
        // Cache the parsed vocab per tokenizer path (re-parsing 1.8 MB of JSON
        // on every utterance made always-on dictation wasteful).
        static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, std::sync::Arc<std::collections::HashMap<i64, String>>>>> = std::sync::OnceLock::new();
        let tok_path = self.model_dir.join("tokenizer.json");
        let cache = CACHE.get_or_init(|| std::sync::Mutex::new(Default::default()));
        let rev = {
            let mut guard = cache.lock().unwrap();
            if let Some(r) = guard.get(&tok_path) { r.clone() } else {
                let load = |p: &std::path::Path| -> Option<std::collections::HashMap<i64, String>> {
                    let txt = std::fs::read_to_string(p).ok()?;
                    let v: serde_json::Value = serde_json::from_str(&txt).ok()?;
                    let vocab = v.pointer("/model/vocab")?.as_object()?;
                    let mut rev: std::collections::HashMap<i64, String> = Default::default();
                    for (tok, id) in vocab { if let Some(i) = id.as_i64() { rev.insert(i, tok.replace('\u{2581}', " ")); } }
                    Some(rev)
                };
                let r = std::sync::Arc::new(load(&tok_path).unwrap_or_default());
                guard.insert(tok_path.clone(), r.clone());
                r
            }
        };
        let mut s = String::new();
        for id in ids { if let Some(tok) = rev.get(id) { s.push_str(tok); } }
        s.trim().to_string()
    }

    #[cfg(feature = "onnx")]
    fn ensure_session(&self) -> Result<()> {
        let mut g = self.session.lock().unwrap();
        if g.is_some() { return Ok(()); }
        // Prefer quantised encoder file (lowest usable quant) present in dir.
        // Downloaded layout: graphs under onnx/ subdir with external data.
        fn collect(dir: &std::path::Path, depth: usize, out: &mut Vec<std::path::PathBuf>) {
            if depth > 3 { return; }
            let Ok(rd) = std::fs::read_dir(dir) else { return };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() { collect(&p, depth + 1, out); }
                else if p.extension().map(|x| x == "onnx").unwrap_or(false) { out.push(p); }
            }
        }
        let mut candidates: Vec<std::path::PathBuf> = Vec::new();
        collect(&self.model_dir, 0, &mut candidates);
        candidates.sort_by_key(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            let mut s = 999i32;
            if n.contains("encoder") { s -= 100; }
            // lowest usable quant first (mirrors download::select_lowest_quant_files)
            if n.contains("q4f16") { s -= 400; }
            else if n.contains("q4") { s -= 350; }
            else if n.contains("int8") || n.contains("q8") { s -= 300; }
            else if n.contains("quant") { s -= 250; }
            else if n.contains("fp16") { s -= 50; }
            s
        });
        let path = candidates.into_iter().next().ok_or(SttError::ModelNotDownloaded)?;
        let session = ort::session::Session::builder(ort_env())
            .map_err(|e| SttError::Other(anyhow::anyhow!("ort session builder: {e}")))?
            .with_intra_threads(4)
            .map_err(|e| SttError::Other(anyhow::anyhow!("ort intra threads: {e}")))?
            .commit_from_file(&path)
            .map_err(|e| SttError::Other(anyhow::anyhow!("ort load {}: {e}", path.display())))?;
        // Load the decoder graph too, but assign BOTH sessions only after
        // every load succeeded — assigning the encoder first meant a decoder
        // failure poisoned the engine forever (early-return saw encoder present).
        let decoder_session = {
            let mut dcands: Vec<std::path::PathBuf> = Vec::new();
            collect(&self.model_dir, 0, &mut dcands);
            dcands.retain(|p| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase().contains("decoder"));
            // Prefer the same lowest-quant tier (q4f16), accept any decoder tier.
            dcands.sort_by_key(|p| {
                let n = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                if n.contains("q4f16") { 0 } else if n.contains("q4") { 1 } else if n.contains("int8") || n.contains("q8") { 2 } else { 3 }
            });
            match dcands.into_iter().next() {
                Some(dpath) => Some(ort::session::Session::builder(ort_env())
                    .map_err(|e| SttError::Other(anyhow::anyhow!("ort dec builder: {e}")))?
                    .with_intra_threads(4)
                    .map_err(|e| SttError::Other(anyhow::anyhow!("ort dec threads: {e}")))?
                    .commit_from_file(&dpath)
                    .map_err(|e| SttError::Other(anyhow::anyhow!("ort load decoder {}: {e}", dpath.display())))?),
                None => None,
            }
        };
        *g = Some(session);
        if let Some(ds) = decoder_session {
            *self.decoder_session.lock().unwrap() = Some(ds);
        }
        Ok(())
    }
}

impl Transcriber for CohereEngine {
    fn name(&self) -> &'static str { "cohere-transcribe-2.0-nano (onnx, cpu)" }
    fn transcribe_pcm16_16k(&self, pcm: &[f32]) -> Result<Transcript> {
        if pcm.len() < 1600 { return Err(SttError::TooShort); }
        if !self.is_model_present() { return Err(SttError::ModelNotDownloaded); }
        #[cfg(feature = "onnx")]
        {
            self.ensure_session()?;
            let err = |e: String| SttError::Other(anyhow::anyhow!(e));
            let (feats, frames) = crate::mel::compute(pcm);
            // encoder contract: input_features [1, T, 128] (time-major; verified live)
            let mut flat: Vec<f32> = Vec::with_capacity(crate::mel::N_MELS * frames);
            for ti in 0..frames { for m in 0..crate::mel::N_MELS { flat.push(feats[m][ti]); } }
            // ---- encoder: input_features [1,128,T] -> last_hidden_state [1,S,D] ----
            let (enc_shape, enc_data, enc_is_f16): (Vec<usize>, Vec<f32>, bool) = {
                let mut g = self.session.lock().unwrap();
                let sess = g.as_mut().ok_or(SttError::ModelNotDownloaded)?;
                let input = ort::value::Tensor::<f32>::from_array((vec![1usize, frames, crate::mel::N_MELS], flat))
                    .map_err(|e| err(format!("mel tensor: {e}")))?;
                let outputs = sess.run(ort::inputs!["input_features" => input])
                    .map_err(|e| err(format!("encoder run: {e}")))?;
                extract_vec(&outputs["last_hidden_state"], "last_hidden_state")?
            };
            // ---- decoder greedy loop with KV cache threading ----
            let mut dec_g = self.decoder_session.lock().unwrap();
            let dec = dec_g.as_mut().ok_or_else(|| err("decoder session missing".into()))?;
            let present_names: Vec<String> = dec.outputs().iter().map(|o| o.name().to_string()).collect();
            // decoder layers derived from graph outputs (Nano=4, 2B=8)
            let layers: usize = present_names.iter().filter_map(|n| {
                n.strip_prefix("present.").and_then(|r| r.split('.').next()).and_then(|i| i.parse::<usize>().ok())
            }).max().map(|m| m + 1).unwrap_or(4);
            // cache: input-name -> (shape, data, is_f16)
            let mut cache: std::collections::HashMap<String, (Vec<usize>, Vec<f32>, bool)> = Default::default();
            for l in 0..layers {
                // self-attn KV heads=4, cross-attn (encoder) KV heads=8 (verified live on Nano)
                cache.insert(format!("past_key_values.{l}.decoder.key"), (vec![1usize, 4, 0, 128], Vec::new(), enc_is_f16));
                cache.insert(format!("past_key_values.{l}.decoder.value"), (vec![1usize, 4, 0, 128], Vec::new(), enc_is_f16));
                cache.insert(format!("past_key_values.{l}.encoder.key"), (vec![1usize, 8, 0, 128], Vec::new(), enc_is_f16));
                cache.insert(format!("past_key_values.{l}.encoder.value"), (vec![1usize, 8, 0, 128], Vec::new(), enc_is_f16));
            }
            // prompt: [13764, 7, 4, 5, verbatim=221, unknown-lang=21], EOS=3 (model card)
            let mut cur_ids: Vec<i64> = vec![13764, 7, 4, 5, 221, 21];
            let mut generated: Vec<i64> = Vec::new();
            for _step in 0..512 {
                let seq = cur_ids.len();
                let ids_t = ort::value::Tensor::<i64>::from_array((vec![1usize, seq], cur_ids.clone()))
                    .map_err(|e| err(format!("ids tensor: {e}")))?;
                let enc_t = make_tensor_f32_or_f16(enc_shape.clone(), &enc_data, enc_is_f16)
                    .map_err(|e| err(format!("enc tensor: {e}")))?;
                let mut map: std::collections::HashMap<String, ort::session::SessionInputValue> = Default::default();
                map.insert("input_ids".to_string(), ids_t.into_dyn().into());
                map.insert("encoder_hidden_states".to_string(), enc_t);
                for (name, (shape, data, is_f16)) in cache.iter() {
                    let t = make_tensor_f32_or_f16(shape.clone(), data, *is_f16)
                        .map_err(|e| err(format!("cache tensor {name}: {e}")))?;
                    map.insert(name.clone(), t);
                }
                let outputs = dec.run(map).map_err(|e| err(format!("decoder run step {_step}: {e}")))?;
                let (shape, flat_l, _logits_f16) = extract_vec(&outputs["logits"], "logits")?;
                let vocab = *shape.last().unwrap_or(&0);
                let (rows, _cols) = shape.split_at(shape.len().saturating_sub(1));
                let total_rows: usize = rows.iter().product::<usize>().max(1);
                let last = &flat_l[(total_rows - 1) * vocab..total_rows * vocab];
                let mut best = 0usize; let mut best_v = f32::NEG_INFINITY;
                for (i, v) in last.iter().enumerate() { if *v > best_v { best_v = *v; best = i; } }
                // thread cache: present.X -> past.X
                let mut new_cache = cache;
                for pname in present_names.iter().filter(|n| n.starts_with("present.")) {
                    let past_name = pname.replacen("present.", "past_key_values.", 1);
                    if let Ok((s, d, is_f16)) = extract_vec(&outputs[pname.as_str()], pname) {
                        new_cache.insert(past_name, (s, d, is_f16));
                    }
                }
                cache = new_cache;
                if best == 3 { break; } // EOS
                generated.push(best as i64);
                cur_ids = vec![best as i64];
            }
            drop(dec_g);
            let text = self.decode_tokens(&generated);
            return Ok(Transcript { text, words: Vec::new(), language: None });
        }
        #[cfg(not(feature = "onnx"))]
        { let _ = pcm; Err(SttError::EngineUnavailable) }
    }
}
