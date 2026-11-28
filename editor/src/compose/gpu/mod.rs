// A plan (plan.rs) drawn on the graphics card, with OpenGL 3.3 or ES 3.0:
// each layer's pixels uploaded, its colour and look applied pass by pass with
// the processor's own tables (effects.rs, shaders.rs), then laid onto the
// canvas as draw.rs does, track by track from the back (layers.rs). The app's
// viewer draws in its window's context; the export in one of its own without
// a window (headless.rs). Textures come from a pool by size and kind, reused
// frame to frame. 8-bit only: a 10-bit export draws on the processor.

mod effects;
pub mod headless;
mod layers;
mod shaders;

use super::look::screen_table;
use super::Picture;
use glow::HasContext;
use std::collections::HashMap;

/// What a texture holds: 8-bit pixels, or floats (small planes, tables).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Kind {
    Pixels,
    Floats,
}

#[derive(Clone, Copy)]
pub struct Tex {
    pub tex: glow::Texture,
    pub fbo: glow::Framebuffer,
    pub w: i32,
    pub h: i32,
    kind: Kind,
}

pub struct Drawer {
    pub gl: glow::Context,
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
    /// The drawer for the context current on this thread, if it can draw
    /// (OpenGL 3.3, or ES 3.0 with float targets).
    ///
    /// # Safety
    /// The context `gl` loads from is current on this thread, now and whenever the drawer is used.
    pub unsafe fn new(gl: glow::Context) -> Result<Drawer, String> {
        let v = gl.version().clone();
        if (!v.is_embedded && (v.major, v.minor) < (3, 3)) || (v.is_embedded && v.major < 3) {
            return Err(format!("OpenGL {}.{} is too old (3.3 or ES 3.0 needed)", v.major, v.minor));
        }
        let header = if v.is_embedded {
            "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\n"
        } else {
            "#version 330 core\n"
        };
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

    /// A texture the window shows, w × h.
    ///
    /// # Safety
    /// The drawer's context current on this thread.
    pub unsafe fn display(&self, w: i32, h: i32) -> Result<Tex, String> {
        make(&self.gl, w, h, Kind::Pixels)
    }

    /// A texture's pixels, top row first.
    ///
    /// # Safety
    /// The drawer's context current on this thread.
    pub unsafe fn read(&self, t: &Tex) -> Vec<u8> {
        let mut v = vec![0u8; (t.w * t.h * 4) as usize];
        self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t.fbo));
        self.gl.read_pixels(0, 0, t.w, t.h, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut v)));
        v
    }

    /// Frees everything.
    ///
    /// # Safety
    /// The drawer's context current on this thread.
    pub unsafe fn delete(&mut self) {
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

/// A program from a vertex and a fragment shader, each after `header` (the GLSL version line).
///
/// # Safety
/// The context is current on this thread.
pub unsafe fn program(gl: &glow::Context, header: &str, vs: &str, fs: &str) -> Result<glow::Program, String> {
    let p = gl.create_program()?;
    let mut shaders = vec![];
    for (kind, src) in [(glow::VERTEX_SHADER, vs), (glow::FRAGMENT_SHADER, fs)] {
        let s = gl.create_shader(kind)?;
        gl.shader_source(s, &format!("{header}{src}"));
        gl.compile_shader(s);
        if !gl.get_shader_compile_status(s) {
            return Err(gl.get_shader_info_log(s));
        }
        gl.attach_shader(p, s);
        shaders.push(s);
    }
    gl.link_program(p);
    if !gl.get_program_link_status(p) {
        return Err(gl.get_program_info_log(p));
    }
    for s in shaders {
        gl.detach_shader(p, s);
        gl.delete_shader(s);
    }
    Ok(p)
}

/// Floats as their bytes, for uploading.
pub fn bytes(v: &[f32]) -> &[u8] {
    // SAFETY: f32 has no padding; the slice is read as plain bytes.
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}
