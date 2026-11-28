// A race: several replays of one map in one game, lined up where each run's timer started, and how the others (the ghosts) look.

use crate::error::{Kind, RenderError, Result};
use crate::overlay::data::Track;
use crate::replay::file::{read_replay, ReplayHeader};
use crate::replay::render::ReplayPlan;
use std::path::{Path, PathBuf};

/// Up to this many replays play together (the plugin's MAX_RUNNERS).
pub const MAX_RUNNERS: usize = 8;

/// How see-through the others are drawn (255 solid).
pub const GHOST_ALPHA: u8 = 100;

/// The others' colours, in order. The game multiplies the model's texture by
/// them, so on CS:S's tan player models warm colours read best and blue worst:
/// blue comes last.
pub const GHOST_COLOURS: [[u8; 3]; MAX_RUNNERS - 1] = [
    [255, 70, 70],  // red
    [80, 230, 100], // green
    [220, 90, 255], // violet
    [255, 210, 50], // yellow
    [60, 230, 230], // cyan
    [255, 140, 40], // orange
    [70, 150, 255], // blue
];

/// A runner as the job file names it (`replays`: a path, or an object).
#[derive(Clone, Debug, PartialEq)]
pub struct Runner {
    pub file: PathBuf,
    /// Later (positive) or sooner than the automatic line-up, in ms.
    pub offset_ms: f64,
    pub colour: Option<[u8; 3]>,
    pub alpha: Option<u8>,
}

/// A colour as `"#rrggbb"`.
pub fn parse_colour(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii())?;
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

impl Runner {
    pub fn new(file: PathBuf) -> Runner {
        Runner { file, offset_ms: 0.0, colour: None, alpha: None }
    }
}

/// A runner lined up for the plugin.
#[derive(Clone, Debug)]
pub struct Lined {
    pub file: PathBuf,
    pub tickrate: f32,
    /// The recorded tick (with its fraction) this runner is on when the race
    /// starts, the offset taken in: the followed one's is its own clock.
    pub start: f64,
    /// `start` before the offset: the automatic line-up.
    pub auto: f64,
    /// The recorded ticks its timer started (a run made from a demo: where it
    /// passes the start) and stopped (its last run frame).
    pub timer: f64,
    pub finish: f64,
    pub colour: [u8; 3],
    pub alpha: u8,
    /// Made from a demo: its timer is where it was lined up by place.
    pub converted: bool,
}

impl Lined {
    /// Its line-up tick with this offset (ms; positive: later).
    pub fn offset_by(&self, ms: f64) -> f64 {
        self.auto - ms / 1000.0 * self.tickrate as f64
    }
}

/// Where runner `k`'s recorded `tick` falls on the followed runner's (`race[0]`)
/// own clock, in its seconds: the followed replay's time at that moment.
pub fn on_followed(race: &[Lined], k: usize, tick: f64) -> f64 {
    let (f, r) = (&race[0], &race[k]);
    f.start / f.tickrate as f64 + (tick - r.start) / r.tickrate as f64
}

/// Each runner's ticks (one replay: its own), and the tick each is on when the clip starts.
pub(crate) fn tracks(plan: &ReplayPlan) -> std::result::Result<Vec<(Track, f64)>, String> {
    let read = |p: &Path, clip: f64| -> std::result::Result<(Track, f64), String> {
        let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        Ok((Track::from_replay(&bytes, clip.floor() as i64)?, clip))
    };
    let start = plan.start_frame as f64;
    if plan.race.is_empty() {
        return Ok(vec![read(&plan.input, start)?]);
    }
    let f = &plan.race[0];
    plan.race
        .iter()
        .enumerate()
        .map(|(k, r)| {
            let clip = if k == 0 { start } else { r.start + (start - f.start) * r.tickrate as f64 / f.tickrate as f64 };
            read(if k == 0 { &plan.input } else { &r.file }, clip)
        })
        .collect()
}

/// A replay's positions, one per recorded tick.
fn positions(path: &Path) -> Result<Vec<[f64; 3]>> {
    let b = std::fs::read(path).map_err(|e| RenderError::io(Kind::MissingInput, &path.display().to_string(), e))?;
    let track = crate::overlay::data::Track::from_replay(&b, 0).map_err(|e| RenderError::new(Kind::NotAReplay, e))?;
    Ok(track.pos.unwrap_or_default())
}

fn pose_at(pos: &[[f64; 3]], t: f64) -> [f64; 3] {
    let last = pos.len() - 1;
    let t = t.clamp(0.0, last as f64);
    let i = (t.floor() as usize).min(last.saturating_sub(1));
    let f = t - i as f64;
    let (a, b) = (pos[i], pos[(i + 1).min(last)]);
    [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f]
}

/// The way a run moves at tick t, flat (a unit vector), and its flat speed
/// in units per tick, over the ticks around it.
fn heading(pos: &[[f64; 3]], t: f64) -> Option<([f64; 2], f64)> {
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

/// Where a run passes the line through `at` across `dir`, moving that way
/// (within 60°): the tick (with its fraction) of the pass nearest to `at`,
/// and how far from it the run goes by (sideways and in height). Passes as
/// near as that within `REPEAT` units count as the same: the first wins (a
/// demo of a server's looping replay bot passes the start once a loop).
pub(crate) fn pass_by(pos: &[[f64; 3]], at: [f64; 3], dir: [f64; 2]) -> Option<(f64, f64)> {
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

fn name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Every runner lined up (`runners[0]` followed), with the check's notes and
/// what they were lined up on. A shavit run's timer started `pre frames −
/// start zone offset` recorded ticks in. A run made from a demo has no timer:
/// it is lined up by place, on the tick it passes closest to where the
/// reference run's timer started, moving the same way; the reference is the
/// followed run, or if that one is made from a demo the first shavit run in
/// the list. With no shavit run at all, everyone starts on their first frame.
/// Then each runner's offset. Others without their own alpha get `alpha`.
pub fn lined(map: &str, runners: &[Runner], alpha: u8) -> Result<(Vec<Lined>, Vec<String>, String)> {
    let bad = |m: String| RenderError::new(Kind::BadJob, m);
    if runners.len() > MAX_RUNNERS {
        return Err(bad(format!("{} replays; up to {MAX_RUNNERS} play together", runners.len())));
    }
    let mut runs: Vec<(ReplayHeader, Vec<[f64; 3]>, f64)> = Vec::new();
    for r in runners {
        let h = read_replay(&r.file)?;
        if !h.map.eq_ignore_ascii_case(map) {
            return Err(bad(format!("{} is on {}, the first replay on {map}", name(&r.file), h.map)));
        }
        let pos = positions(&r.file)?;
        if pos.len() < 2 {
            return Err(bad(format!("{} holds no run", name(&r.file))));
        }
        let timer = h.pre as f64 - h.start_offset as f64;
        runs.push((h, pos, timer));
    }
    let reference = runs.iter().position(|(h, _, _)| !h.converted);
    let line = match reference {
        Some(i) => {
            let (_, pos, timer) = &runs[i];
            let (dir, _) = heading(pos, *timer).ok_or_else(|| {
                bad(format!("{} stands still where its timer started: nothing to line up on", name(&runners[i].file)))
            })?;
            Some((pose_at(pos, *timer), dir, i))
        }
        None => None,
    };
    let mut notes = Vec::new();
    let mut race = Vec::new();
    for (k, (r, (h, pos, timer))) in runners.iter().zip(&runs).enumerate() {
        let rate = h.tickrate as f64;
        let who = format!("runner {} ({})", k + 1, name(&r.file));
        let start = match (h.converted, line) {
            (false, _) => *timer,
            (true, None) => 0.0,
            (true, Some((at, dir, i))) => {
                let (tick, off) = pass_by(pos, at, dir).ok_or_else(|| {
                    bad(format!(
                        "{} (made from a demo) never passes where {}'s timer started, moving that way",
                        name(&r.file),
                        name(&runners[i].file)
                    ))
                })?;
                notes.push(format!("{who}, made from a demo, lined up by place: passes {off:.0} units from the start"));
                if off > 256.0 {
                    notes.push(format!("WARNING: {who} goes by far from the start: another route? (offset nudges it)"));
                }
                tick
            }
        };
        // How far along the way out of the start this runner is at the race's start, and in time at its speed.
        if let (Some((at, dir, _)), false) = (line, k == 0 && reference == Some(0)) {
            let p = pose_at(pos, start);
            let along = (p[0] - at[0]) * dir[0] + (p[1] - at[1]) * dir[1];
            let speed = heading(pos, start).map(|(_, v)| v * rate).unwrap_or(0.0);
            let ms = if speed > 1.0 { along / speed * 1000.0 } else { 0.0 };
            notes.push(format!(
                "{who}: {along:+.1} units along the way out at the start ({ms:+.1} ms), before any offset"
            ));
        }
        let ghost = k.checked_sub(1).map(|g| GHOST_COLOURS[g % GHOST_COLOURS.len()]).unwrap_or([255, 255, 255]);
        let last = (pos.len() - 1) as f64;
        race.push(Lined {
            file: std::path::absolute(&r.file).unwrap_or(r.file.clone()),
            tickrate: h.tickrate,
            start: start - r.offset_ms / 1000.0 * rate,
            auto: start,
            timer: if h.converted { start } else { *timer },
            finish: ((h.pre + h.run) as f64 - 1.0).min(last),
            colour: r.colour.unwrap_or(ghost),
            alpha: r.alpha.unwrap_or(alpha),
            converted: h.converted,
        });
    }
    let on = match line {
        Some((_, _, i)) => format!("{}'s timer start", name(&runners[i].file)),
        None => "their first frames (no shavit run to line up on)".into(),
    };
    Ok((race, notes, on))
}

/// The plan with its runners lined up (`runners[0]` is the plan's own replay), `lined` above.
pub fn line_up(mut plan: ReplayPlan, runners: &[Runner], alpha: u8) -> Result<ReplayPlan> {
    if runners.len() < 2 {
        return Ok(plan);
    }
    let (race, notes, on) = lined(&plan.map, runners, alpha)?;
    plan.race = race;
    plan.summary.push_str(&format!(", {} runners lined up on {on}", runners.len()));
    for n in &notes {
        plan.summary.push_str("; ");
        plan.summary.push_str(n);
    }
    plan.notes = notes;
    Ok(plan)
}

/// The plugin's line-up for these offsets (ms, one per runner in the race's order).
pub fn line_up_command(race: &[Lined], offsets_ms: &[f64]) -> String {
    let ticks: Vec<String> = race
        .iter()
        .enumerate()
        .map(|(k, r)| format!("{:.4}", offsets_ms.get(k).map_or(r.start, |&ms| r.offset_by(ms))))
        .collect();
    format!("srl_replay_line_up {}", ticks.join(" "))
}

/// The plugin's commands for the race, after `srl_replay_load`: where each
/// runner is at the start, and how the others are drawn (with keys following
/// others, the first too: the clock then draws whom the camera follows solid).
pub(crate) fn commands(plan: &ReplayPlan, camera: &crate::camera::Camera) -> Vec<String> {
    if plan.race.is_empty() {
        return Vec::new();
    }
    let mut c = vec![line_up_command(&plan.race, &[])];
    let first = if camera.follows_others() { 0 } else { 1 };
    for (k, r) in plan.race.iter().enumerate().skip(first) {
        let [red, green, blue] = r.colour;
        c.push(format!("srl_replay_ghost_look {} {red} {green} {blue} {}", k + 1, r.alpha));
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_runner_on_the_followed_clock() {
        let lined = |start: f64, tickrate: f32| Lined {
            file: PathBuf::new(),
            tickrate,
            start,
            auto: start,
            timer: start,
            finish: start + 1000.0,
            colour: [0; 3],
            alpha: 255,
            converted: false,
        };
        // The followed run's timer at its tick 150 (1.5 s); a 66-tick run's at its tick 40, nudged 0.5 s later.
        let mut race = vec![lined(150.0, 100.0), lined(40.0, 66.0)];
        race[1].start = race[1].offset_by(500.0);
        assert!((race[1].start - 7.0).abs() < 1e-9);
        assert!((on_followed(&race, 1, race[1].timer) - 2.0).abs() < 1e-9);
        assert!((on_followed(&race, 0, race[0].timer) - 1.5).abs() < 1e-9);
        assert_eq!(line_up_command(&race, &[0.0, 0.0]), "srl_replay_line_up 150.0000 40.0000");
    }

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
}
