// A recorded user command (the recorder's keys and aim each tick), read from a demo's usercmd entries.

use crate::demo::bits::Bits;

/// One CUserCmd as the demo stores it: written against an empty command, so
/// each field is a bit saying it's there, then the field; absent fields are 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UserCmd {
    pub number: u32,
    /// The server tick the client meant it for.
    pub tick_count: u32,
    pub angles: [f32; 3],
    /// Forward, side and up move (u/s the keys asked for).
    pub moves: [f32; 3],
    pub buttons: u32,
}

impl UserCmd {
    /// `aim`: Strata's commands (demo protocol 4) carry an aim direction after the view angles.
    pub fn read(data: &[u8], aim: bool) -> UserCmd {
        let mut r = Bits::new(data);
        let mut c = UserCmd::default();
        let has = |r: &mut Bits, n: usize| r.left() > n && r.bit();
        if has(&mut r, 32) {
            c.number = r.bits(32) as u32;
        }
        if has(&mut r, 32) {
            c.tick_count = r.bits(32) as u32;
        }
        for a in &mut c.angles {
            if has(&mut r, 32) {
                *a = r.float();
            }
        }
        if aim {
            for _ in 0..3 {
                if has(&mut r, 32) {
                    r.float();
                }
            }
        }
        for m in &mut c.moves {
            if has(&mut r, 32) {
                *m = r.float();
            }
        }
        if has(&mut r, 32) {
            c.buttons = r.bits(32) as u32;
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_after_the_absent_ones() {
        // Command number and pitch present, buttons 10.
        let mut bits: Vec<bool> = vec![];
        let mut push = |v: u64, n: u32| (0..n).for_each(|i| bits.push(v >> i & 1 == 1));
        push(1, 1);
        push(1234, 32);
        push(0, 1);
        push(1, 1);
        push(1.5f32.to_bits() as u64, 32);
        push(0, 5);
        push(1, 1);
        push(10, 32);
        let mut bytes = vec![0u8; bits.len().div_ceil(8)];
        for (i, b) in bits.iter().enumerate() {
            bytes[i / 8] |= (*b as u8) << (i % 8);
        }
        let c = UserCmd::read(&bytes, false);
        assert_eq!((c.number, c.tick_count, c.angles, c.buttons), (1234, 0, [1.5, 0.0, 0.0], 10));
    }

    #[test]
    fn strata_after_the_aim() {
        // A Momentum demo's command: yaw, 450 forward, FORWARD | JUMP | LEFT.
        let hex = "8f0100002267000058207d2a0c0100c287a808000000060000";
        let bytes: Vec<u8> =
            (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let c = UserCmd::read(&bytes, true);
        assert_eq!(c.buttons, 8 | 2 | 128);
        assert_eq!(c.moves[0], 450.0);
    }
}
