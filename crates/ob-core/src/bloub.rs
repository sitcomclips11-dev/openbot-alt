//! Bloub bot port — the animated agent avatar used by OpenBot.
//!
//! Ported from `@norbert_bodziony/bloub` 0.7.0 (MIT, Jérémy Perret /
//! Norbert Bodziony) — radial-profile silhouettes measured frame-by-frame
//! off the reference video, spherical-gaze capsule eyes, expressions,
//! moods/states/rings from openbot's `bloub-avatar-motion` mapping.
//! The Kotlin app ports the *same numbers* (see `android BloubBot.kt`
//! + docs). Rendering here produces SVG-path strings (Slint `Path`) and
//! point lists (tests / other renderers); the 3D/plush look comes from
//! layered offset gradients + rim shadow drawn by the UI layer.
//!
//! Attribution: Copyright (c) Jérémy Perret, MIT licence (see NOTICE).

use std::collections::HashMap;
use std::sync::OnceLock;

pub const PROFILE_SAMPLES: usize = 64;
pub const TAU: f64 = std::f64::consts::TAU;
pub const EYE_SPLIT: f64 = 15.46;
pub const EYE_W: f64 = 0.186;
pub const EYE_H: f64 = 0.412;
pub const NOTIF_BLUE: &str = "#2496e8";

pub fn clamp(v: f64, lo: f64, hi: f64) -> f64 { v.max(lo).min(hi) }
pub fn lerp(a: f64, b: f64, t: f64) -> f64 { a + (b - a) * t }
pub fn ease_out_cubic(t: f64) -> f64 { 1.0 - (1.0 - t).powi(3) }
pub fn ease_in_out_cubic(t: f64) -> f64 {
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}
pub fn loop_noise(t: f64, period: f64, seed: f64) -> f64 {
    let p = (t / period) * TAU;
    0.55 * (p + seed).sin() + 0.3 * (2.0 * p + seed * 1.7 + 1.1).sin() + 0.15 * (3.0 * p + seed * 2.3 + 2.4).sin()
}

/// Mulberry32 — same PRNG as bloub (deterministic schedules).
pub struct Rng(pub u32);
impl Rng {
    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6D2B79F5);
        let mut a = self.0;
        a = (a ^ (a >> 15)).wrapping_mul(a | 1);
        a ^= a.wrapping_add((a ^ (a >> 7)).wrapping_mul(a | 61));
        ((a ^ (a >> 14)) as f64) / 4294967296.0
    }
}

// ---- measured profiles (bloub profiles.ts, unit = rest radius) ----
const EGG: [f64; 64] = [0.8369,0.8424,0.8497,0.8585,0.8674,0.8775,0.8878,0.8983,0.9089,0.9185,0.9288,0.9374,0.9445,0.9504,0.9543,0.9559,0.9555,0.9519,0.9466,0.9389,0.9302,0.9193,0.9085,0.8969,0.8852,0.8734,0.8625,0.8513,0.8411,0.8325,0.8243,0.8179,0.8137,0.8112,0.8102,0.8128,0.8178,0.8262,0.8374,0.8518,0.8702,0.8922,0.9169,0.9446,0.9741,1.0023,1.0267,1.0433,1.0481,1.0393,1.0216,0.9970,0.9697,0.9418,0.9169,0.8949,0.8760,0.8604,0.8490,0.8394,0.8337,0.8314,0.8305,0.8326];
const HEXAGON_MEAS: [f64; 64] = [0.9210,0.9282,0.9441,0.9706,0.9984,1.0059,0.9896,0.9562,0.9290,0.9124,0.9047,0.9058,0.9157,0.9349,0.9642,0.9873,0.9882,0.9665,0.9336,0.9105,0.8968,0.8918,0.8955,0.9080,0.9293,0.9611,0.9820,0.9812,0.9590,0.9282,0.9089,0.8978,0.8964,0.9026,0.9189,0.9439,0.9778,0.9990,0.9964,0.9713,0.9439,0.9274,0.9196,0.9206,0.9308,0.9502,0.9799,1.0121,1.0226,1.0071,0.9752,0.9510,0.9366,0.9316,0.9351,0.9485,0.9711,1.0026,1.0213,1.0155,0.9863,0.9547,0.9347,0.9232];
const TRIANGLE_MEAS: [f64; 64] = [0.7819,0.8211,0.8747,0.9440,1.0223,1.0960,1.1401,1.1340,1.0808,1.0047,0.9265,0.8603,0.8104,0.7730,0.7450,0.7273,0.7151,0.7118,0.7148,0.7245,0.7427,0.7680,0.8037,0.8518,0.9148,0.9876,1.0583,1.1073,1.1109,1.0667,0.9940,0.9164,0.8482,0.7948,0.7555,0.7261,0.7056,0.6925,0.6859,0.6869,0.6938,0.7084,0.7305,0.7615,0.8040,0.8595,0.9311,1.0092,1.0791,1.1171,1.1054,1.0501,0.9779,0.9050,0.8450,0.7990,0.7656,0.7413,0.7258,0.7160,0.7146,0.7204,0.7330,0.7528];

#[derive(Debug, Clone, PartialEq)]
pub struct Silhouette {
    pub radii: Vec<f64>,
    pub rot: f64,
    pub cx: f64, pub cy: f64,
    pub sx: f64, pub sy: f64,
}
impl Silhouette {
    pub fn circle(r: f64) -> Self { Self { radii: vec![r; PROFILE_SAMPLES], rot: 0.0, cx: 0.0, cy: 0.0, sx: 1.0, sy: 1.0 } }
    pub fn from_radii(radii: Vec<f64>) -> Self { Self { radii, rot: 0.0, cx: 0.0, cy: 0.0, sx: 1.0, sy: 1.0 } }
}

fn angles() -> Vec<f64> { (0..PROFILE_SAMPLES).map(|i| i as f64 / PROFILE_SAMPLES as f64 * TAU).collect() }

pub fn profile_from_polygon(poly: &[(f64, f64)], cx: f64, cy: f64) -> Vec<f64> {
    let ang = angles();
    let mut out = vec![0.0; PROFILE_SAMPLES];
    let n = poly.len();
    for k in 0..PROFILE_SAMPLES {
        let (dx, dy) = (ang[k].cos(), ang[k].sin());
        let mut best = 0.0f64;
        for i in 0..n {
            let a = poly[i]; let b = poly[(i + 1) % n];
            let (ex, ey) = (b.0 - a.0, b.1 - a.1);
            let den = dx * ey - dy * ex;
            if den.abs() < 1e-9 { continue; }
            let (px, py) = (a.0 - cx, a.1 - cy);
            let t = (px * ey - py * ex) / den;
            let u = (px * dy - py * dx) / den;
            if t > best && (0.0..=1.0).contains(&u) { best = t; }
        }
        out[k] = best;
    }
    out
}

pub fn hull_of_circles(x1: f64, y1: f64, r1: f64, x2: f64, y2: f64, r2v: f64, steps: usize) -> Vec<(f64, f64)> {
    let (dx, dy) = (x2 - x1, y2 - y1);
    let dist = (dx * dx + dy * dy).sqrt().max(1e-6);
    let base = dy.atan2(dx);
    let spread = (((r1 - r2v) / dist).clamp(-1.0, 1.0)).acos();
    let mut pts = Vec::new();
    for i in 0..=(steps / 2) {
        let a = base + spread + ((TAU - 2.0 * spread) * i as f64) / (steps as f64 / 2.0);
        pts.push((x1 + a.cos() * r1, y1 + a.sin() * r1));
    }
    for i in 0..=(steps / 2) {
        let a = base - spread + ((2.0 * spread) * i as f64) / (steps as f64 / 2.0);
        pts.push((x2 + a.cos() * r2v, y2 + a.sin() * r2v));
    }
    pts
}

pub fn union_of_circles(circles: &[(f64, f64, f64)]) -> Vec<f64> {
    let ang = angles();
    let mut out = vec![0.0; PROFILE_SAMPLES];
    for i in 0..PROFILE_SAMPLES {
        let (dx, dy) = (ang[i].cos(), ang[i].sin());
        let mut best = 0.0f64;
        for &(cx, cy, r) in circles {
            let b = dx * cx + dy * cy;
            let disc = b * b - (cx * cx + cy * cy - r * r);
            if disc < 0.0 { continue; }
            let t = b + disc.sqrt();
            if t > best { best = t; }
        }
        out[i] = best;
    }
    out
}

pub fn superellipse_profile(n: f64) -> Vec<f64> {
    angles().iter().map(|a| {
        let c = (a.cos()).abs().powf(n);
        let s = (a.sin()).abs().powf(n);
        (c + s).powf(-1.0 / n)
    }).collect()
}

fn rounded_polygon(verts: &[(f64, f64)], rc: f64, arc_steps: usize) -> Vec<(f64, f64)> {
    let n = verts.len();
    let mut out = Vec::new();
    let normal = |a: (f64, f64), b: (f64, f64)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        (-dx / len).atan2(dy / len)
    };
    for i in 0..n {
        let prev = verts[(i + n - 1) % n]; let cur = verts[i]; let next = verts[(i + 1) % n];
        let a0 = normal(prev, cur); let a1 = normal(cur, next);
        let mut d = a1 - a0;
        while d > std::f64::consts::PI { d -= TAU; }
        while d < -std::f64::consts::PI { d += TAU; }
        for k in 0..=arc_steps {
            let a = a0 + d * k as f64 / arc_steps as f64;
            out.push((cur.0 + a.cos() * rc, cur.1 + a.sin() * rc));
        }
    }
    out
}

pub fn regular_polygon_profile(sides: usize, radius: f64, rc: f64, rotation_deg: f64) -> Vec<f64> {
    let rot = rotation_deg * std::f64::consts::PI / 180.0;
    let verts: Vec<(f64, f64)> = (0..sides).map(|i| {
        let a = rot + i as f64 / sides as f64 * TAU;
        (a.cos() * (radius - rc), a.sin() * (radius - rc))
    }).collect();
    profile_from_polygon(&rounded_polygon(&verts, rc, 10), 0.0, 0.0)
}

fn normalize(mut radii: Vec<f64>, max: f64) -> Vec<f64> {
    let peak = radii.iter().cloned().fold(0.0f64, f64::max);
    if peak <= 0.0 { return radii; }
    let k = max / peak;
    for r in &mut radii { *r *= k; }
    radii
}

fn rectangle(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<f64> {
    profile_from_polygon(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)], 0.0, 0.0)
}
fn hem(n: usize, demi: f64, y: f64, r: f64, releve: f64) -> Vec<(f64, f64, f64)> {
    (0..n).map(|i| {
        let t = if n > 1 { i as f64 / (n - 1) as f64 * 2.0 - 1.0 } else { 0.0 };
        (t * demi, y - releve * t * t, r)
    }).collect()
}
fn union_profiles(list: &[Vec<f64>]) -> Vec<f64> {
    (0..PROFILE_SAMPLES).map(|i| list.iter().map(|p| p[i]).fold(0.0f64, f64::max)).collect()
}

/// All 14 customizer shapes (`cercle … poulpe`), generated exactly as bloub skins.ts.
pub fn shapes() -> &'static HashMap<&'static str, Vec<f64>> {
    static MAP: OnceLock<HashMap<&'static str, Vec<f64>>> = OnceLock::new();
    MAP.get_or_init(|| {
        let ang = angles();
        let pebble = normalize(ang.iter().map(|a| 1.0 + 0.075 * (2.0 * a + 0.5).cos() + 0.035 * (3.0 * a + 2.1).cos()).collect(), 1.02);
        let cloud = normalize(union_of_circles(&[(-0.44, 0.2, 0.54), (0.46, 0.2, 0.5), (0.02, 0.3, 0.6), (-0.24, -0.3, 0.48), (0.3, -0.24, 0.44)]), 1.02);
        let droplet = normalize(profile_from_polygon(&hull_of_circles(0.0, 0.28, 0.66, 0.0, -0.96, 0.05, 96), 0.0, 0.0), 1.04);
        let ghost = normalize(union_profiles(&[union_of_circles(&[(0.0, -0.12, 0.8)]), rectangle(-0.8, -0.12, 0.8, 0.62), union_of_circles(&hem(3, 0.54, 0.66, 0.27, 0.0))]), 1.1);
        let jelly_poly: Vec<(f64, f64)> = (0..=40).map(|i| {
            let a = std::f64::consts::PI + i as f64 / 40.0 * std::f64::consts::PI;
            (a.cos() * 0.9, a.sin() * 0.86 + 0.18)
        }).collect();
        let jellyfish = normalize(union_profiles(&[profile_from_polygon(&jelly_poly, 0.0, 0.0), rectangle(-0.9, 0.0, 0.9, 0.3), union_of_circles(&hem(6, 0.72, 0.38, 0.17, 0.08))]), 1.1);
        let octopus = normalize(union_profiles(&[union_of_circles(&[(0.0, -0.18, 0.78)]), rectangle(-0.66, -0.1, 0.66, 0.5), union_of_circles(&hem(4, 0.78, 0.6, 0.22, 0.16))]), 1.1);
        let capsule = profile_from_polygon(&hull_of_circles(-0.42, 0.0, 0.62, 0.42, 0.0, 0.62, 96), 0.0, 0.0);
        let mut m: HashMap<&'static str, Vec<f64>> = HashMap::new();
        m.insert("cercle", vec![1.0; PROFILE_SAMPLES]);
        m.insert("galet", pebble);
        m.insert("squircle", normalize(superellipse_profile(4.2), 1.15));
        m.insert("capsule", capsule);
        m.insert("triangle", regular_polygon_profile(3, 1.12, 0.34, -90.0));
        m.insert("hexagone", regular_polygon_profile(6, 1.04, 0.26, 0.0));
        m.insert("nuage", cloud);
        m.insert("goutte", droplet);
        m.insert("carre", regular_polygon_profile(4, 1.2, 0.24, 45.0));
        m.insert("losange", regular_polygon_profile(4, 1.14, 0.3, -90.0));
        m.insert("pentagone", regular_polygon_profile(5, 1.08, 0.28, -90.0));
        m.insert("fantome", ghost);
        m.insert("meduse", jellyfish);
        m.insert("poulpe", octopus);
        m
    })
}

pub const SHAPE_IDS: [&str; 14] = ["cercle","galet","squircle","capsule","triangle","hexagone","nuage","goutte","carre","losange","pentagone","fantome","meduse","poulpe"];
pub const COLORS: [(&str, &str); 12] = [
    ("encre", "#0a0a0c"), ("brun", "#8b5e3c"), ("rouge", "#e8483f"), ("orange", "#f08a24"),
    ("ambre", "#f0b429"), ("vert", "#3ecf8e"), ("turquoise", "#2fbfa0"), ("bleu", "#3b93f0"),
    ("violet", "#8b5cf6"), ("rose", "#e152b0"), ("gris", "#a3a3a3"), ("creme", "#f1efe9"),
];
pub fn color_hex(id: &str) -> &'static str {
    COLORS.iter().find(|(n, _)| *n == id).map(|(_, h)| *h).unwrap_or("#0a0a0c")
}

/// OpenBot seeded profile (bloub-avatar.ts): shape/expression/color from seed hash.
pub struct SeededProfile { pub shape: String, pub expression: String, pub color: String }
fn stable_index(seed: &str, n: usize) -> usize {
    // FNV-1a — openbot uses its own stable hash; exact seed->look mapping is
    // cosmetic, determinism per-agent is what matters (documented divergence).
    let mut h: u64 = 0xcbf29ce484222325;
    for b in seed.bytes() { h ^= b as u64; h = h.wrapping_mul(0x100000001b3); }
    (h % n.max(1) as u64) as usize
}
pub const EXPRESSION_IDS: [&str; 16] = ["neutre","attentif","surpris","excite","heureux","hilare","colere","triste","effraye","mefiant","confus","curieux","fier","timide","blase","somnolent"];
const SEEDED_SHAPES: [&str; 11] = ["cercle","galet","squircle","capsule","triangle","hexagone","nuage","goutte","carre","losange","pentagone"];
const AUTOMATIC_COLORS: [&str; 8] = ["rouge","orange","ambre","vert","turquoise","bleu","violet","rose"];
const HUE_COLORS: [(i32, &str); 10] = [(0,"#e8483f"),(30,"#f08a24"),(55,"#f0b429"),(100,"#8ece34"),(150,"#3ecf8e"),(185,"#2fbfa0"),(215,"#3b93f0"),(245,"#5d67ee"),(280,"#8b5cf6"),(320,"#e152b0")];

pub fn seeded_profile(seed: &str, hue: Option<i32>, color: Option<&str>) -> SeededProfile {
    let mut shape = SEEDED_SHAPES[stable_index(&format!("{seed}:shape"), SEEDED_SHAPES.len())].to_string();
    if shape == "goutte" {
        let repl: Vec<&str> = SEEDED_SHAPES.iter().cloned().filter(|s| *s != "goutte").collect();
        shape = repl[stable_index(&format!("{seed}:shape:replacement"), repl.len())].to_string();
    }
    let expression = EXPRESSION_IDS[stable_index(&format!("{seed}:expression"), EXPRESSION_IDS.len())].to_string();
    let col = match (color, hue) {
        (Some(c), _) => c.to_string(),
        (None, Some(h)) => HUE_COLORS.iter().find(|(hh, _)| *hh == h).map(|(_, hex)| hex.to_string())
            .unwrap_or_else(|| color_hex(AUTOMATIC_COLORS[stable_index(&format!("{seed}:color"), AUTOMATIC_COLORS.len())]).to_string()),
        (None, None) => color_hex(AUTOMATIC_COLORS[stable_index(&format!("{seed}:color"), AUTOMATIC_COLORS.len())]).to_string(),
    };
    SeededProfile { shape, expression, color: col }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EyeCfg { pub w: f64, pub h: f64, pub open: f64, pub tilt: f64 }
impl EyeCfg { pub const fn new(w: f64, h: f64) -> Self { Self { w, h, open: 1.0, tilt: 0.0 } } }
fn pair(w: f64, h: f64) -> [EyeCfg; 2] { [EyeCfg::new(w, h), EyeCfg::new(w, h)] }
fn pair_tilt(w: f64, h: f64, tilt: f64, open: f64) -> [EyeCfg; 2] {
    [EyeCfg { w, h, open, tilt }, EyeCfg { w, h, open, tilt: -tilt }]
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gaze { pub yaw: f64, pub pitch: f64, pub roll: f64 }
pub const REST_GAZE: Gaze = Gaze { yaw: 28.49, pitch: 28.62, roll: -13.0 };

#[derive(Debug, Clone)]
pub struct Expression { pub id: &'static str, pub gaze: Gaze, pub split: f64, pub eyes: [EyeCfg; 2] }

pub fn expression(id: &str) -> Expression {
    let pair_m = |w: f64, h: f64| pair(w, h);
    match id {
        "attentif" => Expression { id: "attentif", gaze: Gaze { yaw: 4.0, pitch: 5.0, roll: -4.0 }, split: 16.0, eyes: pair_m(0.21, 0.44) },
        "surpris" => Expression { id: "surpris", gaze: Gaze { yaw: 3.0, pitch: -3.0, roll: 0.0 }, split: 19.0, eyes: pair_m(0.45, 0.47) },
        "excite" => Expression { id: "excite", gaze: Gaze { yaw: 6.0, pitch: -14.0, roll: 0.0 }, split: 19.5, eyes: pair_tilt(0.4, 0.56, -10.0, 1.0) },
        "heureux" => Expression { id: "heureux", gaze: Gaze { yaw: 5.0, pitch: 9.0, roll: 0.0 }, split: 17.0, eyes: pair_tilt(0.27, 0.17, 14.0, 1.0) },
        "hilare" => Expression { id: "hilare", gaze: Gaze { yaw: 4.0, pitch: 14.0, roll: 0.0 }, split: 18.0, eyes: pair_tilt(0.34, 0.13, 20.0, 1.0) },
        "colere" => Expression { id: "colere", gaze: Gaze { yaw: 3.0, pitch: 7.0, roll: 0.0 }, split: 17.0, eyes: pair_tilt(0.34, 0.15, 30.0, 1.0) },
        "triste" => Expression { id: "triste", gaze: Gaze { yaw: 3.0, pitch: -13.0, roll: 0.0 }, split: 16.0, eyes: pair_tilt(0.22, 0.4, -28.0, 1.0) },
        "effraye" => Expression { id: "effraye", gaze: Gaze { yaw: 2.0, pitch: -20.0, roll: 0.0 }, split: 20.5, eyes: pair_m(0.4, 0.6) },
        "mefiant" => Expression { id: "mefiant", gaze: Gaze { yaw: 12.0, pitch: 6.0, roll: -6.0 }, split: 16.0, eyes: [EyeCfg::new(0.21, 0.4), EyeCfg::new(0.22, 0.15)] },
        "confus" => Expression { id: "confus", gaze: Gaze { yaw: -14.0, pitch: 3.0, roll: 8.0 }, split: 16.5, eyes: [EyeCfg { w: 0.2, h: 0.44, open: 1.0, tilt: -18.0 }, EyeCfg { w: 0.28, h: 0.17, open: 1.0, tilt: 14.0 }] },
        "curieux" => Expression { id: "curieux", gaze: Gaze { yaw: 16.0, pitch: -9.0, roll: -15.0 }, split: 16.5, eyes: [EyeCfg { w: 0.24, h: 0.46, open: 1.0, tilt: -8.0 }, EyeCfg { w: 0.2, h: 0.38, open: 1.0, tilt: -8.0 }] },
        "fier" => Expression { id: "fier", gaze: Gaze { yaw: 5.0, pitch: 17.0, roll: 0.0 }, split: 17.0, eyes: pair_tilt(0.3, 0.15, 18.0, 1.0) },
        "timide" => Expression { id: "timide", gaze: Gaze { yaw: -19.0, pitch: -14.0, roll: -7.0 }, split: 14.0, eyes: pair_m(0.17, 0.3) },
        "blase" => Expression { id: "blase", gaze: Gaze { yaw: -22.0, pitch: 2.0, roll: 0.0 }, split: 16.0, eyes: pair_m(0.3, 0.12) },
        "somnolent" => Expression { id: "somnolent", gaze: Gaze { yaw: 6.0, pitch: -9.0, roll: -3.0 }, split: 16.0, eyes: pair_tilt(0.2, 0.42, 0.0, 0.42) },
        _ => Expression { id: "neutre", gaze: REST_GAZE, split: EYE_SPLIT, eyes: pair(EYE_W, EYE_H) },
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pose {
    pub sil: Silhouette,
    pub off_x: f64, pub off_y: f64,
    pub gaze: Gaze,
    pub split: f64,
    pub eyes: [EyeCfg; 2],
    pub eye_alpha: f64,
    pub body_alpha: f64,
    pub dots: Vec<(f64, f64, f64, f64)>, // x,y,r,opacity (unit radius)
    pub notif: Option<(f64, f64, f64, f64)>, // x,y,r,notch
    pub rings: usize, // 0..3 working/conecting ring arcs
}
impl Pose {
    pub fn base(sil: Silhouette) -> Self {
        Self { sil, off_x: 0.0, off_y: 0.0, gaze: REST_GAZE, split: EYE_SPLIT, eyes: pair(EYE_W, EYE_H), eye_alpha: 1.0, body_alpha: 1.0, dots: vec![], notif: None, rings: 0 }
    }
}

pub fn dot_pulse(t: f64, index: f64) -> f64 {
    let p = (((t - index * 0.5) / 1.5) % 1.0 + 1.0) % 1.0;
    let k = if p < 0.5 { 0.5 - 0.5 * (p * TAU).cos() } else { 0.0 };
    clamp(k * 2.0, 0.0, 1.0)
}

/// Core states (bloub states.ts): idle/thinking/wink/wide/notify/sleep/alert/exclaim/swirl.
pub fn state_pose(state: &str, t: f64, base_shape: &str, expr: &Expression) -> Pose {
    match state {
        "thinking" => {
            const DOT_X: [f64; 3] = [-0.557, -0.013, 0.532];
            const DOT_R: f64 = 0.165; const DOT_PEAK: f64 = 1.25;
            let mid = dot_pulse(t, 1.0);
            let emerge = 0.3 + 0.7 * ease_out_cubic(clamp(t / 0.3, 0.0, 1.0));
            let mut sil = Silhouette::circle(DOT_R * (1.0 + (DOT_PEAK - 1.0) * mid));
            sil.cx = DOT_X[1];
            let mut p = Pose::base(sil);
            p.eye_alpha = 0.0;
            for i in [0usize, 2] {
                let k = dot_pulse(t, i as f64);
                p.dots.push((DOT_X[i] * emerge, 0.0, DOT_R * (1.0 + (DOT_PEAK - 1.0) * k), 0.55 + 0.45 * k));
            }
            p
        }
        "wink" => {
            let mut p = Pose::base(base_sil(base_shape));
            p.gaze = Gaze { yaw: -5.37, pitch: 4.55, roll: 6.7 }; p.split = 16.25;
            p.eyes = [EyeCfg::new(0.236, 0.464), EyeCfg::new(0.447, 0.089)];
            p
        }
        "wide" => {
            let mut p = Pose::base(base_sil(base_shape));
            p.gaze = Gaze { yaw: 6.92, pitch: -21.96, roll: 11.6 }; p.split = 18.43;
            p.eyes = pair(0.356, 0.875);
            p
        }
        "notify" => {
            let p_ = clamp(t / 0.45, 0.0, 1.0);
            let pop = 1.0 + (1.14 - 1.0) * (p_ * std::f64::consts::PI).sin() * (1.0 - p_ * 0.35);
            let r = 0.15 * if p_ < 1.0 { pop } else { 1.0 };
            let a = (-42.0f64).to_radians();
            let mut p = Pose::base(base_sil(base_shape));
            p.gaze = Gaze { yaw: -21.94, pitch: -5.82, roll: -12.2 }; p.split = 18.89;
            p.eyes = pair(0.505, 0.498);
            p.notif = Some((a.cos() * 1.003, a.sin() * 1.003, r, r + 0.054));
            p
        }
        "sleep" => {
            let mut sil = Silhouette::circle(0.1585);
            sil.cy = 0.11 + (t * (TAU / 0.6)).sin() * 0.19;
            let mut p = Pose::base(sil); p.eye_alpha = 0.0; p
        }
        "egg" => {
            let mut p = Pose::base(Silhouette::from_radii(EGG.to_vec()));
            p.gaze = Gaze { yaw: 19.97, pitch: 26.01, roll: -17.1 }; p.split = 11.07; p.eyes = pair(0.164, 0.385); p
        }
        "hexagon" => {
            let mut p = Pose::base(Silhouette::from_radii(HEXAGON_MEAS.to_vec()));
            p.gaze = Gaze { yaw: 23.11, pitch: 24.42, roll: -13.3 }; p.split = 13.37; p.eyes = pair(0.177, 0.411); p
        }
        "alert" | "exclaim" => {
            // upright "!" bar: hull of (0,-0.505,r.132)-(0,0.130,r.075), centre y=-0.1875
            let radii = profile_from_polygon(&hull_of_circles(0.0, -0.505, 0.132, 0.0, 0.13, 0.075, 96), 0.0, -0.1875);
            let mut sil = Silhouette::from_radii(radii); sil.cy = -0.1875;
            let mut p = Pose::base(sil); p.eye_alpha = 0.0;
            p.dots.push((-0.012, 0.526, 0.113, 1.0));
            p
        }
        "swirl" => {
            let mut p = Pose::base(base_sil(base_shape));
            p.gaze = expr.gaze; p.split = expr.split; p.eyes = expr.eyes; p.rings = 3;
            p
        }
        "listening" => {
            // Extension (not in bloub): eyes wide + body scales with level in UI layer.
            let mut p = Pose::base(base_sil(base_shape));
            p.gaze = Gaze { yaw: 0.0, pitch: -6.0, roll: 0.0 }; p.split = 17.0; p.eyes = pair(0.24, 0.52);
            p
        }
        _ => { // idle — baseBody + baseFace (expression replaces rest face)
            let mut p = Pose::base(base_sil(base_shape));
            p.gaze = expr.gaze; p.split = expr.split; p.eyes = expr.eyes;
            p
        }
    }
}

pub fn base_sil(shape: &str) -> Silhouette {
    shapes().get(shape).map(|r| Silhouette::from_radii(r.clone())).unwrap_or_else(|| Silhouette::circle(1.0))
}
pub fn measured_sil(name: &str) -> Option<Silhouette> {
    match name {
        "egg" => Some(Silhouette::from_radii(EGG.to_vec())),
        "hexagon" => Some(Silhouette::from_radii(HEXAGON_MEAS.to_vec())),
        "triangle" => Some(Silhouette::from_radii(TRIANGLE_MEAS.to_vec())),
        _ => None,
    }
}

pub fn blend_sil(a: &Silhouette, b: &Silhouette, t: f64) -> Silhouette {
    let radii = a.radii.iter().zip(&b.radii).map(|(x, y)| lerp(*x, *y, t)).collect();
    let mut drot = b.rot - a.rot;
    while drot > std::f64::consts::PI { drot -= TAU; }
    while drot < -std::f64::consts::PI { drot += TAU; }
    Silhouette { radii, rot: a.rot + drot * t, cx: lerp(a.cx, b.cx, t), cy: lerp(a.cy, b.cy, t), sx: lerp(a.sx, b.sx, t), sy: lerp(a.sy, b.sy, t) }
}

pub fn to_points(s: &Silhouette, scale: f64) -> Vec<(f64, f64)> {
    let ang = angles();
    let (cr, sr) = (s.rot.cos(), s.rot.sin());
    (0..PROFILE_SAMPLES).map(|i| {
        let r = s.radii[i];
        let (x, y) = (r * ang[i].cos(), r * ang[i].sin());
        let (rx, ry) = (x * cr - y * sr, x * sr + y * cr);
        ((rx * s.sx + s.cx) * scale, (ry * s.sy + s.cy) * scale)
    }).collect()
}

/// Catmull-Rom closed path (bloub closedPath, tension 1/6) as SVG string.
pub fn closed_path(pts: &[(f64, f64)]) -> String {
    let n = pts.len();
    if n < 3 { return String::new(); }
    let r2 = |v: f64| format!("{:.2}", (v * 100.0).round() / 100.0);
    let mut d = format!("M{} {}", r2(pts[0].0), r2(pts[0].1));
    for i in 0..n {
        let p0 = pts[(i + n - 1) % n]; let p1 = pts[i]; let p2 = pts[(i + 1) % n]; let p3 = pts[(i + 2) % n];
        let tension = 1.0 / 6.0;
        let (c1x, c1y) = (p1.0 + (p2.0 - p0.0) * tension, p1.1 + (p2.1 - p0.1) * tension);
        let (c2x, c2y) = (p2.0 - (p3.0 - p1.0) * tension, p2.1 - (p3.1 - p1.1) * tension);
        d.push_str(&format!("C{} {} {} {} {} {} ", r2(c1x), r2(c1y), r2(c2x), r2(c2y), r2(p2.0), r2(p2.1)));
    }
    d.push('Z');
    d
}

#[derive(Debug, Clone, Copy)]
pub struct EyePose { pub x: f64, pub y: f64, pub a: f64, pub b: f64, pub c: f64, pub d: f64, pub depth: f64 }

fn spin(u: [f64; 3], v: [f64; 3], deg: f64) -> ([f64; 3], [f64; 3]) {
    let a = deg.to_radians(); let (c, s) = (a.cos(), a.sin());
    ([u[0] * c + v[0] * s, u[1] * c + v[1] * s, u[2] * c + v[2] * s],
     [v[0] * c - u[0] * s, v[1] * c - u[1] * s, v[2] * c - u[2] * s])
}

/// Spherical gaze -> eye poses in unit-radius space (bloub face.ts eyePoses).
pub fn eye_poses(gaze: Gaze, split: f64) -> [EyePose; 2] {
    let mut f = [0.0, 0.0, 1.0]; let mut right = [1.0, 0.0, 0.0]; let mut down = [0.0, 1.0, 0.0];
    let (f1, r1) = spin(f, right, gaze.yaw); f = f1; right = r1;
    let (d1, f2) = spin(down, f, gaze.pitch); down = d1; f = f2;
    let (r2, d2) = spin(right, down, gaze.roll); right = r2; down = d2;
    [-1.0, 1.0].map(|side| {
        let (ef, er) = spin(f, right, split * side);
        EyePose { x: ef[0], y: ef[1], a: er[0], b: er[1], c: down[0], d: down[1], depth: ef[2] }
    })
}

#[derive(Debug, Clone, Copy)]
pub struct Liveliness { pub d_yaw: f64, pub d_pitch: f64, pub d_roll: f64, pub lid: f64, pub drift_x: f64, pub drift_y: f64, pub breath: f64 }

pub fn liveliness(t: f64, wander: f64, blink: bool, float: bool) -> Liveliness {
    // Deterministic blink schedule (mulberry32 0x5eed), 1.9–4.6s gaps, 18% doubles.
    let lid = if blink {
        let mut rng = Rng(0x5EED);
        let mut start = 1.4f64;
        let mut v = 1.0f64;
        while start < t + 0.2 {
            let k = (t - start) / 0.18;
            if (0.0..=1.0).contains(&k) { v = if k < 0.45 { 1.0 - k / 0.45 } else { (k - 0.45) / 0.55 }; break; }
            start += 1.9 + rng.next() * 2.7;
            if rng.next() < 0.18 {
                let k2 = (t - start) / 0.18;
                if (0.0..=1.0).contains(&k2) { v = if k2 < 0.45 { 1.0 - k2 / 0.45 } else { (k2 - 0.45) / 0.55 }; break; }
                start += 0.24;
            }
            if start > t + 1.0 { break; }
        }
        v
    } else { 1.0 };
    Liveliness {
        d_yaw: (loop_noise(t, 11.3, 0.4) * 5.5 + loop_noise(t, 3.7, 2.1) * 1.6) * wander,
        d_pitch: (loop_noise(t, 9.1, 1.3) * 4.2 + loop_noise(t, 4.3, 0.7) * 1.3) * wander,
        d_roll: loop_noise(t, 13.7, 3.2) * 2.2 * wander,
        lid,
        drift_x: if float { loop_noise(t, 7.9, 1.9) * 0.006 } else { 0.0 },
        drift_y: if float { loop_noise(t, 5.3, 0.3) * 0.007 } else { 0.0 },
        breath: if float { 1.0 + ((t / 3.4) * TAU).sin() * 0.005 } else { 1.0 },
    }
}

pub fn blink_scale(lid: f64) -> f64 { 0.06 + 0.94 * clamp(lid, 0.0, 1.0) }

/// OpenBot mood mapping (bloub-avatar-motion.ts).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mood { Idle, Working, Waiting, Failed, Responded, Connecting, Asleep, Listening }
impl Mood {
    pub fn presentation(&self) -> (&'static str, Option<&'static str>, bool, f64) {
        match self {
            Mood::Idle => ("idle", None, false, 0.0),
            Mood::Working => ("idle", Some("attentif"), true, 0.03),
            Mood::Waiting => ("idle", Some("curieux"), false, 0.0),
            Mood::Failed => ("idle", Some("triste"), false, 0.0),
            Mood::Responded => ("idle", Some("heureux"), false, 0.0),
            Mood::Connecting => ("swirl", Some("attentif"), true, 0.0),
            Mood::Asleep => ("idle", Some("somnolent"), false, 0.0),
            Mood::Listening => ("listening", Some("attentif"), true, 0.015),
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s {
            "working" => Mood::Working, "waiting" => Mood::Waiting, "failed" => Mood::Failed,
            "responded" => Mood::Responded, "connecting" => Mood::Connecting,
            "asleep" => Mood::Asleep, "listening" => Mood::Listening, _ => Mood::Idle,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shapes_have_64_samples() {
        for (id, r) in shapes() { assert_eq!(r.len(), 64, "{id}"); assert!(r.iter().all(|v| *v > 0.0), "{id}"); }
    }
    #[test]
    fn path_is_closed() {
        let pts = to_points(&Silhouette::circle(100.0), 1.0);
        let p = closed_path(&pts);
        assert!(p.starts_with('M') && p.ends_with('Z'));
    }
    #[test]
    fn seeded_is_deterministic() {
        let a = seeded_profile("agent-1", None, None);
        let b = seeded_profile("agent-1", None, None);
        assert_eq!((a.shape.clone(), a.expression.clone(), a.color.clone()), (b.shape, b.expression, b.color));
        assert_ne!(a.shape, "goutte");
    }
    #[test]
    fn eye_poses_symmetric_rest() {
        let [l, r] = eye_poses(REST_GAZE, EYE_SPLIT);
        assert!(l.depth > 0.0 && r.depth > 0.0);
        assert!(l.y.abs() < 1.0 && r.x > l.x);
    }
}
