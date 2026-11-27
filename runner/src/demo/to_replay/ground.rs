// Landings a demo's missed updates hid: a bhop is on the ground for one tick, and when no update came on it, the ticks drawn across stayed in the air, so the replay lost that landing's footstep and the jump after it.

use super::seen::Sample;
use crate::replay::write::{FL_DUCKING, FL_ONGROUND};

/// The game's sv_gravity, units/s².
const GRAVITY: f64 = 800.0;
/// How much faster upward than gravity alone allows the player leaves a gap
/// before they must have pushed off the ground there, u/s. A jump from a
/// landing turns about 300 u/s down into 301 up; a crouch or a bumpy update
/// stays well under this.
const PUSH: f64 = 200.0;
/// Gaps up to this many ticks, with the samples either side at most this
/// far out: the arcs are guessed from them.
const LONGEST: i32 = 10;
const NEAR: i32 = 4;
/// The most a jump sends the player up at, u/s: 301 from flat ground, more
/// off a slope. Faster out of a gap is the jitter a crouch in the air leaves.
const JUMP_MOST: f64 = 450.0;

/// In each gap drawn across where the player fell in and came out rising
/// faster than gravity allows, marks on the ground the tick the two arcs meet
/// and draws the height along them. `ticks` holds every tick from the first
/// sample's on. Returns how many landings it put back.
pub(super) fn restore_landings(samples: &[Sample], ticks: &mut [Sample], interval: f64) -> usize {
    let Some(first) = ticks.first().map(|t| t.tick) else { return 0 };
    let mut restored = 0;
    for w in samples.windows(6) {
        let [o, p, a, b, q, r] = [&w[0], &w[1], &w[2], &w[3], &w[4], &w[5]];
        let gap = b.tick - a.tick;
        // In the air throughout, one player, no teleport, one crouch state from a
        // sample further out on each side (crouching or standing up in the air
        // moves the feet 18 units, and the updates around it jitter).
        let steady = |s: &Sample| {
            s.entity == a.entity
                && s.teleports == a.teleports
                && s.flags & FL_ONGROUND == 0
                && s.flags & FL_DUCKING == a.flags & FL_DUCKING
        };
        if !(2..=LONGEST).contains(&gap)
            || a.tick - p.tick > NEAR
            || q.tick - b.tick > NEAR
            || ![o, p, b, q, r].iter().all(|s| steady(s))
            || !steady(a)
        {
            continue;
        }
        let (tp, tq) = ((a.tick - p.tick) as f64 * interval, (q.tick - b.tick) as f64 * interval);
        // Vertical speeds at a and at b, from the moves either side.
        let va = (a.pos[2] - p.pos[2]) / tp - GRAVITY * tp / 2.0;
        let vb = (q.pos[2] - b.pos[2]) / tq + GRAVITY * tq / 2.0;
        let span = gap as f64 * interval;
        if vb - (va - GRAVITY * span) < PUSH || vb > JUMP_MOST {
            continue;
        }
        // The arc out of a and the arc into b, t seconds after a.
        let from_a = |t: f64| a.pos[2] + va * t - GRAVITY * t * t / 2.0;
        let into_b = |t: f64| b.pos[2] + vb * (t - span) - GRAVITY * (t - span) * (t - span) / 2.0;
        let Some(meet) = (1..gap).min_by(|&i, &j| {
            let d = |k: i32| (from_a(k as f64 * interval) - into_b(k as f64 * interval)).abs();
            d(i).total_cmp(&d(j))
        }) else {
            continue;
        };
        let ground = from_a(meet as f64 * interval).min(into_b(meet as f64 * interval));
        // The ground is the lowest point between them.
        if ground > a.pos[2].min(b.pos[2]) + 1.0 {
            continue;
        }
        for k in 1..gap {
            let Some(t) = ticks.get_mut((a.tick + k - first) as usize) else { break };
            let at = k as f64 * interval;
            t.pos[2] = match k.cmp(&meet) {
                std::cmp::Ordering::Less => from_a(at),
                std::cmp::Ordering::Equal => ground,
                std::cmp::Ordering::Greater => into_b(at),
            };
            if k == meet {
                t.flags |= FL_ONGROUND;
            }
        }
        restored += 1;
    }
    restored
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(tick: i32, z: f64) -> Sample {
        Sample {
            tick,
            moved: None,
            entity: 1,
            pos: [0.0, 0.0, z],
            angles: [0.0, 0.0],
            flags: 0,
            move_type: 2,
            own: false,
            teleports: None,
        }
    }

    /// Every tick from a's to b's, a's held, as fill() leaves a gap before the heights are drawn.
    fn filled(samples: &[Sample]) -> Vec<Sample> {
        let mut out = vec![];
        for w in samples.windows(2) {
            out.extend((w[0].tick..w[1].tick).map(|t| Sample { tick: t, ..w[0] }));
        }
        out.push(*samples.last().unwrap());
        out
    }

    #[test]
    fn a_bounce_inside_a_gap_lands() {
        // Falling at 300 u/s onto z 0 at tick 3, jumping at 301 u/s; updates
        // missed from tick 2 to 4 (100 tick).
        let fall = |t: f64| -3.0 * t - 0.04 * t * t; // per tick, landing at t = 0
        let rise = |t: f64| 3.01 * t - 0.04 * t * t;
        let samples = [
            at(0, fall(-4.0)),
            at(1, fall(-3.0)),
            at(2, fall(-2.0)),
            at(6, rise(2.0)),
            at(7, rise(3.0)),
            at(8, rise(4.0)),
        ];
        let mut ticks = filled(&samples);
        assert_eq!(restore_landings(&samples, &mut ticks, 0.01), 1);
        let ground: Vec<i32> = ticks.iter().filter(|t| t.flags & FL_ONGROUND != 0).map(|t| t.tick).collect();
        assert_eq!(ground, [4]);
        assert!(ticks[4].pos[2].abs() < 0.5, "{}", ticks[4].pos[2]);
    }

    #[test]
    fn an_arc_without_a_bounce_stays_in_the_air() {
        // One arc through the top of a jump, updates missed for 4 ticks.
        let arc = |t: f64| 3.0 * t - 0.04 * t * t;
        let samples = [
            at(0, arc(29.0)),
            at(1, arc(30.0)),
            at(2, arc(31.0)),
            at(6, arc(35.0)),
            at(7, arc(36.0)),
            at(8, arc(37.0)),
        ];
        let mut ticks = filled(&samples);
        assert_eq!(restore_landings(&samples, &mut ticks, 0.01), 0);
        // Just after crouching in the air (the feet 18 units up, then jitter):
        // not a bounce either.
        let mut samples = samples;
        samples[0].pos[2] -= 18.0;
        for s in &mut samples[1..] {
            s.flags = FL_DUCKING;
        }
        samples[4].pos[2] += 6.0;
        assert_eq!(restore_landings(&samples, &mut filled(&samples), 0.01), 0);
    }
}
