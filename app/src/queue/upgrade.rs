// A queue row's replay that doesn't name its map (shavit before format 3, btimes, KSF's .rec): the map typed once, a format 12 copy made beside it, and the row switched to the copy.

use super::{refresh, Item, State, APP};
use crate::runner::check_items;
use crate::toast::toast_for;
use crate::{lab_dir, AppWindow, StateOf};
use slint::Weak;
use srl_runner::replay::upgrade::{copy_path, save_copy, valid_map};

/// The row says it's an old replay (and its ? why).
pub(crate) fn old(it: &Item) -> bool {
    it.needs_map && it.state == State::Failed
}

/// The row shows the map field and Make a copy: selected and not rendering.
pub(crate) fn offered(it: &Item, selected: bool, rendering: bool) -> bool {
    old(it) && selected && !rendering
}

/// Makes the copy of row i's replay on `map` and switches the row to it.
pub(crate) fn copy_replay(weak: Weak<AppWindow>, i: usize, map: &str) {
    let Some(ui) = weak.upgrade() else { return };
    let map = map.trim();
    if !valid_map(map) {
        toast_for(&ui, &format!("\"{map}\" isn't a map name (like bhop_badges)"), 5000);
        return;
    }
    let Some(old) = APP.with(|a| a.borrow().items.get(i).filter(|it| it.needs_map).map(|it| it.path.clone())) else {
        return;
    };
    let out = copy_path(&old, map, &lab_dir().join("data").join("replays"));
    match save_copy(&old, map, &out) {
        Ok(what) => {
            let id = APP.with(|a| {
                let mut a = a.borrow_mut();
                let it = &mut a.items[i];
                it.path = out.clone();
                it.needs_map = false;
                it.name = out.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                it.run_line = Some(format!("made from {}", old.file_name().unwrap_or_default().to_string_lossy()));
                it.state = State::Checking;
                it.status.clear();
                it.id
            });
            ui.state().set_copy_map_input("".into());
            toast_for(
                &ui,
                &format!("Made {} from {what}", out.file_name().unwrap_or_default().to_string_lossy()),
                6000,
            );
            check_items(weak, vec![id]);
        }
        Err(e) => toast_for(&ui, &format!("Couldn't make a copy: {e}"), 6000),
    }
    refresh(&ui);
}
