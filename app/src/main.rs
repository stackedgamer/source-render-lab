// The Source Render Lab desktop app: queue, preview, settings and the editor.
// Files dropped on the window: file_drop.rs. The window is Slint (ui/app.slint, state in ui/state.slint); each part's
// callbacks are wired in its own module. Files are checked and rendered by the
// job runner (the runner crate, on a thread; runner.rs).
// A Windows release build is a window program: no console window opens with it
// (its output still goes where it is redirected; debug builds keep the console).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ask;
mod colour_page;
mod drag_snap;
mod editor;
mod file_drop;
mod game_folders;
mod launch;
mod look;
mod look_custom;
mod maps;
mod momentum;
mod out_folder;
mod overlay_drag;
mod overlays;
mod overview;
mod player_models;
mod preview;
mod queue;
mod race_start;
mod relaunch;
mod runner;
mod saved;
mod settings;
mod sourcejump;
mod speed_estimate;
mod test_script;
mod toast;
mod trails;
mod update;

use slint::ComponentHandle;
use std::path::PathBuf;

pub use app_ui::*;

/// Shorthand for the app's shared state: `ui.state().set_mode(1)`.
pub(crate) trait StateOf {
    fn state(&self) -> AppState<'_>;
}

impl StateOf for AppWindow {
    fn state(&self) -> AppState<'_> {
        self.global::<AppState>()
    }
}

/// The project root, where the runner and data live (as the runner finds it:
/// SRL_LAB_DIR, else beside the program).
pub(crate) fn lab_dir() -> PathBuf {
    srl_runner::session::Lab::from_env().root
}

/// Where the app keeps its own files (renders, the speed table).
pub(crate) fn out_dir() -> PathBuf {
    let d = lab_dir().join("out").join("app");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn main() -> Result<(), slint::PlatformError> {
    // Before anything else: as administrator it reopens itself as a normal program and exits here.
    let mut args = relaunch::args_or_reopen();
    // Before the window's OpenGL: the export draws in a context of its own beside it.
    srl_editor::compose::gpu::headless::prepare();
    let ui = AppWindow::new()?;
    preview::start(&ui);
    queue::wire(&ui);
    race_start::wire(&ui);
    sourcejump::wire(&ui);
    momentum::wire(&ui);
    overview::wire(&ui);
    settings::wire(&ui);
    overlays::wire(&ui);
    overlay_drag::wire(&ui);
    look_custom::wire(&ui);
    colour_page::wire(&ui);
    player_models::wire(&ui);
    out_folder::wire(&ui);
    ask::wire(&ui);
    update::wire(&ui);
    preview::wire(&ui);
    editor::start(&ui);
    file_drop::wire(&ui);

    // Files given on the command line go straight into the queue; a video
    // (--edit file.mkv) goes onto the editor's timeline.
    if let Some(k) = args.iter().position(|a| a == "--edit") {
        if let Some(v) = args.get(k + 1).cloned() {
            ui.state().set_mode(1);
            editor::add_file(&ui, &PathBuf::from(v), None, true);
            args.drain(k..=k + 1);
        }
    }
    let files: Vec<PathBuf> = args.into_iter().map(PathBuf::from).collect();
    game_folders::load();
    // The header warns only when this PC has no game to render with.
    if srl_runner::game::install::installed().is_empty() {
        ui.state().set_game_status("No game installed".into());
    }
    queue::refresh(&ui);
    saved::load(&ui);
    queue::add_paths(ui.as_weak(), files);

    if let Ok(script) = std::env::var("SRL_APP_TEST") {
        test_script::run(&ui, script);
    }
    ui.run()?;
    // Leave no game behind: a render in progress closes it before the app ends.
    if let Some(r) = queue::APP.with(|a| a.borrow_mut().render.take()) {
        r.stop_and_wait();
    }
    editor::camera::close_and_wait();
    saved::save_now(None);
    editor::save_now();
    Ok(())
}
