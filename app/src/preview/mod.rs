// The preview: the live picture on the graphics card (gpu.rs), or the CPU still without OpenGL (still.rs).

use crate::AppWindow;
use crate::StateOf;
use slint::ComponentHandle;
use slint::{ModelRc, VecModel};
mod corridor;
mod cpu_room;
pub(crate) mod cpu_scene;
pub(crate) mod gl;
mod gpu;
mod look;
mod shaders;
pub(crate) mod still;

use std::cell::RefCell;

thread_local! {
    pub(crate) static PREVIEW: RefCell<Option<still::Preview>> = const { RefCell::new(None) };
}

/// The live preview (gpu.rs): drawn into its own textures just before Slint
/// draws the window, every frame while it plays (asking for the next frame
/// after each one). Not while a video renders
/// (it holds still then) or on the Edit screen. Without OpenGL, the CPU still
/// (preview.rs) is shown instead.
/// Starts the preview: the CPU still's worker, and the live picture once Slint
/// has its OpenGL context.
pub(crate) fn start(ui: &AppWindow) {
    PREVIEW.with(|p| *p.borrow_mut() = Some(still::Preview::new(ui.as_weak())));
    live_preview(ui);
}

fn live_preview(ui: &AppWindow) {
    let weak = ui.as_weak();
    let gpu: std::rc::Rc<RefCell<Option<gpu::Gpu>>> = Default::default();
    let res = ui.window().set_rendering_notifier(move |state, api| {
        // The window has one notifier: the editor's viewer draws in it too.
        crate::editor::gpu_rendering(&state, api);
        let Some(ui) = weak.upgrade() else { return };
        let playing = |ui: &AppWindow| {
            ui.state().get_mode() == 0
                && ui.state().get_preview_on()
                && ui.state().get_motion_on()
                && !ui.state().get_rendering()
        };
        match state {
            slint::RenderingState::RenderingSetup => {
                let slint::GraphicsAPI::NativeOpenGL { get_proc_address } = api else {
                    eprintln!("preview: no OpenGL ({api:?}); showing the still");
                    return;
                };
                // SAFETY: Slint's own context, current on this thread during the callback.
                match unsafe { gpu::Gpu::new(get_proc_address) } {
                    Ok(g) => {
                        let main = g.main.0;
                        let thumbs: Vec<_> = g.thumbs.iter().map(|t| t.0).collect();
                        *gpu.borrow_mut() = Some(g);
                        still::GPU.store(true, std::sync::atomic::Ordering::Relaxed);
                        let weak = weak.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            let Some(ui) = weak.upgrade() else { return };
                            let img = |t, (w, h): (i32, i32)| unsafe {
                                // SAFETY: the textures live as long as the context (deleted at teardown).
                                slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(
                                    t,
                                    (w as u32, h as u32).into(),
                                )
                                .origin(slint::BorrowedOpenGLTextureOrigin::BottomLeft)
                                .build()
                            };
                            ui.state().set_gpu_image(img(main, gpu::MAIN));
                            ui.state().set_gpu_levels(ModelRc::new(VecModel::from(
                                thumbs.iter().map(|&t| img(t, gpu::THUMB)).collect::<Vec<_>>(),
                            )));
                            ui.state().set_gpu_ok(true);
                            ui.window().request_redraw();
                        });
                    }
                    Err(e) => eprintln!("preview: no live preview ({e}); showing the still"),
                }
            }
            slint::RenderingState::BeforeRendering => {
                if ui.state().get_mode() != 0 || !ui.state().get_loaded() {
                    return;
                }
                if let Some(g) = gpu.borrow_mut().as_mut() {
                    let s = ui.state().get_settings();
                    let view = gpu::View {
                        blur_on: s.blur_on,
                        samples: s.samples.max(1) as u32,
                        exposure: s.exposure,
                        fps: s.fps.max(1) as f32,
                        blur_aa: s.blur_aa,
                        soft_shutter: s.soft_shutter,
                        look: look::Look::of(&s),
                    };
                    g.frame(
                        view,
                        gpu::Motion {
                            show: ui.state().get_preview_on(),
                            playing: playing(&ui),
                            speed: ui.state().get_run_speed(),
                            strafe: ui.state().get_strafe(),
                            main_round: ui.state().get_preview_round(),
                            level_round: ui.state().get_level_round(),
                        },
                    );
                }
            }
            slint::RenderingState::AfterRendering => {
                crate::launch::after_frame(&ui);
                if gpu.borrow().is_some() && playing(&ui) {
                    ui.window().request_redraw();
                }
            }
            slint::RenderingState::RenderingTeardown => {
                if let Some(g) = gpu.borrow_mut().take() {
                    g.delete();
                }
                still::GPU.store(false, std::sync::atomic::Ordering::Relaxed);
                // Later, not now: Slint holds the window during teardown, and a
                // property change asks it for a redraw (on Windows a panic on
                // every close: "RefCell already mutably borrowed").
                let weak = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.state().set_gpu_ok(false);
                    }
                });
            }
            _ => {}
        }
    });
    if let Err(e) = res {
        eprintln!("preview: no live preview ({e:?}); showing the still");
        // No frame callbacks: no launch screen either.
        ui.state().set_loaded(true);
    }
}

/// Connects this part's callbacks in ui/state.slint.
pub(crate) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.state().on_preview_changed({
        let weak = weak.clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            let s = ui.state().get_settings();
            PREVIEW.with(|p| {
                if let Some(p) = p.borrow().as_ref() {
                    p.request(&s);
                }
            });
        }
    });
}
