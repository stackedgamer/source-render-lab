// A Momentum replay's packed stream: its entity classes, templates, seek points and where tick 0's frame starts.
//
// Layout: docs/momentum-mtv.md. Counts come from the file's header
// (0xb5), the rest from the LZMA-packed stream after the run's stats.

use super::props::{width, Width};
use crate::demo::bits::Bits;
use std::collections::HashMap;

/// A recorded entity class: its name and the properties it records, in
/// index order, with each one's size (`None`: not known).
pub struct Class {
    pub name: String,
    pub props: Vec<String>,
    pub sizes: Vec<Option<Width>>,
}

/// A seek point: a keyframe of the entities as of `tick`, and the frame
/// that follows it (`frame_tick`'s: the next tick's, or tick 0's for the first).
pub struct Seek {
    pub tick: usize,
    pub keyframe: usize,
    pub frame_tick: usize,
    pub frame: usize,
}

/// An entity template: its class id and where its data lies, in bits of
/// `Stream::data` (the same encoding as a frame's entity data).
pub struct Template {
    pub class: u64,
    pub data: std::ops::Range<usize>,
}

pub struct Stream {
    pub data: Vec<u8>,
    pub classes: HashMap<u64, Class>,
    /// Entities are created from templates, by number.
    pub templates: HashMap<u64, Template>,
    pub seeks: Vec<Seek>,
    /// The bits of a property's number in entity data (the header's propBits).
    pub prop_bits: u32,
}

/// The header's counts: seek points, templates, classes, temp entity
/// classes, sounds, then the bits of a property's number.
const COUNTS: usize = 0xb5;

pub fn open(file: &[u8]) -> Result<Stream, String> {
    let counts = file.get(COUNTS..COUNTS + 12).ok_or("the header is cut short")?;
    let word = |i: usize| u32::from_le_bytes(counts[i..i + 4].try_into().unwrap()) as usize;
    let (seeks, templates, classes, temp_entities, sounds) =
        (word(0), word(4), counts[8] as usize, counts[9] as usize, counts[10] as usize);
    let prop_bits = counts[11] as u32;
    if !(1..=8).contains(&prop_bits) {
        return Err(format!("property numbers of {prop_bits} bits"));
    }
    let data = unpack(file)?;
    let mut r = Reader { d: &data, at: 0 };
    // u16 n, the tickrate, then the run's events; the classes follow at 7n - 4.
    r.at = (7 * r.u16()? as usize).checked_sub(4).ok_or("no run events")?;
    let mut class_table = HashMap::new();
    for _ in 0..classes {
        let id = r.u8()? as u64;
        let name = r.text()?;
        let props: Vec<String> = (0..r.u8()?).map(|_| r.text()).collect::<Result<_, _>>()?;
        let sizes = props.iter().map(|p| width(&name, p)).collect();
        class_table.insert(id, Class { name, props, sizes });
    }
    for _ in 0..temp_entities {
        r.u8()?;
        r.text()?;
    }
    for _ in 0..sounds {
        r.text()?;
    }
    let size = r.u32()? as usize;
    let end = r.at + size;
    let mut template_table = HashMap::new();
    for _ in 0..templates {
        // u32, the template's number, its class, its data's length in bits, the data.
        let mut b = Bits::new(&data);
        b.pos = (r.at + 4) * 8;
        let number = b.varint32();
        let class = ubv(&mut b);
        let bits = b.bits(16) as usize;
        template_table.insert(number, Template { class, data: b.pos..b.pos + bits });
        r.at = (b.pos + bits).div_ceil(8);
    }
    if r.at != end {
        return Err(format!("the templates end at byte {}, not {end}", r.at));
    }
    let mut points = vec![];
    for _ in 0..seeks {
        let (tick, keyframe, frame) = (r.u32()? as usize, r.u32()? as usize, r.u32()? as usize);
        let frame_tick = if points.is_empty() { tick } else { tick + 1 };
        points.push(Seek { tick, keyframe, frame_tick, frame });
    }
    // Then the keyframes and the frames, each section with its length first.
    let keyframes = r.at + 4;
    let frames = keyframes + r.u32()? as usize + 4;
    r.at = frames - 4;
    if frames + r.u32()? as usize != data.len() {
        return Err("the frames don't end with the stream".into());
    }
    for s in &mut points {
        s.keyframe += keyframes;
        s.frame += frames;
    }
    if points.first().is_none_or(|s| s.tick != 0) {
        return Err("no seek point at tick 0".into());
    }
    let mut s = Stream { data, classes: class_table, templates: template_table, seeks: points, prop_bits };
    super::decode::learn_sizes(&mut s);
    Ok(s)
}

impl Stream {
    /// The entities a seek point's keyframe creates: entity -> class id.
    pub fn entities(&self, seek: &Seek) -> Result<HashMap<u64, u64>, String> {
        let mut b = Bits::new(&self.data);
        b.pos = seek.keyframe * 8;
        b.bit();
        if !b.bit() {
            return Err(format!("the keyframe at tick {} creates nothing", seek.tick));
        }
        let mut out = HashMap::new();
        for _ in 0..count(&mut b)? {
            let (template, entity, _serial) = (b.varint32(), b.varint32(), b.varint32());
            out.insert(entity, self.class_of(template)?);
        }
        Ok(out)
    }

    pub fn class_of(&self, template: u64) -> Result<u64, String> {
        self.templates.get(&template).map(|t| t.class).ok_or(format!("template {template}"))
    }
}

/// Valve's newer UBitVar: 6 bits, the top two of which add 0, 4, 8 or 28 more.
pub fn ubv(b: &mut Bits) -> u64 {
    let r = b.bits(6);
    let extra = [0, 4, 8, 28][(r >> 4) as usize];
    (r & 15) | (b.bits(extra) << 4)
}

/// More than this of anything in one list: not a frame. Source's entity
/// limit: bhop_recharge changes 295 entities in one tick; the longest
/// property list is the player's full data, up to 114 entries.
const MOST: u64 = 2048;

pub fn count(b: &mut Bits) -> Result<u64, String> {
    match ubv(b) {
        n if n <= MOST => Ok(n),
        n => Err(format!("a count of {n}")),
    }
}

/// The packed block after the header and the run's stats (a u32 length,
/// then the stats): LZMA (header compression 1) or a Zstandard frame (2).
fn unpack(bytes: &[u8]) -> Result<Vec<u8>, String> {
    // Format 1's header lacks the last byte (the style).
    let from = if bytes.get(4) == Some(&1) { STATS - 1 } else { STATS };
    let stats = bytes.get(from..from + 4).ok_or("cut short")?;
    let at = from + 4 + u32::from_le_bytes(stats.try_into().unwrap()) as usize;
    let packed = bytes.get(at..).ok_or("no packed frames")?;
    match bytes.get(COMPRESSION) {
        Some(1) => unpack_lzma(packed),
        Some(2) => {
            let mut out = vec![];
            let mut d =
                ruzstd::decoding::StreamingDecoder::new(packed).map_err(|e| format!("unpacking the frames: {e}"))?;
            std::io::Read::read_to_end(&mut d, &mut out).map_err(|e| format!("unpacking the frames: {e}"))?;
            Ok(out)
        }
        c => Err(format!("frames packed in a way not read (compression {c:?})")),
    }
}

/// Where the header says how the frames are packed, and where the run's stats begin.
const COMPRESSION: usize = 0x7a;
const STATS: usize = 0xc3;

/// `LZMA`, u32 unpacked size, u32 packed size, 5 property bytes, the raw data.
fn unpack_lzma(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if !bytes.starts_with(b"LZMA") {
        return Err("no packed frames".into());
    }
    let at = 0;
    let word = |i: usize| bytes.get(i..i + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    let (Some(size), Some(packed)) = (word(at + 4), word(at + 8)) else { return Err("cut short".into()) };
    let data = bytes.get(at + 12..at + 17 + packed as usize).ok_or("the packed frames are cut short")?;
    // As an LZMA "alone" stream: the 5 property bytes, the unpacked size, the data.
    let mut alone = Vec::with_capacity(data.len() + 8);
    alone.extend_from_slice(&data[..5]);
    alone.extend_from_slice(&(size as u64).to_le_bytes());
    alone.extend_from_slice(&data[5..]);
    let mut out = Vec::with_capacity(size as usize);
    lzma_rs::lzma_decompress(&mut &alone[..], &mut out).map_err(|e| format!("unpacking the frames: {e}"))?;
    Ok(out)
}

/// Byte-wise reads with bounds checks.
struct Reader<'a> {
    d: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let s = self.d.get(self.at..self.at + n).ok_or("the stream is cut short")?;
        self.at += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn text(&mut self) -> Result<String, String> {
        let end = self.d[self.at..].iter().position(|&c| c == 0).ok_or("an unterminated name")?;
        let s = String::from_utf8_lossy(&self.d[self.at..self.at + end]).into_owned();
        self.at += end + 1;
        Ok(s)
    }
}
