// The scrubbing copy of a file: small JPEG frames (480 px wide, 30 a second,
// ~15 KB each, so ~150 MB for 6 minutes) kept in memory, which show at once
// while the playhead is dragged; the exact frame replaces it on release.

use crate::project::Media;
use crate::time::Time;
use std::io::{BufReader, Read};
use std::process::Stdio;

pub const WIDTH: u32 = 480;
pub const FPS: f64 = 30.0;

/// The copy's frame for source time `t`.
pub fn index(t: Time) -> usize {
    (t.secs().max(0.0) * FPS).round() as usize
}

/// Makes the copy, handing over frames as they come; `got` returns false to stop.
pub fn make(m: &Media, mut got: impl FnMut(Vec<Vec<u8>>) -> bool) {
    let h = ((WIDTH as f64 * m.height as f64 / m.width as f64 / 2.0).round() * 2.0) as u32;
    let child = srl_runner::child::command(super::ffmpeg())
        .args(["-v", "error", "-nostdin", "-hwaccel", "auto", "-i"])
        .arg(&m.path)
        .args(["-an", "-vf", &format!("fps={FPS},scale={WIDTH}:{h}"), "-q:v", "5"])
        .args(["-f", "image2pipe", "-c:v", "mjpeg", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return };
    let mut r = BufReader::with_capacity(1 << 20, child.stdout.take().expect("piped"));
    let mut buf = vec![];
    let mut chunk = [0u8; 65536];
    loop {
        let n = match r.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        buf.extend_from_slice(&chunk[..n]);
        let (frames, used) = split_jpegs(&buf);
        buf.drain(..used);
        if !frames.is_empty() && !got(frames) {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Whole JPEGs at the front of `buf`, and how many bytes they took. Split at
/// end markers (0xFFD9; inside the data 0xFF is always followed by 0x00).
fn split_jpegs(buf: &[u8]) -> (Vec<Vec<u8>>, usize) {
    let (mut frames, mut start, mut i) = (vec![], 0, 1);
    while i < buf.len() {
        if buf[i - 1] == 0xFF && buf[i] == 0xD9 {
            frames.push(buf[start..=i].to_vec());
            start = i + 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    (frames, start)
}

#[cfg(test)]
mod tests {
    #[test]
    fn splits_at_end_markers() {
        let buf = [0xFF, 0xD8, 1, 0xFF, 0x00, 0xFF, 0xD9, 0xFF, 0xD8, 2];
        let (f, used) = super::split_jpegs(&buf);
        assert_eq!(f, vec![buf[..7].to_vec()]);
        assert_eq!(used, 7);
    }
}
