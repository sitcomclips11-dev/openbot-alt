//! OpenBot Alt desktop GUI — native Slint frontend.
//! Starts (or attaches to) the `openbotd` daemon, renders the Bloub bot at
//! 80 fps (30 fps visual-parity notes in docs), polls daemon state each
//! second, drives the dynamic-island notch window and the DotScope
//! dictation animation. Closing the GUI leaves the daemon running in the
//! background (openbot parity: keepRunningInBackground + tray).

slint::include_modules!();

use ob_core::bloub::*;
use ob_core::dotscope::DotScope;
use ob_core::protocol::*;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Instant;

const CS: f64 = 40.0; // bot radius px in 120px box (body ≈67% like bloub viewBox)
const CX: f64 = 60.0;
const CY: f64 = 60.0;

fn hex_rgb(hex: &str) -> (u8, u8, u8) {
    let h = hex.trim_start_matches('#');
    let v = u64::from_str_radix(if h.len() >= 6 { &h[..6] } else { "0a0a0c" }, 16).unwrap_or(0x0a0a0c);
    (((v >> 16) & 255) as u8, ((v >> 8) & 255) as u8, (v & 255) as u8)
}
fn mix(hex: &str, other: (u8, u8, u8), t: f64) -> slint::Color {
    let (r, g, b) = hex_rgb(hex);
    let m = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * t).round() as u8;
    slint::Color::from_rgb_u8(m(r, other.0), m(g, other.1), m(b, other.2))
}
fn luminance(hex: &str) -> f64 {
    let (r, g, b) = hex_rgb(hex);
    (0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64) / 255.0
}

fn stadium_points(w: f64, h: f64, tilt_deg: f64) -> Vec<(f64, f64)> {
    // vertical capsule outline, unit space, 24 samples
    let hw = (w / 2.0).max(0.005); let hh = (h / 2.0).max(0.005);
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
    arc(&mut pts, 0.0, -hh + r, std::f64::consts::PI, 2.0 * std::f64::consts::PI, 7); // top semicircle (y-down, bulges up)
    arc(&mut pts, 0.0, hh - r, 0.0, std::f64::consts::PI, 7);
    let _ = hw;
    // add side midpoints for smoother Catmull-Rom
    pts
}

fn eye_path(pose: &Pose, idx: usize, gaze: Gaze, live: &Liveliness, wander_t: f64) -> String { eye_path_scaled(pose, idx, gaze, live, wander_t, 1.0) }
fn eye_path_scaled(pose: &Pose, idx: usize, gaze: Gaze, live: &Liveliness, wander_t: f64, scale_mul: f64) -> String {
    let eyes = eye_poses(gaze, pose.split);
    let ep = eyes[idx];
    let cfg = pose.eyes[idx];
    // PlushBot felt eyes are larger/rounder than the SVG capsules (orig. screenshot): scale up.
    let local = stadium_points(cfg.w * 1.35 * scale_mul, cfg.h * 1.35 * scale_mul, cfg.tilt);
    let lid = blink_scale(live.lid) * lerp(0.25, 1.0, cfg.open);
    let pts: Vec<(f64, f64)> = local.iter().map(|&(x, y)| {
        // tangent frame projection
        let tx = ep.a * x + ep.c * y;
        let mut ty = ep.b * x + ep.d * y;
        ty *= lid; // vertical crush in screen space (blink/open)
        // PlushBot felt anchors eyes at 35.6%/64.4% x, 48.1% y of the body:
        // blend spherical-gaze position toward the felt anchor (keeps wander life).
        let anchor_x = if idx == 0 { -0.288 } else { 0.288 };
        let anchor_y = -0.038;
        let ex = ep.x + (anchor_x - ep.x) * 0.7;
        let ey = ep.y + (anchor_y - ep.y) * 0.7;
        let sx = CX + (ex + tx + pose.off_x + live.drift_x) * CS;
        let sy = CY + (ey + ty + pose.off_y + live.drift_y) * CS * live.breath;
        (sx, sy)
    }).collect();
    let _ = wander_t;
    closed_path(&pts)
}

fn circle_path(cx: f64, cy: f64, r: f64) -> String {
    let pts: Vec<(f64, f64)> = (0..12).map(|i| {
        let a = i as f64 / 12.0 * TAU;
        (cx + a.cos() * r, cy + a.sin() * r)
    }).collect();
    closed_path(&pts)
}

struct BotState {
    shape: String,
    expr_id: String,
    color: String,
    mood: Mood,
    hover_idx: usize,
    hover_until: f64,
    started: Instant,
    // smooth pose interpolation
    cur_sil: Option<Silhouette>,
    cur_gaze: Gaze,
    cur_split: f64,
    cur_eyes: [EyeCfg; 2],
    cur_eye_alpha: f64,
    dots: Vec<(f64, f64, f64, f64)>,
    notif: Option<(f64, f64, f64, f64)>,
    rings_extra: bool,
    style: String, // "classic" | "felt" (exact OpenBot plush approximation)
}

impl BotState {
    fn new() -> Self {
        Self { shape: "cercle".into(), expr_id: "neutre".into(), color: "#3b93f0".into(), mood: Mood::Idle,
            hover_idx: 0, hover_until: 0.0, started: Instant::now(), cur_sil: None, cur_gaze: REST_GAZE,
            cur_split: EYE_SPLIT, cur_eyes: pair0(), cur_eye_alpha: 1.0, dots: vec![], notif: None, rings_extra: false, style: "classic".into() }
    }
    fn t(&self) -> f64 { self.started.elapsed().as_secs_f64() }

    fn render(&mut self, ui: &MainWindow) {
        let t = self.t();
        let hover_faces = ["贈", "surpris", "excite", "attentif", "curieux"];
        let _ = hover_faces;
        let (state, expr_override, rings, breathe) = self.mood.presentation();
        // plush mapping (AgentAvatar PLUSH_MOODS): working/connecting -> thinking dots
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

        // ease current -> target (morph smoothing, ~bloub morph durations)
        let k = 1.0 - (-0.016 * 7.0f64).exp();
        match &self.cur_sil {
            None => { self.cur_sil = Some(target.sil.clone()); self.cur_gaze = gaze_t; self.cur_split = target.split; self.cur_eyes = target.eyes; self.cur_eye_alpha = target.eye_alpha; }
            Some(cur) => {
                self.cur_sil = Some(blend_sil(cur, &target.sil, k));
                self.cur_gaze = Gaze { yaw: lerp(self.cur_gaze.yaw, gaze_t.yaw, k), pitch: lerp(self.cur_gaze.pitch, gaze_t.pitch, k), roll: lerp(self.cur_gaze.roll, gaze_t.roll, k) };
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
        self.dots = target.dots.clone();
        self.notif = target.notif;
        self.rings_extra = rings;

        let sil = self.cur_sil.clone().unwrap();
        let breathing = 1.0 + breathe * (t * TAU / 3.2).sin() * 0.5;
        let mut scaled = sil.clone();
        scaled.sx *= breathing; scaled.sy *= breathing * (0.995 + 0.005 * (t / 3.4 * TAU).sin());
        let body_pts = to_points(&scaled, CS).iter().map(|&(x, y)| (x + CX, y + CY)).collect::<Vec<_>>();
        ui.set_bot_body_path(closed_path(&body_pts).into());
        // fuzzy halo: two slightly larger copies (felt rim) as one subpath pair
        {
            let mut halo = String::new();
            let halo_scales: [f64; 2] = if self.style == "felt" { [1.05, 1.10] } else { [1.03, 1.07] };
            for s in halo_scales {
                let pts = to_points(&scaled, CS * s).iter().map(|&(x, y)| (x + CX, y + CY)).collect::<Vec<_>>();
                halo.push_str(&closed_path(&pts)); halo.push(' ');
            }
            ui.set_bot_halo_path(halo.into());
        }
        // bottom shade: smaller copy toward down-right (soft depth, no hard crescent)
        let mut shade = sil.clone(); shade.sx *= 0.9; shade.sy *= 0.9; shade.cx += 0.08; shade.cy += 0.12;
        let shade_pts = to_points(&shade, CS).iter().map(|&(x, y)| (x + CX, y + CY)).collect::<Vec<_>>();
        ui.set_bot_shade_path(closed_path(&shade_pts).into());
        // felt fibers: short strokes inside the silhouette (deterministic per shape+color)
        {
            let mut seed: u32 = 0x5eed;
            for b in self.shape.bytes().chain(self.color.bytes()) { seed = seed.wrapping_mul(31).wrapping_add(b as u32); }
            let mut rng = Rng(seed);
            let (mut fl, mut fd) = (String::new(), String::new());
            let fiber_n = if self.style == "felt" { 420 } else { 240 };
            for _ in 0..fiber_n {
                let ai = (rng.next() * 64.0) as usize % 64;
                let ang = ai as f64 / 64.0 * TAU;
                let rr = sil.radii[ai] * (rng.next().sqrt() * 0.88);
                let (px, py) = (CX + ang.cos() * rr * CS, CY + ang.sin() * rr * CS);
                let dir = rng.next() * TAU;
                let len = (0.04 + rng.next() * 0.06) * CS;
                let seg = format!("M{:.1} {:.1}L{:.1} {:.1} ", px, py, px + dir.cos() * len, py + dir.sin() * len);
                if rng.next() < 0.5 { fl.push_str(&seg); } else { fd.push_str(&seg); }
            }
            ui.set_bot_fibers_light_path(fl.into());
            ui.set_bot_fibers_dark_path(fd.into());
        }
        // light layer: same silhouette scaled .9 toward light (-x,-y), soft alpha in .slint
        let mut hi = sil.clone(); hi.sx *= 0.9; hi.sy *= 0.9; hi.cx -= 0.08; hi.cy -= 0.10;
        let hi_pts = to_points(&hi, CS).iter().map(|&(x, y)| (x + CX, y + CY)).collect::<Vec<_>>();
        ui.set_bot_hi_path(closed_path(&hi_pts).into());
        // specular ellipse up-left
        let spec_pts: Vec<(f64, f64)> = (0..16).map(|i| {
            let a = i as f64 / 16.0 * TAU - 0.5;
            (CX - 0.42 * CS + a.cos() * 0.20 * CS, CY - 0.52 * CS + a.sin() * 0.11 * CS)
        }).collect();
        ui.set_bot_spec_path(closed_path(&spec_pts).into());
        // eyes from smoothed pose
        let mut pose_now = target.clone();
        pose_now.split = self.cur_split; pose_now.eyes = self.cur_eyes;
        let eye_mul = if self.style == "felt" { 1.15 } else { 1.0 };
        ui.set_bot_eye1_path(eye_path_scaled(&pose_now, 0, self.cur_gaze, &live, t, eye_mul).into());
        ui.set_bot_eye2_path(eye_path_scaled(&pose_now, 1, self.cur_gaze, &live, t, eye_mul).into());
        {
            let h1 = eye_path_scaled(&pose_now, 0, self.cur_gaze, &live, t, if self.style == "felt" { 1.30 } else { 1.18 });
            let h2 = eye_path_scaled(&pose_now, 1, self.cur_gaze, &live, t, if self.style == "felt" { 1.30 } else { 1.18 });
            ui.set_bot_eye_halo_path(format!("{h1} {h2}").into());
        }
        if std::env::var("BOT_DEBUG").is_ok() && (t * 60.0) as u64 % 60 == 0 {
            eprintln!("BOTDBG body={:.80} eye1={:.80} eye2={:.80} color={} expr={} mood={:?}", ui.get_bot_body_path(), ui.get_bot_eye1_path(), ui.get_bot_eye2_path(), ui.get_bot_color(), self.expr_id, self.mood);
        }
        ui.set_bot_eye_alpha(self.cur_eye_alpha as f32);
        // dots (thinking/sleep)
        let mut dot_path = String::new();
        for &(x, y, r, _o) in &self.dots {
            dot_path.push_str(&circle_path(CX + x * CS, CY + y * CS, r * CS));
            dot_path.push(' ');
        }
        ui.set_bot_dot_path(dot_path.into());
        // notif badge
        let notif_path = match self.notif {
            Some((x, y, r, _)) => circle_path(CX + x * CS, CY + y * CS, r * CS),
            None => String::new(),
        };
        ui.set_bot_notif_path(notif_path.into());
        ui.set_bot_rings(rings || self.rings_extra);
        // colours (felt style: pastel-shifted like the plush tint ramp)
        let felt = self.style == "felt";
        let eff_color: String = if felt {
            let (r, g, b) = hex_rgb(&self.color);
            let m = |v: u8| (v as f64 + (255.0 - v as f64) * 0.15).round() as u8;
            format!("#{:02x}{:02x}{:02x}", m(r), m(g), m(b))
        } else { self.color.clone() };
        ui.set_bot_color(slint::Color::from_rgb_u8(hex_rgb(&eff_color).0, hex_rgb(&eff_color).1, hex_rgb(&eff_color).2));
        ui.set_bot_light(mix(&eff_color, (255, 255, 255), 0.45));
        ui.set_bot_dark(mix(&eff_color, (0, 0, 0), 0.55));
        ui.set_bot_halo_alpha(if felt { 0.30 } else { 0.16 });
        ui.set_bot_fibers_alpha(if felt { 0.22 } else { 0.10 });
        // Felt (exact-OpenBot plush): cream eye inserts on any body colour,
        // matching the original felt bot. Classic Bloub: contrast by luminance.
        let eye_col = if felt || luminance(&eff_color) <= 0.55 { slint::Color::from_rgb_u8(0xf1, 0xef, 0xe9) } else { slint::Color::from_rgb_u8(0x10, 0x10, 0x14) };
        ui.set_bot_eye_color(eye_col);
    }
}

/// Shared always-on mic state (feature `stt-live`): poll loop reads level/partial.
#[derive(Default)]
pub struct MicState {
    pub listening: bool,
    pub level: f32,
    pub partial: String,
    pub thread_started: bool,
}
pub type SharedMic = Arc<std::sync::Mutex<MicState>>;

#[cfg(feature = "stt-live")]
fn spawn_mic_thread(mic: SharedMic) {
    use ob_stt::Transcriber;
    let (tx, rx) = std::sync::mpsc::channel::<Vec<f32>>();
    if ob_stt::download::mic::spawn_mic(tx, Default::default()).is_err() {
        return;
    }
    std::thread::spawn(move || {
        let mut seg = ob_stt::SpeechSegmenter::new(Default::default());
        let mut engine = ob_stt::CohereEngine::new(ob_stt::download::model_dir());
        let mut acc = String::new();
        while let Ok(chunk) = rx.recv() {
            let listening = mic.lock().map(|m| m.listening).unwrap_or(false);
            if !listening { continue; }
            for ev in seg.push(&chunk) {
                match ev {
                    ob_stt::VadEvent::Level(lv, _) => {
                        if let Ok(mut m) = mic.lock() { m.level = lv; }
                    }
                    ob_stt::VadEvent::Segment(samples) => {
                        if let Ok(tr) = engine.transcribe_pcm16_16k(&samples) {
                            if !tr.text.is_empty() {
                                if !acc.is_empty() { acc.push(' '); }
                                acc.push_str(&tr.text);
                                if let Ok(mut m) = mic.lock() { m.partial = acc.clone(); }
                            }
                        }
                    }
                    ob_stt::VadEvent::Started => {}
                }
            }
        }
    });
}


/// Notch / dynamic-island state machine (replicates upstream behaviour
/// observed live on OpenBot 0.88.0 + research-animations §A.5):
/// idle compact 268x32 with greeting emoji; hover +32/+8; badge modes expand
/// after 300ms hover (or click) to 420px; springs open k224/close k195 ζ1.
pub struct NotchState {
    pub mode: String,
    pub title: String,
    pub subtitle: String,
    pub w: f64, pub h: f64,
    pub vw: f64, pub vh: f64,
    pub hovered: bool,
    pub hover_since: Option<Instant>,
    pub leave_since: Option<Instant>,
    pub click_expanded: bool,
    pub center_x: i32,
    pub top_y: i32,
    pub positioned: bool,
    pub started: Instant,
    pub last_step: Instant,
}
impl Default for NotchState {
    fn default() -> Self {
        let now = Instant::now();
        Self { mode: "idle".into(), title: "OpenBot Alt".into(), subtitle: String::new(),
            w: 268.0, h: 32.0, vw: 0.0, vh: 0.0, hovered: false, hover_since: None, leave_since: None,
            click_expanded: false, center_x: 0, top_y: 0, positioned: false, started: now, last_step: now }
    }
}

/// Pill silhouette with concave shoulder fillets (upstream dynamic-island.css):
/// body inset by `s`, square-ish top scoops, bottom radius `r`.
pub fn pill_path(w: f64, h: f64, s: f64, r: f64) -> String {
    let n = |v: f64| format!("{:.1}", v);
    let mut d = String::new();
    d.push_str(&format!("M0 0 Q{} 0 {} {} ", n(s), n(s), n(s)));
    d.push_str(&format!("L{} {} ", n(s), n(h - r)));
    d.push_str(&format!("Q{} {} {} {} ", n(s), n(h), n(s + r), n(h)));
    d.push_str(&format!("H{} ", n(w - s - r)));
    d.push_str(&format!("Q{} {} {} {} ", n(w - s), n(h), n(w - s), n(h - r)));
    d.push_str(&format!("L{} {} ", n(w - s), n(s)));
    d.push_str(&format!("Q{} 0 {} 0 Z", n(w - s), n(w)));
    d
}

/// Greeting emoji cycle (8s): wave in first ~3.5s, 3D flip (scaleY squash) at boundary.
pub fn greeting_at(t: f64) -> (String, f64, f64) {
    const EMOJIS: [&str; 4] = ["\u{270b}", "\u{263a}", "\u{2605}", "\u{2726}"]; // ✋ ☺ ★ ✦ (color emoji unsupported in Slint text here)
    let cycle = 8.0;
    let idx = ((t / cycle) as usize) % 4;
    let phase = t % cycle;
    let rot = if phase < 3.5 {
        18.0 * (2.0 * std::f64::consts::PI * 2.2 * phase).sin() * (-1.8 * phase).exp()
    } else { 0.0 };
    let (emoji, scale_y) = if phase > cycle - 0.45 {
        let p = (phase - (cycle - 0.45)) / 0.45;
        let e = if p < 0.5 { EMOJIS[idx] } else { EMOJIS[(idx + 1) % 4] };
        (e.to_string(), (p * std::f64::consts::PI).cos().abs().max(0.05))
    } else {
        (EMOJIS[idx].to_string(), 1.0)
    };
    (emoji, rot, scale_y)
}

impl NotchState {
    fn expanded(&self) -> bool {
        if self.click_expanded { return true; }
        if self.mode == "idle" || !self.hovered { return false; }
        self.hover_since.map(|t| t.elapsed() > std::time::Duration::from_millis(300)).unwrap_or(false)
    }
    fn target(&self) -> (f64, f64) {
        if self.expanded() { (420.0, 112.0) }
        else if self.hovered { (300.0, 40.0) }
        else { (268.0, 32.0) }
    }
    fn step(&mut self, notch: &NotchWindow) {
        let now = Instant::now();
        let mut dt = now.duration_since(self.last_step).as_secs_f64();
        self.last_step = now;
        if !(0.0..0.1).contains(&dt) { dt = 0.012; }
        let (tw, th) = self.target();
        // leave-collapse grace 100ms: if just left, hold expanded briefly
        let hold = self.leave_since.map(|t| t.elapsed() < std::time::Duration::from_millis(100)).unwrap_or(false);
        let (tw, th) = if hold && self.expanded() { (420.0, 112.0) } else { (tw, th) };
        for _ in 0..2 {
            let d = dt / 2.0;
            for (x, v, tgt) in [(&mut self.w, &mut self.vw, tw), (&mut self.h, &mut self.vh, th)] {
                let k = if tgt > *x { 224.0f64 } else { 195.0 };
                let a = k * (tgt - *x) - 2.0 * k.sqrt() * *v;
                *v += a * d;
                *x += *v * d;
            }
        }
        let prog = ((self.w - 268.0) / (420.0 - 268.0)).clamp(0.0, 1.0);
        let shoulder = 6.0 + (19.0 - 6.0) * prog;
        let radius = 14.0 + (24.0 - 14.0) * prog;
        notch.set_pill_path(pill_path(self.w, self.h, shoulder, radius).into());
        notch.set_notch_w(self.w as f32);
        notch.set_notch_h(self.h as f32);
        notch.set_expanded(self.expanded() || hold);
        notch.set_notch_title(self.title.clone().into());
        notch.set_subtitle(self.subtitle.clone().into());
        // greeting (idle only) / badge (other modes)
        let t = self.started.elapsed().as_secs_f64();
        let idle = self.mode == "idle";
        notch.set_greeting_visible(idle);
        if idle {
            let (emoji, rot, sy) = greeting_at(t);
            notch.set_greeting(emoji.into());
            notch.set_greeting_rot(rot as f32);
            notch.set_greeting_scale_y(sy as f32);
        }
        let (badge_text, badge_col): (&str, slint::Color) = match self.mode.as_str() {
            "working" => ("working", slint::Color::from_rgb_u8(0x1e, 0x7a, 0x46)),
            "connecting" => ("connecting", slint::Color::from_rgb_u8(0x5b, 0x4b, 0xc7)),
            "failed" => ("!", slint::Color::from_rgb_u8(0xc0, 0x2b, 0x1e)),
            "waiting" => ("queued", slint::Color::from_rgb_u8(0x6b, 0x6b, 0x78)),
            "responded" => ("done", slint::Color::from_rgb_u8(0x1f, 0x5f, 0xb8)),
            "listening" => ("listening", slint::Color::from_rgb_u8(0xa8, 0x32, 0x63)),
            "asleep" => ("zzz", slint::Color::from_rgb_u8(0x4a, 0x4a, 0x55)),
            _ => ("", slint::Color::from_rgb_u8(0, 0, 0)),
        };
        notch.set_show_badge(!idle);
        notch.set_badge_text(badge_text.into());
        notch.set_badge_color(badge_col);
        notch.set_show_title(self.expanded() || hold || self.mode == "working");
        // window follows pill size, recentered on its centre x
        let sf = notch.window().scale_factor() as f64;
        notch.window().set_size(slint::PhysicalSize::new((self.w.max(1.0) * sf) as u32, (self.h.max(1.0) * sf) as u32));
        if !self.positioned {
            match screen_size() {
                Some((sw, _)) => { self.center_x = sw / 2; self.top_y = 0; }
                None => {
                    let pos = notch.window().position();
                    self.center_x = pos.x + (self.w * sf / 2.0) as i32;
                    self.top_y = pos.y;
                }
            }
            self.positioned = true;
        }
        notch.window().set_position(slint::PhysicalPosition::new(self.center_x - (self.w * sf / 2.0) as i32, self.top_y));
    }
}


/// Stateless bot paths for dock seats (same pose/mood mapping as the main bot).
fn seat_bot_paths(shape: &str, expr_id: &str, color_hex: &str, mood: Mood, t: f64) -> (String, String, String, slint::Color) {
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
    let body_pts = to_points(&pose.sil, CS).iter().map(|&(x, y)| (x + CX, y + CY)).collect::<Vec<_>>();
    let body = closed_path(&body_pts);
    let e1 = eye_path(&pose, 0, gaze, &live, t);
    let e2 = eye_path(&pose, 1, gaze, &live, t);
    let eye_color = if luminance(color_hex) > 0.55 { slint::Color::from_rgb_u8(0x10, 0x10, 0x14) } else { slint::Color::from_rgb_u8(0xf1, 0xef, 0xe9) };
    (body, e1, e2, eye_color)
}

/// AgentDock state: seats column (all bots) + slide-out panel with neck.
#[derive(Default)]
pub struct DockState {
    pub open_id: Option<String>,
    pub open_index: usize,
    pub seat_count: usize,
    pub hovered: bool,
    pub w: f64,
    pub h: f64,
}
impl DockState {
    fn step(&mut self, dock: &DockWindow) {
        let n = self.seat_count.max(1);
        let seats_h = ((n.min(8) + 1) as f64) * 54.0 + 20.0;
        let collapsed = self.open_id.is_none() && !self.hovered;
        let (tw, th) = if self.open_id.is_some() { (502.0, 640.0) } else { (64.0, seats_h) };
        dock.set_dock_shift(if collapsed { 46.0 } else { 0.0 });
        if self.w == 0.0 { self.w = tw; self.h = th; }
        let k = 1.0 - (-0.012 * 10.0f64).exp();
        self.w += (tw - self.w) * k;
        self.h += (th - self.h) * k;
        let sf = dock.window().scale_factor() as f64;
        dock.window().set_size(slint::PhysicalSize::new((self.w.max(1.0) * sf) as u32, (self.h.max(1.0) * sf) as u32));
        if let Some((sw, sh)) = screen_size() {
            dock.window().set_position(slint::PhysicalPosition::new(sw - (self.w * sf) as i32, ((sh as f64 - self.h * sf) / 2.0).max(0.0) as i32));
        }
        if self.open_id.is_some() {
            // neck: panel (380 wide, left-aligned in 502 window with 40px slack/2)
            // seats column starts x=398; selected seat centre y:
            let total = (n.min(8) + 1) as f64 * 54.0;
            let cy = 320.0 - total / 2.0 + 27.0 + self.open_index as f64 * 54.0;
            let neck = format!(
                "M380 {0} Q418 {1} 438 {2} L438 {3} Q418 {4} 380 {5} Z",
                (cy - 15.0), (cy - 13.0), (cy - 9.0), (cy + 9.0), (cy + 13.0), (cy + 15.0)
            );
            dock.set_neck_path(neck.into());
        }
    }
}


/// Primary display size in physical px (Linux: xdotool; cached).
fn screen_size() -> Option<(i32, i32)> {
    static CACHE: std::sync::OnceLock<Option<(i32, i32)>> = std::sync::OnceLock::new();
    *CACHE.get_or_init(|| {
        let out = std::process::Command::new("xdotool").arg("getdisplaygeometry").output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout);
        let mut it = s.split_whitespace();
        let w: i32 = it.next()?.parse().ok()?;
        let h: i32 = it.next()?.parse().ok()?;
        Some((w, h))
    })
}

fn pair0() -> [EyeCfg; 2] { [EyeCfg::new(EYE_W, EYE_H), EyeCfg::new(EYE_W, EYE_H)] }

// ---------- daemon client (polling; WS push for deltas is a follow-up) ----------

struct Client { base: String, token: String, http: reqwest::Client }
impl Client {
    fn token_file() -> std::path::PathBuf { ob_core::data_dir().join("gui-token.txt") }
    fn load_token() -> String { std::fs::read_to_string(Self::token_file()).unwrap_or_default().trim().to_string() }
    fn save_token(t: &str) { let _ = std::fs::create_dir_all(ob_core::data_dir()); let _ = std::fs::write(Self::token_file(), t); }
    async fn get(&self, path: &str) -> Option<Value> {
        self.http.get(format!("{}{path}", self.base)).bearer_auth(&self.token).send().await.ok()?.json().await.ok()
    }
    async fn post(&self, path: &str, body: Value) -> Option<Value> {
        self.http.post(format!("{}{path}", self.base)).bearer_auth(&self.token).json(&body).send().await.ok()?.json().await.ok()
    }
    async fn post_raw_auth(&self, path: &str, body: Value) -> Option<Vec<u8>> {
        let resp = self.http.post(format!("{}{path}", self.base)).bearer_auth(&self.token).json(&body).send().await.ok()?;
        if !resp.status().is_success() { return None; }
        resp.bytes().await.ok().map(|b| b.to_vec())
    }
    async fn post_raw(&self, path: &str, body: Value) -> Option<Value> {
        self.http.post(format!("{}{path}", self.base)).json(&body).send().await.ok()?.json().await.ok()
    }
}

async fn ensure_daemon() -> String {
    let base = format!("http://127.0.0.1:{}", DEFAULT_PORT);
    let http = reqwest::Client::new();
    if http.get(format!("{base}/health")).send().await.map(|r| r.status().is_success()).unwrap_or(false) {
        return base;
    }
    // spawn sibling openbotd (release layout) or PATH
    let exe = std::env::current_exe().unwrap_or_default();
    let sibling = exe.parent().map(|p| p.join("openbotd"));
    let bin = sibling.filter(|p| p.exists());
    let spawned = match bin {
        Some(p) => std::process::Command::new(p).spawn(),
        None => std::process::Command::new("openbotd").spawn(),
    };
    if spawned.is_ok() {
        for _ in 0..20 {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            if http.get(format!("{base}/health")).send().await.map(|r| r.status().is_success()).unwrap_or(false) { break; }
        }
    }
    base
}

fn main() {
    let _ = tracing_subscriber::fmt().with_env_filter("info").try_init().map_err(|_| ());
    // NOTE: GUI uses slint + tokio runtime on a worker thread for HTTP.
    let ui = MainWindow::new().expect("main window");
    if let Ok(sec) = std::env::var("OPENBOT_GUI_SECTION") {
        ui.set_page("settings".into());
        ui.set_settings_section(sec.into());
    }
    let notch = NotchWindow::new().expect("notch window");
    notch.show().expect("notch show");
    let notch_state = Arc::new(std::sync::Mutex::new(NotchState::default()));
    notch.window().set_size(slint::PhysicalSize::new(268, 32));
    {
        let ns = notch_state.clone();
        notch.on_notch_hover(move |h| {
            let mut s = ns.lock().unwrap();
            s.hovered = h;
            if h { s.hover_since = Some(Instant::now()); s.leave_since = None; }
            else { s.leave_since = Some(Instant::now()); }
        });
    }
    {
        let ns = notch_state.clone();
        notch.on_clicked(move || {
            let mut s = ns.lock().unwrap();
            s.click_expanded = !s.click_expanded;
        });
    }
    // AgentDock side window: all agent bots as seats (tucked by default).
    let dock = DockWindow::new().expect("dock window");
    dock.show().expect("dock show");
    let dock_state = Arc::new(std::sync::Mutex::new(DockState::default()));
    dock.window().set_size(slint::PhysicalSize::new(20, 240));
    {
        let ds = dock_state.clone();
        dock.on_seat_clicked(move |id| {
            let mut s = ds.lock().unwrap();
            if s.open_id.as_deref() == Some(id.as_str()) { s.open_id = None; } else { s.open_id = Some(id.to_string()); }
        });
    }
    {
        let ds = dock_state.clone();
        dock.on_dock_hover(move |h| { ds.lock().unwrap().hovered = h; });
    }
    {
        let ds = dock_state.clone();
        dock.on_panel_close(move || { ds.lock().unwrap().open_id = None; });
    }
    {
        let ui_w = ui.as_weak();
        dock.on_add_clicked(move || { if let Some(u) = ui_w.upgrade() { let _ = u.show(); } });
    }
    {
        let ui_w = ui.as_weak();
        let ds = dock_state.clone();
        dock.on_open_chat(move |_| {
            if let Some(id) = ds.lock().unwrap().open_id.clone() {
                let _ = std::fs::create_dir_all(ob_core::data_dir());
                let _ = std::fs::write(ob_core::data_dir().join("selected-agent.txt"), &id);
            }
            if let Some(u) = ui_w.upgrade() { let _ = u.show(); }
        });
    }

    // System tray: visible while GUI runs; closing the main window hides to
    // tray (daemon keeps running in background — openbot parity).
    let tray = AppTray::new().expect("tray icon");
    {
        let ui_w = ui.as_weak();
        let notch_w = notch.as_weak();
        tray.on_show_window(move || {
            if let Some(ui) = ui_w.upgrade() { let _ = ui.show(); }
            if let Some(n) = notch_w.upgrade() { let _ = n.show(); }
        });
    }
    tray.on_quit_app(|| std::process::exit(0));
    {
        let ui_w = ui.as_weak();
        ui.window().on_close_requested(move || {
            if let Some(ui) = ui_w.upgrade() { let _ = ui.hide(); }
            slint::CloseRequestResponse::HideWindow
        });
    }

    let bot = Arc::new(std::sync::Mutex::new(BotState::new()));
    let mic: SharedMic = Arc::new(std::sync::Mutex::new(MicState::default()));
    let started = Instant::now();
    let _ = started;

    // bot animation timer: 80 fps interactive (openbot AVATAR_FPS), 30 when idle-ish handled by smoothing anyway
    {
        let ui_w = ui.as_weak();
        let notch_wt = notch.as_weak();
        let dock_wt = dock.as_weak();
        let bot_c = bot.clone();
        let ns_c = notch_state.clone();
        let ds_c = dock_state.clone();
        let timer = slint::Timer::default();
        timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(12), move || {
            if let Some(ui) = ui_w.upgrade() {
                bot_c.lock().unwrap().render(&ui);
            }
            if let Some(notch) = notch_wt.upgrade() {
                ns_c.lock().unwrap().step(&notch);
            }
            if let Some(dock) = dock_wt.upgrade() {
                ds_c.lock().unwrap().step(&dock);
            }
        });
        std::mem::forget(timer);
    }

    // runtime + polling on background tokio thread, results via slint invoke_from_event_loop
    let ui_w = ui.as_weak();
    let notch_w = notch.as_weak();
    let bot_poll = bot.clone();
    let mic_poll = mic.clone();
    let notch_state_poll = notch_state.clone();
    let dock_state_poll = dock_state.clone();
    let dock_w = dock.as_weak();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio rt");
        rt.block_on(async move {
            if std::env::var("POLL_DEBUG").is_ok() { eprintln!("POLLDBG thread entered, calling ensure_daemon"); }
            let base = ensure_daemon().await;
            if std::env::var("POLL_DEBUG").is_ok() { eprintln!("POLLDBG daemon base={base}"); }
            let mut client = Client { base: base.clone(), token: Client::load_token(), http: reqwest::Client::new() };
            if client.token.is_empty() {
                // self-pair on loopback (dev convenience; phone pairing uses same endpoint with displayed code)
                if let Some(start) = client.post_raw("/api/pair/start", json!({})).await {
                    if let Some(code) = start.get("code").and_then(|c| c.as_str()) {
                        if let Some(pr) = client.post_raw("/api/pair", json!({"code": code})).await {
                            if let Some(tok) = pr.get("token").and_then(|t| t.as_str()) {
                                client.token = tok.to_string(); Client::save_token(tok);
                            }
                        }
                    }
                }
            }
            let mut selected: Option<String> = None;
            let mut scope = DotScope::new();
            let mut listening = false;
            let mut tick = 0u64;
            if std::env::var("POLL_DEBUG").is_ok() { eprintln!("POLLDBG start base={} toklen={}", client.base, client.token.len()); }
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(900)).await;
                tick += 1;
                if let Ok(sel_url) = std::fs::read_to_string(ob_core::data_dir().join("selected-base.txt")) {
                    let sel_url = sel_url.trim().to_string();
                    if !sel_url.is_empty() && sel_url != client.base {
                        tracing::info!("GUI switching daemon base to {sel_url}");
                        client.base = sel_url;
                    }
                }
                // agents (auto-create a default OpenCode agent on first run)
                let mut agents_v = client.get("/api/agents").await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
                if std::env::var("POLL_DEBUG").is_ok() { eprintln!("POLLDBG tick={tick} agents={}", agents_v.len()); }
                if agents_v.is_empty() {
                    let seeded = seeded_profile("agent-default", None, None);
                    let a = json!({"id": "", "name": "Buddy", "instructions": "You are a helpful teammate.", "harness": "opencode",
                        "model": "", "reasoning_effort": "medium", "workspace": "", "avatar_seed": "agent-default",
                        "avatar_hue": null, "avatar_color": seeded.color, "avatar_shape": seeded.shape,
                        "avatar_expression": seeded.expression, "created_at": 0, "archived": false});
                    if let Some(created) = client.post("/api/agents", a).await { agents_v = vec![created]; }
                }
                if selected.is_none() {
                    selected = agents_v.first().and_then(|a| a.get("id")).and_then(|i| i.as_str()).map(|s| s.to_string());
                }
                let sel = selected.clone().unwrap_or_default();
                let sel_agent = agents_v.iter().find(|a| a.get("id").and_then(|i| i.as_str()) == Some(sel.as_str())).cloned();

                let harnesses_v = client.get("/api/harnesses").await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
                let harness_of = sel_agent.as_ref().and_then(|a| a.get("harness")).and_then(|h| h.as_str()).unwrap_or("opencode").to_string();
                let models_v = client.get(&format!("/api/harnesses/{harness_of}/models")).await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
                let messages_v = if sel.is_empty() { vec![] } else { client.get(&format!("/api/agents/{sel}/messages")).await.and_then(|v| v.as_array().cloned()).unwrap_or_default() };
                let notch_v = client.get("/api/notch").await.unwrap_or(json!({}));
                let tunnel_v = client.get("/api/tunnels").await.unwrap_or(json!({}));
                let stt_v = client.get("/api/stt/status").await.unwrap_or(json!({}));
                let stt_models_v = client.get("/api/stt/models").await.unwrap_or(json!({}));
                let tts_engines_v = client.get("/api/tts/engines").await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
                let settings_v = client.get("/api/settings").await.unwrap_or(json!({}));

                let mood_name = derive_mood(&messages_v);
                let (shape, expr_id, color) = sel_agent.as_ref().map(|a| (
                    a.get("avatar_shape").and_then(|s| s.as_str()).unwrap_or("cercle").to_string(),
                    a.get("avatar_expression").and_then(|s| s.as_str()).unwrap_or("neutre").to_string(),
                    a.get("avatar_color").and_then(|s| s.as_str()).unwrap_or("#3b93f0").to_string(),
                )).unwrap_or(("cercle".into(), "neutre".into(), "#3b93f0".into()));
                let sel_name = sel_agent.as_ref().and_then(|a| a.get("name")).and_then(|n| n.as_str()).unwrap_or("").to_string();
                let tunnel_url = tunnel_v.get("cloudflare_public_url").and_then(|u| u.as_str())
                    .or_else(|| tunnel_v.get("tailscale_url").and_then(|u| u.as_str())).unwrap_or(&base).to_string();
                let cf_url_c = tunnel_v.get("cloudflare_public_url").and_then(|u| u.as_str()).unwrap_or("").to_string();
                let ts_url_c = tunnel_v.get("tailscale_url").and_then(|u| u.as_str()).unwrap_or("").to_string();
                let ts_connected_c = tunnel_v.get("tailscale_connected").and_then(|v| v.as_bool()).unwrap_or(false);
                let cf_running_c = tunnel_v.get("cloudflare_running").and_then(|v| v.as_bool()).unwrap_or(false);
                let user_id_c = settings_v.get("user_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let domain_c = settings_v.get("tunnel_domain").and_then(|v| v.as_str()).unwrap_or("bot.yellod.dpdns.org").to_string();

                // dictation scope animation step (simulated level until `audio` feature mic is wired:
                // real mic path documented in BLOCKERS; level here is a gentle idle wave so the
                // DotScope visual is exercisable without faking transcript text)
                #[cfg(feature = "stt-live")]
                let (raw, mic_partial) = {
                    let m = mic_poll.lock().unwrap();
                    (if listening { m.level.max(0.02) } else { 0.0 }, m.partial.clone())
                };
                #[cfg(not(feature = "stt-live"))]
                let (raw, mic_partial) = (if listening { 0.45 + 0.3 * (tick as f64 * 0.7).sin().abs() as f32 } else { 0.0 }, String::new());
                let _ = tick;
                let _draw = scope.step(raw, 0.9);
                let (su, sa) = if listening {
                    (scope.trace_path(460.0, 40.0, 6.0, 0.0), scope.trace_path(460.0, 40.0, 6.0, 1.0))
                } else { (String::new(), String::new()) };

                let base_c = base.clone();
                let swell_v = scope.envelope();
                let grid_s = if listening { DotScope::grid_path(460.0, 40.0, 6.0) } else { String::new() };
                // dock seats: one bot per agent (all bots, upstream AgentDock)
                let mut seat_data: Vec<(String, String, String, String, String, String, String, slint::Color)> = Vec::new();
                for a in agents_v.iter().take(8) {
                    let aid = a.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let aname = a.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let acolor = a.get("avatar_color").and_then(|v| v.as_str()).unwrap_or("#3b93f0").to_string();
                    let ashape = a.get("avatar_shape").and_then(|v| v.as_str()).unwrap_or("cercle").to_string();
                    let aexpr = a.get("avatar_expression").and_then(|v| v.as_str()).unwrap_or("neutre").to_string();
                    let amsgs = client.get(&format!("/api/agents/{aid}/messages")).await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
                    let amood = derive_mood(&amsgs);
                    let (b, e1, e2, ec) = seat_bot_paths(&ashape, &aexpr, &acolor, Mood::from_str(amood), tick as f64 * 0.9);
                    seat_data.push((aid, aname, acolor, amood.to_string(), b, e1, e2, ec));
                }
                let (panel_title, panel_text, panel_open_flag) = {
                    let ds = dock_state_poll.lock().unwrap();
                    match &ds.open_id {
                        Some(oid) => {
                            let idx = agents_v.iter().position(|a| a.get("id").and_then(|v| v.as_str()) == Some(oid.as_str())).unwrap_or(0);
                            let a = &agents_v[idx];
                            let nm = a.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                            let last_text = if oid.as_str() == sel.as_str() { messages_v.last().map(|m| m.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string()).unwrap_or_default() } else { String::new() };
                            (nm, last_text, true)
                        }
                        None => (String::new(), String::new(), false),
                    }
                };
                {
                    let mut ds = dock_state_poll.lock().unwrap();
                    ds.seat_count = seat_data.len();
                    if let Some(oid) = ds.open_id.clone() {
                        ds.open_index = agents_v.iter().position(|a| a.get("id").and_then(|v| v.as_str()) == Some(oid.as_str())).unwrap_or(0);
                    }
                }
                let mut servers_data: Vec<(String, String, bool, String)> = vec![("This computer".to_string(), format!("http://127.0.0.1:{}", DEFAULT_PORT), client.base == format!("http://127.0.0.1:{}", DEFAULT_PORT), "computer".to_string())];
                if let Some(u) = tunnel_v.get("cloudflare_public_url").and_then(|v| v.as_str()) {
                    servers_data.push(("Cloudflare · bot.yellod.dpdns.org".to_string(), u.to_string(), client.base == u, "cloud".to_string()));
                }
                if let Some(u) = tunnel_v.get("tailscale_url").and_then(|v| v.as_str()) {
                    let lbl = if tunnel_v.get("tailscale_connected").and_then(|v| v.as_bool()).unwrap_or(false) { "Tailscale (your tailnet)" } else { "Tailscale" };
                    servers_data.push((lbl.to_string(), u.to_string(), client.base == u, "vpn_lock".to_string()));
                }
                let agents_rc = agents_v.clone(); let harnesses_rc = harnesses_v.clone(); let models_rc = models_v.clone();
                let messages_rc = messages_v.clone(); let notch_rc = notch_v.clone(); let stt_rc = stt_v.clone(); let stt_models_rc = stt_models_v.clone(); let tts_engines_rc = tts_engines_v.clone(); let settings_rc = settings_v.clone();
                let ui_c = ui_w.clone(); let notch_c = notch_w.clone(); let bot_c = bot_poll.clone(); let notch_state_c = notch_state_poll.clone(); let dock_c = dock_w.clone();
                if std::env::var("POLL_DEBUG").is_ok() { eprintln!("POLLDBG tick={tick} invoking ui"); }
                let _ = slint::invoke_from_event_loop(move || {
                    if std::env::var("POLL_DEBUG").is_ok() { eprintln!("POLLDBG invoke entered ui={} notch={}", ui_c.upgrade().is_some(), notch_c.upgrade().is_some()); }
                    if let (Some(ui), Some(notch)) = (ui_c.upgrade(), notch_c.upgrade()) {
                        ui.set_agents(slint::ModelRc::new(slint::VecModel::from(agents_rc.iter().map(|a| AgentRow {
                            id: a.get("id").and_then(|v| v.as_str()).unwrap_or("").into(),
                            name: a.get("name").and_then(|v| v.as_str()).unwrap_or("").into(),
                            harness: a.get("harness").and_then(|v| v.as_str()).unwrap_or("").into(),
                            model: a.get("model").and_then(|v| v.as_str()).unwrap_or("").into(),
                            color: { let c = a.get("avatar_color").and_then(|v| v.as_str()).unwrap_or("#3b93f0"); let (r, g, b) = hex_rgb(c); slint::Color::from_rgb_u8(r, g, b) },
                            mood: derive_mood(&messages_rc).into(),
                        }).collect::<Vec<_>>())));
                        ui.set_harnesses(slint::ModelRc::new(slint::VecModel::from(harnesses_rc.iter().map(|h| HarnessRow {
                            id: h.get("id").and_then(|v| v.as_str()).unwrap_or("").into(),
                            name: h.get("name").and_then(|v| v.as_str()).unwrap_or("").into(),
                            installed: h.get("installed").and_then(|v| v.as_bool()).unwrap_or(false),
                            version: h.get("version").and_then(|v| v.as_str()).unwrap_or("").into(),
                            latest: h.get("latest_version").and_then(|v| v.as_str()).unwrap_or("").into(),
                            update: h.get("update_available").and_then(|v| v.as_bool()).unwrap_or(false),
                            source: h.get("source").and_then(|v| v.as_str()).unwrap_or("").into(),
                        }).collect::<Vec<_>>())));
                        ui.set_models(slint::ModelRc::new(slint::VecModel::from(models_rc.iter().map(|m| ModelRow {
                            id: m.get("id").and_then(|v| v.as_str()).unwrap_or("").into(),
                            harness: m.get("harness_id").and_then(|v| v.as_str()).unwrap_or("").into(),
                            source: m.get("source").and_then(|v| v.as_str()).unwrap_or("").into(),
                            is_free: m.get("is_free").and_then(|v| v.as_bool()).unwrap_or(false),
                        }).collect::<Vec<_>>())));
                        ui.set_messages(slint::ModelRc::new(slint::VecModel::from(messages_rc.iter().map(|m| ChatRow {
                            id: m.get("id").and_then(|v| v.as_str()).unwrap_or("").into(),
                            role: m.get("role").and_then(|v| v.as_str()).unwrap_or("").into(),
                            text: m.get("text").and_then(|v| v.as_str()).unwrap_or("").into(),
                            status: m.get("status").and_then(|v| v.as_str()).unwrap_or("").into(),
                        }).collect::<Vec<_>>())));
                        ui.set_selected_agent_id(sel.clone().into());
                        if std::env::var("POLL_DEBUG").is_ok() { eprintln!("POLLDBG invoke setting agents={} sel={} selname={}", agents_rc.len(), sel, sel_name); }
                        ui.set_selected_agent_name(sel_name.clone().into());
                        ui.set_bot_mood(if listening { "listening".into() } else { mood_name.to_string().into() });
                        ui.set_tunnel_url(tunnel_url.clone().into());
                        ui.set_cf_url(cf_url_c.clone().into());
                        ui.set_ts_url(ts_url_c.clone().into());
                        ui.set_ts_connected(ts_connected_c);
                        ui.set_cf_running(cf_running_c);
                        ui.set_user_id(user_id_c.clone().into());
                        ui.set_tunnel_domain(domain_c.clone().into());
                        let stt_dl = stt_rc.get("downloaded").and_then(|v| v.as_bool()).unwrap_or(false);
                        ui.set_status_line(format!("daemon {base_c} · STT model {} · agents {}", if stt_dl { "downloaded" } else { "downloading…" }, agents_rc.len()).into());
                        if std::env::var("POLL_DEBUG").is_ok() { eprintln!("POLLDBG invoke done sets"); }
                        ui.set_dict_listening(listening);
                        ui.set_scope_user_path(su.clone().into());
                        ui.set_scope_agent_path(sa.clone().into());
                        ui.set_scope_grid_path(grid_s.into());
                        ui.set_dict_swell(swell_v);
                        ui.set_dictation_partial(mic_partial.clone().into());
                        // notch: feed the spring state machine (timer owns geometry)
                        let ntitle = notch_rc.get("title").and_then(|v| v.as_str()).unwrap_or("OpenBot Alt").to_string();
                        let nsub = notch_rc.get("subtitle").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let nmode_raw = notch_rc.get("mode").and_then(|v| v.as_str()).unwrap_or("idle").to_string();
                        let nmode = nmode_raw.to_lowercase();
                        {
                            let mut ns = notch_state_c.lock().unwrap();
                            ns.mode = nmode.clone(); ns.title = ntitle.clone(); ns.subtitle = nsub.clone();
                        }
                        notch.set_bot_color(ui.get_bot_color());
                        notch.set_eye_color(ui.get_bot_eye_color());
                        notch.set_body_path(ui.get_bot_body_path().clone());
                        notch.set_eye1_path(ui.get_bot_eye1_path().clone());
                        notch.set_eye2_path(ui.get_bot_eye2_path().clone());
                        // bot identity
                        ui.set_selected_shape(shape.clone().into());
                        ui.set_selected_expr(expr_id.clone().into());
                        let mut b = bot_c.lock().unwrap();
                        b.shape = shape.clone(); b.expr_id = expr_id.clone(); b.color = color.clone();
                        b.mood = if listening { Mood::Listening } else { Mood::from_str(mood_name) };
                        let _ = (su, sa);
                        {
                            let bot_style_s = settings_rc.get("bot_style").and_then(|v| v.as_str()).unwrap_or("classic").to_string();
                            ui.set_bot_style(bot_style_s.clone().into());
                            ui.set_groq_key_set(settings_rc.get("groq_key_set").and_then(|v| v.as_bool()).unwrap_or(false));
                            let tts_eng = settings_rc.get("tts_engine").and_then(|v| v.as_str()).unwrap_or("kokoro").to_string();
                            let tts_voice = settings_rc.get("tts_voice").and_then(|v| v.as_str()).unwrap_or("").to_string();
                            ui.set_tts_engine_selected(tts_eng.clone().into());
                            ui.set_tts_voice_selected(tts_voice.clone().into());
                            if let Some(models) = stt_models_rc.get("models").and_then(|v| v.as_array()) {
                                ui.set_stt_models(slint::ModelRc::new(slint::VecModel::from(models.iter().map(|m| SttModelRow {
                                    id: m.get("id").and_then(|v| v.as_str()).unwrap_or("").into(),
                                    name: m.get("name").and_then(|v| v.as_str()).unwrap_or("").into(),
                                    params: m.get("params").and_then(|v| v.as_str()).unwrap_or("").into(),
                                    recommended: m.get("recommended").and_then(|v| v.as_str()).unwrap_or("").into(),
                                    downloaded: m.get("downloaded").and_then(|v| v.as_bool()).unwrap_or(false),
                                    selected: m.get("selected").and_then(|v| v.as_bool()).unwrap_or(false),
                                    notes: m.get("notes").and_then(|v| v.as_str()).unwrap_or("").into(),
                                }).collect::<Vec<_>>())));
                            }
                            ui.set_tts_engines(slint::ModelRc::new(slint::VecModel::from(tts_engines_rc.iter().map(|e| TtsRow {
                                id: e.get("id").and_then(|v| v.as_str()).unwrap_or("").into(),
                                name: e.get("name").and_then(|v| v.as_str()).unwrap_or("").into(),
                                downloaded: e.get("downloaded").and_then(|v| v.as_bool()).unwrap_or(false),
                                notes: e.get("notes").and_then(|v| v.as_str()).unwrap_or("").into(),
                                voices_count: e.get("voices").and_then(|v| v.as_array()).map(|a| a.len() as i32).unwrap_or(0),
                            }).collect::<Vec<_>>())));
                            let voices: Vec<VoiceRow> = tts_engines_rc.iter()
                                .find(|e| e.get("id").and_then(|v| v.as_str()) == Some(tts_eng.as_str()))
                                .and_then(|e| e.get("voices")).and_then(|v| v.as_array())
                                .map(|arr| arr.iter().map(|v| VoiceRow {
                                    id: v.get("id").and_then(|x| x.as_str()).unwrap_or("").into(),
                                    name: v.get("name").and_then(|x| x.as_str()).unwrap_or("").into(),
                                    lang_gender: format!("{} {}",
                                        v.get("language").and_then(|x| x.as_str()).unwrap_or(""),
                                        v.get("gender").and_then(|x| x.as_str()).unwrap_or("")).trim().to_string().into(),
                                }).collect()).unwrap_or_default();
                            ui.set_tts_voices(slint::ModelRc::new(slint::VecModel::from(voices)));
                            b.style = bot_style_s.clone();
                        }
                        ui.set_servers(slint::ModelRc::new(slint::VecModel::from(servers_data.iter().map(|(label, url, active, kind)| ServerRow {
                            label: label.clone().into(), url: url.clone().into(), active: *active, kind: kind.clone().into(),
                        }).collect::<Vec<_>>())));
                        if let Some(dock) = dock_c.upgrade() {
                            dock.set_seats(slint::ModelRc::new(slint::VecModel::from(seat_data.iter().map(|(id, name, color, mood_s, b1, e1, e2, ec)| SeatRow {
                                id: id.clone().into(), name: name.clone().into(),
                                color: { let (r, g, bb) = hex_rgb(color); slint::Color::from_rgb_u8(r, g, bb) },
                                mood: mood_s.clone().into(),
                                body_path: b1.clone().into(), eye1_path: e1.clone().into(), eye2_path: e2.clone().into(),
                                eye_color: *ec,
                            }).collect::<Vec<_>>())));
                            dock.set_panel_open(panel_open_flag);
                            dock.set_panel_title(panel_title.clone().into());
                            dock.set_panel_text(panel_text.clone().into());
                            if let Some(row) = seat_data.iter().find(|r| r.1 == panel_title) {
                                dock.set_panel_color({ let (r, g, bb) = hex_rgb(&row.2); slint::Color::from_rgb_u8(r, g, bb) });
                                dock.set_panel_body_path(row.4.clone().into());
                                dock.set_panel_eye1_path(row.5.clone().into());
                                dock.set_panel_eye2_path(row.6.clone().into());
                                dock.set_panel_eye_color(row.7);
                            }
                        }
                    }
                });
                // handle dictation toggle requests queued via globals file (simple IPC-less v1)
                if let Some(cmd) = take_dictation_cmd() {
                    listening = cmd;
                    if listening {
                        let mut b = bot_poll.lock().unwrap(); b.mood = Mood::Listening;
                    }
                    #[cfg(feature = "stt-live")]
                    {
                        let mut m = mic_poll.lock().unwrap();
                        m.listening = cmd;
                        if cmd && !m.thread_started { m.thread_started = true; drop(m); spawn_mic_thread(mic_poll.clone()); }
                        else if !cmd { m.partial.clear(); }
                    }
                }
            }
        });
    });

    // callbacks (UI thread) — they enqueue work through a tiny file-free channel:
    // send_message etc. spawn their own short tokio-free HTTP via ureq-like blocking reqwest? Use blocking thread + slint weak.
    {
        let ui_w = ui.as_weak();
        ui.on_agent_selected(move |id| {
            // selection handled by poll loop's `selected` — v1: store to file the poll reads
            let _ = std::fs::write(ob_core::data_dir().join("selected-agent.txt"), id.as_str());
            let _ = ui_w.upgrade();
        });
    }
    {
        let ui_w = ui.as_weak();
        ui.on_send_message(move |text| {
            let text = text.to_string();
            let ui_c = ui_w.clone();
            std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
                if let Ok(rt) = rt {
                    rt.block_on(async move {
                        let client = Client { base: format!("http://127.0.0.1:{}", DEFAULT_PORT), token: Client::load_token(), http: reqwest::Client::new() };
                        let sel = std::fs::read_to_string(ob_core::data_dir().join("selected-agent.txt")).unwrap_or_default();
                        let sel = sel.trim();
                        let agents = client.get("/api/agents").await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
                        let target = if agents.iter().any(|a| a.get("id").and_then(|i| i.as_str()) == Some(sel)) { sel.to_string() }
                            else { agents.first().and_then(|a| a.get("id")).and_then(|i| i.as_str()).unwrap_or("").to_string() };
                        if !target.is_empty() && !text.is_empty() {
                            let _ = client.post(&format!("/api/agents/{target}/messages"), json!({"text": text})).await;
                        }
                        let _ = ui_c.upgrade();
                    });
                }
            });
        });
    }
    ui.on_bot_clicked({
        let bot_c = bot.clone();
        move || {
            let mut b = bot_c.lock().unwrap();
            b.hover_idx += 1;
            b.hover_until = b.t() + 1.2;
        }
    });
    ui.on_start_dictation(|| { set_dictation_cmd(true); });
    ui.on_stop_dictation({
        let mic_c = mic.clone();
        move |send| {
            set_dictation_cmd(false);
            #[cfg(feature = "stt-live")]
            if send {
                let text = mic_c.lock().map(|m| m.partial.clone()).unwrap_or_default();
                if !text.is_empty() {
                    std::thread::spawn(move || {
                        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
                        if let Ok(rt) = rt {
                            rt.block_on(async move {
                                let client = Client { base: format!("http://127.0.0.1:{}", DEFAULT_PORT), token: Client::load_token(), http: reqwest::Client::new() };
                                let sel = std::fs::read_to_string(ob_core::data_dir().join("selected-agent.txt")).unwrap_or_default();
                                let agents = client.get("/api/agents").await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
                                let target = agents.iter().find(|a| a.get("id").and_then(|i| i.as_str()) == Some(sel.trim()))
                                    .or_else(|| agents.first()).and_then(|a| a.get("id")).and_then(|i| i.as_str()).unwrap_or("").to_string();
                                if !target.is_empty() { let _ = client.post(&format!("/api/agents/{target}/messages"), json!({"text": text})).await; }
                            });
                        }
                    });
                }
            }
            #[cfg(not(feature = "stt-live"))]
            let _ = send;
        }
    });
    {
        let ui_w = ui.as_weak();
        ui.on_pair_code_requested(move || {
            let ui_c = ui_w.clone();
            std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
                if let Ok(rt) = rt {
                    rt.block_on(async {
                        let client = Client { base: format!("http://127.0.0.1:{}", DEFAULT_PORT), token: String::new(), http: reqwest::Client::new() };
                        if let Some(start) = client.post_raw("/api/pair/start", json!({})).await {
                            if let Some(code) = start.get("code").and_then(|c| c.as_str()) {
                                let code = code.to_string();
                                let _ = slint::invoke_from_event_loop(move || {
                                    if let Some(u) = ui_c.upgrade() { u.set_pair_code(code.into()); u.set_pair_open(true); }
                                });
                            }
                        }
                    });
                }
            });
        });
    }

    // ----- settings page callbacks -----
    {
        let ui_w = ui.as_weak();
        ui.on_open_settings(move || { if let Some(u) = ui_w.upgrade() { u.set_page("settings".into()); } });
    }
    {
        let ui_w = ui.as_weak();
        ui.on_close_settings(move || { if let Some(u) = ui_w.upgrade() { u.set_page("chat".into()); } });
    }
    {
        let ui_w = ui.as_weak();
        ui.on_open_network(move || {
            if let Some(u) = ui_w.upgrade() { u.set_page("settings".into()); u.set_settings_section("network".into()); }
        });
    }
    ui.on_network_save(|user, domain| {
        spawn_harness_action("/api/settings", Some(json!({"user_id": user.to_string(), "tunnel_domain": domain.to_string()})));
    });
    ui.on_tailscale_setup(|| {
        // Guided per-user setup: open Tailscale login in the browser; the
        // daemon picks up the connection automatically on the next poll
        // (`tailscale status --json`). Also drop a hint file the poll reads.
        std::thread::spawn(|| {
            let opened = std::process::Command::new("xdg-open").arg("https://login.tailscale.com/").status().map(|s| s.success()).unwrap_or(false)
                || std::process::Command::new("open").arg("https://login.tailscale.com/").status().map(|s| s.success()).unwrap_or(false);
            let _ = opened;
            // if the CLI exists but machine isn't connected, kick interactive `tailscale up` in a terminal-less way is unsafe; browser flow is the documented path.
        });
    });
    {
        let ui_w = ui.as_weak();
        ui.on_settings_section_set(move |s| { if let Some(u) = ui_w.upgrade() { u.set_settings_section(s); } });
    }
    ui.on_stt_download(|id| { spawn_harness_action("/api/stt/model/download", Some(json!({"model": id.to_string()}))); });
    ui.on_stt_select(|id| { spawn_harness_action("/api/settings", Some(json!({"stt_model": id.to_string()}))); });
    ui.on_groq_save(|key| { spawn_harness_action("/api/settings", Some(json!({"groq_api_key": key.to_string()}))); });
    ui.on_tts_download(|e| { spawn_harness_action("/api/tts/download", Some(json!({"engine": e.to_string()}))); });
    ui.on_tts_select_engine(|e| { spawn_harness_action("/api/settings", Some(json!({"tts_engine": e.to_string(), "tts_voice": ""}))); });
    ui.on_tts_select_voice(|v| { spawn_harness_action("/api/settings", Some(json!({"tts_voice": v.to_string()}))); });
    {
        let ui_w = ui.as_weak();
        ui.on_bot_style_set(move |s| {
            if let Some(u) = ui_w.upgrade() { u.set_bot_style(s.clone()); }
            spawn_harness_action("/api/settings", Some(json!({"bot_style": s.to_string()})));
        });
    }
    // appearance pickers → PUT selected agent
    let spawn_put = |field: &'static str, value: String| {
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
            if let Ok(rt) = rt {
                rt.block_on(async move {
                    let client = Client { base: format!("http://127.0.0.1:{}", DEFAULT_PORT), token: Client::load_token(), http: reqwest::Client::new() };
                    let sel = std::fs::read_to_string(ob_core::data_dir().join("selected-agent.txt")).unwrap_or_default();
                    let sel = sel.trim().to_string();
                    let agents = client.get("/api/agents").await.and_then(|v| v.as_array().cloned()).unwrap_or_default();
                    let target = if agents.iter().any(|a| a.get("id").and_then(|i| i.as_str()) == Some(sel.as_str())) { sel }
                        else { agents.first().and_then(|a| a.get("id")).and_then(|i| i.as_str()).unwrap_or("").to_string() };
                    if !target.is_empty() {
                        let _ = client.http.put(format!("{}/api/agents/{target}", client.base))
                            .bearer_auth(&client.token).json(&json!({field: value})).send().await;
                    }
                });
            }
        });
    };
    let sp_shape = spawn_put.clone();
    ui.on_shape_set(move |s| { sp_shape("avatar_shape", s.to_string()); });
    let sp_color = spawn_put.clone();
    ui.on_color_set(move |c| {
        let hex = format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue());
        sp_color("avatar_color", hex);
    });
    let sp_expr = spawn_put.clone();
    ui.on_expr_set(move |e| { sp_expr("avatar_expression", e.to_string()); });
    ui.on_avatar_hue_set(|_| {});
    // TTS test: speak via daemon, play wav with paplay/aplay if present
    {
        let ui_w = ui.as_weak();
        ui.on_tts_test(move || {
            let ui_c = ui_w.clone();
            std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
                if let Ok(rt) = rt {
                    rt.block_on(async move {
                        let client = Client { base: format!("http://127.0.0.1:{}", DEFAULT_PORT), token: Client::load_token(), http: reqwest::Client::new() };
                        let settings = client.get("/api/settings").await.unwrap_or(json!({}));
                        let engine = settings.get("tts_engine").and_then(|v| v.as_str()).unwrap_or("kokoro").to_string();
                        let voice = settings.get("tts_voice").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let resp = client.post_raw_auth("/api/tts/speak", json!({
                            "engine": engine, "voice": voice, "speed": 1.0,
                            "text": "Hello, this is a voice test from OpenBot Alt."
                        })).await;
                        let msg = match resp {
                            Some(bytes) if bytes.len() > 44 => {
                                let path = std::env::temp_dir().join("openbot-tts-test.wav");
                                let _ = std::fs::write(&path, &bytes);
                                let played = std::process::Command::new("paplay").arg(&path).status().map(|s| s.success()).unwrap_or(false)
                                    || std::process::Command::new("aplay").arg(&path).status().map(|s| s.success()).unwrap_or(false);
                                if played { "TTS test played ✓".to_string() } else { format!("TTS wav saved to {} (no player found)", path.display()) }
                            }
                            _ => "TTS test failed — engine/model not ready (see Settings → Text-to-speech)".to_string(),
                        };
                let _ = slint::invoke_from_event_loop(move || {
                            if let Some(u) = ui_c.upgrade() { u.set_status_line(msg.into()); }
                        });
                    });
                }
            });
        });
    }
    ui.on_refresh_models(|id| { spawn_harness_action(&format!("/api/harnesses/{}/models", id), None); });
    ui.on_download_harness(|id| { spawn_harness_action(&format!("/api/harnesses/{id}/download"), Some(json!({}))); });
    ui.on_check_harness(|id| { spawn_harness_action(&format!("/api/harnesses/{id}/check-update"), Some(json!({}))); });
    ui.on_start_tunnel(|mode| { spawn_harness_action("/api/tunnels/cloudflare/start", Some(json!({"mode": mode.to_string()}))); });
    ui.on_stop_tunnel(|| { spawn_harness_action("/api/tunnels/cloudflare/stop", Some(json!({}))); });
    {
        let ui_w = ui.as_weak();
        ui.on_switch_server(move |url| {
            let _ = std::fs::create_dir_all(ob_core::data_dir());
            let _ = std::fs::write(ob_core::data_dir().join("selected-base.txt"), url.as_str());
            if let Some(u) = ui_w.upgrade() { u.set_status_line(format!("Switching to {url} …").into()); }
        });
    }
    {
        let ui_w = ui.as_weak();
        ui.on_rail_new_agent(move || {
            let ui_c = ui_w.clone();
            std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
                if let Ok(rt) = rt {
                    rt.block_on(async move {
                        let client = Client { base: format!("http://127.0.0.1:{}", DEFAULT_PORT), token: Client::load_token(), http: reqwest::Client::new() };
                        let seeded = seeded_profile("agent-new", None, None);
                        let a = json!({"id": "", "name": "Agent", "instructions": "", "harness": "opencode",
                            "model": "", "reasoning_effort": "medium", "workspace": "", "avatar_seed": "agent-new",
                            "avatar_hue": null, "avatar_color": seeded.color, "avatar_shape": seeded.shape,
                            "avatar_expression": seeded.expression, "created_at": 0, "archived": false});
                        let _ = client.post("/api/agents", a).await;
                let _ = slint::invoke_from_event_loop(move || {
                            if let Some(u) = ui_c.upgrade() { u.set_status_line("New agent created (OpenCode, default model)".into()); }
                        });
                    });
                }
            });
        });
    }

    ui.run().expect("slint run");
}

fn derive_mood(messages: &[Value]) -> &'static str {
    let mut latest_failed = false;
    let mut any_running = false; let mut any_pending = false;
    let mut last_done_ts = 0i64;
    for m in messages {
        match m.get("status").and_then(|s| s.as_str()) {
            Some("failed") => latest_failed = true,
            Some("running") => any_running = true,
            Some("pending") => any_pending = true,
            Some("done") => {
                if m.get("role").and_then(|r| r.as_str()) == Some("assistant") {
                    last_done_ts = last_done_ts.max(m.get("ts").and_then(|v| v.as_i64()).unwrap_or(0));
                }
            }
            _ => {}
        }
    }
    let now = chrono::Utc::now().timestamp();
    if latest_failed { "failed" } else if any_running { "working" } else if any_pending { "waiting" }
    else if last_done_ts > 0 && now - last_done_ts < 4 { "responded" } else { "idle" }
}

fn dictation_cmd_file() -> std::path::PathBuf { ob_core::data_dir().join("dictation-cmd.txt") }
fn set_dictation_cmd(on: bool) {
    let _ = std::fs::create_dir_all(ob_core::data_dir());
    let _ = std::fs::write(dictation_cmd_file(), if on { "on" } else { "off" });
}
fn take_dictation_cmd() -> Option<bool> {
    let p = dictation_cmd_file();
    let s = std::fs::read_to_string(&p).ok()?;
    let _ = std::fs::remove_file(&p);
    Some(s.trim() == "on")
}

fn spawn_harness_action(path: &str, body: Option<Value>) {
    let path = path.to_string();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
        if let Ok(rt) = rt {
            rt.block_on(async move {
                let client = Client { base: format!("http://127.0.0.1:{}", DEFAULT_PORT), token: Client::load_token(), http: reqwest::Client::new() };
                if path.contains("/models") { let _ = client.get(&path).await; }
                else if let Some(b) = body { let _ = client.post(&path, b).await; }
            });
        }
    });
}
