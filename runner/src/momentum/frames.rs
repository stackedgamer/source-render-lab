// Momentum replays (.mtv): each tick's player position, buttons and velocity, read from the packed frame stream.
//
// A frame that can't be read costs as few ticks as the next readable frame
// allows (docs/momentum-mtv.md).

use super::decode::frame;
use super::stream::{open, Stream};
use crate::demo::bits::Bits;
use std::collections::HashMap;

/// Each tick's player state, from tick 0.
#[derive(Debug, Clone, PartialEq)]
pub struct Ticks {
    pub pos: Vec<[f64; 3]>,
    /// Source's IN_* bits, as the overlays read them.
    pub buttons: Vec<u32>,
    /// The player's own horizontal velocity (what the game's speed stats
    /// measure): a push from the map moves the player without it.
    pub velocity: Vec<[f64; 2]>,
    /// The tick the run's timer starts: the file's start event (`run_start`), else the
    /// last time the timer starts running (it leaves the start zone).
    pub timer_start: Option<usize>,
    /// Ticks whose frames couldn't be read (the state before them is held),
    /// as [first, last] ranges.
    pub unread: Vec<[usize; 2]>,
}

const TIMER_RUNNING: u64 = 2;

impl Ticks {
    /// The stretches that couldn't be read, in seconds [from, to), touching ones joined.
    pub fn unread_seconds(&self, rate: f64) -> Vec<[f64; 2]> {
        let mut out: Vec<[usize; 2]> = vec![];
        for &[a, b] in &self.unread {
            match out.last_mut() {
                Some(last) if a <= last[1] + 1 => last[1] = last[1].max(b),
                _ => out.push([a, b]),
            }
        }
        out.iter().map(|[a, b]| [*a as f64 / rate, (*b + 1) as f64 / rate]).collect()
    }
}

/// A warning for a clip of seconds `from..to`: where in it the replay
/// couldn't be read, so the overlays hold their last values there.
pub fn unread_warning(unread: &[[f64; 2]], from: f64, to: f64) -> Option<String> {
    let inside: Vec<String> =
        unread.iter().filter(|[a, b]| *b > from && *a < to).map(|[a, b]| format!("{a:.2}-{b:.2} s")).collect();
    (!inside.is_empty()).then(|| {
        format!(
            "Parts of this replay couldn't be read ({}): speed, keys and timer hold their last values there",
            inside.join(", ")
        )
    })
}

/// Every tick's position and buttons. `ticks`: the header's count.
pub fn read(bytes: &[u8], ticks: u64) -> Result<Ticks, String> {
    read_stream(&open(bytes)?, ticks as usize)
}

/// A frame that can't be read is skipped: the reader looks for the next
/// frame it can, and holds the state for the ticks in between.
fn read_stream(s: &Stream, ticks: usize) -> Result<Ticks, String> {
    let mut b = Bits::new(&s.data);
    let mut entities = s.entities(&s.seeks[0])?;
    b.pos = s.seeks[0].frame * 8;
    let (mut xy, mut z, mut buttons, mut running) = (0u64, 0u64, 0u64, false);
    let mut velocity = [0u64; 2];
    let mut out = Ticks { pos: vec![], buttons: vec![], velocity: vec![], timer_start: None, unread: vec![] };
    let float = |v: u64| f32::from_bits(v as u32) as f64;
    let mut tick = 0;
    while tick < ticks {
        let at = b.pos / 8;
        let read = if s.seeks.iter().any(|p| p.frame_tick == tick && p.frame != at) {
            Err(format!("tick {tick}'s frame isn't where the seek points say"))
        } else {
            frame(s, &mut b, &mut entities)
        };
        let f = match read {
            Ok(f) => f,
            Err(e) => {
                let (from, base) = resync(s, at, tick, ticks, &entities).ok_or(format!("tick {tick}'s frame: {e}"))?;
                for _ in tick..from.tick {
                    out.pos.push([float(xy), float(xy >> 32), float(z)]);
                    out.buttons.push(buttons as u32);
                    out.velocity.push(velocity.map(float));
                }
                out.unread.push([tick, from.tick - 1]);
                entities = base;
                b.pos = from.byte * 8;
                tick = from.tick;
                continue;
            }
        };
        xy = f.origin_xy.unwrap_or(xy);
        z = f.origin_z.unwrap_or(z);
        buttons = f.buttons.unwrap_or(buttons);
        for (v, new) in velocity.iter_mut().zip(f.velocity) {
            *v = new.unwrap_or(*v);
        }
        if let Some(state) = f.timer_state {
            let now = state == TIMER_RUNNING;
            if now && !running {
                out.timer_start = Some(tick);
            }
            running = now;
        }
        out.pos.push([float(xy), float(xy >> 32), float(z)]);
        out.buttons.push(buttons as u32);
        out.velocity.push(velocity.map(float));
        tick += 1;
    }
    out.timer_start = run_start(&s.data, ticks).or(out.timer_start);
    Ok(out)
}

/// The run's start from its events at the front of the stream: u16 n, u32 tickrate, a byte, then the
/// start tick. The timer's state alone misleads on staged maps, where it can stop and run again
/// mid-run (surf_bikini_bottom: stopped 68 ticks at 7164 of a run from 159).
fn run_start(data: &[u8], ticks: usize) -> Option<usize> {
    let n = u16::from_le_bytes(data.get(0..2)?.try_into().ok()?);
    let start = u32::from_le_bytes(data.get(7..11)?.try_into().ok()?) as usize;
    (n > 0 && start < ticks).then_some(start)
}

/// Where a tick's frame starts.
struct Start {
    byte: usize,
    tick: usize,
}

/// After `tick`'s frame (at byte `at`) fails: the frame the reader goes on
/// from, and the entities to go on with. A frame start is an offset whose
/// frames chain, every one read in full, exactly onto the next seek point's
/// frame (or the end of the stream), which also says its tick. Offsets inside
/// the failed frame can chain too, a nonsense frame landing on a real one
/// further on, so the start chosen is the one that loses the fewest ticks
/// (the first such): the next tick's frame when it reads, at worst the seek
/// point's own. The entities: those known so far, updated by the next seek
/// point's keyframe (the failed frame may have created some).
fn resync(
    s: &Stream,
    at: usize,
    tick: usize,
    ticks: usize,
    known: &HashMap<u64, u64>,
) -> Option<(Start, HashMap<u64, u64>)> {
    let mut base = known.clone();
    let target = match s.seeks.iter().find(|p| p.frame_tick > tick && p.frame_tick < ticks) {
        Some(p) => {
            base.extend(s.entities(p).ok()?);
            Start { byte: p.frame, tick: p.frame_tick }
        }
        None => Start { byte: s.data.len(), tick: ticks },
    };
    let mut best: Option<Start> = None;
    for byte in at + 1..=target.byte {
        let mut b = Bits::new(&s.data);
        b.pos = byte * 8;
        let mut entities = base.clone();
        // Frames from `byte` to the target, at most one per tick after the failed one.
        let mut frames = 0;
        let mut chained = true;
        while chained && b.pos / 8 < target.byte && frames < target.tick - tick - 1 {
            chained = frame(s, &mut b, &mut entities).is_ok();
            frames += 1;
        }
        let from = target.tick - frames;
        if chained && b.pos / 8 == target.byte && best.as_ref().is_none_or(|s| from < s.tick) {
            best = Some(Start { byte, tick: from });
            if from == tick + 1 {
                break;
            }
        }
    }
    best.map(|start| (start, base))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(name: &str) -> Option<Vec<u8>> {
        std::fs::read(format!("{}/../data/momentum/{name}", env!("CARGO_MANIFEST_DIR"))).ok()
    }

    /// The bhop_space world record (data/momentum/, local only).
    #[test]
    fn the_bhop_space_record() {
        let Some(bytes) = local("bhop_space-littlewhite.mtv") else { return };
        let t = read(&bytes, 4729).unwrap();
        assert_eq!(t.pos.len(), 4729);
        assert_eq!(t.unread, Vec::<[usize; 2]>::new());
        assert_eq!(t.timer_start, Some(155));
        // The stats' max horizontal speed, 1274.9 u/s, from position steps
        // (not the teleports into the start zone).
        let steps = t.pos.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]) * 100.0);
        let top = steps.filter(|v| *v < 6000.0).fold(0.0, f64::max);
        assert!((top - 1274.9).abs() < 1.0, "{top}");
        // Strafes: 51 left and 50 right presses (the stats: 100 strafes).
        let presses = |bit: u32| t.buttons.windows(2).filter(|w| w[1] & bit != 0 && w[0] & bit == 0).count();
        assert_eq!((presses(1 << 9), presses(1 << 10)), (51, 50));
    }

    /// Every replay in data/momentum/ (local only): every tick read, the
    /// timer starting on the header's start event, speeds within reason.
    #[test]
    fn every_local_replay() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../data/momentum");
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "mtv") {
                continue;
            }
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let bytes = std::fs::read(&path).unwrap();
            let h = crate::momentum::file::parse(&bytes).unwrap();
            let t = read(&bytes, h.ticks).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(t.pos.len() as u64, h.ticks, "{name}");
            // The run's events: u16 n, u32 tickrate, a byte, then the start tick.
            let d = open(&bytes).unwrap().data;
            let start = u32::from_le_bytes(d[7..11].try_into().unwrap()) as usize;
            assert_eq!(t.timer_start, Some(start), "{name}");
            assert_eq!(t.unread, Vec::<[usize; 2]>::new(), "{name}");
            // The run (start to finish) takes the header's time to within a tick (its
            // interval exactly: 66.67 tick maps round to 67).
            let interval = f32::from_le_bytes(bytes[0x7b..0x7f].try_into().unwrap()) as f64;
            let run = (h.ticks as usize - 1 - start) as f64 * interval;
            assert!((run - h.run_time).abs() < interval, "{name}: {run} vs {}", h.run_time);
            // Top horizontal speed in the run against the stats the game stored
            // with it: to 0.1 u/s (the stats' rounding).
            let top = t.velocity[start..].iter().map(|v| v[0].hypot(v[1])).fold(0.0, f64::max);
            let stats = top_speed_in_stats(&bytes);
            assert!((top - stats).abs() < 0.1, "{name}: top {top} vs stats {stats}");
        }
    }

    /// Where each tick's frame starts.
    fn frame_starts(s: &Stream, ticks: usize) -> Vec<usize> {
        let mut b = Bits::new(&s.data);
        b.pos = s.seeks[0].frame * 8;
        let mut entities = s.entities(&s.seeks[0]).unwrap();
        (0..ticks)
            .map(|_| {
                let at = b.pos / 8;
                frame(s, &mut b, &mut entities).unwrap();
                at
            })
            .collect()
    }

    /// Each tick's position and buttons with tick `t`'s values left out
    /// (what a reader that skips exactly that frame gives).
    fn without_tick(s: &Stream, ticks: usize, t: usize) -> (Vec<[f64; 3]>, Vec<u32>) {
        let mut b = Bits::new(&s.data);
        b.pos = s.seeks[0].frame * 8;
        let mut entities = s.entities(&s.seeks[0]).unwrap();
        let (mut xy, mut z, mut buttons) = (0u64, 0u64, 0u64);
        let (mut pos, mut held) = (vec![], vec![]);
        for i in 0..ticks {
            let f = frame(s, &mut b, &mut entities).unwrap();
            if i != t {
                xy = f.origin_xy.unwrap_or(xy);
                z = f.origin_z.unwrap_or(z);
                buttons = f.buttons.unwrap_or(buttons);
            }
            let float = |v: u64| f32::from_bits(v as u32) as f64;
            pos.push([float(xy), float(xy >> 32), float(z)]);
            held.push(buttons as u32);
        }
        (pos, held)
    }

    /// A frame that can't be read costs only its own tick: the reader finds
    /// the next frame and goes on from there. Spoilt frames across the
    /// bhop_space record, a run firing rockets and one laying stickybombs
    /// (projectiles come and go).
    #[test]
    fn a_spoilt_frame_costs_its_tick() {
        for name in ["bhop_space-littlewhite.mtv", "df_kool_airflow-Bella.mtv", "sj_sacrifice-Soup-tt.mtv"] {
            let Some(bytes) = local(name) else { return };
            let ticks = crate::momentum::file::parse(&bytes).unwrap().ticks as usize;
            let starts = frame_starts(&open(&bytes).unwrap(), ticks);
            for t in (1..ticks).step_by(ticks / 30) {
                let mut s = open(&bytes).unwrap();
                // Entities created, then a count far too large.
                s.data[starts[t]] = 0xff;
                s.data[starts[t] + 1] = 0xff;
                let r = read_stream(&s, ticks).unwrap();
                assert_eq!(r.unread, vec![[t, t]], "{name}");
                // The rest as if exactly that frame were skipped. Rarely (2 of
                // 676 tried) the spoilt frame's last bytes read as a frame
                // landing on the one after next, standing in for tick t + 1.
                let (pos, buttons) = without_tick(&open(&bytes).unwrap(), ticks, t);
                let wrong: Vec<_> = (0..ticks).filter(|&i| r.pos[i] != pos[i] || r.buttons[i] != buttons[i]).collect();
                assert!(wrong.is_empty() || wrong == [t + 1], "{name}: tick {t} spoilt, {wrong:?} differ");
            }
        }
    }

    #[test]
    fn the_warning_names_what_the_clip_holds() {
        let t = Ticks {
            pos: vec![],
            buttons: vec![],
            velocity: vec![],
            timer_start: None,
            unread: vec![[100, 149], [150, 199], [1752, 1932]],
        };
        let unread = t.unread_seconds(100.0);
        assert_eq!(unread, vec![[1.0, 2.0], [17.52, 19.33]]);
        let w = unread_warning(&unread, 0.0, 10.0).unwrap();
        assert!(w.contains("1.00-2.00 s") && !w.contains("17.52"), "{w}");
        assert!(unread_warning(&unread, 2.0, 17.5).is_none());
        assert!(unread_warning(&unread, 18.0, 30.0).unwrap().contains("17.52-19.33 s"));
    }

    /// The largest "maxHorizontalSpeed" in the stats JSON before the packed frames.
    fn top_speed_in_stats(bytes: &[u8]) -> f64 {
        // The stats end where the packed stream starts: LZMA's or Zstandard's magic.
        let end = bytes.windows(5).position(|w| w == b"\0LZMA" || w == b"\0\x28\xb5\x2f\xfd").unwrap();
        let text = String::from_utf8_lossy(&bytes[..end]);
        text.split("\"maxHorizontalSpeed\":")
            .skip(1)
            .filter_map(|s| s.split([',', '}']).next()?.trim().parse().ok())
            .fold(0.0, f64::max)
    }
}
