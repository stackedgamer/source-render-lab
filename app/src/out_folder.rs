// Output's Save to: the folder renders are written to, the app's own (out/app) unless one was chosen.

use crate::{out_dir, AppWindow, Settings, StateOf};
use slint::ComponentHandle;
use std::path::PathBuf;

/// Where this video's render goes.
pub(crate) fn render_dir(s: &Settings) -> PathBuf {
    if s.out_folder.is_empty() {
        out_dir()
    } else {
        PathBuf::from(s.out_folder.as_str())
    }
}

/// The folder's own name for the row; the full path would push the button off.
fn name(s: &Settings) -> String {
    let dir = render_dir(s);
    let tail = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    if s.out_folder.is_empty() {
        "out/app".into()
    } else {
        tail(&dir).unwrap_or_else(|| dir.display().to_string())
    }
}

pub(crate) fn show(ui: &AppWindow, shown: &Settings) {
    ui.state().set_out_folder_name(name(shown).into());
}

/// Connects this part's callbacks in ui/state.slint.
pub(crate) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.state().on_pick_out_folder(move || {
        let Some(ui) = weak.upgrade() else { return };
        let start = render_dir(&ui.state().get_settings());
        let weak = weak.clone();
        // The dialog on its own thread, as the other pickers: it blocks.
        std::thread::spawn(move || {
            let Some(dir) = rfd::FileDialog::new().set_title("Save renders to").set_directory(start).pick_folder()
            else {
                return;
            };
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                let mut s = ui.state().get_settings();
                s.out_folder = dir.display().to_string().into();
                ui.state().set_settings(s);
                ui.state().invoke_edited();
            });
        });
    });
}
