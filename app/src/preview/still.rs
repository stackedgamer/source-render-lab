// The preview without a graphics card: the CPU test scene (scene.rs) as a
// still picture. Normally the live preview (gpu.rs) is shown and this does
// nothing; it's for a PC where Slint can't draw with OpenGL.
//
// Drawn in the background: the newest request wins and stops an older one
// mid-way, so dragging a slider never queues up work. A half-size picture
// comes first (fast), then the full one, then the five blur levels.

use super::cpu_scene::{self as scene, Blur};
use crate::{AppWindow, Settings, StateOf};
use slint::{Image, ModelRc, Rgb8Pixel, SharedPixelBuffer, VecModel, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// The live preview is running: nothing to draw here.
pub static GPU: AtomicBool = AtomicBool::new(false);

// The preview shows at about 800 px wide; 960 x 540 is sharp there.
const W: usize = 960;
const H: usize = 540;
const THUMB_W: usize = 320;
const THUMB_H: usize = 180;
/// The five blur lengths of the strip under the preview.
pub const LEVELS: [(bool, f64); 5] = [(false, 0.25), (true, 0.125), (true, 0.25), (true, 0.5), (true, 1.0)];

#[derive(Clone, PartialEq)]
struct Req {
    on: bool,
    samples: u32,
    exposure_milli: i64,
    fps: u32,
}

/// The newest request (with a generation count) and the signal to the worker.
type Slot = Arc<(Mutex<(u64, Option<Req>)>, Condvar)>;

#[derive(Clone)]
pub struct Preview {
    slot: Slot,
}

fn fps_of(s: &Settings) -> u32 {
    s.fps.max(1) as u32
}

fn image(rgb: &[u8], w: usize, h: usize) -> Image {
    Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(rgb, w as u32, h as u32))
}

impl Preview {
    pub fn new(ui: Weak<AppWindow>) -> Self {
        let slot: Slot = Arc::new((Mutex::new((0, None)), Condvar::new()));
        let worker = slot.clone();
        std::thread::spawn(move || {
            let mut done: Option<Req> = None;
            let mut thumbs_for: Option<(u32, u32)> = None;
            loop {
                let (gen, req) = {
                    let (m, cv) = &*worker;
                    let mut g = m.lock().unwrap();
                    while g.1.is_none() || g.1.as_ref() == done.as_ref() {
                        g = cv.wait(g).unwrap();
                    }
                    (g.0, g.1.clone().unwrap())
                };
                if GPU.load(Ordering::Relaxed) {
                    done = Some(req);
                    continue;
                }
                let newer = || worker.0.lock().unwrap().0 != gen || GPU.load(Ordering::Relaxed);
                let blur = |on: bool, e: f64| Blur {
                    at: 0.0,
                    max_traced: scene::MAX_TRACED,
                    on,
                    samples: req.samples,
                    exposure: e,
                    fps: req.fps as f64,
                };
                // Cancelled: forget what was done, since the picture on screen may now be
                // half of the cancelled one. Otherwise going back to the setting done
                // before (A, B, back to A while B draws) left B's picture showing.
                let still = blur(req.on, req.exposure_milli as f64 / 1000.0);
                let Some(half) = scene::render(&still, W / 2, H / 2, &newer) else {
                    done = None;
                    continue;
                };
                send_rgb(&ui, half, W / 2, H / 2);
                let Some(full) = scene::render(&still, W, H, &newer) else {
                    done = None;
                    continue;
                };
                send_rgb(&ui, full, W, H);
                if thumbs_for != Some((req.samples, req.fps)) {
                    let mut imgs = vec![];
                    for &(on, e) in LEVELS.iter() {
                        match scene::render(&blur(on, e), THUMB_W, THUMB_H, &newer) {
                            Some(rgb) => imgs.push(rgb),
                            None => break,
                        }
                    }
                    if imgs.len() == LEVELS.len() {
                        thumbs_for = Some((req.samples, req.fps));
                        let ui = ui.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            let Some(ui) = ui.upgrade() else { return };
                            let v: Vec<Image> = imgs.iter().map(|t| image(t, THUMB_W, THUMB_H)).collect();
                            ui.state().set_level_images(ModelRc::new(VecModel::from(v)));
                        });
                    }
                }
                done = Some(req);
            }
        });
        Preview { slot }
    }

    pub fn request(&self, s: &Settings) {
        let req = Req {
            on: s.blur_on,
            samples: s.samples.max(1) as u32,
            exposure_milli: (s.exposure as f64 * 1000.0).round() as i64,
            fps: fps_of(s),
        };
        let (m, cv) = &*self.slot;
        let mut g = m.lock().unwrap();
        if g.1.as_ref() == Some(&req) {
            return;
        }
        g.0 += 1;
        g.1 = Some(req);
        cv.notify_one();
    }
}

fn send_rgb(ui: &Weak<AppWindow>, rgb: Vec<u8>, w: usize, h: usize) {
    let ui = ui.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = ui.upgrade() {
            ui.state().set_preview_image(image(&rgb, w, h));
        }
    });
}
