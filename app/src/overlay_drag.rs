// Dragging an overlay on the preview: Shift keeps it straight, it catches on
// the picture's edges and middle (not with Ctrl), Esc puts it back. Its centre
// stays inside the picture, as it always did.

use crate::drag_snap::{land, Step};
use crate::overlays::overlay_mut;
use crate::AppWindow;
use crate::StateOf;
use slint::ComponentHandle;
use std::cell::Cell;

#[derive(Clone, Copy)]
enum Drag {
    Idle,
    /// The overlay and its centre when the drag started.
    On {
        which: i32,
        x: f32,
        y: f32,
    },
    /// Put back with Esc: the rest of the drag does nothing until it's let go.
    Undone,
}

thread_local! {
    static DRAG: Cell<Drag> = const { Cell::new(Drag::Idle) };
}

/// Where the centre may go (so it can always be grabbed again).
const INSIDE: (f32, f32) = (0.02, 0.98);

fn put(ui: &AppWindow, which: i32, x: f32, y: f32, commit: bool) {
    let mut s = ui.state().get_settings();
    let o = overlay_mut(&mut s, which);
    o.x = x.clamp(INSIDE.0, INSIDE.1);
    o.y = y.clamp(INSIDE.0, INSIDE.1);
    ui.state().set_settings(s);
    if commit {
        ui.state().invoke_edited();
    }
}

fn guides(ui: &AppWindow, x: Option<f64>, y: Option<f64>) {
    ui.state().set_ov_guide_x(x.map_or(-1.0, |v| v as f32));
    ui.state().set_ov_guide_y(y.map_or(-1.0, |v| v as f32));
}

pub(crate) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.state().on_ov_drag({
        let weak = weak.clone();
        move |which, d| {
            let Some(ui) = weak.upgrade() else { return };
            let (x0, y0) = match DRAG.get() {
                Drag::Undone => {
                    if d.done {
                        DRAG.set(Drag::Idle);
                    }
                    return;
                }
                Drag::On { which: w, x, y } if w == which => (x, y),
                _ => {
                    let o = overlay_mut(&mut ui.state().get_settings(), which).clone();
                    (o.x, o.y)
                }
            };
            DRAG.set(if d.done { Drag::Idle } else { Drag::On { which, x: x0, y: y0 } });
            let (x0f, y0f) = (x0 as f64, y0 as f64);
            let (hw, hh) = (d.half_w as f64, d.half_h as f64);
            let l = land(&Step {
                b: [x0f - hw, y0f - hh, x0f + hw, y0f + hh],
                dx: d.dx as f64,
                dy: d.dy as f64,
                straight: d.straight,
                snap: d.snap,
                reach: (d.reach_x as f64, d.reach_y as f64),
            });
            put(&ui, which, (x0f + l.dx) as f32, (y0f + l.dy) as f32, d.done);
            if d.done {
                guides(&ui, None, None);
            } else {
                guides(&ui, l.guide_x, l.guide_y);
            }
        }
    });
    ui.state().on_ov_cancel({
        let weak = weak.clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            if let Drag::On { which, x, y } = DRAG.get() {
                put(&ui, which, x, y, false);
                DRAG.set(Drag::Undone);
            }
            guides(&ui, None, None);
        }
    });
    ui.state().on_ov_resize({
        let weak = weak.clone();
        move |which, grow| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = ui.state().get_settings();
            let o = overlay_mut(&mut s, which);
            // As the Size slider allows.
            o.size = (o.size * if grow { 1.1 } else { 1.0 / 1.1 }).clamp(0.5, 2.5);
            ui.state().set_settings(s);
            ui.state().invoke_edited();
        }
    });
    ui.state().on_ov_nudge(move |which, px, py| {
        let Some(ui) = weak.upgrade() else { return };
        let mut s = ui.state().get_settings();
        let (w, h) = (s.width.max(1) as f32, s.height.max(1) as f32);
        let o = overlay_mut(&mut s, which);
        let (x, y) = (o.x + px as f32 / w, o.y + py as f32 / h);
        put(&ui, which, x, y, true);
    });
}
