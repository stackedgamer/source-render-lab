// Glow and clarity (look/mod.rs): both work from a small blurred copy of the
// picture, at most 480 wide. Its blur is a share of the picture's width, so
// the viewer, scrubbing and the export look alike, and it costs little. Their
// numbers (`Glow`, `Clarity`) are public for the app's graphics card drawer.

use super::super::bands::in_bands;
use super::super::sample::{whole, Sample};

/// The small copies' widths at most: the glow is soft, clarity needs finer.
const GLOW_SMALL: usize = 320;
const CLARITY_SMALL: usize = 480;

/// A small picture: planes of values, w × h each.
pub(super) struct Small {
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) planes: Vec<Vec<f32>>,
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Rec. 709 brightness of an RGBA pixel, 0-1.
fn luma<S: Sample>(p: &[S; 4]) -> f32 {
    (54 * p[0].get() + 183 * p[1].get() + 19 * p[2].get()) as f32 / (256.0 * S::MAX as f32)
}

/// The size of the small copy of a w × h picture at most `small` wide.
fn small_size(w: usize, h: usize, small: usize) -> (usize, usize) {
    let sw = w.clamp(1, small);
    (sw, ((h * sw) as f64 / w.max(1) as f64).round().clamp(1.0, h.max(1) as f64) as usize)
}

/// `f` of every pixel of a w × h picture, averaged over the areas of a small
/// copy `sw` × `sh` (small pixel x covers columns x·w/sw up to (x+1)·w/sw).
fn shrink<S: Sample, const N: usize>(
    rgba: &[S],
    w: usize,
    h: usize,
    (sw, sh): (usize, usize),
    f: impl Fn(&[S; 4]) -> [f32; N] + Sync,
) -> Small {
    let cols: Vec<(usize, usize)> = (0..sw).map(|x| (x * w / sw, (x + 1) * w / sw)).collect();
    let mut out = vec![0f32; sw * sh * N];
    in_bands(&mut out, sw * N, w * h > 150_000, |first, band| {
        for (j, row) in band.chunks_mut(sw * N).enumerate() {
            let sy = first + j;
            let (y0, y1) = (sy * h / sh, (sy + 1) * h / sh);
            for y in y0..y1 {
                let px = rgba[y * w * 4..(y + 1) * w * 4].as_chunks::<4>().0;
                for (sx, &(x0, x1)) in cols.iter().enumerate() {
                    let acc = &mut row[sx * N..sx * N + N];
                    for p in &px[x0..x1] {
                        let v = f(p);
                        acc.iter_mut().zip(v).for_each(|(a, v)| *a += v);
                    }
                }
            }
            for (sx, &(x0, x1)) in cols.iter().enumerate() {
                let k = 1.0 / ((y1 - y0) * (x1 - x0)).max(1) as f32;
                row[sx * N..sx * N + N].iter_mut().for_each(|a| *a *= k);
            }
        }
    });
    let planes = (0..N).map(|i| out.iter().skip(i).step_by(N).copied().collect()).collect();
    Small { w: sw, h: sh, planes }
}

/// A box blur `r` (fractional) each way along `src` into `dst`, the ends held.
fn box_line(src: &[f32], dst: &mut [f32], r: f32) {
    let n = src.len() as isize;
    let whole = r.floor() as isize;
    let frac = r - whole as f32;
    let at = |i: isize| src[i.clamp(0, n - 1) as usize];
    let norm = 1.0 / (2.0 * whole as f32 + 1.0 + 2.0 * frac);
    let mut sum: f32 = (-whole..=whole).map(at).sum();
    for i in 0..n {
        dst[i as usize] = (sum + frac * (at(i - whole - 1) + at(i + whole + 1))) * norm;
        sum += at(i + whole + 1) - at(i - whole);
    }
}

/// Blurs a w × h plane: `passes` box blurs of radius `r` across and down (three come close to a Gaussian).
fn blur(p: &mut [f32], w: usize, h: usize, r: f32, passes: usize) {
    let mut line = vec![0f32; w];
    let mut copy = vec![0f32; w * h];
    for _ in 0..passes {
        for row in p.chunks_mut(w) {
            box_line(row, &mut line, r);
            row.copy_from_slice(&line);
        }
        copy.copy_from_slice(p);
        box_down(&copy, p, w, h, r);
    }
}

/// `box_line` down every column at once: a running sum of whole rows (so it
/// works along each row's values together, which the processor does fast).
fn box_down(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: f32) {
    let n = h as isize;
    let whole = r.floor() as isize;
    let frac = r - whole as f32;
    let row = |i: isize| &src[i.clamp(0, n - 1) as usize * w..][..w];
    let norm = 1.0 / (2.0 * whole as f32 + 1.0 + 2.0 * frac);
    let mut sum = vec![0f32; w];
    for i in -whole..=whole {
        sum.iter_mut().zip(row(i)).for_each(|(s, v)| *s += v);
    }
    for (i, out) in dst.chunks_mut(w).enumerate() {
        let i = i as isize;
        let (before, after) = (row(i - whole - 1), row(i + whole + 1));
        for x in 0..w {
            out[x] = (sum[x] + frac * (before[x] + after[x])) * norm;
        }
        let gone = row(i - whole);
        for x in 0..w {
            sum[x] += after[x] - gone[x];
        }
    }
}

/// Runs `f` on each plane, all at once.
fn each_plane(planes: &mut [Vec<f32>], f: impl Fn(&mut Vec<f32>) + Sync) {
    std::thread::scope(|s| {
        for p in planes.iter_mut() {
            let f = &f;
            s.spawn(move || f(p));
        }
    });
}

/// Reads a small copy back at full size, a row at a time (bilinear).
pub(super) struct Up<'a> {
    s: &'a Small,
    /// Per full-size column: the small columns either side and how far between.
    xs: Vec<(usize, usize, f32)>,
    h: usize,
}

impl<'a> Up<'a> {
    pub(super) fn new(s: &'a Small, w: usize, h: usize) -> Up<'a> {
        let xs = (0..w).map(|x| Self::between(x, w, s.w)).collect();
        Up { s, xs, h }
    }

    /// Where full-size position `i` of `n` falls among `m` small ones.
    fn between(i: usize, n: usize, m: usize) -> (usize, usize, f32) {
        let f = ((i as f32 + 0.5) * m as f32 / n as f32 - 0.5).clamp(0.0, (m - 1) as f32);
        let lo = f.floor() as usize;
        (lo, (lo + 1).min(m - 1), f - lo as f32)
    }

    /// Plane `k` along full-size row `y`, at the small width, into `out`.
    pub(super) fn row(&self, k: usize, y: usize, out: &mut [f32]) {
        let (y0, y1, t) = Self::between(y, self.h, self.s.h);
        let p = &self.s.planes[k];
        let (a, b) = (&p[y0 * self.s.w..(y0 + 1) * self.s.w], &p[y1 * self.s.w..(y1 + 1) * self.s.w]);
        out.iter_mut().zip(a.iter().zip(b)).for_each(|(o, (a, b))| *o = a + (b - a) * t);
    }

    /// A row from `row` at full-size column `x`.
    pub(super) fn at(&self, row: &[f32], x: usize) -> f32 {
        let (x0, x1, t) = self.xs[x];
        row[x0] + (row[x1] - row[x0]) * t
    }
}

/// A glow, worked out for a w × h picture.
pub struct Glow {
    /// The small copy's size.
    pub small: (usize, usize),
    /// The narrow blur's radius in small pixels (the wide one: three times).
    pub r: f32,
    pub strength: f32,
    /// How much of a pixel glows, by its brightness (0-255).
    pub part: [f32; 256],
}

/// Linear light of each 8-bit value (a 2.2 power).
pub fn linear() -> [f32; 256] {
    std::array::from_fn(|v| (v as f32 / 255.0).powf(2.2))
}

impl Glow {
    /// The bright parts (above `threshold`, 0-1, of white) spill a soft glow,
    /// added in linear light as a screen: `strength` 1 adds three times its
    /// blurred light, `size` 0-1 how far it spreads (two blurs, one three
    /// times the other, as a lens does).
    pub fn of(w: usize, h: usize, strength: f32, threshold: f32, size: f32) -> Glow {
        let knee = 0.08;
        let small = small_size(w, h, GLOW_SMALL);
        Glow {
            small,
            r: (0.004 + 0.03 * size) * small.0 as f32,
            strength,
            part: std::array::from_fn(|l| smoothstep(threshold - knee, threshold + knee, l as f32 / 255.0)),
        }
    }

    /// The glow's value on the small copy from the two blurs: its square root in 0-255.
    pub fn mixed(&self, narrow: f32, wide: f32) -> f32 {
        ((0.6 * narrow + 0.4 * wide) * self.strength * 3.0).min(1.0).sqrt() * 255.0
    }
}

pub(super) fn glow<S: Sample>(rgba: &mut [S], w: usize, h: usize, g: &Glow) {
    let lin = linear();
    let part = &g.part;
    // What glows is blurred: the 8-bit scale is fine for it at any depth.
    let eight = |v: S| (v.get() >> S::SHIFT) as usize;
    let mut s = shrink::<S, 3>(rgba, w, h, g.small, |p| {
        let k = part[(super::luma(p) >> S::SHIFT) as usize];
        if k == 0.0 {
            return [0.0; 3];
        }
        [lin[eight(p[0])] * k, lin[eight(p[1])] * k, lin[eight(p[2])] * k]
    });
    let r = g.r;
    let (sw, sh) = (s.w, s.h);
    each_plane(&mut s.planes, |p| {
        let mut wide = p.clone();
        blur(p, sw, sh, r, 3);
        blur(&mut wide, sw, sh, r * 3.0, 3);
        // The table below takes the glow's square root in 0-255.
        p.iter_mut().zip(wide).for_each(|(a, b)| *a = g.mixed(*a, b));
    });
    // The three planes side by side (r, g, b of each small pixel), read once per pixel.
    let mixed: Vec<f32> = (0..sw * sh).flat_map(|i| [s.planes[0][i], s.planes[1][i], s.planes[2][i]]).collect();
    let mixed = Small { w: sw * 3, h: sh, planes: vec![mixed] };
    let up = Up::new(&mixed, w, h);
    let xs: Vec<_> = (0..w).map(|x| Up::between(x, w, sw)).collect();
    let screen = screen_table();
    let deep = powers();
    in_bands(rgba, w * 4, rgba.len() > 600_000, |first, band| {
        let mut row = vec![0f32; sw * 3];
        for (j, line) in band.chunks_mut(w * 4).enumerate() {
            up.row(0, first + j, &mut row);
            for (x, p) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (x0, x1, t) = xs[x];
                for c in 0..3 {
                    let (a, b) = (row[x0 * 3 + c], row[x1 * 3 + c]);
                    let g = a + (b - a) * t;
                    if g >= 0.5 {
                        p[c] = if S::SHIFT == 0 {
                            S::put(screen[p[c].get() as usize * 256 + (g + 0.5) as usize] as u32)
                        } else {
                            screen_exact(deep, p[c], g)
                        };
                    }
                }
            }
        }
    });
}

/// What value `v` becomes with a glow whose square root is `g` (0-255) laid
/// over it in linear light as a screen: `[v * 256 + g]`. Made once.
pub fn screen_table() -> &'static [u8] {
    static TABLE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        (0..256 * 256)
            .map(|i| {
                let (v, g) = ((i / 256) as f64 / 255.0, (i % 256) as f64 / 255.0);
                let (l, add) = (v.powf(2.2), g * g);
                ((l + add * (1.0 - l)).powf(1.0 / 2.2) * 255.0).round() as u8
            })
            .collect()
    })
}

/// The 2.2 power and its inverse as 4097-point curves, read between their
/// points: a power per value made a 16-bit glow 50 ms a frame slower. The
/// inverse is a curve of the square root (smooth down to black).
struct Powers {
    to_linear: Vec<f32>,
    from_root: Vec<f32>,
}

const POINTS: usize = 4096;

fn powers() -> &'static Powers {
    static P: std::sync::OnceLock<Powers> = std::sync::OnceLock::new();
    P.get_or_init(|| Powers {
        to_linear: (0..=POINTS).map(|k| (k as f32 / POINTS as f32).powf(2.2)).collect(),
        from_root: (0..=POINTS).map(|k| (k as f32 / POINTS as f32).powf(2.0 / 2.2)).collect(),
    })
}

/// `curve` at `x` (0-1), between its points.
fn read(curve: &[f32], x: f32) -> f32 {
    let at = x.clamp(0.0, 1.0) * POINTS as f32;
    let i = (at as usize).min(POINTS - 1);
    curve[i] + (curve[i + 1] - curve[i]) * (at - i as f32)
}

/// `screen_table`'s sum worked out for a 16-bit value.
fn screen_exact<S: Sample>(p: &Powers, v: S, g: f32) -> S {
    let max = S::MAX as f32;
    let add = g * g * (1.0 / (255.0 * 255.0));
    let l = read(&p.to_linear, v.get() as f32 * (1.0 / max));
    let out = read(&p.from_root, (l + add * (1.0 - l)).sqrt());
    S::put((out * max + 0.5).min(max) as u32)
}

/// Clarity, worked out for a w × h picture.
pub struct Clarity {
    /// The small copy's size.
    pub small: (usize, usize),
    /// The blur's radius in small pixels.
    pub r: f32,
    /// How much of the difference from the surroundings is added (below 0: taken away).
    pub k: f32,
}

/// The guided filter's edge: where the surroundings vary less than this (a
/// variance; about 16 levels) the pixel follows their average.
pub const CLARITY_EPS: f32 = 0.004;

impl Clarity {
    /// Local contrast without halos: each pixel's brightness against an
    /// edge-keeping average of its surroundings (a guided filter, from the
    /// small copy: flat or finely textured parts are averaged, strong edges
    /// follow the pixel, so they get no bright or dark rims). `amount` above 0
    /// strengthens the difference (1: two and a half times as much at most),
    /// below 0 softens towards the average (-1: all the way). Brightness only;
    /// colour kept.
    pub fn of(w: usize, h: usize, amount: f32) -> Clarity {
        let small = small_size(w, h, CLARITY_SMALL);
        Clarity { small, r: 0.012 * small.0 as f32, k: if amount > 0.0 { amount * 1.5 } else { amount.max(-1.0) } }
    }
}

pub(super) fn clarity<S: Sample>(rgba: &mut [S], w: usize, h: usize, c: &Clarity) {
    let s = shrink::<S, 2>(rgba, w, h, c.small, |p| {
        let y = luma(p);
        [y, y * y]
    });
    let r = c.r;
    let (sw, sh) = (s.w, s.h);
    let mut stats = s.planes;
    each_plane(&mut stats, |p| blur(p, sw, sh, r, 2));
    let [mean, square] = [&stats[0], &stats[1]];
    // How much a pixel's own value shows through its average (a) and the rest (b).
    let eps = CLARITY_EPS;
    let a: Vec<f32> = mean.iter().zip(square).map(|(m, q)| (q - m * m).max(0.0)).map(|v| v / (v + eps)).collect();
    let b: Vec<f32> = mean.iter().zip(&a).map(|(m, a)| m * (1.0 - a)).collect();
    let mut fit = Small { w: sw, h: sh, planes: vec![a, b] };
    each_plane(&mut fit.planes, |p| blur(p, sw, sh, r, 1));
    let k = c.k;
    let up = Up::new(&fit, w, h);
    in_bands(rgba, w * 4, rgba.len() > 600_000, |first, band| {
        let mut rows = [vec![0f32; fit.w], vec![0f32; fit.w]];
        for (j, line) in band.chunks_mut(w * 4).enumerate() {
            rows.iter_mut().enumerate().for_each(|(i, r)| up.row(i, first + j, r));
            for (x, p) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let y = luma(p);
                let base = up.at(&rows[0], x) * y + up.at(&rows[1], x);
                // Less near black and white, so they don't clip.
                let ends = (2.0 * y - 1.0).powi(4);
                let d = whole::<S>(k * (y - base) * (1.0 - ends) * S::MAX as f32);
                super::add(p, d);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixteen_bit_screen_is_the_powers() {
        let mut worst = 0f32;
        for v in (0..=65535u16).step_by(97) {
            for g in [0.5f32, 3.0, 40.0, 200.0] {
                let l = (v as f32 / 65535.0).powf(2.2);
                let add = (g / 255.0) * (g / 255.0);
                let exact = (l + add * (1.0 - l)).powf(1.0 / 2.2) * 65535.0;
                worst = worst.max((screen_exact(powers(), v, g) as f32 - exact).abs());
            }
        }
        // A 10-bit step is 64.
        assert!(worst < 16.0, "{worst}");
    }

    fn flat(w: usize, h: usize, v: u8) -> Vec<u8> {
        [v, v, v, 255].repeat(w * h)
    }

    #[test]
    fn glow_spills_from_bright_parts_only() {
        // Dark, with a white square in the middle.
        let (w, h) = (200, 100);
        let mut pic = flat(w, h, 40);
        for y in 40..60 {
            for x in 90..110 {
                pic[(y * w + x) * 4..(y * w + x) * 4 + 3].copy_from_slice(&[255; 3]);
            }
        }
        let mut g = pic.clone();
        glow(&mut g, w, h, &Glow::of(w, h, 1.0, 0.7, 0.5));
        let px = |p: &[u8], x: usize, y: usize| p[(y * w + x) * 4];
        assert!(px(&g, 85, 50) > 60, "next to the square it glows: {}", px(&g, 85, 50));
        assert_eq!(px(&g, 2, 2), 40, "far away nothing");
        assert!(g.chunks(4).all(|p| p[3] == 255));
        // Nothing bright enough: nothing changes.
        let mut dim = flat(w, h, 120);
        glow(&mut dim, w, h, &Glow::of(w, h, 1.0, 0.7, 0.5));
        assert_eq!(dim, flat(w, h, 120));
    }

    #[test]
    fn clarity_lifts_texture_but_not_edges() {
        // Left half a fine low texture (100/110 checks), right half a hard
        // step to 220 in the middle of it.
        let (w, h) = (400, 100);
        let mut pic = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let v = if x < 200 {
                    100 + 10 * ((x + y) % 2) as u8
                } else if x < 300 {
                    60
                } else {
                    220
                };
                pic[(y * w + x) * 4..(y * w + x + 1) * 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        let mut c = pic.clone();
        clarity(&mut c, w, h, &Clarity::of(w, h, 1.0));
        let px = |p: &[u8], x: usize| p[(50 * w + x) * 4] as i32;
        let spread = |p: &[u8]| (px(p, 100) - px(p, 101)).abs();
        assert!(spread(&c) > spread(&pic) + 5, "texture stronger: {} from {}", spread(&c), spread(&pic));
        // Near the hard edge, no rim: within a few levels of where they were.
        for x in [290, 295, 305, 310] {
            assert!((px(&c, x) - px(&pic, x)).abs() <= 4, "{x}: {} from {}", px(&c, x), px(&pic, x));
        }
        let mut soft = pic.clone();
        clarity(&mut soft, w, h, &Clarity::of(w, h, -1.0));
        assert!(spread(&soft) < spread(&pic), "softer");
    }
}
