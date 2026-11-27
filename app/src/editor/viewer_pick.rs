// Dragging clips in the viewer: a press picks the clip in front under the
// mouse (text before pictures) and a drag moves it, as the X and Y
// sliders do (a key at the playhead once it is animated). The selected clip's
// box is outlined on the picture.

use super::inspector::place_edit;
use super::{EditorOf, ED};
use crate::AppWindow;
use slint::{ComponentHandle, ModelRc, VecModel};
use srl_editor::compose::{self, Titles};
use srl_editor::edit as ops;
use srl_editor::project::{ClipId, Project, Setting};
use srl_editor::time::Time;
use std::cell::{Cell, RefCell};

/// The size boxes are measured at: the viewer's (titles are drawn at it).
const AT_W: u32 = 1280;

thread_local! {
    static TITLES: RefCell<Titles> = RefCell::default();
    /// The clip being dragged and its X and Y when the press came.
    static DRAGGING: Cell<Option<(f64, f64)>> = const { Cell::new(None) };
}

fn boxes(p: &Project, t: Time) -> Vec<(ClipId, [f64; 4])> {
    let (w, h) = compose::fit(p, AT_W);
    TITLES.with(|ti| compose::boxes(p, t, w, h, &mut ti.borrow_mut()))
}

/// Outlines the selected clip where it is at the playhead (nothing if it isn't showing).
pub(super) fn show_box(ui: &AppWindow) {
    let b = ED.with(|e| {
        let e = e.borrow();
        let id = e.selected?;
        boxes(&e.project, e.playhead).into_iter().find(|&(c, _)| c == id).map(|(_, b)| b)
    });
    // Held to the picture: the outline of a zoomed-in clip runs along its edges.
    let v: Vec<f32> = b.map(|b| b.iter().map(|&x| x.clamp(0.0, 1.0) as f32).collect()).unwrap_or_default();
    ui.editor().set_sel_box(ModelRc::new(VecModel::from(v)));
}

pub(super) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.editor().on_viewer_press({
        let weak = weak.clone();
        move |x, y| {
            let Some(ui) = weak.upgrade() else { return };
            let (x, y) = (x as f64, y as f64);
            let (picked, t, sel) = ED.with(|e| {
                let e = e.borrow();
                let picked = boxes(&e.project, e.playhead)
                    .into_iter()
                    .find(|(_, b)| x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3])
                    .map(|(id, _)| id);
                (picked, e.playhead, e.selected)
            });
            let Some(id) = picked else {
                DRAGGING.set(None);
                return;
            };
            if sel != Some(id) {
                ui.editor().invoke_select(id.0 as i32);
            }
            let at = ED.with(|e| {
                let p = &e.borrow().project;
                let c = p.clip(id)?;
                let s = c.source(p.rate.snap(t).clamp(c.at, c.end() - p.rate.frame()));
                Some((c.placement.x.at(s), c.placement.y.at(s)))
            });
            DRAGGING.set(at);
        }
    });
    ui.editor().on_viewer_drag(move |dx, dy, done| {
        let (Some(ui), Some((x0, y0))) = (weak.upgrade(), DRAGGING.get()) else { return };
        place_edit(&ui, done, |p, id, t| {
            ops::set_setting(p, id, Setting::X, t, x0 + dx as f64);
            ops::set_setting(p, id, Setting::Y, t, y0 + dy as f64)
        });
        if done {
            DRAGGING.set(None);
        }
    });
}
