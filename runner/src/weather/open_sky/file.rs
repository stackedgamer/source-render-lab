// The open-sky file (data/maps/<map>.open-sky): its bytes, read back, and whether the cached one fits the map file.

use super::{band_size, OpenSky};
use std::path::Path;
use std::time::UNIX_EPOCH;

const MAGIC: &[u8; 8] = b"SRLOPEN4";
/// The file: the magic, the map file's size and modified time (seconds), then
/// x and y of the first cell's corner, the cell's side (f32), columns and rows
/// (u32), then a height per cell (i16, rows of increasing y), then the leaf
/// band per two by two cells (`leaves`: bottom, top, i16), then the top per
/// cell (`tops`, i16), then the top surface per cell (`planes`, u32 as
/// `raster::pack_plane`), all little-endian.
pub const HEADER: usize = 44;

/// The file's length for `w` by `h` cells.
fn length(w: u32, h: u32) -> u64 {
    let (bw, bh) = band_size(w, h);
    HEADER as u64 + 8 * w as u64 * h as u64 + 4 * bw as u64 * bh as u64
}

impl OpenSky {
    pub(super) fn to_bytes(&self, key: (u64, u64)) -> Vec<u8> {
        let mut b = Vec::with_capacity(length(self.w, self.h) as usize);
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&key.0.to_le_bytes());
        b.extend_from_slice(&key.1.to_le_bytes());
        for f in [self.x0, self.y0, self.cell] {
            b.extend_from_slice(&f.to_le_bytes());
        }
        b.extend_from_slice(&self.w.to_le_bytes());
        b.extend_from_slice(&self.h.to_le_bytes());
        for v in self.heights.iter().chain(self.leaves.iter().flatten()).chain(self.tops.iter()) {
            b.extend_from_slice(&v.to_le_bytes());
        }
        for v in &self.planes {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b
    }

    /// A file as made, whichever map file it was made from.
    pub fn read(path: &Path) -> Option<OpenSky> {
        let b = std::fs::read(path).ok()?;
        let long = |o: usize| b.get(o..o + 8).map(|x| u64::from_le_bytes(x.try_into().unwrap()));
        OpenSky::from_bytes(&b, (long(8)?, long(16)?))
    }

    /// The file's contents, if they are whole and made from this map file.
    pub(super) fn from_bytes(b: &[u8], key: (u64, u64)) -> Option<OpenSky> {
        let word = |o: usize| b.get(o..o + 4).map(|x| <[u8; 4]>::try_from(x).unwrap());
        let long = |o: usize| b.get(o..o + 8).map(|x| u64::from_le_bytes(x.try_into().unwrap()));
        if b.get(0..8)? != MAGIC || (long(8)?, long(16)?) != key {
            return None;
        }
        let (w, h) = (u32::from_le_bytes(word(36)?), u32::from_le_bytes(word(40)?));
        let cells = w as usize * h as usize;
        let (bw, bh) = band_size(w, h);
        let data = b.get(HEADER..HEADER + 2 * cells)?;
        let band = b.get(HEADER + 2 * cells..HEADER + 2 * cells + 4 * (bw * bh) as usize)?;
        let top = HEADER + 2 * cells + 4 * (bw * bh) as usize;
        let tops = b.get(top..top + 2 * cells)?;
        let planes = b.get(top + 2 * cells..top + 6 * cells)?;
        let i16s = |d: &[u8]| d.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c)).collect::<Vec<i16>>();
        Some(OpenSky {
            x0: f32::from_le_bytes(word(24)?),
            y0: f32::from_le_bytes(word(28)?),
            cell: f32::from_le_bytes(word(32)?),
            w,
            h,
            heights: i16s(data),
            leaves: i16s(band).as_chunks::<2>().0.to_vec(),
            tops: i16s(tops),
            planes: planes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect(),
        })
    }
}

/// The map file's size and modified time: a changed map is made again.
pub(super) fn key(bsp: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(bsp).ok()?;
    Some((m.len(), m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs()))
}

/// Whether the file at `path` was made from this map file and is whole, by its
/// header and length (the viewfinder asks again at every change of the look).
pub(super) fn cached(path: &Path, key: (u64, u64)) -> bool {
    use std::io::Read;
    let mut head = [0u8; HEADER];
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let len = f.metadata().map_or(0, |m| m.len());
    if f.read_exact(&mut head).is_err() {
        return false;
    }
    let long = |o: usize| u64::from_le_bytes(head[o..o + 8].try_into().unwrap());
    let word = |o: usize| u32::from_le_bytes(head[o..o + 4].try_into().unwrap());
    &head[0..8] == MAGIC && (long(8), long(16)) == key && len == length(word(36), word(40))
}
