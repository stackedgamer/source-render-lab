// A race's overlays: each frame the values of the runner the camera follows then, and the gap at their place.

use crate::camera::speed::FASTEST;
use crate::camera::whom::whom_at;
use crate::overlay::data::{Clock, Shown, Track, Values};
use crate::overlay::draw::Has;
use crate::overlay::gap::{by_place, Run};
use crate::replay::race::Lined;
use crate::settings::Settings;
use std::collections::HashMap;

/// Each runner's ticks (the job's order) and the tick each is on when the clip starts.
pub fn shown(runners: &[(Track, f64)], race: &[Lined], settings: &Settings, frames: u64) -> Shown {
    let fps = settings.fps as f64;
    let video_len = frames as f64 / fps;
    let timeline = settings.speed.timeline(video_len * FASTEST);
    let camera = settings.camera.with_freezes(&settings.speed);
    let slowed = settings.speed.is_on();
    // The clip's game time and the runner followed, per frame.
    let at: Vec<(f64, usize)> = (0..frames)
        .map(|i| {
            let v = i as f64 / fps;
            let g = if slowed { timeline.game_at(v) } else { v };
            (g, whom_at(&camera, &timeline, v).main().min(runners.len() - 1))
        })
        .collect();
    let mut values: Vec<Vec<Values>> = Vec::new();
    for (k, (track, clip)) in runners.iter().enumerate() {
        let mut t = track.clone();
        if let (Some(l), Clock::Run { .. }) = (race.get(k), &t.clock) {
            if l.converted {
                // A run made from a demo: its timer from where it was lined up to its last frame (a shavit run keeps
                // its own, the time it is ranked by).
                let (start, end) = (l.timer.round() as i64, l.finish as i64 + 1);
                t.clock = Clock::Run { start, end, time: (end - start) as f64 / l.tickrate as f64 };
            }
        }
        let rate = t.tickrate;
        values.push(t.values_at(at.iter().map(|(g, _)| clip - t.clip_start as f64 + g * rate)));
    }
    let gap = settings.overlays.gap.as_ref().filter(|_| race.len() > 1 && race.len() == runners.len());
    let mut matched: HashMap<(usize, usize), (usize, Vec<f64>)> = HashMap::new();
    let clip_len = at.last().map_or(0.0, |a| a.0);
    let mut out = Vec::with_capacity(frames as usize);
    for (i, &(g, f)) in at.iter().enumerate() {
        let mut v = values[f][i];
        if let Some(st) = gap {
            let x = runners[f].1 + g * runners[f].0.tickrate;
            v.gap = gap_at(runners, race, f, x, st.against, clip_len, &mut matched);
        }
        out.push(v);
    }
    let has = Has {
        keys: runners.iter().all(|(t, _)| t.buttons.is_some()),
        speed: runners.iter().all(|(t, _)| t.pos.is_some()),
        gap: race.len() > 1,
    };
    Shown { values: out, has }
}

/// Runner f, on its tick x: how much later it is here than the runner compared against (`against`, from 1;
/// 0, or itself: the one first here of the others), at its finish held there; None before its start.
fn gap_at(
    runners: &[(Track, f64)],
    race: &[Lined],
    f: usize,
    x: f64,
    against: usize,
    clip_len: f64,
    matched: &mut HashMap<(usize, usize), (usize, Vec<f64>)>,
) -> Option<f64> {
    let lf = &race[f];
    let from = lf.start.max(0.0);
    if x < from {
        return None;
    }
    let x = x.min(lf.finish);
    let mine = (x - lf.start) / lf.tickrate as f64;
    let others: Vec<usize> = match against.checked_sub(1).filter(|&r| r != f && r < race.len()) {
        Some(r) => vec![r],
        None => (0..race.len()).filter(|&r| r != f).collect(),
    };
    let mut first: Option<f64> = None;
    for r in others {
        let (base, on) = matched.entry((f, r)).or_insert_with(|| {
            let run = |k: usize, window: Option<(f64, f64)>| {
                let pos = runners[k].0.pos.as_deref().unwrap_or(&[]);
                let last = pos.len().saturating_sub(1) as f64;
                let l = &race[k];
                let (a, b) = window.unwrap_or((l.start, l.finish));
                let (a, b) = (a.max(l.start).clamp(0.0, last), b.min(l.finish).clamp(0.0, last));
                Run { pos, from: a as usize, to: b as usize, rate: l.tickrate as f64, zero: l.start }
            };
            // Runner f over the clip (a second either side), the other over their whole run.
            let rate = lf.tickrate as f64;
            let clip = runners[f].1;
            let a = run(f, Some((clip - rate, clip + (clip_len + 1.0) * rate)));
            let b = run(r, None);
            if a.pos.len() < 2 || b.pos.len() < 2 || a.to <= a.from || b.to <= b.from {
                return (0, vec![]);
            }
            (a.from, by_place(&a, &b))
        });
        if on.is_empty() {
            continue;
        }
        let u = (x - *base as f64).clamp(0.0, (on.len() - 1) as f64);
        let (i, j) = (u.floor() as usize, (u.ceil() as usize).min(on.len() - 1));
        let tick = on[i] + (on[j] - on[i]) * u.fract();
        let theirs = (tick - race[r].start) / race[r].tickrate as f64;
        first = Some(first.map_or(theirs, |t: f64| t.min(theirs)));
    }
    first.map(|t| mine - t)
}
