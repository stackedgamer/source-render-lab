// Getting the drawn overlays out: into a file the capture layer's own ffmpeg lays over the video, and into <out>.overlay.mov.

use crate::error::{Kind, RenderError, Result};
use crate::game::install::tool;
use crate::overlay::data::{Shown, Values};
use crate::overlay::draw::{Has, Painter};
use crate::overlay::paint::unpremultiply;
use crate::overlay::prims::Area;
use crate::overlay::Overlays;
use crate::session::Session;
use crate::settings::Settings;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

/// The overlays of one render: the strip the video's encoder lays over it,
/// drawn before the game starts, and the separate file, drawn on a thread
/// while the game records.
#[derive(Default)]
pub struct Feeds {
    /// The render failed or was stopped: the separate file stops at once.
    abort: Arc<AtomicBool>,
    /// The video's overlay frames, removed once the render ends.
    strip: Option<PathBuf>,
    file: Option<(PathBuf, JoinHandle<std::result::Result<(), String>>)>,
}

/// What a frame shows and where: shared by the feeds.
struct Job {
    overlays: Overlays,
    width: u32,
    height: u32,
    has: Has,
    frames: Vec<Values>,
    area: Area,
}

impl Job {
    fn painter(&self) -> std::result::Result<Painter, String> {
        Painter::new(&self.overlays, self.width, self.height, self.has)
    }

    /// Frame i's pixels (straight RGBA over the area).
    fn frame(&self, p: &mut Painter, canvas: &mut Pixmap, i: usize) {
        p.draw(&self.frames[i], self.area, canvas);
        unpremultiply(canvas.data_mut());
    }
}

/// The file the separate overlays go to: <out>.overlay.mov.
pub fn file_path(stem: &Path) -> PathBuf {
    with_suffix(stem, ".overlay.mov")
}

fn with_suffix(stem: &Path, suffix: &str) -> PathBuf {
    let mut p = stem.as_os_str().to_owned();
    p.push(suffix);
    PathBuf::from(p)
}

impl Feeds {
    /// Starts the overlays of a render of `frames` frames, if it has any.
    /// Returns the feeds and the layer's ffmpeg arguments (with the overlays
    /// laid over the video when they go into it).
    pub fn start(
        s: &mut Session,
        settings: &Settings,
        shown: impl FnOnce(&Settings, u64) -> std::result::Result<Shown, String>,
        frames: u64,
        stem: &Path,
        capture_args: String,
    ) -> Result<(Feeds, String)> {
        let mut feeds = Feeds::default();
        if !settings.overlays.any() || frames == 0 {
            return Ok((feeds, capture_args));
        }
        let Shown { values, has } = shown(settings, frames)
            .map_err(|e| RenderError::new(Kind::Internal, format!("reading the overlays' data: {e}")))?;
        if settings.overlays.keys.is_some() && !has.keys {
            s.say(
                "overlays: no keys recorded in this clip (SourceTV, or the recorder was spectating): no keys overlay",
            );
        }
        if settings.overlays.gap.is_some() && !has.gap {
            s.say("overlays: the gap is for races (\"replays\"): no gap overlay");
        }
        let bad = |e: String| RenderError::new(Kind::BadJob, e);
        let mut painter = Painter::new(&settings.overlays, settings.width, settings.height, has).map_err(bad)?;
        let Some(area) = painter.area(&values).filter(|_| !painter.is_empty()) else {
            s.say("overlays: nothing to draw");
            return Ok((feeds, capture_args));
        };
        s.say(format!(
            "overlays: {}x{} at {},{} of the video, {}",
            area.w,
            area.h,
            area.x,
            area.y,
            settings.overlay_output.name()
        ));
        let job = Arc::new(Job {
            overlays: settings.overlays.clone(),
            width: settings.width,
            height: settings.height,
            has,
            frames: values,
            area,
        });
        let ffmpeg = tool(&s.lab, "ffmpeg");
        let mut args = capture_args;
        if settings.overlay_output.in_video() {
            if settings.hash || !settings.capture_args.is_empty() {
                s.say("overlays: not drawn into the video (hash or capture_args set)");
            } else {
                // Absolute: the game's ffmpeg runs in the game's folder.
                let strip = with_suffix(stem, ".overlay-strip.mov");
                let strip = std::path::absolute(&strip).unwrap_or(strip);
                let path = strip.to_str().filter(|p| !p.contains('"')).ok_or_else(|| {
                    RenderError::new(Kind::BadJob, "the output's path can't hold a double quote with overlays")
                })?;
                let began = Instant::now();
                feeds.strip = Some(strip.clone());
                encode(&job, &ffmpeg, settings.fps, &strip, &strip_args(), &|| s.stopped())
                    .map_err(|e| RenderError::new(Kind::Encoder, format!("the overlays for the video: {e}")))?;
                s.say(format!("overlays: {} frames drawn in {:.1} s", job.frames.len(), began.elapsed().as_secs_f64()));
                args = over_video(&args, area, path, settings.bit_depth == 10);
            }
        }
        if settings.overlay_output.in_file() {
            let out = file_path(stem);
            let (job, abort, o) = (job.clone(), feeds.abort.clone(), out.clone());
            let fps = settings.fps;
            let file_args = prores_args(&job);
            feeds.file = Some((
                out,
                std::thread::spawn(move || {
                    encode(&job, &ffmpeg, fps, &o, &file_args, &|| abort.load(Ordering::Relaxed))
                }),
            ));
        }
        Ok((feeds, args))
    }

    /// After the recording: waits for the separate file. Returns it, if one was written.
    pub fn finish(mut self, s: &mut Session) -> Result<Option<PathBuf>> {
        if self.strip.is_some() {
            s.say("overlays: drawn into the video");
        }
        let Some((path, f)) = self.file.take() else { return Ok(None) };
        if !f.is_finished() {
            s.say("waiting for the overlay file");
        }
        while !f.is_finished() {
            if s.stopped() {
                self.abort.store(true, Ordering::Relaxed);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        match f.join() {
            Ok(Ok(())) => {
                s.say(format!("wrote {}", path.display()));
                Ok(Some(path))
            }
            Ok(Err(e)) => Err(RenderError::new(Kind::Output, format!("the overlay file: {e}"))),
            Err(_) => Err(RenderError::new(Kind::Internal, "the overlay drawing stopped (a bug)")),
        }
    }
}

impl Drop for Feeds {
    /// The render is over (done, failed or stopped): the separate file ends
    /// at once if still drawing, and the strip goes.
    fn drop(&mut self) {
        self.abort.store(true, Ordering::Relaxed);
        if let Some((_, f)) = self.file.take() {
            let _ = f.join();
        }
        if let Some(strip) = self.strip.take() {
            let _ = std::fs::remove_file(strip);
        }
    }
}

/// The layer's ffmpeg arguments with the overlay strip as a second input,
/// converted to the video's colours (BT.709, limited range, as the layer's
/// shader does) and laid over it, frame by frame by their timestamps (past
/// the strip's end, its last frame). An encoder's own -vf (VAAPI's upload)
/// goes after. The layer splits the arguments at spaces outside double
/// quotes, so the graph has none.
fn over_video(args: &str, a: Area, strip: &str, ten_bit: bool) -> String {
    let mut rest = vec![];
    let mut after = String::new();
    let mut words = args.split_whitespace();
    while let Some(w) = words.next() {
        if w == "-vf" {
            after = format!(",{}", words.next().unwrap_or_default());
        } else {
            rest.push(w);
        }
    }
    // At 10 bits the video stays 10-bit through the overlay (the encoder's
    // -pix_fmt then only reorders the samples).
    let (o, v) = if ten_bit { ("yuva420p10le", "yuv420p10") } else { ("yuva420p", "yuv420") };
    format!(
        "-i \"{strip}\" -filter_complex [1:v]scale=out_color_matrix=bt709:out_range=tv,format={o}[o];\
         [0:v][o]overlay=x={}:y={}:eof_action=repeat:format={v}{after}[v] -map [v] {}",
        a.x,
        a.y,
        rest.join(" ")
    )
}

/// The strip: the area only, lossless with its alpha (QuickTime Animation,
/// cheap on mostly transparent pixels).
fn strip_args() -> Vec<String> {
    ["-c:v", "qtrle", "-pix_fmt", "argb"].map(String::from).to_vec()
}

/// The separate file: full frame, ProRes 4444 with alpha (decisions/0016-overlays.md).
fn prores_args(job: &Job) -> Vec<String> {
    let a = job.area;
    let pad = format!(
        "pad={}:{}:{}:{}:color=black@0,scale=out_color_matrix=bt709:out_range=tv,format=yuva444p10le",
        job.width, job.height, a.x, a.y
    );
    let words = ["-vf", &pad, "-c:v", "prores_aw", "-profile:v", "4", "-vendor", "apl0"];
    let colour = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"];
    words.iter().chain(colour.iter()).map(|w| w.to_string()).collect()
}

/// Draws every frame into ffmpeg writing `out` with `output_args`; stops
/// (and removes `out`) when `stop` says so.
fn encode(
    job: &Job,
    ffmpeg: &Path,
    fps: u32,
    out: &Path,
    output_args: &[String],
    stop: &dyn Fn() -> bool,
) -> std::result::Result<(), String> {
    let a = job.area;
    let mut child = crate::child::command(ffmpeg)
        .args(["-hide_banner", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba"])
        .args(["-video_size", &format!("{}x{}", a.w, a.h), "-framerate", &fps.to_string(), "-i", "-"])
        .args(output_args)
        .arg(out)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't start ffmpeg: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("no pipe to ffmpeg")?;
    let mut painter = job.painter()?;
    let mut canvas = Pixmap::new(a.w, a.h).ok_or("no canvas")?;
    let mut failed = None;
    for i in 0..job.frames.len() {
        if stop() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(out);
            return Err("stopped".into());
        }
        job.frame(&mut painter, &mut canvas, i);
        if let Err(e) = stdin.write_all(canvas.data()) {
            failed = Some(e.to_string());
            break;
        }
    }
    drop(stdin);
    let mut err = String::new();
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut err);
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() || failed.is_some() {
        let tail: String = err.trim().chars().rev().take(400).collect::<Vec<_>>().into_iter().rev().collect();
        return Err(format!("ffmpeg failed: {}", if tail.is_empty() { failed.unwrap_or_default() } else { tail }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_input_goes_before_the_encoder() {
        let a = Area { x: 100, y: 200, w: 300, h: 40 };
        let strip = "/videos/My Clips/a.overlay-strip.mov";
        let args = over_video("-vaapi_device /dev/dri/renderD128 -vf hwupload -c:v hevc_vaapi", a, strip, false);
        assert!(args.starts_with("-i \"/videos/My Clips/a.overlay-strip.mov\" -filter_complex "), "{args}");
        assert!(args.contains("overlay=x=100:y=200:eof_action=repeat:format=yuv420,hwupload[v] -map [v] -vaapi_device"));
        assert!(!args.contains("-vf"));
        assert_eq!(args.split_whitespace().filter(|w| w.starts_with("[1:v]")).count(), 1);
        let deep = over_video("-c:v hevc_nvenc -pix_fmt p010le", a, strip, true);
        assert!(deep.contains("format=yuva420p10le[o]") && deep.contains("format=yuv420p10[v]"), "{deep}");
    }
}
