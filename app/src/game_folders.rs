// Game folders chosen in the app, for a game it can't find in Steam's records: the queue row's button, kept in game_folders.json.

use crate::queue::{Item, APP};
use crate::runner::check_items;
use crate::AppWindow;
use serde_json::{Map, Value};
use slint::Weak;
use srl_runner::game::install::{choose_install, install_in, old_version};
use srl_runner::game::profile::{Profile, ALL};
use std::path::{Path, PathBuf};

const FILE: &str = "game_folders.json";

/// The saved folders, given to the runner; at start, before anything looks for a game.
pub(crate) fn load() {
    let saved = read();
    for game in ALL {
        if let Some(dir) = saved.get(game.install_env).and_then(Value::as_str) {
            if let Some(found) = install_in(game, Path::new(dir)) {
                choose_install(game, found);
            }
        }
    }
}

/// What a row whose game wasn't found shows: a note and a button.
pub(crate) fn row(it: &Item) -> (String, String) {
    (format!("Choose the \"{}\" folder in your Steam library.", it.game.install), "Choose folder…".into())
}

/// The row's button: a folder dialog; a folder with the game in it is kept
/// and every row waiting for that game is checked again.
pub(crate) fn pick(weak: Weak<AppWindow>, i: usize) {
    let Some(game) = APP.with(|a| a.borrow().items.get(i).filter(|it| it.missing_game).map(|it| it.game)) else {
        return;
    };
    // The dialog on its own thread, as the other pickers: it blocks.
    std::thread::spawn(move || {
        let title = format!("The {} folder", game.install);
        let Some(dir) = rfd::FileDialog::new().set_title(title).pick_folder() else { return };
        let found = install_in(game, &dir);
        let _ = slint::invoke_from_event_loop(move || chosen(weak, game, &dir, found));
    });
}

fn chosen(weak: Weak<AppWindow>, game: &'static Profile, dir: &Path, found: Option<PathBuf>) {
    let Some(found) = found else {
        if let Some(ui) = weak.upgrade() {
            let msg = old_version(game, dir).unwrap_or_else(|| {
                format!("No {} in {}: choose the \"{}\" folder", game.name, dir.display(), game.install)
            });
            crate::toast::toast(&ui, &msg);
        }
        return;
    };
    let mut saved = read();
    saved.insert(game.install_env.into(), found.display().to_string().into());
    write(&saved);
    choose_install(game, found);
    let ids = APP.with(|a| a.borrow().items.iter().filter(|it| it.missing_game).map(|it| it.id).collect());
    check_items(weak, ids);
}

fn path() -> Option<PathBuf> {
    crate::saved::dir().map(|d| d.join(FILE))
}

fn read() -> Map<String, Value> {
    path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn write(v: &Map<String, Value>) {
    if let Some(p) = path() {
        let _ = std::fs::create_dir_all(p.parent().unwrap_or(&p));
        let _ = std::fs::write(p, serde_json::to_string_pretty(v).unwrap_or_default());
    }
}
