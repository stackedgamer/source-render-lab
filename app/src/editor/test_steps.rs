// The editor's steps for SRL_APP_TEST (test_script.rs hands them over): play,
// scrub <0-1>, release <0-1>, step <frames>, seek <s>, stats, add-file <path>,
// bin-add <n>, bin-remove <n> (its ×), select-clip <k> [v] (the k-th on video track v, 0 the first), select-sound <k> [a]
// (on sound track a, 0 the top), select-title <k>, pick-clip / pick-sound <k> [v|a] (Ctrl+click),
// link (Link or Unlink, as Ctrl+L), add-track <video|sound>, remove-track <video|sound> <n>,
// move-clip <s> [t] (the selected clip to start at s, onto track t of its kind: as a drag),
// trim-clip <start|end> <s> [hold] (the selected clip's edge to s: as a drag; hold: not let go), stretch-clip <start|end> <s>
// (the same with Ctrl: its speed), clip-speed <%> / speed-key (typed in the column, ◆, at the playhead),
// colour <0-6> <%> (brightness, contrast, shadows, highlights, saturation, vibrance, warmth) /
// colour-wheel <0-2> <x> <y> / colour-preset <n> / side-page <0-4> (the column: clip, colour, position, export settings, look), effects (the viewer's switch, as E),
// look <0-9> <%> (glow, its threshold, size, vignette, its size, softness, grain, its size, clarity, bars) /
// look-pick <n> (a Look: 0 None, Cinematic, Dreamy, Crisp, Retro) / look-ratio <n> (0 none, 2.39, 2, 1.85) / look-reset,
// place <x|y|size|opacity> <%> / place-key <x|y|size|opacity> / place-reset / smooth <0|1> /
// key-jump <-1|1> (the selected clip's position, size, opacity and keys at the playhead),
// gpu-check [width] [dir] (the playhead's picture on the graphics card against the processor's),
// split, delete, ripple, undo, redo, volume <%> / fade-in <s> / fade-out <s> /
// crossfade <s> (the selected clip), add-crossfade (as Ctrl+T), add-title, title-text <text> (\n: a new
// line), title <key> <value> (size, x, y, backdrop, outline), title-color <#hex>,
// title-font <name>, key <text> (a key press: s, t, Delete, Left, Escape, Return, ...; Ctrl+s with Ctrl held),
// export <path> [youtube|original|size:N] (without one: the column's settings; then: until export), export-fps <0-3> (30, 60, 120, as edited), project (prints
// the timeline), open-project <path>, open-recent <n> (the menu's nth), new-project, save, save-as <path>, fit,
// camera <open|close|shot k|slow|moment|seek s|select what i|drag what i edge by|value which v|kind k|delete|undo|render|keys> (camera/test.rs).

use super::{playback::seek, EditorOf, ED};
use crate::AppWindow;
use slint::ComponentHandle;
use srl_editor::project::TrackKind;
use srl_editor::time::Time;
use std::path::PathBuf;

/// Runs one editor step; false if `cmd` isn't one.
pub(crate) fn step(ui: &AppWindow, cmd: &str, arg: &str) -> bool {
    let s = ui.editor();
    let frac = || arg.parse::<f64>().unwrap_or(0.5);
    let duration = || ED.with(|e| e.borrow().project.duration());
    match cmd {
        "camera" => super::camera::test_step(ui, arg),
        "play" => s.invoke_play_pause(),
        "scrub" | "release" => {
            let t = Time::from_secs(duration().secs() * frac());
            seek(ui, |_, _| t, cmd == "release");
        }
        "seek" => s.invoke_seek(arg.parse().unwrap_or(0.0), true),
        "step" => s.invoke_step(arg.parse().unwrap_or(1)),
        "stats" => eprintln!("test: {}", s.get_stats()),
        "gpu-check" => {
            let mut it = arg.split_whitespace();
            let w = it.next().and_then(|w| w.parse().ok()).unwrap_or(1280);
            let (p, t) = ED.with(|e| (e.borrow().project.clone(), e.borrow().playhead));
            super::gpu::compare(ui.as_weak(), super::as_viewed(ui, p), t, w, it.next().map(PathBuf::from));
        }
        "add-file" => {
            super::add_file(ui, &PathBuf::from(arg), None, true);
        }
        "bin-add" => s.invoke_bin_add(arg.parse().unwrap_or(0)),
        "bin-remove" => s.invoke_bin_remove(arg.parse().unwrap_or(0)),
        "export-fps" => s.set_export_fps(arg.parse().unwrap_or(1)),
        "select-clip" | "select-sound" | "select-title" | "pick-clip" | "pick-sound" => {
            let kind = match cmd {
                "select-clip" | "pick-clip" => TrackKind::Video,
                "select-sound" | "pick-sound" => TrackKind::Audio,
                _ => TrackKind::Text,
            };
            let mut it = arg.split_whitespace().map(|x| x.parse().unwrap_or(0));
            let (k, v) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
            let id = ED.with(|e| {
                let p = &e.borrow().project;
                let track = p.tracks.iter().filter(|t| t.kind == kind).nth(v)?;
                track.clips.get(k).map(|c| c.id.0)
            });
            let id = id.map(|i| i as i32).unwrap_or(-1);
            if cmd.starts_with("pick") {
                s.invoke_select_add(id);
            } else {
                s.invoke_select(id);
            }
        }
        "link" => s.invoke_link_toggle(),
        "add-track" => s.invoke_add_track((arg != "video") as i32),
        "remove-track" => {
            let (kind, n) = arg.split_once(' ').unwrap_or((arg, "0"));
            s.invoke_remove_track((kind != "video") as i32, n.trim().parse().unwrap_or(0));
        }
        "trim-clip" | "stretch-clip" => {
            // "hold" after it: still dragging (not released).
            let (edge, to) = arg.split_once(' ').unwrap_or((arg, "0"));
            let (to, hold) = to.trim().split_once(' ').map_or((to.trim(), false), |(t, h)| (t, h == "hold"));
            let to: f64 = to.parse().unwrap_or(0.0);
            let sel = ED.with(|e| e.borrow().selected.and_then(|id| e.borrow().project.clip(id).map(|c| (id, c.at, c.end()))));
            if let Some((id, at, end)) = sel {
                let (what, from) = if edge == "start" { (1, at) } else { (2, end) };
                let what = if cmd == "stretch-clip" { what + 2 } else { what };
                super::timeline::drag(ui, id, what, to - from.secs(), 1e6, -1, !hold);
            }
        }
        "move-clip" => {
            let mut it = arg.split_whitespace();
            let to: f64 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
            let track: i32 = it.next().and_then(|x| x.parse().ok()).unwrap_or(-1);
            let at = ED.with(|e| e.borrow().selected.and_then(|id| e.borrow().project.clip(id).map(|c| (id, c.at))));
            if let Some((id, at)) = at {
                super::timeline::drag(ui, id, 0, to - at.secs(), 1e6, track, true);
            }
        }
        "place" | "place-key" => {
            let (key, v) = arg.split_once(' ').unwrap_or((arg, "0"));
            let which = ["x", "y", "size", "opacity"].iter().position(|w| *w == key).unwrap_or(0) as i32;
            if cmd == "place" {
                s.invoke_place_set(which, v.trim().parse().unwrap_or(0.0), true);
            } else {
                s.invoke_place_key(which);
            }
        }
        "place-reset" => s.invoke_place_reset(),
        "smooth" => s.invoke_set_smooth(arg == "1"),
        "colour" => {
            // colour <0-4: brightness, contrast, saturation, vibrance, warmth> <percent>
            let (which, v) = arg.split_once(' ').unwrap_or(("0", "0"));
            s.invoke_colour_set(which.parse().unwrap_or(0), v.trim().parse().unwrap_or(0.0), true);
        }
        "colour-wheel" => {
            // colour-wheel <0-2: shadows, midtones, highlights> <x> <y>
            let v: Vec<f32> = arg.split_whitespace().map(|v| v.parse().unwrap_or(0.0)).collect();
            if let [w, x, y] = v[..] {
                s.invoke_colour_wheel(w as i32, x, y, true);
            }
        }
        "effects" => s.invoke_effects_toggle(),
        "side-page" => s.set_page(arg.parse().unwrap_or(0)),
        "colour-preset" => s.invoke_colour_pick(arg.parse().unwrap_or(0)),
        "look" => {
            let (which, v) = arg.split_once(' ').unwrap_or(("0", "0"));
            s.invoke_look_set(which.parse().unwrap_or(0), v.trim().parse().unwrap_or(0.0), true);
        }
        "look-pick" => s.invoke_look_pick(arg.parse().unwrap_or(0)),
        "look-ratio" => s.invoke_look_ratio(arg.parse().unwrap_or(0)),
        "look-reset" => s.invoke_look_reset(),
        "clip-speed" => s.invoke_speed_set(arg.parse().unwrap_or(100.0)),
        "speed-key" => s.invoke_speed_key_toggle(),
        "key-jump" => s.invoke_key_jump(arg.parse().unwrap_or(1)),
        "volume" | "fade-in" | "fade-out" | "crossfade" => {
            let which = ["volume", "fade-in", "fade-out", "crossfade"].iter().position(|w| *w == cmd).unwrap_or(0);
            s.invoke_clip_set(which as i32, arg.parse().unwrap_or(0.0), true);
        }
        "add-title" => s.invoke_add_title(),
        "add-crossfade" => s.invoke_crossfade(),
        "title-text" => s.invoke_title_text(arg.replace("\\n", "\n").into(), true),
        "title" => {
            let (key, v) = arg.split_once(' ').unwrap_or((arg, "0"));
            s.invoke_title_set(key.into(), v.trim().parse().unwrap_or(0.0), true);
        }
        "title-color" => {
            if let Some([r, g, b]) = srl_runner::overlay::parse_hex(arg) {
                s.invoke_title_color(slint::Color::from_rgb_u8(r, g, b), true);
            }
        }
        "title-font" => s.invoke_title_font(arg.into()),
        "split" => s.invoke_split(),
        "delete" => s.invoke_delete(false),
        "ripple" => s.invoke_delete(true),
        "undo" => s.invoke_undo(),
        "redo" => s.invoke_redo(),
        "fit" => s.invoke_fit(),
        "new-project" => s.invoke_new_project(),
        "open-project" => super::projects::open_file(ui, &PathBuf::from(arg)),
        "open-recent" => s.invoke_open_recent(arg.parse().unwrap_or(0)),
        "save" => s.invoke_save(),
        "save-as" => super::projects::save_as(ui, PathBuf::from(arg)),
        "key" => {
            use slint::platform::{Key, WindowEvent};
            // "Ctrl+s": the key with Ctrl held.
            let (ctrl, arg) = match arg.strip_prefix("Ctrl+") {
                Some(k) => (Some(slint::SharedString::from(Key::Control)), k),
                None => (None, arg),
            };
            if let Some(c) = &ctrl {
                ui.window().dispatch_event(WindowEvent::KeyPressed { text: c.clone() });
            }
            let text: slint::SharedString = match arg {
                "Escape" => Key::Escape.into(),
                "Return" => Key::Return.into(),
                "Delete" => Key::Delete.into(),
                "Left" => Key::LeftArrow.into(),
                "Right" => Key::RightArrow.into(),
                "Home" => Key::Home.into(),
                "End" => Key::End.into(),
                "Space" => " ".into(),
                t => t.into(),
            };
            ui.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            ui.window().dispatch_event(WindowEvent::KeyReleased { text });
            if let Some(c) = ctrl {
                ui.window().dispatch_event(WindowEvent::KeyReleased { text: c });
            }
        }
        "export" => {
            let mut it = arg.split_whitespace();
            let path = PathBuf::from(it.next().unwrap_or("out/app-test/export.mkv"));
            // A preset given sets the column to it; without one, as the column is.
            if let Some(set) = it.next().and_then(srl_editor::export::Settings::parse) {
                super::export::show_settings(ui, &set);
            }
            super::start_export(ui, path);
        }
        "project" => ED.with(|e| {
            let e = e.borrow();
            let p = &e.project;
            eprintln!(
                "test: project {} | {} clips on all tracks, {} | playhead {} | selected {:?} | undo {} | range {:?}",
                p.name,
                p.tracks.iter().map(|t| t.clips.len()).sum::<usize>(),
                p.duration().label(),
                e.playhead.label(),
                e.selected.map(|c| c.0),
                e.history.can_undo(),
                p.range.map(|(a, b)| format!("{} – {}", a.label(), b.label()))
            );
            for (k, tr, c) in p.tracks.iter().enumerate().flat_map(|(k, t)| t.clips.iter().map(move |c| (k, t, c))) {
                let lane = k - p.tracks_of(tr.kind).start + 1;
                let name = p.media(c.media).map(|m| m.name()).unwrap_or_default();
                let place: Vec<String> = srl_editor::project::Setting::ALL
                    .iter()
                    .map(|&s| {
                        let v = c.placement.get(s);
                        let keys = v.keys.iter().map(|(t, x)| format!("{}={x:.2}", c.timeline(*t).label()));
                        let keys: Vec<String> = keys.collect();
                        if keys.is_empty() {
                            format!("{} {:.2}", s.name(), v.value)
                        } else {
                            format!("{} [{}]", s.name(), keys.join(" "))
                        }
                    })
                    .collect();
                let speed = if c.speed.keys.is_empty() {
                    format!("{} %", c.speed.value)
                } else {
                    let keys = c.speed.keys.iter().map(|(t, x)| format!("{}={x}", c.timeline(*t).label()));
                    format!("keys [{}]", keys.collect::<Vec<_>>().join(" "))
                };
                // A title has no source to take a part of (its source times mean nothing).
                let part = if tr.kind == srl_editor::project::TrackKind::Text {
                    String::new()
                } else {
                    format!(" from {} to {}", c.from.label(), c.source_end().label())
                };
                eprintln!(
                    "test:   {:?} {lane} clip {}: {} – {} {name}{part}, speed {speed}, crossfade {:.2} s, fades {:.2}/{:.2} s, volume {}, link {:?}, {}",
                    tr.kind,
                    c.id.0,
                    c.at.label(),
                    c.end().label(),
                    c.crossfade.secs(),
                    c.fade_in.secs(),
                    c.fade_out.secs(),
                    c.volume,
                    c.link,
                    place.join(", ")
                );
                if !c.colour.is_neutral() {
                    let set = srl_editor::project::Grade::ALL.iter().filter(|&&g| c.colour.get(g) != 0);
                    let set: Vec<String> = set.map(|&g| format!("{} {}", g.name(), c.colour.get(g))).collect();
                    eprintln!("test:     colour {}", set.join(", "));
                }
                if !c.look.is_neutral() {
                    eprintln!("test:     look {}", c.look.to_json());
                }
            }
            eprintln!("test: export note: {}", s.get_export_note());
        }),
        _ => return false,
    }
    true
}
