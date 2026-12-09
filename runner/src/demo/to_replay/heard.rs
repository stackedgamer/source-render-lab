// A watched player's jumps from the server's footstep sounds, where the demo carries one for each take-off: exact where the path can only guess.
//
// A server plays a footstep on each take-off and landing (`PlayStepSound`);
// some send a watched replay bot's to the recorder, most none. The ground flag
// often misses a bhop's one tick on the ground and the path's arcs mistake a
// crouch or a slow landing (`overlay::jumps`), so where the footsteps cover
// the flagged take-offs, a footstep followed by a rise is the jump, and the
// render takes no guesses from the path there (`Frame::heard`).

use super::seen::Sample;
use crate::overlay::data::JUMP;
use crate::replay::write::{Frame, FL_ONGROUND};

/// Footsteps reach the demo a few ticks off the samples, which are put on when
/// the player moved: tried this far either way.
const SHIFT: i32 = 8;
/// A stretch is heard when its footsteps meet this share of its flagged take-offs, of at least `ENOUGH`.
const SHARE: f64 = 0.9;
const ENOUGH: usize = 10;
/// How late a footstep can be after its take-off (most 0-2 ticks, some 7).
const LATE: i32 = 8;
/// A take-off's rise over its first 3 ticks (a jump starts at 290-300 u/s; a step down or a landing never rises).
const RISE: f64 = 150.0;

/// Marks the jumps of each watched stretch the footsteps cover (ground the
/// tick before, jump held), and its frames as heard. `steps`: (demo tick,
/// entity) of each footstep sound. Returns how many stretches were heard.
pub(super) fn mark(ticks: &[Sample], frames: &mut [Frame], steps: &[(i32, usize)], rate: f64) -> usize {
    let mut heard = 0;
    let mut a = 0;
    while a < ticks.len() {
        let same = |i: usize| {
            i < ticks.len()
                && !ticks[i].own
                && ticks[i].entity == ticks[a].entity
                && ticks[i].tick == ticks[a].tick + (i - a) as i32
        };
        let mut b = a;
        while same(b + 1) {
            b += 1;
        }
        if same(a) && stretch(&ticks[a..=b], &mut frames[a..=b], steps, rate) {
            heard += 1;
        }
        a = b + 1;
    }
    heard
}

/// One player watched tick after tick: true if heard.
fn stretch(ticks: &[Sample], frames: &mut [Frame], steps: &[(i32, usize)], rate: f64) -> bool {
    let n = frames.len();
    let ground = |f: &[Frame], i: usize| f[i].flags & FL_ONGROUND != 0;
    let take_offs: Vec<i32> = (1..n)
        .filter(|&i| ground(frames, i - 1) && !ground(frames, i) && frames[i].pos[2] > frames[i - 1].pos[2])
        .map(|i| i as i32)
        .collect();
    let first = ticks[0].tick;
    let mine: Vec<i32> = steps
        .iter()
        .filter(|&&(t, e)| e == ticks[0].entity && t >= first - SHIFT && t < first + n as i32 + SHIFT)
        .map(|&(t, _)| t - first)
        .collect();
    let near = |s: &[i32], t: i32, r: i32| s.iter().any(|&x| (x - t).abs() <= r);
    let shift =
        (-SHIFT..=SHIFT).max_by_key(|&d| mine.iter().filter(|&&s| take_offs.contains(&(s + d))).count()).unwrap_or(0);
    let mut mine: Vec<i32> = mine.iter().map(|s| s + shift).filter(|&s| s >= 1 && s < n as i32).collect();
    mine.sort_unstable();
    let covered = take_offs.iter().filter(|&&t| near(&mine, t, 2)).count();
    if take_offs.len() < ENOUGH || (covered as f64) < SHARE * take_offs.len() as f64 {
        return false;
    }
    // Footsteps a tick or two apart are one landing and its take-off.
    let mut clusters: Vec<(i32, i32)> = vec![];
    for &s in &mine {
        match clusters.last_mut() {
            Some(c) if s - c.1 <= 3 => c.1 = s,
            _ => clusters.push((s, s)),
        }
    }
    let rises = |t: usize| t + 3 < n && (frames[t + 3].pos[2] - frames[t].pos[2]) as f64 * rate / 3.0 > RISE;
    // A footstep reaches the demo up to 8 ticks after its take-off: the
    // take-off the flags show nearest it, else the rise off the lowest point.
    let mut jumps: Vec<usize> = clusters
        .iter()
        .map(|&(from, to)| {
            let flagged = take_offs.iter().copied().filter(|&t| t >= from - LATE && t <= to + 2);
            flagged.min_by_key(|&t| (t - to).abs()).map_or_else(
                || {
                    let low = ((from - LATE).max(0) as usize..=to as usize)
                        .rev()
                        .min_by(|&a, &b| frames[a].pos[2].total_cmp(&frames[b].pos[2]));
                    low.map_or(to as usize, |l| l + 1)
                },
                |t| t as usize,
            )
        })
        .filter(|&t| rises(t))
        .collect();
    // With the flags' take-offs no footstep is near (a few the server left
    // out); where they touch the ground twice a tick or three apart, one jump: the later.
    let unheard: Vec<usize> =
        take_offs.iter().map(|&t| t as usize).filter(|&t| !jumps.iter().any(|&j| j.abs_diff(t) <= 6)).collect();
    jumps.extend(unheard);
    jumps.sort_unstable();
    jumps.reverse();
    jumps.dedup_by(|earlier, later| later.abs_diff(*earlier) <= 3);
    for &t in &take_offs {
        frames[t as usize].buttons &= !JUMP;
    }
    for t in jumps {
        frames[t - 1].flags |= FL_ONGROUND;
        frames[t].flags &= !FL_ONGROUND;
        frames[t].buttons |= JUMP;
    }
    frames.iter_mut().for_each(|f| f.heard = true);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bot bhopping every 60 ticks: z rises 3 units a tick for 30, falls for 30;
    /// the flags show the ground tick (the low point) of every other jump only.
    fn run(jumps: usize) -> (Vec<Sample>, Vec<Frame>) {
        let n = jumps * 60 + 10;
        let ticks: Vec<Sample> = (0..n)
            .map(|i| Sample {
                tick: 1000 + i as i32,
                moved: None,
                entity: 2,
                pos: [i as f64, 0.0, 0.0],
                angles: [0.0; 2],
                flags: 0,
                move_type: 2,
                own: false,
                teleports: None,
            })
            .collect();
        let frames = (0..n)
            .map(|i| {
                let k = i % 60;
                let z = if i < 60 {
                    0.0
                } else if k < 30 {
                    3.0 * k as f32
                } else {
                    3.0 * (60 - k) as f32
                };
                let flagged = (i / 60) % 2 == 1;
                Frame {
                    pos: [i as f32, 0.0, z],
                    flags: if k == 0 && flagged { FL_ONGROUND } else { 0 },
                    ..Frame::default()
                }
            })
            .collect();
        (ticks, frames)
    }

    #[test]
    fn footsteps_on_every_take_off_mark_the_missed_ones() {
        let (ticks, mut frames) = run(30);
        // Every take-off's footstep, heard 2 ticks late; and one walking step (no rise) at 15.
        let mut steps: Vec<(i32, usize)> = (1..30).map(|j| (1000 + 60 * j + 3, 2)).collect();
        steps.push((1015, 2));
        assert_eq!(mark(&ticks, &mut frames, &steps, 100.0), 1);
        let jumps: Vec<usize> = (0..frames.len()).filter(|&i| frames[i].buttons & JUMP != 0).collect();
        assert_eq!(jumps, (1..30).map(|j| 60 * j + 1).collect::<Vec<_>>());
        assert!(frames.iter().all(|f| f.heard));
    }

    #[test]
    fn a_double_touch_is_one_jump() {
        for heard in [true, false] {
            let (ticks, mut frames) = run(50);
            // Jump 7's flags touch the ground at 418 too, rising off it at 419.
            frames[418].flags |= FL_ONGROUND;
            frames[419].pos[2] = 9.0;
            let steps: Vec<(i32, usize)> =
                (1..50).filter(|&j| heard || j != 7).map(|j| (1000 + 60 * j + 3, 2)).collect();
            assert_eq!(mark(&ticks, &mut frames, &steps, 100.0), 1);
            let jumps: Vec<usize> = (400..440).filter(|&i| frames[i].buttons & JUMP != 0).collect();
            assert_eq!(jumps, [421], "footstep heard: {heard}");
        }
    }

    #[test]
    fn too_few_footsteps_change_nothing() {
        let (ticks, mut frames) = run(30);
        let steps: Vec<(i32, usize)> = (1..10).map(|j| (1000 + 60 * j, 2)).collect();
        assert_eq!(mark(&ticks, &mut frames, &steps, 100.0), 0);
        assert!(frames.iter().all(|f| !f.heard && f.buttons == 0));
    }
}
