// The preview's test scene: a plain room the app draws itself, so the preview
// is the same for every file and shows exactly what the blur settings do.
//
// The camera moves through the room like a bhop strafe: forward at 1043 u/s,
// turning at 450 degrees a second, over one jump. That is a closed loop
// (2026-11-13): in one jump of 0.8 s the view turns exactly once around, on a
// circle, and lands where it took off, so the preview can play it on repeat. Motion blur is made the way the renderer makes
// it: the game draws `samples` frames per video frame and the first
// `samples * exposure` of them are averaged in linear light. Here each of
// those frames is the room traced from where the camera is at that moment, so
// near things smear more than far ones, as in a real render.

// ---------------------------------------------------------------------------
// The shot

/// Horizontal speed, units a second (shown by the speed overlay too).
pub const SPEED: f64 = 1043.0;
/// Turn speed, degrees a second (a quick strafe): one full turn per loop.
pub const TURN_DEG_PER_S: f64 = 450.0;
/// The loop: one jump, 360 / 450 s. A whole number of video frames at 30, 60
/// and 120 fps (24, 48, 96).
pub const LOOP_S: f64 = 360.0 / TURN_DEG_PER_S;
/// CS:S gravity and standing eye height; the jump's take-off speed makes it
/// last exactly one loop (320 u/s; a real jump is 301, close enough).
const GRAVITY: f64 = 800.0;
const EYE_Z: f64 = 64.0;
const JUMP_VZ: f64 = GRAVITY * LOOP_S / 2.0;
/// The middle of the circle the camera goes round (radius SPEED / turn rate,
/// 133 u): clear of every block, passing the grey pillar at 28 u.
const CENTRE: (f64, f64) = (-60.0, -10.0);
/// Where in the jump t = 0 is (seconds since take-off): rising, as the still
/// preview always showed.
const T0_IN_JUMP: f64 = 0.1875;
/// The movement points this far right of the view (strafing).
const STRAFE_DEG: f64 = 18.0;
/// CS:S at fov 90 on a 16:9 screen (fov is defined for 4:3, "Hor+").
const HFOV_DEG: f32 = 106.26;
const PITCH_DEG: f32 = -6.0;
const YAW0_DEG: f64 = -4.0;
/// Most game frames traced for one preview (see render).
pub const MAX_TRACED: usize = 32;

use super::cpu_room::{trace, V3};

// ---------------------------------------------------------------------------
// A video frame, blurred like the renderer

pub struct Blur {
    /// Seconds into the loop (the middle of this video frame).
    pub at: f64,
    /// Most game frames traced for this picture (MAX_TRACED for a still; fewer
    /// for the moving loop, which draws many pictures).
    pub max_traced: usize,
    pub on: bool,
    pub samples: u32,
    pub exposure: f64,
    pub fps: f64,
}

impl Blur {
    /// How many game frames are averaged, as the capture layer counts them.
    pub fn blended(&self) -> u32 {
        if !self.on {
            return 1;
        }
        ((self.samples as f64 * self.exposure).round() as u32).clamp(1, self.samples.max(1))
    }
}

/// The camera at `t` seconds from the middle of the video frame.
struct Cam {
    o: V3,
    fwd: V3,
    right: V3,
    up: V3,
}

fn camera(t: f64) -> Cam {
    let w = TURN_DEG_PER_S.to_radians();
    let r = SPEED / w;
    let yaw = YAW0_DEG.to_radians() + w * t;
    // Moving this far right of the view; on the circle the velocity is
    // SPEED * (cos m, sin m).
    let m = yaw - STRAFE_DEG.to_radians();
    let tau = (t + T0_IN_JUMP).rem_euclid(LOOP_S);
    let o = V3(
        (CENTRE.0 + r * m.sin()) as f32,
        (CENTRE.1 - r * m.cos()) as f32,
        (EYE_Z + JUMP_VZ * tau - 0.5 * GRAVITY * tau * tau) as f32,
    );
    let (yaw, pitch) = (yaw as f32, PITCH_DEG.to_radians());
    let fwd = V3(pitch.cos() * yaw.cos(), pitch.cos() * yaw.sin(), pitch.sin());
    let right = V3(yaw.sin(), -yaw.cos(), 0.0);
    let up = V3(-pitch.sin() * yaw.cos(), -pitch.sin() * yaw.sin(), pitch.cos());
    Cam { o, fwd, right, up }
}

fn lin_to_srgb_table() -> &'static [u8] {
    static T: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        (0..4096u32)
            .map(|i| {
                let c = i as f32 / 4095.0;
                let s = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
                (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
            })
            .collect()
    })
}

fn threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4)
}

/// RGB bytes of the preview at `w` x `h`. `cancel` is checked between rows,
/// so a newer request can stop this one.
pub fn render(blur: &Blur, w: usize, h: usize, cancel: &(dyn Fn() -> bool + Sync)) -> Option<Vec<u8>> {
    let blended = blur.blended() as usize;
    // The averaged game frames are 1/(fps*samples) s apart; centred on the
    // middle of the video frame so the picture doesn't move with the settings.
    // Above 32 frames, 32 spread evenly over the same span stand in for them:
    // the streak is just as long, the extra steps are too fine to see.
    let step = 1.0 / (blur.fps * blur.samples.max(1) as f64);
    let span = (blended as f64 - 1.0) * step;
    let n = blended.min(blur.max_traced.clamp(1, MAX_TRACED));
    let cams: Vec<Cam> = (0..n)
        .map(|k| {
            let f = if n > 1 { k as f64 / (n as f64 - 1.0) - 0.5 } else { 0.0 };
            camera(blur.at + f * span)
        })
        .collect();
    // With few frames, take a few samples a pixel so edges stay clean.
    let ss: &[(f32, f32)] =
        if n >= 4 { &[(0.5, 0.5)] } else { &[(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] };
    let tan_h = (HFOV_DEG.to_radians() / 2.0).tan();
    let tan_v = tan_h * h as f32 / w as f32;
    let px = HFOV_DEG.to_radians() / w as f32;
    let table = lin_to_srgb_table();
    let mut out = vec![0u8; w * h * 3];
    let rows_per = 4usize;
    let next_row = std::sync::atomic::AtomicUsize::new(0);
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    let out_ptr = SendPtr(out.as_mut_ptr());
    std::thread::scope(|s| {
        for _ in 0..threads() {
            let (cams, next_row, cancelled, out_ptr) = (&cams, &next_row, &cancelled, &out_ptr);
            s.spawn(move || loop {
                let y0 = next_row.fetch_add(rows_per, std::sync::atomic::Ordering::Relaxed);
                if y0 >= h {
                    break;
                }
                if cancel() {
                    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
                    break;
                }
                for y in y0..(y0 + rows_per).min(h) {
                    for x in 0..w {
                        let mut acc = V3(0.0, 0.0, 0.0);
                        for (k, cam) in cams.iter().enumerate() {
                            // stratified jitter across the frames: anti-aliasing for free
                            let j = if n >= 4 {
                                (((k * 7) % 4) as f32 * 0.25 + 0.125, ((k * 3) % 4) as f32 * 0.25 + 0.125)
                            } else {
                                (0.0, 0.0)
                            };
                            for &(sx, sy) in ss {
                                let (fx, fy) = if n >= 4 { j } else { (sx, sy) };
                                let xc = (2.0 * (x as f32 + fx) / w as f32 - 1.0) * tan_h;
                                let yc = (1.0 - 2.0 * (y as f32 + fy) / h as f32) * tan_v;
                                let d = cam.fwd.add(cam.right.mul(xc)).add(cam.up.mul(yc)).norm();
                                acc = acc.add(trace(cam.o, d, px));
                            }
                        }
                        let c = acc.mul(1.0 / (n * ss.len()) as f32);
                        let q = |v: f32| table[(v.clamp(0.0, 1.0) * 4095.0) as usize];
                        // SAFETY: each row is written by exactly one thread.
                        unsafe {
                            let p = out_ptr.0.add((y * w + x) * 3);
                            *p = q(c.0);
                            *p.add(1) = q(c.1);
                            *p.add(2) = q(c.2);
                        }
                    }
                }
            });
        }
    });
    if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
        None
    } else {
        Some(out)
    }
}

struct SendPtr(*mut u8);
unsafe impl Sync for SendPtr {}
unsafe impl Send for SendPtr {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::cpu_room::blocks;
    fn blur(on: bool, e: f64, at: f64, max_traced: usize) -> Blur {
        Blur { at, max_traced, on, samples: 64, exposure: e, fps: 60.0 }
    }

    /// The loop closes (same place and view one loop later), and the camera
    /// stays above the floor and out of every block.
    #[test]
    fn loop_closes() {
        let (a, b) = (camera(0.1), camera(0.1 + LOOP_S));
        for (p, q) in [(a.o, b.o), (a.fwd, b.fwd)] {
            assert!((p.0 - q.0).abs() < 1e-3 && (p.1 - q.1).abs() < 1e-3 && (p.2 - q.2).abs() < 1e-3);
        }
        for k in 0..400 {
            let c = camera(k as f64 * LOOP_S / 400.0);
            assert!(c.o.2 >= EYE_Z as f32 - 0.01);
            for b in blocks() {
                let inside = c.o.0 > b.min.0 - 16.0
                    && c.o.0 < b.max.0 + 16.0
                    && c.o.1 > b.min.1 - 16.0
                    && c.o.1 < b.max.1 + 16.0
                    && c.o.2 < b.max.2 + 16.0;
                assert!(!inside, "camera inside a block at step {k}");
            }
        }
    }

    /// Top: the still at the five levels. Bottom: standard blur at five points
    /// of the loop. SRL_SHOT_OUT=out.png cargo test --release shots -- --ignored
    #[test]
    #[ignore]
    fn shots() {
        let (w, h) = (480usize, 270usize);
        let levels = [(false, 0.25), (true, 0.125), (true, 0.25), (true, 0.5), (true, 1.0)];
        let mut img = image::RgbImage::new((w * 5) as u32, (h * 2) as u32);
        for r in 0..2 {
            for (c, &(on, e)) in levels.iter().enumerate() {
                let b =
                    if r == 0 { blur(on, e, 0.0, MAX_TRACED) } else { blur(true, 0.25, c as f64 * LOOP_S / 5.0, 8) };
                let rgb = render(&b, w, h, &|| false).unwrap();
                for y in 0..h {
                    for x in 0..w {
                        let p = (y * w + x) * 3;
                        img.put_pixel(
                            (c * w + x) as u32,
                            (r * h + y) as u32,
                            image::Rgb([rgb[p], rgb[p + 1], rgb[p + 2]]),
                        );
                    }
                }
            }
        }
        img.save(std::env::var("SRL_SHOT_OUT").unwrap_or("shots.png".into())).unwrap();
    }

    /// How long one picture takes (the loop's frames trace at most 8).
    #[test]
    #[ignore]
    fn timing() {
        for &(w, h) in &[(640usize, 360usize), (960, 540)] {
            for &(on, e, mt) in &[(false, 0.25, 8), (true, 0.25, 8), (true, 1.0, 8), (true, 0.25, MAX_TRACED)] {
                let b = blur(on, e, 0.0, mt);
                let t = std::time::Instant::now();
                for _ in 0..3 {
                    render(&b, w, h, &|| false).unwrap();
                }
                eprintln!(
                    "{w}x{h} blended {:>2} traced {:>2}: {:.1} ms",
                    b.blended(),
                    b.blended().min(mt as u32),
                    t.elapsed().as_secs_f64() * 1000.0 / 3.0
                );
            }
        }
    }
}
