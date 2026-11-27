// Pixels: one picture drawn onto another, placed and scaled (straight-line
// blending between neighbouring pixels, halved first when it is drawn much
// smaller, so no pixel is skipped), at an opacity. Premultiplied RGBA; a video
// frame is solid everywhere, a title only where its text is; 8-bit or 16-bit
// values (sample.rs). The taps and the halving are public: the app's graphics
// card drawer uses the same ones.

use super::sample::Sample;

/// A rectangle of pixels in an RGBA buffer `stride` pixels wide.
pub(super) struct Src<'a, S: Sample> {
    pub rgba: &'a [S],
    pub stride: u32,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Where on the picture something is drawn, in pixels (fractions allowed).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    /// In front of what is there.
    Over,
    /// Added to what is there (the clips of one track in a crossfade).
    Add,
}

/// For a pixel along one side of the target: (its index, the two source
/// pixels it falls between, how far towards the second (0-256), how much of
/// it the rectangle covers (0-256)).
pub type Tap = (usize, usize, usize, u32, u32);

/// The taps of the pixels a rectangle from `a0` to `a1` touches, along a side
/// `dst` long, drawing `src` source pixels.
pub fn taps(a0: f64, a1: f64, src: u32, dst: u32) -> Vec<Tap> {
    let scale = src as f64 / (a1 - a0);
    let (lo, hi) = (a0.max(0.0).floor() as i64, a1.min(dst as f64).ceil() as i64);
    let last = (src - 1) as f64;
    (lo..hi)
        .filter_map(|i| {
            let cover = ((i + 1) as f64).min(a1) - (i as f64).max(a0);
            let cover = (cover.clamp(0.0, 1.0) * 256.0).round() as u32;
            let u = (((i as f64 + 0.5) - a0) * scale - 0.5).clamp(0.0, last);
            let i0 = u.floor();
            let f = ((u - i0) * 256.0).round() as u32;
            let i0 = i0 as usize;
            (cover > 0).then_some((i as usize, i0, (i0 + 1).min(src as usize - 1), f, cover))
        })
        .collect()
}

/// How many times a w × h source is halved before it is drawn into `to`:
/// while it is drawn less than half its size both ways.
pub fn halvings(mut w: u32, mut h: u32, to: &Rect) -> u32 {
    let mut n = 0;
    while (to.x1 - to.x0) * 2.0 < w as f64 && (to.y1 - to.y0) * 2.0 < h as f64 && w >= 2 && h >= 2 {
        (w, h, n) = (w / 2, h / 2, n + 1);
    }
    n
}

/// An opacity (0-1) in fixed point, 256 = solid.
pub fn alpha_k(alpha: f32) -> u32 {
    (alpha.clamp(0.0, 1.0) * 256.0).round() as u32
}

/// Half as wide and high: each pixel the average of four.
fn halve<S: Sample>(s: &Src<S>) -> Vec<S> {
    let (w, h) = (s.w / 2, s.h / 2);
    let mut out = vec![S::default(); (w * h * 4) as usize];
    let px = |x: u32, y: u32, c: usize| s.rgba[(((s.y + y) * s.stride + s.x + x) * 4) as usize + c].get();
    for y in 0..h {
        for x in 0..w {
            for c in 0..4 {
                let sum = px(2 * x, 2 * y, c)
                    + px(2 * x + 1, 2 * y, c)
                    + px(2 * x, 2 * y + 1, c)
                    + px(2 * x + 1, 2 * y + 1, c);
                out[((y * w + x) * 4) as usize + c] = S::put((sum + 2) >> 2);
            }
        }
    }
    out
}

/// Draws `src` into the rectangle `to` of `dst` (dw × dh) at `alpha` (0-1).
pub(super) fn draw<S: Sample>(dst: &mut [S], dw: u32, dh: u32, src: &Src<S>, to: Rect, alpha: f32, mode: Mode) {
    if src.w == 0 || src.h == 0 || to.x1 <= to.x0 || to.y1 <= to.y0 || alpha <= 0.0 {
        return;
    }
    if halvings(src.w, src.h, &to) > 0 {
        let half = halve(src);
        let (w, h) = (src.w / 2, src.h / 2);
        return draw(dst, dw, dh, &Src { rgba: &half, stride: w, x: 0, y: 0, w, h }, to, alpha, mode);
    }
    let cols = taps(to.x0, to.x1, src.w, dw);
    let rows = taps(to.y0, to.y1, src.h, dh);
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else { return };
    if cols.is_empty() {
        return;
    }
    let k = alpha_k(alpha);
    let line = dw as usize * 4;
    let band = &mut dst[first.0 * line..(last.0 + 1) * line];
    // Big areas (a zoomed video) in bands on every core.
    let threads = if cols.len() * rows.len() > 150_000 {
        std::thread::available_parallelism().map_or(1, |n| n.get()).min(8)
    } else {
        1
    };
    let per = rows.len().div_ceil(threads);
    let pass = |rows: &[Tap], out: &mut [S]| {
        for (j, &(_, r0, r1, fy, cy)) in rows.iter().enumerate() {
            let row = |r: usize| (src.y as usize + r) * src.stride as usize + src.x as usize;
            let (s0, s1) = (row(r0), row(r1));
            let out = &mut out[j * line..(j + 1) * line];
            for &(x, c0, c1, fx, cx) in &cols {
                let k = (k * cx * cy + (1 << 15)) >> 16;
                if k == 0 {
                    continue;
                }
                let mut v = [0u32; 4];
                for (ch, v) in v.iter_mut().enumerate() {
                    // At 16 bits this reaches 65535 · 65536: still within u32.
                    let px = |at: usize| src.rgba[at * 4 + ch].get();
                    let a = px(s0 + c0) * (256 - fx) + px(s0 + c1) * fx;
                    let b = px(s1 + c0) * (256 - fx) + px(s1 + c1) * fx;
                    *v = (a * (256 - fy) + b * fy + (1 << 15)) >> 16;
                }
                let o = &mut out[x * 4..x * 4 + 4];
                match mode {
                    Mode::Over => {
                        let ka = (v[3] * k + S::MAX / 2) / S::MAX;
                        for ch in 0..4 {
                            o[ch] = S::put(((v[ch] * k + o[ch].get() * (256 - ka) + 128) >> 8).min(S::MAX));
                        }
                    }
                    Mode::Add => {
                        for ch in 0..4 {
                            o[ch] = S::put((o[ch].get() + ((v[ch] * k + 128) >> 8)).min(S::MAX));
                        }
                    }
                }
            }
        }
    };
    if threads == 1 {
        pass(&rows, band);
        return;
    }
    std::thread::scope(|s| {
        for (rows, out) in rows.chunks(per).zip(band.chunks_mut(per * line)) {
            s.spawn(|| pass(rows, out));
        }
    });
}

/// Lays `layer` (premultiplied, the same size) over `dst`.
pub(super) fn over_all<S: Sample>(dst: &mut [S], layer: &[S]) {
    for (o, l) in dst.as_chunks_mut::<4>().0.iter_mut().zip(layer.as_chunks::<4>().0) {
        let keep = 256 - (l[3].get() * 256 + S::MAX / 2) / S::MAX;
        for ch in 0..4 {
            o[ch] = S::put((l[ch].get() + ((o[ch].get() * keep + 128) >> 8)).min(S::MAX));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, v: [u8; 4]) -> Vec<u8> {
        v.iter().copied().cycle().take((w * h * 4) as usize).collect()
    }

    #[test]
    fn placed_scaled_and_faded() {
        let (w, h) = (8, 4);
        let mut dst = solid(w, h, [0, 0, 0, 255]);
        let white = solid(4, 4, [255; 4]);
        let src = Src { rgba: &white, stride: 4, x: 0, y: 0, w: 4, h: 4 };
        // Into the right half, two pixels square: exactly those pixels, nothing else.
        draw(&mut dst, w, h, &src, Rect { x0: 4.0, y0: 0.0, x1: 6.0, y1: 2.0 }, 1.0, Mode::Over);
        let px = |d: &[u8], x: u32, y: u32| d[((y * w + x) * 4) as usize];
        assert_eq!(
            (px(&dst, 4, 0), px(&dst, 5, 1), px(&dst, 3, 0), px(&dst, 6, 0), px(&dst, 4, 2)),
            (255, 255, 0, 0, 0)
        );
        // Half a pixel's edge covers it half; half opacity is half.
        let mut d = solid(w, h, [0, 0, 0, 255]);
        draw(&mut d, w, h, &src, Rect { x0: 0.5, y0: 0.0, x1: 2.0, y1: 4.0 }, 0.5, Mode::Over);
        assert_eq!((px(&d, 0, 0), px(&d, 1, 0), px(&d, 2, 0)), (64, 128, 0));
        assert!(d.iter().skip(3).step_by(4).all(|&a| a == 255), "the picture stays solid");
        // Off the picture: nothing, no panic.
        draw(&mut d, w, h, &src, Rect { x0: -10.0, y0: -10.0, x1: -1.0, y1: -1.0 }, 1.0, Mode::Over);
    }

    #[test]
    fn crossfade_layers_add_up_then_lay_over() {
        let mut layer = vec![0u8; 4 * 4];
        let a = solid(2, 2, [200, 0, 0, 255]);
        let b = solid(2, 2, [0, 100, 0, 255]);
        let r = Rect { x0: 0.0, y0: 0.0, x1: 2.0, y1: 2.0 };
        draw(&mut layer, 2, 2, &Src { rgba: &a, stride: 2, x: 0, y: 0, w: 2, h: 2 }, r, 0.5, Mode::Add);
        draw(&mut layer, 2, 2, &Src { rgba: &b, stride: 2, x: 0, y: 0, w: 2, h: 2 }, r, 0.5, Mode::Add);
        assert_eq!(&layer[..4], &[100, 50, 0, 255]);
        let mut below = solid(2, 2, [0, 0, 255, 255]);
        over_all(&mut below, &layer);
        assert_eq!(&below[..4], &[100, 50, 0, 255], "a whole layer hides what's below");
    }

    #[test]
    fn sixteen_bits_draw_like_eight() {
        let src8: Vec<u8> = (0..8 * 8).flat_map(|i| [(i * 4) as u8, 255 - (i * 3) as u8, 9, 255]).collect();
        let src16: Vec<u16> = src8.iter().map(|&v| v as u16 * 257).collect();
        let to = Rect { x0: 0.3, y0: 0.6, x1: 5.1, y1: 3.9 };
        let mut d8 = solid(6, 4, [20, 40, 60, 255]);
        let mut d16: Vec<u16> = d8.iter().map(|&v| v as u16 * 257).collect();
        draw(&mut d8, 6, 4, &Src { rgba: &src8, stride: 8, x: 0, y: 0, w: 8, h: 8 }, to, 0.7, Mode::Over);
        draw(&mut d16, 6, 4, &Src { rgba: &src16, stride: 8, x: 0, y: 0, w: 8, h: 8 }, to, 0.7, Mode::Over);
        assert!(d8.iter().zip(&d16).all(|(&a, &b)| (a as f32 - b as f32 / 257.0).abs() <= 1.0));
        assert!(d16.iter().skip(3).step_by(4).all(|&a| a == 65535), "solid");
    }

    #[test]
    fn much_smaller_averages_every_pixel() {
        // Stripes one pixel wide drawn a quarter as wide: grey, not stripes.
        let stripes: Vec<u8> = (0..16 * 16).flat_map(|i| if i % 2 == 0 { [255; 4] } else { [0, 0, 0, 255] }).collect();
        let mut d = solid(4, 4, [0, 0, 0, 255]);
        let src = Src { rgba: &stripes, stride: 16, x: 0, y: 0, w: 16, h: 16 };
        draw(&mut d, 4, 4, &src, Rect { x0: 0.0, y0: 0.0, x1: 4.0, y1: 4.0 }, 1.0, Mode::Over);
        assert!(d.chunks(4).all(|p| (120..=135).contains(&p[0])), "{:?}", &d[..16]);
    }
}
