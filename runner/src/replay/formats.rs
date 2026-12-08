// shavit's replay formats before 12 (text 2015, {V2} 2016, FINAL 1-11 from 2017) and btimes', read as shavit's own loader reads them (bhoptimer, include/shavit/replay-file.inc); KSF's in `ksf.rs`.

/// btimes marks the timer's start and stop with this button (shavit's reading of it).
const IN_BULLRUSH: u32 = 1 << 22;
/// shavit's own floor: fewer frames than this isn't a run.
const FEWEST_FRAMES: usize = 11;
/// SourceMod's PLATFORM_MAX_PATH, which bounds the map name.
const MAX_MAP_LEN: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Text,
    V2,
    Btimes,
    Final(u32),
    Ksf,
}

impl Format {
    /// What it is and what wrote it, for people.
    pub fn describe(self) -> String {
        match self {
            Format::Text => "shavit's text format (2015-2016)".into(),
            Format::V2 => "shavit's {V2} format (2016-2017)".into(),
            Format::Btimes => "a btimes replay".into(),
            Format::Ksf => "a KSF surf replay".into(),
            Format::Final(v) => format!("format {v} ({})", made_by(v)),
        }
    }

    /// Whether its frames hold the ground flag (from format 2).
    pub fn has_flags(self) -> bool {
        matches!(self, Format::Final(v) if v >= 2)
    }
}

/// Which shavit wrote a format (from bhoptimer's history; 5-7 and 10-11 were never in a release).
fn made_by(v: u32) -> &'static str {
    match v {
        1 => "shavit, 2017",
        2 => "shavit 2.0, 2018-2019",
        3 => "shavit 2.x, 2019",
        4 => "shavit 2.x, 2019-2021",
        5..=7 => "a shavit development build, July 2021",
        8 => "shavit 3.0, 2021",
        9 => "shavit 3.1 to 4.0.1, 2022-2026",
        10 | 11 => "a shavit development build, 2026",
        _ => "shavit 4.0.2 or later",
    }
}

/// One tick as format 12 holds it: position x3, angles x2, buttons, flags, move type, mouse, keys.
pub type Cells = [u32; 10];

/// What an older file holds; None and zeros where its format has no room.
#[derive(Clone, Debug)]
pub struct Old {
    pub format: Format,
    pub map: Option<String>,
    pub style: u8,
    pub track: u8,
    pub pre: u32,
    pub run: u32,
    pub post: u32,
    /// The run's time in seconds.
    pub time: Option<f32>,
    pub account: u32,
    pub tickrate: Option<f32>,
    /// How the tickrate was found, where the file doesn't store it.
    pub tickrate_from: Option<&'static str>,
    pub zone_offsets: [f32; 2],
    pub written: u32,
    pub frames: Vec<Cells>,
}

impl Old {
    pub(crate) fn new(format: Format, frames: Vec<Cells>) -> Old {
        let run = frames.len() as u32;
        Old {
            format,
            map: None,
            style: 0,
            track: 0,
            pre: 0,
            run,
            post: 0,
            time: None,
            account: 0,
            tickrate: None,
            tickrate_from: None,
            zone_offsets: [0.0; 2],
            written: 0,
            frames,
        }
    }
}

/// Little-endian fields off the front.
struct Reader<'a> {
    b: &'a [u8],
}

impl Reader<'_> {
    fn word(&mut self) -> Result<[u8; 4], String> {
        let (w, rest) = self.b.split_first_chunk::<4>().ok_or("the header is cut short")?;
        self.b = rest;
        Ok(*w)
    }
    fn u8(&mut self) -> Result<u8, String> {
        let (&x, rest) = self.b.split_first().ok_or("the header is cut short")?;
        self.b = rest;
        Ok(x)
    }
    fn i32(&mut self) -> Result<i32, String> {
        self.word().map(i32::from_le_bytes)
    }
    fn f32(&mut self) -> Result<f32, String> {
        self.word().map(f32::from_le_bytes)
    }
    fn text(&mut self, max: usize) -> Result<String, String> {
        let end = self.b.iter().take(max + 1).position(|&c| c == 0).ok_or("a text field is missing its end")?;
        let s = String::from_utf8_lossy(&self.b[..end]).into_owned();
        self.b = &self.b[end + 1..];
        Ok(s)
    }
    /// Up to `n` frames of `cells` cells each, as format 12's ten (the rest zero).
    fn frames(&mut self, n: usize, cells: usize) -> Vec<Cells> {
        self.b
            .chunks_exact(cells * 4)
            .take(n)
            .map(|c| {
                let mut f = [0; 10];
                let (words, _) = c.as_chunks::<4>();
                for (k, w) in words.iter().enumerate() {
                    f[k] = u32::from_le_bytes(*w);
                }
                f
            })
            .collect()
    }
}

/// Any shavit, btimes or KSF replay but format 12 (`file.rs` reads that).
pub fn parse(b: &[u8]) -> Result<Old, String> {
    // shavit reads the first line (up to 64 bytes) as "<number>:<format>".
    if let Some(end) = b.iter().take(64).position(|&c| c == b'\n') {
        let line = String::from_utf8_lossy(&b[..end]);
        if let Some((n, kind)) = line.trim().split_once(':') {
            let number = || n.parse::<i64>().map_err(|_| format!("its first line starts with {n:?}, not a number"));
            match kind {
                "{SHAVITREPLAYFORMAT}{FINAL}" => return final_format(number()?, &b[end + 1..]),
                "{SHAVITREPLAYFORMAT}{V2}" => return v2(number()?, &b[end + 1..]),
                _ => {}
            }
        }
    }
    // KSF's before btimes': its header could pass for btimes'.
    if let Some(ksf) = crate::replay::ksf::parse(b) {
        return ksf.and_then(enough);
    }
    let old = match btimes(b) {
        Some(old) => old,
        None => text(b).ok_or("not a shavit, btimes or KSF replay")?,
    };
    enough(old)
}

fn enough(old: Old) -> Result<Old, String> {
    if old.frames.len() < FEWEST_FRAMES {
        return Err(format!("{} with {} frames, too short to be a run", old.format.describe(), old.frames.len()));
    }
    Ok(old)
}

/// "{FINAL}" formats 1-12; what each added is in shavit's replay-file.inc.
fn final_format(v: i64, rest: &[u8]) -> Result<Old, String> {
    let v = match u32::try_from(v) {
        Ok(v @ 1..=12) => v,
        _ => return Err(format!("format {v}, newer than this app reads (it reads up to 12)")),
    };
    let mut r = Reader { b: rest };
    let (mut map, mut style, mut track, mut pre) = (None, 0, 0, 0);
    if v >= 3 {
        map = Some(r.text(MAX_MAP_LEN)?).filter(|m| !m.is_empty());
        style = r.u8()?;
        track = r.u8()?;
        // Negative in some files from when shavit allowed it; shavit reads 0.
        pre = r.i32()?.max(0) as i64;
    }
    let mut count = r.i32()? as i64;
    let time = r.f32()?;
    // Before 7 the count included the frames before the start (and from 5 those after the end).
    if v < 7 {
        count -= pre;
    }
    let account = match v {
        4.. => r.i32()? as u32,
        // "[U:1:<account>]" as text before 4.
        _ => r.text(32)?.trim_start_matches("[U:1:").trim_end_matches(']').parse().unwrap_or(0),
    };
    let (mut post, mut tickrate) = (0, None);
    if v >= 5 {
        post = r.i32()?.max(0) as i64;
        tickrate = Some(r.f32()?);
        if v < 7 {
            count -= post;
        }
    }
    let zone_offsets = if v >= 8 { [r.f32()?, r.f32()?] } else { [0.0; 2] };
    let written = if v >= 12 { r.i32()? as u32 } else { 0 };
    let cells = match v {
        6.. => 10,
        2.. => 8,
        _ => 6,
    };
    if count < 0 {
        return Err(format!("format {v} announcing {count} run frames"));
    }
    let frames = r.frames((pre + count + post) as usize, cells);
    // A file holding fewer frames than it announces loses them from the end.
    let have = frames.len() as i64;
    let run = count.min(have - pre.min(have));
    let mut old = Old::new(Format::Final(v), frames);
    (old.map, old.style, old.track, old.account, old.tickrate, old.zone_offsets, old.written) =
        (map, style, track, account, tickrate, zone_offsets, written);
    old.pre = pre.min(have) as u32;
    old.run = run as u32;
    old.post = (have - old.pre as i64 - run) as u32;
    old.time = Some(time).filter(|t| t.is_finite() && *t > 0.0);
    enough(old)
}

/// "<frames>:{V2}": six cells a frame (position, angles, buttons), nothing else.
fn v2(count: i64, rest: &[u8]) -> Result<Old, String> {
    let count = usize::try_from(count).map_err(|_| format!("{{V2}} announcing {count} frames"))?;
    enough(Old::new(Format::V2, Reader { b: rest }.frames(count, 6)))
}

/// btimes': its player number and the run's time, then six-cell frames; the
/// timer's start and stop are frames holding IN_BULLRUSH. shavit tells it
/// apart by a believable header (a number from 0, a time under 10 hours);
/// here the length has to fit whole frames too, and the positions be places.
fn btimes(b: &[u8]) -> Option<Old> {
    let mut r = Reader { b };
    let (player, time) = (r.i32().ok()?, r.f32().ok()?);
    if player < 0 || !(time > 0.0 && time < 36_000.0) || !r.b.len().is_multiple_of(24) {
        return None;
    }
    let frames = r.frames(usize::MAX, 6);
    let place = |f: &Cells| f[..3].iter().all(|&c| f32::from_bits(c).is_finite() && f32::from_bits(c).abs() < 65_536.0);
    if !frames.iter().all(place) {
        return None;
    }
    // shavit's reading: the first marked frame starts the run, the next ends it.
    let (mut pre, mut post, mut count) = (0, 0, frames.len());
    for (i, f) in frames.iter().enumerate() {
        if f[5] & IN_BULLRUSH != 0 {
            if pre == 0 {
                pre = i;
                count -= i;
            } else if post == 0 {
                post = count + pre - i;
                count -= post;
            }
        }
    }
    let mut old = Old::new(Format::Btimes, frames);
    (old.pre, old.run, old.post, old.time) = (pre as u32, count as u32, post as u32, Some(time));
    Some(old)
}

/// The 2015 text format: a line a tick, "x|y|z|pitch|yaw" and from some point "|buttons".
fn text(b: &[u8]) -> Option<Old> {
    let text = std::str::from_utf8(b).ok()?;
    let mut frames = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let fields: Vec<&str> = line.split('|').collect();
        if !(5..=6).contains(&fields.len()) {
            return None;
        }
        let mut f = [0; 10];
        for k in 0..5 {
            f[k] = fields[k].parse::<f32>().ok().filter(|x| x.is_finite())?.to_bits();
        }
        if let Some(buttons) = fields.get(5) {
            f[5] = buttons.parse::<i32>().ok()? as u32;
        }
        frames.push(f);
    }
    Some(Old::new(Format::Text, frames))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(k: u32, cells: usize) -> Vec<u8> {
        let mut b = Vec::new();
        for c in 0..cells as u32 {
            let v = if c < 5 { (k as f32 + c as f32).to_bits() } else { c * 100 + k };
            b.extend_from_slice(&v.to_le_bytes());
        }
        b
    }

    #[test]
    fn format_4_counts_the_frames_before_the_start_in_its_run() {
        let mut b = b"4:{SHAVITREPLAYFORMAT}{FINAL}\nbhop_a\0\x01\x02".to_vec();
        for w in [5i32, 25] {
            b.extend_from_slice(&w.to_le_bytes()); // pre, count (pre included)
        }
        b.extend_from_slice(&0.2f32.to_le_bytes());
        b.extend_from_slice(&77u32.to_le_bytes());
        for k in 0..25 {
            b.extend(frame(k, 8));
        }
        let old = parse(&b).unwrap();
        assert_eq!((old.map.as_deref(), old.style, old.track), (Some("bhop_a"), 1, 2));
        assert_eq!((old.pre, old.run, old.post, old.account, old.tickrate), (5, 20, 0, 77, None));
        assert_eq!(old.frames.len(), 25);
        assert_eq!(old.frames[3][6], 603); // flags kept, mouse and keys zero
        assert_eq!(old.frames[3][8], 0);
        assert!(old.format.has_flags());
    }

    #[test]
    fn format_1_has_no_map_and_a_text_steam_id() {
        let mut b = b"1:{SHAVITREPLAYFORMAT}{FINAL}\n".to_vec();
        b.extend_from_slice(&12i32.to_le_bytes());
        b.extend_from_slice(&0.12f32.to_le_bytes());
        b.extend_from_slice(b"[U:1:1234]\0");
        for k in 0..12 {
            b.extend(frame(k, 6));
        }
        let old = parse(&b).unwrap();
        assert_eq!((old.map, old.account, old.run), (None, 1234, 12));
        assert_eq!(f32::from_bits(old.frames[11][0]), 11.0);
        assert!(!old.format.has_flags());
    }

    #[test]
    fn format_9_reads_its_zone_offsets_and_ten_cells() {
        let mut b = b"9:{SHAVITREPLAYFORMAT}{FINAL}\nbhop_b\0\0\0".to_vec();
        for w in [2i32, 10, 0, 9, 3] {
            // pre, run, time (bits below), account, post
            b.extend_from_slice(&w.to_le_bytes());
        }
        let time = b.len() - 12;
        b[time..time + 4].copy_from_slice(&0.1f32.to_le_bytes());
        for f in [100.0f32, 0.25, 0.5] {
            b.extend_from_slice(&f.to_le_bytes()); // tickrate, zone offsets
        }
        for k in 0..15 {
            b.extend(frame(k, 10));
        }
        let old = parse(&b).unwrap();
        assert_eq!((old.pre, old.run, old.post, old.tickrate), (2, 10, 3, Some(100.0)));
        assert_eq!((old.zone_offsets, old.time), ([0.25, 0.5], Some(0.1)));
        assert_eq!(old.frames[14][9], 914);
    }

    #[test]
    fn v2_text_and_btimes() {
        let mut b = b"20:{SHAVITREPLAYFORMAT}{V2}\n".to_vec();
        for k in 0..20 {
            b.extend(frame(k, 6));
        }
        assert_eq!(parse(&b).unwrap().run, 20);

        let lines: String = (0..15).map(|k| format!("{k}.5|2|3|4|5|{}\n", k * 2)).collect();
        let old = parse(lines.as_bytes()).unwrap();
        assert_eq!((old.format, old.run, old.frames[3][5]), (Format::Text, 15, 6));
        assert!(parse(b"not|a|replay\n").is_err());

        let mut b = 7i32.to_le_bytes().to_vec();
        b.extend_from_slice(&1.5f32.to_le_bytes());
        for k in 0..30 {
            let mut f = frame(k, 6);
            if k == 4 || k == 24 {
                f[20..24].copy_from_slice(&IN_BULLRUSH.to_le_bytes());
            }
            b.extend(f);
        }
        let old = parse(&b).unwrap();
        assert_eq!((old.format, old.pre, old.run, old.post), (Format::Btimes, 4, 20, 6));
    }

    #[test]
    fn newer_formats_are_refused() {
        let e = parse(b"13:{SHAVITREPLAYFORMAT}{FINAL}\nx\0").unwrap_err();
        assert!(e.contains("newer"), "{e}");
    }
}
