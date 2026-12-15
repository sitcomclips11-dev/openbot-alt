//! Bloub bot rendering for LVGL canvas — direct port of the old Slint
//! `BotState::render` math (ob-core bloub poses/liveliness unchanged):
//! same smoothing, halo/shade/highlight layers, felt fibers, eyes, dots.
//! Output is polygon point layers in 120-unit space, scanline-filled into
//! `DrawCommand::Rect` runs on an LVGL canvas (plus Line fibers).

use crate::state::GuiAction;
use crate::theme::{hex_color, hex_rgb, luminance, mix};
use ob_core::bloub::*;
use ob_core::dotscope::DotScope;
use rs_lvgl_ui::{canvas, Canvas as LvCanvas, Color, DrawCommand, View};
use std::time::Instant;

pub const CS: f64 = 40.0;
pub const CX: f64 = 60.0;
pub const CY: f64 = 60.0;

fn stadium_points(w: f64, h: f64, tilt_deg: f64) -> Vec<(f64, f64)> {
    let hw = (w / 2.0).max(0.005);
    let hh = (h / 2.0).max(0.005);
    let r = hw.min(hh);
    let tilt = tilt_deg.to_radians();
    let (ct, st) = (tilt.cos(), tilt.sin());
    let mut pts = Vec::new();
    let arc = |pts: &mut Vec<(f64, f64)>, cx: f64, cy: f64, a0: f64, a1: f64, n: usize| {
        for i in 0..n {
            let a = a0 + (a1 - a0) * i as f64 / n as f64;
            let (x, y) = (cx + a.cos() * r, cy + a.sin() * r);
            pts.push((x * ct - y * st, x * st + y * ct));
        }
    };
    arc(&mut pts, 0.0, -hh + r, std::f64::consts::PI, 2.0 * std::f64::consts::PI, 7);
    arc(&mut pts, 0.0, hh - r, 0.0, std::f64::consts::PI, 7);
    pts
}

fn eye_points_scaled(pose: &Pose, idx: usize, gaze: Gaze, live: &Liveliness, scale_mul: f64) -> Vec<(f64, f64)> {
    let eyes = eye_poses(gaze, pose.split);
    let ep = eyes[idx];
    let cfg = pose.eyes[idx];
    let local = stadium_points(cfg.w * 1.35 * scale_mul, cfg.h * 1.35 * scale_mul, cfg.tilt);
    let lid = blink_scale(live.lid) * lerp(0.25, 1.0, cfg.open);
    local
        .iter()
        .map(|&(x, y)| {
            let tx = ep.a * x + ep.c * y;
            let mut ty = ep.b * x + ep.d * y;
            ty *= lid;
            let anchor_x = if idx == 0 { -0.288 } else { 0.288 };
            let anchor_y = -0.038;
            let ex = ep.x + (anchor_x - ep.x) * 0.7;
            let ey = ep.y + (anchor_y - ep.y) * 0.7;
            let sx = CX + (ex + tx + pose.off_x + live.drift_x) * CS;
            let sy = CY + (ey + ty + pose.off_y + live.drift_y) * CS * live.breath;
            (sx, sy)
        })
        .collect()
}

fn circle_points(cx: f64, cy: f64, r: f64) -> Vec<(f64, f64)> {
    (0..16).map(|i| {
        let a = i as f64 / 16.0 * TAU;
        (cx + a.cos() * r, cy + a.sin() * r)
    }).collect()
}

#[derive(Clone, Default)]
pub struct BotColors {
    pub body: Color,
    pub light: Color,
    pub dark: Color,
    pub eye: Color,
    pub halo_alpha: u8,
    pub fibers_alpha: u8,
}

#[derive(Clone, Default)]
pub struct BotLayers {
    pub body: Vec<(f64, f64)>,
    pub halo: Vec<Vec<(f64, f64)>>,
    pub shade: Vec<(f64, f64)>,
    pub hi: Vec<(f64, f64)>,
    pub spec: Vec<(f64, f64)>,
    pub fibers_light: Vec<((f64, f64), (f64, f64))>,
    pub fibers_dark: Vec<((f64, f64), (f64, f64))>,
    pub eye_halo: Vec<Vec<(f64, f64)>>,
    pub eye1: Vec<(f64, f64)>,
    pub eye2: Vec<(f64, f64)>,
    pub dots: Vec<((f64, f64), f64)>,
    pub notif: Option<((f64, f64), f64)>,
    pub rings: bool,
    pub eye_alpha: u8,
    pub colors: BotColors,
}

fn eff_colors(color_hex: &str, style: &str) -> BotColors {
    let felt = style == "felt";
    let eff: String = if felt {
        let (r, g, b) = hex_rgb(color_hex);
        let m = |v: u8| (v as f64 + (255.0 - v as f64) * 0.15).round() as u8;
        format!("#{:02x}{:02x}{:02x}", m(r), m(g), m(b))
    } else {
        color_hex.to_string()
    };
    let eye = if felt || luminance(&eff) <= 0.55 {
        Color::rgb(0xf1, 0xef, 0xe9)
    } else {
        Color::rgb(0x10, 0x10, 0x14)
    };
    BotColors {
        body: hex_color(&eff),
        light: mix(&eff, (255, 255, 255), 0.45),
        dark: mix(&eff, (0, 0, 0), 0.55),
        eye,
        halo_alpha: if felt { 77 } else { 41 },
        fibers_alpha: if felt { 56 } else { 26 },
    }
}

pub struct BotAnim {
    pub shape: String,
    pub expr_id: String,
    pub color: String,
    pub mood: Mood,
    pub style: String,
    hover_idx: usize,
    hover_until: f64,
    started: Instant,
    cur_sil: Option<Silhouette>,
    cur_gaze: Gaze,
    cur_split: f64,
    cur_eyes: [EyeCfg; 2],
    cur_eye_alpha: f64,
}

fn pair0() -> [EyeCfg; 2] { [EyeCfg::new(EYE_W, EYE_H), EyeCfg::new(EYE_W, EYE_H)] }

impl BotAnim {
    pub fn new() -> Self {
        Self {
            shape: "cercle".into(), expr_id: "neutre".into(), color: "#3b93f0".into(),
            mood: Mood::Idle, style: "classic".into(), hover_idx: 0, hover_until: 0.0,
            started: Instant::now(), cur_sil: None, cur_gaze: REST_GAZE,
            cur_split: EYE_SPLIT, cur_eyes: pair0(), cur_eye_alpha: 1.0,
        }
    }
    pub fn t(&self) -> f64 { self.started.elapsed().as_secs_f64() }
    pub fn poke(&mut self) {
        self.hover_idx += 1;
        self.hover_until = self.t() + 1.2;
    }

    pub fn layers(&mut self, t: f64) -> BotLayers {
        let (_state0, _expr_override, rings0, breathe) = self.mood.presentation();
        let (state, expr_id): (&str, String) = if t < self.hover_until {
            let faces = ["wink", "surpris", "excite", "attentif", "curieux"];
            let f = faces[self.hover_idx % faces.len()];
            if f == "wink" { ("wink", self.expr_id.clone()) } else { ("idle", f.to_string()) }
        } else {
            match self.mood {
                Mood::Working | Mood::Connecting => ("thinking", "attentif".into()),
                Mood::Waiting => ("notify", "curieux".into()),
                Mood::Failed => ("idle", "triste".into()),
                Mood::Responded => ("idle", "heureux".into()),
                Mood::Asleep => ("idle", "somnolent".into()),
                Mood::Listening => ("listening", "attentif".into()),
                Mood::Idle => ("idle", self.expr_id.clone()),
            }
        };
        let expr = expression(&expr_id);
        let target = state_pose(state, t, &self.shape, &expr);
        let live = liveliness(t, 1.0, true, true);
        let gaze_t = Gaze { yaw: target.gaze.yaw + live.d_yaw, pitch: target.gaze.pitch + live.d_pitch, roll: target.gaze.roll + live.d_roll };
        let k = 1.0 - (-0.016 * 7.0f64).exp();
        match &self.cur_sil {
            None => {
                self.cur_sil = Some(target.sil.clone());
                self.cur_gaze = gaze_t;
                self.cur_split = target.split;
                self.cur_eyes = target.eyes;
                self.cur_eye_alpha = target.eye_alpha;
            }
            Some(cur) => {
                self.cur_sil = Some(blend_sil(cur, &target.sil, k));
                self.cur_gaze = Gaze {
                    yaw: lerp(self.cur_gaze.yaw, gaze_t.yaw, k),
                    pitch: lerp(self.cur_gaze.pitch, gaze_t.pitch, k),
                    roll: lerp(self.cur_gaze.roll, gaze_t.roll, k),
                };
                self.cur_split = lerp(self.cur_split, target.split, k);
                for i in 0..2 {
                    self.cur_eyes[i].w = lerp(self.cur_eyes[i].w, target.eyes[i].w, k);
                    self.cur_eyes[i].h = lerp(self.cur_eyes[i].h, target.eyes[i].h, k);
                    self.cur_eyes[i].tilt = lerp(self.cur_eyes[i].tilt, target.eyes[i].tilt, k);
                    self.cur_eyes[i].open = lerp(self.cur_eyes[i].open, target.eyes[i].open, k);
                }
                self.cur_eye_alpha = lerp(self.cur_eye_alpha, target.eye_alpha, k * 1.6);
            }
        }
        let sil = self.cur_sil.clone().unwrap();
        let breathing = 1.0 + breathe * (t * TAU / 3.2).sin() * 0.5;
        let mut scaled = sil.clone();
        scaled.sx *= breathing;
        scaled.sy *= breathing * (0.995 + 0.005 * (t / 3.4 * TAU).sin());
        let off = |pts: Vec<(f64, f64)>, dx: f64, dy: f64| pts.into_iter().map(|(x, y)| (x + dx, y + dy)).collect::<Vec<_>>();
        let body = off(to_points(&scaled, CS), CX, CY);
        let halo_scales: [f64; 2] = if self.style == "felt" { [1.05, 1.10] } else { [1.03, 1.07] };
        let halo: Vec<Vec<(f64, f64)>> = halo_scales
            .iter()
            .map(|&s| off(to_points(&scaled, CS * s), CX, CY))
            .collect();
        let mut shade_s = sil.clone();
        shade_s.sx *= 0.9; shade_s.sy *= 0.9; shade_s.cx += 0.08; shade_s.cy += 0.12;
        let shade = off(to_points(&shade_s, CS), CX, CY);
        let mut hi_s = sil.clone();
        hi_s.sx *= 0.9; hi_s.sy *= 0.9; hi_s.cx -= 0.08; hi_s.cy -= 0.10;
        let hi = off(to_points(&hi_s, CS), CX, CY);
        let spec = circle_points(CX - 0.42 * CS, CY - 0.52 * CS, 0.18 * CS)
            .into_iter()
            .map(|(x, y)| (x + (x - (CX - 0.42 * CS)) * 0.1, y + (y - (CY - 0.52 * CS)) * -0.35))
            .collect::<Vec<_>>();
        // felt fibers (deterministic per shape+color, as before)
        let felt = self.style == "felt";
        let (mut fl, mut fd) = (Vec::new(), Vec::new());
        {
            let mut seed: u32 = 0x5eed;
            for b in self.shape.bytes().chain(self.color.bytes()) {
                seed = seed.wrapping_mul(31).wrapping_add(b as u32);
            }
            let mut rng = Rng(seed);
            let fiber_n = if felt { 420 } else { 240 };
            for _ in 0..fiber_n {
                let ai = (rng.next() * 64.0) as usize % 64;
                let ang = ai as f64 / 64.0 * TAU;
                let rr = sil.radii[ai] * (rng.next().sqrt() * 0.88);
                let (px, py) = (CX + ang.cos() * rr * CS, CY + ang.sin() * rr * CS);
                let dir = rng.next() * TAU;
                let len = (0.04 + rng.next() * 0.06) * CS;
                let seg = ((px, py), (px + dir.cos() * len, py + dir.sin() * len));
                if rng.next() < 0.5 { fl.push(seg); } else { fd.push(seg); }
            }
        }
        let mut pose_now = target.clone();
        pose_now.split = self.cur_split;
        pose_now.eyes = self.cur_eyes;
        let eye_mul = if felt { 1.15 } else { 1.0 };
        let eye1 = eye_points_scaled(&pose_now, 0, self.cur_gaze, &live, eye_mul);
        let eye2 = eye_points_scaled(&pose_now, 1, self.cur_gaze, &live, eye_mul);
        let hm = if felt { 1.30 } else { 1.18 };
        let eye_halo = vec![
            eye_points_scaled(&pose_now, 0, self.cur_gaze, &live, hm),
            eye_points_scaled(&pose_now, 1, self.cur_gaze, &live, hm),
        ];
        let dots: Vec<((f64, f64), f64)> = target.dots.iter().map(|&(x, y, r, _o)| ((CX + x * CS, CY + y * CS), r * CS)).collect();
        let notif = target.notif.map(|(x, y, r, _)| ((CX + x * CS, CY + y * CS), r * CS));
        BotLayers {
            body, halo, shade, hi, spec,
            fibers_light: fl, fibers_dark: fd,
            eye_halo, eye1, eye2, dots, notif,
            rings: rings0,
            eye_alpha: (self.cur_eye_alpha.clamp(0.0, 1.0) * 255.0) as u8,
            colors: eff_colors(&self.color, &self.style),
        }
    }
}

/// Stateless seat bot (dock/sidebar mini avatars), same pose mapping as before.
pub fn seat_layers(shape: &str, expr_id: &str, color_hex: &str, mood: Mood, t: f64, style: &str) -> BotLayers {
    let (state, expr_forced): (&str, String) = match mood {
        Mood::Working | Mood::Connecting => ("thinking", "attentif".into()),
        Mood::Waiting => ("notify", "curieux".into()),
        Mood::Failed => ("idle", "triste".into()),
        Mood::Responded => ("idle", "heureux".into()),
        Mood::Asleep => ("idle", "somnolent".into()),
        Mood::Listening => ("listening", "attentif".into()),
        Mood::Idle => ("idle", expr_id.to_string()),
    };
    let expr = expression(&expr_forced);
    let pose = state_pose(state, t, shape, &expr);
    let live = liveliness(t, 1.0, true, true);
    let gaze = Gaze { yaw: pose.gaze.yaw + live.d_yaw, pitch: pose.gaze.pitch + live.d_pitch, roll: pose.gaze.roll + live.d_roll };
    let body = to_points(&pose.sil, CS).into_iter().map(|(x, y)| (x + CX, y + CY)).collect::<Vec<_>>();
    let felt = style == "felt";
    let eye_mul = if felt { 1.15 } else { 1.0 };
    let eye1 = eye_points_scaled(&pose, 0, gaze, &live, eye_mul);
    let eye2 = eye_points_scaled(&pose, 1, gaze, &live, eye_mul);
    let dots: Vec<((f64, f64), f64)> = pose.dots.iter().map(|&(x, y, r, _o)| ((CX + x * CS, CY + y * CS), r * CS)).collect();
    let notif = pose.notif.map(|(x, y, r, _)| ((CX + x * CS, CY + y * CS), r * CS));
    BotLayers {
        body,
        eye1, eye2, dots, notif,
        eye_alpha: (pose.eye_alpha.clamp(0.0, 1.0) * 255.0) as u8,
        colors: eff_colors(color_hex, style),
        ..Default::default()
    }
}

// ---------- canvas painting ----------

fn point_in_poly(x: f64, y: f64, pts: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let n = pts.len();
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = pts[i];
        let (xj, yj) = pts[j];
        if (yi > y) != (yj > y) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Anti-aliased polygon fill: scanline spans for interiors (run-length
/// Rects) plus 2x2-subsampled coverage Pixels on span edges.
fn fill_poly(cmds: &mut Vec<DrawCommand>, pts: &[(f64, f64)], color: Color, opacity: u8, scale: f64) {
    if pts.len() < 3 || opacity == 0 { return; }
    let ymin = pts.iter().map(|p| p.1).fold(f64::MAX, f64::min) * scale;
    let ymax = pts.iter().map(|p| p.1).fold(f64::MIN, f64::max) * scale;
    let n = pts.len();
    let mut y = ymin.ceil() as i32;
    let y_end = ymax.floor() as i32;
    while y <= y_end {
        let yf = (y as f64 + 0.5) / scale;
        let mut xs: Vec<f64> = Vec::with_capacity(8);
        for i in 0..n {
            let (x1, y1) = pts[i];
            let (x2, y2) = pts[(i + 1) % n];
            if (y1 <= yf && y2 > yf) || (y2 <= yf && y1 > yf) {
                xs.push(x1 + (yf - y1) * (x2 - x1) / (y2 - y1));
            }
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        for pair in xs.chunks(2) {
            if pair.len() != 2 { continue; }
            let x0 = pair[0] * scale;
            let x1 = pair[1] * scale;
            let p_start = x0.floor() as i32;
            let p_end = x1.floor() as i32;
            let mut run: Option<i32> = None;
            let mut flush = |cmds: &mut Vec<DrawCommand>, run: &mut Option<i32>, upto: i32| {
                if let Some(r0) = run.take() {
                    if upto > r0 {
                        cmds.push(DrawCommand::Rect {
                            x: r0 as i16, y: y as i16,
                            width: (upto - r0) as u16, height: 1, radius: 0,
                            color, opacity,
                        });
                    }
                }
            };
            for px in p_start..=p_end {
                // fully inside this span at all sub-rows? (interior fast path)
                let full = (px as f64) >= x0 && (px as f64 + 1.0) <= x1;
                if full {
                    if run.is_none() { run = Some(px); }
                    continue;
                }
                flush(cmds, &mut run, px);
                // 2x2 subsample coverage for edge pixels
                let mut cov = 0u32;
                for sy in [0.25f64, 0.75] {
                    for sx in [0.25f64, 0.75] {
                        let gx = (px as f64 + sx) / scale;
                        let gy = (y as f64 + sy) / scale;
                        if point_in_poly(gx, gy, pts) { cov += 1; }
                    }
                }
                if cov > 0 {
                    cmds.push(DrawCommand::Pixel {
                        x: px.max(0) as u16, y: y.max(0) as u16,
                        color,
                        opacity: ((opacity as u32 * cov + 2) / 4) as u8,
                    });
                }
            }
            flush(cmds, &mut run, p_end + 1);
        }
        y += 1;
    }
}

fn line(cmds: &mut Vec<DrawCommand>, a: (f64, f64), b: (f64, f64), width: u16, color: Color, opacity: u8, scale: f64) {
    cmds.push(DrawCommand::Line {
        from: ((a.0 * scale).round() as i16, (a.1 * scale).round() as i16),
        to: ((b.0 * scale).round() as i16, (b.1 * scale).round() as i16),
        width,
        color,
        opacity,
    });
}

/// Build the LVGL canvas frame for a bot at `size` px (square).
pub fn bot_frame(l: &BotLayers, size: u16) -> LvCanvas {
    let scale = size as f64 / 120.0;
    let c = &l.colors;
    let mut cmds: Vec<DrawCommand> = Vec::with_capacity(1024);
    if l.rings {
        let rr = 52.0;
        let nseg = 40;
        let lw = if size >= 80 { 2 } else { 1 };
        for i in 0..nseg {
            let a0 = i as f64 / nseg as f64 * TAU;
            let a1 = (i + 1) as f64 / nseg as f64 * TAU;
            line(&mut cmds, (CX + a0.cos() * rr, CY + a0.sin() * rr), (CX + a1.cos() * rr, CY + a1.sin() * rr), lw, c.light, 115, scale);
        }
    }
    // rim shadow (body dark .35 offset +2,+5 in 120-space)
    let shadow: Vec<(f64, f64)> = l.body.iter().map(|&(x, y)| (x + 2.0, y + 5.0)).collect();
    fill_poly(&mut cmds, &shadow, c.dark, 89, scale);
    for h in &l.halo {
        fill_poly(&mut cmds, h, c.light, c.halo_alpha, scale);
    }
    fill_poly(&mut cmds, &l.body, c.body, 255, scale);
    fill_poly(&mut cmds, &l.shade, c.dark, 71, scale);
    fill_poly(&mut cmds, &l.hi, c.light, 46, scale);
    if size >= 88 {
        let fa = c.fibers_alpha;
        for &(a, b) in &l.fibers_dark {
            line(&mut cmds, a, b, 1, Color::rgb(0, 0, 0), (fa as u16 * 7 / 10) as u8, scale);
        }
        for &(a, b) in &l.fibers_light {
            line(&mut cmds, a, b, 1, Color::rgb(255, 255, 255), fa, scale);
        }
    }
    fill_poly(&mut cmds, &l.spec, Color::rgb(255, 255, 255), 56, scale);
    for h in &l.eye_halo {
        fill_poly(&mut cmds, h, c.eye, (l.eye_alpha as u16 * 35 / 100) as u8, scale);
    }
    fill_poly(&mut cmds, &l.eye1, c.eye, l.eye_alpha, scale);
    fill_poly(&mut cmds, &l.eye2, c.eye, l.eye_alpha, scale);
    for &(ctr, r) in &l.dots {
        fill_poly(&mut cmds, &circle_points(ctr.0, ctr.1, r), c.eye, 255, scale);
    }
    if let Some((ctr, r)) = l.notif {
        fill_poly(&mut cmds, &circle_points(ctr.0, ctr.1, r), Color::rgb(0x24, 0x96, 0xe8), 255, scale);
    }
    let mut frame = LvCanvas::new(size, size);
    for d in cmds {
        frame = frame.draw(d);
    }
    frame
}

pub fn bot_canvas(l: &BotLayers, size: u16) -> View<GuiAction> {
    canvas(bot_frame(l, size)).width(rs_lvgl_ui::px(size as i16)).height(rs_lvgl_ui::px(size as i16))
}

/// Static mini bot canvas (rail logo, seat discs at rest pose).
pub fn mini_bot(shape: &str, expr: &str, color: &str, size: u16, style: &str) -> View<GuiAction> {
    let l = seat_layers(shape, expr, color, Mood::Idle, 2.0, style);
    bot_canvas(&l, size)
}

// ---------- DotScope dictation traces (canvas lines) ----------

fn scope_trace_y(t: f64, carrier: f64, env: f32, x: f64, which: f64) -> f64 {
    let amp = env as f64 * if which > 0.5 { 0.85 } else { 1.0 };
    let delay = x * 0.7;
    let tt = t - delay;
    let freqs = [3.3f64, 5.7, 9.1, 13.7];
    let speeds = [0.8f64, 1.25, 1.85, 2.6];
    let amps = [0.55f64, 0.42, 0.3, 0.2];
    let mut y = 0.0;
    for g in 0..4 {
        let ph = tt * speeds[g] * TAU * 0.25 + carrier + (g as f64) * 1.7 + which * std::f64::consts::PI;
        y += amps[g] * (x * freqs[g] * TAU * 0.16 + ph).sin();
    }
    y *= amp as f64;
    let rest = (x * 2.2 * TAU + carrier + which * std::f64::consts::PI).sin() * 0.08;
    y + rest * (1.0 - amp as f64)
}

pub fn scope_frame(scope: &DotScope, t: f64, width: u16, height: u16) -> LvCanvas {
    let mut cmds: Vec<DrawCommand> = Vec::new();
    let (w, h) = (width as f64, height as f64);
    // unlit LED grid (faint)
    let pitch = 6.0f64;
    let cols = (w / pitch).floor() as i32;
    let rows = (h / pitch).floor().max(5.0) as i32;
    for c in 0..cols {
        for r in 0..rows {
            if (r % 2 == 0) != (c % 2 == 0) {
                cmds.push(DrawCommand::Rect {
                    x: (c as f64 * pitch) as i16,
                    y: (r as f64 * pitch) as i16,
                    width: 2,
                    height: 2,
                    radius: 1,
                    color: Color::rgb(255, 255, 255),
                    opacity: 18,
                });
            }
        }
    }
    let env = scope.envelope();
    let carrier = scope.carrier_phase;
    for (which, color, opa) in [(0.0f64, Color::rgb(0xfa, 0xf5, 0xeb), 255u8), (1.0f64, Color::rgb(0xdb, 0xd4, 0xc4), 190u8)] {
        let steps = 90;
        for i in 0..steps {
            let x0 = i as f64 / steps as f64 * w;
            let x1 = (i + 1) as f64 / steps as f64 * w;
            let y0 = h / 2.0 + scope_trace_y(t, carrier, env, x0 / w, which) * (h * 0.36);
            let y1 = h / 2.0 + scope_trace_y(t, carrier, env, x1 / w, which) * (h * 0.36);
            cmds.push(DrawCommand::Line {
                from: (x0.round() as i16, y0.round() as i16),
                to: (x1.round() as i16, y1.round() as i16),
                width: 2,
                color,
                opacity: opa,
            });
        }
    }
    let mut frame = LvCanvas::new(width, height);
    for d in cmds {
        frame = frame.draw(d);
    }
    frame
}

// ---------- icons: LVGL symbol glyphs + hand-drawn canvas glyphs ----------

/// Render an icon by name at `size` px in `color`. Glyph icons use the
/// built-in LVGL FontAwesome symbol set embedded in Montserrat; the rest
/// are tiny canvas drawings (24-unit box). Names mirror the old Slint
/// Material icon names so views stay readable.

// ---------- Material Symbols native rendering (supersampled) ----------

/// Parse an absolute SVG path (960 grid) into flattened contours.
fn parse_path(d: &str) -> Vec<Vec<(f32, f32)>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Cmd { M, L, H, V, C, S, Q, T, A, Z }
    let mut contours: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut cur: Vec<(f32, f32)> = Vec::new();
    let bytes = d.as_bytes();
    let mut i = 0usize;
    let mut cmd = Cmd::M;
    let mut rel = false;
    let mut pos = (0f32, 0f32);
    let mut start = (0f32, 0f32);
    let mut prev_c2: Option<(f32, f32)> = None;
    let mut prev_q: Option<(f32, f32)> = None;
    let read_num = |bytes: &[u8], i: &mut usize| -> Option<f32> {
        while *i < bytes.len() && (bytes[*i] == b' ' || bytes[*i] == b',') { *i += 1; }
        if *i >= bytes.len() { return None; }
        let s0 = *i;
        if bytes[*i] == b'-' || bytes[*i] == b'+' { *i += 1; }
        while *i < bytes.len() && (bytes[*i].is_ascii_digit() || bytes[*i] == b'.' || bytes[*i] == b'e' || bytes[*i] == b'E' || bytes[*i] == b'-' || bytes[*i] == b'+') { *i += 1; }
        std::str::from_utf8(&bytes[s0..*i]).ok()?.parse().ok()
    };
    let pt = |rel: bool, base: (f32, f32), x: f32, y: f32| if rel { (base.0 + x, base.1 + y) } else { (x, y) };
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_ascii_alphabetic() {
            rel = c.is_lowercase();
            cmd = match c.to_ascii_uppercase() {
                'M' => Cmd::M, 'L' => Cmd::L, 'H' => Cmd::H, 'V' => Cmd::V,
                'C' => Cmd::C, 'S' => Cmd::S, 'Q' => Cmd::Q, 'T' => Cmd::T,
                'A' => Cmd::A, 'Z' => Cmd::Z,
                _ => Cmd::L,
            };
            i += 1;
            if cmd == Cmd::Z {
                if !cur.is_empty() { cur.push(start); }
                pos = start;
                prev_c2 = None; prev_q = None;
                continue;
            }
            if cmd == Cmd::M {
                if !cur.is_empty() { contours.push(std::mem::take(&mut cur)); }
            }
        }
        match cmd {
            Cmd::M => {
                let (Some(x), Some(y)) = (read_num(bytes, &mut i), read_num(bytes, &mut i)) else { break };
                pos = pt(rel, pos, x, y);
                start = pos;
                cur.push(pos);
                cmd = Cmd::L; // subsequent pairs are implicit lineto
                prev_c2 = None; prev_q = None;
            }
            Cmd::L => {
                let (Some(x), Some(y)) = (read_num(bytes, &mut i), read_num(bytes, &mut i)) else { break };
                pos = pt(rel, pos, x, y);
                cur.push(pos);
                prev_c2 = None; prev_q = None;
            }
            Cmd::H => {
                let Some(x) = read_num(bytes, &mut i) else { break };
                pos = pt(rel, pos, x, pos.1);
                cur.push(pos);
                prev_c2 = None; prev_q = None;
            }
            Cmd::V => {
                let Some(y) = read_num(bytes, &mut i) else { break };
                pos = pt(rel, pos, pos.0, y);
                cur.push(pos);
                prev_c2 = None; prev_q = None;
            }
            Cmd::C => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x3), Some(y3)) = (
                    read_num(bytes, &mut i), read_num(bytes, &mut i),
                    read_num(bytes, &mut i), read_num(bytes, &mut i),
                    read_num(bytes, &mut i), read_num(bytes, &mut i)) else { break };
                let c1 = pt(rel, pos, x1, y1);
                let c2 = pt(rel, pos, x2, y2);
                let end = pt(rel, pos, x3, y3);
                cubic(&mut cur, pos, c1, c2, end);
                prev_c2 = Some(c2); prev_q = None;
                pos = end;
            }
            Cmd::S => {
                let (Some(x2), Some(y2), Some(x3), Some(y3)) = (
                    read_num(bytes, &mut i), read_num(bytes, &mut i),
                    read_num(bytes, &mut i), read_num(bytes, &mut i)) else { break };
                let c1 = match prev_c2 { Some(p) => (2.0 * pos.0 - p.0, 2.0 * pos.1 - p.1), None => pos };
                let c2 = pt(rel, pos, x2, y2);
                let end = pt(rel, pos, x3, y3);
                cubic(&mut cur, pos, c1, c2, end);
                prev_c2 = Some(c2); prev_q = None;
                pos = end;
            }
            Cmd::Q => {
                let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
                    read_num(bytes, &mut i), read_num(bytes, &mut i),
                    read_num(bytes, &mut i), read_num(bytes, &mut i)) else { break };
                let c = pt(rel, pos, x1, y1);
                let end = pt(rel, pos, x2, y2);
                quad(&mut cur, pos, c, end);
                prev_q = Some(c); prev_c2 = None;
                pos = end;
            }
            Cmd::T => {
                let (Some(x2), Some(y2)) = (read_num(bytes, &mut i), read_num(bytes, &mut i)) else { break };
                let c = match prev_q { Some(p) => (2.0 * pos.0 - p.0, 2.0 * pos.1 - p.1), None => pos };
                let end = pt(rel, pos, x2, y2);
                quad(&mut cur, pos, c, end);
                prev_q = Some(c); prev_c2 = None;
                pos = end;
            }
            Cmd::A => {
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(x), Some(y)) = (
                    read_num(bytes, &mut i), read_num(bytes, &mut i), read_num(bytes, &mut i),
                    read_num(bytes, &mut i), read_num(bytes, &mut i),
                    read_num(bytes, &mut i), read_num(bytes, &mut i)) else { break };
                let end = pt(rel, pos, x, y);
                arc(&mut cur, pos, rx.abs().max(0.01), ry.abs().max(0.01), rot, large != 0.0, sweep != 0.0, end);
                prev_c2 = None; prev_q = None;
                pos = end;
            }
            Cmd::Z => {}
        }
    }
    if !cur.is_empty() { contours.push(cur); }
    contours
}

fn cubic(out: &mut Vec<(f32, f32)>, p0: (f32, f32), c1: (f32, f32), c2: (f32, f32), p1: (f32, f32)) {
    let steps = 12;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let x = u*u*u*p0.0 + 3.0*u*u*t*c1.0 + 3.0*u*t*t*c2.0 + t*t*t*p1.0;
        let y = u*u*u*p0.1 + 3.0*u*u*t*c1.1 + 3.0*u*t*t*c2.1 + t*t*t*p1.1;
        out.push((x, y));
    }
}
fn quad(out: &mut Vec<(f32, f32)>, p0: (f32, f32), c: (f32, f32), p1: (f32, f32)) {
    let steps = 10;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        out.push((u*u*p0.0 + 2.0*u*t*c.0 + t*t*p1.0, u*u*p0.1 + 2.0*u*t*c.1 + t*t*p1.1));
    }
}
fn arc(out: &mut Vec<(f32, f32)>, from: (f32, f32), mut rx: f32, mut ry: f32, rot_deg: f32, large: bool, sweep: bool, to: (f32, f32)) {
    let phi = rot_deg.to_radians();
    let (sinp, cosp) = (phi.sin(), phi.cos());
    let dx = (from.0 - to.0) / 2.0;
    let dy = (from.1 - to.1) / 2.0;
    let x1 = cosp * dx + sinp * dy;
    let y1 = -sinp * dx + cosp * dy;
    let lam = (x1*x1)/(rx*rx) + (y1*y1)/(ry*ry);
    if lam > 1.0 { let s = lam.sqrt(); rx *= s; ry *= s; }
    let num = (rx*rx*ry*ry - rx*rx*y1*y1 - ry*ry*x1*x1).max(0.0).sqrt();
    let den = rx*y1*y1/ (ry) + ry*x1*x1/(rx);
    let mut co = if den == 0.0 { 0.0 } else { num / den };
    if large == sweep { co = -co; }
    let cx1 = co * rx * y1 / ry;
    let cy1 = -co * ry * x1 / rx;
    let cx = cosp * cx1 - sinp * cy1 + (from.0 + to.0) / 2.0;
    let cy = sinp * cx1 + cosp * cy1 + (from.1 + to.1) / 2.0;
    let ang = |ux: f32, uy: f32, vx: f32, vy: f32| {
        let d = ((ux*vx + uy*vy) / ((ux*ux+uy*uy).sqrt() * (vx*vx+vy*vy).sqrt())).clamp(-1.0, 1.0);
        let a = d.acos();
        if ux*vy - uy*vx < 0.0 { -a } else { a }
    };
    let theta1 = ang(1.0, 0.0, (x1 - cx1)/rx, (y1 - cy1)/ry);
    let mut dtheta = ang((x1-cx1)/rx, (y1-cy1)/ry, (-x1-cx1)/rx, (-y1-cy1)/ry);
    if !sweep && dtheta > 0.0 { dtheta -= std::f32::consts::TAU; }
    if sweep && dtheta < 0.0 { dtheta += std::f32::consts::TAU; }
    let steps = ((dtheta.abs() / (std::f32::consts::PI / 6.0)).ceil() as usize).clamp(2, 24);
    for i in 1..=steps {
        let t = theta1 + dtheta * i as f32 / steps as f32;
        let (ct, st) = (t.cos(), t.sin());
        out.push((cx + rx*ct*cosp - ry*st*sinp, cy + rx*ct*sinp + ry*st*cosp));
    }
}

fn render_material(_key: &str, path: &str, size: u16, color: Color) -> LvCanvas {
    let contours = parse_path(path);
    let ss: i32 = 3;
    let w = size as i32 * ss;
    let scale = w as f32 / 960.0;
    let mut grid = vec![0u8; (w * w).max(0) as usize];
    // flatten segments
    let mut segs: Vec<((f32, f32), (f32, f32))> = Vec::new();
    for c in &contours {
        if c.len() < 2 { continue; }
        for i in 0..c.len() {
            let a = c[i];
            let b = c[(i + 1) % c.len()];
            segs.push((a, b));
        }
    }
    for y in 0..w {
        let yf = (y as f32 + 0.5) / scale;
        let mut xs: Vec<f32> = Vec::new();
        for &((x1, y1), (x2, y2)) in &segs {
            if (y1 <= yf && y2 > yf) || (y2 <= yf && y1 > yf) {
                xs.push((x1 + (yf - y1) * (x2 - x1) / (y2 - y1)) * scale);
            }
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        for pair in xs.chunks(2) {
            if pair.len() == 2 {
                let x0 = (pair[0].ceil() as i32).clamp(0, w);
                let x1 = (pair[1].floor() as i32).clamp(0, w);
                for x in x0..x1 {
                    grid[(y * w + x) as usize] = 255;
                }
            }
        }
    }
    let mut cmds: Vec<DrawCommand> = Vec::new();
    let sz = size as i32;
    for y in 0..sz {
        let mut run_start: Option<i32> = None;
        for x in 0..=sz {
            let alpha = if x < sz {
                let mut sum = 0u32;
                for sy in 0..ss {
                    for sx in 0..ss {
                        sum += grid[(((y*ss+sy)*w) + (x*ss+sx)) as usize] as u32;
                    }
                }
                (sum / 9) as u8
            } else { 0 };
            if alpha == 255 {
                if run_start.is_none() { run_start = Some(x); }
            } else {
                if let Some(r0) = run_start.take() {
                    cmds.push(DrawCommand::Rect { x: r0 as i16, y: y as i16, width: (x - r0) as u16, height: 1, radius: 0, color, opacity: 255 });
                }
                if alpha > 0 && x < sz {
                    cmds.push(DrawCommand::Pixel { x: x as u16, y: y as u16, color, opacity: alpha });
                }
            }
        }
    }
    let mut frame = LvCanvas::new(size, size);
    for d in cmds { frame = frame.draw(d); }
    frame
}

fn material_icon(name: &str, size: u16, color: Color) -> Option<View<GuiAction>> {
    let key: &str = match name {
        "chat" => "forum",
        "chevron_down" => "keyboard_arrow_down",
        "volume_up" => "volume_up",
        other => other,
    };
    let path = crate::icons_data::ICON_PATHS.iter().find(|(n, _)| *n == key).map(|(_, p)| *p)?;
    let frame = {
        use std::cell::RefCell;
        use std::collections::HashMap;
        thread_local! {
            static ICON_CACHE: RefCell<HashMap<String, LvCanvas>> = RefCell::new(HashMap::new());
        }
        let ck = format!("{key}|{size}|{}|{}|{}", color.r, color.g, color.b);
        ICON_CACHE.with(|c| {
            let mut guard = c.borrow_mut();
            guard.entry(ck).or_insert_with(|| render_material(key, path, size, color)).clone()
        })
    };
    Some(
        canvas(frame)
            .width(rs_lvgl_ui::px(size as i16))
            .height(rs_lvgl_ui::px(size as i16))
            .scrollable(false)
            .clickable(false),
    )
}

pub fn icon(name: &str, size: u16, color: Color) -> View<GuiAction> {
    if let Some(v) = material_icon(name, size, color) {
        return v;
    }
    use rs_lvgl_ui::{label, Font};
    let glyph: Option<&str> = match name {
        "check" | "check_circle" => Some(rs_lvgl_ui::symbol::OK),
        "close" => Some(rs_lvgl_ui::symbol::CLOSE),
        "add" | "plus" => Some(rs_lvgl_ui::symbol::PLUS),
        "play_arrow" => Some(rs_lvgl_ui::symbol::PLAY),
        "delete" => Some(rs_lvgl_ui::symbol::TRASH),
        "content_copy" => Some(rs_lvgl_ui::symbol::COPY),
        "refresh" | "sync" => Some(rs_lvgl_ui::symbol::REFRESH),
        "download" => Some(rs_lvgl_ui::symbol::DOWNLOAD),
        "settings" => Some(rs_lvgl_ui::symbol::SETTINGS),
        "list" => Some(rs_lvgl_ui::symbol::LIST),
        "folder" => Some(rs_lvgl_ui::symbol::DIRECTORY),
        "description" => Some(rs_lvgl_ui::symbol::FILE),
        "notifications" => Some(rs_lvgl_ui::symbol::BELL),
        "error" => Some(rs_lvgl_ui::symbol::WARNING),
        "volume_up" | "graphic_eq" => Some(rs_lvgl_ui::symbol::VOLUME_MAX),
        "arrow_upward" | "send" => Some(rs_lvgl_ui::symbol::UP),
        "arrow_back" => Some(rs_lvgl_ui::symbol::LEFT),
        "chevron_right" => Some(rs_lvgl_ui::symbol::RIGHT),
        "chevron_down" | "keyboard_arrow_down" => Some(rs_lvgl_ui::symbol::DOWN),
        "power" => Some(rs_lvgl_ui::symbol::POWER),
        "bolt" => Some(rs_lvgl_ui::symbol::CHARGE),
        "edit" => Some(rs_lvgl_ui::symbol::EDIT),
        "image" => Some(rs_lvgl_ui::symbol::IMAGE),
        "wifi" | "lan" => Some(rs_lvgl_ui::symbol::WIFI),
        "keyboard" | "terminal" => Some(rs_lvgl_ui::symbol::KEYBOARD),
        "save" => Some(rs_lvgl_ui::symbol::SAVE),
        "upload" => Some(rs_lvgl_ui::symbol::UPLOAD),
        "eye" => Some(rs_lvgl_ui::symbol::EYE_OPEN),
        "person" => None, // canvas below
        _ => None,
    };
    if let Some(g) = glyph {
        let font = if size <= 14 { Font::montserrat_12() } else if size <= 20 { Font::montserrat_16() } else { Font::montserrat_20() };
        return label(g.to_string())
            .font(font)
            .text_color(color)
            .width(rs_lvgl_ui::px(size as i16))
            .height(rs_lvgl_ui::px(size as i16))
            .text_align(rs_lvgl_ui::TextAlign::Center)
            .scrollable(false)
            .clickable(false);
    }
    canvas_icon(name, size, color)
}

fn canvas_icon(name: &str, size: u16, color: Color) -> View<GuiAction> {
    let s = size as f64 / 24.0;
    let mut cmds: Vec<DrawCommand> = Vec::new();
    let ln = |cmds: &mut Vec<DrawCommand>, a: (f64, f64), b: (f64, f64), w: f64| {
        line(cmds, a, b, (w * s).round().max(1.0) as u16, color, 255, s);
    };
    let rect = |cmds: &mut Vec<DrawCommand>, x: f64, y: f64, w: f64, h: f64, filled: bool| {
        if filled {
            cmds.push(DrawCommand::Rect {
                x: (x * s) as i16, y: (y * s) as i16,
                width: (w * s).round().max(1.0) as u16, height: (h * s).round().max(1.0) as u16,
                radius: 0, color, opacity: 255,
            });
        } else {
            ln(cmds, (x, y), (x + w, y), 1.6);
            ln(cmds, (x + w, y), (x + w, y + h), 1.6);
            ln(cmds, (x + w, y + h), (x, y + h), 1.6);
            ln(cmds, (x, y + h), (x, y), 1.6);
        }
    };
    let disc = |cmds: &mut Vec<DrawCommand>, cx: f64, cy: f64, r: f64| {
        fill_poly(cmds, &circle_points(cx, cy, r), color, 255, s);
    };
    match name {
        "smart_toy" => {
            // handled by mini_bot at call sites; fallback: two eyes in a disc
            disc(&mut cmds, 12.0, 12.0, 9.0);
        }
        "hub" => {
            disc(&mut cmds, 12.0, 5.0, 2.2);
            disc(&mut cmds, 5.0, 18.0, 2.2);
            disc(&mut cmds, 19.0, 18.0, 2.2);
            ln(&mut cmds, (12.0, 7.0), (12.0, 12.0), 1.6);
            ln(&mut cmds, (12.0, 12.0), (5.5, 16.0), 1.6);
            ln(&mut cmds, (12.0, 12.0), (18.5, 16.0), 1.6);
        }
        "chat" | "forum" => {
            rect(&mut cmds, 3.0, 5.0, 18.0, 12.0, false);
            ln(&mut cmds, (8.0, 17.0), (8.0, 21.0), 1.6);
            ln(&mut cmds, (8.0, 21.0), (13.0, 17.0), 1.6);
        }
        "monitoring" | "bar_chart" => {
            rect(&mut cmds, 4.0, 12.0, 3.4, 8.0, true);
            rect(&mut cmds, 10.3, 7.0, 3.4, 13.0, true);
            rect(&mut cmds, 16.6, 3.0, 3.4, 17.0, true);
        }
        "more_horiz" => {
            disc(&mut cmds, 5.0, 12.0, 1.8);
            disc(&mut cmds, 12.0, 12.0, 1.8);
            disc(&mut cmds, 19.0, 12.0, 1.8);
        }
        "help" => {
            // "?" drawn from segments
            ln(&mut cmds, (8.0, 7.0), (9.0, 4.5), 1.8);
            ln(&mut cmds, (9.0, 4.5), (15.0, 4.5), 1.8);
            ln(&mut cmds, (15.0, 4.5), (16.0, 7.0), 1.8);
            ln(&mut cmds, (16.0, 7.0), (12.0, 11.0), 1.8);
            ln(&mut cmds, (12.0, 11.0), (12.0, 14.0), 1.8);
            disc(&mut cmds, 12.0, 18.5, 1.4);
        }
        "storefront" => {
            ln(&mut cmds, (4.0, 9.0), (5.5, 4.0), 1.6);
            ln(&mut cmds, (5.5, 4.0), (18.5, 4.0), 1.6);
            ln(&mut cmds, (18.5, 4.0), (20.0, 9.0), 1.6);
            ln(&mut cmds, (5.0, 9.0), (19.0, 9.0), 1.6);
            ln(&mut cmds, (6.0, 9.0), (6.0, 20.0), 1.6);
            ln(&mut cmds, (18.0, 9.0), (18.0, 20.0), 1.6);
            ln(&mut cmds, (6.0, 20.0), (18.0, 20.0), 1.6);
            ln(&mut cmds, (10.0, 20.0), (10.0, 14.0), 1.6);
            ln(&mut cmds, (14.0, 20.0), (14.0, 14.0), 1.6);
            ln(&mut cmds, (10.0, 14.0), (14.0, 14.0), 1.6);
        }
        "flare" => {
            for i in 0..8 {
                let a = i as f64 / 8.0 * TAU;
                ln(&mut cmds, (12.0 + a.cos() * 3.0, 12.0 + a.sin() * 3.0), (12.0 + a.cos() * 9.5, 12.0 + a.sin() * 9.5), 1.8);
            }
            disc(&mut cmds, 12.0, 12.0, 2.0);
        }
        "computer" => {
            rect(&mut cmds, 4.0, 4.0, 16.0, 12.0, false);
            ln(&mut cmds, (2.0, 20.0), (22.0, 20.0), 1.6);
            ln(&mut cmds, (9.0, 16.0), (9.0, 20.0), 1.6);
            ln(&mut cmds, (15.0, 16.0), (15.0, 20.0), 1.6);
        }
        "mic" => {
            rect(&mut cmds, 9.0, 3.0, 6.0, 10.0, true);
            // U arc + stem
            for i in 0..10 {
                let a0 = (i as f64 / 10.0) * std::f64::consts::PI;
                let a1 = ((i + 1) as f64 / 10.0) * std::f64::consts::PI;
                ln(&mut cmds, (12.0 + a0.cos() * 6.0, 12.0 + a0.sin() * 6.0), (12.0 + a1.cos() * 6.0, 12.0 + a1.sin() * 6.0), 1.8);
            }
            ln(&mut cmds, (12.0, 18.0), (12.0, 21.0), 1.8);
            ln(&mut cmds, (8.0, 21.0), (16.0, 21.0), 1.8);
        }
        "search" => {
            let c: Vec<(f64, f64)> = (0..16).map(|i| {
                let a = i as f64 / 16.0 * TAU;
                (9.5 + a.cos() * 5.5, 9.5 + a.sin() * 5.5)
            }).collect();
            for i in 0..16 {
                ln(&mut cmds, c[i], c[(i + 1) % 16], 1.8);
            }
            ln(&mut cmds, (13.5, 13.5), (20.0, 20.0), 2.0);
        }
        "tune" | "filter_list" | "adjust" => {
            ln(&mut cmds, (4.0, 7.0), (20.0, 7.0), 1.6);
            ln(&mut cmds, (4.0, 12.0), (20.0, 12.0), 1.6);
            ln(&mut cmds, (4.0, 17.0), (20.0, 17.0), 1.6);
            disc(&mut cmds, 15.0, 7.0, 1.9);
            disc(&mut cmds, 9.0, 12.0, 1.9);
            disc(&mut cmds, 17.0, 17.0, 1.9);
        }
        "keep" | "pin" => {
            ln(&mut cmds, (9.0, 3.0), (9.0, 14.0), 1.8);
            let p = [(9.0, 3.0), (17.0, 3.0), (14.0, 9.0), (14.0, 14.0), (9.0, 14.0)];
            for i in 0..p.len() {
                let a = p[i];
                let b = p[(i + 1) % p.len()];
                ln(&mut cmds, a, b, 1.6);
            }
            ln(&mut cmds, (12.0, 14.0), (12.0, 21.0), 1.8);
        }
        "dock_to_right" | "view_sidebar" => {
            rect(&mut cmds, 3.0, 5.0, 18.0, 14.0, false);
            ln(&mut cmds, (15.0, 5.0), (15.0, 19.0), 1.6);
            disc(&mut cmds, 18.0, 12.0, 1.2);
        }
        "cloud_done" | "cloud" | "cloud_off" => {
            disc(&mut cmds, 8.0, 14.0, 4.0);
            disc(&mut cmds, 13.0, 10.0, 5.0);
            disc(&mut cmds, 17.5, 14.0, 3.4);
            rect(&mut cmds, 4.0, 13.0, 17.0, 4.0, true);
        }
        "qr_code_scanner" => {
            rect(&mut cmds, 3.0, 6.0, 6.0, 6.0, false);
            rect(&mut cmds, 15.0, 6.0, 6.0, 6.0, false);
            rect(&mut cmds, 3.0, 15.0, 6.0, 6.0, false);
            rect(&mut cmds, 15.0, 15.0, 6.0, 6.0, true);
            ln(&mut cmds, (3.0, 3.0), (9.0, 3.0), 1.8);
            ln(&mut cmds, (15.0, 3.0), (21.0, 3.0), 1.8);
            ln(&mut cmds, (3.0, 21.0), (9.0, 21.0), 1.8);
            ln(&mut cmds, (15.0, 21.0), (21.0, 21.0), 1.8);
        }
        "shield" => {
            let p = [(12.0, 3.0), (19.0, 5.0), (19.0, 12.0), (12.0, 21.0), (5.0, 12.0), (5.0, 5.0)];
            for i in 0..p.len() {
                ln(&mut cmds, p[i], p[(i + 1) % p.len()], 1.6);
            }
        }
        "palette" => {
            disc(&mut cmds, 12.0, 12.0, 8.5);
            // thumb hole punched visually with bg-colored dots skipped: add 3 dots lighter via radius rects is overkill; skip
        }
        "person" => {
            disc(&mut cmds, 12.0, 8.0, 3.6);
            for i in 0..12 {
                let a0 = i as f64 / 12.0 * TAU;
                let a1 = (i + 1) as f64 / 12.0 * TAU;
                ln(&mut cmds, (12.0 + a0.cos() * 7.5, 16.5 + a0.sin() * 4.5), (12.0 + a1.cos() * 7.5, 16.5 + a1.sin() * 4.5), 1.8);
            }
        }
        "info" => {
            let c: Vec<(f64, f64)> = (0..16).map(|i| {
                let a = i as f64 / 16.0 * TAU;
                (12.0 + a.cos() * 8.0, 12.0 + a.sin() * 8.0)
            }).collect();
            for i in 0..16 {
                ln(&mut cmds, c[i], c[(i + 1) % 16], 1.6);
            }
            disc(&mut cmds, 12.0, 8.0, 1.4);
            ln(&mut cmds, (12.0, 11.0), (12.0, 17.0), 1.8);
        }
        "psychology" => {
            disc(&mut cmds, 12.0, 11.0, 7.0);
            ln(&mut cmds, (8.0, 10.0), (10.0, 10.0), 1.6);
            ln(&mut cmds, (14.0, 10.0), (16.0, 10.0), 1.6);
            ln(&mut cmds, (9.0, 15.0), (15.0, 13.5), 1.6);
        }
        "dns" => {
            rect(&mut cmds, 4.0, 4.0, 16.0, 6.5, false);
            rect(&mut cmds, 4.0, 13.5, 16.0, 6.5, false);
            disc(&mut cmds, 7.0, 7.2, 1.2);
            disc(&mut cmds, 7.0, 16.7, 1.2);
        }
        "schedule" | "history" => {
            let c: Vec<(f64, f64)> = (0..16).map(|i| {
                let a = i as f64 / 16.0 * TAU;
                (12.0 + a.cos() * 8.5, 12.0 + a.sin() * 8.5)
            }).collect();
            for i in 0..16 {
                ln(&mut cmds, c[i], c[(i + 1) % 16], 1.4);
            }
            ln(&mut cmds, (12.0, 12.0), (12.0, 7.5), 1.8);
            ln(&mut cmds, (12.0, 12.0), (15.5, 13.5), 1.8);
        }
        "attach_file" => {
            ln(&mut cmds, (15.0, 4.0), (9.0, 13.0), 1.8);
            ln(&mut cmds, (12.0, 13.0), (17.0, 8.0), 1.8);
            ln(&mut cmds, (9.0, 13.0), (7.5, 15.5), 1.8);
            ln(&mut cmds, (7.5, 15.5), (10.5, 18.5), 1.8);
            ln(&mut cmds, (10.5, 18.5), (13.5, 18.5), 1.8);
            ln(&mut cmds, (13.5, 18.5), (17.0, 14.0), 1.8);
        }
        "update" => {
            for i in 0..12 {
                let a0 = i as f64 / 12.0 * TAU + 0.6;
                let a1 = (i + 1) as f64 / 12.0 * TAU + 0.6;
                ln(&mut cmds, (12.0 + a0.cos() * 8.0, 12.0 + a0.sin() * 8.0), (12.0 + a1.cos() * 8.0, 12.0 + a1.sin() * 8.0), 1.8);
            }
            ln(&mut cmds, (19.0, 6.0), (20.5, 11.0), 1.8);
            ln(&mut cmds, (20.5, 11.0), (15.5, 10.0), 1.8);
        }
        "dark_mode" => {
            disc(&mut cmds, 12.0, 12.0, 7.0);
        }
        "light_mode" => {
            disc(&mut cmds, 12.0, 12.0, 4.0);
            for i in 0..8 {
                let a = i as f64 / 8.0 * TAU;
                ln(&mut cmds, (12.0 + a.cos() * 6.0, 12.0 + a.sin() * 6.0), (12.0 + a.cos() * 9.5, 12.0 + a.sin() * 9.5), 1.8);
            }
        }
        "menu" => {
            ln(&mut cmds, (4.0, 6.0), (20.0, 6.0), 1.8);
            ln(&mut cmds, (4.0, 12.0), (20.0, 12.0), 1.8);
            ln(&mut cmds, (4.0, 18.0), (20.0, 18.0), 1.8);
        }
        "open_in_new" => {
            rect(&mut cmds, 5.0, 9.0, 11.0, 11.0, false);
            ln(&mut cmds, (11.0, 4.0), (20.0, 4.0), 1.8);
            ln(&mut cmds, (20.0, 4.0), (20.0, 13.0), 1.8);
            ln(&mut cmds, (20.0, 4.0), (11.0, 13.0), 1.8);
        }
        "stop" => {
            rect(&mut cmds, 6.0, 6.0, 12.0, 12.0, true);
        }
        _ => {
            disc(&mut cmds, 12.0, 12.0, 4.0);
        }
    }
    let mut frame = LvCanvas::new(size, size);
    for d in cmds {
        frame = frame.draw(d);
    }
    canvas(frame)
        .width(rs_lvgl_ui::px(size as i16))
        .height(rs_lvgl_ui::px(size as i16))
        .scrollable(false)
        .clickable(false)
}
