// Render: the page's camera path rendered over its own part into a video of its own (in the Media list), and a project clip of its video before then showing the new one.

use super::{CameraOf, Rendering, PAGE};
use crate::editor::{edit, viewer, ED};
use crate::queue::{Kind, APP};
use crate::AppWindow;
use slint::ComponentHandle;
use srl_editor::media::probe::probe;
use srl_editor::project::Media;
use srl_editor::time::Time;
use srl_runner::camera::Speed;
use std::cell::RefCell;
use std::path::PathBuf;

/// A part of the run, seconds from the item's start.
type Part = (f64, f64);

thread_local! {
    /// Renders started here: the queue item, its camera path, and the video the path had before.
    static WAITING: RefCell<Vec<(u64, u32, Option<PathBuf>)>> = const { RefCell::new(vec![]) };
}

/// The page's camera path as its render sees it: its number, whether its video shows its keys as they
/// are, its render going on, and the part of the run it renders (None: nothing set up yet).
fn path_now(item: u64, no: u32) -> Option<(bool, Rendering, Option<Part>)> {
    APP.with(|a| {
        let a = a.borrow();
        let it = a.items.iter().find(|it| it.id == item)?;
        let p = it.paths.iter().find(|p| p.no == no)?;
        let (run, stv) = (it.clip_secs(), it.kind == Kind::SourceTv);
        Some((p.up_to_date(run, stv), p.render.clone(), p.part(run, stv)))
    })
}

/// The page's Render bar: the button's words, whether it can render, whether it is rendering, the line over it.
/// The button says the video's length (`video`, seconds: slow motion and freezes counted), as the line under it.
pub(super) fn bar(item: u64, no: u32, video: f64) -> (String, bool, bool, String) {
    let Some((fresh, render, part)) = path_now(item, no) else { return Default::default() };
    let len = part.map(|_| super::show::secs(video));
    match render {
        Rendering::At(f) => {
            ("Rendering…".into(), false, true, format!("Rendering camera path #{no} in the game… {:.0} %", f * 100.0))
        }
        _ if part.is_none() => {
            ("Render".into(), false, false, "Put a shot or slow motion on the timeline: only that part renders.".into())
        }
        Rendering::Failed(e) => {
            (format!("Render {}", len.unwrap_or_default()), true, false, format!("The render failed: {e}"))
        }
        Rendering::No if fresh => (
            format!("Render again {}", len.unwrap_or_default()),
            true,
            false,
            format!("Camera path #{no} is rendered: it's in Media on the Edit screen."),
        ),
        Rendering::No => (format!("Render {}", len.unwrap_or_default()), true, false, String::new()),
    }
}

/// Renders the page's camera path alone, over its own part.
pub(super) fn start(ui: &AppWindow) {
    let Some((item, no)) = PAGE.with(|p| p.borrow().as_ref().map(|p| (p.item, p.no))) else { return };
    if APP.with(|a| a.borrow().render.is_some()) {
        crate::toast::toast_for(ui, "The queue is rendering: try again when it's done", 4000);
        return;
    }
    check(ui, item, no, None);
}

/// Renders into `dir` (None: the render folder), asking first when that would replace a video there: its
/// clips on the timeline would show the new one, and Ctrl+Z couldn't bring the old one back.
fn check(ui: &AppWindow, item: u64, no: u32, dir: Option<PathBuf>) {
    let Some(planned) = crate::runner::path_output(item, no) else { return render(ui, item, no, dir) };
    let (Some(name), Some(folder)) = (planned.file_name(), dir.clone().or(planned.parent().map(PathBuf::from))) else {
        return render(ui, item, no, dir);
    };
    if !folder.join(name).exists() {
        return render(ui, item, no, dir);
    }
    let body = format!(
        "Its video is already in {}:\n{}\n\nRendering it there replaces that file, and Ctrl+Z on the timeline \
         can't bring the old one back. Pick another folder to keep both.",
        folder.display(),
        name.to_string_lossy()
    );
    let title = format!("Render camera path #{no} again?");
    crate::ask::ask(ui, &title, &body, &["Choose a folder…", "Replace it"], move |ui, answer| {
        if answer == 1 {
            return render(ui, item, no, Some(folder.clone()));
        }
        let (weak, start) = (ui.as_weak(), folder.clone());
        // The dialog on its own thread, as the other pickers: it blocks.
        std::thread::spawn(move || {
            let Some(dir) = rfd::FileDialog::new().set_title("Render to").set_directory(start).pick_folder() else {
                return;
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    check(&ui, item, no, Some(dir));
                }
            });
        });
    });
}

fn render(ui: &AppWindow, item: u64, no: u32, dir: Option<PathBuf>) {
    // One game at a time: the viewfinder's closes first.
    super::live::close_game(ui);
    let before = APP.with(|a| {
        let a = a.borrow();
        a.items.iter().find(|it| it.id == item)?.paths.iter().find(|p| p.no == no)?.done.clone()
    });
    if crate::runner::start_render_of_path(ui, item, no, dir) {
        WAITING.with(|w| {
            let mut w = w.borrow_mut();
            w.retain(|(i, n, _)| (*i, *n) != (item, no));
            w.push((item, no, before));
        });
    }
    super::push(ui);
}

/// The queue's render moved on (`finished`: a job ended: its item, camera path, and video if made): the
/// page follows it, and a camera path's new video takes the place of its old one in the project.
pub(crate) fn render_event(ui: &AppWindow, finished: Option<(u64, Option<u32>, Option<PathBuf>)>) {
    if let Some((item, Some(no), output)) = finished {
        rendered(ui, item, no, output);
    }
    if ui.camera().get_open() {
        super::push(ui);
    }
}

fn rendered(ui: &AppWindow, item: u64, no: u32, output: Option<PathBuf>) {
    let before = WAITING.with(|w| {
        let mut w = w.borrow_mut();
        let i = w.iter().position(|(i, n, _)| (*i, *n) == (item, no))?;
        Some(w.remove(i).2)
    });
    let (Some(before), Some(_)) = (before, output) else { return };
    let Some((path, origin)) = crate::editor::bin::render(item, Some(no)) else { return };
    // A video written over an older one: its scrubbing copy is made again.
    viewer().forget(&path);
    // A clip of the video before: the new one in its place (same moments of the run).
    let old = before.and_then(|b| {
        ED.with(|e| e.borrow().project.media.iter().find(|m| super::same_file(&m.path, &b)).map(|m| m.id))
    });
    let Some(media) = old else {
        crate::toast::toast_for(ui, &format!("Camera path #{no} rendered: it's in Media on the Edit screen"), 6000);
        return;
    };
    let new = match probe(&path) {
        Ok(m) => Media { origin: Some(origin.clone()), ..m },
        Err(e) => {
            crate::toast::toast_for(ui, &format!("Can't use the new render: {e}"), 6000);
            return;
        }
    };
    // Old video time → the run's time → new video time; a clip from the video's start or to its end
    // keeps doing so.
    let Some((start, ticks, rate)) =
        APP.with(|a| a.borrow().items.iter().find(|it| it.id == item).map(|it| (it.start, it.ticks, it.tickrate)))
    else {
        return;
    };
    // A moment of the file (its units) as the run's seconds.
    let run_secs = move |v: f64| if ticks { (v - start) / rate } else { v - start };
    let part_of = |m: &Media| {
        let o = m.origin.as_ref()?;
        let speed = o.job.get("speed").and_then(|s| Speed::from_json(s).ok()).unwrap_or_default();
        let (a, b) = (run_secs(o.start), run_secs(o.end));
        Some((a, speed.timeline((b - a).max(0.1)), m.duration))
    };
    let Some((old_from, before, old_len)) = ED.with(|e| e.borrow().project.media(media).and_then(part_of)) else {
        return;
    };
    let Some((new_from, after, new_len)) = part_of(&new) else { return };
    let Some((_, shown, _)) = part_of(&new) else { return };
    let map = move |t: Time| {
        if t <= Time::ZERO {
            return Time::ZERO;
        }
        if t >= old_len {
            return new_len;
        }
        let run = old_from + before.game_at(t.secs());
        Time::from_secs(after.video_at((run - new_from).max(0.0))).min(new_len)
    };
    viewer().prepare(&new);
    edit(ui, |e| srl_editor::edit::replace_media(&mut e.project, media, new, map));
    PAGE.with(|p| {
        if let Some(p) = p.borrow_mut().as_mut().filter(|p| p.media == Some(media)) {
            p.shown = shown;
            p.shown_from = new_from;
        }
    });
    crate::toast::toast_for(
        ui,
        &format!("Camera path #{no} rendered: its clips show it · Ctrl+Z on the timeline brings the old one back"),
        6000,
    );
    if ui.camera().get_open() {
        super::show_picture(ui);
    }
}
