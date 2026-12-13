//! DotScope simulation — faithful port of opencode-android's dictation
//! oscilloscope (`DotScopeSimulation.kt`, 240 Hz): two braided traces
//! (agent = user × 0.85), level smoothing, reservoir/energy, carrier phase,
//! envelope following. Rendered (desktop) as LED dot paths: dot radius
//! encodes brightness per the AGSL shader (`r = (.25+.17·P^.6)·pitch`),
//! unlit grid dots at 6–7.5% alpha. Android draws the same sim with
//! per-dot colour (pearl palette) in Compose Canvas.
//! Parameters: grid pitch 3.5dp, τ up/down .035/.095, reservoir τ1.8 k1.75,
//! energy 1−e^(−1.45·r), carrier .14+.22·energy, wave velocity 430dp/s,
//! spatial freqs [3.3,5.7,9.1,13.7], phase-group speeds [.8,1.25,1.85,2.6],
//! base amps [.55,.42,.3,.2], quiet ≤0.02 for 1.5s → half-rate.

use crate::bloub::TAU;

#[derive(Debug, Clone)]
pub struct DotScope {
    pub level: f32,
    pub reservoir: f32,
    pub energy: f32,
    pub carrier_phase: f64,
    env: f32,
    t: f64,
    quiet_s: f64,
}

impl Default for DotScope {
    fn default() -> Self { Self::new() }
}

impl DotScope {
    pub fn new() -> Self {
        Self { level: 0.0, reservoir: 0.0, energy: 0.0, carrier_phase: 0.0, env: 0.0, t: 0.0, quiet_s: 0.0 }
    }

    /// Advance one frame. `raw_level` 0..1 (RMS→dB mapped by caller, Android:
    /// clamp((20·log10(rms)+48)/36)). Returns true if a frame should be drawn
    /// this tick (quiet-skip honoured).
    pub fn step(&mut self, raw_level: f32, dt: f32) -> bool {
        let h = dt.clamp(0.0, 0.1);
        self.t += h as f64;
        let tau = if raw_level > self.level { 0.035 } else { 0.095 };
        self.level += (raw_level - self.level) * (1.0 - (-h / tau).exp());
        self.reservoir += (1.75 * self.level * self.level - self.reservoir / 1.8) * h;
        self.energy = 1.0 - (-1.45 * self.reservoir).exp();
        self.carrier_phase += h as f64 * (self.energy as f64) * (0.14 + 0.22 * self.energy as f64) * TAU * 0.25;
        let etau = if self.level > self.env { 0.022 } else { 0.15 };
        self.env += (self.level - self.env) * (1.0 - (-h / etau).exp());
        if self.level <= 0.02 { self.quiet_s += h as f64; } else { self.quiet_s = 0.0; }
        if self.quiet_s > 1.5 {
            // every-other-frame at quiet
            return ((self.t * 60.0) as u64) % 2 == 0;
        }
        true
    }

    pub fn envelope(&self) -> f32 { self.env }
    pub fn energy_level(&self) -> f32 { self.energy }

    /// Trace Y (unit: half-height) at normalized x∈[0,1] for trace `which`
    /// (0=user, 1=agent×0.85). Braided helix from carrier + 4 phase groups.
    fn trace_y(&self, x: f64, which: f64) -> f64 {
        let t = self.t;
        let amp = self.env as f64 * if which > 0.5 { 0.85 } else { 1.0 };
        // travelling delay: wave velocity 430dp/s over ~300dp width ≈ 0.7s span
        let delay = x * 0.7;
        let tt = t - delay;
        let freqs = [3.3f64, 5.7, 9.1, 13.7];
        let speeds = [0.8f64, 1.25, 1.85, 2.6];
        let amps = [0.55f64, 0.42, 0.3, 0.2];
        let mut y = 0.0;
        for g in 0..4 {
            let ph = tt * speeds[g] * TAU * 0.25 + self.carrier_phase + (g as f64) * 1.7 + which * std::f64::consts::PI;
            y += amps[g] * (x * freqs[g] * TAU * 0.16 + ph).sin();
        }
        y *= amp as f64;
        // idle helix at rest: slow braid from carrier even at zero level
        let rest = (x * 2.2 * TAU + self.carrier_phase + which * std::f64::consts::PI).sin() * 0.08;
        y + rest * (1.0 - amp as f64)
    }

    /// Column brightness 0..1 at x for a trace (radius encoding for desktop).
    fn brightness(&self, x: f64, which: f64) -> f64 {
        let y = self.trace_y(x, which).abs();
        (self.env as f64 * (1.0 - y.min(1.0)) * 0.7 + self.energy as f64 * 0.45).clamp(0.04, 1.0)
    }

    /// Render one trace as an SVG path of LED dots (8-gons) in a
    /// `width`×`height` box, pitch≈`pitch` px. Dot radius ∝ brightness.
    pub fn trace_path(&self, width: f64, height: f64, pitch: f64, which: f64) -> String {
        let mut d = String::new();
        let cols = ((width / pitch).floor() as i64).max(8);
        let cx0 = width / 2.0; let cy = height / 2.0;
        let rows_total = ((height / pitch).floor() as i64).max(5);
        let _ = rows_total;
        for i in 0..=cols {
            let x = i as f64 / cols as f64;
            let px = x * width;
            let py = cy + self.trace_y(x, which) * (height * 0.36);
            // dots along the column near trace y (3 subsamples vertically)
            for off in [-0.5, 0.0, 0.5] {
                let dy = off * pitch;
                let bright = self.brightness(x, which) * (1.0 - dy.abs() / (pitch * 1.2)).max(0.0);
                if bright < 0.06 { continue; }
                let r = (0.25 + 0.17 * bright.powf(0.6)) * pitch * (0.7 + bright * 0.6);
                push_dot(&mut d, px, py + dy, r.max(0.6));
            }
            let _ = cx0;
        }
        d
    }

    /// Unlit LED grid (odd rows ≥5), faint base dots.
    pub fn grid_path(width: f64, height: f64, pitch: f64) -> String {
        let mut d = String::new();
        let cols = ((width / pitch).floor() as i64).max(2);
        let mut rows = ((height / pitch).floor() as i64).max(5);
        if rows % 2 == 0 { rows += 1; }
        let r = pitch * 0.22;
        for c in 0..=cols {
            for rw in 0..rows {
                let x = (c as f64 + 0.5) * pitch - pitch / 2.0;
                let y = rw as f64 / (rows - 1).max(1) as f64 * height;
                push_dot(&mut d, x.min(width), y, r);
            }
        }
        d
    }
}

fn push_dot(d: &mut String, cx: f64, cy: f64, r: f64) {
    // 6-gon LED
    let mut cmd = String::new();
    for i in 0..6 {
        let a = i as f64 / 6.0 * TAU;
        let (x, y) = (cx + a.cos() * r, cy + a.sin() * r);
        if i == 0 { cmd.push_str(&format!("M{x:.1} {y:.1} ")); } else { cmd.push_str(&format!("L{x:.1} {y:.1} ")); }
    }
    cmd.push_str("Z ");
    d.push_str(&cmd);
}

/// Pearl palettes (DotScopePalette, linear≈sRGB hex from research).
pub const PEARL_DARK_YOU: &str = "#DBD4C4";
pub const PEARL_DARK_CORE: &str = "#FAF5EB";
pub const PEARL_LIGHT_YOU: &str = "#9E8766";
pub const PEARL_LIGHT_CORE: &str = "#786142";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quiet_and_loud_paths_differ() {
        let mut s1 = DotScope::new();
        for _ in 0..30 { s1.step(0.0, 1.0 / 60.0); }
        let mut s2 = DotScope::new();
        for _ in 0..30 { s2.step(0.8, 1.0 / 60.0); }
        let p1 = s1.trace_path(300.0, 36.0, 6.0, 0.0);
        let p2 = s2.trace_path(300.0, 36.0, 6.0, 0.0);
        assert!(p2.len() > p1.len());
        assert!(s2.energy_level() > s1.energy_level());
    }
}
