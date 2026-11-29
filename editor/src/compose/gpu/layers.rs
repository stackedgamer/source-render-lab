// A plan's steps onto the canvas, track by track from the back, as compose's
// draw_plan does on the processor: a layer halved while it is shown at under
// half size, then drawn with draw.rs's own taps and opacity.

use super::{Drawer, Kind, Tex, U};
use crate::compose::draw::{alpha_k, halvings, taps, Rect};
use crate::compose::{Layer, Plan, Step};
use glow::HasContext;

impl Drawer {
    /// Draws `plan` and returns its picture's texture (valid until the next `run`).
    ///
    /// # Safety
    /// The drawer's context current; any GL state the caller relies on saved by it.
    pub unsafe fn run(&mut self, plan: &Plan) -> Result<Tex, String> {
        self.release();
        let gl = &self.gl;
        gl.disable(glow::BLEND);
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::CULL_FACE);
        gl.color_mask(true, true, true, true);
        let (w, h) = (plan.w as i32, plan.h as i32);
        let mut canvas: Option<Tex> = None;
        for step in &plan.steps {
            match step {
                Step::Whole(l) => canvas = Some(self.effected(l)?),
                Step::Over(l) => {
                    let dst = match canvas {
                        Some(c) => c,
                        None => self.filled(w, h, 1.0)?,
                    };
                    canvas = Some(self.lay(dst, l, 0)?);
                }
                Step::Blend(many) => {
                    let first = match canvas {
                        Some(_) => self.filled(w, h, 0.0)?,
                        None => self.filled(w, h, 1.0)?,
                    };
                    let mut sum = first;
                    for l in many {
                        sum = self.lay(sum, l, 1)?;
                    }
                    canvas = Some(match canvas {
                        None => sum,
                        Some(dst) => {
                            let out = self.take(w, h, Kind::Pixels)?;
                            self.pass("over_all", &out, &[("u_dst", U::T(&dst)), ("u_layer", U::T(&sum))]);
                            out
                        }
                    });
                }
            }
        }
        match canvas {
            Some(c) => Ok(c),
            None => self.filled(w, h, 1.0),
        }
    }

    /// `l` laid onto `dst` (mode 0 in front, 1 added): a new canvas.
    unsafe fn lay(&mut self, dst: Tex, l: &Layer, mode: i32) -> Result<Tex, String> {
        let mut src = if l.has_effects() { self.effected(l)? } else { self.picture(&l.pixels)? };
        let [mut x, mut y, mut pw, mut ph] = l.part.map(|v| v as i32);
        for _ in 0..halvings(pw as u32, ph as u32, &l.to) {
            let half = self.take(pw / 2, ph / 2, Kind::Pixels)?;
            self.pass("halve", &half, &[("u_src", U::T(&src)), ("u_at", U::I2(x, y))]);
            (src, x, y, pw, ph) = (half, 0, 0, pw / 2, ph / 2);
        }
        let side = |a0: f64, a1: f64, n: i32, along: i32| {
            let mut v = vec![0f32; along as usize * 4];
            for (i, i0, i1, f, cover) in taps(a0, a1, n as u32, along as u32) {
                v[i * 4..i * 4 + 4].copy_from_slice(&[i0 as f32, i1 as f32, f as f32, cover as f32]);
            }
            v
        };
        let Rect { x0, y0, x1, y1 } = l.to;
        let cols = side(x0, x1, pw, dst.w);
        let rows = side(y0, y1, ph, dst.h);
        let cols = self.floats(dst.w, 1, &cols)?;
        let rows = self.floats(dst.h, 1, &rows)?;
        let out = self.take(dst.w, dst.h, Kind::Pixels)?;
        let k = alpha_k(l.alpha) as i32;
        self.pass(
            "draw",
            &out,
            &[
                ("u_dst", U::T(&dst)),
                ("u_src", U::T(&src)),
                ("u_cols", U::T(&cols)),
                ("u_rows", U::T(&rows)),
                ("u_at", U::I2(x, y)),
                ("u_k", U::I(k)),
                ("u_mode", U::I(mode)),
            ],
        );
        Ok(out)
    }

    /// The picture `src` into `to` (scaled to its size).
    ///
    /// # Safety
    /// The drawer's context current on this thread.
    pub unsafe fn show(&self, src: &Tex, to: &Tex) {
        self.pass("show", to, &[("u_src", U::T(src)), ("u_size", U::F2(to.w as f32, to.h as f32))]);
    }
}
