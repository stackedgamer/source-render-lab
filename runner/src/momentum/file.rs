// Momentum Mod replays (.mtv, formats 1 and 2): what the header says about the run.

use crate::error::{Kind, RenderError, Result};
use std::path::Path;

pub const MAGIC: &[u8] = b"MMTV";

/// The header's facts. Its layout is Momentum's own (`ReplayHeader`, in
/// their website's replay reader, libs/formats/replay); the frames after
/// it are not published (docs/momentum-mtv.md). Older runs are format 1:
/// the same header without the last byte (the style).
#[derive(Debug, Clone, PartialEq)]
pub struct MtvHeader {
    pub map: String,
    pub player: String,
    pub tickrate: u32,
    /// The timer's time, in seconds.
    pub run_time: f64,
    /// Ticks recorded: from the start zone to the finish (playback stops there).
    pub ticks: u64,
}

fn text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

pub fn parse(b: &[u8]) -> Result<MtvHeader> {
    let bad =
        |why: &str| RenderError::new(Kind::NotAReplay, format!("not a Momentum replay this program reads ({why})"));
    if !b.starts_with(MAGIC) {
        return Err(bad("no MMTV header"));
    }
    let u32_at = |i: usize| b.get(i..i + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    let version = u32_at(4).ok_or_else(|| bad("too short"))?;
    if !(1..=2).contains(&version) {
        return Err(bad(&format!("format {version}; only formats 1 and 2 are read")));
    }
    // 0x08 date (ms), 0x10 map (64), 0x50 map SHA-1 (41), 0x79 game mode,
    // 0x7a compression, 0x7b tick interval (f32), 0x7f Steam ID, 0x87 player
    // (32), 0xa7 track type, 0xa8 track number, 0xa9 run time (f64), 0xb1
    // frames; then the stream's counts (stream.rs), 0xc2 the style.
    if b.len() < 0xb5 {
        return Err(bad("too short"));
    }
    if !(1..=2).contains(&b[0x7a]) {
        return Err(bad(&format!("compression {}; only LZMA (1) and Zstandard (2) are read", b[0x7a])));
    }
    let interval = f32::from_le_bytes(b[0x7b..0x7f].try_into().unwrap());
    let run_time = f64::from_le_bytes(b[0xa9..0xb1].try_into().unwrap());
    let ticks = u32_at(0xb1).unwrap() as u64;
    if !(0.001..=0.1).contains(&interval) || ticks == 0 || !(0.0..1e6).contains(&run_time) {
        return Err(bad("its header doesn't add up"));
    }
    Ok(MtvHeader {
        map: text(&b[0x10..0x50]),
        player: text(&b[0x87..0xa7]),
        tickrate: (1.0 / interval as f64).round() as u32,
        run_time,
        ticks,
    })
}

pub fn read(path: &Path) -> Result<MtvHeader> {
    let b = std::fs::read(path).map_err(|e| RenderError::io(Kind::MissingInput, &path.display().to_string(), e))?;
    parse(&b)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first 0xb5 bytes of the bhop_space world record's replay (littlewhite, 45.735 s).
    fn header() -> Vec<u8> {
        let mut b = vec![0u8; 0xb5];
        b[..8].copy_from_slice(b"MMTV\x02\0\0\0");
        b[0x10..0x1a].copy_from_slice(b"bhop_space");
        b[0x79..0x7f].copy_from_slice(&[0x02, 0x01, 0x0a, 0xd7, 0x23, 0x3c]);
        b[0x87..0x92].copy_from_slice(b"littlewhite");
        b[0xa7..0xb5].copy_from_slice(&[0, 1, 0, 0, 0x4e, 0x72, 0x14, 0xde, 0x46, 0x40, 0x79, 0x12, 0, 0]);
        b
    }

    #[test]
    fn reads_the_header() {
        let h = parse(&header()).unwrap();
        assert_eq!(h.map, "bhop_space");
        assert_eq!(h.player, "littlewhite");
        assert_eq!(h.tickrate, 100);
        assert_eq!(h.ticks, 4729);
        assert!((h.run_time - 45.735).abs() < 1e-5, "{}", h.run_time);
    }

    #[test]
    fn refuses_other_files() {
        assert!(parse(b"HL2DEMO\0").is_err());
        let mut b = header();
        b[4] = 3;
        assert!(parse(&b).unwrap_err().message.contains("format 3"));
        assert!(parse(&header()[..0x90]).is_err());
    }
}
