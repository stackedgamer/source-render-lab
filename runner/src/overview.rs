// Who played when in a whole replay or demo, as the app's timeline shows it: lanes of followable and moving ranges, and speed.

use crate::demo::follow::{covers, steam_account, ALIVE_GAP, SLACK};
use crate::demo::header::read_header;
use crate::demo::net::Demo;
use crate::demo::players::{clock, merge, Player, Players};
use crate::overlay::data::{Track, TELEPORT_SPEED};
use std::path::Path;

/// A [start, end] range of ticks.
pub type Span = (i32, i32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    Replay,
    /// A player's own demo.
    Demo,
    SourceTv,
}

/// One person (all their connections); for a replay or a player's own demo, the one player or recorder.
#[derive(Clone, Debug)]
pub struct Lane {
    pub name: String,
    /// What a job's `player` takes for them: their Steam ID, a bot's user id.
    /// None where there's nobody to choose (a replay, a player's own demo).
    pub follow: Option<String>,
    pub bot: bool,
    /// When they can be followed (SourceTV: alive on a team and in the
    /// demo's data); otherwise when the recording has them.
    pub alive: Vec<Span>,
    /// Stretches of 3 s or more where they moved.
    pub moving: Vec<Span>,
    /// Mean horizontal speed (u/s) per `Overview::speed_step` ticks from tick
    /// 0; NaN where unknown. Empty: none.
    pub speed: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct Overview {
    pub source: Source,
    pub tickrate: f64,
    pub ticks: i32,
    pub lanes: Vec<Lane>,
    pub speed_step: i32,
    /// SourceTV: people who connected but were never alive on a team (not shown).
    pub idle: usize,
    /// A player's own demo whose recorder was never alive: they spectated.
    pub spectated: bool,
    /// A Momentum replay: the stretches (seconds) its reader couldn't read.
    pub unread: Vec<[f64; 2]>,
}

/// Over this horizontal speed (u/s) counts as moving.
const MOVING: f64 = 50.0;

impl Overview {
    /// Reads the whole file (a 3-hour SourceTV demo takes about 3 s).
    pub fn read(path: &Path) -> Result<Overview, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if bytes.starts_with(crate::momentum::file::MAGIC) {
            let h = crate::momentum::file::parse(&bytes).map_err(|e| e.to_string())?;
            let t = crate::momentum::frames::read(&bytes, h.ticks)?;
            let unread = t.unread_seconds(h.tickrate as f64);
            return replay(Track::from_mtv_ticks(&h, t, 0)).map(|ov| Overview { unread, ..ov });
        }
        if !bytes.starts_with(b"HL2DEMO\0") {
            return replay(Track::from_replay(&bytes, 0)?);
        }
        let header = read_header(&bytes)?;
        let demo = Demo { bytes, header };
        let h = &demo.header;
        let rate = if h.tickrate > 0.0 { h.tickrate } else { 100.0 };
        let sourcetv = h.client.starts_with("SourceTV");
        // SourceTV: positions every half second give each person's speed.
        let step = if sourcetv { 50 } else { 10 };
        // Strata's network data isn't decoded (demo/strata.rs): its own demos only.
        let strata = h.demo_protocol >= 4;
        let players = if strata { Players::default() } else { Players::read(&demo, None, step, None)? };
        let ticks = h.ticks.max(players.last_tick);
        let mut ov = Overview {
            source: if sourcetv { Source::SourceTv } else { Source::Demo },
            tickrate: rate,
            ticks,
            lanes: vec![],
            speed_step: step,
            idle: 0,
            spectated: false,
            unread: vec![],
        };
        if sourcetv {
            (ov.lanes, ov.idle) = people(&players, rate, step);
        } else {
            // The recorded camera, as the speed overlay reads it.
            let track = Track::from_demo(&demo, 0, ticks as i64, None)?;
            ov.spectated =
                !strata && !players.list.iter().any(|p| p.names.contains(&h.client) && !p.ranges[2].is_empty());
            let alive = if track.pos.is_some() { vec![(0, ticks)] } else { vec![] };
            ov.lanes = vec![lane_from_track(h.client.clone(), alive, &track, step)];
        }
        Ok(ov)
    }

    /// A line for people when `lane` can't be followed for all of start..end.
    pub fn follow_warning(&self, lane: &Lane, start: i32, end: i32) -> Option<String> {
        if self.source != Source::SourceTv || covers(&lane.alive, start, end) {
            return None;
        }
        let at = |t: i32| clock(t as f64, self.tickrate);
        Some(match lane.alive.iter().find(|r| r.0 <= start + SLACK && start + SLACK <= r.1) {
            Some(r) => format!("{} stops being alive at {} (tick {}): end the clip there", lane.name, at(r.1), r.1),
            None => format!("{} isn't alive at the clip's start: pick a part of their line", lane.name),
        })
    }
}

/// A replay (shavit or Momentum): one lane, from the positions the speed overlay reads.
fn replay(track: Track) -> Result<Overview, String> {
    let ticks = track.pos.as_ref().map_or(0, Vec::len) as i32;
    let step = 10;
    Ok(Overview {
        source: Source::Replay,
        tickrate: track.tickrate,
        ticks,
        lanes: vec![lane_from_track("Player".into(), vec![(0, ticks)], &track, step)],
        speed_step: step,
        idle: 0,
        spectated: false,
        unread: vec![],
    })
}

/// One lane from a track's per-tick speed: moving stretches and speed per step.
fn lane_from_track(name: String, alive: Vec<Span>, track: &Track, step: i32) -> Lane {
    let speed = track.speeds();
    let first = track.first as i32;
    let mut moving: Vec<Span> = vec![];
    let mut sums: Vec<(f64, u32)> = vec![];
    for (i, &v) in speed.iter().enumerate() {
        let t = first + i as i32;
        if t < 0 {
            continue;
        }
        if v > MOVING {
            match moving.last_mut() {
                Some(last) if last.1 == t - 1 => last.1 = t,
                _ => moving.push((t, t)),
            }
        }
        let k = (t / step) as usize;
        if sums.len() <= k {
            sums.resize(k + 1, (0.0, 0));
        }
        sums[k] = (sums[k].0 + v, sums[k].1 + 1);
    }
    let speed = sums.iter().map(|&(s, n)| if n > 0 { (s / n as f64) as f32 } else { f32::NAN }).collect();
    Lane { name, follow: None, bot: false, alive, moving: stretches(&moving, track.tickrate), speed }
}

/// Moving stretches merged over 2 s pauses, kept if 3 s or longer.
fn stretches(ranges: &[Span], rate: f64) -> Vec<Span> {
    let r = rate as i32;
    merge(ranges, 2 * r).into_iter().filter(|m| m.1 - m.0 >= 3 * r).collect()
}

/// Speed per step from sparse positions (SourceTV's samples every `step` ticks).
fn sampled_speed(samples: &[(i32, [f64; 3])], rate: f64, step: i32) -> Vec<f32> {
    let mut sums: Vec<(f64, u32)> = vec![];
    for w in samples.windows(2) {
        let ((t0, a), (t1, b)) = (w[0], w[1]);
        let dt = t1 - t0;
        if dt <= 0 || dt > 2 * step {
            continue;
        }
        let v = (b[0] - a[0]).hypot(b[1] - a[1]) * rate / dt as f64;
        if v > TELEPORT_SPEED {
            continue;
        }
        let k = (t1 / step) as usize;
        if sums.len() <= k {
            sums.resize(k + 1, (0.0, 0));
        }
        sums[k] = (sums[k].0 + v, sums[k].1 + 1);
    }
    sums.iter().map(|&(s, n)| if n > 0 { (s / n as f64) as f32 } else { f32::NAN }).collect()
}

/// One lane per person, by first time alive; people never alive are only counted.
fn people(players: &Players, rate: f64, step: i32) -> (Vec<Lane>, usize) {
    // A person is a Steam account; a bot (or no ID) is one connection.
    let person = |p: &Player| match steam_account(&p.steamid) {
        Some(a) if !p.bot => format!("a{a}"),
        _ => format!("u{}", p.userid),
    };
    let mut keys: Vec<String> = vec![];
    let mut groups: Vec<Vec<&Player>> = vec![];
    for p in &players.list {
        let k = person(p);
        match keys.iter().position(|x| *x == k) {
            Some(i) => groups[i].push(p),
            None => {
                keys.push(k);
                groups.push(vec![p]);
            }
        }
    }
    let mut lanes = vec![];
    let mut idle = 0;
    for g in groups {
        let mut alive: Vec<Span> = g.iter().flat_map(|p| p.ranges[4].iter().copied()).collect();
        alive.sort();
        let alive = merge(&alive, ALIVE_GAP);
        if alive.is_empty() {
            idle += 1;
            continue;
        }
        let mut moving: Vec<Span> = g.iter().flat_map(|p| p.ranges[5].iter().copied()).collect();
        moving.sort();
        // Their positions: their entity while they were alive on it (others use it before and after).
        let samples: Vec<(i32, [f64; 3])> = players
            .pos
            .iter()
            .filter(|(t, e, _)| g.iter().any(|p| p.entity == *e && p.ranges[4].iter().any(|r| r.0 <= *t && *t <= r.1)))
            .map(|&(t, _, o)| (t, o))
            .collect();
        let last = g.last().unwrap();
        lanes.push(Lane {
            name: last.name.clone(),
            follow: Some(if last.bot || steam_account(&last.steamid).is_none() {
                last.userid.to_string()
            } else {
                last.steamid.clone()
            }),
            bot: last.bot,
            alive,
            moving: stretches(&moving, rate),
            speed: sampled_speed(&samples, rate, step),
        });
    }
    lanes.sort_by_key(|l| l.alive[0].0);
    (lanes, idle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(name: &str, userid: i64, steamid: &str, alive: Vec<Span>, moving: Vec<Span>) -> Player {
        let mut ranges: [Vec<Span>; 6] = Default::default();
        ranges[4] = alive;
        ranges[5] = moving;
        Player {
            entity: 4,
            userid,
            name: name.into(),
            names: vec![name.into()],
            steamid: steamid.into(),
            steam3: None,
            bot: steamid == "BOT",
            ranges,
            teams: vec![],
            active_detail: vec![],
            first_seen: 0,
        }
    }

    #[test]
    fn people_join_connections_and_skip_the_idle() {
        let mut bot = player("bot", 2, "BOT", vec![(300, 1200)], vec![]);
        bot.entity = 2;
        let list = vec![
            bot,
            player("trick", 15, "STEAM_0:0:5", vec![(100, 200)], vec![(100, 500)]),
            player("trickster", 18, "STEAM_0:0:5", vec![(1000, 1200), (1210, 1500)], vec![(1000, 1100)]),
            player("lotus", 13, "STEAM_0:1:9", vec![], vec![]),
        ];
        // entity 4 at 10 u per tick while trickster is alive; the bot (entity 2) stands
        let pos = vec![
            (1000, 4, [0.0, 0.0, 0.0]),
            (1050, 4, [500.0, 0.0, 0.0]),
            (1100, 2, [9.0, 9.0, 0.0]),
            (1150, 2, [9.0, 9.0, 0.0]),
        ];
        let mut players = Players::default();
        (players.list, players.pos) = (list, pos);
        let (lanes, idle) = people(&players, 100.0, 50);
        assert_eq!(idle, 1);
        assert_eq!(lanes.len(), 2);
        assert_eq!(lanes[0].name, "trickster");
        assert_eq!(lanes[0].follow.as_deref(), Some("STEAM_0:0:5"));
        assert_eq!(lanes[0].alive, vec![(100, 200), (1000, 1500)]);
        assert_eq!(lanes[0].moving, vec![(100, 500)]);
        assert_eq!(lanes[0].speed[21], 1000.0);
        assert!(lanes[0].speed[20].is_nan());
        assert_eq!(lanes[1].follow.as_deref(), Some("2"));
        assert_eq!(lanes[1].speed[23], 0.0);
    }

    #[test]
    fn warning_says_where_they_stop() {
        let ov = Overview {
            source: Source::SourceTv,
            tickrate: 100.0,
            ticks: 2000,
            lanes: vec![],
            speed_step: 50,
            idle: 0,
            spectated: false,
            unread: vec![],
        };
        let lane = Lane {
            name: "W".into(),
            follow: Some("1".into()),
            bot: false,
            alive: vec![(100, 900)],
            moving: vec![],
            speed: vec![],
        };
        assert_eq!(ov.follow_warning(&lane, 200, 905), None);
        assert!(ov.follow_warning(&lane, 200, 1000).unwrap().contains("tick 900"));
        assert!(ov.follow_warning(&lane, 950, 1000).unwrap().contains("isn't alive"));
    }

    #[test]
    fn speed_and_moving_from_a_track() {
        // 5 s standing, 4 s at 10 u a tick (1000 u/s), at 100 tick
        let pos: Vec<[f64; 3]> =
            (0..900).map(|t| [if t < 500 { 0.0 } else { (t - 500) as f64 * 10.0 }, 0.0, 0.0]).collect();
        let track = Track {
            tickrate: 100.0,
            first: 0,
            pos: Some(pos),
            buttons: None,
            take_offs: None,
            clock: crate::overlay::data::Clock::Clip,
            clip_start: 0,
            smooth: false,
        };
        let lane = lane_from_track("P".into(), vec![(0, 900)], &track, 10);
        assert_eq!(lane.moving, vec![(501, 899)]);
        assert_eq!((lane.speed[10], lane.speed[60]), (0.0, 1000.0));
    }
}
