// A media file's sound, decoded to 48 kHz stereo floats (the mixer's format):
// streams kept open while sound is asked for in order (playback, export).

use crate::mix::{samples, RATE};
use crate::project::{Media, MediaId};
use crate::time::Time;
use std::io::Read;
use std::process::{Child, ChildStdout, Stdio};

const POOL: usize = 6;

/// One ffmpeg decoding one file's sound from a point on.
struct Stream {
    media: MediaId,
    /// The sample frame (in the file) that comes out next.
    next: usize,
    child: Child,
    out: ChildStdout,
    ended: bool,
}

impl Stream {
    fn open(m: &Media, from: Time) -> std::io::Result<Stream> {
        let mut child = srl_runner::child::command(super::ffmpeg())
            .args(["-v", "error", "-nostdin", "-ss", &super::seek_arg(&m.path, from), "-i"])
            .arg(&m.path)
            .args(["-vn", "-f", "f32le", "-ac", "2", "-ar", &RATE.to_string(), "-"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let out = child.stdout.take().expect("piped");
        Ok(Stream { media: m.id, next: samples(from), child, out, ended: false })
    }

    fn read(&mut self, n: usize) -> Vec<f32> {
        let mut bytes = vec![0u8; n * 8];
        let mut got = 0;
        while !self.ended && got < bytes.len() {
            match self.out.read(&mut bytes[got..]) {
                Ok(0) | Err(_) => self.ended = true,
                Ok(k) => got += k,
            }
        }
        bytes[got..].fill(0);
        self.next += n;
        bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Open sound streams, reused when the next part asked for follows on.
#[derive(Default)]
pub struct Sounds {
    streams: Vec<Stream>,
}

impl Sounds {
    /// `n` sample frames of `m`'s sound from its time `from` (silence past its end
    /// or if it has none).
    pub fn read(&mut self, m: &Media, from: Time, n: usize) -> Vec<f32> {
        if !m.audio {
            return vec![0.0; n * 2];
        }
        let start = samples(from);
        // Within two samples counts as following on (rounding at chunk edges).
        let k = match self.streams.iter().position(|s| s.media == m.id && s.next.abs_diff(start) <= 2) {
            Some(k) => k,
            None => match Stream::open(m, from) {
                Ok(s) => {
                    if self.streams.len() >= POOL {
                        self.streams.remove(0);
                    }
                    self.streams.push(s);
                    self.streams.len() - 1
                }
                Err(_) => return vec![0.0; n * 2],
            },
        };
        let mut s = self.streams.remove(k);
        let v = s.read(n);
        self.streams.push(s);
        v
    }
}
