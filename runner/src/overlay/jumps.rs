// Where the player jumped, for the gain overlay: a replay's recorded ground flag and jump button; a demo's flags with the jumps its path shows where the flags missed them; the feet's height only where neither exists.

use crate::demo::net::Demo;
use crate::demo::to_replay::{convert, Who};
use crate::overlay::data::{Track, JUMP, TELEPORT_SPEED};
use crate::replay::write::FL_ONGROUND;

/// Per tick, whether the player jumped on it as the game counts a jump
/// (CCSGameMovement::CheckJumpButton) and srl_replay plays one
/// (`srl_replay_body.sp`): the first tick off the ground with jump held. A
/// walk off a ledge isn't one; a crouch-jump is.
pub fn from_ground(flags: &[u32], buttons: &[u32]) -> Vec<bool> {
    (0..flags.len())
        .map(|t| {
            t > 0
                && flags[t - 1] & FL_ONGROUND != 0
                && flags[t] & FL_ONGROUND == 0
                && buttons.get(t).is_some_and(|b| b & JUMP != 0)
        })
        .collect()
}

/// Per tick, from the feet's height alone: upward speed appearing at once,
/// 100-400 u/s. A SourceJump replay's take-off tick rises at 425-450 u/s
/// mostly, and crouching or standing up in the air moves the feet 18 units in
/// one tick, so this finds under half the jumps there (bhop_lego2 206 for 427,
/// 43 of them false): only where nothing better exists (Momentum, other
/// games' demos).
pub fn from_height(pos: &[[f64; 3]], tickrate: f64) -> Vec<bool> {
    let mut jumps = vec![false; pos.len()];
    let mut vz_before = 0.0;
    for t in 1..pos.len() {
        let (a, b) = (pos[t - 1], pos[t]);
        let v = (b[0] - a[0]).hypot(b[1] - a[1]) * tickrate;
        let vz = (b[2] - a[2]) * tickrate;
        jumps[t] = vz - vz_before > 150.0 && vz > 100.0 && vz < 400.0;
        vz_before = if v > TELEPORT_SPEED { 0.0 } else { vz };
    }
    jumps
}

/// Ticks either side of a low point that the fall into it and the rise out
/// of it are measured over.
const ARC: usize = 4;

/// Per tick, a bhop read from the path itself: the first tick rising out of
/// a low point the player fell into, each way faster than 150 u/s over the 4
/// ticks either side. On SourceJump replays 97% of these are the recorded
/// take-off, on its tick, and 2-3% aren't jumps; a jump from standing isn't
/// one (no fall before it).
pub fn from_arcs(pos: &[[f64; 3]], tickrate: f64) -> Vec<bool> {
    let n = pos.len();
    let mut jumps = vec![false; n];
    let mut last = None;
    for t in ARC..n.saturating_sub(ARC) {
        let z = |k: usize| pos[k][2];
        let low = (t - ARC..=t + ARC).all(|k| z(t) <= z(k));
        let rate = tickrate / ARC as f64;
        let arc = low && (z(t - ARC) - z(t)) * rate >= 150.0 && (z(t + ARC) - z(t)) * rate >= 150.0;
        let teleport = (t - ARC + 1..=t + ARC)
            .any(|k| (pos[k][0] - pos[k - 1][0]).hypot(pos[k][1] - pos[k - 1][1]) * tickrate > TELEPORT_SPEED);
        if arc && !teleport && last.is_none_or(|l| t - l > 2 * ARC) {
            jumps[t + 1] = true;
            last = Some(t);
        }
    }
    jumps
}

/// A demo's jumps: those its ground flag shows, and those its path shows
/// (`from_arcs`) that the flags missed. A replay bot's flag often lacks the
/// one tick on the ground, and SourceTV's snapshots (every 6 ticks) skip it
/// or show it late, so the path's tick stands where both have the jump.
pub fn flags_and_arcs(flags: &[bool], arcs: &[bool]) -> Vec<bool> {
    let near = 6;
    let mut out = arcs.to_vec();
    out.resize(flags.len().max(arcs.len()), false);
    for t in (0..flags.len()).filter(|&t| flags[t]) {
        if !(t.saturating_sub(near)..(t + near + 1).min(arcs.len())).any(|k| arcs[k]) {
            out[t] = true;
        }
    }
    out
}

/// Per tick, the speed at the last jump against the jump before (0 until two jumps).
pub fn gains(jumps: &[bool], speed: &[f64]) -> Vec<f64> {
    let (mut last_jump, mut g) = (None::<f64>, 0.0);
    let mut out = vec![0.0; speed.len()];
    for (t, &s) in speed.iter().enumerate() {
        if jumps.get(t) == Some(&true) {
            if let Some(j) = last_jump {
                g = s - j;
            }
            last_jump = Some(s);
        }
        out[t] = g;
    }
    out
}

impl Track {
    /// A CS:S demo's jumps: the take-offs in the ground flag and keys its
    /// replay would carry (`demo::to_replay`: the followed player's
    /// `m_fFlags`, landings that missed updates hid put back; the recorder's
    /// own keys, or a jump on each rising take-off of a watched player), with
    /// those the path shows that the flags missed (`flags_and_arcs`). It
    /// decodes the demo's network data up to the clip's end, so only the gain
    /// asks for it. `who`: SourceTV's followed player. Unchanged (the feet's
    /// height) where the demo can't be made into a replay (other games, Momentum).
    pub fn with_demo_ground(mut self, demo: &Demo, who: Option<Who>) -> Track {
        let span = self.pos.as_ref().map_or(0, Vec::len);
        let (first, last) = (self.first as i32, self.first as i32 + span as i32 - 1);
        if span < 2 {
            return self;
        }
        let Ok((replay, summary)) = convert(demo, Some((first - 4, last + 4)), who) else { return self };
        let at = |i: i64| {
            usize::try_from(first as i64 + i - summary.first_tick as i64).ok().and_then(|k| replay.frames.get(k))
        };
        let d = best_shift(self.pos.as_deref().unwrap_or_default(), |i| at(i).map(|f| f.pos.map(f64::from)));
        // Ticks without a converted frame count as in the air: no take-off there.
        let flags: Vec<u32> = (0..span as i64).map(|i| at(i + d).map_or(0, |f| f.flags)).collect();
        let buttons: Vec<u32> = (0..span as i64).map(|i| at(i + d).map_or(0, |f| f.buttons)).collect();
        let arcs = from_arcs(self.pos.as_deref().unwrap_or_default(), self.tickrate);
        self.take_offs = Some(flags_and_arcs(&from_ground(&flags, &buttons), &arcs));
        self
    }
}

/// The shift in ticks that puts a demo's converted frames on its camera's
/// ticks: the one whose moves best match the camera's. The two can be a tick
/// apart (bhop_hyperion: the camera a tick ahead; bhoplego125: none), and
/// the gain reads the camera's speed at each jump. Moves, not places, so a
/// chase camera behind the player fits too.
fn best_shift(pos: &[[f64; 3]], frame: impl Fn(i64) -> Option<[f64; 3]>) -> i64 {
    let fit = |d: i64| -> f64 {
        (1..pos.len() as i64)
            .filter_map(|i| {
                let (a, b) = (frame(i - 1 + d)?, frame(i + d)?);
                let (p, q) = (pos[i as usize - 1], pos[i as usize]);
                // Capped, so a teleport doesn't decide it.
                Some(((b[0] - a[0]) - (q[0] - p[0])).hypot((b[1] - a[1]) - (q[1] - p[1])).min(50.0))
            })
            .sum()
    };
    (-4..=4).min_by(|&a, &b| fit(a).total_cmp(&fit(b)).then(a.abs().cmp(&b.abs()))).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUCK: u32 = crate::overlay::data::DUCK;

    #[test]
    fn a_take_off_is_the_first_tick_in_the_air_with_jump_held() {
        // On the ground 0-2, jumps at 3; lands at 6, jumps at 7 holding duck too;
        // walks off a ledge at 10 (no jump held); jump held in the air at 12.
        let ground = [1, 1, 1, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0];
        let buttons = [0, 0, JUMP, JUMP, 0, 0, JUMP, JUMP | DUCK, DUCK, 0, 0, 0, JUMP];
        let flags: Vec<u32> = ground.iter().map(|&g| g * FL_ONGROUND).collect();
        let jumps: Vec<usize> =
            from_ground(&flags, &buttons).iter().enumerate().filter(|j| *j.1).map(|j| j.0).collect();
        assert_eq!(jumps, [3, 7]);
    }

    /// A jump at 290 u/s and 100 tick from z 0, landing back on z 0, crouched from `duck_at` (18 units up, at once).
    fn hop(ticks: usize, duck_at: Option<usize>) -> (Vec<[f64; 3]>, Vec<u32>) {
        let (mut z, mut vz) = (0.0, 290.0);
        let (mut pos, mut flags) = (vec![[0.0; 3]], vec![FL_ONGROUND]);
        for t in 1..ticks {
            z += vz / 100.0;
            vz -= 8.0;
            let on = z <= 0.0;
            if on {
                (z, vz) = (0.0, 0.0);
            }
            let lift = if duck_at.is_some_and(|d| t >= d) && !on { 18.0 } else { 0.0 };
            pos.push([t as f64 * 10.0, 0.0, z + lift]);
            flags.push(if on { FL_ONGROUND } else { 0 });
        }
        (pos, flags)
    }

    #[test]
    fn a_crouch_jump_is_one_by_the_ground_flag_not_by_the_height() {
        let (pos, flags) = hop(30, Some(1));
        let buttons = vec![JUMP | DUCK; pos.len()];
        assert!(!from_height(&pos, 100.0).contains(&true));
        assert_eq!(from_ground(&flags, &buttons).iter().filter(|j| **j).count(), 1);
        // Standing: both see it, on the same tick.
        let (pos, flags) = hop(30, None);
        let by_height: Vec<bool> = from_height(&pos, 100.0);
        assert_eq!(by_height, from_ground(&flags, &vec![JUMP; pos.len()]));
    }

    #[test]
    fn bhops_read_from_the_path() {
        // Two hops off flat ground at 100 tick, landing at 290 u/s; standing first.
        let (mut z, mut vz, mut pos) = (0.0, 0.0, vec![]);
        for t in 0..200 {
            if t == 20 || (t > 20 && z <= 0.0) {
                vz = 290.0;
            }
            pos.push([t as f64 * 10.0, 0.0, z]);
            z = (z + vz / 100.0).max(0.0);
            vz -= 8.0;
        }
        let hops: Vec<usize> = from_arcs(&pos, 100.0).iter().enumerate().filter(|j| *j.1).map(|j| j.0).collect();
        // The jump from standing (21) has no fall before it; each landing's is the tick after it.
        let landings: Vec<usize> = (22..199).filter(|&t| pos[t][2] == 0.0).collect();
        assert_eq!(hops, landings.iter().map(|t| t + 1).collect::<Vec<_>>());
        assert!(hops.len() >= 2);
    }

    #[test]
    fn flags_with_the_jumps_they_missed() {
        let at = |ticks: &[usize]| (0..40).map(|t| ticks.contains(&t)).collect::<Vec<bool>>();
        // The flags: a jump from standing (2), a bhop shown late (14); the path: that bhop (10) and one the flags missed (30).
        let both = flags_and_arcs(&at(&[2, 14]), &at(&[10, 30]));
        assert_eq!(both, at(&[2, 10, 30]));
    }

    #[test]
    fn frames_shifted_onto_the_camera_ticks() {
        // The camera a tick ahead of the frames, 40 u behind the player (a chase camera).
        let path = |t: i64| [(t * t) as f64 * 0.3, (t % 7) as f64 * 2.0, 0.0];
        let pos: Vec<[f64; 3]> = (0..60).map(|t| path(t + 1)).map(|p| [p[0] - 40.0, p[1], p[2]]).collect();
        assert_eq!(best_shift(&pos, |i| Some(path(i))), 1);
        assert_eq!(best_shift(&pos, |i| (0..60).contains(&i).then(|| path(i + 1))), 0);
    }

    #[test]
    fn gain_is_the_speed_at_a_jump_against_the_jump_before() {
        let jumps = [false, true, false, false, true, false, true];
        let speed = [250.0, 260.0, 270.0, 280.0, 300.0, 310.0, 290.0];
        assert_eq!(gains(&jumps, &speed), [0.0, 0.0, 0.0, 0.0, 40.0, 40.0, -10.0]);
    }
}
