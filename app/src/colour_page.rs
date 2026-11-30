// The Render screen's Colour (ui/colour_settings.slint): the editor's colour controls for the picture the game makes,
// kept in the settings as the runner's `colour` JSON; the open game shows each change at once (look.rs → the layer).

use crate::{AppWindow, Settings, StateOf};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use srl_runner::colour::{Colour, Grade, Wheel};

/// The settings' colour ("" or unreadable: as the game draws it).
pub(crate) fn of(s: &Settings) -> Colour {
    serde_json::from_str(&s.colour).ok().and_then(|v| Colour::from_json(&v).ok()).unwrap_or_default()
}

/// Keeps `c` in the settings; neutral as "", so it equals the defaults' and drops its bit.
pub(crate) fn set(s: &mut Settings, c: Colour) {
    s.colour = if c.is_neutral() { SharedString::new() } else { c.to_json().to_string().into() };
}

/// What the row and page show of the settings shown.
pub(crate) fn show(ui: &AppWindow, s: &Settings) {
    let st = ui.state();
    let c = of(s);
    let values: Vec<f32> = Grade::ALL.iter().map(|&g| c.get(g) as f32).collect();
    if st.get_colour_values().iter().ne(values.iter().copied()) {
        st.set_colour_values(ModelRc::new(VecModel::from(values)));
    }
    let wheels: Vec<f32> = Wheel::ALL.iter().flat_map(|&w| c.wheel(w).map(|v| v as f32)).collect();
    if st.get_colour_wheels().iter().ne(wheels.iter().copied()) {
        st.set_colour_wheels(ModelRc::new(VecModel::from(wheels)));
    }
    // Sharpen isn't on this page: a preset is matched without it.
    let preset = Colour::presets().iter().position(|(_, p)| p.with(Grade::Sharpness, 0) == c);
    st.set_colour_preset(preset.map_or(-1, |i| i as i32));
    let summary = match preset {
        Some(0) => "As the game draws it",
        Some(i) => Colour::presets()[i].0,
        None => "Your own",
    };
    st.set_colour_summary(summary.into());
}

/// A change from the page: into the settings, then as any edit (the video's own or the defaults).
fn change(ui: &AppWindow, f: impl FnOnce(Colour) -> Colour) {
    let mut s = ui.state().get_settings();
    let c = f(of(&s)).with(Grade::Sharpness, 0);
    if c == of(&s) {
        return;
    }
    set(&mut s, c);
    show(ui, &s);
    ui.state().set_settings(s);
    ui.state().invoke_edited();
}

pub(crate) fn wire(ui: &AppWindow) {
    let names: Vec<SharedString> = Colour::presets().iter().map(|(n, _)| (*n).into()).collect();
    ui.state().set_colour_presets(ModelRc::new(VecModel::from(names)));
    let weak = ui.as_weak();
    ui.state().on_colour_set({
        let weak = weak.clone();
        move |which, v, _done| {
            let (Some(ui), Some(&g)) = (weak.upgrade(), Grade::ALL.get(which as usize)) else { return };
            change(&ui, |c| c.with(g, v.round() as i32));
        }
    });
    ui.state().on_colour_wheel({
        let weak = weak.clone();
        move |which, x, y, _done| {
            let (Some(ui), Some(&w)) = (weak.upgrade(), Wheel::ALL.get(which as usize)) else { return };
            change(&ui, |c| c.with_wheel(w, x.round() as i32, y.round() as i32));
        }
    });
    ui.state().on_colour_pick(move |i| {
        let (Some(ui), Some((_, preset))) = (weak.upgrade(), Colour::presets().get(i as usize).copied()) else {
            return;
        };
        change(&ui, |_| preset);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_as_json_and_neutral_as_nothing() {
        let mut s = crate::settings::default_settings();
        assert!(of(&s).is_neutral());
        let vivid = Colour::presets()[1].1.with(Grade::Exposure, 30);
        set(&mut s, vivid);
        assert_eq!(of(&s), vivid);
        set(&mut s, Colour::default());
        assert_eq!(s.colour, "");
    }
}
