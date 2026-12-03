// Dragging clips in the viewer: a press picks the clip in front under the
// mouse (text before pictures) and a drag moves it, as the X and Y
// sliders do (a key at the playhead once it is animated); Esc puts it back.
// Ctrl+wheel resizes the selected clip, Alt+arrows nudge it. Its box is
// outlined on the picture.

use super::inspector::place_edit;
use super::{refresh, show_playhead, viewer, EditorOf, ED};
use crate::drag_snap::{land, Step};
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
    /// The clip being dragged: its X and Y when the press came, and its box then.
    static DRAGGING: Cell<Option<Press>> = const { Cell::new(None) };
}

#[derive(Clone, Copy)]
struct Press {
    x: f64,
    y: f64,
    b: [f64; 4],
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
                    .find(|(_, b)| x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3]);
                (picked, e.playhead, e.selected)
            });
            let Some((id, b)) = picked else {
                DRAGGING.set(None);
                return;
            };
            if sel != Some(id) {
                ui.editor().invoke_select(id.0 as i32);
            }
            let at = ED.with(|e| {
                let p = &e.borrow().project;
                Some(Press { x: setting_at(p, id, t, Setting::X)?, y: setting_at(p, id, t, Setting::Y)?, b })
            });
            DRAGGING.set(at);
        }
    });
    ui.editor().on_viewer_drag({
        let weak = weak.clone();
        move |dx, dy, straight, snap, reach_x, reach_y, done| {
            let (Some(ui), Some(press)) = (weak.upgrade(), DRAGGING.get()) else { return };
            let step = Step {
                b: press.b,
                dx: dx as f64,
                dy: dy as f64,
                straight,
                snap,
                reach: (reach_x as f64, reach_y as f64),
            };
            let l = land(&step);
            place_edit(&ui, done, |p, id, t| {
                ops::set_setting(p, id, Setting::X, t, press.x + l.dx);
                ops::set_setting(p, id, Setting::Y, t, press.y + l.dy)
            });
            let guide = |g: Option<f64>| if done { -1.0 } else { g.map_or(-1.0, |g| g as f32) };
            ui.editor().set_guide_x(guide(l.guide_x));
            ui.editor().set_guide_y(guide(l.guide_y));
            if done {
                DRAGGING.set(None);
            }
        }
    });
    ui.editor().on_viewer_cancel({
        let weak = weak.clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            DRAGGING.set(None);
            ui.editor().set_guide_x(-1.0);
            ui.editor().set_guide_y(-1.0);
            viewer().stop();
            ED.with(|e| {
                let e = &mut *e.borrow_mut();
                if let Some(before) = e.drag.take() {
                    e.project = before;
                }
            });
            refresh(&ui);
            show_playhead(&ui, true);
        }
    });
    ui.editor().on_viewer_resize({
        let weak = weak.clone();
        move |grow| {
            let Some(ui) = weak.upgrade() else { return };
            let by = if grow { 1.1 } else { 1.0 / 1.1 };
            place_edit(&ui, true, |p, id, t| {
                let Some(size) = setting_at(p, id, t, Setting::Size) else { return false };
                ops::set_setting(p, id, Setting::Size, t, (size * by).clamp(0.05, 4.0))
            });
        }
    });
    ui.editor().on_viewer_nudge(move |px, py| {
        let Some(ui) = weak.upgrade() else { return };
        place_edit(&ui, true, |p, id, t| {
            let (w, h) = (p.width.max(1) as f64, p.height.max(1) as f64);
            let (Some(x), Some(y)) = (setting_at(p, id, t, Setting::X), setting_at(p, id, t, Setting::Y)) else {
                return false;
            };
            ops::set_setting(p, id, Setting::X, t, x + px as f64 / w);
            ops::set_setting(p, id, Setting::Y, t, y + py as f64 / h)
        });
    });
}

/// A clip's setting as it shows at the timeline's `t` (smoothed between keys if so).
fn setting_at(p: &Project, id: ClipId, t: Time, s: Setting) -> Option<f64> {
    let c = p.clip(id)?;
    let v = c.placement.at(c.source(p.rate.snap(t).clamp(c.at, c.end() - p.rate.frame())));
    Some(match s {
        Setting::X => v.x,
        Setting::Y => v.y,
        Setting::Size => v.size,
        Setting::Opacity => v.opacity,
    })
}
