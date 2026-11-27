// A clip's colour (project/colour.rs) applied to its decoded picture, before
// it is placed: everything that works on each channel by itself (temperature,
// contrast, brightness, shadows, highlights, the wheels) as one table per
// channel, then saturation and vibrance about each pixel's brightness, then
// sharpness (each value against its four neighbours). On the values as the
// file has them (not linear light), as a simple editor's sliders work; big
// pictures in bands on every core. The tables are public: the app's graphics
// card drawer uses the very same ones. 16-bit pictures (a 10-bit export) read
// the same curves between 4097 points instead of the 8-bit tables.

use super::bands::in_bands;
use super::sample::{Depth, Sample};
use crate::project::{tint, Colour, Grade, Wheel};

/// A bump over 0-1 that is 0 at both ends and 1 at its top: at a third
/// (`low`, the dark parts) or two thirds (the bright parts).
fn bump(x: f64, low: bool) -> f64 {
    let x = x.clamp(0.0, 1.0);
    if low {
        6.75 * x * (1.0 - x) * (1.0 - x)
    } else {
        6.75 * x * x * (1.0 - x)
    }
}

/// Per channel (red, green, blue): what each value becomes.
pub fn tables(c: &Colour) -> [[u8; 256]; 3] {
    let curve = curves(c);
    std::array::from_fn(|ch| std::array::from_fn(|v| (curve(ch, v as f64 / 255.0) * 255.0).round() as u8))
}

/// Per channel: what a value (0-1) becomes (0-1).
fn curves(c: &Colour) -> impl Fn(usize, f64) -> f64 {
    let f = |g: Grade| c.get(g) as f64 / 100.0;
    let (bright, contrast, temp) = (f(Grade::Brightness), f(Grade::Contrast), f(Grade::Temperature));
    let (shadows, highlights) = (f(Grade::Shadows), f(Grade::Highlights));
    // Contrast: about the middle grey, flat at -100, twice as steep at 100 (three times at 200).
    let slope = 1.0 + contrast;
    // Temperature: red up and blue down (or the other way), up to 15 %.
    let gains = [1.0 + 0.15 * temp, 1.0, 1.0 - 0.15 * temp];
    // Shadows and highlights move their part by up to a quarter of the range
    // the way people mostly want (darks lighter, brights darker) and 14 % the
    // other way: as far as each goes and still keeps darker darker than lighter.
    let reach = |v: f64, strong_up: bool| v * if (v > 0.0) == strong_up { 0.25 } else { 0.14 };
    let (lo, hi) = (reach(shadows, true), reach(highlights, false));
    let [ts, tm, th] = Wheel::ALL.map(|w| tint(c.wheel(w)));
    move |ch, v| {
        let mut x = (v * gains[ch] - 0.5) * slope + 0.5 + bright * 0.25;
        x += lo * bump(x, true) + hi * bump(x, false);
        let mut x = x.clamp(0.0, 1.0);
        // Wheels: shadows tint the darks most (black too), highlights the
        // brights most, midtones bend the middle (a power, ends fixed).
        x += ts[ch] * 0.15 * (1.0 - x);
        x += th[ch] * 0.2 * x;
        x = x.clamp(0.0, 1.0).powf(2f64.powf(-tm[ch] * 0.6));
        x.clamp(0.0, 1.0)
    }
}

/// Saturation and vibrance in fixed point (256 = 1): saturation as a factor
/// (0 grey, 2 doubled); vibrance adds up to as much again on a grey pixel and
/// nothing on a fully saturated one.
fn sat_vib(c: &Colour) -> (i32, i32) {
    let sat = (256.0 * (1.0 + c.get(Grade::Saturation) as f32 / 100.0)).round() as i32;
    let vib = (256.0 * c.get(Grade::Vibrance) as f32 / 100.0).round() as i32;
    (sat, vib)
}

/// Everything but sharpness, worked out: per channel tables, then a factor by
/// a pixel's spread (strongest channel minus weakest, 0-255; fixed point, 256
/// = 1) for saturation and vibrance about its brightness.
pub struct Tone {
    pub tables: [[u8; 256]; 3],
    pub factor: [i32; 256],
    /// Saturation and vibrance leave it: only the tables.
    pub only_tables: bool,
}

impl Tone {
    /// None when it changes nothing.
    pub fn of(c: &Colour) -> Option<Tone> {
        let c = c.with(Grade::Sharpness, 0);
        if c.is_neutral() {
            return None;
        }
        let (sat, vib) = sat_vib(&c);
        let factor = std::array::from_fn(|spread| (sat * (256 + vib * (255 - spread as i32) / 255) + 128) >> 8);
        Some(Tone { tables: tables(&c), factor, only_tables: sat == 256 && vib == 0 })
    }
}

/// Sharpness in fixed point (256 = 1): up to 1.5 sharper, down to -1 (the
/// neighbours' average) softer; 0 none.
pub fn sharpen_k(c: &Colour) -> i32 {
    let amount = c.get(Grade::Sharpness);
    amount * if amount > 0 { 384 } else { 256 } / 100
}

/// Grades `rgba` (opaque pixels, `w` wide) in place: tones and colour, then sharpness.
pub(super) fn grade<S: Sample>(rgba: &mut [S], w: u32, c: &Colour) {
    if let Some(t) = Tone::of(c) {
        match S::depth(rgba) {
            Depth::Eight(px) => tone(px, w as usize, &t),
            Depth::Sixteen(px) => tone16(px, w as usize, c, t.only_tables),
        }
    }
    sharpen(rgba, w as usize, sharpen_k(c));
}

/// Edges crisper (`k` above 0, `sharpen_k`) or softer (below): each channel moved
/// away from (or towards) the average of its four neighbours, up to half
/// again its difference from them; the outermost pixels stay as they are.
fn sharpen<S: Sample>(rgba: &mut [S], w: usize, k: i32) {
    let h = rgba.len() / 4 / w.max(1);
    if k == 0 || w < 3 || h < 3 {
        return;
    }
    let src = rgba.to_vec();
    let line = w * 4;
    in_bands(rgba, line, rgba.len() > 600_000, |first, band| {
        for (j, out) in band.chunks_mut(line).enumerate() {
            let y = first + j;
            if y == 0 || y == h - 1 {
                continue;
            }
            // The rows above, at and below, the same length, so no index needs checking.
            // Alpha goes through too: solid everywhere, it stays 255.
            let (up, cur, down) =
                (&src[(y - 1) * line..y * line], &src[y * line..(y + 1) * line], &src[(y + 1) * line..(y + 2) * line]);
            let out = &mut out[..line];
            for i in 4..line - 4 {
                let c = cur[i].get() as i32;
                let around = (up[i].get() + down[i].get() + cur[i - 4].get() + cur[i + 4].get()) as i32;
                out[i] = S::put((c + ((k * (4 * c - around) + 512) >> 10)).clamp(0, S::MAX as i32) as u32);
            }
        }
    });
}

/// Everything but sharpness. Tables, not arithmetic: measured the fastest
/// here without building for one kind of processor.
fn tone(rgba: &mut [u8], w: usize, tone: &Tone) {
    let (t, factor, only_tables) = (&tone.tables, &tone.factor, tone.only_tables);
    let pass = |px: &mut [u8]| {
        let px = px.as_chunks_mut::<4>().0;
        if only_tables {
            for p in px {
                (p[0], p[1], p[2]) = (t[0][p[0] as usize], t[1][p[1] as usize], t[2][p[2] as usize]);
            }
            return;
        }
        for p in px {
            let (r, g, b) = (t[0][p[0] as usize] as i32, t[1][p[1] as usize] as i32, t[2][p[2] as usize] as i32);
            // Rec. 709 brightness.
            let y = (54 * r + 183 * g + 19 * b + 128) >> 8;
            let k = factor[(r.max(g).max(b) - r.min(g).min(b)) as usize & 255];
            let mix = |v: i32| (y + (((v - y) * k + 128) >> 8)).clamp(0, 255) as u8;
            (p[0], p[1], p[2]) = (mix(r), mix(g), mix(b));
        }
    };
    let big = rgba.len() > 600_000;
    in_bands(rgba, (w * 4).max(4), big, |_, band| pass(band));
}

/// Bits of a 16-bit value between two of the curves' points (4097 of them).
const BETWEEN: u32 = 4;

/// `tone` for 16-bit values: the curves at 4097 points, read between them,
/// and saturation and vibrance worked out per pixel.
fn tone16(rgba: &mut [u16], w: usize, c: &Colour, only_tables: bool) {
    let c = c.with(Grade::Sharpness, 0);
    let curve = curves(&c);
    let n = (65536 >> BETWEEN) + 1;
    let pts: [Vec<i32>; 3] = std::array::from_fn(|ch| {
        (0..n).map(|k| (curve(ch, ((k << BETWEEN) as f64 / 65535.0).min(1.0)) * 65535.0).round() as i32).collect()
    });
    let at = |ch: usize, v: u16| {
        let (i, f) = ((v as u32 >> BETWEEN) as usize, (v as u32 & ((1 << BETWEEN) - 1)) as i32);
        let a = pts[ch][i];
        a + (((pts[ch][i + 1] - a) * f) >> BETWEEN)
    };
    let (sat, vib) = sat_vib(&c);
    let pass = |px: &mut [u16]| {
        for p in px.as_chunks_mut::<4>().0 {
            let (r, g, b) = (at(0, p[0]), at(1, p[1]), at(2, p[2]));
            if only_tables {
                (p[0], p[1], p[2]) = (r as u16, g as u16, b as u16);
                continue;
            }
            let y = (54 * r + 183 * g + 19 * b + 128) >> 8;
            let spread = r.max(g).max(b) - r.min(g).min(b);
            let k = (sat * (256 + vib * (65535 - spread) / 65535) + 128) >> 8;
            let mix = |v: i32| (y + (((v - y) * k + 128) >> 8)).clamp(0, 65535) as u16;
            (p[0], p[1], p[2]) = (mix(r), mix(g), mix(b));
        }
    };
    in_bands(rgba, (w * 4).max(4), rgba.len() > 600_000, |_, band| pass(band));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graded(px: [u8; 3], c: Colour) -> [u8; 3] {
        let mut v = vec![px[0], px[1], px[2], 255];
        grade(&mut v, 1, &c);
        assert_eq!(v[3], 255, "the picture stays solid");
        [v[0], v[1], v[2]]
    }

    #[test]
    fn sixteen_bits_grade_like_eight() {
        let c = Colour::presets()[4].1.with(Grade::Vibrance, 40).with(Grade::Sharpness, 30);
        let eight: Vec<u8> =
            (0..256 * 3).flat_map(|i| [(i % 256) as u8, (i * 7 % 256) as u8, (i / 3) as u8, 255]).collect();
        let deep: Vec<u16> = eight.iter().map(|&v| v as u16 * 257).collect();
        let (mut a, mut b) = (eight.clone(), deep);
        grade(&mut a, 256, &c);
        grade(&mut b, 256, &c);
        let worst = a.iter().zip(&b).map(|(&x, &y)| (x as f32 - y as f32 / 257.0).abs()).fold(0.0, f32::max);
        assert!(worst <= 2.0, "{worst} levels apart (sharpening strengthens the 8-bit rounding)");
        assert!(b.iter().skip(3).step_by(4).all(|&a| a == 65535), "solid");
    }

    #[test]
    fn neutral_changes_nothing() {
        let n = Colour::default();
        for px in [[0, 0, 0], [255, 255, 255], [12, 200, 77], [128, 128, 128]] {
            assert_eq!(graded(px, n), px);
        }
        // Even a picture too big for one band.
        let big: Vec<u8> = (0..2_000_000u32).map(|i| (i * 7 % 256) as u8).collect();
        let mut b = big.clone();
        grade(&mut b, 1000, &n);
        assert_eq!(b, big);
    }

    #[test]
    fn each_slider_does_what_it_says() {
        let n = Colour::default();
        let grey = [100, 100, 100];
        assert!(graded(grey, n.with(Grade::Brightness, 50))[0] > 100);
        assert!(graded(grey, n.with(Grade::Brightness, -50))[0] < 100);
        // Contrast pushes away from the middle; -100 is flat grey.
        assert!(graded([60; 3], n.with(Grade::Contrast, 50))[0] < 60);
        assert!(graded([200; 3], n.with(Grade::Contrast, 50))[0] > 200);
        assert_eq!(graded([30, 220, 90], n.with(Grade::Contrast, -100)), [128; 3]);
        // Saturation -100 is grey (each channel the pixel's brightness); grey stays grey.
        let [r, g, b] = graded([200, 40, 40], n.with(Grade::Saturation, -100));
        assert!(r == g && g == b, "{r} {g} {b}");
        assert_eq!(graded(grey, n.with(Grade::Saturation, 100)), grey);
        // Warmer: more red, less blue.
        let w = graded(grey, n.with(Grade::Temperature, 100));
        assert!(w[0] > 100 && w[2] < 100 && w[1] == 100);
    }

    #[test]
    fn shadows_and_highlights_move_only_their_part() {
        let n = Colour::default();
        let lift = n.with(Grade::Shadows, 100);
        assert_eq!(graded([0; 3], lift), [0; 3], "black stays black");
        assert_eq!(graded([255; 3], lift), [255; 3]);
        assert!(graded([40; 3], lift)[0] > 80, "darks much lighter: {:?}", graded([40; 3], lift));
        assert!(graded([220; 3], lift)[0] < 232, "brights nearly the same");
        let recover = n.with(Grade::Highlights, -100);
        assert!(graded([200; 3], recover)[0] < 160);
        assert!(graded([30; 3], recover)[0] >= 22, "darks nearly the same");
        // Every setting keeps the order of values: darker stays darker.
        for c in [lift, recover, n.with(Grade::Shadows, -100), n.with(Grade::Highlights, 100)] {
            let t = tables(&c);
            assert!(t[1].windows(2).all(|w| w[0] <= w[1]), "{c:?}");
        }
    }

    #[test]
    fn wheels_tint_their_part() {
        let n = Colour::default();
        // Shadows towards red (the top): a dark grey gets redder, white stays.
        let red_darks = n.with_wheel(Wheel::Shadows, 0, 100);
        let d = graded([30; 3], red_darks);
        assert!(d[0] > 40 && d[1] < 30 && d[2] < 30, "{d:?}");
        assert_eq!(graded([255; 3], red_darks)[0], 255);
        // Highlights towards blue (lower right): white-ish gets bluer, black stays.
        let blue_lights = n.with_wheel(Wheel::Highlights, 87, -50);
        let l = graded([200; 3], blue_lights);
        assert!(l[2] > 220 && l[0] < 190, "{l:?}");
        assert_eq!(graded([0; 3], blue_lights), [0; 3]);
        // Midtones: the middle moves, the ends don't.
        let green_mid = n.with_wheel(Wheel::Midtones, -87, -50);
        let m = graded([128; 3], green_mid);
        assert!(m[1] > 140 && m[0] < 128, "{m:?}");
        assert_eq!(graded([0; 3], green_mid), [0; 3]);
        assert_eq!(graded([255; 3], green_mid), [255; 3]);
    }

    #[test]
    fn sharpness_crisps_or_softens_edges_only() {
        // A 5 × 3 picture: dark on the left, light on the right.
        let row = [60u8, 60, 60, 200, 200];
        let pic: Vec<u8> = (0..3).flat_map(|_| row.iter().flat_map(|&v| [v, v, v, 255])).collect();
        let middle = |amount: i32| {
            let mut v = pic.clone();
            grade(&mut v, 5, &Colour::default().with(Grade::Sharpness, amount));
            assert!(v.chunks(4).all(|p| p[3] == 255));
            (v[(5 + 1) * 4], v[(5 + 2) * 4], v[(5 + 3) * 4])
        };
        assert_eq!(middle(0), (60, 60, 200));
        let (flat, dark_edge, light_edge) = middle(100);
        assert_eq!(flat, 60, "flat parts stay");
        assert!(dark_edge < 60 && light_edge > 200, "{dark_edge} {light_edge}");
        let (_, dark_edge, light_edge) = middle(-100);
        assert!(dark_edge > 60 && light_edge < 200, "{dark_edge} {light_edge}");
    }

    #[test]
    fn vibrance_lifts_dull_colours_more_than_strong_ones() {
        let v = Colour::default().with(Grade::Vibrance, 100);
        let spread = |p: [u8; 3]| p.iter().max().unwrap() - p.iter().min().unwrap();
        let (dull, strong) = ([120, 100, 100], [250, 10, 10]);
        let gain = |p| spread(graded(p, v)) as f32 / spread(p) as f32;
        assert!(gain(dull) > 1.8, "{}", gain(dull));
        assert!(gain(strong) < 1.05, "{}", gain(strong));
    }
}

#[cfg(test)]
mod speed {
    /// `cargo test -p editor --release time_1080p -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn time_1080p() {
        let c = crate::project::Colour::presets()[4].1.with(crate::project::Grade::Vibrance, 30);
        let mut px: Vec<u8> = (0..1920 * 1080 * 4).map(|i| (i * 7 % 256) as u8).collect();
        let t = std::time::Instant::now();
        for _ in 0..50 {
            super::grade(&mut px, 1920, &c);
        }
        eprintln!("grade 1080p: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 50.0);
        let sharp = crate::project::Colour::default().with(crate::project::Grade::Sharpness, 50);
        let t = std::time::Instant::now();
        for _ in 0..50 {
            super::grade(&mut px, 1920, &sharp);
        }
        eprintln!("sharpen 1080p: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 50.0);
        let t = std::time::Instant::now();
        for _ in 0..50 {
            std::hint::black_box(px.clone());
        }
        eprintln!("copy 1080p: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 50.0);
        // A 10-bit export's 16-bit values.
        let mut deep: Vec<u16> = (0..1920 * 1080 * 4).map(|i| (i * 7 % 65536) as u16).collect();
        let t = std::time::Instant::now();
        for _ in 0..20 {
            super::grade(&mut deep, 1920, &c);
        }
        eprintln!("grade 16-bit 1080p: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 20.0);
    }
}
