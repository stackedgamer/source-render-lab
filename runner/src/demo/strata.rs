// Strata (Momentum Mod) demos: their network data is protobuf messages, as CS:GO's; only what a player's own demo needs is read.

use crate::demo::header::{commands, Header, SIGNON};

/// svc_ServerInfo's message number, and its tick_interval field (a float).
const SERVER_INFO: u64 = 8;
const TICK_INTERVAL: u64 = 14;

fn varint(b: &[u8], o: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let x = *b.get(*o)?;
        *o += 1;
        v |= ((x & 0x7f) as u64) << shift;
        if x & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// One protobuf message's fixed32 field.
fn fixed32_field(b: &[u8], want: u64) -> Option<u32> {
    let mut o = 0;
    while o < b.len() {
        let key = varint(b, &mut o)?;
        match key & 7 {
            0 => {
                varint(b, &mut o)?;
            }
            1 => o += 8,
            2 => o += varint(b, &mut o)? as usize,
            5 => {
                let v = u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?);
                if key >> 3 == want {
                    return Some(v);
                }
                o += 4;
            }
            _ => return None,
        }
    }
    None
}

/// Seconds per tick from the sign-on's server info.
pub fn tick_interval(bytes: &[u8], h: &Header) -> Result<Option<f32>, String> {
    for c in commands(bytes, h.demo_protocol)?.into_iter().filter(|c| c.cmd == SIGNON) {
        let (b, mut o) = (c.data, 0);
        while o < b.len() {
            let (Some(kind), Some(len)) = (varint(b, &mut o), varint(b, &mut o)) else { break };
            let Some(body) = b.get(o..o + len as usize) else { break };
            o += len as usize;
            if kind == SERVER_INFO {
                return Ok(fixed32_field(body, TICK_INTERVAL).map(f32::from_bits));
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_info_tick_interval() {
        // The start of a Momentum demo's svc_ServerInfo: protocol 100, then
        // fields up to tick_interval 0.01 and the game folder.
        let body = [
            0x08, 0x64, 0x10, 0x01, 0x18, 0x00, 0x45, 0, 0, 0, 0, 0x58, 0x01, 0x60, 0xde, 0x01, 0x75, 0x0a, 0xd7, 0x23,
            0x3c, 0x7a, 0x01, b'm',
        ];
        assert_eq!(fixed32_field(&body, TICK_INTERVAL).map(f32::from_bits), Some(0.01));
        assert_eq!(fixed32_field(&body, 99), None);
    }
}
