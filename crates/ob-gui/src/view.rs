//! View tree: rail + sidebar + chat frame + composer (pages in pages.rs,
//! settings in settings.rs, notch/dock/dialogs as overlay). Port of the
//! Slint layout in app.slint, section by section.

use crate::bot::{bot_canvas, icon, mini_bot, scope_frame, seat_layers};
use crate::state::{greeting_at, Gui, GuiAction};
use crate::theme::Pal;
use crate::worker::truncate_chars;
use ob_core::bloub::Mood;
use rs_lvgl_ui::*;
use serde_json::Value;


/// Stable key for dynamic list rows (Key::Named is &'static-only).
pub fn dyn_key(s: &str) -> Key {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    Key::Id(h)
}

/// LVGL Montserrat lacks dingbat/symbol glyphs (▸ ✓ ★ ...): map the common
/// ones to ASCII for display so agent text doesn't show tofu boxes.
/// Letters (incl. Latin-1/CJK) pass through untouched (may still tofu in
/// this font, but copy/speak keep the original text).
pub fn display_text(s: &str) -> String {
    // strip ANSI escape sequences (old stored CLI output may contain them)
    let mut clean = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) { break; }
                }
            }
            continue;
        }
        clean.push(ch);
    }
    let mut out = String::with_capacity(clean.len());
    for ch in clean.chars() {
        let c = ch as u32;
        match ch {
            '\u{00b7}' => out.push('\u{2022}'), // middle dot -> bullet (covered by Montserrat)
            '\u{25b8}' | '\u{203a}' | '\u{00bb}' | '\u{25b6}' => out.push('>'),
            '\u{2713}' | '\u{2714}' => out.push_str("ok"),
            '\u{2192}' => out.push_str("->"),
            '\u{2190}' => out.push_str("<-"),
            '\u{2605}' | '\u{2606}' | '\u{2726}' | '\u{2728}' => out.push('*'),
            '\u{25cf}' | '\u{25cb}' | '\u{2022}' => out.push('\u{2022}'),
            _ if (0x2000..=0x2bff).contains(&c) && c != 0x2022 => {}
            _ if (0x2190..=0x21ff).contains(&c) => out.push('-'),
            _ => out.push(ch),
        }
    }
    out
}

/// Prettify a model id for display like the original: strip provider prefix,
/// split on '-', capitalize each token ("opencode/big-pickle" -> "Big Pickle").
pub fn pretty_model(id: &str) -> String {
    let bare = id.rsplit('/').next().unwrap_or(id);
    bare.split('-')
        .map(|w| {
            let mut cs = w.chars();
            match cs.next() {
                Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
                None => String::new(),
            }
        })
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------- shared helpers ----------

pub fn txt(s: impl Into<String>, font: Font, color: Color) -> View<GuiAction> {
    label(s.into()).font(font).text_color(color).scrollable(false).clickable(false)
}

pub fn txt_wrap(s: impl Into<String>, width: i16, font: Font, color: Color) -> View<GuiAction> {
    label(s.into())
        .font(font)
        .text_color(color)
        .width(px(width))
        .text_overflow(TextOverflow::Wrap)
        .scrollable(false)
        .clickable(false)
}

pub fn txt_ellipsis(s: impl Into<String>, width: i16, font: Font, color: Color) -> View<GuiAction> {
    label(s.into())
        .font(font)
        .text_color(color)
        .width(px(width))
        .text_overflow(TextOverflow::Ellipsis)
        .scrollable(false)
        .clickable(false)
}

pub fn divider(p: &Pal) -> View<GuiAction> {
    container()
        .width(percent(100))
        .height(px(1))
        .background(p.border_subtle)
        .scrollable(false)
        .clickable(false)
}

pub fn dot(color: Color, size: i16) -> View<GuiAction> {
    container()
        .width(px(size))
        .height(px(size))
        .radius(size / 2)
        .background(color)
        .scrollable(false)
        .clickable(false)
}

pub fn mood_color(mood: &str, p: &Pal) -> Color {
    match mood {
        "working" => p.success,
        "failed" => p.danger,
        "waiting" => p.warning,
        "listening" => p.accent,
        "responded" => p.link,
        _ => p.text_faint,
    }
}

pub fn icon_btn(
    name: &str,
    glyph_size: u16,
    bx: i16,
    fg: Color,
    bg: Option<Color>,
    active_bg: Option<Color>,
    action: GuiAction,
    key: &'static str,
    p: &Pal,
) -> View<GuiAction> {
    let mut v = row([icon(name, glyph_size, fg)])
        .key(Key::Named(key))
        .width(px(bx))
        .height(px(bx))
        .radius(10)
        .justify_content(FlexAlign::Center)
        .align_items(ItemAlign::Center)
        .scrollable(false)
        .on_click(action)
        .state_style(State::HOVERED, style().background(p.bg_hover))
        .state_style(State::PRESSED, style().background(p.bg_active));
    if let Some(c) = active_bg.or(bg) {
        v = v.background(c);
    }
    v
}

pub fn round_btn(name: &str, glyph: u16, fg: Color, bg: Color, action: GuiAction, key: &'static str) -> View<GuiAction> {
    row([icon(name, glyph, fg)])
        .key(Key::Named(key))
        .width(px(42))
        .height(px(42))
        .radius(21)
        .background(bg)
        .justify_content(FlexAlign::Center)
        .align_items(ItemAlign::Center)
        .scrollable(false)
        .on_click(action)
}

#[allow(clippy::too_many_arguments)]
pub fn action_btn(
    label: &str,
    icon_name: Option<&str>,
    primary: bool,
    danger: bool,
    enabled: bool,
    action: GuiAction,
    key: &'static str,
    p: &Pal,
) -> View<GuiAction> {
    let (bg, fg) = if danger {
        (p.danger, p.white)
    } else if primary {
        (p.accent, p.white)
    } else {
        (p.bg_hover, p.text_secondary)
    };
    let mut children: Vec<View<GuiAction>> = Vec::new();
    if let Some(ic) = icon_name {
        children.push(icon(ic, 15, fg));
    }
    children.push(txt(label.to_string(), p.f12(), fg).clickable(false));
    row(children)
        .key(Key::Named(key))
        .height(px(34))
        .padding_left(13)
        .padding_right(13)
        .gap(6)
        .radius(10)
        .background(bg)
        .justify_content(FlexAlign::Center)
        .align_items(ItemAlign::Center)
        .scrollable(false)
        .disabled(!enabled)
        .on_click(action)
}

pub fn chip(label: &str, dot_color: Color, p: &Pal) -> View<GuiAction> {
    row([dot(dot_color, 7), txt(label.to_string(), p.f10(), p.text_secondary)])
        .height(px(20))
        .padding_left(8)
        .padding_right(8)
        .gap(5)
        .radius(10)
        .background(p.bg_hover)
        .align_items(ItemAlign::Center)
        .scrollable(false)
        .clickable(false)
}

pub fn card(children: Vec<View<GuiAction>>, p: &Pal) -> View<GuiAction> {
    column(children)
        .width(percent(100))
        .background(p.bg_card)
        .border(p.border_subtle, 1)
        .radius(16)
        .padding(16)
        .gap(12)
        .scrollable(false)
}

pub fn set_row(label: &str, desc: &str, control: View<GuiAction>, p: &Pal) -> View<GuiAction> {
    row([
        column([
            txt(label.to_string(), p.f14(), p.text_primary),
            rs_lvgl_ui::label(desc.to_string())
                .font(p.f12())
                .text_color(p.text_muted)
                .width(percent(100))
                .text_overflow(TextOverflow::Wrap)
                .scrollable(false)
                .clickable(false),
        ])
        .grow(1)
        .gap(2)
        .scrollable(false),
        control,
    ])
    .width(percent(100))
    .gap(16)
    .align_items(ItemAlign::Center)
    .scrollable(false)
}

pub fn segmented(options: &[&str], active: usize, actions: &[GuiAction], width: i16, p: &Pal) -> View<GuiAction> {
    let cells: Vec<View<GuiAction>> = options
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let on = i == active;
            row([txt(o.to_string(), p.f10(), if on { p.white } else { p.text_secondary })])
                .grow(1)
                .height(px(32))
                .radius(9)
                .background(if on { p.accent } else { p.bg_input })
                .justify_content(FlexAlign::Center)
                .align_items(ItemAlign::Center)
                .scrollable(false)
                .on_click(actions[i].clone())
        })
        .collect();
    row(cells)
        .width(px(width))
        .height(px(40))
        .padding(4)
        .gap(4)
        .radius(12)
        .background(p.bg_input)
        .scrollable(false)
}

pub fn input_field(
    text: &str,
    placeholder: &str,
    height: i16,
    key: &'static str,
    on_change: impl Fn(String) -> GuiAction + 'static,
    p: &Pal,
) -> View<GuiAction> {
    textarea(text.to_string())
        .key(Key::Named(key))
        .placeholder(placeholder.to_string())
        .height(px(height))
        .background(p.bg_input)
        .border(p.border_subtle, 1)
        .radius(10)
        .padding_left(10)
        .padding_right(10)
        .padding_top(8)
        .font(p.f14())
        .text_color(p.text_primary)
        .on_text_changed(move |t| on_change(t.to_string()))
}

pub fn toggle_row(label: &str, desc: &str, key: &'static str, value: bool, p: &Pal) -> View<GuiAction> {
    set_row(
        label,
        desc,
        typed::switch(binding(value, move |v: bool| GuiAction::SettingsSetBool(key, v)))
            .key(dyn_key(label))
            .into_view()
            .native_part_state_style(NativePart::Indicator, State::CHECKED, style().background(p.accent)),
        p,
    )
}


// ---------- root ----------

pub fn root_view(g: &Gui) -> View<GuiAction> {
    let p = g.pal();
    let mut left: Vec<View<GuiAction>> = vec![rail_view(g, &p)];
    if g.sidebar_open && (g.page == "chat" || g.page == "threads" || g.page == "settings") {
        left.push(sidebar_view(g, &p));
    }
    let main: View<GuiAction> = match g.page {
        "settings" => crate::settings::settings_page(g, &p),
        "workflows" => crate::pages::workflows_page(g, &p),
        "threads" => crate::pages::threads_page(g, &p),
        "usage" => crate::pages::usage_page(g, &p),
        "files" => crate::pages::files_page(g, &p),
        _ => chat_page(g, &p),
    };
    left.push(main);
    row(left)
        .width(percent(100))
        .height(percent(100))
        .background(p.bg_app)
        .scrollable(false)
}

// ---------- rail ----------

fn rail_view(g: &Gui, p: &Pal) -> View<GuiAction> {
    let nav = |glyph: &str, page: &'static str, key: &'static str, g: &Gui, p: &Pal| {
        let active = g.page == page;
        icon_btn(
            glyph, 20, 40,
            if active { p.text_primary } else { p.text_muted },
            None,
            if active { Some(p.bg_active) } else { None },
            GuiAction::Navigate(page),
            key,
            p,
        )
    };
    let count = g.agents.len();
    let mut badge_children: Vec<View<GuiAction>> = vec![icon_btn(
        "flare", 20, 40, p.text_muted, None,
        if g.page == "usage" { Some(p.bg_active) } else { None },
        GuiAction::Navigate("usage"), "nav-flare", p,
    )];
    if count > 0 {
        badge_children.push(
            container()
                .floating(true)
                .align(Align::BottomRight)
                .offset(-1, -1)
                .width(px(18))
                .height(px(16))
                .radius(8)
                .background(p.accent)
                .border(p.bg_rail, 2)
                .scrollable(false)
                .clickable(false)
                .child(
                    txt(count.to_string(), p.f10(), p.white)
                        .width(px(18))
                        .text_align(TextAlign::Center),
                ),
        );
    }
    column([
        container()
            .width(px(40))
            .height(px(40))
            .radius(12)
            .background(p.accent)
            .scrollable(false)
            .on_click(GuiAction::Navigate("chat"))
            .child(
                row([mini_bot(&g.sel_shape, &g.sel_expr, &g.sel_color, 28, &g.bot_style())])
                    .width(px(40))
                    .height(px(40))
                    .justify_content(FlexAlign::Center)
                    .align_items(ItemAlign::Center)
                    .scrollable(false)
                    .clickable(false),
            ),
        nav("hub", "workflows", "nav-workflows", g, p),
        nav("chat", "threads", "nav-threads", g, p),
        nav("monitoring", "usage", "nav-usage", g, p),
        nav("folder", "files", "nav-files", g, p),
        icon_btn(
            "more_horiz", 20, 40, p.text_muted, None,
            if g.rail_more_open { Some(p.bg_active) } else { None },
            GuiAction::RailMoreToggle, "nav-more", p,
        ),
        container().grow(1).scrollable(false).clickable(false),
        container()
            .width(px(40))
            .height(px(40))
            .scrollable(false)
            .clickable(false)
            .children(badge_children),
        icon_btn(
            "storefront", 20, 40, p.text_muted, None, None,
            GuiAction::OpenSettingsSection("providers"), "nav-store", p,
        ),
        icon_btn(
            "help", 20, 40, p.text_muted, None,
            if g.help_open { Some(p.bg_active) } else { None },
            GuiAction::HelpToggle, "nav-help", p,
        ),
        icon_btn(
            "settings", 20, 40,
            if g.page == "settings" { p.text_primary } else { p.text_muted },
            None,
            if g.page == "settings" { Some(p.bg_active) } else { None },
            GuiAction::OpenSettings, "nav-settings", p,
        ),
        icon_btn(
            "computer", 20, 40, p.black,
            Some(p.orange), Some(p.orange),
            GuiAction::OpenSettingsSection("network"), "nav-computer", p,
        ),
    ])
    .width(px(52))
    .height(percent(100))
    .background(p.bg_rail)
    .border(p.border_subtle, 1)
    .padding(6)
    .gap(4)
    .align_items(ItemAlign::Center)
    .scrollable(false)
}

// ---------- sidebar ----------

fn sidebar_view(g: &Gui, p: &Pal) -> View<GuiAction> {
    let q = g.agent_query.to_lowercase();
    let mood_of = |aid: &str| -> String {
        g.seats.iter().find(|s| s.id == aid).map(|s| s.mood.clone()).unwrap_or_else(|| "idle".into())
    };
    let filtered: Vec<&Value> = g
        .agents
        .iter()
        .filter(|a| {
            let aid = a.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let name_l = a.get("name").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
            let mood = mood_of(aid);
            (q.is_empty() || name_l.contains(&q))
                && (g.agents_tab != "unread" || matches!(mood.as_str(), "waiting" | "failed" | "working"))
        })
        .collect();

    let agent_rows: Vec<View<GuiAction>> = filtered
        .iter()
        .map(|a| {
            let aid = a.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let harness = a.get("harness").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let model = a.get("model").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let color = a.get("avatar_color").and_then(|v| v.as_str()).unwrap_or("#3b93f0").to_string();
            let shape = a.get("avatar_shape").and_then(|v| v.as_str()).unwrap_or("cercle").to_string();
            let expr = a.get("avatar_expression").and_then(|v| v.as_str()).unwrap_or("neutre").to_string();
            let mood = mood_of(&aid);
            let seat = g.seats.iter().find(|s| s.id == aid);
            let first_line = seat
                .map(|s| s.last_text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").to_string())
                .unwrap_or_default();
            let preview = if first_line.is_empty() {
                if seat.is_some() {
                    "No messages yet".to_string()
                } else {
                    let m = if model.is_empty() { "default model".to_string() } else { model.clone() };
                    format!("{harness} \u{2022} {m}")
                }
            } else {
                truncate_chars(&display_text(&first_line), 44)
            };
            let date_txt = seat
                .and_then(|st| if st.last_ts > 0 { Some(st.last_ts) } else { None })
                .map(|ts| {
                    chrono::DateTime::from_timestamp(ts, 0)
                        .map(|dt| {
                            let local = dt.with_timezone(&chrono::Local);
                            if local.format("%Y-%m-%d").to_string() == chrono::Local::now().format("%Y-%m-%d").to_string() {
                                local.format("%H:%M").to_string()
                            } else {
                                local.format("%d %b").to_string()
                            }
                        })
                        .unwrap_or_default()
                })
                .unwrap_or_default();
            let selected = g.selected_id == aid;
            let hovered = g.hover_agent.as_deref() == Some(aid.as_str());
            let layers = seat_layers(&shape, &expr, &color, Mood::Idle, 2.0, &g.bot_style());
            let mut row_children: Vec<View<GuiAction>> = Vec::new();
            if selected {
                row_children.push(container().width(px(3)).height(px(30)).radius(2).background(p.accent).scrollable(false).clickable(false));
            }
            row_children.push(
                container()
                    .width(px(32))
                    .height(px(32))
                    .radius(16)
                    .background(crate::theme::hex_color(&color))
                    .scrollable(false)
                    .clickable(false)
                    .child(bot_canvas(&layers, 32)),
            );
            row_children.push(
                column([
                    txt_ellipsis(name.clone(), 168, p.f14(), p.text_primary),
                    txt_ellipsis(preview, 168, p.f12(), p.text_muted),
                ])
                .grow(1)
                .gap(1)
                .scrollable(false)
                .clickable(false),
            );
            if !date_txt.is_empty() {
                row_children.push(txt(date_txt, p.f10(), p.text_faint));
            }
            if hovered || selected {
                row_children.push(icon_btn(
                    "delete", 16, 30, p.danger, None, None,
                    GuiAction::AgentDeleted(aid.clone()), "del-agent", p,
                ));
            }
            row(row_children)
                .key(dyn_key(&format!("agent-{aid}")))
                .width(percent(100))
                .height(px(52))
                .padding(8)
                .gap(10)
                .radius(12)
                .background(p.bg_active)
                .border(p.border_subtle, 1)
                .align_items(ItemAlign::Center)
                .scrollable(false)
                .on_click(GuiAction::AgentSelected(aid.clone()))
                .on_event(move |e| match e {
                    Event::HoverOver => Some(GuiAction::AgentHover(aid.clone())),
                    Event::HoverLeave => Some(GuiAction::AgentUnhover),
                    _ => None,
                })
                .hidden(false)
                .opacity(if selected { 255 } else { 255 })
                .style_patch_bg(if selected { p.bg_active } else { p.bg_sidebar })
        })
        .collect();

    let mut agents_col_children: Vec<View<GuiAction>> = agent_rows;
    if filtered.is_empty() {
        let msg = if !g.agent_query.is_empty() || g.agents_tab != "all" {
            "No agents match the current filter."
        } else {
            "No agents yet - create one below."
        };
        agents_col_children.push(txt_wrap(msg.to_string(), 240, p.f12(), p.text_faint));
    }

    let harness_rows: Vec<View<GuiAction>> = g
        .harnesses
        .iter()
        .map(|h| {
            let hid = h.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let hname = h.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let installed = h.get("installed").and_then(|v| v.as_bool()).unwrap_or(false);
            let version = h.get("version").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let latest = h.get("latest_version").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let update = h.get("update_available").and_then(|v| v.as_bool()).unwrap_or(false);
            let active = hid == g.sel_harness;
            let installable = h.get("installable").and_then(|v| v.as_bool()).unwrap_or(false);
            let mut cells: Vec<View<GuiAction>> = vec![
                dot(if installed { p.success } else { p.text_faint }, 8),
                txt_ellipsis(hname, 86, p.f12(), if active { p.text_primary } else { p.text_secondary }),
                txt_ellipsis(if installed { version } else { "not installed".into() }, 72, p.f12(), p.text_faint).height(px(15)),
            ];
            if update {
                cells.push(icon("update", 13, p.warning));
                cells.push(txt(latest, p.f10(), p.warning));
            }
            if active {
                cells.push(icon("check_circle", 15, p.accent));
            }
            cells.push(icon_btn("list", 15, 26, p.link, None, None, GuiAction::HarnessRefresh(hid.clone()), "h-refresh", p));
            cells.push(
                icon_btn("download", 15, 26, if update { p.warning } else { p.text_secondary }, None, None, GuiAction::HarnessDownload(hid.clone()), "h-download", p)
                    .disabled(!installable),
            );
            cells.push(icon_btn("refresh", 15, 26, p.text_faint, None, None, GuiAction::HarnessCheck(hid.clone()), "h-check", p));
            row(cells)
                .key(dyn_key(&format!("harness-{hid}")))
                .width(percent(100))
                .height(px(34))
                .padding_left(8)
                .padding_right(4)
                .gap(6)
                .radius(8)
                .background(if active { p.bg_hover } else { p.bg_sidebar })
                .align_items(ItemAlign::Center)
                .scrollable(false)
                .on_click(GuiAction::HarnessPicked(hid.clone()))
        })
        .collect();

    // servers (computers)
    let servers = server_list(g);
    let server_rows: Vec<View<GuiAction>> = servers
        .iter()
        .map(|(label, url, active, kind)| {
            let mut cells: Vec<View<GuiAction>> = vec![
                icon(kind, 18, if *active { p.orange } else { p.text_muted }),
                column([
                    txt_ellipsis(label.clone(), 190, p.f12(), p.text_secondary).height(px(15)),
                    txt_ellipsis(url.clone(), 190, p.f10(), p.text_faint).height(px(13)),
                ])
                .gap(0)
                .scrollable(false)
                .clickable(false),
                container().grow(1).scrollable(false).clickable(false),
            ];
            if *active {
                cells.push(icon("check_circle", 16, p.orange));
            }
            row(cells)
                .key(dyn_key(&format!("server-{url}")))
                .width(percent(100))
                .height(px(46))
                .padding(8)
                .gap(9)
                .radius(10)
                .background(if *active { p.bg_active } else { p.bg_sidebar })
                .align_items(ItemAlign::Center)
                .scrollable(false)
                .on_click(GuiAction::ServerPicked(url.clone()))
        })
        .collect();

    let model_rows: Vec<View<GuiAction>> = g
        .models
        .iter()
        .map(|m| {
            let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let is_free = m.get("is_free").and_then(|v| v.as_bool()).unwrap_or(false);
            let selected = mid == g.sel_model;
            let mut cells: Vec<View<GuiAction>> = vec![
                icon("bolt", 13, p.warning),
                txt_ellipsis(pretty_model(&mid), 170, p.f12(), if selected { p.text_primary } else { p.text_secondary }).height(px(15)),
            ];
            if selected {
                cells.push(icon("check_circle", 13, p.accent));
            }
            if is_free {
                cells.push(txt("free", p.f10(), p.success));
            }
            row(cells)
                .key(dyn_key(&format!("model-{mid}")))
                .width(percent(100))
                .height(px(23))
                .padding_left(4)
                .padding_right(4)
                .gap(6)
                .radius(6)
                .background(if selected { p.bg_hover } else { p.bg_sidebar })
                .align_items(ItemAlign::Center)
                .scrollable(false)
                .on_click(GuiAction::ModelRowPicked(mid.clone()))
        })
        .collect();
    let mut models_col: Vec<View<GuiAction>> = model_rows;
    if g.models.is_empty() {
        models_col.push(txt_wrap("No live models yet - pick a provider's list icon.".to_string(), 240, p.f12(), p.text_faint));
    }

    let tab_btn = |label: &str, tab: &'static str, w: i16, g: &Gui, p: &Pal| {
        let on = g.agents_tab == tab;
        column([
            txt(label.to_string(), p.f12(), if on { p.text_primary } else { p.text_muted }),
            container().width(px(w)).height(px(2)).background(if on { p.accent } else { p.bg_sidebar }).scrollable(false).clickable(false),
        ])
        .gap(3)
        .align_items(ItemAlign::Center)
        .scrollable(false)
        .on_click(GuiAction::AgentsTab(tab))
    };

    let mut sb_children: Vec<View<GuiAction>> = vec![
        // search + new
        row([
            row([
                icon("search", 15, p.text_muted),
                input_field(&g.agent_query, "Search", 36, "agent-search", GuiAction::AgentQuery, p).grow(1),
                if g.agent_query.is_empty() {
                    icon_btn("filter_list", 14, 26, p.text_faint, None, None,
                        GuiAction::AgentsTab(if g.agents_tab == "all" { "unread" } else { "all" }), "agent-filter", p)
                } else {
                    icon_btn("close", 13, 26, p.text_muted, None, None, GuiAction::AgentQuery(String::new()), "agent-clear", p)
                },
            ])
            .grow(1)
            .height(px(36))
            .background(p.bg_input)
            .radius(10)
            .padding_left(10)
            .padding_right(4)
            .gap(6)
            .align_items(ItemAlign::Center)
            .scrollable(false),
            container()
                .width(px(36))
                .height(px(36))
                .radius(18)
                .background(p.text_primary)
                .scrollable(false)
                .on_click(GuiAction::NewAgentOpen)
                .child(row([icon("add", 18, p.bg_app)]).width(px(36)).height(px(36)).justify_content(FlexAlign::Center).align_items(ItemAlign::Center).scrollable(false).clickable(false)),
        ])
        .width(percent(100))
        .gap(8)
        .scrollable(false),
        // All/Unread tabs + clear
        row([
            tab_btn("All", "all", 30, g, p),
            tab_btn("Unread", "unread", 52, g, p),
            container().grow(1).scrollable(false).clickable(false),
            icon_btn("tune", 16, 26, p.text_muted, None, None, GuiAction::ClearAgentFilter, "agent-tune", p),
        ])
        .gap(14)
        .align_items(ItemAlign::Center)
        .scrollable(false),
        // daemon status
        row([
            dot(if g.daemon_ok { p.success } else { p.danger }, 7),
            txt_ellipsis(g.status_line.clone(), 236, p.f10(), p.text_muted).height(px(15)),
        ])
        .gap(6)
        .align_items(ItemAlign::Center)
        .scrollable(false),
        // agent list
        column(agents_col_children)
            .height(px(104))
            .width(percent(100))
            .gap(4)
            .justify_content(FlexAlign::Start)
            .scrollable(true),
        // new agent
        row([icon("add", 15, p.link), txt("New agent", p.f12(), p.text_secondary)])
            .width(percent(100))
            .height(px(36))
            .radius(10)
            .border(p.border_strong, 1)
            .justify_content(FlexAlign::Center)
            .align_items(ItemAlign::Center)
            .gap(6)
            .scrollable(false)
            .on_click(GuiAction::NewAgentOpen),
        section_label("dns", "PROVIDERS", p),
        column(harness_rows)
            .height(px(138))
            .width(percent(100))
            .gap(2)
            .justify_content(FlexAlign::Start)
            .scrollable(true),
        section_label("computer", "COMPUTERS", p),
    ];
    sb_children.extend(server_rows);
    sb_children.push(
        row([icon("add", 14, p.link), txt("Add / pair a computer", p.f12(), p.text_muted)])
            .width(percent(100))
            .height(px(34))
            .radius(10)
            .justify_content(FlexAlign::Center)
            .align_items(ItemAlign::Center)
            .gap(6)
            .scrollable(false)
            .on_click(GuiAction::OpenSettingsSection("network")),
    );
    sb_children.push(
        row([
            section_label("psychology", "LIVE MODELS", p),
            container().grow(1).scrollable(false).clickable(false),
            chip(&g.models.len().to_string(), p.text_faint, p),
        ])
        .align_items(ItemAlign::Center)
        .scrollable(false),
    );
    sb_children.push(
        column(models_col)
            .height(px(84))
            .width(percent(100))
            .gap(1)
            .justify_content(FlexAlign::Start)
            .scrollable(true),
    );
    column(sb_children)
    .width(px(292))
    .height(percent(100))
    .background(p.bg_sidebar)
    .border(p.border_subtle, 1)
    .padding(14)
    .gap(10)
    .justify_content(FlexAlign::Start)
    .scrollable(true)
}

pub fn section_label(icon_name: &str, label: &str, p: &Pal) -> View<GuiAction> {
    row([icon(icon_name, 14, p.text_faint), txt(label.to_string(), p.f10(), p.text_faint)])
        .gap(6)
        .align_items(ItemAlign::Center)
        .scrollable(false)
        .clickable(false)
}

pub fn harness_ver_line(g: &Gui) -> String {
    if let Some(h) = g.harnesses.iter().find(|h| h.get("id").and_then(|v| v.as_str()) == Some(g.sel_harness.as_str())) {
        let v = h.get("version").and_then(|x| x.as_str()).unwrap_or("");
        let src = h.get("source").and_then(|x| x.as_str()).unwrap_or("");
        if !v.is_empty() {
            return format!("{v} ({src})");
        }
    }
    if g.sel_model.is_empty() { "harness default model".into() } else { "current model".into() }
}

pub fn server_list(g: &Gui) -> Vec<(String, String, bool, &'static str)> {
    let local = format!("http://127.0.0.1:{}", ob_core::protocol::DEFAULT_PORT);
    let mut v: Vec<(String, String, bool, &'static str)> = vec![(
        "This computer".into(), local.clone(), g.base == local || g.base.is_empty(), "computer",
    )];
    if !g.cf_url.is_empty() {
        v.push(("Cloudflare \u{2022} bot.yellod.dpdns.org".into(), g.cf_url.clone(), g.base == g.cf_url, "cloud"));
    }
    if !g.ts_url.is_empty() {
        let lbl = if g.ts_connected { "Tailscale (your tailnet)" } else { "Tailscale" };
        v.push((lbl.into(), g.ts_url.clone(), g.base == g.ts_url, "shield"));
    }
    v
}

// ---------- chat page ----------

fn chat_page(g: &Gui, p: &Pal) -> View<GuiAction> {
    let mut col_children: Vec<View<GuiAction>> = vec![chat_header(g, p)];
    if g.pair_open {
        col_children.push(pair_strip(g, p));
    }
    col_children.push(crate::pages::messages_view(g, p));
    col_children.push(composer_view(g, p));
    column(col_children)
        .grow(1)
        .height(percent(100))
        .background(p.bg_app)
        .scrollable(false)
}

fn chat_header(g: &Gui, p: &Pal) -> View<GuiAction> {
    let model_text = if g.sel_model.is_empty() {
        if g.sel_harness.is_empty() { "Default model".to_string() } else { format!("{} default", g.sel_harness) }
    } else {
        pretty_model(&g.sel_model)
    };
    let conn_text = if g.cf_running {
        "Cloudflare - online".to_string()
    } else if !g.cf_url.is_empty() {
        format!("Cloudflare - {}", g.domain)
    } else if g.ts_connected {
        "Tailscale - private".to_string()
    } else {
        "Local only".to_string()
    };
    let bot_click = bot_canvas(&g.bot_layers, 44)
        .on_click(GuiAction::BotClicked);
    column([
        row([
            bot_click,
            column([
                txt(
                    if g.sel_name.is_empty() { "No agent selected".into() } else { g.sel_name.clone() },
                    p.f16(), p.text_primary,
                ),
                row([
                    dot(mood_color(&g.mood, p), 7),
                    txt(g.mood.clone(), p.f12(), p.text_muted),
                ])
                .gap(6)
                .align_items(ItemAlign::Center)
                .scrollable(false)
                .clickable(false),
            ])
            .gap(1)
            .scrollable(false)
            .clickable(false),
            container().grow(1).scrollable(false).clickable(false),
            // model selector chip
            row([
                icon("bolt", 14, p.accent),
                txt(model_text, p.f12(), p.text_primary),
                icon("chevron_down", 14, p.text_faint),
            ])
            .height(px(30))
            .padding_left(10)
            .padding_right(8)
            .gap(6)
            .radius(15)
            .background(p.bg_card)
            .border(p.border_subtle, 1)
            .align_items(ItemAlign::Center)
            .scrollable(false)
            .on_click(GuiAction::ModelMenuToggle),
            icon_btn("keep", 16, 32, if g.pinned { p.accent } else { p.text_muted }, None, if g.pinned { Some(p.bg_active) } else { None }, GuiAction::PinToggle, "hdr-pin", p),
            icon_btn("dock_to_right", 16, 32, if g.sidebar_open { p.text_secondary } else { p.text_faint }, None, if g.sidebar_open { Some(p.bg_active) } else { None }, GuiAction::SidebarToggle, "hdr-layout", p),
            row([icon(if g.cf_running || !g.cf_url.is_empty() { "cloud_done" } else { "cloud_off" }, 15, if g.cf_running { p.success } else { p.text_muted })])
            .width(px(30))
            .height(px(30))
            .radius(15)
            .background(p.bg_card)
            .border(p.border_subtle, 1)
            .justify_content(FlexAlign::Center)
            .align_items(ItemAlign::Center)
            .scrollable(false)
            .on_click(GuiAction::OpenSettingsSection("network")),
            action_btn("Pair device", Some("qr_code_scanner"), false, false, true, GuiAction::PairToggle, "hdr-pair", p),
        ])
        .width(percent(100))
        .padding_left(16)
        .padding_right(16)
        .gap(12)
        .align_items(ItemAlign::Center)
        .height(px(59))
        .scrollable(false),
        divider(p),
    ])
    .height(px(60))
    .width(percent(100))
    .background(p.bg_surface)
    .scrollable(false)
}

fn pair_strip(g: &Gui, p: &Pal) -> View<GuiAction> {
    let qr_cell: View<GuiAction> = if g.pair_payload.is_empty() {
        row([icon("qr_code_scanner", 30, p.text_faint)])
            .width(px(84)).height(px(84)).radius(10).background(p.white)
            .justify_content(FlexAlign::Center).align_items(ItemAlign::Center).scrollable(false).clickable(false)
    } else {
        container()
            .width(px(84)).height(px(84)).radius(10).background(p.white)
            .scrollable(false).clickable(false)
            .child(
                qrcode(QrCode::new(g.pair_payload.clone().into_bytes(), 74))
                    .width(px(74)).height(px(74))
                    .scrollable(false).clickable(false),
            )
    };
    column([
        row([
            qr_cell,
            column([
                txt("Pair a phone or another device", p.f14(), p.text_primary),
                txt(g.tunnel_url.clone(), p.f12(), p.text_muted),
                txt_wrap(
                    "Scan the QR in the mobile app or enter the code - valid 5 minutes, Bearer token never leaves the device.".to_string(),
                    380, p.f12(), p.text_faint,
                ),
            ])
            .gap(2)
            .scrollable(false)
            .clickable(false),
            container().grow(1).scrollable(false).clickable(false),
            column([
                txt("PAIRING CODE", p.f10(), p.text_faint),
                txt(if g.pair_code.is_empty() { "------".into() } else { g.pair_code.clone() }, p.f24(), p.warning),
            ])
            .gap(2)
            .align_items(ItemAlign::Center)
            .scrollable(false)
            .clickable(false),
            action_btn("New code", Some("refresh"), false, false, true, GuiAction::PairNewCode, "pair-new", p),
            icon_btn("close", 17, 34, p.text_muted, None, None, GuiAction::PairClose, "pair-close", p),
        ])
        .padding_left(16)
        .padding_right(16)
        .padding_top(12)
        .padding_bottom(12)
        .gap(16)
        .align_items(ItemAlign::Center)
        .height(px(107))
        .scrollable(false),
        divider(p),
    ])
    .height(px(108))
    .width(percent(100))
    .background(p.bg_card)
    .scrollable(false)
}

fn composer_view(g: &Gui, p: &Pal) -> View<GuiAction> {
    let mut parts: Vec<View<GuiAction>> = Vec::new();
    if g.dict_listening {
        let dot_on = (g.bot_t_quant * 2.0) as u64 % 2 == 0;
        parts.push(
            row([
                row([
                    dot(if dot_on { crate::theme::rgb(0xff334b) } else { crate::theme::rgb(0x7a2436) }, 10),
                    txt("Listening...", p.f12(), p.text_primary),
                ])
                .gap(8)
                .align_items(ItemAlign::Center)
                .scrollable(false)
                .clickable(false),
                canvas(scope_frame(&g.scope, g.scope_t, 420, 36))
                    .width(px(420)).height(px(36))
                    .scrollable(false).clickable(false),
                row([icon("close", 15, p.text_secondary)])
                    .width(px(34)).height(px(34)).radius(17)
                    .border(p.border_strong, 1)
                    .justify_content(FlexAlign::Center).align_items(ItemAlign::Center)
                    .scrollable(false)
                    .on_click(GuiAction::DictStop(false)),
                row([icon("arrow_upward", 17, p.white)])
                    .width(px(36)).height(px(36)).radius(18).background(p.accent)
                    .justify_content(FlexAlign::Center).align_items(ItemAlign::Center)
                    .scrollable(false)
                    .on_click(GuiAction::DictStop(true)),
            ])
            .height(px(56))
            .padding(10)
            .gap(12)
            .radius(28)
            .background(p.bg_card)
            .border(p.border_strong, 1)
            .align_items(ItemAlign::Center)
            .scrollable(false),
        );
        if !g.dict_partial.is_empty() {
            parts.push(
                txt_wrap(g.dict_partial.clone(), 700, p.f12(), p.text_secondary)
                    .width(percent(100))
                    .text_align(TextAlign::Center),
            );
        }
    }
    let placeholder = if g.sel_name.is_empty() {
        "Message your agent...".to_string()
    } else {
        format!("Message {}...", g.sel_name)
    };
    let composer = textarea(g.draft.clone())
        .key(Key::Named("composer"))
        .placeholder(placeholder)
        .grow(1)
        .height(px(42))
        .background(p.bg_card)
        .border(p.bg_card, 0)
        .radius(0)
        .padding_left(6)
        .padding_top(10)
        .font(p.f14())
        .text_color(p.text_primary)
        .on_text_changed(|t| GuiAction::DraftChanged(t.to_string()))
        .on_key(|k| GuiAction::ComposerKey(k))
        .on_event(|e| match e {
            Event::Ready => Some(GuiAction::SendMessage),
            _ => None,
        });
    parts.push(
        row([
            round_btn("attach_file", 18, p.text_secondary, p.bg_hover, GuiAction::AttachFile, "comp-attach"),
            composer,
            round_btn(
                "graphic_eq", 19,
                if g.voice_on { p.white } else { p.text_secondary },
                if g.voice_on { p.accent } else { p.bg_hover },
                GuiAction::VoiceRepliesToggle, "comp-voice",
            ),
            round_btn(
                "mic", 19, p.white,
                if g.dict_listening { p.danger } else { p.bg_hover },
                GuiAction::MicToggle, "comp-mic",
            ),
            round_btn("arrow_upward", 19, p.bg_app, p.text_primary, GuiAction::SendMessage, "comp-send"),
        ])
        .height(px(58))
        .padding(8)
        .gap(8)
        .radius(18)
        .background(p.bg_card)
        .border(p.border_subtle, 1)
        .align_items(ItemAlign::Center)
        .width(percent(100))
        .scrollable(false),
    );
    column(parts)
        .width(percent(100))
        .padding_left(16)
        .padding_right(16)
        .padding_bottom(12)
        .padding_top(4)
        .gap(6)
        .scrollable(false)
}

// ---------- overlay: notch, dock, popovers, new-agent dialog ----------

pub fn overlay_view(g: &Gui) -> Option<View<GuiAction>> {
    let p = g.pal();
    let mut kids: Vec<View<GuiAction>> = Vec::new();
    if let Some(n) = notch_view(g, &p) {
        kids.push(n);
    }
    if g.set_bool("dock_visible", true) {
        kids.push(dock_view(g, &p));
    }
    if g.model_menu_open {
        kids.push(model_menu_view(g, &p));
    }
    if g.rail_more_open {
        kids.push(more_popover(g, &p));
    }
    if g.help_open {
        kids.push(help_popover(g, &p));
    }
    if g.na_open {
        kids.push(new_agent_dialog(g, &p));
    }
    if kids.is_empty() {
        return None;
    }
    Some(
        container()
            .width(percent(100))
            .height(percent(100))
            .clickable(false)
            .scrollable(false)
            .children(kids),
    )
}

fn notch_view(g: &Gui, p: &Pal) -> Option<View<GuiAction>> {
    let n = &g.notch;
    let idle = n.mode == "idle";
    if idle && !g.set_bool("notch_idle", true) {
        return None;
    }
    let expanded = n.expanded() || n.hold();
    let (badge_text, badge_color): (&str, Color) = match n.mode.as_str() {
        "working" => ("working", crate::theme::rgb(0x1e7a46)),
        "connecting" => ("connecting", crate::theme::rgb(0x5b4bc7)),
        "failed" => ("!", crate::theme::rgb(0xc02b1e)),
        "waiting" => ("queued", crate::theme::rgb(0x6b6b78)),
        "responded" => ("done", crate::theme::rgb(0x1f5fb8)),
        "listening" => ("listening", crate::theme::rgb(0xa83263)),
        "asleep" => ("zzz", crate::theme::rgb(0x4a4a55)),
        _ => ("", p.black),
    };
    let ear_layers = seat_layers(
        &g.sel_shape, &g.sel_expr, &g.sel_color,
        if g.dict_listening { Mood::Listening } else { Mood::from_str(&g.mood) },
        g.bot_t_quant.max(0.0), &g.bot_style(),
    );
    let mut cells: Vec<View<GuiAction>> = vec![bot_canvas(&ear_layers, 24).clickable(false)];
    let mut title_col: Vec<View<GuiAction>> = vec![txt(n.title.clone(), p.f12(), p.white)];
    if expanded && !n.subtitle.is_empty() {
        title_col.push(txt_wrap(n.subtitle.clone(), 250, p.f10(), crate::theme::rgb(0xdcdcdc)));
    }
    cells.push(column(title_col).grow(1).gap(1).scrollable(false).clickable(false));
    if !idle {
        cells.push(
            container()
                .height(px(16))
                .padding_left(7)
                .padding_right(7)
                .radius(8)
                .background(badge_color)
                .scrollable(false)
                .clickable(false)
                .child(txt(badge_text.to_string(), p.f10(), p.white)),
        );
    }
    if expanded || n.mode == "working" {
        let mood_suffix = if n.ear_mood.is_empty() { String::new() } else { format!(" - {}", n.ear_mood) };
        cells.push(
            txt(format!("Open chat{mood_suffix}"), p.f12(), p.link)
                .clickable(true)
                .on_click(GuiAction::NotchOpenChat),
        );
    }
    if idle && n.greeting_on {
        let (emoji, rot, sy) = greeting_at(n.started.elapsed().as_secs_f64());
        let _ = (rot, sy);
        cells.push(txt(emoji, p.f16(), crate::theme::rgb(0xffd54a)));
    }
    let w = n.w.round().clamp(80.0, 900.0) as i16;
    let h = n.h.round().clamp(24.0, 400.0) as i16;
    Some(
        row(cells)
            .floating(true)
            .align(Align::TopCenter)
            .offset(0, 6)
            .width(px(w))
            .height(px(h))
            .padding_left(10)
            .padding_right(10)
            .gap(8)
            .radius(h / 2)
            .background(crate::theme::rgb(0x000000))
            .border(crate::theme::rgb(0x2a2a2a), 1)
            .align_items(ItemAlign::Center)
            .scrollable(false)
            .on_click(GuiAction::NotchClick)
            .on_event(|e| match e {
                Event::HoverOver => Some(GuiAction::NotchHover(true)),
                Event::HoverLeave => Some(GuiAction::NotchHover(false)),
                _ => None,
            }),
    )
}

fn dock_view(g: &Gui, p: &Pal) -> View<GuiAction> {
    let tucked = g.set_bool("dock_tuck", true) && g.dock_open_id.is_none() && !g.dock_hovered;
    let mut seat_cells: Vec<View<GuiAction>> = g
        .seats
        .iter()
        .map(|s| {
            let layers = seat_layers(&s.shape, &s.expr, &s.color, Mood::from_str(&s.mood), g.bot_t_quant.max(0.0), &g.bot_style());
            container()
                .width(px(44))
                .height(px(44))
                .radius(22)
                .scrollable(false)
                .on_click(GuiAction::DockSeat(s.id.clone()))
                .on_event(|e| match e {
                    Event::HoverOver => Some(GuiAction::DockHover(true)),
                    Event::HoverLeave => Some(GuiAction::DockHover(false)),
                    _ => None,
                })
                .child(bot_canvas(&layers, 44).clickable(false))
        })
        .collect();
    seat_cells.push(
        container()
            .width(px(44))
            .height(px(44))
            .radius(22)
            .background(p.bg_hover)
            .scrollable(false)
            .on_click(GuiAction::DockAdd)
            .on_event(|e| match e {
                Event::HoverOver => Some(GuiAction::DockHover(true)),
                Event::HoverLeave => Some(GuiAction::DockHover(false)),
                _ => None,
            })
            .child(
                row([icon("add", 18, p.text_primary)])
                    .width(px(44)).height(px(44))
                    .justify_content(FlexAlign::Center).align_items(ItemAlign::Center)
                    .scrollable(false).clickable(false),
            ),
    );
    let seats_col = column(seat_cells)
        .width(px(64))
        .padding(10)
        .gap(10)
        .radius(32)
        .background(p.bg_rail)
        .border(p.border_subtle, 1)
        .align_items(ItemAlign::Center)
        .scrollable(false)
        .on_event(|e| match e {
            Event::HoverOver => Some(GuiAction::DockHover(true)),
            Event::HoverLeave => Some(GuiAction::DockHover(false)),
            _ => None,
        });
    let mut kids: Vec<View<GuiAction>> = Vec::new();
    if let Some(open_id) = &g.dock_open_id {
        if let Some(seat) = g.seats.iter().find(|s| s.id == *open_id) {
            let layers = seat_layers(&seat.shape, &seat.expr, &seat.color, Mood::from_str(&seat.mood), g.bot_t_quant.max(0.0), &g.bot_style());
            kids.push(
                column([
                    row([
                        bot_canvas(&layers, 44).clickable(false),
                        column([
                            txt(seat.name.clone(), p.f16(), p.text_primary),
                            txt("Open chat", p.f12(), p.link)
                                .clickable(true)
                                .on_click(GuiAction::DockOpenChat),
                        ])
                        .grow(1)
                        .gap(1)
                        .scrollable(false),
                        icon_btn("close", 15, 28, p.text_muted, None, None, GuiAction::DockClose, "dock-close", p),
                    ])
                    .width(percent(100))
                    .gap(10)
                    .align_items(ItemAlign::Center)
                    .scrollable(false),
                    txt_wrap(
                        if seat.last_text.is_empty() { "No messages yet.".to_string() } else { display_text(&seat.last_text) },
                        340, p.f12(), p.text_secondary,
                    )
                    .grow(1),
                ])
                .width(px(380))
                .height(px(560))
                .padding(16)
                .gap(12)
                .radius(20)
                .background(p.bg_surface)
                .border(p.border_strong, 1)
                .scrollable(false),
            );
        }
    }
    kids.push(seats_col);
    row(kids)
        .floating(true)
        .align(Align::CenterRight)
        .offset(if tucked { 34 } else { 0 }, 0)
        .gap(12)
        .align_items(ItemAlign::Center)
        .scrollable(false)
        .clickable(false)
}

fn model_menu_view(g: &Gui, p: &Pal) -> View<GuiAction> {
    let mq = g.model_query.to_lowercase();
    let rows: Vec<View<GuiAction>> = g
        .models
        .iter()
        .filter(|m| mq.is_empty() || m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_lowercase().contains(&mq))
        .map(|m| {
            let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let is_free = m.get("is_free").and_then(|v| v.as_bool()).unwrap_or(false);
            let selected = mid == g.sel_model;
            let mut cells: Vec<View<GuiAction>> = vec![
                container()
                    .width(px(15)).height(px(15)).radius(8)
                    .background(if selected { p.accent } else { p.bg_card })
                    .border(if selected { p.accent } else { p.text_faint }, 2)
                    .scrollable(false).clickable(false)
                    .child(if selected {
                        row([icon("check", 10, p.white)]).width(px(15)).height(px(15)).justify_content(FlexAlign::Center).align_items(ItemAlign::Center).scrollable(false).clickable(false)
                    } else {
                        container().width(px(15)).height(px(15)).scrollable(false).clickable(false)
                    }),
                txt_ellipsis(pretty_model(&mid), 178, p.f12(), p.text_primary),
            ];
            if is_free {
                cells.push(chip("Free", p.success, p));
            }
            row(cells)
                .key(dyn_key(&format!("mm-{mid}")))
                .width(percent(100))
                .height(px(32))
                .padding_left(8)
                .gap(9)
                .radius(8)
                .background(if selected { p.bg_active } else { p.bg_card })
                .align_items(ItemAlign::Center)
                .scrollable(false)
                .on_click(GuiAction::ModelPicked(mid.clone()))
        })
        .collect();
    let mut list = rows;
    if list.is_empty() && !g.model_query.is_empty() {
        list.push(txt_wrap("No models match your search.".to_string(), 280, p.f12(), p.text_faint));
    }
    if g.models.is_empty() {
        list.push(txt_wrap("No live models for this harness yet - use the list icon in Providers.".to_string(), 280, p.f12(), p.text_faint));
    }
    column([
        row([
            icon("bolt", 17, p.accent),
            column([
                txt(if g.sel_harness.is_empty() { "Harness".into() } else { g.sel_harness.clone() }, p.f12(), p.text_primary),
                txt(harness_ver_line(g), p.f12(), p.text_faint),
            ])
            .gap(0)
            .scrollable(false)
            .clickable(false),
        ])
        .gap(8)
        .align_items(ItemAlign::Center)
        .width(percent(100))
        .scrollable(false)
        .clickable(false),
        input_field(&g.model_query, "Search models", 34, "model-search", GuiAction::ModelQuery, p).width(percent(100)),
        column(list).height(px(252)).width(percent(100)).gap(2).scrollable(true),
    ])
    .floating(true)
    .align(Align::TopRight)
    .offset(-16, 80)
    .width(px(316))
    .padding(12)
    .gap(8)
    .radius(16)
    .background(p.bg_card)
    .border(p.border_strong, 1)
    .scrollable(false)
}

fn popover_item(label: &str, icon_name: &str, action: GuiAction, key: &'static str, p: &Pal) -> View<GuiAction> {
    row([icon(icon_name, 16, p.text_secondary), txt(label.to_string(), p.f12(), p.text_primary)])
        .key(Key::Named(key))
        .width(percent(100))
        .height(px(36))
        .padding_left(10)
        .padding_right(10)
        .gap(10)
        .radius(9)
        .align_items(ItemAlign::Center)
        .scrollable(false)
        .state_style(State::HOVERED, style().background(p.bg_hover))
        .on_click(action)
}

fn more_popover(g: &Gui, p: &Pal) -> View<GuiAction> {
    let _ = g;
    column([
        popover_item("Dashboard", "chat", GuiAction::MoreItem("dashboard"), "more-dash", p),
        popover_item("Workflows", "hub", GuiAction::MoreItem("workflows"), "more-workflows", p),
        popover_item("Threads", "list", GuiAction::MoreItem("threads"), "more-threads", p),
        popover_item("Usage", "monitoring", GuiAction::MoreItem("usage"), "more-usage", p),
        popover_item("Library", "folder", GuiAction::MoreItem("library"), "more-library", p),
        popover_item("Providers", "bolt", GuiAction::MoreItem("providers"), "more-providers", p),
    ])
    .floating(true)
    .align(Align::CenterLeft)
    .offset(60, -60)
    .width(px(220))
    .padding(6)
    .gap(4)
    .radius(14)
    .background(p.bg_card)
    .border(p.border_strong, 1)
    .scrollable(false)
}

fn help_popover(g: &Gui, p: &Pal) -> View<GuiAction> {
    let v = env!("CARGO_PKG_VERSION");
    column([
        txt("What's new", p.f12(), p.text_faint),
        popover_item("About this build", "info", GuiAction::HelpItem("about"), "help-about", p),
        txt(format!("openbot-alt {v}"), p.f10(), p.text_faint),
        txt("Guides", p.f12(), p.text_faint),
        popover_item("Networking docs", "menu", GuiAction::HelpItem("networking"), "help-net", p),
        popover_item("Report a problem", "error", GuiAction::HelpItem("issues"), "help-issues", p),
        popover_item("Send feedback", "send", GuiAction::HelpItem("feedback"), "help-feedback", p),
    ])
    .floating(true)
    .align(Align::BottomLeft)
    .offset(60, -16)
    .width(px(240))
    .padding(10)
    .gap(4)
    .radius(14)
    .background(p.bg_card)
    .border(p.border_strong, 1)
    .scrollable(false)
}

const SHAPE_COLORS: [&str; 17] = [
    "#e8483f", "#f08a24", "#f0b429", "#8ece34", "#3ecf8e", "#2fbfa0", "#38bdf8", "#3b93f0",
    "#34479c", "#5d67ee", "#8b5cf6", "#e152b0", "#f27ba5", "#a8324e", "#8b5e3c", "#d6b98c", "#a3a3a3",
];

pub const SHAPES: [&'static str; 14] = [
    "cercle", "galet", "squircle", "capsule", "triangle", "hexagone", "nuage",
    "goutte", "carre", "losange", "pentagone", "fantome", "meduse", "poulpe",
];


fn new_agent_dialog(g: &Gui, p: &Pal) -> View<GuiAction> {
    // Mirrors the original creation page: centred column, big bot preview,
    // colour swatches, shape mini-icons, name/instructions, model row,
    // white Create button, suggestions.
    let preview = seat_layers(g.na_shape, "neutre", &g.na_color, Mood::Idle, 2.0, &g.bot_style());
    let swatches: Vec<View<GuiAction>> = SHAPE_COLORS
        .iter()
        .map(|c| {
            container()
                .width(px(26))
                .height(px(26))
                .radius(13)
                .background(crate::theme::hex_color(c))
                .border(if g.na_color == *c { p.white } else { crate::theme::hex_color(c) }, 2)
                .scrollable(false)
                .on_click(GuiAction::NaColor(c.to_string()))
        })
        .collect();
    let shape_cells: Vec<View<GuiAction>> = SHAPES
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let col = SHAPE_COLORS[i % SHAPE_COLORS.len()];
            let layers = seat_layers(s, "neutre", col, Mood::Idle, 2.0, &g.bot_style());
            let selected = g.na_shape == *s;
            container()
                .width(px(34))
                .height(px(34))
                .radius(9)
                .background(if selected { p.bg_active } else { p.bg_card })
                .border(if selected { p.accent } else { p.border_subtle }, 1)
                .scrollable(false)
                .on_click(GuiAction::NaShape(s))
                .child(bot_canvas(&layers, 28).clickable(false))
        })
        .collect();
    let sugs: [(&str, &str, &str, &str); 3] = [
        ("Inbox Helper", "Drafts replies and keeps follow-ups from slipping.", "#e152b0", "galet"),
        ("Trip Planner", "Compares options and builds practical itineraries.", "#3b93f0", "triangle"),
        ("Personal Organizer", "Turns notes, errands, and tasks into a simple plan.", "#f0b429", "hexagone"),
    ];
    let sug_cards: Vec<View<GuiAction>> = sugs
        .iter()
        .enumerate()
        .map(|(i, (name, desc, color, shape))| {
            let layers = seat_layers(shape, "neutre", color, Mood::Idle, 2.0, &g.bot_style());
            row([
                container()
                    .width(px(36)).height(px(36)).radius(18)
                    .background(crate::theme::hex_color(color))
                    .scrollable(false).clickable(false)
                    .child(bot_canvas(&layers, 36).clickable(false)),
                column([
                    txt(name.to_string(), p.f12(), p.text_primary),
                    rs_lvgl_ui::label(desc.to_string())
                        .font(p.f12())
                        .text_color(p.text_muted)
                        .width(percent(100))
                        .text_overflow(TextOverflow::Wrap)
                        .scrollable(false)
                        .clickable(false),
                ])
                .grow(1)
                .gap(2)
                .scrollable(false)
                .clickable(false),
            ])
            .grow(1)
            .height(px(76))
            .padding(12)
            .gap(10)
            .radius(14)
            .background(p.bg_card)
            .border(p.border_subtle, 1)
            .align_items(ItemAlign::Center)
            .scrollable(false)
            .on_click(GuiAction::NaSuggestion(i))
        })
        .collect();

    let ids = g.harness_ids();
    let create_btn = row([icon("add", 15, p.bg_app), txt("Create agent", p.f12(), p.bg_app)])
        .height(px(36))
        .padding_left(16)
        .padding_right(16)
        .gap(6)
        .radius(10)
        .background(p.text_primary)
        .justify_content(FlexAlign::Center)
        .align_items(ItemAlign::Center)
        .scrollable(false)
        .on_click(GuiAction::CreateAgentSubmit);
    let card_inner = column([
        row([
            txt("New agent", p.f16(), p.text_primary).grow(1),
            txt("Cancel", p.f12(), p.link)
                .clickable(true)
                .on_click(GuiAction::NewAgentClose),
        ])
        .width(percent(100))
        .align_items(ItemAlign::Center)
        .scrollable(false),
        row([bot_canvas(&preview, 84).clickable(false)])
            .width(percent(100))
            .justify_content(FlexAlign::Center)
            .scrollable(false)
            .clickable(false),
        row([
            row(swatches)
                .width(px(310))
                .flex_wrap(true)
                .gap(7)
                .scrollable(false)
                .clickable(false),
        ])
        .width(percent(100))
        .justify_content(FlexAlign::Center)
        .scrollable(false)
        .clickable(false),
        row(shape_cells)
            .width(percent(100))
            .justify_content(FlexAlign::Center)
            .flex_wrap(true)
            .gap(6)
            .scrollable(false)
            .clickable(false),
        column([
            row([
                txt("Name", p.f12(), p.text_secondary),
                txt("*", p.f12(), p.danger),
            ])
            .gap(3)
            .scrollable(false)
            .clickable(false),
            textarea(g.na_name.clone())
                .key(Key::Named("na-name"))
                .height(px(40))
                .width(percent(100))
                .background(p.bg_input)
                .border(p.border_subtle, 1)
                .radius(10)
                .padding_left(12)
                .padding_top(10)
                .font(p.f14())
                .text_color(p.text_primary)
                .on_text_changed(|t| GuiAction::NaName(t.to_string()))
                .on_key(|k| {
                    if k == rs_lvgl::input_device::key::ESC {
                        GuiAction::NewAgentClose
                    } else if k == rs_lvgl::input_device::key::ENTER {
                        GuiAction::CreateAgentSubmit
                    } else {
                        GuiAction::Noop
                    }
                }),
        ])
        .width(percent(100))
        .gap(6)
        .scrollable(false),
        column([
            txt("What should this agent help with?", p.f12(), p.text_secondary),
            textarea(g.na_instr.clone())
                .key(Key::Named("na-instr"))
                .placeholder("Plan trips, compare options, or help with everyday work.".to_string())
                .multiline()
                .height(px(62))
                .width(percent(100))
                .background(p.bg_input)
                .border(p.border_subtle, 1)
                .radius(10)
                .padding(10)
                .font(p.f12())
                .text_color(p.text_primary)
                .on_text_changed(|t| GuiAction::NaInstr(t.to_string())),
        ])
        .width(percent(100))
        .gap(6)
        .scrollable(false),
        column([
            row([
                txt("Harness", p.f12(), p.text_secondary).width(px(90)),
                if ids.is_empty() {
                    txt("No harnesses detected yet.", p.f12(), p.text_muted)
                } else {
                    dropdown(ids.clone(), g.na_harness_idx.min(ids.len() as u32 - 1))
                        .key(Key::Named("na-harness"))
                        .height(px(38))
                        .grow(1)
                        .on_value_changed(|v| GuiAction::NaHarnessIdx(v.max(0) as u32))
                },
            ])
            .width(percent(100))
            .gap(10)
            .align_items(ItemAlign::Center)
            .scrollable(false),
            row([
                txt("Model", p.f12(), p.text_secondary).width(px(90)),
                input_field(&g.na_model, "Blank = harness default", 38, "na-model", GuiAction::NaModel, p).grow(1),
            ])
            .width(percent(100))
            .gap(10)
            .align_items(ItemAlign::Center)
            .scrollable(false),
        ])
        .width(percent(100))
        .gap(8)
        .scrollable(false),
        row([create_btn])
            .width(percent(100))
            .justify_content(FlexAlign::Center)
            .scrollable(false)
            .clickable(false),
        txt("Suggestions", p.f12(), p.text_muted),
        row(sug_cards).width(percent(100)).gap(10).scrollable(false),
    ])
    .width(px(640))
    .padding(24)
    .gap(12)
    .radius(16)
    .background(p.bg_surface)
    .border(p.border_strong, 1)
    .scrollable(true);

    container()
        .width(percent(100))
        .height(percent(100))
        .background(crate::theme::rgb(0x000000))
        .background_opacity(150)
        .scrollable(false)
        .on_click(GuiAction::NewAgentClose)
        .child(
            card_inner
                .floating(true)
                .align(Align::Center),
        )
}

// helper used above: conditional background patch without replacing layout
trait StylePatchBg {
    fn style_patch_bg(self, c: Color) -> Self;
}
impl StylePatchBg for View<GuiAction> {
    fn style_patch_bg(self, c: Color) -> Self {
        self.background(c)
    }
}
