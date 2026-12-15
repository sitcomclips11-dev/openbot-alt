//! OpenBot Alt desktop GUI — native LVGL frontend (LVGL 9.6 via SDL2
//! host driver, `rs_lvgl_ui` declarative layer). Starts (or attaches to)
//! the `openbotd` daemon, animates the Bloub bot at ~30 fps on an LVGL
//! canvas, polls daemon state each ~0.9 s on a worker thread, and renders
//! the dynamic-island notch + agent dock as top-layer overlays.
//! Closing the GUI leaves the daemon running in the background.

mod bot;
mod icons_data;
mod pages;
mod settings;
mod state;
mod theme;
mod view;
mod worker;

use state::Gui;
use std::ptr::NonNull;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use worker::WorkerMsg;

fn main() {
    let _ = tracing_subscriber::fmt().with_env_filter("info").try_init().map_err(|_| ());
    let _gui_lock = match ob_core::instance_lock("gui") {
        Some(f) => f,
        None => {
            eprintln!("openbot-gui: another instance is already running");
            return;
        }
    };

    let (tx, rx) = mpsc::channel::<WorkerMsg>();
    let mic: worker::SharedMic = std::sync::Arc::new(std::sync::Mutex::new(worker::MicState::default()));
    worker::spawn_poll(tx.clone(), mic.clone());

    let mut app = Gui::new(tx);
    if let Ok(sec) = std::env::var("OPENBOT_GUI_SECTION") {
        app.page = "settings";
        let sec = if sec == "stt" || sec == "tts" { "voice" } else { sec.as_str() };
        let local_secs = ["providers", "network", "about", "personality", "agentdefaults", "storage", "local-general"];
        app.settings_mode = if local_secs.contains(&sec) { "local" } else { "user" };
        app.settings_section = match sec {
            "general" => "general", "appearance" => "appearance", "notifications" => "notifications",
            "voice" => "voice", "keyboard" => "keyboard", "appbehavior" => "appbehavior",
            "island" => "island", "dock" => "dock", "updates" => "updates",
            "local-general" => "local-general", "providers" => "providers", "personality" => "personality",
            "agentdefaults" => "agentdefaults", "storage" => "storage", "network" => "network", "about" => "about",
            _ => "appearance",
        };
    }
    if let Ok(page) = std::env::var("OPENBOT_GUI_PAGE") {
        app.page = match page.as_str() {
            "chat" => "chat", "settings" => "settings", "workflows" => "workflows",
            "threads" => "threads", "usage" => "usage", "files" => "files",
            _ => app.page,
        };
    }

    let frames_limit: u64 = std::env::var("OPENBOT_GUI_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(u64::MAX);
    let snapshot_path = std::env::var("OPENBOT_GUI_SNAPSHOT").ok();
    let snapshot_frame: u64 = std::env::var("OPENBOT_GUI_SNAPSHOT_FRAME").ok().and_then(|v| v.parse().ok()).unwrap_or(150);

    // Prime bot layers before first mount.
    app.bot_layers = app.bot.layers(0.0);
    app.bot_t_quant = 0.0;

    let (mouse, keyboard) = unsafe {
        rs_lvgl::init();
        let display = NonNull::new(rs_lvgl_sys::lv_sdl_window_create(1280, 800)).expect("SDL display");
        rs_lvgl_sys::lv_sdl_window_set_title(display.as_ptr(), c"OpenBot Alt".as_ptr().cast());
        (
            NonNull::new(rs_lvgl_sys::lv_sdl_mouse_create()).expect("SDL mouse"),
            NonNull::new(rs_lvgl_sys::lv_sdl_keyboard_create()).expect("SDL keyboard"),
        )
    };
    let display = rs_lvgl::Display::default();
    let mut theme_dark = app.theme_dark;
    let mut ui = rs_lvgl_ui::Ui::new(&display, app.pal().rs_theme()).expect("ui creation");
    ui.mount(&app).expect("initial mount");
    unsafe { ui.bind_input(keyboard).unwrap() };

    let mut last = Instant::now();
    let mut frame: u64 = 0;
    let mut prev_listening = false;
    loop {
        let now = Instant::now();
        let elapsed = now.duration_since(last);
        rs_lvgl::tick_inc(elapsed);
        last = now;

        ui.timer_handler();
        // SDL title-bar close deletes the native display during dispatch.
        if unsafe { rs_lvgl_sys::lv_display_get_default() }.is_null() {
            std::mem::forget(ui);
            return;
        }

        let mut needs_update = false;
        // worker channel: poll data + action completions
        while let Ok(msg) = rx.try_recv() {
            match msg {
                WorkerMsg::Poll(data) => app.apply_poll(*data),
                other => app.apply_worker(other),
            }
            needs_update = true;
        }
        // UI messages queued by LVGL callbacks
        let stats = ui.drain(&mut app, 64).expect("drain ui messages");
        if stats.processed > 0 {
            needs_update = true;
        }

        // dictation on/off transitions -> live mic thread (feature stt-live)
        if app.dict_listening != prev_listening {
            prev_listening = app.dict_listening;
            #[cfg(feature = "stt-live")]
            {
                let cmd = app.dict_listening;
                let mut failed = false;
                {
                    let mut m = mic.lock().unwrap();
                    m.listening = cmd;
                    if cmd && !m.thread_started {
                        drop(m);
                        let ok = worker::spawn_mic_thread(mic.clone());
                        let mut m = mic.lock().unwrap();
                        m.thread_started = ok;
                        if !ok {
                            m.listening = false;
                            failed = true;
                        }
                    } else if !cmd {
                        m.partial.clear();
                    }
                }
                if failed {
                    app.dict_listening = false;
                    prev_listening = false;
                    app.status_line = "Microphone unavailable - check your audio input device".into();
                    app.status_until_ms = crate::state::now_ms() + 6000;
                    needs_update = true;
                }
            }
            #[cfg(not(feature = "stt-live"))]
            let _ = &mic;
        }

        // bot animation at 30 fps quantized (identical frames skip redraw)
        let t = app.bot.t();
        let t_quant = (t * 30.0).floor() / 30.0;
        if t_quant != app.bot_t_quant {
            let dt = (t_quant - app.bot_t_quant).max(0.0);
            app.bot_t_quant = t_quant;
            app.bot_layers = app.bot.layers(t_quant);
            if app.dict_listening {
                let raw = {
                    #[cfg(feature = "stt-live")]
                    { mic.lock().map(|m| m.level.max(0.02)).unwrap_or(0.0) }
                    #[cfg(not(feature = "stt-live"))]
                    {
                        app.sim_phase += dt.max(0.033);
                        0.45 + 0.3 * (app.sim_phase * 0.7).sin().abs() as f32
                    }
                };
                app.scope.step(raw, dt.max(0.001) as f32);
                app.scope_t += dt;
            }
            needs_update = true;
        }

        // notch spring (screenshot-visible pill size)
        app.notch.step();

        // theme follows daemon setting (set_theme requests a re-render)
        if app.theme_dark != theme_dark {
            theme_dark = app.theme_dark;
            ui.set_theme(app.pal().rs_theme());
            needs_update = true;
        }

        if needs_update {
            ui.update(&app).expect("ui update");
            app.scroll_applied = app.scroll_seq;
        }
        let _ = ui.tick(u32::try_from(elapsed.as_millis()).unwrap_or(16));

        frame += 1;
        if let Some(path) = &snapshot_path {
            if frame >= snapshot_frame {
                match ui.snapshot() {
                    Ok(img) => {
                        let mut ppm = format!("P6\n{} {}\n255\n", img.width, img.height).into_bytes();
                        for px in img.pixels.chunks_exact(4) {
                            ppm.extend_from_slice(&px[..3]);
                        }
                        let _ = std::fs::write(path, ppm);
                        eprintln!("snapshot {}x{} -> {}", img.width, img.height, path);
                    }
                    Err(e) => eprintln!("snapshot failed: {e:?}"),
                }
                break;
            }
        }
        if frame >= frames_limit {
            break;
        }
        std::thread::sleep(Duration::from_millis(8));
    }

    ui.unmount();
    drop(ui);
    unsafe {
        rs_lvgl_sys::lv_indev_delete(mouse.as_ptr());
        rs_lvgl_sys::lv_indev_delete(keyboard.as_ptr());
        display.delete();
    }
}
