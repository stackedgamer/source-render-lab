// Checking queue items with the runner: kind, map, range and length, or why a file can't be rendered.

use super::{job_json, next_id, run_jobs};
use crate::maps::look_up_map;
use crate::out_dir;
use crate::overview;
use crate::queue::refresh;
use crate::queue::Item;
use crate::queue::Kind;
use crate::queue::State;
use crate::queue::APP;
use crate::AppWindow;
use crate::Settings;
use slint::Weak;
use srl_runner::error::Kind as ErrorKind;
use srl_runner::events::{Event, InputKind};
use srl_runner::game::profile::{Profile, CSS};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// (Re)checks these queue items with the runner: kind, map, length. A missing
/// map is looked up on fastdl.me.
pub(crate) fn check_items(weak: Weak<AppWindow>, ids: Vec<u64>) {
    let batch: Vec<(usize, Item, Settings)> = APP.with(|a| {
        let mut a = a.borrow_mut();
        let d = a.defaults.clone();
        a.items
            .iter_mut()
            .enumerate()
            .filter(|(_, it)| ids.contains(&it.id))
            .map(|(i, it)| {
                it.state = State::Checking;
                it.status = "Reading the file…".into();
                (i, it.clone(), d.clone())
            })
            .collect()
    });
    if batch.is_empty() {
        return;
    }
    if let Some(ui) = weak.upgrade() {
        refresh(&ui);
    }
    let ids: Vec<u64> = batch.iter().map(|(_, it, _)| it.id).collect();
    let job = job_json(&batch, true);
    static CHECKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let tag = format!("check-{}-{}", std::process::id(), CHECKS.fetch_add(1, Ordering::Relaxed));
    let file = out_dir().join(format!("{tag}.json"));
    let _ = std::fs::write(&file, serde_json::to_vec_pretty(&job).unwrap());
    let results = Arc::new(std::sync::Mutex::new(Vec::<(usize, Event)>::new()));
    let collect = results.clone();
    let on_event = move |e: Event| {
        if let Event::Checked { job, .. } = &e {
            collect.lock().unwrap().push((*job, e));
        }
    };
    let cleanup = file.clone();
    // The check runs on its own and isn't stopped; nothing to keep.
    let _ = run_jobs(next_id(), file, true, on_event, move |_| {
        let _ = std::fs::remove_file(&cleanup);
        let _ = std::fs::remove_file(cleanup.with_extension("results.json"));
        let results = std::mem::take(&mut *results.lock().unwrap());
        let _ = slint::invoke_from_event_loop(move || apply_checks(weak, ids, results));
    });
}

fn apply_checks(weak: Weak<AppWindow>, ids: Vec<u64>, results: Vec<(usize, Event)>) {
    let mut look_up: Vec<(&'static Profile, String)> = vec![];
    APP.with(|a| {
        let mut a = a.borrow_mut();
        for (job, e) in results {
            let Some(&id) = ids.get(job - 1) else { continue };
            let Some(it) = a.items.iter_mut().find(|it| it.id == id) else { continue };
            let Event::Checked { outcome, .. } = e else { continue };
            it.missing_map = None;
            it.missing_game = false;
            it.needs_map = false;
            it.rate_unknown = false;
            it.status_detail.clear();
            match outcome {
                Ok(c) => {
                    let info = c.info;
                    it.game = info.game;
                    it.map = info.map;
                    it.ticks = info.kind == InputKind::Demo;
                    it.tickrate = info.tickrate;
                    it.length = info.length;
                    // A restored item keeps its part of the file (within it now).
                    let restored = it.restored.take();
                    (it.start, it.end) = match restored.map(|(s, e)| (s.min(info.length), e.min(info.length))) {
                        Some((s, e)) if s < e => (s, e),
                        _ => (info.start, info.end),
                    };
                    let recorder = info.recorder.unwrap_or_default();
                    it.kind = if info.kind == InputKind::Replay {
                        Kind::Replay
                    } else if recorder.starts_with("SourceTV") {
                        Kind::SourceTv
                    } else {
                        Kind::Demo
                    };
                    it.recorder = match it.kind {
                        Kind::Replay if it.game.strata => format!("{} replay by {recorder}", it.game.name),
                        // An older shavit format, read as today's: which.
                        Kind::Replay if !recorder.is_empty() => format!("Older replay: {recorder}"),
                        Kind::Replay => "SourceJump replay".into(),
                        Kind::SourceTv => overview::sourcetv_line(&it.follow),
                        Kind::Demo => format!("recorded by {recorder}"),
                    };
                    it.state = State::Ready;
                    it.status.clear();
                    if restored.is_some() && it.output.as_ref().is_some_and(|v| v.exists()) {
                        it.state = State::Done;
                        it.progress = 1.0;
                        it.status = "Done".into();
                    }
                    // SourceTV: the whole file in view, so every player's line shows (a
                    // saved part would zoom in on one stretch and hide the rest).
                    if it.kind == Kind::SourceTv {
                        it.view = (0.0, it.length);
                    } else {
                        it.fit_view();
                    }
                    overview::read(weak.clone(), it);
                    crate::queue::race::line_up(weak.clone(), it);
                }
                Err(e) if e.kind == ErrorKind::MissingMap && e.map.is_some() => {
                    let m = e.map.unwrap();
                    it.state = State::Failed;
                    it.map = m.clone();
                    it.missing_map = Some(m.clone());
                    it.game = e.game.unwrap_or(&CSS);
                    if srl_runner::replay::file::has_replay_extension(&it.path) {
                        it.kind = Kind::Replay;
                    }
                    it.status = format!("The map {m} isn't on this PC");
                    look_up.push((it.game, m));
                }
                Err(e) if e.kind == ErrorKind::Install && e.game.is_some() => {
                    it.state = State::Failed;
                    it.game = e.game.unwrap();
                    it.missing_game = true;
                    // The row's note and button say where to look (game_folders.rs);
                    // an older version found says so (the runner's message).
                    it.status = if srl_runner::game::install::old_version_in_steam(it.game).is_some() {
                        let (first, rest) = e.message.split_at(1);
                        first.to_uppercase() + rest
                    } else {
                        format!("Can't find {} on this PC", it.game.name)
                    };
                }
                Err(e) if e.kind == ErrorKind::ReplayRateUnknown => {
                    it.state = State::Failed;
                    it.kind = Kind::Replay;
                    it.rate_unknown = true;
                    it.map = "map unknown".into();
                    // The row's own line and its ? say it (queue.slint); the runner's message has the measured rate.
                    it.status.clear();
                }
                Err(e) if e.kind == ErrorKind::ReplayWithoutMap => {
                    it.state = State::Failed;
                    it.kind = Kind::Replay;
                    it.needs_map = true;
                    it.map = "map unknown".into();
                    // The row's own line and its ? say it (queue.slint), the runner's message is long.
                    it.status.clear();
                }
                Err(e) => {
                    it.state = State::Failed;
                    it.status = e.message;
                    it.status_detail = e.detail.unwrap_or_default();
                }
            }
        }
        for it in a.items.iter_mut().filter(|it| ids.contains(&it.id)) {
            if it.state == State::Checking {
                it.state = State::Failed;
                it.status = "couldn't read the file".into();
            }
        }
    });
    for (game, m) in look_up {
        look_up_map(weak.clone(), game, m);
    }
    if let Some(ui) = weak.upgrade() {
        refresh(&ui);
    }
}
