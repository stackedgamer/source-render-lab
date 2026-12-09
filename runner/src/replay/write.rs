// Writing a shavit replay (format 12): the header and frames srl_replay and SourceJump read, for demos made into replays and older replays brought up to date.

use crate::replay::file::REPLAY_MAGIC;

/// The track a converted replay carries. shavit has at most 9 tracks (0 the
/// main, 1-8 bonuses), so 255 is never a real run, and SourceJump refuses a
/// replay whose track isn't the run's: a converted file can't pass as a record.
pub const CONVERTED_TRACK: u8 = 255;

/// The game's flags a frame keeps (the plugin reads the ground; ducking and
/// "a player" as a real replay's frames hold them).
pub const FL_ONGROUND: u32 = 1;
pub const FL_DUCKING: u32 = 1 << 1;
pub const FL_CLIENT: u32 = 1 << 7;
pub const MOVETYPE_WALK: u32 = 2;

/// A converted replay's keys cell (nothing else reads it there): the frame's
/// jumps are the server's footsteps (`demo::to_replay::heard`).
pub const HEARD: u32 = 1;

/// One tick: 10 cells of 4 bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub pos: [f32; 3],
    /// Pitch and yaw.
    pub angles: [f32; 2],
    pub buttons: u32,
    pub flags: u32,
    pub move_type: u32,
    /// A converted replay's: its jumps are the server's footsteps, the path's guesses unwanted (`HEARD` in the keys cell).
    pub heard: bool,
}

/// A whole replay to write: every frame is the run (none before or after).
pub struct NewReplay {
    pub map: String,
    pub tickrate: f32,
    /// The player's Steam account number; 0 for a bot or nobody known.
    pub account: u32,
    /// When it was made (Unix seconds), where shavit keeps when it was written.
    pub written: u32,
    pub frames: Vec<Frame>,
}

/// Format 12's header after its first line.
pub struct Header<'a> {
    pub map: &'a str,
    pub style: u8,
    pub track: u8,
    pub pre: u32,
    pub run: u32,
    pub time: f32,
    pub account: u32,
    pub post: u32,
    pub tickrate: f32,
    pub zone_offsets: [f32; 2],
    pub written: u32,
}

/// A format 12 file: the header, then each tick's ten cells.
pub fn replay_bytes(h: &Header, frames: &[[u32; 10]]) -> Vec<u8> {
    let mut b = Vec::with_capacity(REPLAY_MAGIC.len() + h.map.len() + 40 + frames.len() * 40);
    b.extend_from_slice(REPLAY_MAGIC);
    b.extend_from_slice(h.map.as_bytes());
    b.extend_from_slice(&[0, h.style, h.track]);
    let [a, z] = h.zone_offsets;
    let words = [h.pre, h.run, h.time.to_bits(), h.account, h.post, h.tickrate.to_bits(), a.to_bits(), z.to_bits()];
    for w in words.into_iter().chain([h.written]).chain(frames.iter().flatten().copied()) {
        b.extend_from_slice(&w.to_le_bytes());
    }
    b
}

impl NewReplay {
    pub fn to_bytes(&self) -> Vec<u8> {
        let run = self.frames.len() as u32;
        let header = Header {
            map: &self.map,
            style: 0,
            track: CONVERTED_TRACK,
            pre: 0,
            run,
            time: run as f32 / self.tickrate,
            account: self.account,
            post: 0,
            tickrate: self.tickrate,
            zone_offsets: [0.0; 2],
            written: self.written,
        };
        let cells: Vec<[u32; 10]> = self
            .frames
            .iter()
            .map(|f| {
                let [x, y, z] = f.pos.map(f32::to_bits);
                let [pitch, yaw] = f.angles.map(f32::to_bits);
                // Mouse: none; keys: none, or that its jumps were heard.
                [x, y, z, pitch, yaw, f.buttons, f.flags, f.move_type, 0, if f.heard { HEARD } else { 0 }]
            })
            .collect();
        replay_bytes(&header, &cells)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::data::Track;
    use crate::replay::file::read_replay;

    #[test]
    fn reads_back_as_a_converted_replay() {
        let frames: Vec<Frame> = (0..250)
            .map(|i| Frame {
                pos: [i as f32, 2.0, 3.0],
                angles: [1.0, -90.0],
                buttons: 2,
                flags: FL_ONGROUND,
                move_type: MOVETYPE_WALK,
                heard: false,
            })
            .collect();
        let r = NewReplay { map: "bhop_test".into(), tickrate: 100.0, account: 7, written: 1, frames };
        let bytes = r.to_bytes();
        let dir = std::env::temp_dir().join(format!("srl-write-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.replay");
        std::fs::write(&path, &bytes).unwrap();
        let h = read_replay(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((h.map.as_str(), h.tickrate, h.ticks, h.converted), ("bhop_test", 100.0, 250, true));
        let t = Track::from_replay(&bytes, 0).unwrap();
        assert_eq!(t.pos.as_ref().unwrap()[249], [249.0, 2.0, 3.0]);
        assert_eq!(t.buttons.as_ref().unwrap()[0], 2);
        // As SourceJump's reader checks it: header, then exactly the frames announced.
        let header_len = REPLAY_MAGIC.len() + "bhop_test".len() + 1 + 2 + 36;
        assert_eq!(bytes.len(), header_len + 250 * 40);
    }
}
