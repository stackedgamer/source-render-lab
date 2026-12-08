// KSF's surf replays (.rec, CS:S), read as their ReplayViewer (crashfort/ReplayViewer, src/rv_load.inc) reads them; they name neither map nor tickrate, which is measured.

use crate::replay::formats::{Cells, Format, Old};
use crate::replay::upgrade::RATES;

const HEADER: usize = 16;
/// An event: frame, type, stage, then two 256-byte names (for map triggers; not needed here).
const EVENT: usize = 12 + 256 + 256;
/// Event types: the timer stops (in a start zone or at the end) or starts (leaving one).
const STOP: i32 = 2;
const START: i32 = 3;
/// How near the measured rate has to be to a server's to be it: the two runs here measured
/// 0.004% off, and the nearest other rate is 4% away.
const NEAR: f64 = 0.001;
/// Ticks moving fast enough to measure (u/s), and how many are needed.
const MEASURED_SPEED: f64 = 300.0;
const FEWEST_MEASURED: usize = 20;

/// A frame's length in each format the file starts with: 2 (ReplayViewer's RV_MAGIC) holds
/// buttons, position x3, angles x3, velocity x3; 3 (2026) the same and 32 bytes more.
fn frame_len(format: i32) -> Option<usize> {
    match format {
        2 => Some(40),
        3 => Some(72),
        _ => None,
    }
}

/// A KSF replay, if `b` is one (its number alone proves little, so the
/// length has to be exactly what its counts make); an error if it is one
/// whose tickrate can't be told.
pub fn parse(b: &[u8]) -> Option<Result<Old, String>> {
    let int = |i: usize| b.get(i..i + 4).map(|w| i32::from_le_bytes(w.try_into().unwrap()));
    let (format, team, frames, events) = (int(0)?, int(4)?, int(8)?, int(12)?);
    let (n, e, frame) = (usize::try_from(frames).ok()?, usize::try_from(events).ok()?, frame_len(format)?);
    // Format 3 puts a block of the player's own settings (mouse and the like) before the
    // events: two counts, then the second's 4-byte slots.
    let settings = match format {
        3 => 8usize.checked_add(usize::try_from(int(HEADER + 4)?).ok()?.checked_mul(4)?)?,
        _ => 0,
    };
    let first_event = HEADER + settings;
    let at = first_event.checked_add(e.checked_mul(EVENT)?)?;
    if !(0..=3).contains(&team) || at.checked_add(n.checked_mul(frame)?)? != b.len() {
        return None;
    }
    let events: Vec<(usize, i32)> = (0..e)
        .map(|k| first_event + k * EVENT)
        .filter_map(|o| Some((usize::try_from(int(o)?).ok()?, int(o + 4)?)))
        .collect();
    let words: Vec<[u32; 10]> = b[at..]
        .chunks_exact(frame)
        .map(|f| std::array::from_fn(|k| u32::from_le_bytes(f[k * 4..k * 4 + 4].try_into().unwrap())))
        .collect();
    let rate = match tickrate(&words) {
        Ok(r) => r,
        Err(e) => return Some(Err(e)),
    };
    // Format 12's order: position, pitch, yaw, buttons; the rest worked out later.
    let frames: Vec<Cells> = words.iter().map(|w| [w[1], w[2], w[3], w[4], w[5], w[0], 0, 0, 0, 0]).collect();
    // ReplayViewer's run: from the first start to the last stop.
    let start = events.iter().find(|ev| ev.1 == START).map_or(0, |ev| ev.0).min(n);
    let stop = events.iter().rev().find(|ev| ev.1 == STOP && ev.0 > start).map_or(n, |ev| ev.0).min(n);
    let mut old = Old::new(Format::Ksf, frames);
    (old.pre, old.run, old.post) = (start as u32, (stop - start) as u32, (n - stop) as u32);
    (old.tickrate, old.tickrate_from) = (Some(rate), Some("from its speeds"));
    Some(Ok(old))
}

/// The server's tickrate: each tick's distance to the next over its recorded
/// speed is the tick's length, whatever the gravity (the median over ticks
/// moving fast; teleports are far off it). Only a server rate counts: a wrong
/// rate would play the run too fast or too slow.
fn tickrate(words: &[[u32; 10]]) -> Result<f32, String> {
    let f = |w: u32| f32::from_bits(w) as f64;
    let mut lengths: Vec<f64> = words
        .windows(2)
        .filter_map(|p| {
            let speed = f(p[0][7]).hypot(f(p[0][8]));
            let moved = (f(p[1][1]) - f(p[0][1])).hypot(f(p[1][2]) - f(p[0][2]));
            (speed > MEASURED_SPEED && moved.is_finite()).then(|| moved / speed)
        })
        .collect();
    if lengths.len() < FEWEST_MEASURED {
        return Err("a KSF replay that moves too little to tell its tickrate".into());
    }
    lengths.sort_by(f64::total_cmp);
    let measured = 1.0 / lengths[lengths.len() / 2];
    RATES
        .into_iter()
        .find(|&r| (measured / r as f64 - 1.0).abs() < NEAR)
        .ok_or(format!("a KSF replay whose tickrate measures {measured:.2}, no server's: left alone rather than played at a wrong speed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(events: &[(i32, i32)], frames: usize) -> Vec<u8> {
        file_in(2, events, frames, 66.666_67)
    }

    /// Frames moving 1000 u/s along x at `rate`.
    fn file_in(format: i32, events: &[(i32, i32)], frames: usize, rate: f32) -> Vec<u8> {
        let mut b = Vec::new();
        for w in [format, 2, frames as i32, events.len() as i32] {
            b.extend_from_slice(&w.to_le_bytes());
        }
        if format == 3 {
            for w in [18i32, 40] {
                b.extend_from_slice(&w.to_le_bytes());
            }
            b.extend([0; 160]);
        }
        for &(frame, kind) in events {
            for w in [frame, kind, 1] {
                b.extend_from_slice(&w.to_le_bytes());
            }
            b.extend(b"nokey".iter().chain(&[0; 251]).chain(b"player").chain(&[0; 250]));
        }
        for k in 0..frames {
            b.extend_from_slice(&640u32.to_le_bytes());
            for c in [k as f32 * 1000.0 / rate, 1.0, 2.0, 3.0, 4.0, 5.0, 1000.0, 0.0, 0.0] {
                b.extend_from_slice(&c.to_le_bytes());
            }
            if format == 3 {
                b.extend([7; 32]);
            }
        }
        b
    }

    #[test]
    fn reads_the_run_between_the_first_start_and_the_last_stop() {
        let b = file(&[(0, STOP), (5, START), (20, STOP), (22, START), (40, STOP)], 50);
        let old = parse(&b).unwrap().unwrap();
        assert_eq!((old.format, old.map, old.tickrate), (Format::Ksf, None, Some(66.666_67)));
        assert_eq!((old.pre, old.run, old.post), (5, 35, 10));
        // Position, pitch, yaw, buttons; roll and velocity left out.
        let f = old.frames[3];
        assert!((f32::from_bits(f[0]) - 45.0).abs() < 0.01);
        assert_eq!([1, 2, 3, 4].map(|k| f32::from_bits(f[k])), [1.0, 2.0, 3.0, 4.0]);
        assert_eq!((f[5], f[6]), (640, 0));
    }

    #[test]
    fn format_3_skips_its_settings_and_the_longer_frames_tail() {
        let old = parse(&file_in(3, &[(4, START), (30, STOP)], 40, 100.0)).unwrap().unwrap();
        assert_eq!((old.pre, old.run, old.post, old.tickrate), (4, 26, 10, Some(100.0)));
        assert_eq!(f32::from_bits(old.frames[39][0]), 390.0);
        assert_eq!(old.frames[39][5], 640);
    }

    #[test]
    fn the_whole_file_is_the_run_without_events() {
        let old = parse(&file(&[], 30)).unwrap().unwrap();
        assert_eq!((old.pre, old.run, old.post), (0, 30, 0));
    }

    #[test]
    fn a_rate_no_server_runs_is_refused() {
        let e = parse(&file_in(2, &[], 30, 70.0)).unwrap().unwrap_err();
        assert!(e.contains("70.00"), "{e}");
        let e = parse(&file_in(2, &[], 10, 66.666_67)).unwrap().unwrap_err();
        assert!(e.contains("too little"), "{e}");
    }

    #[test]
    fn a_length_that_doesnt_add_up_is_not_one() {
        let mut b = file(&[(5, START)], 30);
        b.push(0);
        assert!(parse(&b).is_none());
        let mut b = file(&[], 30);
        b[0] = 3;
        assert!(parse(&b).is_none());
        b[0] = 4;
        assert!(parse(&b).is_none());
        assert!(parse(b"12:{SHAVITREPLAYFORMAT}{FINAL}\n").is_none());
    }
}
