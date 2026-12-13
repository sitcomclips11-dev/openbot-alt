//! Kokoro-82M via provisioned sherpa-onnx runtime binary.
//! Download (Settings → Text-to-speech) provisions:
//!   sherpa-onnx v1.13.8 linux-x64-shared runtime (bin/sherpa-onnx-offline-tts)
//!   kokoro-int8-multi-lang-v1_0 model tarball (model.onnx, voices.bin, tokens.txt, lexicon)
//! Voice ids are the 54 v1.0 names; sid = index into the sorted list
//! (sherpa's published sid→name map order).

use super::*;

pub const VOICES: [&str; 54] = [
    "af_alloy", "af_aoede", "af_bella", "af_heart", "af_jessica", "af_kore", "af_nicole",
    "af_nova", "af_river", "af_sarah", "af_sky", "am_adam", "am_echo", "am_eric",
    "am_fenrir", "am_liam", "am_michael", "am_onyx", "am_puck", "am_santa", "bf_alice",
    "bf_emma", "bf_isabella", "bf_lily", "bm_daniel", "bm_fable", "bm_george", "bm_lewis",
    "ef_dora", "em_alex", "em_santa", "ff_siwis", "hf_alpha", "hf_beta", "hm_omega",
    "hm_psi", "if_sara", "im_nicola", "jf_alpha", "jf_gongitsune", "jf_nezumi",
    "jf_tebukuro", "jm_kumo", "pf_dora", "pm_alex", "pm_santa", "zf_xiaobei",
    "zf_xiaoni", "zf_xiaoxiao", "zf_xiaoyi", "zm_yunjian", "zm_yunxi", "zm_yunxia",
    "zm_yunyang",
];

pub struct KokoroEngine { dir: std::path::PathBuf }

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

pub fn sherpa_bin() -> Option<PathBuf> {
    #[cfg(windows)]
    let name = "sherpa-onnx-offline-tts.exe";
    #[cfg(not(windows))]
    let name = "sherpa-onnx-offline-tts";
    find_file(&tts_root().join("sherpa-runtime"), name)
}

pub(crate) fn sherpa_lib_dir() -> Option<PathBuf> {
    let bin = sherpa_bin()?;
    // runtime layout: <root>/bin/<binary> + <root>/lib/*
    bin.parent()?.parent().map(|r| r.join("lib"))
}

impl KokoroEngine {
    pub fn new(dir: std::path::PathBuf) -> Self { Self { dir } }
    fn model_dir(&self) -> Option<(PathBuf, PathBuf)> {
        // int8 tarball ships model.int8.onnx; fp32/other layouts ship model.onnx
        let found = find_file(&self.dir, "model.int8.onnx").or_else(|| find_file(&self.dir, "model.onnx"))?;
        let dir = found.parent()?.to_path_buf();
        Some((dir, found))
    }
}

impl TtsEngine for KokoroEngine {
    fn engine_id(&self) -> &'static str { "kokoro" }
    fn voices(&self) -> Vec<VoiceInfo> {
        VOICES.iter().map(|v| {
            let (lang, gender) = kokoro_lang_gender(v);
            VoiceInfo { engine_id: "kokoro".into(), id: v.to_string(), name: v.to_string(), language: lang, gender }
        }).collect()
    }
    fn speak(&self, text: &str, voice_id: &str, speed: f32) -> Result<Vec<u8>> {
        let Some(bin) = sherpa_bin() else {
            return Err(TtsError::ModelNotDownloaded("kokoro sherpa runtime not provisioned (Download in Settings)".into()));
        };
        let Some((mdir, model_path)) = self.model_dir() else {
            return Err(TtsError::ModelNotDownloaded("kokoro".into()));
        };
        let sid = if voice_id.is_empty() {
            VOICES.iter().position(|v| *v == "af_heart").unwrap_or(0)
        } else {
            VOICES.iter().position(|v| *v == voice_id).ok_or_else(|| TtsError::VoiceNotFound(voice_id.into()))?
        };
        // Chunk long text (single-argv synth hits ARG_MAX / flag-parsing hazards).
        let chunks = crate::split_text_chunks(text, 400);
        if chunks.len() <= 1 {
            return self.synth_once(&bin, &mdir, &model_path, sid, speed, text);
        }
        let mut wavs = Vec::new();
        for c in &chunks { wavs.push(self.synth_once(&bin, &mdir, &model_path, sid, speed, c)?); }
        Ok(crate::concat_wavs(&wavs, 24000))
    }
}

impl KokoroEngine {
    fn synth_once(&self, bin: &std::path::Path, mdir: &std::path::Path, model_path: &std::path::Path, sid: usize, speed: f32, text: &str) -> Result<Vec<u8>> {
        let tmp = std::env::temp_dir().join(format!("ob-kokoro-{}-{}.wav",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
        let mut cmd = std::process::Command::new(&bin);
        cmd.arg(format!("--kokoro-model={}", model_path.display()))
            .arg(format!("--kokoro-voices={}", mdir.join("voices.bin").display()))
            .arg(format!("--kokoro-tokens={}", mdir.join("tokens.txt").display()));
        // lexicon: join all lexicon-*.txt present (us/gb/zh in multi-lang tarball)
        let mut lexicons: Vec<String> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&mdir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with("lexicon-") && name.ends_with(".txt") {
                    lexicons.push(e.path().display().to_string());
                }
            }
        }
        lexicons.sort();
        if !lexicons.is_empty() {
            cmd.arg(format!("--kokoro-lexicon={}", lexicons.join(",")));
        }
        let data_dir = mdir.join("espeak-ng-data");
        if data_dir.is_dir() {
            cmd.arg(format!("--kokoro-data-dir={}", data_dir.display()));
        }
        cmd.arg(format!("--sid={sid}"))
            .arg(format!("--speed={}", if speed <= 0.0 { 1.0 } else { speed }))
            .arg(format!("--output-filename={}", tmp.display()))
            .arg(text);
        if let Some(lib) = sherpa_lib_dir() {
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
            .map_err(|e| TtsError::Other(anyhow::anyhow!("sherpa-onnx-offline-tts spawn/timeout: {e}")))?;
        let wav = std::fs::read(&tmp);
        let _ = std::fs::remove_file(&tmp); // always clean up, incl. failure paths
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let mut tail: Vec<&str> = stderr.lines().rev().take(3).collect();
            tail.reverse();
            return Err(TtsError::Other(anyhow::anyhow!("sherpa kokoro failed ({}): {}", out.status, tail.join(" | "))));
        }
        wav.map_err(|e| TtsError::Other(anyhow::anyhow!("read kokoro wav: {e}")))
    }
}
