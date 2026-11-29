// A race's runners on the Camera page's timeline (docs/editor-camera.md): a lane each, from where their timer
// starts to their finish on the followed run's time; dragging one nudges its offset (the open game shows it at
// once), reset puts it back on the automatic line-up. The offsets live on the queue item, not in the page's undo.

use super::{lane, live, CameraOf, Page, PAGE};
use crate::queue::APP;
use crate::{AppWindow, CamRunner};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use srl_runner::replay::race::{on_followed, Lined};
use std::cell::Cell;

/// Offsets beyond this (ms) are surely a mistake: a minute either way.
const MOST: f64 = 60_000.0;

thread_local! {
    /// The runner being dragged, and its offset when the drag started.
    static DRAG: Cell<Option<(usize, f64)>> = const { Cell::new(None) };
}

/// The runners' lanes, in the queue's order, on the timeline's time.
pub(super) fn push(ui: &AppWindow, p: &Page) {
    let rows = APP.with(|a| {
        let a = a.borrow();
        let Some(it) = a.items.iter().find(|it| it.id == p.item).filter(|it| it.is_race()) else { return vec![] };
        // Every runner lined up, with the offsets as they are now, in the job's order (the followed first).
        let order = it.job_order();
        let race: Option<Vec<Lined>> = order
            .iter()
            .map(|&k| {
                let r = &it.race[k];
                r.lined.clone().map(|l| Lined { start: l.offset_by(r.offset_ms), ..l })
            })
            .collect();
        let part = it.secs(it.start);
        let u = |t: f64| lane::u_of(&p.sections, t - part, 0.0) as f32;
        it.race
            .iter()
            .enumerate()
            .map(|(k, r)| {
                let [red, green, blue] = r.colour;
                let at = order.iter().position(|&o| o == k).unwrap_or(0);
                let (from, to, open) = match &race {
                    Some(race) => {
                        let (a, b) = (on_followed(race, at, race[at].timer), on_followed(race, at, race[at].finish));
                        (u(a), u(b), b - part > p.run)
                    }
                    None => (0.0, 0.0, false),
                };
                CamRunner {
                    name: r.name.clone().into(),
                    colour: slint::Color::from_rgb_u8(red, green, blue),
                    from,
                    to,
                    finishes: !open,
                    label: if r.offset_ms == 0.0 {
                        String::new()
                    } else {
                        format!("{:+.3} s by hand", r.offset_ms / 1000.0)
                    }
                    .into(),
                    nudged: r.offset_ms != 0.0,
                    followed: k == it.followed,
                    known: race.is_some(),
                }
            })
            .collect::<Vec<_>>()
    });
    let s = ui.camera();
    let old = s.get_runners();
    match old.as_any().downcast_ref::<VecModel<CamRunner>>() {
        // In place, so a lane being dragged stays under the mouse.
        Some(m) if m.row_count() == rows.len() => {
            for (i, r) in rows.into_iter().enumerate() {
                if m.row_data(i).as_ref() != Some(&r) {
                    m.set_row_data(i, r);
                }
            }
        }
        _ => s.set_runners(ModelRc::new(VecModel::from(rows))),
    }
}

/// Runner `k`'s lane dragged `by` seconds (from where the drag started); `done`: let go.
pub(super) fn drag(ui: &AppWindow, k: usize, by: f64, done: bool) {
    let Some(item) = PAGE.with(|p| p.borrow().as_ref().map(|p| p.item)) else { return };
    let base = DRAG.get().filter(|d| d.0 == k).map(|d| d.1).or_else(|| {
        let now = APP.with(|a| {
            let a = a.borrow();
            let it = a.items.iter().find(|it| it.id == item)?;
            (k != it.followed).then(|| it.race.get(k).map(|r| r.offset_ms)).flatten()
        })?;
        DRAG.set(Some((k, now)));
        Some(now)
    });
    let Some(base) = base else { return };
    set(ui, item, k, (base + by * 1000.0).round().clamp(-MOST, MOST));
    if done {
        DRAG.set(None);
        crate::queue::refresh(ui);
    }
}

/// Runner `k` back on the automatic line-up.
pub(super) fn reset(ui: &AppWindow, k: usize) {
    let Some(item) = PAGE.with(|p| p.borrow().as_ref().map(|p| p.item)) else { return };
    set(ui, item, k, 0.0);
    crate::queue::refresh(ui);
}

fn set(ui: &AppWindow, item: u64, k: usize, ms: f64) {
    let changed = APP.with(|a| {
        let mut a = a.borrow_mut();
        let r = a.items.iter_mut().find(|it| it.id == item).and_then(|it| it.race.get_mut(k))?;
        (r.offset_ms != ms).then(|| r.offset_ms = ms)
    });
    if changed.is_some() {
        super::push(ui);
        live::line_up(ui);
    }
}

/// The map's start line where the followed runner is at the playhead, heading the way they go: runs made from a
/// demo then line up where they cross it (race_start.rs). For a map without a start zone, or one that doesn't fit.
pub(super) fn start_line_here(ui: &AppWindow) {
    use srl_runner::replay::race_start::{dir_yaw, heading, pose_at, RaceStart};
    let Some((item, t)) = PAGE.with(|p| p.borrow().as_ref().map(|p| (p.item, p.at().0))) else { return };
    let found = APP.with(|a| {
        let a = a.borrow();
        let it = a.items.iter().find(|it| it.id == item).filter(|it| it.is_race())?;
        let l = it.race.get(it.followed)?.lined.clone()?;
        Some((it.map.clone(), l.file, (t + it.secs(it.start)) * l.tickrate as f64))
    });
    let Some((map, file, tick)) = found else { return };
    let line = srl_runner::replay::race::positions(&file).ok().and_then(|pos| {
        let (dir, speed) = heading(&pos, tick)?;
        (speed > 0.5).then(|| RaceStart::Line { at: pose_at(&pos, tick), yaw: dir_yaw(dir) })
    });
    let Some(line) = line else {
        crate::toast::toast_for(ui, "The runner stands still there: move the playhead to where they set off", 5000);
        return;
    };
    crate::race_start::set(&ui.as_weak(), &map, line, crate::race_start::From::Line);
    crate::toast::toast_for(ui, &format!("Races of {map} now start where each runner crosses this spot"), 5000);
    crate::queue::refresh(ui);
}
