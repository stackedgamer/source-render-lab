// Files dragged onto the window from the desktop: replays and demos go into the
// render queue, videos and sound into the editor's media list, whichever screen
// is shown. A dropped folder gives the files directly in it.

use crate::editor::{add_file, MEDIA_EXTENSIONS};
use crate::toast::toast_for;
use crate::{queue, AppWindow, StateOf};
use slint::winit_030::{winit::event::WindowEvent, EventResult, WinitWindowAccessor};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

thread_local! {
    /// What is held over the window (winit says it one file at a time).
    static HOVER: RefCell<Vec<PathBuf>> = const { RefCell::new(vec![]) };
    /// Dropped and not yet handled: a drop of several files comes as several
    /// events, handled together a moment later.
    static DROPPED: RefCell<Vec<PathBuf>> = const { RefCell::new(vec![]) };
    static TIMER: slint::Timer = slint::Timer::default();
}

#[derive(PartialEq)]
enum Goes {
    Queue,
    Editor,
    Nowhere,
}

fn goes(p: &Path) -> Goes {
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "replay" | "dem" | "mtv" | "rec" => Goes::Queue,
        e if MEDIA_EXTENSIONS.contains(&e) => Goes::Editor,
        _ => Goes::Nowhere,
    }
}

/// The files themselves: a folder's files (not its folders), sorted by name.
fn files(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = vec![];
    for p in paths {
        if p.is_dir() {
            let mut inside: Vec<PathBuf> = std::fs::read_dir(p)
                .map(|rd| rd.flatten().map(|f| f.path()).filter(|f| f.is_file()).collect())
                .unwrap_or_default();
            inside.sort();
            out.extend(inside);
        } else {
            out.push(p.clone());
        }
    }
    out
}

/// The line shown while files are held over the window.
fn hint(paths: &[PathBuf]) -> String {
    let all = files(paths);
    let queue = all.iter().any(|p| goes(p) == Goes::Queue);
    let editor = all.iter().any(|p| goes(p) == Goes::Editor);
    match (queue, editor) {
        (true, false) => "Drop to add to the render queue".into(),
        (false, true) => "Drop to add to the editor's media".into(),
        (true, true) => "Drop: replays and demos to the queue, videos and sound to the editor".into(),
        (false, false) => "Only replays, demos, videos and sound files can be added".into(),
    }
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// Handles everything dropped so far.
pub(crate) fn take(ui: &AppWindow, dropped: Vec<PathBuf>) {
    let all = files(&dropped);
    let (mut to_queue, mut to_editor, mut unusable): (Vec<PathBuf>, Vec<PathBuf>, Vec<PathBuf>) =
        (vec![], vec![], vec![]);
    for p in all {
        match goes(&p) {
            Goes::Queue => to_queue.push(p),
            Goes::Editor => to_editor.push(p),
            Goes::Nowhere => unusable.push(p),
        }
    }
    let mut said = vec![];
    // Say where files went when it isn't the screen you're looking at.
    let editing = ui.state().get_mode() == 1;
    if !to_queue.is_empty() && editing {
        said.push(format!("{} added to the render queue", plural(to_queue.len(), "file")));
    }
    let added = to_editor.iter().filter(|p| add_file(ui, p, None, false)).count();
    if added > 0 && !editing {
        said.push(format!("{} added to the editor's media", plural(added, "file")));
    }
    queue::add_paths(ui.as_weak(), to_queue);
    if !unusable.is_empty() {
        let names: Vec<String> =
            unusable.iter().take(3).map(|p| p.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
        let more = if unusable.len() > 3 { format!(" and {} more", unusable.len() - 3) } else { String::new() };
        said.push(format!("Can't add {}{more}", names.join(", ")));
    }
    if !said.is_empty() {
        toast_for(ui, &said.join(" · "), 5000);
    }
}

pub(crate) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.window().on_winit_window_event(move |_, event| {
        let Some(ui) = weak.upgrade() else { return EventResult::Propagate };
        match event {
            WindowEvent::HoveredFile(p) => {
                let text = HOVER.with(|h| {
                    let mut h = h.borrow_mut();
                    h.push(p.clone());
                    hint(&h)
                });
                ui.state().set_drop_hint(text.into());
            }
            WindowEvent::HoveredFileCancelled => {
                HOVER.with(|h| h.borrow_mut().clear());
                ui.state().set_drop_hint("".into());
            }
            WindowEvent::DroppedFile(p) => {
                HOVER.with(|h| h.borrow_mut().clear());
                ui.state().set_drop_hint("".into());
                DROPPED.with(|d| d.borrow_mut().push(p.clone()));
                let weak = ui.as_weak();
                TIMER.with(|t| {
                    t.start(slint::TimerMode::SingleShot, Duration::from_millis(50), move || {
                        let dropped = DROPPED.with(|d| std::mem::take(&mut *d.borrow_mut()));
                        if let Some(ui) = weak.upgrade() {
                            take(&ui, dropped);
                        }
                    })
                });
            }
            _ => {}
        }
        EventResult::Propagate
    });
}
