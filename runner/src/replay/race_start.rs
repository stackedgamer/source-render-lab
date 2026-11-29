// Where a run's timer started, found from its path: leaving a start zone (as shavit's timer starts), or passing a start line.

use serde_json::Value;

/// What a race lines runs made from a demo up on, besides a shavit run's own timer (`race_start`).
#[derive(Clone, Debug, PartialEq, Default)]
pub enum RaceStart {
    /// By place against a shavit run in the race (or their first frames without one).
    #[default]
    Auto,
    /// The map's start zone, two opposite corners (shavit's `point_a`, `point_b`).
    Zone([f64; 3], [f64; 3]),
    /// A line through `at`, crossed heading `yaw` (degrees, the game's: 0 along +x, 90 along +y).
    Line { at: [f64; 3], yaw: f64 },
}

/// shavit's start zone is a trigger the player's box touches: the box reaches 16 units out from its
/// origin either side and 72 up. A replay's timer start is `ZONE_LAG` ticks before its recorded box
/// is out (the recorded positions trail the timer; measured 2.2-2.6 over six SourceJump runs
/// recorded under these zones, `zone_exit_matches_shavit` in race.rs).
const HULL_HALF: f64 = 16.0;
const HULL_HEIGHT: f64 = 72.0;
const ZONE_LAG: f64 = 2.3;

impl RaceStart {
    /// `{"zone": [[x, y, z], [x, y, z]]}`, `{"line": {"at": [x, y, z], "yaw": degrees}}`, or null.
    pub fn from_json(v: &Value) -> Result<RaceStart, String> {
        const SHAPE: &str = "\"race_start\" is {\"zone\": [[x, y, z], [x, y, z]]} or {\"line\": {\"at\": [x, y, z], \"yaw\": degrees}} (or null)";
        let point = |v: Option<&Value>| -> Option<[f64; 3]> {
            let a = v?.as_array().filter(|a| a.len() == 3)?;
            let p = [a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?];
            p.iter().all(|x| x.abs() < 1e6).then_some(p)
        };
        if v.is_null() {
            return Ok(RaceStart::Auto);
        }
        let o = v.as_object().filter(|o| o.len() == 1).ok_or(SHAPE)?;
        if let Some(z) = o.get("zone") {
            let a = z.as_array().filter(|a| a.len() == 2).ok_or(SHAPE)?;
            let (p, q) = (point(a.first()).ok_or(SHAPE)?, point(a.get(1)).ok_or(SHAPE)?);
            if (0..3).any(|i| (p[i] - q[i]).abs() < 1.0) {
                return Err("\"race_start\": the zone is flat (its corners share a side)".into());
            }
            return Ok(RaceStart::Zone(p, q));
        }
        let l = o.get("line").and_then(Value::as_object).ok_or(SHAPE)?;
        let at = point(l.get("at")).ok_or(SHAPE)?;
        let yaw = l.get("yaw").and_then(Value::as_f64).filter(|y| y.is_finite()).ok_or(SHAPE)?;
        Ok(RaceStart::Line { at, yaw })
    }

    pub fn to_json(&self) -> Value {
        match self {
            RaceStart::Auto => Value::Null,
            RaceStart::Zone(a, b) => serde_json::json!({ "zone": [a, b] }),
            RaceStart::Line { at, yaw } => serde_json::json!({ "line": { "at": at, "yaw": yaw } }),
        }
    }
}

/// Whether the player's box at origin `p` touches the zone.
fn in_zone(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> bool {
    let lo = |i: usize| a[i].min(b[i]);
    let hi = |i: usize| a[i].max(b[i]);
    let flat = |i: usize| p[i] + HULL_HALF > lo(i) && p[i] - HULL_HALF < hi(i);
    flat(0) && flat(1) && p[2] + HULL_HEIGHT > lo(2) && p[2] < hi(2)
}

/// The tick (with its fraction) shavit's timer would have started on as a run leaves the start zone
/// for its run (`ZONE_LAG` before its box is out): of every time it walks out,
/// the one it stays out longest after (a restart, or a demo of a looping replay bot, goes back in
/// soon; the run itself stays out to its end). None: never in it, or never out of it.
pub fn zone_exit(pos: &[[f64; 3]], a: [f64; 3], b: [f64; 3]) -> Option<f64> {
    let inside: Vec<bool> = pos.iter().map(|p| in_zone(*p, a, b)).collect();
    let mut best: Option<(f64, usize)> = None;
    let mut i = 0;
    while i + 1 < pos.len() {
        if inside[i] && !inside[i + 1] {
            let back = (i + 1..pos.len()).find(|&j| inside[j]).unwrap_or(pos.len());
            let out_for = back - (i + 1);
            if best.is_none_or(|(_, o)| out_for > o) {
                // Where between the two ticks the box leaves the zone.
                let (mut lo, mut hi) = (0.0, 1.0);
                for _ in 0..30 {
                    let m = (lo + hi) / 2.0;
                    if in_zone(lerp(pos[i], pos[i + 1], m), a, b) {
                        lo = m;
                    } else {
                        hi = m;
                    }
                }
                best = Some((i as f64 + hi, out_for));
            }
            i = back;
        } else {
            i += 1;
        }
    }
    best.map(|(t, _)| (t - ZONE_LAG).max(0.0))
}

fn lerp(a: [f64; 3], b: [f64; 3], f: f64) -> [f64; 3] {
    [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f]
}

/// The position at tick `t` (with its fraction), held at the ends.
pub fn pose_at(pos: &[[f64; 3]], t: f64) -> [f64; 3] {
    let last = pos.len() - 1;
    let t = t.clamp(0.0, last as f64);
    let i = (t.floor() as usize).min(last.saturating_sub(1));
    lerp(pos[i], pos[(i + 1).min(last)], t - i as f64)
}

/// The way a run moves at tick t, flat (a unit vector), and its flat speed
/// in units per tick, over the ticks around it.
pub fn heading(pos: &[[f64; 3]], t: f64) -> Option<([f64; 2], f64)> {
    for span in [5.0, 15.0, 50.0] {
        let (a, b) = (pose_at(pos, t - span), pose_at(pos, t + span));
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt();
        if len > 1.0 {
            return Some(([dx / len, dy / len], len / (2.0 * span)));
        }
    }
    None
}

/// A heading in the game's degrees as a flat unit vector, and back.
pub fn yaw_dir(yaw: f64) -> [f64; 2] {
    let r = yaw.to_radians();
    [r.cos(), r.sin()]
}

pub fn dir_yaw(d: [f64; 2]) -> f64 {
    d[1].atan2(d[0]).to_degrees()
}

/// Where a run passes the line through `at` across `dir`, moving that way
/// (within 60°): the tick (with its fraction) of the pass nearest to `at`,
/// and how far from it the run goes by (sideways and in height). Passes as
/// near as that within `REPEAT` units count as the same: the first wins (a
/// demo of a server's looping replay bot passes the start once a loop).
pub fn pass_by(pos: &[[f64; 3]], at: [f64; 3], dir: [f64; 2]) -> Option<(f64, f64)> {
    const REPEAT: f64 = 16.0;
    let along = |p: [f64; 3]| (p[0] - at[0]) * dir[0] + (p[1] - at[1]) * dir[1];
    let mut passes: Vec<(f64, f64)> = Vec::new();
    for (i, w) in pos.windows(2).enumerate() {
        let (a, b) = (along(w[0]), along(w[1]));
        let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
        let len = (dx * dx + dy * dy).sqrt();
        if !(a <= 0.0 && b > 0.0) || len < 1e-6 || (dx * dir[0] + dy * dir[1]) / len < 0.5 {
            continue;
        }
        let f = -a / (b - a);
        let q = pose_at(pos, i as f64 + f);
        let d = ((q[0] - at[0]).powi(2) + (q[1] - at[1]).powi(2) + (q[2] - at[2]).powi(2)).sqrt();
        passes.push((i as f64 + f, d));
    }
    let nearest = passes.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    passes.into_iter().find(|p| p.1 <= nearest + REPEAT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_is_found_where_the_run_crosses_the_line() {
        // Along x at 10 units a tick, 3 units to the side of the point.
        let pos: Vec<[f64; 3]> = (0..20).map(|i| [i as f64 * 10.0, 3.0, 0.0]).collect();
        let (tick, off) = pass_by(&pos, [55.0, 0.0, 0.0], [1.0, 0.0]).unwrap();
        assert!((tick - 5.5).abs() < 1e-9, "{tick}");
        assert!((off - 3.0).abs() < 1e-9);
        // Going the other way past it doesn't count.
        assert!(pass_by(&pos, [55.0, 0.0, 0.0], [-1.0, 0.0]).is_none());
    }

    #[test]
    fn the_nearest_of_several_passes() {
        // Out along x, back, then out again 40 units to the side.
        let mut pos: Vec<[f64; 3]> = (0..10).map(|i| [i as f64 * 10.0, 40.0, 0.0]).collect();
        pos.extend((0..10).rev().map(|i| [i as f64 * 10.0, 20.0, 0.0]));
        pos.extend((0..10).map(|i| [i as f64 * 10.0, 1.0, 0.0]));
        let (tick, off) = pass_by(&pos, [45.0, 0.0, 0.0], [1.0, 0.0]).unwrap();
        assert!((tick - 24.5).abs() < 1e-9, "{tick}");
        assert!((off - 1.0).abs() < 1e-9);
    }

    #[test]
    fn of_passes_as_near_the_first() {
        // The same lap twice (a looping replay bot): the first lap's pass.
        let lap: Vec<[f64; 3]> = (0..10).map(|i| [i as f64 * 10.0, 2.0, 0.0]).collect();
        let pos: Vec<[f64; 3]> = lap.iter().chain(&lap).copied().collect();
        let (tick, _) = pass_by(&pos, [45.0, 0.0, 0.0], [1.0, 0.0]).unwrap();
        assert!((tick - 4.5).abs() < 1e-9, "{tick}");
    }

    #[test]
    fn leaving_the_zone_for_the_run() {
        // A zone from x 0 to 100; the box leaves it once the origin is past 116.
        let (a, b) = ([0.0, -50.0, 0.0], [100.0, 50.0, 100.0]);
        let walk = |from: f64, to: f64, step: f64| -> Vec<[f64; 3]> {
            let n = ((to - from) / step).abs().round() as usize;
            (0..=n).map(|i| [from + (to - from) * i as f64 / n as f64, 0.0, 10.0]).collect()
        };
        // Out a little and back (a restart), then out for good.
        let mut pos = walk(50.0, 130.0, 10.0);
        pos.extend(walk(130.0, 50.0, 10.0));
        let restart = pos.len();
        pos.extend(walk(50.0, 400.0, 10.0));
        let t = zone_exit(&pos, a, b).unwrap();
        assert!(t > restart as f64, "{t}");
        assert!((pose_at(&pos, t + ZONE_LAG)[0] - 116.0).abs() < 1e-6, "{:?}", pose_at(&pos, t + ZONE_LAG));
        // Never in it: nothing.
        assert!(zone_exit(&walk(300.0, 400.0, 10.0), a, b).is_none());
        // Standing on top of it (100 up) isn't in it.
        let over: Vec<[f64; 3]> = walk(50.0, 300.0, 10.0).into_iter().map(|p| [p[0], p[1], 100.0]).collect();
        assert!(zone_exit(&over, a, b).is_none());
    }

    #[test]
    fn race_start_in_job_files() {
        let z = serde_json::json!({"zone": [[0, 0, 0], [10, 20, 30]]});
        assert_eq!(RaceStart::from_json(&z).unwrap(), RaceStart::Zone([0.0; 3], [10.0, 20.0, 30.0]));
        let l = serde_json::json!({"line": {"at": [1, 2, 3], "yaw": 90}});
        let line = RaceStart::from_json(&l).unwrap();
        assert_eq!(RaceStart::from_json(&line.to_json()).unwrap(), line);
        assert_eq!(RaceStart::from_json(&Value::Null).unwrap(), RaceStart::Auto);
        for bad in [
            serde_json::json!({"zone": [[0, 0, 0], [10, 20, 0]]}),
            serde_json::json!({"zone": [[0, 0, 0]]}),
            serde_json::json!({"line": {"at": [1, 2], "yaw": 0}}),
            serde_json::json!({"box": 1}),
        ] {
            assert!(RaceStart::from_json(&bad).is_err(), "{bad}");
        }
        let d = yaw_dir(90.0);
        assert!(d[0].abs() < 1e-12 && (d[1] - 1.0).abs() < 1e-12);
        assert!((dir_yaw([0.0, -1.0]) + 90.0).abs() < 1e-9);
    }
}
