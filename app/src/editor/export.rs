// The export: the timeline as it is now into a video file, on a thread, through
// srl_editor::export (the same as `srl-edit export`), with progress and Stop.

use super::{EditorOf, ED};
use crate::toast::toast_for;
use crate::{out_dir, AppWindow};
use slint::ComponentHandle;
use srl_editor::export::{export, Codec, Quality, Settings};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

static STOP: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

/// The export settings as the column has them.
fn settings(ui: &AppWindow) -> Settings {
    let s = ui.editor();
    Settings {
        codec: if s.get_export_codec() == 0 { Codec::Hevc } else { Codec::H264 },
        mp4: s.get_export_mp4(),
        quality: match s.get_export_quality() {
            3 => Quality::Size(s.get_size_mb().max(1) as f64),
            // Good, High, Original: 8, 4 and 0 steps coarser than the renders.
            q => Quality::Steps(8 - q.clamp(0, 2) as u8 * 4),
        },
        height: [None, Some(1080), Some(720), Some(480)][s.get_export_height().clamp(0, 3) as usize],
        fps: [Some(30), Some(60), Some(120), None][s.get_export_fps().clamp(0, 3) as usize],
        audio_kbit: [128, 192, 320][s.get_export_audio().clamp(0, 2) as usize],
        ten_bit: s.get_export_ten_bit(),
    }
}

/// Sets the column to `set` (a test step's preset).
pub(crate) fn show_settings(ui: &AppWindow, set: &Settings) {
    let s = ui.editor();
    s.set_export_codec((set.codec == Codec::H264) as i32);
    s.set_export_mp4(set.mp4);
    s.set_export_ten_bit(set.ten_bit);
    match set.quality {
        Quality::Size(mb) => {
            s.set_export_quality(3);
            s.set_size_mb(mb.round() as i32);
        }
        Quality::Steps(n) => s.set_export_quality(2 - (n / 4).min(2) as i32),
    }
    s.set_export_fps(match set.fps {
        Some(30) => 0,
        Some(120) => 2,
        None => 3,
        _ => 1,
    });
    s.set_export_height(match set.height {
        Some(1080) => 1,
        Some(720) => 2,
        Some(480) => 3,
        _ => 0,
    });
    s.set_export_audio(match set.audio_kbit {
        128 => 0,
        192 => 1,
        _ => 2,
    });
}

pub(super) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.editor().on_export({
        move || {
            let Some(ui) = weak.upgrade() else { return };
            let ext = settings(&ui).extension();
            let name = ED.with(|e| e.borrow().project.name.clone());
            let weak = weak.clone();
            std::thread::spawn(move || {
                let Some(path) = rfd::FileDialog::new()
                    .set_title("Export the video")
                    .set_directory(out_dir())
                    .set_file_name(format!("{name}.{ext}"))
                    .add_filter("Video", &[ext])
                    .save_file()
                else {
                    return;
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        start_export(&ui, path.with_extension(ext));
                    }
                });
            });
        }
    });
    ui.editor().on_stop_export(|| {
        if let Some(s) = STOP.lock().unwrap().as_ref() {
            s.store(true, Ordering::SeqCst);
        }
    });
}

/// Exports the timeline as it is now to `path`, with the chosen preset.
pub(crate) fn start_export(ui: &AppWindow, path: PathBuf) {
    if ui.editor().get_exporting() {
        return;
    }
    let p = ED.with(|e| e.borrow().project.clone());
    let set = settings(ui);
    let stop = Arc::new(AtomicBool::new(false));
    *STOP.lock().unwrap() = Some(stop.clone());
    ui.editor().set_exporting(true);
    ui.editor().set_export_progress(0.0);
    ui.editor().set_export_note("Getting ready…".into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let mut last = 0.0f32;
        let w = weak.clone();
        let started = std::time::Instant::now();
        let result = export(&p, &set, &path, &stop, &mut |n, total| {
            let f = n as f32 / total as f32;
            if f - last >= 0.005 || n == total {
                last = f;
                let w = w.clone();
                let left = started.elapsed().as_secs_f64() * (1.0 / f as f64 - 1.0);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = w.upgrade() {
                        ui.editor().set_export_progress(f);
                        ui.editor()
                            .set_export_note(format!("Exporting · {:.0} % · {left:.0} s left", f * 100.0).into());
                    }
                });
            }
        });
        let took = started.elapsed().as_secs_f64();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.editor().set_exporting(false);
            let note = match result {
                Ok(d) => {
                    let msg = format!(
                        "Exported {} ({:.1} MB, {}) in {took:.0} s",
                        d.path.display(),
                        d.bytes as f64 / 1e6,
                        (p.span().1 - p.span().0).label()
                    );
                    toast_for(&ui, "Export done", 3000);
                    eprintln!("app: export: {msg} with {}, drawn on the {}", d.encoder, d.drawn_on);
                    msg
                }
                Err(e) if e == "stopped" => "Export stopped".to_string(),
                Err(e) => {
                    eprintln!("app: export failed: {e}");
                    format!("Export failed: {e}")
                }
            };
            ui.editor().set_export_note(note.into());
        });
    });
}
