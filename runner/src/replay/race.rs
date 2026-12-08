// A race: several replays of one map in one game, lined up where each run's timer started, and how the others (the ghosts) look.

use crate::error::{Kind, RenderError, Result};
use crate::overlay::data::Track;
use crate::replay::file::{read_replay, ReplayHeader};
use crate::replay::race_start::{heading, pass_by, pose_at, yaw_dir, zone_exit, RaceStart};
use crate::replay::render::ReplayPlan;
use std::path::{Path, PathBuf};

/// Up to this many replays play together (the plugin's MAX_RUNNERS, the clock's CAM_RUNNERS): CS:S has 64 player
/// slots, one of them the player watching.
pub const MAX_RUNNERS: usize = 63;

/// The game's arguments for a race of `runners`: every player slot, for a bot each (a single replay: none, as before).
pub fn slot_args(runners: usize) -> Vec<String> {
    if runners > 1 {
        vec!["+maxplayers".into(), (MAX_RUNNERS + 1).to_string()]
    } else {
        vec![]
    }
}

/// Runners lined up per command: Source cuts a command line at 512 characters.
const LINE_UP_PER_COMMAND: usize = 24;

/// How see-through the others are drawn (255 solid).
pub const GHOST_ALPHA: u8 = 100;

/// The others' colours, in order. The game multiplies the model's texture by
/// them, so on CS:S's tan player models warm colours read best and blue worst:
/// blue comes last.
pub const GHOST_COLOURS: [[u8; 3]; 7] = [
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
    /// Its name tag's text (`overlays.tags`); None: the file's name.
    pub name: Option<String>,
}

/// A colour as `"#rrggbb"`.
pub fn parse_colour(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii())?;
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

impl Runner {
    pub fn new(file: PathBuf) -> Runner {
        Runner { file, offset_ms: 0.0, colour: None, alpha: None, name: None }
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
    /// It has its own timer (`ReplayHeader::timed`); one made from a demo is timed from where it was lined up.
    pub timed: bool,
    pub by: LinedBy,
    /// Its name tag's text.
    pub name: String,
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
pub fn positions(path: &Path) -> Result<Vec<[f64; 3]>> {
    let b = std::fs::read(path).map_err(|e| RenderError::io(Kind::MissingInput, &path.display().to_string(), e))?;
    let track = crate::overlay::data::Track::from_replay(&b, 0).map_err(|e| RenderError::new(Kind::NotAReplay, e))?;
    Ok(track.pos.unwrap_or_default())
}

fn name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// What a runner was lined up on.
#[derive(Clone, Debug, PartialEq)]
pub enum LinedBy {
    /// A shavit run: its own timer.
    Timer,
    /// Where it leaves the start zone.
    Zone,
    /// Where it passes the start line, `off` units from its point.
    Line { off: f64 },
    /// Where it passes the spot runner `of`'s timer started (job order), `off` units from it.
    Place { off: f64, of: usize },
    /// Nothing to line it up on: its first frame.
    FirstFrame,
}

/// Every runner lined up (`runners[0]` followed) on the race's one start, with
/// the check's notes and what each was lined up on. With `start` a zone or a
/// line, everyone starts where they leave it or cross it. Without, a shavit
/// run starts where its timer started (`pre frames − start zone offset`
/// recorded ticks in), and a run made from a demo, which has no timer, where it
/// passes closest to where a shavit run's timer started, moving the same way
/// (the followed run, or if that one is made from a demo the first shavit run
/// in the list). One that can't be lined up any of these ways starts on its
/// first frame. Then each runner's offset. Others without their own alpha get
/// `alpha`.
pub fn lined(map: &str, runners: &[Runner], alpha: u8, start: &RaceStart) -> Result<(Vec<Lined>, Vec<String>)> {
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
    // The spot a timed run's timer started, and its heading there: for lining up by place.
    let reference = runs.iter().enumerate().find_map(|(i, (h, pos, timer))| {
        let (dir, _) = heading(pos, *timer).filter(|_| h.timed())?;
        Some((pose_at(pos, *timer), dir, i))
    });
    let mut notes = Vec::new();
    let mut race = Vec::new();
    for (k, (r, (h, pos, timer))) in runners.iter().zip(&runs).enumerate() {
        let rate = h.tickrate as f64;
        let who = format!("runner {} ({})", k + 1, name(&r.file));
        // The race's one start, the same for everyone: the zone or line if set; else a run's own
        // timer, and a run made from a demo by place against one.
        let mut found = None;
        if let RaceStart::Zone(a, b) = start {
            match zone_exit(pos, *a, *b) {
                Some(t) => {
                    if h.timed() {
                        notes.push(format!(
                            "{who}: its own timer started {:+.0} ms from where it leaves the start zone",
                            (timer - t) / rate * 1000.0
                        ));
                    }
                    found = Some((t, LinedBy::Zone));
                }
                None => notes.push(format!("WARNING: {who} never leaves the start zone: another zone or map version?")),
            }
        }
        if let (None, RaceStart::Line { at, yaw }) = (&found, start) {
            match pass_by(pos, *at, yaw_dir(*yaw)) {
                Some((t, off)) => found = Some((t, LinedBy::Line { off })),
                None => notes.push(format!("WARNING: {who} never crosses the start line, heading its way")),
            }
        }
        if found.is_none() && h.timed() {
            found = Some((*timer, LinedBy::Timer));
        }
        if let (None, Some((at, dir, i))) = (&found, reference) {
            match pass_by(pos, at, dir) {
                Some((t, off)) => found = Some((t, LinedBy::Place { off, of: i })),
                None => notes.push(format!(
                    "WARNING: {who} never passes where {}'s timer started, moving that way",
                    name(&runners[i].file)
                )),
            }
        }
        let (tick, by) = found.unwrap_or((0.0, LinedBy::FirstFrame));
        let off = match by {
            LinedBy::Line { off } | LinedBy::Place { off, .. } => Some(off),
            _ => None,
        };
        match &by {
            LinedBy::Zone => notes.push(format!("{who} lined up where it leaves the start zone")),
            LinedBy::Line { off } => {
                notes.push(format!("{who} lined up on the start line: passes {off:.0} units from its point"))
            }
            LinedBy::Place { off, .. } => {
                notes.push(format!("{who}, converted, lined up by place: passes {off:.0} units from the start"))
            }
            LinedBy::FirstFrame if h.converted => {
                notes.push(format!("{who}, converted, starts on its first frame: nothing to line it up on"))
            }
            _ => {}
        }
        if off.is_some_and(|o| o > 256.0) {
            notes.push(format!("WARNING: {who} goes by far from the start: another route? (offset nudges it)"));
        }
        // How far along the way out of the start this runner is at the race's start, and in time at its speed.
        if let (Some((at, dir, i)), false, RaceStart::Auto) =
            (reference, k == reference.map_or(usize::MAX, |r| r.2), start)
        {
            let p = pose_at(pos, tick);
            let along = (p[0] - at[0]) * dir[0] + (p[1] - at[1]) * dir[1];
            let speed = heading(pos, tick).map(|(_, v)| v * rate).unwrap_or(0.0);
            let ms = if speed > 1.0 { along / speed * 1000.0 } else { 0.0 };
            notes.push(format!(
                "{who}: {along:+.1} units along the way out of {}'s timer start ({ms:+.1} ms), before any offset",
                name(&runners[i].file)
            ));
        }
        let ghost = k.checked_sub(1).map(|g| GHOST_COLOURS[g % GHOST_COLOURS.len()]).unwrap_or([255, 255, 255]);
        let last = (pos.len() - 1) as f64;
        race.push(Lined {
            file: std::path::absolute(&r.file).unwrap_or(r.file.clone()),
            tickrate: h.tickrate,
            start: tick - r.offset_ms / 1000.0 * rate,
            auto: tick,
            timer: tick,
            finish: ((h.pre + h.run) as f64 - 1.0).min(last),
            colour: r.colour.unwrap_or(ghost),
            alpha: r.alpha.unwrap_or(alpha),
            timed: h.timed(),
            by,
            name: r
                .name
                .clone()
                .unwrap_or_else(|| r.file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()),
        });
    }
    Ok((race, notes))
}

/// The plan with its runners lined up (`runners[0]` is the plan's own replay), `lined` above.
pub fn line_up(mut plan: ReplayPlan, runners: &[Runner], alpha: u8, start: &RaceStart) -> Result<ReplayPlan> {
    if runners.len() < 2 {
        return Ok(plan);
    }
    let (race, notes) = lined(&plan.map, runners, alpha, start)?;
    plan.race = race;
    let on = match start {
        RaceStart::Auto => "",
        RaceStart::Zone(..) => " (the start zone)",
        RaceStart::Line { .. } => " (the start line)",
    };
    plan.summary.push_str(&format!(", {} runners lined up{on}", runners.len()));
    for n in &notes {
        plan.summary.push_str("; ");
        plan.summary.push_str(n);
    }
    plan.notes = notes;
    Ok(plan)
}

/// The plugin's line-up as checked (each runner's `start`, its offset taken in).
pub fn line_up_commands(race: &[Lined]) -> Vec<String> {
    line_up_ticks(&race.iter().map(|r| r.start).collect::<Vec<_>>())
}

/// The plugin's line-up from each runner's tick, the job's order: one command, or for a long race several, each
/// from a runner on (`srl_replay_line_up_at`).
pub fn line_up_ticks(ticks: &[f64]) -> Vec<String> {
    let text: Vec<String> = ticks.iter().map(|t| format!("{t:.4}")).collect();
    if text.len() <= LINE_UP_PER_COMMAND {
        return vec![format!("srl_replay_line_up {}", text.join(" "))];
    }
    text.chunks(LINE_UP_PER_COMMAND)
        .enumerate()
        .map(|(i, part)| format!("srl_replay_line_up_at {} {}", i * LINE_UP_PER_COMMAND + 1, part.join(" ")))
        .collect()
}

/// The plugin's commands for the race, after `srl_replay_load`: where each
/// runner is at the start, and how the others are drawn (with keys following
/// others, the first too: the clock then draws whom the camera follows solid).
pub(crate) fn commands(plan: &ReplayPlan, camera: &crate::camera::Camera) -> Vec<String> {
    if plan.race.is_empty() {
        return Vec::new();
    }
    let mut c = line_up_commands(&plan.race);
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
            timed: true,
            by: LinedBy::Timer,
            name: String::new(),
        };
        // The followed run's timer at its tick 150 (1.5 s); a 66-tick run's at its tick 40, nudged 0.5 s later.
        let mut race = vec![lined(150.0, 100.0), lined(40.0, 66.0)];
        race[1].start = race[1].offset_by(500.0);
        assert!((race[1].start - 7.0).abs() < 1e-9);
        assert!((on_followed(&race, 1, race[1].timer) - 2.0).abs() < 1e-9);
        assert!((on_followed(&race, 0, race[0].timer) - 1.5).abs() < 1e-9);
        // The nudged start, as checked.
        assert_eq!(line_up_commands(&race), ["srl_replay_line_up 150.0000 7.0000"]);
        // A long race: in parts of 24, each from its first runner, every line under Source's 512 characters.
        let ticks: Vec<f64> = (0..63).map(|k| 123456.1234 + k as f64).collect();
        let parts = line_up_ticks(&ticks);
        assert_eq!(parts.len(), 3);
        assert!(parts[1].starts_with("srl_replay_line_up_at 25 123480.1234 "), "{}", parts[1]);
        assert!(parts.iter().all(|p| p.len() < 512));
    }
}

#[cfg(test)]
mod zone_tests {
    use super::*;

    /// SourceJump's start zones (beta.sourcejump.net/v1/maps/<map>/zones, 2026-11-29) against shavit's
    /// own timer start in every SourceJump replay in data/beta/ (local, untracked). Runs recorded under
    /// these zones agree within a few ms; runs from servers with other zones start late (18-300 ms:
    /// their zone ended sooner). `cargo test -p runner --lib -- --ignored zone_exit --nocapture`
    #[test]
    #[ignore]
    fn zone_exit_matches_shavit() {
        let zones: &[(&str, [f64; 3], [f64; 3])] = &[
            ("bhop_bfur", [4624.0, 1024.0, 512.0], [4864.0, 2560.0, 640.0]),
            ("bhop_bistro_7", [3568.0, -5088.0, 96.03125], [4448.0, -4816.0, 221.88695]),
            ("bhop_duster", [-368.0, -48.0, 33.03125], [384.0, 128.0, 160.03125]),
            ("bhop_flartstrafe_cyber", [-8192.0, 13824.0, 1.03125], [-7168.0, 14336.0, 128.03125]),
            ("bhop_flartstrafe_lego", [-1024.0, 5632.0, 1.03125], [0.0, 6144.0, 128.03125]),
            ("bhop_fury", [-8192.0, 4480.0, 65.031], [-7936.0, 4656.0, 192.031]),
            ("bhop_lego2", [3808.0, -10080.0, 65.031], [4000.0, -9760.0, 192.031]),
            ("bhop_sandtrap", [-10880.0, 7008.0, 15041.0], [-9856.0, 7552.0, 15168.0]),
            ("bhop_speedrun_fibzy", [-7616.0, -832.0, 69.031], [-7424.0, -576.0, 196.031]),
            ("bhop_surge", [-1016.0, 376.0, 65.031], [-136.0, 592.0, 192.031]),
            ("bhop_together", [1040.0, -4585.0, 14797.0], [1632.0, -4241.0, 14924.0]),
        ];
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../data/beta");
        let mut agree = 0;
        for e in std::fs::read_dir(&dir).expect("data/beta") {
            let p = e.unwrap().path();
            if p.extension().is_none_or(|x| x != "replay") {
                continue;
            }
            let Ok(h) = read_replay(&p) else { continue };
            let Some((_, a, b)) = zones.iter().find(|z| z.0.eq_ignore_ascii_case(&h.map)) else { continue };
            let pos = positions(&p).unwrap();
            let timer = h.pre as f64 - h.start_offset as f64;
            let exit = zone_exit(&pos, *a, *b);
            let ms = exit.map(|t| (timer - t) / h.tickrate as f64 * 1000.0);
            eprintln!("{} {}: timer {timer:.2}, leaves the zone {exit:?}: {ms:?} ms", name(&p), h.map);
            agree += usize::from(!h.converted && ms.is_some_and(|ms| ms.abs() < 5.0));
        }
        assert!(agree >= 5, "{agree} agree");
    }
}
