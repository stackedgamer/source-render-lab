// Plays a demo's network data forward without the game: string tables, entities, game events.

use crate::demo::bits::{log2, Bits};
use crate::demo::header::{commands, read_header, Header, DATATABLES, PACKET, SIGNON, STOP, STRINGTABLES};
pub use crate::demo::stringtables::PlayerInfo;
use crate::demo::stringtables::{parse_player_info, StringTable};
use crate::demo::tables::{parse_datatables, read_props, read_send_table, Flat, Tables, Val};
use std::collections::HashMap;
use std::rc::Rc;

/// What a demo's reader is told as it plays.
pub trait Listener {
    fn userinfo(&mut self, tick: i32, slot: usize, info: Option<PlayerInfo>);
    fn snapshot(&mut self, demo: &mut State, tick: i32);
    fn event(&mut self, tick: i32, name: &str, data: &[(String, Val)]);
    /// A sound an entity started (svc_Sounds), by its precached name.
    fn sound(&mut self, _tick: i32, _entity: usize, _name: &str) {}
}

pub struct Entity {
    pub cid: usize,
    pub state: Vec<Option<Val>>,
}

/// Entity index -> (class, state) to start from on a delta snapshot.
type Baselines = HashMap<usize, (usize, Vec<Option<Val>>)>;

/// The demo's state as it plays.
pub struct State {
    pub tick: i32,
    pub maxclients: u64,
    /// The recorder's slot (their entity is one more); SourceTV's own slot in its demos.
    pub player_slot: u64,
    /// Seconds per tick, from the server info message (0 until it is read).
    pub tick_interval: f32,
    /// The server's tick, from its last net_Tick (0 until one is read).
    pub server_tick: i32,
    tables: Tables,
    flat: HashMap<usize, Rc<Vec<Flat>>>,
    class_bits: u32,
    pub(super) stringtables: Vec<StringTable>,
    baselines: HashMap<usize, Rc<Vec<Option<Val>>>>,
    pub ents: HashMap<usize, Entity>,
    ent_baselines: [Baselines; 2],
    pub(super) events: HashMap<u64, (String, Vec<(u64, String)>)>,
}

impl State {
    pub fn classes(&self) -> &[(u64, String, String)] {
        &self.tables.classes
    }

    pub fn class_flat(&mut self, cid: usize) -> Result<Rc<Vec<Flat>>, String> {
        if let Some(f) = self.flat.get(&cid) {
            return Ok(f.clone());
        }
        let dt = &self.tables.classes.get(cid).ok_or_else(|| format!("no server class {cid}"))?.2;
        let f = Rc::new(self.tables.flatten(dt));
        self.flat.insert(cid, f.clone());
        Ok(f)
    }

    /// A send table from the network stream: demos recorded from the connection's start
    /// carry them there instead of in a datatables command.
    pub(super) fn send_table(&mut self, r: &mut Bits) {
        let (name, props) = read_send_table(r);
        self.tables.tables.insert(name, props);
    }

    /// The server classes, from the datatables command or the network stream's class info.
    pub(super) fn set_classes(&mut self, classes: Vec<(u64, String, String)>) {
        self.class_bits = log2(classes.len() as u64) + 1;
        self.tables.classes = classes;
        self.flat.clear();
        self.baselines.clear();
    }

    pub(super) fn table(&self, name: &str) -> Option<usize> {
        self.stringtables.iter().position(|t| t.name == name)
    }

    fn baseline(&mut self, cid: usize) -> Result<Rc<Vec<Option<Val>>>, String> {
        if let Some(b) = self.baselines.get(&cid) {
            return Ok(b.clone());
        }
        let flat = self.class_flat(cid)?;
        let mut st = vec![None; flat.len()];
        let key = cid.to_string();
        let ud = self
            .table("instancebaseline")
            .and_then(|t| self.stringtables[t].strings.iter().rev().find(|(s, _)| *s == key))
            .and_then(|(_, d)| d.clone());
        if let Some(ud) = ud {
            read_props(&mut Bits::new(&ud), &flat, &mut st)?;
        }
        let st = Rc::new(st);
        self.baselines.insert(cid, st.clone());
        Ok(st)
    }

    pub(super) fn table_changed(&mut self, t: usize, changed: &[usize], l: &mut dyn Listener) {
        let name = self.stringtables[t].name.as_str();
        if name == "instancebaseline" {
            self.baselines.clear();
        } else if name == "userinfo" {
            for &i in changed {
                let info = self.stringtables[t].strings[i].1.as_deref().and_then(parse_player_info);
                l.userinfo(self.tick, i, info);
            }
        }
    }

    /// The demo's string table dump (all tables, full contents).
    fn dem_stringtables(&mut self, data: &[u8], l: &mut dyn Listener) {
        let mut r = Bits::new(data);
        for _ in 0..r.byte() {
            let name = r.string();
            let t = self.table(&name);
            let mut entries = vec![];
            for _ in 0..r.word() {
                let s = r.string();
                let ud = if r.bit() {
                    let n = r.word() as usize;
                    Some(r.bytes(n))
                } else {
                    None
                };
                entries.push((s, ud));
            }
            if r.bit() {
                // client-side entries
                for _ in 0..r.word() {
                    r.string();
                    if r.bit() {
                        let n = r.word() as usize;
                        r.bytes(n);
                    }
                }
            }
            if let Some(t) = t {
                let n = entries.len();
                self.stringtables[t].strings = entries;
                self.table_changed(t, &(0..n).collect::<Vec<_>>(), l);
            }
        }
    }

    fn packet(&mut self, data: &[u8], l: &mut dyn Listener) -> Result<(), String> {
        let mut r = Bits::new(data);
        while r.left() >= 6 {
            let t = r.bits(6);
            self.message(t, &mut r, l).map_err(|e| format!("{e} (net message {t} at tick {})", self.tick))?;
        }
        Ok(())
    }

    pub(super) fn packet_entities(&mut self, r: &mut Bits, l: &mut dyn Listener) -> Result<(), String> {
        r.bits(11); // max entries
        let delta = r.bit();
        if delta {
            r.long();
        }
        let base = r.bit() as usize;
        let updated = r.bits(11);
        let length = r.bits(20) as usize;
        let update_baseline = r.bit();
        let mut d = r.sub(length);
        if !delta {
            self.ents.clear();
        }
        if update_baseline {
            self.ent_baselines[1 - base] = self.ent_baselines[base].clone();
        }
        let mut idx: i64 = -1;
        for _ in 0..updated {
            idx += 1 + d.ubitvar() as i64;
            let i = idx as usize;
            if d.bit() {
                // leave PVS; delete (dormant or gone: either way not in this snapshot)
                d.bit();
                self.ents.remove(&i);
            } else if d.bit() {
                // enter PVS
                let cid = d.bits(self.class_bits) as usize;
                d.bits(10); // serial
                let flat = self.class_flat(cid)?;
                let eb = if delta { self.ent_baselines[base].get(&i).filter(|e| e.0 == cid) } else { None };
                let mut st = match eb {
                    Some(e) => e.1.clone(),
                    None => self.baseline(cid)?.as_ref().clone(),
                };
                read_props(&mut d, &flat, &mut st)?;
                if update_baseline {
                    self.ent_baselines[1 - base].insert(i, (cid, st.clone()));
                }
                self.ents.insert(i, Entity { cid, state: st });
            } else {
                // delta
                let cid = self.ents.get(&i).map(|e| e.cid).ok_or_else(|| format!("delta for missing entity {i}"))?;
                let flat = self.class_flat(cid)?;
                let e = self.ents.get_mut(&i).unwrap();
                read_props(&mut d, &flat, &mut e.state)?;
            }
        }
        if delta {
            while d.bit() {
                let i = d.bits(11) as usize;
                self.ents.remove(&i);
            }
        }
        l.snapshot(self, self.tick);
        Ok(())
    }
}

/// A demo file, read whole.
pub struct Demo {
    pub bytes: Vec<u8>,
    pub header: Header,
}

impl Demo {
    pub fn open(path: &std::path::Path) -> Result<Demo, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let header = read_header(&bytes)?;
        Ok(Demo { bytes, header })
    }

    /// Plays the demo up to max_tick (all of it if None), telling `l`. Returns the last tick read.
    pub fn run(&self, max_tick: Option<i32>, l: &mut dyn Listener) -> Result<i32, String> {
        self.play(max_tick, l).map(|st| st.tick)
    }

    /// Seconds per tick as the server ran it (exact, e.g. 0.015 for 66 tick;
    /// the header's rate is an average). Reads only the sign-on data.
    pub fn tick_interval(&self) -> Result<f32, String> {
        if self.header.demo_protocol >= 4 {
            return crate::demo::strata::tick_interval(&self.bytes, &self.header)?
                .filter(|i| i.is_finite() && *i > 0.0)
                .ok_or_else(|| "the demo has no tick rate".into());
        }
        struct Quiet;
        impl Listener for Quiet {
            fn userinfo(&mut self, _: i32, _: usize, _: Option<PlayerInfo>) {}
            fn snapshot(&mut self, _: &mut State, _: i32) {}
            fn event(&mut self, _: i32, _: &str, _: &[(String, Val)]) {}
        }
        let i = self.play(Some(0), &mut Quiet)?.tick_interval;
        if i.is_finite() && i > 0.0 {
            Ok(i)
        } else if self.header.tickrate > 0.0 {
            Ok((1.0 / self.header.tickrate) as f32)
        } else {
            Err("the demo has no tick rate".into())
        }
    }

    fn play(&self, max_tick: Option<i32>, l: &mut dyn Listener) -> Result<State, String> {
        let mut st = State {
            tick: 0,
            maxclients: 0,
            player_slot: 0,
            tick_interval: 0.0,
            server_tick: 0,
            tables: Tables { tables: HashMap::new(), classes: vec![] },
            flat: HashMap::new(),
            class_bits: 0,
            stringtables: vec![],
            baselines: HashMap::new(),
            ents: HashMap::new(),
            ent_baselines: [HashMap::new(), HashMap::new()],
            events: HashMap::new(),
        };
        for c in commands(&self.bytes, self.header.demo_protocol)? {
            match c.cmd {
                SIGNON | PACKET => {
                    st.tick = c.tick;
                    if c.cmd == PACKET && max_tick.is_some_and(|m| c.tick > m) {
                        break;
                    }
                    st.packet(c.data, l)?;
                }
                DATATABLES => {
                    let t = parse_datatables(c.data);
                    st.tables.tables = t.tables;
                    st.set_classes(t.classes);
                }
                STRINGTABLES => st.dem_stringtables(c.data, l),
                STOP => break,
                _ => {}
            }
        }
        Ok(st)
    }
}
