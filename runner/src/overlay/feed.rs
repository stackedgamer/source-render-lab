// Getting the drawn overlays out: into the capture layer's own ffmpeg over a local socket, and into <out>.overlay.mov.

use crate::error::{Kind, RenderError, Result};
use crate::game::install::tool;
use crate::overlay::data::{Track, Values};
use crate::overlay::draw::Painter;
use crate::overlay::paint::unpremultiply;
use crate::overlay::prims::Area;
use crate::overlay::Overlays;
use crate::session::Session;
use crate::settings::Settings;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use tiny_skia::Pixmap;

/// The overlays of one render, drawn on threads while the game records.
#[derive(Default)]
pub struct Feeds {
    /// The recording is over: the video feed stops once ffmpeg stops reading.
    done: Arc<AtomicBool>,
    /// The render failed or was stopped: both feeds stop at once.
    abort: Arc<AtomicBool>,
    video: Option<JoinHandle<std::result::Result<u64, String>>>,
    file: Option<(PathBuf, JoinHandle<std::result::Result<(), String>>)>,
}

/// What a frame shows and where: shared by the feeds.
struct Job {
    overlays: Overlays,
    width: u32,
    height: u32,
    keys: bool,
    speed: bool,
    frames: Vec<Values>,
    area: Area,
}

impl Job {
    fn painter(&self) -> std::result::Result<Painter, String> {
        Painter::new(&self.overlays, self.width, self.height, self.keys, self.speed)
    }

    /// Frame i's pixels (straight RGBA over the area); past the end, the last frame.
    fn frame(&self, p: &mut Painter, canvas: &mut Pixmap, i: u64) {
        let v = self.frames[(i as usize).min(self.frames.len() - 1)];
        p.draw(&v, self.area, canvas);
        unpremultiply(canvas.data_mut());
    }
}

/// The file the separate overlays go to: <out>.overlay.mov.
pub fn file_path(stem: &Path) -> PathBuf {
    let mut p = stem.as_os_str().to_owned();
    p.push(".overlay.mov");
    PathBuf::from(p)
}

impl Feeds {
    /// Starts the overlays of a render of `frames` frames, if it has any.
    /// Returns the feeds and the layer's ffmpeg arguments (with the overlays
    /// laid over the video when they go into it).
    pub fn start(
        s: &mut Session,
        settings: &Settings,
        track: impl FnOnce() -> std::result::Result<Track, String>,
        frames: u64,
        stem: &Path,
        capture_args: String,
    ) -> Result<(Feeds, String)> {
        let mut feeds = Feeds::default();
        if !settings.overlays.any() || frames == 0 {
            return Ok((feeds, capture_args));
        }
        let track =
            track().map_err(|e| RenderError::new(Kind::Internal, format!("reading the overlays' data: {e}")))?;
        let (keys, speed) = (track.buttons.is_some(), track.pos.is_some());
        if settings.overlays.keys.is_some() && !keys {
            s.say(
                "overlays: no keys recorded in this clip (SourceTV, or the recorder was spectating): no keys overlay",
            );
        }
        let values = if settings.speed.is_on() {
            track.frames_slowed(settings.fps, frames, &settings.speed)
        } else {
            track.frames(settings.fps, frames)
        };
        let bad = |e: String| RenderError::new(Kind::BadJob, e);
        let mut painter =
            Painter::new(&settings.overlays, settings.width, settings.height, keys, speed).map_err(bad)?;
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
            keys,
            speed,
            frames: values,
            area,
        });
        let mut args = capture_args;
        if settings.overlay_output.in_video() {
            if settings.hash || !settings.capture_args.is_empty() {
                s.say("overlays: not drawn into the video (hash or capture_args set)");
            } else {
                let listener = TcpListener::bind("127.0.0.1:0")
                    .and_then(|l| l.set_nonblocking(true).map(|_| l))
                    .map_err(|e| RenderError::io(Kind::Encoder, "a local socket for the overlays", e))?;
                let port = listener.local_addr().map_err(|e| RenderError::io(Kind::Encoder, "the socket", e))?.port();
                args = over_video(&args, area, settings.fps, port, settings.bit_depth == 10);
                let (job, done, abort) = (job.clone(), feeds.done.clone(), feeds.abort.clone());
                feeds.video = Some(std::thread::spawn(move || video_feed(&job, listener, &done, &abort)));
            }
        }
        if settings.overlay_output.in_file() {
            let out = file_path(stem);
            let ffmpeg = tool(&s.lab, "ffmpeg");
            let (job, abort, o) = (job.clone(), feeds.abort.clone(), out.clone());
            let fps = settings.fps;
            feeds.file = Some((out, std::thread::spawn(move || file_feed(&job, &ffmpeg, fps, &o, &abort))));
        }
        Ok((feeds, args))
    }

    /// After the recording: waits for the feeds. Returns the overlay file, if one was written.
    pub fn finish(mut self, s: &mut Session) -> Result<Option<PathBuf>> {
        self.done.store(true, Ordering::Relaxed);
        if let Some(v) = self.video.take() {
            match v.join() {
                Ok(Ok(n)) => s.say(format!("overlays: {n} frames into the video")),
                Ok(Err(e)) => return Err(RenderError::new(Kind::Encoder, format!("overlays in the video: {e}"))),
                Err(_) => return Err(RenderError::new(Kind::Internal, "the overlay drawing stopped (a bug)")),
            }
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
    /// A render that failed or stopped: the feeds end at once.
    fn drop(&mut self) {
        self.done.store(true, Ordering::Relaxed);
        self.abort.store(true, Ordering::Relaxed);
        if let Some(v) = self.video.take() {
            let _ = v.join();
        }
        if let Some((_, f)) = self.file.take() {
            let _ = f.join();
        }
    }
}

/// The layer's ffmpeg arguments with the overlay stream as a second input,
/// converted to the video's colours (BT.709, limited range, as the layer's
/// shader does) and laid over it. An encoder's own -vf (VAAPI's upload) goes
/// after. The layer splits the arguments at spaces, so the graph has none.
fn over_video(args: &str, a: Area, fps: u32, port: u16, ten_bit: bool) -> String {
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
        "-f rawvideo -pix_fmt rgba -video_size {}x{} -framerate {fps} -i tcp://127.0.0.1:{port} \
         -filter_complex [1:v]scale=out_color_matrix=bt709:out_range=tv,format={o}[o];\
         [0:v][o]overlay=x={}:y={}:shortest=1:format={v}{after}[v] -map [v] {}",
        a.w,
        a.h,
        a.x,
        a.y,
        rest.join(" ")
    )
}

/// Waits for the layer's ffmpeg to connect, then sends frames until it stops
/// reading (its video ended). Returns how many it took.
fn video_feed(
    job: &Job,
    listener: TcpListener,
    done: &AtomicBool,
    abort: &AtomicBool,
) -> std::result::Result<u64, String> {
    let mut stream: TcpStream = loop {
        match listener.accept() {
            Ok((st, _)) => break st,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if done.load(Ordering::Relaxed) || abort.load(Ordering::Relaxed) {
                    return Ok(0);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("the overlay socket: {e}")),
        }
    };
    // A timeout, so a stopped render never waits on a reader that hangs.
    stream.set_nonblocking(false).map_err(|e| e.to_string())?;
    stream.set_write_timeout(Some(Duration::from_millis(200))).map_err(|e| e.to_string())?;
    let mut painter = job.painter()?;
    let mut canvas = Pixmap::new(job.area.w, job.area.h).ok_or("no canvas")?;
    let mut sent = 0u64;
    loop {
        job.frame(&mut painter, &mut canvas, sent);
        let mut left = canvas.data();
        while !left.is_empty() {
            if abort.load(Ordering::Relaxed) {
                return Ok(sent);
            }
            match stream.write(left) {
                Ok(n) if n > 0 => left = &left[n..],
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                // ffmpeg reached the video's end (shortest=1) and closed it.
                _ => return Ok(sent.min(job.frames.len() as u64)),
            }
        }
        sent += 1;
    }
}

/// Draws every frame into ffmpeg writing the full-size transparent video
/// (ProRes 4444 with alpha: decisions/0016-overlays.md).
fn file_feed(job: &Job, ffmpeg: &Path, fps: u32, out: &Path, abort: &AtomicBool) -> std::result::Result<(), String> {
    let a = job.area;
    let mut child = crate::child::command(ffmpeg)
        .args(["-hide_banner", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba"])
        .args(["-video_size", &format!("{}x{}", a.w, a.h), "-framerate", &fps.to_string(), "-i", "-"])
        .args([
            "-vf",
            &format!(
                "pad={}:{}:{}:{}:color=black@0,scale=out_color_matrix=bt709:out_range=tv,format=yuva444p10le",
                job.width, job.height, a.x, a.y
            ),
        ])
        .args(["-c:v", "prores_aw", "-profile:v", "4", "-vendor", "apl0"])
        .args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"])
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
    for i in 0..job.frames.len() as u64 {
        if abort.load(Ordering::Relaxed) {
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
        let args = over_video("-vaapi_device /dev/dri/renderD128 -vf hwupload -c:v hevc_vaapi", a, 60, 4000, false);
        assert!(args.starts_with(
            "-f rawvideo -pix_fmt rgba -video_size 300x40 -framerate 60 -i tcp://127.0.0.1:4000 -filter_complex "
        ));
        assert!(args.contains("overlay=x=100:y=200:shortest=1:format=yuv420,hwupload[v] -map [v] -vaapi_device"));
        assert!(!args.contains("-vf"));
        assert_eq!(args.split_whitespace().filter(|w| w.starts_with("[1:v]")).count(), 1);
        let deep = over_video("-c:v hevc_nvenc -pix_fmt p010le", a, 60, 4000, true);
        assert!(deep.contains("format=yuva420p10le[o]") && deep.contains("format=yuv420p10[v]"), "{deep}");
    }
}
