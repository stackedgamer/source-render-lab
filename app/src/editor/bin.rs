// The media list: the project's files and the queue's finished renders that
// aren't in it yet. Add puts one after the last clip; × takes one away.

use super::{edit, viewer, EditorOf, ED};
use crate::queue::{State, APP};
use crate::runner::job_json;
use crate::settings::effective;
use crate::{lab_dir, AppWindow, BinItem, StateOf};
use slint::{ComponentHandle, ModelRc, VecModel};
use srl_editor::edit as ops;
use srl_editor::media::probe::probe;
use srl_editor::project::{Media, MediaId, Origin};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// What a row of the list is.
#[derive(Clone)]
enum Entry {
    Media(MediaId),
    /// A queue item's render (by the item's id), or one of its camera paths' (its number).
    Render(u64, Option<u32>),
}

/// The files the editor takes (Open files, a drop on the window).
pub(crate) const MEDIA_EXTENSIONS: &[&str] =
    &["mkv", "mp4", "mov", "webm", "avi", "mp3", "wav", "flac", "ogg", "opus", "m4a", "aac"];

thread_local! {
    static ROWS: RefCell<Vec<Entry>> = const { RefCell::new(vec![]) };
    /// Queue renders taken off the list (by item id and camera path) while the app runs.
    static HIDDEN: RefCell<HashSet<(u64, Option<u32>)>> = RefCell::new(HashSet::new());
}

pub(super) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.editor().on_shown({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                show(&ui);
                super::show_playhead(&ui, true);
            }
        }
    });
    ui.editor().on_bin_add({
        let weak = weak.clone();
        move |i| {
            let Some(ui) = weak.upgrade() else { return };
            match ROWS.with(|r| r.borrow().get(i as usize).cloned()) {
                Some(Entry::Media(id)) => {
                    edit(&ui, |e| add_clip(e, id));
                    super::timeline::reveal_end(&ui);
                }
                Some(Entry::Render(id, no)) => {
                    if let Some((path, origin)) = render(id, no) {
                        add_file(&ui, &path, Some(origin), true);
                    }
                }
                None => {}
            }
        }
    });
    ui.editor().on_bin_remove({
        let weak = weak.clone();
        move |i| {
            let Some(ui) = weak.upgrade() else { return };
            match ROWS.with(|r| r.borrow().get(i as usize).cloned()) {
                Some(Entry::Media(id)) => {
                    let (name, used) = ED.with(|e| {
                        let p = &e.borrow().project;
                        let used = p.tracks.iter().flat_map(|t| &t.clips).any(|c| c.media == id);
                        (p.media(id).map(|m| m.name()).unwrap_or_default(), used)
                    });
                    edit(&ui, |e| ops::remove_media(&mut e.project, id));
                    let what = if used { " and its clips" } else { "" };
                    crate::toast::toast_for(&ui, &format!("Removed {name}{what} · Ctrl+Z brings it back"), 4000);
                }
                Some(Entry::Render(id, no)) => {
                    HIDDEN.with(|h| h.borrow_mut().insert((id, no)));
                    show(&ui);
                }
                None => {}
            }
        }
    });
    // A finished render's Edit button in the queue: onto the timeline's end.
    ui.state().on_open_in_editor({
        let weak = weak.clone();
        move |i| {
            let Some(ui) = weak.upgrade() else { return };
            let id = APP.with(|a| a.borrow().items.get(i as usize).map(|it| it.id));
            if let Some((path, origin)) = id.and_then(|id| render(id, None)) {
                ui.state().set_mode(1);
                add_file(&ui, &path, Some(origin), true);
            }
        }
    });
    ui.editor().on_open_files(move || {
        let weak = weak.clone();
        std::thread::spawn(move || {
            let Some(files) = rfd::FileDialog::new()
                .set_title("Add videos or music to the project")
                .add_filter("Videos and sound", MEDIA_EXTENSIONS)
                .set_directory(lab_dir().join("out"))
                .pick_files()
            else {
                return;
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    for f in files {
                        add_file(&ui, &f, None, false);
                    }
                }
            });
        });
    });
}

fn add_clip(e: &mut super::Ed, id: MediaId) -> bool {
    match ops::add(&mut e.project, id, None) {
        Some(c) => {
            e.selected = Some(c);
            true
        }
        None => false,
    }
}

/// Adds a video file to the project (and to the timeline's end if `place`).
/// False if it can't be read.
pub(crate) fn add_file(ui: &AppWindow, path: &Path, origin: Option<Origin>, place: bool) -> bool {
    let m = match probe(path) {
        Ok(m) => Media { origin, ..m },
        Err(e) => {
            crate::toast::toast_for(ui, &format!("Can't use this video: {e}"), 6000);
            return false;
        }
    };
    viewer().prepare(&m);
    edit(ui, |e| {
        let id = e.project.add_media(m);
        if place {
            add_clip(e, id);
        }
        true
    });
    super::timeline::reveal_end(ui);
    true
}

/// The queue's renders that are done: (item id, camera path, video, its name, a line about it).
fn renders() -> Vec<(u64, Option<u32>, PathBuf, String, String)> {
    APP.with(|a| {
        let mut out = vec![];
        for it in &a.borrow().items {
            let file = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if let Some(o) = it.output.clone().filter(|o| it.state == State::Done && o.exists()) {
                let len = srl_editor::time::Time::from_secs(it.clip_secs()).label();
                out.push((it.id, None, o.clone(), file(&o), format!("From the queue · {len}")));
            }
            let (run, stv) = (it.clip_secs(), it.kind == crate::queue::Kind::SourceTv);
            for p in &it.paths {
                if let Some(d) = p.done.clone().filter(|d| d.exists()) {
                    let name = format!("{} · camera path #{}", it.name, p.no);
                    let part = p.part(run, stv).map(|(a, b)| srl_editor::time::Time::from_secs(b - a).label());
                    out.push((it.id, Some(p.no), d, name, format!("Camera path · {}", part.unwrap_or_default())));
                }
            }
        }
        out
    })
}

/// A queue item's render (`no`: its camera path's) and what it was made from (the recording, its part, the job).
pub(crate) fn render(id: u64, no: Option<u32>) -> Option<(PathBuf, Origin)> {
    APP.with(|a| {
        let a = a.borrow();
        let (i, it) = a.items.iter().enumerate().find(|(_, it)| it.id == id)?;
        let settings = effective(&a.defaults, &it.over, it.mask);
        let Some(no) = no else {
            let job = job_json(&[(i, it.clone(), settings)], false)["jobs"][0].clone();
            return Some((
                it.output.clone()?,
                Origin { recording: it.path.clone(), start: it.start, end: it.end, job },
            ));
        };
        let p = it.paths.iter().find(|p| p.no == no)?;
        let job = crate::runner::path_job(i, it, &settings, p)?;
        let (start, end) = (job["start"].as_f64()?, job["end"].as_f64()?);
        Some((p.done.clone()?, Origin { recording: it.path.clone(), start, end, job }))
    })
}

pub(super) fn show(ui: &AppWindow) {
    let (mut rows, mut items) = (vec![], vec![]);
    ED.with(|e| {
        let p = &e.borrow().project;
        for m in p.media.iter().filter(|m| m.title.is_none()) {
            let meta = if !m.path.exists() {
                "Can't find this file".to_string()
            } else if m.video {
                format!("{} · {}×{} · {} fps", m.duration.label(), m.width, m.height, m.rate.label())
            } else {
                format!("{} · sound only (music track)", m.duration.label())
            };
            rows.push(Entry::Media(m.id));
            items.push(BinItem { name: m.name().into(), meta: meta.into(), queue: false });
        }
        for (id, no, path, name, meta) in renders() {
            if HIDDEN.with(|h| h.borrow().contains(&(id, no))) {
                continue;
            }
            if p.media.iter().any(|m| m.path == srl_runner::session::full_path(&path).unwrap_or(path.clone())) {
                continue;
            }
            rows.push(Entry::Render(id, no));
            items.push(BinItem { name: name.into(), meta: meta.into(), queue: true });
        }
    });
    ROWS.with(|r| *r.borrow_mut() = rows);
    ui.editor().set_bin(ModelRc::new(VecModel::from(items)));
}

/// The queue changed (a render finished): its renders in the list.
pub(crate) fn queue_changed(ui: &AppWindow) {
    show(ui);
}
