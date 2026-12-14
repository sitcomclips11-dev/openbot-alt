//! Sub-pages: chat messages, Workflows (templates), Threads (inbox),
//! Usage, Files. Port of the corresponding app.slint sections.

use crate::bot::{bot_canvas, icon, seat_layers};
use crate::state::{Gui, GuiAction};
use crate::theme::Pal;
use crate::view::{dot, icon_btn, round_btn, txt, txt_ellipsis, txt_wrap};
use ob_core::bloub::Mood;
use rs_lvgl_ui::*;

// ---------- chat messages ----------

pub fn messages_view(g: &Gui, p: &Pal) -> View<GuiAction> {
    let mut rows: Vec<View<GuiAction>> = Vec::new();
    if g.messages.is_empty() {
        rows.push(
            column([
                bot_canvas(&g.bot_layers, 64).clickable(false),
                txt("Say hello to your agent", p.f16(), p.text_primary),
                txt("Type below, or tap the mic - dictation is fully local (Cohere Transcribe).", p.f12(), p.text_muted),
            ])
            .width(percent(100))
            .gap(8)
            .align_items(ItemAlign::Center)
            .scrollable(false)
            .clickable(false),
        );
    }
    for m in &g.messages {
        let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let text = m.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let status = m.get("status").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let user = role == "user";
        let hovered = g.hover_msg.as_deref() == Some(mid.as_str());
        let show_steps = g.set_bool("show_steps", true);
        let compact = g.set_bool("compact_actions", true);

        let mut head: Vec<View<GuiAction>> = vec![txt(
            if user { "YOU" } else { "AGENT" },
            p.f10(),
            if user { p.user_label } else { p.text_faint },
        )];
        if show_steps {
            match status.as_str() {
                "running" => {
                    head.push(icon("refresh", 12, p.link));
                    head.push(txt("working", p.f10(), p.link));
                }
                "pending" => {
                    head.push(icon("schedule", 12, p.warning));
                    head.push(txt("queued", p.f10(), p.warning));
                }
                "failed" => {
                    head.push(icon("error", 12, p.danger));
                    head.push(txt("failed", p.f10(), p.danger));
                }
                _ => {}
            }
        }
        let mut bubble_col: Vec<View<GuiAction>> = vec![
            row(head).gap(6).align_items(ItemAlign::Center).scrollable(false).clickable(false),
            txt_wrap(crate::view::display_text(&text), 560, p.f14(), p.text_primary),
        ];
        if !compact || hovered {
            let mut acts: Vec<View<GuiAction>> = Vec::new();
            if !user {
                acts.push(icon_btn("play_arrow", 14, 24, p.link, None, None, GuiAction::MsgSpeak(text.clone()), "msg-speak", p));
            }
            acts.push(icon_btn("content_copy", 14, 24, p.text_muted, None, None, GuiAction::MsgCopy(text.clone()), "msg-copy", p));
            if user && (status == "failed" || status == "cancelled") {
                acts.push(icon_btn("refresh", 14, 24, p.warning, None, None, GuiAction::MsgRetry(mid.clone()), "msg-retry", p));
            }
            acts.push(icon_btn("delete", 14, 24, p.danger, None, None, GuiAction::MsgDelete(mid.clone()), "msg-delete", p));
            bubble_col.push(row(acts).gap(2).scrollable(false));
        }
        let bubble = column(bubble_col)
            .max_width(px(640))
            .padding(12)
            .gap(5)
            .radius(16)
            .background(if user { p.user_bubble } else { p.bg_card })
            .border(if user { p.user_bubble } else { p.border_subtle }, if user { 0 } else { 1 })
            .scrollable(false)
            .on_event({
                let mid2 = mid.clone();
                move |e| match e {
                    Event::HoverOver => Some(GuiAction::MsgHover(mid2.clone())),
                    Event::HoverLeave => Some(GuiAction::MsgUnhover),
                    _ => None,
                }
            });
        let mut row_children: Vec<View<GuiAction>> = Vec::new();
        if !user {
            let layers = seat_layers(&g.sel_shape, &g.sel_expr, &g.sel_color, Mood::Idle, 2.0, &g.bot_style());
            row_children.push(
                container()
                    .width(px(32)).height(px(32)).radius(16)
                    .background(crate::theme::hex_color(&g.sel_color))
                    .scrollable(false).clickable(false)
                    .child(bot_canvas(&layers, 32).clickable(false)),
            );
        }
        row_children.push(bubble);
        rows.push(
            row(row_children)
                .key(crate::view::dyn_key(&format!("msg-{mid}")))
                .width(percent(100))
                .gap(10)
                .justify_content(if user { FlexAlign::End } else { FlexAlign::Start })
                .align_items(ItemAlign::Start)
                .scrollable(false)
                .clickable(false),
        );
    }
    let mut col = column(rows)
        .grow(1)
        .width(percent(100))
        .padding(20)
        .gap(12)
        .scrollable(true);
    if g.scroll_seq != g.scroll_applied && !g.messages.is_empty() {
        col = col.scroll_to(0, 30000);
    }
    col
}

// ---------- workflows ----------

struct TitleCase;
const TEMPLATES_A: [(&str, &str, &str, &str, &str); 3] = [
    ("Morning brief", "Every morning at 08:00, get 5 lines of news on your topics.", "Every morning at 08:00, send me 5 lines of news on my topics: summarize only what changed since yesterday.", "#e8483f", "cercle"),
    ("Answer new issues", "When someone opens a GitHub issue, reply to it and add a label.", "When a new GitHub issue opens, reply with a first helpful response and add appropriate labels. Ask me before closing anything.", "#f08a24", "galet"),
    ("Weekly report", "Every Friday at 16:00, sum up the week. You approve it before it is sent.", "Every Friday at 16:00, draft a summary of the week's work. Show it to me for approval before sending.", "#2fbfa0", "squircle"),
];
const TEMPLATES_B: [(&str, &str, &str, &str, &str); 3] = [
    ("Price watch", "Every morning at 09:00, check a product price. Get a notification when it is below your limit.", "Every morning at 09:00, check the product price I care about and notify me only if it drops below my limit.", "#8b5cf6", "pentagone"),
    ("Post with a picture", "Write one idea. Get a short post and a square picture for it.", "Draft one short post idea and generate a square picture to go with it. Show me both before publishing.", "#5d67ee", "nuage"),
    ("Blank canvas", "Start from scratch with a blank agent.", "", "#a3a3a3", "cercle"),
];

fn template_cards(tpls: &[(&str, &str, &str, &str, &str); 3], g: &Gui, p: &Pal) -> View<GuiAction> {
    let cards: Vec<View<GuiAction>> = tpls
        .iter()
        .map(|(name, desc, instr, color, shape)| {
            let layers = seat_layers(shape, "neutre", color, Mood::Idle, 2.0, &g.bot_style());
            column([
                container()
                    .width(px(40)).height(px(40)).radius(20)
                    .background(crate::theme::hex_color(color))
                    .scrollable(false).clickable(false)
                    .child(bot_canvas(&layers, 40).clickable(false)),
                txt(name.to_string(), p.f14(), p.text_primary),
                txt_wrap(desc.to_string(), 240, p.f12(), p.text_muted),
            ])
            .grow(1)
            .height(px(150))
            .padding(16)
            .gap(6)
            .radius(16)
            .background(p.bg_card)
            .border(p.border_subtle, 1)
            .scrollable(false)
            .on_click(GuiAction::TemplatePicked(
                name.to_string(), instr.to_string(), color.to_string(), shape.to_string(),
            ))
        })
        .collect();
    row(cards).width(percent(100)).gap(14).scrollable(false)
}

pub fn workflows_page(g: &Gui, p: &Pal) -> View<GuiAction> {
    column([
        txt("Start from a template", p.f20(), p.text_primary)
            .text_align(TextAlign::Center)
            .width(percent(100)),
        template_cards(&TEMPLATES_A, g, p),
        template_cards(&TEMPLATES_B, g, p),
    ])
    .grow(1)
    .height(percent(100))
    .padding(28)
    .gap(16)
    .background(p.bg_app)
    .align_items(ItemAlign::Center)
    .scrollable(true)
}

// ---------- threads ----------

pub fn threads_page(g: &Gui, p: &Pal) -> View<GuiAction> {
    let needs = g.thread_needs();
    let working = g.thread_working();
    let waiting = g.thread_waiting();
    let group = |title: &str, count: i32, mood: &str, label: &str, g: &Gui, p: &Pal| -> View<GuiAction> {
        let rows: Vec<View<GuiAction>> = g
            .seats
            .iter()
            .filter(|s| s.mood == mood)
            .map(|s| {
                let preview = if s.last_text.is_empty() { s.name.clone() } else { crate::view::display_text(&s.last_text) };
                row([
                    dot(crate::theme::hex_color(&s.color), 8),
                    txt_ellipsis(preview, 420, p.f12(), p.text_secondary).grow(1),
                    txt(label.to_string(), p.f12(), p.link),
                ])
                .key(crate::view::dyn_key(&format!("thread-{}-{mood}", s.id)))
                .width(percent(100))
                .height(px(34))
                .padding_left(10)
                .padding_right(10)
                .gap(8)
                .radius(10)
                .align_items(ItemAlign::Center)
                .scrollable(false)
                .on_click(GuiAction::SelectAndChat(s.id.clone()))
            })
            .collect();
        let mut col_children: Vec<View<GuiAction>> = vec![txt(format!("{title} \u{2022} {count}"), p.f12(), p.text_muted)];
        col_children.extend(rows);
        column(col_children).width(px(620)).gap(4).scrollable(false)
    };
    let threads_input = textarea(g.threads_text.clone())
        .key(Key::Named("threads-input"))
        .placeholder(format!(
            "Message {}...",
            if g.sel_name.is_empty() { "your agent".to_string() } else { g.sel_name.clone() }
        ))
        .grow(1)
        .height(px(42))
        .background(p.bg_card)
        .padding_left(6)
        .padding_top(10)
        .font(p.f14())
        .text_color(p.text_primary)
        .on_text_changed(|t| GuiAction::ThreadsText(t.to_string()))
        .on_event(|e| match e {
            Event::Ready => Some(GuiAction::ThreadsSend),
            _ => None,
        });
    column([
        txt("Hand off the work.", p.f24(), p.text_muted)
            .text_align(TextAlign::Center)
            .width(percent(100)),
        row([
            txt("Come back to an", p.f24(), p.text_primary),
            txt("answer.", p.f24(), p.link),
        ])
        .gap(8)
        .justify_content(FlexAlign::Center)
        .scrollable(false)
        .clickable(false),
        txt_wrap(
            "Your agents work in threads side by side. Each answer waits here for you.".to_string(),
            520, p.f12(), p.text_muted,
        )
        .text_align(TextAlign::Center),
        row([
            txt(
                if g.sel_name.is_empty() { "No agent".into() } else { g.sel_name.clone() },
                p.f12(), p.text_secondary,
            ),
            threads_input,
            round_btn("mic", 17, p.text_secondary, p.bg_hover, GuiAction::ThreadsMic, "threads-mic"),
            round_btn("arrow_upward", 18, p.bg_app, p.text_primary, GuiAction::ThreadsSend, "threads-send"),
        ])
        .width(px(620))
        .height(px(58))
        .padding(8)
        .gap(8)
        .radius(18)
        .background(p.bg_card)
        .border(p.border_subtle, 1)
        .align_items(ItemAlign::Center)
        .scrollable(false),
        group("Needs you", needs, "failed", "Failed", g, p),
        group("Working", working, "working", "Working", g, p),
        group("Waiting", waiting, "waiting", "Waiting", g, p),
        if needs + working + waiting == 0 {
            txt("Nothing needs you right now. Hand off a task above.", p.f12(), p.text_faint)
        } else {
            container().height(px(1)).scrollable(false).clickable(false)
        },
    ])
    .grow(1)
    .height(percent(100))
    .padding(28)
    .gap(14)
    .background(p.bg_app)
    .align_items(ItemAlign::Center)
    .scrollable(true)
}

// ---------- usage ----------

pub fn usage_page(g: &Gui, p: &Pal) -> View<GuiAction> {
    let (total, user, assistant) = g.usage_totals();
    let stats: [(&str, i32); 4] = [
        ("Total messages", total),
        ("User messages", user),
        ("Assistant messages", assistant),
        ("Agents", g.agents.len() as i32),
    ];
    let stat_cards: Vec<View<GuiAction>> = stats
        .iter()
        .map(|(label, value)| {
            column([
                txt(label.to_string(), p.f10(), p.text_muted),
                txt(value.to_string(), p.f24(), p.text_primary),
            ])
            .grow(1)
            .padding(14)
            .gap(2)
            .radius(14)
            .background(p.bg_card)
            .border(p.border_subtle, 1)
            .scrollable(false)
        })
        .collect();
    let rows: Vec<View<GuiAction>> = g
        .usage
        .iter()
        .map(|(id, name, u, a)| {
            row([
                txt_ellipsis(name.clone(), 300, p.f12(), p.text_primary).grow(1),
                txt(u.to_string(), p.f12(), p.text_secondary).width(px(64)).text_align(TextAlign::Right),
                txt(a.to_string(), p.f12(), p.text_secondary).width(px(84)).text_align(TextAlign::Right),
                txt((u + a).to_string(), p.f12(), p.text_primary).width(px(64)).text_align(TextAlign::Right),
            ])
            .key(crate::view::dyn_key(&format!("usage-{id}")))
            .width(percent(100))
            .height(px(34))
            .padding_left(12)
            .padding_right(12)
            .align_items(ItemAlign::Center)
            .scrollable(false)
            .on_click(GuiAction::SelectAndChat(id.clone()))
        })
        .collect();
    let mut body: Vec<View<GuiAction>> = vec![
        txt("Usage", p.f24(), p.text_primary),
        txt_wrap(
            "Message activity on this daemon. Token/cost metering is harness-reported and not yet available here.".to_string(),
            640, p.f12(), p.text_muted,
        ),
        row(stat_cards).gap(12).width(percent(100)).scrollable(false),
        txt("Breakdown", p.f16(), p.text_primary),
        row([
            txt("Agent", p.f10(), p.text_faint).grow(1),
            txt("User", p.f10(), p.text_faint).width(px(64)).text_align(TextAlign::Right),
            txt("Assistant", p.f10(), p.text_faint).width(px(84)).text_align(TextAlign::Right),
            txt("Total", p.f10(), p.text_faint).width(px(64)).text_align(TextAlign::Right),
        ])
        .width(percent(100))
        .padding_left(12)
        .padding_right(12)
        .scrollable(false),
    ];
    body.extend(rows);
    if g.usage.is_empty() {
        body.push(txt("No messages yet - activity appears here after your agents run.", p.f12(), p.text_faint));
    }
    column(body)
        .grow(1)
        .height(percent(100))
        .padding(28)
        .gap(14)
        .background(p.bg_app)
        .scrollable(true)
}

// ---------- files ----------

pub fn files_page(g: &Gui, p: &Pal) -> View<GuiAction> {
    let fq = g.files_query.to_lowercase();
    let mut files: Vec<&serde_json::Value> = g
        .files
        .iter()
        .filter(|f| fq.is_empty() || f.get("name").and_then(|v| v.as_str()).unwrap_or("").to_lowercase().contains(&fq))
        .collect();
    if g.files_tab == "recent" {
        files.sort_by(|a, b| {
            b.get("modified").and_then(|v| v.as_str()).unwrap_or("")
                .cmp(a.get("modified").and_then(|v| v.as_str()).unwrap_or(""))
        });
    }
    // left nav
    let nav_item = |label: &str, tab: &'static str, g: &Gui, p: &Pal| {
        let on = g.files_tab == tab;
        row([txt(label.to_string(), p.f12(), if on { p.text_primary } else { p.text_secondary })])
            .key(crate::view::dyn_key(&format!("files-tab-{tab}")))
            .width(percent(100))
            .height(px(34))
            .padding_left(12)
            .gap(8)
            .radius(9)
            .background(if on { p.bg_active } else { p.bg_sidebar })
            .align_items(ItemAlign::Center)
            .scrollable(false)
            .on_click(GuiAction::FilesTab(tab))
    };
    let left = column([
        nav_item("All files", "all", g, p),
        nav_item("Recent", "recent", g, p),
        nav_item("Not in a folder", "unfiled", g, p),
        txt("Agents", p.f10(), p.text_faint),
        txt(
            if g.sel_name.is_empty() { "No agent".into() } else { g.sel_name.clone() },
            p.f12(), p.text_secondary,
        ),
        crate::view::input_field(&g.files_query, "Search files", 34, "files-search", GuiAction::FilesQuery, p),
    ])
    .width(px(200))
    .height(percent(100))
    .padding(12)
    .gap(6)
    .background(p.bg_sidebar)
    .border(p.border_subtle, 1)
    .scrollable(false);

    let mut main_children: Vec<View<GuiAction>> = Vec::new();
    if files.is_empty() {
        main_children.push(
            column([
                icon("folder", 34, p.accent),
                txt("No files yet", p.f16(), p.text_primary),
                txt("Files you attach and files agents make show here.", p.f12(), p.text_muted),
            ])
            .width(percent(100))
            .gap(8)
            .align_items(ItemAlign::Center)
            .scrollable(false)
            .clickable(false),
        );
    } else {
        for f in files {
            let name = f.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let size = f.get("size").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let modified = f.get("modified").and_then(|v| v.as_str()).unwrap_or("").to_string();
            main_children.push(
                row([
                    icon("description", 16, p.text_muted),
                    txt_ellipsis(name.clone(), 300, p.f12(), p.text_primary).grow(1),
                    txt(size, p.f12(), p.text_muted).width(px(80)).text_align(TextAlign::Right),
                    txt(modified, p.f12(), p.text_faint).width(px(120)).text_align(TextAlign::Right),
                ])
                .key(crate::view::dyn_key(&format!("file-{name}")))
                .width(percent(100))
                .height(px(36))
                .padding_left(12)
                .padding_right(12)
                .gap(10)
                .radius(10)
                .align_items(ItemAlign::Center)
                .scrollable(false)
                .on_click(GuiAction::OpenFile(name.clone())),
            );
        }
    }
    let main = column(main_children)
        .grow(1)
        .height(percent(100))
        .padding(20)
        .gap(4)
        .background(p.bg_app)
        .scrollable(true);
    row([left, main]).grow(1).height(percent(100)).scrollable(false)
}
