// A clip's look effects (project/look.rs) applied to its picture after its
// colour, before it is placed: clarity, glow (soft.rs), vignette, grain
// (grain.rs), then the bars. Sizes are shares of the picture, so the viewer,
// scrubbing and the export look alike.

mod grain;
mod soft;

use super::bands::in_bands;
use super::sample::Sample;
use crate::project::{Effect, Look};
pub use grain::Grain;
pub use soft::{linear, screen_table, Clarity, Glow, CLARITY_EPS};

/// A look worked out for a w × h picture and a frame: each effect's numbers
/// (None: off), in the order they are applied. The app's graphics card
/// drawer uses these too.
pub struct Params {
    pub clarity: Option<Clarity>,
    pub glow: Option<Glow>,
    /// What is left of a pixel by its squared distance from the middle
    /// (corners 1) in 1024 steps, 256 = all (`vignette`).
    pub vignette: Option<Vec<u32>>,
    pub grain: Option<Grain>,
    /// Rows of black at the top and at the bottom.
    pub bars: usize,
}

impl Params {
    pub fn of(look: &Look, w: usize, h: usize, seed: u64) -> Params {
        let f = |e: Effect| look.get(e) as f32 / 100.0;
        let on = |e: Effect| look.get(e) != 0;
        Params {
            clarity: on(Effect::Clarity).then(|| Clarity::of(w, h, f(Effect::Clarity))),
            glow: on(Effect::Glow)
                .then(|| Glow::of(w, h, f(Effect::Glow), f(Effect::GlowThreshold), f(Effect::GlowSize))),
            vignette: on(Effect::Vignette)
                .then(|| vignette_keep(f(Effect::Vignette), f(Effect::VignetteSize), f(Effect::VignetteSoftness))),
            grain: on(Effect::Grain).then(|| Grain::of(w, h, f(Effect::Grain), f(Effect::GrainSize), seed)),
            bars: ((h as f64 * look.bars_share(w as u32, h as u32) / 2.0).round() as usize).min(h / 2),
        }
    }
}

/// Applies `look` to `rgba` (opaque pixels, `w` wide); `seed` (the frame's time) moves the grain.
pub(super) fn apply<S: Sample>(rgba: &mut [S], w: u32, look: &Look, seed: u64) {
    let w = w as usize;
    let h = rgba.len() / 4 / w.max(1);
    if w < 2 || h < 2 {
        return;
    }
    let p = Params::of(look, w, h, seed);
    if let Some(c) = &p.clarity {
        soft::clarity(rgba, w, h, c);
    }
    if let Some(g) = &p.glow {
        soft::glow(rgba, w, h, g);
    }
    if let Some(keep) = &p.vignette {
        vignette(rgba, w, h, keep);
    }
    if let Some(g) = &p.grain {
        grain::grain(rgba, w, h, g);
    }
    bars(rgba, w, p.bars);
}

/// `d` added to a pixel's red, green and blue, held to 0-MAX.
fn add<S: Sample>(p: &mut [S; 4], d: i32) {
    if d != 0 {
        for c in &mut p[..3] {
            *c = S::put((c.get() as i32 + d).clamp(0, S::MAX as i32) as u32);
        }
    }
}

/// Rec. 709 brightness of a pixel in its own values (0-MAX).
fn luma<S: Sample>(p: &[S; 4]) -> u32 {
    (54 * p[0].get() + 183 * p[1].get() + 19 * p[2].get()) >> 8
}

/// Darker corners: nothing inside a middle oval whose size goes with `size`
/// (0-1), then darker towards the corners over a stretch that goes with
/// `softness`; `strength` 1 takes all the light off where it is darkest
/// (more: darker sooner). By the squared distance from the middle (corners
/// 1), in 1024 steps: what is left, 256 = all.
fn vignette_keep(strength: f32, size: f32, softness: f32) -> Vec<u32> {
    let start = 0.85 - 0.7 * size;
    let width = 0.1 + 0.9 * softness;
    (0..1024)
        .map(|i| {
            let d = (i as f32 / 1023.0).sqrt();
            let t = ((d - start) / width).clamp(0.0, 1.0);
            let k = (1.0 - strength * t * t * (3.0 - 2.0 * t)).max(0.0);
            (k * 256.0).round() as u32
        })
        .collect()
}

/// Where along a side of `n` pixel `i` is, as its share of the squared
/// distance from the middle (the oval has the picture's shape).
pub fn vignette_along(i: usize, n: usize) -> f32 {
    let v = (i as f32 + 0.5) / n as f32 * 2.0 - 1.0;
    v * v / 2.0
}

fn vignette<S: Sample>(rgba: &mut [S], w: usize, h: usize, keep: &[u32]) {
    let xs: Vec<f32> = (0..w).map(|x| vignette_along(x, w)).collect();
    in_bands(rgba, w * 4, rgba.len() > 600_000, |first, band| {
        for (j, line) in band.chunks_mut(w * 4).enumerate() {
            let dy = vignette_along(first + j, h);
            for (p, dx) in line.as_chunks_mut::<4>().0.iter_mut().zip(&xs) {
                let k = keep[((dx + dy) * 1023.0) as usize];
                if k < 256 {
                    for c in &mut p[..3] {
                        *c = S::put((c.get() * k + 128) >> 8);
                    }
                }
            }
        }
    });
}

/// `each` rows of black at the top and at the bottom.
fn bars<S: Sample>(rgba: &mut [S], w: usize, each: usize) {
    if each == 0 {
        return;
    }
    let h = rgba.len() / 4 / w;
    let black = |rows: &mut [S]| rows.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[..3].fill(S::default()));
    black(&mut rgba[..each * w * 4]);
    black(&mut rgba[(h - each) * w * 4..]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_and_each_effect() {
        let (w, h) = (192, 108);
        let grey = [128u8, 128, 128, 255].repeat(w * h);
        let with = |l: Look| {
            let mut p = grey.clone();
            apply(&mut p, w as u32, &l, 1);
            p
        };
        let px = |p: &[u8], x: usize, y: usize| p[(y * w + x) * 4];
        assert_eq!(with(Look::default()), grey);
        let v = with(Look::default().with(Effect::Vignette, 100));
        assert!(px(&v, 0, 0) < 64 && px(&v, w / 2, h / 2) == 128, "{} {}", px(&v, 0, 0), px(&v, w / 2, h / 2));
        // Scope bars on 16:9: 12.8 % of the height each side less a hair.
        let b = with(Look::default().with_ratio(239));
        let rows = (0..h).filter(|&y| px(&b, 5, y) == 0).count();
        assert_eq!(rows, 2 * (108.0f64 * (1.0 - 1.7778 / 2.39) / 2.0).round() as usize);
        assert!(b.chunks(4).all(|p| p[3] == 255), "solid");
        let g = with(Look::default().with(Effect::Grain, 100));
        assert_ne!(g, grey);
        // A grey picture has no bright parts and no detail: glow and clarity leave it.
        assert_eq!(with(Look::default().with(Effect::Glow, 100).with(Effect::Clarity, 100)), grey);
    }

    #[test]
    fn sixteen_bits_look_like_eight() {
        // A ramp with a bright patch: every effect has something to work on.
        let (w, h) = (160, 90);
        let eight: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                let v = if (60..80).contains(&x) && (30..50).contains(&y) { 250 } else { (x * 255 / w) as u8 };
                [v, v / 2, 255 - v, 255]
            })
            .collect();
        let deep: Vec<u16> = eight.iter().map(|&v| v as u16 * 257).collect();
        let look = Look::default()
            .with(Effect::Clarity, 60)
            .with(Effect::Glow, 80)
            .with(Effect::Vignette, 60)
            .with(Effect::Grain, 50)
            .with_ratio(239);
        let (mut a, mut b) = (eight.clone(), deep.clone());
        apply(&mut a, w as u32, &look, 7);
        apply(&mut b, w as u32, &look, 7);
        let worst = a.iter().zip(&b).map(|(&x, &y)| (x as f32 - y as f32 / 257.0).abs()).fold(0.0, f32::max);
        assert!(worst <= 2.5, "{worst} levels apart");
    }
}

#[cfg(test)]
mod speed {
    /// `cargo test -p editor --release time_look_1080p -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn time_look_1080p() {
        use crate::project::{Effect, Look};
        // The export's size and the viewer's.
        for (w, h) in [(1920usize, 1080usize), (1280, 720)] {
            let base: Vec<u8> = (0..w * h * 4).map(|i| ((i / 4 * 7 + i / 7000) % 256) as u8).collect();
            let time = |name: &str, l: Look| {
                let mut px = base.clone();
                let t = std::time::Instant::now();
                for n in 0..30 {
                    super::apply(&mut px, w as u32, &l, n);
                }
                eprintln!("{name} {w}x{h}: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 30.0);
            };
            let n = Look::default();
            time("glow", n.with(Effect::Glow, 60));
            time("clarity", n.with(Effect::Clarity, 50));
            time("vignette", n.with(Effect::Vignette, 50));
            time("grain", n.with(Effect::Grain, 50));
            for (name, _, l) in Look::looks().into_iter().skip(1) {
                time(name, l);
            }
        }
        // A 10-bit export's 16-bit values.
        let (w, h) = (1920usize, 1080usize);
        let base: Vec<u16> = (0..w * h * 4).map(|i| ((i / 4 * 7 + i / 7000) % 256) as u16 * 257).collect();
        let n = Look::default();
        let single = [
            ("glow", n.with(Effect::Glow, 60)),
            ("clarity", n.with(Effect::Clarity, 50)),
            ("grain", n.with(Effect::Grain, 50)),
        ];
        let looks = Look::looks().into_iter().skip(1).map(|(name, _, l)| (name, l));
        for (name, l) in single.into_iter().chain(looks) {
            let mut px = base.clone();
            let t = std::time::Instant::now();
            for n in 0..10 {
                super::apply(&mut px, w as u32, &l, n);
            }
            eprintln!("{name} 16-bit {w}x{h}: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 10.0);
        }
    }
}
