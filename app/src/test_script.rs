// A small script for checking the app without touching the screen: set
// SRL_APP_TEST to steps separated by ";", e.g.
//   SRL_APP_TEST="wait 2000; snap out/a.png; select 1; set viewmodel; snap out/b.png; quit"
// Steps: wait <ms>, snap <png> (the window as the app draws it, even when
// covered), select <n>, mode <0|1> (1: the Edit screen), page <n>, set <field>
// (flips it), level <0-4>, samples <n>, exposure <x>, reset <field>, range
// <start> <end> (the selected clip), render (Render all / Stop), quit.
// SourceJump and maps: run <id or link> (the run box), map <n> (row n's
// missing-map button), make-replay <n> (row n's Make a replay), copy-replay <n> <map> (an old replay's Make a copy), rows (prints the queue). Momentum leaderboards (a
// map in the run box): mom [n] (prints it, n rows), mom-add <n>, mom-board
// <-1|1> (mode and style), mom-more, mom-close, mom-folder <0|1> (yours,
// watched); until board (loaded). Waiting: until <n>
// <ready|done|failed|download> (row n, up to 20 min), until motion (the live
// preview), until lanes (the overview read), until export, until game (the
// Camera page's game is ready). Preview: pause
// (flips Play), preview (flips the picture), strafe <0-1>, speed <u/s>.
// Mouse, in logical pixels: hover <x> <y>, click <x> <y>, drag <x> <y> <x2> <y2>,
// ctrl-drag (with Ctrl held), wheel <x> <y> <dy>, ctrl-wheel (with Ctrl held), type <text> (keys into the focused field, then Enter). Overview: lanes (prints it), follow <lane>,
// pick <lane> <tick> [end tick] (a click or a drag on a lane). Queue: rows, tick <row> (its checkbox). Overlays: color,
// fonts <search>. Look's Custom: custom <line>|<line>|... (as typed on its page). Files dropped on the window: drop <path>|<path>|...;
// the question it asks (ask.rs): answer <n>. A race row: race follow|colour|remove <row> <runner>, race add <row> <paths>. Settings: scope (flips My defaults / This video),
// make-default. The editor's steps (play, scrub, split, export, ...): editor/test_steps.rs.

use crate::editor::EditorOf;
use crate::{AppWindow, StateOf};
use slint::ComponentHandle;
use std::path::PathBuf;
use std::time::Duration;

static UNTIL: std::sync::OnceLock<std::sync::Mutex<Option<std::time::Instant>>> = std::sync::OnceLock::new();

pub fn run(ui: &AppWindow, script: String) {
    let steps: Vec<String> = script.split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    next(ui.as_weak(), std::rc::Rc::new(steps), 0);
}

fn next(weak: slint::Weak<AppWindow>, steps: std::rc::Rc<Vec<String>>, i: usize) {
    let Some(step) = steps.get(i).cloned() else { return };
    let Some(ui) = weak.upgrade() else { return };
    let (cmd, arg) = step
        .split_once(' ')
        .map(|(a, b)| (a.to_string(), b.trim().to_string()))
        .unwrap_or((step.clone(), String::new()));
    let mut delay = 150;
    match cmd.as_str() {
        "wait" => delay = arg.parse().unwrap_or(500),
        "snap" => match ui.window().take_snapshot() {
            Ok(buf) => {
                let img = image::RgbaImage::from_raw(buf.width(), buf.height(), buf.as_bytes().to_vec());
                match img.map(|i| i.save(&arg)) {
                    Some(Ok(())) => eprintln!("test: saved {arg}"),
                    other => eprintln!("test: couldn't save {arg}: {:?}", other.map(|r| r.err())),
                }
            }
            Err(e) => eprintln!("test: snapshot failed: {e}"),
        },
        "select" => ui.state().invoke_select(arg.parse().unwrap_or(0)),
        "make-replay" => ui.state().invoke_make_replay(arg.parse().unwrap_or(0)),
        "copy-replay" => {
            let (row, map) = arg.split_once(' ').unwrap_or((&arg, ""));
            ui.state().invoke_copy_replay(row.parse().unwrap_or(0), map.into())
        }
        "mode" => ui.state().set_mode(arg.parse().unwrap_or(0)),
        // The header's update notice as a newer release would show it (no network).
        "update" => ui.state().set_update_version(arg.as_str().into()),
        "set" => {
            let mut s = ui.state().get_settings();
            match arg.as_str() {
                "viewmodel" => s.viewmodel = !s.viewmodel,
                m if m.starts_with("player_model ") => s.player_model = m[13..].into(),
                w if w.starts_with("weapon ") => {
                    s.weapon = crate::settings::WEAPONS.iter().position(|n| *n == &w[7..]).unwrap_or(0) as i32
                }
                "hud" => s.hud = !s.hud,
                "chat" => s.chat = !s.chat,
                "hdr" => s.hdr = !s.hdr,
                "map_sound" => s.map_sound = !s.map_sound,
                "fall_damage" => s.fall_damage = !s.fall_damage,
                "weapon_fire" => s.weapon_fire = !s.weapon_fire,
                "ghost_sound" => s.ghost_sound = !s.ghost_sound,
                "ghost_vanish" => s.ghost_vanish = !s.ghost_vanish,
                "trails" => s.trails = !s.trails,
                "trails_speed" => s.trails_speed = !s.trails_speed,
                "trails_jumps" => s.trails_jumps = !s.trails_jumps,
                b if b.starts_with("trails_behind ") => s.trails_behind = b[14..].trim().parse().unwrap_or(3.0),
                "ten-bit" => s.ten_bit = !s.ten_bit,
                "blur-aa" => s.blur_aa = !s.blur_aa,
                "soft-shutter" => s.soft_shutter = !s.soft_shutter,
                "detail" => s.detail = 1 - s.detail,
                "ao" => s.ao = !s.ao,
                "dof" => s.dof = !s.dof,
                "haze" => s.haze = !s.haze,
                "shafts" => s.shafts = !s.shafts,
                "bounce" => s.bounce = !s.bounce,
                "weather" => s.weather = !s.weather,
                b if b.starts_with("snow ") => s.snow = b[5..].trim().parse().unwrap_or(0.6),
                b if b.starts_with("lights ") => s.lights = b[7..].trim().parse().unwrap_or(1.0),
                b if b.starts_with("falling ") => {
                    s.falling = ["none", "snow", "rain"].iter().position(|k| *k == b[8..].trim()).unwrap_or(0) as i32
                }
                "blur" => s.blur_on = !s.blur_on,
                "keys" => s.keys.on = !s.keys.on,
                "timer" => s.timer.on = !s.timer.on,
                "speed" => s.speed.on = !s.speed.on,
                "gap" => s.gap.on = !s.gap.on,
                "tags" => s.tags.on = !s.tags.on,
                t if t.starts_with("tags_style ") => s.tags.style = t[11..].trim().parse().unwrap_or(0),
                a if a.starts_with("against ") => s.gap.against = a[8..].trim().parse().unwrap_or(0),
                "bar" => s.speed.style = if s.speed.style == 1 { 0 } else { 1 },
                "gain" => s.speed.style = 2,
                "units" => s.speed.units = !s.speed.units,
                "faded" => {
                    for o in [&mut s.speed, &mut s.keys, &mut s.timer] {
                        o.opacity = 0.5;
                    }
                }
                "output" => s.overlay_output = (s.overlay_output + 1) % 3,
                "pill" => {
                    s.speed.backdrop = 2;
                    s.timer.backdrop = 2;
                }
                _ => eprintln!("test: unknown setting {arg}"),
            }
            ui.state().set_settings(s);
            ui.state().invoke_edited();
        }
        // `colour preset 1` (Vivid), `colour 8 40` (Grade::ALL's 8th, exposure, to 40), as the Colour page does.
        "colour" => {
            let mut it = arg.split_whitespace();
            match (it.next(), it.next().and_then(|v| v.parse::<i32>().ok())) {
                (Some("preset"), Some(i)) => ui.state().invoke_colour_pick(i),
                (Some(w), Some(v)) => ui.state().invoke_colour_set(w.parse().unwrap_or(-1), v as f32, true),
                _ => eprintln!("test: colour preset <i> | colour <which> <percent>"),
            }
            eprintln!("test: colour {:?}", ui.state().get_settings().colour.as_str());
        }
        "out-folder" => {
            let mut s = ui.state().get_settings();
            s.out_folder = arg.clone().into();
            ui.state().set_settings(s);
            ui.state().invoke_edited();
        }
        "custom" => {
            ui.state().invoke_custom_open();
            ui.state().invoke_custom_commit(arg.replace('|', "\n").into());
            ui.state().invoke_custom_open();
            eprintln!("test: custom keeps {:?}", ui.state().get_settings().custom.as_str());
        }
        "level" => {
            let mut s = ui.state().get_settings();
            let l: usize = arg.parse().unwrap_or(2);
            s.blur_on = l > 0;
            if l > 0 {
                s.exposure = [0.25, 0.125, 0.25, 0.5, 1.0][l.min(4)];
            }
            ui.state().set_settings(s);
            ui.state().invoke_edited();
        }
        "range" => {
            let mut c = ui.state().get_clip_info();
            let mut it = arg.split_whitespace().filter_map(|x| x.parse::<f32>().ok());
            if let (Some(a), Some(b)) = (it.next(), it.next()) {
                c.start = a;
                c.end = b;
            }
            ui.state().set_clip_info(c);
            ui.state().invoke_range_changed();
        }
        "render" => ui.state().invoke_render_all(),
        "drop" => crate::file_drop::take(&ui, arg.split('|').map(PathBuf::from).collect()),
        // The question over the window (ask.rs) answered: its button n.
        "answer" => {
            let info = ui.global::<crate::Info>();
            eprintln!("test: asked \"{}\": {}", info.get_title(), info.get_body().replace('\n', " / "));
            info.set_open(false);
            info.invoke_answered(arg.parse().unwrap_or(0));
        }
        // A race row's runners: race follow|colour|remove <row> <runner>, race add <row> <path>|<path>...
        "race" => {
            let w: Vec<&str> = arg.split_whitespace().collect();
            let n = |i: usize| w.get(i).and_then(|x| x.parse::<i32>().ok()).unwrap_or(0);
            match w.first().copied() {
                Some("follow") => ui.state().invoke_race_follow(n(1), n(2)),
                Some("colour") => ui.state().invoke_race_colour(n(1), n(2)),
                Some("rename") => ui.state().invoke_race_rename(n(1), n(2), w[3..].join(" ").into()),
                Some("remove") => ui.state().invoke_race_remove(n(1), n(2)),
                Some("add") => crate::queue::race::add_runs(
                    &ui.as_weak(),
                    n(1) as usize,
                    w.get(2).map(|p| p.split('|').map(PathBuf::from).collect()).unwrap_or_default(),
                ),
                Some("group") => ui.state().invoke_race_group(n(1)),
                Some("split") => ui.state().invoke_race_split(n(1)),
                Some("start-file") => ui.state().invoke_race_start_file(),
                Some("start-reset") => ui.state().invoke_race_start_reset(),
                _ => eprintln!(
                    "test: race follow|colour|remove <row> <runner>, race rename <row> <runner> <name>, race add <row> <paths>, race group|split <row>, race start-reset"
                ),
            }
        }
        "page" => ui.state().set_page(arg.parse().unwrap_or(0)),
        "color" => ui.state().set_color_open(true),
        "add-model" => crate::player_models::add(&ui, std::path::Path::new(arg.trim())),
        "fonts" => {
            ui.state().set_font_choosing(true);
            ui.state().invoke_font_search(arg.into());
        }
        "samples" | "exposure" => {
            let mut s = ui.state().get_settings();
            if cmd == "samples" {
                s.samples = arg.parse().unwrap_or(64);
            } else {
                s.exposure = arg.parse().unwrap_or(0.25);
            }
            ui.state().set_settings(s);
            ui.state().invoke_edited();
        }
        "reset" => ui.state().invoke_reset_field(arg.parse().unwrap_or(0)),
        // The settings column scrolled down this many pixels.
        "settings-scroll" => ui.state().set_settings_scroll(-arg.parse::<f32>().unwrap_or(0.0)),
        "scope" => {
            ui.state().set_scope_defaults(!ui.state().get_scope_defaults());
            ui.state().invoke_scope_changed();
        }
        "make-default" => ui.state().invoke_make_default(),
        "strafe" => ui.state().set_strafe(arg.parse().unwrap_or(0.1)),
        "pause" => ui.state().set_motion_on(!ui.state().get_motion_on()),
        "preview" => ui.state().set_preview_on(!ui.state().get_preview_on()),
        "speed" => ui.state().set_run_speed(arg.parse().unwrap_or(1043.0)),
        "hover" | "click" | "right-click" | "drag" | "ctrl-drag" => {
            // A mouse move (click: and a left click, right-click: a right one) at x y, in logical pixels;
            // drag x y x2 y2: pressed at x y, released at x2 y2 (ctrl-drag: with Ctrl held).
            use slint::platform::{Key, PointerEventButton, WindowEvent};
            let ctrl: slint::SharedString = Key::Control.into();
            if cmd == "ctrl-drag" {
                ui.window().dispatch_event(WindowEvent::KeyPressed { text: ctrl.clone() });
            }
            let v: Vec<f32> = arg.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            let at = |k: usize| slint::LogicalPosition::new(*v.get(k).unwrap_or(&0.0), *v.get(k + 1).unwrap_or(&0.0));
            let button = if cmd == "right-click" { PointerEventButton::Right } else { PointerEventButton::Left };
            let position = at(0);
            ui.window().dispatch_event(WindowEvent::PointerMoved { position });
            if cmd != "hover" {
                ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
                let position = if cmd.ends_with("drag") { at(2) } else { position };
                ui.window().dispatch_event(WindowEvent::PointerMoved { position });
                ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
            }
            if cmd == "ctrl-drag" {
                ui.window().dispatch_event(WindowEvent::KeyReleased { text: ctrl });
            }
        }
        "press" | "move" | "release" => {
            // A drag spread over steps (the window redrawn between them): the left button at x y.
            use slint::platform::{PointerEventButton, WindowEvent};
            let v: Vec<f32> = arg.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            let position = slint::LogicalPosition::new(*v.first().unwrap_or(&0.0), *v.get(1).unwrap_or(&0.0));
            let button = PointerEventButton::Left;
            ui.window().dispatch_event(WindowEvent::PointerMoved { position });
            match cmd.as_str() {
                "press" => ui.window().dispatch_event(WindowEvent::PointerPressed { position, button }),
                "release" => ui.window().dispatch_event(WindowEvent::PointerReleased { position, button }),
                _ => {}
            }
        }
        "type" => {
            // The text as key presses, then Enter: what a user types into the focused field.
            use slint::platform::{Key, WindowEvent};
            let enter: slint::SharedString = Key::Return.into();
            for text in arg.chars().map(|c| slint::SharedString::from(c.to_string())).chain([enter]) {
                ui.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
                ui.window().dispatch_event(WindowEvent::KeyReleased { text });
            }
        }
        "wheel" | "ctrl-wheel" => {
            // wheel x y dy: the mouse wheel at x y, dy logical pixels (negative scrolls down); ctrl-wheel with Ctrl held.
            use slint::platform::{Key, WindowEvent};
            let ctrl: slint::SharedString = Key::Control.into();
            let held = cmd == "ctrl-wheel";
            if held {
                ui.window().dispatch_event(WindowEvent::KeyPressed { text: ctrl.clone() });
            }
            let v: Vec<f32> = arg.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            let position = slint::LogicalPosition::new(*v.first().unwrap_or(&0.0), *v.get(1).unwrap_or(&0.0));
            ui.window().dispatch_event(WindowEvent::PointerMoved { position });
            let delta_y = *v.get(2).unwrap_or(&-100.0);
            ui.window().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y });
            if held {
                ui.window().dispatch_event(WindowEvent::KeyReleased { text: ctrl });
            }
        }
        "run" => {
            ui.state().set_run_input(arg.as_str().into());
            ui.state().invoke_add_run(arg.into());
        }
        "map" => ui.state().invoke_map_action(arg.parse().unwrap_or(0)),
        "tick" => ui.state().invoke_tick(arg.parse().unwrap_or(0)),
        "mom-add" => ui.state().invoke_mom_add(arg.parse().unwrap_or(0)),
        "mom-board" => ui.state().invoke_mom_board_step(arg.parse().unwrap_or(1)),
        "mom-more" => ui.state().invoke_mom_more_rows(),
        "mom-close" => ui.state().invoke_mom_close(),
        "mom-folder" => ui.state().invoke_mom_open_folder(arg.parse().unwrap_or(0)),
        "mom" => {
            let st = ui.state();
            eprintln!("test: momentum: {} | {} | {}", st.get_mom_map(), st.get_mom_board(), st.get_mom_status());
            for r in crate::momentum::rows_text().iter().take(arg.parse().unwrap_or(5)) {
                eprintln!("test:   {r}");
            }
        }
        "follow" => ui.state().invoke_lane_follow(arg.parse().unwrap_or(0)),
        "pick" => {
            let v: Vec<f32> = arg.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if let (Some(&lane), Some(&a)) = (v.first(), v.get(1)) {
                ui.state().invoke_lane_pick(lane as i32, a, *v.get(2).unwrap_or(&a));
            }
        }
        "lanes" => {
            use slint::Model;
            for (k, l) in ui.state().get_lanes().iter().enumerate() {
                eprintln!(
                    "test: lane {k}: {}{} | {} alive, {} moving spans",
                    l.name,
                    if l.followed { " (followed)" } else { "" },
                    l.alive.row_count(),
                    l.moving.row_count()
                );
            }
            let c = ui.state().get_clip_info();
            eprintln!("test: clip {} – {} | {}", c.start, c.end, c.subtitle);
            eprintln!("test: note: {}", ui.state().get_lanes_note());
            eprintln!("test: warning: {}", ui.state().get_lanes_warning());
        }
        "rows" => {
            use slint::Model;
            for (k, r) in ui.state().get_queue().iter().enumerate() {
                eprintln!(
                    "test: row {k}: {}{} | {} | state {} | {} | map: {} [{}] {}",
                    r.name,
                    if r.ticked { "" } else { " (unticked)" },
                    r.meta,
                    r.state,
                    r.status,
                    r.map_note,
                    r.map_button,
                    r.map_progress
                );
                if !r.group_head.is_empty() {
                    eprintln!("test: row {k} heading: {} [{}]", r.group_head, r.group_button);
                }
            }
            eprintln!("test: run box: {}", ui.state().get_run_status());
            for (k, r) in ui.state().get_queue().iter().enumerate() {
                for (n, x) in r.runners.iter().enumerate() {
                    let c = x.colour;
                    eprintln!(
                        "test: row {k} runner {n}: {} | {}{}{} | #{:02x}{:02x}{:02x}{}{}",
                        x.name,
                        x.line,
                        if x.lined.is_empty() { "" } else { " | " },
                        x.lined,
                        c.red(),
                        c.green(),
                        c.blue(),
                        if x.followed { " | followed" } else { "" },
                        if x.nudged { " | nudged" } else { "" }
                    );
                }
            }
        }
        "until" => {
            use slint::Model;
            let mut it = arg.split_whitespace();
            let n: usize = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
            let what = it.next().unwrap_or("ready").to_string();
            let met = if arg == "motion" {
                ui.state().get_gpu_ok()
            } else if arg == "export" {
                !ui.editor().get_exporting()
            } else if arg == "board" {
                ui.state().get_mom_open() && !ui.state().get_mom_busy() && !ui.state().get_run_busy()
            } else if arg == "game" {
                ui.global::<crate::CameraState>().get_live_ready()
            } else if arg == "path" {
                // The Camera page's render over: its line says rendered (or failed).
                let s = ui.global::<crate::CameraState>();
                !s.get_rendering()
                    && (s.get_render_note().contains("is rendered") || s.get_render_note().contains("failed"))
            } else if arg == "lanes" {
                ui.state().get_lanes_state() >= 2
            } else {
                ui.state().get_queue().row_data(n).is_some_and(|r| match what.as_str() {
                    "ready" => r.state == 0,
                    "done" => r.state == 3,
                    "failed" => r.state == 4,
                    "download" => r.map_button == "Download",
                    _ => true,
                })
            };
            let start = *UNTIL
                .get_or_init(|| std::sync::Mutex::new(None))
                .lock()
                .unwrap()
                .get_or_insert_with(std::time::Instant::now);
            if !met && start.elapsed() < Duration::from_secs(1200) {
                let weak2 = weak.clone();
                slint::Timer::single_shot(Duration::from_millis(250), move || next(weak2, steps, i));
                return;
            }
            *UNTIL.get().unwrap().lock().unwrap() = None;
            eprintln!(
                "test: until {arg}: {} after {:.1} s",
                if met { "met" } else { "TIMED OUT" },
                start.elapsed().as_secs_f64()
            );
        }
        "quit" => {
            let _ = slint::quit_event_loop();
            return;
        }
        _ if crate::editor::test_step(&ui, &cmd, &arg) => {}
        _ => eprintln!("test: unknown step {step}"),
    }
    let weak2 = weak.clone();
    slint::Timer::single_shot(Duration::from_millis(delay), move || next(weak2, steps, i + 1));
}
