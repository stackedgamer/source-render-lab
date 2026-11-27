// The part of the timeline to export: marked on the strip above the ruler
// (render_range.slint), with I and O at the playhead, snapped to frames and to
// clip edges and the playhead; shown on the strip and in the export panel.

use super::super::{edit, live_edit, EditorOf};
use super::SNAP_PX;
use crate::AppWindow;
use slint::ComponentHandle;
use srl_editor::edit::{self as ops, snap};
use srl_editor::project::Project;
use srl_editor::time::Time;

/// The range on the strip and in the export panel.
pub(in crate::editor) fn show(ui: &AppWindow, p: &Project) {
    let s = ui.editor();
    s.set_range_on(p.range.is_some());
    if let Some((a, b)) = p.range {
        s.set_range_a(a.secs() as f32);
        s.set_range_b(b.secs() as f32);
        s.set_range_label(format!("{} – {} ({:.2} s)", a.label(), b.label(), (b - a).secs()).into());
    }
}

pub(super) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.editor().on_range_set({
        let weak = weak.clone();
        move |what, a, b, done| {
            let Some(ui) = weak.upgrade() else { return };
            let tol = Time::from_secs(SNAP_PX / ui.editor().get_pps().max(0.001) as f64);
            live_edit(&ui, done, |e, before| {
                let mut p = before.clone();
                let pts = snap::points(before, None, e.playhead);
                let snapped = |t: f32, on: bool| {
                    let t = Time::from_secs(t as f64);
                    if on {
                        snap::nearest(t, &pts, tol).unwrap_or(t)
                    } else {
                        t
                    }
                };
                // Moving it all keeps its length: no snapping.
                let (a, b) = (snapped(a, what == 0 || what == 1), snapped(b, what == 0 || what == 2));
                ops::set_range(&mut p, Some((a, b)));
                p
            });
        }
    });
    ui.editor().on_range_clear({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                edit(&ui, |e| ops::set_range(&mut e.project, None));
            }
        }
    });
    ui.editor().on_range_in({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                edit(&ui, |e| {
                    let (t, end) = (e.playhead, e.project.duration());
                    let b = e.project.range.map(|r| r.1).filter(|&b| b > t).unwrap_or(end);
                    ops::set_range(&mut e.project, Some((t, b)))
                });
            }
        }
    });
    ui.editor().on_range_out(move || {
        if let Some(ui) = weak.upgrade() {
            edit(&ui, |e| {
                // The playhead's frame is the last one in: it ends after it.
                let t = e.playhead + e.project.rate.frame();
                let a = e.project.range.map(|r| r.0).filter(|&a| a < t).unwrap_or(Time::ZERO);
                ops::set_range(&mut e.project, Some((a, t)))
            });
        }
    });
}
