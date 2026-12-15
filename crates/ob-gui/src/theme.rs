//! Design tokens — LVGL port of the old `ui/theme.slint` palette.
//! `Pal::new(dark)` mirrors every token (dark default, light alternate);
//! `rs_theme(dark)` builds the crate Theme handed to `Ui` (its native
//! widgets then inherit matching colours).

use rs_lvgl_ui::{Color, Font, Theme};

pub fn rgb(hex: u32) -> Color {
    Color::rgb(((hex >> 16) & 255) as u8, ((hex >> 8) & 255) as u8, (hex & 255) as u8)
}

#[derive(Clone, Copy, Debug)]
pub struct Pal {
    pub dark: bool,
    pub bg_app: Color,
    pub bg_rail: Color,
    pub bg_sidebar: Color,
    pub bg_surface: Color,
    pub bg_card: Color,
    pub bg_input: Color,
    pub bg_hover: Color,
    pub bg_active: Color,
    pub border_subtle: Color,
    pub border_strong: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub text_faint: Color,
    pub accent: Color,
    pub accent_strong: Color,
    pub link: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    pub orange: Color,
    pub user_bubble: Color,
    pub user_label: Color,
    pub white: Color,
    pub black: Color,
}

impl Pal {
    pub fn new(dark: bool) -> Self {
        // Neutral black/grey palette matching the original app (no blue cast).
        if dark {
            Self {
                dark,
                bg_app: rgb(0x0a0a0a), bg_rail: rgb(0x070707), bg_sidebar: rgb(0x101010),
                bg_surface: rgb(0x131313), bg_card: rgb(0x181818), bg_input: rgb(0x1e1e1e),
                bg_hover: rgb(0x262626), bg_active: rgb(0x2e2e2e),
                border_subtle: rgb(0x232323), border_strong: rgb(0x3a3a3a),
                text_primary: rgb(0xf5f5f5), text_secondary: rgb(0xc6c6c6),
                text_muted: rgb(0x9a9a9a), text_faint: rgb(0x707070),
                accent: rgb(0x8b5cf6), accent_strong: rgb(0x7c3aed),
                link: rgb(0x5ea9ff), success: rgb(0x34c98e), warning: rgb(0xf0b429),
                danger: rgb(0xe5484d), orange: rgb(0xf08a24),
                user_bubble: rgb(0x2b4c7e), user_label: rgb(0xc8c8c8),
                white: rgb(0xffffff), black: rgb(0x101014),
            }
        } else {
            Self {
                dark,
                bg_app: rgb(0xf5f5f5), bg_rail: rgb(0xececec), bg_sidebar: rgb(0xffffff),
                bg_surface: rgb(0xffffff), bg_card: rgb(0xffffff), bg_input: rgb(0xececec),
                bg_hover: rgb(0xe2e2e2), bg_active: rgb(0xd8d8d8),
                border_subtle: rgb(0xe0e0e0), border_strong: rgb(0xbdbdbd),
                text_primary: rgb(0x171717), text_secondary: rgb(0x3d3d3d),
                text_muted: rgb(0x6a6a6a), text_faint: rgb(0x9a9a9a),
                accent: rgb(0x8b5cf6), accent_strong: rgb(0x7c3aed),
                link: rgb(0x0284c7), success: rgb(0x15945c), warning: rgb(0xb97d0a),
                danger: rgb(0xd92d20), orange: rgb(0xf08a24),
                user_bubble: rgb(0x2b4c7e), user_label: rgb(0xbcd7ff),
                white: rgb(0xffffff), black: rgb(0x101014),
            }
        }
    }

    pub fn rs_theme(&self) -> Theme {
        let mut t = if self.dark { Theme::dark() } else { Theme::light() };
        t.background = self.bg_app;
        t.surface = self.bg_surface;
        t.text = self.text_primary;
        t.muted = self.text_muted;
        t.accent = self.accent;
        t.danger = self.danger;
        t.body_font = font_at(14, false, Font::montserrat_14());
        t.title_font = font_at(20, true, Font::montserrat_20());
        t
    }

    /// Font helpers (Montserrat sizes enabled in Cargo features).
    pub fn f10(&self) -> Font { font_at(10, false, Font::montserrat_10()) }
    pub fn f12(&self) -> Font { font_at(12, false, Font::montserrat_12()) }
    pub fn f14(&self) -> Font { font_at(14, false, Font::montserrat_14()) }
    pub fn f16(&self) -> Font { font_at(16, false, Font::montserrat_16()) }
    pub fn f18(&self) -> Font { font_at(18, false, Font::montserrat_18()) }
    pub fn f20(&self) -> Font { font_at(20, true, Font::montserrat_20()) }
    pub fn f24(&self) -> Font { font_at(24, true, Font::montserrat_24()) }
    pub fn f28(&self) -> Font { font_at(28, true, Font::montserrat_28()) }
    pub fn f32(&self) -> Font { font_at(32, true, Font::montserrat_32()) }
}


// ---- TTF fonts (TinyTTF + Liberation Sans, SIL OFL — see assets/fonts/) ----
// Created lazily on the UI thread; cached per size/weight. Falls back to
// the vendored Montserrat bitmaps if TinyTTF creation fails.
const FONT_REG: &[u8] = include_bytes!("../assets/fonts/LiberationSans-Regular.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../assets/fonts/LiberationSans-Bold.ttf");

fn ttf_font(size: i32, bold: bool) -> Option<Font> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static TTF_CACHE: RefCell<HashMap<(bool, i32), Font>> = RefCell::new(HashMap::new());
    }
    TTF_CACHE.with(|c| {
        let mut guard = c.borrow_mut();
        if let Some(f) = guard.get(&(bold, size)) {
            return Some(*f);
        }
        let data = if bold { FONT_BOLD } else { FONT_REG };
        let raw = unsafe {
            rs_lvgl_sys::lv_tiny_ttf_create_data(
                data.as_ptr() as *const std::ffi::c_void,
                data.len(),
                size,
            )
        };
        if raw.is_null() {
            return None;
        }
        let f = unsafe { Font::from_raw(raw as *const rs_lvgl_sys::lv_font_t) };
        guard.insert((bold, size), f);
        Some(f)
    })
}

fn font_at(size: i32, bold: bool, fallback: Font) -> Font {
    ttf_font(size, bold).unwrap_or(fallback)
}

pub fn hex_rgb(hex: &str) -> (u8, u8, u8) {
    let h = hex.trim_start_matches('#');
    let v = u64::from_str_radix(if h.len() >= 6 { &h[..6] } else { "0a0a0c" }, 16).unwrap_or(0x0a0a0c);
    (((v >> 16) & 255) as u8, ((v >> 8) & 255) as u8, (v & 255) as u8)
}
pub fn hex_color(hex: &str) -> Color {
    let (r, g, b) = hex_rgb(hex);
    Color::rgb(r, g, b)
}
pub fn mix(hex: &str, other: (u8, u8, u8), t: f64) -> Color {
    let (r, g, b) = hex_rgb(hex);
    let m = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * t).round() as u8;
    Color::rgb(m(r, other.0), m(g, other.1), m(b, other.2))
}
pub fn luminance(hex: &str) -> f64 {
    let (r, g, b) = hex_rgb(hex);
    (0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64) / 255.0
}
