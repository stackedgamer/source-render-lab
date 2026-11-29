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

/// How often places are worked out, and how long a new order must hold to show, game seconds.
const PLACE_STEP: f64 = 0.02;
const PLACE_HOLD: f64 = 0.4;

/// Each runner's place over the clip (the job's order, as lined up): from game second g (since the clip's start) it
/// is p, written where it changes. 1 + how many others reached the spot it is on sooner after the start (the gap's
/// matching); at its finish held there, so finishers rank by time; 0 before its start. A new order shows only once
/// it holds for PLACE_HOLD (runners side by side swap back and forth), from where it began.
pub fn places(runners: &[(Track, f64)], race: &[Lined], game_len: f64) -> Vec<Vec<(f64, u8)>> {
    let n = runners.len();
    let mut out = vec![Vec::<(f64, u8)>::new(); n];
    if race.len() != n || n < 2 {
        return out;
    }
    let mut matched = HashMap::new();
    let steps = (game_len / PLACE_STEP).ceil() as usize;
    let at = |i: usize| (i as f64 * PLACE_STEP).min(game_len);
    let orders: Vec<Vec<u8>> = (0..=steps)
        .map(|i| {
            (0..n)
                .map(|k| {
                    let x = runners[k].1 + at(i) * runners[k].0.tickrate;
                    if x < race[k].start.max(0.0) {
                        return 0;
                    }
                    // A runner the matching misses (another route) counts as behind.
                    let ahead = (0..n)
                        .filter(|&r| r != k)
                        .filter(|&r| {
                            gap_at(runners, race, k, x, r + 1, game_len, &mut matched).is_some_and(|d| d > 0.0)
                        })
                        .count();
                    (ahead + 1).min(255) as u8
                })
                .collect()
        })
        .collect();
    let hold = (PLACE_HOLD / PLACE_STEP).round() as usize;
    let mut shown: Option<&Vec<u8>> = None;
    let mut i = 0;
    while i < orders.len() {
        let run = orders[i..].iter().take_while(|o| *o == &orders[i]).count();
        if shown != Some(&orders[i]) && (run >= hold || i + run == orders.len() || shown.is_none()) {
            for k in 0..n {
                if out[k].last().is_none_or(|&(_, p)| p != orders[i][k]) {
                    out[k].push((at(i), orders[i][k]));
                }
            }
            shown = Some(&orders[i]);
        }
        i += run;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replay::race::LinedBy;

    /// A run along x at `speed` units a tick for `n` ticks, its clock from tick 0.
    fn run(speed: f64, n: usize) -> (Track, Lined) {
        let pos: Vec<[f64; 3]> = (0..n).map(|i| [i as f64 * speed, 0.0, 0.0]).collect();
        let track = Track {
            tickrate: 100.0,
            first: 0,
            pos: Some(pos),
            buttons: None,
            take_offs: None,
            clock: Clock::Run { start: 0, end: n as i64 - 1, time: (n - 1) as f64 / 100.0 },
            clip_start: 0,
            smooth: false,
        };
        let lined = Lined {
            file: "a.replay".into(),
            tickrate: 100.0,
            start: 10.0,
            auto: 10.0,
            timer: 10.0,
            finish: (n - 1) as f64,
            colour: [255; 3],
            alpha: 100,
            converted: false,
            by: LinedBy::Timer,
            name: String::new(),
        };
        (track, lined)
    }

    #[test]
    fn places_follow_who_got_there_first() {
        // Both stand still until their start (tick 10, 0.1 s). Runner 1 goes 20 units a tick to 2000, then 5;
        // runner 2 a steady 10, catching up at 2000 + 5 (100 g - 110) = 1000 (g - 0.1): 3.1 s.
        let (mut t1, l1) = run(0.0, 400);
        let (mut t2, l2) = run(0.0, 400);
        for i in 0..400 {
            let t = i as f64 - 10.0;
            t1.pos.as_mut().unwrap()[i][0] = if t < 100.0 { 20.0 * t } else { 2000.0 + 5.0 * (t - 100.0) }.max(0.0);
            t2.pos.as_mut().unwrap()[i][0] = (10.0 * t).max(0.0);
        }
        let p = places(&[(t1, 0.0), (t2, 0.0)], &[l1, l2], 3.9);
        // Level for a moment at the start (too short to show), then runner 1 leads until runner 2 catches up.
        let at = |k: usize, g: f64| p[k].iter().rev().find(|q| q.0 <= g + 1e-9).map_or(0, |q| q.1);
        assert_eq!((at(0, 0.0), at(1, 0.0)), (0, 0), "{p:?}");
        assert_eq!((at(0, 0.15), at(1, 0.15)), (1, 2), "{p:?}");
        assert_eq!((at(0, 2.0), at(1, 2.0)), (1, 2), "{p:?}");
        assert_eq!((at(0, 3.5), at(1, 3.5)), (2, 1), "{p:?}");
        let swap = p[1].last().unwrap().0;
        assert!((swap - 3.1).abs() < 0.05, "{p:?}");
    }
}
