// Who was playing, and when, in a demo: each player's connected, team, alive, visible, active and moving ranges.
//
// Two sources: the player resource entity (CCSPlayerResource, TF2's
// CTFPlayerResource; sent to every viewer whatever they see: connected, team,
// alive per entity index) and the player's own entity (CCSPlayer, CTFPlayer:
// origin, team, life state), which is only in
// a snapshot when the recorder was sent it. A SourceTV demo recorded with
// tv_transmitall 0 holds only what the SourceTV camera's view covered.

use crate::demo::net::{Demo, Listener, PlayerInfo, State};
use crate::demo::tables::Val;
use crate::game::profile::{Profile, CSS};
use std::collections::HashMap;

/// The range kinds, in the order they open and close.
pub const KINDS: [&str; 6] = ["connected", "team", "alive", "visible", "active", "moving"];
const ACTIVE: usize = 4;

/// An active range with a few positions along it.
#[derive(Clone, Debug)]
pub struct Detail {
    pub start: i32,
    pub end: i32,
    pub team: String,
    pub positions: Vec<(i32, [f64; 3])>,
    last: Option<(i32, [f64; 3])>,
}

#[derive(Clone, Debug)]
pub struct Player {
    pub entity: usize,
    pub userid: i64,
    pub name: String,
    pub names: Vec<String>,
    pub steamid: String,
    pub steam3: Option<String>,
    pub bot: bool,
    /// Per kind (KINDS), the [start, end] ticks; team ranges also hold the team.
    pub ranges: [Vec<(i32, i32)>; 6],
    pub teams: Vec<String>,
    pub active_detail: Vec<Detail>,
    pub first_seen: i32,
}

fn steam2(info: &PlayerInfo) -> String {
    let g = &info.guid;
    if g.starts_with("STEAM_") {
        return g.clone();
    }
    let mut a = info.friendsid as u64;
    if a == 0 {
        if let Some(n) = g.strip_prefix("[U:1:").and_then(|r| r.strip_suffix(']')).and_then(|n| n.parse().ok()) {
            a = n;
        }
    }
    if a != 0 {
        format!("STEAM_0:{}:{}", a & 1, a >> 1)
    } else {
        g.clone()
    }
}

type Key = (usize, i64);

/// One entity slot's open ranges.
#[derive(Default)]
struct Runs {
    key: Option<Key>,
    open: [Option<(i32, i32, String)>; 6],
    detail: Option<Detail>,
}

/// The players of a demo, followed snapshot by snapshot.
#[derive(Default)]
pub struct Players {
    /// Every player (entity and user id) in the order first seen.
    pub list: Vec<Player>,
    index: HashMap<Key, usize>,
    info: HashMap<usize, PlayerInfo>,
    runs: HashMap<usize, Runs>,
    every: i32,
    /// (tick, entity, origin) of active players every `every` ticks.
    pub pos: Vec<(i32, usize, [f64; 3])>,
    /// SourceTV director events: (tick, event, target entity).
    pub director: Vec<(i32, String, i64)>,
    /// --views: this entity's (tick, origin, pitch, yaw) per snapshot.
    pub views_ent: Option<usize>,
    pub views: Vec<(i32, [f64; 3], f64, f64)>,
    lastorg: HashMap<usize, (i32, [f64; 3])>,
    props: Option<Props>,
    /// The demo's game (its class and team names).
    game: Option<&'static Profile>,
    pub last_tick: i32,
    /// Ticks a second: the server's (100, 66.667), else the header's average.
    pub tick_rate: f64,
}

/// Where the values the tracker reads are in the two classes' flat prop lists.
struct Props {
    res_cid: usize,
    player_cid: usize,
    /// m_bConnected, m_iTeam, m_bAlive per entity index.
    res: HashMap<String, usize>,
    team: usize,
    life: usize,
    pitch: Option<usize>,
    yaw: Option<usize>,
    /// Origins, the first that has a value counts: a vector, or (TF2) x and y
    /// with z apart.
    origin: Vec<(usize, Option<usize>)>,
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round_ties_even() / 10.0
}

impl Players {
    /// Decodes `demo` up to max_tick; `every`: the pos list's spacing in ticks.
    pub fn read(demo: &Demo, max_tick: Option<i32>, every: i32, views_ent: Option<usize>) -> Result<Players, String> {
        if demo.header.demo_protocol >= 4 {
            return Err(
                "who played when isn't read from Strata (Momentum) demos yet: their network data is protobuf".into()
            );
        }
        let game = Profile::of_demo(&demo.header.game).unwrap_or(&CSS);
        let tick_rate = if demo.header.tickrate > 0.0 { demo.header.tickrate } else { 100.0 };
        let mut p = Players { every: every.max(1), views_ent, game: Some(game), tick_rate, ..Default::default() };
        p.last_tick = demo.run(max_tick, &mut p)?;
        p.finish();
        Ok(p)
    }

    fn props(st: &mut State, game: &Profile) -> Option<Props> {
        let cid = |name: &str| st.classes().iter().position(|c| c.1 == name);
        let (res_cid, player_cid) = (cid(game.player_resource)?, cid(game.player)?);
        let res: HashMap<String, usize> =
            st.class_flat(res_cid).ok()?.iter().enumerate().map(|(i, f)| (f.full.clone(), i)).collect();
        let pi: HashMap<String, usize> =
            st.class_flat(player_cid).ok()?.iter().enumerate().map(|(i, f)| (f.full.clone(), i)).collect();
        Some(Props {
            res_cid,
            player_cid,
            res,
            team: *pi.get("m_iTeamNum")?,
            life: *pi.get("m_lifeState")?,
            pitch: game.eye_angles.iter().find_map(|k| pi.get(&format!("{k}[0]")).copied()),
            yaw: game.eye_angles.iter().find_map(|k| pi.get(&format!("{k}[1]")).copied()),
            // nonlocal first; local only if nonlocal never came
            origin: game
                .origin
                .iter()
                .filter_map(|k| pi.get(*k).map(|&xy| (xy, pi.get(&format!("{k}[2]")).copied())))
                .collect(),
        })
    }

    fn end(&mut self, key: Key, kind: usize, run: (i32, i32, String), detail: Option<Detail>) {
        let Some(&pi) = self.index.get(&key) else { return };
        let p = &mut self.list[pi];
        p.ranges[kind].push((run.0, run.1));
        if kind == 1 {
            p.teams.push(run.2);
        }
        if let Some(mut det) = detail {
            det.end = run.1;
            if let Some(last) = det.last.take() {
                if det.positions.last().is_none_or(|q| q.0 != last.0) {
                    det.positions.push((last.0, last.1.map(round1)));
                }
            }
            p.active_detail.push(det);
        }
    }

    fn close(&mut self, ent: usize) {
        let Some(runs) = self.runs.get_mut(&ent) else { return };
        let key = runs.key;
        let open: Vec<(usize, (i32, i32, String))> =
            (0..6).filter_map(|k| runs.open[k].take().map(|r| (k, r))).collect();
        let mut detail = runs.detail.take();
        if let Some(key) = key {
            for (k, r) in open {
                let d = if k == ACTIVE { detail.take() } else { None };
                self.end(key, k, r, d);
            }
        }
    }

    fn finish(&mut self) {
        let ents: Vec<usize> = self.runs.keys().copied().collect();
        for e in ents {
            self.close(e);
        }
    }
}

impl Listener for Players {
    fn userinfo(&mut self, tick: i32, slot: usize, info: Option<PlayerInfo>) {
        let ent = slot + 1;
        let Some(info) = info.filter(|i| !i.hltv) else {
            self.info.remove(&ent);
            return;
        };
        let key = (ent, info.userid);
        let steam3 = info.guid.starts_with('[').then(|| info.guid.clone());
        let pi = match self.index.get(&key) {
            Some(&i) => {
                let p = &mut self.list[i];
                if !p.names.contains(&info.name) {
                    p.names.push(info.name.clone());
                    p.name = info.name.clone();
                }
                i
            }
            None => {
                self.list.push(Player {
                    entity: ent,
                    userid: info.userid,
                    name: info.name.clone(),
                    names: vec![info.name.clone()],
                    steamid: steam2(&info),
                    steam3: steam3.clone(),
                    bot: info.bot,
                    ranges: Default::default(),
                    teams: vec![],
                    active_detail: vec![],
                    first_seen: tick,
                });
                self.index.insert(key, self.list.len() - 1);
                self.list.len() - 1
            }
        };
        let p = &mut self.list[pi];
        if p.steamid.is_empty() || p.steamid == "BOT" || (p.steam3.is_none() && steam3.is_some()) {
            p.steamid = steam2(&info);
            if steam3.is_some() {
                p.steam3 = steam3;
            }
        }
        self.info.insert(ent, info);
    }

    fn event(&mut self, tick: i32, name: &str, data: &[(String, Val)]) {
        if ["hltv_chase", "hltv_fixed", "hltv_changed_target", "hltv_changed_mode"].contains(&name) {
            let get = |k: &str| data.iter().find(|(n, _)| n == k).map(|(_, v)| v.int());
            let t = get("target1").or(get("target")).or(get("newtarget")).or(get("obs_target")).unwrap_or(-1);
            self.director.push((tick, name.to_string(), t));
        }
    }

    fn snapshot(&mut self, st: &mut State, tick: i32) {
        if self.props.is_none() {
            self.props = Players::props(st, self.game.unwrap_or(&CSS));
        }
        let Some(pr) = &self.props else { return };
        self.last_tick = tick;
        if st.tick_interval.is_finite() && st.tick_interval > 0.0 {
            // The f32 interval to whole microseconds, so 100 tick is exactly 100.
            self.tick_rate = 1e6 / (st.tick_interval as f64 * 1e6).round();
        }
        let res = st.ents.values().find(|e| e.cid == pr.res_cid).map(|e| &e.state);
        let res_val = |name: String| -> i64 {
            res.and_then(|r| pr.res.get(&name).and_then(|&i| r.get(i)).and_then(|v| v.as_ref())).map_or(0, Val::int)
        };
        let maxclients = if st.maxclients > 0 { st.maxclients as usize } else { 64 };
        let mut updates = vec![];
        for ent in 1..=maxclients {
            let key = self.info.get(&ent).map(|i| (ent, i.userid));
            let mut conn = res_val(format!("m_bConnected.{ent:03}"));
            let mut team = res_val(format!("m_iTeam.{ent:03}"));
            let mut alive = res_val(format!("m_bAlive.{ent:03}"));
            let e = st.ents.get(&ent).filter(|e| e.cid == pr.player_cid);
            let present = e.is_some();
            let mut org = None;
            if let Some(e) = e {
                let get = |i: usize| e.state.get(i).and_then(|v| v.as_ref());
                // The entity is newer than the resource.
                team = get(pr.team).map_or(team, Val::int);
                alive = (get(pr.life).map_or(0, Val::int) == 0) as i64;
                org = pr.origin.iter().find_map(|&(i, z)| match get(i) {
                    Some(Val::Vec3(v)) => Some(*v),
                    Some(Val::Vec2([x, y])) => Some([*x, *y, z.and_then(get).map_or(0.0, Val::float)]),
                    _ => None,
                });
                if Some(ent) == self.views_ent {
                    if let Some(o) = org {
                        let pitch = pr.pitch.and_then(get).map_or(0.0, Val::float);
                        let yaw = pr.yaw.and_then(get).map_or(0.0, Val::float);
                        self.views.push((tick, o, pitch, yaw));
                    }
                }
            }
            if key.is_none() {
                conn = 0;
            }
            let on_team = conn != 0 && (team == 2 || team == 3);
            let mut flags = [conn != 0, on_team, on_team && alive != 0, conn != 0 && present, false, false];
            flags[ACTIVE] = flags[2] && flags[3];
            // Moving: horizontal speed over 50 u/s since the last snapshot, if
            // that was at most 0.3 s ago (a jump of over 5000 u/s is a teleport
            // and doesn't count).
            let mut moving = false;
            match org.filter(|_| flags[ACTIVE]) {
                Some(o) => {
                    if let Some((t0, o0)) = self.lastorg.get(&ent) {
                        let dt = (tick - t0) as f64;
                        if dt > 0.0 && dt <= 0.3 * self.tick_rate + 1e-6 {
                            let sp = (o[0] - o0[0]).hypot(o[1] - o0[1]) * self.tick_rate / dt;
                            moving = sp > 50.0 && sp < 5000.0;
                        }
                    }
                    self.lastorg.insert(ent, (tick, o));
                }
                None => {
                    self.lastorg.remove(&ent);
                }
            }
            flags[5] = moving;
            updates.push((ent, key, flags, team, org));
        }
        let game = self.game.unwrap_or(&CSS);
        for (ent, key, flags, team, org) in updates {
            if self.runs.get(&ent).map(|r| r.key) != Some(key) {
                self.close(ent);
                self.runs.entry(ent).or_default().key = key;
            }
            let Some(key) = key.filter(|k| self.index.contains_key(k)) else { continue };
            for (k, &on) in flags.iter().enumerate() {
                let runs = self.runs.get_mut(&ent).unwrap();
                match (&mut runs.open[k], on) {
                    (None, true) => {
                        runs.open[k] = Some((tick, tick, game.team_name(team)));
                        if k == ACTIVE {
                            runs.detail = Some(Detail {
                                start: tick,
                                end: tick,
                                team: game.team_name(team),
                                positions: vec![],
                                last: None,
                            });
                        }
                    }
                    (Some(r), true) => r.1 = tick,
                    (Some(_), false) => {
                        let r = runs.open[k].take().unwrap();
                        let d = if k == ACTIVE { runs.detail.take() } else { None };
                        self.end(key, k, r, d);
                    }
                    (None, false) => {}
                }
            }
            if let (true, Some(o)) = (flags[ACTIVE], org) {
                let runs = self.runs.get_mut(&ent).unwrap();
                if let Some(det) = &mut runs.detail {
                    det.last = Some((tick, o));
                    if det.positions.last().is_none_or(|q| tick - q.0 >= self.every * 10) {
                        det.positions.push((tick, o.map(round1)));
                    }
                }
                if tick % self.every < 6 {
                    self.pos.push((tick, ent, o.map(round1)));
                }
            }
        }
    }
}

/// Tick `t` at `rate` ticks a second as "h:mm:ss", as people point to a moment of a demo.
pub fn clock(t: f64, rate: f64) -> String {
    let s = (t / rate) as i64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// Joins ranges split by `gap` ticks or less (a dropped snapshot, a respawn).
pub fn merge(ranges: &[(i32, i32)], gap: i32) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = vec![];
    for &(s, e) in ranges {
        match out.last_mut() {
            Some(last) if s - last.1 <= gap => last.1 = last.1.max(e),
            _ => out.push((s, e)),
        }
    }
    out
}
