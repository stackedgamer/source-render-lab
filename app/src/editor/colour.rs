// The selected video clip's colour in the right column (ui/editor/colour.slint):
// presets, sliders and wheels, each drag or click one undo step.

use super::{live_edit, show_playhead, EditorOf};
use crate::AppWindow;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use srl_editor::edit as ops;
use srl_editor::project::{tint, Colour, Grade, Wheel};

/// What the column shows of a clip's colour.
pub(super) fn show(ui: &AppWindow, c: Colour) {
    let s = ui.editor();
    let values: Vec<f32> = Grade::ALL.iter().map(|&g| c.get(g) as f32).collect();
    if s.get_colour_values().iter().ne(values.iter().copied()) {
        s.set_colour_values(ModelRc::new(VecModel::from(values)));
    }
    let wheels: Vec<f32> = Wheel::ALL.iter().flat_map(|&w| c.wheel(w).map(|v| v as f32)).collect();
    if s.get_colour_wheels().iter().ne(wheels.iter().copied()) {
        s.set_colour_wheels(ModelRc::new(VecModel::from(wheels)));
    }
    let preset = Colour::presets().iter().position(|(_, p)| *p == c);
    s.set_colour_preset(preset.map_or(-1, |i| i as i32));
    s.set_colour_changed(!c.is_neutral());
    let summary = match preset {
        Some(0) => "",
        Some(i) => Colour::presets()[i].0,
        None => "Your own",
    };
    s.set_colour_summary(summary.into());
}

/// A wheel's picture: each point the tint it gives, grey in the middle,
/// strongest at the edge (the same directions as `tint`).
fn wheel_image() -> slint::Image {
    const N: u32 = 192;
    let mut px = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(N, N);
    let half = N as f64 / 2.0;
    for (i, p) in px.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (((i as u32 % N) as f64 + 0.5 - half) / half, (half - (i as u32 / N) as f64 - 0.5) / half);
        let r = (x * x + y * y).sqrt();
        // Smooth edge over about a pixel.
        let a = ((1.0 - r) * half).clamp(0.0, 1.0);
        let t = tint([(x * 100.0).round().clamp(-100.0, 100.0) as i8, (y * 100.0).round().clamp(-100.0, 100.0) as i8]);
        let c = t.map(|t| ((0.42 + 0.42 * t).clamp(0.0, 1.0) * 255.0) as u8);
        *p = slint::Rgba8Pixel { r: c[0], g: c[1], b: c[2], a: (a * 255.0) as u8 };
    }
    slint::Image::from_rgba8(px)
}

/// A change to the selected clip's colour from what it was when the drag started.
fn colour_edit(ui: &AppWindow, done: bool, change: impl FnOnce(Colour) -> Colour) {
    live_edit(ui, done, |e, before| {
        let mut p = before.clone();
        if let Some(c) = e.selected.and_then(|id| before.clip(id)) {
            ops::set_colour(&mut p, c.id, change(c.colour));
        }
        p
    });
    show_playhead(ui, true);
}

pub(super) fn wire(ui: &AppWindow) {
    let names: Vec<SharedString> = Colour::presets().iter().map(|(n, _)| (*n).into()).collect();
    ui.editor().set_colour_presets(ModelRc::new(VecModel::from(names)));
    ui.editor().set_wheel_image(wheel_image());
    let weak = ui.as_weak();
    ui.editor().on_colour_set({
        let weak = weak.clone();
        move |which, v, done| {
            let (Some(ui), Some(&g)) = (weak.upgrade(), Grade::ALL.get(which as usize)) else { return };
            colour_edit(&ui, done, |c| c.with(g, v.round() as i32));
        }
    });
    ui.editor().on_colour_wheel({
        let weak = weak.clone();
        move |which, x, y, done| {
            let (Some(ui), Some(&w)) = (weak.upgrade(), Wheel::ALL.get(which as usize)) else { return };
            colour_edit(&ui, done, |c| c.with_wheel(w, x.round() as i32, y.round() as i32));
        }
    });
    ui.editor().on_colour_pick({
        let weak = weak.clone();
        move |i| {
            let (Some(ui), Some((_, preset))) = (weak.upgrade(), Colour::presets().get(i as usize).copied()) else {
                return;
            };
            colour_edit(&ui, true, |_| preset);
        }
    });
}
