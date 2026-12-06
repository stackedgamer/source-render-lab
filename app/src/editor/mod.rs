// The Edit screen: the editor crate's project, drawn and edited. The window is
// ui/editor/ (EditorState); every change goes through the crate's named edits,
// and `edit` keeps the undo history.

mod bin;
pub(crate) mod camera;
mod colour;
mod export;
mod gpu;
mod inspector;
mod look;
mod playback;
mod projects;
mod sound_card;
mod sound_out;
mod test_input;
mod test_steps;
mod timeline;
mod viewer_pick;

pub(crate) use bin::{add_file, queue_changed, MEDIA_EXTENSIONS};
pub(crate) use export::start_export;
pub(crate) use gpu::rendering as gpu_rendering;
pub(crate) use projects::save_now;
pub(crate) use test_steps::step as test_step;

use crate::{AppWindow, EditorState};
use playback::Viewer;
use slint::ComponentHandle;
use srl_editor::edit::undo::History;
use srl_editor::project::{ClipId, Project};
use srl_editor::time::Time;
use std::cell::RefCell;
use std::path::PathBuf;

pub(crate) struct Ed {
    pub(crate) project: Project,
    pub(crate) history: History,
    /// Where the project is saved (None: a test run without a config folder).
    pub(crate) file: Option<PathBuf>,
    pub(crate) selected: Option<ClipId>,
    /// Clips picked besides the selected one (Ctrl+click), to link them.
    pub(crate) picked: Vec<ClipId>,
    pub(crate) playhead: Time,
    /// The project as it was when the drag in progress started.
    pub(crate) drag: Option<Project>,
    pub(crate) viewer: Option<Viewer>,
    /// What Copy took (kept across projects).
    pub(crate) clipboard: srl_editor::edit::Clipboard,
}

thread_local! {
    pub(crate) static ED: RefCell<Ed> = RefCell::new(Ed {
        project: Project::new("Project 1"),
        history: History::default(),
        file: None,
        selected: None,
        picked: vec![],
        playhead: Time::ZERO,
        drag: None,
        viewer: None,
        clipboard: Default::default(),
    });
}

/// Shorthand for the editor's state: `ui.editor().set_playing(true)`.
pub(crate) trait EditorOf {
    fn editor(&self) -> EditorState<'_>;
}

impl EditorOf for AppWindow {
    fn editor(&self) -> EditorState<'_> {
        self.global::<EditorState>()
    }
}

pub(crate) fn viewer() -> Viewer {
    ED.with(|e| e.borrow().viewer.clone()).expect("editor started")
}

/// Sets up the editor: its viewer, its callbacks, the last project.
pub(crate) fn start(ui: &AppWindow) {
    ED.with(|e| e.borrow_mut().viewer = Some(Viewer::new(ui.as_weak())));
    gpu::start(ui);
    ui.editor().on_tick_label(|t, step| {
        let t = Time::from_secs(t as f64).label();
        // 1:05.25 → 1:05 when the ticks are whole seconds.
        if step >= 1.0 {
            t.split('.').next().unwrap_or("").into()
        } else if step == 0.25 {
            t.into()
        } else {
            t[..t.len() - 1].into()
        }
    });
    timeline::wire(ui);
    bin::wire(ui);
    inspector::wire(ui);
    colour::wire(ui);
    look::wire(ui);
    camera::wire(ui);
    export::wire(ui);
    playback::wire(ui);
    projects::wire(ui);
    viewer_pick::wire(ui);
    projects::open_last(ui);
}

/// An edit: `f` changes the project; if it did, the project before it goes
/// into the undo history. Playback stops first.
pub(crate) fn edit(ui: &AppWindow, f: impl FnOnce(&mut Ed) -> bool) {
    viewer().stop();
    let changed = ED.with(|e| {
        let mut e = e.borrow_mut();
        settle(&mut e);
        let before = e.project.clone();
        let changed = f(&mut e) && e.project != before;
        if changed {
            e.history.record(before);
        }
        changed
    });
    if changed {
        refresh(ui);
        bin::show(ui);
        show_playhead(ui, true);
    }
}

/// Ends a change left open (typing in a title's text, then clicking away
/// before the field noticed) as one undo step.
pub(crate) fn settle(e: &mut Ed) {
    if let Some(before) = e.drag.take() {
        if before != e.project {
            e.history.record(before);
        }
    }
}

/// A change made while dragging (a clip, a slider): `f` is applied to the
/// project as it was when the drag started, each time; on release (`done`)
/// the whole drag becomes one undo step.
pub(crate) fn live_edit(ui: &AppWindow, done: bool, f: impl FnOnce(&mut Ed, &Project) -> Project) {
    viewer().stop();
    let changed = ED.with(|e| {
        let e = &mut *e.borrow_mut();
        let before = e.drag.get_or_insert_with(|| e.project.clone()).clone();
        e.project = f(e, &before);
        if !done {
            return false;
        }
        e.drag = None;
        let changed = before != e.project;
        if changed {
            e.history.record(before);
        }
        changed
    });
    refresh(ui);
    if done && changed {
        show_playhead(ui, true);
    }
}

/// What the window shows of the project, after any change; saved a second later.
pub(crate) fn refresh(ui: &AppWindow) {
    ED.with(|e| {
        let mut e = e.borrow_mut();
        let sel = e.selected.filter(|&id| e.project.clip(id).is_some());
        e.selected = sel;
        let picked: Vec<ClipId> =
            e.picked.iter().copied().filter(|&id| sel.is_some() && e.project.clip(id).is_some()).collect();
        e.picked = picked;
        let end = e.project.duration();
        if e.playhead > end {
            e.playhead = end;
        }
    });
    timeline::show(ui);
    inspector::show(ui);
    projects::save_soon(ui);
}

/// The picture at the playhead (`exact`: full quality, else the scrubbing copy
/// if it has the frame), and the playhead on the timeline.
pub(crate) fn show_playhead(ui: &AppWindow, exact: bool) {
    let (p, t) = ED.with(|e| {
        let e = e.borrow();
        (e.project.clone(), e.playhead)
    });
    show_time(ui, t, p.duration());
    viewer().show(&as_viewed(ui, p), t, exact);
}

/// The project as the viewer shows it: without its effects while they are
/// switched off there (the export always has them).
pub(crate) fn as_viewed(ui: &AppWindow, p: Project) -> Project {
    if ui.editor().get_effects() {
        p
    } else {
        p.without_effects()
    }
}

/// The playhead at `t` (of `end`) on the timeline and in the time label, and
/// the selected clip's settings there.
pub(crate) fn show_time(ui: &AppWindow, t: Time, end: Time) {
    ui.editor().set_playhead(t.secs() as f32);
    ui.editor().set_time_label(format!("{} / {}", t.label(), end.label()).into());
    inspector::show_placement(ui);
}
