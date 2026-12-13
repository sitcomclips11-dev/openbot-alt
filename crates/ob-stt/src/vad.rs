//! Always-on "clean mode" VAD + speech segmenter + level meter.
//!
//! Parameters ported from QuickSTT's proven pipeline
//! (`quickstt-core/src/audio/vad.rs` + `pipeline.rs`): energy VAD with
//! adaptive noise floor, 256-sample hops @16 kHz, absolute RMS floor,
//! speech hold; segmenter with 500 ms preroll, 1280-sample (80 ms) chunks,
//! two-chunk start arming (click rejection), endpoint on 800 ms silence,
//! 12 s max segment. The `LevelMeter` feeds the dictation animation
//! (waveform bars) on both desktop (Slint) and Android (Compose).

#[derive(Debug, Clone, Copy)]
pub struct VadConfig {
    pub sample_rate: u32,
    pub hop: usize,            // 256
    pub abs_rms_floor: f32,    // 0.0055
    pub preroll_ms: u32,       // 500
    pub silence_end_ms: u32,   // 800
    pub hard_silence_ms: u32,  // 450
    pub max_segment_s: u32,    // 12
    pub sensitivity: f32,      // 0..100, default 55
}

impl Default for VadConfig {
    fn default() -> Self {
        Self { sample_rate: 16000, hop: 256, abs_rms_floor: 0.0055, preroll_ms: 500, silence_end_ms: 800, hard_silence_ms: 450, max_segment_s: 12, sensitivity: 55.0 }
    }
}

#[derive(Debug, Clone)]
pub struct EnergyVad {
    cfg: VadConfig,
    noise_floor: f32,
    hold_frames: u32,
    speaking: bool,
}

impl EnergyVad {
    pub fn new(cfg: VadConfig) -> Self { Self { cfg, noise_floor: 0.004, hold_frames: 0, speaking: false } }
    pub fn is_speaking(&self) -> bool { self.speaking }

    /// Feed one hop of 16 kHz mono; returns speech probability 0..1.
    pub fn push(&mut self, frame: &[f32]) -> f32 {
        let rms = (frame.iter().map(|x| x * x).sum::<f32>() / frame.len().max(1) as f32).sqrt();
        if !self.speaking {
            // adaptive floor only while not speaking (EMA)
            self.noise_floor = self.noise_floor * 0.98 + rms * 0.02;
        }
        let sens = (self.cfg.sensitivity / 100.0).clamp(0.0, 1.0);
        // threshold: more sensitive -> closer to noise floor
        let thr = self.cfg.abs_rms_floor + self.noise_floor * (1.6 - 1.2 * sens);
        let snr_db = 20.0 * (rms / (self.noise_floor + 1e-6)).log10().max(-30.0);
        let p_snr = 1.0 / (1.0 + (-(snr_db - 6.0) / 3.0).exp());
        let speech = rms > thr;
        if speech { self.hold_frames = 10; } else if self.hold_frames > 0 { self.hold_frames -= 1; }
        self.speaking = speech || self.hold_frames > 0;
        if speech { p_snr.clamp(0.05, 1.0) } else { p_snr * 0.2 }
    }
}

/// RMS level history for dictation-waveform animation.
#[derive(Debug, Clone, Default)]
pub struct LevelMeter {
    pub bars: Vec<f32>, // last N frame levels 0..1
    capacity: usize,
}
impl LevelMeter {
    pub fn new(capacity: usize) -> Self { Self { bars: Vec::with_capacity(capacity), capacity } }
    pub fn push(&mut self, frame: &[f32]) {
        let rms = (frame.iter().map(|x| x * x).sum::<f32>() / frame.len().max(1) as f32).sqrt();
        // perceptual scale: sqrt-ish + soft knee, mirrors dictation bars feel
        let v = (rms * 14.0).clamp(0.0, 1.0).powf(0.65);
        self.bars.push(v);
        if self.bars.len() > self.capacity { self.bars.remove(0); }
    }
    pub fn level(&self) -> f32 { self.bars.last().cloned().unwrap_or(0.0) }
}

#[derive(Debug, Clone, PartialEq)]
pub enum VadEvent {
    Started,
    Segment(Vec<f32>), // complete 16 kHz mono utterance (clean mode: noise-gated, preroll included)
    Level(f32, Vec<f32>), // (current level, bars snapshot for animation)
}

/// Always-on clean-mode processor: mic chunks in → segments out.
/// "Clean mode always on": continuous listening, noise-gated, endpointed,
/// never sends near-silence downstream (hallucination guard).
pub struct AlwaysOnCleanMode {
    vad: EnergyVad,
    meter: LevelMeter,
    cfg: VadConfig,
    preroll: Vec<f32>,
    segment: Vec<f32>,
    recording: bool,
    armed_chunks: u32,
    silence_ms: u32,
    seg_ms: u32,
    buffer: Vec<f32>,
}

impl AlwaysOnCleanMode {
    pub fn new(cfg: VadConfig) -> Self {
        Self {
            meter: LevelMeter::new(48),
            vad: EnergyVad::new(cfg),
            preroll: Vec::new(), segment: Vec::new(), recording: false, armed_chunks: 0, silence_ms: 0, seg_ms: 0, buffer: Vec::new(), cfg,
        }
    }
    pub fn meter(&self) -> &LevelMeter { &self.meter }

    pub fn push_pcm(&mut self, pcm: &[f32]) -> Vec<VadEvent> {
        let mut events = Vec::new();
        self.buffer.extend_from_slice(pcm);
        while self.buffer.len() >= self.cfg.hop {
            let frame: Vec<f32> = self.buffer.drain(..self.cfg.hop).collect();
            self.meter.push(&frame);
            let p = self.vad.push(&frame);
            events.push(VadEvent::Level(self.meter.level(), self.meter.bars.clone()));
            let frame_ms = (self.cfg.hop as u32 * 1000) / self.cfg.sample_rate;
            // preroll ring (500 ms)
            self.preroll.extend_from_slice(&frame);
            let max_pre = (self.cfg.preroll_ms * self.cfg.sample_rate / 1000) as usize;
            if self.preroll.len() > max_pre { let cut = self.preroll.len() - max_pre; self.preroll.drain(..cut); }

            if !self.recording {
                if p > 0.55 {
                    self.armed_chunks += 1;
                    if self.armed_chunks >= 2 { // two-chunk arming: click rejection
                        self.recording = true;
                        self.segment = self.preroll.clone();
                        self.seg_ms = self.cfg.preroll_ms;
                        self.silence_ms = 0;
                        events.push(VadEvent::Started);
                    }
                } else { self.armed_chunks = 0; }
            } else {
                self.segment.extend_from_slice(&frame);
                self.seg_ms += frame_ms;
                if p > 0.35 { self.silence_ms = 0; } else { self.silence_ms += frame_ms; }
                let hard = self.silence_ms >= self.cfg.hard_silence_ms && self.vad_silent_now();
                if self.silence_ms >= self.cfg.silence_end_ms || hard || self.seg_ms >= self.cfg.max_segment_s * 1000 {
                    let seg = std::mem::take(&mut self.segment);
                    // clean-mode gate: drop near-silence entirely
                    let rms = (seg.iter().map(|x| x * x).sum::<f32>() / seg.len().max(1) as f32).sqrt();
                    if rms > self.cfg.abs_rms_floor * 0.8 && seg.len() > 1600 {
                        events.push(VadEvent::Segment(seg));
                    }
                    self.recording = false; self.armed_chunks = 0; self.silence_ms = 0; self.seg_ms = 0;
                }
            }
        }
        events
    }
    fn vad_silent_now(&self) -> bool { !self.vad.is_speaking() }
    pub fn is_recording(&self) -> bool { self.recording }
}

/// Chunk accumulator used by both desktop (cpal) and server WAV uploads.
pub struct SpeechSegmenter { inner: AlwaysOnCleanMode }
impl Default for SpeechSegmenter { fn default() -> Self { Self::new(VadConfig::default()) } }
impl SpeechSegmenter {
    pub fn new(cfg: VadConfig) -> Self { Self { inner: AlwaysOnCleanMode::new(cfg) } }
    pub fn push(&mut self, pcm: &[f32]) -> Vec<VadEvent> { self.inner.push_pcm(pcm) }
    pub fn levels(&self) -> Vec<f32> { self.inner.meter().bars.clone() }
}

pub fn f32_to_pcm16(samples: &[f32]) -> Vec<i16> {
    samples.iter().map(|s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).collect()
}
pub fn pcm16_to_f32(samples: &[i16]) -> Vec<f32> {
    samples.iter().map(|s| *s as f32 / i16::MAX as f32).collect()
}
/// Parse a WAV (16-bit PCM, any rate -> caller resamples) into mono f32.
/// Walks real RIFF subchunks (fmt/data in any order, extra chunks tolerated)
/// instead of assuming a fixed 44-byte header.
pub fn parse_wav(bytes: &[u8]) -> anyhow::Result<(Vec<f32>, u32)> {
    anyhow::ensure!(bytes.len() > 44 && &bytes[0..4] == b"RIFF", "not a WAV");
    let mut channels: usize = 1;
    let mut rate: u32 = 16000;
    let mut bits: u32 = 16;
    let mut data: Option<&[u8]> = None;
    let mut i = 12usize;
    while i + 8 <= bytes.len() {
        let id = &bytes[i..i + 4];
        let size = u32::from_le_bytes([bytes[i + 4], bytes[i + 5], bytes[i + 6], bytes[i + 7]]) as usize;
        let start = i + 8;
        let end = (start + size).min(bytes.len());
        if id == b"fmt " && end - start >= 16 {
            channels = u16::from_le_bytes([bytes[start + 2], bytes[start + 3]]) as usize;
            rate = u32::from_le_bytes([bytes[start + 4], bytes[start + 5], bytes[start + 6], bytes[start + 7]]);
            bits = u16::from_le_bytes([bytes[start + 14], bytes[start + 15]]) as u32;
        } else if id == b"data" {
            data = Some(&bytes[start..end]);
        }
        i = end + (size % 2);
    }
    anyhow::ensure!(bits == 16, "only 16-bit WAV supported");
    let data = data.ok_or_else(|| anyhow::anyhow!("WAV has no data chunk"))?;
    let ch = channels.max(1);
    let mut mono = Vec::with_capacity(data.len() / (2 * ch));
    let mut frame = 0i32;
    let mut n = 0usize;
    for pair in data.chunks_exact(2) {
        // i32 accumulation: loud stereo (e.g. 30000+30000) overflowed i16 sum.
        frame += i16::from_le_bytes([pair[0], pair[1]]) as i32;
        n += 1;
        if n == ch { mono.push(frame as f32 / (i16::MAX as f32 * ch as f32)); frame = 0; n = 0; }
    }
    anyhow::ensure!(rate > 0, "WAV has no sample rate");
    Ok((mono, rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_wav(channels: u16, rate: u32, samples: &[i16], extra_junk: bool) -> Vec<u8> {
        let mut v = Vec::new();
        let data_bytes = samples.len() * 2;
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&[0u8; 4]);
        v.extend_from_slice(b"WAVE");
        if extra_junk { v.extend_from_slice(b"JUNK"); v.extend_from_slice(&4u32.to_le_bytes()); v.extend_from_slice(&[9u8; 4]); }
        v.extend_from_slice(b"fmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&channels.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
        v.extend_from_slice(&(channels * 2).to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&(data_bytes as u32).to_le_bytes());
        for s in samples { v.extend_from_slice(&s.to_le_bytes()); }
        v
    }

    #[test]
    fn parse_wav_stereo_loud_no_overflow() {
        // 30000 + 30000 would overflow an i16 sum; mean must be ~0.915.
        let wav = make_wav(2, 16000, &[30000, 30000, -30000, -30000], false);
        let (mono, rate) = parse_wav(&wav).unwrap();
        assert_eq!(rate, 16000);
        assert_eq!(mono.len(), 2);
        assert!((mono[0] - 30000.0 / 32767.0).abs() < 0.01, "mono[0]={}", mono[0]);
        assert!((mono[1] + 30000.0 / 32767.0).abs() < 0.01);
    }

    #[test]
    fn parse_wav_extra_chunk_and_mono() {
        let wav = make_wav(1, 8000, &[0, 16384, -16384], true);
        let (mono, rate) = parse_wav(&wav).unwrap();
        assert_eq!(rate, 8000);
        assert_eq!(mono.len(), 3);
        assert!((mono[1] - 0.5).abs() < 0.01);
    }
    #[test]
    fn segmenter_emits_on_speech_then_silence() {
        let mut s = SpeechSegmenter::new(VadConfig::default());
        let mut segs = 0;
        // 0.5s silence, 1s tone(200Hz-ish noise), 1.2s silence
        for _ in 0..31 { for e in s.push(&vec![0.0; 256]) { if let VadEvent::Segment(_) = e { segs += 1; } } }
        for n in 0..62 { let v: Vec<f32> = (0..256).map(|i| ((n * 256 + i) as f32 * 0.08).sin() * 0.4).collect(); for e in s.push(&v) { if let VadEvent::Segment(_) = e { segs += 1; } } }
        for _ in 0..75 { for e in s.push(&vec![0.0; 256]) { if let VadEvent::Segment(_) = e { segs += 1; } } }
        assert_eq!(segs, 1);
    }
    #[test]
    fn silence_alone_emits_nothing() {
        let mut s = SpeechSegmenter::new(VadConfig::default());
        let mut segs = 0;
        for _ in 0..200 { for e in s.push(&vec![0.0; 256]) { if let VadEvent::Segment(_) = e { segs += 1; } } }
        assert_eq!(segs, 0);
    }
}
