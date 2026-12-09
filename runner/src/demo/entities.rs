// Entity snapshots (svc_PacketEntities): each one changes an earlier snapshot, named by its server tick.

use crate::demo::bits::Bits;
use crate::demo::net::{Entity, Listener, State};
use crate::demo::tables::read_props;
use std::rc::Rc;

/// How many past snapshots are kept to apply deltas to (the engine's client keeps as many).
const FRAMES_KEPT: usize = 128;

impl State {
    pub(super) fn packet_entities(&mut self, r: &mut Bits, l: &mut dyn Listener) -> Result<(), String> {
        r.bits(11); // max entries
        let delta = r.bit();
        let from = if delta { Some(r.long() as i32) } else { None };
        let base = r.bit() as usize;
        let updated = r.bits(11);
        let length = r.bits(20) as usize;
        let update_baseline = r.bit();
        let mut d = r.sub(length);
        match from {
            None => {
                self.ents.clear();
                self.frames.clear();
            }
            Some(f) => {
                // Not kept (a demo starting on a delta): the latest snapshot is the best there is.
                if let Some((_, e)) = self.frames.iter().rev().find(|(t, _)| *t == f) {
                    self.ents = e.clone();
                }
            }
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
                self.ents.insert(i, Rc::new(Entity { cid, state: st }));
            } else {
                // delta
                let cid = self.ents.get(&i).map(|e| e.cid).ok_or_else(|| format!("delta for missing entity {i}"))?;
                let flat = self.class_flat(cid)?;
                let e = Rc::make_mut(self.ents.get_mut(&i).unwrap());
                read_props(&mut d, &flat, &mut e.state)?;
            }
        }
        if delta {
            while d.bit() {
                let i = d.bits(11) as usize;
                self.ents.remove(&i);
            }
        }
        if self.frames.len() == FRAMES_KEPT {
            self.frames.pop_front();
        }
        self.frames.push_back((self.server_tick, self.ents.clone()));
        l.snapshot(self, self.tick);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::net::PlayerInfo;
    use crate::demo::tables::Val;

    /// Writes bits LSB first, as the demo stores them.
    #[derive(Default)]
    struct W {
        bytes: Vec<u8>,
        n: usize,
    }

    impl W {
        fn put(&mut self, v: u64, bits: u32) {
            for b in 0..bits {
                if self.n.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                if v >> b & 1 == 1 {
                    *self.bytes.last_mut().unwrap() |= 1 << (self.n % 8);
                }
                self.n += 1;
            }
        }
    }

    struct Quiet;
    impl Listener for Quiet {
        fn userinfo(&mut self, _: i32, _: usize, _: Option<PlayerInfo>) {}
        fn snapshot(&mut self, _: &mut State, _: i32) {}
        fn event(&mut self, _: i32, _: &str, _: &[(String, Val)]) {}
    }

    enum Op {
        Enter(usize),
        Leave(usize),
        Change(usize),
    }

    /// One svc_PacketEntities body: entities of a class with no props, in index order.
    fn message(from: Option<u32>, ops: &[Op]) -> W {
        let mut d = W::default();
        let mut last: i64 = -1;
        for op in ops {
            let (Op::Enter(i) | Op::Leave(i) | Op::Change(i)) = *op;
            d.put(0, 2); // index step in 4 bits
            d.put((i as i64 - last - 1) as u64, 4);
            last = i as i64;
            match op {
                Op::Leave(_) => d.put(0b01, 2), // leave PVS, not deleted
                Op::Enter(_) => {
                    d.put(0b10, 2);
                    d.put(0, 1); // class 0
                    d.put(0, 10); // serial
                    d.put(0, 1); // no props
                }
                Op::Change(_) => {
                    d.put(0b00, 2);
                    d.put(0, 1); // no props changed
                }
            }
        }
        if from.is_some() {
            d.put(0, 1); // no explicit deletes
        }
        let mut m = W::default();
        m.put(2048, 11);
        m.put(from.is_some() as u64, 1);
        if let Some(f) = from {
            m.put(f as u64, 32);
        }
        m.put(0, 1); // baseline 0
        m.put(ops.len() as u64, 11);
        m.put(d.n as u64, 20);
        m.put(0, 1); // no baseline update
        for (k, b) in d.bytes.iter().enumerate() {
            m.put(*b as u64, (d.n - k * 8).min(8) as u32);
        }
        m
    }

    fn apply(st: &mut State, server_tick: i32, from: Option<u32>, ops: &[Op]) -> Result<(), String> {
        st.server_tick = server_tick;
        let m = message(from, ops);
        st.packet_entities(&mut Bits::new(&m.bytes), &mut Quiet)
    }

    #[test]
    fn a_delta_changes_the_snapshot_it_names_not_the_last_one() {
        let mut st = State::new();
        st.set_classes(vec![(0, "CThing".into(), "DT_Thing".into())]);
        apply(&mut st, 100, None, &[Op::Enter(5), Op::Enter(7)]).unwrap();
        // Lag: 7 leaves view at 101, but the server hasn't heard the client got 101,
        // so 102 is sent as a change from 100, where 7 is still there.
        apply(&mut st, 101, Some(100), &[Op::Leave(7)]).unwrap();
        assert!(!st.ents.contains_key(&7));
        apply(&mut st, 102, Some(100), &[Op::Change(7)]).unwrap();
        assert!(st.ents.contains_key(&5) && st.ents.contains_key(&7));
        // And from 101, where 7 is gone, a change to it is an error.
        assert!(apply(&mut st, 103, Some(101), &[Op::Change(7)]).is_err());
    }
}
