// A queue row's "Make a replay": a CS:S player's demo, or a SourceTV demo's followed player over the row's part, made into a replay beside it (on a thread), then queued.

use super::{new_item, refresh, Item, Kind, State, APP};
use crate::runner::check_items;
use crate::toast::toast_for;
use crate::{lab_dir, AppWindow};
use slint::Weak;
use srl_runner::demo::to_replay::{convert_file, replay_path, Who};
use srl_runner::game::profile::CSS;

/// A CS:S player's own demo or a SourceTV demo, read and not rendering: the
/// button shows (the ? beside it has the story, ui/info_text.slint).
fn offered(it: &Item) -> bool {
    matches!(it.kind, Kind::Demo | Kind::SourceTv)
        && it.game.folder == CSS.folder
        && it.missing_map.is_none()
        && matches!(it.state, State::Ready | State::Done)
}

/// It can be made now: a SourceTV demo needs a player picked first.
fn ready(it: &Item) -> bool {
    offered(it) && (it.kind == Kind::Demo || it.follow.is_some()) && !it.converting
}

/// The row's button ("" = none; only on the selected row) and whether it can be pressed.
pub(crate) fn row(it: &Item, selected: bool, rendering: bool) -> (String, bool) {
    if it.converting {
        return ("Making a replay…".into(), false);
    }
    if !selected || rendering || !offered(it) {
        return (String::new(), false);
    }
    ("Make a replay".into(), ready(it))
}

/// Converts row i's demo on a thread; the replay is queued below it with the
/// same part, settings and camera keys.
pub(crate) fn make_replay(weak: Weak<AppWindow>, i: usize) {
    let Some((id, demo, part)) = APP.with(|a| {
        let mut a = a.borrow_mut();
        let it = a.items.get_mut(i).filter(|it| ready(it))?;
        it.converting = true;
        // SourceTV: the followed player over the row's part (a demo can hold hours and many players).
        let who = it.follow.as_ref().and_then(|f| Who::parse(&f.key));
        let part = who.map(|w| (w, (it.start.round() as i32, it.end.round() as i32)));
        Some((it.id, it.path.clone(), part))
    }) else {
        return;
    };
    if let Some(ui) = weak.upgrade() {
        refresh(&ui);
    }
    let range = part.map(|p| p.1);
    let out = replay_path(&demo, range, &lab_dir().join("data").join("demos"));
    std::thread::spawn(move || {
        let result = convert_file(&demo, &out, range, part.map(|p| p.0));
        let _ = slint::invoke_from_event_loop(move || done(weak, id, out, result));
    });
}

fn done(
    weak: Weak<AppWindow>,
    id: u64,
    out: std::path::PathBuf,
    result: Result<srl_runner::demo::to_replay::Summary, String>,
) {
    let Some(ui) = weak.upgrade() else { return };
    let new_id = APP.with(|a| {
        let mut a = a.borrow_mut();
        let i = a.items.iter().position(|it| it.id == id)?;
        a.items[i].converting = false;
        let summary = result.as_ref().ok()?;
        let demo = a.items[i].clone();
        a.next_id += 1;
        let mut it = new_item(a.next_id, out.clone(), demo.over.clone());
        it.mask = demo.mask;
        it.paths = demo
            .paths
            .iter()
            .map(|p| crate::editor::camera::CameraPath { done: None, render: Default::default(), ..p.clone() })
            .collect();
        it.name = format!("{} (replay)", demo.name);
        it.run_line = Some(format!("made from {}", demo.path.file_name().unwrap_or_default().to_string_lossy()));
        // The same part: replay seconds from its first frame (a demo tick).
        let secs = |tick: f64| ((tick - summary.first_tick as f64) / summary.tickrate as f64).max(0.0);
        it.restored = Some((secs(demo.start), secs(demo.end)));
        let new_id = it.id;
        a.items.insert(i + 1, it);
        a.sel = Some(i + 1);
        Some(new_id)
    });
    match (&result, new_id) {
        (Ok(_), Some(new_id)) => {
            toast_for(&ui, &format!("Made {}", out.file_name().unwrap_or_default().to_string_lossy()), 4000);
            check_items(weak, vec![new_id]);
        }
        (Err(e), _) => toast_for(&ui, &format!("Couldn't make a replay: {e}"), 6000),
        // The demo left the queue meanwhile: the file is made, nothing to queue it beside.
        (Ok(_), None) => {}
    }
    refresh(&ui);
}
