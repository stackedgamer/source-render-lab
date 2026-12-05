// Where the sky is open (docs/weather.md): the runner's file for this map (`SRL_CAPTURE_OPEN_SKY`), read once, for depth.wgsl to tell sheltered surfaces from open ones.

use std::sync::LazyLock;

/// The grid as the shader reads it: the first cell's corner, the cell's side,
/// columns and rows, and the heights two to a word (the first in the low half;
/// i16::MIN where the sky is open), then the leaf band per two by two cells a
/// word (bottom in the low half, top in the high; i16::MIN both where none),
/// then the map's highest surface per cell, packed as the heights, then the
/// top surface per cell a word (the runner's `raster::pack_plane`).
pub(crate) struct OpenSky {
    pub x0: f32,
    pub y0: f32,
    pub cell: f32,
    pub w: u32,
    pub h: u32,
    pub words: Vec<u32>,
}

const MAGIC: &[u8; 8] = b"SRLOPEN4";
/// The runner's header (runner/src/weather/open_sky/file.rs): the magic, the map
/// file's size and time, x0, y0, cell, columns, rows; the heights, the leaf band, the tops, the planes.
const HEADER: usize = 44;
/// A map bigger than this many cells is a broken file, not a map.
const MOST_CELLS: u64 = 64 << 20;

/// i16s two to a word; an odd last one alone, its open half never read.
fn halves(data: &[u8]) -> Vec<u32> {
    let mut words: Vec<u32> = data.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect();
    if data.len() % 4 == 2 {
        let last = u16::from_le_bytes([data[data.len() - 2], data[data.len() - 1]]) as u32;
        words.push(last | 0x8000_0000);
    }
    words
}

fn parse(b: &[u8]) -> Option<OpenSky> {
    let word = |o: usize| b.get(o..o + 4).map(|x| <[u8; 4]>::try_from(x).unwrap());
    if b.get(0..8)? != MAGIC {
        return None;
    }
    let (w, h) = (u32::from_le_bytes(word(36)?), u32::from_le_bytes(word(40)?));
    let cells = w as u64 * h as u64;
    if cells == 0 || cells > MOST_CELLS {
        return None;
    }
    let data = b.get(HEADER..HEADER + 2 * cells as usize)?;
    let bands = w.div_ceil(2) as usize * h.div_ceil(2) as usize;
    let band = b.get(HEADER + 2 * cells as usize..HEADER + 2 * cells as usize + 4 * bands)?;
    let top = HEADER + 2 * cells as usize + 4 * bands;
    let tops = b.get(top..top + 2 * cells as usize)?;
    let planes = b.get(top + 2 * cells as usize..top + 6 * cells as usize)?;
    let mut words = halves(data);
    // The shader finds the band after (cells + 1) / 2 words, the tops after
    // the band, the planes after the tops.
    words.extend(band.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)));
    words.extend(halves(tops));
    words.extend(planes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)));
    let (x0, y0, cell) = (f32::from_le_bytes(word(24)?), f32::from_le_bytes(word(28)?), f32::from_le_bytes(word(32)?));
    (x0.is_finite() && y0.is_finite() && cell > 0.0).then_some(OpenSky { x0, y0, cell, w, h, words })
}

/// The map's grid, None without the variable or with a file that can't be read
/// (then the weather has nothing to go by and stays off).
pub(crate) static OPEN_SKY: LazyLock<Option<OpenSky>> = LazyLock::new(|| {
    let path = std::env::var("SRL_CAPTURE_OPEN_SKY").ok().filter(|p| !p.is_empty())?;
    let sky = std::fs::read(&path).ok().and_then(|b| parse(&b));
    match &sky {
        Some(s) => log!("open sky: {}x{} cells of {} units from {path}", s.w, s.h, s.cell),
        None => log!("open sky: {path} can't be read; no weather"),
    }
    sky
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_pack_two_to_a_word_and_an_odd_last_one_alone() {
        let mut b = MAGIC.to_vec();
        b.extend_from_slice(&[0; 16]);
        for f in [1.0f32, 2.0, 4.0] {
            b.extend_from_slice(&f.to_le_bytes());
        }
        b.extend_from_slice(&3u32.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes());
        // Three heights, two bands (one with leaves from 20 to 90), three tops.
        for v in [100i16, i16::MIN, -5, 20, 90, i16::MIN, i16::MIN, 110, 0, -5] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        // Three planes.
        for v in [7u32, 8, 9] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        let s = parse(&b).unwrap();
        assert_eq!((s.w, s.h, s.cell), (3, 1, 4.0));
        assert_eq!(s.words[0], 100 | (0x8000 << 16));
        assert_eq!(s.words[1] & 0xffff, (-5i16) as u16 as u32);
        assert_eq!(s.words[2], 20 | (90 << 16));
        assert_eq!(s.words[4], 110);
        assert_eq!(s.words[5] & 0xffff, (-5i16) as u16 as u32);
        assert_eq!(&s.words[6..], &[7, 8, 9]);
        assert_eq!(s.words.len(), 9);
        assert!(parse(&b[..b.len() - 1]).is_none());
    }
}
