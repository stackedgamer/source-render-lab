// The overlays' settings (speed, keys, timer, a race's gap and name tags): fields, fonts and colours.

use crate::AppWindow;
use crate::Overlay;
use crate::Settings;
use crate::StateOf;
use slint::ComponentHandle;
use slint::{ModelRc, SharedString, VecModel};
use srl_runner::overlay::{parse_hex, Backdrop, Overlays, Style, Which};

/// An overlay's defaults: the runner's (job files without the app get the same), off.
pub(crate) fn default_overlay(w: Which) -> Overlay {
    overlay_of(&Style::default_for(w), false)
}

/// The runner's overlay style in the app's terms.
pub(crate) fn overlay_of(st: &Style, on: bool) -> Overlay {
    let [r, g, b] = st.color;
    let colour = |[r, g, b]: [u8; 3]| slint::Color::from_rgb_u8(r, g, b);
    Overlay {
        on,
        style: st.style as i32,
        font: st.font.as_str().into(),
        size: st.size,
        color: slint::Color::from_rgb_u8(r, g, b),
        backdrop: st.backdrop as i32,
        backdrop_opacity: st.backdrop_opacity,
        outline: st.outline,
        opacity: st.opacity,
        units: st.units,
        x: st.x,
        y: st.y,
        against: st.against as i32,
        place1: colour(st.places[0]),
        place2: colour(st.places[1]),
        place3: colour(st.places[2]),
    }
}

/// The app's overlay as the runner's style (switched on or not).
pub(crate) fn style_of(o: &Overlay) -> Style {
    let rgb = |c: slint::Color| [c.red(), c.green(), c.blue()];
    Style {
        style: o.style.max(0) as usize,
        font: o.font.to_string(),
        size: o.size,
        color: [o.color.red(), o.color.green(), o.color.blue()],
        backdrop: Backdrop::ALL[o.backdrop.clamp(0, 2) as usize],
        backdrop_opacity: o.backdrop_opacity,
        outline: o.outline,
        opacity: o.opacity,
        units: o.units,
        x: o.x,
        y: o.y,
        against: o.against.clamp(0, srl_runner::replay::race::MAX_RUNNERS as i32) as usize,
        places: [rgb(o.place1), rgb(o.place2), rgb(o.place3)],
    }
}

/// The overlays switched on, for the job file. SourceTV demos record no keys.
pub(crate) fn job_overlays(s: &Settings, sourcetv: bool) -> Overlays {
    let style = |o: &Overlay| o.on.then(|| style_of(o));
    Overlays {
        speed: style(&s.speed),
        keys: style(&s.keys).filter(|_| !sourcetv),
        timer: style(&s.timer),
        gap: style(&s.gap),
        tags: style(&s.tags),
    }
}

/// Its bit among the fields a video changed (settings.rs).
pub(crate) fn overlay_bit(w: Which) -> u32 {
    [10, 11, 12, 37, 39][w as usize]
}

pub(crate) fn overlay_mut(s: &mut Settings, which: i32) -> &mut Overlay {
    match which {
        0 => &mut s.speed,
        1 => &mut s.keys,
        3 => &mut s.gap,
        4 => &mut s.tags,
        _ => &mut s.timer,
    }
}

/// Sets one field of an overlay from the UI's (name, number).
pub(crate) fn set_overlay_field(o: &mut Overlay, field: &str, v: f32) {
    match field {
        "on" => o.on = v != 0.0,
        "style" => o.style = v as i32,
        "size" => o.size = v,
        "backdrop" => o.backdrop = v as i32,
        "backdrop-opacity" => o.backdrop_opacity = v,
        "outline" => o.outline = v != 0.0,
        "opacity" => o.opacity = v,
        "units" => o.units = v != 0.0,
        "x" => o.x = v,
        "y" => o.y = v,
        "against" => o.against = v as i32,
        _ => eprintln!("unknown overlay field {field}"),
    }
}

pub(crate) fn reset_overlay_field(o: &mut Overlay, d: &Overlay, field: &str) {
    match field {
        "style" => o.style = d.style,
        "font" => o.font = d.font.clone(),
        "size" => o.size = d.size,
        "color" => o.color = d.color,
        "backdrop" => o.backdrop = d.backdrop,
        "backdrop-opacity" => o.backdrop_opacity = d.backdrop_opacity,
        "outline" => o.outline = d.outline,
        "opacity" => o.opacity = d.opacity,
        "units" => o.units = d.units,
        "against" => o.against = d.against,
        "places" => (o.place1, o.place2, o.place3) = (d.place1, d.place2, d.place3),
        "position" => {
            o.x = d.x;
            o.y = d.y;
        }
        "all" => *o = d.clone(),
        _ => {}
    }
}

/// The font families installed on this computer, sorted, read once.
pub(crate) fn installed_fonts() -> &'static [String] {
    static FONTS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let mut v: Vec<String> = db.faces().filter_map(|f| f.families.first().map(|(n, _)| n.clone())).collect();
        v.sort_by_key(|s| s.to_lowercase());
        v.dedup();
        v
    })
}

/// Connects this part's callbacks in ui/state.slint.
pub(crate) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.state().on_ov_set({
        let weak = weak.clone();
        move |which, field, v, commit| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = ui.state().get_settings();
            set_overlay_field(overlay_mut(&mut s, which), field.as_str(), v);
            ui.state().set_settings(s);
            if commit {
                ui.state().invoke_edited();
            }
        }
    });
    ui.state().on_ov_color({
        let weak = weak.clone();
        move |which, c, commit| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = ui.state().get_settings();
            overlay_mut(&mut s, which).color = c;
            ui.state().set_settings(s);
            if commit {
                ui.state().invoke_edited();
            }
        }
    });
    ui.state().on_ov_place({
        let weak = weak.clone();
        move |place, c, commit| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = ui.state().get_settings();
            match place {
                1 => s.tags.place1 = c,
                2 => s.tags.place2 = c,
                _ => s.tags.place3 = c,
            }
            ui.state().set_settings(s);
            if commit {
                ui.state().invoke_edited();
            }
        }
    });
    ui.state().on_ov_font({
        let weak = weak.clone();
        move |which, f| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = ui.state().get_settings();
            overlay_mut(&mut s, which).font = f;
            ui.state().set_settings(s);
            ui.state().invoke_edited();
        }
    });
    ui.state().on_font_search({
        let weak = weak.clone();
        move |q| {
            let Some(ui) = weak.upgrade() else { return };
            let q = q.to_lowercase();
            let v: Vec<SharedString> = installed_fonts()
                .iter()
                .filter(|f| q.is_empty() || f.to_lowercase().contains(&q))
                .take(300)
                .map(|f| f.as_str().into())
                .collect();
            ui.state().set_font_list(ModelRc::new(VecModel::from(v)));
        }
    });
    ui.state().on_color_hex(|c| format!("#{:02X}{:02X}{:02X}", c.red(), c.green(), c.blue()).into());
    ui.state().on_parse_hex(|s| match parse_hex(s.as_str()) {
        Some([r, g, b]) => slint::Color::from_rgb_u8(r, g, b),
        None => slint::Color::from_argb_u8(0, 0, 0, 0),
    });
    ui.state().on_ov_reset({
        let weak = weak.clone();
        move |which, field| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = ui.state().get_settings();
            let d = ui.state().get_defaults();
            let dd = match which {
                0 => d.speed,
                1 => d.keys,
                3 => d.gap,
                4 => d.tags,
                _ => d.timer,
            };
            reset_overlay_field(overlay_mut(&mut s, which), &dd, field.as_str());
            ui.state().set_settings(s);
            ui.state().invoke_edited();
        }
    });
}

/// The name tags the preview shows ahead down its corridor: the selected race's runners but the followed one (the
/// test scene is their own view), at most three; for the defaults or one replay, stand-in names.
pub(crate) fn tag_stand_ins(race: Option<&crate::queue::Item>) -> Vec<crate::TagStandIn> {
    let colour = |[r, g, b]: [u8; 3]| slint::Color::from_rgb_u8(r, g, b);
    let shown: Vec<(String, [u8; 3])> = match race.filter(|it| it.is_race()) {
        Some(it) => it
            .race
            .iter()
            .enumerate()
            .filter(|(k, _)| *k != it.followed)
            .map(|(_, r)| (r.name.clone(), r.colour))
            .collect(),
        None => (1..3).map(|k| (format!("Runner {}", k + 1), crate::queue::race::COLOURS[k])).collect(),
    };
    shown.into_iter().take(3).map(|(n, c)| crate::TagStandIn { name: n.into(), colour: colour(c) }).collect()
}
