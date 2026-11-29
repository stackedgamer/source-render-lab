// Your defaults and the queue, kept between runs: where the file lives, when it is written, and loading it back.

mod fields;
mod format;

use crate::queue::{new_item, refresh, State, APP};
use crate::runner::check_items;
use crate::settings::default_settings;
use crate::toast::toast_for;
use crate::AppWindow;
use format::{Saved, SavedJob};
use slint::ComponentHandle;
use srl_runner::session::write_atomic;
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

const FILE: &str = "app.json";
/// A copy of a file that couldn't be read whole, before it is written over.
const BAD: &str = "app.bad.json";

/// The app's config folder: SRL_APP_CONFIG, else the platform's
/// ($XDG_CONFIG_HOME or ~/.config on Linux, %APPDATA% on Windows), + srl-render.
/// None under SRL_APP_TEST without SRL_APP_CONFIG: a test starts clean and
/// never touches the real queue.
pub(crate) fn dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("SRL_APP_CONFIG") {
        return Some(PathBuf::from(d));
    }
    if std::env::var_os("SRL_APP_TEST").is_some() {
        return None;
    }
    let abs = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
    let base = if cfg!(windows) {
        abs("APPDATA")
    } else {
        abs("XDG_CONFIG_HOME").or_else(|| abs("HOME").map(|h| h.join(".config")))
    };
    base.map(|b| b.join("srl-render"))
}

thread_local! {
    /// What was last written (or read), so an unchanged queue isn't written again.
    static LAST: RefCell<String> = const { RefCell::new(String::new()) };
    static TIMER: slint::Timer = slint::Timer::default();
    static FAILED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The file is there but couldn't be opened: leave it alone this run.
    static HANDS_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The queue as it would be saved now. A render in progress or an item being
/// checked is saved as not done; a done item keeps its video.
fn current() -> Saved {
    APP.with(|a| {
        let a = a.borrow();
        let jobs = a
            .items
            .iter()
            .map(|it| SavedJob {
                input: it.path.clone(),
                name: it.name.clone(),
                map: it.map.clone(),
                range: Some(it.restored.unwrap_or((it.start, it.end))).filter(|(s, e)| s < e),
                follow: it.follow.clone(),
                done: it.output.clone().filter(|_| it.state == State::Done || it.restored.is_some()),
                paths: it
                    .paths
                    .iter()
                    .filter(|p| !p.is_empty() || p.done.is_some())
                    .map(|p| crate::editor::camera::CameraPath { render: Default::default(), ..p.clone() })
                    .collect(),
                skip: it.skip,
                over: it.over.clone(),
                mask: it.mask,
                race: it
                    .race
                    .iter()
                    .map(|r| format::SavedRunner {
                        file: r.path.clone(),
                        offset_ms: r.offset_ms,
                        colour: r.colour,
                        name: r.renamed.then(|| r.name.clone()),
                    })
                    .collect(),
                followed: it.followed,
            })
            .collect();
        Saved { defaults: a.defaults.clone(), jobs, selected: a.sel }
    })
}

/// Saves now if anything changed (on exit, and a second after a change).
pub(crate) fn save_now(ui: Option<&AppWindow>) {
    let Some(d) = dir().filter(|_| !HANDS_OFF.get()) else { return };
    let text = serde_json::to_string_pretty(&format::write(&current())).unwrap();
    if LAST.with(|l| *l.borrow() == text) {
        return;
    }
    match write_atomic(&d.join(FILE), text.as_bytes()) {
        Ok(()) => LAST.with(|l| *l.borrow_mut() = text),
        Err(e) => {
            eprintln!("app: couldn't save {}: {e}", d.join(FILE).display());
            // Said once a run; it is tried again on every change.
            if let (Some(ui), false) = (ui, FAILED.with(|f| f.replace(true))) {
                toast_for(ui, &format!("Couldn't save your queue and settings: {e}"), 8000);
            }
        }
    }
}

/// Saves a second after the last change (refresh calls this).
pub(crate) fn save_soon(ui: &AppWindow) {
    let weak = ui.as_weak();
    TIMER.with(|t| {
        t.start(slint::TimerMode::SingleShot, Duration::from_secs(1), move || {
            save_now(weak.upgrade().as_ref());
        })
    });
}

/// Puts back the saved defaults and queue (before files from the command line).
pub(crate) fn load(ui: &AppWindow) {
    let Some(d) = dir() else { return };
    let path = d.join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => {
            eprintln!("app: couldn't read {}: {e}", path.display());
            HANDS_OFF.set(true);
            toast_for(
                ui,
                &format!("Couldn't open your saved queue and settings ({e}); nothing is saved this time"),
                10000,
            );
            return;
        }
    };
    let (saved, problems) = format::read(&text, &default_settings());
    if !problems.is_empty() {
        // Keep the file as it was: the next save writes only what was read.
        let _ = std::fs::copy(&path, d.join(BAD));
        for p in &problems {
            eprintln!("app: {}: {p}", path.display());
        }
        let msg = if saved.jobs.is_empty() && saved.defaults == default_settings() {
            "Couldn't read your saved queue and settings, so they start fresh"
        } else {
            "Part of your saved queue and settings couldn't be read and was left out"
        };
        toast_for(ui, &format!("{msg}. The old file is kept as {}", d.join(BAD).display()), 10000);
    } else {
        LAST.with(|l| *l.borrow_mut() = text);
    }
    restore(ui, saved);
}

fn restore(ui: &AppWindow, saved: Saved) {
    let ids = APP.with(|a| {
        let mut a = a.borrow_mut();
        a.defaults = saved.defaults;
        let mut ids = vec![];
        for j in saved.jobs {
            a.next_id += 1;
            let mut it = new_item(a.next_id, j.input.clone(), j.over);
            it.name = j.name;
            it.run_line =
                crate::sourcejump::describe(&j.input).or_else(|| crate::momentum::describe(&j.input)).map(|r| r.1);
            it.map = j.map;
            it.mask = j.mask;
            it.follow = j.follow;
            it.output = j.done;
            it.paths = j.paths;
            it.skip = j.skip;
            if !j.race.is_empty() {
                it.race = j
                    .race
                    .iter()
                    .map(|r| {
                        let mut runner = crate::queue::race::read_runner(&r.file, r.colour)
                            .map(|(_, r)| r)
                            .unwrap_or_else(|| crate::queue::race::RaceRunner::missing(&r.file));
                        (runner.colour, runner.offset_ms) = (r.colour, r.offset_ms);
                        if let Some(n) = &r.name {
                            (runner.name, runner.renamed) = (n.clone(), true);
                        }
                        runner
                    })
                    .collect();
                it.followed = j.followed;
                it.path = it.race[it.followed.min(it.race.len() - 1)].path.clone();
            }
            it.restored = Some(j.range.unwrap_or_default());
            if it.path.exists() {
                ids.push(it.id);
            } else {
                it.state = State::Failed;
                it.status = "Can't find this file any more; put it back and restart, or remove it".into();
            }
            a.items.push(it);
        }
        a.sel = saved.selected.or((!a.items.is_empty()).then_some(0));
        ids
    });
    refresh(ui);
    check_items(ui.as_weak(), ids);
}
