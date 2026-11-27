// Projects on disk: one JSON file each, new ones in out/app/projects/
// (SRL_APP_CONFIG's projects/ in tests; none under SRL_APP_TEST without it).
// Changes are saved a second later, on Ctrl+S and on exit; Save as… puts the
// project in a file of your choosing and carries on there. The last one opens
// at start; the others opened lately are in the project menu. Undo and redo too.

use super::{bin, refresh, show_playhead, viewer, EditorOf, ED};
use crate::toast::toast_for;
use crate::{out_dir, AppWindow, RecentProject};
use slint::{ComponentHandle, ModelRc, VecModel};
use srl_editor::edit::undo::History;
use srl_editor::project::{file, Project};
use srl_editor::time::Time;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

thread_local! {
    static TIMER: slint::Timer = slint::Timer::default();
    /// The project as last written, so an unchanged one isn't written again.
    static WRITTEN: RefCell<Option<Project>> = const { RefCell::new(None) };
    /// The recent projects the menu shows, in its order.
    static MENU: RefCell<Vec<PathBuf>> = const { RefCell::new(vec![]) };
}

fn dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("SRL_APP_CONFIG") {
        return Some(PathBuf::from(d).join("projects"));
    }
    if std::env::var_os("SRL_APP_TEST").is_some() {
        return None;
    }
    Some(out_dir().join("projects"))
}

/// The projects opened lately (their paths, newest first: the first opens at
/// start), kept beside the projects. Older apps kept only the last one, in
/// the second file (the same format).
const RECENT: &str = "recent-projects.txt";
const LAST_BEFORE: &str = "last-project.txt";
/// How many are kept, and how many the menu shows.
const KEEP: usize = 12;
const SHOWN: usize = 6;

fn recent_paths(d: &Path) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(d.join(RECENT)).or_else(|_| std::fs::read_to_string(d.join(LAST_BEFORE)));
    text.unwrap_or_default().lines().filter(|l| !l.trim().is_empty()).map(PathBuf::from).collect()
}

/// The menu's recent projects: those still there, not the open one.
fn others() -> Vec<PathBuf> {
    let open = ED.with(|e| e.borrow().file.clone());
    dir()
        .map(|d| recent_paths(&d))
        .unwrap_or_default()
        .into_iter()
        .filter(|p| Some(p) != open.as_ref() && p.exists())
        .take(SHOWN)
        .collect()
}

fn show_recent(ui: &AppWindow) {
    let d = dir();
    let shown = others();
    let rows: Vec<RecentProject> = shown
        .iter()
        .map(|p| {
            let parent = p.parent().unwrap_or(Path::new(""));
            RecentProject {
                name: p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default().into(),
                folder: match parent.file_name() {
                    Some(f) if d.as_deref() != Some(parent) => format!("in {}", f.to_string_lossy()).into(),
                    _ => "".into(),
                },
            }
        })
        .collect();
    ui.editor().set_recent(ModelRc::new(VecModel::from(rows)));
    MENU.with(|m| *m.borrow_mut() = shown);
}

/// "Project N", the first N without a file.
fn fresh_name(d: Option<&Path>) -> String {
    (1..).map(|n| format!("Project {n}")).find(|n| d.is_none_or(|d| !d.join(format!("{n}.json")).exists())).unwrap()
}

/// The line under the project's name: where it's saved and when.
fn note(ui: &AppWindow, saved: Option<&str>) {
    let text = ED.with(|e| match &e.borrow().file {
        Some(f) => match saved {
            Some(when) => format!("Saved {when} · {}", f.display()),
            None => format!("Saved as you go · {}", f.display()),
        },
        None => "Not saved (a test run)".to_string(),
    });
    ui.editor().set_project_note(text.into());
}

/// The local time now, "14:05" (chrono reads the time zone the same way on every system).
fn clock() -> String {
    chrono::Local::now().format("%H:%M").to_string()
}

/// Makes `p` the open project (saved at `path`).
fn open(ui: &AppWindow, p: Project, path: Option<PathBuf>) {
    save_now();
    viewer().stop();
    ED.with(|e| {
        let mut e = e.borrow_mut();
        e.project = p.clone();
        e.file = path;
        e.history = History::default();
        e.selected = None;
        e.playhead = Time::ZERO;
        e.drag = None;
    });
    WRITTEN.with(|w| *w.borrow_mut() = Some(p.clone()));
    ui.editor().set_project_name(p.name.clone().into());
    ui.editor().set_aspect(p.width as f32 / p.height as f32);
    note(ui, None);
    remember(ui);
    refresh(ui);
    bin::show(ui);
    ui.editor().invoke_fit();
    show_playhead(ui, true);
}

/// Opens the most recently changed project, or starts a new one.
pub(super) fn open_last(ui: &AppWindow) {
    let d = dir();
    let remembered = d.as_ref().and_then(|d| recent_paths(d).into_iter().find(|p| p.exists()));
    let newest = d.as_ref().and_then(|d| std::fs::read_dir(d).ok()).and_then(|rd| {
        rd.flatten()
            .filter(|f| f.path().extension().is_some_and(|x| x == "json"))
            .max_by_key(|f| f.metadata().and_then(|m| m.modified()).ok())
            .map(|f| f.path())
    });
    if let Some(path) = remembered.or(newest) {
        match file::load(&path) {
            Ok(p) => return open(ui, p, Some(path)),
            Err(e) => toast_for(ui, &format!("Couldn't open your last project: {e}"), 8000),
        }
    }
    new(ui);
}

fn new(ui: &AppWindow) {
    let d = dir();
    let name = fresh_name(d.as_deref());
    let path = d.map(|d| d.join(format!("{name}.json")));
    open(ui, Project::new(&name), path);
}

/// Puts the open project first in the recent list (so it opens again next
/// time) and shows the others in the menu.
fn remember(ui: &AppWindow) {
    if let (Some(d), Some(f)) = (dir(), ED.with(|e| e.borrow().file.clone())) {
        let mut list = recent_paths(&d);
        list.retain(|p| *p != f && p.exists());
        list.insert(0, f);
        list.truncate(KEEP);
        let text: String = list.iter().map(|p| format!("{}\n", p.display())).collect();
        let _ = std::fs::create_dir_all(&d);
        if std::fs::write(d.join(RECENT), text).is_ok() {
            let _ = std::fs::remove_file(d.join(LAST_BEFORE));
        }
    }
    show_recent(ui);
}

/// Writes the project if it changed since it was last written. Err with a
/// message if it couldn't be.
fn write() -> Result<bool, String> {
    let Some((p, path)) = ED.with(|e| {
        let e = e.borrow();
        e.file.clone().map(|f| (e.project.clone(), f))
    }) else {
        return Ok(false);
    };
    if WRITTEN.with(|w| w.borrow().as_ref() == Some(&p)) || (p.media.is_empty() && !path.exists()) {
        return Ok(false);
    }
    file::save(&p, &path).map_err(|e| format!("couldn't save {}: {e}", path.display()))?;
    WRITTEN.with(|w| *w.borrow_mut() = Some(p));
    Ok(true)
}

/// Saves now if anything changed (on exit, and a second after a change).
pub(crate) fn save_now() {
    if let Err(e) = write() {
        eprintln!("app: {e}");
    }
}

fn save_and_say(ui: &AppWindow) {
    match write() {
        Ok(true) => note(ui, Some(&clock())),
        Ok(false) => {}
        Err(e) => ui.editor().set_project_note(format!("Not saved: {e}").into()),
    }
}

pub(super) fn save_soon(ui: &AppWindow) {
    let weak = ui.as_weak();
    TIMER.with(|t| {
        t.start(slint::TimerMode::SingleShot, Duration::from_secs(1), move || {
            if let Some(ui) = weak.upgrade() {
                save_and_say(&ui);
            }
        })
    });
}

/// Saves the project into `path` (named after the file) and carries on there;
/// the file it was in stays as it was.
pub(crate) fn save_as(ui: &AppWindow, path: PathBuf) {
    let path = path.with_extension("json");
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    ED.with(|e| {
        let mut e = e.borrow_mut();
        e.project.name = name.clone();
        e.file = Some(path);
    });
    WRITTEN.with(|w| *w.borrow_mut() = None);
    ui.editor().set_project_name(name.into());
    match write() {
        Ok(_) => note(ui, Some(&clock())),
        Err(e) => ui.editor().set_project_note(format!("Not saved: {e}").into()),
    }
    remember(ui);
}

pub(super) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.editor().on_new_project({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                new(&ui);
            }
        }
    });
    ui.editor().on_save({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                TIMER.with(|t| t.stop());
                match write() {
                    Ok(_) => note(&ui, Some(&clock())),
                    Err(e) => ui.editor().set_project_note(format!("Not saved: {e}").into()),
                }
            }
        }
    });
    ui.editor().on_save_as({
        let weak = weak.clone();
        move || {
            let weak = weak.clone();
            let (name, d) = (ED.with(|e| e.borrow().project.name.clone()), dir());
            std::thread::spawn(move || {
                let mut dialog = rfd::FileDialog::new()
                    .set_title("Save the project as")
                    .add_filter("Projects", &["json"])
                    .set_file_name(format!("{name}.json"));
                if let Some(d) = d {
                    let _ = std::fs::create_dir_all(&d);
                    dialog = dialog.set_directory(d);
                }
                let Some(path) = dialog.save_file() else { return };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        save_as(&ui, path);
                    }
                });
            });
        }
    });
    ui.editor().on_open_recent({
        let weak = weak.clone();
        move |i| {
            let path = MENU.with(|m| m.borrow().get(i as usize).cloned());
            if let (Some(ui), Some(path)) = (weak.upgrade(), path) {
                open_file(&ui, &path);
            }
        }
    });
    ui.editor().on_open_project({
        let weak = weak.clone();
        move || {
            let weak = weak.clone();
            std::thread::spawn(move || {
                let mut dialog = rfd::FileDialog::new().set_title("Open a project").add_filter("Projects", &["json"]);
                if let Some(d) = dir() {
                    dialog = dialog.set_directory(d);
                }
                let Some(path) = dialog.pick_file() else { return };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        open_file(&ui, &path);
                    }
                });
            });
        }
    });
    for redo in [false, true] {
        let weak = weak.clone();
        let f = move || {
            let Some(ui) = weak.upgrade() else { return };
            viewer().stop();
            let done = ED.with(|e| {
                let e = &mut *e.borrow_mut();
                if redo {
                    e.history.redo(&mut e.project)
                } else {
                    e.history.undo(&mut e.project)
                }
            });
            if done {
                refresh(&ui);
                bin::show(&ui);
                show_playhead(&ui, true);
            }
        };
        if redo {
            ui.editor().on_redo(f);
        } else {
            ui.editor().on_undo(f);
        }
    }
}

/// Opens a project file (the Open dialog, the test script).
pub(crate) fn open_file(ui: &AppWindow, path: &Path) {
    match file::load(path) {
        Ok(p) => open(ui, p, Some(path.to_path_buf())),
        Err(e) => toast_for(ui, &format!("Couldn't open the project: {e}"), 8000),
    }
}
