// 16-bit PCM wav files: the engine's movie audio in, the mixed audio out.

use std::path::Path;

pub const RATE: u32 = 44100;

/// Samples as floats in -1..1, interleaved, and the channel count.
pub struct Audio {
    pub channels: usize,
    pub samples: Vec<f32>,
}

impl Audio {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }
}

/// Reads a 16-bit 44.1 kHz wav. The data chunk's size may claim more than the
/// file holds (a recording cut short); only what is there is read.
pub fn read(path: &Path) -> Result<Audio, String> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let bad = |why: &str| format!("{}: {why}", path.display());
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(bad("not a wav file"));
    }
    let mut o = 12;
    let mut format: Option<(u16, u32, u16)> = None;
    while o + 8 <= b.len() {
        let id = &b[o..o + 4];
        let size = u32::from_le_bytes(b[o + 4..o + 8].try_into().unwrap()) as usize;
        let body = o + 8;
        if id == b"fmt " && body + 16 <= b.len() {
            let ch = u16::from_le_bytes(b[body + 2..body + 4].try_into().unwrap());
            let rate = u32::from_le_bytes(b[body + 4..body + 8].try_into().unwrap());
            let bits = u16::from_le_bytes(b[body + 14..body + 16].try_into().unwrap());
            format = Some((ch, rate, bits));
        } else if id == b"data" {
            let (ch, rate, bits) = format.ok_or_else(|| bad("data before format"))?;
            if bits != 16 || rate != RATE || ch == 0 {
                return Err(bad(&format!("expected 16-bit {RATE} Hz")));
            }
            let ch = ch as usize;
            let end = (body + size).min(b.len());
            let frames = (end - body) / (2 * ch);
            let samples = b[body..body + frames * 2 * ch]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|x| i16::from_le_bytes(*x) as f32 / 32768.0)
                .collect();
            return Ok(Audio { channels: ch, samples });
        }
        o = body + size + (size & 1);
    }
    Err(bad("no audio data"))
}

/// Writes 16-bit PCM, clipping and rounding as numpy did (half to even).
/// Returns how many samples were clipped.
pub fn write(path: &Path, a: &Audio) -> Result<usize, String> {
    let top = (32767.0f64 / 32768.0) as f32;
    let mut clipped = 0;
    let mut data = Vec::with_capacity(a.samples.len() * 2);
    for &x in &a.samples {
        if x.abs() > 1.0 {
            clipped += 1;
        }
        let v = (x.clamp(-1.0, top) * 32768.0).round_ties_even() as i16;
        data.extend_from_slice(&v.to_le_bytes());
    }
    let ch = a.channels as u16;
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&ch.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2 * ch as u32).to_le_bytes());
    out.extend_from_slice(&(2 * ch).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend(data);
    std::fs::write(path, out).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(clipped)
}
