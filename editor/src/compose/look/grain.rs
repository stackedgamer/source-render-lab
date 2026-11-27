// Film grain (look/mod.rs): fine moving noise in the brightness, from a hash
// of each speck's place and the frame's time, so every frame differs and every
// export of a frame is the same.

use super::super::bands::in_bands;
use super::super::sample::{whole, Sample};
use super::soft::{Small, Up};
use super::{add, luma};

/// A well-mixed number for a speck at (x, y) in frame `seed`.
fn hash(x: u32, y: u32, seed: u32) -> u32 {
    let mut h = x.wrapping_mul(0x8da6_b343) ^ y.wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

/// -1 to 1, most often near 0 (two even draws added: closer to film's grain than one).
fn speck(x: u32, y: u32, seed: u32) -> f32 {
    let h = hash(x, y, seed);
    ((h & 0xffff) as f32 + (h >> 16) as f32) / 65535.0 - 1.0
}

/// Grain, worked out for a w × h picture and a frame.
pub struct Grain {
    pub seed: u32,
    /// Bigger specks: noise on a coarser grid of this many points, read
    /// smoothly between them (as `Up`). None: a speck per pixel.
    pub grid: Option<(usize, usize)>,
    /// How strong by brightness (0-255): less in black and white.
    pub weight: [f32; 256],
}

impl Grain {
    /// `strength` 1 is up to ±22 levels in the middle tones (less in black
    /// and white), `size` 0-1 its specks from 1 to 3.5 pixels of a 1080-high
    /// picture (the same share of any picture: specks smaller than a pixel
    /// are averaged, so weaker). `seed`: the frame.
    pub fn of(w: usize, h: usize, strength: f32, size: f32, seed: u64) -> Grain {
        let cell = (1.0 + 2.5 * size) * h as f32 / 1080.0;
        let mut amp = strength * 22.0 * cell.min(1.0);
        // Reading between grid points averages a little, so a little stronger to make up.
        let grid = (cell > 1.0).then(|| {
            amp *= 1.0 + 0.4 * (cell - 1.0).min(1.0);
            ((w as f32 / cell).ceil() as usize + 1, (h as f32 / cell).ceil() as usize + 1)
        });
        let weight = std::array::from_fn(|l| {
            let l = l as f32 / 255.0;
            amp * (0.4 + 2.4 * l * (1.0 - l))
        });
        Grain { seed: (seed ^ (seed >> 32)) as u32, grid, weight }
    }
}

/// Adds grain to a w × h picture.
pub(super) fn grain<S: Sample>(rgba: &mut [S], w: usize, h: usize, g: &Grain) {
    let seed = g.seed;
    let grid = g.grid.map(|(gw, gh)| {
        let mut v = vec![0f32; gw * gh];
        in_bands(&mut v, gw, gw * gh > 100_000, |first, band| {
            for (j, row) in band.chunks_mut(gw).enumerate() {
                row.iter_mut().enumerate().for_each(|(x, n)| *n = speck(x as u32, (first + j) as u32, seed));
            }
        });
        Small { w: gw, h: gh, planes: vec![v] }
    });
    let up = grid.as_ref().map(|g| Up::new(g, w, h));
    // The weights are in 8-bit levels.
    let weight: Vec<f32> = g.weight.iter().map(|w| w * (S::MAX as f32 / 255.0)).collect();
    in_bands(rgba, w * 4, rgba.len() > 600_000, |first, band| {
        let mut row = vec![0f32; grid.as_ref().map_or(0, |g| g.w)];
        for (j, line) in band.chunks_mut(w * 4).enumerate() {
            let y = first + j;
            if let Some(up) = &up {
                up.row(0, y, &mut row);
            }
            for (x, p) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let n = match &up {
                    // A hash per pixel (not a generator running along the
                    // row): the graphics card makes the very same specks.
                    None => speck(x as u32, y as u32, seed),
                    Some(up) => up.at(&row, x),
                };
                add(p, whole::<S>(n * weight[(luma(p) >> S::SHIFT) as usize]));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_every_frame_and_repeats_exactly() {
        let (w, h) = (960, 540);
        let grey = [128u8, 128, 128, 255].repeat(w * h);
        let at = |seed, size| {
            let mut p = grey.clone();
            grain(&mut p, w, h, &Grain::of(w, h, 1.0, size, seed));
            p
        };
        assert_eq!(at(7, 0.0), at(7, 0.0), "the same frame: the same grain");
        assert_ne!(at(7, 0.0), at(8, 0.0), "the next frame: other grain");
        for size in [0.0, 1.0] {
            let p = at(3, size);
            let vals: Vec<f32> = p.chunks(4).map(|q| q[0] as f32 - 128.0).collect();
            let mean = vals.iter().sum::<f32>() / vals.len() as f32;
            let sd = (vals.iter().map(|v| v * v).sum::<f32>() / vals.len() as f32).sqrt();
            assert!(mean.abs() < 0.5, "no brighter or darker on the whole: {mean}");
            assert!(sd > 1.0, "visible: {sd}");
            assert!(p.chunks(4).all(|q| q[0] == q[1] && q[1] == q[2] && q[3] == 255), "grey grain, solid");
        }
    }
}
