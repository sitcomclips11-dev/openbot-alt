//! Settings page — "Your settings" / "Local" list + detail layout with
//! every section from the Slint GUI, all toggles honored via daemon settings.

use crate::bot::{bot_canvas, icon};
use crate::state::{Gui, GuiAction};
use crate::theme::Pal;
use crate::view::*;
use rs_lvgl_ui::*;
use serde_json::Value;

fn nav_item(id: &'static str, label: &str, icon_name: &str, g: &Gui, p: &Pal) -> View<GuiAction> {
    let on = g.settings_section == id;
    row([
        icon(icon_name, 17, if on { p.text_primary } else { p.text_muted }),
        txt(label.to_string(), p.f12(), if on { p.text_primary } else { p.text_secondary }),
    ])
    .key(dyn_key(&format!("setnav-{id}")))
    .width(percent(100))
    .height(px(36))
    .padding_left(10)
    .gap(9)
    .radius(9)
    .background(if on { p.bg_active } else { p.bg_app })
    .align_items(ItemAlign::Center)
    .scrollable(false)
    .on_click(GuiAction::SettingsSection(id))
}

fn nav_header(text: &str, p: &Pal) -> View<GuiAction> {
    txt(text.to_string(), p.f10(), p.text_faint)
}

fn section_title(glyph_box: &str, title: &str, desc: &str, p: &Pal) -> View<GuiAction> {
    row([
        container()
            .width(px(40)).height(px(40)).radius(11)
            .background(p.accent)
            .background_opacity(38)
            .scrollable(false).clickable(false)
            .child(row([icon(glyph_box, 20, p.accent)]).width(px(40)).height(px(40)).justify_content(FlexAlign::Center).align_items(ItemAlign::Center).scrollable(false).clickable(false)),
        column([
            txt(title.to_string(), p.f16(), p.text_primary),
            txt_wrap(desc.to_string(), 540, p.f12(), p.text_muted),
        ])
        .gap(1)
        .scrollable(false)
        .clickable(false),
    ])
    .gap(12)
    .align_items(ItemAlign::Center)
    .scrollable(false)
}

fn big_title(text: &str, p: &Pal) -> View<GuiAction> {
    txt(text.to_string(), p.f20(), p.text_primary)
}

fn group_label(text: &str, p: &Pal) -> View<GuiAction> {
    txt(text.to_string(), p.f12(), p.text_secondary)
}

fn rows_card(rows: Vec<View<GuiAction>>, p: &Pal) -> View<GuiAction> {
    let mut with_div: Vec<View<GuiAction>> = Vec::new();
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            with_div.push(divider(p));
        }
        with_div.push(r);
    }
    card(with_div, p)
}

fn kbd_chip(text: &str, p: &Pal) -> View<GuiAction> {
    container()
        .height(px(26))
        .padding_left(10)
        .padding_right(10)
        .radius(8)
        .background(p.bg_hover)
        .scrollable(false)
        .clickable(false)
        .child(txt(text.to_string(), p.f12(), p.text_primary))
}

pub fn settings_page(g: &Gui, p: &Pal) -> View<GuiAction> {
    let search = textarea(g.settings_query.clone())
        .key(Key::Named("settings-search"))
        .placeholder("Search settings...".to_string())
        .height(px(36))
        .grow(1)
        .background(p.bg_input)
        .border(p.border_subtle, 1)
        .radius(10)
        .padding_left(10)
        .padding_top(8)
        .font(p.f12())
        .text_color(p.text_primary)
        .on_text_changed(|t| GuiAction::SettingsQuery(t.to_string()))
        .on_event(|e| match e {
            Event::Ready => Some(GuiAction::SettingsSearchSubmit),
            _ => None,
        });
    let mut nav_children: Vec<View<GuiAction>> = vec![
        row([icon("search", 15, p.text_faint), search])
            .width(percent(100))
            .height(px(36))
            .gap(6)
            .align_items(ItemAlign::Center)
            .scrollable(false),
    ];
    if g.settings_mode == "user" {
        nav_children.push(nav_item("general", "General", "tune", g, p));
        nav_children.push(nav_item("appearance", "Appearance", "palette", g, p));
        nav_children.push(nav_item("notifications", "Notifications", "notifications", g, p));
        nav_children.push(nav_item("voice", "Voice", "mic", g, p));
        nav_children.push(nav_item("keyboard", "Keyboard", "terminal", g, p));
        nav_children.push(nav_header("This computer", p));
        nav_children.push(nav_item("appbehavior", "App behavior", "power", g, p));
        nav_children.push(nav_item("island", "Dynamic Island", "dock_to_right", g, p));
        nav_children.push(nav_item("dock", "Agent dock", "view_sidebar", g, p));
        nav_children.push(nav_item("updates", "Updates", "update", g, p));
    } else {
        nav_children.push(nav_item("local-general", "General", "settings", g, p));
        nav_children.push(nav_item("providers", "Providers", "dns", g, p));
        nav_children.push(nav_item("personality", "Personality", "psychology", g, p));
        nav_children.push(nav_header("Agents", p));
        nav_children.push(nav_item("agentdefaults", "Agent defaults", "person", g, p));
        nav_children.push(nav_header("Server", p));
        nav_children.push(nav_item("storage", "Storage", "folder", g, p));
        nav_children.push(nav_item("network", "Network & tunnels", "wifi", g, p));
        nav_children.push(nav_item("about", "About", "info", g, p));
    }
    nav_children.push(container().grow(1).scrollable(false).clickable(false));
    if g.settings_mode == "user" {
        nav_children.push(
            row([
                container()
                    .width(px(24)).height(px(24)).radius(6).background(p.orange)
                    .scrollable(false).clickable(false)
                    .child(row([icon("computer", 14, p.black)]).width(px(24)).height(px(24)).justify_content(FlexAlign::Center).align_items(ItemAlign::Center).scrollable(false).clickable(false)),
                txt("Local server settings", p.f12(), p.text_primary).grow(1),
                icon("chevron_right", 15, p.text_faint),
            ])
            .width(percent(100))
            .height(px(42))
            .padding_left(10)
            .gap(9)
            .radius(10)
            .background(p.bg_card)
            .border(p.border_subtle, 1)
            .align_items(ItemAlign::Center)
            .scrollable(false)
            .on_click(GuiAction::SettingsMode("local")),
        );
    } else {
        nav_children.push(
            row([
                icon("person", 17, p.text_secondary),
                txt("Your settings", p.f12(), p.text_primary).grow(1),
                icon("chevron_right", 15, p.text_faint),
            ])
            .width(percent(100))
            .height(px(42))
            .padding_left(10)
            .gap(9)
            .radius(10)
            .background(p.bg_card)
            .border(p.border_subtle, 1)
            .align_items(ItemAlign::Center)
            .scrollable(false)
            .on_click(GuiAction::SettingsMode("user")),
        );
    }
    let nav = column(nav_children)
        .width(px(248))
        .height(percent(100))
        .padding(4)
        .gap(4)
        .scrollable(false);

    let content = section_content(g, p);
    column([
        row([
            icon_btn("arrow_back", 18, 36, p.text_secondary, None, None, GuiAction::CloseSettings, "set-back", p),
            txt(
                if g.settings_mode == "local" { "Local".to_string() } else { "Your settings".to_string() },
                p.f20(), p.text_primary,
            ),
            container().grow(1).scrollable(false).clickable(false),
            txt(format!("openbot-alt {}", env!("CARGO_PKG_VERSION")), p.f12(), p.text_faint),
        ])
        .gap(10)
        .align_items(ItemAlign::Center)
        .scrollable(false),
        row([nav, content])
            .grow(1)
            .width(percent(100))
            .gap(16)
            .scrollable(false),
    ])
    .grow(1)
    .height(percent(100))
    .padding(18)
    .gap(14)
    .background(p.bg_app)
    .scrollable(false)
}

fn section_shell(children: Vec<View<GuiAction>>, p: &Pal) -> View<GuiAction> {
    column(children)
        .grow(1)
        .background(p.bg_surface)
        .border(p.border_subtle, 1)
        .radius(16)
        .padding(22)
        .gap(14)
        .scrollable(true)
}

fn section_content(g: &Gui, p: &Pal) -> View<GuiAction> {
    match g.settings_section {
        "general" => section_shell(vec![
            big_title("General", p),
            group_label("Conversations", p),
            rows_card(vec![
                set_row("Send shortcut", "Choose the keys that send a message on this device and browser.",
                    segmented(&["Enter to send", "Ctrl+Enter to send"], if g.set_str("send_shortcut", "enter") == "ctrl-enter" { 1 } else { 0 },
                        &[GuiAction::SettingsSetStr("send_shortcut", "enter".into()), GuiAction::SettingsSetStr("send_shortcut", "ctrl-enter".into())], 300, p), p),
                set_row("Sort chats", "Choose how the sidebar sorts chats on this device. Manual and Recent activity turn off the Unread group.",
                    segmented(&["Unread in a group", "Recent activity", "Manual"],
                        match g.set_str("sort_chats", "unread").as_str() { "recent" => 1, "manual" => 2, _ => 0 },
                        &[GuiAction::SettingsSetStr("sort_chats", "unread".into()), GuiAction::SettingsSetStr("sort_chats", "recent".into()), GuiAction::SettingsSetStr("sort_chats", "manual".into())], 340, p), p),
                toggle_row("Show agent steps", "Open the thinking, tool steps and memory changes of each turn by default on this device and browser.", "show_steps", g.set_bool("show_steps", true), p),
                toggle_row("Compact message actions", "Show React, Reply and More beside a message, and the time between messages. When this is off, every action and the time show under each message.", "compact_actions", g.set_bool("compact_actions", true), p),
            ], p),
        ], p),
        "notifications" => section_shell(vec![
            big_title("Notifications", p),
            group_label("When an agent needs me", p),
            rows_card(vec![
                toggle_row("Failures", "A task stops because of an error. The Dynamic Island shows it as needs-attention.", "notify_failures", g.set_bool("notify_failures", true), p),
                toggle_row("Task replies", "An agent finishes a task and replies. The bot flashes its responded expression.", "notify_task_replies", g.set_bool("notify_task_replies", true), p),
            ], p),
        ], p),
        "appearance" => appearance_section(g, p),
        "voice" => voice_section(g, p),
        "keyboard" => section_shell(vec![
            big_title("Keyboard", p),
            rows_card(vec![
                set_row("Send message", "Shortcut configured in General - Send shortcut.",
                    kbd_chip(if g.set_str("send_shortcut", "enter") == "ctrl-enter" { "Ctrl + Enter" } else { "Enter" }, p), p),
                set_row("Close menus & dialogs", "Dismisses popovers and stops dictation without sending.",
                    kbd_chip("Esc", p), p),
                set_row("Dictation", "Toggle always-on local dictation from the composer mic button.",
                    kbd_chip("Mic button", p), p),
            ], p),
        ], p),
        "appbehavior" => section_shell(vec![
            big_title("App behavior", p),
            rows_card(vec![
                toggle_row("Keep running in background", "Closing the window hides it; the daemon keeps working either way. Takes effect on restart.", "keep_running_in_background", g.set_bool("keep_running_in_background", true), p),
                set_row("Launch at startup", "Open the GUI when you sign in (writes an autostart entry).",
                    typed::switch(binding(g.set_bool("launch_at_startup", false), |v: bool| GuiAction::StartupToggle(v)))
                        .key(Key::Named("set-startup"))
                        .into_view()
                        .native_part_state_style(NativePart::Indicator, State::CHECKED, style().background(p.accent)), p),
                toggle_row("Show tray icon", "Show the system-tray icon while the GUI runs. Takes effect on restart.", "show_tray", g.set_bool("show_tray", true), p),
            ], p),
        ], p),
        "island" => section_shell(vec![
            big_title("Dynamic Island", p),
            group_label("Behavior", p),
            rows_card(vec![
                toggle_row("Show idle island", "Show the OpenBot Alt logo and greeting in the island when no status is active.", "notch_idle", g.set_bool("notch_idle", true), p),
                toggle_row("Greeting", "Wave/flip greeting animation in the island's trailing ear.", "notch_greeting", g.set_bool("notch_greeting", true), p),
                toggle_row("Above other apps", "Keep the island on screen when OpenBot Alt is in the background.", "notch_on_top", g.set_bool("notch_on_top", true), p),
            ], p),
        ], p),
        "dock" => section_shell(vec![
            big_title("Agent dock", p),
            group_label("Behavior", p),
            rows_card(vec![
                toggle_row("Show the agent dock", "Show your agents at the screen edge, ready for a quick chat.", "dock_visible", g.set_bool("dock_visible", true), p),
                toggle_row("Hide when not in use", "The dock tucks into the edge. Hover the edge to show it.", "dock_tuck", g.set_bool("dock_tuck", true), p),
            ], p),
        ], p),
        "updates" => section_shell(vec![
            big_title("Updates", p),
            rows_card(vec![
                set_row("Check for harness updates", "Ask every installed provider CLI for its latest version. Managed downloads never touch your system CLI.",
                    action_btn("Check now", Some("refresh"), false, false, true, GuiAction::CheckAllUpdates, "set-check-all", p), p),
                toggle_row("Hourly automatic checks", "Check harness versions at startup and every hour in the background.", "hour_checks", g.set_bool("hour_checks", true), p),
            ], p),
        ], p),
        "local-general" => section_shell(vec![
            big_title("General", p),
            group_label("Identity", p),
            rows_card(vec![
                set_row("Server name (user ID)", "Shown in your Cloudflare URL: https://<user-id>.<domain>. Empty = apex host.",
                    input_field(&g.network_user_text, "", 38, "net-user", GuiAction::NetworkUser, p).width(px(240)), p),
                set_row("Tunnel domain", "Your Cloudflare tunnel domain (see Network & tunnels).",
                    input_field(&g.network_domain_text, "", 38, "net-domain", GuiAction::NetworkDomain, p).width(px(280)), p),
            ], p),
            row([
                container().grow(1).scrollable(false).clickable(false),
                action_btn("Save identity", Some("save"), true, false, true, GuiAction::NetworkSave, "set-save-identity", p),
            ])
            .scrollable(false),
        ], p),
        "personality" => section_shell(vec![
            big_title("Personality", p),
            rows_card(vec![
                set_row("Bot style", "Classic is our procedural Bloub bot. Felt replicates OpenBot's exact plush felt look.",
                    segmented(&["Classic Bloub", "Felt (exact OpenBot)"], if g.bot_style() == "felt" { 1 } else { 0 },
                        &[GuiAction::BotStyleSet("classic"), GuiAction::BotStyleSet("felt")], 330, p), p),
            ], p),
        ], p),
        "agentdefaults" => {
            let ids = g.harness_ids();
            let def_idx = ids.iter().position(|h| h == &g.set_str("default_harness", "opencode")).unwrap_or(0) as u32;
            section_shell(vec![
                big_title("Agent defaults", p),
                rows_card(vec![
                    set_row("Default harness", "Pre-selected when you create a new agent.",
                        if ids.is_empty() {
                            txt("No harnesses detected yet.", p.f12(), p.text_muted)
                        } else {
                            dropdown(ids.clone(), def_idx.min(ids.len() as u32 - 1))
                                .key(Key::Named("def-harness"))
                                .width(px(240))
                                .height(px(38))
                                .on_value_changed(|v| GuiAction::DefaultHarnessIdx(v.max(0) as u32))
                        }, p),
                    set_row("Default model", "Blank = the harness's own default model. Pre-filled in the new-agent dialog.",
                        textarea(g.default_model_text.clone())
                            .key(Key::Named("def-model"))
                            .width(px(280))
                            .height(px(38))
                            .background(p.bg_input)
                            .border(p.border_subtle, 1)
                            .radius(10)
                            .padding_left(10)
                            .padding_top(9)
                            .font(p.f14())
                            .text_color(p.text_primary)
                            .on_text_changed(|t| GuiAction::DefaultModelText(t.to_string()))
                            .on_event(|e| match e { Event::Ready => Some(GuiAction::DefaultModelSave), _ => None }), p),
                ], p),
            ], p)
        }
        "storage" => section_shell(vec![
            big_title("Storage", p),
            rows_card(vec![
                set_row("Data directory", "Daemon state, tokens, models and workspace files live here.",
                    txt(ob_core::data_dir().display().to_string(), p.f12(), p.text_secondary), p),
                set_row("Selected agent workspace", "Files the selected agent reads and writes (see Files page).",
                    txt_ellipsis(if g.sel_workspace.is_empty() { "-".into() } else { g.sel_workspace.clone() }, 340, p.f12(), p.text_secondary), p),
            ], p),
        ], p),
        "providers" => providers_section(g, p),
        "network" => network_section(g, p),
        "about" => section_shell(vec![
            section_title("info", "About OpenBot Alt", "Rust daemon + LVGL GUI + Kotlin Android client. Local-first persistent AI teammates, fully-local Cohere STT, downloadable local TTS voices.", p),
            rows_card(vec![
                info_row("This daemon", g.tunnel_url.clone(), p),
                info_row("Cloudflare", if g.cf_url.is_empty() { "-".into() } else { g.cf_url.clone() }, p),
                info_row("Tailscale", if g.ts_url.is_empty() { "-".into() } else { g.ts_url.clone() }, p),
                info_row("Bot style", g.bot_style(), p),
            ], p),
            txt_wrap(
                "Independent alternative - not affiliated with nightly-labs/openbot. Bot geometry from Bloub (MIT); GUI is LVGL 9.6 native. See README / BLOCKERS / docs/networking.md in the repo.".to_string(),
                552, p.f12(), p.text_faint,
            ),
        ], p),
        _ => section_shell(vec![big_title("General", p)], p),
    }
}

fn info_row(label: &str, value: String, p: &Pal) -> View<GuiAction> {
    row([
        txt(label.to_string(), p.f12(), p.text_secondary).width(px(140)),
        txt(value, p.f12(), p.text_primary),
    ])
    .gap(12)
    .align_items(ItemAlign::Center)
    .scrollable(false)
    .clickable(false)
}

// ---------- appearance ----------

fn appearance_section(g: &Gui, p: &Pal) -> View<GuiAction> {
    let shape_chip = |s: &'static str, g: &Gui, p: &Pal| {
        let on = g.sel_shape == s;
        row([txt(s.to_string(), p.f12(), p.text_secondary)])
            .width(px(92)).height(px(34)).radius(10)
            .background(if on { p.bg_active } else { p.bg_card })
            .border(if on { p.accent } else { p.border_subtle }, 1)
            .justify_content(FlexAlign::Center).align_items(ItemAlign::Center)
            .scrollable(false)
            .on_click(GuiAction::ShapeSet(s))
    };
    let expr_chip = |s: &'static str, g: &Gui, p: &Pal| {
        let on = g.sel_expr == s;
        row([txt(s.to_string(), p.f12(), p.text_secondary)])
            .width(px(92)).height(px(32)).radius(10)
            .background(if on { p.bg_active } else { p.bg_card })
            .border(if on { p.accent } else { p.border_subtle }, 1)
            .justify_content(FlexAlign::Center).align_items(ItemAlign::Center)
            .scrollable(false)
            .on_click(GuiAction::ExprSet(s))
    };
    const SHAPES: [&str; 14] = SHAPE_IDS;
    let shape_rows: Vec<View<GuiAction>> = SHAPES
        .chunks(5)
        .map(|chunk| {
            row(chunk.iter().map(|s| shape_chip(s, g, p)).collect::<Vec<_>>())
                .gap(6)
                .scrollable(false)
                .clickable(false)
        })
        .collect();
    const EXPRS: [&str; 16] = [
        "neutre", "attentif", "surpris", "excite", "heureux", "hilare", "colere", "triste",
        "effraye", "mefiant", "confus", "curieux", "fier", "timide", "blase", "somnolent",
    ];
    let expr_rows: Vec<View<GuiAction>> = EXPRS
        .chunks(4)
        .map(|chunk| {
            row(chunk.iter().map(|s| expr_chip(s, g, p)).collect::<Vec<_>>())
                .gap(6)
                .scrollable(false)
                .clickable(false)
        })
        .collect();
    const COLORS: [&str; 17] = [
        "#e8483f", "#f08a24", "#f0b429", "#8ece34", "#3ecf8e", "#2fbfa0", "#38bdf8", "#3b93f0",
        "#34479c", "#5d67ee", "#8b5cf6", "#e152b0", "#f27ba5", "#a8324e", "#8b5e3c", "#d6b98c", "#a3a3a3",
    ];
    let swatches: Vec<View<GuiAction>> = COLORS
        .iter()
        .map(|c| {
            container()
                .width(px(28)).height(px(28)).radius(14)
                .background(crate::theme::hex_color(c))
                .border(if g.sel_color.eq_ignore_ascii_case(c) { p.white } else { crate::theme::hex_color(c) }, 2)
                .scrollable(false)
                .on_click(GuiAction::ColorSet(c.to_string()))
        })
        .collect();
    section_shell(vec![
        section_title(
            "palette", "Appearance",
            "App colour theme, plus bot avatar for the selected agent - style, shape, colour, expression.", p,
        ),
        card(vec![
            row([
                column([
                    txt("Colour theme", p.f14(), p.text_primary),
                    txt_wrap("Dark (default) or light - applies to every surface immediately and is remembered across restarts.".to_string(), 300, p.f12(), p.text_muted),
                ])
                .grow(1)
                .gap(8)
                .scrollable(false),
                {
                    let dark_on = g.theme_dark;
                    row([
                        row([icon("dark_mode", 15, if dark_on { p.white } else { p.text_secondary }), txt("Dark", p.f12(), if dark_on { p.white } else { p.text_secondary })])
                            .grow(1).height(px(32)).radius(9)
                            .background(if dark_on { p.accent } else { p.bg_input })
                            .justify_content(FlexAlign::Center).align_items(ItemAlign::Center).gap(6)
                            .scrollable(false)
                            .on_click(GuiAction::ThemeSet(true)),
                        row([icon("light_mode", 15, if dark_on { p.text_secondary } else { p.white }), txt("Light", p.f12(), if dark_on { p.text_secondary } else { p.white })])
                            .grow(1).height(px(32)).radius(9)
                            .background(if dark_on { p.bg_input } else { p.accent })
                            .justify_content(FlexAlign::Center).align_items(ItemAlign::Center).gap(6)
                            .scrollable(false)
                            .on_click(GuiAction::ThemeSet(false)),
                    ])
                    .width(px(260)).height(px(40)).padding(4).gap(4).radius(12).background(p.bg_input).scrollable(false)
                },
            ])
            .width(percent(100))
            .gap(18)
            .align_items(ItemAlign::Center)
            .scrollable(false),
        ], p),
        card(vec![
            row([
                bot_canvas(&g.bot_layers, 120).clickable(false),
                column([
                    txt(if g.sel_name.is_empty() { "No agent selected".into() } else { g.sel_name.clone() }, p.f16(), p.text_primary),
                    txt_wrap(
                        "Classic is our procedural Bloub bot. Felt replicates OpenBot's exact plush felt look - denser fibers, stronger fuzz halo, pastel tint, larger plush eyes.".to_string(),
                        420, p.f12(), p.text_muted,
                    ),
                    segmented(&["Classic Bloub", "Felt (exact OpenBot)"], if g.bot_style() == "felt" { 1 } else { 0 },
                        &[GuiAction::BotStyleSet("classic"), GuiAction::BotStyleSet("felt")], 330, p),
                ])
                .gap(8)
                .scrollable(false),
            ])
            .gap(18)
            .align_items(ItemAlign::Center)
            .scrollable(false),
        ], p),
        txt("SHAPE", p.f10(), p.text_muted),
        column(shape_rows).gap(6).scrollable(false).clickable(false),
        txt("COLOUR", p.f10(), p.text_muted),
        row(swatches).gap(8).flex_wrap(true).scrollable(false).clickable(false),
        txt("EXPRESSION", p.f10(), p.text_muted),
        column(expr_rows).gap(6).scrollable(false).clickable(false),
    ], p)
}

const SHAPE_IDS: [&'static str; 14] = [
    "cercle", "galet", "squircle", "capsule", "triangle", "hexagone", "nuage",
    "goutte", "carre", "losange", "pentagone", "fantome", "meduse", "poulpe",
];

// ---------- voice ----------

fn voice_section(g: &Gui, p: &Pal) -> View<GuiAction> {
    let stt_models: Vec<Value> = g.stt_models.get("models").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let mut blocks: Vec<View<GuiAction>> = Vec::new();
    // STT
    blocks.push(section_title(
        "mic", "Speech-to-text",
        "Fully local Cohere Transcribe models (auto-downloaded, on-device) + optional Groq Whisper by API key. Always-on clean mode.", p,
    ));
    for m in &stt_models {
        let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let name = m.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let params = m.get("params").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let notes = m.get("notes").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let downloaded = m.get("downloaded").and_then(|v| v.as_bool()).unwrap_or(false);
        let selected = m.get("selected").and_then(|v| v.as_bool()).unwrap_or(false);
        let rec = m.get("recommended").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let mut chip_row: Vec<View<GuiAction>> = vec![
            chip(if downloaded { "Downloaded" } else { "Not downloaded" }, if downloaded { p.success } else { p.warning }, p),
            chip(if rec == "cpu" { "CPU" } else if rec == "gpu" { "GPU" } else { &rec }, p.text_faint, p),
        ];
        if selected {
            chip_row.push(chip("Selected", p.accent, p));
        }
        blocks.push(card(vec![
            row([
                column([
                    txt(format!("{name} ({params})"), p.f14(), p.text_primary),
                    if notes.is_empty() { txt("".to_string(), p.f12(), p.text_muted) } else { txt_wrap(notes, 290, p.f12(), p.text_muted) },
                    row(chip_row).gap(6).scrollable(false).clickable(false),
                ])
                .grow(1)
                .gap(4)
                .scrollable(false),
                action_btn("Select", Some("check"), true, false, downloaded, GuiAction::SttSelect(mid.clone()), "stt-select", p),
                action_btn("Download", Some("download"), false, false, true, GuiAction::SttDownload(mid.clone()), "stt-download", p),
            ])
            .width(percent(100))
            .gap(12)
            .align_items(ItemAlign::Center)
            .scrollable(false),
        ], p));
    }
    // Groq
    let groq_set = g.set_bool("groq_key_set", false);
    blocks.push(card(vec![
        row([
            txt("Groq Whisper API (cloud option)", p.f14(), p.text_primary).grow(1),
            chip(if groq_set { "Key set" } else { "No key" }, if groq_set { p.success } else { p.warning }, p),
        ])
        .width(percent(100))
        .align_items(ItemAlign::Center)
        .scrollable(false),
        txt_wrap(
            "whisper-large-v3-turbo via api.groq.com, with word timestamps. Key stays in the local config (env GROQ_API_KEY overrides).".to_string(),
            552, p.f12(), p.text_muted,
        ),
        row([
            textarea(g.groq_key_draft.clone())
                .key(Key::Named("groq-key"))
                .placeholder("gsk_... API key".to_string())
                .password(true)
                .grow(1)
                .height(px(38))
                .background(p.bg_input)
                .border(p.border_subtle, 1)
                .radius(10)
                .padding_left(10)
                .padding_top(9)
                .font(p.f14())
                .text_color(p.text_primary)
                .on_text_changed(|t| GuiAction::GroqKey(t.to_string())),
            action_btn("Save key", Some("check"), true, false, true, GuiAction::GroqSave, "groq-save", p),
        ])
        .width(percent(100))
        .gap(8)
        .scrollable(false),
    ], p));
    // TTS engines
    blocks.push(section_title(
        "volume_up", "Text-to-speech",
        "Local engines with downloadable voices - download an engine, pick a voice, press play to test.", p,
    ));
    let sel_engine = g.set_str("tts_engine", "kokoro");
    let sel_voice = g.set_str("tts_voice", "");
    for e in &g.tts_engines {
        let eid = e.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let ename = e.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let enotes = e.get("notes").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let downloaded = e.get("downloaded").and_then(|v| v.as_bool()).unwrap_or(false);
        let voices_count = e.get("voices").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
        let selected = eid == sel_engine;
        let mut chip_row: Vec<View<GuiAction>> = vec![
            chip(&format!("{voices_count} voices"), p.link, p),
            chip(if downloaded { "Downloaded" } else { "Not downloaded" }, if downloaded { p.success } else { p.warning }, p),
        ];
        if selected {
            chip_row.push(chip("Selected", p.accent, p));
        }
        let mut btns: Vec<View<GuiAction>> = Vec::new();
        if !selected {
            btns.push(action_btn("Select", Some("check"), true, false, downloaded, GuiAction::TtsSelectEngine(eid.clone()), "tts-select", p));
        }
        btns.push(action_btn("Download", Some("download"), false, false, true, GuiAction::TtsDownload(eid.clone()), "tts-download", p));
        blocks.push(card(vec![
            row([
                column([
                    txt(ename, p.f14(), p.text_primary),
                    if enotes.is_empty() { txt("".to_string(), p.f12(), p.text_muted) } else { txt_wrap(enotes, 290, p.f12(), p.text_muted) },
                    row(chip_row).gap(6).scrollable(false).clickable(false),
                ])
                .grow(1)
                .gap(4)
                .scrollable(false),
                row(btns).gap(8).scrollable(false),
            ])
            .width(percent(100))
            .gap(12)
            .align_items(ItemAlign::Center)
            .scrollable(false),
        ], p));
    }
    // voices of selected engine
    let eng_downloaded = g.tts_engines.iter()
        .find(|e| e.get("id").and_then(|v| v.as_str()) == Some(sel_engine.as_str()))
        .and_then(|e| e.get("downloaded")).and_then(|v| v.as_bool()).unwrap_or(false);
    let voices: Vec<Value> = g.tts_engines.iter()
        .find(|e| e.get("id").and_then(|v| v.as_str()) == Some(sel_engine.as_str()))
        .and_then(|e| e.get("voices")).and_then(|v| v.as_array()).cloned().unwrap_or_default();
    blocks.push(txt("VOICES", p.f10(), p.text_muted));
    blocks.push(
        row([
            txt(format!("Engine: {sel_engine}"), p.f12(), p.text_secondary).grow(1),
            action_btn("Test voice", Some("play_arrow"), true, false, eng_downloaded, GuiAction::TtsTest(String::new()), "tts-test", p),
        ])
        .width(percent(100))
        .align_items(ItemAlign::Center)
        .scrollable(false),
    );
    if voices.is_empty() {
        blocks.push(txt("Download an engine above to list its voices.", p.f12(), p.text_faint));
    } else {
        for v in &voices {
            let vid = v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let vname = v.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let lg = format!("{} {}",
                v.get("language").and_then(|x| x.as_str()).unwrap_or(""),
                v.get("gender").and_then(|x| x.as_str()).unwrap_or("")).trim().to_string();
            let selected = vid == sel_voice;
            blocks.push(
                row([
                    icon_btn("play_arrow", 14, 28, p.link, None, None, GuiAction::TtsVoicePlay(vid.clone()), "voice-play", p)
                        .disabled(!eng_downloaded),
                    txt(vname, p.f12(), p.text_secondary).grow(1),
                    txt(lg, p.f10(), p.text_faint),
                    if selected {
                        icon("check_circle", 16, p.accent)
                    } else {
                        dot(p.text_faint, 10)
                    },
                ])
                .key(dyn_key(&format!("voice-{vid}")))
                .width(percent(100))
                .height(px(32))
                .padding_left(8)
                .padding_right(8)
                .gap(10)
                .radius(8)
                .background(if selected { p.bg_active } else { p.bg_surface })
                .align_items(ItemAlign::Center)
                .scrollable(false)
                .on_click(GuiAction::TtsSelectVoice(vid.clone())),
            );
        }
    }
    // spoken replies
    blocks.push(txt("Spoken replies", p.f12(), p.text_secondary));
    blocks.push(rows_card(vec![
        set_row("Read replies aloud", "When you dictate a message or toggle voice replies in the composer, new answers are read aloud with the selected TTS voice.",
            typed::switch(binding(g.voice_on, |_v: bool| GuiAction::VoiceRepliesToggle))
                .key(Key::Named("set-voice-replies"))
                .into_view()
                .native_part_state_style(NativePart::Indicator, State::CHECKED, style().background(p.accent)), p),
        {
            let sp = g.set_f64("tts_speed", 1.0);
            let idx = if sp < 0.9 { 0 } else if sp < 1.1 { 1 } else if sp < 1.4 { 2 } else if sp < 1.75 { 3 } else { 4 };
            set_row("Speed", "Playback speed for spoken replies and voice tests.",
                segmented(&["0.75x", "1x", "1.25x", "1.5x", "2x"], idx,
                    &[GuiAction::TtsSpeed(0.75), GuiAction::TtsSpeed(1.0), GuiAction::TtsSpeed(1.25), GuiAction::TtsSpeed(1.5), GuiAction::TtsSpeed(2.0)], 300, p), p)
        },
    ], p));
    section_shell(blocks, p)
}

// ---------- providers ----------

fn providers_section(g: &Gui, p: &Pal) -> View<GuiAction> {
    let mut children: Vec<View<GuiAction>> = vec![
        section_title(
            "dns", "Providers / agent harnesses",
            "Detection order: env override - managed download - system CLI. List icon = live models, download icon = managed install, refresh = update check.", p,
        ),
    ];
    for h in &g.harnesses {
        let hid = h.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let hname = h.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let installed = h.get("installed").and_then(|v| v.as_bool()).unwrap_or(false);
        let version = h.get("version").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let source = h.get("source").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let latest = h.get("latest_version").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let update = h.get("update_available").and_then(|v| v.as_bool()).unwrap_or(false);
        let installable = h.get("installable").and_then(|v| v.as_bool()).unwrap_or(false);
        let active = hid == g.sel_harness;
        let mut cells: Vec<View<GuiAction>> = vec![
            dot(if installed { p.success } else { p.text_faint }, 8),
            txt_ellipsis(hname, 150, p.f12(), p.text_primary),
            txt_ellipsis(if installed { format!("{version} - {source}") } else { "not installed".into() }, 240, p.f12(), p.text_muted).grow(1),
        ];
        if update {
            cells.push(chip(&format!("Update {latest}"), p.warning, p));
        }
        if active {
            cells.push(icon("check_circle", 16, p.accent));
        }
        cells.push(icon_btn("list", 16, 28, p.link, None, None, GuiAction::HarnessRefresh(hid.clone()), "prov-refresh", p));
        cells.push(icon_btn("download", 16, 28, if update { p.warning } else { p.text_secondary }, None, None, GuiAction::HarnessDownload(hid.clone()), "prov-download", p).disabled(!installable));
        cells.push(icon_btn("refresh", 16, 28, p.text_faint, None, None, GuiAction::HarnessCheck(hid.clone()), "prov-check", p));
        children.push(
            row(cells)
                .key(dyn_key(&format!("prov-{hid}")))
                .width(percent(100))
                .height(px(44))
                .padding_left(12)
                .padding_right(8)
                .gap(10)
                .radius(12)
                .background(if active { p.bg_active } else { p.bg_card })
                .border(p.border_subtle, 1)
                .align_items(ItemAlign::Center)
                .scrollable(false)
                .on_click(GuiAction::HarnessPicked(hid.clone())),
        );
    }
    section_shell(children, p)
}

// ---------- network ----------

fn network_section(g: &Gui, p: &Pal) -> View<GuiAction> {
    let cf_chip = if g.cf_running {
        chip("Running", p.success, p)
    } else if !g.cf_url.is_empty() {
        chip("URL set", p.warning, p)
    } else {
        chip("Not running", p.warning, p)
    };
    let ts_chip = if g.ts_connected {
        chip("Connected", p.success, p)
    } else {
        chip("Not connected", p.text_faint, p)
    };
    section_shell(vec![
        section_title(
            "wifi", "Network & reachability",
            "Cloudflare is the primary public route. Tailscale is the private route on your own tailnet. Local use needs neither.", p,
        ),
        card(vec![
            row([
                txt("Cloudflare Tunnel - primary", p.f16(), p.text_primary).grow(1),
                cf_chip,
            ])
            .width(percent(100))
            .align_items(ItemAlign::Center)
            .scrollable(false),
            txt_wrap(
                "The whole app runs at bot.yellod.dpdns.org. Every user/server install gets its own subdomain - https://<user-id>.bot.yellod.dpdns.org - on the same tunnel (docs/networking.md). TLS ends at Cloudflare; the daemon still requires your Bearer pairing token on every API call, so a user URL is safe to share only with that user's devices.".to_string(),
                552, p.f12(), p.text_muted,
            ),
            txt(format!("USER ID (current: {})", if g.user_id.is_empty() { "apex host".to_string() } else { g.user_id.clone() }), p.f10(), p.text_faint),
            input_field(&g.network_user_text, "", 38, "net2-user", GuiAction::NetworkUser, p).width(px(320)),
            txt(format!("DOMAIN (current: {})", g.domain), p.f10(), p.text_faint),
            input_field(&g.network_domain_text, "", 38, "net2-domain", GuiAction::NetworkDomain, p).width(px(320)),
            row([
                action_btn("Save", Some("save"), false, false, true, GuiAction::NetworkSave, "net-save", p),
                action_btn("Start named tunnel", Some("cloud_done"), true, false, !g.cf_running, GuiAction::TunnelStart("named"), "net-cf-start", p),
                action_btn("Quick tunnel", Some("bolt"), false, false, !g.cf_running, GuiAction::TunnelStart("quick"), "net-cf-quick", p),
                action_btn("Stop", Some("stop"), false, true, g.cf_running, GuiAction::TunnelStop, "net-cf-stop", p),
            ])
            .gap(8)
            .scrollable(false),
            txt("One-time DNS (wildcard for all user subdomains):  cloudflared tunnel route dns openbot-alt '*.bot.yellod.dpdns.org'", p.f10(), p.text_faint),
        ], p),
        card(vec![
            row([
                txt("Tailscale - private (your tailnet)", p.f16(), p.text_primary).grow(1),
                ts_chip,
            ])
            .width(percent(100))
            .align_items(ItemAlign::Center)
            .scrollable(false),
            txt(
                if g.ts_url.is_empty() { "Not connected yet - local use works without Tailscale.".to_string() } else { g.ts_url.clone() },
                p.f12(), if g.ts_url.is_empty() { p.text_muted } else { p.link },
            ),
            txt_wrap(
                "Private per user: log into YOUR Tailscale account, connect this computer to your tailnet, and only devices signed into that same tailnet can reach the app - nothing is public. Cross-device over Tailscale needs this machine online on the tailnet; the app detects the MagicDNS address automatically (status refreshes every second).".to_string(),
                552, p.f12(), p.text_muted,
            ),
            row([
                action_btn("Connect Tailscale...", Some("shield"), true, false, true, GuiAction::TailscaleSetup, "net-ts-setup", p),
                txt_wrap("Opens login.tailscale.com - finish the browser login, then this card turns green.".to_string(), 340, p.f10(), p.text_faint),
            ])
            .gap(12)
            .align_items(ItemAlign::Center)
            .scrollable(false),
        ], p),
        card(vec![
            row([
                column([
                    txt("Pair a device", p.f14(), p.text_primary),
                    txt(g.tunnel_url.clone(), p.f12(), p.text_muted),
                    txt("Scan the QR or enter the 6-digit code - valid 5 minutes. The phone stores only its Bearer token.".to_string(), p.f12(), p.text_faint),
                ])
                .grow(1)
                .gap(2)
                .scrollable(false),
                txt(if g.pair_code.is_empty() { "------".into() } else { g.pair_code.clone() }, p.f24(), p.warning),
                action_btn("New code", Some("refresh"), false, false, true, GuiAction::PairNewCode, "net-pair-new", p),
            ])
            .width(percent(100))
            .gap(12)
            .align_items(ItemAlign::Center)
            .scrollable(false),
        ], p),
    ], p)
}
