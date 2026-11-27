// The live preview, drawn on the graphics card (2026-11-13). Local only.
//
// An endless straight bhop corridor: forward at the chosen run speed (1043
// u/s by default), jumping with CS:S gravity, pillars and blocks on both sides, and a "Strafe" amount that swings
// the view left and right once per jump (0 = straight ahead). Motion blur is
// made the way the renderer makes it: of `samples` game frames per video
// frame, the first `samples * exposure` are drawn and averaged in linear light
// (a half-float buffer), then turned into sRGB. Every video frame is drawn
// fresh, so any setting shows at once. The five-level strip is drawn the same
// way, but as stills of one fixed moment (STILL_JUMPS), so the five lengths
// can be compared on the same pillar; they're drawn only when a setting they
// show changes, never per frame. The preview starts on that same moment,
// held; "Play" runs it.
//
// Each game frame is two cheap passes into the sum itself: depth only, then
// colour added where the depth matches (each pixel shaded once, no copy pass,
// one framebuffer for the whole picture). Back faces are culled so no pixel is
// added twice. Rounded corners are cut in the last pass: a rounded clip in the
// window would make Slint keep the picture as a cached layer, which it only
// refreshes when something inside changes (the 2026-11-13 "plays only while
// hovering" bug).
//
// It draws into its own textures just before Slint draws the window (Slint's
// rendering notifier, OpenGL through femtovg), and the window shows them as
// ordinary images. Without OpenGL the app keeps the CPU still (still.rs).

use super::corridor::*;
use super::gl::*;
use super::look::{Look, LookLocs};
use super::shaders::*;
use glow::HasContext;
use std::time::Instant;

pub const MAIN: (i32, i32) = (960, 540);
pub const THUMB: (i32, i32) = (320, 180);
/// Most game frames drawn for one picture: above this, this many spread over
/// the same shutter (the streak is just as long; finer steps don't show).
const MAIN_PASSES: usize = 64;
const THUMB_PASSES: usize = 16;
/// The five blur lengths of the strip under the preview.
pub const LEVELS: [(bool, f32); 5] = [(false, 0.25), (true, 0.125), (true, 0.25), (true, 0.5), (true, 1.0)];

/// What one picture is drawn with.
#[derive(Clone, Copy)]
pub struct View {
    pub blur_on: bool,
    pub samples: u32,
    pub exposure: f32,
    pub fps: f32,
    /// Edges from the blur: each blended frame its own sub-pixel offset
    /// instead of one of four (about what the game's 4x MSAA gives).
    pub blur_aa: bool,
    /// Soft ends: the blended frames weigh less toward the shutter's ends (a
    /// bell, as the render's `shutter_fade` 1), so streaks fade out.
    pub soft_shutter: bool,
    /// Ambient occlusion, depth of field and haze, as the render settings ask.
    pub look: Look,
}

impl View {
    pub fn blended(&self) -> usize {
        if !self.blur_on {
            return 1;
        }
        ((self.samples as f32 * self.exposure).round() as usize).clamp(1, self.samples.max(1) as usize)
    }

    /// How much the `i`th of `n` frames across the shutter counts: equal, or
    /// with soft ends a raised cosine (the capture layer's `shutter.rs` at fade 1).
    fn shutter_weight(&self, i: usize, n: usize) -> f32 {
        if !self.soft_shutter || !self.blur_on {
            return 1.0;
        }
        0.5 - 0.5 * (std::f32::consts::TAU * (i as f32 + 0.5) / n as f32).cos()
    }
}

/// How the preview moves and where its corners are rounded (as a fraction of
/// the picture's width), for one frame.
#[derive(Clone, Copy, PartialEq)]
pub struct Motion {
    pub show: bool,
    pub playing: bool,
    pub speed: f32,
    pub strafe: f32,
    pub main_round: f32,
    pub level_round: f32,
}

type Loc = Option<glow::UniformLocation>;

/// Everything the big picture depends on (video frame, blur, fps, swing, corner,
/// distance, speed), compared bit for bit.
/// What the strip's stills depend on: samples and edges from blur, fps, swing,
/// corners, speed, look.
type ThumbKey = ((u32, bool, bool), u32, u32, u32, u64, [u32; 14]);
type MainKey = (i64, [u32; 5], [u32; 14], u32, u32, u32, u64, u64);

pub struct Gpu {
    gl: glow::Context,
    scene_prog: glow::Program,
    depth_prog: glow::Program,
    final_prog: glow::Program,
    scene_vp: Loc,
    scene_cam: Loc,
    scene_ao: Loc,
    scene_nbox: Loc,
    scene_bmin: Loc,
    scene_bmax: Loc,
    scene_bcol: Loc,
    depth_vp: Loc,
    final_scale: Loc,
    final_size: Loc,
    final_round: Loc,
    look_locs: LookLocs,
    cube_vao: glow::VertexArray,
    cube_vbo: glow::Buffer,
    inst_vbo: glow::Buffer,
    tri_vao: glow::VertexArray,
    depth: glow::Renderbuffer,
    accum: Target,
    pub main: glow::Texture,
    main_fbo: glow::Framebuffer,
    pub thumbs: Vec<glow::Texture>,
    thumb_fbos: Vec<glow::Framebuffer>,
    clock: f64,
    /// Distance run at clock 0, so changing the speed doesn't jump.
    x0: f64,
    speed: f64,
    last: Option<Instant>,
    /// What the preview and the strip show now: nothing is drawn while these
    /// stay the same.
    drawn: Option<MainKey>,
    thumbs_drawn: Option<ThumbKey>,
    timing: Option<Timing>,
    query: Option<glow::Query>,
    /// Instances in the buffer (place).
    count: std::cell::Cell<i32>,
    /// The boxes near the camera, for ambient occlusion and bounced light (place).
    boxes: std::cell::RefCell<super::corridor::NearBoxes>,
}

struct Timing {
    since: Instant,
    shown: u32,
    drawn: u32,
    gpu: f64,
    cpu: f64,
}

impl Gpu {
    /// Sets up from Slint's OpenGL context.
    ///
    /// # Safety
    /// Must be called on the thread and with the context Slint renders with.
    pub unsafe fn new(get_proc_address: &dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void) -> Result<Self, String> {
        let gl = glow::Context::from_loader_function_cstr(|s| get_proc_address(s));
        let v = gl.version().clone();
        if (!v.is_embedded && (v.major, v.minor) < (3, 3)) || (v.is_embedded && v.major < 3) {
            return Err(format!("OpenGL {}.{} is too old (3.3 or ES 3.0 needed)", v.major, v.minor));
        }
        let header = if v.is_embedded {
            "#version 300 es\nprecision highp float;\nprecision highp int;\n"
        } else {
            "#version 330 core\n"
        };
        let saved = save(&gl);
        let r = (|| {
            let scene_fs = format!(
                "#define AO_BOXES {AO_BOXES}\nconst float CW = {CW:.1};\nconst float CH = {CH:.1};\n{SCENE_FS}"
            );
            let scene_prog = program(&gl, header, SCENE_VS, &scene_fs)?;
            let depth_prog = program(&gl, header, SCENE_VS, DEPTH_FS)?;
            let final_prog = program(&gl, header, TRI_VS, FINAL_FS)?;
            gl.use_program(Some(final_prog));
            gl.uniform_1_i32(gl.get_uniform_location(final_prog, "u_tex").as_ref(), 0);
            let cube_vao = gl.create_vertex_array()?;
            gl.bind_vertex_array(Some(cube_vao));
            let cube_vbo = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(cube_vbo));
            let c = cube();
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes(&c), glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 24, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, 24, 12);
            let inst_vbo = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(inst_vbo));
            for (loc, n, off) in [(2u32, 3, 0), (3, 3, 12), (4, 4, 24)] {
                gl.enable_vertex_attrib_array(loc);
                gl.vertex_attrib_pointer_f32(loc, n, glow::FLOAT, false, 40, off);
                gl.vertex_attrib_divisor(loc, 1);
            }
            let tri_vao = gl.create_vertex_array()?;
            // The sum, with the depth buffer the game frames are drawn with.
            let accum = texture(&gl, MAIN.0, MAIN.1, true)?;
            let depth = gl.create_renderbuffer()?;
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(depth));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, MAIN.0, MAIN.1);
            gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT, glow::RENDERBUFFER, Some(depth));
            if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                return Err("can't draw into a half-float buffer".to_string());
            }
            let m = texture(&gl, MAIN.0, MAIN.1, false)?;
            let mut thumbs = vec![];
            let mut thumb_fbos = vec![];
            for _ in LEVELS {
                let t = texture(&gl, THUMB.0, THUMB.1, false)?;
                thumbs.push(t.tex);
                thumb_fbos.push(t.fbo);
            }
            let loc = |p, n| gl.get_uniform_location(p, n);
            let timing = std::env::var_os("SRL_PREVIEW_TIMING").map(|_| Timing {
                since: Instant::now(),
                shown: 0,
                drawn: 0,
                gpu: 0.0,
                cpu: 0.0,
            });
            let query = if timing.is_some() { gl.create_query().ok() } else { None };
            Ok(Gpu {
                scene_vp: loc(scene_prog, "u_vp"),
                scene_cam: loc(scene_prog, "u_cam"),
                scene_ao: loc(scene_prog, "u_ao"),
                scene_nbox: loc(scene_prog, "u_nbox"),
                scene_bmin: loc(scene_prog, "u_bmin"),
                scene_bmax: loc(scene_prog, "u_bmax"),
                scene_bcol: loc(scene_prog, "u_bcol"),
                depth_vp: loc(depth_prog, "u_vp"),
                final_scale: loc(final_prog, "u_scale"),
                final_size: loc(final_prog, "u_size"),
                final_round: loc(final_prog, "u_round"),
                look_locs: LookLocs::new(&gl, scene_prog, final_prog),
                scene_prog,
                depth_prog,
                final_prog,
                cube_vao,
                cube_vbo,
                inst_vbo,
                tri_vao,
                depth,
                accum,
                main: m.tex,
                main_fbo: m.fbo,
                thumbs,
                thumb_fbos,
                clock: still_t(),
                x0: 0.0,
                speed: SPEED as f64,
                last: None,
                drawn: None,
                thumbs_drawn: None,
                timing,
                query,
                count: Default::default(),
                boxes: Default::default(),
                gl: glow::Context::from_loader_function_cstr(|s| get_proc_address(s)),
            })
        })();
        restore(&gl, &saved);
        r
    }

    /// Draws the preview for this moment and the strip's stills, each only when
    /// it would differ from what it shows already (a 30 fps video, held, or
    /// Slint redrawing the window for something else). The clock runs while
    /// `motion.playing`; it holds otherwise, so the picture can be looked at.
    /// `motion.show` off: nothing is drawn at all (the strip neither).
    pub fn frame(&mut self, view: View, motion: Motion) {
        let now = Instant::now();
        if motion.playing && motion.show {
            if let Some(l) = self.last {
                self.clock += (now - l).as_secs_f64().min(0.1);
            }
        }
        self.last = Some(now);
        // A new speed carries on from where the run is now (so a preview that
        // never played stays on the strip's moment and place).
        let speed = (motion.speed as f64).max(0.0);
        if speed != self.speed {
            self.x0 += (self.speed - speed) * self.clock;
            self.speed = speed;
        }
        if let Some(tm) = self.timing.as_mut() {
            tm.shown += 1;
        }
        // The video frame showing now: a 30 fps video shows each picture twice
        // on a 60 Hz screen, and steps like it.
        let vf = (self.clock * view.fps as f64).floor();
        let t = vf / view.fps as f64;
        let swing = motion.strafe.clamp(0.0, 1.0) * MAX_SWING_DEG;
        let main_r = motion.main_round.clamp(0.0, 0.2) * MAIN.0 as f32;
        let level_r = motion.level_round.clamp(0.0, 0.2) * THUMB.0 as f32;
        let key = (
            vf as i64,
            [view.blur_on as u32, view.samples, view.exposure.to_bits(), view.blur_aa as u32, view.soft_shutter as u32],
            view.look.key(),
            view.fps.to_bits(),
            swing.to_bits(),
            main_r.to_bits(),
            self.x0.to_bits(),
            self.speed.to_bits(),
        );
        let main_due = motion.show && self.drawn != Some(key);
        // The stills show the strip's moment: they change with what the blur
        // depends on, not with the clock or the blur length chosen.
        let tkey = (
            (view.samples, view.blur_aa, view.soft_shutter),
            view.fps.to_bits(),
            swing.to_bits(),
            level_r.to_bits(),
            self.speed.to_bits(),
            view.look.key(),
        );
        let thumbs_due = motion.show && self.thumbs_drawn != Some(tkey);
        if !main_due && !thumbs_due {
            return;
        }
        let gl = &self.gl;
        unsafe {
            let saved = save(gl);
            if let (Some(_), Some(q)) = (&self.timing, self.query) {
                gl.begin_query(glow::TIME_ELAPSED, q);
            }
            gl.disable(glow::SCISSOR_TEST);
            gl.enable(glow::CULL_FACE);
            gl.cull_face(glow::BACK);
            gl.front_face(glow::CCW);
            if main_due {
                self.drawn = Some(key);
                let at = self.place(t, self.x0 + self.speed * t, swing);
                self.draw(view, &at, MAIN, MAIN_PASSES, self.main_fbo, (main_r, main_r));
            }
            if thumbs_due {
                self.thumbs_drawn = Some(tkey);
                let ts = still_t();
                let at = self.place(ts, SPEED as f64 * ts, swing);
                for (i, &(on, e)) in LEVELS.iter().enumerate() {
                    let v = View { blur_on: on, exposure: e, ..view };
                    self.draw(v, &at, THUMB, THUMB_PASSES, self.thumb_fbos[i], (level_r, 0.0));
                }
            }
            if let (Some(tm), Some(q)) = (self.timing.as_mut(), self.query) {
                tm.cpu += now.elapsed().as_secs_f64();
                gl.end_query(glow::TIME_ELAPSED);
                // Waits for the card: only when measuring.
                tm.gpu += gl.get_query_parameter_u32(q, glow::QUERY_RESULT) as f64 * 1e-9;
                tm.drawn += 1;
                let secs = tm.since.elapsed().as_secs_f64();
                if secs >= 2.0 {
                    let d = tm.drawn.max(1) as f64;
                    eprintln!("gpu preview: {} blended; {:.0} pictures a second shown, {:.0} drawn; a drawn one: {:.2} ms graphics card, {:.2} ms CPU",
                        view.blended(), tm.shown as f64 / secs, tm.drawn as f64 / secs, tm.gpu * 1000.0 / d, tm.cpu * 1000.0 / d);
                    *tm = Timing { since: Instant::now(), shown: 0, drawn: 0, gpu: 0.0, cpu: 0.0 };
                }
            }
            restore(gl, &saved);
        }
    }

    /// Puts what's around the run at time `t` and distance `x_abs` into the
    /// instance buffer; returns the camera for a time offset in the shutter.
    unsafe fn place(&self, t: f64, x_abs: f64, swing: f32) -> impl Fn(f64) -> Cam {
        let gl = &self.gl;
        let base = (x_abs / REBASE).floor() * REBASE;
        // What's around: the corridor (its x ends swapped, see SCENE_VS),
        // then the stretches from 1000 units behind to about 16000 ahead.
        let x = (x_abs - base) as f32;
        let mut inst: Vec<f32> = Vec::with_capacity(60 * 10);
        inst.extend_from_slice(&[x + 16000.0, -CW, 0.0, x - 3000.0, CW, CH, 0.0, 0.0, 0.0, 0.0]);
        let k0 = ((x_abs - 1000.0) / SEG as f64).floor() as i64;
        for k in k0..k0 + 44 {
            segment(k, base, &mut inst);
        }
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.inst_vbo));
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes(&inst), glow::STREAM_DRAW);
        self.count.set((inst.len() / 10) as i32);
        *self.boxes.borrow_mut() = near_boxes(&inst[10..], x);
        let speed = self.speed;
        move |dt: f64| camera(t + dt, x + (speed * dt) as f32, swing)
    }

    /// One picture: the renderer's shutter, `blended` game frames 1/(fps*samples)
    /// s apart, centred on the video frame, averaged. Each pass is offset by one
    /// of four sub-pixel points (the game's 4x MSAA) or, with `blur_aa`, by its
    /// own (as the render's `blur_antialias`). Few frames: drawn several times.
    /// With soft ends each pass counts by its place in the shutter.
    #[allow(clippy::too_many_arguments)]
    unsafe fn draw(
        &self,
        view: View,
        at: &dyn Fn(f64) -> Cam,
        size: (i32, i32),
        max_passes: usize,
        out: glow::Framebuffer,
        round: (f32, f32),
    ) {
        let gl = &self.gl;
        let count = self.count.get();
        let (w, h) = size;
        let n = view.blended();
        let step = 1.0 / (view.fps as f64 * view.samples.max(1) as f64);
        let span = (n as f64 - 1.0) * step;
        let times = n.min(max_passes);
        let passes = times * 4usize.div_ceil(times);
        gl.viewport(0, 0, w, h);
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.accum.fbo));
        gl.color_mask(true, true, true, true);
        gl.clear_color(0.0, 0.0, 0.0, 0.0);
        gl.clear(glow::COLOR_BUFFER_BIT);
        gl.enable(glow::DEPTH_TEST);
        gl.enable(glow::BLEND);
        gl.blend_func(glow::ONE, glow::ONE);
        gl.bind_vertex_array(Some(self.cube_vao));
        let mut weight_sum = 0.0;
        for k in 0..passes {
            let ti = k % times;
            let weight = view.shutter_weight(ti, times);
            weight_sum += weight;
            if view.soft_shutter && view.blur_on {
                gl.blend_func(glow::CONSTANT_ALPHA, glow::ONE);
                gl.blend_color(0.0, 0.0, 0.0, weight);
            }
            let f = if times > 1 { ti as f64 / (times as f64 - 1.0) - 0.5 } else { 0.0 };
            let j = if view.blur_aa && view.blur_on {
                // A point per column of the pixel, spread over its rows.
                ((k as f32 + 0.5) / passes as f32 - 0.5, (k as f32 * 0.618_034 + 0.5).fract() - 0.5)
            } else {
                (((k * 7) % 4) as f32 * 0.25 + 0.125 - 0.5, ((k * 3) % 4) as f32 * 0.25 + 0.125 - 0.5)
            };
            let cam = at(f * span);
            let vp = view_proj(cam, w, h, j);
            // depth only: the nearest surface of each pixel
            gl.depth_mask(true);
            gl.clear(glow::DEPTH_BUFFER_BIT);
            gl.color_mask(false, false, false, false);
            gl.depth_func(glow::LESS);
            gl.use_program(Some(self.depth_prog));
            gl.uniform_matrix_4_f32_slice(self.depth_vp.as_ref(), false, &vp);
            gl.draw_arrays_instanced(glow::TRIANGLES, 0, 36, count);
            // colour, added to the sum where it is that surface
            gl.depth_mask(false);
            gl.color_mask(true, true, true, true);
            gl.depth_func(glow::EQUAL);
            gl.use_program(Some(self.scene_prog));
            gl.uniform_matrix_4_f32_slice(self.scene_vp.as_ref(), false, &vp);
            gl.uniform_3_f32(self.scene_cam.as_ref(), cam.0[0], cam.0[1], cam.0[2]);
            if k == 0 {
                let (mins, maxs, cols) = &*self.boxes.borrow();
                let ao = if view.look.ao { crate::runner::AO_STRENGTH as f32 } else { 0.0 };
                self.look_locs.scene(gl, &view.look);
                gl.uniform_1_f32(self.scene_ao.as_ref(), ao);
                gl.uniform_1_i32(self.scene_nbox.as_ref(), (mins.len() / 3) as i32);
                gl.uniform_3_f32_slice(self.scene_bmin.as_ref(), mins);
                gl.uniform_3_f32_slice(self.scene_bmax.as_ref(), maxs);
                gl.uniform_3_f32_slice(self.scene_bcol.as_ref(), cols);
            }
            gl.draw_arrays_instanced(glow::TRIANGLES, 0, 36, count);
        }
        // the average, in sRGB, with the rounded corners
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::BLEND);
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(out));
        gl.use_program(Some(self.final_prog));
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(self.accum.tex));
        gl.uniform_1_f32(self.final_scale.as_ref(), 1.0 / weight_sum);
        gl.uniform_2_f32(self.final_size.as_ref(), w as f32, h as f32);
        gl.uniform_2_f32(self.final_round.as_ref(), round.0, round.1);
        self.look_locs.last(gl, &view.look, h, super::look::sun_on_screen(at(0.0), w, h));
        gl.bind_vertex_array(Some(self.tri_vao));
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
    }

    /// Frees what it made (when Slint's context goes away).
    pub fn delete(&self) {
        let gl = &self.gl;
        unsafe {
            for p in [self.scene_prog, self.depth_prog, self.final_prog] {
                gl.delete_program(p);
            }
            if let Some(q) = self.query {
                gl.delete_query(q);
            }
            for v in [self.cube_vao, self.tri_vao] {
                gl.delete_vertex_array(v);
            }
            for b in [self.cube_vbo, self.inst_vbo] {
                gl.delete_buffer(b);
            }
            gl.delete_renderbuffer(self.depth);
            for t in [self.accum.tex, self.main].iter().chain(self.thumbs.iter()) {
                gl.delete_texture(*t);
            }
            for f in [self.accum.fbo, self.main_fbo].iter().chain(self.thumb_fbos.iter()) {
                gl.delete_framebuffer(*f);
            }
        }
    }
}
