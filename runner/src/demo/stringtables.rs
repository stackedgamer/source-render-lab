// A demo's string tables (names with optional user data) and the player info in the userinfo table.

use crate::demo::bits::Bits;

/// player_info_t (OB) from the userinfo string table.
#[derive(Clone, Debug)]
pub struct PlayerInfo {
    pub name: String,
    pub userid: i64,
    pub guid: String,
    pub friendsid: u32,
    pub bot: bool,
    pub hltv: bool,
}

pub(super) fn parse_player_info(ud: &[u8]) -> Option<PlayerInfo> {
    if ud.len() < 110 {
        return None;
    }
    let cstr = |b: &[u8]| String::from_utf8_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]).into_owned();
    Some(PlayerInfo {
        name: cstr(&ud[0..32]),
        userid: i32::from_le_bytes(ud[32..36].try_into().unwrap()) as i64,
        guid: cstr(&ud[36..69]),
        friendsid: u32::from_le_bytes(ud[72..76].try_into().unwrap()),
        bot: ud[108] != 0,
        hltv: ud[109] != 0,
    })
}

pub(super) struct StringTable {
    pub(super) name: String,
    pub(super) bits: u32,
    pub(super) fixed: bool,
    pub(super) fixed_bits: u32,
    pub(super) strings: Vec<(String, Option<Vec<u8>>)>,
}

impl StringTable {
    /// Applies an update; returns the changed entries' indices.
    pub(super) fn update(&mut self, r: &mut Bits, entries: u64) -> Result<Vec<usize>, String> {
        let mut last: i64 = -1;
        let mut history: Vec<String> = vec![];
        let mut changed = vec![];
        for _ in 0..entries {
            let mut idx = (last + 1) as usize;
            if !r.bit() {
                idx = r.bits(self.bits) as usize;
            }
            last = idx as i64;
            let mut s = None;
            if r.bit() {
                if r.bit() {
                    let hi = r.bits(5) as usize;
                    let n = r.bits(5) as usize;
                    let base = history.get(hi).ok_or("string table: bad history index")?;
                    let prefix: String = base.chars().take(n).collect();
                    s = Some(prefix + &r.string());
                } else {
                    s = Some(r.string());
                }
            }
            let mut ud = None;
            if r.bit() {
                if self.fixed {
                    let nb = self.fixed_bits;
                    let v = r.bits(nb);
                    ud = Some(v.to_le_bytes()[..nb.div_ceil(8) as usize].to_vec());
                } else {
                    let n = r.bits(14) as usize;
                    ud = Some(r.bytes(n));
                }
            }
            if idx > 1 << 16 {
                return Err(format!("string table {}: index {idx} too large", self.name));
            }
            let s = if idx < self.strings.len() {
                let e = &mut self.strings[idx];
                if let Some(s) = s {
                    e.0 = s;
                }
                e.1 = ud; // a missing user data clears it
                e.0.clone()
            } else {
                while self.strings.len() < idx {
                    self.strings.push((String::new(), None));
                }
                let s = s.unwrap_or_default();
                self.strings.push((s.clone(), ud));
                s
            };
            if history.len() > 31 {
                history.remove(0);
            }
            history.push(s);
            changed.push(idx);
        }
        Ok(changed)
    }
}
