// Look's Player model page: the custom models the game can load (searchable), and Add a model… copying one into our game folder.

use crate::toast::toast_for;
use crate::{lab_dir, AppWindow, StateOf};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use srl_runner::game::install::find_install;
use srl_runner::game::player_models::{import, label, list};
use srl_runner::game::profile::CSS;
use std::cell::RefCell;

/// The stock models' names and labels, in the page's order; "" as recorded.
pub(crate) const STOCK: [(&str, &str); 9] = [
    ("", "As recorded"),
    ("ct_gign", "GIGN (CT)"),
    ("ct_gsg9", "GSG-9 (CT)"),
    ("ct_sas", "SAS (CT)"),
    ("ct_urban", "SEAL (CT)"),
    ("t_arctic", "Arctic (T)"),
    ("t_guerilla", "Guerilla (T)"),
    ("t_leet", "Elite Crew (T)"),
    ("t_phoenix", "Phoenix (T)"),
];

thread_local! {
    /// The custom models found, as the game names them (looked for when the page opens).
    static FOUND: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The setting's words for the row: a stock label, or a custom model's short name.
pub(crate) fn label_of(name: &str) -> String {
    STOCK.iter().find(|(n, _)| *n == name).map_or_else(|| label(name).to_string(), |(_, l)| l.to_string())
}

fn game_dir() -> std::path::PathBuf {
    lab_dir().join(CSS.lab_folder).join(CSS.folder)
}

fn look_again() {
    let found = list(&game_dir(), find_install(&CSS).ok().as_deref(), &CSS);
    FOUND.with(|f| *f.borrow_mut() = found);
}

/// The page's list: the custom models whose name has the search's words.
fn show(ui: &AppWindow) {
    let search = ui.state().get_model_search().to_lowercase();
    let words: Vec<&str> = search.split_whitespace().collect();
    let (names, labels): (Vec<SharedString>, Vec<SharedString>) = FOUND.with(|f| {
        f.borrow()
            .iter()
            .filter(|n| words.iter().all(|w| n.to_lowercase().contains(w)))
            .map(|n| (n.as_str().into(), label(n).into()))
            .unzip()
    });
    ui.state().set_custom_models_total(FOUND.with(|f| f.borrow().len()) as i32);
    ui.state().set_custom_model_names(ModelRc::new(VecModel::from(names)));
    ui.state().set_custom_model_labels(ModelRc::new(VecModel::from(labels)));
}

/// Connects this part's callbacks in ui/state.slint.
pub(crate) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.state().on_models_open({
        let weak = weak.clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            look_again();
            show(&ui);
        }
    });
    ui.state().on_model_search_changed({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                show(&ui);
            }
        }
    });
    ui.state().on_add_model(move || {
        let Some(ui) = weak.upgrade() else { return };
        let Some(mdl) = rfd::FileDialog::new()
            .set_title("Add a player model (its .mdl file)")
            .add_filter("Models", &["mdl"])
            .pick_file()
        else {
            return;
        };
        add(&ui, &mdl);
    });
}

/// Copies a model in and wears it (Add a model…, and the test script's `add-model`).
pub(crate) fn add(ui: &AppWindow, mdl: &std::path::Path) {
    match import(&game_dir(), mdl) {
        Ok(name) => {
            let mut s = ui.state().get_settings();
            s.player_model = name.as_str().into();
            ui.state().set_settings(s);
            ui.state().invoke_edited();
            look_again();
            show(ui);
            toast_for(ui, &format!("Added {}; worn on camera shots", label(&name)), 4000);
        }
        Err(e) => toast_for(ui, &format!("Couldn't add the model: {e}"), 6000),
    }
}
