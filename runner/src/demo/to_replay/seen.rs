// What a demo shows of the player to make a replay of: whom a player's demo's recorder sees, or a chosen player in a SourceTV demo; one sample per snapshot, from the network data.

use crate::demo::net::{Listener, PlayerInfo, State};
use crate::demo::tables::Val;
use crate::replay::write::MOVETYPE_WALK;
use std::collections::HashMap;

/// What the recorder saw on one snapshot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sample {
    pub(super) tick: i32,
    /// The server tick the player moved to this state (their simulation
    /// time); a packet can arrive a tick early or late, so `tick` alone jitters.
    pub(super) moved: Option<i64>,
    pub(super) entity: usize,
    pub(super) pos: [f64; 3],
    pub(super) angles: [f64; 2],
    pub(super) flags: u32,
    pub(super) move_type: u32,
    /// The recorder's own play (their commands give exact aim and keys).
    pub(super) own: bool,
    /// The server's teleport count (`m_ubInterpolationFrame`, 2 bits): a change between two samples is a teleport.
    pub(super) teleports: Option<i64>,
}

/// Where the props the converter reads are in a class's flat list.
#[derive(Clone, Copy, Default)]
struct Props {
    local_origin: Option<usize>,
    origin: Option<usize>,
    pitch: Option<usize>,
    yaw: Option<usize>,
    flags: Option<usize>,
    move_type: Option<usize>,
    sim: Option<usize>,
    observer_mode: Option<usize>,
    observer_target: Option<usize>,
    life: Option<usize>,
    teleports: Option<usize>,
}

/// A SourceTV demo's chosen player: by Steam account, or a bot's user id.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Who {
    Account(u32),
    UserId(i64),
}

impl Who {
    /// A SourceTV render's `player`: a Steam ID (any form), or a bot's user id.
    pub fn parse(key: &str) -> Option<Who> {
        match crate::demo::follow::steam_account(key) {
            Some(a) => u32::try_from(a).ok().map(Who::Account),
            None => key.trim().parse().ok().map(Who::UserId),
        }
    }
}

#[derive(Default)]
pub(super) struct Reader {
    /// SourceTV: the player to follow (None: whom the recorder sees).
    pub(super) who: Option<Who>,
    /// Entity -> user id (SourceTV's players are found by it or their account).
    userids: HashMap<usize, i64>,
    props: HashMap<usize, Props>,
    pub(super) samples: Vec<Sample>,
    /// The simulation tick each entity's last sample carried.
    sims: HashMap<usize, i64>,
    /// Entity -> (name, Steam account, bot).
    pub(super) players: HashMap<usize, (String, u32, bool)>,
    /// Whom the recorder started seeing, and when: the name then (a replay bot's changes).
    pub(super) names: Vec<(i32, String)>,
    /// (demo tick, entity) of each footstep sound, not a ladder's.
    pub(super) footsteps: Vec<(i32, usize)>,
}

/// A player's simulation time as the client decodes it
/// (`RecvProxy_SimulationTime`): sent as ticks past a base of whole hundreds
/// (offset by entity % 32), put within 127 ticks of the server's tick.
fn simulation_tick(server: i64, entity: usize, sent: i64) -> i64 {
    let mut t = 100 * (server - (entity % 32) as i64).div_euclid(100) + sent;
    while t < server - 127 {
        t += 256;
    }
    while t > server + 127 {
        t -= 256;
    }
    t
}

fn props_of(st: &mut State, cid: usize) -> Props {
    let Ok(flat) = st.class_flat(cid) else { return Props::default() };
    let at = |n: &str| flat.iter().position(|f| f.full == n);
    Props {
        local_origin: at("cslocaldata.m_vecOrigin"),
        origin: at("csnonlocaldata.m_vecOrigin"),
        pitch: at("m_angEyeAngles[0]"),
        yaw: at("m_angEyeAngles[1]"),
        flags: at("m_fFlags"),
        move_type: at("movetype"),
        sim: at("m_flSimulationTime"),
        observer_mode: at("m_iObserverMode"),
        observer_target: at("m_hObserverTarget"),
        life: at("m_lifeState"),
        teleports: at("m_ubInterpolationFrame"),
    }
}

impl Reader {
    fn props(&mut self, st: &mut State, entity: usize) -> Option<Props> {
        let cid = st.ents.get(&entity)?.cid;
        Some(*self.props.entry(cid).or_insert_with(|| props_of(st, cid)))
    }
}

impl Listener for Reader {
    fn userinfo(&mut self, _: i32, slot: usize, info: Option<PlayerInfo>) {
        match info {
            Some(i) => {
                self.userids.insert(slot + 1, i.userid);
                self.players.insert(slot + 1, (i.name, i.friendsid, i.bot))
            }
            None => {
                self.userids.remove(&(slot + 1));
                self.players.remove(&(slot + 1))
            }
        };
    }

    fn event(&mut self, _: i32, _: &str, _: &[(String, Val)]) {}

    fn sound(&mut self, tick: i32, entity: usize, name: &str) {
        if name.contains("footsteps/") && !name.contains("ladder") {
            self.footsteps.push((tick, entity));
        }
    }

    fn snapshot(&mut self, st: &mut State, tick: i32) {
        let recorder = st.player_slot as usize + 1;
        let int = |st: &State, e: usize, i: Option<usize>| -> Option<i64> {
            st.ents.get(&e)?.state.get(i?)?.as_ref().map(Val::int)
        };
        let entity = if let Some(who) = self.who {
            // SourceTV: the chosen player, while alive.
            let found = self.players.iter().find(|(e, p)| match who {
                Who::Account(a) => p.1 == a && !p.2,
                Who::UserId(u) => self.userids.get(e) == Some(&u),
            });
            let Some(entity) = found.map(|(e, _)| *e) else { return };
            let Some(p) = self.props(st, entity) else { return };
            if int(st, entity, p.life).unwrap_or(0) != 0 {
                return;
            }
            entity
        } else {
            let Some(rp) = self.props(st, recorder) else { return };
            let mode = int(st, recorder, rp.observer_mode).unwrap_or(0);
            let target = int(st, recorder, rp.observer_target).map_or(0, |h| (h & 0x7ff) as usize);
            let alive = int(st, recorder, rp.life).unwrap_or(0) == 0;
            // In-eye (4) or chase (5) on a player: them; playing: the recorder.
            if (mode == 4 || mode == 5) && (1..=st.maxclients as usize).contains(&target) {
                target
            } else if mode == 0 && alive {
                recorder
            } else {
                return;
            }
        };
        let Some(p) = self.props(st, entity) else { return };
        let Some(e) = st.ents.get(&entity) else { return };
        let get = |i: Option<usize>| i.and_then(|i| e.state.get(i)?.clone());
        let own = entity == recorder && self.who.is_none();
        let origin = if own { get(p.local_origin).or(get(p.origin)) } else { get(p.origin).or(get(p.local_origin)) };
        let Some(Val::Vec3(pos)) = origin else { return };
        // A snapshot that didn't bring this player's data again is a missed update.
        let sim = get(p.sim).map_or(tick as i64, |v| v.int());
        if self.sims.insert(entity, sim) == Some(sim) && self.samples.last().is_some_and(|s| s.entity == entity) {
            return;
        }
        let moved =
            get(p.sim).filter(|_| st.server_tick > 0).map(|v| simulation_tick(st.server_tick as i64, entity, v.int()));
        let f = |i: Option<usize>| get(i).map_or(0.0, |v| v.float());
        // Two packets on one tick: the later one's data stands.
        if self.samples.last().is_some_and(|s| s.tick == tick) {
            self.samples.pop();
        }
        if self.samples.last().is_none_or(|s| s.entity != entity) {
            let name = self.players.get(&entity).map_or(format!("entity {entity}"), |p| p.0.clone());
            self.names.push((tick, name));
        }
        self.samples.push(Sample {
            tick,
            moved,
            entity,
            pos,
            angles: [f(p.pitch), f(p.yaw)],
            flags: get(p.flags).map_or(0, |v| v.int() as u32),
            move_type: get(p.move_type).map_or(MOVETYPE_WALK, |v| v.int() as u32),
            own,
            teleports: get(p.teleports).map(|v| v.int()),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::simulation_tick;

    #[test]
    fn simulation_ticks_as_the_client_reads_them() {
        // bhop_cw_journey: the bot (entity 2) on server tick 93999 sent 105.
        assert_eq!(simulation_tick(93999, 2, 105), 94005);
        // Past the next hundred: base 94000 for 94048.
        assert_eq!(simulation_tick(94048, 2, 54), 94054);
        // Sent before the base rolled over.
        assert_eq!(simulation_tick(94001, 2, 98), 93998);
    }
}
