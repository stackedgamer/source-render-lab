// A plan (srl_editor::compose::plan) drawn on the graphics card: each layer's
// pixels uploaded, its colour and look applied pass by pass with the
// processor's own tables (the compose crate's public numbers), then laid onto
// the canvas as draw.rs does, track by track from the back. Textures come from
// a pool by size and kind, reused frame to frame.

mod effects;

use super::shaders;
use crate::preview::gl::program;
use glow::HasContext;
use srl_editor::compose::draw::{alpha_k, halvings, taps, Rect};
use srl_editor::compose::look::screen_table;
use srl_editor::compose::{Layer, Picture, Plan, Step};
use std::collections::HashMap;

/// What a texture holds: 8-bit pixels, or floats (small planes, tables).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Kind {
    Pixels,
    Floats,
}

#[derive(Clone, Copy)]
pub(super) struct Tex {
    pub(super) tex: glow::Texture,
    pub(super) fbo: glow::Framebuffer,
    pub(super) w: i32,
    pub(super) h: i32,
    kind: Kind,
}

pub(super) struct Drawer {
    pub(super) gl: glow::Context,
    progs: HashMap<&'static str, glow::Program>,
    vao: glow::VertexArray,
    free: Vec<Tex>,
    used: Vec<Tex>,
    /// The screen table (256 × 256), uploaded once.
    screen: Tex,
}

unsafe fn make(gl: &glow::Context, w: i32, h: i32, kind: Kind) -> Result<Tex, String> {
    let tex = gl.create_texture()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    let (internal, format, ty) = match kind {
        Kind::Pixels => (glow::RGBA8, glow::RGBA, glow::UNSIGNED_BYTE),
        Kind::Floats => (glow::RGBA32F, glow::RGBA, glow::FLOAT),
    };
    gl.tex_image_2d(glow::TEXTURE_2D, 0, internal as i32, w, h, 0, format, ty, glow::PixelUnpackData::Slice(None));
    // Linear only for the last pass's scaling; every other read is texelFetch.
    let filter = if kind == Kind::Pixels { glow::LINEAR } else { glow::NEAREST };
    for (k, v) in [
        (glow::TEXTURE_MIN_FILTER, filter),
        (glow::TEXTURE_MAG_FILTER, filter),
        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
        (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
    ] {
        gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
    }
    let fbo = gl.create_framebuffer()?;
    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
    gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
    if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
        return Err(format!("can't draw into a {kind:?} texture"));
    }
    Ok(Tex { tex, fbo, w, h, kind })
}

/// A uniform's value.
enum U<'a> {
    I(i32),
    I2(i32, i32),
    F(f32),
    F2(f32, f32),
    Bits(u32),
    /// A texture, on the next unit.
    T(&'a Tex),
}

impl Drawer {
    /// # Safety
    /// On the thread and with the context Slint renders with; `header` is the GLSL version line.
    pub(super) unsafe fn new(gl: glow::Context, header: &str) -> Result<Drawer, String> {
        let mut progs = HashMap::new();
        for (name, fs) in shaders::all() {
            progs.insert(name, program(&gl, header, shaders::TRI_VS, &fs).map_err(|e| format!("{name}: {e}"))?);
        }
        let vao = gl.create_vertex_array()?;
        let screen = make(&gl, 256, 256, Kind::Pixels)?;
        let table: Vec<u8> = screen_table().iter().flat_map(|&v| [v, v, v, 255]).collect();
        upload(&gl, &screen, &table);
        Ok(Drawer { gl, progs, vao, free: vec![], used: vec![], screen })
    }

    /// A texture of this size and kind for this frame.
    unsafe fn take(&mut self, w: i32, h: i32, kind: Kind) -> Result<Tex, String> {
        let t = match self.free.iter().position(|t| (t.w, t.h, t.kind) == (w, h, kind)) {
            Some(i) => self.free.swap_remove(i),
            None => make(&self.gl, w, h, kind)?,
        };
        self.used.push(t);
        Ok(t)
    }

    /// Everything taken this frame back to the pool (keeping at most what one frame used).
    fn release(&mut self) {
        let mut used = std::mem::take(&mut self.used);
        for t in self.free.drain(..) {
            // SAFETY: the pool's own textures, unused after this frame.
            unsafe {
                self.gl.delete_framebuffer(t.fbo);
                self.gl.delete_texture(t.tex);
            }
        }
        self.free.append(&mut used);
    }

    /// Floats (four per texel) as a w × h texture.
    unsafe fn floats(&mut self, w: i32, h: i32, v: &[f32]) -> Result<Tex, String> {
        let t = self.take(w, h, Kind::Floats)?;
        let gl = &self.gl;
        gl.bind_texture(glow::TEXTURE_2D, Some(t.tex));
        gl.tex_sub_image_2d(
            glow::TEXTURE_2D,
            0,
            0,
            0,
            w,
            h,
            glow::RGBA,
            glow::FLOAT,
            glow::PixelUnpackData::Slice(Some(bytes(v))),
        );
        Ok(t)
    }

    /// A table (one value per texel, `rows` rows of 256 or more) as floats.
    unsafe fn table(&mut self, rows: &[&[f32]]) -> Result<Tex, String> {
        let w = rows[0].len();
        let v: Vec<f32> = rows.iter().flat_map(|r| r.iter().flat_map(|&x| [x, 0.0, 0.0, 0.0])).collect();
        self.floats(w as i32, rows.len() as i32, &v)
    }

    /// One pass into `to` with `prog` and its uniforms.
    unsafe fn pass(&self, prog: &str, to: &Tex, uniforms: &[(&str, U)]) {
        let gl = &self.gl;
        let p = self.progs[prog];
        gl.use_program(Some(p));
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(to.fbo));
        gl.viewport(0, 0, to.w, to.h);
        let mut unit = 0;
        for (name, v) in uniforms {
            let loc = gl.get_uniform_location(p, name);
            let loc = loc.as_ref();
            match v {
                U::I(x) => gl.uniform_1_i32(loc, *x),
                U::I2(x, y) => gl.uniform_2_i32(loc, *x, *y),
                U::F(x) => gl.uniform_1_f32(loc, *x),
                U::F2(x, y) => gl.uniform_2_f32(loc, *x, *y),
                U::Bits(x) => gl.uniform_1_u32(loc, *x),
                U::T(t) => {
                    gl.active_texture(glow::TEXTURE0 + unit);
                    gl.bind_texture(glow::TEXTURE_2D, Some(t.tex));
                    gl.uniform_1_i32(loc, unit as i32);
                    unit += 1;
                }
            }
        }
        gl.bind_vertex_array(Some(self.vao));
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
    }

    unsafe fn picture(&mut self, p: &Picture) -> Result<Tex, String> {
        let t = self.take(p.w as i32, p.h as i32, Kind::Pixels)?;
        upload(&self.gl, &t, &p.rgba);
        Ok(t)
    }

    /// A canvas of one colour (black, or clear).
    unsafe fn filled(&mut self, w: i32, h: i32, alpha: f32) -> Result<Tex, String> {
        let t = self.take(w, h, Kind::Pixels)?;
        let gl = &self.gl;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t.fbo));
        gl.viewport(0, 0, w, h);
        gl.clear_color(0.0, 0.0, 0.0, alpha);
        gl.clear(glow::COLOR_BUFFER_BIT);
        Ok(t)
    }

    /// Draws `plan` and returns its picture's texture (valid until the next `run`).
    ///
    /// # Safety
    /// Slint's context current; GL state saved by the caller.
    pub(super) unsafe fn run(&mut self, plan: &Plan) -> Result<Tex, String> {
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
    pub(super) unsafe fn show(&self, src: &Tex, to: &Tex) {
        self.pass("show", to, &[("u_src", U::T(src)), ("u_size", U::F2(to.w as f32, to.h as f32))]);
    }

    /// A texture the window shows, w × h.
    pub(super) unsafe fn display(&self, w: i32, h: i32) -> Result<Tex, String> {
        make(&self.gl, w, h, Kind::Pixels)
    }

    /// A texture's pixels, top row first.
    pub(super) unsafe fn read(&self, t: &Tex) -> Vec<u8> {
        let mut v = vec![0u8; (t.w * t.h * 4) as usize];
        self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t.fbo));
        self.gl.read_pixels(0, 0, t.w, t.h, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut v)));
        v
    }

    /// Frees everything.
    pub(super) unsafe fn delete(&mut self) {
        self.release();
        self.release();
        let gl = &self.gl;
        gl.delete_framebuffer(self.screen.fbo);
        gl.delete_texture(self.screen.tex);
        for p in self.progs.values() {
            gl.delete_program(*p);
        }
        gl.delete_vertex_array(self.vao);
    }
}

/// RGBA bytes into a texture of their size.
unsafe fn upload(gl: &glow::Context, t: &Tex, rgba: &[u8]) {
    gl.bind_texture(glow::TEXTURE_2D, Some(t.tex));
    let (align, row) = (gl.get_parameter_i32(glow::UNPACK_ALIGNMENT), gl.get_parameter_i32(glow::UNPACK_ROW_LENGTH));
    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
    gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
    gl.tex_sub_image_2d(
        glow::TEXTURE_2D,
        0,
        0,
        0,
        t.w,
        t.h,
        glow::RGBA,
        glow::UNSIGNED_BYTE,
        glow::PixelUnpackData::Slice(Some(rgba)),
    );
    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, align);
    gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, row);
}

fn bytes(v: &[f32]) -> &[u8] {
    crate::preview::gl::bytes(v)
}
