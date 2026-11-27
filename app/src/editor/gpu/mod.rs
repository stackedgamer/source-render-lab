// The viewer's picture on the graphics card, in Slint's own OpenGL context:
// the viewer's threads hand over plans (srl_editor::compose::plan; while
// playing, queued by time: playing.rs), and just before Slint draws the window
// the one to show is drawn (run.rs) into a texture
// the viewer's image shows. The same plan and tables as the processor, so the
// picture matches the export (`check`). Without OpenGL 3.3 (or ES 3.0 with
// float targets), or with SRL_EDITOR_CPU set, `ready()` stays false and the
// viewer draws on the processor.
//
// Hooked into the window's one rendering notifier (preview/mod.rs calls `rendering`).

pub(crate) mod playing;
mod run;
mod shaders;

use super::EditorOf;
use crate::preview::gl::{restore, save};
use crate::AppWindow;
use run::{Drawer, Tex};
use slint::{ComponentHandle, Weak};
use srl_editor::compose::Plan;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Mutex;
use std::time::Instant;

static READY: AtomicBool = AtomicBool::new(false);
/// Pictures drawn so far (playback counts what it shows by these).
static DRAWN: AtomicU64 = AtomicU64::new(0);
/// The newest plan to show.
static PENDING: Mutex<Option<Plan>> = Mutex::new(None);
/// A plan to draw and send back as pixels instead of showing (`check`).
static CHECK: Mutex<Option<(Plan, Sender<Vec<u8>>)>> = Mutex::new(None);

struct State {
    drawer: Drawer,
    /// The textures the viewer's image can show, by size (made once each).
    displays: HashMap<(i32, i32), Tex>,
    /// The size of the one the image shows now.
    shown: Option<(i32, i32)>,
    timing: Option<Timing>,
}

/// Measured while SRL_EDITOR_TIMING is set: printed every 2 s.
struct Timing {
    since: Instant,
    drawn: u32,
    cpu: f64,
    gpu: f64,
    query: Option<glow::Query>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static UI: RefCell<Option<Weak<AppWindow>>> = const { RefCell::new(None) };
}

/// Can the viewer hand its pictures here?
pub(crate) fn ready() -> bool {
    READY.load(Ordering::Relaxed)
}

/// Pictures drawn so far.
pub(crate) fn drawn() -> u64 {
    DRAWN.load(Ordering::Relaxed)
}

/// Shows `plan` at the window's next redraw (any thread; a newer one replaces it).
pub(crate) fn submit(ui: &Weak<AppWindow>, plan: Plan) {
    *PENDING.lock().unwrap() = Some(plan);
    redraw(ui);
}

/// Draws `plan` at the next redraw and sends its pixels back (top row first).
pub(crate) fn check(ui: &Weak<AppWindow>, plan: Plan, back: Sender<Vec<u8>>) {
    *CHECK.lock().unwrap() = Some((plan, back));
    redraw(ui);
}

fn redraw(ui: &Weak<AppWindow>) {
    let ui = ui.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = ui.upgrade() {
            ui.window().request_redraw();
        }
    });
}

/// Remembers the window (for setting the viewer's image).
pub(crate) fn start(ui: &AppWindow) {
    UI.with(|u| *u.borrow_mut() = Some(ui.as_weak()));
}

/// The window's rendering notifier, for the editor's part.
pub(crate) fn rendering(state: &slint::RenderingState, api: &slint::GraphicsAPI) {
    match state {
        slint::RenderingState::RenderingSetup => {
            let slint::GraphicsAPI::NativeOpenGL { get_proc_address } = api else { return };
            // SAFETY: Slint's own context, current on this thread during the callback.
            match unsafe { setup(get_proc_address) } {
                Ok(s) => {
                    STATE.with(|st| *st.borrow_mut() = Some(s));
                    READY.store(true, Ordering::Relaxed);
                }
                Err(e) => eprintln!("editor viewer: drawing on the processor ({e})"),
            }
        }
        slint::RenderingState::BeforeRendering => STATE.with(|st| {
            if let Some(s) = st.borrow_mut().as_mut() {
                // SAFETY: as above; the state Slint relies on is put back.
                unsafe { before_rendering(s) }
            }
        }),
        // While playing every refresh is drawn: the queue says which picture is due.
        slint::RenderingState::AfterRendering if playing::active() => {
            if let Some(ui) = UI.with(|u| u.borrow().clone()).and_then(|u| u.upgrade()) {
                ui.window().request_redraw();
            }
        }
        slint::RenderingState::RenderingTeardown => {
            READY.store(false, Ordering::Relaxed);
            if let Some(mut s) = STATE.with(|st| st.borrow_mut().take()) {
                // SAFETY: as above.
                unsafe {
                    use glow::HasContext;
                    for t in s.displays.values() {
                        s.drawer.gl.delete_framebuffer(t.fbo);
                        s.drawer.gl.delete_texture(t.tex);
                    }
                    s.drawer.delete();
                }
            }
        }
        _ => {}
    }
}

unsafe fn setup(get_proc_address: &dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void) -> Result<State, String> {
    use glow::HasContext;
    if std::env::var_os("SRL_EDITOR_CPU").is_some() {
        return Err("SRL_EDITOR_CPU is set".into());
    }
    let gl = glow::Context::from_loader_function_cstr(|s| get_proc_address(s));
    let v = gl.version().clone();
    if (!v.is_embedded && (v.major, v.minor) < (3, 3)) || (v.is_embedded && v.major < 3) {
        return Err(format!("OpenGL {}.{} is too old (3.3 or ES 3.0 needed)", v.major, v.minor));
    }
    let header = if v.is_embedded {
        "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\n"
    } else {
        "#version 330 core\n"
    };
    let saved = save(&gl);
    let timing = std::env::var_os("SRL_EDITOR_TIMING").map(|_| Timing {
        since: Instant::now(),
        drawn: 0,
        cpu: 0.0,
        gpu: 0.0,
        query: gl.create_query().ok(),
    });
    let r = Drawer::new(gl, header);
    match &r {
        Ok(d) => restore(&d.gl, &saved),
        Err(_) => restore(&glow::Context::from_loader_function_cstr(|s| get_proc_address(s)), &saved),
    }
    Ok(State { drawer: r?, displays: HashMap::new(), shown: None, timing })
}

unsafe fn before_rendering(s: &mut State) {
    use glow::HasContext;
    let check = CHECK.lock().unwrap().take();
    let plan = playing::due().or_else(|| PENDING.lock().unwrap().take());
    if check.is_none() && plan.is_none() {
        return;
    }
    let started = Instant::now();
    let saved = save(&s.drawer.gl);
    if let Some(q) = s.timing.as_ref().and_then(|t| t.query) {
        s.drawer.gl.begin_query(glow::TIME_ELAPSED, q);
    }
    if let Some((plan, back)) = check {
        match s.drawer.run(&plan) {
            Ok(t) => {
                let _ = back.send(s.drawer.read(&t));
            }
            Err(e) => eprintln!("editor viewer: {e}"),
        }
    }
    if let Some(plan) = plan {
        if let Err(e) = show(s, &plan) {
            eprintln!("editor viewer: {e}");
        }
    }
    if let Some(t) = s.timing.as_mut() {
        if let Some(q) = t.query {
            s.drawer.gl.end_query(glow::TIME_ELAPSED);
            // Waits for the card: only when measuring.
            t.gpu += s.drawer.gl.get_query_parameter_u32(q, glow::QUERY_RESULT) as f64 * 1e-9;
        }
        t.cpu += started.elapsed().as_secs_f64();
        t.drawn += 1;
        let secs = t.since.elapsed().as_secs_f64();
        if secs >= 2.0 {
            let d = t.drawn.max(1) as f64;
            eprintln!(
                "editor viewer: {:.0} pictures a second drawn; a picture: {:.2} ms graphics card, {:.2} ms CPU (uploads included)",
                t.drawn as f64 / secs,
                t.gpu * 1000.0 / d,
                t.cpu * 1000.0 / d
            );
            (t.since, t.drawn, t.cpu, t.gpu) = (Instant::now(), 0, 0.0, 0.0);
        }
    }
    restore(&s.drawer.gl, &saved);
}

/// Draws `plan` into the display texture of its size, and points the viewer's image at it when that changed.
unsafe fn show(s: &mut State, plan: &Plan) -> Result<(), String> {
    let size = (plan.w as i32, plan.h as i32);
    let pic = s.drawer.run(plan)?;
    let display = match s.displays.get(&size) {
        Some(d) => *d,
        None => {
            let d = s.drawer.display(size.0, size.1)?;
            s.displays.insert(size, d);
            d
        }
    };
    s.drawer.show(&pic, &display);
    DRAWN.fetch_add(1, Ordering::Relaxed);
    if s.shown != Some(size) {
        s.shown = Some(size);
        let tex = display.tex.0;
        let ui = UI.with(|u| u.borrow().clone());
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = ui.and_then(|u| u.upgrade()) else { return };
            // SAFETY: the display textures live as long as the context (deleted at teardown).
            let img = unsafe {
                slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(tex, (size.0 as u32, size.1 as u32).into())
                    .origin(slint::BorrowedOpenGLTextureOrigin::TopLeft)
                    .build()
            };
            ui.editor().set_frame(img);
            ui.window().request_redraw();
        });
    }
    Ok(())
}

/// The picture at `t`, w wide, drawn here and on the processor (as the
/// export draws it) and compared: prints the largest difference of any value
/// and how many differ, and saves both as PNGs in `dir` if given. On a thread.
pub(crate) fn compare(
    ui: Weak<AppWindow>,
    p: srl_editor::project::Project,
    t: srl_editor::time::Time,
    w: u32,
    dir: Option<std::path::PathBuf>,
) {
    use srl_editor::compose::{self, Titles};
    std::thread::spawn(move || {
        let (w, h) = compose::fit(&p, w);
        let mut dec = srl_editor::media::decode::Decoders::new(w, h);
        let plan = compose::plan::plan(&p, t, w, h, &mut dec, &mut Titles::default());
        let cpu = compose::draw_plan(&plan);
        let (tx, rx) = std::sync::mpsc::channel();
        check(&ui, plan, tx);
        let Ok(gpu) = rx.recv_timeout(std::time::Duration::from_secs(10)) else {
            eprintln!("test: gpu-check: nothing drawn (no OpenGL?)");
            return;
        };
        let (mut most, mut differ, mut sum) = (0u8, 0usize, 0u64);
        for (a, b) in cpu.rgba.iter().zip(&gpu) {
            let d = a.abs_diff(*b);
            most = most.max(d);
            differ += (d > 0) as usize;
            sum += d as u64;
        }
        let n = gpu.len().max(1);
        eprintln!(
            "test: gpu-check {w}x{h} at {:.3} s: largest difference {most} of 255, {:.4} % of values differ, mean {:.5}",
            t.secs(),
            differ as f64 * 100.0 / n as f64,
            sum as f64 / n as f64
        );
        if let Some(dir) = dir {
            let save = |name: &str, v: Vec<u8>| {
                let _ = image::RgbaImage::from_raw(w, h, v).map(|i| i.save(dir.join(name)));
            };
            save("cpu.png", cpu.rgba.to_vec());
            save("gpu.png", gpu);
        }
    });
}
