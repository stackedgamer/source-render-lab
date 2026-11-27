// Small OpenGL helpers for the live preview: programs, render targets, and saving
// and restoring the GL state Slint's renderer relies on.

use glow::HasContext;

/// A texture with a framebuffer to draw into it.
pub(crate) struct Target {
    pub(crate) fbo: glow::Framebuffer,
    pub(crate) tex: glow::Texture,
}

pub(crate) unsafe fn program(gl: &glow::Context, header: &str, vs: &str, fs: &str) -> Result<glow::Program, String> {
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

pub(crate) unsafe fn texture(gl: &glow::Context, w: i32, h: i32, half_float: bool) -> Result<Target, String> {
    let tex = gl.create_texture()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    let (internal, ty) =
        if half_float { (glow::RGBA16F, glow::HALF_FLOAT) } else { (glow::RGBA8, glow::UNSIGNED_BYTE) };
    gl.tex_image_2d(glow::TEXTURE_2D, 0, internal as i32, w, h, 0, glow::RGBA, ty, glow::PixelUnpackData::Slice(None));
    for (k, v) in [
        (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
        (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
        (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
    ] {
        gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
    }
    let fbo = gl.create_framebuffer()?;
    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
    gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
    Ok(Target { fbo, tex })
}

/// GL state Slint's renderer relies on, put back after drawing.
pub(crate) struct Saved {
    fbo: i32,
    viewport: [i32; 4],
    program: i32,
    vao: i32,
    buffer: i32,
    active: i32,
    tex: i32,
    blend_fn: [i32; 4],
    blend: bool,
    depth: bool,
    cull: bool,
    scissor: bool,
    depth_mask: bool,
    depth_func: i32,
    color_mask: [bool; 4],
}

pub(crate) unsafe fn save(gl: &glow::Context) -> Saved {
    let mut viewport = [0; 4];
    gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
    let active = gl.get_parameter_i32(glow::ACTIVE_TEXTURE);
    gl.active_texture(glow::TEXTURE0);
    Saved {
        fbo: gl.get_parameter_i32(glow::DRAW_FRAMEBUFFER_BINDING),
        viewport,
        program: gl.get_parameter_i32(glow::CURRENT_PROGRAM),
        vao: gl.get_parameter_i32(glow::VERTEX_ARRAY_BINDING),
        buffer: gl.get_parameter_i32(glow::ARRAY_BUFFER_BINDING),
        active,
        tex: gl.get_parameter_i32(glow::TEXTURE_BINDING_2D),
        blend_fn: [
            gl.get_parameter_i32(glow::BLEND_SRC_RGB),
            gl.get_parameter_i32(glow::BLEND_DST_RGB),
            gl.get_parameter_i32(glow::BLEND_SRC_ALPHA),
            gl.get_parameter_i32(glow::BLEND_DST_ALPHA),
        ],
        blend: gl.is_enabled(glow::BLEND),
        depth: gl.is_enabled(glow::DEPTH_TEST),
        cull: gl.is_enabled(glow::CULL_FACE),
        scissor: gl.is_enabled(glow::SCISSOR_TEST),
        depth_mask: gl.get_parameter_bool(glow::DEPTH_WRITEMASK),
        depth_func: gl.get_parameter_i32(glow::DEPTH_FUNC),
        color_mask: gl.get_parameter_bool_array::<4>(glow::COLOR_WRITEMASK),
    }
}

pub(crate) unsafe fn restore(gl: &glow::Context, s: &Saved) {
    use std::num::NonZeroU32;
    let nz = |v: i32| NonZeroU32::new(v as u32);
    gl.bind_framebuffer(glow::FRAMEBUFFER, nz(s.fbo).map(glow::NativeFramebuffer));
    gl.viewport(s.viewport[0], s.viewport[1], s.viewport[2], s.viewport[3]);
    gl.use_program(nz(s.program).map(glow::NativeProgram));
    gl.bind_vertex_array(nz(s.vao).map(glow::NativeVertexArray));
    gl.bind_buffer(glow::ARRAY_BUFFER, nz(s.buffer).map(glow::NativeBuffer));
    gl.active_texture(glow::TEXTURE0);
    gl.bind_texture(glow::TEXTURE_2D, nz(s.tex).map(glow::NativeTexture));
    gl.active_texture(s.active as u32);
    for (cap, on) in [
        (glow::BLEND, s.blend),
        (glow::DEPTH_TEST, s.depth),
        (glow::CULL_FACE, s.cull),
        (glow::SCISSOR_TEST, s.scissor),
    ] {
        if on {
            gl.enable(cap)
        } else {
            gl.disable(cap)
        }
    }
    let b = s.blend_fn;
    gl.blend_func_separate(b[0] as u32, b[1] as u32, b[2] as u32, b[3] as u32);
    gl.depth_mask(s.depth_mask);
    gl.depth_func(s.depth_func as u32);
    let m = s.color_mask;
    gl.color_mask(m[0], m[1], m[2], m[3]);
}

pub(crate) fn bytes(v: &[f32]) -> &[u8] {
    // SAFETY: f32 has no padding; the slice is read as plain bytes.
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}
