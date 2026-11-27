// Sound faster or slower at its own pitch: WSOLA (waveform-similarity
// overlap-add). The output is built from 40 ms pieces of the file, one every
// 20 ms, each taken where the speed says, nudged up to 10 ms to where it best
// continues the piece before (so the waves line up), and cross-faded with a
// Hann window. Playback and the export run this same code; reading on in order
// (chunk after chunk) carries on exactly as one long read would.

use std::collections::VecDeque;

/// A piece starts every HOP samples of output (20 ms at 48 kHz).
pub const HOP: i64 = 960;
const PIECE: i64 = 2 * HOP;
/// How far a piece may move to line up with the one before (10 ms: down to 50 Hz).
const SEEK: i64 = 480;
/// Every this many samples counts when comparing waves (cheap, still exact enough).
const STRIDE: usize = 4;

/// The weight of sample `j` of a piece: two overlapping pieces add up to 1.
fn window(j: i64) -> f32 {
    (0.5 - 0.5 * (std::f64::consts::TAU * j as f64 / PIECE as f64).cos()) as f32
}

/// One clip's stretch, kept between reads.
#[derive(Default)]
pub struct Stretch {
    /// The pieces made lately: (number, where in the file it starts).
    pieces: VecDeque<(i64, i64)>,
    /// The file's sound (stereo) from sample `kept_from` on.
    kept: Vec<f32>,
    kept_from: i64,
}

impl Stretch {
    /// Output samples `o0 .. o0 + n` (stereo, interleaved). `ideal(o)`: the file
    /// sample output sample `o` should be at (the speed's mapping, rising).
    /// `read(s, n)`: the file's samples `s .. s + n` (silence outside it).
    pub fn render(
        &mut self,
        o0: i64,
        n: usize,
        ideal: &dyn Fn(i64) -> i64,
        read: &mut dyn FnMut(i64, usize) -> Vec<f32>,
    ) -> Vec<f32> {
        let mut out = vec![0.0f32; n * 2];
        let o1 = o0 + n as i64;
        // Where piece k would start in the file to sit exactly where the speed
        // says at its middle: within a piece the sound plays at 100 %, so this
        // keeps what it holds (a beep, a footstep) as close as can be to its
        // moment, before or after by at most half a piece's stretch.
        let centred = |k: i64| ideal(k * HOP + HOP) - HOP;
        let (first, last) = (o0.div_euclid(HOP) - 1, (o1 - 1).div_euclid(HOP));
        // Carry on from the pieces made last time, or start afresh at the first one.
        if !self.pieces.iter().any(|&(k, _)| k == first) {
            self.pieces.clear();
            self.pieces.push_back((first, centred(first)));
        }
        while self.pieces.front().is_some_and(|&(k, _)| k < first) {
            self.pieces.pop_front();
        }
        for k in first..=last {
            let start = match self.pieces.iter().find(|&&(j, _)| j == k) {
                Some(&(_, s)) => s,
                None => {
                    let prev = self.pieces.back().expect("the one before").1;
                    let s = self.best_start(prev + HOP, centred(k), read);
                    self.pieces.push_back((k, s));
                    s
                }
            };
            self.keep(start, start + PIECE, read);
            // This piece's part of the output.
            let (a, b) = ((k * HOP).max(o0), (k * HOP + PIECE).min(o1));
            for o in a..b {
                let j = o - k * HOP;
                let w = window(j);
                let at = ((start + j - self.kept_from) * 2) as usize;
                let i = ((o - o0) * 2) as usize;
                out[i] += self.kept[at] * w;
                out[i + 1] += self.kept[at + 1] * w;
            }
        }
        out
    }

    /// Where near `ideal` a piece best continues the wave at `follow` (the one
    /// before's natural next part): the most alike over the overlap, the
    /// nearest to `ideal` when equal (silence).
    fn best_start(&mut self, follow: i64, ideal: i64, read: &mut dyn FnMut(i64, usize) -> Vec<f32>) -> i64 {
        let lo = follow.min(ideal - SEEK);
        self.keep(lo, (follow + HOP).max(ideal + SEEK + HOP), read);
        let mono = |s: &Self, i: i64| {
            let at = ((i - s.kept_from) * 2) as usize;
            s.kept[at] + s.kept[at + 1]
        };
        let target: Vec<f32> = (0..HOP).step_by(STRIDE).map(|j| mono(self, follow + j)).collect();
        let region: Vec<f32> = (ideal - SEEK..ideal + SEEK + HOP).map(|i| mono(self, i)).collect();
        let score = |d: i64| {
            let at = (d + SEEK) as usize;
            let (mut dot, mut energy) = (0.0f64, 1e-9f64);
            for (q, &t) in target.iter().enumerate() {
                let c = region[at + q * STRIDE] as f64;
                dot += t as f64 * c;
                energy += c * c;
            }
            dot / energy.sqrt()
        };
        let mut best = (0, score(0));
        for d in (1..=SEEK).flat_map(|d| [-d, d]) {
            let v = score(d);
            if v > best.1 {
                best = (d, v);
            }
        }
        ideal + best.0
    }

    /// Keeps the file's samples `a .. b`, reading on from what is kept (through
    /// a gap too, fast sound skips ahead: the file is read in order), or afresh
    /// if that is elsewhere; drops what lies well before.
    fn keep(&mut self, a: i64, b: i64, read: &mut dyn FnMut(i64, usize) -> Vec<f32>) {
        let kept_to = self.kept_from + (self.kept.len() / 2) as i64;
        if a < self.kept_from || a > kept_to + 10 * 48_000 {
            self.kept = read(a, (b - a) as usize);
            self.kept_from = a;
            return;
        }
        if b > kept_to {
            self.kept.extend(read(kept_to, (b - kept_to) as usize));
        }
        // Older samples go, but never the start of the pieces still to be added in.
        let keep_from = self.pieces.front().map_or(a, |&(_, s)| s.min(a));
        if keep_from > self.kept_from + 48_000 {
            self.kept.drain(..((keep_from - self.kept_from) * 2) as usize);
            self.kept_from = keep_from;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    /// A 440 Hz tone (left) and 660 Hz (right) as the file, silence before 0.
    fn tone(s: i64, n: usize) -> Vec<f32> {
        (s..s + n as i64)
            .flat_map(|i| {
                let t = i as f64 / RATE;
                let on = if i >= 0 { 0.5 } else { 0.0 };
                [
                    on * (std::f64::consts::TAU * 440.0 * t).sin() as f32,
                    on * (std::f64::consts::TAU * 660.0 * t).sin() as f32,
                ]
            })
            .collect()
    }

    /// The frequency of one channel, from its rising zero crossings (between samples).
    fn frequency(v: &[f32], ch: usize) -> f64 {
        let x: Vec<f32> = v.iter().skip(ch).step_by(2).copied().collect();
        let ups: Vec<f64> = (1..x.len())
            .filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0)
            .map(|i| (i - 1) as f64 + x[i - 1] as f64 / (x[i - 1] - x[i]) as f64)
            .collect();
        (ups.len() - 1) as f64 * RATE / (ups[ups.len() - 1] - ups[0])
    }

    fn rms(v: &[f32]) -> f64 {
        (v.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
    }

    #[test]
    fn a_tone_keeps_its_pitch() {
        for speed in [0.5, 1.5, 2.0] {
            let ideal = move |o: i64| (o as f64 * speed).floor() as i64;
            let mut st = Stretch::default();
            let mut read = |s, n| tone(s, n);
            let out = st.render(0, 5 * 48_000, &ideal, &mut read);
            let mid = &out[2 * 48_000..2 * 4 * 48_000];
            let (l, r) = (frequency(mid, 0), frequency(mid, 1));
            eprintln!("{} %: {l:.3} Hz and {r:.3} Hz (440 and 660)", speed * 100.0);
            assert!((l / 440.0 - 1.0).abs() < 0.002, "{speed}: left {l:.2} Hz");
            assert!((r / 660.0 - 1.0).abs() < 0.002, "{speed}: right {r:.2} Hz");
            // Steady loudness: every 20 ms within 1 dB of the tone's (0.5 / √2).
            for w in mid.chunks(2 * 960) {
                let db = 20.0 * (rms(w) / (0.5 / 2f64.sqrt())).log10();
                assert!(db.abs() < 1.0, "{speed}: {db:.2} dB");
            }
            // And it went through the file at that speed: each piece within 10 ms of where the speed puts it.
            let &(k, start) = st.pieces.back().unwrap();
            assert_eq!(k, 5 * 48_000 / HOP - 1);
            assert!((start + HOP - ideal(k * HOP + HOP)).abs() <= SEEK, "{speed}: piece {k} at {start}");
        }
    }

    #[test]
    fn a_ramp_keeps_its_pitch() {
        // From 50 % to 200 % over 4 s of output: file position = ∫ speed.
        let ideal = |o: i64| {
            let t = o as f64 / RATE;
            ((0.5 * t + 1.5 / 8.0 * t * t) * RATE).floor() as i64
        };
        let mut read = |s, n| tone(s, n);
        let out = Stretch::default().render(0, 4 * 48_000, &ideal, &mut read);
        for sec in 0..4 {
            let f = frequency(&out[2 * (sec * 48_000 + 4800)..2 * (sec + 1) * 48_000], 0);
            assert!((f / 440.0 - 1.0).abs() < 0.003, "second {sec}: {f:.2} Hz");
        }
    }

    #[test]
    fn reading_in_pieces_is_the_same_as_at_once() {
        let ideal = |o: i64| (o as f64 * 1.37).floor() as i64;
        // Speech-like: two tones and a click now and then.
        let src = |s: i64, n: usize| {
            let mut v = tone(s, n);
            for (q, x) in v.iter_mut().enumerate() {
                if (s + q as i64 / 2) % 7919 == 0 {
                    *x += 0.8;
                }
            }
            v
        };
        let whole = Stretch::default().render(1000, 3 * 48_000, &ideal, &mut |s, n| src(s, n));
        let mut st = Stretch::default();
        let mut parts = vec![];
        let mut o = 1000;
        for n in [2400usize, 17, 961, 4000, 48_000, 30_000].iter().cycle() {
            let n = (*n).min((1000 + 3 * 48_000 - o) as usize);
            if n == 0 {
                break;
            }
            parts.extend(st.render(o, n, &ideal, &mut |s, n| src(s, n)));
            o += n as i64;
        }
        assert_eq!(parts, whole);
    }
}
