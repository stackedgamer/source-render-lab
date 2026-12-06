// The preview's depth effects, as the render settings ask for them: ambient occlusion, haze and bounced light in the scene's shader, depth of field and light shafts in the final pass (shaders.rs).

use crate::Settings;
use glow::HasContext;

/// The effects one picture is drawn with.
#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub ao: bool,
    /// Depth of field's strength (0 off) and focus in game units (0: what is at the centre).
    pub dof: f32,
    pub dof_focus: f32,
    /// Haze's density (0 off), start in game units and colour (linear).
    pub haze: f32,
    pub haze_start: f32,
    pub haze_colour: [f32; 3],
    /// Light shafts' strength (0 off), length and colour (linear).
    pub shafts: f32,
    pub shafts_length: f32,
    pub shafts_colour: [f32; 3],
    /// Bounced light's strength (0 off).
    pub bounce: f32,
}

/// The preview's sun: ahead and a little to the side, 15 degrees up, so it
/// is on screen past the ceiling's openings (its lights, open to the sky
/// while light shafts are on).
const SUN: [f32; 3] = [0.9513, 0.1677, 0.2588];

/// Where the sun is in a `w` x `h` picture from camera `cam` (eye, forward,
/// right, up), in pixels from the bottom left, and how much of the shafts
/// show: all on screen, fading out half a picture past its edge, none behind.
pub fn sun_on_screen(cam: ([f32; 3], [f32; 3], [f32; 3], [f32; 3]), w: i32, h: i32) -> [f32; 3] {
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (_, f, r, u) = cam;
    let z = dot(SUN, f);
    if z <= 0.02 {
        return [0.0; 3];
    }
    let tan_h = (super::corridor::HFOV_DEG.to_radians() / 2.0).tan();
    let tan_v = tan_h * h as f32 / w as f32;
    let (x, y) = (dot(SUN, r) / (z * tan_h), dot(SUN, u) / (z * tan_v));
    let smooth = |a: f32, b: f32, t: f32| {
        let t = ((t - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let shown = (1.0 - smooth(1.0, 2.0, x.abs().max(y.abs()))) * smooth(0.02, 0.15, z);
    [(x * 0.5 + 0.5) * w as f32, (y * 0.5 + 0.5) * h as f32, shown]
}

fn linear_rgb(rgb: [u8; 3]) -> [f32; 3] {
    rgb.map(|v| {
        let s = v as f32 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    })
}

impl Look {
    pub fn of(s: &Settings) -> Look {
        // The sky's colour and the map's sun have no map to come from here: the auto swatches' light blue-grey and warm white.
        let pick = |c: slint::Color, auto: [u8; 3]| {
            if c.alpha() == 0 {
                linear_rgb(auto)
            } else {
                linear_rgb([c.red(), c.green(), c.blue()])
            }
        };
        Look {
            ao: s.ao,
            dof: if s.dof { s.dof_strength } else { 0.0 },
            dof_focus: s.dof_focus,
            haze: if s.haze { s.haze_density } else { 0.0 },
            haze_start: s.haze_start,
            // In falling snow the render's auto is a snowy grey.
            haze_colour: pick(
                s.haze_colour,
                if s.weather && s.falling == 1 { srl_runner::settings::SNOW_HAZE } else { [0xaa, 0xb4, 0xc0] },
            ),
            shafts: if s.shafts { s.shafts_strength } else { 0.0 },
            shafts_length: s.shafts_length,
            shafts_colour: pick(s.shafts_colour, [0xff, 0xf2, 0xdc]),
            bounce: if s.bounce { s.bounce_strength } else { 0.0 },
        }
    }

    /// For telling pictures apart, bit for bit.
    pub fn key(&self) -> [u32; 14] {
        let (c, s) = (self.haze_colour, self.shafts_colour);
        [
            self.ao as u32,
            self.dof.to_bits(),
            self.dof_focus.to_bits(),
            self.haze.to_bits(),
            self.haze_start.to_bits(),
            c[0].to_bits(),
            c[1].to_bits(),
            c[2].to_bits(),
            self.shafts.to_bits(),
            self.shafts_length.to_bits(),
            s[0].to_bits(),
            s[1].to_bits(),
            s[2].to_bits(),
            self.bounce.to_bits(),
        ]
    }
}

type Loc = Option<glow::UniformLocation>;

/// Where the shaders take them.
pub struct LookLocs {
    haze: Loc,
    haze_colour: Loc,
    sky: Loc,
    bounce: Loc,
    dof: Loc,
    shafts: Loc,
    shaft_colour: Loc,
    sun: Loc,
}

impl LookLocs {
    pub unsafe fn new(gl: &glow::Context, scene: glow::Program, last: glow::Program) -> LookLocs {
        LookLocs {
            haze: gl.get_uniform_location(scene, "u_haze"),
            haze_colour: gl.get_uniform_location(scene, "u_haze_col"),
            sky: gl.get_uniform_location(scene, "u_sky"),
            bounce: gl.get_uniform_location(scene, "u_bounce"),
            dof: gl.get_uniform_location(last, "u_dof"),
            shafts: gl.get_uniform_location(last, "u_shafts"),
            shaft_colour: gl.get_uniform_location(last, "u_shaft_col"),
            sun: gl.get_uniform_location(last, "u_sun"),
        }
    }

    /// The scene program in use.
    pub unsafe fn scene(&self, gl: &glow::Context, l: &Look) {
        gl.uniform_2_f32(self.haze.as_ref(), l.haze, l.haze_start);
        gl.uniform_3_f32(self.haze_colour.as_ref(), l.haze_colour[0], l.haze_colour[1], l.haze_colour[2]);
        gl.uniform_1_f32(self.sky.as_ref(), if l.shafts > 0.0 { 1.0 } else { 0.0 });
        gl.uniform_1_f32(self.bounce.as_ref(), l.bounce);
    }

    /// The final program in use: the largest blur in pixels of a `height` tall
    /// picture (as the render's, 0.5% of the height per strength) and the
    /// focus; the light shafts and the sun on screen (`sun_on_screen`).
    pub unsafe fn last(&self, gl: &glow::Context, l: &Look, height: i32, sun: [f32; 3]) {
        gl.uniform_2_f32(self.dof.as_ref(), l.dof * 0.005 * height as f32, l.dof_focus);
        gl.uniform_2_f32(self.shafts.as_ref(), l.shafts, l.shafts_length);
        let c = l.shafts_colour;
        gl.uniform_3_f32(self.shaft_colour.as_ref(), c[0], c[1], c[2]);
        gl.uniform_3_f32(self.sun.as_ref(), sun[0], sun[1], sun[2]);
    }
}
