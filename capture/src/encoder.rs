// The encoder side of a recording: ffmpeg as a child process, and the writer
// thread that waits for each finished frame and streams its pixels into it.

use crate::capture::Slot;
use crate::config::Config;
use ash::vk;
use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

/// Starts ffmpeg reading raw NV12 (or P010) frames of `extent` from its stdin.
pub(crate) fn spawn(cfg: &Config, out: &str, extent: vk::Extent2D) -> Result<Child, String> {
    let ffmpeg = &cfg.ffmpeg;
    let mut encoder = Command::new(ffmpeg);
    // The game is a window program; without this Windows opens a console
    // window for ffmpeg. Its stderr still goes to the game's (the log).
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut encoder, 0x0800_0000); // CREATE_NO_WINDOW
    encoder
        .args(["-hide_banner", "-loglevel", "warning", "-y", "-f", "rawvideo"])
        .args(["-pix_fmt", if cfg.deep { "p010le" } else { "nv12" }])
        .args(["-video_size", &format!("{}x{}", extent.width, extent.height), "-framerate", &cfg.fps, "-i", "-"])
        .args(&cfg.args)
        .arg(out)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| format!("can't start {ffmpeg}: {e}"))
}

#[derive(Default)]
pub(crate) struct WriterStats {
    pub(crate) frames: u64,
    pub(crate) gpu_wait: Duration,
    pub(crate) pipe_wait: Duration,
}

pub(crate) fn writer(
    d: ash::Device,
    slots: Arc<Vec<Slot>>,
    size: usize,
    coherent: bool,
    jobs: Receiver<usize>,
    free: Sender<usize>,
    mut stdin: ChildStdin,
) -> Result<WriterStats, String> {
    // We live inside the game's process, where a write to a pipe whose reader
    // died (ffmpeg failed) would raise SIGPIPE and kill the game. Block it on
    // this thread so the write just fails with EPIPE instead.
    #[cfg(unix)]
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGPIPE);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
    }
    let mut stats = WriterStats::default();
    while let Ok(i) = jobs.recv() {
        let slot = slots[i];
        let t = Instant::now();
        unsafe {
            d.wait_for_fences(&[slot.fence], true, u64::MAX).map_err(|e| e.to_string())?;
            d.reset_fences(&[slot.fence]).map_err(|e| e.to_string())?;
            if !coherent {
                let range = vk::MappedMemoryRange::default().memory(slot.mem).size(vk::WHOLE_SIZE);
                d.invalidate_mapped_memory_ranges(&[range]).map_err(|e| e.to_string())?;
            }
        }
        let t2 = Instant::now();
        stats.gpu_wait += t2 - t;
        let pixels = unsafe { std::slice::from_raw_parts(slot.ptr as *const u8, size) };
        stdin.write_all(pixels).map_err(|e| format!("encoder pipe: {e}"))?;
        stats.pipe_wait += t2.elapsed();
        stats.frames += 1;
        let _ = free.send(i);
    }
    Ok(stats)
}

/// The viewfinder's stand-in for the writer: no encoder; each slot goes back
/// to the game's thread once the GPU has finished copying it into the window.
/// `SRL_CAPTURE_VIEWFINDER_SNAP=<file>` saves the 300th picture's bytes there
/// (raw, 4 a pixel, the window's order), for tests; with `SRL_CAPTURE_VIEWFINDER_SNAP_EVERY=<n>`
/// every nth picture too, as `<file>.<picture>` (live changes over time).
pub(crate) fn recycler(
    d: ash::Device,
    slots: Arc<Vec<Slot>>,
    snaps: Option<Arc<Vec<Slot>>>,
    size: usize,
    jobs: Receiver<usize>,
    free: Sender<usize>,
) -> Result<WriterStats, String> {
    let snap = std::env::var_os("SRL_CAPTURE_VIEWFINDER_SNAP");
    let every: u64 = std::env::var("SRL_CAPTURE_VIEWFINDER_SNAP_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut stats = WriterStats::default();
    while let Ok(i) = jobs.recv() {
        let fence = slots[i].fence;
        // How long the card takes, for the log's "waited on the GPU" (the 2026-11-26 Windows viewfinder ran at 21 fps).
        let t = Instant::now();
        unsafe {
            d.wait_for_fences(&[fence], true, u64::MAX).map_err(|e| e.to_string())?;
            d.reset_fences(&[fence]).map_err(|e| e.to_string())?;
        }
        stats.gpu_wait += t.elapsed();
        stats.frames += 1;
        let numbered = every > 0 && stats.frames % every == 0;
        // The picture itself stays on the card; the test's copy of it is readable.
        let read = snaps.as_ref().map(|s| s[i]);
        if let (Some(path), Some(read)) = (snap.as_ref().filter(|_| stats.frames == 300 || numbered), read) {
            let path = if stats.frames == 300 {
                std::path::PathBuf::from(path)
            } else {
                std::path::PathBuf::from(format!("{}.{}", path.to_string_lossy(), stats.frames))
            };
            let range = vk::MappedMemoryRange::default().memory(read.mem).size(vk::WHOLE_SIZE);
            let _ = unsafe { d.invalidate_mapped_memory_ranges(&[range]) };
            let pixels = unsafe { std::slice::from_raw_parts(read.ptr as *const u8, size) };
            match std::fs::write(&path, pixels) {
                Ok(()) => log!("viewfinder: saved a picture to {}", path.display()),
                Err(e) => log!("viewfinder: can't save a picture: {e}"),
            }
        }
        let _ = free.send(i);
    }
    Ok(stats)
}
