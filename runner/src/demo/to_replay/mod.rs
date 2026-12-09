// A CS:S demo made into a shavit replay: whom a player's demo's recorder sees, or a chosen player of a SourceTV demo (seen.rs), every tick, missed updates filled, written beside it.

use crate::demo::header::{commands, USERCMD};
use crate::demo::net::Demo;
use crate::demo::usercmd::UserCmd;
use crate::overlay::data::{JUMP, TELEPORT_SPEED};
use crate::replay::write::{Frame, NewReplay, FL_CLIENT, FL_DUCKING, FL_ONGROUND, MOVETYPE_WALK};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

const DUCK: u32 = crate::overlay::data::DUCK;
/// Missed updates up to this long (0.5 s at 100 tick) are drawn straight
/// across; a longer gap (the recorder flew elsewhere and came back) holds.
const LONGEST_FILL: i32 = 50;
const MOVETYPE_LADDER: u32 = 9;

mod ground;
mod heard;
mod seen;
pub use seen::Who;
use seen::{Reader, Sample};

/// Whom the replay followed, from tick to tick (demo ticks).
#[derive(Clone, Debug, PartialEq)]
pub struct Stretch {
    pub entity: usize,
    pub name: String,
    pub own: bool,
    pub start: i32,
    pub end: i32,
}

/// What a conversion found and did.
#[derive(Clone, Debug)]
pub struct Summary {
    /// The demo tick of the replay's first frame.
    pub first_tick: i32,
    pub frames: usize,
    pub tickrate: f32,
    pub followed: Vec<Stretch>,
    /// The name of the player followed longest (a bot's as the server named it).
    pub player: String,
    /// Ticks drawn between updates, and the longest such gap.
    pub filled: usize,
    pub longest_gap: i32,
    /// Teleports, changes of player and long gaps: held, not drawn across.
    pub cuts: usize,
    /// Landings a gap hid, put back (`ground.rs`).
    pub landings: usize,
    /// Stretches whose jumps are the server's footsteps (`heard.rs`).
    pub heard: usize,
}

/// Whether the server teleported the player between two samples (its teleport count changed).
fn teleported(a: &Sample, b: &Sample) -> bool {
    matches!((a.teleports, b.teleports), (Some(x), Some(y)) if x != y)
}

/// The ticks between two samples (exclusive of b): drawn straight across a
/// short gap of the same player, else a's held (a teleport is a cut). With the
/// samples either side (SourceTV's sparse snapshots), positions follow a
/// curve through all four (Catmull-Rom), so a jump's arc stays round; and up
/// to a teleport the player carries on as they were moving, then is at b.
fn fill(a: &Sample, b: &Sample, around: Option<(&Sample, &Sample)>, interval: f64, out: &mut Vec<Sample>) -> bool {
    let gap = b.tick - a.tick;
    let dist = (b.pos[0] - a.pos[0]).hypot(b.pos[1] - a.pos[1]).hypot(b.pos[2] - a.pos[2]);
    let across = a.entity == b.entity
        && gap <= LONGEST_FILL
        && dist / (gap as f64 * interval) <= TELEPORT_SPEED
        && !teleported(a, b);
    // The way a was moving (from the sample before it), for the ticks before a teleport.
    let carry = around
        .filter(|(p, _)| a.entity == b.entity && teleported(a, b) && p.tick < a.tick)
        .map(|(p, _)| [0, 1, 2].map(|i| (a.pos[i] - p.pos[i]) / (a.tick - p.tick) as f64));
    for t in a.tick..b.tick {
        let mut s = *a;
        s.tick = t;
        if let Some(v) = carry {
            s.pos = [0, 1, 2].map(|i| a.pos[i] + v[i] * (t - a.tick) as f64);
        }
        if across {
            let k = (t - a.tick) as f64 / gap as f64;
            s.pos = match around {
                Some((p, n)) => [0, 1, 2].map(|i| curve(p.pos[i], a.pos[i], b.pos[i], n.pos[i], k)),
                None => [0, 1, 2].map(|i| a.pos[i] + (b.pos[i] - a.pos[i]) * k),
            };
            // The short way round: the game sends pitch 0-360, so a look just
            // above level is near 360 and a straight line from 0 turns the
            // view upside down.
            let turn = |i: usize| (b.angles[i] - a.angles[i] + 540.0).rem_euclid(360.0) - 180.0;
            s.angles = [a.angles[0] + turn(0) * k, a.angles[1] + turn(1) * k];
        }
        out.push(s);
    }
    !across
}

/// Catmull-Rom between b and c at u (0-1), a and d either side.
fn curve(a: f64, b: f64, c: f64, d: f64, u: f64) -> f64 {
    let (u2, u3) = (u * u, u * u * u);
    0.5 * (2.0 * b + (c - a) * u + (2.0 * a - 5.0 * b + 4.0 * c - d) * u2 + (3.0 * b - a - 3.0 * c + d) * u3)
}

/// Each sample on the tick the player moved there (their simulation tick),
/// in demo ticks: shifted by the usual gap between the two, so the replay
/// keeps the demo's timing. A packet a tick late or early otherwise puts two
/// ticks of movement on one and half on the next (bhop_cw_journey: 925 u/s
/// read as 1,850 then 460). A sample landing on or before the one before it
/// replaces it (the later data stands).
fn on_moved_ticks(samples: Vec<Sample>) -> Vec<Sample> {
    let mut gaps: Vec<i64> = samples.iter().filter_map(|s| Some(s.moved? - s.tick as i64)).collect();
    if gaps.is_empty() {
        return samples;
    }
    gaps.sort_unstable();
    let usual = gaps[gaps.len() / 2];
    let mut out: Vec<Sample> = Vec::with_capacity(samples.len());
    for mut s in samples {
        if let Some(m) = s.moved {
            // Never before the demo's first tick.
            s.tick = ((m - usual) as i32).max(0);
        }
        while out.last().is_some_and(|p| p.tick >= s.tick) {
            out.pop();
        }
        out.push(s);
    }
    out
}

/// An angle in shavit's range, -180 to 180 (pitch then -89 to 89).
fn angle180(y: f64) -> f64 {
    let y = (y + 180.0).rem_euclid(360.0) - 180.0;
    if y == -180.0 {
        180.0
    } else {
        y
    }
}

/// The demo as a replay, over demo ticks `range` (inclusive; default: all
/// ticks where someone is followed). A SourceTV demo needs `who`: the player.
pub fn convert(demo: &Demo, range: Option<(i32, i32)>, who: Option<Who>) -> Result<(NewReplay, Summary), String> {
    let h = &demo.header;
    let stv = h.client == "SourceTV Demo";
    if h.demo_protocol >= 4 || (stv && who.is_none()) {
        return Err("a SourceTV demo makes a replay of one player: choose whom to follow".into());
    }
    if !h.game.eq_ignore_ascii_case("cstrike") {
        return Err(format!("only CS:S demos make shavit replays; this one is {}", h.game));
    }
    let interval = demo.tick_interval()? as f64;
    let tickrate = tickrate_of(interval);
    // Not only whole rates: the render launches the game at this rate (66.66667
    // on surf servers) and the game's tick and frame both come out as 1.0f / it.
    let mut r = Reader::default();
    r.who = who.filter(|_| stv);
    demo.run(range.map(|(_, e)| e + LONGEST_FILL), &mut r)?;
    // SourceTV records on the server's own ticks: no network timing to undo.
    let samples = if stv { std::mem::take(&mut r.samples) } else { on_moved_ticks(std::mem::take(&mut r.samples)) };
    if samples.is_empty() {
        return Err(if stv {
            "that player is never alive in the demo".into()
        } else {
            "the recorder never played or watched anyone in first person".into()
        });
    }
    // Every tick from the first sample to the last.
    let (mut ticks, mut filled, mut longest_gap, mut cuts) = (vec![], 0, 0, 0);
    for (i, w) in samples.windows(2).enumerate() {
        let gap = w[1].tick - w[0].tick;
        // SourceTV: a curve through the samples either side, of the same player.
        // Not across a teleport either.
        let around = stv.then(|| {
            let p = samples.get(i.wrapping_sub(1)).filter(|s| s.entity == w[0].entity && !teleported(s, &w[0]));
            let n = samples.get(i + 2).filter(|s| s.entity == w[1].entity && !teleported(&w[1], s));
            (p.unwrap_or(&w[0]), n.unwrap_or(&w[1]))
        });
        if fill(&w[0], &w[1], around, interval, &mut ticks) {
            cuts += 1;
        } else if gap > 1 {
            filled += gap as usize - 1;
            longest_gap = longest_gap.max(gap);
        }
    }
    ticks.push(*samples.last().unwrap());
    let landings = ground::restore_landings(&samples, &mut ticks, interval);
    let (from, to) = range.unwrap_or((ticks[0].tick, ticks.last().unwrap().tick));
    ticks.retain(|s| (from..=to).contains(&s.tick));
    if ticks.len() < 2 {
        return Err(format!("nobody is followed between ticks {from} and {to}"));
    }

    // The recorder's own commands: exact aim and keys for their own play.
    let mut cmds: BTreeMap<i32, UserCmd> = BTreeMap::new();
    for c in commands(&demo.bytes, h.demo_protocol)?.into_iter().filter(|c| c.cmd == USERCMD) {
        cmds.insert(c.tick, UserCmd::read(c.data, false));
    }
    let mut frames: Vec<Frame> = ticks
        .iter()
        .map(|s| {
            let cmd = s.own.then(|| cmds.range(..=s.tick).next_back().map(|(_, c)| *c)).flatten();
            let angles = match cmd {
                Some(c) if cmds.contains_key(&s.tick) => [c.angles[0] as f64, c.angles[1] as f64],
                _ => s.angles,
            };
            Frame {
                pos: s.pos.map(|v| v as f32),
                angles: [angle180(angles[0]) as f32, angle180(angles[1]) as f32],
                buttons: cmd.map_or(0, |c| c.buttons),
                flags: s.flags & (FL_ONGROUND | FL_DUCKING) | FL_CLIENT,
                move_type: if s.move_type == MOVETYPE_LADDER { MOVETYPE_LADDER } else { MOVETYPE_WALK },
                heard: false,
            }
        })
        .collect();
    // A watched player's keys aren't in the demo: jump on each take-off, duck while ducked.
    for i in 0..frames.len() {
        if ticks[i].own {
            continue;
        }
        if frames[i].flags & FL_DUCKING != 0 {
            frames[i].buttons |= DUCK;
        }
        let took_off = i > 0 && frames[i - 1].flags & FL_ONGROUND != 0 && frames[i].flags & FL_ONGROUND == 0;
        if took_off && frames[i].pos[2] > frames[i - 1].pos[2] {
            frames[i].buttons |= JUMP;
        }
    }
    let heard = heard::mark(&ticks, &mut frames, &r.footsteps, tickrate as f64);

    let mut followed: Vec<Stretch> = vec![];
    for s in &ticks {
        match followed.last_mut() {
            Some(f) if f.end + 1 == s.tick && f.entity == s.entity && f.own == s.own => f.end = s.tick,
            _ => followed.push(Stretch {
                entity: s.entity,
                // Names are on demo ticks, the samples on when they moved (a few ticks apart).
                name: r
                    .names
                    .iter()
                    .rev()
                    .find(|(t, _)| *t <= s.tick)
                    .or(r.names.first())
                    .map_or(String::new(), |n| n.1.clone()),
                own: s.own,
                start: s.tick,
                end: s.tick,
            }),
        }
    }
    // The account of the player followed longest, unless a bot.
    let main = ticks.iter().fold(HashMap::new(), |mut m: HashMap<usize, usize>, s| {
        *m.entry(s.entity).or_default() += 1;
        m
    });
    let main = main.into_iter().max_by_key(|&(_, n)| n).map(|(e, _)| e);
    let account = main.and_then(|e| r.players.get(&e)).filter(|p| !p.2).map_or(0, |p| p.1);
    let bot = main.and_then(|e| r.players.get(&e)).is_some_and(|p| p.2);
    let player = main
        .and_then(|e| followed.iter().filter(|f| f.entity == e).max_by_key(|f| f.end - f.start))
        .map_or(String::new(), |f| if bot { player_of_bot(&f.name) } else { f.name.trim().to_string() });
    let summary = Summary {
        first_tick: ticks[0].tick,
        frames: frames.len(),
        tickrate,
        followed,
        player,
        filled,
        longest_gap,
        cuts,
        landings,
        heard,
    };
    let written = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32);
    Ok((NewReplay { map: h.map.clone(), tickrate, account, written, frames }, summary))
}

/// Ticks a second from the tick's length, whole when it is (0.01 s: 100, not 99.99999).
fn tickrate_of(interval: f64) -> f32 {
    let rate = 1.0 / interval;
    if (rate - rate.round()).abs() < 1e-3 {
        rate.round() as f32
    } else {
        rate as f32
    }
}

/// Inside a Steam game's install (`steamapps/common/...`), which stays read-only.
pub(crate) fn in_a_game_install(path: &Path) -> bool {
    path.ancestors().any(|d| {
        d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("common"))
            && d.parent().and_then(Path::file_name).is_some_and(|n| n.eq_ignore_ascii_case("steamapps"))
    })
}

/// Where a demo's replay goes: beside it, `<demo>.dem.replay`, or with the
/// ticks for a part, `<demo>.dem.3000-5000.replay`; in `elsewhere` (the lab's
/// `data/demos`) when the demo is inside a game's install.
pub fn replay_path(demo: &Path, range: Option<(i32, i32)>, elsewhere: &Path) -> PathBuf {
    let name = demo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name = match range {
        Some((a, b)) => format!("{name}.{a}-{b}.replay"),
        None => format!("{name}.replay"),
    };
    if in_a_game_install(demo) {
        elsewhere.join(name)
    } else {
        demo.with_file_name(name)
    }
}

/// Reads the demo, converts it and writes the replay to `out`.
pub fn convert_file(demo: &Path, out: &Path, range: Option<(i32, i32)>, who: Option<Who>) -> Result<Summary, String> {
    let d = Demo::open(demo)?;
    let (replay, summary) = convert(&d, range, who)?;
    if in_a_game_install(out) {
        return Err(format!("{} is inside a game's install, which stays untouched", out.display()));
    }
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(out, replay.to_bytes()).map_err(|e| format!("{}: {e}", out.display()))?;
    // The player's name beside it (shavit's format has no room for one), as a SourceJump run's info file has it.
    let info = player_file(out);
    if summary.player.is_empty() {
        let _ = std::fs::remove_file(&info);
    } else {
        let text = serde_json::json!({ "player": { "name": summary.player }, "made_from": demo.file_name().map(|n| n.to_string_lossy()) });
        std::fs::write(&info, text.to_string()).map_err(|e| format!("{}: {e}", info.display()))?;
    }
    Ok(summary)
}

/// The player a server's replay bot plays, from its name: shavit names them like "WRNL - 04:49.74 - Laxus" (style,
/// time, player), so after the part that is a run time; any other name as it is.
fn player_of_bot(name: &str) -> String {
    let parts: Vec<&str> = name.split(" - ").map(str::trim).collect();
    let is_time = |s: &str| {
        let s = s.trim_start_matches(['[', '(']).trim_end_matches([']', ')']);
        s.contains('.')
            && s.chars().any(|c| c.is_ascii_digit())
            && s.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.')
    };
    match parts.iter().position(|p| is_time(p)) {
        Some(i) if i + 1 < parts.len() => parts[i + 1..].join(" - "),
        _ => name.trim().to_string(),
    }
}

/// The info file beside a replay: `<replay without .replay>.json` (SourceJump's run<id>.json, or a demo's player).
pub fn player_file(replay: &Path) -> PathBuf {
    replay.with_extension("json")
}

/// The file a replay made here was made from, in its info file.
pub fn made_from(replay: &Path) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(player_file(replay)).ok()?).ok()?;
    v["made_from"].as_str().map(str::to_string)
}

/// The player's name in a replay's info file, if it has one.
pub fn player_name(replay: &Path) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(player_file(replay)).ok()?).ok()?;
    v["player"]["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(tick: i32, entity: usize, x: f64, yaw: f64) -> Sample {
        Sample {
            tick,
            moved: None,
            entity,
            pos: [x, 0.0, 0.0],
            angles: [0.0, yaw],
            flags: 0,
            move_type: MOVETYPE_WALK,
            own: false,
            teleports: None,
        }
    }

    #[test]
    fn a_bots_player() {
        assert_eq!(player_of_bot("WRNL - 04:49.74 - Laxus"), "Laxus");
        assert_eq!(player_of_bot("Normal - 1:02:03.500 - a - b"), "a - b");
        assert_eq!(player_of_bot("[WR] 12.34 - shift"), "[WR] 12.34 - shift");
        assert_eq!(player_of_bot("Replay Bot"), "Replay Bot");
    }

    #[test]
    fn a_teleport_is_a_cut_even_when_short() {
        let count = |s: Sample, n: i64| Sample { teleports: Some(n), ..s };
        // 10 u a tick, then sent back 60 u (under the speed cut), the count up by one.
        let (p, a, b) = (count(s(0, 1, 0.0, 0.0), 0), count(s(6, 1, 60.0, 0.0), 0), count(s(12, 1, 0.0, 0.0), 1));
        let mut out = vec![];
        assert!(fill(&a, &b, Some((&p, &b)), 0.01, &mut out));
        // Carries on at 10 u a tick up to the teleport.
        assert_eq!(out.iter().map(|s| s.pos[0]).collect::<Vec<_>>(), [60.0, 70.0, 80.0, 90.0, 100.0, 110.0]);
        // The same move without a teleport is drawn across.
        let mut out = vec![];
        assert!(!fill(&a, &count(b, 0), Some((&p, &b)), 0.01, &mut out));
    }

    #[test]
    fn samples_on_the_ticks_they_moved() {
        // Packets on ticks 10, 12, 13, 15 carrying moves of ticks 105, 106, 108, 110:
        // the usual gap is 95 (the median), so they go to 10, 11, 13, 15.
        let at = |tick, moved| Sample { moved: Some(moved), ..s(tick, 1, moved as f64, 0.0) };
        let out = on_moved_ticks(vec![at(10, 105), at(12, 106), at(13, 108), at(15, 110)]);
        assert_eq!(out.iter().map(|s| s.tick).collect::<Vec<_>>(), [10, 11, 13, 15]);
        // A later packet on an earlier move replaces the one before it.
        let out = on_moved_ticks(vec![at(10, 100), at(11, 102), at(12, 101), at(13, 103)]);
        assert_eq!(out.iter().map(|s| s.pos[0]).collect::<Vec<_>>(), [100.0, 101.0, 103.0]);
    }

    #[test]
    fn gaps_drawn_across_teleports_held() {
        let mut out = vec![];
        // 4 ticks missed at 100 tick, 10 units a tick, yaw across 180.
        assert!(!fill(&s(0, 1, 0.0, 170.0), &s(5, 1, 50.0, -170.0), None, 0.01, &mut out));
        assert_eq!(out.iter().map(|s| s.pos[0]).collect::<Vec<_>>(), [0.0, 10.0, 20.0, 30.0, 40.0]);
        assert!((angle180(out[4].angles[1]) + 174.0).abs() < 1e-9, "{}", out[4].angles[1]);
        // Pitch from level to just above it (the game's 359.6): a fifth of a
        // degree up on the tick between, never upside down (179.8).
        out.clear();
        let up = Sample { angles: [359.6, 0.0], ..s(2, 1, 20.0, 0.0) };
        fill(&s(0, 1, 0.0, 0.0), &up, None, 0.01, &mut out);
        assert!((angle180(out[1].angles[0]) + 0.2).abs() < 1e-9, "{}", out[1].angles[0]);
        // 1,000 units in 2 ticks: a teleport, held.
        out.clear();
        assert!(fill(&s(0, 1, 0.0, 0.0), &s(2, 1, 1000.0, 0.0), None, 0.01, &mut out));
        assert_eq!(out.iter().map(|s| s.pos[0]).collect::<Vec<_>>(), [0.0, 0.0]);
        // Another player: held.
        out.clear();
        assert!(fill(&s(0, 1, 0.0, 0.0), &s(2, 2, 10.0, 0.0), None, 0.01, &mut out));
    }

    #[test]
    fn names_and_rates() {
        let lab = Path::new("/lab/data/demos");
        assert_eq!(replay_path(Path::new("/d/hyperion.dem"), None, lab), Path::new("/d/hyperion.dem.replay"));
        assert_eq!(replay_path(Path::new("a.dem"), Some((3000, 5000)), lab), Path::new("a.dem.3000-5000.replay"));
        let installed = Path::new("/m/Steam/steamapps/common/Counter-Strike Source/cstrike/x.dem");
        assert_eq!(replay_path(installed, None, lab), Path::new("/lab/data/demos/x.dem.replay"));
        assert_eq!(tickrate_of(0.01f32 as f64), 100.0);
        assert!((tickrate_of(0.015f32 as f64) - 66.666_67).abs() < 1e-3);
        assert_eq!((angle180(270.0), angle180(-180.0), angle180(540.0)), (-90.0, 180.0, 180.0));
    }
}
