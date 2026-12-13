//! Cohere Transcribe mel frontend (Rust port of android MelFrontend.kt,
//! spec docs/research-cohere-stt.md §4.1): 16kHz, pre-emphasis 0.97,
//! n_fft 512, symmetric Hann window 400, hop 160, 128 Slaney mel bins,
//! log(E + 2^-24), per-bin mean/unbiased-std(+1e-5) normalisation.

pub const SAMPLE_RATE: u32 = 16000;
pub const N_FFT: usize = 512;
pub const WIN: usize = 400;
pub const HOP: usize = 160;
pub const N_MELS: usize = 128;

fn hz_to_mel(hz: f64) -> f64 {
    const F_SP: f64 = 200.0 / 3.0;
    if hz < 1000.0 { hz / F_SP } else { 15.0 + (hz / 1000.0).ln() / (6.4f64.ln() / 27.0) }
}
fn mel_to_hz(mel: f64) -> f64 {
    const F_SP: f64 = 200.0 / 3.0;
    if mel < 15.0 { mel * F_SP } else { 1000.0 * 6.4f64.powf((mel - 15.0) / 27.0) }
}

/// Returns [N_MELS][N_FFT/2+1] Slaney filterbank (area-normalised triangles).
pub fn mel_filterbank() -> Vec<Vec<f32>> {
    let mel_min = hz_to_mel(0.0);
    let mel_max = hz_to_mel(SAMPLE_RATE as f64 / 2.0);
    let hz_points: Vec<f64> = (0..=N_MELS + 1)
        .map(|i| mel_to_hz(mel_min + (mel_max - mel_min) * i as f64 / (N_MELS + 1) as f64))
        .collect();
    let bins = N_FFT / 2 + 1;
    let mut fb = vec![vec![0f32; bins]; N_MELS];
    for m in 0..N_MELS {
        let (left, center, right) = (hz_points[m], hz_points[m + 1], hz_points[m + 2]);
        for k in 0..bins {
            let hz = k as f64 * SAMPLE_RATE as f64 / N_FFT as f64;
            let v = if hz < left || hz > right { 0.0 }
                else if hz <= center { if center > left { (hz - left) / (center - left) } else { 0.0 } }
                else if right > center { (right - hz) / (right - center) } else { 0.0 };
            fb[m][k] = (v * (2.0 / (right - left))) as f32;
        }
    }
    fb
}

fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 { j ^= bit; bit >>= 1; }
        j |= bit;
        if i < j { re.swap(i, j); im.swap(i, j); }
    }
    let mut len = 2usize;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        let (wl_re, wl_im) = (ang.cos(), ang.sin());
        let mut i = 0;
        while i < n {
            let (mut w_re, mut w_im) = (1.0f64, 0.0f64);
            for k in 0..len / 2 {
                let u_re = re[i + k]; let u_im = im[i + k];
                let a_re = re[i + k + len / 2]; let a_im = im[i + k + len / 2];
                let v_re = a_re * w_re - a_im * w_im;
                let v_im = a_re * w_im + a_im * w_re;
                re[i + k] = u_re + v_re; im[i + k] = u_im + v_im;
                re[i + k + len / 2] = u_re - v_re; im[i + k + len / 2] = u_im - v_im;
                let n_re = w_re * wl_re - w_im * wl_im;
                w_im = w_re * wl_im + w_im * wl_re;
                w_re = n_re;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// Compute normalised log-mel features: returns (features[m][t], n_frames).
pub fn compute(samples: &[f32]) -> (Vec<Vec<f32>>, usize) {
    // pre-emphasis 0.97
    let mut x = vec![0f32; samples.len()];
    for i in 0..samples.len() {
        x[i] = if i == 0 { samples[i] } else { samples[i] - 0.97 * samples[i - 1] };
    }
    let frames = (x.len() / HOP).max(1);
    let bins = N_FFT / 2 + 1;
    let fb = mel_filterbank();
    let hann: Vec<f64> = (0..WIN).map(|i| 0.5 * (1.0 - (2.0 * std::f64::consts::PI * i as f64 / (WIN - 1) as f64).cos())).collect();
    let mut feats = vec![vec![0f32; frames]; N_MELS];
    let pad = (N_FFT - WIN) / 2;
    let mut re = vec![0.0f64; N_FFT];
    let mut im = vec![0.0f64; N_FFT];
    for f in 0..frames {
        re.iter_mut().for_each(|v| *v = 0.0);
        im.iter_mut().for_each(|v| *v = 0.0);
        let start = f * HOP;
        for i in 0..WIN {
            let idx = start + i;
            if idx < x.len() { re[pad + i] = x[idx] as f64 * hann[i]; }
        }
        fft(&mut re, &mut im);
        let mut power = vec![0.0f64; bins];
        for k in 0..bins { power[k] = re[k] * re[k] + im[k] * im[k]; }
        for m in 0..N_MELS {
            let mut e = 0.0f64;
            for k in 0..bins { e += fb[m][k] as f64 * power[k]; }
            feats[m][f] = (e + 2.0f64.powf(-24.0)).ln() as f32;
        }
    }
    // per-bin mean / unbiased std (+1e-5)
    for m in 0..N_MELS {
        let row = &mut feats[m];
        let mean = row.iter().sum::<f32>() / frames as f32;
        let var = row.iter().map(|v| (*v - mean) * (*v - mean)).sum::<f32>() / (frames.saturating_sub(1).max(1)) as f32;
        let std = var.sqrt() + 1e-5;
        for v in row.iter_mut() { *v = (*v - mean) / std; }
    }
    (feats, frames)
}

#[cfg(test)]
mod tests {
    #[test]
    fn mel_shape_and_finite() {
        let samples: Vec<f32> = (0..16000).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        let (feats, frames) = super::compute(&samples);
        assert_eq!(feats.len(), 128);
        assert_eq!(frames, 100);
        assert!(feats.iter().all(|r| r.iter().all(|v| v.is_finite())));
    }
}
