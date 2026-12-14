//! Sub-pages: chat messages, Workflows (templates), Threads (inbox),
//! Usage, Files. Port of the corresponding app.slint sections.

use crate::bot::{bot_canvas, icon, seat_layers};
use crate::state::{Gui, GuiAction};
use crate::theme::Pal;
use crate::view::{chip, dot, icon_btn, round_btn, txt, txt_ellipsis, txt_wrap};
use ob_core::bloub::Mood;
use rs_lvgl_ui::*;

// ---------- chat messages ----------

pub fn messages_view(g: &Gui, p: &Pal) -> View<GuiAction> {
    // Mirrors the original chat: no bubble chrome for assistant messages
    // (plain text in a centred column), user messages as agent-coloured
    // pills, centred timestamp separators between day groups.
    let mut rows: Vec<View<GuiAction>> = Vec::new();
    let agent_col = crate::theme::hex_color(&g.sel_color);
    let on_agent = if crate::theme::luminance(&g.sel_color) > 0.55 {
        crate::theme::rgb(0x17171c)
    } else {
        crate::theme::rgb(0xffffff)
    };
    if g.messages.is_empty() {
        let now = chrono::Local::now();
        rows.push(
            column([
                txt(now.format("%a %d %b %H:%M").to_string(), p.f12(), p.text_muted),
                txt("Say hello to your agent", p.f14(), p.text_primary),
                txt_wrap(
                    "Type below, or tap the mic - dictation is fully local (Cohere Transcribe).".to_string(),
                    420, p.f12(), p.text_muted,
                )
                .text_align(TextAlign::Center),
            ])
            .width(percent(100))
            .gap(8)
            .align_items(ItemAlign::Center)
            .scrollable(false)
            .clickable(false),
        );
    }
    let mut last_day: Option<String> = None;
    for m in &g.messages {
        let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let text = m.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let status = m.get("status").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let ts = m.get("ts").and_then(|v| v.as_i64()).unwrap_or(0);
        let user = role == "user";
        let hovered = g.hover_msg.as_deref() == Some(mid.as_str());
        let show_steps = g.set_bool("show_steps", true);
        let compact = g.set_bool("compact_actions", true);

        // day separator
        if ts > 0 {
            if let Some(dt) = chrono::DateTime::from_timestamp(ts, 0) {
                let local = dt.with_timezone(&chrono::Local);
                let day_key = local.format("%Y-%m-%d").to_string();
                if last_day.as_deref() != Some(day_key.as_str()) {
                    let is_today = day_key == chrono::Local::now().format("%Y-%m-%d").to_string();
                    let label = if is_today {
                        format!("Today {}", local.format("%-H:%M"))
                    } else {
                        local.format("%a %d %b %H:%M").to_string()
                    };
                    rows.push(
                        row([txt(label, p.f10(), p.text_faint)])
                            .width(percent(100))
                            .justify_content(FlexAlign::Center)
                            .scrollable(false)
                            .clickable(false),
                    );
                    last_day = Some(day_key);
                }
            }
        }

        let mut act_row: Vec<View<GuiAction>> = Vec::new();
        if !compact || hovered {
            if !user {
                act_row.push(icon_btn("play_arrow", 14, 24, p.link, None, None, GuiAction::MsgSpeak(text.clone()), "msg-speak", p));
            }
            act_row.push(icon_btn("content_copy", 14, 24, p.text_muted, None, None, GuiAction::MsgCopy(text.clone()), "msg-copy", p));
            if user && (status == "failed" || status == "cancelled") {
                act_row.push(icon_btn("refresh", 14, 24, p.warning, None, None, GuiAction::MsgRetry(mid.clone()), "msg-retry", p));
            }
            act_row.push(icon_btn("delete", 14, 24, p.danger, None, None, GuiAction::MsgDelete(mid.clone()), "msg-delete", p));
        }
        let acts_view = if act_row.is_empty() {
            container().height(px(1)).scrollable(false).clickable(false)
        } else {
            row(act_row).gap(2).scrollable(false)
        };

        if user {
            let bubble_col = column([
                rs_lvgl_ui::label(crate::view::display_text(&text))
                    .font(p.f14())
                    .text_color(on_agent)
                    .max_width(px(560))
                    .text_overflow(TextOverflow::Wrap)
                    .scrollable(false)
                    .clickable(false),
                acts_view,
            ])
            .max_width(px(640))
            .padding_left(14)
            .padding_right(14)
            .padding_top(8)
            .padding_bottom(8)
            .gap(4)
            .radius(18)
            .background(agent_col)
            .scrollable(false)
            .on_event({
                let mid2 = mid.clone();
                move |e| match e {
                    Event::HoverOver => Some(GuiAction::MsgHover(mid2.clone())),
                    Event::HoverLeave => Some(GuiAction::MsgUnhover),
                    _ => None,
                }
            });
            rows.push(
                row([bubble_col])
                    .key(crate::view::dyn_key(&format!("msg-{mid}")))
                    .width(percent(100))
                    .justify_content(FlexAlign::End)
                    .scrollable(false)
                    .clickable(false),
            );
        } else {
            let mut col_children: Vec<View<GuiAction>> = vec![
                txt_wrap(crate::view::display_text(&text), 680, p.f14(), p.text_primary),
            ];
            if show_steps {
                match status.as_str() {
                    "running" => col_children.push(txt("Working...", p.f10(), p.link)),
                    "pending" => col_children.push(txt("Queued", p.f10(), p.warning)),
                    _ => {}
                }
            }
            col_children.push(acts_view);
            let body = column(col_children)
                .width(px(680))
                .gap(4)
                .scrollable(false)
                .on_event({
                    let mid2 = mid.clone();
                    move |e| match e {
                        Event::HoverOver => Some(GuiAction::MsgHover(mid2.clone())),
                        Event::HoverLeave => Some(GuiAction::MsgUnhover),
                        _ => None,
                    }
                });
            rows.push(
                row([body])
                    .key(crate::view::dyn_key(&format!("msg-{mid}")))
                    .width(percent(100))
                    .justify_content(FlexAlign::Center)
                    .scrollable(false)
                    .clickable(false),
            );
        }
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


/// Node-graph thumbnail like the original workflow template cards:
/// dotted dark canvas with coloured connected boxes (layout varies.
fn thumb_frame(variant: usize) -> Canvas {
    use rs_lvgl_ui::{Color as C, DrawCommand as DC};
    let mut cmds: Vec<DC> = Vec::new();
    // dotted grid
    let mut gx = 6i16;
    while gx < 320 {
        let mut gy = 6i16;
        while gy < 84 {
            cmds.push(DC::Rect { x: gx, y: gy, width: 2, height: 2, radius: 1, color: C::rgb(255, 255, 255), opacity: 22 });
            gy += 12;
        }
        gx += 12;
    }
    let node = |cmds: &mut Vec<DC>, x: i16, y: i16, w: i16, h: i16, col: C| {
        cmds.push(DC::Rect { x, y, width: w as u16, height: h as u16, radius: 6, color: col, opacity: 235 });
    };
    let link = |cmds: &mut Vec<DC>, a: (i16, i16), b: (i16, i16)| {
        cmds.push(DC::Line { from: a, to: b, width: 1, color: C::rgb(120, 120, 130), opacity: 200 });
    };
    let orange = C::rgb(0xb9, 0x7a, 0x1f);
    let green = C::rgb(0x1e, 0x7a, 0x46);
    let blue = C::rgb(0x1f, 0x4b, 0x7a);
    let purple = C::rgb(0x5b, 0x4b, 0xa8);
    let red = C::rgb(0x8a, 0x3a, 0x24);
    let pink = C::rgb(0xa8, 0x4b, 0x7a);
    let ctr = |x: i16, y: i16, w: i16, h: i16| (x + w / 2, y + h / 2);
    match variant {
        1 => {
            // branch: orange -> green -> two blues
            link(&mut cmds, ctr(30, 27, 44, 30), ctr(105, 27, 52, 30));
            link(&mut cmds, ctr(105, 27, 52, 30), ctr(195, 12, 52, 30));
            link(&mut cmds, ctr(105, 27, 52, 30), ctr(195, 48, 52, 30));
            node(&mut cmds, 30, 27, 44, 30, orange);
            node(&mut cmds, 105, 27, 52, 30, green);
            node(&mut cmds, 195, 12, 52, 30, blue);
            node(&mut cmds, 195, 48, 52, 30, blue);
        }
        2 => {
            // 4-chain with red node
            link(&mut cmds, ctr(20, 27, 48, 30), ctr(100, 27, 52, 30));
            link(&mut cmds, ctr(100, 27, 52, 30), ctr(184, 27, 52, 30));
            link(&mut cmds, ctr(184, 27, 52, 30), ctr(268, 27, 52, 30));
            node(&mut cmds, 20, 27, 48, 30, orange);
            node(&mut cmds, 100, 27, 52, 30, green);
            node(&mut cmds, 184, 27, 52, 30, red);
            node(&mut cmds, 268, 27, 52, 30, blue);
        }
        3 => {
            // 4-chain with purple node
            link(&mut cmds, ctr(20, 27, 48, 30), ctr(100, 27, 52, 30));
            link(&mut cmds, ctr(100, 27, 52, 30), ctr(184, 27, 52, 30));
            link(&mut cmds, ctr(184, 27, 52, 30), ctr(268, 27, 52, 30));
            node(&mut cmds, 20, 27, 48, 30, orange);
            node(&mut cmds, 100, 27, 52, 30, green);
            node(&mut cmds, 184, 27, 52, 30, purple);
            node(&mut cmds, 268, 27, 52, 30, blue);
        }
        4 => {
            // branch up/down
            link(&mut cmds, ctr(90, 27, 52, 30), ctr(200, 8, 52, 30));
            link(&mut cmds, ctr(90, 27, 52, 30), ctr(200, 50, 52, 30));
            node(&mut cmds, 90, 27, 52, 30, blue);
            node(&mut cmds, 200, 8, 52, 30, purple);
            node(&mut cmds, 200, 50, 52, 30, pink);
        }
        5 => {
            // blank: centred plus
            cmds.push(DC::Line { from: (154, 42), to: (166, 42), width: 2, color: C::rgb(160, 160, 170), opacity: 220 });
            cmds.push(DC::Line { from: (160, 36), to: (160, 48), width: 2, color: C::rgb(160, 160, 170), opacity: 220 });
        }
        _ => {
            // 3-chain
            link(&mut cmds, ctr(40, 27, 52, 30), ctr(140, 27, 56, 30));
            link(&mut cmds, ctr(140, 27, 56, 30), ctr(254, 27, 56, 30));
            node(&mut cmds, 40, 27, 52, 30, orange);
            node(&mut cmds, 140, 27, 56, 30, green);
            node(&mut cmds, 254, 27, 56, 30, blue);
        }
    }
    let mut frame = Canvas::new(320, 84).background(C::rgb(0x13, 0x13, 0x17), 255);
    for d in cmds {
        frame = frame.draw(d);
    }
    frame
}

fn template_cards(tpls: &[(&str, &str, &str, &str, &str); 3], g: &Gui, p: &Pal) -> View<GuiAction> {
    let base_idx = if tpls.as_ptr() == TEMPLATES_A.as_ptr() { 0 } else { 3 };
    let cards: Vec<View<GuiAction>> = tpls
        .iter()
        .enumerate()
        .map(|(i, (name, desc, instr, color, shape))| {
            let _ = (color, shape);
            column([
                canvas(thumb_frame(base_idx + i))
                    .width(px(320)).height(px(84)).radius(10)
                    .scrollable(false).clickable(false),
                txt(name.to_string(), p.f14(), p.text_primary),
                txt_wrap(desc.to_string(), 280, p.f12(), p.text_muted),
            ])
            .grow(1)
            .height(px(196))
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
        row([
            chip("All workflows - 6 templates", p.text_faint, p),
            container().grow(1).scrollable(false).clickable(false),
        ])
        .width(percent(100))
        .scrollable(false)
        .clickable(false),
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
                let (st_icon, st_color, st_label): (&str, _, _) = match mood {
                    "failed" => ("check_circle", p.link, "Answered"),
                    "working" => ("refresh", p.text_muted, "Working"),
                    _ => ("schedule", p.text_faint, "Waiting"),
                };
                let _ = label;
                row([
                    icon(st_icon, 14, st_color),
                    txt_ellipsis(preview, 420, p.f12(), p.text_secondary).grow(1),
                    txt(st_label.to_string(), p.f12(), if mood == "failed" { p.link } else { p.text_muted }),
                    dot(crate::theme::hex_color(&s.color), 16),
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
        let mut col_children: Vec<View<GuiAction>> = vec![txt(format!("{title} {count}"), p.f12(), p.text_muted)];
        col_children.extend(rows);
        column(col_children).width(px(620)).gap(4).scrollable(false)
    };
    let threads_input = textarea(g.threads_text.clone())
        .key(Key::Named("threads-input"))
        .placeholder("What do you want done?".to_string())
        .grow(1)
        .height(px(42))
        .background(p.bg_card)
        .border(p.bg_card, 0)
        .radius(0)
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
            row([
                dot(crate::theme::hex_color(&g.sel_color), 14),
                txt(
                    if g.sel_name.is_empty() { "No agent".into() } else { g.sel_name.clone() },
                    p.f12(), p.text_primary,
                ),
                icon("chevron_down", 14, p.text_faint),
            ])
            .gap(6)
            .align_items(ItemAlign::Center)
            .scrollable(false)
            .on_click(GuiAction::CycleAgent),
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
    let stat_cell = |label: &str, value: String, p: &Pal| {
        column([
            txt(label.to_string(), p.f10(), p.text_muted),
            txt(value, p.f20(), p.text_primary),
        ])
        .grow(1)
        .gap(2)
        .scrollable(false)
        .clickable(false)
    };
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
        txt("Usage", p.f16(), p.text_primary),
        row([
            column([
                txt("Message activity", p.f28(), p.text_primary),
                txt_wrap(
                    "Exact message counts from this daemon. Token and cost metering is harness-reported and not yet available here.".to_string(),
                    420, p.f12(), p.text_muted,
                ),
                row([
                    dot(p.accent, 8),
                    txt(format!("OpenCode - {total} messages"), p.f12(), p.text_secondary),
                ])
                .gap(8)
                .align_items(ItemAlign::Center)
                .scrollable(false)
                .clickable(false),
            ])
            .grow(1)
            .gap(6)
            .scrollable(false),
            column([
                txt("Daily cost", p.f14(), p.text_secondary),
                txt("Unavailable", p.f12(), p.text_muted),
            ])
            .gap(4)
            .align_items(ItemAlign::End)
            .scrollable(false)
            .clickable(false),
        ])
        .width(percent(100))
        .gap(16)
        .scrollable(false),
        txt("Totals", p.f16(), p.text_primary),
        row([
            stat_cell("Tokens without cache reads", "Unavailable".into(), p),
            stat_cell("Cache hit rate", "Unavailable".into(), p),
            stat_cell("Processed tokens", "Unavailable".into(), p),
            stat_cell("User messages", user.to_string(), p),
            stat_cell("Completed assistant messages", assistant.to_string(), p),
        ])
        .width(percent(100))
        .gap(16)
        .scrollable(false),
        row([
            stat_cell("Cache creation", "Unavailable".into(), p),
            stat_cell("Output", "Unavailable".into(), p),
            stat_cell("Total messages", total.to_string(), p),
            stat_cell("Agents", g.agents.len().to_string(), p),
            container().grow(1).scrollable(false).clickable(false),
        ])
        .width(percent(100))
        .gap(16)
        .scrollable(false),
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
        .width(percent(100))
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
    let nav_item = |label: &str, tab: &'static str, icon_name: &str, g: &Gui, p: &Pal| {
        let on = g.files_tab == tab;
        row([
            icon(icon_name, 16, if on { p.text_primary } else { p.text_secondary }),
            txt(label.to_string(), p.f12(), if on { p.text_primary } else { p.text_secondary }),
        ])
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
        crate::view::input_field(&g.files_query, "Search library", 36, "files-search", GuiAction::FilesQuery, p).width(percent(100)),
        nav_item("All files", "all", "folder", g, p),
        nav_item("Recent", "recent", "schedule", g, p),
        nav_item("Not in a folder", "unfiled", "description", g, p),
        txt("Agents", p.f10(), p.text_faint),
        row([
            dot(crate::theme::hex_color(&g.sel_color), 18),
            txt(
                if g.sel_name.is_empty() { "No agent".into() } else { g.sel_name.clone() },
                p.f12(), p.text_secondary,
            ),
        ])
        .gap(8)
        .align_items(ItemAlign::Center)
        .scrollable(false)
        .clickable(false),
    ])
    .width(px(232))
    .height(percent(100))
    .padding(12)
    .gap(6)
    .background(p.bg_sidebar)
    .border(p.border_subtle, 1)
    .scrollable(false);

    let title = match g.files_tab {
        "recent" => "Recent",
        "unfiled" => "Not in a folder",
        _ => "All files",
    };
    let mut main_children: Vec<View<GuiAction>> = vec![
        txt(title.to_string(), p.f16(), p.text_primary),
    ];
    if files.is_empty() {
        main_children.push(
            column([
                txt("No files yet", p.f14(), p.text_primary),
                txt("Files you attach and files agents make show here.", p.f12(), p.text_muted),
            ])
            .width(percent(100))
            .height(px(360))
            .gap(6)
            .justify_content(FlexAlign::Center)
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
    row([left, main]).grow(1).height(percent(100)).width(percent(100)).scrollable(false)
}
