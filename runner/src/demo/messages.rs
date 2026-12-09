// The network messages in a demo packet: most are skipped, string tables, game events and entities are kept.

use crate::demo::bits::{log2, Bits};
use crate::demo::compress::decompress;
use crate::demo::net::{Listener, State};
use crate::demo::stringtables::StringTable;
use crate::demo::tables::Val;

impl State {
    pub(super) fn message(&mut self, t: u64, r: &mut Bits, l: &mut dyn Listener) -> Result<(), String> {
        match t {
            0 => {}
            1 | 4 | 7 => {
                r.string();
            }
            2 => {
                r.long();
                r.string();
                r.bit();
            }
            3 => {
                self.server_tick = r.long() as i32;
                r.word();
                r.word();
            }
            5 => {
                for _ in 0..r.byte() {
                    r.string();
                    r.string();
                }
            }
            6 => {
                r.byte();
                r.long();
            }
            8 => {
                // server info
                r.word();
                r.long();
                r.bit();
                r.bit();
                r.long();
                r.word(); // max classes
                r.bits(64); // map MD5 (protocol 18+)
                r.bits(64);
                self.player_slot = r.byte();
                self.maxclients = r.byte();
                self.tick_interval = r.float();
                r.byte(); // os
                r.string();
                r.string(); // map
                r.string();
                r.string(); // host name
                r.bit(); // replay (protocol 16+)
            }
            9 => {
                r.bit(); // needs decoder
                let n = r.word() as usize;
                self.send_table(&mut r.sub(n));
            }
            10 => {
                let n = r.word();
                if !r.bit() {
                    let nb = log2(n) + 1;
                    let classes = (0..n).map(|_| (r.bits(nb), r.string(), r.string())).collect();
                    self.set_classes(classes);
                }
            }
            11 => {
                r.bit();
            }
            12 => self.create_stringtable(r, l)?,
            13 => {
                let tid = r.bits(5) as usize;
                let num = if r.bit() { r.word() } else { 1 };
                let length = r.bits(20) as usize;
                let mut d = r.sub(length);
                let table = self.stringtables.get_mut(tid).ok_or_else(|| format!("no string table {tid}"))?;
                let changed = table.update(&mut d, num)?;
                self.table_changed(tid, &changed, l);
            }
            14 => {
                r.string();
                if r.byte() == 255 {
                    r.word();
                }
            }
            15 => {
                // voice: sender, proximity (a whole byte), length in bits
                r.byte();
                r.byte();
                let n = r.word() as usize;
                r.sub(n);
            }
            17 => {
                let (count, n) = match r.bit() {
                    true => (1, r.byte() as usize),
                    false => (r.byte() as usize, r.word() as usize),
                };
                // A message not read to its last bit gives no sounds (the stream goes on regardless).
                let sounds = crate::demo::sounds::read(&mut r.sub(n), count).unwrap_or_default();
                let names = self.table("soundprecache").map(|t| &self.stringtables[t].strings);
                for s in sounds {
                    l.sound(self.tick, s.entity, names.and_then(|n| n.get(s.index)).map_or("", |n| n.0.as_str()));
                }
            }
            18 => {
                r.bits(11);
            }
            19 => {
                r.bit();
                r.bits(48);
            }
            20 => {
                r.bits(48);
            }
            21 => {
                r.vec3coord();
                r.bits(9);
                if r.bit() {
                    r.bits(11);
                    r.bits(13);
                }
                r.bit();
            }
            23 => {
                r.byte();
                let n = r.bits(11) as usize;
                r.sub(n);
            }
            24 => {
                r.bits(11);
                r.bits(9);
                let n = r.bits(11) as usize;
                r.sub(n);
            }
            25 => {
                let n = r.bits(11) as usize;
                let mut d = r.sub(n);
                self.game_event(&mut d, l);
            }
            26 => self.packet_entities(r, l)?,
            27 => {
                r.byte();
                let n = r.varint32() as usize;
                r.sub(n);
            }
            28 => {
                r.bits(14);
            }
            29 => {
                r.word();
                let n = r.word() as usize * 8;
                r.sub(n);
            }
            30 => {
                let n = r.bits(9);
                let len = r.bits(20) as usize;
                let mut d = r.sub(len);
                for _ in 0..n {
                    let eid = d.bits(9);
                    let name = d.string();
                    let mut keys = vec![];
                    loop {
                        let typ = d.bits(3);
                        if typ == 0 {
                            break;
                        }
                        keys.push((typ, d.string()));
                    }
                    self.events.insert(eid, (name, keys));
                }
            }
            31 => {
                r.long();
                r.string();
            }
            32 => {
                let n = r.long() as usize * 8;
                r.sub(n);
            }
            _ => return Err(format!("unknown net message {t}")),
        }
        Ok(())
    }

    fn create_stringtable(&mut self, r: &mut Bits, l: &mut dyn Listener) -> Result<(), String> {
        let name = r.string();
        let maxe = r.word();
        let num = r.bits(log2(maxe) + 1);
        let length = r.varint32() as usize;
        let fixed = r.bit();
        let mut fixed_bits = 0;
        if fixed {
            r.bits(12);
            fixed_bits = r.bits(4) as u32;
        }
        let compressed = r.bit();
        self.stringtables.push(StringTable { name, bits: log2(maxe), fixed, fixed_bits, strings: vec![] });
        let tid = self.stringtables.len() - 1;
        let mut d = r.sub(length);
        let changed = if compressed {
            let raw = d.bytes(length / 8);
            let csize = u32::from_le_bytes(raw.get(4..8).ok_or("short table")?.try_into().unwrap()) as usize;
            let data = decompress(raw.get(8..8 + csize).ok_or("short compressed table")?)?;
            self.stringtables[tid].update(&mut Bits::new(&data), num)?
        } else {
            self.stringtables[tid].update(&mut d, num)?
        };
        self.table_changed(tid, &changed, l);
        Ok(())
    }

    fn game_event(&mut self, d: &mut Bits, l: &mut dyn Listener) {
        let eid = d.bits(9);
        let Some((name, keys)) = self.events.get(&eid) else { return };
        let mut out = vec![];
        for (typ, key) in keys {
            let v = match typ {
                1 => Val::Str(d.string().into_bytes()),
                2 => Val::Float(d.float() as f64),
                3 => Val::Int(d.sbits(32)),
                4 => Val::Int(d.sbits(16)),
                5 => Val::Int(d.byte() as i64),
                6 => Val::Int(d.bit() as i64),
                _ => return,
            };
            out.push((key.clone(), v));
        }
        l.event(self.tick, name, &out);
    }
}
