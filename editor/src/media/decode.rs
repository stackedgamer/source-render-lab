// Pictures from media files: an ffmpeg process per reader, streaming RGBA frames
// (8-bit, or 16-bit for a 10-bit export) at the asked size (letterboxed) from a start time onwards, a thread reading a
// couple of frames ahead (so two files in a crossfade decode at the same time).
// Readers are kept and reused while frames are asked for in order (playback,
// export), and one can be opened ahead for the next clip so a cut doesn't wait.

use crate::compose::sample::Sample;
use crate::compose::{Frames, Picture};
use crate::project::{Media, MediaId};
use crate::time::Time;
use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::Arc;

/// How far ahead (in frames) a reader skips forward rather than a new one opening.
const SKIP_AHEAD: i64 = 30;
// Two files in a crossfade, on a few video tracks, and the next ones opening ahead.
const POOL: usize = 6;
/// Frames decoded ahead of the one asked for.
const AHEAD: usize = 2;

/// One ffmpeg decoding one file from `first` (a frame index) onwards.
pub struct Reader<S: Sample = u8> {
    media: MediaId,
    child: Child,
    frames: Receiver<Vec<S>>,
    /// The index of the next frame to come out.
    next: i64,
    last: Option<(i64, Arc<Vec<S>>)>,
}

impl<S: Sample> Reader<S> {
    pub fn open(m: &Media, t: Time, w: u32, h: u32) -> std::io::Result<Reader<S>> {
        let first = m.rate.index(t).max(0);
        // A quarter frame early, so rounding never drops the wanted frame
        // (ffmpeg starts at the first frame at or after -ss).
        let ss = m.rate.at(first) - Time(m.rate.frame().0 / 4);
        let vf = format!(
            "scale={w}:{h}:force_original_aspect_ratio=decrease:flags=bicubic,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,format={}",
            S::RGBA
        );
        let mut child = srl_runner::child::command(super::ffmpeg())
            .args(["-v", "error", "-nostdin", "-hwaccel", "auto", "-ss", &super::seek_arg(&m.path, ss), "-i"])
            .arg(&m.path)
            // Passthrough: the file's own frames, one for one. The default (a steady
            // rate) adds a frame at the start of the renders' .mkv files, whose
            // times are rounded to the millisecond: every picture came a frame early.
            .args(["-an", "-fps_mode", "passthrough", "-vf", &vf, "-f", "rawvideo", "-"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut out = child.stdout.take().expect("piped");
        let (tx, frames) = sync_channel(AHEAD);
        let size = (w * h * 4) as usize * std::mem::size_of::<S>();
        // Ends at the file's end, or when the reader is dropped (ffmpeg killed, or nobody to send to).
        std::thread::spawn(move || loop {
            let mut buf = vec![0u8; size];
            if out.read_exact(&mut buf).is_err() || tx.send(S::from_bytes(buf)).is_err() {
                break;
            }
        });
        Ok(Reader { media: m.id, child, frames, next: first, last: None })
    }

    /// Can this reader give frame `n` without going back or skipping far?
    fn serves(&self, n: i64) -> bool {
        let from = self.last.as_ref().map(|l| l.0).unwrap_or(self.next);
        from <= n && n <= self.next + SKIP_AHEAD
    }

    /// Frame `n` (reading on to it). None at the file's end.
    fn frame(&mut self, n: i64) -> Option<Arc<Vec<S>>> {
        while self.next <= n {
            let Ok(buf) = self.frames.recv() else {
                // Past the last frame: hold the last one.
                return self.last.as_ref().map(|l| l.1.clone());
            };
            self.last = Some((self.next, Arc::new(buf)));
            self.next += 1;
        }
        self.last.as_ref().map(|l| l.1.clone())
    }
}

impl<S: Sample> Drop for Reader<S> {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Readers for one picture size.
pub struct Decoders<S: Sample = u8> {
    w: u32,
    h: u32,
    readers: Vec<Reader<S>>,
}

impl<S: Sample> Decoders<S> {
    pub fn new(w: u32, h: u32) -> Decoders<S> {
        Decoders { w, h, readers: vec![] }
    }

    fn find(&self, m: &Media, n: i64) -> Option<usize> {
        self.readers.iter().position(|r| r.media == m.id && r.serves(n))
    }

    fn open(&mut self, m: &Media, t: Time) -> Option<usize> {
        let r = Reader::open(m, t, self.w, self.h).ok()?;
        if self.readers.len() >= POOL {
            self.readers.remove(0);
        }
        self.readers.push(r);
        Some(self.readers.len() - 1)
    }

    /// Opens a reader at `t` now if none can give it, so it is decoding by the time it's needed.
    pub fn prepare(&mut self, m: &Media, t: Time) {
        if self.find(m, m.rate.index(t)).is_none() {
            self.open(m, t);
        }
    }
}

impl<S: Sample> Frames<S> for Decoders<S> {
    fn frame(&mut self, m: &Media, t: Time, w: u32, h: u32) -> Option<Picture<S>> {
        if (w, h) != (self.w, self.h) {
            *self = Decoders::new(w, h);
        }
        let n = m.rate.index(t).max(0);
        let k = match self.find(m, n) {
            Some(k) => k,
            None => self.open(m, t)?,
        };
        let rgba = self.readers[k].frame(n)?;
        // Keep the reader in use last in the pool, so it's dropped last.
        let r = self.readers.remove(k);
        self.readers.push(r);
        Some(Picture { w, h, rgba })
    }
}
