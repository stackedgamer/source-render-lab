// The viewer: the picture at the playhead and playback across clips, both
// through the editor's compositor (the export's own plan, at 1280 px), drawn on
// the graphics card (gpu/) or, without OpenGL, on the processor.
// - Paused: the exact frame, decoded on a thread; stepping frame by frame
//   reuses the same decoder. While the playhead is dragged, the scrubbing copy
//   (srl_editor::media::scrub) is composed instead, at once, if it has the frames.
// - Playing: a thread follows the clock and composes the frame due; the
//   decoder for the next clip opens ahead of the cut. The sound is mixed
//   alongside and the sound card's clock leads (sound_out.rs, sound_card.rs).

use super::gpu;
use super::sound_card;
use super::sound_out::{self, Ring};
use super::{as_viewed, show_playhead, show_time, EditorOf, ED};
use crate::AppWindow;
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, Weak};
use srl_editor::compose::{self, plan, Frames, Picture, Titles};
use srl_editor::media::decode::Decoders;
use srl_editor::media::scrub;
use srl_editor::project::{Media, Project};
use srl_editor::time::Time;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SHOW_W: u32 = 1280;

type Copy = Arc<Mutex<Vec<Vec<u8>>>>;

#[derive(Clone)]
pub(crate) struct Viewer {
    ui: Weak<AppWindow>,
    /// Scrubbing copies per file, made once each.
    copies: Arc<Mutex<HashMap<PathBuf, Copy>>>,
    playing: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    /// The newest still asked for; older ones are dropped.
    still_gen: Arc<AtomicU64>,
    still: Arc<Mutex<(Option<Decoders>, Titles)>>,
    /// Titles at the scrubbing copy's size.
    copy_titles: Arc<Mutex<Titles>>,
}

/// The scrubbing copies as the compositor's pictures (when the project has the
/// copy's shape); `missing` once one hasn't the frame yet.
struct CopyFrames<'a> {
    copies: &'a HashMap<PathBuf, Copy>,
    missing: bool,
}

impl Frames for CopyFrames<'_> {
    fn frame(&mut self, m: &Media, t: Time, w: u32, h: u32) -> Option<Picture> {
        let jpeg = self.copies.get(&m.path).and_then(|c| c.lock().unwrap().get(scrub::index(t)).cloned());
        let img = jpeg.and_then(|j| image::load_from_memory_with_format(&j, image::ImageFormat::Jpeg).ok());
        match img.map(|i| i.to_rgba8()).filter(|i| i.dimensions() == (w, h)) {
            Some(i) => Some(Picture { w, h, rgba: Arc::new(i.into_raw()) }),
            None => {
                self.missing = true;
                None
            }
        }
    }
}

fn to_image(p: &Picture) -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&p.rgba, p.w, p.h))
}

impl Viewer {
    pub(crate) fn new(ui: Weak<AppWindow>) -> Viewer {
        Viewer {
            ui,
            copies: Arc::default(),
            playing: Arc::default(),
            still_gen: Arc::default(),
            still: Arc::default(),
            copy_titles: Arc::default(),
        }
    }

    /// Starts the file's scrubbing copy (once).
    pub(crate) fn prepare(&self, m: &Media) {
        if !m.video {
            return;
        }
        let copy = {
            let mut c = self.copies.lock().unwrap();
            if c.contains_key(&m.path) {
                return;
            }
            let copy: Copy = Arc::default();
            c.insert(m.path.clone(), copy.clone());
            copy
        };
        let m = m.clone();
        std::thread::spawn(move || {
            scrub::make(&m, |frames| {
                copy.lock().unwrap().extend(frames);
                true
            })
        });
    }

    /// Drops the file's scrubbing copy: a new render was written over it.
    pub(crate) fn forget(&self, path: &std::path::Path) {
        self.copies.lock().unwrap().remove(path);
    }

    pub(crate) fn is_playing(&self) -> bool {
        self.playing.lock().unwrap().is_some()
    }

    pub(crate) fn stop(&self) {
        if let Some(stop) = self.playing.lock().unwrap().take() {
            stop.store(true, Ordering::SeqCst);
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.editor().set_playing(false);
            ui.editor().set_stats("".into());
        }
    }

    /// The picture at `t` while paused.
    pub(crate) fn show(&self, p: &Project, t: Time, exact: bool) {
        for m in &p.media {
            self.prepare(m);
        }
        self.still_gen.fetch_add(1, Ordering::SeqCst);
        if !exact && self.show_copy(p, t) {
            return;
        }
        let gen = self.still_gen.load(Ordering::SeqCst);
        let (still_gen, still, ui, p) = (self.still_gen.clone(), self.still.clone(), self.ui.clone(), p.clone());
        std::thread::spawn(move || {
            let mut still = still.lock().unwrap();
            if still_gen.load(Ordering::SeqCst) != gen {
                return;
            }
            let (w, h) = compose::fit(&p, SHOW_W);
            let (dec, titles) = &mut *still;
            let dec = dec.get_or_insert_with(|| Decoders::new(w, h));
            if gpu::ready() {
                let plan = plan::plan(&p, t, w, h, dec, titles);
                if still_gen.load(Ordering::SeqCst) == gen {
                    gpu::submit(&ui, plan);
                }
                return;
            }
            let pic = compose::picture(&p, t, w, h, dec, titles);
            drop(still);
            let _ = slint::invoke_from_event_loop(move || {
                if still_gen.load(Ordering::SeqCst) == gen {
                    if let Some(ui) = ui.upgrade() {
                        ui.editor().set_frame(to_image(&pic));
                    }
                }
            });
        });
    }

    /// The picture at `t` from the scrubbing copies, if they have it.
    fn show_copy(&self, p: &Project, t: Time) -> bool {
        let Some(ui) = self.ui.upgrade() else { return false };
        let (w, h) = compose::fit(p, scrub::WIDTH);
        let copies = self.copies.lock().unwrap();
        let mut frames = CopyFrames { copies: &copies, missing: false };
        let plan = plan::plan(p, t, w, h, &mut frames, &mut self.copy_titles.lock().unwrap());
        if frames.missing {
            return false;
        }
        if gpu::ready() {
            gpu::submit(&self.ui, plan);
        } else {
            ui.editor().set_frame(to_image(&compose::draw_plan(&plan)));
        }
        true
    }

    /// Plays the timeline from `from` until the end or `stop`.
    pub(crate) fn play(&self, p: Project, from: Time) {
        self.stop();
        let end = p.duration();
        if end <= Time::ZERO {
            return;
        }
        let from = if from >= end - p.rate.frame() { Time::ZERO } else { from };
        let stop = Arc::new(AtomicBool::new(false));
        *self.playing.lock().unwrap() = Some(stop.clone());
        self.still_gen.fetch_add(1, Ordering::SeqCst);
        if let Some(ui) = self.ui.upgrade() {
            ui.editor().set_playing(true);
        }
        let (ui, playing) = (self.ui.clone(), self.playing.clone());
        let last = end - p.rate.frame();
        std::thread::spawn(move || {
            let (w, h) = compose::fit(&p, SHOW_W);
            let mut dec = Decoders::new(w, h);
            let mut titles = Titles::default();
            // On the graphics card the picture is handed over as a plan; on the processor drawn here.
            let on_gpu = gpu::ready();
            let first = p.rate.index(from);
            let fps = p.rate.fps();
            let ring = Arc::new(Ring::default());
            if on_gpu {
                gpu::playing::start(ring.clone());
            }
            let mut make = |n: i64, dec: &mut Decoders| {
                let plan = plan::plan(&p, p.rate.at(n), w, h, dec, &mut titles);
                if on_gpu {
                    gpu::playing::push((n - first) as f64 / fps, plan);
                    None
                } else {
                    Some(compose::draw_plan(&plan))
                }
            };
            let drawn0 = gpu::drawn();
            let ahead = if on_gpu { 2.0 / fps } else { 0.0 };
            let latest: Latest = Arc::default();
            let pending = Arc::new(AtomicBool::new(false));
            // The first frame before the clock starts, so ffmpeg's start-up isn't lateness.
            let mut pic = make(first, &mut dec);
            sound_out::mix_into(p.clone(), from, ring.clone(), stop.clone());
            let card = sound_card::open(ring.clone());
            let clock = ring;
            let t0 = Instant::now();
            let (mut n, mut shown) = (first, 0u64);
            loop {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let t = p.rate.at(n);
                *latest.lock().unwrap() = Some((pic, t));
                shown += 1;
                if !pending.swap(true, Ordering::SeqCst) {
                    let (latest, pending, ui) = (latest.clone(), pending.clone(), ui.clone());
                    let secs = t0.elapsed().as_secs_f64().max(0.001);
                    let n = if on_gpu { gpu::drawn() - drawn0 } else { shown };
                    let stats = format!("Playing: {:.0} of {fps:.0} frames a second shown", n as f64 / secs);
                    let _ = slint::invoke_from_event_loop(move || {
                        pending.store(false, Ordering::SeqCst);
                        let Some((pic, t)) = latest.lock().unwrap().take() else { return };
                        let Some(ui) = ui.upgrade() else { return };
                        if !ui.editor().get_playing() {
                            return;
                        }
                        if let Some(pic) = pic {
                            ui.editor().set_frame(to_image(&pic));
                        }
                        ui.editor().set_stats(stats.into());
                        ED.with(|e| e.borrow_mut().playhead = t);
                        let end = ED.with(|e| e.borrow().project.duration());
                        show_time(&ui, t, end);
                    });
                }
                // The next frame due by the clock (frames the window couldn't keep up with are skipped);
                // on the graphics card made this far ahead and queued (gpu/playing.rs).
                let due = first + ((clock.secs() + ahead) * fps) as i64 + 1;
                n = due.max(n + 1);
                while clock.secs() + ahead < (n - first) as f64 / fps && !stop.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                let t = p.rate.at(n);
                if t >= end {
                    break;
                }
                for (m, src) in compose::upcoming(&p, t, Time::from_secs(0.7)) {
                    dec.prepare(m, src);
                }
                pic = make(n, &mut dec);
            }
            // The last pictures queued are still to be shown.
            while on_gpu && gpu::playing::queued() > 0 && !stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            gpu::playing::stop(&clock);
            drop(card);
            let ended = !stop.load(Ordering::SeqCst);
            let _ = slint::invoke_from_event_loop(move || {
                if !ended {
                    return;
                }
                *playing.lock().unwrap() = None;
                if let Some(ui) = ui.upgrade() {
                    ui.editor().set_playing(false);
                    ui.editor().set_stats("".into());
                    ED.with(|e| e.borrow_mut().playhead = last);
                    show_playhead(&ui, true);
                }
            });
        });
    }
}

pub(super) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.editor().on_play_pause({
        let weak = weak.clone();
        move || {
            let v = super::viewer();
            if v.is_playing() {
                v.stop();
                if let Some(ui) = weak.upgrade() {
                    show_playhead(&ui, true);
                }
                return;
            }
            let (p, t) = ED.with(|e| (e.borrow().project.clone(), e.borrow().playhead));
            if let Some(ui) = weak.upgrade() {
                v.play(as_viewed(&ui, p), t);
            }
        }
    });
    // Effects on or off in the viewer: the picture again (playing goes on from where it is).
    ui.editor().on_effects_toggle({
        let weak = weak.clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.editor().set_effects(!ui.editor().get_effects());
            let v = super::viewer();
            if v.is_playing() {
                let (p, t) = ED.with(|e| (e.borrow().project.clone(), e.borrow().playhead));
                v.play(as_viewed(&ui, p), t);
            } else {
                show_playhead(&ui, true);
            }
        }
    });
    ui.editor().on_seek({
        let weak = weak.clone();
        move |secs, released| {
            if let Some(ui) = weak.upgrade() {
                seek(&ui, |_, _| Time::from_secs(secs as f64), released);
            }
        }
    });
    ui.editor().on_step({
        let weak = weak.clone();
        move |frames| {
            if let Some(ui) = weak.upgrade() {
                seek(&ui, |p, t| t + Time(p.rate.frame().0 * frames as i64), true);
            }
        }
    });
    ui.editor().on_jump(move |secs| {
        if let Some(ui) = weak.upgrade() {
            seek(&ui, |_, t| t + Time::from_secs(secs as f64), true);
        }
    });
}

/// Moves the playhead (on a frame, within the timeline) and shows the picture there.
pub(crate) fn seek(ui: &AppWindow, to: impl FnOnce(&Project, Time) -> Time, exact: bool) {
    super::viewer().stop();
    ED.with(|e| {
        let mut e = e.borrow_mut();
        let t = to(&e.project, e.playhead);
        // The last frame at most: at the very end nothing shows.
        let last = (e.project.duration() - e.project.rate.frame()).max(Time::ZERO);
        let t = e.project.rate.snap(t).clamp(Time::ZERO, last);
        e.playhead = t;
    });
    show_playhead(ui, exact);
}

/// The newest frame made while playing, for the window: its picture (none when
/// the graphics card draws it) and time.
type Latest = Arc<Mutex<Option<(Option<Picture>, Time)>>>;
