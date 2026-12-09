// The sounds in a demo's sound messages (svc_Sounds): which entity started which precached sound.

use crate::demo::bits::Bits;

/// One sound start: the entity it plays from and its index in the soundprecache table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sound {
    pub entity: usize,
    pub index: usize,
}

const EDICT_BITS: u32 = 11;
const INDEX_BITS: u32 = 14;
const FLAG_BITS: u32 = 11;
const SND_STOP: u64 = 1 << 2;

/// The sounds in one message's data (CS:S's SoundInfo_t::ReadDelta, each
/// against the one before; all 1,145 demos of a SourceJump archive read so).
/// None unless the data is read to its last bit, so a layout this doesn't know
/// is never taken for sounds.
pub fn read(data: &mut Bits, count: usize) -> Option<Vec<Sound>> {
    let mut out = Vec::with_capacity(count);
    let (mut entity, mut index, mut flags) = (0usize, 0usize, 0u64);
    for _ in 0..count {
        if data.bit() {
            entity = if data.bit() { data.bits(5) } else { data.bits(EDICT_BITS) } as usize;
        }
        if data.bit() {
            index = data.bits(INDEX_BITS) as usize;
        }
        if data.bit() {
            flags = data.bits(FLAG_BITS);
        }
        if data.bit() {
            data.bits(3); // channel
        }
        data.bits(2); // ambient, looping
        if flags & SND_STOP == 0 {
            // Sequence number: 0, the one before's next, or written out.
            if !data.bit() && !data.bit() {
                data.bits(10);
            }
            // Volume, sound level, pitch, special DSP, delay; the origin in steps of 8 units; the speaker.
            for bits in [7, 9, 8, 8, 13, 12, 12, 12, EDICT_BITS + 1] {
                if data.bit() {
                    data.bits(bits);
                }
            }
        }
        out.push(Sound { entity, index });
    }
    (data.pos == data.end).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_bits(s: &str) -> Option<Vec<Sound>> {
        let mut b = vec![0u8; s.len().div_ceil(8)];
        for (i, c) in s.chars().enumerate() {
            if c == '1' {
                b[i / 8] |= 1 << (i % 8);
            }
        }
        read(&mut Bits::new(&b).sub(s.len()), 1)
    }

    #[test]
    fn a_replay_bots_footstep_and_another_sound() {
        // bhop_icetrap, tick 1171: the bot (entity 2) takes off, footstep sound 3 on
        // channel 4 at volume 41/127 (the game logged 0.32); and one from entity 4.
        let step = "11010001110000000000000100100011100101010110001010001101000001111100011011101111100001011000";
        assert_eq!(read_bits(step), Some(vec![Sound { entity: 2, index: 3 }]));
        let other = "1100100101000000000000010000001000001000110110001100001101001110001100001100";
        assert_eq!(read_bits(other), Some(vec![Sound { entity: 4, index: 2 }]));
        // One bit short or over: not read.
        assert_eq!(read_bits(&step[..step.len() - 1]), None);
        assert_eq!(read_bits(&format!("{step}0")), None);
    }
}
