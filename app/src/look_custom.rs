// Look's Custom commands: console commands the user writes, one per line, run after the Look toggles, and which toggles they take over.

use crate::queue::APP;
use crate::settings::effective;
use crate::{AppWindow, Settings, StateOf};
use slint::{ComponentHandle, ModelRc, VecModel};

/// The Look toggles that are one console variable each: Game HUD, Show weapon, Text messages.
const TOGGLE_CVARS: [&str; 3] = ["cl_drawhud", "r_drawviewmodel", "cl_showtextmsg"];

fn toggle_values(s: &Settings) -> [bool; 3] {
    [s.hud, s.viewmodel, s.chat]
}

/// The lines that count: trimmed, not empty.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|l| !l.is_empty())
}

fn is_comment(line: &str) -> bool {
    line.starts_with("//")
}

/// "cl_drawhud  1" -> ("cl_drawhud", "1"); the name in lower case, as the console reads it.
fn split(line: &str) -> (String, &str) {
    let (name, value) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    (name.to_ascii_lowercase(), value.trim().trim_matches('"'))
}

fn toggle_line(i: usize, on: bool) -> String {
    format!("{} {}", TOGGLE_CVARS[i], on as u8)
}

/// What the page shows: the toggles' own lines (those Custom doesn't set), then Custom's.
pub(crate) fn draft(s: &Settings) -> String {
    let taken = taken(&s.custom);
    let mut out: Vec<String> =
        toggle_values(s).iter().enumerate().filter(|(i, _)| taken[*i] < 0).map(|(i, &on)| toggle_line(i, on)).collect();
    out.extend(lines(&s.custom).map(str::to_string));
    out.join("\n")
}

/// What Custom keeps of the page's text: every line but those that only say
/// what a toggle already does (left as they were filled in, the toggle stays in charge).
pub(crate) fn store(text: &str, s: &Settings) -> String {
    let own: Vec<String> = toggle_values(s).iter().enumerate().map(|(i, &on)| toggle_line(i, on)).collect();
    lines(text)
        .filter(|l| {
            let (name, value) = split(l);
            !own.iter().any(|o| *o == format!("{name} {value}"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Per toggle, what Custom sets it to: -1 not set, 0 off, 1 on, 2 something else.
/// The last line for it wins, as in the console.
pub(crate) fn taken(custom: &str) -> [i32; 3] {
    let mut t = [-1; 3];
    for l in lines(custom).filter(|l| !is_comment(l)) {
        let (name, value) = split(l);
        if let Some(i) = TOGGLE_CVARS.iter().position(|c| *c == name) {
            t[i] = match value {
                "0" => 0,
                "1" => 1,
                _ => 2,
            };
        }
    }
    t
}

/// The commands the render runs (comments left out).
pub(crate) fn commands(custom: &str) -> Vec<String> {
    lines(custom).filter(|l| !is_comment(l)).map(str::to_string).collect()
}

/// Shows which toggles Custom took over, for the settings shown.
pub(crate) fn show(ui: &AppWindow, s: &Settings) {
    ui.state().set_look_custom(ModelRc::new(VecModel::from(taken(&s.custom).to_vec())));
    ui.state().set_custom_count(commands(&s.custom).len() as i32);
}

/// Connects this part's callbacks in ui/state.slint.
pub(crate) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.state().on_custom_open({
        let weak = weak.clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            let shown = APP.with(|a| {
                let a = a.borrow();
                match a.sel {
                    Some(i) if !a.scope_defaults => effective(&a.defaults, &a.items[i].over, a.items[i].mask),
                    _ => a.defaults.clone(),
                }
            });
            ui.state().set_custom_draft(draft(&shown).into());
        }
    });
    ui.state().on_custom_commit(move |text| {
        let Some(ui) = weak.upgrade() else { return };
        let mut s = ui.state().get_settings();
        let kept = store(&text, &s);
        if kept != s.custom.as_str() {
            s.custom = kept.into();
            ui.state().set_settings(s);
            ui.state().invoke_edited();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::default_settings;

    #[test]
    fn filled_in_lines_leave_the_toggles_in_charge() {
        let s = default_settings();
        let d = draft(&s);
        assert_eq!(d, "cl_drawhud 0\nr_drawviewmodel 0\ncl_showtextmsg 0");
        assert_eq!(store(&d, &s), "");
        assert_eq!(store(&format!("{d}\nfov_desired 100"), &s), "fov_desired 100");
    }

    #[test]
    fn a_changed_line_takes_its_toggle_over() {
        let mut s = default_settings();
        s.custom = store("cl_drawhud 0\nr_drawviewmodel  1\n\n// my look\ncl_showtextmsg 2", &s).into();
        assert_eq!(s.custom.as_str(), "r_drawviewmodel  1\n// my look\ncl_showtextmsg 2");
        assert_eq!(taken(&s.custom), [-1, 1, 2]);
        assert_eq!(commands(&s.custom), ["r_drawviewmodel  1", "cl_showtextmsg 2"]);
        // Shown again: the HUD's own line first, then Custom's.
        assert!(draft(&s).starts_with("cl_drawhud 0\nr_drawviewmodel  1"));
    }
}
