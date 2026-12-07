// The depth shader's push constants (depth.wgsl `Params`): the frame, its camera and every effect's settings now.

use super::falling::FallCamera;
use super::look::{FAR, LOOK, NEAR, View, dof_radius, now, rate, tangents};
use super::open_sky::OPEN_SKY;

pub(super) const PARAMS_SIZE: u32 = 252;

/// The shaders' push constants (depth.wgsl `Params`).
pub(super) struct Frame {
    pub w: u32,
    pub h: u32,
    /// Read the frame's colour too (dumps), or the distance at half resolution.
    pub colour: bool,
    pub half: bool,
    pub count: u64,
    /// The swapchain's view returns linear values.
    pub srgb: bool,
    pub view: View,
    /// How far through the recording (0-1), for weather building up; None: the viewfinder's, no end.
    pub progress: Option<f32>,
    /// This frame's distances go with the plain frame kept last (overcast.wgsl `plain_keep`).
    pub plain_due: bool,
    /// Falling snow and rain's moment and camera (falling.rs); None: none falling.
    pub fall: Option<FallCamera>,
    /// The same moment for the Christmas lights' twinkling (seconds; 0 without them).
    pub time: f32,
    /// The settled snow: worked out whole, also kept, or carried from the kept.
    pub snow: SnowPass,
}

/// How settled.wgsl `snow_pixels` works this frame's snow out (`p.snow_pass`).
#[derive(Clone, Copy)]
pub(super) enum SnowPass {
    /// Whole, per pixel.
    Whole = 0,
    /// Whole, and kept for the video frame's other blended frames.
    Keep = 1,
    /// Carried from the kept frame by each pixel's place in the map, worked
    /// out whole where it doesn't match (an edge, something come into view).
    Carry = 2,
}

pub(super) fn params(f: &Frame) -> [u8; PARAMS_SIZE as usize] {
    let now = now();
    let (strength, radius) = now.ao.as_ref().map_or((0.0, 1.0), |a| (a.strength, a.radius));
    let (tan_x, tan_y) = tangents(&f.view, f.w, f.h);
    let haze = now.haze.as_ref();
    let fixed = haze.and_then(|h| h.colour);
    let sun = LOOK.shafts.as_ref().map_or([0.0; 3], |s| s.sun);
    let sky = OPEN_SKY.as_ref();
    let points = f.w.div_ceil(2) as u64 * f.h.div_ceil(2) as u64;
    // Where the weather's part of `look` starts, 0 with it off now (the layout is LOOK's).
    let weather = if now.weather.is_some() && LOOK.weather.is_some() { LOOK.weather_base(points) as u32 } else { 0 };
    let snow = now.weather.as_ref().filter(|_| weather != 0).map_or(0.0, |w| w.snow_at(f.progress));
    let overcast = now.weather.as_ref().filter(|_| weather != 0).map_or(0.0, |w| w.overcast);
    let falling = now.weather.as_ref().and_then(|w| w.falling.as_ref()).filter(|_| weather != 0);
    let lights = now.weather.as_ref().filter(|_| weather != 0).map_or(0.0, |w| w.lights);
    let cam = f.fall.unwrap_or(FallCamera { time: 0.0, origin: [0.0; 3], pitch: 0.0, yaw: 0.0, roll: 0.0 });
    let (kind, amount, wind) = match (falling, f.fall) {
        (Some(w), Some(_)) => (1 + w.rain as u32, w.amount, w.wind),
        _ => (0, 0.0, [0.0; 2]),
    };
    let words: [[u8; 4]; 63] = [
        f.w.to_ne_bytes(),
        f.h.to_ne_bytes(),
        (f.colour as u32).to_ne_bytes(),
        (f.half as u32).to_ne_bytes(),
        tan_x.to_ne_bytes(),
        tan_y.to_ne_bytes(),
        NEAR.to_ne_bytes(),
        f.view.pitch.to_radians().to_ne_bytes(),
        radius.to_ne_bytes(),
        strength.to_ne_bytes(),
        (f.count as u32).to_ne_bytes(),
        (f.srgb as u32).to_ne_bytes(),
        haze.map_or(0.0, |h| h.density).to_ne_bytes(),
        haze.map_or(0.0, |h| h.start).to_ne_bytes(),
        fixed.map_or(-1.0, |c| c[0]).to_ne_bytes(),
        fixed.map_or(0.0, |c| c[1]).to_ne_bytes(),
        fixed.map_or(0.0, |c| c[2]).to_ne_bytes(),
        rate(1.0).to_ne_bytes(),
        dof_radius(&now, f.h).to_ne_bytes(),
        now.dof.as_ref().and_then(|d| d.focus).or(f.view.focus).unwrap_or(0.0).to_ne_bytes(),
        rate(0.3).to_ne_bytes(),
        f.view.yaw.to_radians().to_ne_bytes(),
        sun[0].to_ne_bytes(),
        sun[1].to_ne_bytes(),
        sun[2].to_ne_bytes(),
        (now.shafts.is_some() as u32).to_ne_bytes(),
        // Where the gap fill's part starts depends on it (depth.wgsl `gap_base`): what there is room for.
        (LOOK.bounce.is_some() as u32).to_ne_bytes(),
        f.view.roll.to_radians().to_ne_bytes(),
        (LOOK.gap as u32).to_ne_bytes(),
        f.view.origin[0].to_ne_bytes(),
        f.view.origin[1].to_ne_bytes(),
        f.view.origin[2].to_ne_bytes(),
        sky.map_or(0.0, |s| s.x0).to_ne_bytes(),
        sky.map_or(0.0, |s| s.y0).to_ne_bytes(),
        sky.map_or(1.0, |s| s.cell).to_ne_bytes(),
        sky.map_or(0, |s| s.w).to_ne_bytes(),
        sky.map_or(0, |s| s.h).to_ne_bytes(),
        weather.to_ne_bytes(),
        snow.to_ne_bytes(),
        overcast.to_ne_bytes(),
        (if weather != 0 && LOOK.plain_room() { 1 + f.plain_due as u32 } else { 0 }).to_ne_bytes(),
        kind.to_ne_bytes(),
        amount.to_ne_bytes(),
        wind[0].to_ne_bytes(),
        wind[1].to_ne_bytes(),
        cam.time.to_ne_bytes(),
        cam.origin[0].to_ne_bytes(),
        cam.origin[1].to_ne_bytes(),
        cam.origin[2].to_ne_bytes(),
        cam.pitch.to_radians().to_ne_bytes(),
        cam.yaw.to_radians().to_ne_bytes(),
        cam.roll.to_radians().to_ne_bytes(),
        (if kind != 0 { LOOK.falling_base(points) as u32 } else { 0 }).to_ne_bytes(),
        f.view.far.unwrap_or(FAR).to_ne_bytes(),
        (LOOK.players_at(points) as u32).to_ne_bytes(),
        (LOOK.snow_keep_at(points) as u32).to_ne_bytes(),
        (f.snow as u32).to_ne_bytes(),
        lights.to_ne_bytes(),
        f.time.to_ne_bytes(),
        (LOOK.decor_at(points) as u32).to_ne_bytes(),
        haze.map_or(0.0, |h| h.sky).to_ne_bytes(),
        haze.map_or(0.0, |h| h.skybox_reach).to_ne_bytes(),
        LOOK.skybox.unwrap_or(0.0).to_ne_bytes(),
    ];
    let mut p = [0u8; PARAMS_SIZE as usize];
    for (i, word) in words.iter().enumerate() {
        p[i * 4..i * 4 + 4].copy_from_slice(word);
    }
    p
}
