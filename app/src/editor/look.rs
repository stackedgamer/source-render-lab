// The selected video clip's look effects in the right column (ui/editor/look.slint):
// the Looks (with the colour), the effects' sliders and the bars, each drag or click one undo step.

use super::{live_edit, show_playhead, EditorOf, ED};
use crate::AppWindow;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use srl_editor::edit as ops;
use srl_editor::project::{Clip, Colour, Effect, Look, RATIOS};

/// What the column shows of a clip's look.
pub(super) fn show(ui: &AppWindow, c: &Clip) {
    let s = ui.editor();
    let l = c.look;
    let (w, h) = ED.with(|e| (e.borrow().project.width, e.borrow().project.height));
    let mut values: Vec<f32> = Effect::ALL.iter().map(|&e| l.get(e) as f32).collect();
    // Bars by a ratio: the thickness it comes to in this project's shape.
    values[Effect::Bars as usize] = (l.bars_share(w, h) * 100.0) as f32;
    if s.get_look_values().iter().ne(values.iter().copied()) {
        s.set_look_values(ModelRc::new(VecModel::from(values)));
    }
    let preset = Look::looks().iter().position(|(_, colour, look)| *colour == c.colour && *look == l);
    s.set_look_preset(preset.map_or(-1, |i| i as i32));
    s.set_look_changed(!l.is_neutral());
    s.set_look_summary(l.summary().into());
    let ratio = match (l.ratio(), l.get(Effect::Bars)) {
        (0, 0) => Some(0),
        (0, _) => None,
        (r, _) => RATIOS.iter().position(|&x| x == r).map(|i| i + 1),
    };
    s.set_bar_ratio(ratio.map_or(-1, |i| i as i32));
}

/// A change to the selected clip's colour and look from what they were when the drag started.
fn look_edit(ui: &AppWindow, done: bool, change: impl FnOnce(Colour, Look) -> (Colour, Look)) {
    live_edit(ui, done, |e, before| {
        let mut p = before.clone();
        if let Some(c) = e.selected.and_then(|id| before.clip(id)) {
            let (colour, look) = change(c.colour, c.look);
            ops::set_colour(&mut p, c.id, colour);
            ops::set_look(&mut p, c.id, look);
        }
        p
    });
    show_playhead(ui, true);
}

pub(super) fn wire(ui: &AppWindow) {
    let s = ui.editor();
    let names: Vec<SharedString> = Look::looks().iter().map(|(n, ..)| (*n).into()).collect();
    s.set_looks(ModelRc::new(VecModel::from(names)));
    let ratios = std::iter::once("None".into()).chain(RATIOS.iter().map(|&r| format!("{}:1", r as f64 / 100.0).into()));
    s.set_bar_ratios(ModelRc::new(VecModel::from(ratios.collect::<Vec<SharedString>>())));
    let weak = ui.as_weak();
    s.on_look_set({
        let weak = weak.clone();
        move |which, v, done| {
            let (Some(ui), Some(&e)) = (weak.upgrade(), Effect::ALL.get(which as usize)) else { return };
            look_edit(&ui, done, |c, l| (c, l.with(e, v.round() as i32)));
        }
    });
    s.on_look_pick({
        let weak = weak.clone();
        move |i| {
            let (Some(ui), Some((_, colour, look))) = (weak.upgrade(), Look::looks().get(i as usize).copied()) else {
                return;
            };
            look_edit(&ui, true, |_, _| (colour, look));
        }
    });
    s.on_look_ratio({
        let weak = weak.clone();
        move |i| {
            let Some(ui) = weak.upgrade() else { return };
            let r = if i <= 0 { 0 } else { RATIOS.get(i as usize - 1).copied().unwrap_or(0) };
            look_edit(&ui, true, |c, l| (c, l.with_ratio(r)));
        }
    });
    s.on_look_reset(move || {
        let Some(ui) = weak.upgrade() else { return };
        look_edit(&ui, true, |c, _| (c, Look::default()));
    });
}
