// A demo made into a replay: the jumps its path shows, written into the copy the game plays where its flags missed them, so the body jumps and steps on each.
//
// A demo's ground flag and jump button often miss a bhop's one tick on the
// ground (a replay bot's carry little of either: bhop_arcane's 4:13 run, 29
// of about 250 jumps). srl_replay plays the jump animation and a footstep
// only on the first tick off the ground with jump held (`srl_replay_body.sp`,
// `BuildSteps`), so the copy gets a ground tick before each jump the gain
// overlay finds from the path (`overlay::jumps`), and the jump button on it.

use crate::overlay::data::JUMP;
use crate::overlay::jumps::{converted, from_ground};
use crate::replay::file::REPLAY_MAGIC;
use crate::replay::write::{CONVERTED_TRACK, FL_ONGROUND, HEARD};

/// Bytes per frame: position x3, angles x2, buttons, flags, move type, mouse, keys.
const FRAME: usize = 40;
const BUTTONS: usize = 20;
const FLAGS: usize = 24;
const KEYS: usize = 36;

/// In a converted replay (format 12, track 255), marks the jumps its path
/// shows that its flags don't. Returns how many; 0 for any other replay.
pub fn mark(bytes: &mut [u8]) -> usize {
    let Some((at, count, rate)) = frames(bytes) else { return 0 };
    let word = |b: &[u8], i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    let float = |b: &[u8], i: usize| f32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as f64;
    let frame = |f: usize| at + f * FRAME;
    let flags: Vec<u32> = (0..count).map(|f| word(bytes, frame(f) + FLAGS)).collect();
    let buttons: Vec<u32> = (0..count).map(|f| word(bytes, frame(f) + BUTTONS)).collect();
    let pos: Vec<[f64; 3]> = (0..count).map(|f| [0, 4, 8].map(|k| float(bytes, frame(f) + k))).collect();
    let heard: Vec<bool> = (0..count).map(|f| word(bytes, frame(f) + KEYS) == HEARD).collect();
    let recorded = from_ground(&flags, &buttons);
    let jumps = converted(&pos, &flags, &buttons, &heard, rate);
    let near = |t: usize| (t.saturating_sub(6)..(t + 7).min(count)).any(|k| recorded[k]);
    let mut marked = 0;
    for t in (1..count).filter(|&t| jumps[t] && !near(t)) {
        let put = |b: &mut [u8], i: usize, v: u32| b[i..i + 4].copy_from_slice(&v.to_le_bytes());
        put(bytes, frame(t - 1) + FLAGS, flags[t - 1] | FL_ONGROUND);
        put(bytes, frame(t) + FLAGS, flags[t] & !FL_ONGROUND);
        put(bytes, frame(t) + BUTTONS, buttons[t] | JUMP);
        marked += 1;
    }
    marked
}

/// A converted replay's frames: where they start, how many, the tickrate.
fn frames(b: &[u8]) -> Option<(usize, usize, f64)> {
    let rest = b.strip_prefix(REPLAY_MAGIC)?;
    let name_end = REPLAY_MAGIC.len() + rest.iter().position(|&c| c == 0)?;
    // The map's zero, style, track; then pre, run, time, ?, post, rate, two zone offsets, written.
    if *b.get(name_end + 2)? != CONVERTED_TRACK {
        return None;
    }
    let o = name_end + 3;
    let word = |i: usize| b.get(i..i + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    let total = (word(o)? + word(o + 4)? + word(o + 16)?) as usize;
    let rate = f32::from_le_bytes(b.get(o + 20..o + 24)?.try_into().ok()?) as f64;
    let at = o + 36;
    let count = total.min(b.len().saturating_sub(at) / FRAME);
    Some((at, count, rate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replay::write::{replay_bytes, Header};

    /// Bhops along x at 100 tick: each a fall into one tick on the ground and
    /// a rise out of it. `ground`: whether the flags show that tick.
    fn bhops(ground: bool, converted: bool) -> Vec<u8> {
        let mut frames = vec![];
        let (gravity, rise, tick) = (800.0f32, 290.0f32, 0.01f32);
        for hop in 0..4 {
            for k in 0..74u32 {
                let t = k as f32 * tick;
                let z = rise * t - 0.5 * gravity * t * t;
                let on_ground = k == 0 && ground;
                let jump = if k == 1 && ground { JUMP } else { 0 };
                let x = (hop * 74 + k) as f32 * 3.0;
                let flags = if on_ground { FL_ONGROUND } else { 0 };
                frames.push([x.to_bits(), 0, z.max(0.0).to_bits(), 0, 0, jump, flags, 2, 0, 0]);
            }
        }
        let track = if converted { CONVERTED_TRACK } else { 0 };
        let run = frames.len() as u32;
        let h = Header {
            map: "bhop_test",
            style: 0,
            track,
            pre: 0,
            run,
            time: run as f32 / 100.0,
            account: 0,
            post: 0,
            tickrate: 100.0,
            zone_offsets: [0.0; 2],
            written: 0,
        };
        replay_bytes(&h, &frames)
    }

    #[test]
    fn missed_landings_get_a_ground_tick_and_the_jump() {
        let mut b = bhops(false, true);
        let marked = mark(&mut b);
        assert!(marked >= 2, "{marked}");
        // Now every marked jump is one the plugin's rule sees, and marking again adds none.
        assert_eq!(mark(&mut b), 0);
    }

    #[test]
    fn recorded_jumps_and_real_replays_stay() {
        let mut b = bhops(true, true);
        let before = b.clone();
        assert_eq!(mark(&mut b), 0);
        assert_eq!(b, before);
        let mut real = bhops(false, false);
        let before = real.clone();
        assert_eq!(mark(&mut real), 0);
        assert_eq!(real, before);
    }
}
