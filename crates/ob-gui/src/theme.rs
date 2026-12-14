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
        if dark {
            Self {
                dark,
                bg_app: rgb(0x0d0d11), bg_rail: rgb(0x09090d), bg_sidebar: rgb(0x121218),
                bg_surface: rgb(0x16161d), bg_card: rgb(0x1b1b23), bg_input: rgb(0x1f1f28),
                bg_hover: rgb(0x23232e), bg_active: rgb(0x2a2a36),
                border_subtle: rgb(0x26262e), border_strong: rgb(0x3a3a46),
                text_primary: rgb(0xf2f2f5), text_secondary: rgb(0xc9c9d4),
                text_muted: rgb(0x9a9aa6), text_faint: rgb(0x6d6d7a),
                accent: rgb(0x8b5cf6), accent_strong: rgb(0x7c3aed),
                link: rgb(0x7dd3fc), success: rgb(0x3ecf8e), warning: rgb(0xf0b429),
                danger: rgb(0xe5484d), orange: rgb(0xf08a24),
                user_bubble: rgb(0x2b4c7e), user_label: rgb(0xbcd7ff),
                white: rgb(0xffffff), black: rgb(0x101014),
            }
        } else {
            Self {
                dark,
                bg_app: rgb(0xf4f4f7), bg_rail: rgb(0xececf1), bg_sidebar: rgb(0xffffff),
                bg_surface: rgb(0xffffff), bg_card: rgb(0xffffff), bg_input: rgb(0xececf1),
                bg_hover: rgb(0xe4e4ec), bg_active: rgb(0xd9d9e6),
                border_subtle: rgb(0xdcdce4), border_strong: rgb(0xb9b9c6),
                text_primary: rgb(0x17171c), text_secondary: rgb(0x3d3d47),
                text_muted: rgb(0x6a6a76), text_faint: rgb(0x9a9aa6),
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
        t.body_font = Font::montserrat_14();
        t.title_font = Font::montserrat_20();
        t
    }

    /// Font helpers (Montserrat sizes enabled in Cargo features).
    pub fn f10(&self) -> Font { Font::montserrat_10() }
    pub fn f12(&self) -> Font { Font::montserrat_12() }
    pub fn f14(&self) -> Font { Font::montserrat_14() }
    pub fn f16(&self) -> Font { Font::montserrat_16() }
    pub fn f18(&self) -> Font { Font::montserrat_18() }
    pub fn f20(&self) -> Font { Font::montserrat_20() }
    pub fn f24(&self) -> Font { Font::montserrat_24() }
    pub fn f28(&self) -> Font { Font::montserrat_28() }
    pub fn f32(&self) -> Font { Font::montserrat_32() }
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
